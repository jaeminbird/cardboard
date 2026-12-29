//! A box: a system of its own at `/`, from an image, and a folder of yours at `/work`, each with a top that takes
//! what the box's commands write and belongs to the box alone. Putting one up writes down what it stands on and
//! copies nothing. Taking it apart deletes its tops.
//!
//! A mark seals the tops: what the box wrote since the mark before becomes a layer that is never written to again,
//! and a new, empty top is laid over it. That is a rename. A fork is a second box over the same layers, and going
//! back to a mark is saying which mark the top lies over. No layer is ever changed, so a box can stand on any of
//! them while another does.

use crate::sandbox::secret::{Rules, Secrets};
use crate::sandbox::{self, Allow, Cgroups, Limits, Listed, Means, Place, System};
use crate::{asking, image, record, store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

/// Copies what a folder holds into another that is there: files with their modes and the times they were written,
/// links as the links they are, folders, and pipes. What it makes is the maker's own, whoever the folder's files
/// belong to: root in a container gives up the right to write to another's files before its command starts. Where
/// the file system can share what two files hold, the kernel does. Done here and not by `cp`, whose options for
/// this are not the same everywhere.
///
/// Not carried: that two names were one file, extended attributes, and sockets and devices.
fn copied(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
    let entries = fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let (was, at) = (entry.path(), to.join(entry.file_name()));
        // A file that its owner may not read is the commonest reason, and a command in a box can make one.
        let said = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::PermissionDenied => {
                format!("{} can't be read ({e}): `chmod -R u+rwX {}` and ask again", was.display(), from.display())
            }
            _ => format!("{}: {e}", was.display()),
        };
        let is = was.symlink_metadata().map_err(said)?;
        let written = fs::FileTimes::new().set_modified(is.modified().map_err(said)?);
        let mode = fs::Permissions::from_mode(is.permissions().mode() & 0o7777);
        match is.file_type() {
            kind if kind.is_dir() => {
                // Its own mode comes last: a folder that may not be written to still has to be filled.
                fs::create_dir(&at).map_err(said)?;
                copied(&was, &at)?;
                fs::set_permissions(&at, mode).map_err(said)?;
                fs::File::open(&at).and_then(|folder| folder.set_times(written)).map_err(said)?;
            }
            kind if kind.is_symlink() => {
                std::os::unix::fs::symlink(fs::read_link(&was).map_err(said)?, &at).map_err(said)?
            }
            kind if kind.is_file() => {
                // Opened as the file it was a moment ago: no link is followed and no pipe waited on, should
                // something have been put in its place meanwhile. Then it is looked at again, open.
                let how = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
                let mut read = fs::OpenOptions::new().read(true).custom_flags(how).open(&was).map_err(said)?;
                if !read.metadata().map_err(said)?.is_file() {
                    return Err(format!("{} was a file and is none any more; ask again", was.display()));
                }
                // Made for its owner alone, written, given its time, and given its mode last: a file that may only
                // be read could not be written to.
                let mut made = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&at).map_err(said)?;
                std::io::copy(&mut read, &mut made).map_err(said)?;
                made.set_times(written).map_err(said)?;
                fs::set_permissions(&at, mode).map_err(said)?;
            }
            kind if kind.is_fifo() => {
                let name = std::ffi::CString::new(at.as_os_str().as_encoded_bytes())
                    .map_err(|e| format!("{}: {e}", at.display()))?;
                // SAFETY: a string that ends in a zero.
                if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
                    return Err(said(std::io::Error::last_os_error()));
                }
                // Its mode as it was, whatever this program's own way with new files is.
                fs::set_permissions(&at, mode).map_err(said)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// The boundary for a machine that forbids namespaces, as it is named.
pub const LANDLOCK: &str = "landlock";
/// In the folder of a box that is held by it: what its copy of the folder held when it was made.
const BEGAN: &str = "began";

/// What is said of a box that is held by Landlock when it is asked for what such a box does not have yet.
fn not_alone(name: &str, what: &str) -> String {
    format!(
        "{name} is held by Landlock, and such a box has {what}. What it wrote is in its copy of the folder: `cardboard changed`, `diff` and `take` read it"
    )
}

/// What takes a network of the box's own, a gate, or a system of its own, none of which a box that is held by
/// Landlock has yet.
const NOT_ALONE: [&str; 8] = ["--as-root", "--network", "--allow", "--secret", "--request", "--offer", "--ask", "--answer"];

/// Refuses options that a box held by Landlock can't be entered with, where a box is to keep them.
fn not_for_a_box_alone(name: &str, enters: &[String]) -> Result<(), String> {
    match enters.iter().find(|option| NOT_ALONE.contains(&option.as_str())) {
        Some(option) => Err(format!(
            "{name} is held by Landlock, and such a box has no network and nothing is asked from inside it yet, and \
             its system is this machine's: leave out {option}"
        )),
        None => Ok(()),
    }
}

/// `cardboard with NAME`: the options a box is entered with by every command.
pub fn enters(name: &str) -> Result<Vec<String>, String> {
    Ok(found(name)?.made.enters)
}

/// `cardboard with NAME OPTIONS`: sets what a box is entered with from here on. A command that runs in it was
/// started with what it was started with.
pub fn enter_with(name: &str, enters: &[String]) -> Result<(), String> {
    // The box is held while it is written down, as for a mark: whoever runs a command in it writes it down too.
    let (found, _held) = idle(name, "say what it is entered with")?;
    if found.made.alone() {
        not_for_a_box_alone(name, enters)?;
    }
    let mut made = found.made;
    made.enters = enters.to_vec();
    save(&found.dir, &made)?;
    keep(&found.dir, name, "with", json!({"enters": enters}));
    Ok(())
}

/// What a box stands on.
#[derive(Debug, Serialize, Deserialize)]
pub struct Made {
    /// The image its system is from. Without one it sees this machine's programs, read-only.
    pub image: Option<String>,
    /// The folder the box works on, shown under the box's own writes. Without one the box starts with an empty one.
    pub of: Option<PathBuf>,
    /// Where that folder is shown in the box, when it is not `/work`: the path it has on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<PathBuf>,
    /// The layer that holds that folder as it was when the box was put up, for a box that stands on such a copy
    /// and not on the folder itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<String>,
    /// What holds the box, when it is not namespaces: `landlock`, for a machine that forbids them. Such a box has
    /// no layers. Its work is a whole copy of the folder, in the box's own folder, and is shown there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<String>,
    /// The options of `cardboard in` that the box is entered with by every command, as they were given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub enters: Vec<String>,
    pub made: String,
    /// Every mark this box has made or was forked with, in the order they were made.
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// The mark the box's tops lie over now. None: nothing but the image and the folder.
    #[serde(default)]
    pub at: Option<u32>,
}

/// What a box had written between two moments, sealed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mark {
    pub n: u32,
    /// The mark this one lies over.
    pub parent: Option<u32>,
    /// The layer that holds it, in the store: a folder with `system`, `work` or both.
    pub layer: String,
    pub when: String,
    pub label: Option<String>,
    /// A layer that holds this mark and every mark that leads up to it, laid together. A box whose tops lie over
    /// this mark stands on that one layer in place of all of theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
}

/// When a box's marks are laid together to keep its stack short, its latest ones stay apart, so many of them: a
/// box goes back to those most often, and laying together is done again the sooner the fewer stay.
const APART: usize = 8;

/// No more requests of one command than this get a line of their own in the box's record.
const REQUESTS_KEPT: usize = 10_000;

/// An overlay is handed its layers as one line of text, with the folders it writes to, and the line has to fit into
/// one page of memory: 4096 bytes on the machines this runs on. So how many layers lie under one top is a matter of
/// how long their paths are, not of how many they are: about fifty in a store under a home folder. In the
/// experiments 100 were mounted and 400 were not, with shorter paths. No more of the page than this is used.
const LINE: usize = 3900;

/// A path as long as bubblewrap writes it into that line: from where bubblewrap sees this machine's files, and with
/// a mark in front of each character that would end a path there.
fn written(path: &Path) -> usize {
    let text = path.as_os_str().as_encoded_bytes();
    "/oldroot".len() + text.len() + text.iter().filter(|byte| b"\\:,".contains(byte)).count()
}

/// What a box's tops lie over, the lowest first.
struct Stands {
    /// The parts of its image, and what its marks sealed of the system.
    system: Vec<PathBuf>,
    /// The folder, and what its marks sealed of the work.
    work: Vec<PathBuf>,
    /// What its marks sealed of the home folder.
    home: Vec<PathBuf>,
}

/// What a box's work lies over: its folder, or the copy of it that was taken when the box was put up.
fn folder(made: &Made) -> Result<Option<PathBuf>, String> {
    match &made.frozen {
        Some(id) => Ok(Some(layer(id)?.join("work"))),
        None => Ok(made.of.clone()),
    }
}

fn stood_on(made: &Made) -> Result<Stands, String> {
    let system = match &made.image {
        Some(image) => image::layers(image)?,
        None => vec![],
    };
    let mut stands = Stands { system, work: folder(made)?.into_iter().collect(), home: vec![] };
    for id in made.stands_on() {
        let kept = layer(id)?;
        if made.image.is_some() && kept.join("system").is_dir() {
            stands.system.push(kept.join("system"));
        }
        for (part, layers) in [("work", &mut stands.work), ("home", &mut stands.home)] {
            if kept.join(part).is_dir() {
                layers.push(kept.join(part));
            }
        }
    }
    Ok(stands)
}

/// Whether one top lies over what a box stands on, with so many more layers of marks: whether the line an overlay
/// is handed for its system, and the one for its work, each fit.
fn fits(found: &Found, more: usize) -> Result<bool, String> {
    let Stands { system, work, home } = stood_on(&found.made)?;
    let another = written(&layer("0123456789abcdef")?.join("system")) + 1;
    let line = |layers: &[PathBuf], top: &str, beside: &str| {
        let around = "upperdir=,workdir=,lowerdir=,userxattr".len()
            + written(&found.dir.join(top))
            + written(&found.dir.join(beside));
        around + layers.iter().map(|layer| written(layer) + 1).sum::<usize>() + more * another
    };
    let fit = |layers: &[PathBuf], top: &str, beside: &str| line(layers, top, beside) <= LINE;
    Ok(fit(&system, "system/top", "system/work") && fit(&work, "files", "work") && fit(&home, "home", "home-work"))
}

/// Makes a box stand on few enough layers for one top to lie over them and so many more: its older marks are laid
/// together, first but for the latest few, and then all of them. Where that is not enough, it is the image.
fn make_room(found: &mut Found, more: usize) -> Result<(), String> {
    let mut why = String::new();
    for apart in [APART, 0] {
        if fits(found, more)? {
            return Ok(());
        }
        if let Err(e) = lay_together(found, apart) {
            why = format!(" Its older marks could not be laid together: {e}.");
            break;
        }
    }
    if fits(found, more)? {
        return Ok(());
    }
    Err(format!(
        "{} stands on more layers than one top lies over: they are handed to an overlay as one line of text, and the \
         parts of its image with its marks make too long a one.{why} Go back to an earlier mark, or put a box up on an \
         image of fewer parts",
        found.name
    ))
}

impl Made {
    /// The marks that lead up to a mark, the oldest first, with the mark itself last. None for no mark at all.
    fn up_to(&self, at: Option<u32>) -> Vec<&Mark> {
        let (mut chain, mut next) = (vec![], at);
        while let Some(mark) = next.and_then(|n| self.marks.iter().find(|m| m.n == n)) {
            chain.push(mark);
            next = mark.parent;
            if chain.len() > self.marks.len() {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// Whether the box is held by Landlock and the filter alone, in no namespace of its own.
    pub fn alone(&self) -> bool {
        self.boundary.as_deref() == Some(LANDLOCK)
    }

    /// Where the box shows what it works on, and where its commands start when it works on a folder.
    pub fn work(&self) -> &Path {
        self.shown.as_deref().unwrap_or(Path::new(sandbox::places::WORK))
    }

    /// Where a command starts when that is not where the work is shown: in a box that works on no folder of the
    /// user's, the folder its image means a command to start in, where the image names one from the top.
    fn start(&self) -> Option<PathBuf> {
        use std::path::Component;
        let said = self.image.as_deref().filter(|_| self.of.is_none()).and_then(|image| image::settings(image).workdir)?;
        let folder = PathBuf::from(said);
        let plain = folder.is_absolute() && folder.components().skip(1).all(|part| matches!(part, Component::Normal(_)));
        (plain && folder != Path::new("/")).then_some(folder)
    }

    /// The marks the tops lie over, the oldest first.
    fn under(&self) -> Vec<&Mark> {
        self.up_to(self.at)
    }

    /// The layers of marks that the tops lie over, the lowest first: from the latest mark that has everything up
    /// to it in one layer, that layer and the layers of the marks after it.
    fn stands_on(&self) -> Vec<&str> {
        let chain = self.under();
        let whole = chain.iter().rposition(|mark| mark.whole.is_some());
        let apart = chain[whole.map_or(0, |at| at + 1)..].iter().map(|mark| mark.layer.as_str());
        whole.and_then(|at| chain[at].whole.as_deref()).into_iter().chain(apart).collect()
    }
}

/// Where a layer is kept.
fn layer(id: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("layers").join(id))
}

/// Held from the moment a layer gets the name it is known by until a box has written down that it stands on it,
/// by everyone who does that at once, and alone by whoever clears the layers no box knows. Without it, a layer
/// that was just made, and that no box has written down yet, is one that no box knows.
fn layers_held(alone: bool) -> Result<fs::File, String> {
    let at = store::home()?.join("layers.lock");
    let during = |e: std::io::Error| format!("{}: {e}", at.display());
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&at).map_err(during)?;
    let how = if alone { libc::LOCK_EX } else { libc::LOCK_SH };
    // SAFETY: an open file, which whoever is handed it keeps for as long as the lock is to hold.
    match unsafe { libc::flock(lock.as_raw_fd(), how) } {
        0 => Ok(lock),
        _ => Err(during(std::io::Error::last_os_error())),
    }
}

/// Writes down what a box stands on, whole or not at all.
fn save(dir: &Path, made: &Made) -> Result<(), String> {
    let (new, file) = (dir.join("box.json.new"), dir.join("box.json"));
    let text = serde_json::to_vec(made).map_err(|e| e.to_string())?;
    fs::write(&new, text).and_then(|()| fs::rename(&new, &file)).map_err(|e| format!("{}: {e}", file.display()))
}

pub struct Found {
    pub name: String,
    pub dir: PathBuf,
    pub made: Made,
}

fn at(name: &str) -> Result<PathBuf, String> {
    store::named("a box", name)?;
    Ok(store::home()?.join("boxes").join(name))
}

fn found(name: &str) -> Result<Found, String> {
    let dir = at(name)?;
    let Ok(text) = fs::read(dir.join("box.json")) else {
        return Err(format!("no box called {name}; `cardboard list` shows them, `cardboard make` puts one up"));
    };
    let made = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", dir.join("box.json").display()))?;
    Ok(Found { name: name.to_string(), dir, made })
}

/// What a layer is called in the store while it is being made: a copy of a folder, or marks laid together.
const BEING_MADE: &str = ".making-";

/// A folder for a layer that is being made, under a name that no clearing of layers takes for a layer, and held for
/// as long as what is handed back lives: whoever clears layers takes a folder of that name that nobody holds for
/// one whose maker is gone. The hold is the kernel's and ends with the program, wherever that program ran.
fn being_made(id: &str) -> Result<(PathBuf, fs::File), String> {
    use std::os::unix::fs::MetadataExt;
    let new = store::home()?.join("layers").join(format!("{BEING_MADE}{id}"));
    let during = |e: std::io::Error| format!("{}: {e}", new.display());
    // Made, opened and then held: in between, whoever clears layers may have found it held by nobody and removed
    // it. So it is looked at again once it is held, and made again when the folder that is held is not the one
    // that lies there.
    for _ in 0..8 {
        fs::create_dir_all(&new).map_err(during)?;
        let Ok(held) = fs::File::open(&new) else { continue };
        // SAFETY: an open folder of this function's making.
        let ours = unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
        let same = |one: fs::Metadata, other: fs::Metadata| (one.dev(), one.ino()) == (other.dev(), other.ino());
        if ours && held.metadata().and_then(|one| Ok(same(one, fs::metadata(&new)?))).unwrap_or(false) {
            return Ok((new, held));
        }
    }
    Err(format!("{}: it could not be held while it is made", new.display()))
}

/// The file in a box's folder that names the layer a mark is moving the box's tops into, from before the first of
/// them is moved until the box has written the mark down. A mark that is cut short in between, by an error or by
/// a stop, leaves what the box wrote in a layer that no box names: with this file there, the layer is not cleared
/// away, and what was moved is put back by whoever holds the box next.
const SEALING: &str = "sealing";

/// Puts back what a mark moved and did not get to write down, for a box that is held. Nothing to do for a box
/// whose last mark went through.
fn put_back(dir: &Path, made: &Made) -> Result<(), String> {
    let noted = dir.join(SEALING);
    let Ok(id) = fs::read_to_string(&noted) else { return Ok(()) };
    let id = id.trim();
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric());
    if plain && !made.marks.iter().any(|mark| mark.layer == id) {
        let kept = layer(id)?;
        for (top, part) in [("system/top", "system"), ("files", "work"), ("home", "home")] {
            let (top, moved) = (dir.join(top), kept.join(part));
            if moved.is_dir() {
                // The top that was made in its place holds nothing: no command has run in the box since.
                let _ = fs::remove_dir(&top);
                fs::rename(&moved, &top).map_err(|e| {
                    format!(
                        "a mark of this box was stopped midway, and what it had moved could not be put back: {}: {e}. \
                         It is kept in {}, and nothing is done to the box until it lies in {} again: move it there, or \
                         take the box apart with `cardboard drop`, which gives it up",
                        top.display(),
                        moved.display(),
                        top.display()
                    )
                })?;
            } else if !top.is_dir() {
                fs::create_dir_all(&top).map_err(|e| format!("{}: {e}", top.display()))?;
            }
        }
        let _ = fs::remove_dir(&kept);
    }
    for beside in ["system/work", "work", "home-work"] {
        let _ = fs::create_dir_all(dir.join(beside));
    }
    fs::remove_file(&noted).map_err(|e| format!("{}: {e}", noted.display()))
}

/// Puts a box up. With `same_path` the folder is shown at the path it has on this machine, in place of `/work`.
/// With `frozen` the box stands on a copy of the folder as it is now, and not on the folder. `boundary` is what
/// holds the box: namespaces unless Landlock is named, for a machine that forbids them.
pub fn make(
    name: &str,
    image: Option<&str>,
    of: Option<&Path>,
    (same_path, frozen): (bool, bool),
    boundary: Option<&str>,
    enters: &[String],
) -> Result<(), String> {
    let dir = at(name)?;
    if dir.join("box.json").exists() {
        return Err(format!("there is a box called {name} already; `cardboard drop {name}` takes it apart"));
    }
    let alone = match boundary {
        None | Some("namespaces") => false,
        Some(LANDLOCK) => true,
        Some(other) => return Err(format!("--boundary {other}: a box is held by `namespaces` or by `landlock`")),
    };
    if alone {
        // Nothing is mounted for such a box, so it has no system of its own and shows nothing at another path.
        let cant = match (image.is_some(), same_path, frozen) {
            (true, _, _) => Some("--image: an image is a system of the box's own at /, which takes namespaces to show"),
            (_, true, _) => Some("--same-path: such a box works on a copy of the folder, which lies where the box is kept"),
            (_, _, true) => Some("--frozen: such a box is always on a copy of the folder as it is now"),
            _ => None,
        };
        if let Some(cant) = cant {
            return Err(format!("--boundary landlock does not go with {cant}"));
        }
        not_for_a_box_alone(name, enters)?;
        sandbox::landlock::there()?;
    }
    // An image that is not here yet is fetched by its name, and kept under that name or, where the name has a
    // host or a path in it, under its last part.
    let image = match image {
        Some(named) if image::layers(named).is_ok() => Some(named.to_string()),
        Some(named) => {
            let reference = crate::fetch::Reference::read(named)
                .map_err(|e| format!("no image called {named} is here, and it can't be fetched: {e}"))?;
            let name = if store::named("an image", named).is_ok() { named.to_string() } else { reference.short() };
            if image::layers(&name).is_err() {
                eprintln!("fetching {named}");
                image::pull(&name, &reference, named)?;
            }
            Some(name)
        }
        None => None,
    };
    let of = match of {
        Some(folder) => {
            let real = fs::canonicalize(folder).map_err(|e| format!("--of {}: {e}", folder.display()))?;
            if !real.is_dir() {
                return Err(format!("--of {}: a box's work is a folder", folder.display()));
            }
            Some(real)
        }
        None => None,
    };
    let shown = match (same_path, &of) {
        (false, _) => None,
        (true, Some(folder)) => {
            sandbox::places::shown(folder).map_err(|why| format!("--same-path: {why}"))?;
            Some(folder.clone())
        }
        (true, None) => {
            return Err("--same-path shows a folder at the path it has on this machine: name the folder with --of".into());
        }
    };
    // An overlay does not say what is seen of a folder that changes under it. A box that is to see the folder as it
    // is now stands on a copy, which is a layer as a mark's is: a fork stands on the same one, and it goes when the
    // last box that knows it does. Where the file system can share what two files hold, nothing is copied but names.
    let frozen = match (frozen, &of) {
        (false, _) => None,
        (true, None) => return Err("--frozen is a copy of the folder as it is now: name the folder with --of".into()),
        (true, Some(folder)) => {
            // A folder that holds the store would be copied into itself.
            let store = store::home()?;
            if fs::canonicalize(&store).unwrap_or(store).starts_with(folder) {
                return Err(format!(
                    "--frozen: {} holds cardboard's own store, so a copy of it would hold itself; name a folder beside it or \
                     in it",
                    folder.display()
                ));
            }
            let id = crate::kept::hash((name, "frozen", store::now(), std::process::id()));
            // Copied under a name that no clearing of layers takes for a layer, and held while it is.
            let (new, making) = being_made(&id)?;
            let into = new.join("work");
            fs::create_dir_all(&into).map_err(|e| format!("{}: {e}", into.display()))?;
            // By this program and not by `cp`, whose options for it are GNU's and not everybody's.
            if let Err(why) = copied(folder, &into) {
                store::remove(&new);
                return Err(format!("--frozen: {} could not be copied: {why}", folder.display()));
            }
            Some((id, new, making))
        }
    };
    // The copy gets the name it is known by, and the box writes it down, with nobody clearing layers in between.
    let _known = layers_held(false)?;
    let frozen = match frozen {
        Some((id, new, _making)) => {
            let kept = layer(&id)?;
            if let Err(e) = fs::rename(&new, &kept) {
                store::remove(&new);
                return Err(format!("{}: {e}", kept.display()));
            }
            Some(id)
        }
        None => None,
    };
    store::remove(&dir);
    for part in ["files", "work", "home", "system/top", "system/work"] {
        fs::create_dir_all(dir.join(part)).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // A box that is held by Landlock stands on no layers: its work is a whole copy of the folder, which the box
    // writes to, and which is shown where it lies. Where the file system can share what two files hold, nothing is
    // copied but names.
    let shown = match alone {
        false => shown,
        true => {
            let work = dir.join("files");
            if let Some(folder) = &of {
                let store = store::home()?;
                if fs::canonicalize(&store).unwrap_or(store).starts_with(folder) {
                    store::remove(&dir);
                    return Err(format!(
                        "--boundary landlock: {} holds cardboard's own store, so a copy of it would hold itself; name a \
                         folder beside it or in it",
                        folder.display()
                    ));
                }
                if let Err(why) = copied(folder, &work) {
                    store::remove(&dir);
                    return Err(format!("--boundary landlock: {} could not be copied: {why}", folder.display()));
                }
            }
            // The copy as it is now is written down, beside it and out of the box's reach: what the box changed
            // is told by it, whatever becomes of the folder meanwhile.
            let kept = crate::changed::began(&work).and_then(|began| crate::changed::keep(&began, &dir.join(BEGAN)));
            if let Err(why) = kept {
                store::remove(&dir);
                return Err(why);
            }
            Some(work)
        }
    };
    let boundary = alone.then(|| LANDLOCK.to_string());
    // Written last: a box without it was never put up.
    let enters = enters.to_vec();
    let made = Made { image, of, shown, frozen, boundary, enters, made: store::now(), marks: vec![], at: None };
    save(&dir, &made)?;
    keep(&dir, name, "made", put_up(&made));
    Ok(())
}

/// What a record says of a box that was put up: what it stands on.
fn put_up(made: &Made) -> serde_json::Value {
    let path = |path: &Option<PathBuf>| path.as_ref().map(|path| path.display().to_string());
    let enters = (!made.enters.is_empty()).then_some(&made.enters);
    json!({"image": made.image, "of": path(&made.of), "shown": path(&made.shown), "frozen": made.frozen.is_some().then_some(true),
        "boundary": made.boundary, "enters": enters})
}

/// Adds a line to a box's record. A line that can't be written is said, and what was done stays done.
fn keep(dir: &Path, name: &str, what: &str, line: serde_json::Value) {
    if let Err(e) = record::note(dir, what, line) {
        eprintln!("{name}: this could not be written into its record: {e}");
    }
}

/// A box that nothing runs in, held for as long as the lock lives.
fn idle(name: &str, to: &str) -> Result<(Found, fs::File), String> {
    let found = found(name)?;
    let lock = fs::File::create(found.dir.join("lock")).map_err(|e| format!("{}: {e}", found.dir.display()))?;
    // SAFETY: an open file, which whoever called keeps for as long as the box has to stand still.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(format!("{name} is running a command; {to} once it has ended"));
    }
    // Read again now that it is held: it may have been marked meanwhile, or taken apart, by whoever held it before.
    let found = self::found(name)?;
    ends_what_was_left(&found.dir);
    put_back(&found.dir, &found.made)?;
    Ok((found, lock))
}

/// Whether a folder has been made anew over what lay under it, which an overlay notes on the folder.
pub(crate) fn made_anew(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return false };
    let mut value = [0u8; 1];
    // SAFETY: two strings that end in a zero, and room for the one byte the kernel writes.
    let n = unsafe { libc::lgetxattr(path.as_ptr(), c"user.overlay.opaque".as_ptr(), value.as_mut_ptr().cast(), 1) };
    n == 1 && value[0] == b'y'
}

/// Takes out of a system's top what the sandbox put there for itself: the empty files it lays its own over, and the
/// folders it mounts in or starts commands in, the one the work is shown at among them, where nothing else is in
/// them. What is left is what the box's commands wrote.
fn without_the_sandboxes_own(top: &Path, made: &Made) {
    use crate::sandbox::places;
    let lists = sandbox::secret::LISTS.iter().map(|list| list.trim_start_matches('/'));
    for file in places::FILES.iter().copied().chain(lists) {
        let at = top.join(file);
        if at.symlink_metadata().is_ok_and(|is| is.is_file() && is.len() == 0) {
            let _ = fs::remove_file(&at);
        }
    }
    // Deepest first. A folder that still holds something is not removed, and neither is one that was made anew
    // over the layers below: taking that away would bring back what it hid.
    let (work, start) = (made.work(), made.start());
    let own = [Some(work), start.as_deref()].into_iter().flatten().map(|folder| folder.strip_prefix("/").unwrap_or(folder));
    // And the folders that were made for the lists of authorities, where a system keeps one.
    let of_lists = sandbox::secret::LISTS.iter().filter_map(|list| Path::new(list.trim_start_matches('/')).parent());
    let mounted = places::FOLDERS.iter().map(Path::new).chain(own).chain(of_lists);
    let mut folders: Vec<PathBuf> = mounted.flat_map(|f| f.ancestors().map(PathBuf::from)).collect();
    folders.retain(|f| !f.as_os_str().is_empty());
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    folders.dedup();
    for folder in folders {
        let at = top.join(&folder);
        if at.symlink_metadata().is_ok_and(|is| is.is_dir()) && !made_anew(&at) {
            let _ = fs::remove_dir(&at);
        }
    }
}

/// Takes out of a home folder's top the folders the sandbox made there to show the work at, or to start commands
/// in, where the box put nothing in them. They are made before every command, and a mark is of what the box wrote:
/// with them left in, a box whose work is shown in its home folder would seal a mark of one empty folder each time.
fn without_the_place_of_the_work(home: &Path, shown: [Option<&Path>; 2]) {
    let own = shown.into_iter().flatten().filter_map(|folder| folder.strip_prefix("/home/user").ok());
    let mut folders: Vec<PathBuf> = own.flat_map(|folder| folder.ancestors().map(PathBuf::from)).collect();
    folders.retain(|folder| !folder.as_os_str().is_empty());
    // Deepest first. A folder that holds something is not removed, and neither is one that was made anew.
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    folders.dedup();
    for folder in folders {
        let at = home.join(&folder);
        if at.symlink_metadata().is_ok_and(|is| is.is_dir()) && !made_anew(&at) {
            let _ = fs::remove_dir(&at);
        }
    }
}

/// Seals what an idle box has written since its last mark, as a layer, and lays new tops over it. None when it has
/// written nothing.
fn seal(found: &mut Found, label: Option<&str>) -> Result<Option<u32>, String> {
    // A box that is held by Landlock stands on no layers, and its mark is all that it holds.
    if found.made.alone() {
        return seal_whole(found, label);
    }
    let dir = &found.dir.clone();
    let (system, work, home) = (dir.join("system/top"), dir.join("files"), dir.join("home"));
    without_the_sandboxes_own(&system, &found.made);
    without_the_place_of_the_work(&home, [Some(found.made.work()), found.made.start().as_deref()]);
    let holds = |folder: &Path| fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some());
    let (has_system, has_work, has_home) = (holds(&system), holds(&work), holds(&home));
    if !has_system && !has_work && !has_home {
        return Ok(None);
    }
    // Room for the layer this mark adds, before anything is moved.
    make_room(found, 1)?;
    let n = found.made.marks.iter().map(|m| m.n).max().unwrap_or(0) + 1;
    let id = crate::kept::hash((&found.name, n, store::now(), std::process::id()));
    let kept = layer(&id)?;
    let during = |e: std::io::Error| format!("{}: {e}", kept.display());
    // From the layer's making until the box has written it down, nobody clears layers.
    let _known = layers_held(false)?;
    let tops = [(&system, "system", has_system), (&work, "work", has_work), (&home, "home", has_home)];
    let (label_kept, over) = (label.map(String::from), found.made.at);
    // Which layer the tops are moved into is written down in the box's folder first. Cut short from here on, by an
    // error or by a stop, the mark leaves the box's work in a layer that no box names: the note keeps that layer
    // from being cleared away, and has the work put back.
    fs::write(dir.join(SEALING), &id).map_err(|e| format!("{}: {e}", dir.join(SEALING).display()))?;
    let sealed = (|| -> Result<(), String> {
        fs::create_dir_all(&kept).map_err(during)?;
        for (top, part, has) in tops {
            if has {
                fs::rename(top, kept.join(part)).map_err(during)?;
                fs::create_dir(top).map_err(during)?;
            }
        }
        // What an overlay kept beside each top is of the mount that is over, and the next one starts clean.
        for beside in [dir.join("system/work"), dir.join("work"), dir.join("home-work")] {
            store::remove(&beside);
            fs::create_dir_all(&beside).map_err(during)?;
        }
        // A file that runs as its owner would run as this user out here. In a layer nobody is to find one.
        let _ = std::process::Command::new("chmod").args(["-R", "ug-s", "--"]).arg(&kept).output();
        let mark = Mark { n, parent: over, layer: id.clone(), when: store::now(), label: label_kept, whole: None };
        found.made.marks.push(mark);
        found.made.at = Some(n);
        save(dir, &found.made)
    })();
    if let Err(why) = sealed {
        found.made.marks.retain(|mark| mark.n != n);
        found.made.at = over;
        return Err(match put_back(dir, &found.made) {
            Ok(()) => format!("{why}. Nothing was sealed: what {} wrote lies where it lay", found.name),
            // The note stays, and with it the layer: the work is put back the next time the box is held.
            Err(e) => format!(
                "{why}. Nothing was sealed, and what {} wrote could not be put back yet ({e}): it is kept, and is put \
                 back before the box's next command or mark",
                found.name
            ),
        });
    }
    let _ = fs::remove_file(dir.join(SEALING));
    // What the layer holds is what the box wrote and deleted since the mark before.
    let record::Changed { written, deleted, paths } = record::changed(&kept, found.made.work());
    let line =
        json!({"n": n, "over": over, "label": label, "layer": id, "written": written, "deleted": deleted, "paths": paths});
    keep(dir, &found.name, "mark", line);
    Ok(Some(n))
}

/// What a box that is held by Landlock holds, and what a mark of it keeps of each: the folder in the box, the
/// folder in the mark's layer, and the file in which the folder is written down as it was at the mark.
const HELD: [(&str, &str, &str); 2] = [("files", "work", BEGAN), ("home", "home", "began-home")];

/// What such a box's folders were written down as when it was last marked, or when it was put up where it has
/// no mark: its work as the copy that was made of the folder, and its home folder empty.
fn written_down(dir: &Path, made: &Made) -> Result<[Vec<crate::changed::Was>; 2], String> {
    let last = made.at.and_then(|at| made.marks.iter().find(|mark| mark.n == at));
    let read = |record: &str| match last {
        Some(mark) => crate::changed::kept(&layer(&mark.layer)?.join(record)),
        None if record == BEGAN => crate::changed::kept(&dir.join(BEGAN)),
        None => Ok(vec![]),
    };
    Ok([read(HELD[0].2)?, read(HELD[1].2)?])
}

/// A mark of a box that is held by Landlock. Such a box stands on no layers, so nothing can be sealed by a rename:
/// the mark is a whole copy of its work and of its home folder, each with what it holds written down, so that
/// what the box changes afterwards is told without reading what it did not touch. Where the file system can share
/// what two files hold, the copy is names alone. Nothing is moved, so a mark that is cut short loses nothing.
fn seal_whole(found: &mut Found, label: Option<&str>) -> Result<Option<u32>, String> {
    use crate::changed;
    let dir = found.dir.clone();
    let was = written_down(&dir, &found.made)?;
    let (mut written, mut deleted) = (vec![], vec![]);
    for ((folder, ..), was) in HELD.iter().zip(&was) {
        let at = dir.join(folder);
        let (new, gone) = changed::since(was, &at)?;
        let named = |(path, folder): &(PathBuf, bool)| {
            (format!("{}{}", at.join(path).display(), if *folder { "/" } else { "" }), *folder)
        };
        written.extend(new.iter().map(named));
        deleted.extend(gone.iter().map(named));
    }
    // A box with no mark yet is marked as it is, also when it has written nothing: that mark is how it began,
    // which nothing else keeps.
    if written.is_empty() && deleted.is_empty() && !found.made.marks.is_empty() {
        return Ok(None);
    }
    let n = found.made.marks.iter().map(|m| m.n).max().unwrap_or(0) + 1;
    let id = crate::kept::hash((&found.name, n, store::now(), std::process::id()));
    // Copied under a name that no clearing of layers takes for a layer, and held while it is.
    let (new, _making) = being_made(&id)?;
    let copy = HELD.iter().try_for_each(|(folder, part, record)| {
        let (from, into) = (dir.join(folder), new.join(part));
        fs::create_dir_all(&into).map_err(|e| format!("{}: {e}", into.display()))?;
        // The folder as the box has it is written down first, and not the copy: what the box changes from here
        // on is held against this. Then it is copied, and then looked at again: nothing runs in the box now, and
        // should something have outlived its command and written meanwhile, the copy is not what was written
        // down, and is no mark.
        let down = changed::began(&from)?;
        copied(&from, &into)?;
        let (written, gone) = changed::since(&down, &from)?;
        if !written.is_empty() || !gone.is_empty() {
            return Err(format!("{} changed while it was copied, though no command runs in the box", from.display()));
        }
        changed::keep(&down, &new.join(record))
    });
    // The copy gets the name it is known by, and the box writes it down, with nobody clearing layers in between.
    let known = copy.and_then(|()| layers_held(false));
    let _known = match known {
        Ok(known) => known,
        Err(why) => {
            store::remove(&new);
            return Err(format!("{why}. Nothing was marked, and {} holds what it held", found.name));
        }
    };
    let kept = layer(&id)?;
    if let Err(e) = fs::rename(&new, &kept) {
        store::remove(&new);
        return Err(format!("{}: {e}. Nothing was marked, and {} holds what it held", kept.display(), found.name));
    }
    let over = found.made.at;
    let mark = Mark { n, parent: over, layer: id.clone(), when: store::now(), label: label.map(String::from), whole: None };
    found.made.marks.push(mark);
    found.made.at = Some(n);
    if let Err(why) = save(&dir, &found.made) {
        found.made.marks.retain(|mark| mark.n != n);
        found.made.at = over;
        store::remove(&kept);
        return Err(format!("{why}. Nothing was marked, and {} holds what it held", found.name));
    }
    // Files and links are counted as written, and whatever is gone as deleted, a folder among it.
    let first = |paths: &[(String, bool)]| paths.iter().take(200).map(|(path, _)| path.clone()).collect::<Vec<_>>();
    let files = written.iter().filter(|(_, folder)| !folder).count();
    let paths = json!({"written": first(&written), "deleted": first(&deleted)});
    let counted = json!({"n": n, "over": over, "label": label, "layer": id, "written": files, "deleted": deleted.len(), "paths": paths});
    keep(&dir, &found.name, "mark", counted);
    Ok(Some(n))
}

/// Gives a box that is held by Landlock what a mark of it holds: its work and its home folder become copies of
/// the mark's. Both are copied first, beside what the box holds, which is all that can take long or fail for
/// want of room. Then each is put in the place of what was there in one step. Should the second step fail, the
/// first is taken back, so that the box holds the one mark or the other and not half of each.
fn hold_again(dir: &Path, mark: &Mark) -> Result<(), String> {
    let kept = layer(&mark.layer)?;
    let coming = |folder: &str| dir.join(format!("{folder}.coming"));
    let exchanged = |folder: &str| -> Result<(), String> {
        let name = |path: &Path| {
            std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| format!("{}: {e}", path.display()))
        };
        let (one, other) = (name(&dir.join(folder))?, name(&coming(folder))?);
        // SAFETY: two strings that end in a zero. The 2 is the word for exchanging the two names.
        match unsafe {
            libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, one.as_ptr(), libc::AT_FDCWD, other.as_ptr(), 2u32)
        } {
            0 => Ok(()),
            _ => Err(format!("{}: {}", dir.join(folder).display(), std::io::Error::last_os_error())),
        }
    };
    let clear = || HELD.iter().for_each(|(folder, ..)| store::remove(&coming(folder)));
    let copies = HELD.iter().try_for_each(|(folder, part, _)| {
        store::remove(&coming(folder));
        fs::create_dir_all(coming(folder)).map_err(|e| format!("{}: {e}", coming(folder).display()))?;
        copied(&kept.join(part), &coming(folder))
    });
    let put = copies.and_then(|()| exchanged(HELD[0].0)).and_then(|()| {
        // The work is in place. The home folder follows, or the work is put back as it was.
        exchanged(HELD[1].0).inspect_err(|_| _ = exchanged(HELD[0].0))
    });
    // Under the other names lies what the box held until now, which its last mark keeps, or the copies that were
    // not put in place.
    clear();
    put.map_err(|why| format!("{why}. The box holds what it held before"))
}

/// Lays the marks a box stands on together as one layer, but for the latest `apart`, and notes that layer on the
/// last mark it holds. The marks and their own layers stay, so that the box can go back to each of them. The files are
/// copied, which is what a mark otherwise never does: where the file system can, the copies share what they hold.
fn lay_together(found: &mut Found, apart: usize) -> Result<(), String> {
    let chain: Vec<Mark> = found.made.under().into_iter().cloned().collect();
    let Some(last) = chain.len().checked_sub(apart + 1).filter(|last| chain[*last].whole.is_none()) else { return Ok(()) };
    // From the layer that holds everything up to an earlier mark, where there is one.
    let whole = chain[..last].iter().rposition(|mark| mark.whole.is_some());
    let apart = chain[whole.map_or(0, |at| at + 1)..=last].iter().map(|mark| mark.layer.clone());
    let ids: Vec<String> = whole.and_then(|at| chain[at].whole.clone()).into_iter().chain(apart).collect();
    let id = crate::kept::hash((&found.name, "whole", chain[last].n, store::now(), std::process::id()));
    // Under a name no box knows until all of it is there, and held while it is made.
    let ((new, _making), kept) = (being_made(&id)?, layer(&id)?);
    let laid = (|| {
        for part in ["system", "work", "home"] {
            let mut parts = vec![];
            for id in &ids {
                parts.push(layer(id)?.join(part));
            }
            parts.retain(|part| part.is_dir());
            if !parts.is_empty() {
                fs::create_dir_all(new.join(part)).map_err(|e| format!("{}: {e}", new.display()))?;
                crate::together::lay(&parts, &new.join(part))?;
            }
        }
        Ok(())
    })();
    if let Err(e) = laid {
        store::remove(&new);
        return Err(e);
    }
    // It gets the name it is known by, and the box writes it down, with nobody clearing layers in between.
    let _known = layers_held(false)?;
    if let Err(e) = fs::rename(&new, &kept) {
        store::remove(&new);
        return Err(format!("{}: {e}", kept.display()));
    }
    let n = chain[last].n;
    let mut before = None;
    if let Some(mark) = found.made.marks.iter_mut().find(|mark| mark.n == n) {
        before = mark.whole.replace(id.clone());
    }
    if let Err(e) = save(&found.dir, &found.made) {
        // Not written down, so not stood on: the box goes on as it was, and the layer goes.
        if let Some(mark) = found.made.marks.iter_mut().find(|mark| mark.n == n) {
            mark.whole = before;
        }
        store::remove(&kept);
        return Err(e);
    }
    keep(&found.dir, &found.name, "laid_together", json!({"up_to": n, "layers": ids.len(), "layer": id}));
    eprintln!(
        "{}: its marks up to {n} were laid together as one layer to stand on, since one top lies over no more layers \
         than fit into one line. Each of them can still be gone back to",
        found.name
    );
    Ok(())
}

/// `cardboard mark NAME [WORDS]`: seals what the box wrote since its last mark.
pub fn mark(name: &str, label: Option<&str>) -> Result<String, String> {
    let (mut found, _held) = idle(name, "mark it")?;
    Ok(match (seal(&mut found, label)?, found.made.at) {
        (Some(n), _) => format!("{name}@{n}"),
        (None, Some(at)) => format!("{name}@{at}: nothing has changed since"),
        (None, None) => format!("{name} has written nothing yet, so there is nothing to mark"),
    })
}

/// `cardboard fork NAME NEW`: a second box over the same layers. What the first has written since its last mark is
/// sealed first, so that both stand on it. Nothing is copied.
pub fn fork(name: &str, new: &str) -> Result<(), String> {
    let dir = at(new)?;
    if dir.join("box.json").exists() {
        return Err(format!("there is a box called {new} already; `cardboard drop {new}` takes it apart"));
    }
    let (mut found, _held) = idle(name, "fork it")?;
    seal(&mut found, Some(&format!("before the fork to {new}")))?;
    store::remove(&dir);
    for part in ["files", "work", "home", "system/top", "system/work"] {
        fs::create_dir_all(dir.join(part)).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // A box that is held by Landlock stands on no layers that a second box could stand on too: the fork begins
    // with a copy of what the box holds, which is what its last mark holds, and with the same folder written down
    // as what both began with.
    if found.made.alone() {
        let begun = HELD.iter().try_for_each(|(folder, ..)| copied(&found.dir.join(folder), &dir.join(folder)));
        let begun =
            begun.and_then(|()| fs::copy(found.dir.join(BEGAN), dir.join(BEGAN)).map(|_| ()).map_err(|e| e.to_string()));
        if let Err(why) = begun {
            store::remove(&dir);
            return Err(format!("{new} could not be given what {name} holds: {why}"));
        }
    }
    // The fork knows the marks it stands on, and none of the first box's other ones.
    let marks = found.made.under().into_iter().cloned().collect();
    let Made { image, of, shown, frozen, boundary, enters, at, .. } = &found.made;
    let (image, of, frozen, enters) = (image.clone(), of.clone(), frozen.clone(), enters.clone());
    // Shown where it lies, which for a box that is held by Landlock is in its own folder.
    let shown = if found.made.alone() { Some(dir.join("files")) } else { shown.clone() };
    let made = Made { image, of, shown, frozen, boundary: boundary.clone(), enters, made: store::now(), marks, at: *at };
    save(&dir, &made)?;
    let mut line = put_up(&made);
    line["from"] = json!({"box": name, "mark": at});
    keep(&dir, new, "made", line);
    keep(&found.dir, name, "forked", json!({"to": new, "mark": at}));
    Ok(())
}

/// `cardboard back NAME N`: the box's tops lie over mark N again, or over nothing but the image and the folder for
/// 0. What it wrote since its last mark is sealed first, as a mark of its own, so nothing is lost.
pub fn back(name: &str, n: u32) -> Result<String, String> {
    let (mut found, _held) = idle(name, "go back")?;
    if n != 0 && !found.made.marks.iter().any(|m| m.n == n) {
        return Err(format!("{name} has no mark {n}; `cardboard history {name}` lists its marks"));
    }
    if n == 0 && found.made.alone() {
        return Err(format!(
            "{name} is held by Landlock, and such a box keeps what it held at each mark and not how it began, unless \
             it was marked then: `cardboard history {name}` lists its marks, and `cardboard mark` before a box's \
             first command keeps its beginning as mark 1"
        ));
    }
    let kept = seal(&mut found, Some(&format!("before going back to {n}")))?;
    if found.made.alone() {
        let mark = found.made.marks.iter().find(|mark| mark.n == n).cloned();
        hold_again(&found.dir, &mark.ok_or(format!("{name} has no mark {n}"))?)?;
    }
    found.made.at = (n != 0).then_some(n);
    save(&found.dir, &found.made)?;
    keep(&found.dir, name, "back", json!({"to": found.made.at}));
    let before = kept.map_or(String::new(), |k| format!(". What it held before is mark {k}"));
    Ok(match n {
        0 => format!("{name} holds what it stood on at first{before}"),
        n => format!("{name} holds what it held at mark {n}{before}"),
    })
}

/// The marks of a box as a program reads them: each with the mark it lies over, and whether the box's tops lie over
/// it (`here`) or over one that came from it (`under`).
pub fn marks(name: &str) -> Result<Vec<serde_json::Value>, String> {
    let found = found(name)?;
    let under: Vec<u32> = found.made.under().iter().map(|m| m.n).collect();
    let one = |m: &Mark| {
        let here = (found.made.at == Some(m.n)).then_some(true);
        let below = (here.is_none() && under.contains(&m.n)).then_some(true);
        json!({"n": m.n, "over": m.parent, "when": m.when, "label": m.label, "layer": m.layer, "here": here, "under": below})
    };
    Ok(found.made.marks.iter().map(one).collect())
}

/// A box as a program reads it: what it stands on, the mark its tops lie over, and whether a command runs in it.
pub fn standing(found: &Found) -> serde_json::Value {
    let mut line = put_up(&found.made);
    let running = runs(&found.dir).is_some();
    line["name"] = json!(found.name);
    line["made"] = json!(found.made.made);
    line["at"] = json!(found.made.at);
    line["marks"] = json!(found.made.marks.len());
    line["running"] = json!(running.then_some(true));
    line
}

/// `cardboard history NAME`: the marks of a box, which of them its tops lie over, and whether it has written since.
pub fn history(name: &str) -> Result<Vec<String>, String> {
    let found = found(name)?;
    let under: Vec<u32> = found.made.under().iter().map(|m| m.n).collect();
    let mut lines = vec![];
    for m in &found.made.marks {
        let here = if found.made.at == Some(m.n) {
            "*"
        } else if under.contains(&m.n) {
            "|"
        } else {
            " "
        };
        let over = m.parent.map_or("the start".to_string(), |p| format!("mark {p}"));
        let label = m.label.as_ref().map_or(String::new(), |l| format!("  \"{l}\""));
        lines.push(format!("{here} {:>3}  {}  over {over}{label}", m.n, m.when));
    }
    Ok(lines)
}

/// What a command in a box may use and reach.
#[derive(Default)]
pub struct Room {
    pub as_root: bool,
    pub limits: Limits,
    /// How many processors' worth of time, when that is limited.
    pub cpus: Option<f64>,
    /// How many megabytes the box may hold on disk, when that is limited.
    pub disk_mb: Option<u64>,
    pub network: bool,
    pub allow: Option<Allow>,
    /// Values the command is to use and never to hold.
    pub secrets: Secrets,
    /// The requests it may make to the hosts that are named with them.
    pub requests: Rules,
    pub env: Vec<(String, String)>,
    /// Folders of this machine that the command sees at the same path, read-only.
    pub tools: Vec<PathBuf>,
    /// The options that were given and that shape the sandbox. A command that joins a running one has none.
    pub shaping: Vec<String>,
    /// A command in the box may ask for a host it was not given, and whoever started the box answers.
    pub ask: bool,
    /// What was said beforehand of what the command may come to ask for, which nobody is asked about then.
    pub answers: asking::Answers,
    /// What an answer that is to hold for the box is held against before it is kept: whether a command can be
    /// entered with the options the box would then have.
    pub fits: Option<Fits>,
}

/// The list of hosts a command may reach, with the hosts of its values and of its rules on it: a value is put in,
/// and a request held against its rules, on the way to its host, so the way has to lead through this program.
pub fn way_out(room: &Room) -> Result<Option<Allow>, String> {
    if room.ask && room.network {
        return Err("--ask lets a command ask for a host to be added to its list, and with the whole network open \
                    there is no list: give one of the two"
            .into());
    }
    if room.secrets.is_empty() && room.requests.is_empty() {
        // A box that may ask has a list from the start, if an empty one: what it is given is added to it.
        return Ok(room.allow.clone().or(room.ask.then(Allow::default)));
    }
    if room.network {
        return Err("a secret is put in, and a request held against --request, on the way to its host, and with the \
                    whole network open nothing stands on that way: name the hosts in place of opening the network"
            .into());
    }
    let under = room.requests.names();
    if let Some(both) = under.iter().find(|host| room.allow.as_ref().is_some_and(|allow| allow.names(host))) {
        return Err(format!(
            "{both} is on the list of hosts as a whole and under --request; to a host under --request only the \
             requests that are named go, so take it off --allow"
        ));
    }
    if let Some(twice) = room.secrets.names().find(|name| room.env.iter().any(|(given, _)| given == name)) {
        return Err(format!(
            "{twice} is handed in as a variable and named as a secret; as a variable the box holds its value, as a \
             secret it never does, so give one of the two"
        ));
    }
    Ok(Some(room.allow.clone().unwrap_or_default().and(&room.secrets.hosts()).and(&room.requests.hosts())))
}

/// A command that is on record as begun: the record, held open for how it ends, the name the command is kept under
/// there, and when it began.
struct Begun {
    record: record::Record,
    id: String,
    since: std::time::Instant,
}

/// Writes into a box's record that a command is about to run. A command that can't be written down is not run. One
/// that joins a running command is that command's in who it is, what it may reach and what it may use, so none of
/// that is said of it.
fn begins(
    dir: &Path,
    name: &str,
    room: &Room,
    allow: Option<&Allow>,
    command: &[String],
    joined: bool,
    unlimited: bool,
) -> Result<Begun, String> {
    let id = crate::kept::hash((name, std::process::id(), store::moment()))[..8].to_string();
    let names: Vec<&str> = room.env.iter().map(|(name, _)| name.as_str()).collect();
    let mut line = json!({"id": id, "words": command, "env": names, "ask": room.ask.then_some(true)});
    if joined {
        line["joined"] = json!(true);
    } else {
        let tools: Vec<String> = room.tools.iter().map(|tool| tool.display().to_string()).collect();
        line["as"] = json!(if room.as_root { "root" } else { "user" });
        line["network"] = json!(match (room.network, allow) {
            (true, _) => "all",
            (false, Some(_)) => "hosts",
            (false, None) => "none",
        });
        line["allow"] = json!(allow.map(Allow::written));
        line["values"] = json!(room.secrets.written());
        line["offers"] = json!(room.secrets.offers());
        line["requests"] = json!(room.requests.written());
        line["tools"] = json!(tools);
        line["limits"] = json!({
            "memory_mb": room.limits.memory_mb, "processes": room.limits.processes, "cpus": room.cpus, "disk_mb": room.disk_mb
        });
        // Where no cgroup could be had, nothing holds the command to an amount of memory or a number of
        // processes, and the record does not say that something did.
        if unlimited {
            line["limits"] = json!({"disk_mb": room.disk_mb});
            line["unlimited"] = json!(true);
        }
    }
    let kept = record::Record::open(dir).and_then(|mut record| record.note("command", line).map(|()| record));
    let record =
        kept.map_err(|e| format!("{name} keeps a record of its commands, and this one could not be written into it: {e}"))?;
    Ok(Begun { record, id, since: std::time::Instant::now() })
}

/// Writes into a box's record how a command ended.
fn ends(name: &str, mut begun: Begun, how: serde_json::Value) {
    let seconds = (begun.since.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
    // Which command and how long first, as a reader looks for them.
    let mut line = json!({"id": begun.id, "seconds": seconds});
    if let (Some(line), serde_json::Value::Object(how)) = (line.as_object_mut(), how) {
        line.extend(how);
    }
    if let Err(e) = begun.record.note("ended", line) {
        eprintln!("{name}: how this command ended could not be written into its record: {e}");
    }
}

/// What a box changed between two moments, in its system and in its work.
pub struct Changes {
    /// The folder the box works on, where it has one.
    pub of: Option<PathBuf>,
    /// Where the box shows its work, which the paths of the work's changes are below.
    pub work_at: PathBuf,
    pub system: Vec<crate::changed::Change>,
    pub work: Vec<crate::changed::Change>,
    /// For a box that is held by Landlock: what its changes were told by.
    record: Option<CopyOf>,
}

/// What the changes of a box that is held by Landlock were told by: the copy that holds the later moment, and
/// what it was written down as at the earlier one.
struct CopyOf {
    record: PathBuf,
    copy: PathBuf,
    /// Whether they are held against the folder they go into, which they are from how the box began.
    into: bool,
    /// Whether they are all of the box's work, from how it began to what it holds now.
    whole: bool,
}

/// What a box that is held by Landlock changed in its copy, as it goes into a folder.
fn work_of_a_copy(record: &Path, folder: Option<&Path>, copy: &Path) -> Result<Vec<crate::changed::Change>, String> {
    let mut work = crate::changed::apart(&crate::changed::kept(record)?, folder, copy)?;
    let gone = |change: &crate::changed::Change| change.how != crate::changed::How::Deleted;
    work.sort_by(|one, other| one.path.cmp(&other.path).then(gone(one).cmp(&gone(other))));
    Ok(work)
}

impl Changes {
    /// The work's changes as they go into another folder than the box's own, where a box holds them against the
    /// folder they go into: none of them for any other box, whose changes are the same wherever they go.
    pub fn into_another(&self, folder: &Path) -> Result<Option<Vec<crate::changed::Change>>, String> {
        match &self.record {
            Some(told) if told.into && self.of.as_deref() != Some(folder) => {
                work_of_a_copy(&told.record, Some(folder), &told.copy).map(Some)
            }
            _ => Ok(None),
        }
    }

    /// Called once the work was written into the box's own folder: the copy as it is now is what the folder was
    /// given, so it is written down anew. What is done to the folder from here on is not undone by taking again.
    pub fn taken(&self) -> Result<(), String> {
        match &self.record {
            Some(told) if told.whole => crate::changed::keep(&crate::changed::began(&told.copy)?, &told.record),
            _ => Ok(()),
        }
    }
}

/// What a box changed from mark `from`, or from what it stood on at first for 0, to mark `to`, or to what it holds
/// now when none is named: what it wrote since its last mark is part of that. With `still`, the box is held idle
/// while `then` reads the files the changes name, so that none of them is written to meanwhile, and a box that is
/// running a command is told to do this, in these words, once the command has ended.
pub fn changes<T>(
    name: &str,
    from: u32,
    to: Option<u32>,
    still: Option<&str>,
    then: impl FnOnce(&Changes) -> Result<T, String>,
) -> Result<T, String> {
    let (found, _held) = match still {
        Some(to) => idle(name, to).map(|(found, held)| (found, Some(held)))?,
        None => {
            // Read without holding the box, so that it can be asked while a command runs. But a mark that was
            // stopped midway has left the box's work in a layer that no mark names, and the list would say that
            // nothing was written: the box is held for a moment to have that put back. A box that is running a
            // command can't be held, and has had it put back by that command.
            let found = self::found(name)?;
            match found.dir.join(SEALING).exists() {
                true => idle(name, "ask again").map_or((found, None), |(found, _held)| (found, None)),
                false => (found, None),
            }
        }
    };
    let made = &found.made;
    // A box that is held by Landlock has no layers to read: its work is a whole copy of the folder, and what it
    // changed is what the copy no longer holds as it did when it was made.
    let how = format!("`cardboard history {name}` lists its marks");
    if let Some(n) = [Some(from), to].into_iter().flatten().find(|n| *n != 0 && !made.marks.iter().any(|m| m.n == *n)) {
        return Err(format!("{name} has no mark {n}; {how}"));
    }
    // The marks that lead up to the later moment. The earlier one has to be among them, or the two are on
    // different branches of what the box did and neither came from the other.
    let chain = made.up_to(to.map_or(made.at, |n| (n != 0).then_some(n)));
    let Some(after) = (match from {
        0 => Some(0),
        n => chain.iter().position(|mark| mark.n == n).map(|at| at + 1),
    }) else {
        let later = to.map_or("what it holds now".to_string(), |n| format!("mark {n}"));
        return Err(format!(
            "mark {from} of {name} does not lead up to {later}, so nothing changed from the one to the other; {how}"
        ));
    };
    // A box that is held by Landlock has no layers to read: its work is a whole copy of the folder, and what it
    // changed is what the copy no longer holds as it did when it was made, or as it was written down at a mark.
    if made.alone() {
        let _ = after;
        let marked = |n: u32| {
            let mark = made.marks.iter().find(|mark| mark.n == n);
            mark.ok_or(format!("{name} has no mark {n}; {how}")).and_then(|mark| layer(&mark.layer))
        };
        // From how it began, or from a mark: the work as it was written down then. To what it holds now, or to
        // what a mark holds, which is a copy of its own.
        let record = match from {
            0 => found.dir.join(BEGAN),
            n => marked(n)?.join(BEGAN),
        };
        let copy = match to {
            None => found.dir.join("files"),
            Some(0) => return Err(not_alone(name, "no copy of how it began, so nothing is told up to that")),
            Some(n) => marked(n)?.join("work"),
        };
        // What a change was before: from how the box began, the folder it goes into, as that is now. From a
        // mark, what the mark holds.
        let (before, into) = match from {
            0 => (made.of.clone(), true),
            n => (Some(marked(n)?.join("work")), false),
        };
        let work = work_of_a_copy(&record, before.as_deref(), &copy)?;
        let record = CopyOf { record, copy, into, whole: from == 0 && to.is_none() };
        let (of, work_at) = (made.of.clone(), made.work().to_path_buf());
        return then(&Changes { of, work_at, system: vec![], work, record: Some(record) });
    }
    let mut layers: [(Vec<PathBuf>, Vec<PathBuf>); 2] = Default::default();
    let [of_system, of_work] = &mut layers;
    for (part, top, (upper, lower)) in [("system", "system/top", of_system), ("work", "files", of_work)] {
        // The highest first: what is not sealed yet, then the marks from the latest down.
        if to.is_none() {
            upper.push(found.dir.join(top));
        }
        for (at, mark) in chain.iter().enumerate().rev() {
            let kept = layer(&mark.layer)?.join(part);
            if kept.is_dir() {
                if at >= after { &mut *upper } else { &mut *lower }.push(kept);
            }
        }
    }
    let [(system_upper, mut system_lower), (work_upper, mut work_lower)] = layers;
    if let Some(image) = &made.image {
        system_lower.extend(image::layers(image)?.into_iter().rev());
    }
    work_lower.extend(folder(made)?);
    // A box on this machine's programs has no system of its own to change.
    let mut system = if made.image.is_some() { crate::changed::between(&system_upper, &system_lower) } else { vec![] };
    // In a top that is not sealed yet lie the empty files the sandbox lays its own over. They are not the box's.
    let top = found.dir.join("system/top");
    let lists = sandbox::secret::LISTS.iter().map(|list| list.trim_start_matches('/'));
    let own: Vec<&str> = sandbox::places::FILES.iter().copied().chain(lists).collect();
    system.retain(|change| {
        let empty_in_top =
            |at: &PathBuf| at.starts_with(&top) && at.symlink_metadata().is_ok_and(|is| is.is_file() && is.len() == 0);
        !(own.iter().any(|file| Path::new(file) == change.path) && change.after.as_ref().is_some_and(empty_in_top))
    });
    // The work's folders are named for themselves too: an empty one that was made, and one that is gone. The
    // system's are not: the sandbox makes folders of its own there, for what it mounts.
    let mut work = crate::changed::between(&work_upper, &work_lower);
    work.extend(crate::changed::folders(&work_upper, &work_lower));
    let gone = |change: &crate::changed::Change| change.how != crate::changed::How::Deleted;
    work.sort_by(|one, other| one.path.cmp(&other.path).then(gone(one).cmp(&gone(other))));
    then(&Changes { of: made.of.clone(), work_at: made.work().to_path_buf(), system, work, record: None })
}

/// Listens on a port of this machine, at its own address alone, and passes every connection on to a port in the
/// box, for as long as the box's command runs. `ready` is told the port once it listens: any free one for 0.
pub fn port(name: &str, inside: u16, outside: u16, ready: impl FnOnce(u16)) -> Result<(), String> {
    let found = found(name)?;
    if found.made.alone() {
        return Err(not_alone(name, "no network of its own, so there is no port of it to reach, and it may open none yet"));
    }
    let noted = fs::read_to_string(found.dir.join("cgroup")).map(|cgroup| PathBuf::from(cgroup.trim()));
    let Some(cgroup) = noted.ok().filter(|cgroup| cgroup.exists()) else {
        return Err(format!(
            "{name} is not running a command, and a port of a box is there while one runs; start one with `cardboard in \
             {name}` first"
        ));
    };
    sandbox::forward(&cgroup, inside, outside, |port| {
        keep(&found.dir, name, "port", json!({"inside": inside, "outside": port}));
        ready(port);
    })
}

/// The cgroup that is written down for a box, when it is there.
fn noted(dir: &Path) -> Option<PathBuf> {
    fs::read_to_string(dir.join("cgroup")).ok().map(|cgroup| PathBuf::from(cgroup.trim())).filter(|cgroup| cgroup.exists())
}

/// Where a box's sandbox is, while a command runs in it.
///
/// A sandbox that is written down while nobody holds the box was left by a program that was ended before its
/// command: nothing told the command to end. In namespaces a sandbox ends with whoever made it. One that is held
/// by Landlock does not, past its first process, so what is left of it is ended here, and the box is idle.
fn runs(dir: &Path) -> Option<PathBuf> {
    let cgroup = noted(dir)?;
    let Ok(lock) = fs::File::open(dir.join("lock")) else { return Some(cgroup) };
    // SAFETY: an open file of this function's own, which is closed when it returns.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Some(cgroup);
    }
    ends_what_was_left(dir);
    None
}

/// Ends what runs in the cgroup that is written down for a box, and lets go of the cgroup. For whoever holds the
/// box and knows that no command of its own is in it.
fn ends_what_was_left(dir: &Path) {
    use std::os::unix::fs::MetadataExt;
    let Some(cgroup) = noted(dir) else { return };
    // The cgroup is the box's when it is the one that was written down, and not a later one of the same name: a
    // note can be left by a command that never started. Neither note is left for a command that is waiting to
    // get into the box at this moment, or it would take the box for running.
    let which = fs::read_to_string(dir.join("cgroup.is")).ok().and_then(|which| which.trim().parse::<u64>().ok());
    let the_same = fs::metadata(&cgroup).is_ok_and(|is| Some(is.ino()) == which);
    let _ = fs::remove_file(dir.join("cgroup"));
    let _ = fs::remove_file(dir.join("cgroup.is"));
    if !the_same {
        return;
    }
    // A folder that stands in for a cgroup has nobody to read its word to end everything, now that nobody
    // holds the box.
    if !cgroup.starts_with("/sys/fs/cgroup") {
        sandbox::Stand::end_what_is_left(&cgroup, &dir.join("home"));
        return;
    }
    let _ = fs::write(cgroup.join("cgroup.kill"), "1");
    let began = std::time::Instant::now();
    let holds = || fs::read_to_string(cgroup.join("cgroup.procs")).is_ok_and(|processes| !processes.trim().is_empty());
    while holds() && began.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = fs::remove_dir(&cgroup);
}

/// Set for the `cardboard in` that `cardboard start` starts: should a command have got into the box first, this one
/// is not to join it and be waited for.
const STARTED: &str = "CARDBOARD_STARTED";

fn running_already(name: &str) -> String {
    format!(
        "{name} is running a command already: `cardboard in {name} -- COMMAND` runs one beside it, and `cardboard stop \
         {name}` ends it"
    )
}

/// `cardboard start NAME ...`: a command in the box that goes on when this program has ended. It is `cardboard in`
/// with the same words, in a session of its own, with nothing to read, and with what it says kept in a file of the
/// box. Comes back once the box runs the command, with nothing, or with the command's exit code when it has ended
/// before that.
pub fn start(name: &str, words: &[String]) -> Result<Option<i32>, String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let found = found(name)?;
    if runs(&found.dir).is_some() {
        return Err(running_already(name));
    }
    let said = found.dir.join("said");
    // A file of its own, and not the last one made empty: whoever is following what the last command said sees that
    // this is another file, and follows it from its start.
    let _ = fs::remove_file(&said);
    let kept = fs::File::create(&said).and_then(|out| Ok((out.try_clone()?, out)));
    let (out, err) = kept.map_err(|e| format!("{}: {e}", said.display()))?;
    let me = std::env::current_exe().map_err(|e| format!("this program's own file: {e}"))?;
    let mut c = Command::new(me);
    c.arg("in").arg(name).args(words).env(STARTED, "1").stdin(Stdio::null()).stdout(out).stderr(err);
    // A session of its own: a terminal that closes, or a stop that is meant for whoever started it, is not its.
    // SAFETY: one call that is allowed between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("starting the command: {e}"))?;
    let its = child.id().to_string();
    let held_by_it = || fs::read_to_string(found.dir.join("pid")).is_ok_and(|pid| pid.trim() == its);
    loop {
        if runs(&found.dir).is_some() && held_by_it() {
            return Ok(None);
        }
        if let Some(ended) = child.try_wait().map_err(|e| format!("the command that was started: {e}"))? {
            return Ok(Some(ended.code().unwrap_or(1)));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Whether a box is running a command now.
pub fn running(name: &str) -> Result<bool, String> {
    Ok(runs(&found(name)?.dir).is_some())
}

/// The file that keeps what a command that was started with `cardboard start` has said.
pub fn said(name: &str) -> Result<PathBuf, String> {
    let said = found(name)?.dir.join("said");
    match said.exists() {
        true => Ok(said),
        false => Err(format!(
            "nothing was started in {name}: `cardboard start {name} -- COMMAND` starts a command and keeps what it says"
        )),
    }
}

/// `cardboard stop NAME`: ends the command a box is running, however it was started. The program that holds the box
/// is told to end, and passes that on: the command is told first and has ten seconds, as with a stop from a
/// terminal. Says whether a command was running.
pub fn stop(name: &str) -> Result<bool, String> {
    let found = found(name)?;
    let lock = fs::File::open(found.dir.join("lock")).ok();
    // Whoever runs a command in the box holds its lock for as long as that takes. It is tried here and let go.
    let idle = || match &lock {
        // SAFETY: an open file of this function's own.
        Some(lock) => unsafe {
            let free = libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0;
            libc::flock(lock.as_raw_fd(), libc::LOCK_UN);
            free
        },
        None => true,
    };
    if idle() {
        // Nobody holds it. What a command left running when its program was ended first is ended by the asking.
        let _ = runs(&found.dir);
        return Ok(false);
    }
    // The program that holds it wrote down who it is. A number is believed only of a program that has this box's
    // lock open: a number that was left behind may be anyone's by now. (What it was started with says nothing: a
    // command with limits is started again by systemd, with its words in variables.)
    let holder = || -> Option<i32> {
        let pid: i32 = fs::read_to_string(found.dir.join("pid")).ok()?.trim().parse().ok()?;
        let lock = fs::canonicalize(found.dir.join("lock")).ok()?;
        let open = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        open.flatten().any(|file| fs::read_link(file.path()).is_ok_and(|at| at == lock)).then_some(pid)
    };
    let waited = |seconds: u64| {
        let began = std::time::Instant::now();
        while began.elapsed() < std::time::Duration::from_secs(seconds) {
            if idle() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    // Told once, it tells its command and waits ten seconds. Told again, it ends the sandbox.
    let mut told = false;
    for seconds in [sandbox::TO_END as u64 / 1000 + 5, 10] {
        let Some(pid) = holder() else {
            // Held by no command: by a mark, a fork or a taking out, which is over in a moment, or by a command
            // that was told to end and is ending.
            return match waited(3) {
                true => Ok(told),
                false => Err(format!(
                    "{name} is in use, and by nothing that `cardboard in {name}` started; try again in a moment"
                )),
            };
        };
        told = true;
        // SAFETY: a signal to a process that was just read to be this program, holding this box.
        unsafe { libc::kill(pid, libc::SIGTERM) };
        if waited(seconds) {
            return Ok(true);
        }
    }
    Err(format!("{name} was told to end twice and has not ended"))
}

/// What the command in a box asks for now and waits to be answered, the oldest first.
pub fn asked(name: &str) -> Result<Vec<serde_json::Value>, String> {
    Ok(asking::waiting(&found(name)?.dir))
}

/// The same, waited for: comes back as soon as something is asked, and with nothing when so many seconds have gone
/// by or the box runs no command that could ask. The second part says whether a command was running at the end.
pub fn asked_within(name: &str, seconds: u64) -> Result<(Vec<serde_json::Value>, bool), String> {
    let found = found(name)?;
    let began = std::time::Instant::now();
    loop {
        let (waiting, running) = (asking::waiting(&found.dir), runs(&found.dir).is_some());
        if !waiting.is_empty() || !running || began.elapsed() >= std::time::Duration::from_secs(seconds) {
            return Ok((waiting, running));
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Answers the asking of a box that has this number. Gives the host it was for.
/// With `always`, a yes holds for every command of the box from here on: what was asked for becomes part of what
/// the box is entered with. That is done by whoever runs the box's command, which holds the box and is the one
/// program that may write it down meanwhile. Says what was asked for, and for `always`, how the keeping went.
pub fn answer(name: &str, n: u32, yes: bool, always: bool) -> Result<(String, Option<Result<(), String>>), String> {
    let dir = found(name)?.dir;
    // Whoever runs a command in the box holds its lock for as long as that takes. An asking that a command left
    // which is over is answered by nobody: no program is there to be given anything.
    if let Ok(lock) = fs::File::open(dir.join("lock")) {
        // SAFETY: an open file of this function's own, let go of at once.
        let free = unsafe {
            let free = libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0;
            libc::flock(lock.as_raw_fd(), libc::LOCK_UN);
            free
        };
        if free {
            return Err(format!(
                "{name} runs no command now, so asking {n} is nobody's any more; `cardboard asked {name}` lists what \
                 it asks for while a command runs"
            ));
        }
    }
    let asked = asking::answer(&dir, name, n, yes, always)?;
    let kept = (yes && always).then(|| asking::kept(&dir, n, std::time::Duration::from_secs(5)));
    Ok((asked, kept))
}

/// Adds an option and its value to what a box is entered with, by whoever runs the box's command and so holds
/// the box: nobody else writes it down meanwhile. `fits` holds the options against what a command takes before
/// they are kept, so that the box can still be entered with them.
fn entered_with_more(dir: &Path, name: &str, words: &[String], fits: Option<Fits>) -> Result<(), String> {
    let [option, value] = words else { return Err("it is nothing a box is entered with".into()) };
    let mut made = found(name)?.made;
    // What is on a list already stays as it is.
    if made.enters.windows(2).any(|pair| &pair[0] == option && &pair[1] == value) {
        return Ok(());
    }
    // Of a limit the one given last holds. Where the last thing the box is entered with is that limit, it is
    // put in its place.
    let limit = matches!(option.as_str(), "--memory" | "--processes" | "--disk" | "--cpus");
    match made.enters.len().checked_sub(2).filter(|at| limit && made.enters[*at] == *option) {
        Some(at) => made.enters[at + 1] = value.clone(),
        None => made.enters.extend(words.iter().cloned()),
    }
    if let Some(fits) = fits {
        fits(&made.enters).map_err(|why| format!("no command could be entered with it then: {why}"))?;
    }
    save(dir, &made)?;
    keep(dir, name, "with", json!({"enters": made.enters}));
    Ok(())
}

/// Holds options against what a command takes: whether a box can be entered with them and nothing besides.
pub type Fits = fn(&[String]) -> Result<(), String>;

/// The lines of a box's record as they are kept, the oldest first.
pub fn record(name: &str) -> Result<Vec<String>, String> {
    Ok(record::kept(&found(name)?.dir))
}

/// Runs a command in a box and waits for it. Gives its exit code.
pub fn run(name: &str, room: &Room, command: &[String]) -> Result<i32, String> {
    let Found { dir, made, .. } = found(name)?;
    if room.as_root && made.image.is_none() {
        return Err(format!(
            "{name} has no system of its own, and root in a box is root over the box's own system: put it up with --image"
        ));
    }
    let allow = way_out(room)?;
    let alone = made.alone();
    // What takes a network of the box's own, a gate, or a system of its own is not there yet for a box that is
    // held by Landlock.
    if let Some(option) = room.shaping.iter().find(|option| alone && NOT_ALONE.contains(&option.as_str())) {
        return Err(format!(
            "{name} is held by Landlock, and such a box has no network and nothing is asked from inside it yet, and its \
             system is this machine's: leave out {option}"
        ));
    }
    let work = made.work();
    if let Some(tool) = room.tools.iter().find(|tool| tool.starts_with(work) || work.starts_with(tool)) {
        return Err(format!(
            "--tool {}: {name} shows what it works on at {}, and the two would lie over each other; give a folder \
             that is apart from it",
            tool.display(),
            work.display()
        ));
    }
    // A box that is held by Landlock runs where no cgroup can be had, which is the inside of most containers: a
    // folder then stands in for one, and nothing limits the box's memory, its processes or its processor time.
    let cg = match alone {
        true => {
            sandbox::landlock::there()?;
            Cgroups::or_none(&dir)?
        }
        false => {
            let cg = Cgroups::claim()?;
            sandbox::check()?;
            cg
        }
    };
    let limits = sandbox::Limits::default();
    let limited = room.limits.memory_mb != limits.memory_mb || room.limits.processes != limits.processes;
    if !cg.real() && (limited || room.cpus.is_some()) {
        return Err(format!(
            "this machine gives {name} no cgroup, so nothing can hold it to an amount of memory, a number of processes \
             or a share of the processors: leave out --memory, --processes and --cpus. `cardboard with {name}` says \
             what the box is entered with by itself"
        ));
    }
    // One sandbox for a box: two would both mount its tops. While a command runs in it, another one joins that
    // command's sandbox, with its files, its network and its limits.
    let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let began = std::time::Instant::now();
    // SAFETY: an open file of this function's own, which is closed when it returns.
    while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let running = fs::read_to_string(dir.join("cgroup")).ok().map(|c| PathBuf::from(c.trim())).filter(|c| c.exists());
        if let Some(cgroup) = running {
            if let Some(option) = room.shaping.first() {
                return Err(format!(
                    "{name} is running a command, and another one joins its sandbox: who it is, its limits and its \
                     network are the first one's, so leave out {option}"
                ));
            }
            // A command that was started and is not waited for is the box's own, and joins nothing: whoever started
            // it was told that the box runs it.
            if std::env::var_os(STARTED).is_some() {
                return Err(running_already(name));
            }
            let begun = begins(&dir, name, room, None, command, true, false)?;
            let start = made.start();
            let joined = match alone {
                false => sandbox::join(&cgroup, start.as_deref().unwrap_or(work), &room.env, command),
                // Nothing to enter: the command is started under the same boundary, in the same cgroup, with the
                // folders the first command was given to run from.
                true => {
                    let tools: Vec<PathBuf> = fs::read_to_string(dir.join("tools"))
                        .ok()
                        .and_then(|kept| serde_json::from_str(&kept).ok())
                        .unwrap_or_default();
                    let (tools, env) = (&tools[..], &room.env[..]);
                    let place =
                        Place { layers: &[], tools, env, root: None, system: None, work, start: None, home: &[], alone };
                    let shell = ["sh".to_string()];
                    let command = if command.is_empty() { &shell[..] } else { command };
                    sandbox::landlock::join(&cgroup, &place, &dir.join("home"), &dir.join("tmp"), command)
                        .map(|code| sandbox::Joined { code, over_memory: None })
                }
            }
            .map_err(|e| format!("joining {name}: {e}"));
            let line = match &joined {
                Ok(joined) => json!({"code": joined.code, "over": joined.over_memory.map(|_| ["memory"])}),
                Err(e) => json!({"problem": e}),
            };
            ends(name, begun, line);
            let joined = joined?;
            if let Some(mb) = joined.over_memory {
                eprintln!("{name} went over its {mb} MB of memory");
            }
            return Ok(joined.code);
        }
        // Neither idle nor running: its command is only just starting or ending.
        if began.elapsed() > std::time::Duration::from_secs(3) {
            return Err(format!("{name} is in use by something that is not a command in it; try again in a moment"));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // What a command before this one left running, when the program that held the box was ended first.
    ends_what_was_left(&dir);
    // Who holds the box is written down, for `cardboard stop`, which tells this program to end its command.
    let _ = fs::write(dir.join("pid"), std::process::id().to_string());
    // The box is this command's from here on, and is read again: a mark or a going back may have come in between.
    // Gone back to a mark from long ago, it may stand on more layers than one top lies over, and room is made.
    let mut held = found(name)?;
    put_back(&dir, &held.made)?;
    if !alone {
        make_room(&mut held, 0)?;
    }
    let made = held.made;
    // What the tops lie over: the image and the folder, and above them the layers of the marks, the oldest lowest.
    // A box that is held by Landlock lies over nothing: its work is the copy itself.
    let Stands { system: of_system, work: of_work, home: of_home } = match alone {
        true => Stands { system: vec![], work: vec![], home: vec![] },
        false => stood_on(&made)?,
    };
    if alone {
        // Which folders its commands run from, for a command that joins.
        let kept = serde_json::to_string(&room.tools).unwrap_or_default();
        fs::write(dir.join("tools"), kept).map_err(|e| format!("{}: {e}", dir.join("tools").display()))?;
    }
    let system = match &made.image {
        Some(_) => {
            sandbox::starts_anywhere()?;
            let (top, work) = (dir.join("system/top"), dir.join("system/work"));
            Some(System { layers: of_system, top, work, as_root: room.as_root })
        }
        None => None,
    };
    let layers: Vec<&PathBuf> = of_work.iter().collect();
    // What the image says of itself: its variables, under the ones given here, and the command that is run when
    // none is given. Without either, a shell.
    let settings = made.image.as_deref().map(image::settings).unwrap_or_default();
    let named = |pair: &String| pair.split_once('=').map(|(name, value)| (name.to_string(), value.to_string()));
    // But for where its home is. An image means the home of its own user, who is not followed: a command is you, or
    // root, and the home folder of either is the box's own, which is the one that marks and forks carry and the one
    // a command that is not root can write to. A home that is given here is followed.
    let of_the_image = settings.env.iter().filter_map(named).filter(|(name, _)| name != "HOME");
    let env: Vec<(String, String)> = of_the_image.chain(room.env.iter().cloned()).collect();
    let shell = ["sh".to_string()];
    let command = match (command.is_empty(), settings.command.is_empty()) {
        (false, _) => command,
        (true, false) => &settings.command[..],
        (true, true) => &shell[..],
    };
    let start = made.start();
    let (tools, start) = (&room.tools[..], start.as_deref());
    let place =
        Place { layers: &layers, tools, env: &env, root: None, system: system.as_ref(), work, start, home: &of_home, alone };
    // Each value's stand-in is the box's own and the same for every command in it.
    let mut secrets = room.secrets.clone();
    secrets.stand(|variable| sandbox::secret::stand_in_kept(&dir, variable))?;
    // The list the command's connections are held against. In a box that may ask, a yes adds to it meanwhile.
    let listed =
        allow.as_ref().map(|allow| if room.ask { Listed::asking(allow.clone()) } else { Listed::fixed(allow.clone()) });
    let desk = if room.ask { Some(asking::Desk::open(&dir)?) } else { None };
    let begun = begins(&dir, name, room, allow.as_ref(), command, false, !cg.real())?;
    // Each request to a host whose requests are read gets a line in the record as it is read. No more of them than
    // a record should hold of one command: how many were not passed on is counted at its end either way.
    let (of_box, id, lines) = (dir.clone(), begun.id.clone(), std::sync::atomic::AtomicUsize::new(0));
    let each: std::sync::Arc<sandbox::secret::Each> = std::sync::Arc::new(move |seen: &sandbox::secret::Seen| {
        if lines.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < REQUESTS_KEPT {
            let line = json!({"id": id, "method": seen.method, "host": seen.host, "path": seen.path,
                "refused": seen.refused, "values": seen.values});
            let _ = record::note(&of_box, "request", line);
        }
    });
    let ruled = |host: &str| room.requests.names().iter().any(|under| under == host);
    // Whether a request that is asked for can be read on its way, which is where it is held against its rule.
    let reads = room.ask && sandbox::secret::readable();
    // The values of this command, of which the ones that were only offered are given when they are asked for.
    let (offer, give) = (|name: &str| secrets.offer(name), |name: &str| secrets.give(name));
    // The box's limits are its cgroup's, which is found through the file that says where it is while it runs. What
    // a limit was raised to is kept, to be said should the box go over it.
    let note = dir.join("cgroup");
    let raised = std::sync::Mutex::new((room.limits.memory_mb, room.limits.processes));
    // A command that was started and is not waited for says what it says into a file of the box out here, which is
    // counted with what the box holds on disk.
    let said = std::env::var_os(STARTED).map(|_| dir.join("said"));
    // What the box may hold on disk is counted out here, by what watches it, which reads this as it goes.
    let more_disk = std::sync::atomic::AtomicU64::new(0);
    let disk_now = || room.disk_mb.map(|mb| mb.max(more_disk.load(std::sync::atomic::Ordering::Relaxed)));
    let has = |of: sandbox::Bound| match of {
        // No limit on it was asked for when the command was started, so there is none to raise.
        sandbox::Bound::Disk => Some(disk_now().unwrap_or(sandbox::NO_LIMIT)),
        sandbox::Bound::Cpus if room.cpus.is_none() => Some(sandbox::NO_LIMIT),
        _ => sandbox::bound(&note, of),
    };
    let raise = |of: sandbox::Bound, to: u64| {
        if of == sandbox::Bound::Disk {
            more_disk.fetch_max(to, std::sync::atomic::Ordering::Relaxed);
            return Ok(());
        }
        sandbox::raise(&note, of, to)?;
        let mut raised = raised.lock().unwrap_or_else(|e| e.into_inner());
        match of {
            sandbox::Bound::Memory => raised.0 = to,
            sandbox::Bound::Processes => raised.1 = to,
            sandbox::Bound::Disk | sandbox::Bound::Cpus => {}
        }
        Ok(())
    };
    // On a terminal that passes every key on, a line ends where it is told to.
    // SAFETY: asks about an open file.
    let end = if unsafe { libc::isatty(2) } == 1 { "\r\n" } else { "\n" };
    // Said to whoever is there. A standard error that is closed is nobody, and no reason to end.
    let notice = |text: &str| {
        use std::io::Write as _;
        let _ = write!(std::io::stderr(), "{text}{end}");
    };
    // What an answer gives the box for good is written down here, by the one program that holds the box.
    let keeping = std::sync::Mutex::new(());
    let keep_more = |words: &[String]| {
        let _one = keeping.lock().unwrap_or_else(|e| e.into_inner());
        entered_with_more(&dir, name, words, room.fits)
    };
    let held = desk.as_ref().zip(listed.as_ref()).map(|(desk, listed)| asking::Held {
        desk,
        of_box: &dir,
        name,
        command: &begun.id,
        listed,
        ruled: &ruled,
        rules: &room.requests,
        reads,
        has: &has,
        raise: &raise,
        offer: &offer,
        give: &give,
        notice: &notice,
        keep: &keep_more,
        answers: &room.answers,
    });
    let answers = |words: &[String], waits: &dyn Fn() -> bool| match &held {
        Some(held) => asking::serve(held, words, waits),
        None => (2, "nobody is there to ask".to_string()),
    };
    let tries = |place: &str, waits: &dyn Fn() -> bool| {
        if let Some(held) = &held {
            asking::tried(held, place, waits)
        }
    };
    let means = Means {
        limits: &room.limits,
        cpus: room.cpus,
        disk_mb: room.disk_mb,
        more_disk: Some(&more_disk),
        said: said.as_deref(),
        network: room.network,
        allow: listed.as_ref(),
        log: None,
        secrets: Some(&secrets),
        rules: Some(&room.requests),
        asked: held.is_some().then_some(&answers),
        tried: held.is_some().then_some(&tries),
        gently: true,
        each: Some(&each),
    };
    let done = sandbox::stay(&cg, &place, &dir, &means, command);
    let line = match &done {
        Ok(done) => {
            let over = [("memory", done.over_memory), ("processes", done.over_processes), ("disk", done.over_disk)];
            let over: Vec<&str> = over.into_iter().filter(|(_, went)| *went).map(|(what, _)| what).collect();
            let counted = &done.counted;
            json!({
                "code": done.code,
                "cpu_seconds": done.cpu_ms as f64 / 1000.0,
                "memory_mb": done.memory_mb,
                "over": over,
                "hosts": {"allowed": done.allowed, "refused": done.refused},
                "values": counted.values,
                "kept_back": (counted.kept_back > 0).then_some(counted.kept_back),
                "kept_back_named": counted.kept_back_named,
                "closed": counted.closed,
                "not_taken": counted.not_taken,
            })
        }
        Err(e) => json!({"problem": e}),
    };
    ends(name, begun, line);
    let done = done?;
    let (memory_mb, processes) = *raised.lock().unwrap_or_else(|e| e.into_inner());
    if done.over_memory {
        eprintln!("{name} went over its {memory_mb} MB of memory");
    }
    if done.over_processes {
        eprintln!("{name} went over its {}", crate::count::of(processes as usize, "process"));
    }
    if let Some(mb) = disk_now().filter(|_| done.over_disk) {
        eprintln!("{name} went over its {mb} MB of disk");
    }
    if !done.refused.is_empty() {
        eprintln!("{name} asked for hosts it may not reach: {}", done.refused.join(", "));
    }
    for line in &done.told {
        eprintln!("{name}: {line}");
    }
    Ok(done.code)
}

/// The boxes that are up, by name.
pub fn all() -> Result<Vec<Found>, String> {
    let dir = store::home()?.join("boxes");
    Ok(store::folders(&dir).iter().filter_map(|name| found(name).ok()).collect())
}

/// Takes boxes apart: all of them or none.
pub fn drop(names: &[String]) -> Result<(), String> {
    let mut held = vec![];
    for name in names {
        let Found { dir, .. } = found(name)?;
        let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
        // SAFETY: an open file that is kept until every box is gone.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(format!("{name} is running a command, so nothing was taken apart"));
        }
        // What a command left running, when the program that held the box was ended first, ends with the box.
        ends_what_was_left(&dir);
        held.push((dir, lock));
    }
    for (dir, _) in &held {
        // The mark of a box that is whole goes first: what is left if this is cut short is no box.
        let _ = fs::remove_file(dir.join("box.json"));
        store::remove(dir);
    }
    // The layers that no box knows any more go with them. A layer is taken out of the store by a rename first, so
    // that a box that is put up meanwhile finds it whole or not at all. Nobody makes a layer known meanwhile: the
    // boxes are read only once that is so.
    let layers = store::home()?.join("layers");
    {
        // Held for the reading and the renaming, which take no time, and let go before anything is deleted, which
        // may take long: a mark or a box that is made meanwhile waits for this and for no more.
        let _alone = layers_held(true)?;
        let of_a_mark = |m: &Mark| [Some(m.layer.clone()), m.whole.clone()].into_iter().flatten();
        let sealing = |b: &Found| fs::read_to_string(b.dir.join(SEALING)).ok().map(|id| id.trim().to_string());
        let of_a_box = |b: &Found| {
            b.made.marks.iter().flat_map(of_a_mark).chain(b.made.frozen.clone()).chain(sealing(b)).collect::<Vec<_>>()
        };
        let known: Vec<String> = all()?.iter().flat_map(of_a_box).collect();
        for id in store::folders(&layers).into_iter().filter(|id| !known.contains(id)) {
            let _ = fs::rename(layers.join(&id), layers.join(format!(".gone-{id}")));
        }
    }
    // What was renamed goes, with what an earlier clearing could not remove or was stopped at, and with a layer that
    // was being made by a program that is gone: one that nobody holds.
    for left in fs::read_dir(&layers).into_iter().flatten().flatten() {
        let name = left.file_name().to_string_lossy().into_owned();
        if name.starts_with(".gone-") {
            store::remove(&left.path());
        } else if name.starts_with(BEING_MADE)
            && let Ok(folder) = fs::File::open(left.path())
            // SAFETY: an open folder, which is held until it is removed.
            && unsafe { libc::flock(folder.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0
        {
            // Held while it is removed: a maker that opened it a moment ago and has not held it yet finds it held, or
            // finds, once it holds it, that it is no longer the folder that lies there, and makes it again.
            store::remove(&left.path());
            std::mem::drop(folder);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_the_work_is_shown_at_is_no_writing_of_the_box() {
        let home = std::env::temp_dir().join(format!("cardboard-home-top-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("code/app")).unwrap();
        fs::create_dir_all(home.join("srv/start")).unwrap();
        fs::write(home.join("srv/kept"), "the box's").unwrap();
        let shown = [Some(Path::new("/home/user/code/app")), Some(Path::new("/home/user/srv/start"))];
        without_the_place_of_the_work(&home, shown);
        // What the sandbox made is gone, with the way to it. A folder on the way that the box wrote in stays.
        assert!(!home.join("code").exists() && !home.join("srv/start").exists());
        assert_eq!(fs::read_to_string(home.join("srv/kept")).unwrap(), "the box's");
        // Work that is shown elsewhere has nothing in a home folder's top, whatever lies there by that name.
        fs::create_dir_all(home.join("work")).unwrap();
        without_the_place_of_the_work(&home, [Some(Path::new("/work")), None]);
        assert!(home.join("work").is_dir());
        fs::remove_dir_all(home).unwrap();
    }
}

//! A box: a system of its own at `/`, from an image, and a folder of yours at `/work`, each with a top that takes
//! what the box's commands write and belongs to the box alone.

mod caches;
mod changes;
mod hidden;
mod making;
mod marks;
mod race;
mod requests;
mod running;
mod stands;
mod uses;

pub use self::caches::*;
pub use self::changes::*;
pub use self::hidden::hidden;
use self::hidden::*;
pub use self::making::*;
pub use self::marks::*;
pub use self::race::*;
pub use self::requests::*;
pub use self::running::*;
pub(crate) use self::stands::clear_layers;
use self::stands::*;
pub use self::uses::*;
use crate::sandbox::secret::{Rules, Secrets};
use crate::sandbox::{self, Allow, Cgroups, Limits, Listed, Means, OVER_TIME, Place, System};
use crate::store::taken;
use crate::{asking, image, record, store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

/// The boundary for a machine that forbids namespaces, as it is named.
pub const LANDLOCK: &str = "landlock";

/// The variable that names the boundary of a box that is created without one.
pub const BOUNDARY: &str = "CARDBOARD_BOUNDARY";

/// The boundary that gives a box a kernel of its own, as it is named.
pub const VM: &str = "vm";

/// What is written for the boundary that holds the most of those this machine has.
pub const STRONGEST: &str = "strongest";

/// The same for the one that every box has where nothing else is said.
pub const NAMESPACES: &str = "namespaces";

/// Refuses what a box with a kernel of its own can't be entered with yet.
fn not_for_a_vm<'a>(name: &str, mut options: impl Iterator<Item = &'a str>) -> Result<(), String> {
    match options.any(|option| option == "--network") {
        true => Err(format!(
            "{name}: a box with a kernel of its own is given no whole network. In place of --network, `--allow '*'` opens every \
             host by its name on the ports of the web, `--allow '*:22'` on another, and `--allow '*:*'` on all of them"
        )),
        false => Ok(()),
    }
}

/// In the folder of a box that is held by it: what its copy of the folder held when it was made.
const BEGAN: &str = "began";

/// A file in a box's folder, which holds what the box and its folder know of each other.
const AGREED: &str = "agreed";

/// What is said of a box that is held by Landlock when it is asked for what such a box does not have yet.
fn not_alone(name: &str, what: &str) -> String {
    format!(
        "{name} is held by Landlock, and such a box has {what}. What it wrote is in its copy of the folder: `cardboard status`, `diff` and `unpack` read it"
    )
}

/// What takes a network of the box's own, a gate, or a system of its own, none of which a box that is held by
/// Landlock has yet.
const NOT_ALONE: [&str; 9] =
    ["--as-root", "--network", "--allow", "--secret", "--secret-only", "--request", "--offer", "--ask", "--policy"];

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

/// `cardboard config BOX`: the options a box is entered with by every command.
pub fn enters(name: &str) -> Result<Vec<String>, String> {
    Ok(found(name)?.made.enters)
}

/// `cardboard config BOX [--boundary KIND] [OPTIONS]`: sets what a box is entered with from here on, and what holds it, or one of
/// the two. A virtual machine and namespaces stand on the same layers, so the box keeps all it has.
pub fn configure(name: &str, boundary: Option<&str>, enters: Option<&[String]>) -> Result<(), String> {
    let (found, _held) = idle(name, "set its options")?;
    let (before, mut made) = (found.made.clone(), found.made);
    if let Some(kind) = boundary.filter(|kind| made.alone() || ![STRONGEST, VM, NAMESPACES].contains(kind)) {
        return Err(format!(
            "--boundary {kind}: a box goes from `namespaces` to a `vm` and back. One that is held by Landlock works on a copy of its \
             folder, and is that from when it is created on: create another box"
        ));
    }
    if let Some(enters) = enters {
        made.enters = enters.to_vec();
    }
    if made.alone() {
        not_for_a_box_alone(name, &made.enters)?;
    }
    let to_hide = hides(&made.enters);
    let hidden_before = hidden_from(&found.dir, &before)?;
    match folder(&made)? {
        Some(folder) => {
            can_hide(&folder, &to_hide, Some((&found.dir, &before)), made.on_a_copy())?;
            says_of_the_hidden(name, &folder, &to_hide.difference(&hidden_before).cloned().collect());
            let still: Vec<String> = hidden_before.difference(&to_hide).map(|path| path.display().to_string()).collect();
            if enters.is_some() && !still.is_empty() {
                eprintln!("{name}: hidden from it for good, whatever its options say: {}", record::as_typed(&still));
            }
        }
        None if !to_hide.is_empty() => return Err(nothing_to_hide()),
        None => {}
    }
    let now = if made.vm() { VM } else { NAMESPACES };
    let kind = strongest(name, Some(boundary.unwrap_or(now)), &made.enters);
    match (kind == Some(VM), boundary) {
        (true, Some(_)) => can_have_a_machine(name, &made.enters)?,
        (true, None) => not_for_a_vm(name, made.enters.iter().map(String::as_str))?,
        _ => {}
    }
    if boundary.is_some() {
        made.boundary = kind.filter(|kind| *kind == VM).map(String::from);
    }
    if let Some(folder) = folder(&made)? {
        remembers(&found.dir, &before, &with_what_they_lead_to(&folder, &to_hide))?;
    }
    save(&found.dir, &made)?;
    if boundary.is_some() {
        keep(&found.dir, name, "held", json!({"boundary": made.boundary}));
    }
    if enters.is_some() {
        keep(&found.dir, name, "with", json!({"enters": made.enters}));
    }
    Ok(())
}

/// Whether a box has a kernel of its own.
pub fn has_a_kernel(name: &str) -> Result<bool, String> {
    Ok(found(name)?.made.vm())
}

/// What a box stands on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Made {
    /// The image its system is from.
    pub image: Option<String>,
    /// The folder the box works on, shown under the box's own writes.
    pub of: Option<PathBuf>,
    /// Where that folder is shown in the box, when it is not `/work`: the path it has on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<PathBuf>,
    /// The layer that holds that folder as it was when the box was created, for a box that stands on such a copy and
    /// not on the folder itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<String>,
    /// What holds the box, when it is not namespaces alone: `landlock`, for a machine that forbids them, or `vm`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<String>,
    /// The options of `cardboard exec` that the box is entered with by every command, as they were given.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::renamed::kept")]
    pub enters: Vec<String>,
    /// The caches it shows in its home folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caches: Vec<Shows>,
    pub made: String,
    /// Every mark this box has made or was forked with, in the order they were made.
    #[serde(default)]
    pub marks: Vec<Mark>,
    /// The mark the box's tops lie over now.
    #[serde(default)]
    pub at: Option<u32>,
    /// The highest number a mark had that was given up: no later one is given it.
    #[serde(default)]
    pub given_up: u32,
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
    /// A layer that holds this mark and every mark that leads up to it, laid together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
}

impl Made {
    /// The number of the next mark.
    fn next(&self) -> u32 {
        self.marks.iter().map(|mark| mark.n).max().unwrap_or(0).max(self.given_up) + 1
    }

    /// The marks that lead up to a mark, the oldest first, with the mark itself last.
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

    /// Whether it works on a copy of its folder, and not on the folder itself.
    fn on_a_copy(&self) -> bool {
        self.frozen.is_some() || self.alone()
    }

    /// Whether the box has a kernel of its own, in a virtual machine.
    pub fn vm(&self) -> bool {
        self.boundary.as_deref() == Some(VM)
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

    /// The layers of marks that the tops lie over, the lowest first: from the latest mark that has everything up to
    /// it in one layer, that layer and the layers of the marks after it.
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

/// Held from the moment a layer gets the name it is known by until a box has written down that it stands on it, by
/// everyone who does that at once, and alone by whoever clears the layers no box knows.
fn layers_held(alone: bool) -> Result<fs::File, String> {
    held_by("layers.lock", alone)
}

/// Held while what layers hold is read, by everyone who does that at once, and alone while some are laid together in
/// which a box closed something to reading: it is open for as long as that takes, and closed again after it.
fn layers_read(alone: bool) -> Result<fs::File, String> {
    held_by("layers-read.lock", alone)
}

fn held_by(lock: &str, alone: bool) -> Result<fs::File, String> {
    let at = store::home()?.join(lock);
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

pub fn found(name: &str) -> Result<Found, String> {
    let dir = at(name)?;
    let Ok(text) = fs::read(dir.join("box.json")) else {
        let there = store::folders(&store::home()?.join("boxes"));
        let there = there.iter().map(String::as_str).filter(|one| passing(one).is_none());
        return Err(match crate::near::of(name, there) {
            Some(near) => format!("no box called {name}; did you mean `{near}`? `cardboard list` shows them all"),
            None => format!("no box called {name}; `cardboard list` shows them, `cardboard create` makes one"),
        });
    };
    let made: Made = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", dir.join("box.json").display()))?;
    if let Some(other) = made.boundary.as_ref().filter(|kind| ![LANDLOCK, VM].contains(&kind.as_str())) {
        return Err(format!(
            "{name} is held by `{other}`, which this version of cardboard does not know: a later one made it"
        ));
    }
    Ok(Found { name: name.to_string(), dir, made })
}

/// A name that a box is being created under, held by whoever does that until the box is there.
struct Claimed {
    at: PathBuf,
    _held: fs::File,
}

impl Drop for Claimed {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.at);
    }
}

/// Claims the name of a box that is not there yet.
fn claimed(name: &str) -> Result<Claimed, String> {
    let dir = at(name)?;
    let at = store::home()?.join("claimed").join(name);
    let held = store::held(&at)?;
    let claimed = held.map(|held| Claimed { at, _held: held });
    if dir.join("box.json").exists() {
        return Err(format!("there is a box called {name} already; `cardboard rm {name}` removes it"));
    }
    claimed.ok_or_else(|| format!("a box called {name} is being created at this moment by another command"))
}

/// Takes the values of variables out of what a box is entered with, and leaves their names.
fn without_values(enters: &mut [serde_json::Value]) {
    let mut names_one = false;
    for word in enters {
        let text = word.as_str().unwrap_or_default().to_string();
        if names_one {
            *word = text.split('=').next().unwrap_or_default().into();
        }
        names_one = text == "--env";
    }
}

/// Adds a line to a box's record.
fn keep(dir: &Path, name: &str, what: &str, mut line: serde_json::Value) {
    if let Some(enters) = line.get_mut("enters").and_then(serde_json::Value::as_array_mut) {
        without_values(enters);
    }
    if let Err(e) = record::note(dir, what, line) {
        eprintln!("{name}: this could not be written into its record: {e}");
    }
}

/// Whether nobody holds the lock on an open file: it is taken and let go of at once.
fn nobody_holds(lock: &fs::File) -> bool {
    let free = taken(lock);
    // SAFETY: an open file of the caller's.
    unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) };
    free
}

/// Takes the lock on a box, and waits a moment where it is held: what somebody killed is still being ended then.
fn taken_soon(lock: &fs::File) -> bool {
    let began = std::time::Instant::now();
    while !taken(lock) {
        if began.elapsed() > std::time::Duration::from_millis(250) {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    true
}

/// A box that nothing runs in, held for as long as the lock lives.
fn idle(name: &str, to: &str) -> Result<(Found, fs::File), String> {
    let found = found(name)?;
    let lock = fs::File::create(found.dir.join("lock")).map_err(|e| format!("{}: {e}", found.dir.display()))?;
    if !taken_soon(&lock) {
        return Err(format!("{name} is running a command; {to} once it has ended, or end it with `cardboard stop {name}`"));
    }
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

/// The file in which a box's record is kept.
pub fn record(name: &str) -> Result<PathBuf, String> {
    Ok(record::file(&found(name)?.dir))
}

/// The number of the process a box was created for that is gone with it, by its name: `run-` for one command and
/// `installing-` for an agent's image, then when, in thousandths of a second, then the number.
pub fn passing(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("run-").or(name.strip_prefix("installing-"))?;
    let (when, pid) = rest.split_once('-')?;
    let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
    (when.len() >= 13 && digits(when) && digits(pid)).then(|| pid.parse().ok())?
}

/// How long ago a file or a folder was last written to.
fn written_ago(at: &Path) -> std::time::Duration {
    at.symlink_metadata().and_then(|is| is.modified()).ok().and_then(|when| when.elapsed().ok()).unwrap_or_default()
}

/// Refuses a name that such boxes have, for a box that is to stay.
pub fn stays(name: &str) -> Result<(), String> {
    match passing(name) {
        None => Ok(()),
        Some(_) => Err(format!("`{name}` is the name of a box that is created for one command: give it another name")),
    }
}

/// Removes the boxes that were created for a process which is gone, and after an hour also those it did not finish
/// creating or removing. A process in another container that shares this store looks as if it were gone: its box is
/// held while its command runs, and has a second before that.
pub fn clear_passing() {
    let Ok(home) = store::home() else { return };
    let (boxes, claimed) = (home.join("boxes"), home.join("claimed"));
    for name in store::folders(&claimed) {
        let left = claimed.join(name);
        if fs::File::open(&left).is_ok_and(|left| taken(&left)) {
            let _ = fs::remove_dir(&left);
        }
    }
    for name in store::folders(&boxes) {
        if passing(&name).is_none_or(|pid| Path::new("/proc").join(pid.to_string()).exists()) {
            continue;
        }
        let dir = boxes.join(&name);
        let whole = dir.join("box.json").exists();
        let left_alone = match whole {
            true => written_ago(&dir.join("box.json")) < std::time::Duration::from_secs(1),
            false => written_ago(&dir) < std::time::Duration::from_secs(3600),
        };
        if left_alone {
            continue;
        }
        if whole {
            let _ = remove(&[name], None);
        } else if fs::File::open(dir.join("lock")).map_or(true, |lock| taken(&lock)) {
            store::remove(&dir);
        }
    }
}

/// Gives a box that nothing runs in another name.
pub fn rename(name: &str, new: &str) -> Result<(), String> {
    let into = at(new)?;
    if into.exists() {
        return Err(format!("there is a box called {new} already"));
    }
    let (mut found, _held) = idle(name, "give it another name")?;
    let shown = found.made.shown.clone();
    if found.made.alone() {
        found.made.shown = Some(into.join("files"));
        save(&found.dir, &found.made)?;
    }
    fs::rename(&found.dir, &into).map_err(|e| {
        found.made.shown = shown;
        let _ = save(&found.dir, &found.made);
        format!("{}: {e}", into.display())
    })
}

/// The boxes that are up, by name.
pub fn all() -> Result<Vec<Found>, String> {
    let dir = store::home()?.join("boxes");
    Ok(store::folders(&dir).iter().filter_map(|name| found(name).ok()).collect())
}

/// Copies the record of each box into a folder, as a file by the box's name: all of them or none, and over no file.
fn records(boxes: &[(PathBuf, fs::File)], into: &Path) -> Result<(), String> {
    let during = |e: std::io::Error| format!("{}: {e}, so nothing was removed", into.display());
    let real = fs::canonicalize(into).map_err(during)?;
    if boxes.iter().any(|(dir, _)| fs::canonicalize(dir).is_ok_and(|dir| real.starts_with(dir))) {
        return Err(format!("{} goes with the box, so nothing was removed: name another folder", into.display()));
    }
    let mut written: Vec<PathBuf> = vec![];
    let done = boxes.iter().try_for_each(|(dir, _)| {
        if !record::file(dir).exists() {
            eprintln!("{} has no record to keep", dir.file_name().unwrap_or_default().display());
            return Ok(());
        }
        let mut to = into.join(dir.file_name().unwrap_or_default()).into_os_string();
        to.push(".jsonl");
        let to = PathBuf::from(to);
        let during = |e: std::io::Error| format!("{}: {e}, so nothing was removed", to.display());
        let mut new = fs::OpenOptions::new().write(true).create_new(true).open(&to).map_err(during)?;
        written.push(to.clone());
        let text = record::text(&record::file(dir)).map_err(during)?;
        std::io::Write::write_all(&mut new, &text).and_then(|()| new.sync_all()).map_err(during)
    });
    done.inspect_err(|_| {
        for file in &written {
            let _ = fs::remove_file(file);
        }
    })
}

/// Takes boxes apart: all of them or none, with a copy of their records laid into a folder first where one is named.
pub fn remove(names: &[String], keep: Option<&Path>) -> Result<(), String> {
    let mut held = vec![];
    for name in names {
        let Found { dir, .. } = found(name)?;
        let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !taken_soon(&lock) {
            return Err(format!(
                "{name} is running a command, so nothing was removed; `cardboard stop {name}` ends it, and `cardboard \
                 rm --stop` does both"
            ));
        }
        ends_what_was_left(&dir);
        held.push((dir, lock));
    }
    if let Some(into) = keep {
        records(&held, into)?;
    }
    for (dir, _) in &held {
        let _ = fs::remove_file(dir.join("box.json"));
        store::remove(dir);
    }
    clear_layers()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_box_or_an_image_stands_on_is_not_known_when_its_file_can_not_be_read() {
        let home = std::env::temp_dir().join(format!("cardboard-unreadable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        assert_eq!(unreadable(&home), None);
        fs::create_dir_all(home.join("boxes/being-made")).unwrap();
        fs::create_dir_all(home.join("images/a")).unwrap();
        fs::write(home.join("images/.lock"), "").unwrap();
        let file = home.join("images/a/image.json");
        fs::write(&file, r#"{"name": "a", "from": "b", "made": "c"}"#).unwrap();
        assert_eq!(unreadable(&home), None);
        for text in ["", "{}", r#"{"name": "a", "from": "b", "made": "c", "sealed": 7}"#] {
            fs::write(&file, text).unwrap();
            assert_eq!(unreadable(&home).as_ref(), Some(&file), "{text}");
        }
        fs::remove_file(&file).unwrap();
        fs::write(home.join("boxes/being-made/box.json"), "{}").unwrap();
        assert_eq!(unreadable(&home), Some(home.join("boxes/being-made/box.json")));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_box_of_somebodys_own_is_never_taken_for_one_that_passes() {
        assert_eq!(passing("run-1798552211804-4711"), Some(4711));
        assert_eq!(passing("installing-1798552211804-4711"), Some(4711));
        for name in [
            "run-issue-4821",
            "run-gpt-5",
            "run-12345-6",
            "run-1798552211804",
            "run-1798552211804-x",
            "kept-1798552211804-1",
        ] {
            assert!(passing(name).is_none() && stays(name).is_ok(), "{name}");
        }
        assert!(stays("run-1798552211804-4711").is_err());
    }

    #[test]
    fn the_folder_the_work_is_shown_at_is_no_writing_of_the_box() {
        let home = std::env::temp_dir().join(format!("cardboard-home-top-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("code/app")).unwrap();
        fs::create_dir_all(home.join("srv/start")).unwrap();
        fs::write(home.join("srv/kept"), "the box's").unwrap();
        let shown = ["/home/user/code/app", "/home/user/srv/start"].map(|folder| Some(PathBuf::from(folder)));
        without_the_place_of_the_work(&home, shown);
        assert!(!home.join("code").exists() && !home.join("srv/start").exists());
        assert_eq!(fs::read_to_string(home.join("srv/kept")).unwrap(), "the box's");
        fs::create_dir_all(home.join("work")).unwrap();
        without_the_place_of_the_work(&home, [Some(PathBuf::from("/work")), None]);
        assert!(home.join("work").is_dir());
        fs::remove_dir_all(home).unwrap();
    }
}

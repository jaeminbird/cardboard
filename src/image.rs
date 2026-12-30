//! Images: the files of a Linux, kept once and only read, for every box that stands on them.

use crate::sandbox;
use crate::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Image {
    pub name: String,
    /// Where it was taken from, as it was given.
    pub from: String,
    pub made: String,
    /// The checksum of what the registry said it is made of, for one that was fetched.
    #[serde(default)]
    pub checksum: Option<String>,
    /// The checksum of the key that it was held against and is signed by, for one that was fetched so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_by: Option<String>,
    /// What the image says of itself, for one that was fetched: a folder or an archive says nothing.
    #[serde(default)]
    pub settings: crate::fetch::Settings,
    /// The parts it is made of, for one that was fetched, by their checksums, the lowest first.
    #[serde(default)]
    pub parts: Vec<String>,
    /// The image it lies over, for one that was made of a box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    /// The layers that box had sealed, for one that was made of a box, the lowest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sealed: Vec<String>,
    /// What those layers hold of the box's home folder is part of it.
    #[serde(default)]
    pub home: bool,
    /// The agent that was installed in it, and what was done to install it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Installed>,
}

/// An agent that was installed in an image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub called: String,
    /// The image it was installed on and every step, as one text: the same text is the same installing.
    pub how: String,
    /// When, in thousandths of a second since 1970, by which the latest is told.
    #[serde(default)]
    pub when: u64,
}

/// Where a part is kept, by the name it has here.
fn part(name: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("parts").join(name))
}

/// What a part is called here: the letters and digits of its checksum, and which way of unpacking it was. One that was
/// unpacked another way before holds something else, and stays for the images that are made of it.
fn part_named(of: &crate::fetch::Part) -> String {
    format!("{}-2", of.named.trim_start_matches("sha256:"))
}

/// What an image says of itself.
pub fn settings(name: &str) -> crate::fetch::Settings {
    let read = |dir: PathBuf| serde_json::from_slice::<Image>(&fs::read(dir.join("image.json")).ok()?).ok();
    at(name).ok().and_then(read).map(|image| image.settings).unwrap_or_default()
}

fn at(name: &str) -> Result<PathBuf, String> {
    store::named("an image", name)?;
    Ok(store::home()?.join("images").join(name))
}

/// An image that is here, by its name.
pub fn found(name: &str) -> Result<Image, String> {
    let read = fs::read(at(name)?.join("image.json")).ok().and_then(|text| serde_json::from_slice(&text).ok());
    read.ok_or_else(|| {
        let there = store::home().map(|home| store::folders(&home.join("images"))).unwrap_or_default();
        match crate::near::of(name, there.iter().map(String::as_str)) {
            Some(near) => format!("no image called {name}; did you mean `{near}`? `cardboard image list` shows them all"),
            None => format!("no image called {name}; `cardboard image list` shows them, `cardboard image pull` fetches one"),
        }
    })
}

/// What a box's system stands on with this image, the lowest first: its parts, or the one folder of its files, or
/// for one that was made of a box, what the image it lies over has and then what the box had sealed.
pub fn layers(name: &str) -> Result<Vec<PathBuf>, String> {
    let image = found(name)?;
    match (&image.over, image.parts.is_empty()) {
        (Some(over), _) => Ok([layers(over)?, of_the_box(&image, "system")?].concat()),
        (None, true) => Ok(vec![at(name)?.join("files")]),
        (None, false) => image.parts.iter().map(|hex| part(hex)).collect(),
    }
}

/// The folders of an image that it opens to everybody. They are looked for once, and written down beside the image.
pub fn opened(name: &str) -> Result<Vec<PathBuf>, String> {
    const MOST: usize = 64;
    let file = at(name)?.join("opened.json");
    if let Some(known) = fs::read(&file).ok().and_then(|text| serde_json::from_slice(&text).ok()) {
        return Ok(known);
    }
    let mut layers = layers(name)?;
    layers.reverse();
    let mut open = crate::changed::open_to_all(&layers);
    open.truncate(MOST);
    let new = file.with_extension(format!("new-{}", std::process::id()));
    let text = serde_json::to_vec(&open).map_err(|e| e.to_string())?;
    let _ = fs::write(&new, text).and_then(|()| fs::rename(&new, &file));
    Ok(open)
}

/// Whether a command begins as a script which, run by root, becomes another user and begins itself again. A box has no other
/// user, so there it would begin again for ever. `layers` are the system it is run in, the highest first.
pub fn begins_again(settings: &crate::fetch::Settings, layers: &[PathBuf]) -> bool {
    const LONGEST: u64 = 1 << 20;
    let whole = crate::changed::Stack::of(layers);
    let path = settings.env.iter().find_map(|pair| pair.strip_prefix("PATH="));
    let path = path.unwrap_or("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    let from = settings.workdir.as_deref().unwrap_or("/");
    let does = |word: &String| {
        let places: Vec<PathBuf> = match word.contains('/') {
            true => vec![Path::new(from).join(word)],
            false => path.split(':').map(|folder| Path::new(folder).join(word)).collect(),
        };
        let file = places.iter().find_map(|place| crate::sandbox::opened::leads_to(&whole, place)?.1);
        let Some(file) = file.filter(|file| file.metadata().is_ok_and(|is| is.len() <= LONGEST)) else { return false };
        let text = String::from_utf8_lossy(&fs::read(file).unwrap_or_default()).replace("\\\n", " ");
        let itself = |line: &str| line.contains("$0") || line.contains("${0}") || line.contains("BASH_SOURCE");
        let turns = |line: &str| {
            ["gosu ", "su-exec ", "setpriv ", "runuser ", "chroot --userspec"].iter().any(|by| line.contains(by))
                && itself(line)
        };
        text.starts_with("#!") && text.contains("id -u") && text.lines().any(turns)
    };
    settings.command.iter().filter(|word| !word.starts_with('-')).any(does)
}

/// The folders in which an image says that its data goes and its commands start, from the top of the system, but for those
/// in which a box has its own.
pub fn named_in_words(name: &str) -> Vec<PathBuf> {
    let settings = settings(name);
    let folders = settings.volumes.iter().chain(&settings.workdir).filter_map(|said| {
        let folder = Path::new(said).strip_prefix("/").ok()?;
        let plain = folder.components().all(|part| matches!(part, std::path::Component::Normal(_)));
        let own = crate::changed::ITS_OWN.iter().any(|own| folder.starts_with(own) || Path::new(own).starts_with(folder));
        (plain && !own && !folder.as_os_str().is_empty()).then(|| folder.to_path_buf())
    });
    folders.collect()
}

/// The folders of an image that are open in a box to a command which is not root, each without those within another: what
/// the image opens to everybody, where it says that its data goes, and where it means its commands to start.
pub fn open_in_a_box(name: &str) -> Result<Vec<crate::sandbox::opened::Open>, String> {
    use crate::sandbox::opened::Open;
    let in_words = named_in_words(name).into_iter().map(|folder| Open { folder, in_words: true });
    let of_everybody = opened(name)?.into_iter().map(|folder| Open { folder, in_words: false });
    let mut all: Vec<Open> = of_everybody.chain(in_words).collect();
    all.sort_by(|one, other| one.folder.cmp(&other.folder).then(other.in_words.cmp(&one.in_words)));
    let mut open: Vec<Open> = vec![];
    for one in all {
        if !open.last().is_some_and(|last| one.folder.starts_with(&last.folder)) {
            open.push(one);
        }
    }
    Ok(open)
}

/// What a box's home folder stands on with this image, the lowest first: nothing, but for one that was made of a
/// box with what its home folder held, which is what the image below has there too.
pub fn home(name: &str) -> Result<Vec<PathBuf>, String> {
    let image = found(name)?;
    match &image.over {
        Some(over) if image.home => Ok([home(over)?, of_the_box(&image, "home")?].concat()),
        _ => Ok(vec![]),
    }
}

/// The folders of the store that an image is made of, without those of the image it lies over.
pub fn made_of(image: &Image) -> Result<Vec<PathBuf>, String> {
    let layers = store::home()?.join("layers");
    let parts = image.parts.iter().map(|hex| part(hex)).collect::<Result<Vec<_>, _>>()?;
    let sealed = image.sealed.iter().map(|id| layers.join(id));
    Ok([at(&image.name)?].into_iter().chain(parts).chain(sealed).collect())
}

/// What the layers of the box that an image was made of hold of one part of a box.
fn of_the_box(image: &Image, part: &str) -> Result<Vec<PathBuf>, String> {
    let layers = store::home()?.join("layers");
    Ok(image.sealed.iter().map(|id| layers.join(id).join(part)).filter(|at| at.is_dir()).collect())
}

/// A name that an image is about to have, held by whoever makes that image: nobody else is given it meanwhile.
pub struct Claimed {
    pub name: String,
    dir: PathBuf,
    _held: fs::File,
}

impl Claimed {
    /// Writes down what the image is, whole or not at all. From then on it is there.
    pub fn is(&self, image: &Image) -> Result<(), String> {
        let text = serde_json::to_vec(image).map_err(|e| e.to_string())?;
        let (new, file) = (self.dir.join("image.json.new"), self.dir.join("image.json"));
        fs::write(&new, text).and_then(|()| fs::rename(&new, &file)).map_err(|e| format!("{}: {e}", file.display()))?;
        opened(&image.name).map(|_| ())
    }
}

/// Claims a name for an image that no image has and nobody is making one under, with an empty folder for it.
pub fn claimed(name: &str) -> Result<Claimed, String> {
    let dir = at(name)?;
    let there = || dir.join("image.json").exists();
    let already = format!("there is an image called {name} already; `cardboard image rm {name}` removes it");
    if there() {
        return Err(already);
    }
    let Some(held) = store::held(&dir)? else {
        return Err(format!("an image called {name} is being taken in at this moment; try again once it is there"));
    };
    if there() {
        return Err(already);
    }
    for left in fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if left.is_dir() { store::remove(&left) } else { drop_file(&left) }
    }
    Ok(Claimed { name: name.to_string(), dir, _held: held })
}

/// Held by whoever creates a box on an image, from when it is known to be there until the box is written down: no
/// image is removed meanwhile.
pub fn standing() -> Result<fs::File, String> {
    locked("images", false)?.ok_or("the images could not be held".to_string())
}

/// The image in which an agent was installed in just this way, the latest where there are several.
pub fn installed(how: &str) -> Result<Option<Image>, String> {
    let same = |image: &Image| image.agent.as_ref().is_some_and(|agent| agent.how == how);
    Ok(all()?.into_iter().filter(same).max_by_key(|image| image.agent.as_ref().map(|agent| agent.when)))
}

/// Removes the images in which an agent was installed in the same way before, and what was installed over those,
/// which is over the later one from now on. Those that a box stands on stay.
pub fn supersedes(agent: &Installed) -> Result<(), String> {
    fn with_what_is_over_it(name: &str, images: &[Image]) {
        for over in images.iter().filter(|image| image.agent.is_some() && image.over.as_deref() == Some(name)) {
            with_what_is_over_it(&over.name, images);
        }
        let _ = remove(name);
    }
    let images = all()?;
    for image in &images {
        if image.agent.as_ref().is_some_and(|other| other.how == agent.how && other.when < agent.when) {
            with_what_is_over_it(&image.name, &images);
        }
    }
    Ok(())
}

/// Whether an image has in it what a box of somebody's held in its home folder, and not only what installing an
/// agent left there.
pub fn of_somebody(name: &str) -> bool {
    found(name).is_ok_and(|image| image.home && (image.agent.is_none() || image.over.is_some_and(|over| of_somebody(&over))))
}

/// Claims a name for an image with this agent.
pub fn claimed_for_agent(called: &str) -> Result<Claimed, String> {
    let plain = |c: char| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' };
    let first: String = format!("agent-{called}").chars().map(plain).take(90).collect();
    let mut names = std::iter::once(first.clone()).chain((2..1000).map(|n| format!("{first}.{n}")));
    names.find_map(|name| claimed(&name).ok()).ok_or(format!("no name could be had for an image: {first} is taken"))
}

/// What is known of an image besides its files: its checksum and what it says of itself, where it was fetched.
type Known = (Option<String>, crate::fetch::Settings);

/// Takes an image in under a name: makes its folder, fills it with `fill`, gives the files their owner's write bit,
/// and writes down what it is.
fn take(name: &str, from: &str, fill: impl FnOnce(&Path) -> Result<Known, String>) -> Result<(), String> {
    let claimed = claimed(name)?;
    let dir = claimed.dir.clone();
    let files = dir.join("files");
    fs::create_dir_all(&files).map_err(|e| format!("{}: {e}", files.display()))?;
    let whole = fill(&files).and_then(|known| {
        writable(&files)?;
        let holds = |name: &str| files.join(name).symlink_metadata().is_ok();
        match holds("usr") || holds("bin") {
            true => Ok(known),
            false => Err("it holds neither `usr` nor `bin`, so it is not the top of a Linux".to_string()),
        }
    });
    let (checksum, settings) = match whole {
        Ok(known) => known,
        Err(e) => {
            store::remove(&dir);
            return Err(format!("{from} was not taken in as {name}: {e}"));
        }
    };
    let made = store::now();
    let (name, from) = (name.to_string(), from.to_string());
    claimed.is(&Image { name, from, made, checksum, settings, ..Image::default() })
}

/// Takes an image in from a folder, or from an archive, or from an archive on standard input (`-`).
pub fn add(name: &str, from: &str) -> Result<(), String> {
    take(name, from, |files| {
        if Path::new(from).is_dir() {
            let o = Command::new("cp").args(["-a", "--reflink=auto", "--"]).arg(format!("{from}/.")).arg(files).output();
            o.map_err(|e| format!("cp: {e}")).and_then(|o| said(&o, "copying the folder"))?;
        } else {
            let archive: Stdio = match from {
                "-" => Stdio::inherit(),
                file => fs::File::open(file).map_err(|e| format!("{file}: {e}"))?.into(),
            };
            let o = within(files)?
                .args(unpack())
                .args(["-f", "-"])
                .stdin(archive)
                .output()
                .map_err(|e| format!("bwrap: {e}"))?;
            said(&o, "unpacking")?;
        }
        Ok((None, Default::default()))
    })
}

/// Writes an image out as one archive of a whole Linux, as `docker export` does: to a file, whole or not at all, or to
/// standard output for `-`. The kernel lays its parts together and `tar` reads them, in a sandbox with nothing else.
pub fn save(name: &str, to: &str) -> Result<(), String> {
    let _standing = standing()?;
    let layers = layers(name)?;
    let mut c = Command::new(&sandbox::maker()?.program);
    c.args([
        "--cap-add",
        "CAP_DAC_READ_SEARCH",
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
    ]);
    c.args(["--tmpfs", "/tmp", "--dir", "/tmp/image"]);
    match &layers[..] {
        [one] => c.arg("--ro-bind").arg(one).arg("/tmp/image"),
        several => {
            for layer in several {
                c.arg("--overlay-src").arg(layer);
            }
            c.args(["--ro-overlay", "/tmp/image"])
        }
    };
    c.args(["--", "tar", "-c", "--owner=0", "--group=0", "--numeric-owner", "-C", "/tmp/image", "."]);
    let place = fs::canonicalize(to).unwrap_or(PathBuf::from(to));
    let straight = to == "-" || place.metadata().is_ok_and(|is| !is.is_file());
    let new = PathBuf::from(format!("{}.{}", place.display(), std::process::id()));
    let during = |e: std::io::Error| format!("{to}: {e}");
    let out: Stdio = match (to, straight) {
        ("-", _) => Stdio::inherit(),
        (_, true) => fs::OpenOptions::new().write(true).open(&place).map_err(during)?.into(),
        _ => fs::File::create(&new).map_err(during)?.into(),
    };
    c.env("LC_ALL", "C").stdin(Stdio::null()).stdout(out).stderr(Stdio::piped());
    let written = c.output().map_err(|e| format!("bwrap: {e}")).and_then(|o| {
        let said = String::from_utf8_lossy(&o.stderr);
        let why = said.lines().find(|line| !line.ends_with("socket ignored")).unwrap_or("it failed");
        match crate::changed::closed(&layers, true).filter(|_| why.contains("Permission denied")) {
            _ if o.status.success() => Ok(()),
            Some((top, at)) => Err(crate::changed::open_it(&top, &at)),
            None => Err(format!("writing the image out: {}", crate::record::safe(why))),
        }
    });
    if straight {
        return written;
    }
    written.and_then(|()| fs::rename(&new, &place).map_err(during)).inspect_err(|_| drop_file(&new))
}

/// Sends an image to a registry, as one part that holds all of it and with what it says of itself. Gives its checksum
/// there.
pub fn ship(name: &str, to: &crate::fetch::Reference) -> Result<String, String> {
    if to.version.starts_with("sha256:") {
        return Err("an image is sent under a tag, and its checksum is what comes of it: write HOST/PATH:TAG".into());
    }
    let settings = found(name)?.settings;
    clear_rooms()?;
    let room =
        Room(store::home()?.join(format!("{SENDING}{}", crate::kept::hash((name, store::now(), std::process::id())))));
    let _held = store::held(&room.0)?.ok_or("somebody holds the folder it is made ready in: send it again")?;
    let during = |e: std::io::Error| format!("{}: {e}", room.0.display());
    let (whole, packed) = (room.0.join("whole"), room.0.join("packed"));
    save(name, &whole.display().to_string())?;
    let unpacked = crate::fetch::checksum(&whole)?;
    let gzip = Command::new("gzip")
        .args(["-n", "-1", "-c"])
        .stdin(fs::File::open(&whole).map_err(during)?)
        .stdout(fs::File::create(&packed).map_err(during)?)
        .stderr(Stdio::null())
        .status();
    let (part, ending) = if gzip.is_ok_and(|ended| ended.success()) { (packed, "+gzip") } else { (whole, "") };
    let machine = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let named =
        |all: Vec<String>| -> serde_json::Map<_, _> { all.into_iter().map(|one| (one, serde_json::json!({}))).collect() };
    let config = serde_json::json!({
        "architecture": machine, "os": "linux",
        "config": {"Env": settings.env, "Cmd": settings.command, "WorkingDir": settings.workdir.unwrap_or_default(),
            "User": settings.user.unwrap_or_default(), "Volumes": named(settings.volumes),
            "ExposedPorts": named(settings.ports)},
        "rootfs": {"type": "layers", "diff_ids": [unpacked]},
        "history": [{"created_by": "cardboard image ship"}],
    });
    let said = room.0.join("config");
    fs::write(&said, config.to_string()).map_err(during)?;
    let one = |file: &Path, kind: String| -> Result<serde_json::Value, String> {
        let size = file.metadata().map_err(during)?.len();
        Ok(serde_json::json!({"mediaType": kind, "digest": crate::fetch::checksum(file)?, "size": size}))
    };
    let part_is = one(&part, format!("application/vnd.oci.image.layer.v1.tar{ending}"))?;
    let config_is = one(&said, "application/vnd.oci.image.config.v1+json".into())?;
    const KIND: &str = "application/vnd.oci.image.manifest.v1+json";
    let list = serde_json::json!({"schemaVersion": 2, "mediaType": KIND, "config": config_is, "layers": [part_is]});
    let listed = room.0.join("list");
    fs::write(&listed, list.to_string()).map_err(during)?;
    let mut sending = crate::fetch::Sending::to(to, &room.0);
    for (file, is) in [(&part, &part_is), (&said, &config_is)] {
        sending.part(file, is["digest"].as_str().unwrap_or_default())?;
    }
    sending.list(&listed, KIND)?;
    crate::fetch::checksum(&listed)
}

/// How the folder is called in which an image is made ready to be sent, before a name of its own: whoever sends holds it.
const SENDING: &str = ".sending-";

/// Clears away such folders that nobody holds.
fn clear_rooms() -> Result<(), String> {
    for left in fs::read_dir(store::home()?).into_iter().flatten().flatten() {
        let ours = left.file_name().to_string_lossy().starts_with(SENDING);
        if ours && fs::File::open(left.path()).is_ok_and(|folder| store::taken(&folder)) {
            store::remove(&left.path());
        }
    }
    Ok(())
}

/// A folder that is gone when this is.
struct Room(PathBuf);

impl Drop for Room {
    fn drop(&mut self) {
        store::remove(&self.0);
    }
}

/// How much of an image has come, for whoever waits for it at a terminal.
struct Comes {
    bytes: std::sync::atomic::AtomicU64,
    of: u64,
}

impl Comes {
    /// Nothing yet, of the parts that are not here.
    fn none_of(parts: &[crate::fetch::Part]) -> Comes {
        let missing = parts.iter().filter(|of| !part(&part_named(of)).is_ok_and(|kept| kept.is_dir()));
        Comes { bytes: Default::default(), of: missing.map(|part| part.bytes).sum() }
    }

    /// What is said of it: how much there is, and once that is all, that it is being laid out.
    fn said(&self) -> String {
        let (came, mb) = (self.bytes.load(std::sync::atomic::Ordering::Relaxed), |bytes: u64| bytes.div_ceil(1_000_000));
        match came < self.of {
            true => format!("{} of {} MB", mb(came), mb(self.of)),
            false => format!("{} MB, unpacking", mb(self.of)),
        }
    }

    /// Says it again and again in one line of a terminal, until `over`, and takes the line away.
    fn shows(&self, over: &std::sync::mpsc::Receiver<()>) {
        const EACH: std::time::Duration = std::time::Duration::from_millis(250);
        // SAFETY: asks about an open file.
        if self.of == 0 || unsafe { libc::isatty(2) } != 1 {
            return;
        }
        let mut shown = false;
        while over.recv_timeout(EACH) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprint!("\r\x1b[K{}", self.said());
            shown = true;
        }
        if shown {
            eprint!("\r\x1b[K");
        }
    }
}

/// Hands on what is written, and counts it.
struct Counts<'a, W>(W, &'a Comes);

impl<W: std::io::Write> std::io::Write for Counts<'_, W> {
    fn write(&mut self, some: &[u8]) -> std::io::Result<usize> {
        let n = self.0.write(some)?;
        self.1.bytes.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// Fetches an image by its name from its registry, and nothing of it where it is to be signed by a key and is not.
pub fn pull(
    name: &str,
    reference: &crate::fetch::Reference,
    as_given: &str,
    signed_by: Option<&crate::signed::Key>,
) -> Result<(), String> {
    let claimed = claimed(name)?;
    let dir = claimed.dir.clone();
    let fetching = locked("parts", false)?;
    let taken = crate::fetch::listed(reference, &dir, signed_by).and_then(|mut listed| {
        listed.parts = once(std::mem::take(&mut listed.parts));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let wrong = std::sync::Mutex::new(None::<String>);
        let comes = Comes::none_of(&listed.parts);
        let settings = std::thread::scope(|all| {
            let (done, over) = std::sync::mpsc::channel::<()>();
            for _ in 0..listed.parts.len().min(6) {
                let (listed, next, wrong, comes, done) = (&listed, &next, &wrong, &comes, done.clone());
                all.spawn(move || {
                    while let Some(part) = listed.parts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        if let Err(e) = take_part(listed, part, comes) {
                            wrong.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e);
                        }
                    }
                    std::mem::drop(done);
                });
            }
            std::mem::drop(done);
            all.spawn(|| comes.shows(&{ over }));
            listed.settings()
        })?;
        if let Some(e) = wrong.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return Err(e);
        }
        let parts: Vec<String> = listed.parts.iter().map(part_named).collect();
        let holds =
            |name: &str| parts.iter().any(|hex| part(hex).is_ok_and(|kept| kept.join(name).symlink_metadata().is_ok()));
        if !holds("usr") && !holds("bin") && settings.command.is_empty() {
            return Err("it holds neither `usr` nor `bin`, so it is not the top of a Linux".to_string());
        }
        Ok(Image {
            name: name.to_string(),
            from: as_given.to_string(),
            made: store::now(),
            checksum: Some(listed.checksum.clone()),
            signed_by: signed_by.map(|key| key.sum.clone()),
            settings,
            parts,
            ..Image::default()
        })
    });
    let image = match taken {
        Ok(image) => image,
        Err(e) => {
            store::remove(&dir);
            std::mem::drop(fetching);
            let _ = sweep();
            return Err(format!("{as_given} was not taken in as {name}: {e}"));
        }
    };
    claimed.is(&image)
}

/// Each part once.
fn once(parts: Vec<crate::fetch::Part>) -> Vec<crate::fetch::Part> {
    let last = |n: usize, named: &str| !parts[n + 1..].iter().any(|later| later.named == named);
    parts.iter().enumerate().filter(|(n, part)| last(*n, &part.named)).map(|(_, part)| part.clone()).collect()
}

/// The lock on the parts, or on the images, in the store: shared and waited for, or alone where nobody holds it.
fn locked(of: &str, alone: bool) -> Result<Option<fs::File>, String> {
    use std::os::fd::AsRawFd;
    let parts = store::home()?.join(of);
    fs::create_dir_all(&parts).map_err(|e| format!("{}: {e}", parts.display()))?;
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(parts.join(".lock"));
    let lock = lock.map_err(|e| format!("{}: {e}", parts.display()))?;
    let how = if alone { libc::LOCK_EX | libc::LOCK_NB } else { libc::LOCK_SH };
    // SAFETY: a file that is open.
    match unsafe { libc::flock(lock.as_raw_fd(), how) } {
        0 => Ok(Some(lock)),
        _ if alone => Ok(None),
        _ => Err(format!("{}: {}", parts.display(), std::io::Error::last_os_error())),
    }
}

/// Clears away the parts that no image is made of, and what a fetching that did not end left behind.
fn sweep() -> Result<(), String> {
    clear_rooms()?;
    let Some(_alone) = locked("parts", true)? else { return Ok(()) };
    let known: Vec<String> = all()?.into_iter().flat_map(|image| image.parts).collect();
    let parts = store::home()?.join("parts");
    for entry in fs::read_dir(&parts).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let at = entry.path();
        match name.as_str() {
            ".lock" => {}
            _ if known.contains(&name) => {}
            _ if name.starts_with('.') && !at.is_dir() => drop_file(&at),
            _ if name.starts_with('.') => store::remove(&at),
            _ => {
                let gone = parts.join(format!(".gone-{name}"));
                if fs::rename(&at, &gone).is_ok() {
                    store::remove(&gone);
                }
            }
        }
    }
    Ok(())
}

fn drop_file(at: &Path) {
    let _ = fs::remove_file(at);
}

/// Takes one part of an image into the store, unless it is there: streamed from the registry into a `tar` that
/// stands in a sandbox which can write to the part's folder alone, held against its checksum as it goes by.
fn take_part(listed: &crate::fetch::Listed, of: &crate::fetch::Part, comes: &Comes) -> Result<(), String> {
    let hex = part_named(of);
    let kept = part(&hex)?;
    if kept.is_dir() {
        return Ok(());
    }
    let store = kept.parent().ok_or("the store has no place for parts")?.to_path_buf();
    let new = store.join(format!(".new-{hex}-{}", std::process::id()));
    store::remove(&new);
    fs::create_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
    let unpacked = (|| {
        let complaints = store.join(format!(".said-{hex}-{}", std::process::id()));
        let said = fs::File::create(&complaints).map_err(|e| format!("{}: {e}", complaints.display()))?;
        let mut tar = within(&new)?;
        tar.args(unpack());
        match of.packed {
            crate::fetch::Packed::Gzip => tar.arg("-z"),
            crate::fetch::Packed::Zstd => tar.arg("--zstd"),
            crate::fetch::Packed::Plain => &mut tar,
        };
        tar.args(["-f", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(said);
        let mut tar = tar.spawn().map_err(|e| format!("bwrap: {e}"))?;
        let mut feed = Counts(tar.stdin.take().ok_or("tar takes nothing in")?, comes);
        let streamed = listed.stream(&of.named, &mut feed);
        std::mem::drop(feed);
        let ended = tar.wait().map_err(|e| format!("tar: {e}"))?;
        let complained = fs::read_to_string(&complaints).unwrap_or_default();
        let _ = fs::remove_file(&complaints);
        let complaint = complained.lines().last().unwrap_or("tar failed");
        streamed.map_err(|e| if ended.success() { e } else { format!("{e}: {complaint}") })?;
        if !ended.success() {
            return Err(format!("unpacking a part of the image: {complaint}"));
        }
        writable(&new)?;
        deletions(&new).map_err(|e| format!("a part of the image: {e}"))
    })();
    if let Err(e) = unpacked {
        store::remove(&new);
        return Err(e);
    }
    if fs::rename(&new, &kept).is_err() {
        store::remove(&new);
        if !kept.is_dir() {
            return Err(format!("{} could not be put in its place", kept.display()));
        }
    }
    Ok(())
}

/// Turns what a part says it deletes into what an overlay reads.
fn deletions(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = |at: &Path| std::ffi::CString::new(at.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let anew = |at: &Path| -> std::io::Result<()> {
        let at = path(at)?;
        // SAFETY: two strings that end in a zero and one byte, all of which live through the call.
        match unsafe { libc::lsetxattr(at.as_ptr(), c"user.overlay.opaque".as_ptr(), c"y".as_ptr().cast(), 1, 0) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    };
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (at, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type()?;
        let Some(deleted) = name.as_bytes().strip_prefix(b".wh.") else {
            if kind.is_dir() {
                deletions(&at)?;
            }
            continue;
        };
        fs::remove_file(&at)?;
        if deleted == b".wh..opq" {
            anew(folder)?;
            continue;
        }
        let gone = folder.join(std::ffi::OsStr::from_bytes(deleted));
        match gone.symlink_metadata() {
            Ok(is) if is.is_dir() => anew(&gone)?,
            Ok(_) => {}
            Err(_) => {
                let gone = path(&gone)?;
                // SAFETY: a string that ends in a zero.
                if unsafe { libc::mknod(gone.as_ptr(), libc::S_IFCHR, 0) } != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
        }
    }
    Ok(())
}

fn said(o: &std::process::Output, what: &str) -> Result<(), String> {
    match o.status.success() {
        true => Ok(()),
        false => {
            let said = String::from_utf8_lossy(&o.stderr);
            let last = said.lines().rev().find(|line| !line.contains("Exiting with failure status")).unwrap_or("it failed");
            Err(format!("{what}: {last}"))
        }
    }
}

/// The owner's write bit on everything and folders that are searched. What would run as its owner or its group does
/// not: out here that is this user, and not whoever the image means.
fn writable(files: &Path) -> Result<(), String> {
    let o = Command::new("chmod").args(["-R", "u+rwX,ug-s", "--"]).arg(files).output().map_err(|e| format!("chmod: {e}"))?;
    said(&o, "giving the files their owner's write bit")
}

/// How an archive of a whole Linux is unpacked into the folder a command stands in.
const UNPACK: [&str; 7] = ["tar", "-x", "--no-same-owner", "-p", "--exclude=dev/*", "--exclude=./dev/*", "--exclude=/dev/*"];

/// The same, where the patterns are of the archive's top alone: GNU's `tar` holds them against every folder unless
/// it is told so, and another one does not know the word.
fn unpack() -> Vec<&'static str> {
    static GNU: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let gnu = GNU.get_or_init(|| {
        let says = Command::new("tar").arg("--version").stdin(Stdio::null()).output();
        says.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("GNU"))
    });
    let mut words = UNPACK.to_vec();
    if *gnu {
        words.insert(2, "--anchored");
    }
    words
}

/// A command in a sandbox that can write to the one folder and to nothing else, with no network, standing in that
/// folder: an archive from somewhere else can name paths that lead out of the folder it is unpacked into.
fn within(files: &Path) -> Result<Command, String> {
    let maker = sandbox::maker()?;
    let mut c = Command::new(&maker.program);
    c.args(["--unshare-all", "--die-with-parent", "--new-session", "--ro-bind", "/", "/", "--dev", "/dev"]);
    c.arg("--bind").arg(files).arg(files).arg("--chdir").arg(files).arg("--");
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(c)
}

/// The images that are whole, by name.
pub fn all() -> Result<Vec<Image>, String> {
    let dir = store::home()?.join("images");
    let read = |name: &String| serde_json::from_slice::<Image>(&fs::read(dir.join(name).join("image.json")).ok()?).ok();
    Ok(store::folders(&dir).iter().filter_map(read).collect())
}

/// Removes an image that no box and no other image stands on, and the parts and layers that nothing else is made of.
pub fn remove(name: &str) -> Result<(), String> {
    found(name)?;
    let Some(_alone) = locked("images", true)? else {
        return Err("a box is being created on an image or an image is written out at this moment, so none was removed; try again after it".into());
    };
    let boxes = crate::boxes::all()?.into_iter().filter(|b| b.made.image.as_deref() == Some(name)).map(|b| b.name);
    let images = all()?.into_iter().filter(|image| image.over.as_deref() == Some(name)).map(|image| image.name);
    for (one, on_it) in [("box", boxes.collect::<Vec<_>>()), ("image", images.collect())] {
        if !on_it.is_empty() {
            let stand = if on_it.len() == 1 { "stands" } else { "stand" };
            let count = crate::count::of(on_it.len(), one);
            return Err(format!("{count} {stand} on the image {name}: {}; drop them first", on_it.join(", ")));
        }
    }
    let dir = at(name)?;
    let Some(_held) = store::held(&dir)? else {
        return Err(format!("{name} is being removed already"));
    };
    store::remove(&dir);
    sweep()?;
    crate::boxes::clear_layers()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{Packed, Part};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    #[test]
    fn what_has_come_of_an_image_is_told_in_megabytes() {
        let comes = Comes { bytes: 0.into(), of: 48_300_000 };
        assert_eq!(comes.said(), "0 of 49 MB");
        std::io::Write::write_all(&mut Counts(std::io::sink(), &comes), &[0; 1_500_000]).unwrap();
        assert_eq!(comes.said(), "2 of 49 MB");
        comes.bytes.store(48_300_000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(comes.said(), "49 MB, unpacking");
    }

    #[test]
    fn a_part_named_twice_is_kept_where_it_is_named_last() {
        let part = |named: &str| Part { named: named.to_string(), packed: Packed::Gzip, bytes: 1 };
        let names = |parts: Vec<Part>| parts.into_iter().map(|part| part.named).collect::<Vec<_>>();
        assert_eq!(
            names(once(vec![part("a"), part("empty"), part("b"), part("empty"), part("c")])),
            ["a", "b", "empty", "c"]
        );
        assert_eq!(names(once(vec![part("a"), part("b")])), ["a", "b"]);
    }

    #[test]
    fn what_a_part_deletes_becomes_what_an_overlay_reads() {
        let dir = std::env::temp_dir().join(format!("cardboard-deletions-{}", std::process::id()));
        store::remove(&dir);
        for folder in ["etc", "anew", "again", "led"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["etc/.wh.old", "etc/stays", "anew/.wh..wh..opq", "anew/own", ".wh.again", "again/own", "led/.wh.x"] {
            fs::write(dir.join(file), "").unwrap();
        }
        std::os::unix::fs::symlink("led", dir.join("link")).unwrap();
        deletions(&dir).unwrap();

        let noted = |folder: &str| {
            let at = std::ffi::CString::new(dir.join(folder).to_str().unwrap()).unwrap();
            let mut value = [0u8; 4];
            // SAFETY: two strings that end in a zero and four bytes to write to.
            let n = unsafe { libc::lgetxattr(at.as_ptr(), c"user.overlay.opaque".as_ptr(), value.as_mut_ptr().cast(), 4) };
            n == 1 && value[0] == b'y'
        };
        let old = dir.join("etc/old").symlink_metadata().unwrap();
        assert!(old.file_type().is_char_device() && old.rdev() == 0, "a deleted file is a device numbered 0, 0");
        assert!(!dir.join("etc/.wh.old").exists() && dir.join("etc/stays").is_file());
        assert!(noted("anew") && !dir.join("anew/.wh..wh..opq").exists() && dir.join("anew/own").is_file());
        assert!(noted("again") && !dir.join(".wh.again").exists() && dir.join("again/own").is_file());
        assert!(!noted("etc") && !noted("led"));
        assert!(dir.join("led/x").symlink_metadata().unwrap().file_type().is_char_device());
        store::remove(&dir);
    }
}

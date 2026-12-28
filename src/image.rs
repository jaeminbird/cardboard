//! Images: the files of a Linux, kept once and only read, for every box that stands on them. One is fetched by its
//! name from a registry, or taken in from a folder or from an archive of one, such as `docker export` writes.
//!
//! An image from a registry is made of parts that lie one over the other. Each part is kept by itself, in a folder
//! named by its checksum, and a box stands on the parts as they are: nothing is merged. So all the parts are
//! fetched and unpacked at the same time, and two images that share a part share it on disk.
//!
//! What is taken in is given its owner's write bit. A box's root writes into folders like `/usr/bin`, which some
//! systems give no write bit at all: real root writes there by a right that a user's sandbox does not have over
//! this machine's files, and the owner's bit is what stands in for it.

use crate::sandbox;
use crate::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Serialize, Deserialize)]
pub struct Image {
    pub name: String,
    /// Where it was taken from, as it was given.
    pub from: String,
    pub made: String,
    /// The checksum of what the registry said it is made of, for one that was fetched.
    #[serde(default)]
    pub checksum: Option<String>,
    /// What the image says of itself, for one that was fetched: a folder or an archive says nothing.
    #[serde(default)]
    pub settings: crate::fetch::Settings,
    /// The parts it is made of, for one that was fetched, by their checksums, the lowest first. One that was taken
    /// in from a folder or an archive has none, and has its files in a folder of its own.
    #[serde(default)]
    pub parts: Vec<String>,
}

/// Where a part is kept, by the letters and digits of its checksum.
fn part(hex: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("parts").join(hex))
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

/// What a box's system stands on with this image: its parts, the lowest first, or the one folder of its files.
pub fn layers(name: &str) -> Result<Vec<PathBuf>, String> {
    let dir = at(name)?;
    let read = fs::read(dir.join("image.json")).ok().and_then(|text| serde_json::from_slice::<Image>(&text).ok());
    let Some(image) = read else {
        return Err(format!(
            "no image called {name}; `cardboard image list` shows them, `cardboard image pull` fetches one"
        ));
    };
    match image.parts.is_empty() {
        true => Ok(vec![dir.join("files")]),
        false => image.parts.iter().map(|hex| part(hex)).collect(),
    }
}

/// What is known of an image besides its files: its checksum and what it says of itself, where it was fetched.
type Known = (Option<String>, crate::fetch::Settings);

/// Takes an image in under a name: makes its folder, fills it with `fill`, gives the files their owner's write bit,
/// and writes down what it is. Nothing is left of one that was not taken in whole.
fn take(name: &str, from: &str, fill: impl FnOnce(&Path) -> Result<Known, String>) -> Result<(), String> {
    let dir = at(name)?;
    if dir.join("image.json").exists() {
        return Err(format!("there is an image called {name} already; `cardboard image drop {name}` removes it"));
    }
    // Left by a taking in that did not end.
    store::remove(&dir);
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
    let image = Image { name: name.to_string(), from: from.to_string(), made, checksum, settings, parts: vec![] };
    let text = serde_json::to_vec(&image).map_err(|e| e.to_string())?;
    // Written last: an image without it was never whole.
    fs::write(dir.join("image.json"), text).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Takes an image in from a folder, or from an archive, or from an archive on standard input (`-`).
pub fn add(name: &str, from: &str) -> Result<(), String> {
    take(name, from, |files| {
        if Path::new(from).is_dir() {
            // `/.` so that the folder's entries land in `files`, hidden ones too.
            let o = Command::new("cp").args(["-a", "--reflink=auto", "--"]).arg(format!("{from}/.")).arg(files).output();
            o.map_err(|e| format!("cp: {e}")).and_then(|o| said(&o, "copying the folder"))?;
        } else {
            let archive: Stdio = match from {
                "-" => Stdio::inherit(),
                file => fs::File::open(file).map_err(|e| format!("{file}: {e}"))?.into(),
            };
            let o =
                within(files)?.args(UNPACK).args(["-f", "-"]).stdin(archive).output().map_err(|e| format!("bwrap: {e}"))?;
            said(&o, "unpacking")?;
        }
        Ok((None, Default::default()))
    })
}

/// Fetches an image by its name from its registry. Every part that is not here yet is fetched and unpacked, all of
/// them at the same time, and the image is written down as the list of its parts.
pub fn pull(name: &str, reference: &crate::fetch::Reference, as_given: &str) -> Result<(), String> {
    let dir = at(name)?;
    if dir.join("image.json").exists() {
        return Err(format!("there is an image called {name} already; `cardboard image drop {name}` removes it"));
    }
    // Left by a taking in that did not end.
    store::remove(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Held until the image is written down, so that nobody clears its parts away as ones no image is made of.
    let fetching = parts_locked(false)?;
    let taken = crate::fetch::listed(reference, &dir).and_then(|mut listed| {
        listed.parts = once(std::mem::take(&mut listed.parts));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let wrong = std::sync::Mutex::new(None::<String>);
        let settings = std::thread::scope(|all| {
            // No more at once than six: each is a connection, a sandbox and an unpacking.
            for _ in 0..listed.parts.len().min(6) {
                all.spawn(|| {
                    while let Some(part) = listed.parts.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                        if let Err(e) = take_part(&listed, part) {
                            wrong.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e);
                        }
                    }
                });
            }
            listed.settings()
        })?;
        if let Some(e) = wrong.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return Err(e);
        }
        let parts: Vec<String> = listed.parts.iter().map(|p| p.named.trim_start_matches("sha256:").to_string()).collect();
        let holds =
            |name: &str| parts.iter().any(|hex| part(hex).is_ok_and(|kept| kept.join(name).symlink_metadata().is_ok()));
        if !holds("usr") && !holds("bin") {
            return Err("it holds neither `usr` nor `bin`, so it is not the top of a Linux".to_string());
        }
        Ok(Image {
            name: name.to_string(),
            from: as_given.to_string(),
            made: store::now(),
            checksum: Some(listed.checksum.clone()),
            settings,
            parts,
        })
    });
    let image = match taken {
        Ok(image) => image,
        Err(e) => {
            store::remove(&dir);
            // The parts that did come are ones no image is made of.
            std::mem::drop(fetching);
            let _ = sweep();
            return Err(format!("{as_given} was not taken in as {name}: {e}"));
        }
    };
    let text = serde_json::to_vec(&image).map_err(|e| e.to_string())?;
    // Written last: an image without it was never whole.
    fs::write(dir.join("image.json"), text).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Each part once. An image may name the same part more than once, and an overlay takes no folder twice. The last
/// place a part is named at is the one that is kept: laid there, it brings again all that it brought before.
fn once(parts: Vec<crate::fetch::Part>) -> Vec<crate::fetch::Part> {
    let last = |n: usize, named: &str| !parts[n + 1..].iter().any(|later| later.named == named);
    parts.iter().enumerate().filter(|(n, part)| last(*n, &part.named)).map(|(_, part)| part.clone()).collect()
}

/// The lock on the parts in the store. Whoever fetches an image holds it together with others who fetch. Whoever
/// clears parts away holds it alone and does not wait for it: `None` says that somebody is fetching.
fn parts_locked(alone: bool) -> Result<Option<fs::File>, String> {
    use std::os::fd::AsRawFd;
    let parts = store::home()?.join("parts");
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

/// Clears away the parts that no image is made of, and what a fetching that did not end left behind. While somebody
/// fetches, nothing is cleared: the next time will do.
fn sweep() -> Result<(), String> {
    let Some(_alone) = parts_locked(true)? else { return Ok(()) };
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
                // Out of sight by a rename first, so that a part is there whole or not at all.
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
/// stands in a sandbox which can write to the part's folder alone, held against its checksum as it goes by. The
/// folder gets its name only once all of it is there and right.
fn take_part(listed: &crate::fetch::Listed, of: &crate::fetch::Part) -> Result<(), String> {
    let hex = of.named.trim_start_matches("sha256:");
    let kept = part(hex)?;
    if kept.is_dir() {
        return Ok(());
    }
    let store = kept.parent().ok_or("the store has no place for parts")?.to_path_buf();
    let new = store.join(format!(".new-{hex}-{}", std::process::id()));
    store::remove(&new);
    fs::create_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
    let unpacked = (|| {
        // What tar complains of goes to a file: it is not read while tar is fed, and a pipe would fill up.
        let complaints = store.join(format!(".said-{hex}-{}", std::process::id()));
        let said = fs::File::create(&complaints).map_err(|e| format!("{}: {e}", complaints.display()))?;
        let mut tar = within(&new)?;
        tar.args(["tar", "-x", "--no-same-owner", "--exclude=dev/*", "--exclude=./dev/*"]);
        match of.packed {
            crate::fetch::Packed::Gzip => tar.arg("-z"),
            crate::fetch::Packed::Zstd => tar.arg("--zstd"),
            crate::fetch::Packed::Plain => &mut tar,
        };
        tar.args(["-f", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(said);
        let mut tar = tar.spawn().map_err(|e| format!("bwrap: {e}"))?;
        let mut feed = tar.stdin.take().ok_or("tar takes nothing in")?;
        let streamed = listed.stream(&of.named, &mut feed);
        std::mem::drop(feed);
        let ended = tar.wait().map_err(|e| format!("tar: {e}"))?;
        let complained = fs::read_to_string(&complaints).unwrap_or_default();
        let _ = fs::remove_file(&complaints);
        let complaint = complained.lines().last().unwrap_or("tar failed");
        // Where tar gave up, the part was not sent to its end, and tar knows why.
        streamed.map_err(|e| if ended.success() { e } else { format!("{e}: {complaint}") })?;
        if !ended.success() {
            return Err(format!("unpacking a part of the image: {complaint}"));
        }
        // Folders come without their owner's write bit, and what a part deletes is written into them.
        writable(&new)?;
        deletions(&new).map_err(|e| format!("a part of the image: {e}"))
    })();
    if let Err(e) = unpacked {
        store::remove(&new);
        return Err(e);
    }
    // Under its name at once and whole. Another fetching may have put the same part there meanwhile.
    if fs::rename(&new, &kept).is_err() {
        store::remove(&new);
        if !kept.is_dir() {
            return Err(format!("{} could not be put in its place", kept.display()));
        }
    }
    Ok(())
}

/// Turns what a part says it deletes into what an overlay reads. A part names a deleted file by a file called
/// `.wh.NAME` beside it, and a folder that starts anew by a file called `.wh..wh..opq` in it. An overlay wants a
/// device numbered 0, 0 in the deleted file's place, and a note on the folder. An ordinary user may make both.
///
/// Only real folders are walked, so nothing is made or noted where a link in the part leads.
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
            // The part deletes what lay below and brings its own in the same place. Its own file is what shows. Its
            // own folder would be joined with the one below, so it is noted as starting anew.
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
        false => Err(format!("{what}: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("it failed"))),
    }
}

/// The owner's write bit on everything, folders that are searched, and nothing taken from anybody.
fn writable(files: &Path) -> Result<(), String> {
    let o = Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(files).output().map_err(|e| format!("chmod: {e}"))?;
    said(&o, "giving the files their owner's write bit")
}

/// How an archive of a whole Linux is unpacked into the folder a command stands in. Device files are not for an
/// ordinary user to make, and a box makes its own /dev.
const UNPACK: [&str; 5] = ["tar", "-x", "--no-same-owner", "--exclude=dev/*", "--exclude=./dev/*"];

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

/// Removes an image that no box stands on, and the parts that no other image is made of.
pub fn drop(name: &str) -> Result<(), String> {
    layers(name)?;
    let on_it: Vec<String> =
        crate::boxes::all()?.into_iter().filter(|b| b.made.image.as_deref() == Some(name)).map(|b| b.name).collect();
    if !on_it.is_empty() {
        let stand = if on_it.len() == 1 { "1 box stands".to_string() } else { format!("{} boxes stand", on_it.len()) };
        return Err(format!("{stand} on the image {name}: {}; drop them first", on_it.join(", ")));
    }
    store::remove(&at(name)?);
    sweep()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::{Packed, Part};
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    #[test]
    fn a_part_named_twice_is_kept_where_it_is_named_last() {
        let part = |named: &str| Part { named: named.to_string(), packed: Packed::Gzip };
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
        // A link in the part is not walked into: what lies where it leads is left as it is.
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
        // Deleted and brought again by the same part: the folder is the part's own and starts anew.
        assert!(noted("again") && !dir.join(".wh.again").exists() && dir.join("again/own").is_file());
        assert!(!noted("etc") && !noted("led"));
        assert!(dir.join("led/x").symlink_metadata().unwrap().file_type().is_char_device());
        store::remove(&dir);
    }
}

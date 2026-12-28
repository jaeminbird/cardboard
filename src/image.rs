//! Images: the files of a Linux, kept once and only read, for every box that stands on them. One is fetched by its
//! name from a registry, or taken in from a folder or from an archive of one, such as `docker export` writes.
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

/// The files of an image: the bottom layer of a box's system.
pub fn files(name: &str) -> Result<PathBuf, String> {
    let dir = at(name)?;
    match dir.join("image.json").exists() {
        true => Ok(dir.join("files")),
        false => {
            Err(format!("no image called {name}; `cardboard image list` shows them, `cardboard image add` takes one in"))
        }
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
    let image = Image { name: name.to_string(), from: from.to_string(), made: store::now(), checksum, settings };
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

/// Fetches an image by its name from its registry and takes it in. Its parts are laid one over the other in the
/// order the registry names them, each after what it deletes of the ones below has been deleted.
pub fn pull(name: &str, reference: &crate::fetch::Reference, as_given: &str) -> Result<(), String> {
    take(name, as_given, |files| {
        let parts = files.with_file_name("parts");
        let fetched = crate::fetch::parts(reference, &parts).and_then(|fetched| {
            for (n, layer) in fetched.parts.iter().enumerate() {
                lay(layer, files, n == 0, n + 1 == fetched.parts.len())?;
            }
            Ok((Some(fetched.checksum), fetched.settings))
        });
        store::remove(&parts);
        fetched
    })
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

/// How an archive is unpacked into the folder a command stands in. Device files are not for an ordinary user to make,
/// and a box makes its own /dev. What a layer deletes of the layers below it is written as files of this name.
const UNPACK: [&str; 6] = ["tar", "-x", "--no-same-owner", "--exclude=dev/*", "--exclude=./dev/*", "--exclude=.wh.*"];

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

/// Lays one part of an image over what is there. A part says what it deletes of the parts below by files named
/// `.wh.NAME`, and that a folder starts empty by a file named `.wh..wh..opq` in it.
///
/// The first part has nothing below it to delete, so it is not read through for that. After the last, the write bit
/// is given once for the whole image.
fn lay(part: &Path, files: &Path, first: bool, last: bool) -> Result<(), String> {
    let listed = match first {
        true => String::new(),
        false => {
            let o = within(files)?.args(["tar", "-t", "-f"]).arg(part).output().map_err(|e| format!("bwrap: {e}"))?;
            said(&o, "reading a part of the image")?;
            String::from_utf8_lossy(&o.stdout).into_owned()
        }
    };
    let (mut gone, mut emptied) = (vec![], vec![]);
    for name in listed.lines() {
        let name = name.trim_start_matches("./").trim_end_matches('/');
        let (folder, last) = name.rsplit_once('/').unwrap_or(("", name));
        // Only what lies in the folder itself is named: a name that climbs out of it deletes nothing.
        let inside = !name.split('/').any(|part| part == "..") && !name.starts_with('/');
        match last.strip_prefix(".wh.") {
            Some(".wh..opq") if inside => emptied.push(if folder.is_empty() { ".".to_string() } else { folder.to_string() }),
            Some(deleted) if inside && !deleted.is_empty() => gone.push(format!("./{folder}/{deleted}")),
            _ => {}
        }
    }
    // In the same sandbox as the unpacking: a part below may have left a link that leads out of the folder.
    for folder in &emptied {
        let o = within(files)?
            .args(["find", folder, "-mindepth", "1", "-delete"])
            .output()
            .map_err(|e| format!("bwrap: {e}"))?;
        said(&o, "emptying a folder that a part of the image starts anew")?;
    }
    for some in gone.chunks(200) {
        let o = within(files)?.args(["rm", "-rf", "--"]).args(some).output().map_err(|e| format!("bwrap: {e}"))?;
        said(&o, "deleting what a part of the image deletes")?;
    }
    let o = within(files)?.args(UNPACK).arg("-f").arg(part).output().map_err(|e| format!("bwrap: {e}"))?;
    said(&o, "unpacking a part of the image")?;
    // The next part is laid into these folders, some of which came without a write bit. After the last part the
    // whole image is given it anyway.
    if last { Ok(()) } else { writable(files) }
}

/// The images that are whole, by name.
pub fn all() -> Result<Vec<Image>, String> {
    let dir = store::home()?.join("images");
    let read = |name: &String| serde_json::from_slice::<Image>(&fs::read(dir.join(name).join("image.json")).ok()?).ok();
    Ok(store::folders(&dir).iter().filter_map(read).collect())
}

/// Removes an image that no box stands on.
pub fn drop(name: &str) -> Result<(), String> {
    files(name)?;
    let on_it: Vec<String> =
        crate::boxes::all()?.into_iter().filter(|b| b.made.image.as_deref() == Some(name)).map(|b| b.name).collect();
    if !on_it.is_empty() {
        let stand = if on_it.len() == 1 { "1 box stands".to_string() } else { format!("{} boxes stand", on_it.len()) };
        return Err(format!("{stand} on the image {name}: {}; drop them first", on_it.join(", ")));
    }
    store::remove(&at(name)?);
    Ok(())
}

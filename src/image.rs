//! Images: the files of a Linux, kept once and only read, for every box that stands on them. One is taken in from a
//! folder or from an archive of one, such as `docker export` writes.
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

/// Takes an image in from a folder, or from an archive, or from an archive on standard input (`-`).
pub fn add(name: &str, from: &str) -> Result<(), String> {
    let dir = at(name)?;
    if dir.join("image.json").exists() {
        return Err(format!("there is an image called {name} already; `cardboard image drop {name}` removes it"));
    }
    // Left by a taking in that did not end.
    store::remove(&dir);
    let files = dir.join("files");
    fs::create_dir_all(&files).map_err(|e| format!("{}: {e}", files.display()))?;
    let taken = if Path::new(from).is_dir() {
        // `/.` so that the folder's entries land in `files`, hidden ones too.
        let o = Command::new("cp").args(["-a", "--reflink=auto", "--"]).arg(format!("{from}/.")).arg(&files).output();
        o.map_err(|e| format!("cp: {e}")).and_then(|o| said(&o, "copying the folder"))
    } else {
        unpack(from, &files)
    };
    let whole = taken.and_then(|()| {
        let o = Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(&files).output().map_err(|e| format!("chmod: {e}"))?;
        said(&o, "giving the files their owner's write bit")?;
        let holds = |name: &str| files.join(name).symlink_metadata().is_ok();
        match holds("usr") || holds("bin") {
            true => Ok(()),
            false => Err("it holds neither `usr` nor `bin`, so it is not the top of a Linux".to_string()),
        }
    });
    if let Err(e) = whole {
        store::remove(&dir);
        return Err(format!("{from} was not taken in as {name}: {e}"));
    }
    let image = Image { name: name.to_string(), from: from.to_string(), made: store::now() };
    let text = serde_json::to_vec(&image).map_err(|e| e.to_string())?;
    // Written last: an image without it was never whole.
    fs::write(dir.join("image.json"), text).map_err(|e| format!("{}: {e}", dir.display()))
}

fn said(o: &std::process::Output, what: &str) -> Result<(), String> {
    match o.status.success() {
        true => Ok(()),
        false => Err(format!("{what}: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("it failed"))),
    }
}

/// Unpacks an archive in a sandbox that can write to the one folder and to nothing else, with no network: an
/// archive from somewhere else can name paths that lead out of the folder it is unpacked into.
fn unpack(from: &str, files: &Path) -> Result<(), String> {
    let archive: Stdio = match from {
        "-" => Stdio::inherit(),
        file => fs::File::open(file).map_err(|e| format!("{file}: {e}"))?.into(),
    };
    let maker = sandbox::maker()?;
    let mut c = Command::new(&maker.program);
    c.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--ro-bind",
        "/",
        "/",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]);
    c.arg("--bind").arg(files).arg(files);
    // Device files are not for an ordinary user to make, and a box makes its own /dev.
    c.args(["--", "tar", "-x", "-f", "-", "--no-same-owner", "--exclude=dev/*", "--exclude=./dev/*", "-C"]).arg(files);
    let o = c.stdin(archive).stdout(Stdio::null()).output().map_err(|e| format!("bwrap: {e}"))?;
    said(&o, "unpacking")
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

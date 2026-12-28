//! Where boxes and the layers they stand on are kept: in the user's own data folder, in files, with nothing running
//! when no command runs.

use std::fs;
use std::path::{Path, PathBuf};

/// `$XDG_DATA_HOME/cardboard`, or `~/.local/share/cardboard`.
pub fn home() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir =
        dir.or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share"))).ok_or("HOME isn't set")?;
    let home = dir.join("cardboard");
    // The user's alone: a box's root can give a file of its own the bit that runs it as its owner, and out here
    // its owner is this user. Nobody else is to reach such a file.
    if !home.exists() {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    }
    Ok(home)
}

/// A name that is safe as a folder's and easy to type: letters, digits, and `.`, `_`, `-` and `:` after the first.
pub fn named(what: &str, name: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-:".contains(c);
    let ok = name.len() <= 100 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(plain);
    match ok {
        true => Ok(()),
        false => Err(format!("`{name}` can't be the name of {what}: letters and digits, and . _ - : after the first")),
    }
}

/// The folders in a folder, by name.
pub fn folders(of: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(of)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// The time now, as a reader of a list wants it: this machine's own.
pub fn now() -> String {
    let mut text = [0u8; 40];
    // SAFETY: the calls write into the values that are handed to them and nowhere else, and never past their ends.
    let len = unsafe {
        let seconds = libc::time(std::ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        libc::localtime_r(&raw const seconds, &raw mut parts);
        libc::strftime(text.as_mut_ptr().cast(), text.len(), c"%Y-%m-%d %H:%M:%S %z".as_ptr(), &raw const parts)
    };
    String::from_utf8_lossy(&text[..len]).into_owned()
}

/// Deletes a folder that may hold what its owner gave no write bit, and what an overlay left unreadable.
pub fn remove(dir: &Path) {
    if fs::remove_dir_all(dir).is_err() {
        let _ = std::process::Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(dir).output();
        let _ = fs::remove_dir_all(dir);
    }
}

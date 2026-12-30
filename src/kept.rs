//! Where this crate keeps what it can make again: under the user's cache folder, in a folder of its own.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// A short name for what something holds.
pub fn hash(x: impl Hash) -> String {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// A program that this one carries, as a file that can be started: written once into the cache folder, under a name that says
/// what it holds, and written again when what is there is not it.
pub fn written_out(name: &str, program: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let (dir, named) = (cache()?, format!("{name}-{}", hash(program)));
    let file = dir.join(&named);
    if fs::read(&file).is_ok_and(|there| there == program) {
        return Ok(file);
    }
    let during = |e: std::io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(&dir).map_err(during)?;
    let new = dir.join(format!("{named}.{}", std::process::id()));
    fs::write(&new, program).map_err(during)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(during)?;
    fs::rename(&new, &file).map_err(during)?;
    Ok(file)
}

pub fn cache() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = dir.or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache"))).ok_or("HOME isn't set")?;
    Ok(dir.join(env!("CARGO_PKG_NAME")))
}

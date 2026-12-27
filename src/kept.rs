//! Where this crate keeps what it can make again: under the user's cache folder, in a folder of its own.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

/// A short name for what something holds.
pub fn hash(x: impl Hash) -> String {
    let mut h = DefaultHasher::new();
    x.hash(&mut h);
    format!("{:016x}", h.finish())
}

pub fn cache() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = dir.or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache"))).ok_or("HOME isn't set")?;
    Ok(dir.join(env!("CARGO_PKG_NAME")))
}

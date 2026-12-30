//! The folders of a system that its image opens to everybody, which a command that is not root writes to as well.

use super::*;
use crate::changed::Stack;

/// A folder that is mounted over a system which is otherwise closed, and writes into the same top as the system does.
pub struct Opened {
    /// Where in the sandbox.
    pub at: PathBuf,
    /// The same folder in the layers of the system, from the bottom up.
    pub layers: Vec<PathBuf>,
    pub top: PathBuf,
    /// The folder an overlay needs beside its top.
    pub beside: PathBuf,
}

/// Makes the tops of those folders that are still open to everybody, below the top of the system.
pub fn ready(layers: &[PathBuf], top: &Path, beside: &Path, open: &[PathBuf]) -> Result<Vec<Opened>, String> {
    let all: Vec<PathBuf> = std::iter::once(top.to_path_buf()).chain(layers.iter().rev().cloned()).collect();
    let whole = Stack::of(&all);
    let mut opened = vec![];
    for (n, folder) in open.iter().enumerate() {
        if !whole.find(folder).is_some_and(|(_, is)| crate::changed::is_open(&is)) {
            continue;
        }
        let mut layers = whole.each(folder);
        layers.retain(|layer| !layer.starts_with(top));
        layers.reverse();
        copied_up(top, folder, &whole).map_err(during(top.join(folder).display()))?;
        let beside = beside.join(n.to_string());
        fs::create_dir_all(&beside).map_err(during(beside.display()))?;
        opened.push(Opened { at: Path::new("/").join(folder), layers, top: top.join(folder), beside });
    }
    Ok(opened)
}

/// Makes a folder in a top as the kernel does when something in it is written to: with the mode it has below, and the
/// note that it was there.
fn copied_up(top: &Path, folder: &Path, whole: &Stack) -> std::io::Result<()> {
    let mut on_the_way: Vec<&Path> = folder.ancestors().filter(|part| !part.as_os_str().is_empty()).collect();
    on_the_way.reverse();
    for part in on_the_way {
        if places::plainly(top, part).is_none() {
            let mode = whole.find(part).map_or(0o755, |(_, is)| is.permissions().mode());
            places::real(top, part, true).map_err(std::io::Error::other)?;
            fs::set_permissions(top.join(part), fs::Permissions::from_mode(mode | 0o700))?;
            crate::together::note_was_below(&top.join(part))?;
        }
    }
    Ok(())
}

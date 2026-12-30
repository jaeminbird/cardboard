//! The folders of a system that its image opens to everybody, which a command that is not root writes to as well.

use super::*;
use crate::changed::Stack;

/// A folder that is mounted over a system which is otherwise closed, and writes into the same top as the system does.
pub struct Opened {
    /// Where in the sandbox.
    pub at: PathBuf,
    /// The same folder in the layers of the system, from the bottom up, or none where nothing is in any of them: then
    /// the top is all there is.
    pub layers: Vec<PathBuf>,
    pub top: PathBuf,
    /// The folder an overlay needs beside its top.
    pub beside: PathBuf,
}

/// An overlay is handed its layers as one line of text, with the folders it writes to, and the line has to fit into
/// one page of memory: 4096 bytes on the machines this runs on.
pub const LINE: usize = 3900;

/// A path as long as bubblewrap writes it into that line: from where bubblewrap sees this machine's files, and with
/// a mark in front of each character that would end a path there.
pub fn written(path: &Path) -> usize {
    let text = path.as_os_str().as_encoded_bytes();
    "/oldroot".len() + text.len() + text.iter().filter(|byte| b"\\:,".contains(byte)).count()
}

/// How long that line is.
pub fn line(layers: &[PathBuf], top: &Path, beside: &Path) -> usize {
    let around = "upperdir=,workdir=,lowerdir=,userxattr".len() + written(top) + written(beside);
    around + layers.iter().map(|layer| written(layer) + 1).sum::<usize>()
}

/// A system's top and its layers, the highest first.
pub fn all(top: &Path, layers: &[PathBuf]) -> Vec<PathBuf> {
    std::iter::once(top.to_path_buf()).chain(layers.iter().rev().cloned()).collect()
}

/// Makes the tops of those folders that are still open to everybody, below the top of the system. One of which one line
/// can't name all the layers stays closed.
pub fn ready(layers: &[PathBuf], top: &Path, beside: &Path, open: &[PathBuf]) -> Result<Vec<Opened>, String> {
    let all = all(top, layers);
    let whole = Stack::of(&all);
    let mut opened = vec![];
    for (n, folder) in open.iter().enumerate() {
        if whole.find(folder).is_none_or(|(_, is)| !is.is_dir()) {
            continue;
        }
        let (own, beside) = (top.join(folder), beside.join(n.to_string()));
        let mut layers = whole.each(folder);
        layers.retain(|layer| !layer.starts_with(top));
        layers.reverse();
        let is_empty = |layer: &PathBuf| fs::read_dir(layer).is_ok_and(|mut entries| entries.next().is_none());
        if layers.iter().all(is_empty) {
            layers.clear();
        }
        as_below(top, folder, &whole)?;
        if line(&layers, &own, &beside) > LINE || !own.symlink_metadata().is_ok_and(|is| crate::changed::is_open(&is)) {
            continue;
        }
        fs::create_dir_all(&beside).map_err(during(beside.display()))?;
        opened.push(Opened { at: Path::new("/").join(folder), layers, top: own, beside });
    }
    Ok(opened)
}

/// Makes a place in a system's top what it has to be, and the folders on the way as they are below.
pub fn real(top: &Path, whole: &Stack, place: impl AsRef<Path>, folder: bool) -> Result<(), String> {
    let place = place.as_ref();
    let inside = place.strip_prefix("/").unwrap_or(place);
    if let Some(folders) = if folder { Some(inside) } else { inside.parent() } {
        as_below(top, folders, whole)?;
    }
    places::real(top, place, folder)
}

/// Makes a folder and those on the way to it in a top as the kernel does when something in them is written to: with the
/// mode each has below, and the note that it was there. One that a build before this made without them gets them.
fn as_below(top: &Path, folder: &Path, whole: &Stack) -> Result<(), String> {
    let mut on_the_way: Vec<&Path> = folder.ancestors().filter(|part| !part.as_os_str().is_empty()).collect();
    on_the_way.reverse();
    for part in on_the_way {
        let own = top.join(part);
        let of_ours = match places::plainly(top, part) {
            None => true,
            Some(is) => is.is_dir() && !crate::together::was_below(&own) && !crate::boxes::made_anew(&own),
        };
        let below = whole.each(part).into_iter().find(|at| !at.starts_with(top));
        if let (true, Some(below)) = (of_ours, below) {
            let is = below.symlink_metadata().map_err(during(below.display()))?;
            places::real(top, part, true)?;
            fs::set_permissions(&own, fs::Permissions::from_mode(is.permissions().mode() | 0o700))
                .and_then(|()| crate::together::note_was_below(&own))
                .map_err(during(own.display()))?;
        }
    }
    Ok(())
}

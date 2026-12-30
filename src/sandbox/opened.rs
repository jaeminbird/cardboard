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

/// A folder that is open to a command which is not root: everybody may write to it, or the image says in words that its
/// commands do.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Open {
    /// From the top of the system, without the stroke in front.
    pub folder: PathBuf,
    pub in_words: bool,
}

/// What is at a path in a system.
#[derive(Debug, PartialEq, Eq)]
enum Lies {
    /// A folder that is reached through folders.
    There,
    Nowhere,
    /// A link is on the way, or something that is no folder.
    Elsewhere,
}

fn lies(whole: &Stack, folder: &Path) -> Lies {
    let mut on_the_way: Vec<&Path> = folder.ancestors().filter(|part| !part.as_os_str().is_empty()).collect();
    on_the_way.reverse();
    for part in on_the_way {
        match whole.find(part) {
            Some((_, is)) if is.is_dir() => {}
            Some(_) => return Lies::Elsewhere,
            None => return Lies::Nowhere,
        }
    }
    Lies::There
}

/// Whether a path leads to a folder of the system, through whatever links are on the way.
fn leads_to_a_folder(whole: &Stack, path: &Path) -> bool {
    let own = |at: &PathBuf| ["tmp", "proc", "dev", "sys"].iter().any(|own| at.starts_with(own));
    leads_to(whole, path).is_some_and(|(at, is)| is.is_none() && !own(&at))
}

/// Where a path of the system leads through whatever links are on the way: the place in the system, and the file out here
/// where it is one and no folder.
pub fn leads_to(whole: &Stack, path: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    const MOST_LINKS: usize = 40;
    let parts = |path: &Path| path.iter().rev().map(PathBuf::from).collect::<Vec<_>>();
    let (mut at, mut left, mut links) = (PathBuf::new(), parts(path), 0);
    while let Some(part) = left.pop() {
        match part.to_str() {
            Some("/") => at = PathBuf::new(),
            Some(".") => {}
            Some("..") => drop(at.pop()),
            _ => match whole.find(&at.join(&part)) {
                Some((_, is)) if is.is_dir() => at.push(&part),
                Some((link, is)) if is.is_symlink() && links < MOST_LINKS => {
                    links += 1;
                    left.extend(fs::read_link(link).map(|to| parts(&to)).unwrap_or_default());
                }
                Some((file, is)) if is.is_file() && left.is_empty() => return Some((at.join(&part), Some(file))),
                _ => return None,
            },
        }
    }
    Some((at, None))
}

/// Whether a command can start in a folder of a system as it is now.
pub fn can_start_in(layers: &[PathBuf], top: &Path, folder: &Path) -> bool {
    leads_to_a_folder(&Stack::of(&all(top, layers)), folder)
}

/// Makes the folder that an image means its commands to start in, where there is none, and says whether they can. One that
/// is reached by a link is left to that link, and an empty folder that a build before this one put in the link's place is
/// taken away.
pub fn starts_in(layers: &[PathBuf], top: &Path, folder: &Path) -> Result<bool, String> {
    let folder = folder.strip_prefix("/").unwrap_or(folder);
    let below: Vec<PathBuf> = layers.iter().rev().cloned().collect();
    if lies(&Stack::of(&below), folder) == Lies::Elsewhere {
        for part in folder.ancestors().filter(|part| !part.as_os_str().is_empty()) {
            let of_ours =
                places::plainly(top, part).is_some_and(|is| is.is_dir()) && !crate::boxes::made_anew(&top.join(part));
            if !of_ours || crate::together::was_below(&top.join(part)) || fs::remove_dir(top.join(part)).is_err() {
                break;
            }
        }
    }
    let all = all(top, layers);
    let whole = Stack::of(&all);
    match lies(&whole, folder) {
        Lies::Elsewhere => Ok(leads_to_a_folder(&whole, folder)),
        _ => real(top, &whole, folder, true).map(|()| true),
    }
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

/// Makes the folders in which an image says that its data goes, where the system has none.
pub fn makes_what_is_named(layers: &[PathBuf], top: &Path, open: &[Open]) -> Result<(), String> {
    let all = all(top, layers);
    for Open { folder, .. } in open.iter().filter(|open| open.in_words) {
        let whole = Stack::of(&all);
        if lies(&whole, folder) == Lies::Nowhere {
            real(top, &whole, folder, true)?;
        }
    }
    Ok(())
}

/// Makes the tops of the folders that are open, below the top of the system. They stay so whatever mode a command gives
/// them, as entry points do that take their folder for themselves. One of which one line
/// can't name all the layers stays closed.
pub fn ready(layers: &[PathBuf], top: &Path, beside: &Path, open: &[Open]) -> Result<Vec<Opened>, String> {
    let all = all(top, layers);
    let whole = Stack::of(&all);
    let mut opened = vec![];
    for (n, Open { folder, .. }) in open.iter().enumerate() {
        if lies(&whole, folder) != Lies::There {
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
        if line(&layers, &own, &beside) > LINE {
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

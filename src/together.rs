//! Laying layers together: several layers that lie one over the other, written out as the one layer that reads the
//! same over whatever lies below them.

use crate::changed::Stack;
use crate::store;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

fn deleted(is: &fs::Metadata) -> bool {
    is.file_type().is_char_device() && is.rdev() == 0
}

fn named(at: &Path) -> io::Result<std::ffi::CString> {
    std::ffi::CString::new(at.as_os_str().as_bytes()).map_err(io::Error::other)
}

/// Makes the note by which a layer says that what lies at this path below it is not there.
pub fn deletes(at: &Path) -> io::Result<()> {
    let path = named(at)?;
    // SAFETY: a string that ends in a zero.
    match unsafe { libc::mknod(path.as_ptr(), libc::S_IFCHR, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Takes away whatever is at a path, a folder with all it holds.
fn clear(at: &Path, is: &fs::Metadata) -> io::Result<()> {
    if is.is_dir() {
        store::remove(at);
        return if at.symlink_metadata().is_ok() {
            Err(io::Error::other("a folder could not be taken away"))
        } else {
            Ok(())
        };
    }
    fs::remove_file(at)
}

/// Notes on a folder that it starts anew over what lies below it.
pub fn starts_anew(at: &Path) -> io::Result<()> {
    let at = named(at)?;
    // SAFETY: two strings that end in a zero and one byte, all of which live through the call.
    match unsafe { libc::lsetxattr(at.as_ptr(), c"user.overlay.opaque".as_ptr(), c"y".as_ptr().cast(), 1, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Takes the note that it starts anew off each folder of a layer that nothing the layer lay over had: some kernels put it on
/// every folder that is made, and it would hide what others lay under the layer later. `over` has the highest first.
pub fn starts_only_what_was_there(layer: &Path, over: &[PathBuf]) -> Result<(), String> {
    fn within(at: &Path, folder: &Path, over: &Stack) -> io::Result<()> {
        for entry in fs::read_dir(at)?.collect::<io::Result<Vec<_>>>()? {
            let (at, folder, is) = (entry.path(), folder.join(entry.file_name()), entry.path().symlink_metadata()?);
            if !is.is_dir() {
                continue;
            }
            opened(&at, &is, || {
                if crate::boxes::made_anew(&at) && over.find(&folder).is_none() {
                    fs::set_permissions(&at, fs::Permissions::from_mode(0o700))?;
                    let name = named(&at)?;
                    // SAFETY: two strings that end in a zero.
                    if unsafe { libc::lremovexattr(name.as_ptr(), c"user.overlay.opaque".as_ptr()) } != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                within(&at, &folder, over)
            })?;
            fs::set_permissions(&at, is.permissions())?;
        }
        Ok(())
    }
    within(layer, Path::new(""), &Stack::of(over)).map_err(|e| format!("{}: {e}", layer.display()))
}

/// Whether a folder of a layer was there below the layer before the box changed something in it: the kernel notes that
/// on what it copies up, and not on a folder that the box made.
pub fn was_below(at: &Path) -> bool {
    // SAFETY: two strings that end in a zero, and nothing to write to.
    named(at).is_ok_and(|at| unsafe {
        libc::lgetxattr(at.as_ptr(), c"user.overlay.origin".as_ptr(), std::ptr::null_mut(), 0) >= 0
    })
}

/// Notes that on a folder as the kernel does where it can't say which folder it was.
pub fn note_was_below(at: &Path) -> io::Result<()> {
    let at = named(at)?;
    // SAFETY: two strings that end in a zero, and no value.
    match unsafe { libc::lsetxattr(at.as_ptr(), c"user.overlay.origin".as_ptr(), std::ptr::null(), 0, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Gives a file, a link or a folder the time it was last changed at, as its layer had it: a build decides by it
/// what is to be built again.
fn changed_at(at: &Path, is: &fs::Metadata) -> io::Result<()> {
    let at = named(at)?;
    let same = libc::timespec { tv_sec: 0, tv_nsec: libc::UTIME_OMIT };
    let times = [same, libc::timespec { tv_sec: is.mtime(), tv_nsec: is.mtime_nsec() }];
    // SAFETY: a string that ends in a zero and two times that live through the call. A link is not followed.
    match unsafe { libc::utimensat(libc::AT_FDCWD, at.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Lays what one layer holds in a folder over what `into` holds there so far from the layers below it, and notes in
/// `from_below` each folder that lay below them all: the kernel says so of it, or a deletion in it hides nothing else.
fn over(layer: &Path, into: &Path, from_below: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(layer)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (from, to) = (entry.path(), into.join(entry.file_name()));
        let (is, there) = (from.symlink_metadata()?, to.symlink_metadata().ok());
        if is.is_dir() {
            let (anew, below) = opened(&from, &is, || Ok((crate::boxes::made_anew(&from), was_below(&from))))?;
            let over_other = there.as_ref().is_some_and(|there| !there.is_dir());
            if let Some(there) = there.as_ref().filter(|_| anew || over_other) {
                clear(&to, there)?;
            }
            if to.symlink_metadata().is_err() {
                fs::create_dir(&to)?;
            }
            fs::set_permissions(&to, fs::Permissions::from_mode(0o700))?;
            if anew || over_other {
                starts_anew(&to)?;
                from_below.retain(|folder| !folder.starts_with(&to));
            } else if there.is_none() && below {
                from_below.insert(to.clone());
            }
            opened(&from, &is, || over(&from, &to, from_below))?;
            fs::set_permissions(&to, fs::Permissions::from_mode(is.permissions().mode() & 0o7777))?;
            changed_at(&to, &is)?;
            continue;
        }
        if let Some(there) = &there {
            clear(&to, there)?;
        }
        let kind = is.file_type();
        if deleted(&is) {
            if there.is_none() {
                from_below.insert(into.to_path_buf());
            }
            let to = named(&to)?;
            // SAFETY: a string that ends in a zero.
            if unsafe { libc::mknod(to.as_ptr(), libc::S_IFCHR, 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
            changed_at(&to, &is)?;
        } else if kind.is_file() {
            opened(&from, &is, || fs::copy(&from, &to))?;
            fs::set_permissions(&to, fs::Permissions::from_mode(is.permissions().mode() & 0o7777))?;
            changed_at(&to, &is)?;
        } else if kind.is_fifo() {
            let to = named(&to)?;
            // SAFETY: a string that ends in a zero.
            if unsafe { libc::mknod(to.as_ptr(), libc::S_IFIFO | (is.permissions().mode() & 0o7777), 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else {
            let to = named(&to)?;
            // SAFETY: a string that ends in a zero.
            if unsafe { libc::mknod(to.as_ptr(), libc::S_IFCHR, 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

/// Reads a file or a folder of a layer that its owner closed to reading: a program in a box may take every bit off
/// what it wrote, and out here the owner is this user, who is not root.
fn opened<T>(at: &Path, is: &fs::Metadata, read: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let mode = is.permissions().mode() & 0o7777;
    let needs = if is.is_dir() { 0o500 } else { 0o400 };
    if mode & needs == needs {
        return read();
    }
    fs::set_permissions(at, fs::Permissions::from_mode(mode | needs))?;
    let done = read();
    fs::set_permissions(at, fs::Permissions::from_mode(mode))?;
    done
}

/// Takes out of a layer each note of something deleted that hides nothing, since the kernel lists such a note as a file
/// that is then not there: in a folder that starts anew, and in one that never lay below. One that did and is not there
/// now is in a folder of the user's, who may have it again tomorrow, and what was deleted is to stay deleted then.
fn hides_nothing(
    into: &Path,
    folder: &Path,
    below: Option<&Stack>,
    anew: bool,
    from_below: &BTreeSet<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(into.join(folder))?.collect::<io::Result<Vec<_>>>()? {
        let (at, path, is) = (entry.path(), folder.join(entry.file_name()), entry.path().symlink_metadata()?);
        if is.is_dir() {
            fs::set_permissions(&at, fs::Permissions::from_mode(0o700))?;
            let there = |below: &&Stack| below.find(&path).is_some_and(|(_, is)| is.is_dir());
            let anew = anew || crate::boxes::made_anew(&at);
            if !anew && from_below.contains(&at) {
                note_was_below(&at)?;
            }
            hides_nothing(into, &path, below.filter(there), anew, from_below)?;
            fs::set_permissions(&at, fs::Permissions::from_mode(is.permissions().mode() & 0o7777))?;
            changed_at(&at, &is)?;
        } else if deleted(&is) && (anew || (below.is_none() && !from_below.contains(&into.join(folder)))) {
            fs::remove_file(&at)?;
        }
    }
    Ok(())
}

/// Writes into the empty folder `into` what these folders hold when they lie one over the other, the lowest first:
/// one layer that reads as they do over what lies `below` them, which is given from the top down.
pub fn lay(layers: &[PathBuf], below: &[PathBuf], into: &Path) -> Result<(), String> {
    let mut from_below = BTreeSet::new();
    for layer in layers {
        over(layer, into, &mut from_below).map_err(|e| format!("{} over {}: {e}", layer.display(), into.display()))?;
    }
    hides_nothing(into, Path::new(""), Some(&Stack::of(below)), false, &from_below)
        .map_err(|e| format!("{}: {e}", into.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_a_box_made_hides_nothing_that_is_laid_under_it_later() {
        let dir = std::env::temp_dir().join(format!("cardboard-anew-{}", std::process::id()));
        store::remove(&dir);
        let (below, layer) = (dir.join("below"), dir.join("layer"));
        for folder in [below.join("had"), layer.join("had/in"), layer.join("made/in")] {
            fs::create_dir_all(&folder).unwrap();
        }
        for folder in ["had", "had/in", "made", "made/in"] {
            starts_anew(&layer.join(folder)).unwrap();
        }
        fs::set_permissions(layer.join("made/in"), fs::Permissions::from_mode(0o555)).unwrap();
        fs::set_permissions(layer.join("made"), fs::Permissions::from_mode(0o000)).unwrap();
        starts_only_what_was_there(&layer, &[below]).unwrap();
        assert_eq!(layer.join("made").metadata().unwrap().permissions().mode() & 0o777, 0);
        fs::set_permissions(layer.join("made"), fs::Permissions::from_mode(0o700)).unwrap();
        let anew = ["had", "had/in", "made", "made/in"].map(|folder| crate::boxes::made_anew(&layer.join(folder)));
        assert_eq!(anew, [true, false, false, false]);
        store::remove(&dir);
    }

    #[test]
    fn what_was_deleted_is_noted_only_where_something_lies_below() {
        let dir = std::env::temp_dir().join(format!("cardboard-hides-{}", std::process::id()));
        store::remove(&dir);
        let (folder, one, two, whole) = (dir.join("folder"), dir.join("one"), dir.join("two"), dir.join("whole"));
        for place in [folder.join("d"), one.join("new"), one.join("anew"), two.join("new"), two.join("anew"), two.join("d")]
        {
            fs::create_dir_all(place).unwrap();
        }
        fs::create_dir_all(folder.join("anew")).unwrap();
        fs::create_dir(&whole).unwrap();
        starts_anew(&one.join("anew")).unwrap();
        for file in [folder.join("d/x"), folder.join("anew/x"), one.join("new/x"), one.join("anew/x")] {
            fs::write(file, "x").unwrap();
        }
        for place in [one.join("left"), two.join("left"), two.join("away")] {
            fs::create_dir_all(place).unwrap();
        }
        note_was_below(&one.join("left")).unwrap();
        fs::write(one.join("left/x"), "changed before it was deleted").unwrap();
        for gone in ["new/x", "anew/x", "d/x", "d/of another day", "away/x", "left/x"] {
            let gone = named(&two.join(gone)).unwrap();
            // SAFETY: a string that ends in a zero.
            assert_eq!(unsafe { libc::mknod(gone.as_ptr(), libc::S_IFCHR, 0) }, 0);
        }
        lay(&[one, two.clone()], &[folder], &whole).unwrap();
        let places = ["new", "new/x", "anew", "anew/x", "d/x", "d/of another day", "away/x", "left/x"];
        let there = places.map(|path| whole.join(path).symlink_metadata().is_ok());
        assert_eq!(there, [true, false, true, false, true, true, true, true], "the last two folders are away today");
        let again = dir.join("again");
        fs::create_dir(&again).unwrap();
        lay(std::slice::from_ref(&whole), &[], &again).unwrap();
        let there = ["new/x", "away/x", "left/x"].map(|path| again.join(path).symlink_metadata().is_ok());
        assert_eq!(there, [false, true, true], "laid together a second time");
        fs::set_permissions(two.join("anew"), fs::Permissions::from_mode(0o000)).unwrap();
        starts_anew(&two.join("new")).unwrap();
        fs::set_permissions(two.join("new"), fs::Permissions::from_mode(0o300)).unwrap();
        store::remove(&whole);
        fs::create_dir(&whole).unwrap();
        lay(&[two], &[], &whole).unwrap();
        fs::set_permissions(whole.join("new"), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(crate::boxes::made_anew(&whole.join("new")), "a folder that is closed starts anew all the same");
        store::remove(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cardboard-together-{name}-{}", std::process::id()));
        store::remove(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(at: PathBuf, text: &str) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }

    fn delete(at: PathBuf) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let path = named(&at).unwrap();
        // SAFETY: a string that ends in a zero.
        assert_eq!(unsafe { libc::mknod(path.as_ptr(), libc::S_IFCHR, 0) }, 0, "{}", io::Error::last_os_error());
    }

    /// Everything a stack of layers shows, the highest first: each file with what it holds, each link with where it
    /// leads, each folder by its name.
    fn shown(layers: &[PathBuf]) -> BTreeSet<String> {
        fn walk(stack: &Stack, at: &Path, all: &mut BTreeSet<String>) {
            for name in stack.names(at) {
                let path = at.join(&name);
                let Some((found, is)) = stack.find(&path) else { continue };
                if is.is_dir() {
                    all.insert(format!("{}/", path.display()));
                    walk(stack, &path, all);
                } else if is.file_type().is_symlink() {
                    all.insert(format!("{} -> {}", path.display(), fs::read_link(found).unwrap().display()));
                } else if is.is_file() {
                    let mode = is.permissions().mode() & 0o777;
                    all.insert(format!("{} = {} ({mode:o})", path.display(), fs::read_to_string(found).unwrap()));
                }
            }
        }
        let mut all = BTreeSet::new();
        walk(&Stack::of(layers), Path::new(""), &mut all);
        all
    }

    #[test]
    fn layers_laid_together_read_as_they_did_one_over_the_other() {
        let dir = scratch("lay");
        let (under, one, two, three) = (dir.join("under"), dir.join("one"), dir.join("two"), dir.join("three"));
        for (file, text) in [("said", "under"), ("src/main.rs", "fn main() {}"), ("src/old.rs", "old"), ("docs/a", "a")] {
            write(under.join(file), text);
        }
        for (file, text) in [("lib/x/y", "y"), ("gone/deep/file", "f"), ("again/was", "w"), ("kept/k", "k")] {
            write(under.join(file), text);
        }
        write(one.join("src/main.rs"), "fn main() { run() }");
        delete(one.join("src/old.rs"));
        delete(one.join("gone"));
        delete(one.join("again"));
        fs::create_dir_all(one.join("docs")).unwrap();
        starts_anew(&one.join("docs")).unwrap();
        write(one.join("docs/c"), "c");
        write(one.join("tool"), "#!/bin/sh");
        fs::set_permissions(one.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("src/main.rs", one.join("link")).unwrap();
        write(two.join("lib"), "a file now");
        write(two.join("again/new"), "n");
        write(two.join("src/old.rs"), "back");
        write(two.join("docs/d"), "d");
        delete(two.join("tool"));
        delete(two.join("link"));
        delete(three.join("src/old.rs"));
        write(three.join("closed/inside"), "i");
        fs::set_permissions(three.join("closed"), fs::Permissions::from_mode(0o555)).unwrap();
        fs::remove_file(under.join("kept/k")).unwrap();
        write(under.join("kept/k"), "k");
        write(under.join("kept/hidden"), "under a socket");
        fs::create_dir_all(three.join("kept")).unwrap();
        drop(std::os::unix::net::UnixListener::bind(three.join("kept/hidden")).unwrap());

        let apart = [three.clone(), two.clone(), one.clone(), under.clone()];
        let into = dir.join("together");
        fs::create_dir(&into).unwrap();
        lay(&[one.clone(), two.clone(), three.clone()], std::slice::from_ref(&under), &into).unwrap();
        let together = [into.clone(), under.clone()];
        let want = shown(&apart);
        assert_eq!(shown(&together), want);
        let has = |line: &str| want.iter().any(|shown| shown.starts_with(line));
        for line in ["again/", "again/new = n", "closed/", "closed/inside = i", "docs/c = c", "docs/d = d", "kept/k = k"] {
            assert!(has(line), "{line}: {want:?}");
        }
        for line in ["lib = a file now", "said = under", "src/main.rs = fn main() { run() }"] {
            assert!(has(line), "{line}: {want:?}");
        }
        assert_eq!(want.len(), 13, "{want:?}");
        assert!(!has("kept/hidden") && into.join("kept/hidden").symlink_metadata().unwrap().file_type().is_char_device());
        let (shut, laid) = (dir.join("shut"), dir.join("laid"));
        write(shut.join("folder/file"), "not to be read");
        fs::set_permissions(shut.join("folder/file"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(shut.join("folder"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::create_dir(&laid).unwrap();
        lay(std::slice::from_ref(&shut), &[], &laid).unwrap();
        let mode = |at: PathBuf| at.symlink_metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(laid.join("folder")), mode(shut.join("folder"))), (0o000, 0o000));
        fs::set_permissions(laid.join("folder"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(shut.join("folder"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((mode(laid.join("folder/file")), mode(shut.join("folder/file"))), (0o000, 0o000));
        fs::set_permissions(laid.join("folder/file"), fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_to_string(laid.join("folder/file")).unwrap(), "not to be read");
        assert_eq!(into.join("closed").metadata().unwrap().permissions().mode() & 0o777, 0o555);
        let (was, is) = (one.join("src/main.rs").metadata().unwrap(), into.join("src/main.rs").metadata().unwrap());
        assert_eq!((was.mtime(), was.mtime_nsec()), (is.mtime(), is.mtime_nsec()));
        let (first, second) = (dir.join("first"), dir.join("second"));
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        lay(&[one.clone(), two.clone()], std::slice::from_ref(&under), &first).unwrap();
        lay(&[first.clone(), three.clone()], std::slice::from_ref(&under), &second).unwrap();
        assert_eq!(shown(&[second.clone(), under.clone()]), want);
        assert_eq!(shown(std::slice::from_ref(&into)), shown(&[three, two, one]));
        store::remove(&dir);
    }
}

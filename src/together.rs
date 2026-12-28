//! Laying layers together: several layers that lie one over the other, written out as the one layer that reads the
//! same over whatever lies below them. One overlay takes about a hundred layers, and a box that makes a mark after
//! every step would have more: its oldest marks are then laid together, and the box stands on the one layer in
//! their place. The marks themselves stay as they are, so the box can still go back to any of them.
//!
//! What a layer deletes is carried along: a device numbered 0, 0 where a file or a folder was deleted, and
//! `user.overlay.opaque` on a folder that starts anew. An ordinary user may make both.

use crate::store;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::Path;

fn deleted(is: &fs::Metadata) -> bool {
    is.file_type().is_char_device() && is.rdev() == 0
}

fn named(at: &Path) -> io::Result<std::ffi::CString> {
    std::ffi::CString::new(at.as_os_str().as_bytes()).map_err(io::Error::other)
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
fn starts_anew(at: &Path) -> io::Result<()> {
    let at = named(at)?;
    // SAFETY: two strings that end in a zero and one byte, all of which live through the call.
    match unsafe { libc::lsetxattr(at.as_ptr(), c"user.overlay.opaque".as_ptr(), c"y".as_ptr().cast(), 1, 0) } {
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

/// Lays what one layer holds in a folder over what `into` holds there so far from the layers below it.
fn over(layer: &Path, into: &Path) -> io::Result<()> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(layer)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (from, to) = (entry.path(), into.join(entry.file_name()));
        let (is, there) = (from.symlink_metadata()?, to.symlink_metadata().ok());
        if is.is_dir() {
            let anew = crate::boxes::made_anew(&from);
            // A folder where the layers below deleted something, or had a file, holds nothing of what lies under
            // all of them: it starts anew, as it does where its own layer says so.
            let over_other = there.as_ref().is_some_and(|there| !there.is_dir());
            if let Some(there) = there.as_ref().filter(|_| anew || over_other) {
                clear(&to, there)?;
            }
            if to.symlink_metadata().is_err() {
                fs::create_dir(&to)?;
            }
            // Written to while it is filled, whatever its layer lets its owner do, and as its layer has it after.
            fs::set_permissions(&to, fs::Permissions::from_mode(0o700))?;
            if anew || over_other {
                starts_anew(&to)?;
            }
            opened(&from, &is, || over(&from, &to))?;
            fs::set_permissions(&to, fs::Permissions::from_mode(is.permissions().mode() & 0o7777))?;
            changed_at(&to, &is)?;
            continue;
        }
        if let Some(there) = &there {
            clear(&to, there)?;
        }
        let kind = is.file_type();
        if deleted(&is) {
            let to = named(&to)?;
            // SAFETY: a string that ends in a zero.
            if unsafe { libc::mknod(to.as_ptr(), libc::S_IFCHR, 0) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
            changed_at(&to, &is)?;
        } else if kind.is_file() {
            // Where the file system can, the two share what they hold and nothing is copied.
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
            // A socket or a device of another number is of the program that made it and can't be laid anywhere.
            // It hid what lay below it, and that stays hidden: in its place, something is deleted.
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
/// what it wrote, and out here the owner is this user, who is not root. The bits are given back when it is read.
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

/// Writes into the empty folder `into` what these folders hold when they lie one over the other, the lowest first:
/// one layer that reads as they do over whatever lies below them.
pub fn lay(layers: &[std::path::PathBuf], into: &Path) -> Result<(), String> {
    for layer in layers {
        over(layer, into).map_err(|e| format!("{} over {}: {e}", layer.display(), into.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changed::Stack;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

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
                // A socket shows nothing that could be laid anywhere, and neither does what it hides.
            }
        }
        let mut all = BTreeSet::new();
        walk(&Stack(layers), Path::new(""), &mut all);
        all
    }

    #[test]
    fn layers_laid_together_read_as_they_did_one_over_the_other() {
        let dir = scratch("lay");
        let (under, one, two, three) = (dir.join("under"), dir.join("one"), dir.join("two"), dir.join("three"));
        // What lies below all of them, and is in none: a folder, as a box has under its marks.
        for (file, text) in [("said", "under"), ("src/main.rs", "fn main() {}"), ("src/old.rs", "old"), ("docs/a", "a")] {
            write(under.join(file), text);
        }
        for (file, text) in [("lib/x/y", "y"), ("gone/deep/file", "f"), ("again/was", "w"), ("kept/k", "k")] {
            write(under.join(file), text);
        }
        // The first changes a file, deletes one, deletes a folder, and starts a folder anew.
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
        // The second lays a file where a folder was, makes a folder again that the first deleted, brings a file
        // back, adds to the folder that started anew, and deletes what the first made.
        write(two.join("lib"), "a file now");
        write(two.join("again/new"), "n");
        write(two.join("src/old.rs"), "back");
        write(two.join("docs/d"), "d");
        delete(two.join("tool"));
        delete(two.join("link"));
        // The third deletes the file that came back, makes a folder that it lets nobody write to, and changes
        // nothing else.
        delete(three.join("src/old.rs"));
        write(three.join("closed/inside"), "i");
        fs::set_permissions(three.join("closed"), fs::Permissions::from_mode(0o555)).unwrap();
        // And it lays a socket where a file of the folder was, which hides the file and can't be laid anywhere.
        fs::remove_file(under.join("kept/k")).unwrap();
        write(under.join("kept/k"), "k");
        write(under.join("kept/hidden"), "under a socket");
        fs::create_dir_all(three.join("kept")).unwrap();
        drop(std::os::unix::net::UnixListener::bind(three.join("kept/hidden")).unwrap());

        let apart = [three.clone(), two.clone(), one.clone(), under.clone()];
        let into = dir.join("together");
        fs::create_dir(&into).unwrap();
        lay(&[one.clone(), two.clone(), three.clone()], &into).unwrap();
        let together = [into.clone(), under.clone()];
        let want = shown(&apart);
        assert_eq!(shown(&together), want);
        // What is expected of both, said once in so many words.
        let has = |line: &str| want.iter().any(|shown| shown.starts_with(line));
        for line in ["again/", "again/new = n", "closed/", "closed/inside = i", "docs/c = c", "docs/d = d", "kept/k = k"] {
            assert!(has(line), "{line}: {want:?}");
        }
        for line in ["lib = a file now", "said = under", "src/main.rs = fn main() { run() }"] {
            assert!(has(line), "{line}: {want:?}");
        }
        assert_eq!(want.len(), 13, "{want:?}");
        // Where a socket lay, the file below it is hidden when the layers are laid together, as it was before.
        assert!(!has("kept/hidden") && into.join("kept/hidden").symlink_metadata().unwrap().file_type().is_char_device());
        // A file and a folder that their owner closed to reading are laid together all the same, and stay closed.
        let (shut, laid) = (dir.join("shut"), dir.join("laid"));
        write(shut.join("folder/file"), "not to be read");
        fs::set_permissions(shut.join("folder/file"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::set_permissions(shut.join("folder"), fs::Permissions::from_mode(0o000)).unwrap();
        fs::create_dir(&laid).unwrap();
        lay(std::slice::from_ref(&shut), &laid).unwrap();
        let mode = |at: PathBuf| at.symlink_metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(laid.join("folder")), mode(shut.join("folder"))), (0o000, 0o000));
        fs::set_permissions(laid.join("folder"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(shut.join("folder"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((mode(laid.join("folder/file")), mode(shut.join("folder/file"))), (0o000, 0o000));
        fs::set_permissions(laid.join("folder/file"), fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(fs::read_to_string(laid.join("folder/file")).unwrap(), "not to be read");
        // The folder that nobody may write to is as its layer had it, and a file has the time its layer had.
        assert_eq!(into.join("closed").metadata().unwrap().permissions().mode() & 0o777, 0o555);
        let (was, is) = (one.join("src/main.rs").metadata().unwrap(), into.join("src/main.rs").metadata().unwrap());
        assert_eq!((was.mtime(), was.mtime_nsec()), (is.mtime(), is.mtime_nsec()));
        // Laid together in two steps, the first two and then the third over them, it is the same again.
        let (first, second) = (dir.join("first"), dir.join("second"));
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        lay(&[one.clone(), two.clone()], &first).unwrap();
        lay(&[first.clone(), three.clone()], &second).unwrap();
        assert_eq!(shown(&[second.clone(), under.clone()]), want);
        // And over nothing at all, where what was deleted has nothing to hide.
        assert_eq!(shown(std::slice::from_ref(&into)), shown(&[three, two, one]));
        store::remove(&dir);
    }
}

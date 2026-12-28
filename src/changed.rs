//! What a box changed between two moments: the files that were added, changed and deleted, and for its work the
//! same as a patch. Nothing is mounted for it. The layers are read as an overlay reads them: the highest layer that
//! has something at a path decides, a device numbered 0, 0 says that what lay below is deleted, and a folder with
//! `user.overlay.opaque` set starts anew over what lay below it.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What one layer says of a path.
enum Says {
    /// Nothing: the layers below decide.
    Nothing,
    /// That there is nothing there, whatever the layers below hold: it was deleted, a file lies where a folder would
    /// have to be, or a folder on the way starts anew and does not have it.
    Gone,
    /// What is there, and whether it is a folder that starts anew, so that it holds nothing of the layers below.
    Has(Box<(PathBuf, fs::Metadata)>, bool),
}

fn deleted(is: &fs::Metadata) -> bool {
    is.file_type().is_char_device() && is.rdev() == 0
}

fn says(layer: &Path, path: &Path) -> Says {
    let (mut at, mut anew) = (layer.to_path_buf(), false);
    let mut parts = path.components().peekable();
    if parts.peek().is_none() {
        return at.symlink_metadata().map_or(Says::Nothing, |is| Says::Has(Box::new((at, is)), false));
    }
    while let Some(part) = parts.next() {
        at.push(part);
        let Ok(is) = at.symlink_metadata() else { return if anew { Says::Gone } else { Says::Nothing } };
        if deleted(&is) {
            return Says::Gone;
        }
        let starts_anew = is.is_dir() && crate::boxes::made_anew(&at);
        if parts.peek().is_none() {
            // A folder below one that starts anew holds nothing of the layers below either.
            return Says::Has(Box::new((at, is)), anew || starts_anew);
        }
        if !is.is_dir() {
            return Says::Gone;
        }
        anew |= starts_anew;
    }
    Says::Nothing
}

/// Layers as one tree, the highest first.
pub struct Stack<'a>(pub &'a [PathBuf]);

impl Stack<'_> {
    /// What lies at a path: the file, link or folder of the highest layer that has one there, unless a layer above
    /// says it is gone. The path is from the top of the tree, without a `/` in front.
    pub fn find(&self, path: &Path) -> Option<(PathBuf, fs::Metadata)> {
        for layer in self.0 {
            match says(layer, path) {
                Says::Nothing => {}
                Says::Gone => return None,
                Says::Has(found, _) => return Some(*found),
            }
        }
        None
    }

    /// The names in a folder, through all layers.
    pub fn names(&self, folder: &Path) -> BTreeSet<OsString> {
        let (mut names, mut hidden) = (BTreeSet::new(), BTreeSet::new());
        for layer in self.0 {
            match says(layer, folder) {
                Says::Nothing => {}
                Says::Gone => break,
                Says::Has(found, anew) => {
                    if !found.1.is_dir() {
                        break;
                    }
                    for entry in fs::read_dir(&found.0).into_iter().flatten().flatten() {
                        let gone = entry.path().symlink_metadata().is_ok_and(|is| deleted(&is));
                        match (gone, hidden.contains(&entry.file_name())) {
                            (true, _) => _ = hidden.insert(entry.file_name()),
                            (false, false) => _ = names.insert(entry.file_name()),
                            (false, true) => {}
                        }
                    }
                    if anew {
                        break;
                    }
                }
            }
        }
        names
    }

    /// Every file and link at a path or below it, by its path from the top.
    fn files(&self, path: &Path, all: &mut BTreeSet<PathBuf>) {
        match self.find(path) {
            Some((_, is)) if is.is_dir() => {
                for name in self.names(path) {
                    self.files(&path.join(name), all);
                }
            }
            Some(_) => _ = all.insert(path.to_path_buf()),
            None => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Added,
    Changed,
    Deleted,
}

/// One file or link that is not what it was, or a folder for itself: one that was made and holds nothing, which no
/// file would name, or one that is gone.
#[derive(Debug)]
pub struct Change {
    pub how: How,
    /// That it is a folder.
    pub folder: bool,
    /// Its path from the top of the tree it is in, without a `/` in front.
    pub path: PathBuf,
    /// Where it lies out here as it was, and as it is now.
    pub before: Option<PathBuf>,
    pub after: Option<PathBuf>,
}

/// Whether two files or links hold the same: the same kind, and the same bytes or the same place they lead to. A
/// file that an overlay copied up because its times were touched is the same file.
fn same(before: &(PathBuf, fs::Metadata), after: &(PathBuf, fs::Metadata)) -> bool {
    let ((old, was), (new, is)) = (before, after);
    if was.file_type().is_symlink() || is.file_type().is_symlink() {
        return was.file_type().is_symlink() == is.file_type().is_symlink()
            && fs::read_link(old).ok() == fs::read_link(new).ok();
    }
    if !was.is_file() || !is.is_file() || was.len() != is.len() || was.permissions().mode() != is.permissions().mode() {
        return false;
    }
    let (Ok(mut old), Ok(mut new)) = (fs::File::open(old), fs::File::open(new)) else { return false };
    let (mut one, mut other) = (vec![0u8; 64 << 10], vec![0u8; 64 << 10]);
    loop {
        match (old.read(&mut one), new.read(&mut other)) {
            (Ok(0), Ok(0)) => return true,
            // Two files of one length are read in the same steps.
            (Ok(n), Ok(m)) if n == m && one[..n] == other[..m] => {}
            _ => return false,
        }
    }
}

/// What a walk through the layers that were written finds: every path one of them says something about, and with a
/// folder that was deleted or started anew everything that lay below it.
fn written(layer: &Path, at: &Path, lower: &Stack, all: &mut BTreeSet<PathBuf>) {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(layer.join(at)).into_iter().flatten().flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = at.join(entry.file_name());
        let Ok(is) = entry.path().symlink_metadata() else { continue };
        if is.is_dir() {
            if crate::boxes::made_anew(&entry.path()) {
                lower.files(&path, all);
            }
            written(layer, &path, lower, all);
        } else {
            // Deleted, or a file where a folder may have been: what lay below is gone with it.
            lower.files(&path, all);
            if !deleted(&is) {
                all.insert(path);
            }
        }
    }
}

/// The files and links that differ between two moments of one tree. `upper` are the layers written in between, the
/// highest first, and `lower` what they lie over, the highest first. Folders are not named for themselves.
pub fn between(upper: &[PathBuf], lower: &[PathBuf]) -> Vec<Change> {
    let both: Vec<PathBuf> = upper.iter().chain(lower).cloned().collect();
    let (was, now) = (Stack(lower), Stack(&both));
    let mut paths = BTreeSet::new();
    for layer in upper {
        written(layer, Path::new(""), &was, &mut paths);
    }
    let file = |found: Option<(PathBuf, fs::Metadata)>| found.filter(|(_, is)| !is.is_dir());
    let mut changes = vec![];
    for path in paths {
        let (before, after) = (file(was.find(&path)), file(now.find(&path)));
        let how = match (&before, &after) {
            (None, None) => continue,
            (None, Some(_)) => How::Added,
            (Some(_), None) => How::Deleted,
            (Some(before), Some(after)) if same(before, after) => continue,
            (Some(_), Some(_)) => How::Changed,
        };
        changes.push(Change { how, folder: false, path, before: before.map(|(at, _)| at), after: after.map(|(at, _)| at) });
    }
    changes
}

/// The folders that differ between two moments of one tree, for themselves: a folder that was made and holds
/// nothing, which no file names, and a folder that is gone. Of folders that are gone one inside the other, the
/// highest stands for all it held. `upper` and `lower` as for [`between`].
pub fn folders(upper: &[PathBuf], lower: &[PathBuf]) -> Vec<Change> {
    // Every path at which a layer that was written has something: a folder, or what hides one.
    fn walk(layer: &Path, at: &Path, was: &Stack, all: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(layer.join(at)).into_iter().flatten().flatten() {
            let path = at.join(entry.file_name());
            let Ok(is) = entry.path().symlink_metadata() else { continue };
            if is.is_dir() {
                // One that starts anew hides the folders it held below.
                if crate::boxes::made_anew(&entry.path()) {
                    all.extend(was.names(&path).into_iter().map(|name| path.join(name)));
                }
                walk(layer, &path, was, all);
            }
            all.insert(path);
        }
    }
    let both: Vec<PathBuf> = upper.iter().chain(lower).cloned().collect();
    let (was, now) = (Stack(lower), Stack(&both));
    let mut paths = BTreeSet::new();
    for layer in upper {
        walk(layer, Path::new(""), &was, &mut paths);
    }
    let folder = |found: Option<(PathBuf, fs::Metadata)>| found.filter(|(_, is)| is.is_dir());
    let mut changes: Vec<Change> = vec![];
    // A folder comes before what lies in it.
    for path in paths {
        match (folder(was.find(&path)), folder(now.find(&path))) {
            (None, Some((at, _))) if now.names(&path).is_empty() => {
                changes.push(Change { how: How::Added, folder: true, path, before: None, after: Some(at) });
            }
            (Some((at, _)), None) => {
                let within = changes.iter().any(|gone| gone.how == How::Deleted && path.starts_with(&gone.path));
                if !within {
                    changes.push(Change { how: How::Deleted, folder: true, path, before: Some(at), after: None });
                }
            }
            _ => {}
        }
    }
    changes
}

/// A patch of one change, as `diff -u` writes it, with the names a patch is applied by: `a/PATH` and `b/PATH`.
/// What a patch can't carry is told to `aside`: a link, a file that is not text, and that a new file is a program.
pub fn patch(change: &Change, out: &mut dyn std::io::Write, aside: &mut dyn FnMut(String)) -> Result<(), String> {
    let shown = change.path.display().to_string();
    // A name with a space in it ends at a tab, for the programs that read patches.
    let label = |side: &str| {
        if shown.contains(char::is_whitespace) { format!("{side}/{shown}\t") } else { format!("{side}/{shown}") }
    };
    if change.folder {
        let what = if change.how == How::Deleted { "was removed" } else { "was made and holds nothing" };
        aside(format!("{}/ is a folder that {what}, which a patch does not carry", crate::record::safe(&shown)));
        return Ok(());
    }
    let is = |at: &Option<PathBuf>| at.as_ref().and_then(|at| at.symlink_metadata().ok());
    let (was, now) = (is(&change.before), is(&change.after));
    let link = |is: &Option<fs::Metadata>| is.as_ref().is_some_and(|is| is.file_type().is_symlink());
    let other = |is: &Option<fs::Metadata>| is.as_ref().is_some_and(|is| !is.is_file() && !is.file_type().is_symlink());
    // A name with a line break in it would write lines of its own into the patch, where they would be read as the
    // patch's: what a program in a box calls a file is not to say what happens to another one.
    if shown.chars().any(char::is_control) {
        aside(format!(
            "{} has a line break or the like in its name, which a patch does not carry",
            crate::record::safe(&shown)
        ));
        return Ok(());
    }
    if link(&was) || link(&now) || other(&was) || other(&now) {
        let kind = |is: &Option<fs::Metadata>| if link(is) { "a link" } else { "neither a file nor a link" };
        aside(match (&change.after, link(&now), other(&now)) {
            (Some(after), true, _) => {
                let leads = fs::read_link(after).map_or("?".into(), |to| to.display().to_string());
                format!("{shown} is a link to {leads} now, which a patch does not carry")
            }
            (Some(_), _, true) => format!("{shown} is neither a file nor a link, which a patch does not carry"),
            (Some(_), _, false) => format!("{shown} was {} and is a file now, which a patch does not carry", kind(&was)),
            (None, _, _) => format!("{shown} was {} and is deleted, which a patch does not carry", kind(&was)),
        });
        return Ok(());
    }
    if change.how == How::Added && now.as_ref().is_some_and(|is| is.permissions().mode() & 0o111 != 0) {
        aside(format!("{shown} is new and may be run as a program, which a patch does not say: `chmod +x` it after"));
    }
    let nothing = PathBuf::from("/dev/null");
    let side = |at: &Option<PathBuf>, name: &str| match at {
        Some(at) => (at.clone(), label(name)),
        None => (nothing.clone(), "/dev/null".to_string()),
    };
    let ((old, old_name), (new, new_name)) = (side(&change.before, "a"), side(&change.after, "b"));
    let mut diff = std::process::Command::new("diff");
    diff.arg("-u").arg("--label").arg(&old_name).arg("--label").arg(&new_name).arg("--").arg(old).arg(new);
    let done = diff
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("diff: {e}; a patch is written by the program `diff`, which diffutils brings"))?;
    match done.status.code() {
        Some(0) | Some(1) => {}
        // Not text: `diff` says so in one line, which is no patch.
        Some(2) if done.stderr.is_empty() => {
            aside(format!("{shown} is not text, which a patch does not carry"));
            return Ok(());
        }
        _ => return Err(format!("diff: {}", String::from_utf8_lossy(&done.stderr).trim())),
    }
    if done.stdout.starts_with(b"Binary files ") {
        aside(format!("{shown} is not text, which a patch does not carry"));
        return Ok(());
    }
    out.write_all(&done.stdout).map_err(|e| e.to_string())
}

/// Where a change is written to in a folder: the path in it, once every folder on the way is there and is a real
/// folder. Nothing is written through a link: a link in the folder could lead anywhere on this machine.
fn place_in(folder: &Path, path: &Path) -> Result<PathBuf, String> {
    let mut at = folder.to_path_buf();
    let parts: Vec<_> = path.components().collect();
    for part in &parts[..parts.len().saturating_sub(1)] {
        at.push(part);
        match at.symlink_metadata() {
            Ok(is) if is.is_dir() => {}
            Ok(_) => {
                return Err(format!("{} is no folder, and nothing is written through a link or over a file", at.display()));
            }
            Err(_) => fs::create_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?,
        }
    }
    Ok(folder.join(path))
}

/// Whether a folder holds anything but folders, at any depth. One that can't be read is taken to, and so is one
/// with an entry in it that can't be.
fn holds_files(folder: &Path) -> bool {
    let Ok(mut entries) = fs::read_dir(folder) else { return true };
    entries.any(|entry| match entry.and_then(|entry| Ok((entry.path(), entry.path().symlink_metadata()?))) {
        Ok((at, is)) if is.is_dir() => holds_files(&at),
        _ => true,
    })
}

/// Removes a folder that holds nothing but folders, from the deepest up, each only when it is empty. A file that
/// was written into it since it was looked at is therefore not removed, and neither is any folder above that file:
/// nothing is deleted here that was not seen to be an empty folder at the moment it went.
fn remove_folders(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let at = entry?.path();
        if at.symlink_metadata()?.is_dir() {
            remove_folders(&at)?;
        }
    }
    fs::remove_dir(folder)
}

/// Writes changes into a folder: what was deleted is deleted there, and what was added or changed is written there
/// as it is now, a file with its mode and a link as the link it is. The deletions come first, so that a file can
/// lie where a folder was. A folder that was removed is removed there when it holds no file by then, and one that
/// was made and holds nothing is made there. Gives how many files were written and how many deleted.
pub fn take(changes: &[Change], into: &Path) -> Result<(usize, usize), String> {
    let (mut written, mut deleted) = (0, 0);
    let gone = |at: &Path| match at.symlink_metadata() {
        // A folder in the way holds nothing but folders once what was deleted is deleted, or the box does not
        // hold what the folder holds, and nothing of the folder is thrown away.
        Ok(is) if is.is_dir() => match holds_files(at) {
            true => Err(format!("{}: a folder lies there that still holds files, where the box has a file", at.display())),
            false => remove_folders(at).map_err(|e| format!("{}: {e}", at.display())),
        },
        Ok(_) => fs::remove_file(at).map_err(|e| format!("{}: {e}", at.display())),
        Err(_) => Ok(()),
    };
    // What is deleted lies behind real folders too, or it is not the file that was meant.
    let behind_a_link = |path: &Path| {
        path.ancestors().skip(1).any(|above| into.join(above).symlink_metadata().is_ok_and(|is| is.file_type().is_symlink()))
    };
    for change in changes.iter().filter(|change| change.how == How::Deleted && !change.folder) {
        let at = into.join(&change.path);
        if !behind_a_link(&change.path) && at.symlink_metadata().is_ok_and(|is| !is.is_dir()) {
            gone(&at)?;
            deleted += 1;
        }
    }
    // A folder that was removed goes once the files that are listed as deleted are gone. One that still holds a
    // file then stays, with all it holds: nothing is thrown away that is not on the list. It may stay in part, where
    // a file is written into it at this very moment.
    for change in changes.iter().filter(|change| change.how == How::Deleted && change.folder) {
        let at = into.join(&change.path);
        if !behind_a_link(&change.path) && at.symlink_metadata().is_ok_and(|is| is.is_dir()) && !holds_files(&at) {
            let _ = remove_folders(&at);
        }
    }
    for change in changes.iter().filter(|change| change.how != How::Deleted) {
        let Some(after) = &change.after else { continue };
        let is = after.symlink_metadata().map_err(|e| format!("{}: {e}", after.display()))?;
        let at = place_in(into, &change.path)?;
        if change.folder {
            match at.symlink_metadata() {
                Ok(there) if there.is_dir() => {}
                Ok(_) => {
                    return Err(format!("{}: something lies there that is no folder, where the box has one", at.display()));
                }
                Err(_) => fs::create_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?,
            }
            continue;
        }
        gone(&at)?;
        if is.file_type().is_symlink() {
            let leads = fs::read_link(after).map_err(|e| format!("{}: {e}", after.display()))?;
            std::os::unix::fs::symlink(leads, &at).map_err(|e| format!("{}: {e}", at.display()))?;
        } else if is.is_file() {
            fs::copy(after, &at).map_err(|e| format!("{}: {e}", at.display()))?;
        } else {
            continue;
        }
        written += 1;
    }
    Ok((written, deleted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cardboard-changed-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(at: PathBuf, text: &str) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }

    /// What an overlay leaves where something was deleted.
    fn delete(at: PathBuf) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let path = std::ffi::CString::new(at.as_os_str().as_bytes()).unwrap();
        // SAFETY: a string that ends in a zero.
        assert_eq!(unsafe { libc::mknod(path.as_ptr(), libc::S_IFCHR, 0) }, 0, "{}", std::io::Error::last_os_error());
    }

    /// What an overlay notes on a folder that was deleted and made again.
    fn anew(at: PathBuf) {
        fs::create_dir_all(&at).unwrap();
        let path = std::ffi::CString::new(at.as_os_str().as_bytes()).unwrap();
        // SAFETY: two strings that end in a zero and one byte.
        let noted = unsafe { libc::lsetxattr(path.as_ptr(), c"user.overlay.opaque".as_ptr(), c"y".as_ptr().cast(), 1, 0) };
        assert_eq!(noted, 0, "{}", std::io::Error::last_os_error());
    }

    #[test]
    fn a_folder_that_was_made_empty_or_removed_is_named_for_itself() {
        let dir = scratch("folders");
        let (folder, one, two) = (dir.join("folder"), dir.join("one"), dir.join("two"));
        for (file, text) in [("kept/in/file", "a"), ("gone/deep/file", "b"), ("gone/empty/.", ""), ("anew/old/file", "c")] {
            match file.strip_suffix("/.") {
                Some(empty) => fs::create_dir_all(folder.join(empty)).unwrap(),
                None => write(folder.join(file), text),
            }
        }
        fs::create_dir_all(folder.join("emptied")).unwrap();
        write(folder.join("emptied/file"), "d");
        write(folder.join("was-a-file"), "e");
        // The first layer makes folders, one of them with a file, deletes a folder inside one that goes later, and
        // empties a folder without removing it.
        fs::create_dir_all(one.join("made/empty")).unwrap();
        write(one.join("with/file"), "f");
        delete(one.join("gone/deep"));
        delete(one.join("emptied/file"));
        // The second removes the folder around that, starts one anew, and lays an empty folder where a file was.
        delete(two.join("gone"));
        anew(two.join("anew"));
        anew(two.join("was-a-file"));
        let layers = [two.clone(), one.clone(), folder.clone()];
        let short = |upper: &[PathBuf], lower: &[PathBuf]| -> Vec<String> {
            folders(upper, lower).iter().map(|change| format!("{:?} {}/", change.how, change.path.display())).collect()
        };
        // From the folder to now: the deepest folder that was made stands for the way to it, the highest that is
        // gone for all it held, a folder that only lost its files is still there, and one with a file is named by it.
        assert_eq!(
            short(&layers[..2], &layers[2..]),
            ["Deleted anew/old/", "Deleted gone/", "Added made/empty/", "Added was-a-file/"]
        );
        assert_eq!(short(&layers[1..2], &layers[2..]), ["Deleted gone/deep/", "Added made/empty/"]);
        assert_eq!(short(&layers[..1], &layers[1..]), ["Deleted anew/old/", "Deleted gone/", "Added was-a-file/"]);
        assert!(folders(&layers[..2], &layers[2..]).iter().all(|change| change.folder));

        // Taken into a copy of the folder: it is made what the box holds. A folder that got a file out here since is
        // not removed, and nothing in it is.
        let into = dir.join("into");
        assert!(std::process::Command::new("cp").arg("-r").arg(&folder).arg(&into).status().unwrap().success());
        write(into.join("anew/old/mine"), "written out here since");
        let mut all = between(&layers[..2], &layers[2..]);
        all.extend(folders(&layers[..2], &layers[2..]));
        assert_eq!(take(&all, &into).unwrap(), (1, 4));
        assert!(into.join("made/empty").is_dir() && into.join("was-a-file").is_dir() && into.join("emptied").is_dir());
        assert!(!into.join("gone").exists() && into.join("kept/in/file").exists() && into.join("with/file").exists());
        assert!(into.join("anew/old/mine").exists() && !into.join("anew/old/file").exists());
        // A folder is removed from the deepest up and only while it is empty: with a file in it, written since it
        // was looked at, it stays, and so does every folder above the file. A link is no folder to go into.
        let (tree, elsewhere) = (dir.join("tree"), dir.join("elsewhere"));
        fs::create_dir_all(tree.join("a/b/c")).unwrap();
        fs::create_dir_all(tree.join("a/d")).unwrap();
        write(elsewhere.join("kept"), "not the tree's");
        assert!(!holds_files(&tree));
        write(tree.join("a/b/late"), "written since");
        std::os::unix::fs::symlink(&elsewhere, tree.join("a/d/link")).unwrap();
        assert!(holds_files(&tree) && remove_folders(&tree).is_err());
        assert!(tree.join("a/b/late").exists() && elsewhere.join("kept").exists() && tree.join("a/d/link").exists());
        fs::remove_file(tree.join("a/b/late")).unwrap();
        fs::remove_file(tree.join("a/d/link")).unwrap();
        assert!(remove_folders(&tree).is_ok() && !tree.exists() && elsewhere.join("kept").exists());
        // A patch carries no folder, and says so.
        let mut beside = vec![];
        for change in folders(&layers[..2], &layers[2..]) {
            patch(&change, &mut std::io::sink(), &mut |aside| beside.push(aside)).unwrap();
        }
        assert_eq!(beside.len(), 4);
        assert_eq!(beside[1], "gone/ is a folder that was removed, which a patch does not carry");
        assert_eq!(beside[2], "made/empty/ is a folder that was made and holds nothing, which a patch does not carry");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn layers_are_read_as_an_overlay_reads_them() {
        let dir = scratch("stack");
        let (folder, one, two) = (dir.join("folder"), dir.join("one"), dir.join("two"));
        for (file, text) in [
            ("said", "from the folder"),
            ("src/main.rs", "fn main() {}"),
            ("src/old.rs", "old"),
            ("docs/a", "a"),
            ("docs/b", "b"),
            ("lib/x/y", "y"),
        ] {
            write(folder.join(file), text);
        }
        // The first layer changes a file, deletes one, and starts a folder anew with a file of its own.
        write(one.join("src/main.rs"), "fn main() { run() }");
        delete(one.join("src/old.rs"));
        anew(one.join("docs"));
        write(one.join("docs/c"), "c");
        // The second deletes a folder, lays a file where a folder was, and brings back a file the first deleted.
        delete(two.join("docs"));
        write(two.join("lib"), "a file now");
        write(two.join("src/old.rs"), "back");
        write(two.join("new/deep/file"), "new");

        let layers = [two.clone(), one.clone(), folder.clone()];
        let (lower, upper) = (Stack(&layers[1..]), Stack(&layers));
        let text = |stack: &Stack, path: &str| stack.find(Path::new(path)).and_then(|(at, _)| fs::read_to_string(at).ok());
        // Over the folder and the first layer.
        assert_eq!(text(&lower, "src/main.rs").as_deref(), Some("fn main() { run() }"));
        assert_eq!(
            (text(&lower, "src/old.rs"), text(&lower, "docs/a"), text(&lower, "docs/c").as_deref()),
            (None, None, Some("c"))
        );
        assert_eq!(text(&lower, "said").as_deref(), Some("from the folder"));
        let names = |stack: &Stack, folder: &str| -> Vec<String> {
            stack.names(Path::new(folder)).into_iter().map(|name| name.to_string_lossy().into_owned()).collect()
        };
        assert_eq!(names(&lower, "docs"), ["c"]);
        assert_eq!(names(&lower, "src"), ["main.rs"]);
        assert_eq!(names(&lower, ""), ["docs", "lib", "said", "src"]);
        // And over all three.
        assert_eq!(
            (text(&upper, "docs/c"), text(&upper, "lib/x/y"), text(&upper, "lib").as_deref()),
            (None, None, Some("a file now"))
        );
        assert_eq!(text(&upper, "src/old.rs").as_deref(), Some("back"));
        assert_eq!(names(&upper, ""), ["lib", "new", "said", "src"]);
        assert_eq!(names(&upper, "src"), ["main.rs", "old.rs"]);
        assert!(names(&upper, "docs").is_empty() && names(&upper, "lib").is_empty());

        // What changed from the folder to now, from the folder to the first layer, and from the first to the second.
        let short = |upper: &[PathBuf], lower: &[PathBuf]| -> Vec<String> {
            between(upper, lower).iter().map(|change| format!("{:?} {}", change.how, change.path.display())).collect()
        };
        assert_eq!(
            short(&layers[..2], &layers[2..]),
            [
                "Deleted docs/a",
                "Deleted docs/b",
                "Added lib",
                "Deleted lib/x/y",
                "Added new/deep/file",
                "Changed src/main.rs",
                "Changed src/old.rs"
            ]
        );
        assert_eq!(
            short(&layers[1..2], &layers[2..]),
            ["Deleted docs/a", "Deleted docs/b", "Added docs/c", "Changed src/main.rs", "Deleted src/old.rs"]
        );
        assert_eq!(
            short(&layers[..1], &layers[1..]),
            ["Deleted docs/c", "Added lib", "Deleted lib/x/y", "Added new/deep/file", "Added src/old.rs"]
        );
        // A file that was written again with what it held is no change, and one whose mode changed is.
        let three = dir.join("three");
        write(three.join("said"), "from the folder");
        write(three.join("src/main.rs"), "fn main() {}");
        let all = [three.clone(), folder.clone()];
        fs::set_permissions(three.join("src/main.rs"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(folder.join("src/main.rs"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(three.join("said"), fs::metadata(folder.join("said")).unwrap().permissions()).unwrap();
        assert_eq!(short(&all[..1], &all[1..]), ["Changed src/main.rs"]);
        // Nothing under it: everything is new.
        assert_eq!(short(&all[..1], &[]), ["Added said", "Added src/main.rs"]);
        // A folder that starts anew hides what the layers below hold in the folders it has, at any depth.
        let (upper, lower) = (dir.join("upper"), dir.join("lower"));
        write(lower.join("a/b/below"), "below");
        anew(upper.join("a"));
        write(upper.join("a/b/above"), "above");
        let both = [upper, lower];
        assert_eq!(names(&Stack(&both), "a/b"), ["above"]);
        assert_eq!(short(&both[..1], &both[1..]), ["Added a/b/above", "Deleted a/b/below"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn changes_are_written_into_a_folder_and_never_through_a_link() {
        let dir = scratch("take");
        let (folder, top, outside) = (dir.join("folder"), dir.join("top"), dir.join("outside"));
        for (file, text) in [("said", "one"), ("gone", "was here"), ("lib/x/y", "y"), ("lib/x/z", "z"), ("kept/k", "k")] {
            write(folder.join(file), text);
        }
        fs::create_dir_all(&outside).unwrap();
        // The box changed a file, deleted one, laid a file where a folder was, and made a program, a file that is
        // not text, a link, and a file in a new folder.
        write(top.join("said"), "two");
        delete(top.join("gone"));
        write(top.join("lib"), "a file now");
        write(top.join("tool"), "#!/bin/sh\n");
        fs::set_permissions(top.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(top.join("blob"), [0u8, 159, 146, 150]).unwrap();
        std::os::unix::fs::symlink("said", top.join("link")).unwrap();
        write(top.join("new/deep/file"), "new");
        let changes = between(std::slice::from_ref(&top), std::slice::from_ref(&folder));
        // Into a copy of the folder first, as `--to` does.
        let copy = dir.join("copy");
        assert!(std::process::Command::new("cp").arg("-r").arg(&folder).arg(&copy).status().unwrap().success());
        for into in [&copy, &folder] {
            assert_eq!(take(&changes, into), Ok((6, 3)));
            let text = |file: &str| fs::read_to_string(into.join(file)).unwrap();
            assert_eq!(
                (text("said"), text("lib"), text("new/deep/file"), text("kept/k")),
                ("two".into(), "a file now".into(), "new".into(), "k".into())
            );
            assert_eq!(fs::read(into.join("blob")).unwrap(), [0u8, 159, 146, 150]);
            assert_eq!(into.join("tool").metadata().unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(fs::read_link(into.join("link")).unwrap(), Path::new("said"));
            assert!(!into.join("gone").exists());
        }
        // The folder holds what the box holds now, so nothing is left that differs.
        assert!(between(std::slice::from_ref(&top), std::slice::from_ref(&folder)).is_empty());
        // A folder on the way that is a link by now is not written through, and nothing behind it is deleted.
        let (linked, top) = (dir.join("linked"), dir.join("top2"));
        fs::create_dir_all(&linked).unwrap();
        write(outside.join("old"), "outside");
        std::os::unix::fs::symlink(&outside, linked.join("sub")).unwrap();
        write(top.join("sub/new"), "x");
        let through = [
            Change {
                how: How::Added,
                folder: false,
                path: "sub/new".into(),
                before: None,
                after: Some(top.join("sub/new")),
            },
            Change {
                how: How::Deleted,
                folder: false,
                path: "sub/old".into(),
                before: Some(outside.join("old")),
                after: None,
            },
        ];
        let said = take(&through, &linked).unwrap_err();
        assert!(said.contains("nothing is written through a link"), "{said}");
        assert!(outside.join("old").exists() && !outside.join("new").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_change_is_written_as_a_patch_that_applies_where_the_folder_is() {
        let dir = scratch("patch");
        let (folder, top) = (dir.join("folder"), dir.join("top"));
        write(folder.join("said"), "one\ntwo\nthree\n");
        write(folder.join("gone"), "was here\n");
        write(folder.join("with space"), "a\n");
        write(top.join("said"), "one\n2\nthree\n");
        write(top.join("new/file"), "new\n");
        write(top.join("with space"), "b\n");
        write(top.join("tool"), "#!/bin/sh\n");
        fs::set_permissions(top.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(top.join("blob"), [0u8, 159, 146, 150, 0, 1]).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", top.join("link")).unwrap();
        delete(top.join("gone"));
        // A name that would write lines of its own into a patch, and a pipe where a link was.
        write(top.join("sly\n--- a/said\n+++ b/said"), "x\n");
        std::os::unix::fs::symlink("said", folder.join("pipe")).unwrap();
        let pipe = std::ffi::CString::new(top.join("pipe").as_os_str().as_bytes()).unwrap();
        // SAFETY: a string that ends in a zero.
        assert_eq!(unsafe { libc::mknod(pipe.as_ptr(), libc::S_IFIFO | 0o644, 0) }, 0);
        let (mut out, mut aside) = (vec![], vec![]);
        for change in between(std::slice::from_ref(&top), std::slice::from_ref(&folder)) {
            patch(&change, &mut out, &mut |said| aside.push(said)).unwrap();
        }
        let out = String::from_utf8(out).unwrap();
        let want = "--- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-was here\n\
                    --- /dev/null\n+++ b/new/file\n@@ -0,0 +1 @@\n+new\n\
                    --- a/said\n+++ b/said\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n\
                    --- /dev/null\n+++ b/tool\n@@ -0,0 +1 @@\n+#!/bin/sh\n\
                    --- a/with space\t\n+++ b/with space\t\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(out, want);
        // A link is said and not followed: nothing of the file it leads to is in the patch.
        assert_eq!(
            aside,
            [
                "blob is not text, which a patch does not carry",
                "link is a link to /etc/passwd now, which a patch does not carry",
                "pipe is neither a file nor a link, which a patch does not carry",
                "sly\\n--- a/said\\n+++ b/said has a line break or the like in its name, which a patch does not carry",
                "tool is new and may be run as a program, which a patch does not say: `chmod +x` it after",
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

//! What a box changed between two moments: the files that were added, changed and deleted, and for its work the
//! same as a patch.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What one layer says of a path.
enum Says {
    /// Nothing: the layers below decide.
    Nothing,
    /// That there is nothing there, whatever the layers below hold: it was deleted, a file lies where a folder
    /// would have to be, or a folder on the way starts anew and does not have it.
    Gone,
    /// What is there, and whether it is a folder that starts anew, so that it holds nothing of the layers below.
    Has(Box<(PathBuf, fs::Metadata)>, bool),
}

fn deleted(is: &fs::Metadata) -> bool {
    is.file_type().is_char_device() && is.rdev() == 0
}

/// What one layer says of whatever lies in a folder.
#[derive(Clone, Copy)]
enum Within {
    /// The folder is there, and whether it or one above it starts anew.
    Folder(bool),
    Nothing,
    Gone,
}

/// Layers as one tree, the highest first, with what was found out of their folders: for one reading of layers that
/// nobody writes to meanwhile.
pub struct Stack<'a> {
    layers: &'a [PathBuf],
    folders: Vec<RefCell<HashMap<PathBuf, Within>>>,
}

impl<'a> Stack<'a> {
    pub fn of(layers: &'a [PathBuf]) -> Stack<'a> {
        Stack { layers, folders: layers.iter().map(|_| RefCell::default()).collect() }
    }
}

impl Stack<'_> {
    fn within(&self, layer: usize, folder: &Path) -> Within {
        let Some(above) = folder.parent() else { return Within::Folder(false) };
        if let Some(known) = self.folders[layer].borrow().get(folder) {
            return *known;
        }
        let is = match self.says(layer, folder, above) {
            Says::Nothing => Within::Nothing,
            Says::Has(found, anew) if found.1.is_dir() => Within::Folder(anew),
            Says::Gone | Says::Has(..) => Within::Gone,
        };
        self.folders[layer].borrow_mut().insert(folder.to_path_buf(), is);
        is
    }

    /// What a layer says of a path in the folder `above`.
    fn says(&self, layer: usize, path: &Path, above: &Path) -> Says {
        let anew = match self.within(layer, above) {
            Within::Folder(anew) => anew,
            Within::Nothing => return Says::Nothing,
            Within::Gone => return Says::Gone,
        };
        let at = self.layers[layer].join(path);
        match at.symlink_metadata() {
            Err(_) if anew => Says::Gone,
            Err(_) => Says::Nothing,
            Ok(is) if deleted(&is) => Says::Gone,
            Ok(is) => {
                let anew = anew || is.is_dir() && crate::boxes::made_anew(&at);
                Says::Has(Box::new((at, is)), anew)
            }
        }
    }

    /// What each layer says of a path, the highest first.
    fn all_say(&self, path: &Path) -> impl Iterator<Item = Says> {
        (0..self.layers.len()).map(move |layer| match path.parent() {
            Some(above) => self.says(layer, path, above),
            None => {
                let at = self.layers[layer].clone();
                at.symlink_metadata().map_or(Says::Nothing, |is| Says::Has(Box::new((at, is)), false))
            }
        })
    }

    /// What lies at a path: the file, link or folder of the highest layer that has one there, unless a layer above
    /// says it is gone.
    pub fn find(&self, path: &Path) -> Option<(PathBuf, fs::Metadata)> {
        for says in self.all_say(path) {
            match says {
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
        for says in self.all_say(folder) {
            match says {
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

    /// Every folder at a path or below it, by its path from the top.
    fn folders(&self, path: &Path, all: &mut BTreeSet<PathBuf>) {
        if self.find(path).is_some_and(|(_, is)| is.is_dir()) {
            all.insert(path.to_path_buf());
            for name in self.names(path) {
                self.folders(&path.join(name), all);
            }
        }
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
#[derive(Debug, Clone)]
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

/// What is done with a change when a box's work is taken out, by what git makes of it outside.
#[derive(Debug, PartialEq, Eq)]
pub enum OfGit {
    /// It is no file of git's own, or one that holds commits, branches or the index.
    Taken,
    /// Git may run it or be set by it, or it is not known, and a repository is whole without it.
    Left,
    /// What the folder has stays: a repository is whole with it, and it may hold what the box never saw.
    Kept,
    /// It would lead git elsewhere, lose commits, or leave the repository in two minds: this is why.
    Torn(&'static str),
}

/// The folder a box's work goes into, and what is known of it beside the box.
pub struct Goes<'g> {
    pub into: &'g Path,
    /// That the changes are told by the folder as it is now, and not by a moment that was kept.
    pub live: bool,
    /// When the folder last held what the box knew of it: when the box was made, or its work last taken.
    pub since: Option<std::time::SystemTime>,
    /// That they are all that the box did, on their way into its own folder: that then has what they go on from.
    pub whole: bool,
    /// The commit that git stood at when what is told began, where that is not how the box began.
    pub stood: Option<String>,
    /// The box's own folder, as it is now: what is told by it is no moment that was kept.
    pub own: Option<PathBuf>,
    /// What the box last gave the folder, by path, as `state` tells it: at least where git stood.
    pub gave: BTreeMap<PathBuf, String>,
}

impl Goes<'_> {
    /// Whether the box knows what the folder holds at a path: nothing was written there since the two knew the same, or
    /// it is what the box gave.
    fn known(&self, path: &Path) -> bool {
        self.whole && self.untouched(path) || self.gave_it(path)
    }

    fn untouched(&self, path: &Path) -> bool {
        let is = self.into.join(path).symlink_metadata();
        self.since.is_some_and(|since| is.is_ok_and(|is| changed_at(&is) <= since))
    }

    fn gave_it(&self, path: &Path) -> bool {
        let at = self.into.join(path);
        self.gave.get(path).is_some_and(|gave| !gave.is_empty() && *gave == state(&at))
    }

    /// What a file held at the earlier moment, where that is one that was kept.
    fn kept(&self, change: &Change) -> Option<String> {
        let before = change.before.as_deref().filter(|_| !self.live)?;
        text(before).filter(|_| self.own.as_ref().is_none_or(|own| own.join(&change.path) != before))
    }
}

/// Whether a path lies in what git keeps of a repository.
pub fn is_gits(path: &Path) -> bool {
    in_a_repository(path).is_some()
}

/// Whether a file says where git stands in a repository: at which commits, on which branch, with what staged.
fn says_where(path: &Path) -> bool {
    let Some((_, within)) = in_a_repository(path) else { return false };
    let any = |name: &str| within.iter().any(|part| part == name);
    let ends = ["HEAD", "packed-refs", "index", "tables.list"].iter().any(|name| within.ends_with(name));
    !any("objects") && (within.ends_with("logs/HEAD") || !any("logs") && (ends || any("refs")))
}

/// What lies at a path, in short: nothing, a link and where it leads, a file's checksum and mode, or something else.
fn state(at: &Path) -> String {
    let Ok(is) = at.symlink_metadata() else { return String::new() };
    if at.file_name().is_some_and(|name| name == "index")
        && is.is_file()
        && is.len() < 1 << 30
        && let Some(staged) = fs::read(at).ok().and_then(|index| staged(&index))
    {
        return staged;
    }
    match (sum(at), fs::read_link(at)) {
        (Some(sum), _) => format!("{sum} {:o}", is.permissions().mode() & 0o7777),
        (None, Ok(to)) => format!("-> {}", to.display()),
        (None, Err(_)) => "?".to_string(),
    }
}

/// What an index of git's has staged, as one checksum: each file's name, mode and content, and not when git last looked
/// at it, which every `git status` writes anew. None for what is no whole index.
fn staged(index: &[u8]) -> Option<String> {
    fn read(index: &[u8], of_a_sum: usize) -> Option<ring::digest::Digest> {
        let number = |at: usize| Some(u32::from_be_bytes(index.get(at..at + 4)?.try_into().ok()?));
        let (version, count) = (number(4)?, number(8)?);
        if index.get(..4)? != b"DIRC" || !(2..=4).contains(&version) {
            return None;
        }
        let mut all = ring::digest::Context::new(&ring::digest::SHA256);
        let (mut at, mut name) = (12, vec![]);
        for _ in 0..count {
            let begins = at;
            all.update(index.get(at + 24..at + 28)?);
            at += 40;
            all.update(index.get(at..at + of_a_sum)?);
            at += of_a_sum;
            let flags = u16::from_be_bytes(index.get(at..at + 2)?.try_into().ok()?);
            at += 2;
            all.update(&(flags & 0xb000).to_be_bytes());
            if flags & 0x4000 != 0 {
                all.update(index.get(at..at + 2).filter(|_| version > 2)?);
                at += 2;
            }
            if version == 4 {
                let mut byte = *index.get(at)?;
                let mut less = usize::from(byte & 127);
                while byte & 128 != 0 {
                    at += 1;
                    byte = *index.get(at)?;
                    less = less.checked_add(1)?.checked_mul(128)? | usize::from(byte & 127);
                }
                at += 1;
                name.truncate(name.len().checked_sub(less)?);
            } else {
                name.clear();
            }
            let long = index.get(at..)?.iter().position(|byte| *byte == 0)?;
            name.extend_from_slice(&index[at..at + long]);
            at += long + 1;
            if version < 4 {
                at = begins + (at - 1 - begins + 8) / 8 * 8;
            }
            if name.is_empty() || name.len() > libc::PATH_MAX as usize {
                return None;
            }
            all.update(&(name.len() as u64).to_be_bytes());
            all.update(&name);
        }
        while at + of_a_sum < index.len() {
            if index.get(at..at + 4)? == b"link" {
                return None;
            }
            at = at.checked_add(8)?.checked_add(number(at + 4)? as usize)?;
        }
        (at + of_a_sum == index.len()).then(|| all.finish())
    }
    let sum = read(index, 20).or_else(|| read(index, 32))?;
    Some(format!("staged {}", sum.as_ref().iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
}

/// Where git stands in the folder itself before anything was taken into it: what is staged there.
pub fn stands(folder: &Path) -> BTreeMap<PathBuf, String> {
    let index = Path::new(".git/index");
    let is = state(&folder.join(index));
    [(index.to_path_buf(), is)].into_iter().filter(|(_, is)| !is.is_empty()).collect()
}

/// What a take gave a folder, each file as `state` tells it: `all` of them, or those that say where git stands.
pub fn given(work: &[Change], all: bool) -> Vec<(PathBuf, String)> {
    let of = work.iter().filter(|change| !change.folder && (all || says_where(&change.path)));
    of.map(|change| (change.path.clone(), change.after.as_deref().map(state).unwrap_or_default())).collect()
}

/// What a box on a copy of its folder put back since a take, so that it is no change to the copy any more: each file
/// that lies in the folder as the box gave it, and in the copy otherwise.
pub fn put_back(gave: &BTreeMap<PathBuf, String>, work: &[Change], copy: &Path, into: &Path) -> Vec<Change> {
    let lies = |top: &Path, path: &Path| {
        let real = |above: &Path| top.join(above).symlink_metadata().is_ok_and(|is| is.is_dir());
        if path.ancestors().skip(1).all(real) { state(&top.join(path)) } else { String::new() }
    };
    let is_folder = |at: &Path| at.symlink_metadata().is_ok_and(|is| is.is_dir());
    let changed: BTreeSet<&Path> = work.iter().filter(|change| !change.folder).map(|change| change.path.as_path()).collect();
    let mut back = vec![];
    for (path, gave) in gave.iter().filter(|(path, _)| !changed.contains(path.as_path())) {
        let (here, first) = (into.join(path), copy.join(path));
        let (is, was) = (lies(into, path), lies(copy, path));
        let under_a_folder = gave.is_empty() && is == "?" && is_folder(&here) && !["", "?"].contains(&was.as_str());
        if !under_a_folder && (is != *gave || is == "?" || is == was || was == "?" && !is_folder(&first)) {
            continue;
        }
        let how = match (is.is_empty(), was.is_empty() || was == "?") {
            (true, true) => continue,
            (_, true) => How::Deleted,
            (true, _) => How::Added,
            _ => How::Changed,
        };
        let before = (!is.is_empty() && !under_a_folder).then_some(here);
        let after = (how != How::Deleted).then_some(first);
        back.push(Change { how, folder: false, path: path.clone(), before, after });
    }
    let within = |at: &&Path| in_a_repository(at).is_some() && !at.ends_with("logs");
    let tops: BTreeSet<&Path> = back.iter().flat_map(|change| change.path.ancestors().skip(1)).filter(within).collect();
    let is_there = |top: &Path, below: &Path| top.join(below).join("HEAD").symlink_metadata().is_ok();
    let gone_on_with: Vec<PathBuf> = tops
        .into_iter()
        .filter(|top| is_there(into, top) && !is_there(copy, top) && stands_elsewhere(into, top, gave))
        .map(|top| if top.ends_with(".git") { top.parent().unwrap_or(top) } else { top }.to_path_buf())
        .collect();
    back.retain(|change| !gone_on_with.iter().any(|top| change.path.starts_with(top)));
    let deleted: Vec<PathBuf> =
        back.iter().filter(|change| change.how == How::Deleted).map(|change| change.path.clone()).collect();
    let deleted: BTreeSet<&Path> = deleted.iter().map(PathBuf::as_path).collect();
    back.retain(|change| !is_folder(&into.join(&change.path)) || !keeps_files(into, &change.path, &deleted));
    let in_the_way = |above: &Path| {
        let is = into.join(above).symlink_metadata();
        is.is_ok_and(|is| !is.is_dir()) && !deleted.contains(above)
    };
    back.retain(|change| change.how == How::Deleted || !change.path.ancestors().skip(1).any(in_the_way));
    back
}

/// Whether git stands somewhere else in a repository of the folder than where a box put it.
fn stands_elsewhere(into: &Path, below: &Path, gave: &BTreeMap<PathBuf, String>) -> bool {
    fs::read_dir(into.join(below)).into_iter().flatten().flatten().any(|entry| {
        let path = below.join(entry.file_name());
        match entry.file_type() {
            Ok(is) if is.is_dir() => entry.file_name() != "objects" && stands_elsewhere(into, &path, gave),
            _ => says_where(&path) && gave.get(&path) != Some(&state(&into.join(&path))),
        }
    })
}

/// Whether a repository of the folder has an object of git's, or is given it by what is taken: also where that can't be
/// told, since the folder's repository has some of its objects elsewhere.
fn has(top: &Path, object: &str, files: &BTreeMap<&Path, &Change>, goes: &Goes) -> bool {
    let objects = top.join("objects");
    if !object.is_ascii() || object.len() < 40 {
        return true;
    }
    let loose = objects.join(&object[..2]).join(&object[2..]);
    let there = |path: &Path| goes.into.join(path).symlink_metadata().is_ok();
    let taken = |path: &Path| files.get(path).is_some_and(|change| change.after.is_some());
    if there(&loose) || taken(&loose) || there(&objects.join("info/alternates")) || !there(&objects) {
        return true;
    }
    let packs = fs::read_dir(goes.into.join(objects.join("pack"))).into_iter().flatten().flatten().map(|pack| pack.path());
    let new = files.values().filter(|change| change.path.starts_with(&objects)).filter_map(|change| change.after.clone());
    packs
        .chain(new)
        .filter(|at| at.extension().is_some_and(|kind| kind == "idx"))
        .any(|at| in_a_pack(&at, object) != Some(false))
}

/// Whether the index of a pack names an object: none for an index that can't be read.
fn in_a_pack(at: &Path, object: &str) -> Option<bool> {
    use std::os::unix::fs::FileExt;
    let sum: Option<Vec<u8>> =
        (0..object.len() / 2).map(|n| u8::from_str_radix(&object[2 * n..2 * n + 2], 16).ok()).collect();
    let sum = sum?;
    at.symlink_metadata().ok().filter(fs::Metadata::is_file)?;
    let index = fs::File::open(at).ok()?;
    let mut head = [0u8; 8];
    index.read_exact_at(&mut head, 0).ok()?;
    let number = |at: u64| -> Option<u64> {
        let mut four = [0u8; 4];
        index.read_exact_at(&mut four, at).ok()?;
        Some(u64::from(u32::from_be_bytes(four)))
    };
    if head != [0xff, b't', b'O', b'c', 0, 0, 0, 2] {
        return None;
    }
    let first = u64::from(sum[0]);
    let (mut low, mut high) = (if first == 0 { 0 } else { number(8 + 4 * (first - 1))? }, number(8 + 4 * first)?);
    while low < high {
        let middle = low + (high - low) / 2;
        let mut is = vec![0u8; sum.len()];
        index.read_exact_at(&mut is, 8 + 1024 + middle * sum.len() as u64).ok()?;
        match is.cmp(&sum) {
            std::cmp::Ordering::Equal => return Some(true),
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    Some(false)
}

/// Sorts what a box changed, as it is about to be written into a folder.
pub fn of_git<'c>(changes: &'c [Change], goes: &Goes) -> Vec<(&'c Change, OfGit)> {
    let heads = changes.iter().filter(|change| change.how == How::Deleted && change.path.ends_with("HEAD"));
    let gone: BTreeSet<&Path> = heads.filter_map(|change| change.path.parent()).collect();
    let (mut tops, mut buried) = (BTreeSet::new(), BTreeSet::new());
    let mut all: Vec<(&Change, OfGit)> = vec![];
    for change in changes {
        let mut top = PathBuf::new();
        let mut of = sorted(change, goes.into, &gone, &mut top);
        if matches!(of, OfGit::Torn(_)) && is_there_already(change, goes.into) {
            of = OfGit::Taken;
        }
        if gone.contains(top.as_path()) {
            buried.insert(&change.path);
        } else if of == OfGit::Taken && !top.as_os_str().is_empty() && change.path != top {
            tops.insert(top);
        }
        all.push((change, of));
    }
    let files: BTreeMap<&Path, &Change> =
        changes.iter().filter(|change| !change.folder).map(|change| (change.path.as_path(), change)).collect();
    for top in &tops {
        for (path, of) in held_against(top, &files, goes) {
            if let Some(found) = all.iter_mut().find(|(change, _)| change.path == path && !change.folder) {
                found.1 = of;
            }
        }
    }
    let gone_on_with = |change: &Change| {
        let (at, here) = (goes.into.join(&change.path), change.how == How::Deleted && !change.folder);
        let as_kept = || goes.kept(change).is_some_and(|kept| text(&at) == Some(kept));
        let where_it_stands = says_where(&change.path) && !change.path.ends_with("index");
        here && where_it_stands
            && at.symlink_metadata().is_ok()
            && !goes.untouched(&change.path)
            && !goes.gave_it(&change.path)
            && !as_kept()
    };
    for (change, of) in all.iter_mut().filter(|(_, of)| *of == OfGit::Taken) {
        if buried.contains(&change.path) && gone_on_with(change) {
            *of = OfGit::Torn("is of a repository that the box deleted, and it may hold what the box does not know");
        }
    }
    let of_git = |change: &Change| in_a_repository(&change.path).is_some();
    let made = changes.iter().filter(|change| change.how != How::Deleted && change.path.ends_with(".git/HEAD"));
    for new in made.filter_map(|change| change.path.parent()?.parent()) {
        let there = |of: &(&Change, OfGit)| of.0.path.starts_with(new) && of_git(of.0);
        let is_new = !new.as_os_str().is_empty() && goes.into.join(new).join(".git").symlink_metadata().is_err();
        if is_new && all.iter().any(|of| there(of) && matches!(of.1, OfGit::Torn(_))) {
            all.iter_mut().filter(|of| there(of)).for_each(|of| of.1 = OfGit::Left);
        }
    }
    all
}

/// Whether the folder holds already what a change would write there.
fn is_there_already(change: &Change, into: &Path) -> bool {
    let at = |path: PathBuf| path.symlink_metadata().ok().map(|is| (path, is));
    let (here, new) = (at(into.join(&change.path)), change.after.clone().and_then(at));
    here.zip(new).is_some_and(|(here, new)| same(&here, &new))
}

/// How a path that was left out is named: the whole `.git` where the folder has none of it.
pub fn left_as(path: &Path, into: &Path) -> PathBuf {
    let whole = in_a_repository(path).map(|(top, _)| top).filter(|top| into.join(top).symlink_metadata().is_err());
    whole.unwrap_or_else(|| path.to_path_buf())
}

/// The commit that git stood at last by a log of its `HEAD`.
pub fn stood_at(log: &Path) -> Option<String> {
    let last = text(log)?;
    last.lines().last()?.split(' ').nth(1).filter(|commit| commit.bytes().any(|digit| digit != b'0')).map(String::from)
}

/// What a plain file holds, as text: nothing of a link or of what would have to be waited for.
fn text(at: &Path) -> Option<String> {
    at.symlink_metadata().ok().filter(fs::Metadata::is_file)?;
    fs::read(at).ok().map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
}

/// What in one repository can't be written as the box has it, for what the folder holds by now.
fn held_against(top: &Path, files: &BTreeMap<&Path, &Change>, goes: &Goes) -> Vec<(PathBuf, OfGit)> {
    let here = |path: &Path| text(&goes.into.join(path));
    let after = |path: &Path| match files.get(path) {
        Some(change) => change.after.as_deref().and_then(text),
        None => here(path),
    };
    let before = |path: &Path| match files.get(path) {
        Some(change) => change.before.as_deref().and_then(text),
        None => here(path),
    };
    let kept = |path: &Path| files.get(path).and_then(|change| goes.kept(change));
    let below = |folder: &str| {
        let folder = top.join(folder);
        files.keys().filter(move |path| path.starts_with(&folder)).copied()
    };
    let within = || files.values().filter(|change| change.path.starts_with(top));
    let (head, packed, tables) = (top.join("HEAD"), top.join("packed-refs"), top.join("reftable/tables.list"));
    if after(&head).is_none()
        && let Some(change) = within().find(|change| change.how != How::Deleted)
    {
        return vec![(change.path.clone(), OfGit::Torn("is of a repository that your folder does not have"))];
    }

    let logs = || files.values().filter(|c| c.path.starts_with(top) && c.path.iter().any(|part| part == "logs"));
    let mut seen = BTreeSet::new();
    for log in logs() {
        let was = goes.kept(log).unwrap_or_default();
        let was: BTreeSet<&str> = was.lines().collect();
        for line in log.after.as_deref().and_then(text).unwrap_or_default().lines().filter(|line| !was.contains(line)) {
            seen.extend(line.split(' ').take(2).map(String::from));
        }
    }
    let refs = |text: Option<String>| -> BTreeMap<String, String> {
        let text = text.unwrap_or_default();
        let lines = text.lines().filter(|line| !line.starts_with(['#', '^']));
        lines.filter_map(|line| line.split_once(' ')).map(|(at, name)| (name.to_string(), at.to_string())).collect()
    };
    let (ours, theirs, first) = (refs(here(&packed)), refs(after(&packed)), refs(kept(&packed)));
    let stands_at = here(&head).and_then(|is| match is.strip_prefix("ref: ") {
        Some(branch) => here(&top.join(branch)).or(ours.get(branch).cloned()),
        None => Some(is),
    });
    let log = top.join("logs/HEAD");
    if !goes.live && files.contains_key(log.as_path()) {
        let was = before(&log).unwrap_or_default();
        let stood = was.lines().last().and_then(|line| line.split(' ').nth(1));
        let had = |commit: &str| stands_at.as_deref() == Some(commit) || here(&log).unwrap_or_default().contains(commit);
        if stood.is_some_and(|commit| !had(commit)) {
            return vec![(log, OfGit::Torn("goes on from a commit that your folder never had"))];
        }
    }

    let (index, mut stays) = (top.join("index"), vec![]);
    let with_the_index = || {
        let merging = ["index", "MERGE_HEAD", "MERGE_MSG", "MERGE_MODE", "CHERRY_PICK_HEAD", "REVERT_HEAD"];
        let there = merging.map(|name| top.join(name)).into_iter().filter(|path| files.contains_key(path.as_path()));
        there.map(|path| (path, OfGit::Kept)).collect::<Vec<_>>()
    };
    let lacks = |commit: &String| !goes.whole && top == Path::new(".git") && !has(top, commit, files, goes);
    if goes.stood.as_ref().is_some_and(lacks) {
        let stands = |change: &&&Change| change.how != How::Deleted && says_where(&change.path) && change.path != index;
        if let Some(change) = within().find(stands) {
            return vec![(change.path.clone(), OfGit::Torn("goes on from a commit that your folder does not have"))];
        }
        stays.extend(with_the_index());
    }
    if !goes.whole {
        let stood_at = below("refs").filter_map(|path| kept(path).map(|commit| (path.to_path_buf(), vec![commit])));
        let (was, ours) = (kept(&log).unwrap_or_default(), here(&log).unwrap_or_default());
        let new = files.get(log.as_path()).and_then(|change| change.after.as_deref()).and_then(text).unwrap_or_default();
        let went = |line: &&str| line.contains("\tcheckout: ") && !was.contains(line) && !ours.contains(line);
        let went = new.lines().filter(went).flat_map(|line| line.split(' ').take(2)).map(String::from).collect();
        for (path, commits) in stood_at.chain([(log.clone(), went)]) {
            let lacks = |commit: &String| !commit.starts_with("ref:") && !has(top, commit, files, goes);
            if commits.iter().any(lacks) {
                return vec![(path, OfGit::Torn("goes on from a commit that your folder does not have"))];
            }
        }
    }

    let mut names: BTreeSet<PathBuf> = below("refs").map(Path::to_path_buf).collect();
    names.insert(head.clone());
    if files.contains_key(packed.as_path()) {
        names.extend(ours.keys().map(|name| top.join(name)));
    }
    for path in &names {
        let name = path.strip_prefix(top).unwrap_or(path).display().to_string();
        let (loose, held) = (here(path), if here(path).is_some() { path } else { &packed });
        let Some(is) = loose.or(ours.get(&name).cloned()).filter(|is| !is.starts_with("ref:")) else { continue };
        let will_be = after(path).or(theirs.get(&name).cloned());
        let known = will_be.as_ref() == Some(&is)
            || will_be.is_none() && goes.untouched(held)
            || kept(path).or(first.get(&name).cloned()).as_ref() == Some(&is)
            || seen.contains(&is)
            || goes.known(held);
        if !known {
            let at = if files.contains_key(path.as_path()) { path } else { &packed };
            return vec![(at.clone(), OfGit::Torn("would take a branch off a commit that the box does not know"))];
        }
    }
    if !goes.whole {
        let packed_too = files.contains_key(packed.as_path()).then(|| theirs.keys().map(|name| top.join(name)));
        for path in below("refs").map(Path::to_path_buf).chain(packed_too.into_iter().flatten()) {
            let name = path.strip_prefix(top).unwrap_or(&path).display().to_string();
            let will_be = after(&path).or(theirs.get(&name).cloned()).filter(|is| !is.starts_with("ref:"));
            let is = here(&path).or(ours.get(&name).cloned());
            if will_be != is && will_be.is_some_and(|commit| !has(top, &commit, files, goes)) {
                let at = if files.contains_key(path.as_path()) { path } else { packed };
                return vec![(at, OfGit::Torn("names a commit that your folder would not have"))];
            }
        }
    }
    let known = !files.contains_key(tables.as_path())
        || here(&tables).is_none()
        || kept(&tables) == here(&tables)
        || goes.known(&tables);
    if !known {
        return vec![(tables, OfGit::Torn("would take a branch off a commit that the box does not know"))];
    }

    if files.contains_key(log.as_path()) && names_more(&goes.into.join(top), &log, files, goes, &kept(&log)) {
        stays.push((log, OfGit::Kept));
    }
    let will_stand_at = after(&head).and_then(|is| match is.strip_prefix("ref: ") {
        Some(branch) => after(&top.join(branch)).or(theirs.get(branch).cloned()),
        None => Some(is),
    });
    if let Some(at) = stands_at.as_ref().and(here(&head)).and_then(|is| Some(top.join(is.strip_prefix("ref: ")?)))
        && will_stand_at.is_none()
        && !files.contains_key(head.as_path())
        && !files.contains_key(tables.as_path())
    {
        let at = if files.contains_key(at.as_path()) { at } else { packed };
        return vec![(at, OfGit::Torn("is the branch that your folder is on, and the box deleted it"))];
    }
    let moves = files.contains_key(tables.as_path()) || stands_at != will_stand_at;
    let staged = goes.into.join(&index).symlink_metadata().is_ok() && !goes.known(&index);
    if files.contains_key(index.as_path()) && staged && !moves {
        stays.extend(with_the_index());
    }
    stays
}

/// Whether the log of what was checked out in the folder names a commit that nothing else of git's would name once the
/// box's log lies there.
fn names_more(top: &Path, log: &Path, files: &BTreeMap<&Path, &Change>, goes: &Goes, kept: &Option<String>) -> bool {
    fn commits(log: &str) -> impl Iterator<Item = &str> {
        log.lines().flat_map(|line| line.split(' ').take(2))
    }
    fn logs(at: &Path, all: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(at).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(is) if is.is_dir() => logs(&entry.path(), all),
                _ => all.push(entry.path()),
            }
        }
    }
    let ours = text(&goes.into.join(log)).unwrap_or_default();
    let theirs = files.get(log).and_then(|change| change.after.as_deref()).and_then(text).unwrap_or_default();
    let mut named: BTreeSet<&str> = commits(&theirs).chain(commits(kept.as_deref().unwrap_or_default())).collect();
    if commits(&ours).all(|commit| named.contains(commit)) {
        return false;
    }
    let mut others = vec![];
    logs(&top.join("logs/refs"), &mut others);
    others.retain(|at| at.strip_prefix(goes.into).is_ok_and(|path| !files.contains_key(path)));
    let others: Vec<String> = others.iter().filter_map(|at| text(at)).collect();
    named.extend(others.iter().flat_map(|log| commits(log)));
    !commits(&ours).all(|commit| named.contains(commit))
}

/// When the kernel last saw a file change, which no program sets.
fn changed_at(is: &fs::Metadata) -> std::time::SystemTime {
    use std::os::unix::fs::MetadataExt;
    std::time::UNIX_EPOCH + std::time::Duration::new(is.ctime().max(0) as u64, is.ctime_nsec().max(0) as u32)
}

fn sorted(change: &Change, into: &Path, gone: &BTreeSet<&Path>, top: &mut PathBuf) -> OfGit {
    const HOLD: [&str; 5] = ["objects", "refs", "logs", "reftable", "lfs"];
    const FILES: [&str; 17] = [
        "HEAD",
        "ORIG_HEAD",
        "FETCH_HEAD",
        "MERGE_HEAD",
        "MERGE_MSG",
        "MERGE_MODE",
        "MERGE_AUTOSTASH",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "REBASE_HEAD",
        "AUTO_MERGE",
        "SQUASH_MSG",
        "description",
        "index",
        "packed-refs",
        "shallow",
        "gc.log",
    ];
    let git = |part: &std::ffi::OsStr| part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case("git~1");
    let parts: Vec<&std::ffi::OsStr> = change.path.iter().collect();
    let Some(at) = parts.iter().position(|part| git(part)) else { return OfGit::Taken };
    let mut within = &parts[at + 1..];
    *top = parts[..=at].iter().collect();
    let deleted = change.how == How::Deleted;
    let is_link = |at: &PathBuf| at.symlink_metadata().is_ok_and(|is| is.file_type().is_symlink());
    if within.is_empty() && !deleted && !change.folder {
        return OfGit::Torn("leads git to a repository elsewhere");
    }
    if !deleted && within.first().is_none_or(|part| *part != "hooks") && change.after.as_ref().is_some_and(is_link) {
        return OfGit::Torn("is a link in what git keeps");
    }
    if within.iter().any(|part| git(part)) {
        return OfGit::Left;
    }
    loop {
        if deleted && gone.contains(top.as_path()) {
            return match () {
                () if top.as_path() == Path::new(".git") => OfGit::Torn("is of a repository that the box deleted"),
                () if top.parent().is_some_and(|within| within.ends_with(".git/worktrees")) => OfGit::Kept,
                () => OfGit::Taken,
            };
        }
        let first = within.first().and_then(|part| part.to_str()).unwrap_or_default();
        let alone = within.len() < 2;
        return match first {
            _ if within.is_empty() => OfGit::Taken,
            "worktrees" if alone && change.folder && deleted => OfGit::Kept,
            "modules" | "worktrees" if alone && change.folder => OfGit::Taken,
            "modules" | "worktrees" if !alone => {
                let real = |n: &usize| {
                    let head = into.join(top.as_path()).join(within[..*n].iter().collect::<PathBuf>()).join("HEAD");
                    head.symlink_metadata().is_ok_and(|is| is.is_file())
                };
                match (2..=within.len()).find(real) {
                    Some(n) => {
                        top.extend(&within[..n]);
                        within = &within[n..];
                        continue;
                    }
                    None if deleted => OfGit::Taken,
                    None => OfGit::Torn("is of a submodule or a worktree that your folder does not have"),
                }
            }
            "objects" | "lfs" if deleted => OfGit::Kept,
            "objects" if within[1..] == ["info", "alternates"] => OfGit::Torn("names a place elsewhere where commits lie"),
            name if HOLD.contains(&name) && (!alone || change.folder) => OfGit::Taken,
            name if alone && (FILES.contains(&name) || name.ends_with("_EDITMSG")) => OfGit::Taken,
            name if alone && (name.starts_with("BISECT_") || name.starts_with("sharedindex.")) => OfGit::Taken,
            "info" if within[1..] == ["refs"] => OfGit::Taken,
            "rebase-merge" | "rebase-apply" | "sequencer" if deleted => OfGit::Taken,
            "rebase-merge" | "rebase-apply" | "sequencer" => {
                OfGit::Torn("is of a rebase or another work of several steps that is not over")
            }
            "gitdir" | "commondir" if !deleted => OfGit::Torn("leads git to a repository elsewhere"),
            "annex" if !deleted => OfGit::Torn("is git-annex's, which is settings and content in one"),
            "config" if alone && !deleted => {
                let of = |at: Option<&Path>| at.and_then(text).map(|text| format(&text)).unwrap_or_default();
                match of(change.after.as_deref()) == of(Some(&into.join(top.as_path()).join("config"))) {
                    true => OfGit::Left,
                    false => OfGit::Torn("says that the repository is kept in another way than yours"),
                }
            }
            _ => OfGit::Left,
        };
    }
}

/// What a configuration of git says of how a repository is kept and where the rest of it is, without which its files
/// can't be read.
fn format(config: &str) -> Vec<String> {
    let mut section = String::new();
    let mut said = vec![];
    for line in config.lines().map(|line| line.trim().to_ascii_lowercase()) {
        let mut line = line.as_str();
        if let Some((name, rest)) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
            (section, line) = (name.trim().to_string(), rest.trim());
        }
        let of_format = ["objectformat", "refstorage", "partialclone"].iter().any(|name| line.starts_with(name));
        if section == "extensions" && of_format || section.starts_with("remote") && line.starts_with("promisor") {
            said.push(line.split_whitespace().collect());
        }
    }
    said
}

/// Whether two files or links hold the same: the same kind, and the same bytes or the same place they lead to.
fn same(before: &(PathBuf, fs::Metadata), after: &(PathBuf, fs::Metadata)) -> bool {
    let ((old, was), (new, is)) = (before, after);
    if was.file_type().is_symlink() || is.file_type().is_symlink() {
        return was.file_type().is_symlink() == is.file_type().is_symlink()
            && fs::read_link(old).ok() == fs::read_link(new).ok();
    }
    if !was.is_file() || !is.is_file() || was.len() != is.len() || was.permissions().mode() != is.permissions().mode() {
        return false;
    }
    let open = |file: &PathBuf| {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY).open(file)
    };
    let (Ok(mut old), Ok(mut new)) = (open(old), open(new)) else { return false };
    let (mut one, mut other) = (vec![0u8; 64 << 10], vec![0u8; 64 << 10]);
    loop {
        match (old.read(&mut one), new.read(&mut other)) {
            (Ok(0), Ok(0)) => return true,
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
            lower.files(&path, all);
            if !deleted(&is) {
                all.insert(path);
            }
        }
    }
}

/// The files and links that differ between two moments of one tree.
pub fn between(upper: &[PathBuf], lower: &[PathBuf]) -> Vec<Change> {
    let both: Vec<PathBuf> = upper.iter().chain(lower).cloned().collect();
    let (was, now) = (Stack::of(lower), Stack::of(&both));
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

/// One file, link or folder of a copy, as it was when the copy was made: for a box whose work is a whole copy of
/// its folder and no layer over it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Was {
    /// Its path from the top of the copy.
    path: String,
    /// The same as bytes written out in hex, where the path is no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bytes: Option<String>,
    /// A folder, a link, a file, or anything else.
    kind: Kind,
    mode: u32,
    size: u64,
    /// Which file it is on its disk, and when the kernel last saw it change in any way: a time that no program
    /// sets.
    file: u64,
    changed: (i64, i64),
    /// When it was last written, as a program may set it: part of what a file is, and of what a mark keeps.
    #[serde(default)]
    written: (i64, i64),
    /// The checksum of what a file holds or of where a link leads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sum: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum Kind {
    Folder,
    Link,
    File,
    /// A pipe by a name, which a copy carries as a pipe of its own.
    Pipe,
    /// A socket or a device, which no copy carries.
    Other,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Was {
    pub fn path(&self) -> PathBuf {
        use std::os::unix::ffi::OsStringExt;
        let Some(hex) = &self.bytes else { return PathBuf::from(&self.path) };
        let byte = |at: usize| u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok();
        PathBuf::from(OsString::from_vec((0..hex.len() / 2).filter_map(byte).collect()))
    }

    /// What lies at a path now, as it would be written down.
    fn of(path: &Path, at: &Path, is: &fs::Metadata) -> Was {
        use std::os::unix::ffi::OsStrExt;
        let kind = match is.file_type() {
            kind if kind.is_dir() => Kind::Folder,
            kind if kind.is_symlink() => Kind::Link,
            kind if kind.is_file() => Kind::File,
            kind if kind.is_fifo() => Kind::Pipe,
            _ => Kind::Other,
        };
        let sum = match kind {
            Kind::File => sum(at),
            Kind::Link => fs::read_link(at)
                .ok()
                .map(|leads| hex(ring::digest::digest(&ring::digest::SHA256, leads.as_os_str().as_bytes()).as_ref())),
            _ => None,
        };
        let text = path.to_str().map(String::from);
        Was {
            bytes: text.is_none().then(|| hex(path.as_os_str().as_bytes())),
            path: text.unwrap_or_else(|| path.to_string_lossy().into_owned()),
            kind,
            mode: is.mode() & 0o7777,
            size: is.len(),
            file: is.ino(),
            changed: (is.ctime(), is.ctime_nsec()),
            written: (is.mtime(), is.mtime_nsec()),
            sum,
        }
    }
}

/// The checksum of what a file holds.
fn sum(file: &Path) -> Option<String> {
    use std::os::unix::fs::OpenOptionsExt;
    let how = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
    let mut file = fs::OpenOptions::new().read(true).custom_flags(how).open(file).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut sum = ring::digest::Context::new(&ring::digest::SHA256);
    let mut read = vec![0u8; 256 << 10];
    loop {
        match file.read(&mut read).ok()? {
            0 => return Some(hex(sum.finish().as_ref())),
            n => sum.update(&read[..n]),
        }
    }
}

/// Every path below a folder with what lies there, a folder before what it holds, in the order of their names.
fn below(root: &Path, path: &Path, all: &mut Vec<(PathBuf, fs::Metadata)>) -> Result<(), String> {
    let folder = root.join(path);
    let cant = |at: &Path, e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => open_it(root, at),
        _ => format!("{} can't be read ({e}), so what the box changed can't be told", at.display()),
    };
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let which = |at: &Path| at.symlink_metadata().map(|is| (is.is_dir(), is.ino()));
    let (before, listed) = (which(&folder), fs::read_dir(&folder));
    let listed = match (before, listed, which(&folder)) {
        (Ok(before), Ok(listed), Ok(after)) if before == after && before.0 => listed,
        (_, Err(e), _) if !gone(&e) => return Err(cant(&folder, e)),
        _ => return Ok(()),
    };
    let mut entries: Vec<fs::DirEntry> = listed.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let is = match entry.path().symlink_metadata() {
            Ok(is) => is,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(cant(&entry.path(), e)),
        };
        let (at, folder) = (path.join(entry.file_name()), is.is_dir());
        all.push((at.clone(), is));
        if folder {
            below(root, &at, all)?;
        }
    }
    Ok(())
}

/// Where a copy holds something, and whether that is a folder. Asked of the copy by its path, what lay in a folder
/// would seem to be there still where the box has put a link in the folder's place that leads to its like.
fn lying(now: &[(PathBuf, fs::Metadata)]) -> BTreeMap<&Path, bool> {
    now.iter().map(|(path, is)| (path.as_path(), is.is_dir())).collect()
}

/// What a copy holds, written down when it is made: every file is read once for its checksum.
pub fn began(copy: &Path) -> Result<Vec<Was>, String> {
    let mut all = vec![];
    below(copy, Path::new(""), &mut all)?;
    Ok(all.iter().map(|(path, is)| Was::of(path, &copy.join(path), is)).collect())
}

/// Keeps what `began` gave, one line each, and reads it again.
pub fn keep(was: &[Was], at: &Path) -> Result<(), String> {
    let lines: Vec<String> = was.iter().filter_map(|was| serde_json::to_string(was).ok()).collect();
    fs::write(at, lines.join("\n")).map_err(|e| format!("{}: {e}", at.display()))
}

pub fn kept(at: &Path) -> Result<Vec<Was>, String> {
    let lines = fs::read_to_string(at).map_err(|e| format!("{}: {e}", at.display()))?;
    lines.lines().map(|line| serde_json::from_str(line).map_err(|e| format!("{}: {e}", at.display()))).collect()
}

/// What a copy holds that it did not when it was written down, and what it held then and no longer does: paths from
/// its top, each with whether it is a folder.
pub type Since = (Vec<(PathBuf, bool)>, Vec<(PathBuf, bool)>);

pub fn since(was: &[Was], copy: &Path) -> Result<Since, String> {
    use std::collections::BTreeMap;
    let then: BTreeMap<PathBuf, &Was> = was.iter().map(|was| (was.path(), was)).collect();
    let mut now = vec![];
    below(copy, Path::new(""), &mut now)?;
    let (mut written, mut gone) = (vec![], vec![]);
    for (path, is) in &now {
        let old = then.get(path).copied().filter(|old| old.kind != Kind::Other);
        let untouched = |old: &Was| (old.file, old.changed, old.size) == (is.ino(), (is.ctime(), is.ctime_nsec()), is.len());
        let as_it_was = match old {
            Some(old) if untouched(old) => true,
            _ => {
                let new = Was::of(path, &copy.join(path), is);
                if new.kind == Kind::Other {
                    continue;
                }
                old.is_some_and(|old| {
                    let held = match new.kind {
                        Kind::File => new.sum.is_some() && new.sum == old.sum && new.written == old.written,
                        Kind::Link => new.sum.is_some() && new.sum == old.sum,
                        _ => true,
                    };
                    (new.kind, new.mode) == (old.kind, old.mode) && held
                })
            }
        };
        if !as_it_was {
            written.push((path.clone(), is.is_dir()));
        }
    }
    let lies = lying(&now);
    for old in was.iter().filter(|old| old.kind != Kind::Other) {
        let (path, folder) = (old.path(), old.kind == Kind::Folder);
        if lies.get(path.as_path()) != Some(&folder) {
            gone.push((path, folder));
        }
    }
    Ok((written, gone))
}

/// What a box changed in its copy since the copy was made, as [`between`] and [`folders`] give it for layers.
pub fn apart(was: &[Was], folder: Option<&Path>, copy: &Path) -> Result<Vec<Change>, String> {
    use std::collections::BTreeMap;
    let then: BTreeMap<PathBuf, &Was> = was.iter().map(|was| (was.path(), was)).collect();
    let mut now = vec![];
    below(copy, Path::new(""), &mut now)?;
    let there = |path: &Path| -> Option<(PathBuf, fs::Metadata)> {
        let folder = folder?;
        let linked = |above: &Path| folder.join(above).symlink_metadata().is_ok_and(|is| is.file_type().is_symlink());
        if path.ancestors().skip(1).any(linked) {
            return None;
        }
        folder.join(path).symlink_metadata().ok().map(|is| (folder.join(path), is))
    };
    let mut changes: Vec<Change> = vec![];
    for (path, is) in &now {
        let (at, old) = (copy.join(path), then.get(path).copied());
        if is.is_dir() {
            let made = !old.is_some_and(|old| old.kind == Kind::Folder) && !there(path).is_some_and(|(_, is)| is.is_dir());
            if made && fs::read_dir(&at).is_ok_and(|mut entries| entries.next().is_none()) {
                changes.push(Change { how: How::Added, folder: true, path: path.clone(), before: None, after: Some(at) });
            }
            continue;
        }
        if let Some(old) = old.filter(|old| old.kind != Kind::Folder) {
            let untouched = (old.file, old.changed, old.size) == (is.ino(), (is.ctime(), is.ctime_nsec()), is.len());
            let Some(new) = (!untouched).then(|| Was::of(path, &at, is)) else { continue };
            let holds_the_same =
                (new.kind, &new.sum) == (old.kind, &old.sum) && (new.sum.is_some() || new.kind == Kind::Pipe);
            if holds_the_same && new.mode == old.mode {
                continue;
            }
            let as_in_the_copy = |(before, is): (PathBuf, fs::Metadata)| is.is_file() && sum(&before) == new.sum;
            if holds_the_same && new.kind == Kind::File && !there(path).is_some_and(as_in_the_copy) {
                continue;
            }
        }
        let before = there(path).filter(|(_, is)| !is.is_dir());
        if before.as_ref().is_some_and(|before| same(before, &(at.clone(), is.clone()))) {
            continue;
        }
        let before = before.map(|(before, _)| before);
        let how = if before.is_some() { How::Changed } else { How::Added };
        changes.push(Change { how, folder: false, path: path.clone(), before, after: Some(at) });
    }
    let lies = lying(&now);
    for old in was {
        let path = old.path();
        let folder = old.kind == Kind::Folder;
        if lies.get(path.as_path()) == Some(&folder) {
            continue;
        }
        let within =
            folder && changes.iter().any(|gone| gone.folder && gone.how == How::Deleted && path.starts_with(&gone.path));
        let Some((before, _)) = there(&path).filter(|(_, is)| is.is_dir() == folder) else { continue };
        if !within {
            changes.push(Change { how: How::Deleted, folder, path, before: Some(before), after: None });
        }
    }
    let named: BTreeSet<&Path> = changes.iter().map(|change| change.path.as_path()).collect();
    let used: BTreeSet<PathBuf> = named.iter().filter_map(|path| in_a_repository(path)).map(|(top, _)| top).collect();
    let lacking = now.iter().filter(|(path, is)| {
        let of_used = in_a_repository(path).is_some_and(|(top, within)| used.contains(&top) && holds_commits(&within));
        folder.is_some() && of_used && !is.is_dir() && !named.contains(path.as_path()) && there(path).is_none()
    });
    let added = |(path, _): &(PathBuf, fs::Metadata)| Change {
        how: How::Added,
        folder: false,
        path: path.clone(),
        before: None,
        after: Some(copy.join(path)),
    };
    let lacking: Vec<Change> = lacking.map(added).collect();
    changes.extend(lacking);
    Ok(changes)
}

/// The `.git` that a path lies in, and the path from there.
fn in_a_repository(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let at = path.iter().position(|part| part == ".git")?;
    Some((path.iter().take(at + 1).collect(), path.iter().skip(at + 1).collect()))
}

/// Whether a path from a `.git` is of the commits and files that git keeps by their checksums, a submodule's among them.
fn holds_commits(within: &Path) -> bool {
    let parts: Vec<_> = within.iter().map(|part| part.to_string_lossy()).collect();
    let below = |next: &str| next == "pack" || next == "info" || next.len() == 2;
    let of_these = |at: usize| parts[at] == "objects" && parts.get(at + 1).is_some_and(|next| below(next));
    match parts.first().map(AsRef::as_ref) {
        Some("objects") => of_these(0),
        Some("modules") => {
            let ends = parts.iter().position(|part| part == "refs" || part == "logs").unwrap_or(parts.len());
            (1..ends).any(of_these)
        }
        _ => false,
    }
}

/// The folders that differ between two moments of one tree, for themselves: a folder that was made and holds
/// nothing, which no file names, and a folder that is gone.
pub fn folders(upper: &[PathBuf], lower: &[PathBuf]) -> Vec<Change> {
    fn walk(layer: &Path, at: &Path, was: &Stack, all: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(layer.join(at)).into_iter().flatten().flatten() {
            let path = at.join(entry.file_name());
            let Ok(is) = entry.path().symlink_metadata() else { continue };
            if !is.is_dir() || crate::boxes::made_anew(&entry.path()) {
                was.folders(&path, all);
            }
            if is.is_dir() {
                walk(layer, &path, was, all);
            }
            all.insert(path);
        }
    }
    let both: Vec<PathBuf> = upper.iter().chain(lower).cloned().collect();
    let (was, now) = (Stack::of(lower), Stack::of(&both));
    let mut paths = BTreeSet::new();
    for layer in upper {
        walk(layer, Path::new(""), &was, &mut paths);
    }
    let folder = |found: Option<(PathBuf, fs::Metadata)>| found.filter(|(_, is)| is.is_dir());
    let mut changes: Vec<Change> = vec![];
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

/// One side of a change, as a patch knows it.
enum Side {
    Nothing,
    /// A file, and whether it may be run as a program.
    File(PathBuf, bool),
    /// A link, by what it leads to.
    Link(String),
    Other,
}

impl Side {
    fn of(at: Option<&PathBuf>) -> Side {
        let Some((at, is)) = at.and_then(|at| Some((at, at.symlink_metadata().ok()?))) else { return Side::Nothing };
        match is.file_type() {
            kind if kind.is_file() => Side::File(at.clone(), is.permissions().mode() & 0o111 != 0),
            kind if kind.is_symlink() => {
                match fs::read_link(at).ok().and_then(|to| to.into_os_string().into_string().ok()) {
                    Some(to) if !to.contains('\n') => Side::Link(to),
                    _ => Side::Other,
                }
            }
            _ => Side::Other,
        }
    }

    /// The name git has for what it holds: a checksum of its length and its bytes.
    fn blob(&self) -> Result<String, String> {
        use ring::digest;
        let mut sum = digest::Context::new(&digest::SHA1_FOR_LEGACY_USE_ONLY);
        match self {
            Side::File(at, _) => {
                let during = |e: std::io::Error| format!("{}: {e}", at.display());
                let mut file = fs::File::open(at).map_err(during)?;
                sum.update(format!("blob {}\0", file.metadata().map_err(during)?.len()).as_bytes());
                let mut some = vec![0u8; 64 << 10];
                loop {
                    match std::io::Read::read(&mut file, &mut some).map_err(during)? {
                        0 => break,
                        n => sum.update(&some[..n]),
                    }
                }
            }
            Side::Link(to) => sum.update(format!("blob {}\0{to}", to.len()).as_bytes()),
            Side::Nothing | Side::Other => return Ok("0".repeat(40)),
        }
        Ok(sum.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// Its kind as git writes it.
    fn mode(&self) -> &'static str {
        match self {
            Side::File(_, true) => "100755",
            Side::Link(_) => "120000",
            _ => "100644",
        }
    }
}

/// Whether a folder lies in a git repository and is not its top. `git apply` reads a patch in git's own form from the
/// top of the repository, and passes over what is not below the folder it stands in without a word.
pub fn below_a_repository(folder: &Path) -> bool {
    let top = |folder: &Path| folder.join(".git").symlink_metadata().is_ok();
    !top(folder) && folder.ancestors().skip(1).any(top)
}

/// A patch of one change, as git writes it: a file that was made or is gone also where nothing is in it, a link, and
/// whether a file may be run as a program. `git apply` takes it, and `patch -p1` most of it. In the `plain` form, for a
/// folder below the top of a repository, it is the lines that differ and nothing else.
pub fn patch(
    change: &Change,
    plain: bool,
    out: &mut dyn std::io::Write,
    aside: &mut dyn FnMut(String),
) -> Result<(), String> {
    let shown = change.path.display().to_string();
    let safe = crate::record::safe(&shown);
    if change.folder {
        let what = if change.how == How::Deleted { "was removed" } else { "was made and holds nothing" };
        aside(format!("{safe}/ is a folder that {what}, which a patch does not carry"));
        return Ok(());
    }
    if shown.chars().any(char::is_control) || change.path.to_str().is_none() {
        aside(format!("{safe} has a line break or the like in its name, which a patch does not carry"));
        return Ok(());
    }
    let (was, now) = (Side::of(change.before.as_ref()), Side::of(change.after.as_ref()));
    if matches!(was, Side::Other) || matches!(now, Side::Other) {
        aside(format!("{safe} is or was neither a file nor a link, which a patch does not carry"));
        return Ok(());
    }
    for side in [(&was, &change.before), (&now, &change.after)] {
        if let (Side::File(..), Some(at)) = side {
            fs::File::open(at).map_err(|e| unread(at, &change.path, e))?;
        }
    }
    let of_two_kinds = matches!((&was, &now), (Side::File(..), Side::Link(_)) | (Side::Link(_), Side::File(..)));
    let entries = match of_two_kinds {
        true => vec![entry(&shown, &was, &Side::Nothing, plain)?, entry(&shown, &Side::Nothing, &now, plain)?],
        false => vec![entry(&shown, &was, &now, plain)?],
    };
    let Some(entries) = entries.into_iter().collect::<Option<Vec<Entry>>>() else {
        aside(format!("{safe} is not text, which a patch does not carry"));
        return Ok(());
    };
    let of = "which a patch for a folder below the top of a git repository does not carry, and `cardboard take` does";
    let link = matches!(was, Side::Link(_)) || matches!(now, Side::Link(_));
    match &entries[..] {
        [same] if same.head.is_empty() => {
            aside(format!("{safe} may be read or written by others than before, which a patch does not carry"));
            return Ok(());
        }
        _ if !plain => {}
        _ if link => aside(format!("{safe} is or was a link, {of}")),
        [one] if one.lines.is_empty() => aside(format!("{safe} holds nothing, or changed only in who may run it, {of}")),
        _ if was.mode() != now.mode() && !matches!(now, Side::Nothing) => {
            aside(format!("{safe} may be run as a program or may no longer, {of}"))
        }
        _ => {}
    }
    for entry in entries {
        match plain {
            true if link => {}
            true => out.write_all(&entry.lines).map_err(|e| e.to_string())?,
            false => out.write_all(&[entry.head.into_bytes(), entry.lines].concat()).map_err(|e| e.to_string())?,
        }
    }
    Ok(())
}

/// What a patch says of one path: the lines git reads first, of its name, its kind and its checksums, and the lines that
/// differ. Neither where the two sides are the same to it.
#[derive(Default)]
struct Entry {
    head: String,
    lines: Vec<u8>,
}

/// None where one of the sides is not text.
fn entry(shown: &str, was: &Side, now: &Side, plain: bool) -> Result<Option<Entry>, String> {
    let name = |side: &str| match !plain && shown.contains(['"', '\\']) {
        true => format!("\"{side}/{}\"", shown.replace('\\', "\\\\").replace('"', "\\\"")),
        false => format!("{side}/{shown}"),
    };
    let label = |side: &str| if shown.contains(char::is_whitespace) { format!("{}\t", name(side)) } else { name(side) };
    let nothing = || "/dev/null".to_string();
    let (kinds, old_name, new_name) = match (was, now) {
        (Side::Nothing, Side::Nothing) => return Ok(Some(Entry::default())),
        (Side::Nothing, now) => (format!("new file mode {}\n", now.mode()), nothing(), label("b")),
        (was, Side::Nothing) => (format!("deleted file mode {}\n", was.mode()), label("a"), nothing()),
        (was, now) if was.mode() != now.mode() => {
            (format!("old mode {}\nnew mode {}\n", was.mode(), now.mode()), label("a"), label("b"))
        }
        _ => (String::new(), label("a"), label("b")),
    };
    let (old, new) = (was.blob()?, now.blob()?);
    if kinds.is_empty() && old == new {
        return Ok(Some(Entry::default()));
    }
    let lines = match (was, now) {
        _ if old == new => vec![],
        (Side::Link(_), _) | (_, Side::Link(_)) => {
            let one = |side: &Side, sign: char| match side {
                Side::Link(to) => format!("{sign}{to}\n\\ No newline at end of file\n"),
                _ => String::new(),
            };
            let at = |side: &Side| if matches!(side, Side::Nothing) { "0,0" } else { "1" };
            let (old, new) = (one(was, '-'), one(now, '+'));
            format!("--- {old_name}\n+++ {new_name}\n@@ -{} +{} @@\n{old}{new}", at(was), at(now)).into_bytes()
        }
        _ => {
            let file = |side: &Side| match side {
                Side::File(at, _) => at.clone(),
                _ => PathBuf::from("/dev/null"),
            };
            let mut diff = std::process::Command::new("diff");
            diff.arg("-u")
                .arg("--label")
                .arg(&old_name)
                .arg("--label")
                .arg(&new_name)
                .arg("--")
                .arg(file(was))
                .arg(file(now));
            let done = diff
                .env("LC_ALL", "C")
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|e| format!("diff: {e}; a patch is written by the program `diff`, which diffutils brings"))?;
            match done.status.code() {
                Some(0 | 1) if done.stdout.starts_with(b"Binary files ") => return Ok(None),
                Some(0 | 1) => done.stdout,
                Some(2) if done.stderr.is_empty() => return Ok(None),
                _ => return Err(format!("diff: {}", String::from_utf8_lossy(&done.stderr).trim())),
            }
        }
    };
    let both = if kinds.is_empty() { format!(" {}", now.mode()) } else { String::new() };
    let index = if old == new { String::new() } else { format!("index {old}..{new}{both}\n") };
    Ok(Some(Entry { head: format!("diff --git {} {}\n{kinds}{index}", name("a"), name("b")), lines }))
}

/// The first folder at or below one of these that can't be read, or with `files` the first file too, after which of
/// them it is in: what a box wrote there would be left out without a word.
pub fn closed(layers: &[PathBuf], files: bool) -> Option<(PathBuf, PathBuf)> {
    fn walk(at: &Path, files: bool) -> Option<PathBuf> {
        let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        let entries = match fs::read_dir(at) {
            Ok(entries) => entries,
            Err(e) if gone(&e) => return None,
            Err(_) => return Some(at.to_path_buf()),
        };
        for entry in entries.flatten() {
            let within = match entry.path().symlink_metadata() {
                Ok(is) if is.is_dir() => walk(&entry.path(), files),
                Ok(is) if files && is.is_file() && is.mode() & 0o400 == 0 => Some(entry.path()),
                Err(e) if !gone(&e) => Some(at.to_path_buf()),
                _ => None,
            };
            if within.is_some() {
                return within;
            }
        }
        None
    }
    layers.iter().find_map(|layer| walk(layer, files).map(|at| (layer.clone(), at)))
}

/// What to do about something in one of cardboard's own folders that can't be read out here. The command names that
/// folder alone: the name of what lies in it is the box's to choose, and is shown last and between quotes.
pub fn open_it(top: &Path, at: &Path) -> String {
    let typed = |path: &Path| crate::record::as_typed(&[path.display().to_string()]);
    let mine = fs::metadata("/proc/self").map(|me| me.uid()).ok();
    if at.symlink_metadata().is_ok_and(|is| mine.is_some_and(|mine| mine != is.uid())) {
        return format!(
            "a file or a folder can't be read, and is another user's: take it out or have it given to you, and ask again. It is {}",
            typed(at)
        );
    }
    format!(
        "a file or a folder can't be read: write `chmod -R u+rX {}`, which opens all of that folder to you for good, and \
         ask again. It is {}",
        typed(top),
        typed(at)
    )
}

/// What went wrong with reading the file at a path of a tree: that it is closed, or something else.
fn unread(at: &Path, path: &Path, e: std::io::Error) -> String {
    let top = at.ancestors().nth(path.components().count()).unwrap_or(at);
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => open_it(top, at),
        _ => format!("{}: {e}", crate::record::safe(&at.display().to_string())),
    }
}

/// Where a change is written to in a folder: the path in it, once every folder on the way is there and is a real
/// folder.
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

/// Whether a folder holds anything but folders, at any depth.
fn holds_files(folder: &Path) -> bool {
    let Ok(mut entries) = fs::read_dir(folder) else { return true };
    entries.any(|entry| match entry.and_then(|entry| Ok((entry.path(), entry.path().symlink_metadata()?))) {
        Ok((at, is)) if is.is_dir() => holds_files(&at),
        _ => true,
    })
}

/// Removes a folder that holds nothing but folders, from the deepest up, each only when it is empty.
fn remove_folders(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let at = entry?.path();
        if at.symlink_metadata()?.is_dir() {
            remove_folders(&at)?;
        }
    }
    fs::remove_dir(folder)
}

/// Whether a folder holds a file, at any depth, that is not among those that are deleted: paths from `top`.
fn keeps_files(top: &Path, below: &Path, deleted: &BTreeSet<&Path>) -> bool {
    let Ok(mut entries) = fs::read_dir(top.join(below)) else { return true };
    entries.any(|entry| {
        let Ok(entry) = entry else { return true };
        let path = below.join(entry.file_name());
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => keeps_files(top, &path, deleted),
            _ => !deleted.contains(path.as_path()),
        }
    })
}

/// The mount a folder is on, by the kernel's number for it: nothing is renamed from one to another, also where both
/// show the same file system.
fn mount_of(folder: &Path) -> Result<u64, String> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let during = |e: std::io::Error| format!("{}: {e}", folder.display());
    let open =
        fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(folder).map_err(during)?;
    let told = fs::read_to_string(format!("/proc/self/fdinfo/{}", open.as_raw_fd())).unwrap_or_default();
    let mount = told.lines().find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok());
    mount.map_or_else(|| open.metadata().map(|is| is.dev()).map_err(during), Ok)
}

/// Whether something can be made and removed in a folder.
fn writable(folder: &Path) -> Result<(), String> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(folder.as_os_str().as_bytes()).map_err(|e| format!("{}: {e}", folder.display()))?;
    // SAFETY: a string that ends in a zero, which the call only reads.
    match unsafe { libc::access(name.as_ptr(), libc::W_OK | libc::X_OK) } {
        0 => Ok(()),
        _ => Err(format!("{}: {}", folder.display(), std::io::Error::last_os_error())),
    }
}

/// Every folder at a place and below it that holds something, which has to be written to before it can be removed.
fn folders_below(at: &Path, all: &mut BTreeSet<PathBuf>) {
    for entry in fs::read_dir(at).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders_below(&entry.path(), all);
        }
        all.insert(at.to_path_buf());
    }
}

/// The folder that is there already in which something is made for a path: the one it lies in, or the first on the
/// way to it.
fn made_in(into: &Path, path: &Path) -> PathBuf {
    let there = |above: &&Path| into.join(above).symlink_metadata().is_ok_and(|is| is.is_dir());
    into.join(path.ancestors().skip(1).find(there).unwrap_or(Path::new("")))
}

/// Holds changes against the folder they are to be written into, before anything in it is touched: what lies in the
/// way of a file or a folder, and whether each folder in which something is made or removed can be written to.
fn could_be_taken(changes: &[Change], into: &Path, deleted: &BTreeSet<&Path>) -> Result<(), String> {
    let known = RefCell::new(HashMap::<PathBuf, Option<bool>>::new());
    let kind = |path: &Path| {
        let look = || into.join(path).symlink_metadata().ok().map(|is| is.is_dir());
        *known.borrow_mut().entry(path.to_path_buf()).or_insert_with(look)
    };
    let mut folders = BTreeSet::new();
    for change in changes.iter().filter(|change| change.how != How::Deleted && change.after.is_some()) {
        let mut above: Vec<&Path> = change.path.ancestors().skip(1).filter(|path| !path.as_os_str().is_empty()).collect();
        above.reverse();
        for path in above {
            match kind(path) {
                Some(true) => {}
                Some(false) if !deleted.contains(path) => {
                    let at = into.join(path);
                    return Err(format!(
                        "{} is no folder, and nothing is written through a link or over a file",
                        at.display()
                    ));
                }
                _ => break,
            }
        }
        let at = into.join(&change.path);
        match (change.folder, kind(&change.path)) {
            (true, Some(false)) if !deleted.contains(change.path.as_path()) => {
                return Err(format!("{}: something lies there that is no folder, where the box has one", at.display()));
            }
            (false, Some(true)) if keeps_files(into, &change.path, deleted) => {
                return Err(format!(
                    "{}: a folder lies there that still holds files, where the box has a file",
                    at.display()
                ));
            }
            (false, Some(true)) if mount_of(&at)? != mount_of(&made_in(into, &change.path))? => {
                return Err(format!("{}: another folder is mounted there, where the box has a file", at.display()));
            }
            (false, Some(true)) => folders_below(&at, &mut folders),
            (true, Some(true)) => continue,
            _ => {}
        }
        folders.insert(made_in(into, &change.path));
    }
    folders.extend(deleted.iter().filter_map(|path| path.parent()).map(|folder| into.join(folder)));
    folders.iter().try_for_each(|at| writable(at))
}

/// A folder where files are laid ready before any is put in its place: one on each mount that is written to, at the top
/// of the folder where that is on it and can be written to, so that what a taking that was killed left is found by the
/// next, and else in a folder in which something is made anyway. It is gone when this is.
struct Ready(PathBuf);

/// How such a folder is called, before the number of the process whose it is.
const READY: &str = ".cardboard-taking-";

impl Ready {
    /// Clears away what a taking whose process is gone had left in a folder.
    fn clear(into: &Path) {
        for left in fs::read_dir(into).into_iter().flatten().flatten() {
            let name = left.file_name().to_string_lossy().into_owned();
            let whose = name.strip_prefix(READY).and_then(|pid| pid.parse::<u32>().ok());
            if whose.is_some_and(|pid| !Path::new("/proc").join(pid.to_string()).exists()) {
                let _ = fs::remove_dir_all(left.path());
            }
        }
    }

    fn in_folder(into: &Path) -> Result<Ready, String> {
        Ready::clear(into);
        let at = into.join(format!("{READY}{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir(&at).map_err(|e| format!("{}: {e}", into.display()))?;
        Ok(Ready(at))
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes changes into a folder, files with their modes and links as links. What can be known to fail fails before
/// anything there is touched: every file is laid ready first, then `still` is asked whether to go on, and then each is
/// put in its place by a rename.
pub fn take(changes: &[Change], into: &Path, still: &dyn Fn() -> Result<(), String>) -> Result<(usize, usize), String> {
    let (mut written, mut deleted) = (0, 0);
    if changes.is_empty() {
        return Ok((0, 0));
    }
    let gone = |at: &Path| match at.symlink_metadata() {
        Ok(is) if is.is_dir() => match holds_files(at) {
            true => Err(format!("{}: a folder lies there that still holds files, where the box has a file", at.display())),
            false => remove_folders(at).map_err(|e| format!("{}: {e}", at.display())),
        },
        Ok(_) => fs::remove_file(at).map_err(|e| format!("{}: {e}", at.display())),
        Err(_) => Ok(()),
    };
    let behind_a_link = |path: &Path| {
        path.ancestors().skip(1).any(|above| into.join(above).symlink_metadata().is_ok_and(|is| is.file_type().is_symlink()))
    };
    let goes = |change: &&Change| {
        let is_file = || into.join(&change.path).symlink_metadata().is_ok_and(|is| !is.is_dir());
        change.how == How::Deleted && !change.folder && !behind_a_link(&change.path) && is_file()
    };
    let going: BTreeSet<&Path> = changes.iter().filter(goes).map(|change| change.path.as_path()).collect();
    could_be_taken(changes, into, &going)?;
    Ready::clear(into);
    let (mut ready, mut laid) = (std::collections::BTreeMap::new(), std::collections::BTreeMap::new());
    let (top_on, top_takes) = (mount_of(into)?, writable(into).is_ok());
    let mut mounts: HashMap<PathBuf, _> = HashMap::new();
    for (n, change) in changes.iter().enumerate().filter(|(_, change)| change.how != How::Deleted && !change.folder) {
        let Some(after) = &change.after else { continue };
        let is = after.symlink_metadata().map_err(|e| format!("{}: {e}", after.display()))?;
        if !is.file_type().is_symlink() && !is.is_file() {
            continue;
        }
        let mut folder = made_in(into, &change.path);
        let on = match mounts.get(&folder) {
            Some(on) => *on,
            None => *mounts.entry(folder.clone()).or_insert(mount_of(&folder)?),
        };
        if top_on == on && top_takes {
            folder = into.to_path_buf();
        }
        if let std::collections::btree_map::Entry::Vacant(none) = ready.entry(on) {
            none.insert(Ready::in_folder(&folder)?);
        }
        let new = ready[&on].0.join(n.to_string());
        let during = |e: std::io::Error| format!("{}: {e}", into.join(&change.path).display());
        if is.file_type().is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(after).map_err(during)?, &new).map_err(during)?;
        } else {
            fs::File::open(after).map_err(|e| unread(after, &change.path, e))?;
            fs::copy(after, &new).map_err(during)?;
        }
        laid.insert(n, new);
    }
    still()?;
    for path in going {
        gone(&into.join(path))?;
        deleted += 1;
    }
    for change in changes.iter().filter(|change| change.how == How::Deleted && change.folder) {
        let at = into.join(&change.path);
        if !behind_a_link(&change.path) && at.symlink_metadata().is_ok_and(|is| is.is_dir()) && !holds_files(&at) {
            let _ = remove_folders(&at);
        }
    }
    for (n, change) in changes.iter().enumerate().filter(|(_, change)| change.how != How::Deleted) {
        if change.after.is_none() || !(change.folder || laid.contains_key(&n)) {
            continue;
        }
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
        if at.symlink_metadata().is_ok_and(|is| is.is_dir()) {
            gone(&at)?;
        }
        if let Some(new) = laid.get(&n) {
            fs::rename(new, &at).map_err(|e| format!("{}: {e}", at.display()))?;
            written += 1;
        }
    }
    Ok((written, deleted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    fn take(changes: &[Change], into: &Path) -> Result<(usize, usize), String> {
        super::take(changes, into, &|| Ok(()))
    }

    #[test]
    fn what_is_staged_is_the_same_after_git_looked_again_and_another_when_something_was_staged() {
        let dir = scratch("staged");
        for (name, how) in [
            ("two", "git init -q ."),
            ("four", "git init -q .; git config index.version 4"),
            ("other-sums", "git init -q --object-format=sha256 ."),
            ("intended", "git init -q .; echo n > n; git add -N n"),
        ] {
            let at = dir.join(name);
            fs::create_dir_all(&at).unwrap();
            let sh = |words: &str| {
                let mut c = std::process::Command::new("sh");
                let o = c.args(["-c", words]).current_dir(&at).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
                assert!(o.status.success(), "{words}: {}", String::from_utf8_lossy(&o.stderr));
                staged(&fs::read(at.join(".git/index")).unwrap()).expect(name)
            };
            let files =
                "for n in 1 22 333 4444 55555 666666 7777777 88888888; do echo $n > f$n; done; mkdir -p d/e; echo x > d/e/f";
            let first = sh(&format!("{how}; {files}; git add ."));
            let bytes = fs::read(at.join(".git/index")).unwrap();
            assert_eq!(sh("sleep 0.02; touch -d 2001-01-01 f1 d/e/f; git status"), first, "{name}");
            assert_ne!(fs::read(at.join(".git/index")).unwrap(), bytes, "{name}: git looked again");
            let more = sh("echo more > f22; git add f22");
            assert_ne!(more, first, "{name}");
            assert_eq!(sh("echo 22 > f22; git add f22"), first, "{name}");
            assert_ne!(sh("chmod +x f1; git add f1"), first, "{name}");
            assert_ne!(sh("chmod -x f1; git add f1; git rm -q --cached d/e/f"), first, "{name}");
            for cut in [0, 3, 11, 40, bytes.len() / 2, bytes.len() - 1] {
                assert_eq!(staged(&bytes[..cut]), None, "{name}, cut off at {cut}");
            }
            let mut n = 7u64;
            for _ in 0..20_000 {
                let mut torn = bytes.clone();
                for _ in 0..3 {
                    n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    let at = (n >> 33) as usize % torn.len();
                    torn[at] = [0, 0xff, 0x7f, (n >> 20) as u8][(n >> 30) as usize % 4];
                }
                let _ = staged(&torn);
            }
        }
        let mut long = [&b"DIRC"[..], &[0, 0, 0, 4, 0, 3, 0, 0]].concat();
        let entry = |name: &[u8]| [&[0u8; 60][..], &[0, 9, 0], name, &[0]].concat();
        long.extend(entry(&vec![b'a'; 4_000_000]));
        (1..3 << 16).for_each(|_| long.extend(entry(b"a")));
        let begun = std::time::Instant::now();
        assert_eq!(staged(&long), None, "names that grow without an end");
        assert!(begun.elapsed().as_secs() < 5);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_is_as_it_was_when_one_change_can_not_be_written_into_it() {
        let (dir, now) = (scratch("ready"), |dir: &Path| {
            let mut all: Vec<String> =
                fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        });
        let (into, boxed) = (dir.join("into"), dir.join("boxed"));
        write(into.join("goes"), "old");
        write(into.join("stays/file"), "mine");
        write(boxed.join("new"), "new");
        write(boxed.join("in-the-way"), "a file where the folder has a folder");
        let one = |path: &str, how: How| Change {
            path: PathBuf::from(path),
            after: (how != How::Deleted).then(|| boxed.join(path)),
            how,
            before: None,
            folder: false,
        };
        let mut changes = vec![one("goes", How::Deleted), one("new", How::Added), one("stays", How::Changed)];
        changes[2].after = Some(boxed.join("in-the-way"));
        assert!(take(&changes, &into).unwrap_err().contains("still holds files"));
        assert_eq!(
            (now(&into), fs::read_to_string(into.join("goes")).unwrap()),
            (vec!["goes".into(), "stays".into()], "old".into())
        );
        fs::create_dir(into.join(format!("{READY}{}", u32::MAX))).unwrap();
        assert_eq!(take(&[], &dir.join("not there")), Ok((0, 0)), "nothing to write asks for nothing");
        changes.pop();
        assert_eq!(take(&changes, &into), Ok((1, 1)));
        assert_eq!(now(&into), ["new", "stays"], "and what a taking that was stopped had left is gone too");
        let closed = |mode: &str| std::process::Command::new("chmod").arg(mode).arg(&into).status().unwrap();
        write(boxed.join("stays/below/more"), "more");
        closed("555");
        let deep = take(&[one("stays/below/more", How::Added)], &into);
        closed("755");
        assert_eq!((deep, fs::read_to_string(into.join("stays/below/more")).unwrap()), (Ok((1, 0)), "more".into()));
        let memory = PathBuf::from("/dev/shm");
        if memory.is_dir() && mount_of(&memory) != mount_of(&dir) {
            let other = memory.join(format!("cardboard-take-{}", std::process::id()));
            fs::create_dir_all(&other).unwrap();
            assert_eq!(take(&[one("new", How::Added)], &other), Ok((1, 0)));
            assert_eq!(now(&other), ["new"]);
            fs::remove_dir_all(other).unwrap();
        }
        fs::remove_dir_all(dir).unwrap();
    }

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
        fs::create_dir_all(one.join("made/empty")).unwrap();
        write(one.join("with/file"), "f");
        delete(one.join("gone/deep"));
        delete(one.join("emptied/file"));
        delete(two.join("gone"));
        anew(two.join("anew"));
        anew(two.join("was-a-file"));
        let layers = [two.clone(), one.clone(), folder.clone()];
        let short = |upper: &[PathBuf], lower: &[PathBuf]| -> Vec<String> {
            folders(upper, lower).iter().map(|change| format!("{:?} {}/", change.how, change.path.display())).collect()
        };
        assert_eq!(
            short(&layers[..2], &layers[2..]),
            ["Deleted anew/old/", "Deleted gone/", "Added made/empty/", "Added was-a-file/"]
        );
        assert_eq!(short(&layers[1..2], &layers[2..]), ["Deleted gone/deep/", "Added made/empty/"]);
        assert_eq!(short(&layers[..1], &layers[1..]), ["Deleted anew/old/", "Deleted gone/", "Added was-a-file/"]);
        assert!(folders(&layers[..2], &layers[2..]).iter().all(|change| change.folder));

        let into = dir.join("into");
        assert!(std::process::Command::new("cp").arg("-r").arg(&folder).arg(&into).status().unwrap().success());
        write(into.join("anew/old/mine"), "written out here since");
        let mut all = between(&layers[..2], &layers[2..]);
        all.extend(folders(&layers[..2], &layers[2..]));
        assert_eq!(take(&all, &into).unwrap(), (1, 4));
        assert!(into.join("made/empty").is_dir() && into.join("was-a-file").is_dir() && into.join("emptied").is_dir());
        assert!(!into.join("gone").exists() && into.join("kept/in/file").exists() && into.join("with/file").exists());
        assert!(into.join("anew/old/mine").exists() && !into.join("anew/old/file").exists());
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
        let mut beside = vec![];
        for change in folders(&layers[..2], &layers[2..]) {
            patch(&change, false, &mut std::io::sink(), &mut |aside| beside.push(aside)).unwrap();
        }
        assert_eq!(beside.len(), 4);
        assert_eq!(beside[1], "gone/ is a folder that was removed, which a patch does not carry");
        assert_eq!(beside[2], "made/empty/ is a folder that was made and holds nothing, which a patch does not carry");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_a_box_changed_in_its_copy_is_told_apart_from_what_became_of_the_folder() {
        let dir = scratch("apart");
        let (folder, copy) = (dir.join("folder"), dir.join("copy"));
        let files = [
            ("same", "as it was"),
            ("yours", "as it was"),
            ("touched", "as it was"),
            ("src/changed", "before"),
            ("src/hidden", "before"),
            ("src/deleted", "x"),
            ("src/both", "x"),
            ("gone/deep/file", "y"),
        ];
        for (file, text) in files {
            write(folder.join(file), text);
        }
        fs::create_dir_all(folder.join("was-empty")).unwrap();
        std::os::unix::fs::symlink("same", folder.join("link")).unwrap();
        assert!(std::process::Command::new("cp").arg("-a").arg(&folder).arg(&copy).status().unwrap().success());
        let was = began(&copy).unwrap();
        keep(&was, &dir.join("began")).unwrap();
        let was = kept(&dir.join("began")).unwrap();
        assert_eq!(was.len(), 13);
        let short = |changes: &[Change]| -> Vec<String> {
            let stroke = |change: &Change| if change.folder { "/" } else { "" };
            let mut all: Vec<String> = changes
                .iter()
                .map(|change| format!("{:?} {}{}", change.how, change.path.display(), stroke(change)))
                .collect();
            all.sort();
            all
        };
        let apart = |was: &[Was], folder: Option<&Path>| apart(was, folder, &copy).unwrap();
        assert!(apart(&was, Some(&folder)).is_empty());
        write(folder.join("yours"), "written again out here");
        write(folder.join("made-out-here"), "new");
        fs::remove_file(folder.join("src/both")).unwrap();
        assert!(apart(&was, Some(&folder)).is_empty(), "{:?}", short(&apart(&was, Some(&folder))));
        write(copy.join("src/changed"), "after, and longer");
        write(copy.join("src/added"), "new");
        fs::remove_file(copy.join("src/deleted")).unwrap();
        fs::remove_file(copy.join("src/both")).unwrap();
        fs::create_dir_all(copy.join("made/empty")).unwrap();
        fs::remove_dir_all(copy.join("gone")).unwrap();
        fs::remove_file(copy.join("link")).unwrap();
        std::os::unix::fs::symlink("src/added", copy.join("link")).unwrap();
        let times = fs::metadata(copy.join("src/hidden")).unwrap();
        fs::write(copy.join("src/hidden"), "hidden").unwrap();
        let old = fs::File::options().write(true).open(copy.join("src/hidden")).unwrap();
        old.set_times(fs::FileTimes::new().set_modified(times.modified().unwrap()).set_accessed(times.accessed().unwrap()))
            .unwrap();
        assert_eq!(fs::metadata(copy.join("src/hidden")).unwrap().modified().unwrap(), times.modified().unwrap());
        fs::set_permissions(copy.join("touched"), fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(copy.join("touched"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(folder.join("touched"), fs::Permissions::from_mode(0o644)).unwrap();
        write(folder.join("touched"), "written again out here");
        fs::remove_file(copy.join("same")).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(copy.join("same")).status().unwrap().success());
        let changes = apart(&was, Some(&folder));
        let want = [
            "Added made/empty/",
            "Added src/added",
            "Changed link",
            "Changed same",
            "Changed src/changed",
            "Changed src/hidden",
            "Deleted gone/",
            "Deleted gone/deep/file",
            "Deleted src/deleted",
        ];
        assert_eq!(short(&changes), want);
        take(&changes, &folder).unwrap();
        let read = |file: &str| fs::read_to_string(folder.join(file)).unwrap();
        assert_eq!(
            (read("src/changed"), read("src/hidden"), read("src/added")),
            ("after, and longer".into(), "hidden".into(), "new".into())
        );
        assert_eq!(
            (read("yours"), read("touched"), read("made-out-here")),
            ("written again out here".into(), "written again out here".into(), "new".into())
        );
        assert!(!folder.join("gone").exists() && !folder.join("src/deleted").exists());
        assert_eq!(read("same"), "as it was", "a file was taken away for a pipe");
        assert!(folder.join("made/empty").is_dir() && folder.join("was-empty").is_dir());
        assert_eq!(fs::read_link(folder.join("link")).unwrap(), Path::new("src/added"));
        assert_eq!(short(&apart(&was, Some(&folder))), ["Changed same"]);
        let was = began(&copy).unwrap();
        write(folder.join("src/changed"), "set right out here, after it was taken");
        fs::write(copy.join("src/added"), "newer").unwrap();
        fs::set_permissions(copy.join("yours"), fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(copy.join("src/hidden"), fs::Permissions::from_mode(0o755)).unwrap();
        let changes = apart(&was, Some(&folder));
        assert_eq!(short(&changes), ["Changed src/added", "Changed src/hidden"]);
        take(&changes, &folder).unwrap();
        assert_eq!(read("src/changed"), "set right out here, after it was taken");
        assert_eq!(read("yours"), "written again out here");
        assert_eq!(fs::metadata(folder.join("src/hidden")).unwrap().mode() & 0o777, 0o755);
        if !fs::metadata("/proc/self").is_ok_and(|me| me.uid() == 0) {
            fs::set_permissions(copy.join("src"), fs::Permissions::from_mode(0o000)).unwrap();
            let said = super::apart(&was, Some(&folder), &copy).unwrap_err();
            assert!(said.contains("can't be read") && said.contains("chmod -R u+rX "), "{said}");
            fs::set_permissions(copy.join("src"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(short(&apart(&[], None)).len(), 9);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Names that git would read as others where they are not quoted, in a repository and in a folder below its top, where
    /// git passes over a patch in its own form without a word.
    #[test]
    fn what_git_runs_or_is_set_by_is_told_from_what_holds_commits() {
        let dir = scratch("of-git");
        let (into, copy) = (dir.join("into"), dir.join("copy"));
        for head in ["modules/sub", "modules/libs/info", "modules/config", "worktrees/one"] {
            write(into.join(".git").join(head).join("HEAD"), "ref: refs/heads/main");
        }
        for head in [".git/HEAD", "below/.git/HEAD"] {
            write(into.join(head), "ref: refs/heads/main");
        }
        write(into.join(".git/config"), "[core]\n\tbare = false\n");
        write(copy.join("one-line"), "[extensions] refStorage = reftable\n");
        write(copy.join("partial"), "[remote \"origin\"]\n\tpromisor = true\n");
        write(copy.join("sha256"), "[core]\n\tbare = false\n[extensions]\n\tobjectFormat = sha256\n");
        write(copy.join("sparse"), "[extensions]\n\tworktreeConfig = true\n");
        write(copy.join("plain"), "x");
        std::os::unix::fs::symlink("plain", copy.join("link")).unwrap();
        let goes = Goes { into: &into, live: true, since: None, whole: true, stood: None, own: None, gave: BTreeMap::new() };
        let sort = |path: &str, how: How, after: &str| {
            let after = (how != How::Deleted).then(|| copy.join(after));
            let change = Change { how, folder: false, path: path.into(), before: None, after };
            match of_git(&[change], &goes).remove(0).1 {
                OfGit::Taken => "taken",
                OfGit::Left => "left",
                OfGit::Kept => "kept",
                OfGit::Torn(_) => "torn",
            }
        };
        for (sorted, paths) in [
            (
                "taken",
                "src/hooks/config .github/config .git/HEAD .git/index .git/objects/ab/cd .git/refs/heads/hooks/config \
                 .git/logs/HEAD .git/info/refs .git/reftable/tables.list .git/sharedindex.ab .git/BISECT_LOG \
                 .git/modules/sub/objects/ab/cd .git/modules/sub/refs/heads/config .git/modules/libs/info/HEAD \
                 .git/modules/config/refs/heads/main .git/worktrees/one/index below/.git/packed-refs",
            ),
            (
                "left",
                ".git/config .git/config.worktree .git/hooks/pre-commit .git/info/exclude .git/info/attributes .git/new \
                 .git/objects .git/Objects/ab .git/modules/sub/config .git/modules/config/hooks/post-checkout \
                 .git/refs/.git/config .GIT/config below/.git/hooks/x",
            ),
            (
                "torn",
                ".git below/.git .git/commondir .git/rebase-merge/git-rebase-todo .git/sequencer/todo .git/annex/x \
                 .git/modules/objects/HEAD .git/modules/objects .git/modules/new/config .git/worktrees/one/gitdir \
                 .git/worktrees/two/HEAD .git/modules/sub/rebase-apply/next",
            ),
        ] {
            for path in paths.split_whitespace() {
                assert_eq!(sort(path, How::Added, "plain"), sorted, "{path}");
            }
        }
        for way in ["sha256", "one-line", "partial"] {
            assert_eq!(sort(".git/config", How::Changed, way), "torn", "{way}");
        }
        assert_eq!(sort(".git/objects/info/alternates", How::Added, "plain"), "torn");
        assert_eq!(sort(".git/config", How::Changed, "sparse"), "left");
        for path in [".git/objects/ab", ".git/HEAD", ".git/modules/objects", ".git/modules/sub/refs"] {
            assert_eq!(sort(path, How::Added, "link"), "torn", "{path} as a link");
        }
        assert_eq!(sort("src/link", How::Added, "link"), "taken");
        assert_eq!(sort(".git/hooks/pre-commit", How::Added, "link"), "left");
        for path in [".git/objects/ab/cd", ".git/worktrees/one/HEAD", ".git/modules/sub/objects/pack/x"] {
            assert_eq!(sort(path, How::Deleted, ""), "kept", "{path}");
        }
        assert_eq!(sort(".git/HEAD", How::Deleted, ""), "torn");
        write(into.join(".git/config"), "[extensions]\n\trefStorage = reftable\n");
        assert_eq!(sort(".git/config", How::Changed, "plain"), "torn", "back to the format git has by itself");
        for path in [".git/rebase-merge/done", ".git/BISECT_LOG", ".git/worktrees/two/gitdir", "sub/.git"] {
            assert_eq!(sort(path, How::Deleted, ""), "taken", "{path}");
        }
        for path in [".git/hooks/pre-commit", ".git/config"] {
            assert_eq!(sort(path, How::Deleted, ""), "left", "{path}");
        }
        let gone = ["HEAD", "config", "hooks/pre-commit"].map(|path| Change {
            how: How::Deleted,
            folder: false,
            path: Path::new("old/.git").join(path),
            before: None,
            after: None,
        });
        assert!(of_git(&gone, &goes).iter().all(|(_, of)| *of == OfGit::Taken), "all of a repository was deleted");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_patch_is_applied_by_git_to_the_file_it_names_and_also_below_the_top_of_a_repository() {
        let dir = scratch("named");
        let (repo, copy) = (dir.join("repo"), dir.join("copy"));
        for top in [&repo.join("sub"), &copy] {
            write(top.join("foo"), "");
            write(top.join("foo \"z/foo\""), "");
            write(top.join("back\\slash"), "one\n");
            write(top.join("said"), "one\n");
            write(top.join("blob"), "text\n");
        }
        let git = |at: &Path, words: &[&str]| {
            let mut c = std::process::Command::new("git");
            let o = c.args(words).current_dir(at).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
            assert!(o.status.success(), "{words:?}: {}", String::from_utf8_lossy(&o.stderr));
        };
        git(&repo, &["init", "-q", "."]);
        assert!(below_a_repository(&repo.join("sub")) && !below_a_repository(&repo) && !below_a_repository(&dir));
        let was = began(&copy).unwrap();
        fs::remove_file(copy.join("foo \"z/foo\"")).unwrap();
        for file in ["back\\slash", "said", "new \"one\""] {
            write(copy.join(file), "two\n");
        }
        fs::remove_file(copy.join("blob")).unwrap();
        std::os::unix::fs::symlink("said", copy.join("blob")).unwrap();
        let of = |plain: bool| {
            let (mut text, mut aside) = (vec![], vec![]);
            for change in &apart(&was, Some(&repo.join("sub")), &copy).unwrap() {
                patch(change, plain, &mut text, &mut |said| aside.push(said)).unwrap();
            }
            (text, aside)
        };
        let ((whole, _), (plain, aside)) = (of(false), of(true));
        fs::write(dir.join("whole"), whole).unwrap();
        fs::write(dir.join("plain"), plain).unwrap();
        assert!(
            std::process::Command::new("cp")
                .arg("-a")
                .arg(repo.join("sub"))
                .arg(dir.join("top"))
                .status()
                .unwrap()
                .success()
        );
        git(&dir.join("top"), &["init", "-q", "."]);
        git(&dir.join("top"), &["apply", "../whole"]);
        fs::remove_dir_all(dir.join("top/.git")).unwrap();
        let left = apart(&began(&dir.join("top")).unwrap(), Some(&dir.join("top")), &copy).unwrap();
        assert!(left.iter().all(|change| change.folder), "no more than the folder that holds nothing now: {left:?}");
        let sub = repo.join("sub");
        git(&sub, &["apply", "-p1", "../../plain"]);
        for file in ["back\\slash", "said", "new \"one\""] {
            assert_eq!(fs::read_to_string(sub.join(file)).unwrap(), "two\n", "{file}");
        }
        assert!(sub.join("foo").exists() && sub.join("foo \"z/foo\"").exists());
        assert_eq!(aside.len(), 2, "the empty file that is gone and the link are said: {aside:?}");
        fs::write(sub.join("blob"), [0u8, 159, 146]).unwrap();
        let (text, aside) = of(false);
        assert!(
            !String::from_utf8_lossy(&text).contains("blob") && aside == ["blob is not text, which a patch does not carry"]
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// The names of what each side holds are git's own, which it can find the text before a change by.
    #[test]
    fn a_patch_names_what_a_file_holds_as_git_does() {
        let dir = scratch("blob");
        write(dir.join("hello"), "hello\n");
        assert_eq!(Side::File(dir.join("hello"), false).blob().unwrap(), "ce013625030ba8dba906f756967f9e9ca394464a");
        assert_eq!(Side::Link(String::new()).blob().unwrap(), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(Side::Nothing.blob().unwrap(), "0".repeat(40));
        fs::remove_dir_all(dir).unwrap();
    }

    /// Held against the two programs that apply patches: a file with nothing in it, a file that may be run, links, and
    /// each in the place of another or of a folder. `patch` refuses a file in the place of a folder from git too.
    #[test]
    fn a_patch_makes_of_the_folder_what_the_box_holds_with_either_program() {
        let dir = scratch("applied");
        let (folder, copy) = (dir.join("folder"), dir.join("copy"));
        let link = |to: &str, at: PathBuf| std::os::unix::fs::symlink(to, at).unwrap();
        let run = |at: PathBuf, mode: u32| fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
        for top in [&folder, &copy] {
            write(top.join("empty-goes"), "");
            write(top.join("becomes-a-file/empty"), "");
            write(top.join("becomes-a-file/more/x"), "x\n");
            write(top.join("runs"), "#!/bin/sh\n");
            write(top.join("becomes-a-link"), "a file\n");
            link("before", top.join("leads"));
            link("somewhere", top.join("no-longer-a-link"));
        }
        let was = began(&copy).unwrap();
        for gone in ["empty-goes", "becomes-a-link", "leads", "no-longer-a-link"] {
            fs::remove_file(copy.join(gone)).unwrap();
        }
        fs::remove_dir_all(copy.join("becomes-a-file")).unwrap();
        write(copy.join("becomes-a-file"), "one\n");
        write(copy.join("empty-comes"), "");
        run(copy.join("runs"), 0o755);
        link("target", copy.join("becomes-a-link"));
        link("after", copy.join("leads"));
        write(copy.join("no-longer-a-link"), "a file, with no line's end");
        let (mut text, mut aside) = (vec![], vec![]);
        let mut changes = apart(&was, Some(&folder), &copy).unwrap();
        changes.sort_by_key(|change| change.how != How::Deleted);
        for change in &changes {
            patch(change, false, &mut text, &mut |said| aside.push(said)).unwrap();
        }
        fs::write(dir.join("patch"), &text).unwrap();
        assert_eq!(aside, ["becomes-a-file/ is a folder that was removed, which a patch does not carry"]);
        for program in [&["git", "apply"][..], &["patch", "-p1", "--quiet", "-i"]] {
            let applied = dir.join(format!("by-{}", program[0]));
            assert!(std::process::Command::new("cp").arg("-a").arg(&folder).arg(&applied).status().unwrap().success());
            if program[0] == "patch" {
                fs::remove_dir_all(applied.join("becomes-a-file")).unwrap();
                let of_that = |part: &&str| !part.starts_with("a/becomes-a-file");
                let text = String::from_utf8(text.clone()).unwrap();
                let rest: String =
                    text.split("diff --git ").skip(1).filter(of_that).map(|part| format!("diff --git {part}")).collect();
                fs::write(dir.join("patch"), rest).unwrap();
                write(applied.join("becomes-a-file"), "one\n");
            }
            let mut apply = std::process::Command::new(program[0]);
            let o = apply.args(&program[1..]).arg(dir.join("patch")).current_dir(&applied).output().unwrap();
            let said = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned();
            assert!(o.status.success(), "{program:?}: {said}\n{}", String::from_utf8_lossy(&text));
            let left = apart(&began(&applied).unwrap(), Some(&applied), &copy).unwrap();
            assert!(left.is_empty(), "{program:?} leaves {left:?}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_lay_in_a_folder_is_gone_whatever_has_taken_the_place_of_the_folder() {
        for instead in ["a file", "a link to itself", "a link to its like"] {
            let dir = scratch("instead");
            let (folder, copy) = (dir.join("folder"), dir.join("copy"));
            for top in [&folder, &copy] {
                write(top.join("a/below/x"), "x");
                write(top.join("like/below/x"), "x");
            }
            let was = began(&copy).unwrap();
            fs::remove_dir_all(copy.join("a")).unwrap();
            match instead {
                "a file" => write(copy.join("a"), "now a file"),
                "a link to itself" => std::os::unix::fs::symlink("a", copy.join("a")).unwrap(),
                _ => std::os::unix::fs::symlink("like", copy.join("a")).unwrap(),
            }
            let (written, gone) = since(&was, &copy).unwrap();
            assert_eq!(written, [(PathBuf::from("a"), false)], "{instead}");
            let folders_and_file = [("a", true), ("a/below", true), ("a/below/x", false)];
            assert_eq!(gone, folders_and_file.map(|(path, folder)| (PathBuf::from(path), folder)), "{instead}");
            let changes = apart(&was, Some(&folder), &copy).unwrap();
            assert_eq!(take(&changes, &folder), Ok((1, 1)), "{instead}: {changes:?}");
            assert!(
                folder.join("a").symlink_metadata().is_ok_and(|is| !is.is_dir()) && folder.join("like/below/x").exists()
            );
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_folder_that_is_made_again_after_a_mark_does_not_bring_back_what_it_held() {
        let dir = scratch("made-again");
        let (folder, one, two) = (dir.join("folder"), dir.join("one"), dir.join("two"));
        write(folder.join("d/keeps/x"), "x");
        fs::create_dir_all(folder.join("d/empty/deeper")).unwrap();
        fs::create_dir_all(&one).unwrap();
        delete(one.join("d"));
        write(two.join("d/keeps/y"), "y");
        let told: Vec<(How, PathBuf)> = folders(&[two, one], &[folder]).into_iter().map(|c| (c.how, c.path)).collect();
        assert_eq!(told, [(How::Deleted, PathBuf::from("d/empty"))]);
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
        write(one.join("src/main.rs"), "fn main() { run() }");
        delete(one.join("src/old.rs"));
        anew(one.join("docs"));
        write(one.join("docs/c"), "c");
        delete(two.join("docs"));
        write(two.join("lib"), "a file now");
        write(two.join("src/old.rs"), "back");
        write(two.join("new/deep/file"), "new");

        let layers = [two.clone(), one.clone(), folder.clone()];
        let (lower, upper) = (Stack::of(&layers[1..]), Stack::of(&layers));
        let text = |stack: &Stack, path: &str| stack.find(Path::new(path)).and_then(|(at, _)| fs::read_to_string(at).ok());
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
        assert_eq!(
            (text(&upper, "docs/c"), text(&upper, "lib/x/y"), text(&upper, "lib").as_deref()),
            (None, None, Some("a file now"))
        );
        assert_eq!(text(&upper, "src/old.rs").as_deref(), Some("back"));
        assert_eq!(names(&upper, ""), ["lib", "new", "said", "src"]);
        assert_eq!(names(&upper, "src"), ["main.rs", "old.rs"]);
        assert!(names(&upper, "docs").is_empty() && names(&upper, "lib").is_empty());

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
        let three = dir.join("three");
        write(three.join("said"), "from the folder");
        write(three.join("src/main.rs"), "fn main() {}");
        let all = [three.clone(), folder.clone()];
        fs::set_permissions(three.join("src/main.rs"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(folder.join("src/main.rs"), fs::Permissions::from_mode(0o644)).unwrap();
        fs::set_permissions(three.join("said"), fs::metadata(folder.join("said")).unwrap().permissions()).unwrap();
        assert_eq!(short(&all[..1], &all[1..]), ["Changed src/main.rs"]);
        assert_eq!(short(&all[..1], &[]), ["Added said", "Added src/main.rs"]);
        let (upper, lower) = (dir.join("upper"), dir.join("lower"));
        write(lower.join("a/b/below"), "below");
        anew(upper.join("a"));
        write(upper.join("a/b/above"), "above");
        let both = [upper, lower];
        assert_eq!(names(&Stack::of(&both), "a/b"), ["above"]);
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
        write(top.join("said"), "two");
        delete(top.join("gone"));
        write(top.join("lib"), "a file now");
        write(top.join("tool"), "#!/bin/sh\n");
        fs::set_permissions(top.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(top.join("blob"), [0u8, 159, 146, 150]).unwrap();
        std::os::unix::fs::symlink("said", top.join("link")).unwrap();
        write(top.join("new/deep/file"), "new");
        let changes = between(std::slice::from_ref(&top), std::slice::from_ref(&folder));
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
        assert!(between(std::slice::from_ref(&top), std::slice::from_ref(&folder)).is_empty());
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
        write(top.join("sly\n--- a/said\n+++ b/said"), "x\n");
        std::os::unix::fs::symlink("said", folder.join("pipe")).unwrap();
        let pipe = std::ffi::CString::new(top.join("pipe").as_os_str().as_bytes()).unwrap();
        // SAFETY: a string that ends in a zero.
        assert_eq!(unsafe { libc::mknod(pipe.as_ptr(), libc::S_IFIFO | 0o644, 0) }, 0);
        let (mut out, mut aside) = (vec![], vec![]);
        for change in between(std::slice::from_ref(&top), std::slice::from_ref(&folder)) {
            patch(&change, false, &mut out, &mut |said| aside.push(said)).unwrap();
        }
        let out = String::from_utf8(out).unwrap();
        let out: String = out.split_inclusive('\n').filter(|line| !line.starts_with("index ")).collect();
        let of = |name: &str, kind: &str| format!("diff --git a/{name} b/{name}\n{kind}");
        let want = [
            of("gone", "deleted file mode 100644\n--- a/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-was here\n"),
            of(
                "link",
                "new file mode 120000\n--- /dev/null\n+++ b/link\n@@ -0,0 +1 @@\n+/etc/passwd\n\\ No newline at end of file\n",
            ),
            of("new/file", "new file mode 100644\n--- /dev/null\n+++ b/new/file\n@@ -0,0 +1 @@\n+new\n"),
            of("said", "--- a/said\n+++ b/said\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n"),
            of("tool", "new file mode 100755\n--- /dev/null\n+++ b/tool\n@@ -0,0 +1 @@\n+#!/bin/sh\n"),
            of("with space", "--- a/with space\t\n+++ b/with space\t\n@@ -1 +1 @@\n-a\n+b\n"),
        ];
        assert_eq!(out, want.concat());
        assert_eq!(
            aside,
            [
                "blob is not text, which a patch does not carry",
                "pipe is or was neither a file nor a link, which a patch does not carry",
                "sly\\n--- a/said\\n+++ b/said has a line break or the like in its name, which a patch does not carry",
            ]
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

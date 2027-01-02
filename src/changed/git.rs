//! What of a box's work is git's: which of it is taken into a folder with a repository, which is left out or kept as the
//! folder has it, and when nothing is written, since commits would be lost or the repository left in two minds.

use super::*;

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
pub(super) fn staged(index: &[u8]) -> Option<String> {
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

/// What a change puts at its path, as `state` tells it: nothing where it deletes.
pub fn puts(change: &Change) -> String {
    change.after.as_deref().map(state).unwrap_or_default()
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
pub fn is_there_already(change: &Change, into: &Path) -> bool {
    let at = |path: PathBuf| path.symlink_metadata().ok().map(|is| (path, is));
    let (here, new) = (at(into.join(&change.path)), change.after.clone().and_then(at));
    here.zip(new).is_some_and(|(here, new)| here.1.is_dir() && new.1.is_dir() || same(&here, &new))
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
    let had = if kept(&packed).is_some() { &first } else { &ours };
    let lies_under = |name: &&String| {
        let path = top.join(name);
        let here = if files.contains_key(path.as_path()) { None } else { here(&path) };
        let moved = theirs.get(*name) != had.get(*name) && theirs.get(*name) != ours.get(*name);
        moved && here.is_some_and(|is| theirs.get(*name) != Some(&is))
    };
    if files.contains_key(packed.as_path()) && theirs.keys().any(|name| lies_under(&name)) {
        return vec![(packed, OfGit::Torn("would take a branch off a commit that the box does not know"))];
    }
    let stashes = top.join("logs/refs/stash");
    let of_stashes = |text: Option<String>| -> BTreeSet<String> {
        text.unwrap_or_default().lines().filter_map(|line| line.split(' ').nth(1).map(String::from)).collect()
    };
    let knows: BTreeSet<String> = of_stashes(after(&stashes)).union(&of_stashes(kept(&stashes))).cloned().collect();
    let lost = of_stashes(here(&stashes)).into_iter().any(|stash| !knows.contains(&stash) && !seen.contains(&stash));
    let as_it_was = goes.known(&stashes) || goes.untouched(&stashes);
    if files.contains_key(stashes.as_path()) && !as_it_was && lost {
        return vec![(stashes, OfGit::Torn("would lose a stash that the box does not know"))];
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

/// The `.git` that a path lies in, and the path from there.
pub(super) fn in_a_repository(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let at = path.iter().position(|part| part == ".git")?;
    Some((path.iter().take(at + 1).collect(), path.iter().skip(at + 1).collect()))
}

/// Whether a path from a `.git` is of the commits and files that git keeps by their checksums, a submodule's among them.
pub(super) fn holds_commits(within: &Path) -> bool {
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

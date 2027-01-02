//! What a box changed, between any two of its moments.

use super::*;
use std::collections::BTreeSet;

/// Where git writes down what was checked out in the repository at the top of a box's work.
const LOG: &str = ".git/logs/HEAD";

/// What a box changed between two moments, in its system and in its work.
pub struct Changes {
    /// The folder the box works on, where it has one.
    pub of: Option<PathBuf>,
    /// Where the box shows its work, which the paths of the work's changes are below.
    pub work_at: PathBuf,
    pub system: Vec<crate::changed::Change>,
    pub work: Vec<crate::changed::Change>,
    /// What is hidden from the box of the folder it works on, and the box has one of its own of or took away: no change of its.
    pub hidden: Vec<PathBuf>,
    /// All that is hidden from it, or was.
    pub(super) hides: BTreeSet<PathBuf>,
    /// The box's own folder of what is kept of it.
    pub(super) dir: PathBuf,
    /// The copy of the folder that the box stands on, where it stands on one.
    pub(super) frozen: Option<PathBuf>,
    /// The commit that git stood at at the earlier moment, by the log of the repository at the top of the work.
    pub(super) stood: Option<String>,
    /// When they began to be told, for a box whose work is about to be taken.
    pub(super) begun: Option<Moment>,
    /// That they are told from how the box began, up to what it holds now, and by its folder as that is now.
    pub(super) from_first: bool,
    pub(super) till_now: bool,
    pub(super) live: bool,
    /// For a box that is held by Landlock: what its changes were told by.
    pub(super) record: Option<CopyOf>,
}

/// What the changes of a box that is held by Landlock were told by: the copy that holds the later moment, and what
/// it was written down as at the earlier one.
pub(super) struct CopyOf {
    pub(super) record: PathBuf,
    pub(super) copy: PathBuf,
    /// Whether they are held against the folder they go into, which they are from how the box began.
    pub(super) into: bool,
    /// Whether they are all of the box's work, from how it began to what it holds now.
    pub(super) whole: bool,
}

/// What a box that is held by Landlock changed in its copy, as it goes into a folder.
pub(super) fn work_of_a_copy(
    record: &Path,
    folder: Option<&Path>,
    copy: &Path,
) -> Result<Vec<crate::changed::Change>, String> {
    let mut work = crate::changed::apart(&crate::changed::kept(record)?, folder, copy)?;
    let gone = |change: &crate::changed::Change| change.how != crate::changed::How::Deleted;
    work.sort_by(|one, other| one.path.cmp(&other.path).then(gone(one).cmp(&gone(other))));
    Ok(work)
}

impl Changes {
    /// The work's changes as they go into a folder, where they are not the same wherever they go: into another folder
    /// than the box's own for a box that holds them against that folder, and into its own for a box on a copy of it.
    pub fn as_they_go(&self, folder: &Path) -> Result<Option<Vec<crate::changed::Change>>, String> {
        if let Some(copy) = self.frozen.as_ref().filter(|_| self.from_first && self.till_now && self.is_own(folder)) {
            let gave = Agreed::of(&self.dir).map(|agreed| agreed.gave).unwrap_or_default();
            let mut work = self.work.clone();
            work.extend(crate::changed::put_back(&gave, &self.work, copy, folder));
            without_the_hidden(&mut work, &self.hides);
            return Ok(Some(work));
        }
        match &self.record {
            Some(told) if told.into && !self.is_own(folder) => {
                let mut work = work_of_a_copy(&told.record, Some(folder), &told.copy)?;
                without_the_hidden(&mut work, &self.hides);
                Ok(Some(work))
            }
            _ => Ok(None),
        }
    }

    /// What the changes are held against as they go into a folder.
    pub fn goes<'g>(&self, into: &'g Path) -> crate::changed::Goes<'g> {
        let own = self.is_own(into);
        let agreed = Agreed::of(&self.dir).filter(|_| own);
        let live = self.live && (own || self.record.is_some());
        let when = |agreed: &Agreed| if self.from_first && self.till_now { agreed.since } else { agreed.first };
        let since = agreed.as_ref().map(when);
        let since = since.map(|(seconds, more)| std::time::UNIX_EPOCH + std::time::Duration::new(seconds, more));
        let gave = agreed.filter(|_| self.till_now).map(|agreed| agreed.gave).unwrap_or_default();
        let whole = own && self.from_first;
        let stood = self.stood.clone();
        crate::changed::Goes { into, live, since, whole, stood, own: self.of.clone(), gave }
    }

    fn is_own(&self, folder: &Path) -> bool {
        let own = self.of.as_ref().and_then(|of| fs::canonicalize(of).ok());
        own.is_some() && own == fs::canonicalize(folder).ok()
    }

    /// Why this work can't be written into a folder, where that is since something in there was hidden from the box.
    pub fn in_the_place_of_a_hidden_one(&self, work: &[crate::changed::Change], into: &Path) -> Option<String> {
        in_the_place_of_one(work, &self.hides, into)
    }

    /// What was left out of the folder before, since another program would run it by itself.
    pub fn left_before(&self, into: &Path) -> std::collections::BTreeMap<PathBuf, PathBuf> {
        let left = match self.is_own(into) {
            true => Agreed::of(&self.dir).unwrap_or_default().left,
            false => LeftOut::of(&self.left_out_of(into)).0,
        };
        left.into_iter().map(|(path, told)| (path, told.into())).collect()
    }

    /// Where it is written down for another folder than the box's own.
    fn left_out_of(&self, into: &Path) -> PathBuf {
        let folder = fs::canonicalize(into).unwrap_or_else(|_| into.to_path_buf());
        self.dir.join(format!("left-{}", crate::kept::hash(folder)))
    }

    /// Adds what was left out now to what was before and is none of it any more: of all the box's work, nothing else is.
    fn still_left(
        &self,
        left: &mut std::collections::BTreeMap<PathBuf, String>,
        work: &[crate::changed::Change],
        others: &std::collections::BTreeMap<PathBuf, PathBuf>,
        all: bool,
    ) {
        if all && self.from_first && self.till_now {
            left.clear();
        }
        work.iter().for_each(|change| _ = left.remove(&change.path));
        left.extend(others.iter().map(|(path, told)| (path.clone(), told.display().to_string())));
    }

    /// Whether a box on a copy of its folder gave the folder just this, so that what lies there now is somebody else's doing.
    pub fn gave_this(&self, into: &Path, change: &crate::changed::Change) -> bool {
        let gave = || Agreed::of(&self.dir).and_then(|agreed| agreed.gave.get(&change.path).cloned());
        self.frozen.is_some() && self.is_own(into) && gave().is_some_and(|gave| gave == crate::changed::puts(change))
    }

    /// Called once `work` was written into `into`: when that is the box's own folder, the copy as it is now is what
    /// the folder was given, so it is written down anew, but for the paths in `left`, which were not written, and for all but
    /// `work` where that was not `all` there was to write. `others` are those of them that another program would run.
    pub fn taken(
        &self,
        into: &Path,
        work: &[crate::changed::Change],
        left: &BTreeSet<PathBuf>,
        others: &std::collections::BTreeMap<PathBuf, PathBuf>,
        all: bool,
    ) -> Result<(), String> {
        if !self.is_own(into) {
            let at = self.left_out_of(into);
            let mut left = LeftOut::of(&at);
            self.still_left(&mut left.0, work, others, all);
            return if left.0.is_empty() && !at.exists() { Ok(()) } else { written_down(&at, &left) };
        }
        let sees_the_folder = all && self.live && self.till_now && self.record.is_none();
        {
            let mut agreed = Agreed::of(&self.dir).unwrap_or_default();
            if let Some(begun) = self.begun.filter(|_| {
                sees_the_folder && !left.iter().any(|path| crate::changed::is_gits(path) && path.ends_with("index"))
            }) {
                agreed.since = begun;
            }
            for (path, is) in crate::changed::given(work, self.frozen.is_some()) {
                match self.till_now {
                    true => agreed.gave.insert(path, is),
                    false => agreed.gave.remove(&path),
                };
            }
            self.still_left(&mut agreed.left, work, others, all);
            agreed.keep(&self.dir)?;
        }
        let Some(told) = &self.record else { return Ok(()) };
        let given: BTreeSet<&Path> = work.iter().flat_map(|change| change.path.ancestors()).collect();
        let gone: BTreeSet<&Path> =
            work.iter().filter(|change| change.after.is_none()).map(|change| &*change.path).collect();
        let is_gone = |path: &Path| path.ancestors().any(|above| gone.contains(above)) && !into.join(path).exists();
        let was_given = |path: &Path| given.contains(path) || is_gone(path);
        let stays = |path: &Path| left.contains(path) || !(all && told.whole) && !was_given(path);
        let record = self.dir.join(BEGAN);
        let mut now = crate::changed::began(&told.copy)?;
        now.retain(|was| !stays(&was.path()));
        now.extend(crate::changed::kept(&record)?.into_iter().filter(|was| stays(&was.path())));
        crate::changed::keep(&now, &record)
    }
}

/// Seconds since 1970, and thousandths of a millionth of one.
pub(super) type Moment = (u64, u32);

/// This moment, as the kernel writes it on a file that is made now, so that it can be held against other files' times.
pub(super) fn moment() -> Result<Moment, String> {
    let home = store::home()?;
    let at = home.join(format!(".moment-{}", std::process::id()));
    let made = fs::create_dir_all(&home).and_then(|()| fs::write(&at, "")).and_then(|()| at.metadata()?.modified());
    let _ = fs::remove_file(&at);
    let since = made.map_err(|e| format!("{}: {e}", at.display()))?.duration_since(std::time::UNIX_EPOCH);
    since.map(|since| (since.as_secs(), since.subsec_nanos())).map_err(|e| e.to_string())
}

/// What a box and its folder know of each other.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Agreed {
    /// When the box was about to be made, and when it last saw all of its folder.
    pub(super) first: Moment,
    pub(super) since: Moment,
    /// What the box gave the folder, each file with its checksum: where git stood, and all of it for a box on a copy.
    #[serde(with = "by_bytes")]
    pub(super) gave: std::collections::BTreeMap<PathBuf, String>,
    /// What was left out since another program would run it by itself, each with what it is told as.
    #[serde(default, with = "by_bytes", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) left: std::collections::BTreeMap<PathBuf, String>,
}

/// Paths that need not be text, written down as text: as they are after a `=`, or their bytes in hex.
mod by_bytes {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;

    pub fn serialize<S: Serializer>(all: &BTreeMap<PathBuf, String>, to: S) -> Result<S::Ok, S::Error> {
        let name = |path: &PathBuf| match path.to_str() {
            Some(text) => format!("={text}"),
            None => path.as_os_str().as_bytes().iter().map(|byte| format!("{byte:02x}")).collect(),
        };
        all.iter().map(|(path, is)| (name(path), is)).collect::<BTreeMap<_, _>>().serialize(to)
    }

    pub fn deserialize<'d, D: Deserializer<'d>>(from: D) -> Result<BTreeMap<PathBuf, String>, D::Error> {
        let all = BTreeMap::<String, String>::deserialize(from)?;
        let path = |name: &str| match name.strip_prefix('=') {
            Some(text) => Some(PathBuf::from(text)),
            None => {
                let two = |n: usize| u8::from_str_radix(name.get(n..n + 2)?, 16).ok();
                (0..name.len()).step_by(2).map(two).collect::<Option<Vec<u8>>>().map(|all| OsString::from_vec(all).into())
            }
        };
        Ok(all.into_iter().filter_map(|(name, is)| Some((path(&name)?, is))).collect())
    }
}

impl Agreed {
    /// What is left of it when a box goes back to a mark: when it began, and what it gave where git had no part in it.
    pub(super) fn at_a_mark(self) -> Agreed {
        let gits = self.gave.keys().filter(|path| crate::changed::is_gits(path)).count();
        let gave = if gits > 0 { Default::default() } else { self.gave };
        Agreed { first: self.first, since: self.first, gave, left: self.left }
    }

    pub(super) fn of(dir: &Path) -> Option<Agreed> {
        serde_json::from_slice(&fs::read(dir.join(AGREED)).ok()?).ok()
    }

    pub(super) fn keep(&self, dir: &Path) -> Result<(), String> {
        written_down(&dir.join(AGREED), self)
    }
}

/// Writes something down whole or not at all.
pub(super) fn written_down(at: &Path, what: &impl Serialize) -> Result<(), String> {
    let new = at.with_extension("new");
    let written = serde_json::to_vec(what).map_err(std::io::Error::other).and_then(|text| fs::write(&new, text));
    written.and_then(|()| fs::rename(&new, at)).map_err(|e| format!("{}: {e}", at.display()))
}

/// What was left out of a folder that is not the box's own, as `Agreed` has it for that one.
#[derive(Default, Serialize, Deserialize)]
struct LeftOut(#[serde(with = "by_bytes")] std::collections::BTreeMap<PathBuf, String>);

impl LeftOut {
    fn of(at: &Path) -> LeftOut {
        fs::read(at).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }
}

/// What a box changed from mark `from`, or from what it stood on at first for 0, to mark `to`, or to what it holds
/// now when none is named: what it wrote since its last mark is part of that.
pub fn changes<T>(
    name: &str,
    from: u32,
    to: Option<u32>,
    still: Option<&str>,
    then: impl FnOnce(&Changes) -> Result<T, String>,
) -> Result<T, String> {
    let (found, _held) = match still {
        Some(to) => idle(name, to).map(|(found, held)| (found, Some(held)))?,
        None => {
            let found = self::found(name)?;
            match found.dir.join(SEALING).exists() {
                true => idle(name, "ask again").map_or((found, None), |(found, _held)| (found, None)),
                false => (found, None),
            }
        }
    };
    let begun = still.map(|_| moment()).transpose()?;
    let made = &found.made;
    let how = format!("`cardboard history {name}` lists its marks");
    if let Some(n) = [Some(from), to].into_iter().flatten().find(|n| *n != 0 && !made.marks.iter().any(|m| m.n == *n)) {
        return Err(format!("{name} has no mark {n}; {how}"));
    }
    let chain = made.up_to(to.map_or(made.at, |n| (n != 0).then_some(n)));
    let Some(after) = (match from {
        0 => Some(0),
        n => chain.iter().position(|mark| mark.n == n).map(|at| at + 1),
    }) else {
        let later = to.map_or("what it holds now".to_string(), |n| format!("mark {n}"));
        return Err(format!(
            "mark {from} of {name} does not lead up to {later}, so nothing changed from the one to the other; {how}"
        ));
    };
    if made.alone() {
        let _ = after;
        let marked = |n: u32| {
            let mark = made.marks.iter().find(|mark| mark.n == n);
            mark.ok_or(format!("{name} has no mark {n}; {how}")).and_then(|mark| layer(&mark.layer))
        };
        let record = match from {
            0 => found.dir.join(BEGAN),
            n => marked(n)?.join(BEGAN),
        };
        let copy = match to {
            None => found.dir.join("files"),
            Some(0) => return Err(not_alone(name, "no copy of how it began, so nothing is told up to that")),
            Some(n) => marked(n)?.join("work"),
        };
        let (before, into) = match from {
            0 => (made.of.clone(), true),
            n => (Some(marked(n)?.join("work")), false),
        };
        let mut work = work_of_a_copy(&record, before.as_deref(), &copy)?;
        let hides = hidden_from(&found.dir, made)?;
        let hidden = without_the_hidden(&mut work, &hides);
        let stood = before.as_ref().filter(|_| from != 0).and_then(|at| crate::changed::stood_at(&at.join(LOG)));
        let record = CopyOf { record, copy, into, whole: from == 0 && to.is_none() };
        let (of, work_at) = (made.of.clone(), made.work().to_path_buf());
        let (dir, from_first, till_now) = (found.dir.clone(), from == 0, to.is_none());
        return then(&Changes {
            of,
            work_at,
            system: vec![],
            work,
            hidden,
            hides,
            dir,
            frozen: None,
            stood,
            begun,
            from_first,
            till_now,
            live: from_first,
            record: Some(record),
        });
    }
    let mut layers: [(Vec<PathBuf>, Vec<PathBuf>); 2] = Default::default();
    let [of_system, of_work] = &mut layers;
    for (part, top, (upper, lower)) in [("system", "system/top", of_system), ("work", "files", of_work)] {
        if to.is_none() {
            upper.push(found.dir.join(top));
        }
        for (at, mark) in chain.iter().enumerate().rev() {
            let kept = layer(&mark.layer)?.join(part);
            if kept.is_dir() {
                if at >= after { &mut *upper } else { &mut *lower }.push(kept);
            }
        }
    }
    let [(system_upper, mut system_lower), (work_upper, mut work_lower)] = layers;
    let reading = layers_read(false)?;
    if let Some((top, at)) = crate::changed::closed(&[&work_upper[..], &work_lower].concat(), false) {
        return Err(crate::changed::open_it(&top, &at));
    }
    if let Some((top, at)) = crate::changed::closed(&[&system_upper[..], &system_lower].concat(), false) {
        eprintln!("what the box changed of its system is not told in full: {}", crate::changed::open_it(&top, &at));
    }
    if let Some(image) = &made.image {
        system_lower.extend(image::layers(image)?.into_iter().rev());
    }
    work_lower.extend(folder(made)?);
    let mut system = if made.image.is_some() { crate::changed::between(&system_upper, &system_lower) } else { vec![] };
    let top = found.dir.join("system/top");
    let lists = sandbox::secret::LISTS.iter().map(|list| list.trim_start_matches('/'));
    let own: Vec<&str> = sandbox::places::FILES.iter().copied().chain(lists).collect();
    system.retain(|change| {
        let empty_in_top =
            |at: &PathBuf| at.starts_with(&top) && at.symlink_metadata().is_ok_and(|is| is.is_file() && is.len() == 0);
        !(own.iter().any(|file| Path::new(file) == change.path) && change.after.as_ref().is_some_and(empty_in_top))
    });
    let mut work = crate::changed::between(&work_upper, &work_lower);
    work.extend(crate::changed::folders(&work_upper, &work_lower));
    let hides = hidden_from(&found.dir, made)?;
    let hidden = without_the_hidden(&mut work, &hides);
    let log = crate::changed::Stack::of(&work_lower).find(Path::new(LOG));
    let own = made.of.as_ref().map(|of| of.join(LOG));
    let stood = log.filter(|(at, _)| Some(at) != own.as_ref()).and_then(|(at, _)| crate::changed::stood_at(&at));
    std::mem::drop(reading);
    let gone = |change: &crate::changed::Change| change.how != crate::changed::How::Deleted;
    work.sort_by(|one, other| one.path.cmp(&other.path).then(gone(one).cmp(&gone(other))));
    let (of, work_at, dir) = (made.of.clone(), made.work().to_path_buf(), found.dir.clone());
    let live = from == 0 && made.frozen.is_none();
    let frozen = made.frozen.as_ref().and(folder(made)?);
    then(&Changes {
        of,
        work_at,
        system,
        work,
        hidden,
        hides,
        dir,
        frozen,
        stood,
        begun,
        from_first: from == 0,
        till_now: to.is_none(),
        live,
        record: None,
    })
}

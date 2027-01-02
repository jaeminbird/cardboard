//! What is in the folder of a box and not to be seen in the box: a thin layer right over the folder says that it is not there, and a
//! box held by Landlock has a copy without it.
//! A path that was hidden once is hidden from that box for good, and nothing that is told of the box or taken out of it touches it.

use super::*;
use std::collections::BTreeSet;
use std::os::unix::fs::{FileTypeExt, MetadataExt};

/// That layer in a box's folder, and the list of all that is in it.
pub(super) const LAYER: &str = "hidden";
const LIST: &str = "hides";

/// A path in the folder of a box, as `--hide` takes it: from the top of the folder, and not out of it.
pub fn hidden(path: &str) -> Result<PathBuf, String> {
    use std::path::Component::{CurDir, Normal};
    let parts: Vec<_> = Path::new(path).components().filter(|part| *part != CurDir).collect();
    match !parts.is_empty() && parts.iter().all(|part| matches!(part, Normal(_))) {
        true => Ok(parts.iter().collect()),
        false => {
            Err(format!("--hide {path}: name a file or a folder that is in the folder of the box, by its path from there"))
        }
    }
}

/// What the options that a box is entered with hide of its folder.
pub(super) fn hides(enters: &[String]) -> BTreeSet<PathBuf> {
    enters.windows(2).filter(|two| two[0] == "--hide").filter_map(|two| hidden(&two[1]).ok()).collect()
}

pub(super) fn nothing_to_hide() -> String {
    "--hide names what is in the folder of a box and not to be seen in it: name the folder with --dir".to_string()
}

/// All that is hidden from a box: by its options, and for any command before.
pub(super) fn hidden_from(dir: &Path, made: &Made) -> Result<BTreeSet<PathBuf>, String> {
    let at = dir.join(LIST);
    let before: Vec<String> = match fs::read(&at) {
        Ok(text) => {
            serde_json::from_slice(&text).map_err(|e| format!("what is hidden from the box: {}: {e}", at.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(format!("what is hidden from the box: {}: {e}", at.display())),
    };
    Ok(before
        .into_iter()
        .map(|path| hidden(&path))
        .collect::<Result<BTreeSet<_>, _>>()?
        .into_iter()
        .chain(hides(&made.enters))
        .collect())
}

/// Gives a fork what is hidden from the box it is of.
pub(super) fn goes_with_a_fork(of: &Path, to: &Path) -> Result<(), String> {
    match fs::copy(of.join(LIST), to.join(LIST)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("what is hidden from the box: {e}")),
        _ => Ok(()),
    }
}

/// Writes down that these are hidden from a box for good, besides what was before.
pub(super) fn remembers(dir: &Path, made: &Made, more: &BTreeSet<PathBuf>) -> Result<BTreeSet<PathBuf>, String> {
    let all: BTreeSet<PathBuf> = hidden_from(dir, made)?.union(more).cloned().collect();
    if !all.is_empty() {
        let list: Vec<String> = all.iter().map(|path| path.display().to_string()).collect();
        changes::written_down(&dir.join(LIST), &list)?;
    }
    Ok(all)
}

/// The same paths with what each of them leads to in the folder, where one is a link or lies under one: what is there would be seen
/// by its other name.
pub(super) fn with_what_they_lead_to(folder: &Path, paths: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let Ok(top) = fs::canonicalize(folder) else { return paths.clone() };
    let leads = |path: &PathBuf| fs::canonicalize(top.join(path)).ok()?.strip_prefix(&top).ok().map(Path::to_path_buf);
    let all = paths.iter().filter_map(leads).filter(|to| !to.as_os_str().is_empty());
    paths.iter().cloned().chain(all).collect()
}

/// Whether the disk of a folder takes a name for the same whether it is written in capitals or not, by what is in the folder and by
/// these paths in it.
fn takes_capitals_for_the_same(top: &Path, paths: &BTreeSet<PathBuf>) -> bool {
    let there = fs::read_dir(top).into_iter().flatten().flatten().map(|entry| PathBuf::from(entry.file_name()));
    there.chain(paths.iter().cloned()).any(|path| {
        let name = path.to_string_lossy().into_owned();
        let turned = |c: char| if c.is_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() };
        let other: String = name.chars().map(turned).collect();
        let which = |name: &str| top.join(name).symlink_metadata().ok().map(|is| (is.dev(), is.ino()));
        name != other && which(&name).is_some() && which(&name) == which(&other)
    })
}

/// Whether a path is there by the very names that the folders list, where it is there at all.
fn is_written_so(top: &Path, path: &Path) -> bool {
    path.ancestors().filter(|one| !one.as_os_str().is_empty()).all(|one| {
        let at = top.join(one);
        let lists = |name| fs::read_dir(at.parent()?).ok()?.flatten().find(|entry| entry.file_name() == name);
        at.symlink_metadata().is_err() || at.file_name().and_then(lists).is_some()
    })
}

/// Holds against the folder of a box, and against what the box has, that these can be hidden from it. `of` is the box, where there
/// is one yet, and `copied` says that it works on a copy of the folder.
pub(super) fn can_hide(
    folder: &Path,
    paths: &BTreeSet<PathBuf>,
    of: Option<(&Path, &Made)>,
    copied: bool,
) -> Result<(), String> {
    let hidden_already = of.map(|(dir, made)| hidden_from(dir, made)).transpose()?.unwrap_or_default();
    let paths: &BTreeSet<PathBuf> = &paths.iter().filter(|path| !lies_in(path, &hidden_already)).cloned().collect();
    let Some(first) = paths.first() else { return Ok(()) };
    let (all, takes_any) = (with_what_they_lead_to(folder, paths), takes_capitals_for_the_same(folder, paths));
    if let Some(path) = all.iter().find(|path| takes_any && !is_written_so(folder, path)) {
        return Err(format!(
            "--hide {}: in your folder that is written with other capitals: write it as it is there",
            path.display()
        ));
    }
    if !copied && takes_any {
        return Err(format!(
            "--hide {}: the disk of this folder takes a name for the same in capitals, and by that one the box would see it. Create the \
             box with --frozen, which works on a copy",
            first.display()
        ));
    }
    let Some((dir, made)) = of else { return Ok(()) };
    for path in all.iter().filter(|path| !lies_in(path, &hidden_already)) {
        if has_its_own(dir, made, path)? {
            return Err(format!(
                "--hide {}: the box has one of its own there from before, which may be a copy of yours: hide it from a new box",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Whether a path is one of these or lies in one.
fn lies_in(path: &Path, these: &BTreeSet<PathBuf>) -> bool {
    path.ancestors().any(|above| these.contains(above))
}

/// Whether a box wrote something at a path of its work, now or in a mark of it.
fn has_its_own(dir: &Path, made: &Made, path: &Path) -> Result<bool, String> {
    let has = |work: &Path| {
        let is = work.join(path).symlink_metadata();
        is.is_ok_and(|is| !(is.file_type().is_char_device() && is.rdev() == 0))
    };
    let of_marks = made.marks.iter().map(|mark| layer(&mark.layer)).collect::<Result<Vec<_>, _>>()?;
    Ok(has(&dir.join("files")) || of_marks.iter().any(|mark| has(&mark.join("work"))))
}

/// What links that were hidden before lead to by now, where that is hidden too from here on, which is said. What the box has
/// of its own there is no secret to it any more.
fn led_to_since(dir: &Path, made: &Made, folder: &Path, before: &BTreeSet<PathBuf>) -> Result<BTreeSet<PathBuf>, String> {
    let name = record::safe(&dir.file_name().unwrap_or_default().to_string_lossy());
    let typed = |path: &Path| record::as_typed(&[path.display().to_string()]);
    let mut more = BTreeSet::new();
    for path in before {
        for to in with_what_they_lead_to(folder, &BTreeSet::from([path.clone()])) {
            if lies_in(&to, before) {
                continue;
            }
            let (path, shown) = (typed(path), typed(&to));
            if has_its_own(dir, made, &to)? {
                eprintln!(
                    "{name}: {path} leads to {shown} now, which the box has one of its own of already, so that is not hidden"
                );
            } else {
                eprintln!("{name}: {path} leads to {shown}, which is hidden with it from here on");
                more.insert(to);
            }
        }
    }
    Ok(more)
}

/// Says of these what whoever hides them may not think of: that one is not there, and that git keeps one.
pub(super) fn says_of_the_hidden(name: &str, folder: &Path, paths: &BTreeSet<PathBuf>) {
    for path in paths {
        let shown = crate::record::as_typed(&[path.display().to_string()]);
        if folder.join(path).symlink_metadata().is_err() {
            eprintln!("{name}: there is no {shown} in the folder now. Where its folder is there, it is hidden once it is");
            continue;
        }
        let leads = with_what_they_lead_to(folder, &BTreeSet::from([path.clone()]));
        if let Some(to) = leads.iter().find(|to| *to != path) {
            let to = crate::record::as_typed(&[to.display().to_string()]);
            eprintln!("{name}: {shown} leads to {to}, which is hidden with it");
        }
        let mut git = std::process::Command::new("git");
        let git = git.arg("-C").arg(folder).args(["ls-files", "--error-unmatch", "--"]).arg(path);
        let kept = git.stdin(std::process::Stdio::null()).output().is_ok_and(|o| o.status.success());
        if kept {
            eprintln!(
                "{name}: git keeps {shown}, so what was committed of it can be read from .git in the box, and git in the box takes it for \
                 deleted: a commit of everything there takes it out of the repository"
            );
        }
    }
}

/// Makes the layer anew for a command, and writes down what is in it. A path whose folder is not there hides nothing yet.
pub(super) fn hide(dir: &Path, made: &Made, more: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    let at = dir.join(LAYER);
    store::remove(&at);
    let more: BTreeSet<PathBuf> = more.iter().cloned().collect();
    let Some(folder) = folder(made)? else { return Ok(None) };
    let before = hidden_from(dir, made)?;
    if before.is_empty() && more.is_empty() {
        return Ok(None);
    }
    let new: BTreeSet<PathBuf> = more.difference(&before).cloned().collect();
    can_hide(&folder, &new, Some((dir, made)), made.on_a_copy())?;
    if let Some(of) = &made.of {
        says_of_the_hidden(&record::safe(&dir.file_name().unwrap_or_default().to_string_lossy()), of, &new);
    }
    let new = with_what_they_lead_to(&folder, &new);
    if made.alone() {
        return remembers(dir, made, &new).map(|_| None);
    }
    let since = led_to_since(dir, made, &folder, &before)?;
    let paths = remembers(dir, made, &new.union(&since).cloned().collect())?;
    let wrong = |at: &Path| {
        let at = at.display().to_string();
        move |e: std::io::Error| format!("{at}: {e}")
    };
    let mut folders = BTreeSet::from([PathBuf::new()]);
    fs::create_dir(&at).map_err(wrong(&at))?;
    let outermost = paths.iter().filter(|path| !path.ancestors().skip(1).any(|above| paths.contains(above)));
    for path in outermost {
        let above: Vec<&Path> = path.ancestors().skip(1).collect();
        if !above.iter().all(|above| folder.join(above).symlink_metadata().is_ok_and(|is| is.is_dir())) {
            continue;
        }
        for above in above.iter().rev().filter(|above| !above.as_os_str().is_empty()) {
            if folders.insert(above.to_path_buf()) {
                fs::create_dir(at.join(above)).map_err(wrong(&at))?;
            }
        }
        crate::together::deletes(&at.join(path)).map_err(wrong(&at.join(path)))?;
    }
    for one in folders.iter().rev() {
        let is = fs::metadata(folder.join(one)).map_err(wrong(&folder.join(one)))?;
        let times = fs::File::open(at.join(one)).and_then(|made| made.set_modified(is.modified()?));
        times.and_then(|()| fs::set_permissions(at.join(one), is.permissions())).map_err(wrong(&at.join(one)))?;
    }
    Ok(Some(at))
}

/// Takes what is hidden from a box out of what it changed, with the folders that hidden ones lie in where it took those away: it
/// knows nothing of what is there. Gives what of it was changed.
pub(super) fn without_the_hidden(work: &mut Vec<crate::changed::Change>, hidden: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
    let mut touched = BTreeSet::new();
    work.retain(|change| {
        let of = hidden.iter().find(|path| change.path.starts_with(path));
        let holds = hidden.iter().find(|path| change.folder && change.after.is_none() && path.starts_with(&change.path));
        touched.extend(of.or(holds).cloned());
        of.is_none() && holds.is_none()
    });
    touched.into_iter().collect()
}

/// Why what a box changed can't be written into a folder: it has something else in the place of a folder in which a hidden one lies.
pub(super) fn in_the_place_of_one(
    work: &[crate::changed::Change],
    hidden: &BTreeSet<PathBuf>,
    into: &Path,
) -> Option<String> {
    let lies_in = |at: &Path| hidden.iter().find(|path| path.starts_with(at) && into.join(path).symlink_metadata().is_ok());
    let in_place =
        |change: &&crate::changed::Change| !change.folder && change.after.is_some() && into.join(&change.path).is_dir();
    let (change, one) = work.iter().filter(in_place).find_map(|change| Some((change, lies_in(&change.path)?)))?;
    let typed = |path: &Path| crate::record::as_typed(&[path.display().to_string()]);
    Some(format!(
        "nothing was written: the box has a file or a link in the place of your folder {}, in which {} lies, which was hidden from it. Put \
         a folder there in the box, or move that one away",
        typed(&change.path),
        typed(one)
    ))
}

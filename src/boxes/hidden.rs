//! What is in the folder of a box and not to be seen in the box: a thin layer right over the folder says that it is not there.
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

/// Holds against the folder of a box, and against what the box has, that these can be hidden from it. `dir` is the box's own folder,
/// where there is one yet, and `copied` says that the box works on a copy of the folder.
pub(super) fn can_hide(
    folder: &Path,
    paths: &BTreeSet<PathBuf>,
    of: Option<(&Path, &Made)>,
    copied: bool,
) -> Result<(), String> {
    let hidden_already = of.map(|(dir, made)| hidden_from(dir, made)).transpose()?.unwrap_or_default();
    let top = fs::canonicalize(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for path in paths {
        let wrong = |why: String| Err(format!("--hide {}: {why}", path.display()));
        let is = |at: &Path| top.join(at).symlink_metadata().ok();
        let above = path.ancestors().skip(1).filter(|above| !above.as_os_str().is_empty());
        if let Some(link) = above.filter(|above| is(above).is_some_and(|is| is.is_symlink())).last() {
            return wrong(format!("{} is a link, so name what you mean by where it lies", link.display()));
        }
        if is(path).is_some_and(|is| is.is_symlink())
            && let Some(leads) =
                fs::canonicalize(top.join(path)).ok().and_then(|to| to.strip_prefix(&top).ok().map(Path::to_path_buf))
            && !paths.iter().any(|other| leads.starts_with(other))
        {
            return wrong(format!(
                "that is a link, and what it leads to would still be seen: give --hide {} as well",
                leads.display()
            ));
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let other: String =
            name.chars().map(|c| if c.is_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect();
        let same = |one: fs::Metadata, two: fs::Metadata| (one.dev(), one.ino()) == (two.dev(), two.ino());
        if !copied
            && name != other
            && is(path).zip(is(&path.with_file_name(&other))).is_some_and(|(one, two)| same(one, two))
        {
            return wrong(format!(
                "the disk of this folder takes {other} for the same file, and by that name the box would see it. Create the box with \
                 --frozen, which works on a copy"
            ));
        }
        let Some((dir, made)) = of.filter(|_| !hidden_already.contains(path)) else { continue };
        let of_marks = made.marks.iter().map(|mark| layer(&mark.layer)).collect::<Result<Vec<_>, _>>()?;
        let has = |work: &Path| {
            work.join(path).symlink_metadata().is_ok_and(|is| !(is.file_type().is_char_device() && is.rdev() == 0))
        };
        if has(&dir.join("files")) || of_marks.iter().any(|mark| has(&mark.join("work"))) {
            return wrong(
                "the box has one of its own there from before, which may be a copy of yours: hide it from a new box".into(),
            );
        }
    }
    Ok(())
}

/// Says of these what whoever hides them may not think of: that one is not there, and that git keeps one.
pub(super) fn says_of_the_hidden(name: &str, folder: &Path, paths: &BTreeSet<PathBuf>) {
    for path in paths {
        let shown = crate::record::as_typed(&[path.display().to_string()]);
        if folder.join(path).symlink_metadata().is_err() {
            eprintln!("{name}: there is no {shown} in the folder now. Where its folder is there, it is hidden once it is");
            continue;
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
    let paths: BTreeSet<PathBuf> = hidden_from(dir, made)?.into_iter().chain(more.clone()).collect();
    let Some(folder) = folder(made)?.filter(|_| !paths.is_empty()) else { return Ok(None) };
    can_hide(&folder, &paths, Some((dir, made)), made.frozen.is_some())?;
    let list: Vec<String> = paths.iter().map(|path| path.display().to_string()).collect();
    changes::written_down(&dir.join(LIST), &list)?;
    let wrong = |at: &Path| {
        let at = at.display().to_string();
        move |e: std::io::Error| format!("{at}: {e}")
    };
    let mut folders = BTreeSet::from([PathBuf::new()]);
    fs::create_dir(&at).map_err(wrong(&at))?;
    let outermost = paths.iter().filter(|path| !path.ancestors().skip(1).any(|above| paths.contains(above)));
    for path in outermost {
        let above: Vec<&Path> = path.ancestors().skip(1).collect();
        if !above.iter().all(|above| folder.join(above).is_dir()) {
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
    let in_place = |change: &&crate::changed::Change| {
        !change.folder
            && change.after.is_some()
            && into.join(&change.path).is_dir()
            && hidden.iter().any(|path| path.starts_with(&change.path))
    };
    let change = work.iter().find(in_place)?;
    let one = hidden.iter().find(|path| path.starts_with(&change.path))?;
    let typed = |path: &Path| crate::record::as_typed(&[path.display().to_string()]);
    Some(format!(
        "nothing was written: the box has a file or a link in the place of your folder {}, in which {} lies, which was hidden from it. Put \
         a folder there in the box, or move that one away",
        typed(&change.path),
        typed(one)
    ))
}

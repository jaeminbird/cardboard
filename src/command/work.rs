//! What a box did to its work, and bringing it out: `cardboard status`, `diff` and `unpack`.

use super::*;
use cardboard::changed::{Change, How, OfGit};
use std::path::PathBuf;

/// The number of a mark, as a word of a command says it.
pub fn mark_number(word: &String, verb: &str) -> Result<u32, String> {
    word.parse().map_err(|_| format!("`{word}` is not the number of a mark: {}", how(verb)))
}

/// A box and the two marks between which something is asked of it: from its start and to what it holds now, unless the
/// words say otherwise.
fn between<'a>(words: &[&'a String], verb: &str) -> Result<(&'a str, u32, Option<u32>), String> {
    let (name, marks) = match words {
        [name, marks @ ..] if marks.len() <= 2 => (name, marks),
        _ => return Err(write_it_as(verb)),
    };
    let mark = |at: usize| marks.get(at).map(|word| mark_number(word, verb)).transpose();
    Ok((name, mark(0)?.unwrap_or(0), mark(1)?))
}

/// `cardboard status BOX`: the files that a box added, changed and deleted.
pub fn status(words: &[String]) -> Result<i32, String> {
    let (words, json) = for_a_program(words);
    let (name, from, to) = between(&words.iter().collect::<Vec<_>>(), "status")?;
    boxes::changes(name, from, to, None, |changes| {
        let line = |under: &Path, change: &Change| {
            let how = match change.how {
                How::Added => "added",
                How::Changed => "changed",
                How::Deleted => "deleted",
            };
            let stroke = if change.folder { "/" } else { "" };
            let path = format!("{}{stroke}", under.join(&change.path).display());
            say(&match json {
                true => told(serde_json::json!({"how": how, "path": path, "folder": change.folder.then_some(true)})),
                false => cardboard::record::safe(&format!("{how:<7}  {path}")),
            });
        };
        match json {
            true => changes.hidden.iter().for_each(|path| {
                let path = changes.work_at.join(path).display().to_string();
                say(&told(serde_json::json!({"how": "hidden", "path": path})));
            }),
            false => says_what_is_hidden(&changes.hidden),
        }
        if changes.system.is_empty() && changes.work.is_empty() && changes.hidden.is_empty() && !json {
            eprintln!("nothing was changed");
        }
        changes.system.iter().for_each(|change| line(Path::new("/"), change));
        changes.work.iter().for_each(|change| line(&changes.work_at, change));
        Ok(0)
    })
}

/// `cardboard diff BOX`: the same for the box's work, as a patch.
pub fn diff(words: &[String]) -> Result<i32, String> {
    let (words, _) = for_a_program(words);
    let (name, from, to) = between(&words.iter().collect::<Vec<_>>(), "diff")?;
    boxes::changes(name, from, to, Some("ask for its patch"), |changes| {
        let (mut out, mut of_git) = (vec![], 0);
        let plain = changes.of.as_deref().is_some_and(cardboard::changed::below_a_repository);
        let gone = |change: &&Change| change.how == How::Deleted;
        let (first, then) = (changes.work.iter().filter(gone), changes.work.iter().filter(|change| !gone(change)));
        for change in first.chain(then) {
            if change.path.iter().any(|part| part == ".git") {
                of_git += 1;
                continue;
            }
            cardboard::changed::patch(change, plain, &mut out, &mut |aside| {
                eprintln!("{}", cardboard::record::safe(&aside))
            })?;
        }
        let _ = cardboard::plainly::Plainly::of_files().write(&out, true);
        says_what_is_hidden(&changes.hidden);
        if changes.work.is_empty() {
            eprintln!("nothing was changed in the work");
        }
        if plain && !out.is_empty() {
            eprintln!("your folder is not the top of its repository: apply this in it with `git apply -p1`");
        }
        let others = cardboard::changed::run_by_others(&changes.work, changes.of.as_deref(), &Default::default());
        if !others.is_empty() {
            let named = named(&cardboard::changed::told_as(&others));
            eprintln!("look at this before you apply the patch, since it may be run by another program unasked: {named}");
        }
        if of_git > 0 {
            eprintln!(
                "{} of git's own changed too, in .git, which no patch carries: `cardboard unpack` brings what was \
                 committed in the box",
                cardboard::count::of(of_git, "file")
            );
        }
        if !changes.system.is_empty() {
            let files = cardboard::count::of(changes.system.len(), "file");
            eprintln!(
                "{files} of the box's system changed too, which a patch for your folder leaves out; `cardboard status {name}` names them"
            );
        }
        Ok(0)
    })
}

/// `cardboard unpack BOX`: the box's work, written into a folder.
pub fn unpack(words: &[String]) -> Result<i32, String> {
    let (mut plain, mut to, mut also) = (vec![], None, Also::default());
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--to" => to = Some(PathBuf::from(value(&mut words, w)?)),
            "--git-settings" => also.git = true,
            "--settings" => also.others = true,
            "--left-out" => also = Also { git: true, others: true, alone: true },
            _ if !w.starts_with('-') => plain.push(w),
            _ => return Err(does_not_know(w, "unpack")),
        }
    }
    let (name, from, till) = between(&plain, "unpack")?;
    let Unpacked { into, written, deleted, .. } = unpacked(name, from, till, to.as_deref(), also)?;
    let files = cardboard::count::of(written, "file");
    say(&format!("unpacked {name} into {}: {files} written, {deleted} deleted", into.display()));
    Ok(0)
}

/// Says what of a folder stays as it is, whatever a box has in its place.
fn says_what_is_hidden(hidden: &[PathBuf]) {
    if !hidden.is_empty() {
        eprintln!("not told and not written over, since it was hidden from the box: {}", named(hidden));
    }
}

/// What is written into a folder only where it was asked for.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Also {
    /// What git may run or be set by.
    pub git: bool,
    /// What other programs run by themselves.
    pub others: bool,
    /// That alone, and nothing else of the box's work.
    pub alone: bool,
}

/// What came of writing a box's work into a folder.
pub struct Unpacked {
    pub into: PathBuf,
    /// How many files were written and deleted.
    pub written: usize,
    pub deleted: usize,
    /// What was left out and named, by the option that brings it.
    pub left: Also,
}

/// Names a few files of a box as they are written in a shell, and how many more there are.
fn named(paths: &[PathBuf]) -> String {
    const SHOWN: usize = 12;
    let shown: Vec<String> =
        paths.iter().take(SHOWN).map(|path| cardboard::record::as_typed(&[path.display().to_string()])).collect();
    let more = paths.len().saturating_sub(SHOWN);
    format!("{}{}", shown.join(", "), if more > 0 { format!(" and {more} more") } else { String::new() })
}

/// Writes the work of a box into its folder, or into `to`.
pub fn unpacked(name: &str, from: u32, till: Option<u32>, to: Option<&Path>, also: Also) -> Result<Unpacked, String> {
    boxes::changes(name, from, till, Some("unpack its work"), |changes| {
        let into = to.map(Path::to_path_buf).or(changes.of.clone()).ok_or(format!(
            "{name} works on no folder of yours, so say where its work is to go: `cardboard unpack {name} --to DIR`"
        ))?;
        if !into.is_dir() {
            return Err(format!("{} is no folder; make it first, and the box's work is written into it", into.display()));
        }
        let of_marks = match (from, till) {
            (from, Some(till)) => format!(" {from} {till}"),
            (0, None) => String::new(),
            (from, None) => format!(" {from}"),
        };
        let elsewhere = to.map(|to| format!(" --to {}", cardboard::record::as_typed(&[to.display().to_string()])));
        let again = format!("cardboard unpack {name}{of_marks}{}", elsewhere.unwrap_or_default());
        let sorted = || -> Result<_, String> {
            let going = changes.as_they_go(&into)?;
            let (mut left, mut kept, mut work) = (vec![], vec![], vec![]);
            let all = going.as_ref().unwrap_or(&changes.work);
            let mut others = match also.others && !also.alone {
                true => Default::default(),
                false => cardboard::changed::run_by_others(all, Some(&into), &changes.left_before(&into)),
            };
            for (change, of) in cardboard::changed::of_git(all, &changes.goes(&into)) {
                let held = of == OfGit::Left || of == OfGit::Taken && others.contains_key(&change.path);
                let asked_for = !also.alone && if of == OfGit::Left { also.git } else { also.others };
                let yours_since = || !asked_for && changes.gave_this(&into, change);
                if held && (cardboard::changed::is_there_already(change, &into) || yours_since()) {
                    others.remove(&change.path);
                    continue;
                }
                match of {
                    _ if also.alone && held => work.push(change.clone()),
                    _ if also.alone => {}
                    OfGit::Torn(why) if !also.git => {
                        let path = cardboard::record::as_typed(&[change.path.display().to_string()]);
                        return Err(format!(
                            "nothing was written, since your repository would lose something or be left in pieces: {path} \
                             {why}. Finish or undo that in the box, or bring the work over without its commits: `cardboard \
                             diff {name}` writes it as a patch. `{again} --git-settings` unpacks all of it as \
                             it is, so look at it first"
                        ));
                    }
                    OfGit::Kept => kept.push(change.path.clone()),
                    OfGit::Left if !also.git => left.push(change.path.clone()),
                    OfGit::Taken if held => {}
                    _ => work.push(change.clone()),
                }
            }
            Ok((left, kept, work, if also.alone { Default::default() } else { others }))
        };
        let (left, kept, work, others) = sorted()?;
        let still = || {
            let (left_now, kept_now, work_now, others_now) = sorted()?;
            let paths = |work: &[Change]| -> Vec<_> { work.iter().map(|one| one.path.clone()).collect() };
            match left_now == left && kept_now == kept && others_now == others && paths(&work_now) == paths(&work) {
                true => Ok(()),
                false => Err("nothing was written, since the folder was changed meanwhile: unpack again".to_string()),
            }
        };
        if let Some(why) = changes.in_the_place_of_a_hidden_one(&work, &into) {
            return Err(why);
        }
        let (written, deleted) = cardboard::changed::unpack(&work, &into, &still)?;
        let told = left.iter().filter(|path| path.extension().is_none_or(|kind| kind != "sample"));
        let mut of_git = false;
        let told: std::collections::BTreeSet<_> = told.map(|path| cardboard::changed::left_as(path, &into)).collect();
        if !told.is_empty() {
            of_git = true;
            let told = named(&told.into_iter().collect::<Vec<_>>());
            eprintln!(
                "left out, since git may run it or be set by it: {told}. --git-settings unpacks it too, and --left-out what was left out and nothing else"
            );
        }
        if !others.is_empty() {
            eprintln!(
                "left out, since an editor, an agent or git may run it by itself once it lies there: {}. Look at it in the \
                 box: then `{again} --left-out` writes what was left out and nothing else. Where it was \
                 committed there, git shows it as changed here",
                named(&cardboard::changed::told_as(&others))
            );
        }
        says_what_is_hidden(&changes.hidden);
        for change in &work {
            let is = change.after.as_ref().and_then(|after| after.symlink_metadata().ok());
            if is.is_some_and(|is| !is.is_file() && !is.is_dir() && !is.file_type().is_symlink()) {
                let path = cardboard::record::safe(&change.path.display().to_string());
                eprintln!("{path} is neither a file nor a link, and was left in the box");
            }
        }
        let also_left = Also { git: of_git, others: !others.is_empty(), alone: false };
        let others_left = others.clone();
        let not_written = left.into_iter().chain(kept).chain(others.into_keys()).collect();
        changes.taken(&into, &work, &not_written, &others_left, !also.alone)?;
        Ok(Unpacked { into, written, deleted, left: also_left })
    })
}

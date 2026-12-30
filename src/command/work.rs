//! What a box did to its work, and bringing it out: `cardboard changed`, `diff` and `take`.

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

/// `cardboard changed NAME`: the files that a box added, changed and deleted.
pub fn changed(words: &[String]) -> Result<i32, String> {
    let (words, json) = for_a_program(words);
    let (name, from, to) = between(&words.iter().collect::<Vec<_>>(), "changed")?;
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
        if changes.system.is_empty() && changes.work.is_empty() && !json {
            eprintln!("nothing was changed");
        }
        changes.system.iter().for_each(|change| line(Path::new("/"), change));
        changes.work.iter().for_each(|change| line(&changes.work_at, change));
        Ok(0)
    })
}

/// `cardboard diff NAME`: the same for the box's work, as a patch.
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
        let _ = std::io::stdout().lock().write_all(&out);
        if changes.work.is_empty() {
            eprintln!("nothing was changed in the work");
        }
        if plain && !out.is_empty() {
            eprintln!("your folder is not the top of its repository: apply this in it with `git apply -p1`");
        }
        if of_git > 0 {
            eprintln!(
                "{} of git's own changed too, in .git, which no patch carries: `cardboard take` brings what was \
                 committed in the box",
                cardboard::count::of(of_git, "file")
            );
        }
        if !changes.system.is_empty() {
            let files = cardboard::count::of(changes.system.len(), "file");
            eprintln!(
                "{files} of the box's system changed too, which a patch for your folder leaves out; `cardboard changed {name}` names them"
            );
        }
        Ok(0)
    })
}

/// `cardboard take NAME`: the box's work, written into a folder.
pub fn take(words: &[String]) -> Result<i32, String> {
    let (mut plain, mut to, mut git_settings) = (vec![], None, false);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--to" => to = Some(PathBuf::from(value(&mut words, w)?)),
            "--git-settings" => git_settings = true,
            _ if !w.starts_with('-') => plain.push(w),
            _ => return Err(does_not_know(w, "take")),
        }
    }
    let (name, from, till) = between(&plain, "take")?;
    let (into, written, deleted) = taken_out(name, from, till, to.as_deref(), git_settings)?;
    let files = cardboard::count::of(written, "file");
    say(&format!("taken out of {name} into {}: {files} written, {deleted} deleted", into.display()));
    Ok(0)
}

/// Writes the work of a box into its folder, or into `to`: which that was, and how many files were written and deleted.
pub fn taken_out(
    name: &str,
    from: u32,
    till: Option<u32>,
    to: Option<&Path>,
    git_settings: bool,
) -> Result<(PathBuf, usize, usize), String> {
    boxes::changes(name, from, till, Some("take its work out"), |changes| {
        let into = to.map(Path::to_path_buf).or(changes.of.clone()).ok_or(format!(
            "{name} works on no folder of yours, so say where its work is to go: cardboard take NAME [FROM [TO]] [--to DIR]"
        ))?;
        if !into.is_dir() {
            return Err(format!("{} is no folder; make it first, and the box's work is written into it", into.display()));
        }
        let sorted = || -> Result<_, String> {
            let going = changes.as_they_go(&into)?;
            let (mut left, mut kept, mut work) = (vec![], vec![], vec![]);
            for (change, of) in cardboard::changed::of_git(going.as_ref().unwrap_or(&changes.work), &changes.goes(&into)) {
                match of {
                    OfGit::Torn(why) if !git_settings => {
                        let path = cardboard::record::as_typed(&[change.path.display().to_string()]);
                        return Err(format!(
                            "nothing was written, since your repository would lose something or be left in pieces: {path} \
                             {why}. Finish or undo that in the box, or bring the work over without its commits: `cardboard \
                             diff {name}` writes it as a patch. `cardboard take {name} --git-settings` takes all of it as \
                             it is, so look at it first"
                        ));
                    }
                    OfGit::Kept => kept.push(change.path.clone()),
                    OfGit::Left if !git_settings => left.push(change.path.clone()),
                    _ => work.push(change.clone()),
                }
            }
            Ok((left, kept, work))
        };
        let (left, kept, work) = sorted()?;
        let still = || {
            let (left_now, kept_now, work_now) = sorted()?;
            let paths = |work: &[Change]| -> Vec<_> { work.iter().map(|one| one.path.clone()).collect() };
            match left_now == left && kept_now == kept && paths(&work_now) == paths(&work) {
                true => Ok(()),
                false => Err("nothing was written, since the folder was changed meanwhile: take again".to_string()),
            }
        };
        let (written, deleted) = cardboard::changed::take(&work, &into, &still)?;
        let told = left.iter().filter(|path| path.extension().is_none_or(|kind| kind != "sample"));
        let told: std::collections::BTreeSet<_> = told.map(|path| cardboard::changed::left_as(path, &into)).collect();
        if !told.is_empty() {
            let shown: Vec<String> =
                told.iter().take(5).map(|path| cardboard::record::as_typed(&[path.display().to_string()])).collect();
            let more = if told.len() > 5 { format!(" and {} more", told.len() - 5) } else { String::new() };
            eprintln!(
                "left out, since git may run it or be set by it: {}{more}. With --git-settings it would be taken too",
                shown.join(", ")
            );
        }
        for change in &work {
            let is = change.after.as_ref().and_then(|after| after.symlink_metadata().ok());
            if is.is_some_and(|is| !is.is_file() && !is.is_dir() && !is.file_type().is_symlink()) {
                let path = cardboard::record::safe(&change.path.display().to_string());
                eprintln!("{path} is neither a file nor a link, and was not taken");
            }
        }
        changes.taken(&into, &work, &left.into_iter().chain(kept).collect())?;
        Ok((into, written, deleted))
    })
}

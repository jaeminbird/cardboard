//! `cardboard race`: one command tried several ways at once.

use super::*;

/// `cardboard race BOX`: one command tried several ways at once, each in a fork of the box.
pub fn race(words: &[String]) -> Result<i32, String> {
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    let (name, before) = before
        .split_first()
        .filter(|(name, _)| !name.starts_with('-'))
        .ok_or_else(|| format!("name the box: {}", how("race")))?;
    if command.is_empty() {
        return Err(format!("write what each way runs after `--`: {}", how("race")));
    }
    let (mut ways, mut check, mut all, mut options) = (None, None, false, vec![]);
    let mut before = before.iter();
    while let Some(w) = before.next() {
        match w.as_str() {
            "--ways" => {
                let n = value(&mut before, w)?;
                let given = n.parse::<usize>().ok().filter(|n| (1..=boxes::MOST_WAYS).contains(n));
                ways = Some(given.ok_or(format!("--ways {n}: give a number from 1 to {}", boxes::MOST_WAYS))?);
            }
            "--check" => check = Some(value(&mut before, w)?.as_str()),
            "--all" => all = true,
            _ => {
                options.push(w.clone());
                if WITH_A_VALUE.contains(&w.as_str()) {
                    options.push(value(&mut before, w)?.clone());
                }
            }
        }
    }
    let ways = ways.ok_or_else(|| format!("say how many ways with --ways: {}", how("race")))?;
    let options = &understood(&options, "race")?.0[..];
    boxes::takes_it(name, &with_its_own(name, options)?)?;
    let raced = boxes::race(name, &boxes::Race { ways, check, all, options, command }, &|way| {
        let took = format!("after {:.1} s", way.took.as_secs_f64());
        say(&match way.came {
            boxes::Came::Passed => format!("{}: passed {took}", way.name),
            boxes::Came::Ended(code) => format!("{}: ended with {code} {took}{}", way.name, last_words(&way.name)),
            boxes::Came::Unchecked(code) => {
                format!("{}: the check ended with {code} {took}{}", way.name, last_words(&way.name))
            }
            boxes::Came::Later => format!("{}: passed too {took}, and is not kept", way.name),
            boxes::Came::Stopped => format!("{}: stopped {took}", way.name),
        });
    })?;
    match raced.passed.first() {
        Some(first) => {
            say(&format!("first: {first}"));
            eprintln!(
                "`cardboard status {first}` shows what it changed, and `cardboard unpack {first}` writes it into your folder"
            );
        }
        None => {
            let why = if raced.stopped { "the race was stopped before one passed" } else { "none passed" };
            let look =
                raced.kept.first().map_or(String::new(), |way| format!(". `cardboard logs {way}` shows what one printed"));
            eprintln!("{why}{look}");
        }
    }
    if raced.stopped && !raced.passed.is_empty() {
        eprintln!("the race was stopped before every way was over");
    }
    let did_not: Vec<&str> = raced.kept.iter().filter(|way| !raced.passed.contains(way)).map(String::as_str).collect();
    if !did_not.is_empty() {
        eprintln!("still there, and did not pass: `cardboard rm {}` removes them", did_not.join(" "));
    }
    Ok(i32::from(raced.stopped || raced.passed.is_empty()))
}

/// The last line that a way has said, for whoever reads that it did not pass.
fn last_words(way: &str) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let end = |file: &Path| -> std::io::Result<Vec<u8>> {
        let (mut file, mut end) = (std::fs::File::open(file)?, vec![]);
        let from = file.metadata()?.len().saturating_sub(4096);
        file.seek(SeekFrom::Start(from))?;
        file.take(4096).read_to_end(&mut end).map(|_| end)
    };
    let said = boxes::logs(way, None).ok().and_then(|said| end(&said).ok()).unwrap_or_default();
    let said = String::from_utf8_lossy(&said).into_owned();
    let last = said.lines().rev().map(str::trim).find(|line| !line.is_empty());
    last.map_or(String::new(), |last| format!(": {}", cardboard::record::safe(&last.chars().take(200).collect::<String>())))
}

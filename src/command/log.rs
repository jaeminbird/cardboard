//! `cardboard log`: the record of what a box did, read, followed or held against its checksums.

use super::*;

/// `cardboard log NAME`: what the box did, the oldest first.
pub fn log(words: &[String]) -> Result<i32, String> {
    let (mut name, mut json, mut file, mut check, mut follow) = (None, false, None, None, false);
    let is_sum = |w: &&String| w.len() == 64 && w.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
    let mut words = words.iter().peekable();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--json" => json = true,
            "--follow" => follow = true,
            "--check" => {
                check = Some(words.next_if(is_sum));
                let other = words.peek().filter(|w| (name.is_some() || file.is_some()) && !w.starts_with('-'));
                if let (Some(None), Some(other)) = (check, other) {
                    return Err(format!("`{other}` is not a checksum that --check printed: 64 of 0-9 and a-f"));
                }
            }
            "--file" => file = Some(words.next().ok_or(format!("--file needs a file: {}", how("log")))?),
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(format!("don't know `{w}`: {}", how("log"))),
        }
    }
    let (name, record) = match (name, file) {
        (Some(name), None) => (name, boxes::record(name)?),
        (None, Some(file)) if Path::new(file).is_file() => (file, Path::new(file).to_path_buf()),
        (None, Some(file)) => return Err(format!("{file} is not a file")),
        (Some(_), Some(_)) => return Err(format!("name a box or a file, not both: {}", how("log"))),
        (None, None) => return Err(format!("name the box: {}", how("log"))),
    };
    let shown = |line: &str| if json { line.to_string() } else { cardboard::record::told(line) };
    if follow && check.is_none() {
        return cardboard::record::follow(&record, &mut |line| says(&shown(line)), &heard).map(|()| 0);
    }
    if let Some(wanted) = check {
        if follow {
            return Err(format!("--check looks at the record as it is, so it goes without --follow: {}", how("log")));
        }
        if json {
            return Err(format!("--check prints no lines, so it goes without --json: {}", how("log")));
        }
        let is = cardboard::record::whole(&record, wanted.map(String::as_str))
            .map_err(|why| format!("the record of {name} is not whole: {why}"))?;
        if is.loose > 0 {
            let lines = cardboard::count::of(is.loose, "line");
            eprintln!("{lines} without a checksum of what came before, from an earlier build or cut off");
        }
        if let Some(wrong) = &is.wrong {
            eprintln!("what came after is not whole: {wrong}");
        }
        match is.at {
            Some(at) => say(&format!("{name}: as it was up to line {at}")),
            None => say(&is.last),
        }
        return Ok(0);
    }
    let lines = cardboard::record::kept(&record)?;
    if lines.is_empty() {
        eprintln!("{name} has no record: it was put up by a cardboard that kept none");
    }
    for line in lines {
        say(&shown(&line));
    }
    Ok(0)
}

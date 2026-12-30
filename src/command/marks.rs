//! The moments of a box: `cardboard mark`, `fork`, `back`, `forget` and `history`.

use super::*;

/// `cardboard mark NAME`: what the box wrote since its last mark, sealed.
pub fn mark(words: &[String]) -> Result<i32, String> {
    let (name, label) = words.split_first().ok_or_else(|| write_it_as("mark"))?;
    let label = (!label.is_empty()).then(|| label.join(" "));
    say(&boxes::mark(name, label.as_deref())?);
    Ok(0)
}

/// `cardboard fork NAME NEW`: a second box over the same layers.
pub fn fork(words: &[String]) -> Result<i32, String> {
    let [name, new] = words else { return Err(write_it_as("fork")) };
    boxes::stays(new)?;
    boxes::fork(name, new)?;
    say(&format!("made: {new}, on what {name} holds"));
    Ok(0)
}

/// `cardboard back NAME N`: the box as it was at a mark.
pub fn back(words: &[String]) -> Result<i32, String> {
    let [name, n] = words else { return Err(write_it_as("back")) };
    say(&boxes::back(name, mark_number(n, "back")?)?);
    Ok(0)
}

/// `cardboard forget NAME N`: every mark given up but one and what came from it.
pub fn forget(words: &[String]) -> Result<i32, String> {
    let [name, n] = words else { return Err(write_it_as("forget")) };
    say(&boxes::forget(name, mark_number(n, "forget")?)?);
    Ok(0)
}

/// `cardboard history NAME`: the marks of a box.
pub fn history(words: &[String]) -> Result<i32, String> {
    let (words, json) = for_a_program(words);
    let [name] = &words[..] else { return Err(write_it_as("history")) };
    if json {
        for mark in boxes::marks(name)? {
            say(&told(mark));
        }
        return Ok(0);
    }
    let lines = boxes::history(name)?;
    if lines.is_empty() {
        eprintln!("{name} has no marks yet: `cardboard mark {name}` makes one");
    }
    for line in lines {
        say(&line);
    }
    Ok(0)
}

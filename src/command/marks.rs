//! The moments of a box: `cardboard tape`, `fork`, `restore`, `prune` and `history`.

use super::*;

/// `cardboard tape BOX`: what the box wrote since its last mark, sealed.
pub fn tape(words: &[String]) -> Result<i32, String> {
    let (name, label) = words.split_first().ok_or_else(|| write_it_as("tape"))?;
    let label = (!label.is_empty()).then(|| label.join(" "));
    say(&boxes::tape(name, label.as_deref())?);
    Ok(0)
}

/// `cardboard fork BOX NEW`: a second box over the same layers.
pub fn fork(words: &[String]) -> Result<i32, String> {
    let [name, new] = words else { return Err(write_it_as("fork")) };
    boxes::stays(new)?;
    boxes::fork(name, new)?;
    say(&format!("created: {new}, from what {name} holds"));
    Ok(0)
}

/// `cardboard restore BOX N`: the box as it was at a mark.
pub fn restore(words: &[String]) -> Result<i32, String> {
    let [name, n] = words else { return Err(write_it_as("restore")) };
    say(&boxes::restore(name, mark_number(n, "restore")?)?);
    Ok(0)
}

/// `cardboard prune BOX N`: every mark given up but one and what came from it.
pub fn prune(words: &[String]) -> Result<i32, String> {
    let [name, n] = words else { return Err(write_it_as("prune")) };
    say(&boxes::prune(name, mark_number(n, "prune")?)?);
    Ok(0)
}

/// `cardboard history BOX`: the marks of a box.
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
        eprintln!("{name} has no marks yet: `cardboard tape {name}` makes one");
    }
    for line in lines {
        say(&line);
    }
    Ok(0)
}

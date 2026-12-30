//! What a box asks for and what is answered: `cardboard requests`, `approve` and `deny`.

use super::*;

/// `cardboard requests BOX`: what the command in the box asks for and waits to be answered.
pub fn requests(words: &[String]) -> Result<i32, String> {
    let (mut name, mut json, mut wait, mut follow) = (None, false, None, false);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--json" => json = true,
            "--follow" => follow = true,
            "--wait" => {
                let seconds = value(&mut words, w)?;
                let most = seconds.parse::<u64>().ok().filter(|seconds| (1..=3600).contains(seconds));
                wait = Some(
                    most.ok_or(format!("--wait {seconds}: give the seconds to wait, 3600 at most: {}", how("requests")))?,
                );
            }
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(does_not_know(w, "requests")),
        }
    }
    let name = name.ok_or_else(|| write_it_as("requests"))?;
    let shown = |asking: &serde_json::Value| match json {
        true => asking.to_string(),
        false => cardboard::asking::told(asking),
    };
    if follow {
        if wait.is_some() {
            return Err(format!(
                "--follow waits for as long as the box's command runs, so it goes without --wait: {}",
                how("requests")
            ));
        }
        return boxes::requests_on(name, &mut |asking| says(&shown(asking)), &heard).map(|()| 0);
    }
    let waiting = match wait {
        None => {
            let waiting = boxes::requests(name)?;
            if waiting.is_empty() {
                eprintln!("{name} asks for nothing now");
            }
            waiting
        }
        Some(seconds) => {
            let (waiting, running) = boxes::requests_within(name, seconds)?;
            match (waiting.is_empty(), running) {
                (false, _) => {}
                (true, true) => {
                    eprintln!("{name} asked for nothing in {}", cardboard::count::of(seconds as usize, "second"))
                }
                (true, false) => eprintln!("{name} runs no command that could ask"),
            }
            waiting
        }
    };
    for asking in waiting {
        say(&shown(&asking));
    }
    Ok(0)
}

/// `cardboard approve BOX N`: the box is given what it asked for, for as long as its command runs or from now on.
pub fn approve(words: &[String]) -> Result<i32, String> {
    let always = words.iter().any(|word| word == "--always");
    let words: Vec<String> = words.iter().filter(|word| *word != "--always").cloned().collect();
    let (name, n) = one_of(&words, "approve")?;
    let (asked, kept) = boxes::answer(name, n, true, always)?;
    let asked = cardboard::record::safe(&asked);
    match kept {
        Some(Ok(())) => say(&format!("{name} has {asked}, now and for every command from now on")),
        Some(Err(why)) => {
            return Err(cardboard::record::safe(&format!(
                "{name} has {asked} for as long as its command runs, and later commands will not have it: {why}. `cardboard \
                 config {name}` shows what they run with"
            )));
        }
        None => say(&format!("{name} has {asked} for as long as its command runs")),
    }
    Ok(0)
}

/// `cardboard deny BOX N`: the box is refused what it asked for.
pub fn deny(words: &[String]) -> Result<i32, String> {
    let (name, n) = one_of(words, "deny")?;
    let (asked, _) = boxes::answer(name, n, false, false)?;
    say(&format!("{name} was refused {}", cardboard::record::safe(&asked)));
    Ok(0)
}

/// The box, and the number of what it asks for.
fn one_of<'a>(words: &'a [String], verb: &str) -> Result<(&'a String, u32), String> {
    let [name, n] = words else { return Err(write_it_as(verb)) };
    let n = n.parse().map_err(|_| format!("`{n}` is not a number that `cardboard requests {name}` shows: {}", how(verb)))?;
    Ok((name, n))
}

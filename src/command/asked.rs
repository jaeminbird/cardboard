//! What a box asks for and what is answered: `cardboard asked` and `cardboard answer`.

use super::*;

/// `cardboard asked NAME`: what the command in the box asks for and waits to be answered.
pub fn asked(words: &[String]) -> Result<i32, String> {
    let (mut name, mut json, mut wait, mut follow) = (None, false, None, false);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--json" => json = true,
            "--follow" => follow = true,
            "--wait" => {
                let seconds = value(&mut words, w)?;
                let most = seconds.parse::<u64>().ok().filter(|seconds| (1..=3600).contains(seconds));
                wait =
                    Some(most.ok_or(format!("--wait {seconds}: give the seconds to wait, 3600 at most: {}", how("asked")))?);
            }
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(format!("don't know `{w}`: {}", how("asked"))),
        }
    }
    let name = name.ok_or_else(|| write_it_as("asked"))?;
    let shown = |asking: &serde_json::Value| match json {
        true => asking.to_string(),
        false => cardboard::asking::told(asking),
    };
    if follow {
        if wait.is_some() {
            return Err(format!(
                "--follow waits for as long as the box's command runs, so it goes without --wait: {}",
                how("asked")
            ));
        }
        return boxes::asked_on(name, &mut |asking| says(&shown(asking)), &heard).map(|()| 0);
    }
    let waiting = match wait {
        None => {
            let waiting = boxes::asked(name)?;
            if waiting.is_empty() {
                eprintln!("{name} asks for nothing now");
            }
            waiting
        }
        Some(seconds) => {
            let (waiting, running) = boxes::asked_within(name, seconds)?;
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

/// `cardboard answer NAME N`: the answer to one asking.
pub fn answer(words: &[String]) -> Result<i32, String> {
    let [name, n, answer] = words else { return Err(write_it_as("answer")) };
    let n = n.parse().map_err(|_| format!("`{n}` is not the number of an asking: {}", how("answer")))?;
    let (yes, always) = match answer.as_str() {
        "yes" => (true, false),
        "always" => (true, true),
        "no" => (false, false),
        _ => return Err(format!("`{answer}` is no answer; yes, always or no is: {}", how("answer"))),
    };
    let (asked, kept) = boxes::answer(name, n, yes, always)?;
    let asked = cardboard::record::safe(&asked);
    match (yes, kept) {
        (true, Some(Ok(()))) => {
            say(&format!("{name} has {asked} for as long as its command runs, and is entered with it from now on"))
        }
        (true, Some(Err(why))) => {
            return Err(cardboard::record::safe(&format!(
                "{name} was answered yes, and is not entered with {asked} from now on: {why}. `cardboard with \
                 {name}` says what it is entered with"
            )));
        }
        (true, None) => say(&format!("{name} has {asked} for as long as its command runs")),
        (false, _) => say(&format!("{name} was refused {asked}")),
    }
    Ok(0)
}

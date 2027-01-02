//! What a box asks for and how it is answered, from this side of the desk.

use super::*;

/// What the command in a box asks for now and waits to be answered, the oldest first.
pub fn requests(name: &str) -> Result<Vec<serde_json::Value>, String> {
    Ok(asking::waiting(&found(name)?.dir))
}

/// The same, waited for: comes back as soon as something is asked, and with nothing when so many seconds have gone
/// by or the box runs no command that could ask.
pub fn requests_within(name: &str, seconds: u64) -> Result<(Vec<serde_json::Value>, bool), String> {
    let found = found(name)?;
    let began = std::time::Instant::now();
    loop {
        let (waiting, running) = (asking::waiting(&found.dir), runs(&found.dir).is_some());
        if !waiting.is_empty() || !running || began.elapsed() >= std::time::Duration::from_secs(seconds) {
            return Ok((waiting, running));
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Hands on each asking of a box once, as soon as it waits, until the box runs no command or `each` or `still` says no.
pub fn requests_on(
    name: &str,
    each: &mut dyn FnMut(&serde_json::Value) -> bool,
    still: &dyn Fn() -> bool,
) -> Result<(), String> {
    let found = found(name)?;
    let mut before: Vec<serde_json::Value> = vec![];
    loop {
        let running = runs(&found.dir).is_some();
        let now = asking::waiting(&found.dir);
        if !now.iter().filter(|asking| !before.contains(asking)).all(&mut *each) || !running || !still() {
            return Ok(());
        }
        before = now;
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Answers the asking of a box that has this number.
pub fn answer(name: &str, n: u32, yes: bool, always: bool) -> Result<(String, Option<Result<(), String>>), String> {
    let dir = found(name)?.dir;
    if fs::File::open(dir.join("lock")).is_ok_and(|lock| nobody_holds(&lock)) {
        return Err(format!(
            "{name} runs no command now, so nobody waits for number {n} any more; `cardboard requests {name}` lists \
             what it asks for while a command runs"
        ));
    }
    let asked = asking::answer(&dir, name, n, yes, always)?;
    let kept = (yes && always).then(|| asking::kept(&dir, n, std::time::Duration::from_secs(5)));
    Ok((asked, kept))
}

/// Whether the first of two limits is the higher one.
fn more(one: &str, other: &str) -> bool {
    let number = |text: &str| text.parse::<f64>().unwrap_or(0.0);
    number(one) > number(other)
}

/// Adds an option and its value to what a box is entered with, by whoever runs the box's command and so holds the
/// box: nobody else writes it down meanwhile.
pub(super) fn entered_with_more(dir: &Path, name: &str, words: &[String], fits: Option<Fits>) -> Result<(), String> {
    let [option, value] = words else { return Err("it is no option of a box".into()) };
    let mut made = found(name)?.made;
    if made.enters.windows(2).any(|pair| &pair[0] == option && &pair[1] == value) {
        return Ok(());
    }
    let limit = matches!(option.as_str(), "--memory" | "--processes" | "--disk" | "--cpus");
    let stands = made.enters.windows(2).rposition(|pair| limit && &pair[0] == option);
    match stands {
        Some(at) if more(&made.enters[at + 1], value) => return Ok(()),
        Some(at) => made.enters[at + 1] = value.clone(),
        None => made.enters.extend(words.iter().cloned()),
    }
    if let Some(fits) = fits {
        fits(&made.enters).map_err(|why| format!("no command could run with it then: {why}"))?;
    }
    save(dir, &made)?;
    keep(dir, name, "with", json!({"enters": made.enters}));
    Ok(())
}

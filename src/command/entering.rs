//! What a command in a box is given: `cardboard in`, `cardboard with`, and the options that both read.

use super::*;

/// The options of `cardboard in` that take a value, and those that take none.
pub const WITH_A_VALUE: [&str; 12] = [
    "--seconds",
    "--secret",
    "--offer",
    "--request",
    "--disk",
    "--cpus",
    "--tool",
    "--allow",
    "--memory",
    "--processes",
    "--env",
    "--answer",
];
pub const WITHOUT: [&str; 3] = ["--as-root", "--ask", "--network"];

/// The least share of a processor and the most processes that the kernel takes for a limit.
const LEAST_CPUS: f64 = 0.01;
const MOST_PROCESSES: u64 = 4_194_304;

/// What the words before a command say of how a box is entered, as far as they were read.
#[derive(Default)]
pub struct Entered {
    pub name: Option<String>,
    pub room: boxes::Room,
    allow: Vec<String>,
    secrets: Vec<String>,
    requests: Vec<String>,
    offers: Vec<String>,
    pub answers: Vec<String>,
}

/// Reads the words of a command into what was read so far: a list grows, and of a limit that is given twice the later
/// one holds.
pub fn entered(read: &mut Entered, words: &[String], verb: &str) -> Result<(), String> {
    let room = &mut read.room;
    let mut before = words.iter();
    while let Some(w) = before.next() {
        let whole =
            |v: &String| v.parse::<u64>().ok().filter(|n| *n > 0).ok_or(format!("{w} {v}: give a whole number above 0"));
        if w.starts_with("--") && w != "--env" && w != "--seconds" {
            let its = WITH_A_VALUE.contains(&w.as_str()).then(|| words.get(words.len() - before.len())).flatten();
            room.asks.push(its.map_or(w.clone(), |its| format!("{w} {its}")));
        }
        match w.as_str() {
            "--secret" => read.secrets.push(value(&mut before, w)?.clone()),
            "--offer" => read.offers.push(value(&mut before, w)?.clone()),
            "--answer" => read.answers.push(value(&mut before, w)?.clone()),
            "--request" => read.requests.push(value(&mut before, w)?.clone()),
            "--seconds" => room.seconds = Some(whole(value(&mut before, w)?)?),
            "--disk" => room.disk_mb = Some(whole(value(&mut before, w)?)?),
            "--cpus" => {
                let v = value(&mut before, w)?;
                let given = v.parse::<f64>().ok().filter(|n| (LEAST_CPUS..1e6).contains(n));
                room.cpus =
                    Some(given.ok_or(format!("--cpus {v}: give how many, such as 2 or 0.5, and {LEAST_CPUS} at least"))?);
            }
            "--tool" => {
                let v = value(&mut before, w)?;
                let folder = std::fs::canonicalize(v).map_err(|e| format!("--tool {v}: {e}"))?;
                room.asks.pop();
                room.asks.push(format!("{w} {}", folder.display()));
                room.tools.push(folder);
            }
            "--as-root" => room.as_root = true,
            "--ask" => room.ask = true,
            "--network" => room.network = true,
            "--allow" => read.allow.push(value(&mut before, w)?.clone()),
            "--memory" => room.limits = Limits { memory_mb: whole(value(&mut before, w)?)?, ..room.limits },
            "--processes" => {
                let v = value(&mut before, w)?;
                let processes = whole(v)?;
                if processes > MOST_PROCESSES {
                    return Err(format!("--processes {v}: {MOST_PROCESSES} is as many as the kernel has at all"));
                }
                room.limits = Limits { processes, ..room.limits };
            }
            "--env" => {
                let v = value(&mut before, w)?;
                let (key, value) =
                    v.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or(format!("--env {v}: write it as KEY=VALUE"))?;
                room.env.push((key.to_string(), value.to_string()));
            }
            _ if verb != "in" => return Err(does_not_know(w, verb)),
            _ if !w.starts_with('-') && read.name.is_none() => read.name = Some(w.clone()),
            _ if !w.starts_with('-') => return Err(put_dashes(verb, words, words.len() - before.len() - 1)),
            _ => return Err(does_not_know(w, verb)),
        }
    }
    Ok(())
}

/// What all that was read comes to: the hosts as a list, and the values and the rules read from where they are.
pub fn room(read: Entered) -> Result<boxes::Room, String> {
    let Entered { mut room, allow, secrets, requests, offers, answers, .. } = read;
    if room.network && !allow.is_empty() {
        return Err("the network is open to every host, or to the hosts that are named: give one of the two".into());
    }
    if !allow.is_empty() {
        room.allow = Some(Allow::read_or_every(&allow)?);
    }
    if !offers.is_empty() && !room.ask {
        return Err(
            "a value that is offered is given when a command in the box asks for it: enter the box with --ask as well"
                .into(),
        );
    }
    room.answers = cardboard::asking::Answers::read(&answers)?;
    if !room.answers.is_empty() && !room.ask {
        return Err("an answer is given to a command that asks, or tries a host: enter the box with --ask as well".into());
    }
    let here = |variable: &str| std::env::var(variable).ok();
    room.secrets = Secrets::read(&secrets, here)?.and(Secrets::offered(&offers, here)?)?;
    room.requests = Rules::read(&requests)?;
    Ok(room)
}

/// `cardboard in NAME`: one command in a box, waited for.
pub fn inside(words: &[String]) -> Result<i32, String> {
    let ended = enter(words, false, true)?;
    let raced = std::env::var_os(boxes::RACED).is_some() && ended.code == 0;
    if raced && sandbox::stopped() {
        eprintln!("the command was stopped");
        return Ok(NOT_TAKEN);
    }
    Ok(if raced && ended.over { NOT_TAKEN } else { ended.code })
}

/// Runs what the words name in the box they name, which is taken apart after it where it is `passing`.
pub fn enter(words: &[String], passing: bool, lets_go: bool) -> Result<boxes::Ended, String> {
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    if dashes < words.len() && command.is_empty() {
        return Err(format!("no command after `--`: {}", how("in")));
    }
    let mut given = Entered::default();
    entered(&mut given, before, "in")?;
    let name = given.name.ok_or_else(|| format!("name the box: {}", how("in")))?;
    let room = boxes::Room { fits: Some(fits), passing, lets_go, ..with_its_own(&name, before)? };
    boxes::run(&name, &room, command)
}

/// Of options with their values, those that hold: of a limit that is given twice the later one, and of everything else each.
fn that_hold(given: Vec<String>) -> Vec<String> {
    let limits = ["--memory ", "--processes ", "--disk ", "--cpus "];
    let later = |at: usize, limit: &str| given[at + 1..].iter().any(|other| other.starts_with(limit));
    let holds = |at: usize| limits.iter().all(|limit| !given[at].starts_with(limit) || !later(at, limit));
    (0..given.len()).filter(|at| holds(*at)).map(|at| given[at].clone()).collect()
}

/// What a command in a box is given: what the box is entered with, and these words on top of it.
pub fn with_its_own(name: &str, words: &[String]) -> Result<boxes::Room, String> {
    let mut all = Entered::default();
    entered(&mut all, &boxes::enters(name)?, "in")?;
    let of_itself = std::mem::take(&mut all.room.asks);
    let of_the_box = all.answers.len();
    entered(&mut all, words, "in")?;
    all.answers.rotate_left(of_the_box);
    all.room.has = that_hold([&of_itself[..], &all.room.asks].concat());
    all.room.asks = that_hold(std::mem::take(&mut all.room.asks));
    room(all)
}

/// Whether a box can be entered with these options and nothing besides: what an answer gives a box for good is held
/// against this before it is kept.
fn fits(enters: &[String]) -> Result<(), String> {
    let mut read = Entered::default();
    entered(&mut read, enters, "in")?;
    boxes::way_out(&room(read)?).map(|_| ())
}

/// `cardboard with NAME [OPTIONS]`: says what a box is entered with, or sets it.
pub fn with(words: &[String]) -> Result<i32, String> {
    let (name, options) = words
        .split_first()
        .filter(|(name, _)| !name.starts_with('-'))
        .ok_or_else(|| format!("name the box: {}", how("with")))?;
    if options.is_empty() {
        match boxes::enters(name)?.as_slice() {
            [] => say(&format!("{name} is entered with nothing but what each command is given")),
            kept => say(&format!("{name} is entered with: {}", cardboard::record::as_typed(kept))),
        }
        return Ok(0);
    }
    boxes::enter_with(name, &kept(options, "with")?)?;
    say(&format!("{name} is entered with: {}", cardboard::record::as_typed(&boxes::enters(name)?)));
    Ok(0)
}

/// The options a box is to be entered with, held against what `cardboard in` takes before they are kept.
pub fn kept(options: &[String], verb: &str) -> Result<Vec<String>, String> {
    let (kept, read) = understood(options, verb)?;
    if !cardboard::asking::Answers::read(&read.answers)?.is_empty() && !read.room.ask {
        return Err("an answer is given to a command that asks, or tries a host: give --ask as well".into());
    }
    Ok(kept)
}

/// Options as `cardboard in` takes them, with each folder by its whole path, and what they were read as.
pub fn understood(options: &[String], verb: &str) -> Result<(Vec<String>, Entered), String> {
    let mut read = Entered::default();
    entered(&mut read, options, verb)?;
    let mut kept = options.to_vec();
    for at in (1..kept.len()).filter(|at| options[at - 1] == "--tool") {
        kept[at] =
            std::fs::canonicalize(&options[at]).map_err(|e| format!("--tool {}: {e}", options[at]))?.display().to_string();
    }
    Ok((kept, read))
}

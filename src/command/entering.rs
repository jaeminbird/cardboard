//! What a command in a box is given: `cardboard exec`, `cardboard config`, and the options that both read.

use super::*;

/// The options of `cardboard exec` that take a value, and those that take none.
pub const WITH_A_VALUE: [&str; 14] = [
    "--timeout",
    "--secret",
    "--secret-only",
    "--offer",
    "--request",
    "--disk",
    "--cpus",
    "--tool",
    "--hide",
    "--allow",
    "--memory",
    "--processes",
    "--env",
    "--policy",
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
    alone: Vec<String>,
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
        if w.starts_with("--") && w != "--env" && w != "--timeout" {
            let its = WITH_A_VALUE.contains(&w.as_str()).then(|| words.get(words.len() - before.len())).flatten();
            room.asks.push(its.map_or(w.clone(), |its| format!("{w} {its}")));
        }
        match w.as_str() {
            "--secret" => read.secrets.push(value(&mut before, w)?.clone()),
            "--secret-only" => read.alone.push(value(&mut before, w)?.clone()),
            "--offer" => read.offers.push(value(&mut before, w)?.clone()),
            "--policy" => read.answers.push(value(&mut before, w)?.clone()),
            "--request" => read.requests.push(value(&mut before, w)?.clone()),
            "--timeout" => room.seconds = Some(whole(value(&mut before, w)?)?),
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
            "--hide" => {
                let v = value(&mut before, w)?;
                let path = boxes::hidden(v)?;
                room.asks.pop();
                room.asks.push(format!("{w} {}", path.display()));
                room.hides.push(path);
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
            _ if !["exec", "open"].contains(&verb) => return Err(does_not_know(w, verb)),
            _ if !w.starts_with('-') && read.name.is_none() => read.name = Some(w.clone()),
            _ if !w.starts_with('-') => return Err(put_dashes("exec", words, words.len() - before.len() - 1)),
            _ => return Err(does_not_know(w, verb)),
        }
    }
    Ok(())
}

/// What all that was read comes to: the hosts as a list, and the values and the rules read from where they are.
pub fn room(read: Entered) -> Result<boxes::Room, String> {
    let Entered { mut room, allow, secrets, alone, requests, offers, answers, .. } = read;
    if room.network && !allow.is_empty() {
        return Err("the network is open to every host, or to the hosts that are named: give one of the two".into());
    }
    if !allow.is_empty() {
        room.allow = Some(Allow::read_or_every(&allow)?);
    }
    if !offers.is_empty() && !room.ask {
        return Err("a value that is offered is given when a command in the box asks for it: give --ask as well".into());
    }
    room.answers = cardboard::asking::Answers::read(&answers)?;
    if !room.answers.is_empty() && !room.ask {
        return Err("--policy answers a command that asks, or tries a host: give --ask as well".into());
    }
    let here = |variable: &str| std::env::var(variable).ok();
    room.secrets =
        Secrets::read(&secrets, here)?.and(Secrets::only(&alone, here)?)?.and(Secrets::offered(&offers, here)?)?;
    room.requests = Rules::read(&requests)?;
    Ok(room)
}

/// `cardboard exec BOX`: one command in a box, waited for.
pub fn exec(words: &[String]) -> Result<i32, String> {
    let ended = enter(words, false, true)?;
    let raced = std::env::var_os(boxes::RACED).is_some() && ended.code == 0;
    if raced && sandbox::stopped() {
        eprintln!("the command was stopped");
        return Ok(NOT_UNPACKED);
    }
    Ok(if raced && ended.over { NOT_UNPACKED } else { ended.code })
}

/// `cardboard open BOX`: a shell in the box, the better one of the two that it may have.
pub fn open(words: &[String]) -> Result<i32, String> {
    if words.iter().any(|word| word == "--") {
        return Err("`cardboard open BOX` opens a shell. To run a command, write `cardboard exec BOX -- COMMAND`".into());
    }
    let mut entered = Entered::default();
    self::entered(&mut entered, words, "open")?;
    if entered.name.is_none() {
        return Err(write_it_as("open"));
    }
    let shell = ["--", "sh", "-c", "command -v bash > /dev/null && exec bash; exec sh"].map(String::from);
    exec(&[words, &shell].concat())
}

/// Runs what the words name in the box they name, which is removed after it where it is `passing`.
pub fn enter(words: &[String], passing: bool, lets_go: bool) -> Result<boxes::Ended, String> {
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    if dashes < words.len() && command.is_empty() {
        return Err(format!("no command after `--`: {}", how("exec")));
    }
    let mut given = Entered::default();
    entered(&mut given, before, "exec")?;
    let name = given.name.ok_or_else(|| format!("name the box: {}", how("exec")))?;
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
    entered(&mut all, &boxes::enters(name)?, "exec")?;
    let of_itself = std::mem::take(&mut all.room.asks);
    let of_the_box = all.answers.len();
    entered(&mut all, words, "exec")?;
    all.answers.rotate_left(of_the_box);
    all.room.has = that_hold([&of_itself[..], &all.room.asks].concat());
    all.room.asks = that_hold(std::mem::take(&mut all.room.asks));
    room(all)
}

/// Whether a box can be entered with these options and nothing besides: what an answer gives a box for good is held
/// against this before it is kept.
fn fits(enters: &[String]) -> Result<(), String> {
    let mut read = Entered::default();
    entered(&mut read, enters, "exec")?;
    boxes::way_out(&room(read)?).map(|_| ())
}

/// `cardboard config BOX [OPTIONS]`: shows the options that every command in a box runs with, or sets them.
pub fn config(words: &[String]) -> Result<i32, String> {
    let (name, options) = words
        .split_first()
        .filter(|(name, _)| !name.starts_with('-'))
        .ok_or_else(|| format!("name the box: {}", how("config")))?;
    if options.is_empty() {
        match boxes::enters(name)?.as_slice() {
            [] => say(&format!("{name} has no options of its own: each command runs with what it is given")),
            kept => say(&format!("{name} runs every command with: {}", cardboard::record::as_typed(kept))),
        }
        return Ok(0);
    }
    let (boundary, options) = match options.iter().position(|word| word == "--boundary") {
        Some(at) => {
            let kind = options.get(at + 1).ok_or_else(|| format!("--boundary wants a value: {}", how("config")))?;
            (Some(kind), [&options[..at], &options[at + 2..]].concat())
        }
        None => (None, options.to_vec()),
    };
    let set = if options.is_empty() && boundary.is_some() { None } else { Some(kept(&options, "config")?) };
    boxes::configure(name, boundary.map(String::as_str), set.as_deref())?;
    if boundary.is_some() {
        let has = if boxes::has_a_kernel(name)? { "has a kernel of its own" } else { "shares this machine's kernel" };
        say(&format!("{name} {has} from its next command on"));
    }
    if set.is_none() {
        return Ok(0);
    }
    say(&format!("{name} runs every command with: {}", cardboard::record::as_typed(&boxes::enters(name)?)));
    Ok(0)
}

/// The options a box is to be entered with, held against what `cardboard exec` takes before they are kept.
pub fn kept(options: &[String], verb: &str) -> Result<Vec<String>, String> {
    let (kept, read) = understood(options, verb)?;
    if !cardboard::asking::Answers::read(&read.answers)?.is_empty() && !read.room.ask {
        return Err("--policy answers a command that asks, or tries a host: give --ask as well".into());
    }
    Ok(kept)
}

/// Options as `cardboard exec` takes them, with each folder by its whole path, and what they were read as.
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

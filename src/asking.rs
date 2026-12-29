//! Asking from inside: a command in a box asks for something the box was not given, and whoever started the box
//! says yes or no out here. What is asked for is written down in the box's folder, where `cardboard asked` lists
//! it and `cardboard answer` answers it, a person and a program alike. The command waits meanwhile. No answer is
//! a no.
//!
//! The box says why it asks. What it asks for is written here as this side reads it, and that is what is shown and
//! what is given: a way to one host, by its name or address, on the ports of the web or on one port; or more of
//! something the box has a limit on. A yes holds for the command that runs, and for nothing that lasts longer. The
//! gate is never taken away.

use crate::sandbox::secret::Rules;
use crate::sandbox::{Allow, Bound, Listed};
use crate::{record, store};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an asking waits for its answer when the program that asks names no time, and the longest it may name.
const WAIT: u64 = 300;
const LONGEST: u64 = 600;

/// After so many askings in one command, every further one is refused without anyone being asked, and so is a thing
/// that was refused this often: a box is not to wear out whoever answers.
const MOST: u32 = 50;
const REFUSED_ENOUGH: u32 = 2;

/// No more than this is asked for of anything: as megabytes it is four million million bytes, and no machine has
/// more processes. A number that no machine can mean is no asking.
const MOST_OF_ANYTHING: u64 = 1 << 22;

/// What the box is to write.
const HOW: &str = "cardboard ask host HOST[:PORT] | request 'METHODS HOST/PATH' | memory MB | processes N | disk MB | cpus N \
                   | value NAME  [--why WORDS] [--wait SECONDS]";

/// What can be asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Wanted {
    /// A way to one host, as it is shown and given: `api.example.com`, `example.org:8080`.
    Host(String, Allow),
    /// More of something the box has a limit on: so many megabytes of memory, or so many processes.
    More(Bound, u64),
    /// The use of a value that was offered to the box, by the name of its variable. The value stays out here, and
    /// the hosts it is put in for are the ones whoever started the box named: the box names none.
    Value(String),
    /// One kind of request to a host, as it is written, and as a rule: these methods, that host, such a path. The
    /// host is then reached for that and for nothing else.
    Request(String, Rules),
}

/// So much of something a box has a limit on, as it is said.
fn so_much(of: Bound, amount: u64) -> String {
    match of {
        Bound::Memory => format!("{amount} MB of memory"),
        Bound::Processes => crate::count::of(amount as usize, "process"),
        Bound::Disk => format!("{amount} MB of disk"),
        Bound::Cpus => format!("the time of {}", crate::count::of(amount as usize, "processor")),
    }
}

/// The word a limit is asked for by.
fn word(of: Bound) -> &'static str {
    match of {
        Bound::Memory => "memory",
        Bound::Processes => "processes",
        Bound::Disk => "disk",
        Bound::Cpus => "cpus",
    }
}

/// The limit a word names.
fn limit(word: &str) -> Option<Bound> {
    [Bound::Memory, Bound::Processes, Bound::Disk, Bound::Cpus].into_iter().find(|of| self::word(*of) == word)
}

impl Wanted {
    /// The word it is asked for by, and kept under.
    fn kind(&self) -> &'static str {
        match self {
            Wanted::Host(..) => "host",
            Wanted::More(of, _) => word(*of),
            Wanted::Value(_) => "value",
            Wanted::Request(..) => "request",
        }
    }

    /// As whoever answers is shown it.
    fn shown(&self) -> String {
        match self {
            Wanted::Host(host, _) => format!("a way to {host}"),
            Wanted::More(of, amount) => so_much(*of, *amount),
            Wanted::Value(name) => format!("the use of {name}"),
            Wanted::Request(written, _) => format!("the request {written}"),
        }
    }
}

/// What whoever starts a box says beforehand of what its commands may come to ask for, or to try: answers that
/// are given without anybody being asked. They are read in the order they were given, and the first that names
/// what is asked for is the answer. What none of them names is asked of whoever is there, as without them.
///
/// A yes is said of a host, or of every host, and of a limit up to so much. A no is said of those, of a kind as
/// a whole, or of everything. No request and no value is given this way: those are given from the start, with
/// `--request` and `--secret`. What is fixed stays fixed: this machine and a host under rules are refused before
/// any of these is looked at.
///
/// A yes to a host is for the ports it names, as on a list of hosts: those of the web where it names none. A no
/// to a host is for the host: every port of it, where it names none. And a yes to every host is a yes to every
/// name. An address is given only by an answer that names that address: nobody reads what `*` opens, and behind
/// an address may be this machine by another of its addresses, or its neighbours.
#[derive(Debug, Default, Clone)]
pub struct Answers(Vec<(bool, Said)>);

/// What one answer is about.
#[derive(Debug, Clone)]
enum Said {
    Everything,
    /// All that is asked for by this word.
    Kind(&'static str),
    /// The hosts a list names. Or every host, on the ports that list names.
    Hosts {
        named: Allow,
        every: bool,
    },
    /// So much of something, or less.
    UpTo(Bound, u64),
}

impl Answers {
    /// Each as it is written after `--answer`: `yes host *.example.com`, `no host`, `yes memory 8192`, `no`.
    pub fn read(words: &[String]) -> Result<Answers, String> {
        let how = "write `yes host HOST` or `no host HOST`, with a host as --allow takes one or * for every host; `yes \
                   memory MB`, and so for processes, disk and cpus, for up to so much; `no memory`, `no host`, `no \
                   request`, `no value` for all of a kind; or `no` for everything that no answer before it names";
        let mut read = vec![];
        for word in words {
            let parts: Vec<&str> = word.split_whitespace().collect();
            let wrong = || format!("--answer '{word}': {how}");
            let yes = match parts.first() {
                Some(&"yes") => true,
                Some(&"no") => false,
                _ => return Err(wrong()),
            };
            let kind = parts.get(1).and_then(|kind| KINDS.into_iter().find(|known| known == kind));
            let said = match (yes, kind, &parts[1..]) {
                (false, _, []) => Said::Everything,
                (false, Some("host"), [_]) => Said::Hosts { named: Allow::every(Some("*"))?, every: true },
                (_, Some("host"), [_, host]) => {
                    let of = |why: String| format!("--answer '{word}': {why}");
                    // Every host: `*`, or `*:PORT`, or `*:*`.
                    let every = match host.strip_prefix('*') {
                        Some("") => Some(None),
                        Some(port) => port.strip_prefix(':').filter(|port| !port.is_empty()).map(Some),
                        None => None,
                    };
                    let named = match every {
                        Some(port) => Allow::every(port).map_err(of)?,
                        None => Allow::read(&[host.to_string()]).map_err(of)?,
                    };
                    // A no to a host is a no to the host, on whatever port.
                    Said::Hosts { named: if yes { named } else { named.whole() }, every: every.is_some() }
                }
                (true, Some(of), [_, amount]) if limit(of).is_some() => {
                    let amount = amount.parse::<u64>().ok().filter(|amount| (1..=MOST_OF_ANYTHING).contains(amount));
                    Said::UpTo(limit(of).unwrap_or(Bound::Memory), amount.ok_or_else(wrong)?)
                }
                (true, Some("request" | "value"), _) => {
                    return Err(format!(
                        "--answer '{word}': a request is given beforehand with --request and a value with --secret, \
                         and neither by an answer"
                    ));
                }
                (false, Some(kind), [_]) => Said::Kind(kind),
                _ => return Err(wrong()),
            };
            read.push((yes, said));
        }
        Ok(Answers(read))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The answer that was given beforehand to this, if one was.
    fn says(&self, wanted: &Wanted) -> Option<bool> {
        let names = |(yes, said): &(bool, Said)| match (said, wanted) {
            (Said::Everything, _) => true,
            (Said::Kind(kind), _) => wanted.kind() == *kind,
            (Said::Hosts { named, every }, Wanted::Host(host, list)) => {
                let address = crate::sandbox::proxy::host_of(host).parse::<std::net::IpAddr>().is_ok();
                named.covers(list) && !(*yes && *every && address)
            }
            (Said::UpTo(of, most), Wanted::More(more, amount)) => word(*of) == word(*more) && amount <= most,
            _ => false,
        };
        self.0.iter().find(|answer| names(answer)).map(|(yes, _)| *yes)
    }
}

/// No more hosts than this are given to one command by what was said beforehand: each is a place on its list,
/// and for an address a socket that waits. A person is asked for fifty things at most, and shown twenty.
const GIVEN_MOST: u32 = 100;

/// The words a thing is asked for by.
const KINDS: [&str; 7] = ["host", "request", "value", "memory", "processes", "disk", "cpus"];

/// What a program in a box asked for, as this side reads it.
#[derive(Debug, PartialEq, Eq)]
pub struct Asking {
    pub wanted: Wanted,
    /// Why, in the box's own words. They decide nothing.
    pub why: Option<String>,
    pub wait: Duration,
}

/// Reads the words that came from the box, which are the ones after `cardboard ask`.
pub fn read(words: &[String]) -> Result<Asking, String> {
    let [kind, what, rest @ ..] = words else { return Err(format!("say what is asked for: {HOW}")) };
    // A request is written as one word, `'GET host/path'`, or as two.
    let (two, mut rest) = (String::new(), rest);
    let what = match (kind.as_str(), rest.first()) {
        ("request", Some(place)) if !what.contains(char::is_whitespace) && !place.starts_with("--") => {
            rest = &rest[1..];
            &{ two + what + " " + place }
        }
        _ => what,
    };
    let amount = |of: Bound| match what.parse::<u64>().ok().filter(|amount| (1..=MOST_OF_ANYTHING).contains(amount)) {
        Some(amount) => Ok(Wanted::More(of, amount)),
        None => Err(format!(
            "{kind} {what}: give a whole number above 0 and no more than {MOST_OF_ANYTHING}, which is what the box is to \
             have: {HOW}"
        )),
    };
    let wanted = match kind.as_str() {
        "host" => {
            let list = Allow::read(std::slice::from_ref(what))?;
            if !list.one_place() {
                return Err(format!(
                    "`{what}` is more than one place; ask for one host by its name, with its port where that is not 80 \
                     and 443"
                ));
            }
            Wanted::Host(list.written().join(","), list)
        }
        "memory" | "processes" | "disk" | "cpus" => amount(limit(kind).unwrap_or(Bound::Memory))?,
        "value" => {
            let named = !what.is_empty()
                && !what.starts_with(|c: char| c.is_ascii_digit())
                && what.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !named {
                return Err(format!("value {what}: name the variable whose value is to be used: {HOW}"));
            }
            Wanted::Value(what.clone())
        }
        "request" => {
            let rule = Rules::read(std::slice::from_ref(what))
                .map_err(|e| format!("{}: {HOW}", e.replace("--request", "request")))?;
            Wanted::Request(rule.written().join(", "), rule)
        }
        _ => {
            return Err(format!("`{kind}` can't be asked for; a host, a request, a higher limit and a value can: {HOW}"));
        }
    };
    let (mut why, mut wait) = (None, WAIT);
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        let value = rest.next().ok_or(format!("{word} needs a value: {HOW}"))?;
        match word.as_str() {
            // No more of it than a line holds, since it is shown to whoever answers.
            "--why" => why = Some(value.chars().take(200).collect::<String>()).filter(|why: &String| !why.trim().is_empty()),
            "--wait" => {
                let seconds = value.parse::<u64>().ok().filter(|seconds| (1..=LONGEST).contains(seconds));
                wait =
                    seconds.ok_or(format!("--wait {value}: give the seconds to wait for an answer, {LONGEST} at most"))?;
            }
            _ => return Err(format!("don't know `{word}`: {HOW}")),
        }
    }
    Ok(Asking { wanted, why, wait: Duration::from_secs(wait) })
}

/// Where the askings of one command wait for their answers: a folder of the box out here, with a file for each.
pub struct Desk {
    dir: PathBuf,
    /// The number the box's last asking had, whichever of its commands it came from: a number is one asking's for
    /// as long as the box stands, so that an answer meant for one is never taken for another's.
    last: PathBuf,
    /// How many were put here by this command, the number of the latest, and how often each thing was refused.
    counted: Mutex<(u32, u32, BTreeMap<String, u32>)>,
    /// The hosts this command tried and was refused that were laid here by themselves, each once.
    tried: Mutex<BTreeSet<String>>,
    /// Held while a yes is acted on. A host that was tried waits for its answer beside whatever a program asks
    /// for, so what an asking was held against before it waited is looked at again when its answer has come.
    /// It counts the hosts that were given by what was said beforehand.
    giving: Mutex<u32>,
}

/// How an asking ended.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Answer {
    Yes,
    /// Yes, and for every command of the box from now on.
    Always,
    No,
    /// Nobody answered while the program waited, or the program stopped waiting.
    Nobody,
}

fn desk(of_box: &Path) -> PathBuf {
    of_box.join("desk")
}

impl Desk {
    /// A desk with nothing on it: what a command before this one left is gone with that command.
    pub fn open(of_box: &Path) -> Result<Desk, String> {
        let dir = desk(of_box);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let last = of_box.join("asked-last");
        let before = fs::read_to_string(&last).ok().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
        let counted = Mutex::new((0, before, BTreeMap::new()));
        Ok(Desk { dir, last, counted, tried: Mutex::default(), giving: Mutex::default() })
    }

    /// Lays an asking on the desk under its number and waits for its answer, for as long as `waits` says somebody
    /// does and no longer than `wait`.
    fn put(&self, n: u32, line: &Value, wait: Duration, waits: &dyn Fn() -> bool) -> Result<Answer, String> {
        let file = |ending: &str| self.dir.join(format!("{n}.{ending}"));
        let during = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        // Under another name first: an asking that is half written is not one that can be answered.
        fs::write(file("new"), line.to_string()).and_then(|()| fs::rename(file("new"), file("json"))).map_err(during)?;
        let until = Instant::now() + wait;
        let answered = || match (file("always").exists(), file("yes").exists(), file("no").exists()) {
            (true, ..) => Some(Answer::Always),
            (_, true, _) => Some(Answer::Yes),
            (.., true) => Some(Answer::No),
            _ => None,
        };
        let mut answer = None;
        while answer.is_none() && Instant::now() < until && waits() {
            std::thread::sleep(Duration::from_millis(50));
            answer = answered();
        }
        // An answer takes the asking's file for its own. So whoever takes the file away first has the last word:
        // if it can't be taken away here, an answer came in this very moment, and it counts.
        if answer.is_none() && fs::rename(file("json"), file("gone")).is_err() {
            answer = answered();
        }
        for ending in ["always", "yes", "no", "gone"] {
            let _ = fs::remove_file(file(ending));
        }
        Ok(answer.unwrap_or(Answer::Nobody))
    }
}

/// The askings of a box that wait for an answer, the oldest first, each as it was written down.
pub fn waiting(of_box: &Path) -> Vec<Value> {
    let files = fs::read_dir(desk(of_box)).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut all: Vec<Value> = files
        .filter(|file| file.extension().is_some_and(|ending| ending == "json"))
        .filter_map(|file| serde_json::from_slice(&fs::read(file).ok()?).ok())
        .collect();
    all.sort_by_key(|asking| asking["n"].as_u64());
    all
}

/// What an asking that was written down is for, as it is shown.
fn shown(asking: &Value) -> String {
    let amount = asking["amount"].as_u64().unwrap_or(0);
    match asking["for"].as_str() {
        Some(more) if limit(more).is_some() => so_much(limit(more).unwrap_or(Bound::Memory), amount),
        Some("request") => format!("the request {}", asking["request"].as_str().unwrap_or("?")),
        Some("value") => {
            let hosts: Vec<&str> = asking["hosts"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            format!("the use of {} on the way to {}", asking["value"].as_str().unwrap_or("?"), hosts.join(", "))
        }
        _ => format!("a way to {}", asking["host"].as_str().unwrap_or("?")),
    }
}

/// What the box has of it now, where what is asked for is more of something.
fn where_it_has(asking: &Value) -> String {
    let has = |of| asking["has"].as_u64().map_or(String::new(), |has| format!(", where it has {}", so_much(of, has)));
    asking["for"].as_str().and_then(limit).map_or(String::new(), has)
}

/// One asking as a person reads it. The words the box gave are shown as its own, and move no terminal.
pub fn told(asking: &Value) -> String {
    let why = asking["why"].as_str().map_or(String::new(), |why| format!("  (in the box's own words: {why})"));
    let n = asking["n"].as_u64().unwrap_or(0);
    let tried = if asking["tried"] == true { "  (tried, and not asked for)" } else { "" };
    record::safe(&format!("{n}  {}{}{why}{tried}", shown(asking), where_it_has(asking)))
}

/// Answers the asking that has this number. Gives what it was for, as it was shown.
///
/// With `always`, a yes is to hold for every command of the box from here on. Whoever runs the box's command
/// acts on that, and leaves word of how it went, which [`kept`] waits for. The use of a value is given to one
/// command at a time, by whoever holds it in their shell then, and to no box for good: that is said before
/// anything is answered.
pub fn answer(of_box: &Path, name: &str, n: u32, yes: bool, always: bool) -> Result<String, String> {
    let ending = match (yes, always) {
        (true, true) => "always",
        (true, false) => "yes",
        (false, _) => "no",
    };
    let (asked, answered) = (desk(of_box).join(format!("{n}.json")), desk(of_box).join(format!("{n}.{ending}")));
    let gone = format!("{name} is not asking {n}, or no longer; `cardboard asked {name}` lists what it asks for");
    let asking: Value = fs::read(&asked).ok().and_then(|text| serde_json::from_slice(&text).ok()).ok_or(gone.clone())?;
    if yes && always && entered_with(&asking).is_none() {
        return Err(format!(
            "{}: a value is given to one command, by whoever holds it then, and to no box for good. `cardboard answer \
             {name} {n} yes` gives it to this one, and --secret gives it to a command from its start",
            shown(&asking)
        ));
    }
    // The asking's own file becomes the answer, so that it is answered once, and not at all once it is withdrawn.
    fs::rename(&asked, &answered).map_err(|_| gone)?;
    Ok(shown(&asking))
}

/// Waits for word of whether what an asking was for is kept for the box, after an answer that was to hold for it.
/// The word is left by whoever runs the box's command, once it has acted on the answer.
pub fn kept(of_box: &Path, n: u32, within: Duration) -> Result<(), String> {
    let word = desk(of_box).join(format!("{n}.kept"));
    let until = Instant::now() + within;
    loop {
        if let Ok(why) = fs::read_to_string(&word) {
            let _ = fs::remove_file(&word);
            return if why.is_empty() { Ok(()) } else { Err(why) };
        }
        if Instant::now() >= until {
            let seconds = crate::count::of(within.as_secs() as usize, "second");
            return Err(format!("whoever runs its command did not say so within {seconds}"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// After an answer that is to hold for the box: once what was asked for was given to the command, it is kept
/// among what the box is entered with, and word of how that went is left for whoever answered.
fn for_good(held: &Held, n: u32, asking: &Value, given: Result<(), &str>) {
    let kept = given.map_err(|why| format!("it could not be given: {why}")).and_then(|()| match entered_with(asking) {
        Some(words) => (held.keep)(&words),
        None => Err("a value is given to one command, and to no box for good".to_string()),
    });
    let file = |ending: &str| held.desk.dir.join(format!("{n}.{ending}"));
    let word = kept.err().unwrap_or_default();
    let _ = fs::write(file("kept.new"), word).and_then(|()| fs::rename(file("kept.new"), file("kept")));
}

/// The options of `cardboard in` by which a box is entered with what an asking was for. None for a value.
fn entered_with(asking: &Value) -> Option<Vec<String>> {
    let text = |key: &str| asking[key].as_str().map(String::from);
    let amount = || asking["amount"].as_u64().map(|amount| amount.to_string());
    let (option, value) = match asking["for"].as_str()? {
        "host" => ("--allow", text("host")?),
        "request" => ("--request", text("request")?),
        "memory" => ("--memory", amount()?),
        "processes" => ("--processes", amount()?),
        "disk" => ("--disk", amount()?),
        "cpus" => ("--cpus", amount()?),
        _ => return None,
    };
    Some(vec![option.to_string(), value])
}

/// Says of a value that was offered to a box, by its name, which hosts it is for and whether it is put in already.
pub type Offer<'a> = dyn Fn(&str) -> Option<(Vec<String>, bool)> + Sync + 'a;

/// What an asking needs of the command it came from.
#[derive(Clone, Copy)]
pub struct Held<'a> {
    pub desk: &'a Desk,
    /// The box's folder and its name.
    pub of_box: &'a Path,
    pub name: &'a str,
    /// The command, as the record names it.
    pub command: &'a str,
    /// The list the command's connections are held against. A yes to a host adds to it.
    pub listed: &'a Listed,
    /// Whether a host is one whose requests are under rules, which an asking for the host does not change.
    pub ruled: &'a (dyn Fn(&str) -> bool + Sync),
    /// The rules themselves, to which a yes to a request adds one, and whether requests can be read in this box.
    pub rules: &'a Rules,
    pub reads: bool,
    /// What the box has of a limit now, where that can be said, and how the limit is raised.
    pub has: &'a (dyn Fn(Bound) -> Option<u64> + Sync),
    pub raise: &'a (dyn Fn(Bound, u64) -> Result<(), String> + Sync),
    /// A value that was offered to the box, by its name: the hosts it is for, and whether it is put in already.
    /// And how it is given: from then on it is put in, and its hosts are handed back to be reached.
    pub offer: &'a Offer<'a>,
    pub give: &'a (dyn Fn(&str) -> Option<Allow> + Sync),
    /// Tells whoever started the box that something is asked. Without one, nothing is said.
    pub notice: &'a (dyn Fn(&str) + Sync),
    /// Adds an option and its value to what the box is entered with by every command from now on.
    pub keep: &'a (dyn Fn(&[String]) -> Result<(), String> + Sync),
    /// What whoever started the box said beforehand, which is not asked of anybody.
    pub answers: &'a Answers,
}

/// No more hosts than this become askings by themselves while one command runs.
const TRIED_MOST: usize = 20;

/// A host that a program in the box tried to reach and was refused, laid on the desk as an asking by itself: the
/// program has its refusal and nobody in the box waits. Whoever answers is shown what a program that asks for
/// that host would have shown them, and a yes opens the host from then on, for the program's next try. It lies
/// there for as long as the command runs, or until the host is on the box's list some other way or under rules.
///
/// What is fixed is not laid here, and nothing is said of it: a host whose requests are under rules, this
/// machine itself, a host that a program asked for and was refused twice, one that was refused when it was
/// tried, one that was tried before, and every host after the twentieth. A host that nobody answered for is
/// in the record among those the command was refused, and not as an asking.
pub fn tried(held: &Held, place: &str, waits: &dyn Fn() -> bool) {
    let Ok(list) = Allow::read(&[place.to_string()]) else { return };
    let host = list.written().join(",");
    let name = crate::sandbox::proxy::host_of(&host);
    // Not, or no longer, something to ask about: the host is on the list, or under rules, which no yes to this
    // would change, or the command is over.
    let still = || waits() && !held.listed.now().covers(&list) && !(held.ruled)(&name);
    if !list.one_place() || crate::sandbox::proxy::this_machine(&host) || !still() {
        return;
    }
    // What was said of it beforehand: a no, and nothing is shown or said; a yes, and it is open for the next try.
    match held.answers.says(&Wanted::Host(host.clone(), list.clone())) {
        Some(false) => return,
        Some(true) => {
            {
                // Looked at again under the lock: a rule that was given in this moment, the same host tried
                // twice at once, and how many were given this way.
                let mut given = held.desk.giving.lock().unwrap_or_else(|e| e.into_inner());
                if (held.ruled)(&name) || held.listed.now().covers(&list) || *given >= GIVEN_MOST {
                    return;
                }
                *given += 1;
                held.listed.add(&list);
            }
            let line = json!({"id": held.command, "answer": "yes", "by": "beforehand", "for": "host", "host": host,
                "tried": true});
            if let Err(e) = record::note(held.of_box, "asked", line) {
                eprintln!("{}: this could not be written into its record: {e}", held.name);
            }
            return;
        }
        None => {}
    }
    let n = {
        let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
        let mut tried = held.desk.tried.lock().unwrap_or_else(|e| e.into_inner());
        let refused = counted.2.get(&host).is_some_and(|refused| *refused >= REFUSED_ENOUGH);
        if counted.0 >= MOST || tried.len() >= TRIED_MOST || refused || !tried.insert(host.clone()) {
            return;
        }
        counted.0 += 1;
        counted.1 += 1;
        let _ = fs::write(&held.desk.last, counted.1.to_string());
        counted.1
    };
    let line = json!({"n": n, "at": store::moment(), "command": held.command, "for": "host", "host": host, "tried": true});
    (held.notice)(&record::safe(&format!(
        "{name}: a command tried to reach {host}, which this box may not. `cardboard answer {name} {n} yes` opens it for \
         as long as that command runs, `always` in place of `yes` for every command of the box from now on, and `no` \
         leaves it closed",
        name = held.name
    )));
    let began = Instant::now();
    // As long as the command runs: a day is longer than that is waited for.
    let Ok(answer) = held.desk.put(n, &line, Duration::from_secs(86_400), &still) else { return };
    let answer = match answer {
        Answer::Yes | Answer::Always => {
            let given = {
                let _giving = held.desk.giving.lock().unwrap_or_else(|e| e.into_inner());
                // A rule that was given in this very moment: the host is under it, and is not opened as a whole.
                let open = !(held.ruled)(&name);
                if open {
                    held.listed.add(&list);
                }
                open
            };
            if answer == Answer::Always {
                let under = "its requests have come under rules meanwhile, and it is not opened as a whole";
                for_good(held, n, &line, if given { Ok(()) } else { Err(under) });
            }
            if !given {
                return;
            }
            "yes"
        }
        Answer::No => {
            // Refused for good, to a program that asks for it too.
            let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
            *counted.2.entry(host.clone()).or_default() += REFUSED_ENOUGH;
            "no"
        }
        Answer::Nobody => return,
    };
    let seconds = (began.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
    let line = json!({"id": held.command, "n": n, "answer": answer, "by": "answer", "seconds": seconds, "for": "host",
        "host": host, "tried": true});
    if let Err(e) = record::note(held.of_box, "asked", line) {
        eprintln!("{}: this could not be written into its record: {e}", held.name);
    }
}

/// Answers one question from the box: reads it, holds it against what is fixed, lays it on the desk, waits, and
/// acts on the answer. Gives the exit code for the program that asked and what to tell it. Every asking that was
/// understood is written into the box's record with how it ended and who decided.
pub fn serve(held: &Held, words: &[String], waits: &dyn Fn() -> bool) -> (i32, String) {
    let asking = match read(words) {
        Ok(asking) => asking,
        Err(how) => return (4, format!("cardboard ask: {how}")),
    };
    let (wanted, mut shown) = (&asking.wanted, asking.wanted.shown());
    // Whether the host of a rule is open to the box in some way and under no rule: on the list by its name, on
    // whatever port. Rules are held by the name: a host under them is reached on the ports they name and on no
    // other, so a first rule for such a host would close what whoever started the box, or an earlier yes, opened.
    let open = |rule: &Rules| rule.names().iter().all(|name| !(held.ruled)(name) && held.listed.now().names(name));
    // A value is asked for by its name. What it is for was said out here, and is shown as it was said.
    let offered = match wanted {
        Wanted::Value(name) => match (held.offer)(name) {
            Some((_, true)) => return (0, format!("{name} is put into this box's requests already")),
            Some((hosts, false)) => {
                shown = format!("{shown} on the way to {}", hosts.join(", "));
                Some(hosts)
            }
            None => None,
        },
        _ => None,
    };
    // What it has already is given without a word to anyone.
    let has = match wanted {
        // A host under rules is on the list too, for the requests its rules name: it is not what was asked for.
        Wanted::Host(host, list)
            if held.listed.now().covers(list) && !(held.ruled)(&crate::sandbox::proxy::host_of(host)) =>
        {
            return (0, format!("{host} is on this box's list already"));
        }
        Wanted::Host(..) => None,
        // No limit on it was set for this box, so it has all there is and nothing is raised.
        Wanted::More(of, _) if (held.has)(*of) == Some(crate::sandbox::NO_LIMIT) => {
            return (
                0,
                format!("this box has no limit on its {}", if *of == Bound::Cpus { "processor time" } else { word(*of) }),
            );
        }
        Wanted::More(of, amount) => match (held.has)(*of) {
            Some(has) if has >= *amount => return (0, format!("this box has {} already", so_much(*of, has))),
            has => has,
        },
        Wanted::Value(_) => None,
        Wanted::Request(written, rule) if held.rules.has(rule) => {
            return (0, format!("{written} may be made already"));
        }
        // A host that is open for every request where the rule would be is left so: a rule would close it to
        // everything else.
        Wanted::Request(written, rule) if open(rule) && held.listed.now().covers(&rule.hosts()) => {
            let host = rule.hosts().written().join(", ");
            return (0, format!("{host} is open to this box for every request, so {written} may be made already"));
        }
        Wanted::Request(..) => None,
    };
    let (host, amount, value, request) = match wanted {
        Wanted::Host(host, _) => (Some(host.as_str()), None, None, None),
        Wanted::More(_, amount) => (None, Some(*amount), None, None),
        Wanted::Value(name) => (None, None, Some(name.as_str()), None),
        Wanted::Request(written, _) => (None, None, None, Some(written.as_str())),
    };
    let what = json!({"for": wanted.kind(), "host": host, "amount": amount, "has": has, "value": value,
        "hosts": offered, "request": request, "why": asking.why});
    let kept = |n: Option<u32>, answer: &str, by: &str, seconds: Option<f64>, problem: Option<&str>| {
        let mut line =
            json!({"id": held.command, "n": n, "answer": answer, "by": by, "seconds": seconds, "problem": problem});
        if let (Some(line), Some(what)) = (line.as_object_mut(), what.as_object()) {
            line.extend(what.clone());
        }
        if let Err(e) = record::note(held.of_box, "asked", line) {
            eprintln!("{}: this could not be written into its record: {e}", held.name);
        }
    };
    // What is fixed outranks any answer, and is not asked about.
    let name_alone = host.map(crate::sandbox::proxy::host_of);
    if let Some(under) = name_alone.filter(|name| (held.ruled)(name)) {
        kept(None, "no", "rule", None, None);
        let why = "requests to it are held against --request, and asking does not change which may be made";
        return (1, format!("refused: {under} is not opened as a whole: {why}"));
    }
    // A value that was not offered is no value of this box's to ask for: a box does not choose among the
    // variables of whoever started it.
    if let (Some(name), None) = (value, &offered) {
        kept(None, "no", "rule", None, None);
        let offer = format!("Whoever started the box offers one, with --offer {name}@HOST");
        return (1, format!("refused: {name} is no value this box may ask for the use of. {offer}"));
    }
    // A host that is open on another port than the one that is asked for: a rule would close that port, which is
    // not what was asked and not the box's to ask.
    if let Wanted::Request(_, rule) = wanted
        && open(rule)
    {
        kept(None, "no", "rule", None, None);
        let name = rule.names().join(", ");
        let why = "is open to this box on another port, which a rule for it would close. Whoever started the box can \
                   name the request, with --request";
        return (1, format!("refused: {shown}: {name} {why}"));
    }
    // A request is held against its rule where it is read, on its way to the host, and a box is set up for that
    // when its command starts or not at all.
    if request.is_some() && !held.reads {
        kept(None, "no", "rule", None, None);
        let why = "this machine has no list of the certificate authorities it trusts, so no request of this box can be \
                   read on its way, and a request is held against a rule only where it is read";
        return (1, format!("refused: {shown}: {why}"));
    }
    // Nor is this machine itself asked for, or its neighbour on the wire, by a name or by an address: whoever
    // answers would read a host, and give a way to what listens out here. A request to a place whose requests are
    // under rules already opens no new way: whoever started the box opened that one.
    let place = match wanted {
        Wanted::Request(_, rule) if !held.rules.hosts().covers(&rule.hosts()) => Some(rule.hosts().written().join(",")),
        _ => host.map(String::from),
    };
    if let Some(own) = place.filter(|place| crate::sandbox::proxy::this_machine(place)) {
        kept(None, "no", "rule", None, None);
        let why = "it is the machine this box is on, or its neighbour on the wire, and a box does not ask for those";
        return (1, format!("refused: {own}: {why}. Whoever started the box can open it, with --allow or --request"));
    }
    // A host is counted by itself, and a limit by its kind: asking for a little less is asking again.
    // A request is counted by the place it is to: written another way, it is the same host that was refused.
    let to = match wanted {
        Wanted::Request(_, rule) => Some(format!("a request to {}", rule.hosts().written().join(","))),
        _ => None,
    };
    let counted_as = host.or(value).or(to.as_deref()).map_or(wanted.kind().to_string(), String::from);
    // What whoever started the box said of it beforehand is the answer, and nobody is asked.
    let said = held.answers.says(wanted);
    if let (Some(true), Wanted::Host(..)) = (said, wanted) {
        let mut given = held.desk.giving.lock().unwrap_or_else(|e| e.into_inner());
        if *given >= GIVEN_MOST {
            drop(given);
            kept(None, "no", "rule", None, None);
            let why = format!("this command was given {GIVEN_MOST} hosts by what was said beforehand, and no more");
            return (1, format!("refused: {shown}: {why}"));
        }
        *given += 1;
    }
    let (n, line, answer, seconds, by) = if let Some(yes) = said {
        (None, Value::Null, if yes { Answer::Yes } else { Answer::No }, None, "beforehand")
    } else {
        let n = {
            let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
            if counted.0 >= MOST || counted.2.get(&counted_as).is_some_and(|refused| *refused >= REFUSED_ENOUGH) {
                drop(counted);
                kept(None, "no", "rule", None, None);
                let why = "it was refused before, or this command has asked too often; nobody was asked again";
                return (1, format!("refused: {shown}: {why}"));
            }
            counted.0 += 1;
            counted.1 += 1;
            let _ = fs::write(&held.desk.last, counted.1.to_string());
            counted.1
        };
        let mut line = json!({"n": n, "at": store::moment(), "command": held.command});
        if let (Some(line), Some(what)) = (line.as_object_mut(), what.as_object()) {
            let said = what.iter().filter(|(_, value)| !value.is_null());
            line.extend(said.map(|(name, value)| (name.clone(), value.clone())));
        }
        let why = asking.why.as_ref().map_or(String::new(), |why| format!(" (in the box's own words: {why})"));
        (held.notice)(&record::safe(&format!(
            "{name}: a command asks for {shown}{}{why}. `cardboard answer {name} {n} yes` gives it that for as long as \
             that command runs, `always` in place of `yes` for every command of the box from now on, and `no` refuses",
            where_it_has(&line),
            name = held.name
        )));
        let began = Instant::now();
        let answer = match held.desk.put(n, &line, asking.wait, waits) {
            Ok(answer) => answer,
            Err(e) => {
                return (2, format!("cardboard ask: the asking could not be written down, so nobody was asked: {e}"));
            }
        };
        let seconds = Some((began.elapsed().as_secs_f64() * 1000.0).round() / 1000.0);
        (Some(n), line, answer, seconds, "answer")
    };
    // What the box is left with when it is not given what it asked for.
    let stays = match (wanted, has) {
        (Wanted::Host(host, _), _) => format!("{host} stays closed to this box"),
        (Wanted::More(of, _), Some(has)) => format!("this box stays at {}", so_much(*of, has)),
        (Wanted::More(..), None) => "this box stays as it is".to_string(),
        (Wanted::Value(name), _) => {
            format!("{name} is not put in, and what this box holds in its place is known to no host")
        }
        (Wanted::Request(written, _), _) => format!("{written} is answered with 403 as before"),
    };
    match answer {
        Answer::Yes | Answer::Always => {
            let done = match wanted {
                Wanted::Host(host, list) => {
                    held.listed.add(list);
                    Ok(format!("given: {host} can be reached from this box for as long as its command runs"))
                }
                Wanted::More(of, amount) => (held.raise)(*of, *amount)
                    .map(|()| format!("given: this box has {} for as long as its command runs", so_much(*of, *amount))),
                Wanted::Value(name) => match (held.give)(name) {
                    Some(hosts) => {
                        // Its hosts are reached from now on, and on the way to them it is put in.
                        held.listed.add(&hosts);
                        let its = offered.clone().unwrap_or_default();
                        let for_hosts = its.join(", ");
                        // A host under rules stays under them: the value goes into the requests they name.
                        let name_of =
                            |host: &String| host.rsplit_once(':').map_or(host.clone(), |(name, _)| name.to_string());
                        let under = if its.iter().any(|host| (held.ruled)(&name_of(host))) {
                            ". Requests to a host that is under rules are still held against them"
                        } else {
                            ""
                        };
                        Ok(format!(
                            "given: {name} is put into this box's requests to {for_hosts} for as long as its command \
                             runs. The variable {name} holds a stand-in for it, as it did before{under}"
                        ))
                    }
                    None => Err(format!("{name} is no longer offered")),
                },
                Wanted::Request(written, rule) => {
                    let _giving = held.desk.giving.lock().unwrap_or_else(|e| e.into_inner());
                    let host = rule.hosts().written().join(", ");
                    if open(rule) {
                        // Opened while this waited, by a yes to a host that was tried: a rule would close it.
                        Err(format!("{} was opened to this box as a whole meanwhile", rule.names().join(", ")))
                    } else {
                        // The rule first and the host after it: the host is never reached for anything else.
                        held.rules.add(rule);
                        held.listed.add(&rule.hosts());
                        Ok(format!(
                            "given: {written} may be made for as long as its command runs. Any other request to {host} \
                             is answered with 403"
                        ))
                    }
                }
            };
            if let (Answer::Always, Some(n)) = (answer, n) {
                for_good(held, n, &line, done.as_ref().map(|_| ()).map_err(|why| why.as_str()));
            }
            match done {
                Ok(told) => {
                    kept(n, "yes", by, seconds, None);
                    (0, told)
                }
                Err(e) => {
                    kept(n, "yes", by, seconds, Some(&e));
                    (2, format!("the answer was yes, and it could not be done, so {stays}: {e}"))
                }
            }
        }
        Answer::No if said.is_some() => {
            kept(n, "no", by, seconds, None);
            (1, format!("refused: {stays}. Whoever started the box said so beforehand, and nobody is asked"))
        }
        Answer::No => {
            let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
            *counted.2.entry(counted_as).or_default() += 1;
            drop(counted);
            kept(n, "no", by, seconds, None);
            (1, format!("refused: {stays}"))
        }
        Answer::Nobody => {
            kept(n, "none", "nobody", seconds, None);
            (2, format!("no answer came, so {stays}. Whoever started the box answers, with `cardboard answer`"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &[&str]) -> Vec<String> {
        text.iter().map(|word| word.to_string()).collect()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cardboard-asking-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn what_a_box_asks_for_is_read_as_one_thing_and_its_words_decide_nothing() {
        let asking = read(&words(&["host", "API.example.com", "--why", "to fetch the schema", "--wait", "5"])).unwrap();
        let Wanted::Host(host, list) = &asking.wanted else { panic!("{asking:?}") };
        assert_eq!((host.as_str(), asking.why.as_deref()), ("api.example.com", Some("to fetch the schema")));
        assert_eq!(asking.wait, Duration::from_secs(5));
        let covers = |place: &str| list.covers(&Allow::read(&words(&[place])).unwrap());
        assert!(covers("api.example.com:443") && covers("api.example.com:80") && !covers("api.example.com:22"));
        assert_eq!(read(&words(&["host", "example.org:8080"])).unwrap().wanted.shown(), "a way to example.org:8080");
        assert_eq!(read(&words(&["host", "example.org"])).unwrap().wait, Duration::from_secs(WAIT));
        // More of what the box has a limit on.
        let more = read(&words(&["memory", "4096", "--why", "the linker"])).unwrap();
        assert_eq!((more.wanted.kind(), more.wanted.shown().as_str()), ("memory", "4096 MB of memory"));
        assert_eq!(read(&words(&["processes", "512"])).unwrap().wanted, Wanted::More(Bound::Processes, 512));
        assert_eq!(read(&words(&["processes", "1"])).unwrap().wanted.shown(), "1 process");
        // No more of its reason is kept than a line holds, and a reason of nothing is none.
        let long = "x".repeat(500);
        assert_eq!(read(&words(&["host", "a.example", "--why", &long])).unwrap().why.unwrap().len(), 200);
        assert_eq!(read(&words(&["host", "a.example", "--why", "  "])).unwrap().why, None);
        for (asked, why) in [
            (&[][..], "say what is asked for"),
            (&["host"][..], "say what is asked for"),
            (&["network", "all"][..], "`network` can't be asked for; a host, a request, a higher limit and a value can"),
            (&["cpus", "0.5"][..], "cpus 0.5: give a whole number above 0"),
            (&["request", "GET"][..], "request GET: name the methods, the host and the path"),
            (&["request", "GET https://api.example.com/v1"][..], "leave out what stands before the host"),
            (&["request", "G3T", "api.example.com/v1"][..], "a method is a word such as GET"),
            (&["value", "2FAST"][..], "value 2FAST: name the variable"),
            (&["memory", "lots"][..], "memory lots: give a whole number above 0"),
            (&["processes", "0"][..], "processes 0: give a whole number above 0"),
            (&["memory", "17592186044416"][..], "no more than 4194304"),
            (&["host", "*.example.com"][..], "is more than one place"),
            (&["host", "example.com:*"][..], "is more than one place"),
            (&["host", "https://example.com/x"][..], "takes the host alone: write `example.com`"),
            (&["host", "a.example", "--wait", "0"][..], "give the seconds to wait"),
            (&["host", "a.example", "--wait", "601"][..], "600 at most"),
            (&["host", "a.example", "--why"][..], "--why needs a value"),
            (&["host", "a.example", "--yes", "please"][..], "don't know `--yes`"),
        ] {
            let said = read(&words(asked)).unwrap_err();
            assert!(said.contains(why), "{asked:?}: {said}");
        }
    }

    #[test]
    fn a_host_that_was_tried_is_laid_on_the_desk_once_and_not_where_it_is_fixed() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = scratch("tried");
        let desk = Desk::open(&dir).unwrap();
        let listed = Listed::asking(Allow::read(&words(&["known.example"])).unwrap());
        let said = Mutex::new(vec![]);
        let notice = |text: &str| said.lock().unwrap().push(text.to_string());
        let rules = Rules::read(&words(&["GET ruled.example/v1/*"])).unwrap();
        let ruled = |host: &str| rules.names().iter().any(|under| under == host);
        let for_good = Mutex::new(vec![]);
        let keep = |words: &[String]| {
            for_good.lock().unwrap().push(words.join(" "));
            Ok(())
        };
        let held = Held {
            desk: &desk,
            of_box: &dir,
            name: "a",
            command: "c0ffee00",
            listed: &listed,
            ruled: &ruled,
            rules: &rules,
            reads: true,
            has: &|_: Bound| None,
            raise: &|_: Bound, _: u64| Ok(()),
            offer: &|_: &str| None,
            give: &|_: &str| None,
            notice: &notice,
            keep: &keep,
            answers: &Answers::default(),
        };
        let lies_there = |n: u32| {
            let began = Instant::now();
            while waiting(&dir).iter().all(|asking| asking["n"] != n) {
                assert!(began.elapsed() < Duration::from_secs(10), "asking {n} never came");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        // Nothing is laid for what is fixed, and nothing is said: a host that is on the list, one under rules on
        // whatever port, this machine, what is no host, and anything once the command is over.
        for place in ["known.example", "ruled.example", "ruled.example:8443", "127.0.0.1:6379", "localhost", "-x.example"] {
            tried(&held, place, &|| true);
        }
        tried(&held, "late.example", &|| false);
        assert!(waiting(&dir).is_empty() && said.lock().unwrap().is_empty());

        // A host that is tried lies there once, however often it is tried, and nobody waits for it but this side.
        // Answered for good, it is on the list, and kept as the option a box is entered with.
        std::thread::scope(|all| {
            let first = all.spawn(|| tried(&held, "New.example:443", &|| true));
            lies_there(1);
            tried(&held, "new.example:443", &|| true);
            let there = waiting(&dir);
            assert_eq!(there.len(), 1);
            assert_eq!(told(&there[0]), "1  a way to new.example:443  (tried, and not asked for)");
            assert_eq!(answer(&dir, "a", 1, true, true), Ok("a way to new.example:443".to_string()));
            first.join().unwrap();
            assert_eq!(kept(&dir, 1, Duration::from_secs(5)), Ok(()));
        });
        assert!(listed.now().covers(&Allow::read(&words(&["new.example:443"])).unwrap()));
        assert_eq!(*for_good.lock().unwrap(), ["--allow new.example:443"]);
        let notice = "a: a command tried to reach new.example:443, which this box may not. `cardboard answer a 1 yes` opens";
        assert!(said.lock().unwrap()[0].starts_with(notice), "{:?}", said.lock().unwrap());

        // A host that comes under rules while it lies there is taken back: no yes opens it as a whole.
        std::thread::scope(|all| {
            let one = all.spawn(|| tried(&held, "later.example", &|| true));
            lies_there(2);
            rules.add(&Rules::read(&words(&["GET later.example/v1/*"])).unwrap());
            one.join().unwrap();
        });
        assert!(waiting(&dir).is_empty() && !listed.now().names("later.example"));
        assert!(answer(&dir, "a", 2, true, false).unwrap_err().contains("a is not asking 2, or no longer"));

        // A no leaves it closed, to a program that asks for it too, and it is not laid there again.
        std::thread::scope(|all| {
            let one = all.spawn(|| tried(&held, "no.example", &|| true));
            lies_there(3);
            assert_eq!(answer(&dir, "a", 3, false, false), Ok("a way to no.example".to_string()));
            one.join().unwrap();
        });
        let (code, text) = serve(&held, &words(&["host", "no.example"]), &|| true);
        assert!(code == 1 && text.contains("it was refused before"), "{text}");
        tried(&held, "no.example", &|| true);
        assert!(waiting(&dir).is_empty());

        // Twenty of them while one command runs, and no more: three were laid, so seventeen more lie there and the
        // next is not laid. When the command is over they are gone, and nobody answered.
        let over = AtomicBool::new(false);
        std::thread::scope(|all| {
            for n in 4..=20u32 {
                let (held, over) = (&held, &over);
                all.spawn(move || tried(held, &format!("h{n}.example"), &|| !over.load(Ordering::Relaxed)));
                lies_there(n);
            }
            tried(&held, "h21.example", &|| !over.load(Ordering::Relaxed));
            assert_eq!(waiting(&dir).len(), 17);
            over.store(true, Ordering::Relaxed);
        });
        assert!(waiting(&dir).is_empty());
        // The record has the two that were answered, as tried, and none of the others.
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let short: Vec<String> =
            lines.iter().map(|line| format!("{} {} {}", line["host"], line["answer"], line["tried"])).collect();
        assert_eq!(short, [r#""new.example:443" "yes" true"#, r#""no.example" "no" true"#, r#""no.example" "no" null"#]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_was_said_beforehand_is_the_answer_and_nobody_is_asked() {
        // What can't be meant is refused with what to write.
        for (text, why) in [
            ("perhaps host a.example", "write `yes host HOST`"),
            ("yes", "write `yes host HOST`"),
            ("yes host", "write `yes host HOST`"),
            ("yes host a.example b.example", "write `yes host HOST`"),
            ("yes host http://a.example/x", "takes the host alone"),
            ("yes host *:", "is not a host"),
            ("yes host *:0", "`0` is not a port"),
            ("yes host *x", "is not a host"),
            ("yes host 2130706433", "is not a host"),
            ("yes memory", "write `yes host HOST`"),
            ("yes memory much", "write `yes host HOST`"),
            ("no memory 512", "write `yes host HOST`"),
            ("no weather", "write `yes host HOST`"),
            ("yes request GET a.example/x", "given beforehand with --request"),
            ("yes value TOKEN", "a value with --secret"),
        ] {
            let e = Answers::read(&words(&[text])).unwrap_err();
            assert!(e.contains(why) && e.contains(text), "{text}: {e}");
        }
        // The first that names what is asked for holds, and what none names has no answer. A yes to a host is for
        // the ports it names, and a no to a host for every port of it.
        let wanted = |text: &[&str]| read(&words(text)).unwrap().wanted;
        let held_against = |answers: &[&str], asked: &[(&[&str], Option<bool>)]| {
            let read = Answers::read(&words(answers)).unwrap();
            for (asked, answer) in asked {
                assert_eq!(read.says(&wanted(asked)), *answer, "{asked:?} under {answers:?}");
            }
        };
        let (yes, no) = (Some(true), Some(false));
        held_against(
            &[
                "yes host *.example.com",
                "no host tracker.example.org",
                "yes memory 4096",
                "no processes",
                "yes host one.example:8443",
            ],
            &[
                (&["host", "api.example.com"], yes),
                (&["host", "API.Example.com."], yes),
                (&["host", "api.example.com:8443"], None),
                (&["host", "example.com"], None),
                (&["host", "tracker.example.org"], no),
                (&["host", "tracker.example.org:22"], no),
                (&["host", "one.example:8443"], yes),
                (&["host", "one.example"], None),
                (&["memory", "4096"], yes),
                (&["memory", "4097"], None),
                (&["processes", "300"], no),
                (&["request", "GET api.example.com/x"], None),
                (&["value", "TOKEN"], None),
            ],
        );
        // Every host is every name, on the ports that are named with it. An address is given only by an answer
        // that names it, and refused by one that refuses hosts.
        held_against(
            &["no host closed.example", "yes host 192.0.2.7:5432", "no host [2001:db8::1]", "yes host *", "no disk"],
            &[
                (&["host", "closed.example"], no),
                (&["host", "closed.example:22"], no),
                (&["host", "any.example"], yes),
                (&["host", "any.example:22"], None),
                (&["host", "192.0.2.7:5432"], yes),
                (&["host", "192.0.2.7"], None),
                (&["host", "192.0.2.8:5432"], None),
                (&["host", "[2001:db8:0:0:0:0:0:1]:22"], no),
                (&["host", "[2001:0DB8::2]"], None),
                (&["disk", "100"], no),
                (&["memory", "100"], None),
            ],
        );
        held_against(
            &["yes host *:22", "no host *.internal.example", "yes host *:*", "no"],
            &[
                (&["host", "git.example:22"], yes),
                (&["host", "db.internal.example:5432"], no),
                (&["host", "any.example:5432"], yes),
                (&["host", "192.0.2.7:22"], no),
                (&["request", "GET any.example/x"], no),
            ],
        );
        held_against(
            &["no host"],
            &[(&["host", "any.example:22"], no), (&["host", "192.0.2.7"], no), (&["memory", "1"], None)],
        );
        assert!(
            Answers::read(&[]).unwrap().is_empty() && Answers::default().says(&wanted(&["host", "a.example"])).is_none()
        );

        // In a box: the answer is acted on as a person's is, nothing is laid on the desk, and nobody is told.
        let answers = Answers::read(&words(&["no host closed.example", "yes host *", "no disk"])).unwrap();
        let dir = scratch("beforehand");
        let desk = Desk::open(&dir).unwrap();
        let listed = Listed::asking(Allow::default());
        let said = Mutex::new(vec![]);
        let notice = |text: &str| said.lock().unwrap().push(text.to_string());
        let rules = Rules::read(&words(&["GET ruled.example/v1/*"])).unwrap();
        let ruled = |host: &str| rules.names().iter().any(|under| under == host);
        let memory = Mutex::new(1024u64);
        let raise = |_: Bound, to: u64| {
            *memory.lock().unwrap() = to;
            Ok(())
        };
        let held = Held {
            desk: &desk,
            of_box: &dir,
            name: "a",
            command: "c0ffee00",
            listed: &listed,
            ruled: &ruled,
            rules: &rules,
            reads: true,
            has: &|_: Bound| Some(*memory.lock().unwrap()),
            raise: &raise,
            offer: &|_: &str| None,
            give: &|_: &str| None,
            notice: &notice,
            keep: &|_: &[String]| Ok(()),
            answers: &answers,
        };
        let ask = |text: &[&str]| serve(&held, &words(text), &|| true);
        let given = "given: open.example can be reached from this box for as long as its command runs";
        assert_eq!(ask(&["host", "open.example", "--why", "it is needed"]), (0, given.to_string()));
        let (code, text) = ask(&["host", "closed.example"]);
        assert!(code == 1 && text.contains("closed.example stays closed") && text.contains("said so beforehand"), "{text}");
        let (code, text) = ask(&["disk", "4096"]);
        assert!(code == 1 && text.contains("said so beforehand"), "{text}");
        // What is fixed is not given by any answer: this machine, and a host that is under rules.
        let (code, text) = ask(&["host", "127.0.0.1:6379"]);
        assert!(code == 1 && text.contains("a box does not ask for those"), "{text}");
        let (code, text) = ask(&["host", "ruled.example"]);
        assert!(code == 1 && text.contains("is not opened as a whole"), "{text}");
        // A host that is tried: open for the next try where a yes was said, and left alone where a no was. Should
        // one of them be laid on the desk all the same, it is not waited for long, and the desk shows it.
        let began = Instant::now();
        let briefly = || began.elapsed() < Duration::from_secs(2);
        for place in ["tried.example", "tried.example", "closed.example", "closed.example:8443", "ruled.example:8443"] {
            tried(&held, place, &briefly);
        }
        tried(&held, "localhost:8080", &briefly);
        let on = |place: &str| listed.now().covers(&Allow::read(&words(&[place])).unwrap());
        assert!(on("open.example") && on("tried.example") && !on("closed.example") && !on("closed.example:8443"));
        assert!(!on("ruled.example:8443") && !on("localhost:8080"));
        assert!(waiting(&dir).is_empty() && said.lock().unwrap().is_empty() && began.elapsed() < Duration::from_secs(2));
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let short: Vec<String> =
            lines.iter().map(|line| format!("{} {} {} {}", line["for"], line["answer"], line["by"], line["n"])).collect();
        let want = [
            r#""host" "yes" "beforehand" null"#,
            r#""host" "no" "beforehand" null"#,
            r#""disk" "no" "beforehand" null"#,
            r#""host" "no" "rule" null"#,
            r#""host" "no" "rule" null"#,
            r#""host" "yes" "beforehand" null"#,
        ];
        assert_eq!(short, want);
        assert_eq!((lines[0]["why"].as_str(), lines[5]["tried"].as_bool()), (Some("it is needed"), Some(true)));
        let told = record::told(&record::kept(&dir)[1]);
        assert!(told.ends_with("asked for a way to closed.example: refused, as was said beforehand"), "{told}");

        // No more than a hundred hosts are given to one command this way: two were, so ninety-eight more are.
        for n in 3..=GIVEN_MOST + 1 {
            let host = format!("h{n}.example");
            match n % 2 {
                0 => tried(&held, &host, &briefly),
                _ => _ = ask(&["host", &host]),
            }
        }
        assert!(on(&format!("h{GIVEN_MOST}.example")) && !on(&format!("h{}.example", GIVEN_MOST + 1)));
        let (code, text) = ask(&["host", "one-more.example"]);
        assert!(code == 1 && text.contains("was given 100 hosts by what was said beforehand"), "{text}");
        assert!(waiting(&dir).is_empty() && began.elapsed() < Duration::from_secs(2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_asking_waits_on_the_desk_for_a_yes_a_no_or_nobody() {
        let dir = scratch("desk");
        let desk = Desk::open(&dir).unwrap();
        let listed = Listed::asking(Allow::read(&words(&["known.example"])).unwrap());
        let said = Mutex::new(vec![]);
        let notice = |text: &str| said.lock().unwrap().push(text.to_string());
        // One host is under rules from the start. Which hosts are is asked of the rules as they are, as a box does.
        let rules = Rules::read(&words(&["GET ruled.example/v1/*"])).unwrap();
        let ruled = |host: &str| rules.names().iter().any(|under| under == host);
        // A box with 1024 MB of memory, and a limit on processes that nobody can read or raise.
        let memory = Mutex::new(1024u64);
        // 2048 MB of disk, which is raised as memory is, and no limit on processor time at all.
        let disk = Mutex::new(2048u64);
        let has = |of: Bound| match of {
            Bound::Memory => Some(*memory.lock().unwrap()),
            Bound::Disk => Some(*disk.lock().unwrap()),
            Bound::Cpus => Some(crate::sandbox::NO_LIMIT),
            Bound::Processes => None,
        };
        let raise = |of: Bound, to: u64| match of {
            Bound::Memory => {
                *memory.lock().unwrap() = to;
                Ok(())
            }
            Bound::Processes => Err("pids.max: no such file".to_string()),
            Bound::Disk => {
                *disk.lock().unwrap() = to;
                Ok(())
            }
            Bound::Cpus => Err("nothing to raise".to_string()),
        };
        // One value that was offered, for one host, and one that is put in from the start.
        let put_in = Mutex::new(false);
        let offer = |name: &str| match name {
            "TOKEN" => Some((vec!["api.example.com".to_string()], *put_in.lock().unwrap())),
            "FROM_THE_START" => Some((vec!["other.example".to_string()], true)),
            _ => None,
        };
        let give = |name: &str| {
            *put_in.lock().unwrap() = name == "TOKEN";
            (name == "TOKEN").then(|| Allow::read(&words(&["api.example.com"])).unwrap())
        };
        let held = Held {
            desk: &desk,
            of_box: &dir,
            name: "a",
            command: "c0ffee00",
            listed: &listed,
            ruled: &ruled,
            rules: &rules,
            reads: true,
            has: &has,
            raise: &raise,
            offer: &offer,
            give: &give,
            notice: &notice,
            keep: &|_: &[String]| Ok(()),
            answers: &Answers::default(),
        };
        let ask = |text: &[&str]| serve(&held, &words(text), &|| true);
        // What it has already, what is under rules, and what is not understood: nobody is asked.
        assert_eq!(ask(&["host", "known.example"]), (0, "known.example is on this box's list already".to_string()));
        assert_eq!(ask(&["memory", "512"]), (0, "this box has 1024 MB of memory already".to_string()));
        assert_eq!(ask(&["host", "ruled.example:443"]).0, 1);
        assert_eq!(ask(&["host"]).0, 4);
        // Nor is anybody asked for this machine itself, by whatever it is written as.
        for own in ["localhost:6379", "127.0.0.1", "169.254.169.254", "[::1]:8080"] {
            let (code, text) = ask(&["host", own]);
            assert!(code == 1 && text.contains("a box does not ask for those"), "{own}: {text}");
        }
        assert!(said.lock().unwrap().is_empty() && waiting(&dir).is_empty());

        // An asking is answered from another thread, as `cardboard answer` does from another program.
        let answers = |n: u32, yes: bool| {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let began = Instant::now();
                while waiting(&dir).iter().all(|asking| asking["n"] != n) {
                    assert!(began.elapsed() < Duration::from_secs(10), "asking {n} never came");
                    std::thread::sleep(Duration::from_millis(5));
                }
                let asking = waiting(&dir).into_iter().find(|asking| asking["n"] == n).unwrap();
                (told(&asking), answer(&dir, "a", n, yes, false))
            })
        };
        let answerer = answers(1, true);
        let (code, text) = ask(&["host", "new.example", "--why", "for the \u{1b}[2Jtest"]);
        let given = "given: new.example can be reached from this box for as long as its command runs";
        assert_eq!((code, text.as_str()), (0, given));
        let (shown, answered) = answerer.join().unwrap();
        assert_eq!(shown, "1  a way to new.example  (in the box's own words: for the \\u{1b}[2Jtest)");
        assert_eq!(answered, Ok("a way to new.example".to_string()));
        assert!(listed.now().covers(&Allow::read(&words(&["new.example"])).unwrap()));
        let notice = "a: a command asks for a way to new.example (in the box's own words: for the \\u{1b}[2Jtest). \
                      `cardboard answer a 1 yes` gives it that";
        assert!(said.lock().unwrap()[0].starts_with(notice), "{:?}", said.lock().unwrap());
        // It is gone from the desk, and can't be answered a second time.
        assert!(waiting(&dir).is_empty());
        assert!(answer(&dir, "a", 1, false, false).unwrap_err().contains("a is not asking 1, or no longer"));

        // A no, twice: the third time nobody is asked.
        for n in [2, 3] {
            let answerer = answers(n, false);
            let refused = "refused: other.example:8080 stays closed to this box";
            assert_eq!(ask(&["host", "other.example:8080"]), (1, refused.to_string()));
            answerer.join().unwrap().1.unwrap();
        }
        let (code, text) = ask(&["host", "other.example:8080"]);
        assert!(code == 1 && text.contains("nobody was asked again"), "{text}");
        assert!(!listed.now().covers(&Allow::read(&words(&["other.example:8080"])).unwrap()));
        // Nobody answers in the time the program gave, and nobody waits any more: both are a no that says so.
        let began = Instant::now();
        assert_eq!(ask(&["host", "slow.example", "--wait", "1"]).0, 2);
        assert!(began.elapsed() >= Duration::from_secs(1) && waiting(&dir).is_empty());
        assert_eq!(serve(&held, &words(&["host", "left.example"]), &|| false).0, 2);

        // More memory: shown with what the box has, raised on a yes, and what it has is what it asks from then on.
        let answerer = answers(6, true);
        let given = "given: this box has 4096 MB of memory for as long as its command runs";
        assert_eq!(ask(&["memory", "4096", "--why", "the linker"]), (0, given.to_string()));
        let (shown, answered) = answerer.join().unwrap();
        assert_eq!(shown, "6  4096 MB of memory, where it has 1024 MB of memory  (in the box's own words: the linker)");
        assert_eq!((answered, *memory.lock().unwrap()), (Ok("4096 MB of memory".to_string()), 4096));
        assert_eq!(ask(&["memory", "2048"]).1, "this box has 4096 MB of memory already");
        // A yes that can't be done is said as what it is, and a no leaves the box as it was.
        let answerer = answers(7, true);
        let (code, text) = ask(&["processes", "512"]);
        assert!(code == 2 && text.starts_with("the answer was yes, and it could not be done, so this box stays as it is"));
        answerer.join().unwrap().1.unwrap();
        let answerer = answers(8, false);
        assert_eq!(ask(&["memory", "8192"]), (1, "refused: this box stays at 4096 MB of memory".to_string()));
        answerer.join().unwrap().1.unwrap();

        // All of it is in the record, with who decided, and nothing that was not understood.
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let short: Vec<String> = lines
            .iter()
            .map(|line| {
                let what = line["host"]
                    .as_str()
                    .map_or(format!("{} {}", line["for"].as_str().unwrap(), line["amount"]), String::from);
                format!("{what} {} {}", line["answer"].as_str().unwrap(), line["by"].as_str().unwrap())
            })
            .collect();
        let want = [
            "ruled.example:443 no rule",
            "localhost:6379 no rule",
            "127.0.0.1 no rule",
            "169.254.169.254 no rule",
            "[::1]:8080 no rule",
            "new.example yes answer",
            "other.example:8080 no answer",
            "other.example:8080 no answer",
            "other.example:8080 no rule",
            "slow.example none nobody",
            "left.example none nobody",
            "memory 4096 yes answer",
            "processes 512 yes answer",
            "memory 8192 no answer",
        ];
        assert_eq!(short, want);
        assert!(lines.iter().all(|line| line["what"] == "asked" && line["id"] == "c0ffee00"));
        assert_eq!((lines[5]["n"].as_u64(), lines[5]["why"].as_str()), (Some(1), Some("for the \u{1b}[2Jtest")));
        assert_eq!((lines[11]["has"].as_u64(), lines[12]["problem"].as_str()), (Some(1024), Some("pids.max: no such file")));
        // The use of a value: by its name alone, shown with the hosts it was offered for. A yes gives its use and
        // opens its hosts. A value that was not offered is asked of nobody, whatever a box calls it.
        let answerer = answers(9, true);
        let (code, text) = ask(&["value", "TOKEN", "--why", "to open the pull request"]);
        assert!(code == 0 && text.starts_with("given: TOKEN is put into this box's requests to api.example.com"), "{text}");
        let (shown, answered) = answerer.join().unwrap();
        assert_eq!(
            shown,
            "9  the use of TOKEN on the way to api.example.com  (in the box's own words: to open the pull request)"
        );
        assert_eq!(answered, Ok("the use of TOKEN on the way to api.example.com".to_string()));
        assert!(*put_in.lock().unwrap() && listed.now().covers(&Allow::read(&words(&["api.example.com"])).unwrap()));
        assert_eq!(ask(&["value", "TOKEN"]), (0, "TOKEN is put into this box's requests already".to_string()));
        assert_eq!(ask(&["value", "FROM_THE_START"]).0, 0);
        let (code, text) = ask(&["value", "AWS_SECRET_ACCESS_KEY"]);
        assert!(code == 1 && text.contains("is no value this box may ask for the use of"), "{text}");
        assert_eq!(ask(&["value", "not a name"]).0, 4);
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let last = &lines[lines.len() - 2..];
        assert_eq!(
            (last[0]["value"].as_str(), last[0]["answer"].as_str(), &last[0]["hosts"]),
            (Some("TOKEN"), Some("yes"), &json!(["api.example.com"]))
        );
        assert_eq!((last[1]["value"].as_str(), last[1]["by"].as_str()), (Some("AWS_SECRET_ACCESS_KEY"), Some("rule")));
        // More disk is asked for as more memory is, beside what the box has. Where no limit was set there is none
        // to raise, and nobody is asked.
        let answerer = answers(10, true);
        let (code, text) = ask(&["disk", "8192"]);
        assert_eq!((code, text.as_str()), (0, "given: this box has 8192 MB of disk for as long as its command runs"));
        assert_eq!(answerer.join().unwrap().0, "10  8192 MB of disk, where it has 2048 MB of disk");
        assert_eq!(ask(&["disk", "4096"]), (0, "this box has 8192 MB of disk already".to_string()));
        assert_eq!(ask(&["cpus", "8"]), (0, "this box has no limit on its processor time".to_string()));
        // One kind of request to a host: shown as it is written. A yes adds the rule and opens the host for that
        // alone, on a host that had no rule as on one that had.
        let one = |text: &str| Rules::read(&words(&[text])).unwrap();
        let answerer = answers(11, true);
        let (code, text) = ask(&["request", "GET api.new.example/v1/*", "--why", "to list them"]);
        let given = "given: GET api.new.example/v1/* may be made for as long as its command runs. Any other request to \
                     api.new.example:443 is answered with 403";
        assert_eq!((code, text.as_str()), (0, given));
        let (shown, answered) = answerer.join().unwrap();
        assert_eq!(shown, "11  the request GET api.new.example/v1/*  (in the box's own words: to list them)");
        assert_eq!(answered, Ok("the request GET api.new.example/v1/*".to_string()));
        assert!(rules.has(&one("GET api.new.example/v1/*")) && listed.now().covers(&one("* api.new.example/").hosts()));
        assert_eq!(
            ask(&["request", "GET api.new.example/v1/*"]),
            (0, "GET api.new.example/v1/* may be made already".to_string())
        );
        // Written as two words, and refused: nothing is added.
        let answerer = answers(12, false);
        let refused = (1, "refused: POST api.new.example/v1/items is answered with 403 as before".to_string());
        assert_eq!(ask(&["request", "post", "api.new.example/v1/items"]), refused);
        assert_eq!(answerer.join().unwrap().1, Ok("the request POST api.new.example/v1/items".to_string()));
        assert!(!rules.has(&one("POST api.new.example/v1/items")) && rules.count() == 2);
        let answerer = answers(13, true);
        assert_eq!(ask(&["request", "POST ruled.example/v1/items"]).0, 0);
        assert!(answerer.join().unwrap().1.is_ok() && rules.has(&one("POST ruled.example/v1/items")));
        // A host that is open as a whole is left so, and nobody is asked: a rule would close it to everything else.
        let (code, text) = ask(&["request", "GET known.example/v1/*"]);
        assert!(code == 0 && text.starts_with("known.example:443 is open to this box for every request"), "{text}");
        assert!(!rules.names().contains(&"known.example".to_string()));
        // Nor is a rule made for a host that is open on another port, which the rule would close: nobody is asked.
        listed.add(&Allow::read(&words(&["half.example:8443"])).unwrap());
        let (code, text) = ask(&["request", "GET half.example/v1/*"]);
        assert!(code == 1 && text.contains("half.example is open to this box on another port"), "{text}");
        assert!(!rules.names().contains(&"half.example".to_string()));
        assert!(
            ask(&["request", "GET half.example:8443/v1/*"]).1.starts_with("half.example:8443 is open to this box for every")
        );
        // This machine is not asked for by way of a request either, and where requests can't be read none is given.
        let (code, text) = ask(&["request", "GET 127.0.0.1:8080/admin"]);
        assert!(code == 1 && text.contains("a box does not ask for those"), "{text}");
        let blind = Held { reads: false, ..held };
        let (code, text) = serve(&blind, &words(&["request", "GET other.example/v1/*"]), &|| true);
        assert!(code == 1 && text.contains("no request of this box can be read on its way"), "{text}");
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let short = |line: &Value| format!("{} {} {}", line["request"].as_str().unwrap_or("-"), line["answer"], line["by"]);
        let last: Vec<String> = lines[lines.len() - 6..].iter().map(short).collect();
        let want = [
            "GET api.new.example/v1/* \"yes\" \"answer\"",
            "POST api.new.example/v1/items \"no\" \"answer\"",
            "POST ruled.example/v1/items \"yes\" \"answer\"",
            "GET half.example/v1/* \"no\" \"rule\"",
            "GET 127.0.0.1:8080/admin \"no\" \"rule\"",
            "GET other.example/v1/* \"no\" \"rule\"",
        ];
        assert_eq!(last, want);
        // A request that was refused twice is not asked about a third time, however it is written the third time.
        for n in [14, 15] {
            let answerer = answers(n, false);
            assert_eq!(ask(&["request", "DELETE twice.example/v1/items"]).0, 1);
            assert!(answerer.join().unwrap().1.is_ok());
        }
        let (code, text) = ask(&["request", "DELETE,DELETE twice.example/v1/items*"]);
        assert!(code == 1 && text.contains("it was refused before"), "{text}");
        // The next command of the box goes on counting where this one stopped: a number is one asking's.
        let desk = Desk::open(&dir).unwrap();
        let held = Held { desk: &desk, ..held };
        let answerer = answers(16, true);
        assert_eq!(serve(&held, &words(&["host", "later.example"]), &|| true).0, 0);
        assert_eq!(answerer.join().unwrap().1, Ok("a way to later.example".to_string()));
        fs::remove_dir_all(dir).unwrap();
    }
}

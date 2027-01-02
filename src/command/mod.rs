//! The commands: each takes the words that were typed after its name and says with which exit code the program ends.

mod audit;
mod completions;
mod doctor;
mod entering;
mod images;
mod lists;
mod making;
mod marks;
mod race;
mod requests;
mod started;
mod usage;
mod vm;
mod work;

use self::entering::*;
use self::making::NOT_UNPACKED;
use self::usage::{does_not_know, how, odd_word, put_dashes, write_it_as};
use self::work::{Also, Unpacked, mark_number, unpacked};
use cardboard::sandbox::secret::{Rules, Secrets};
use cardboard::sandbox::{self, Allow, Limits};
use cardboard::{agents, boxes, image, near, renamed};
use std::io::Write as _;
use std::path::Path;

/// A line to standard output, for a caller that may have closed it.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// The same, and whether it was taken.
fn says(line: &str) -> bool {
    let mut out = std::io::stdout();
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// Whether somebody may still read what goes to standard output: a pipe or a socket whose other end is closed says so.
fn heard() -> bool {
    let mut out = [libc::pollfd { fd: 1, events: 0, revents: 0 }];
    // SAFETY: the one entry is this function's own.
    unsafe { libc::poll(out.as_mut_ptr(), 1, 0) };
    out[0].revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP) == 0
}

/// One line for a program that reads what this one lists: an object as JSON, without what has nothing in it.
fn told(line: serde_json::Value) -> String {
    cardboard::record::line(line)
}

/// The words without `--json`, and whether it was among them: a list is then written for a program to read, one
/// object in a line.
fn for_a_program(words: &[String]) -> (Vec<String>, bool) {
    let rest: Vec<String> = words.iter().filter(|word| *word != "--json").cloned().collect();
    let asked = rest.len() != words.len();
    (rest, asked)
}

/// The value that follows an option.
fn value<'a>(words: &mut impl Iterator<Item = &'a String>, option: &str) -> Result<&'a String, String> {
    words.next().ok_or(format!("{option} needs a value"))
}

/// Whether a command that takes `--json` and nothing else was given it.
fn json_alone(verb: &str, words: &[String]) -> Result<bool, String> {
    match words {
        [] => Ok(false),
        [word] if word == "--json" => Ok(true),
        _ => Err(write_it_as(verb)),
    }
}

/// Says what went wrong, with nothing in it that a terminal acts on: a box chooses the names of its files.
pub fn wrong(why: &str) {
    let lines: Vec<String> = why.lines().map(cardboard::record::safe).collect();
    eprintln!("cardboard: {}", lines.join("\n"));
}

/// `cardboard help`: all of the usage text, or what it says of one command.
fn help(words: &[String]) -> Result<i32, String> {
    let said = match words {
        [] => usage::USAGE.to_string(),
        [verb, ..] => usage::usage_of(renamed::command(verb)).ok_or_else(|| unknown(verb))?,
    };
    say(said.trim_end());
    Ok(0)
}

/// What other programs call what a command here does.
const ELSEWHERE: [(&str, &[&str]); 17] = [
    ("list", &["ps", "ls"]),
    ("exec", &["enter", "attach"]),
    ("open", &["shell", "ssh", "sh", "bash"]),
    ("create", &["new", "up", "init", "build"]),
    ("rm", &["remove", "delete", "destroy", "down"]),
    ("stop", &["kill", "end"]),
    ("logs", &["output"]),
    ("tape", &["seal", "commit", "snapshot", "checkpoint", "save"]),
    ("restore", &["rollback", "reset", "undo"]),
    ("fork", &["clone", "branch", "copy", "cp"]),
    ("unpack", &["apply", "merge", "export"]),
    ("usage", &["stats", "top"]),
    ("disk", &["df", "du"]),
    ("doctor", &["info", "check"]),
    ("image pull", &["pull", "fetch"]),
    ("image ship", &["push", "ship"]),
    ("image list", &["images"]),
];

/// What is said of a word that is no command.
fn unknown(verb: &str) -> String {
    if let Some(two) = renamed::two_now(verb) {
        return two.into();
    }
    let elsewhere = ELSEWHERE.iter().find(|(_, others)| others.contains(&verb)).map(|(ours, _)| *ours);
    match elsewhere.or_else(|| near::of(verb, usage::commands())) {
        Some(meant) => format!(
            "`{verb}` is not something cardboard does; did you mean `cardboard {meant}`? `cardboard help` says all it does"
        ),
        None => format!("`{verb}` is not something cardboard does; `cardboard help` says what is"),
    }
}

/// The words of a command with each option apart from its value, where the two were written as one: `--memory=2048`.
fn apart(words: &[String]) -> Vec<String> {
    let own = words.iter().position(|word| word == "--").unwrap_or(words.len());
    let mut all: Vec<String> = vec![];
    let mut is_a_value = false;
    for word in &words[..own] {
        let pair = word.split_once('=').filter(|(option, _)| option.starts_with("--") && usage::takes_a_value(option));
        match pair.filter(|_| !is_a_value) {
            Some((option, value)) => all.extend([option.to_string(), value.to_string()]),
            None => all.push(word.clone()),
        }
        is_a_value = !is_a_value && word != "--check" && usage::takes_a_value(word);
    }
    all.extend_from_slice(&words[own..]);
    all
}

/// Does what the words say, and hands back the exit code of the program.
pub fn run(words: &[String]) -> Result<i32, String> {
    let (words, said) = renamed::words(words);
    if let Some(said) = said.filter(|_| !sandbox::Cgroups::started_again()) {
        eprintln!("cardboard: {said}");
    }
    let Some((verb, rest)) = words.split_first() else {
        eprint!("{}", usage::SHORT);
        return Ok(4);
    };
    let of_the_program = rest.iter().take_while(|word| *word != "--");
    if of_the_program.into_iter().any(|word| word == "--help" || word == "-h")
        && let Some(said) = usage::usage_of(renamed::command(verb))
    {
        say(said.trim_end());
        return Ok(0);
    }
    let rest = &match verb.as_str() {
        "tape" | "ask" => rest.to_vec(),
        _ => apart(rest),
    }[..];
    match verb.as_str() {
        "image" => images::images(rest),
        "cache" => images::caches(rest),
        "create" => making::create(rest),
        "run" => making::once(rest),
        "open" => open(rest),
        "exec" => exec(rest),
        "config" => config(rest),
        "start" => started::start(rest),
        "logs" => started::logs(rest),
        "stop" => started::stop(rest),
        "port" => started::port(rest),
        "tape" => marks::tape(rest),
        "fork" => marks::fork(rest),
        "restore" => marks::restore(rest),
        "prune" => marks::prune(rest),
        "history" => marks::history(rest),
        "race" => race::race(rest),
        "status" => work::status(rest),
        "diff" => work::diff(rest),
        "unpack" => work::unpack(rest),
        "ask" => Ok(sandbox::inside::asks(rest)),
        "requests" => requests::requests(rest),
        "approve" => requests::approve(rest),
        "deny" => requests::deny(rest),
        "audit" => audit::audit(rest),
        "list" => lists::list(rest),
        "usage" => lists::usage(rest),
        "disk" => lists::disk(rest),
        "rm" => lists::rm(rest),
        "doctor" => doctor::doctor(rest),
        "vm" => vm::vm(rest),
        "completions" => completions::completions(rest),
        "mcp" if rest.is_empty() => Ok(cardboard::mcp::serve()),
        "mcp" => Err(write_it_as("mcp")),
        "help" | "--help" | "-h" => help(rest),
        "--version" | "-V" | "version" => {
            say(&format!("cardboard {}", env!("CARGO_PKG_VERSION")));
            Ok(0)
        }
        _ => Err(unknown(verb)),
    }
}

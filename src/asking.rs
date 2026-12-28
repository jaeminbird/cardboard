//! Asking from inside: a command in a box asks for something the box was not given, and whoever started the box
//! says yes or no out here. What is asked for is written down in the box's folder, where `cardboard asked` lists
//! it and `cardboard answer` answers it, a person and a program alike. The command waits meanwhile. No answer is
//! a no.
//!
//! The box says why it asks. What it asks for is written here as this side reads it, and that is what is shown and
//! what is given: one host by its name or address, on the ports of the web or on one port. A yes adds the host to
//! the list of the command that runs, and to nothing that lasts longer. The gate is never taken away.

use crate::sandbox::{Allow, Listed};
use crate::{record, store};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an asking waits for its answer when the program that asks names no time, and the longest it may name.
const WAIT: u64 = 300;
const LONGEST: u64 = 600;

/// After so many askings in one command, every further one is refused without anyone being asked, and so is a host
/// that was refused this often: a box is not to wear out whoever answers.
const MOST: u32 = 50;
const REFUSED_ENOUGH: u32 = 2;

/// What the box is to write.
const HOW: &str = "cardboard ask host HOST[:PORT] [--why WORDS] [--wait SECONDS]";

/// What a program in a box asked for, as this side reads it.
#[derive(Debug, PartialEq, Eq)]
pub struct Asking {
    /// The host as it is shown and given: `api.example.com`, `example.org:8080`.
    pub host: String,
    pub list: Allow,
    /// Why, in the box's own words. They decide nothing.
    pub why: Option<String>,
    pub wait: Duration,
}

/// Reads the words that came from the box, which are the ones after `cardboard ask`.
pub fn read(words: &[String]) -> Result<Asking, String> {
    let [kind, host, rest @ ..] = words else { return Err(format!("say what is asked for: {HOW}")) };
    if kind != "host" {
        return Err(format!("`{kind}` can't be asked for; a host can: {HOW}"));
    }
    let list = Allow::read(std::slice::from_ref(host))?;
    if !list.one_place() {
        return Err(format!(
            "`{host}` is more than one place; ask for one host by its name, with its port where that is not 80 and 443"
        ));
    }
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
    Ok(Asking { host: list.written().join(","), list, why, wait: Duration::from_secs(wait) })
}

/// Where the askings of one command wait for their answers: a folder of the box out here, with a file for each.
pub struct Desk {
    dir: PathBuf,
    /// How many were put here, and how often each host was refused.
    counted: Mutex<(u32, BTreeMap<String, u32>)>,
}

/// How an asking ended.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Answer {
    Yes,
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
        Ok(Desk { dir, counted: Mutex::default() })
    }

    /// Lays an asking on the desk and waits for its answer for as long as `waits` says somebody does, and no longer
    /// than the asking's own time. Gives the number it had there.
    fn put(&self, n: u32, command: &str, asking: &Asking, waits: &dyn Fn() -> bool) -> Result<Answer, String> {
        let file = |ending: &str| self.dir.join(format!("{n}.{ending}"));
        let line = json!({"n": n, "at": store::moment(), "command": command, "for": "host", "host": asking.host, "why": asking.why});
        let during = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        // Under another name first: an asking that is half written is not one that can be answered.
        fs::write(file("new"), line.to_string()).and_then(|()| fs::rename(file("new"), file("json"))).map_err(during)?;
        let until = Instant::now() + asking.wait;
        let answered = || match (file("yes").exists(), file("no").exists()) {
            (true, _) => Some(Answer::Yes),
            (_, true) => Some(Answer::No),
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
        for ending in ["yes", "no", "gone"] {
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

/// One asking as a person reads it. The words the box gave are shown as its own, and move no terminal.
pub fn told(asking: &Value) -> String {
    let why = asking["why"].as_str().map_or(String::new(), |why| format!("  (in the box's own words: {why})"));
    record::safe(&format!("{}  a way to {}{why}", asking["n"].as_u64().unwrap_or(0), asking["host"].as_str().unwrap_or("?")))
}

/// Answers the asking that has this number. Gives the host it was for.
pub fn answer(of_box: &Path, name: &str, n: u32, yes: bool) -> Result<String, String> {
    let (asked, answered) =
        (desk(of_box).join(format!("{n}.json")), desk(of_box).join(format!("{n}.{}", if yes { "yes" } else { "no" })));
    let gone = format!("{name} is not asking {n}, or no longer; `cardboard asked {name}` lists what it asks for");
    let asking: Value = fs::read(&asked).ok().and_then(|text| serde_json::from_slice(&text).ok()).ok_or(gone.clone())?;
    // The asking's own file becomes the answer, so that it is answered once, and not at all once it is withdrawn.
    fs::rename(&asked, &answered).map_err(|_| gone)?;
    Ok(asking["host"].as_str().unwrap_or("what it asked for").to_string())
}

/// What an asking needs of the command it came from.
pub struct Held<'a> {
    pub desk: &'a Desk,
    /// The box's folder and its name.
    pub of_box: &'a Path,
    pub name: &'a str,
    /// The command, as the record names it.
    pub command: &'a str,
    /// The list the command's connections are held against. A yes adds to it.
    pub listed: &'a Listed,
    /// Whether a host is one whose requests are under rules, which an asking does not change.
    pub ruled: &'a (dyn Fn(&str) -> bool + Sync),
    /// Tells whoever started the box that something is asked. Without one, nothing is said.
    pub notice: &'a (dyn Fn(&str) + Sync),
}

/// Answers one question from the box: reads it, holds it against what is fixed, lays it on the desk, waits, and
/// acts on the answer. Gives the exit code for the program that asked and what to tell it. Every asking that was
/// understood is written into the box's record with how it ended and who decided.
pub fn serve(held: &Held, words: &[String], waits: &dyn Fn() -> bool) -> (i32, String) {
    let asking = match read(words) {
        Ok(asking) => asking,
        Err(how) => return (4, format!("cardboard ask: {how}")),
    };
    let host = &asking.host;
    if held.listed.now().covers(&asking.list) {
        return (0, format!("{host} is on this box's list already"));
    }
    let kept = |n: Option<u32>, answer: &str, by: &str, seconds: Option<f64>| {
        let line = json!({"id": held.command, "n": n, "for": "host", "host": host, "why": asking.why, "answer": answer, "by": by, "seconds": seconds});
        if let Err(e) = record::note(held.of_box, "asked", line) {
            eprintln!("{}: this could not be written into its record: {e}", held.name);
        }
    };
    // What is fixed outranks any answer, and is not asked about.
    let name_alone = host.rsplit_once(':').map_or(host.as_str(), |(name, _)| name);
    if (held.ruled)(name_alone) {
        kept(None, "no", "rule", None);
        return (
            1,
            format!(
                "refused: requests to {name_alone} are held against --request, and asking does not change which may be made"
            ),
        );
    }
    let n = {
        let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
        if counted.0 >= MOST || counted.1.get(host).is_some_and(|refused| *refused >= REFUSED_ENOUGH) {
            drop(counted);
            kept(None, "no", "rule", None);
            return (
                1,
                format!("refused: {host} was refused before, or this command has asked too often; nobody was asked again"),
            );
        }
        counted.0 += 1;
        counted.0
    };
    let why = asking.why.as_ref().map_or(String::new(), |why| format!(" (in the box's own words: {why})"));
    (held.notice)(&record::safe(&format!(
        "{name}: a command asks for a way to {host}{why}. `cardboard answer {name} {n} yes` gives it one for as long as \
         that command runs, and `cardboard answer {name} {n} no` refuses",
        name = held.name
    )));
    let began = Instant::now();
    let answer = match held.desk.put(n, held.command, &asking, waits) {
        Ok(answer) => answer,
        Err(e) => return (2, format!("cardboard ask: the asking could not be written down, so nobody was asked: {e}")),
    };
    let seconds = Some((began.elapsed().as_secs_f64() * 1000.0).round() / 1000.0);
    match answer {
        Answer::Yes => {
            held.listed.add(&asking.list);
            kept(Some(n), "yes", "answer", seconds);
            (0, format!("given: {host} can be reached from this box for as long as its command runs"))
        }
        Answer::No => {
            let mut counted = held.desk.counted.lock().unwrap_or_else(|e| e.into_inner());
            *counted.1.entry(host.clone()).or_default() += 1;
            drop(counted);
            kept(Some(n), "no", "answer", seconds);
            (1, format!("refused: {host} stays closed to this box"))
        }
        Answer::Nobody => {
            kept(Some(n), "none", "nobody", seconds);
            (
                2,
                format!(
                    "no answer came, so {host} stays closed to this box. Whoever started the box answers, with `cardboard answer`"
                ),
            )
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
    fn what_a_box_asks_for_is_read_as_one_place_and_its_words_decide_nothing() {
        let asking = read(&words(&["host", "API.example.com", "--why", "to fetch the schema", "--wait", "5"])).unwrap();
        assert_eq!((asking.host.as_str(), asking.why.as_deref()), ("api.example.com", Some("to fetch the schema")));
        assert_eq!(asking.wait, Duration::from_secs(5));
        let covers = |place: &str| asking.list.covers(&Allow::read(&words(&[place])).unwrap());
        assert!(covers("api.example.com:443") && covers("api.example.com:80") && !covers("api.example.com:22"));
        assert_eq!(read(&words(&["host", "example.org:8080"])).unwrap().host, "example.org:8080");
        assert_eq!(read(&words(&["host", "example.org"])).unwrap().wait, Duration::from_secs(WAIT));
        // No more of its reason is kept than a line holds, and a reason of nothing is none.
        let long = "x".repeat(500);
        assert_eq!(read(&words(&["host", "a.example", "--why", &long])).unwrap().why.unwrap().len(), 200);
        assert_eq!(read(&words(&["host", "a.example", "--why", "  "])).unwrap().why, None);
        for (asked, why) in [
            (&[][..], "say what is asked for"),
            (&["host"][..], "say what is asked for"),
            (&["memory", "4096"][..], "`memory` can't be asked for; a host can"),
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
    fn an_asking_waits_on_the_desk_for_a_yes_a_no_or_nobody() {
        let dir = scratch("desk");
        let desk = Desk::open(&dir).unwrap();
        let listed = Listed::asking(Allow::read(&words(&["known.example"])).unwrap());
        let said = Mutex::new(vec![]);
        let notice = |text: &str| said.lock().unwrap().push(text.to_string());
        let ruled = |host: &str| host == "ruled.example";
        let held = Held {
            desk: &desk,
            of_box: &dir,
            name: "a",
            command: "c0ffee00",
            listed: &listed,
            ruled: &ruled,
            notice: &notice,
        };
        let ask = |text: &[&str]| serve(&held, &words(text), &|| true);
        // What is on the list already, what is under rules, and what is not understood: nobody is asked.
        assert_eq!(ask(&["host", "known.example"]), (0, "known.example is on this box's list already".to_string()));
        assert_eq!(ask(&["host", "ruled.example:443"]).0, 1);
        assert_eq!(ask(&["host"]).0, 4);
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
                (told(&asking), answer(&dir, "a", n, yes))
            })
        };
        let answerer = answers(1, true);
        let (code, text) = ask(&["host", "new.example", "--why", "for the \u{1b}[2Jtest"]);
        assert_eq!(
            (code, text.as_str()),
            (0, "given: new.example can be reached from this box for as long as its command runs")
        );
        let (shown, answered) = answerer.join().unwrap();
        assert_eq!(shown, "1  a way to new.example  (in the box's own words: for the \\u{1b}[2Jtest)");
        assert_eq!(answered, Ok("new.example".to_string()));
        assert!(listed.now().covers(&Allow::read(&words(&["new.example"])).unwrap()));
        assert!(said.lock().unwrap()[0].starts_with("a: a command asks for a way to new.example (in the box's own words: for the \\u{1b}[2Jtest). `cardboard answer a 1 yes`"));
        // It is gone from the desk, and can't be answered a second time.
        assert!(waiting(&dir).is_empty());
        assert!(answer(&dir, "a", 1, false).unwrap_err().contains("a is not asking 1, or no longer"));

        // A no, twice: the third time nobody is asked.
        for n in [2, 3] {
            let answerer = answers(n, false);
            assert_eq!(
                ask(&["host", "other.example:8080"]),
                (1, "refused: other.example:8080 stays closed to this box".to_string())
            );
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

        // All of it is in the record, with who decided, and nothing that was not understood.
        let lines: Vec<Value> = record::kept(&dir).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
        let short: Vec<String> = lines
            .iter()
            .map(|line| {
                format!(
                    "{} {} {}",
                    line["host"].as_str().unwrap(),
                    line["answer"].as_str().unwrap(),
                    line["by"].as_str().unwrap()
                )
            })
            .collect();
        let want = [
            "ruled.example:443 no rule",
            "new.example yes answer",
            "other.example:8080 no answer",
            "other.example:8080 no answer",
            "other.example:8080 no rule",
            "slow.example none nobody",
            "left.example none nobody",
        ];
        assert_eq!(short, want);
        assert!(lines.iter().all(|line| line["what"] == "asked" && line["id"] == "c0ffee00" && line["for"] == "host"));
        assert_eq!((lines[1]["n"].as_u64(), lines[1]["why"].as_str()), (Some(1), Some("for the \u{1b}[2Jtest")));
        fs::remove_dir_all(dir).unwrap();
    }
}

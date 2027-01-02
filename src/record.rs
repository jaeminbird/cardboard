//! One record of what a box did: a file of lines in the box's folder out here, where nothing that runs in the box
//! can reach it.

use crate::store;
use serde::Serialize;
use serde_json::{Map, Value};
use std::fs;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};

/// The file in a box's folder.
const FILE: &str = "record.jsonl";

/// No more paths than this are named in one line.
const NAMED: usize = 200;

/// A box's record, open for more lines.
pub struct Record {
    kept: fs::File,
    file: PathBuf,
}

impl Record {
    /// The record of the box whose folder this is.
    pub fn open(dir: &Path) -> Result<Record, String> {
        let file = dir.join(FILE);
        let kept = fs::OpenOptions::new().create(true).read(true).append(true).open(&file);
        Ok(Record { kept: kept.map_err(|e| format!("{}: {e}", file.display()))?, file })
    }

    /// Adds one line: when it happened, what it was, what there is to say of it, and the checksum of what came before.
    pub fn note(&mut self, what: &str, more: Value) -> Result<(), String> {
        let during = |e: std::io::Error| format!("{}: {e}", self.file.display());
        let _alone = Alone::on(&self.kept).map_err(during)?;
        let long = self.kept.metadata().map_err(during)?.len();
        let (before, whole) = before(&self.kept, long).map_err(during)?;
        let mut line = Map::new();
        line.insert("at".into(), store::moment().into());
        line.insert("what".into(), what.into());
        if let Some(Value::Object(more)) = lean(more) {
            line.extend(more);
        }
        line.insert(AFTER.into(), before.into());
        let mut text = if whole { vec![] } else { vec![b'\n'] };
        text.extend(serde_json::to_vec(&line).map_err(|e| e.to_string())?);
        text.push(b'\n');
        (&self.kept).write_all(&text).map_err(|e| {
            let _ = self.kept.set_len(long);
            during(e)
        })
    }
}

/// The name in a line under which the checksum of what came before it is: of the line before, where that one has a
/// checksum itself, or else of all the text before. The first line has an empty one.
const AFTER: &str = "after";

/// The checksum of a text, without the line break at its end.
fn sum(text: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, text).as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What a line says came before it. A line of an earlier build says nothing, and one that was cut off says nothing.
fn said_before(line: &[u8]) -> Option<String> {
    let line = serde_json::from_slice::<Value>(line).ok()?;
    line.get(AFTER)?.as_str().map(String::from)
}

/// Held while the last line is read and the next is written after it, by one program and one thread at a time.
struct Alone<'a>(&'a fs::File);

impl Alone<'_> {
    fn on(file: &fs::File) -> std::io::Result<Alone<'_>> {
        in_time(|| file.try_lock()).map(|()| Alone(file))
    }
}

/// How long a lock on a record is waited for. cardboard holds one for as long as one line takes to write.
const WAITS: std::time::Duration = std::time::Duration::from_secs(5);

/// Takes a lock as soon as it can be had, and gives up after a while: whoever can read a file can hold a lock on it.
fn in_time(lock: impl Fn() -> Result<(), fs::TryLockError>) -> std::io::Result<()> {
    let began = std::time::Instant::now();
    loop {
        match lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::Error(e)) => return Err(e),
            Err(fs::TryLockError::WouldBlock) if began.elapsed() > WAITS => {
                return Err(std::io::Error::other("another program holds a lock on it; end that program, and try again"));
            }
            Err(fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_micros(200)),
        }
    }
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What the next line says came before it, in a file that is so long, and whether the file ends with a line break or
/// is empty.
fn before(file: &fs::File, long: u64) -> std::io::Result<(String, bool)> {
    let end = |some: u64| {
        let mut end = vec![0; some as usize];
        file.read_exact_at(&mut end, long - some).map(|()| end)
    };
    if long == 0 {
        return Ok((String::new(), true));
    }
    let mut some = long.min(8 << 10);
    loop {
        let read = end(some)?;
        let whole = read.ends_with(b"\n");
        let text = read.strip_suffix(b"\n").unwrap_or(&read);
        let from = text.iter().rposition(|byte| *byte == b'\n').map(|at| at + 1);
        if from.is_none() && some < long {
            some = long.min(some * 4);
            continue;
        }
        let line = &text[from.unwrap_or(0)..];
        if said_before(line).is_some() {
            return Ok((sum(line), whole));
        }
        let all = end(long)?;
        return Ok((sum(all.strip_suffix(b"\n").unwrap_or(&all)), whole));
    }
}

/// The text of a record, with no line in it that is half written.
pub fn text(record: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = fs::File::open(record)?;
    in_time(|| file.try_lock_shared())?;
    let mut text = vec![];
    std::io::Read::read_to_end(&mut file, &mut text).map(|_| text)
}

/// What a record says of itself when its lines are held against each other.
#[derive(Debug, PartialEq, Eq)]
pub struct Whole {
    pub lines: usize,
    /// How many lines have no checksum of what came before them.
    pub loose: usize,
    /// The checksum that stands for every line up to the last.
    pub last: String,
    /// Which line has the checksum that was asked for, counted from 1.
    pub at: Option<usize>,
    /// What is wrong after that line, where something is.
    pub wrong: Option<String>,
}

/// Holds what each line of a record says came before it against what did, and looks for the line with the checksum
/// `wanted`, up to which all is well then whatever came after.
pub fn whole(record: &Path, wanted: Option<&str>) -> Result<Whole, String> {
    let text = text(record).map_err(|e| format!("{}: {e}", record.display()))?;
    let text = text.strip_suffix(b"\n").unwrap_or(&text);
    if text.is_empty() {
        return Err("it has no line in it".into());
    }
    let mut all = Whole { lines: 0, loose: 0, last: String::new(), at: None, wrong: None };
    let mut end = 0;
    for line in text.split(|byte| *byte == b'\n') {
        let n = all.lines + 1;
        end += line.len();
        let said = said_before(line);
        let wrong = match &said {
            Some(said) if *said == all.last => None,
            Some(said) if said.is_empty() => Some(format!("line {n} was the first, and something lies before it")),
            Some(_) if n == 1 => Some("what came before its first line is gone".to_string()),
            Some(_) => Some(format!("what line {n} was written after is not what lies before it")),
            None => None,
        };
        if wrong.is_some() {
            all.wrong = wrong;
            break;
        }
        all.loose += usize::from(said.is_none());
        (all.lines, all.last) = (n, sum(if said.is_some() { line } else { &text[..end] }));
        if wanted.is_some_and(|wanted| wanted == all.last) {
            all.at = Some(n);
        }
        end += 1;
    }
    match (wanted, all.at, &all.wrong) {
        (Some(_), Some(_), _) | (None, _, None) => Ok(all),
        (_, _, Some(wrong)) => Err(wrong.clone()),
        (Some(_), None, None) => {
            Err("no line of it has that checksum, so something up to that line is not as it was".into())
        }
    }
}

/// Adds one line to the record of the box whose folder this is.
pub fn note(dir: &Path, what: &str, more: Value) -> Result<(), String> {
    Record::open(dir)?.note(what, more)
}

/// A value without what has nothing in it, at any depth: no missing value, no empty list, no empty set of names.
fn lean(value: Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Array(all) => {
            let all: Vec<Value> = all.into_iter().filter_map(lean).collect();
            (!all.is_empty()).then_some(Value::Array(all))
        }
        Value::Object(all) => {
            let all: Map<String, Value> = all.into_iter().filter_map(|(name, value)| Some((name, lean(value)?))).collect();
            (!all.is_empty()).then_some(Value::Object(all))
        }
        other => Some(other),
    }
}

/// One line for a program to read, as the lines of a record are written: what has nothing in it is left out.
pub fn line(of: Value) -> String {
    lean(of).unwrap_or(Value::Object(Map::new())).to_string()
}

/// Where the record of the box is whose folder this is.
pub fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The lines of a record as they are kept, the oldest first. A record that is not there has none.
pub fn kept(record: &Path) -> Result<Vec<String>, String> {
    let text = match text(record) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        read => read.map_err(|e| format!("{}: {e}", record.display()))?,
    };
    Ok(String::from_utf8_lossy(&text).lines().filter(|line| !line.trim().is_empty()).map(String::from).collect())
}

/// Hands on each line of a record, those that are there and then each as it is written, until the record is gone, which
/// it is when its box is dropped, or until `each` or `still` says no.
pub fn follow(record: &Path, each: &mut dyn FnMut(&str) -> bool, still: &dyn Fn() -> bool) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", record.display());
    let mut file = fs::File::open(record).map_err(said)?;
    let which = |is: fs::Metadata| (is.dev(), is.ino());
    let its = which(file.metadata().map_err(said)?);
    let mut at = 0;
    loop {
        let there = fs::metadata(record).is_ok_and(|is| which(is) == its);
        let mut new = vec![];
        file.seek(std::io::SeekFrom::Start(at)).and_then(|_| file.read_to_end(&mut new)).map_err(said)?;
        let whole = new.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        new.truncate(if there { whole } else { new.len() });
        at += new.len() as u64;
        for line in String::from_utf8_lossy(&new).lines().filter(|line| !line.trim().is_empty()) {
            if !each(line) {
                return Ok(());
            }
        }
        if !there || !still() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// What a sealed layer holds: what a box wrote and what it deleted between two marks.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Changed {
    /// How many files and links were written, new ones and changed ones alike.
    pub written: u64,
    /// How many files and folders were deleted that the layers below hold.
    pub deleted: u64,
    /// The first of each by their paths in the box.
    pub paths: Paths,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Paths {
    pub written: Vec<String>,
    pub deleted: Vec<String>,
}

/// Reads a sealed layer: its `system` part is shown at `/` in the box, and its `work` part at `work`.
pub fn changed(layer: &Path, work: &Path) -> Changed {
    let mut all = Changed::default();
    for (part, shown) in [("system", Path::new("/")), ("work", work)] {
        walk(&layer.join(part), shown, &mut all);
    }
    all
}

fn walk(folder: &Path, shown: &Path, all: &mut Changed) {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(folder).into_iter().flatten().flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (at, shown) = (entry.path(), shown.join(entry.file_name()));
        let Ok(is) = at.symlink_metadata() else { continue };
        let name = |list: &mut Vec<String>, path: String| {
            if list.len() < NAMED {
                list.push(path);
            }
        };
        if is.is_dir() {
            if crate::boxes::made_anew(&at) {
                all.deleted += 1;
                name(&mut all.paths.deleted, format!("{}/", shown.display()));
            }
            walk(&at, &shown, all);
        } else if is.file_type().is_char_device() && is.rdev() == 0 {
            all.deleted += 1;
            name(&mut all.paths.deleted, shown.display().to_string());
        } else {
            all.written += 1;
            name(&mut all.paths.written, shown.display().to_string());
        }
    }
}

/// A word as a shell would take it, for a reader: in quotes when it has a space in it or is empty.
fn word(text: &str) -> String {
    let bare = !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || "'\"\\$`".contains(c));
    if bare { text.to_string() } else { format!("'{}'", text.replace('\'', "'\\''")) }
}

/// The texts of a list in a line, with commas between them.
fn listed(line: &Value, key: &str) -> Option<String> {
    let all: Vec<&str> = line.get(key)?.as_array()?.iter().filter_map(Value::as_str).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// One line of a record as a person reads it: the time, to the second, and a sentence.
pub fn told(kept: &str) -> String {
    let Ok(line) = serde_json::from_str::<Value>(kept) else { return safe(kept) };
    let text = |key: &str| line.get(key).and_then(Value::as_str);
    let number = |key: &str| line.get(key).and_then(Value::as_u64);
    let at = text("at").map_or(String::new(), |at| at.replace('T', " ").chars().take(19).collect());
    let mark = |n: Option<u64>| n.map_or("the start".to_string(), |n| format!("mark {n}"));
    let said = match text("what") {
        Some("made") => {
            let system = text("image").map_or("this machine's programs".to_string(), |image| format!("the image {image}"));
            let work = match (text("of"), text("shown")) {
                (None, _) => "an empty folder at /work".to_string(),
                (Some(of), None) => format!("{of} at /work"),
                (Some(of), Some(_)) => format!("{of} at its own path"),
            };
            let frozen = line.get("frozen").and_then(Value::as_bool).unwrap_or(false);
            let work = if frozen { format!("a copy of {work}, as it was then") } else { work };
            if text("boundary") == Some("landlock") {
                let of = text("of").map_or("an empty folder".to_string(), |of| format!("a copy of {of}"));
                return format!(
                    "created to be held by Landlock, on this machine's programs, with {of} at {}",
                    text("shown").unwrap_or("?")
                );
            }
            let from = line.get("from").map_or(String::new(), |from| {
                let at = mark(from.get("mark").and_then(Value::as_u64));
                format!(", as a fork of {} at {at}", from.get("box").and_then(Value::as_str).unwrap_or("a box"))
            });
            let kernel = if text("boundary") == Some("vm") { ", with a kernel of its own" } else { "" };
            format!("created on {system}, with {work}{kernel}{from}")
        }
        Some("command") => {
            let words: Vec<String> = line
                .get("words")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(word)
                .collect();
            let mut how = vec![];
            if let Some(called) = text("called") {
                how.push(format!("called {called}"));
            }
            if text("as") == Some("root") {
                how.push("as root".to_string());
            }
            if line.get("joined").and_then(Value::as_bool) == Some(true) {
                how.push("beside the command that was running".to_string());
            }
            match text("network") {
                Some("all") => how.push("with the whole network".to_string()),
                Some("hosts") => how.push(match listed(&line, "allow").filter(|hosts| !hosts.is_empty()) {
                    Some(hosts) => format!("with a way to {hosts}"),
                    None => "with a way to no host yet".to_string(),
                }),
                _ => {}
            }
            if let Some(values) = listed(&line, "values") {
                how.push(format!("with the use of {values}"));
            }
            if line.get("watched").and_then(Value::as_bool) == Some(true) {
                how.push("with no cgroup, so its memory and its processes were looked at now and then".to_string());
            }
            let how = if how.is_empty() { String::new() } else { format!("  ({})", how.join(", ")) };
            format!("{} began: {}{how}", text("id").unwrap_or("?"), words.join(" "))
        }
        Some("ended") => {
            let mut said = match (line.get("code").and_then(Value::as_i64), text("problem")) {
                (Some(code), _) => format!("{} ended with {code}", text("id").unwrap_or("?")),
                (None, why) => {
                    format!("{} did not start: {}", text("id").unwrap_or("?"), why.unwrap_or("it is not said why"))
                }
            };
            if let Some(seconds) = line.get("seconds").and_then(Value::as_f64) {
                said.push_str(&format!(" after {seconds} s"));
            }
            if let Some(over) = listed(&line, "over") {
                said.push_str(&format!(", stopped for going over its {over}"));
            }
            let hosts = |key: &str| line.get("hosts").and_then(|hosts| listed(hosts, key));
            if let Some(allowed) = hosts("allowed") {
                said.push_str(&format!("; asked for and on its list: {allowed}"));
            }
            if let Some(refused) = hosts("refused") {
                said.push_str(&format!("; asked for and refused: {refused}"));
            }
            for put in line.get("values").and_then(Value::as_array).into_iter().flatten() {
                let (name, host) = (put.get("name").and_then(Value::as_str), put.get("host").and_then(Value::as_str));
                let requests = put.get("requests").and_then(Value::as_u64).unwrap_or(0) as usize;
                let requests = crate::count::of(requests, "request");
                said.push_str(&format!("; {} was put into {requests} to {}", name.unwrap_or("?"), host.unwrap_or("?")));
            }
            if let Some(kept_back) = number("kept_back") {
                let named = listed(&line, "kept_back_named").unwrap_or_default();
                said.push_str(&format!("; {} not passed on: {named}", crate::count::of(kept_back as usize, "request")));
            }
            said
        }
        Some("mark") => {
            let label = text("label").map_or(String::new(), |label| format!(" \"{label}\""));
            let (written, deleted) = (number("written").unwrap_or(0) as usize, number("deleted").unwrap_or(0) as usize);
            let files = crate::count::of(written, "file");
            format!(
                "mark {}{label}, over {}: {files} written, {deleted} deleted",
                number("n").unwrap_or(0),
                mark(number("over"))
            )
        }
        Some("asked") => {
            let why = text("why").map_or(String::new(), |why| format!(" (in its own words: {why})"));
            let how = match (text("answer"), text("by")) {
                (Some("yes"), Some("beforehand")) => "given, as was said beforehand",
                (Some("no"), Some("beforehand")) => "refused, as was said beforehand",
                (Some("yes"), _) => "given",
                (Some("no"), Some("rule")) => "refused without anyone being asked",
                (Some("no"), _) => "refused",
                _ => "nobody answered",
            };
            let amount = number("amount").unwrap_or(0);
            let what = match text("for") {
                Some("memory") => format!("{amount} MB of memory"),
                Some("processes") => crate::count::of(amount as usize, "process"),
                Some("disk") => format!("{amount} MB of disk"),
                Some("cpus") => format!("the time of {}", crate::count::of(amount as usize, "processor")),
                Some("request") => format!("the request {}", text("request").unwrap_or("?")),
                Some("value") => {
                    let hosts = listed(&line, "hosts").unwrap_or_default();
                    format!("the use of {} on the way to {hosts}", text("value").unwrap_or("?"))
                }
                _ => format!("a way to {}", text("host").unwrap_or("?")),
            };
            match line["tried"] == true {
                true => format!(
                    "{} tried to reach {}, which was not on its list: {how}",
                    text("id").unwrap_or("?"),
                    text("host").unwrap_or("?")
                ),
                false => format!("{} asked for {what}{why}: {how}", text("id").unwrap_or("?")),
            }
        }
        Some("request") => {
            let values = listed(&line, "values").map_or(String::new(), |values| format!(", with {values} put in"));
            let how = text("refused").map_or(format!("sent on{values}"), |status| format!("not sent on: {status}"));
            let (method, path) = (text("method").unwrap_or("?"), text("path").unwrap_or(""));
            format!("{} asked {} for {method} {path}: {how}", text("id").unwrap_or("?"), text("host").unwrap_or("?"))
        }
        Some("answered") => {
            let (method, path) = (text("method").unwrap_or("?"), text("path").unwrap_or(""));
            let (id, host, status) = (text("id").unwrap_or("?"), text("host").unwrap_or("?"), number("status").unwrap_or(0));
            format!("{id} had {status} from {host} for {method} {path}")
        }
        Some("laid_together") => {
            let layers = crate::count::of(number("layers").unwrap_or(0) as usize, "layer");
            format!("{layers} up to {} laid together as one to stand on", mark(number("up_to")))
        }
        Some("port") => {
            format!(
                "port {} of the box passed on from port {} of this machine",
                number("inside").unwrap_or(0),
                number("outside").unwrap_or(0)
            )
        }
        Some("back") => format!("back to {}", mark(number("to"))),
        Some("held") => match text("boundary") {
            Some("vm") => "given a kernel of its own, from its next command on".to_string(),
            _ => "set to share this machine's kernel, from its next command on".to_string(),
        },
        Some("with") => {
            let words = line.get("enters").and_then(Value::as_array).map(|words| words.iter().filter_map(Value::as_str));
            let words: Vec<&str> = words.into_iter().flatten().collect();
            format!("every command from here on runs with: {}", safe(&words.join(" ")))
        }
        Some("image") => {
            let home = if line["home"] == true { ", with its home folder" } else { "" };
            format!("made the image {} of what it held at {}{home}", text("image").unwrap_or("?"), mark(number("mark")))
        }
        Some("forgot") => {
            let marks = crate::count::of(number("marks").unwrap_or(0) as usize, "mark");
            format!("{marks} deleted, all but {} and what came from it", mark(number("up_to")))
        }
        Some("cached") => {
            format!("what it added to the cache {} was put into it, for others to read", text("cache").unwrap_or("?"))
        }
        Some("raced") => {
            let ways = crate::count::of(number("ways").unwrap_or(0) as usize, "way");
            let how = match (text("first"), line["stopped"] == true) {
                (Some(first), _) => format!("{first} passed first"),
                (None, true) => "stopped before one passed".to_string(),
                (None, false) => "none passed".to_string(),
            };
            format!("raced {ways}: {how}")
        }
        Some("forked") => format!("forked to {} at {}", text("to").unwrap_or("?"), mark(number("mark"))),
        _ => return safe(kept),
    };
    safe(&format!("{at}  {said}"))
}

/// Words as they would be typed again in a shell, and as they can be printed: anything but letters, digits and a
/// few signs between quotes, and nothing in them that moves a terminal.
pub fn as_typed(words: &[String]) -> String {
    let plain =
        |word: &String| !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    let typed = |word: &String| match plain(word) {
        true => word.clone(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    };
    safe(&words.iter().map(typed).collect::<Vec<_>>().join(" "))
}

/// A text with nothing in it that a terminal acts on.
pub fn safe(text: &str) -> String {
    let turns =
        |c: char| matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}');
    let shown = |c: char| if c.is_control() || turns(c) { c.escape_default().collect::<Vec<char>>() } else { vec![c] };
    text.chars().flat_map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cardboard-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_line_is_added_whole_with_its_time_and_without_what_is_empty() {
        let dir = scratch("lines");
        note(&dir, "made", json!({"image": "small", "of": null, "marks": [], "hosts": {"allowed": [], "refused": [null]}}))
            .unwrap();
        note(&dir, "command", json!({"id": "a1", "words": ["sh", "-c", "echo a b"], "as": "root", "network": "none"}))
            .unwrap();
        let lines = kept(&file(&dir)).unwrap();
        assert_eq!(lines.len(), 2);
        let first: Value = serde_json::from_str(&lines[0]).unwrap();
        let at = first["at"].as_str().unwrap();
        assert!(at.len() == 24 && at.ends_with('Z') && at.as_bytes()[10] == b'T', "{at}");
        assert_eq!(first.as_object().unwrap().keys().collect::<Vec<_>>(), ["at", "what", "image", "after"]);
        assert!(
            told(&lines[0]).ends_with("  created on the image small, with an empty folder at /work"),
            "{}",
            told(&lines[0])
        );
        assert!(told(&lines[1]).ends_with("  a1 began: sh -c 'echo a b'  (as root)"), "{}", told(&lines[1]));
        assert!(kept(&dir.join("none")).unwrap().is_empty());
        assert!(note(&dir.join("none"), "made", json!({})).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_line_that_was_changed_added_or_taken_out_is_found_by_the_next() {
        let dir = scratch("chain");
        fs::create_dir_all(&dir).unwrap();
        let at = file(&dir);
        let write = |lines: &[&str]| fs::write(&at, lines.join("\n") + "\n").unwrap();
        for n in 0..5 {
            note(&dir, "mark", json!({"n": n, "label": "x".repeat(n * 5_000)})).unwrap();
        }
        let is = whole(&at, None).unwrap();
        assert_eq!((is.lines, is.loose, is.at), (5, 0, None));
        let kept = fs::read_to_string(&at).unwrap();
        let lines: Vec<&str> = kept.lines().collect();
        let third = sum(lines[2].as_bytes());
        let held = |lines: &[&str]| {
            write(lines);
            whole(&at, Some(&third)).map(|is| (is.at, is.lines, is.wrong.is_some()))
        };
        let forged = r#"{"at":"2026-12-29T00:00:00.000Z","what":"back"}"#;
        assert_eq!(held(&lines), Ok((Some(3), 5, false)));
        assert_eq!(held(&lines[..3]), Ok((Some(3), 3, false)), "what came after it is not held by it");
        assert_eq!(held(&[&lines[..4], &[lines[2]]].concat()), Ok((Some(3), 4, true)), "and is said to be wrong");
        assert!(held(&[&[forged], &lines[..]].concat()).unwrap_err().contains("line 2 was the first"));
        assert!(held(&[&lines[..1], &[forged], &lines[1..]].concat()).unwrap_err().contains("line 3 was written after"));
        assert!(held(&[&lines[..1], &lines[2..]].concat()).unwrap_err().contains("line 2 was written after"));
        assert!(held(&lines[1..]).unwrap_err().contains("what came before its first line is gone"));
        assert!(held(&lines[..2]).unwrap_err().contains("no line of it has that checksum"));
        fs::write(&at, kept.replacen("\"n\":1", "\"n\":7", 1)).unwrap();
        assert!(whole(&at, None).unwrap_err().contains("line 3 was written after"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_line_of_an_earlier_build_or_one_cut_off_is_held_by_the_next() {
        let dir = scratch("chain-old");
        fs::create_dir_all(&dir).unwrap();
        let at = file(&dir);
        let old = [r#"{"n":1,"what":"made"}"#, r#"{"n":2,"what":"command"}"#, r#"{"at":"cut o"#];
        fs::write(&at, old.join("\n")).unwrap();
        note(&dir, "back", json!({})).unwrap();
        fs::write(&at, fs::read_to_string(&at).unwrap() + old[1] + "\n").unwrap();
        note(&dir, "back", json!({})).unwrap();
        let is = whole(&at, None).unwrap();
        assert_eq!((is.lines, is.loose), (6, 4));
        let kept = fs::read_to_string(&at).unwrap();
        for (was, now) in [("\"n\":1", "\"n\":7"), ("\"n\":2,", ""), ("cut o", "cut")] {
            fs::write(&at, kept.replacen(was, now, 1)).unwrap();
            assert!(whole(&at, Some(&is.last)).unwrap_err().contains("line 4 was written after"), "{was}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn many_at_once_each_write_after_the_line_that_is_there() {
        let dir = scratch("chain-many");
        fs::create_dir_all(&dir).unwrap();
        let at = file(&dir);
        std::thread::scope(|all| {
            for _ in 0..8 {
                all.spawn(|| (0..15).for_each(|n| note(&dir, "request", json!({"n": n, "p": "x".repeat(9_000)})).unwrap()));
            }
            all.spawn(|| {
                for _ in 0..30 {
                    assert!(!at.exists() || whole(&at, None).is_ok_and(|is| is.loose == 0) || kept_none(&at));
                }
            });
        });
        assert_eq!(whole(&at, None).unwrap().lines, 120);
        fs::remove_dir_all(dir).unwrap();
    }

    fn kept_none(at: &Path) -> bool {
        whole(at, None).is_err_and(|why| why == "it has no line in it")
    }

    #[test]
    fn a_line_is_told_as_a_sentence_and_moves_no_terminal() {
        let line = |more: Value| {
            let mut line = json!({"at": "2026-12-28T13:03:22.123Z"});
            line.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            told(&line.to_string())
        };
        let made = json!({"what": "made", "of": "/home/me/app", "shown": "/home/me/app", "from": {"box": "a", "mark": 2}});
        assert_eq!(
            line(made),
            "2026-12-28 13:03:22  created on this machine's programs, with /home/me/app at its own path, as a fork of a at mark 2"
        );
        let began = json!({"what": "command", "id": "c2", "words": ["agent", ""], "joined": true, "network": "hosts",
            "allow": ["api.example.com", "example.org:8080"], "values": ["GH_TOKEN"]});
        assert_eq!(
            line(began),
            "2026-12-28 13:03:22  c2 began: agent ''  (beside the command that was running, with a way to \
             api.example.com, example.org:8080, with the use of GH_TOKEN)"
        );
        let asks = json!({"what": "command", "id": "c3", "words": ["agent"], "network": "hosts", "ask": true});
        assert!(line(asks).starts_with("2026-12-28 13:03:22  c3 began: agent  (with a way to no host yet"));
        let ended = json!({"what": "ended", "id": "c2", "code": 137, "seconds": 2.5, "over": ["memory"],
            "hosts": {"allowed": ["api.example.com:443"], "refused": ["pypi.org:443"]},
            "values": [{"name": "GH_TOKEN", "host": "api.example.com", "requests": 3}],
            "kept_back": 1, "kept_back_named": ["POST api.example.com/gists"]});
        assert_eq!(
            line(ended),
            "2026-12-28 13:03:22  c2 ended with 137 after 2.5 s, stopped for going over its memory; asked for and on its \
             list: api.example.com:443; asked for and refused: pypi.org:443; GH_TOKEN was put into 3 requests to \
             api.example.com; 1 request not passed on: POST api.example.com/gists"
        );
        assert_eq!(
            line(json!({"what": "ended", "id": "c3", "problem": "bwrap: no such file"})),
            "2026-12-28 13:03:22  c3 did not start: bwrap: no such file"
        );
        assert_eq!(
            line(json!({"what": "mark", "n": 3, "over": 2, "label": "set up", "written": 1, "deleted": 2})),
            "2026-12-28 13:03:22  mark 3 \"set up\", over mark 2: 1 file written, 2 deleted"
        );
        assert_eq!(
            line(json!({"what": "mark", "n": 1})),
            "2026-12-28 13:03:22  mark 1, over the start: 0 files written, 0 deleted"
        );
        let asked = json!({"what": "asked", "id": "c2", "n": 1, "for": "host", "host": "pypi.org", "why": "to install",
            "answer": "yes", "by": "answer"});
        assert_eq!(line(asked), "2026-12-28 13:03:22  c2 asked for a way to pypi.org (in its own words: to install): given");
        assert_eq!(
            line(json!({"what": "asked", "id": "c2", "host": "pypi.org", "answer": "no", "by": "rule"})),
            "2026-12-28 13:03:22  c2 asked for a way to pypi.org: refused without anyone being asked"
        );
        assert_eq!(
            line(json!({"what": "asked", "id": "c2", "host": "pypi.org", "answer": "none", "by": "nobody"})),
            "2026-12-28 13:03:22  c2 asked for a way to pypi.org: nobody answered"
        );
        assert_eq!(
            line(json!({"what": "asked", "id": "c2", "for": "memory", "amount": 4096, "has": 1024, "answer": "yes"})),
            "2026-12-28 13:03:22  c2 asked for 4096 MB of memory: given"
        );
        let sent = json!({"what": "request", "id": "c2", "method": "GET", "host": "api.example.com", "path": "/v1/x",
            "values": ["KEY"]});
        assert_eq!(line(sent), "2026-12-28 13:03:22  c2 asked api.example.com for GET /v1/x: sent on, with KEY put in");
        let held = json!({"what": "request", "id": "c2", "method": "POST", "host": "api.example.com:8443", "path": "/gists",
            "refused": "403 Forbidden"});
        assert_eq!(
            line(held),
            "2026-12-28 13:03:22  c2 asked api.example.com:8443 for POST /gists: not sent on: 403 Forbidden"
        );
        let answered = json!({"what": "answered", "id": "c2", "method": "GET", "host": "api.example.com", "path": "/v1/x",
            "status": 404});
        assert_eq!(line(answered), "2026-12-28 13:03:22  c2 had 404 from api.example.com for GET /v1/x");
        assert_eq!(line(json!({"what": "back", "to": 1})), "2026-12-28 13:03:22  back to mark 1");
        assert_eq!(line(json!({"what": "back"})), "2026-12-28 13:03:22  back to the start");
        assert_eq!(
            line(json!({"what": "image", "image": "ready", "mark": 2, "home": true})),
            "2026-12-28 13:03:22  made the image ready of what it held at mark 2, with its home folder"
        );
        assert_eq!(
            line(json!({"what": "forgot", "up_to": 3, "marks": 2})),
            "2026-12-28 13:03:22  2 marks deleted, all but mark 3 and what came from it"
        );
        assert_eq!(line(json!({"what": "forked", "to": "b", "mark": 4})), "2026-12-28 13:03:22  forked to b at mark 4");
        assert_eq!(
            line(json!({"what": "cached", "cache": "npm", "layer": "x"})),
            "2026-12-28 13:03:22  what it added to the cache npm was put into it, for others to read"
        );
        assert_eq!(
            line(json!({"what": "raced", "ways": 4, "first": "b-2", "passed": 1})),
            "2026-12-28 13:03:22  raced 4 ways: b-2 passed first"
        );
        assert_eq!(line(json!({"what": "raced", "ways": 1, "passed": 0})), "2026-12-28 13:03:22  raced 1 way: none passed");
        let sly = line(json!({"what": "command", "id": "c4", "words": ["printf", "\u{1b}[2J\u{7}"]}));
        assert!(!sly.contains('\u{1b}') && !sly.contains('\u{7}') && sly.contains("\\u{1b}[2J"), "{sly}");
        assert_eq!(told(r#"{"at":"x","what":"slept","for":"a"}"#), r#"{"at":"x","what":"slept","for":"a"}"#);
        assert_eq!(told("cut off\u{1b}"), "cut off\\u{1b}");
        assert_eq!(safe("read\u{202e}siht"), "read\\u{202e}siht");
    }

    #[test]
    fn a_layer_is_read_for_what_was_written_in_it() {
        let dir = scratch("layer");
        for folder in ["work/src", "system/usr/bin", "system/etc"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["work/src/main.rs", "work/notes", "system/usr/bin/tool"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        std::os::unix::fs::symlink("tool", dir.join("system/usr/bin/link")).unwrap();
        let all = changed(&dir, Path::new("/home/me/app"));
        assert_eq!((all.written, all.deleted), (4, 0));
        assert_eq!(all.paths.written, ["/usr/bin/link", "/usr/bin/tool", "/home/me/app/notes", "/home/me/app/src/main.rs"]);
        for n in 0..NAMED + 5 {
            fs::write(dir.join(format!("work/src/{n}")), "").unwrap();
        }
        let all = changed(&dir, Path::new("/work"));
        assert_eq!((all.written, all.paths.written.len()), (NAMED as u64 + 9, NAMED));
        assert_eq!(changed(&dir.join("work"), Path::new("/work")), Changed::default());
        fs::remove_dir_all(dir).unwrap();
    }
}

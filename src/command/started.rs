//! A command that is not waited for, and a port of its box: `cardboard start`, `logs`, `stop` and `port`.

use super::*;
use std::io::Read;

/// `cardboard start BOX`: a command in the box that goes on when this program is over.
pub fn start(words: &[String]) -> Result<i32, String> {
    let Some((name, words)) = words.split_first().filter(|(name, _)| !name.starts_with('-')) else {
        return Err(write_it_as("start"));
    };
    let own = &words[..words.iter().position(|word| word == "--").unwrap_or(words.len())];
    if let Some(why) = odd_word("start", name, own) {
        return Err(why);
    }
    let (mut called, mut words) = (None, words.to_vec());
    let options = words.iter().position(|word| word == "--").unwrap_or(words.len());
    if let Some(at) = words[..options].iter().position(|word| word == "--name") {
        let word = words.get(at + 1).filter(|word| *word != "--").ok_or("--name needs a name for the command")?;
        called = Some(word.clone());
        words.drain(at..at + 2);
    }
    let called = called.as_deref();
    match boxes::start(name, called, &words)? {
        None => {
            say(&format!("started: {name}{}", called.map_or(String::new(), |called| format!(" {called}"))));
            Ok(0)
        }
        Some(code) => {
            let said = boxes::logs(name, called).and_then(|said| std::fs::read(&said).map_err(|e| e.to_string()))?;
            let _ = cardboard::plainly::Plainly::on_errors().write(&said, true);
            if code == 0 {
                eprintln!("the command in {name} is over already");
            }
            Ok(code)
        }
    }
}

/// `cardboard logs BOX`: what a started command has said so far.
pub fn logs(words: &[String]) -> Result<i32, String> {
    let (mut name, mut called, mut last, mut follow) = (None, None, None, false);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--last" => {
                let n = value(&mut words, w)?;
                last = Some(n.parse::<usize>().map_err(|_| format!("--last {n}: give a number of lines: {}", how("logs")))?);
            }
            "--follow" => follow = true,
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ if !w.starts_with('-') && called.is_none() => called = Some(w.as_str()),
            _ => return Err(does_not_know(w, "logs")),
        }
    }
    let name = name.ok_or_else(|| write_it_as("logs"))?;
    let file = boxes::logs(name, called)?;
    let mut more = std::fs::File::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut said = vec![];
    more.read_to_end(&mut said).map_err(|e| format!("{}: {e}", file.display()))?;
    let from = match last {
        Some(last) => {
            let body = said.strip_suffix(b"\n").unwrap_or(&said);
            let breaks = body.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| at + 1);
            last.checked_sub(1).map_or(said.len(), |before| breaks.clone().nth(before).unwrap_or(0))
        }
        None => 0,
    };
    let mut out = cardboard::plainly::Plainly::of_a_command();
    let _ = out.write(&said[from..], !follow);
    let mut nothing = said.is_empty();
    if follow {
        loop {
            let running = boxes::goes_on(name, called)?;
            let mut some = vec![];
            let _ = more.read_to_end(&mut some);
            let another = |one: std::fs::Metadata, other: std::fs::Metadata| {
                use std::os::unix::fs::MetadataExt;
                (one.dev(), one.ino()) != (other.dev(), other.ino())
            };
            if let (Ok(one), Ok(other)) = (more.metadata(), std::fs::metadata(&file))
                && another(one, other)
                && let Ok(new) = std::fs::File::open(&file)
            {
                more = new;
                let _ = more.read_to_end(&mut some);
            }
            nothing &= some.is_empty();
            let over = some.is_empty() && !running;
            if out.write(&some, over).is_err() || over {
                break;
            }
            if some.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    match (boxes::goes_on(name, called)?, boxes::ended_with(name, called)?) {
        (true, _) if nothing => eprintln!("the command is still running, and has printed nothing yet"),
        (true, _) => {}
        (false, Some(code)) => eprintln!("the command has ended with exit code {code}"),
        (false, None) => eprintln!("the command has ended"),
    }
    Ok(0)
}

/// `cardboard stop BOX`: the end of what a box runs, or of one command in it.
pub fn stop(words: &[String]) -> Result<i32, String> {
    let (name, called) = match words {
        [name] => (name, None),
        [name, called] => (name, Some(called.as_str())),
        _ => return Err(write_it_as("stop")),
    };
    let first = if called.is_none() { boxes::began_with(name)? } else { None };
    let its = called.or(first.as_deref());
    let was_started = boxes::goes_on(name, its)?;
    let which = called.map_or(name.clone(), |called| format!("{name} {called}"));
    let stopped = match called {
        Some(called) => boxes::stop_called(name, called)?,
        None => boxes::stop(name)?,
    };
    match (stopped, called) {
        (true, _) => {
            say(&format!("stopped: {which}"));
            if let Some(code) = boxes::ended_with(name, its)?.filter(|_| was_started) {
                eprintln!("it ended with exit code {code}");
            }
        }
        (false, None) => eprintln!("{name} was running no command"),
        (false, Some(called)) => eprintln!("{name} was running nothing called {called}"),
    }
    Ok(0)
}

/// `cardboard port BOX PORT`: a port of the box, reached from this machine.
pub fn port(words: &[String]) -> Result<i32, String> {
    let port = |word: &String| {
        word.parse::<u16>().ok().filter(|port| *port > 0).ok_or_else(|| format!("`{word}` is not a port: {}", how("port")))
    };
    let (name, inside, more) = match words {
        [name, inside, more @ ..] if !name.starts_with('-') => (name, port(inside)?, more),
        _ => return Err(write_it_as("port")),
    };
    let (mut outside, mut stay) = (0, false);
    let mut more = more.iter();
    while let Some(w) = more.next() {
        match w.as_str() {
            "--at" => outside = port(value(&mut more, w)?)?,
            "--stay" => stay = true,
            _ => return Err(does_not_know(w, "port")),
        }
    }
    if stay {
        return staying(name, inside, outside);
    }
    boxes::port(name, inside, outside, |at| {
        say(&format!("{name}: port {inside} of the box is at 127.0.0.1:{at} until its command ends"))
    })?;
    Ok(0)
}

/// `cardboard port BOX PORT --stay`: the same command without `--stay`, in a session of its own.
fn staying(name: &str, inside: u16, outside: u16) -> Result<i32, String> {
    use std::io::BufRead;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let me = cardboard::sandbox::this_program()?;
    let mut c = Command::new(me);
    c.args(["port", name, &inside.to_string()]);
    if outside != 0 {
        c.args(["--at", &outside.to_string()]);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // SAFETY: one call that is allowed between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut passing = c.spawn().map_err(|e| format!("starting it: {e}"))?;
    let (out, mut err) = (passing.stdout.take().ok_or("no output")?, passing.stderr.take().ok_or("no output")?);
    let mut line = String::new();
    let _ = std::io::BufReader::new(out).read_line(&mut line);
    if line.trim().is_empty() {
        let mut why = String::new();
        let _ = err.read_to_string(&mut why);
        eprint!("{why}");
        return Ok(passing.wait().ok().and_then(|ended| ended.code()).unwrap_or(4));
    }
    say(line.trim_end());
    Ok(0)
}

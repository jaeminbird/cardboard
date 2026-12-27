//! `cardboard`: boxes for coding agents.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

use cardboard::sandbox::{self, Allow, Limits};
use cardboard::{boxes, image};
use std::io::Write as _;
use std::path::Path;

const USAGE: &str = "\
cardboard: boxes for coding agents, quick to put up and take apart

  cardboard image add NAME --from DIR|ARCHIVE|-
      take an image in: the files of a Linux, from a folder or from an archive of one, as
      `docker export` writes, or from such an archive on standard input
  cardboard image list
  cardboard image drop NAME

  cardboard make NAME [--image IMAGE] [--of DIR]
      put a box up. Its system is the image's, with what the box installs kept on top, or this machine's
      programs, read-only, without one. DIR is shown at /work, under what the box writes. Nothing is copied
  cardboard in NAME [OPTIONS] -- COMMAND [ARG]...
      run a command in the box and wait for it. It ends with the command's exit code
    --as-root         the command is root in the box: it may install packages and change the box's system,
                      and what it changes is the box's own. Needs a box with an image
    --network         a way out to the network. Without it there is none
    --allow HOST      a way out to this host alone: HOST, HOST:PORT or *.HOST. May be given more than once
    --memory MB       what it may hold before it is stopped. 1024 unless given
    --processes N     how many processes it may have. 256 unless given
    --env KEY=VALUE   a variable for the command. It sees no other of this shell's
  cardboard list
  cardboard drop NAME...
      take boxes apart: what they wrote is deleted, and what they stood on is not touched

exit codes: the command's own from `in`; 0 done; 4 the words were not understood or the thing is not there
";

/// A line to standard output, for a caller that may have closed it.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// The value that follows an option.
fn value<'a>(words: &mut impl Iterator<Item = &'a String>, option: &str) -> Result<&'a String, String> {
    words.next().ok_or(format!("{option} needs a value"))
}

fn images(words: &[String]) -> Result<i32, String> {
    match words {
        [verb, name, flag, from] if verb == "add" && flag == "--from" => {
            image::add(name, from)?;
            say(&format!("image: {name}"));
        }
        [verb] if verb == "list" => {
            for i in image::all()? {
                say(&format!("{}  {}  from {}", i.name, i.made, i.from));
            }
        }
        [verb, name] if verb == "drop" => image::drop(name)?,
        _ => return Err("cardboard image add NAME --from DIR|ARCHIVE|-, image list, or image drop NAME".into()),
    }
    Ok(0)
}

fn make(words: &[String]) -> Result<i32, String> {
    let (mut name, mut image, mut of) = (None, None, None);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--image" => image = Some(value(&mut words, w)?),
            "--of" => of = Some(value(&mut words, w)?),
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(format!("don't know `{w}`: cardboard make NAME [--image IMAGE] [--of DIR]")),
        }
    }
    let name = name.ok_or("name the box: cardboard make NAME [--image IMAGE] [--of DIR]")?;
    boxes::make(name, image.map(String::as_str), of.map(|dir| Path::new(dir.as_str())))?;
    say(&format!("made: {name}"));
    Ok(0)
}

fn enter(words: &[String]) -> Result<i32, String> {
    let how = "cardboard in NAME [OPTIONS] -- COMMAND [ARG]...";
    let dashes = words.iter().position(|w| w == "--").ok_or(format!("put `--` before the command: {how}"))?;
    let (before, command) = (&words[..dashes], &words[dashes + 1..]);
    if command.is_empty() {
        return Err(format!("no command after `--`: {how}"));
    }
    let (mut name, mut room, mut allow) = (None, boxes::Room::default(), vec![]);
    let mut before = before.iter();
    while let Some(w) = before.next() {
        let whole =
            |v: &String| v.parse::<u64>().ok().filter(|n| *n > 0).ok_or(format!("{w} {v}: give a whole number above 0"));
        match w.as_str() {
            "--as-root" => room.as_root = true,
            "--network" => room.network = true,
            "--allow" => allow.push(value(&mut before, w)?.clone()),
            "--memory" => room.limits = Limits { memory_mb: whole(value(&mut before, w)?)?, ..room.limits },
            "--processes" => room.limits = Limits { processes: whole(value(&mut before, w)?)?, ..room.limits },
            "--env" => {
                let v = value(&mut before, w)?;
                let (key, value) =
                    v.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or(format!("--env {v}: write it as KEY=VALUE"))?;
                room.env.push((key.to_string(), value.to_string()));
            }
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(format!("don't know `{w}`: {how}")),
        }
    }
    if room.network && !allow.is_empty() {
        return Err("the network is open to every host, or to the hosts that are named: give one of the two".into());
    }
    if !allow.is_empty() {
        room.allow = Some(Allow::read(&allow)?);
    }
    boxes::run(name.ok_or(format!("name the box: {how}"))?, &room, command)
}

fn run(words: &[String]) -> Result<i32, String> {
    let Some((verb, rest)) = words.split_first() else {
        eprint!("{USAGE}");
        return Ok(4);
    };
    match verb.as_str() {
        "image" => images(rest),
        "make" => make(rest),
        "in" => enter(rest),
        "list" => {
            for b in boxes::all()? {
                let system =
                    b.made.image.as_deref().map_or("this machine's programs".to_string(), |i| format!("the image {i}"));
                let work = b.made.of.as_ref().map_or("an empty folder".to_string(), |of| of.display().to_string());
                say(&format!("{}  {}  on {system}, with {work} at /work", b.name, b.made.made));
            }
            Ok(0)
        }
        "drop" if !rest.is_empty() => boxes::drop(rest).map(|()| 0),
        "help" | "--help" | "-h" => {
            say(USAGE.trim_end());
            Ok(0)
        }
        "--version" => {
            say(&format!("cardboard {}", env!("CARGO_PKG_VERSION")));
            Ok(0)
        }
        _ => Err(format!("`{verb}` is not something cardboard does; `cardboard help` says what is")),
    }
}

fn main() {
    let words = sandbox::words();
    // The copy of this program that a sandbox starts inside itself.
    if let Some((inside, rest)) = words.split_first()
        && inside == "inside"
    {
        std::process::exit(sandbox::inside::dispatch(rest));
    }
    std::process::exit(run(&words).unwrap_or_else(|e| {
        eprintln!("cardboard: {e}");
        4
    }));
}

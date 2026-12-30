//! The boxes, what they use, and removing them: `cardboard list`, `usage`, `disk` and `rm`.

use super::*;

/// `cardboard list`: the boxes there are.
pub fn list(words: &[String]) -> Result<i32, String> {
    let json = json_alone("list", words)?;
    let all = boxes::all()?;
    if all.is_empty() && !json {
        eprintln!("there is no box yet: `cardboard create BOX --dir DIR` makes one");
    }
    let wide = all.iter().map(|b| b.name.len()).max().unwrap_or(0);
    for b in all {
        if json {
            say(&told(boxes::standing(&b)));
            continue;
        }
        let state = if boxes::runs_now(&b) { "running" } else { "idle   " };
        let begins = format!("{:<wide$}  {state}  {}", b.name, b.made.made);
        let system = b.made.image.as_deref().map_or("this machine's programs".to_string(), |i| format!("the image {i}"));
        if b.made.alone() {
            let of = b.made.of.as_ref().map_or("an empty folder".to_string(), |of| format!("a copy of {}", of.display()));
            let at = b.made.work().display();
            say(&cardboard::record::safe(&format!(
                "{begins}  held by Landlock, on this machine's programs, with {of} at {at}"
            )));
            continue;
        }
        let copied = if b.made.frozen.is_some() { "a copy of " } else { "" };
        let with = if b.made.enters.is_empty() {
            String::new()
        } else {
            format!(", every command with {}", cardboard::record::as_typed(&b.made.enters))
        };
        let work = b.made.of.as_ref().map_or("an empty folder".to_string(), |of| format!("{copied}{}", of.display()));
        let at = if b.made.shown.is_some() { "its own path".to_string() } else { b.made.work().display().to_string() };
        let kernel = if b.made.vm() { ", with a kernel of its own" } else { "" };
        say(&cardboard::record::safe(&format!("{begins}  on {system}, with {work} at {at}{kernel}{with}")));
    }
    Ok(0)
}

/// `cardboard usage`: what each box that runs a command uses now.
pub fn usage(words: &[String]) -> Result<i32, String> {
    let (names, json) = for_a_program(words);
    if let Some(odd) = names.iter().find(|name| name.starts_with('-')) {
        return Err(does_not_know(odd, "usage"));
    }
    let named: Vec<boxes::Found> = names.iter().map(|name| boxes::found(name)).collect::<Result<_, _>>()?;
    let mut none_runs = names.is_empty() && !json;
    for found in if names.is_empty() { boxes::all()? } else { named } {
        match boxes::usage(&found) {
            Some(uses) if json => say(&told(uses)),
            Some(uses) => {
                none_runs = false;
                let of = |what: &str| uses[what].as_u64().map_or(String::new(), |most| format!(" of {most}"));
                let disk = uses["disk_mb"].as_u64().map_or("a folder it closed".into(), |mb| format!("{mb} MB"));
                say(&format!(
                    "{}  {} MB{} of memory, {}{} processes, {:.1} s of processor time, {disk} on disk",
                    found.name,
                    uses["memory_mb"],
                    of("of_memory_mb"),
                    uses["processes"],
                    of("of_processes"),
                    uses["cpu_seconds"].as_f64().unwrap_or(0.0)
                ));
            }
            None if names.is_empty() => {}
            None => eprintln!("{} runs no command now", found.name),
        }
    }
    if none_runs {
        eprintln!("no box runs a command now; `cardboard list` shows the boxes");
    }
    Ok(0)
}

/// `cardboard disk`: what each box, image and cache takes on disk.
pub fn disk(words: &[String]) -> Result<i32, String> {
    let json = json_alone("disk", words)?;
    let (takes, all) = boxes::disk()?;
    let mb = |bytes: u64| (bytes as f64 / 104_857.6).round() / 10.0;
    for one in takes {
        if json {
            let mut line = serde_json::json!({"own_mb": mb(one.own), "shared_mb": mb(one.shared)});
            line[one.kind] = one.name.into();
            line["closed"] = (!one.whole).then_some(true).into();
            say(&told(line));
            continue;
        }
        let shared = if one.shared > 0 { format!(", {:.1} MB shared", mb(one.shared)) } else { String::new() };
        let least = if one.whole { "" } else { ", and folders it closed to reading" };
        say(&format!("{}  {}  {:.1} MB of its own{shared}{least}", one.kind, one.name, mb(one.own)));
    }
    let home = cardboard::store::home()?;
    say(&match json {
        false => format!("in all  {:.1} MB in {}", mb(all), home.display()),
        true => told(serde_json::json!({"all_mb": mb(all), "in": home})),
    });
    Ok(0)
}

/// `cardboard rm BOX...`: boxes removed.
pub fn rm(words: &[String]) -> Result<i32, String> {
    let (mut names, mut keep, mut stop) = (vec![], None, false);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--records" => keep = Some(words.next().ok_or("--records needs a folder to keep them in")?),
            "--stop" => stop = true,
            _ if w.starts_with('-') => return Err(does_not_know(w, "rm")),
            _ => names.push(w.clone()),
        }
    }
    if names.is_empty() {
        return Err(format!("name the boxes: {}", how("rm")));
    }
    if stop {
        names.iter().try_for_each(|name| boxes::found(name).map(|_| ()))?;
        names.iter().try_for_each(|name| boxes::stop(name).map(|_| ()))?;
    }
    boxes::remove(&names, keep.map(Path::new))?;
    say(&format!("removed: {}", names.join(", ")));
    Ok(0)
}

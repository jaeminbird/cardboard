//! Creating a box, to stay or for one command: `cardboard create` and `cardboard run`.

use super::*;

/// `cardboard create BOX`: a box that stays.
pub fn create(words: &[String]) -> Result<i32, String> {
    let Created { name, then, .. } = create_as(words, None)?;
    say(&format!("created: {name}"));
    if !then.is_empty() {
        eprintln!("{}", then.replace("{name}", &name));
    }
    Ok(0)
}

/// `cardboard run`: one command in a box that is created for it and removed after it.
pub fn once(words: &[String]) -> Result<i32, String> {
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    if dashes < words.len() && command.is_empty() {
        return Err(format!("no command after `--`: {}", how("run")));
    }
    let alone = before.windows(2).any(|two| two[0] == "--boundary" && two[1] == boxes::LANDLOCK);
    match alone {
        true => _ = sandbox::Cgroups::or_none(Path::new(""))?,
        false => _ = sandbox::Cgroups::for_a_box(Path::new(""))?,
    }
    boxes::clear_passing();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let Created { name, take, also, .. } = create_as(before, Some(format!("run-{now}-{}", std::process::id())))?;
    let mut entering = vec![name.clone()];
    if !command.is_empty() {
        entering.push("--".to_string());
        entering.extend_from_slice(command);
    }
    let ended = enter(&entering, !take, false);
    let apart = |name: &String| {
        if let Err(why) = boxes::remove(std::slice::from_ref(name), None) {
            eprintln!("{name} is still there: {why}. `cardboard rm {name}` removes it");
        }
    };
    let why_not = match &ended {
        _ if !take => None,
        Err(_) => None,
        Ok(boxes::Ended { code, .. }) if *code != 0 => Some(format!("the command ended with {code}")),
        Ok(_) if sandbox::stopped() => Some("the command was stopped".to_string()),
        Ok(boxes::Ended { over: true, .. }) => Some("the command went over a limit".to_string()),
        Ok(_) => {
            let kept = &name.replacen("run-", "kept-", 1);
            let renamed = boxes::rename(&name, kept).map_err(|why| {
                format!("what the command changed was not written: {why}. It is in the box {name} until the next `cardboard run`: `cardboard fork {name} NEW` keeps it")
            });
            let taken = renamed.and_then(|()| {
                unpacked(kept, 0, None, None, also).map_err(|why| {
                    format!("{why}. What the command changed is kept in the box {kept}: `cardboard unpack {kept}`")
                })
            });
            let Unpacked { into, written, deleted, left } = match taken {
                Ok(taken) => taken,
                Err(why) => {
                    wrong(&why);
                    return Ok(NOT_UNPACKED);
                }
            };
            let files = cardboard::count::of(written, "file");
            eprintln!("written into {}: {files}, and {deleted} deleted", into.display());
            if left == Also::default() {
                apart(kept);
                return Ok(0);
            }
            eprintln!(
                "what was left out is kept in the box {kept}: `cardboard unpack {kept} --left-out` writes it into the folder, and \
                 `cardboard rm {kept}` throws it away"
            );
            return Ok(0);
        }
    };
    apart(&name);
    match (why_not, ended) {
        (Some(why), Ok(ended)) => {
            eprintln!("nothing was written into the folder: {why}");
            Ok(if ended.code == 0 { NOT_UNPACKED } else { ended.code })
        }
        (_, ended) => ended.map(|ended| ended.code),
    }
}

/// What `cardboard run --unpack` ends with when the command ended with 0 and nothing of it was written all the same.
pub const NOT_UNPACKED: i32 = 125;

/// A box that was created.
struct Created {
    name: String,
    /// What the agent in it is started with, where there is one.
    then: String,
    /// What is done in it is to be taken out of it once it is done.
    take: bool,
    /// Also what is run outside unasked.
    also: Also,
}

/// Creates a box as the words say: under the name among them, or for one command, under the name it is given.
fn create_as(words: &[String], once: Option<String>) -> Result<Created, String> {
    let verb = if once.is_some() { "run" } else { "create" };
    let (mut name, mut image, mut of, mut same_path, mut frozen, mut boundary) = (None, None, None, false, false, None);
    let (mut take, mut also, mut signed_by) = (false, Also::default(), None);
    let (mut agent, mut git_author, mut fresh) = (None, false, false);
    let (mut with, mut caches): (Vec<String>, Vec<boxes::Shows>) = (vec![], vec![]);
    let all = words;
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--cache" => caches.push(boxes::Shows::read(value(&mut words, w)?)?),
            option if WITH_A_VALUE.contains(&option) => with.extend([w.clone(), value(&mut words, w)?.clone()]),
            option if WITHOUT.contains(&option) => with.push(w.clone()),
            "--image" => image = Some(value(&mut words, w)?),
            "--signed-by" => signed_by = Some(cardboard::signed::Key::read(value(&mut words, w)?)?),
            "--dir" => of = Some(value(&mut words, w)?),
            "--same-path" => same_path = true,
            "--frozen" => frozen = true,
            "--boundary" => boundary = Some(value(&mut words, w)?),
            "--agent" => agent = Some(agents::read(value(&mut words, w)?)?),
            "--git-author" => git_author = true,
            "--fresh" => fresh = true,
            "--unpack" if once.is_some() => take = true,
            "--git-settings" if once.is_some() => also.git = true,
            "--settings" if once.is_some() => also.others = true,
            _ if !w.starts_with('-') && once.is_some() => {
                return Err(put_dashes(verb, all, all.len() - words.len() - 1));
            }
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(does_not_know(w, verb)),
        }
    }
    if let Some(agent) = &mut agent {
        let to_sign_in: Vec<String> =
            agent.signs_in(&with).iter().flat_map(|host| ["--allow".to_string(), host.clone()]).collect();
        agent.with.extend(to_sign_in);
    }
    if let (None, Some(name)) = (&once, name) {
        boxes::stays(name)?;
    }
    let name = &once.or(name.cloned()).ok_or_else(|| format!("name the box: {}", how(verb)))?;
    if take && of.is_none() {
        return Err("--unpack writes what the command changed into the folder it worked on: name that with --dir".into());
    }
    if also != Also::default() && !take {
        let option = if also.git { "--git-settings" } else { "--settings" };
        return Err(format!("{option} says what --unpack brings: write both, or neither"));
    }
    if signed_by.is_some() && (image.is_none() || agent.is_some()) {
        return Err("--signed-by is the key of the image that is named with --image. For a box with an agent in it, fetch \
             that image first: `cardboard image pull IMAGE --signed-by KEY`"
            .into());
    }
    let folder = of.map(|dir| Path::new(dir.as_str()));
    if git_author {
        with.extend(author(folder)?);
    }
    let by_itself = std::env::var(boxes::BOUNDARY).ok().filter(|kind| !kind.is_empty());
    let for_an_agent = agent.as_ref().map(|_| boxes::STRONGEST);
    let boundary = boundary.or(by_itself.as_ref()).map(String::as_str).or(for_an_agent);
    let of_agent = agent.iter().flat_map(|agent| agent.with.iter().cloned());
    let (flags, enters) = ((same_path, frozen), of_agent.chain(with.iter().cloned()).collect::<Vec<_>>());
    if fresh && agent.is_none() {
        return Err("--fresh installs an agent anew: name it with --agent".into());
    }
    if boundary == Some(boxes::STRONGEST) {
        kept(&enters, verb)?;
        boxes::askable(name, image.map(String::as_str), folder, flags, Some(boxes::NAMESPACES), (&enters, &caches))?;
    }
    let boundary = boxes::strongest(name, boundary, &enters);
    let Some(agent) = agent else {
        let with = kept(&with, verb)?;
        let on = image.map(|image| boxes::On { image, signed_by: signed_by.as_ref() });
        boxes::create(name, on, folder, flags, boundary, (&with, &caches))?;
        return Ok(Created { name: name.clone(), then: String::new(), take, also });
    };
    let with = kept(&[agent.with.clone(), with].concat(), verb)?;
    let mut lots = vec![];
    for lot in agent.lots.iter().filter(|lot| !lot.steps.is_empty()) {
        let steps = lot.steps.iter().map(|step| {
            let mut words: Vec<String> = step.from.iter().flat_map(|host| ["--allow".to_string(), host.clone()]).collect();
            words.extend(step.as_root.then(|| "--as-root".to_string()));
            let mut read = Entered::default();
            entered(&mut read, &words, verb).and_then(|()| room(read)).map(|room| (step, room))
        });
        let steps = steps.collect::<Result<Vec<_>, String>>().map_err(|why| format!("--agent {}: {why}", lot.called))?;
        lots.push((lot, steps));
    }
    let base = image.map_or(agent.image.as_str(), String::as_str);
    boxes::askable(name, Some(base), folder, flags, boundary, (&with, &caches))?;
    if image.is_none() && image::of_somebody(base) {
        return Err(format!(
            "--agent: it names your image {base}, which has the home folder of a box in it. A file does not say that: \
             name the image yourself, with --image {base}"
        ));
    }
    let (mut on, mut standing, mut installed) = (base.to_string(), vec![], vec![]);
    for (lot, steps) in &lots {
        let how = serde_json::json!({"image": on, "steps": lot.steps}).to_string();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let agent = image::Installed { called: lot.called.clone(), how, when: now.as_millis() as u64 };
        let (image, held) = with_agent(name, &on, &agent, steps, fresh, boundary.filter(|kind| *kind == boxes::VM))?;
        on = image;
        standing.push(held);
        installed.push(agent);
    }
    boxes::create(name, Some(boxes::On { image: &on, signed_by: None }), folder, flags, boundary, (&with, &caches))?;
    says_what_it_can_read(name, folder, &with);
    if let Some(key) = agent.could_have(&with, |name| std::env::var_os(name).is_some_and(|value| !value.is_empty())) {
        eprintln!(
            "{name}: your shell has a key for this agent, which is not in the box. Create the box with --secret-only {key} to have the \
             agent use it and never hold it, in place of a sign-in"
        );
    }
    drop(standing);
    for agent in installed.iter().rev() {
        image::supersedes(agent)?;
    }
    Ok(Created { name: name.clone(), then: agent.then, take, also })
}

/// Says which files at the top of an agent's folder look like they hold what is nobody else's, and are not hidden from it.
fn says_what_it_can_read(name: &str, folder: Option<&Path>, with: &[String]) {
    const NAMES: [&str; 9] =
        [".env", ".netrc", ".pypirc", "credentials.json", "id_rsa", "id_ed25519", "id_ecdsa", "secrets.json", "secrets.yml"];
    const PLAIN: [&str; 5] = [".example", ".sample", ".template", ".dist", ".defaults"];
    let secret = |file: &str| {
        let of_settings = file.starts_with(".env.") && !PLAIN.iter().any(|end| file.ends_with(end));
        NAMES.contains(&file) || of_settings || file.ends_with(".pem") || file.ends_with(".key")
    };
    let hidden = |file: &str| {
        with.windows(2).any(|two| two[0] == "--hide" && boxes::hidden(&two[1]).is_ok_and(|path| path == Path::new(file)))
    };
    let all = folder.and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten();
    let mut seen: Vec<String> = all.filter_map(|entry| entry.file_name().into_string().ok()).collect();
    seen.retain(|file| secret(file) && !hidden(file));
    seen.sort();
    if let Some(first) = seen.first() {
        let options: Vec<String> = seen.iter().flat_map(|file| ["--hide".to_string(), file.clone()]).collect();
        let (files, is) = (cardboard::record::as_typed(&seen), if seen.len() == 1 { first.as_str() } else { "them" });
        eprintln!(
            "{name}: every command in the box can read {files}. To keep {} out, create the box with {}",
            cardboard::record::safe(is),
            cardboard::record::as_typed(&options)
        );
    }
}

/// The image an agent is installed in, held so that it stays: the one that is here from the last time it was
/// installed in the same way, or one that is made now, of a box that is created for that and removed.
fn with_agent(
    name: &String,
    base: &str,
    agent: &image::Installed,
    steps: &[(&agents::Step, boxes::Room)],
    fresh: bool,
    boundary: Option<&str>,
) -> Result<(String, std::fs::File), String> {
    let standing = image::standing()?;
    if let Some(here) = image::installed(&agent.how)?.filter(|_| !fresh) {
        let (called, when, image) = (&agent.called, here.made, here.name);
        eprintln!("{name}: {called} as it was installed on {when} (the image {image}); --fresh installs it anew");
        return Ok((image, standing));
    }
    drop(standing);
    _ = sandbox::Cgroups::for_a_box(Path::new(""))?;
    boxes::clear_passing();
    let installing = &format!("installing-{}-{}", agent.when, std::process::id());
    boxes::create(installing, Some(boxes::On { image: base, signed_by: None }), None, (false, false), boundary, (&[], &[]))?;
    let install = || -> Result<(String, std::fs::File), String> {
        for (step, room) in steps {
            eprintln!("{name}: {}", step.what);
            let ended = aside(|| boxes::run(installing, room, &step.run)).map(|ended| ended.code);
            if ended != Ok(0) {
                let why = ended.map_or_else(|why| why, |code| format!("it ended with {code}"));
                return Err(format!("{} could not be put into {name}, so no box was made: {why}", step.what));
            }
        }
        let claimed = image::claimed_for_agent(&agent.called)?;
        let (image, standing) = (claimed.name.clone(), image::standing()?);
        boxes::as_image(installing, claimed, true, Some(agent.clone()))?;
        Ok((image, standing))
    };
    let installed = install();
    if let Err(why) = boxes::remove(std::slice::from_ref(installing), None) {
        eprintln!("{name}: the box it was installed in is still there: {why}. `cardboard rm {installing}`");
    }
    installed
}

/// Who git takes you for, as variables for every command in a box: the name and the address that a commit made in
/// `folder`, or anywhere when there is none, would carry.
fn author(folder: Option<&Path>) -> Result<Vec<String>, String> {
    let asked = |key: &str| -> Result<String, String> {
        let mut git = std::process::Command::new("git");
        if let Some(folder) = folder {
            git.arg("-C").arg(folder);
        }
        let said = git.args(["config", "--get", key]).output().map_err(|e| format!("--git-author: git: {e}"))?;
        let value = String::from_utf8_lossy(&said.stdout).trim().to_string();
        match value.is_empty() {
            false => Ok(value),
            true => Err(format!(
                "--git-author: git has no {key} for you here; `git config --global {key} ...` gives it one, or leave \
                 out --git-author"
            )),
        }
    };
    let (name, email) = (asked("user.name")?, asked("user.email")?);
    let variables = [
        ("GIT_AUTHOR_NAME", &name),
        ("GIT_AUTHOR_EMAIL", &email),
        ("GIT_COMMITTER_NAME", &name),
        ("GIT_COMMITTER_EMAIL", &email),
    ];
    Ok(variables.iter().flat_map(|(variable, value)| ["--env".to_string(), format!("{variable}={value}")]).collect())
}

/// Runs something with what it writes to standard output sent to standard error.
fn aside<T>(run: impl FnOnce() -> T) -> T {
    // SAFETY: standard output is put aside, standard error is put in its place, and afterwards it is put back.
    unsafe {
        let kept = libc::dup(1);
        libc::dup2(2, 1);
        let ended = run();
        libc::dup2(kept, 1);
        libc::close(kept);
        ended
    }
}

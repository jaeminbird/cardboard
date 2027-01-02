//! `cardboard doctor`: what this machine has for each way of holding a box, and what it lacks.

use super::*;

/// The first line of what a program says of itself.
fn first_line(program: &str, word: &str) -> Option<String> {
    let o = std::process::Command::new(program).arg(word).stderr(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().next().map(|line| line.trim().to_string()).filter(|_| o.status.success())
}

/// `cardboard doctor`: what this machine has for each way of holding a box.
pub fn doctor(words: &[String]) -> Result<i32, String> {
    let json = json_alone("doctor", words)?;
    let limits = sandbox::Cgroups::here().or_else(|_| {
        let scope = ["--user", "--scope", "--quiet", "--property", "Delegate=yes", "--", "true"];
        match std::process::Command::new("systemd-run").args(scope).output() {
            Ok(tried) if tried.status.success() => sandbox::Cgroups::claim(),
            Ok(tried) => Err(format!("systemd-run: {}", String::from_utf8_lossy(&tried.stderr).trim())),
            Err(e) => Err(format!("systemd-run: {e}")),
        }
    });
    let mut missing = 0;
    let mut line = |state: &str, what: &str, how: &str| {
        if json {
            say(&told(serde_json::json!({"state": state, "what": what, "how": (!how.is_empty()).then_some(how)})));
        } else {
            say(&format!("{state:<8} {what}"));
            for more in how.lines() {
                say(&format!("           {more}"));
            }
        }
        missing += usize::from(state == "missing");
    };
    line("ok", &format!("Linux {}", first_line("uname", "-r").unwrap_or_default()), "");
    match sandbox::maker() {
        Ok(maker) => match &maker.carried {
            Some(why) => line("ok", &format!("{}, the one cardboard carries: {why}", maker.version), ""),
            None => line("ok", &maker.version, ""),
        },
        Err(e) => line("missing", &e, "install bubblewrap 0.11 or later: it makes the sandboxes"),
    }
    if sandbox::maker().is_ok() {
        match sandbox::probe(None) {
            Ok(()) => {
                line("ok", "a sandbox starts: user namespaces work", "");
                if let Some(store) = boxes::store_that_holds_no_box() {
                    line(
                        "missing",
                        &format!(
                            "a box on an image or on a folder: cardboard keeps its boxes in {}, on the file system of a \
                             container, and none can lie over that",
                            store.display()
                        ),
                        "set XDG_DATA_HOME to a folder on a volume",
                    );
                }
            }
            Err(e) => line(
                "missing",
                &format!("a sandbox does not start: {e}"),
                "user namespaces are switched off for a program like this one. On Ubuntu 24.04 and later:\n\
                 sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0\n\
                 A box held by Landlock, inside a container or out of one, needs none",
            ),
        }
    }
    match limits {
        Ok(_) => line("ok", "limits: a cgroup of this user's own", ""),
        Err(e) => line(
            "note",
            &format!("limits: no cgroup for this user: {e}"),
            "a systemd user session gives one: `systemctl --user status` should answer.\n\
             A box runs without one: cardboard then looks at its memory and its processes four times a second",
        ),
    }
    match sandbox::starts_anywhere() {
        Ok(()) => line("ok", "a box on an image: this program starts where this machine's libraries are not", ""),
        Err(e) => line("note", &format!("a box on an image: {e}"), ""),
    }
    let tools: Vec<&str> = ["curl", "tar"].into_iter().filter(|tool| first_line(tool, "--version").is_none()).collect();
    match tools.is_empty() {
        true => line("ok", "fetching an image by its name: curl and tar are here", ""),
        false => line("note", &format!("fetching an image by its name: {} is not installed", tools.join(" and ")), ""),
    }
    match first_line("pasta", "--version") {
        Some(_) => line("ok", "a box with the whole network, by --network: pasta is here", ""),
        None => line(
            "note",
            "a box with the whole network, by --network: pasta is not installed",
            "install the package passt. A box that is given its hosts by --allow needs none, and `--allow '*'` is every host",
        ),
    }
    match first_line("diff", "--version") {
        Some(_) => line("ok", "a box's work as a patch: diff is here", ""),
        None => line("note", "a box's work as a patch: diff is not installed", ""),
    }
    match sandbox::landlock::there() {
        Ok(version) => {
            let lacks = sandbox::landlock::lacks(version).map_or(String::new(), |lacks| format!("; {lacks}"));
            let how = "a box is held by it where namespaces are forbidden, when it is created with --boundary landlock";
            line("ok", &format!("Landlock is here, in its version {version}: {how}{lacks}"), "");
            match sandbox::landlock::answers() {
                true => {
                    line("ok", "in such a box, a file's mode, owner and times and a watch on it are answered outside", "")
                }
                false => line(
                    "note",
                    "in such a box, a file's mode, owner and times are not changed and nothing is watched: those calls are \
                     refused here and not answered. Either something listens for every program's calls on this machine \
                     already, as WSL 2 does, and the kernel takes one listener; or this machine lets no program read \
                     another's memory; or CARDBOARD_CALLS says so",
                    "",
                ),
            }
        }
        Err(why) => line("note", &format!("no box can be held by Landlock: {why}"), ""),
    }
    let vm = sandbox::vm::there();
    match &vm {
        Ok(_) => {
            let by_itself = match sandbox::vm::was_tried() {
                Ok(()) => "one for an --agent has it by itself, and any other with --boundary vm",
                Err(_) => {
                    "with --boundary vm alone, since nobody has tried one on a processor like this one's: a box for an --agent \
                     shares this machine's kernel"
                }
            };
            line("ok", &format!("a box with a kernel of its own, in a virtual machine: {by_itself}"), "");
        }
        Err(why) => line(
            "note",
            &format!("no box with a kernel of its own yet: {why}"),
            match sandbox::vm::is_fetched_for_an_agent() {
                true => "The first box for an --agent fetches that by itself, and has a kernel of its own then",
                false => "Until then a box for an --agent shares this machine's kernel, as any other does",
            },
        ),
    }
    let alone = sandbox::landlock::there().is_ok();
    match (json, missing, alone) {
        (true, ..) => {
            say(&told(serde_json::json!({"boxes": missing == 0, "by_landlock": alone, "by_vm": missing == 0 && vm.is_ok()})))
        }
        (false, 0, _) => say("this machine can hold boxes"),
        (false, _, true) => say("this machine can hold boxes created with --boundary landlock, and no other kind yet"),
        (false, _, false) => say("this machine can't hold boxes yet"),
    }
    Ok(if missing == 0 || alone { 0 } else { 3 })
}

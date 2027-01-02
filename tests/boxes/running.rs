//! A command in a box: joining, standard input and output, a stop, a port, one that is not waited for.

use super::*;
use std::io::Write;
use std::process::Stdio;

#[test]
fn a_second_command_joins_a_running_box_and_a_value_stays_outside() {
    let dir = base("joined");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    let running = dir.join("data/cardboard/boxes/a/cgroup");

    // While root's command runs, a second one joins its sandbox: it is root too, sees what the first wrote, and is
    // answered as root is.
    let mut first = started(&dir, "a", &["--as-root"], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "id"]), ("0".to_string(), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/usr/bin/joined", "by the second"]).0, "written");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "give", "/usr/bin/joined", "33"]).0, "given, and it belongs to 0");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/said"]).0, "from the folder");
    // It takes a variable of its own, and nothing that shapes the sandbox, which is the first command's.
    assert_eq!(inside(&dir, "a", &["--env", "MINE=1"], &["/bin/probe", "env", "MINE"]).0, "1");
    let (said, code) = inside(&dir, "a", &["--memory", "64"], &["/bin/probe", "id"]);
    assert!(
        code == Some(4) && said.contains("another one joins its sandbox") && said.contains("leave out --memory"),
        "{said}"
    );
    // A box that is running is not removed.
    let o = cardboard(&dir, &["rm", "a"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("a is running a command, so nothing was removed"), "{}", err(&o));
    // Ended as Ctrl-C or `kill` ends it: the sandbox goes with it, and the box is idle again.
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/bin/joined"]).0, "by the second");

    // A value that is named as a secret is not in the box: the command finds a stand-in, the same one every time.
    let secret = |name: &str| {
        let mut c = Command::new(&built().0);
        c.args(["exec", name, "--secret", "TOKEN@api.example.com", "--", "/bin/probe", "env", "TOKEN"]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap()
    };
    let (once, again) = (out(&secret("a")), out(&secret("a")));
    assert!(once.starts_with("cardboard-stand-in-") && once == again && !once.contains("real"), "{once}{again}");
    // For such a command the box's list of authorities was this side's. The next command, which has no value to
    // use, finds its system's own list again, and not the empty file the other list was laid over.
    assert_eq!(
        inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/ssl/certs/ca-certificates.crt"]).0,
        "the image's own list"
    );
    // What does not go together is said before anything runs.
    for (options, why) in [
        (vec!["--secret", "TOKEN@api.example.com", "--network"], "with the whole network open nothing stands on that way"),
        (
            vec!["--request", "GET api.example.com/x", "--allow", "api.example.com"],
            "on the list of hosts as a whole and under --request",
        ),
        (vec!["--secret", "MISSING@api.example.com"], "this shell has no variable MISSING"),
        (vec!["--cpus", "none"], "--cpus none: give how many"),
    ] {
        let mut c = Command::new(&built().0);
        c.args([&["exec", "a"][..], &options, &["--", "/bin/probe", "id"]].concat());
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap();
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{options:?}: {}", err(&o));
        assert!(!err(&o).contains("the real value"));
    }
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_folder_is_shown_at_its_own_path_and_a_commands_input_and_output_are_its_own() {
    let dir = base("same");
    let (linux, repo) = (dir.join("linux"), fs::canonicalize(dir.join("repo")).unwrap());
    let at = repo.to_str().unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert_eq!(said(&["create", "a", "--image", "small", "--dir", at, "--same-path"]), ("created: a".to_string(), Some(0)));

    // A command starts in the folder, at the path the folder has out here, and reads and writes it there. What it
    // writes is the box's, as it is at /work, and at /work there is nothing.
    assert_eq!(probe("a", &["where"]), at);
    assert_eq!(probe("a", &["read", &format!("{at}/said")]), "from the folder");
    assert_eq!(probe("a", &["write", &format!("{at}/new"), "by the box"]), "written");
    assert_eq!(probe("a", &["there", "/work/said"]), "false");
    assert!(!repo.join("new").exists(), "what the box wrote reached the folder");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "where"]).0, at);
    let listed = said(&["list"]).0;
    assert!(listed.contains(&format!("on the image small, with {at} at its own path")), "{listed}");
    // The folders that lead to it were made in the box's system for the mount, and are no part of what a mark seals.
    assert_eq!(said(&["tape", "a"]).0, "a@1");
    let layers = dir.join("data/cardboard/layers");
    let sealed: Vec<PathBuf> = fs::read_dir(&layers).unwrap().map(|layer| layer.unwrap().path()).collect();
    assert!(sealed.len() == 1 && sealed[0].join("work/new").exists() && !sealed[0].join("system").exists(), "{sealed:?}");
    // A fork shows it at the same path, and so does a command that joins a running one.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!(probe("b", &["read", &format!("{at}/new")]), "by the box");
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &["where"]), at);

    // What a command is given to read is what it reads, and what it writes is all there is on standard output:
    // every byte there is, and more of them than a pipe holds. A command that joins is given the same.
    let bytes: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
    let o = fed(&dir, "a", &["/bin/probe", "pass"], &bytes);
    assert!(o.stdout == bytes && o.stderr.is_empty() && o.status.code() == Some(0), "joined: {}", err(&o));
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    let o = fed(&dir, "a", &["/bin/probe", "pass"], &bytes);
    assert!(o.stdout == bytes && o.stderr.is_empty() && o.status.code() == Some(0), "{}", err(&o));
    // It ends as the command ends, and cardboard adds no word of its own to either.
    let o = fed(&dir, "a", &["/bin/probe", "end", "7"], b"");
    assert!(o.stdout.is_empty() && o.stderr.is_empty() && o.status.code() == Some(7), "{}", err(&o));

    // A box on this machine's programs shows the folder the same way.
    assert!(cardboard(&dir, &["create", "plain", "--dir", at, "--same-path"]).status.success());
    assert_eq!(inside(&dir, "plain", &[], &["sh", "-c", "pwd && cat said"]).0, format!("{at}\nfrom the folder"));
    // A folder in /tmp lies in the box's own /tmp, which is still the box's around it.
    let tmp = std::env::temp_dir().join(format!("cardboard-same-{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let tmp = fs::canonicalize(&tmp).unwrap();
    fs::write(tmp.join("said"), "from a folder in /tmp\n").unwrap();
    assert!(
        cardboard(&dir, &["create", "t", "--image", "small", "--dir", tmp.to_str().unwrap(), "--same-path"])
            .status
            .success()
    );
    assert_eq!(probe("t", &["where"]), tmp.to_str().unwrap());
    assert_eq!(probe("t", &["read", "said"]), "from a folder in /tmp");
    assert_eq!(probe("t", &["write", "/tmp/beside", "the box's own"]), "written");
    assert!(!Path::new("/tmp/beside").exists());

    let outer = dir.to_str().unwrap();
    for (words, why) in [
        (vec!["create", "x", "--same-path"], "name the folder with --dir"),
        (vec!["create", "x", "--dir", "/usr/bin", "--same-path"], "/usr/bin lies in /usr, which is a box's own"),
        (vec!["create", "x", "--dir", "/", "--same-path"], "would lie over /proc"),
        (vec!["exec", "a", "--tool", outer, "--", "true"], "the two would lie over each other"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    assert!(cardboard(&dir, &["rm", "a", "b", "plain", "t"]).status.success());
    fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn a_command_that_is_written_wrong_is_answered_with_how_it_is_written() {
    let dir = base("written-wrong");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)), o.status.code())
    };
    for (words, why) in [
        (&["list"][..], "there is no box yet: `cardboard create BOX --dir DIR` makes one"),
        (&["image", "list"], "no image is here"),
        (&["cache", "list"], "no cache holds anything"),
        (&["usage"], "no box runs a command now"),
    ] {
        let (text, code) = said(words);
        assert!(code == Some(0) && text.starts_with(why), "{words:?}: {text}");
        let json = said(&[words, &["--json"]].concat());
        assert_eq!(json, (String::new(), Some(0)), "{words:?}, for a program");
    }
    assert!(cardboard(&dir, &["create", "fix", "--memory=512", "--env=A=b=c"]).status.success());
    assert_eq!(said(&["config", "fix"]).0.trim(), "fix runs every command with: --memory 512 --env A=b=c");
    let (text, _) = said(&["list"]);
    assert!(text.starts_with("fix  idle     2"), "{text}");
    for (words, why) in [
        (&["tape"][..], "write it as `cardboard tape BOX [WORDS]...`"),
        (&["fork", "fix"], "write it as `cardboard fork BOX NEW`"),
        (&["list", "fix"], "write it as `cardboard list [--json]`"),
        (&["mcp", "x"], "write it as `cardboard mcp`"),
        (&["tpae", "fix"], "did you mean `cardboard tape`?"),
        (&["ps"], "did you mean `cardboard list`?"),
        (&["paint"], "`paint` is not something cardboard does; `cardboard help` says what is"),
        (&["exec", "fxi", "--", "true"], "no box called fxi; did you mean `fix`?"),
        (&["exec", "fix", "--memroy", "5", "--", "true"], "don't know `--memroy`; did you mean `--memory`?"),
        (&["exec", "fix", "--env=A=b", "ls", "-l"], "put `--` before the command: `cardboard exec fix --env A=b -- ls -l`"),
        (&["run", "--memory", "512", "ls"], "put `--` before the command: `cardboard run --memory 512 -- ls`"),
        (&["start", "fix", "--name", "web", "npm", "run"], "`cardboard start fix --name web -- npm run`"),
        (&["start", "fix", "--memroy", "5", "--", "true"], "`cardboard help start` says all it takes"),
        (
            &["config", "fix", "memory", "2048"],
            "don't know `memory`: cardboard config BOX [--boundary strongest|vm|namespaces] [OPTIONS]",
        ),
        (&["race", "fix", "--ways", "2", "a", "b", "--", "true"], "don't know `a`: cardboard race BOX"),
        (&["help", "image", "pull"], "cardboard image pull IMAGE"),
        (&["audit", "--check", "--file=/no/such"], "/no/such is not a file"),
        (&["rm", "fix", "--force"], "don't know `--force`: cardboard rm BOX..."),
        (&["status", "fix"], "nothing was changed"),
    ] {
        let (text, _) = said(words);
        assert!(text.contains(why), "{words:?}: {text}");
    }
    // What stands after `--`, after an option as its value, or in the words of a mark is left as it was written.
    assert_eq!(said(&["exec", "fix", "--env", "--memory=5", "--", "sh", "-c", "env"]).1, Some(0));
    assert_eq!(said(&["exec", "fix", "--", "echo", "--memory=5"]).0, "--memory=5\n");
    assert_eq!(said(&["exec", "fix", "--", "sh", "-c", "echo > new"]).1, Some(0));
    assert_eq!(said(&["tape", "fix", "with", "--memory=5"]).0, "fix@1\n");
    assert!(said(&["history", "fix"]).0.contains("\"with --memory=5\""));
    for word in ["version", "-V", "--version"] {
        assert_eq!(said(&[word]).0, format!("cardboard {}\n", env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn a_command_has_a_name_on_an_image_and_dnf_is_told_what_a_box_can_not_give() {
    let dir = base("names");
    let linux = dir.join("linux");
    let users = "root:x:0:0:root:/root:/bin/sh\nuser:x:77:77::/srv:/bin/sh\n";
    fs::write(linux.join("etc/passwd"), users).unwrap();
    fs::create_dir_all(linux.join("etc/dnf/libdnf5.conf.d")).unwrap();
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    let probe = |options: &[&str], words: &[&str]| inside(&dir, "a", options, &[&["/bin/probe"], words].concat()).0;
    let (user, group) = (probe(&[], &["id"]), out(&Command::new("id").arg("-g").output().unwrap()));
    let group = group.trim();
    let listed = format!("user-{user}:x:{user}:{group}::/home/user:/bin/sh\n{users}");
    assert_eq!(probe(&[], &["read", "/etc/passwd"]), listed.trim());
    assert_eq!(probe(&["--allow", "example.com"], &["read", "/etc/passwd"]), listed.trim());
    assert_eq!(probe(&[], &["read", "/etc/group"]), format!("user:x:{group}:\nroot:x:0:"));
    // Root has the image's own, may write it, as a package does that brings a user, and the next command sees it.
    assert_eq!(probe(&["--as-root"], &["read", "/etc/passwd"]), users.trim());
    let more = "root:x:0:0:root:/root:/bin/sh\npostgres:x:26:26::/srv:/bin/sh";
    assert_eq!(probe(&["--as-root"], &["write", "/etc/passwd", more]), "written");
    assert_eq!(probe(&[], &["read", "/etc/passwd"]), format!("user:x:{user}:{group}::/home/user:/bin/sh\n{more}"));
    // dnf is told where the system has a folder that it reads, and root installs, and nowhere else.
    let (told, aliases) = ("/etc/dnf/libdnf5.conf.d/cardboard.conf", "/etc/dnf/aliases.d");
    assert_eq!(probe(&["--as-root"], &["read", told]), "[main]\ntsflags=nocaps");
    assert_eq!((probe(&[], &["there", told]), probe(&["--as-root"], &["there", aliases])), ("false".into(), "false".into()));
    // None of it is the box's work.
    assert_eq!(probe(&["--as-root"], &["there", told]), "true");
    assert!(cardboard(&dir, &["tape", "a"]).status.success());
    let changed = out(&cardboard(&dir, &["status", "a"]));
    assert!(changed.contains("etc/passwd") && !changed.contains("dnf") && !changed.contains("etc/group"), "{changed}");
    let layers = Command::new("find").arg(dir.join("data/cardboard/layers")).args(["-name", "*dnf*"]).output().unwrap();
    assert_eq!(out(&layers), "");
}

#[test]
fn a_command_that_can_not_be_started_says_why_and_ends_as_a_shell_has_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = base("not-started");
    let repo = dir.join("repo");
    for (name, text, mode) in
        [("no-loader", "#!/no/such/shell\n", 0o755), ("no-right", "#!/bin/sh\n", 0o644), ("no-program", "\u{1}\u{2}", 0o755)]
    {
        fs::write(repo.join(name), text).unwrap();
        fs::set_permissions(repo.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    assert!(cardboard(&dir, &["create", "a", "--dir", repo.to_str().unwrap()]).status.success());
    let tries = || {
        for (words, want, why) in [
            ("not-there", 127, "there is no such program in this box"),
            ("/work/not-there", 127, "there is no such program in this box"),
            ("/work/no-loader", 127, "the program that its first line names, is not in this box"),
            ("/work/no-right", 126, "`chmod +x`"),
            ("/work/no-program", 126, "no program for this machine"),
            ("./no-loader", 127, "the program that its first line names, is not in this box"),
            ("./not-there", 127, "there is no such program in this box"),
            ("/work", 126, "it is a folder"),
        ] {
            let (said, code) = inside(&dir, "a", &[], &[words]);
            assert!(code == Some(want) && said.starts_with(words) && said.contains(why), "{words}: {code:?} {said}");
        }
    };
    tries();
    let mut first = started(&dir, "a", &[], &["sleep", "30"]);
    until("the first command to run", || dir.join("data/cardboard/boxes/a/cgroup").exists());
    tries();
    assert!(cardboard(&dir, &["stop", "a"]).status.success());
    first.wait().unwrap();
}

#[test]
fn somebody_at_a_terminal_in_a_box_has_all_that_a_terminal_has() {
    let dir = base("terminal");
    let sits = |name: &str| {
        let sits = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/boxes/terminal.py");
        let mut c = Command::new("python3");
        c.arg(sits).arg(&built().0).arg(name);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.output().unwrap();
        assert_eq!((out(&o).trim(), o.status.code()), ("all as at any terminal", Some(0)), "{name}: {}", err(&o));
    };
    for name in ["first", "joined"] {
        assert!(cardboard(&dir, &["create", name]).status.success());
    }
    let mut runs = started(&dir, "joined", &[], &["sleep", "60"]);
    until("the first command to run", || dir.join("data/cardboard/boxes/joined/cgroup").exists());
    std::thread::scope(|both| {
        both.spawn(|| sits("first"));
        sits("joined");
    });
    assert!(cardboard(&dir, &["stop", "joined"]).status.success());
    runs.wait().unwrap();
}

#[test]
fn a_box_on_an_image_runs_with_a_cgroup_and_without_one_by_turns() {
    let dir = base("by-turns");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    for (group, root) in [("none", false), ("", false), ("none", true), ("none", false), ("", true), ("", false)] {
        let mut c = Command::new(&built().0);
        c.args(["exec", "a"]).args(root.then_some("--as-root")).args(["--", "/bin/probe", "id"]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("CARDBOARD_CGROUP", group);
        let o = c.stdin(std::process::Stdio::null()).output().unwrap();
        assert_eq!(
            (o.status.code(), out(&o).trim() == "0"),
            (Some(0), root),
            "{group:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

#[test]
fn root_in_a_box_may_replace_the_file_that_says_the_time_zone() {
    let dir = base("zone");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    // It is this machine's for a command that is not root, where this machine has one.
    let zone = |options: &[&str]| inside(&dir, "a", options, &["/bin/probe", "there", "/etc/localtime"]).0;
    assert_eq!(zone(&[]), Path::new("/etc/localtime").exists().to_string());
    // Packages that bring the time zones put a file in its place, as Python's do on Ubuntu, and no mount is in the way.
    assert_eq!(zone(&["--as-root"]), "false");
    let written = inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/etc/localtime", "the package's"]);
    assert_eq!(written, ("written".to_string(), Some(0)));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "read", "/etc/localtime"]).0, "the package's");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/localtime"]).0, "the package's");
    // It stays as it is through commands that are not root, a link as well, which is how a zone is mostly said.
    let top = dir.join("data/cardboard/boxes/a/system/top/etc/localtime");
    fs::remove_file(&top).unwrap();
    std::os::unix::fs::symlink("/etc/os", &top).unwrap();
    for options in [&[][..], &["--as-root"], &[]] {
        assert_eq!(inside(&dir, "a", options, &["/bin/probe", "read", "/etc/localtime"]).0, "the image's own");
    }
    assert!(out(&cardboard(&dir, &["status", "a"])).contains("/etc/localtime"));
}

#[test]
fn a_box_goes_by_its_own_name_and_does_not_know_this_machines() {
    let dir = base("own-name");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "Fix.it_2"]).status.success());
    assert!(cardboard(&dir, &["create", "on-image", "--image", "small"]).status.success());
    let here = out(&Command::new("uname").arg("-n").output().unwrap());
    let looks = "import socket; name = socket.gethostname(); print(name, socket.gethostbyname(name))";
    for options in [&[][..], &["--allow", "example.com"]] {
        assert_eq!(inside(&dir, "Fix.it_2", options, &["python3", "-c", looks]).0, "fix-it-2 127.0.0.1", "{options:?}");
    }
    let all = inside(&dir, "Fix.it_2", &[], &["sh", "-c", "cat /proc/sys/kernel/hostname /etc/hosts /proc/1/environ"]).0;
    assert!(!all.contains(here.trim()), "{all}");
    let hosts = inside(&dir, "on-image", &[], &["/bin/probe", "read", "/etc/hosts"]).0;
    assert!(hosts.starts_with("127.0.0.1 localhost on-image"), "{hosts}");
}

#[test]
fn a_shell_finishes_what_is_typed() {
    let dir = base("completions");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small:1", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["image", "add", "small:2", "--from", linux.to_str().unwrap()]).status.success());
    for name in ["fix", "fig"] {
        assert!(cardboard(&dir, &["create", name]).status.success());
    }
    assert_eq!(inside(&dir, "fix", &[], &["sh", "-c", "echo > new; echo made"]).0, "made");
    assert!(cardboard(&dir, &["tape", "fix"]).status.success());
    let bin = built().0.parent().unwrap();
    // What bash hands to such a function: the line, and its words, which end at a colon and at an equals sign too.
    let finished = |line: &str, breaks: &str| {
        let words = breaks.chars().fold(line.to_string(), |line, end| line.replace(end, &format!(" {end} ")));
        let last = if line.ends_with(' ') { " ''" } else { "" };
        let script = format!(
            "eval \"$(cardboard completions bash)\"; COMP_WORDBREAKS=' {breaks}'; COMP_LINE='{line}'; COMP_POINT=${{#COMP_LINE}}; COMP_WORDS=({words}{last}); \
             COMP_CWORD=$((${{#COMP_WORDS[@]}} - 1)); _cardboard; echo \"${{COMPREPLY[*]}}\""
        );
        let mut c = Command::new("bash");
        c.args(["--norc", "-c", &script]).current_dir(&dir);
        c.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()));
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
        format!("{}{}", out(&o), err(&o)).trim_end().to_string()
    };
    for (line, may_be) in [
        ("cardboard hi", "history"),
        ("cardboard cr", "create"),
        ("cardboard in f", "fig fix"),
        ("cardboard in fix --mem", "--memory"),
        ("cardboard exec fix --memory ", ""),
        ("cardboard rm fix ", "fig"),
        ("cardboard back fix ", "1"),
        ("cardboard image ", "add list pull rm save ship"),
        ("cardboard image rm small:", "1 2"),
        ("cardboard make new --image sm", "small:1 small:2"),
        ("cardboard make new --image small:2", "2"),
        ("cardboard make new --agent c", "claude"),
        ("cardboard make new --dir li", "linux"),
        ("cardboard make new --of li", "linux"),
        ("cardboard cache add n", "npm"),
        ("cardboard approve fix 1 --a", "--always"),
        ("cardboard help im", "image"),
        ("cardboard nothing ", ""),
    ] {
        assert_eq!(finished(line, ":="), may_be, "{line}");
    }
    // Somebody who has taken the colon out of what ends a word gets the whole name.
    assert_eq!(finished("cardboard image rm small:", "="), "small:1 small:2");
    for shell in ["zsh", "fish"] {
        assert!(out(&cardboard(&dir, &["completions", shell])).contains("cardboard completions words --"));
    }
}

#[test]
fn one_name_is_one_box_however_many_put_it_up_at_once() {
    let dir = base("at-once");
    let repo = dir.join("repo");
    let at_once = |words: &[&str]| -> Vec<(String, Option<i32>)> {
        std::thread::scope(|all| {
            let one = || {
                let o = cardboard(&dir, words);
                (format!("{}{}", out(&o), err(&o)), o.status.code())
            };
            let each: Vec<_> = (0..16).map(|_| all.spawn(one)).collect();
            each.into_iter().map(|one| one.join().unwrap()).collect()
        })
    };
    let one_alone = |said: Vec<(String, Option<i32>)>, what: &str| {
        let made = said.iter().filter(|(_, code)| *code == Some(0)).count();
        let refused =
            |text: &str| text.contains("there is a box called") || text.contains("is being created at this moment");
        assert!(made == 1 && said.iter().all(|(text, code)| *code == Some(0) || refused(text)), "{what}: {said:?}");
    };
    one_alone(at_once(&["create", "a", "--dir", repo.to_str().unwrap()]), "make");
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo kept > new; cat new"]).0, "kept");
    let forked = at_once(&["fork", "a", "b"]);
    assert_eq!(forked.iter().filter(|(_, code)| *code == Some(0)).count(), 1, "{forked:?}");
    assert_eq!(inside(&dir, "b", &[], &["cat", "new"]).0, "kept");
    assert_eq!(fs::read_dir(dir.join("data/cardboard/claimed")).unwrap().count(), 0);
}

#[test]
fn what_a_command_can_not_be_given_is_said_in_words() {
    use std::os::unix::ffi::OsStrExt;
    let dir = base("not-given");
    let folder = dir.join("goes");
    fs::create_dir(&folder).unwrap();
    assert!(cardboard(&dir, &["create", "a", "--dir", folder.to_str().unwrap()]).status.success());
    for (options, why) in [
        (["--cpus", "0.0001"], "--cpus 0.0001: give how many, such as 2 or 0.5, and 0.01 at least"),
        (["--cpus", "inf"], "--cpus inf: give how many"),
        (["--processes", "99999999999"], "4194304 is as many as the kernel has at all"),
    ] {
        let o = cardboard(&dir, &["exec", "a", options[0], options[1], "--", "true"]);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{options:?}: {}", err(&o));
    }
    // A word that is no text is said to be none, in place of a crash.
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--", "echo"]).arg(std::ffi::OsStr::from_bytes(b"\xffx"));
    let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
    assert!(o.status.code() == Some(4) && err(&o).contains(r#""\xFFx" is not text in UTF-8"#), "{}", err(&o));
    // The folder a box works on is gone: said by name, and what the box wrote still comes out. A command that joins one
    // that runs is not kept from it.
    assert!(cardboard(&dir, &["start", "a", "--", "sleep", "30"]).status.success());
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo mine > new; echo done"]).0, "done");
    fs::remove_dir(&folder).unwrap();
    assert_eq!(inside(&dir, "a", &[], &["cat", "new"]).0, "mine");
    assert!(cardboard(&dir, &["stop", "a"]).status.success());
    let o = cardboard(&dir, &["exec", "a", "--", "true"]);
    let why = format!("a works on the folder {}, which is not there any more", folder.display());
    assert!(o.status.code() == Some(4) && err(&o).contains(&why), "{}", err(&o));
    let other = dir.join("other");
    fs::create_dir(&other).unwrap();
    let o = cardboard(&dir, &["unpack", "a", "--to", other.to_str().unwrap()]);
    assert!(o.status.success() && fs::read_to_string(other.join("new")).unwrap() == "mine\n", "{}", err(&o));
}

#[test]
fn what_a_started_command_ended_with_is_known_afterwards() {
    let dir = base("ended-with");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let both = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    // One that is over at once: said here, unless this machine was too busy to see it end.
    let (told, why, code) = both(&["start", "a", "--", "sh", "-c", "echo no; exit 3"]);
    assert!((told.as_str(), why.as_str(), code) == ("", "no\n", Some(3)) || told == "started: a\n", "{told}{why}");
    until("it to be over", || both(&["logs", "a"]).1.contains("has ended"));
    assert_eq!(both(&["logs", "a"]), ("no\n".into(), "the command has ended with exit code 3\n".into(), Some(0)));
    // One that goes on, and one beside it under a name of its own.
    assert_eq!(both(&["start", "a", "--", "sh", "-c", "read x < /dev/null; sleep 30"]).0, "started: a\n");
    assert!(both(&["list"]).0.starts_with("a  running  "));
    assert_eq!(both(&["logs", "a"]).1, "the command is still running, and has printed nothing yet\n");
    assert_eq!(both(&["start", "a", "--name", "b", "--", "sh", "-c", "echo up; sleep 0.4; exit 4"]).0, "started: a b\n");
    assert_eq!(
        both(&["logs", "a", "b", "--follow"]),
        ("up\n".into(), "the command has ended with exit code 4\n".into(), Some(0))
    );
    let (_, why, code) = both(&["rm", "a"]);
    assert!(code == Some(4) && why.contains("`cardboard stop a` ends it"), "{why}");
    assert_eq!(both(&["stop", "a"]).0, "stopped: a\n");
    // A command that is waited for says how it ended to whoever waits, and is not taken for the one that was started.
    assert_eq!(both(&["exec", "a", "--", "sh", "-c", "exit 5"]).2, Some(5));
    assert_eq!(both(&["logs", "a"]).1, "the command has ended with exit code 143\n");
    // The first may have a name of its own.
    assert_eq!(both(&["start", "a", "--name", "b", "--", "sleep", "30"]).0, "started: a b\n");
    assert_eq!(both(&["stop", "a"]), ("stopped: a\n".into(), "it ended with exit code 143\n".into(), Some(0)));
    // With --stop a box goes whatever it runs, and none goes where one of the names is no box's.
    assert_eq!(both(&["start", "a", "--", "sleep", "30"]).0, "started: a\n");
    assert_eq!(both(&["rm", "a", "none", "--stop"]).2, Some(4));
    assert!(both(&["list"]).0.starts_with("a  running  "), "a box was stopped though nothing was to be removed");
    assert_eq!(both(&["rm", "a", "--stop"]), ("removed: a\n".into(), String::new(), Some(0)));
}

#[test]
fn a_stop_is_passed_on_to_the_command_which_ends_by_itself_or_is_ended() {
    let dir = base("stop");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    let (work, running) = (dir.join("data/cardboard/boxes/a/files"), dir.join("data/cardboard/boxes/a/cgroup"));
    let stop = |command: &std::process::Child| {
        assert!(Command::new("kill").arg(command.id().to_string()).status().unwrap().success());
    };

    // A command that has something to do when it is told to end gets to do it, and ends as it chooses to.
    let mut first = started(&dir, "a", &[], &["/bin/probe", "until-told", "/work/told"]);
    until("the command to listen", || work.join("told.listens").exists());
    stop(&first);
    assert_eq!(first.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("told")).unwrap(), "told to end");
    until("the box to be idle", || !running.exists());
    // One that does not hear is left alone by the first stop, and ended with everything in the box by the second.
    let mut deaf = started(&dir, "a", &[], &["/bin/probe", "deaf", "/work/deaf"]);
    until("the command to be there", || work.join("deaf").exists());
    stop(&deaf);
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(deaf.try_wait().unwrap().is_none(), "a command that does not hear a stop was ended at once");
    stop(&deaf);
    assert_eq!(deaf.wait().unwrap().code(), Some(137));
    until("the box to be idle", || !running.exists());
    // A command that joined is told when the program that brought it is, and the box's own command is not.
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    let mut joined = started(&dir, "a", &[], &["/bin/probe", "until-told", "/work/joined"]);
    until("the command that joined to listen", || work.join("joined.listens").exists());
    stop(&joined);
    assert_eq!(joined.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("joined")).unwrap(), "told to end");
    assert!(first.try_wait().unwrap().is_none() && running.exists(), "the box's own command went with the one that joined");
    stop(&first);
    assert_eq!(first.wait().unwrap().code(), Some(143));
    until("the box to be idle", || !running.exists());
    // A stop that comes the moment the box is known to run a command is acted on all the same: when cardboard has
    // ended, nothing is left that says a command runs there.
    for _ in 0..5 {
        let mut soon = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
        until("the command to be known of", || running.exists());
        stop(&soon);
        let _ = soon.wait();
        assert!(!running.exists(), "a stop that came early left the box written down as running a command");
    }
    // A stop that a terminal sends goes to every program of the group at once, as Ctrl-C does where the command's
    // output is piped. What makes the sandbox is told nothing by it, and the command is told by cardboard.
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--", "/bin/probe", "until-told", "/work/from-a-terminal"]).process_group(0);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut grouped = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    until("the command to listen", || work.join("from-a-terminal.listens").exists());
    assert!(Command::new("kill").args(["-INT", "--", &format!("-{}", grouped.id())]).status().unwrap().success());
    assert_eq!(grouped.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("from-a-terminal")).unwrap(), "told to end");
    until("the box to be idle", || !running.exists());
    // How each ended is in the record.
    let record = out(&cardboard(&dir, &["audit", "a", "--json"]));
    let lines = record.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    let mut codes: Vec<i64> =
        lines.filter(|line| line["what"] == "ended").map(|line| line["code"].as_i64().unwrap()).collect();
    codes.sort_unstable();
    // The five that were stopped early ended as they were stopped: with the box, or told like the others.
    assert_eq!(codes[..4], [0, 0, 0, 137], "{record}");
    assert!(codes.len() == 10 && codes[4..].iter().all(|code| [137, 143].contains(code)), "{record}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_port_of_a_box_is_reached_from_this_machine_while_its_command_runs() {
    use std::io::{BufRead, Read};
    let dir = base("port");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    // A box that runs nothing has no port to reach.
    let o = cardboard(&dir, &["port", "a", "8080"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("a is not running a command"), "{}", err(&o));
    // A program in the box listens on a port of the box, which has no network but its own.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut server = started(&dir, "a", &[], &["/bin/probe", "serve", "8080"]);
    until("the command to run", || running.exists());
    let mut c = Command::new(&built().0);
    c.args(["port", "a", "8080"]).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut passing = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = String::new();
    std::io::BufReader::new(passing.stdout.take().unwrap()).read_line(&mut said).unwrap();
    let at = said
        .trim()
        .strip_prefix("a: port 8080 of the box is at ")
        .and_then(|rest| rest.strip_suffix(" until its command ends"));
    let at = at.unwrap_or_else(|| panic!("it said {said:?}")).to_string();
    assert!(at.starts_with("127.0.0.1:"), "{at}");
    // From out here the program is reached at that port, more than once. It may take a moment to listen.
    let answer = || {
        let mut heard = String::new();
        std::net::TcpStream::connect(&at).and_then(|mut there| there.read_to_string(&mut heard)).map(|_| heard)
    };
    until("the program in the box to answer", || answer().is_ok_and(|heard| heard == "from the box\n"));
    assert_eq!(answer().unwrap(), "from the box\n");
    // With --stay the command says where it listens and is over, and the port is passed on all the same.
    let o = cardboard(&dir, &["port", "a", "8080", "--stay"]);
    let stays = out(&o);
    let stays = stays
        .trim()
        .strip_prefix("a: port 8080 of the box is at ")
        .and_then(|rest| rest.strip_suffix(" until its command ends"));
    let stays = stays.unwrap_or_else(|| panic!("it said {:?} and {:?}", out(&o), err(&o))).to_string();
    assert!(o.status.code() == Some(0) && stays.starts_with("127.0.0.1:") && stays != at, "{stays}");
    let mut heard = String::new();
    std::net::TcpStream::connect(&stays).and_then(|mut there| there.read_to_string(&mut heard)).unwrap();
    assert_eq!(heard, "from the box\n");
    // A port of this machine that is taken is said at once, by the command that was asked.
    let taken = &stays["127.0.0.1:".len()..];
    let o = cardboard(&dir, &["port", "a", "8080", "--at", taken, "--stay"]);
    assert!(o.status.code() == Some(4) && err(&o).contains(taken), "{:?} {:?}", out(&o), err(&o));
    // It is passed on for as long as the box's command runs, and ends by itself when that has ended.
    assert!(Command::new("kill").arg(server.id().to_string()).status().unwrap().success());
    let _ = server.wait();
    assert_eq!(passing.wait().unwrap().code(), Some(0));
    until("the port that stayed to be gone", || std::net::TcpStream::connect(&stays).is_err());
    let record = out(&cardboard(&dir, &["audit", "a"]));
    assert!(
        record.contains(&format!("port 8080 of the box passed on from port {} of this machine", &at["127.0.0.1:".len()..])),
        "{record}"
    );
    for (words, why) in [
        (vec!["port", "a", "http"], "`http` is not a port"),
        (vec!["port", "a", "0"], "`0` is not a port"),
        (vec!["port", "nope", "80"], "no box called nope"),
    ] {
        let o = cardboard(&dir, &words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    }
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_command_is_started_and_left_to_run_and_what_it_says_is_read_until_it_is_stopped() {
    let dir = base("started");
    let repo = dir.join("repo");
    assert!(cardboard(&dir, &["create", "a", "--dir", repo.to_str().unwrap()]).status.success());
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    // Before anything was started there is nothing to read, and nothing to stop, which is no failure.
    let (_, told, code) = all(&["logs", "a"]);
    assert!(code == Some(4) && told.contains("nothing was started in a"), "{told}");
    assert_eq!(all(&["stop", "a"]), (String::new(), "a was running no command\n".to_string(), Some(0)));
    // Words that `in` does not take are said at once, with its exit code, and not left in a file.
    let (_, told, code) = all(&["start", "a", "--memory", "much", "--", "true"]);
    assert!(code == Some(4) && told.contains("--memory much: give a whole number above 0"), "{told}");

    // A command that says a line each way, then goes on until it is told to end, and says that too.
    let line = "echo up; echo beside >&2; trap 'echo told to end; exit 0' TERM; while :; do sleep 0.1; done";
    assert_eq!(all(&["start", "a", "--", "sh", "-c", line]), ("started: a\n".to_string(), String::new(), Some(0)));
    until("what it said to be kept", || all(&["logs", "a"]).0 == "up\nbeside\n");
    // The box is running it: it is listed so, a command joins it, and a second one is not started over it.
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!((listed["name"].as_str(), listed["running"].as_bool()), (Some("a"), Some(true)));
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo joined > /work/joined; cat /work/said"]).0, "from the folder");
    let (_, told, code) = all(&["start", "a", "--", "true"]);
    assert!(code == Some(4) && told.contains("a is running a command already"), "{told}");
    // What it says is followed from another program, which is over when the box's command is.
    let mut c = Command::new(&built().0);
    c.args(["logs", "a", "--last", "1", "--follow"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let following = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    // Stopped: it was told to end, said so, and the box is idle when `stop` is over.
    assert_eq!(all(&["stop", "a"]), ("stopped: a\n".to_string(), "it ended with exit code 0\n".to_string(), Some(0)));
    let followed = following.wait_with_output().unwrap();
    assert_eq!((out(&followed).as_str(), followed.status.code()), ("beside\ntold to end\n", Some(0)));
    assert_eq!(all(&["logs", "a"]).0, "up\nbeside\ntold to end\n");
    assert_eq!(all(&["logs", "a", "--last", "1"]).0, "told to end\n");
    assert_eq!(all(&["logs", "a", "--last", "2"]).0, "beside\ntold to end\n");
    assert_eq!(all(&["logs", "a", "--last", "9"]).0, "up\nbeside\ntold to end\n");
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!(listed.get("running"), None);
    // What the box wrote while it ran is its own, and the record has the command with how it ended.
    assert_eq!(all(&["tape", "a"]).0, "a@1\n");
    let record = all(&["audit", "a", "--json"]).0;
    let lines: Vec<serde_json::Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let ended: Vec<_> = lines.iter().filter(|line| line["what"] == "ended").collect();
    assert_eq!((ended.len(), ended.iter().filter(|line| line["code"] == 0).count()), (2, 2), "{record}");
    // What a started command says counts as what its box holds on disk: one that says more than the box may hold
    // is ended, as one that writes more is, and what it said does not fill this machine's disk.
    // It says a megabyte a hundred times a second, and would not stop by itself.
    let much = "while :; do head -c 1000000 /dev/zero | tr '\\0' x; sleep 0.01; done";
    assert_eq!(all(&["start", "a", "--disk", "20", "--", "sh", "-c", much]).0, "started: a\n");
    // The record has it once the command is over, a moment after the box is no longer written down as running.
    let ended = || {
        let record = all(&["audit", "a", "--json"]).0;
        record.lines().rfind(|line| line.contains(r#""what":"ended""#)).map(String::from).unwrap_or_default()
    };
    until("the box to be ended for what it said", || ended().contains(r#""over":["disk"]"#));
    assert!(ended().contains(r#""code":137"#), "{}", ended());
    let kept = fs::metadata(dir.join("data/cardboard/boxes/a/said")).unwrap().len();
    // What it had said by the time it was looked at is kept, which is more than it may hold and not much more.
    assert!(kept > 20 << 20 && kept < 400 << 20, "{kept} bytes were kept");
    until("the box to be idle", || !dir.join("data/cardboard/boxes/a/cgroup").exists());
    // A command that is started next has a file of its own to say things in, and whoever follows what the one
    // before said goes on with that file from its start, however much the one before had said.
    assert_eq!(all(&["start", "a", "--", "sh", "-c", "echo first; sleep 60"]).0, "started: a\n");
    let mut c = Command::new(&built().0);
    c.args(["logs", "a", "--follow"]).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut following = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    until("the first of the two to speak", || all(&["logs", "a"]).0 == "first\n");
    // Stopped and started again within one look of whoever follows, as nearly as a test can.
    let again = "echo again, and more of it than the one before said; sleep 60";
    assert_eq!(all(&["stop", "a"]).0, "stopped: a\n");
    assert_eq!(all(&["start", "a", "--", "sh", "-c", again]).0, "started: a\n");
    until("the second command to speak", || all(&["logs", "a"]).0 == "again, and more of it than the one before said\n");
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(all(&["stop", "a"]).0, "stopped: a\n");
    // It may have ended between the two, when it looked while the box ran nothing. Followed through, it has both.
    let mut followed = String::new();
    std::io::Read::read_to_string(following.stdout.as_mut().unwrap(), &mut followed).unwrap();
    let _ = following.wait();
    assert!(followed == "first\n" || followed == "first\nagain, and more of it than the one before said\n", "{followed:?}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_box_keeps_what_it_is_entered_with_and_a_command_brings_the_rest() {
    let dir = base("entered");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    // What is wrong with an option is said when the box is created, in the words `in` would use, and no box is made.
    let folder = repo.to_str().unwrap();
    for (options, why) in [
        (&["--memory", "much"][..], "--memory much: give a whole number above 0"),
        (&["--allow"], "--allow needs a value"),
        (&["--env", "NOTHING"], "--env NOTHING: write it as KEY=VALUE"),
        (&["--tool", "/no/such/folder"], "--tool /no/such/folder"),
    ] {
        let (text, code) = said(&[&["create", "a", "--image", "small", "--dir", folder][..], options].concat());
        assert!(code == Some(4) && text.contains(why), "{text}");
        assert!(!dir.join("data/cardboard/boxes/a").exists(), "a box was made of {options:?}");
    }
    // A box that is held by Landlock keeps nothing that it can't be entered with.
    let (text, code) = said(&["create", "a", "--boundary", "landlock", "--allow", "example.org"]);
    assert!(code == Some(4) && text.contains("leave out --allow"), "{text}");

    let made = ["create", "a", "--image", "small", "--dir", folder];
    let with = ["--env", "KEPT=by the box", "--env", "OTHER=1", "--allow", "example.org", "--memory", "96"];
    assert_eq!(said(&[&made[..], &with[..]].concat()).1, Some(0));
    let kept = "--env 'KEPT=by the box' --env OTHER=1 --allow example.org --memory 96";
    assert_eq!(said(&["config", "a"]), (format!("a runs every command with: {kept}"), Some(0)));
    assert!(said(&["list"]).0.contains(&format!(", every command with {kept}")));
    // Every command is entered with it, and what a command is given besides comes on top.
    let probe =
        |name: &str, options: &[&str], words: &[&str]| inside(&dir, name, options, &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "by the box");
    assert_eq!(probe("a", &["--env", "KEPT=by the command"], &["env", "KEPT"]), "by the command");
    assert_eq!(probe("a", &["--env", "MINE=1"], &["env", "OTHER"]), "1");
    let began = |name: &str| {
        let (record, _) = said(&["audit", name]);
        record.lines().rev().find(|line| line.contains(" began: ")).unwrap_or_default().to_string()
    };
    assert!(began("a").contains("with a way to example.org"), "{}", began("a"));
    probe("a", &["--allow", "example.net"], &["pass"]);
    assert!(began("a").contains("example.org") && began("a").contains("example.net"), "{}", began("a"));
    // A command that joins gives nothing that shapes the sandbox, and what the box is entered with is no such
    // giving: it joins, with the box's variables. An option of its own is still refused.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "by the box");
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && text.contains("leave out --memory"), "{text}");
    // It is not said anew while a command runs.
    let (text, code) = said(&["config", "a", "--env", "KEPT=later"]);
    assert!(code == Some(4) && text.contains("a is running a command; set its options once it has ended"), "{text}");
    assert_eq!(said(&["stop", "a"]).1, Some(0));
    first.wait().unwrap();
    // Said anew, it is that and nothing of what it was. A fork is entered with what its box is.
    assert_eq!(
        said(&["config", "a", "--env", "KEPT=later"]),
        ("a runs every command with: --env KEPT=later".to_string(), Some(0))
    );
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "later");
    assert_eq!(probe("a", &[], &["env", "OTHER"]), "not set");
    assert!(!began("a").contains("with a way to"), "{}", began("a"));
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    assert_eq!(probe("b", &[], &["env", "KEPT"]), "later");
    let (record, _) = said(&["audit", "a"]);
    assert!(record.contains("every command from here on runs with: --env KEPT\n") && !record.contains("later"), "{record}");
    let (text, code) = said(&["config", "a", "--speed", "9"]);
    assert!(
        code == Some(4)
            && text.contains("don't know `--speed`: cardboard config BOX [--boundary strongest|vm|namespaces] [OPTIONS]"),
        "{text}"
    );

    // Who git takes you for in the folder is given to a box that is asked to carry it: the name and the address,
    // for whoever writes a commit and for whoever makes it, and nothing else.
    let git =
        |words: &[&str]| assert!(Command::new("git").arg("-C").arg(&repo).args(words).output().unwrap().status.success());
    git(&["init", "-q"]);
    git(&["config", "user.name", "A Tester"]);
    git(&["config", "user.email", "tester@example.org"]);
    assert_eq!(said(&["create", "c", "--image", "small", "--dir", folder, "--git-author", "--env", "MINE=1"]).1, Some(0));
    let kept = "--env MINE=1 --env 'GIT_AUTHOR_NAME=A Tester' --env GIT_AUTHOR_EMAIL=tester@example.org \
                --env 'GIT_COMMITTER_NAME=A Tester' --env GIT_COMMITTER_EMAIL=tester@example.org";
    assert_eq!(said(&["config", "c"]).0, format!("c runs every command with: {kept}"));
    assert_eq!(probe("c", &[], &["env", "GIT_AUTHOR_NAME"]), "A Tester");
    assert_eq!(probe("c", &[], &["env", "GIT_COMMITTER_EMAIL"]), "tester@example.org");
    // Where git has none for you, that is said, with what to write, and no box is made.
    let mut nobody = Command::new(&built().0);
    nobody.args(["create", "d", "--image", "small", "--git-author"]);
    nobody
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null");
    let o = nobody.current_dir(&dir).output().unwrap();
    assert!(
        o.status.code() == Some(4) && err(&o).contains("--git-author: git has no user.name for you here"),
        "{}",
        err(&o)
    );
    assert!(!dir.join("data/cardboard/boxes/d").exists());
    assert_eq!(said(&["rm", "c"]).1, Some(0));
    assert_eq!(said(&["rm", "a", "b"]).1, Some(0));
}

#[test]
fn a_box_is_put_up_for_an_agent_with_the_agent_in_it() {
    let dir = base("agent");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    // An agent as a file describes it: the image, what the box is entered with, and what is installed in turn,
    // one thing as root from a host that is named, one as the user.
    let helper = dir.join("helper.json");
    let described = r#"{
        "image": "small",
        "with": ["--env", "AGENT=helper", "--memory", "128"],
        "steps": [
            {"what": "the helper itself", "from": ["example.org"], "as_root": true,
             "run": ["/bin/probe", "write", "/usr/bin/helper", "installed"]},
            {"what": "its settings", "run": ["/bin/probe", "write", "/home/user/settings", "as the user"]}
        ],
        "then": "cardboard in {name} -- helper"
    }"#;
    fs::write(&helper, described).unwrap();
    let (file, folder) = (helper.to_str().unwrap(), repo.to_str().unwrap());
    let o = cardboard(&dir, &["create", "a", "--agent", file, "--dir", folder, "--env", "MINE=1"]);
    // What the command says is that the box is made. What was installed, and what to write next, is said aside.
    assert_eq!((out(&o).as_str(), o.status.code()), ("created: a\n", Some(0)), "{}", err(&o));
    let aside = err(&o);
    for line in ["a: the helper itself", "a: its settings", "cardboard in a -- helper"] {
        assert!(aside.lines().any(|said| said == line), "{line} in:\n{aside}");
    }
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    // It is entered with what the agent needs, and with what was given here on top of that.
    assert_eq!(said(&["config", "a"]).0, "a runs every command with: --env AGENT=helper --memory 128 --env MINE=1");
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(probe(&["read", "/usr/bin/helper"]), "installed");
    assert_eq!(probe(&["read", "/home/user/settings"]), "as the user");
    assert_eq!((probe(&["env", "AGENT"]), probe(&["env", "MINE"])), ("helper".to_string(), "1".to_string()));
    // What was installed is an image, so that the box can go back to having the agent and nothing more.
    assert!(said(&["audit", "a"]).0.lines().next().unwrap().contains("created on the image agent-helper"));
    probe(&["write", "/home/user/settings", "the box's own"]);
    assert_eq!(said(&["restore", "a", "0"]).1, Some(0));
    assert_eq!(probe(&["read", "/home/user/settings"]), "as the user");

    // The next box for this agent has it at once: nothing is installed a second time, unless that is asked for.
    let (text, code) = said(&["create", "next", "--agent", file]);
    assert!(code == Some(0) && text.contains("(the image agent-helper); --fresh installs it anew"), "{text}");
    assert!(!text.contains("the helper itself"), "{text}");
    assert_eq!(inside(&dir, "next", &[], &["/bin/probe", "read", "/usr/bin/helper"]).0, "installed");
    let (text, code) = said(&["create", "anew", "--agent", file, "--fresh"]);
    assert!(code == Some(0) && text.contains("anew: the helper itself"), "{text}");
    let images = || said(&["image", "list"]).0.lines().filter(|line| line.starts_with("agent-helper")).count();
    assert_eq!(images(), 2);
    // Once no box stands on the older one, it goes with the next that is made.
    assert_eq!(said(&["rm", "a", "next"]).1, Some(0));
    assert_eq!(said(&["create", "a", "--agent", file, "--fresh"]).1, Some(0));
    assert_eq!(images(), 2, "{}", said(&["image", "list"]).0);
    // Other steps are another installing.
    fs::write(&helper, fs::read_to_string(&helper).unwrap().replace("installed", "changed")).unwrap();
    let (text, code) = said(&["create", "other", "--agent", file]);
    assert!(code == Some(0) && text.contains("other: the helper itself"), "{text}");
    assert_eq!(inside(&dir, "other", &[], &["/bin/probe", "read", "/usr/bin/helper"]).0, "changed");
    // Two at once, neither of which finds it installed: both boxes have it, and one image of the two may go.
    fs::write(&helper, fs::read_to_string(&helper).unwrap().replace("changed", "at once")).unwrap();
    std::thread::scope(|both| {
        let make = |name: &'static str| both.spawn(move || cardboard(&dir_of("agent"), &["create", name, "--agent", file]));
        for made in [make("one"), make("two")].map(|made| made.join().unwrap()) {
            assert!(made.status.success(), "{}", err(&made));
        }
    });
    for name in ["one", "two"] {
        assert_eq!(inside(&dir, name, &[], &["/bin/probe", "read", "/usr/bin/helper"]).0, "at once");
    }
    assert!(!said(&["list"]).0.contains("installing-"), "{}", said(&["list"]).0);
    assert_eq!(said(&["rm", "one", "two"]).1, Some(0));
    // A file that goes on from another: what the other installs is there already, and what this one adds is an image
    // of its own over that.
    let more = dir.join("more.json");
    let described = r#"{"on": "helper.json", "with": ["--env", "MORE=2"], "steps": [
        {"what": "a compiler", "as_root": true, "run": ["/bin/probe", "write", "/usr/bin/gcc", "gcc"]}]}"#;
    fs::write(&more, described).unwrap();
    let (text, code) = said(&["create", "both", "--agent", more.to_str().unwrap()]);
    assert!(code == Some(0) && text.contains("both: helper as it was installed on"), "{text}");
    assert!(text.contains("both: a compiler") && text.contains("cardboard in both -- helper"), "{text}");
    let both = |words: &[&str]| inside(&dir, "both", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!((both(&["read", "/usr/bin/helper"]), both(&["read", "/usr/bin/gcc"])), ("at once".into(), "gcc".into()));
    assert_eq!((both(&["env", "AGENT"]), both(&["env", "MORE"])), ("helper".into(), "2".into()));
    assert_eq!(both(&["read", "/home/user/settings"]), "as the user");
    let (text, _) = said(&["create", "again", "--agent", more.to_str().unwrap()]);
    assert!(text.contains("again: more as it was installed on") && !text.contains("a compiler"), "{text}");
    assert_eq!(said(&["rm", "both", "again"]).1, Some(0));
    let kept = || said(&["image", "list"]).0.lines().filter(|line| line.contains("from the agent")).count();
    let before = kept();
    assert_eq!(said(&["create", "both", "--agent", more.to_str().unwrap(), "--fresh"]).1, Some(0));
    assert_eq!(kept(), before, "both were installed anew, and both of before are gone: {}", said(&["image", "list"]).0);
    assert_eq!(said(&["rm", "both"]).1, Some(0));
    // What can't be is said before anything is installed.
    let (text, code) = said(&["create", "c", "--agent", file, "--fresh", "--dir", "/no/such/folder"]);
    assert!(code == Some(4) && text.contains("--dir /no/such/folder") && !text.contains("the helper itself"), "{text}");
    let (text, code) = said(&["create", "c", "--fresh"]);
    assert!(code == Some(4) && text.contains("--fresh installs an agent anew: name it with --agent"), "{text}");
    assert_eq!(said(&["rm", "anew", "other"]).1, Some(0));

    // Another image may be named. A step that fails leaves no box, and says which it was and how it ended.
    let broken = dir.join("broken.json");
    let described = r#"{"image": "none-such", "steps": [{"what": "what can't be had", "run": ["/bin/probe", "end", "3"]}]}"#;
    fs::write(&broken, described).unwrap();
    let (text, code) = said(&["create", "b", "--agent", broken.to_str().unwrap(), "--image", "small"]);
    let why = "what can't be had could not be put into b, so no box was made: it ended with 3";
    assert!(code == Some(4) && text.contains(why), "{text}");
    assert!(!dir.join("data/cardboard/boxes/b").exists());
    // An agent that is not known is said, with those that are, and what is wrong in one's options is said too.
    let (text, code) = said(&["create", "c", "--agent", "nobody"]);
    assert!(code == Some(4) && text.contains("no agent of that name is known. Known: claude"), "{text}");
    fs::write(&broken, r#"{"image": "small", "with": ["--memory", "lots"]}"#).unwrap();
    let (text, code) = said(&["create", "c", "--agent", broken.to_str().unwrap()]);
    assert!(code == Some(4) && text.contains("--memory lots: give a whole number above 0"), "{text}");
    assert!(!dir.join("data/cardboard/boxes/c").exists());
    assert_eq!(said(&["rm", "a"]).1, Some(0));
}

#[test]
fn one_command_is_run_in_a_box_of_its_own_and_nothing_is_left() {
    let dir = base("once");
    let repo = dir.join("repo");
    let folder = repo.to_str().unwrap();
    let run = |words: &[&str]| cardboard(&dir, &[&["run"][..], words].concat());
    let left = || {
        let boxes = fs::read_dir(dir.join("data/cardboard/boxes")).into_iter().flatten().count();
        let layers = fs::read_dir(dir.join("data/cardboard/layers")).into_iter().flatten().count();
        (boxes, layers)
    };
    // What the command writes to its output is all there is on it, and its exit code is the program's.
    let o = run(&["--dir", folder, "--", "sh", "-c", "cat said; echo aside >&2; echo new > made; exit 7"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str(), o.status.code()), ("from the folder\n", "aside\n", Some(7)));
    assert!(!repo.join("made").exists());
    assert_eq!(left(), (0, 0));

    // With --unpack the folder gets all of it when the command ended well, and nothing when it did not.
    let change = "rm said; echo new > made";
    let o = run(&["--unpack", "--dir", folder, "--", "sh", "-c", &format!("{change}; exit 1")]);
    assert!(o.status.code() == Some(1) && err(&o).contains("nothing was written into the folder"), "{}", err(&o));
    assert!(repo.join("said").exists() && !repo.join("made").exists());
    let o = run(&["--unpack", "--dir", folder, "--", "sh", "-c", change]);
    assert!(o.status.code() == Some(0) && err(&o).contains(": 1 file, and 1 deleted") && out(&o).is_empty(), "{}", err(&o));
    assert!(!repo.join("said").exists() && fs::read_to_string(repo.join("made")).unwrap() == "new\n");
    // Where it can't be written, nothing is lost.
    let closed = |mode: &str| assert!(Command::new("chmod").args([mode, folder]).status().unwrap().success());
    closed("555");
    let o = run(&["--unpack", "--dir", folder, "--", "sh", "-c", "chmod u+w . && echo x > more"]);
    closed("755");
    assert!(o.status.code() == Some(125) && !repo.join("more").exists(), "{:?} {}", o.status.code(), err(&o));
    let kept = err(&o).split("`cardboard unpack ").nth(1).unwrap().split('`').next().unwrap().to_string();
    assert!(cardboard(&dir, &["unpack", &kept]).status.success());
    assert_eq!(fs::read_to_string(repo.join("more")).unwrap(), "x\n");
    assert!(cardboard(&dir, &["rm", &kept]).status.success());
    assert_eq!(left(), (0, 0));

    // What the box closed to reading, a folder, a file or all of its work, is not left out without a word and is not
    // lost: what to do is said, and does it.
    // The box chooses the names, and none of them is in the command that a person is told to write.
    let named = "a'; touch taken-in; echo '`";
    let hostile = r#"n="a'; touch taken-in; echo '\`"; mkdir "$n"; echo x > "$n/f"; chmod 000 "$n""#;
    let closing = [
        ("mkdir out; echo x > out/f; chmod 000 out", "out/f".to_string()),
        ("echo x > f; chmod 000 f", "f".into()),
        ("echo x > g; chmod 444 g; chmod 000 .", "g".into()),
        (hostile, format!("{named}/f")),
    ];
    for (closes, file) in closing {
        let o = run(&["--unpack", "--dir", folder, "--", "sh", "-c", closes]);
        let said = err(&o);
        assert!(o.status.code() == Some(125) && said.contains("can't be read"), "{closes}: {:?} {said}", o.status);
        let kept = said.split("`cardboard unpack ").nth(1).unwrap().split('`').next().unwrap().to_string();
        let opens = said.split("`chmod").nth(1).unwrap().split('`').next().unwrap();
        assert!(!opens.contains("taken-in") && opens.starts_with(" -R u+rX /"), "{opens}");
        assert!(Command::new("sh").args(["-c", &format!("chmod{opens}")]).status().unwrap().success());
        assert!(cardboard(&dir, &["unpack", &kept]).status.success(), "{closes}");
        assert_eq!(fs::read_to_string(repo.join(&file)).unwrap(), "x\n");
        let mode = std::os::unix::fs::PermissionsExt::mode(&repo.join(&file).metadata().unwrap().permissions());
        assert!(file != "g" || mode & 0o777 == 0o444, "a file that may only be read is taken as one: {mode:o}");
        assert!(cardboard(&dir, &["rm", &kept]).status.success());
    }
    // From one mark to another the side that is closed may be the older one.
    assert!(cardboard(&dir, &["create", "o"]).status.success());
    for writes in ["echo x > h; chmod 000 h", "rm h; echo y > h"] {
        assert_eq!(inside(&dir, "o", &[], &["sh", "-c", writes]).1, Some(0));
        assert!(cardboard(&dir, &["tape", "o"]).status.success());
    }
    let o = cardboard(&dir, &["diff", "o", "1", "2"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("`chmod -R u+rX /"), "{:?} {}", o.status, err(&o));
    assert!(cardboard(&dir, &["rm", "o"]).status.success());
    // A box that closed all of its work is marked all the same.
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo x > g; chmod 000 ."]).1, Some(0));
    assert_eq!(out(&cardboard(&dir, &["tape", "a"])), "a@1\n");
    assert_eq!(inside(&dir, "a", &[], &["cat", "g"]).0, "x");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());

    // A command that was stopped, or that went over a limit, did not end well, whatever it ended with itself.
    let o = run(&[
        "--unpack",
        "--memory",
        "40",
        "--dir",
        folder,
        "--",
        "sh",
        "-c",
        "echo x > over; python3 -c 'x = bytearray(200 << 20)'; exit 0",
    ]);
    assert!(o.status.code() == Some(125) && err(&o).contains("the command went over a limit"), "{}", err(&o));
    let mut stopped = Command::new(&built().0);
    stopped.args([
        "run",
        "--unpack",
        "--dir",
        folder,
        "--",
        "sh",
        "-c",
        "trap 'exit 0' TERM; echo x > over; echo up; sleep 30 & wait",
    ]);
    stopped.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut stopped = stopped.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut up = [0u8; 3];
    std::io::Read::read_exact(stopped.stdout.as_mut().unwrap(), &mut up).unwrap();
    assert!(Command::new("kill").arg(stopped.id().to_string()).status().unwrap().success());
    let o = stopped.wait_with_output().unwrap();
    assert!(o.status.code() == Some(125) && err(&o).contains("the command was stopped"), "{:?} {}", o.status, err(&o));
    assert!(!repo.join("over").exists());
    assert_eq!(left(), (0, 0));

    // A command that takes too long is told to end, and what it ends with then does not count as having ended well.
    let began = std::time::Instant::now();
    let slow = "trap 'echo told; exit 0' TERM; echo late > late; sleep 30 & wait";
    let o = run(&["--unpack", "--timeout", "1", "--dir", folder, "--", "sh", "-c", slow]);
    assert!(began.elapsed().as_secs() < 8, "{:?}", began.elapsed());
    assert_eq!((out(&o).as_str(), o.status.code()), ("told\n", Some(124)));
    assert!(err(&o).contains(" went over its 1 second\n") && !repo.join("late").exists(), "{}", err(&o));
    // The same in a box that stays, where the record says so. One that ends in time is not kept waiting.
    assert!(cardboard(&dir, &["create", "a", "--timeout", "1"]).status.success());
    assert_eq!(inside(&dir, "a", &[], &["sleep", "30"]).1, Some(124));
    assert_eq!(inside(&dir, "a", &["--timeout", "30"], &["echo", "soon"]), ("soon".to_string(), Some(0)));
    let record = out(&cardboard(&dir, &["audit", "a"]));
    assert!(record.contains("ended with 124") && record.contains("stopped for going over its time"), "{record}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());

    // One that joins has the box's time, or its own.
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let mut first = started(&dir, "a", &[], &["sleep", "60"]);
    until("the first command to run", || dir.join("data/cardboard/boxes/a/cgroup").exists());
    assert_eq!(
        inside(&dir, "a", &["--timeout", "1"], &["sleep", "30"]),
        ("a went over its 1 second".to_string(), Some(124))
    );
    assert_eq!(inside(&dir, "a", &["--timeout", "30"], &["echo", "soon"]), ("soon".to_string(), Some(0)));
    assert!(first.try_wait().unwrap().is_none(), "the first command runs on");
    assert!(cardboard(&dir, &["stop", "a"]).status.success());
    first.wait().unwrap();
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    // A box of somebody's own may be called nearly as such a box is, and is left alone.
    assert!(cardboard(&dir, &["create", "run-issue-4821"]).status.success());
    assert_eq!(run(&["--", "true"]).status.code(), Some(0));
    assert_eq!(inside(&dir, "run-issue-4821", &[], &["echo", "still here"]).0, "still here");
    assert!(cardboard(&dir, &["rm", "run-issue-4821"]).status.success());
    let o = cardboard(&dir, &["create", "run-1798552211804-4711"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("give it another name"), "{}", err(&o));

    // What a program that was killed left behind goes with the next run, and what is there of others stays.
    let long = &mut Command::new(&built().0);
    long.args(["run", "--", "sleep", "60"]).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut killed = long.spawn().unwrap();
    until("the box to be up", || {
        let boxes = fs::read_dir(dir.join("data/cardboard/boxes")).into_iter().flatten().flatten();
        boxes.into_iter().any(|one| one.path().join("cgroup").exists())
    });
    assert_eq!(run(&["--", "true"]).status.code(), Some(0));
    assert_eq!(left().0, 1, "a box whose program runs is not another's to take apart");
    killed.kill().unwrap();
    killed.wait().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(run(&["--", "true"]).status.code(), Some(0));
    assert_eq!(left(), (0, 0));

    for (words, why) in [
        (&["--unpack", "--", "true"][..], "name that with --dir"),
        (&["a", "--", "true"], "put `--` before the command"),
        (&["--"], "no command after `--`"),
        (&["--timeout", "0", "--", "true"], "give a whole number above 0"),
    ] {
        let o = run(words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    }
}

/// A shell, an editor or a harness may have a file or a folder open and not have said that it is not to be handed on.
/// In a box it would be a way out, to read and to write by.
#[test]
fn what_the_starter_of_a_box_has_open_is_not_open_in_the_box() {
    let dir = base("handed-on");
    let private = dir.join("private");
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join("file"), "outside\n").unwrap();
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    let with_open = |words: &[&str]| {
        let mut c = Command::new("bash");
        c.args(["-c", "exec 9< \"$0\" 8>> \"$0/file\" 57< \"$0/file\"; exec \"$@\""])
            .arg(&private)
            .arg(&built().0)
            .args(words);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.stdin(std::process::Stdio::null()).output().unwrap();
        format!("{}{}", out(&o), err(&o))
    };
    // Also those of the box's first process, which made the box and is another than the command.
    let look = "ls /proc/self/fd /proc/1/fd | tr '\\n' ' '; cat /proc/self/fd/9/file /proc/1/fd/9/file; echo inside >&8";
    let alone = [&["--boundary", "landlock"][..], &["--allow", "example.com"], &["--ask"], &[]];
    for options in alone {
        let said = with_open(&[&["run"][..], options, &["--", "sh", "-c", look]].concat());
        assert!(!said.contains("outside") && !said.contains(" 57 ") && !said.contains(" 9 "), "{options:?}: {said}");
    }
    let said = with_open(&["run", "--image", "small", "--as-root", "--", "/bin/probe", "read", "/proc/self/fd/9/file"]);
    assert!(!said.contains("outside"), "{said}");
    // A command that joins, and one that is started and not waited for.
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    assert!(with_open(&["start", "a", "--", "sh", "-c", &format!("{look}; sleep 60")]).contains("started: a"));
    let said = with_open(&["exec", "a", "--", "sh", "-c", look]);
    assert!(!said.contains("outside") && !said.contains(" 9 "), "{said}");
    let said = out(&cardboard(&dir, &["logs", "a"]));
    assert!(!said.contains("outside") && !said.contains(" 9 "), "{said}");
    assert_eq!(fs::read_to_string(private.join("file")).unwrap(), "outside\n");
    assert!(cardboard(&dir, &["stop", "a"]).status.success() && cardboard(&dir, &["rm", "a"]).status.success());
}

/// A package manager writes a script into memory and runs it there: Alpine's does. Where that can't be, as under Ubuntu's
/// profile for bubblewrap, it has to be told when it asks for the file, or the script is lost. A kernel before 6.3 does
/// not know the asking.
#[test]
fn a_file_in_memory_that_is_to_be_run_can_be_run_or_is_not_given() {
    if in_a_vm() {
        return;
    }
    let dir = base("in-memory");
    let script = "
import errno, os, subprocess
try: file = os.memfd_create('script', 0x10)
except OSError as e: print('runs or is not given' if e.errno in (errno.EACCES, errno.EINVAL) else e)
else:
    os.write(file, b'#!/bin/sh\\necho runs or is not given\\n')
    subprocess.run([f'/proc/self/fd/{file}'], pass_fds=[file])
";
    for options in [&[][..], &["--network"], &["--allow", "example.com"], &["--boundary", "landlock"]] {
        let o = cardboard(&dir, &[&["run"][..], options, &["--", "python3", "-c", script]].concat());
        assert_eq!(out(&o), "runs or is not given\n", "{options:?}: {}", err(&o));
    }
}

/// What this machine has installed and what its user is called is not a box's to know, and the PATH says both.
#[test]
fn a_box_is_not_told_the_path_of_whoever_starts_it() {
    if in_a_vm() {
        return;
    }
    let dir = base("told");
    let path = format!("/home/somebody/.their-own-tool/bin:{}", std::env::var("PATH").unwrap());
    let look = "cat /proc/*/environ | tr '\\0' '\\n' | grep -c their-own-tool; echo looked";
    for options in [&[][..], &["--network"], &["--allow", "example.com"], &["--boundary", "landlock"]] {
        let mut c = Command::new(&built().0);
        c.arg("run").args(options).args(["--", "sh", "-c", look]).env("PATH", &path).env("CARDBOARD_CGROUP", "none");
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
        assert!(out(&o).contains("looked"), "{options:?}: {}", err(&o));
        if options.first() != Some(&"--boundary") {
            assert_eq!(out(&o).lines().next(), Some("0"), "{options:?}");
        }
    }
}

/// A machine with no systemd gives a box no cgroup. It runs there all the same: everything of it ends with it, a second
/// command joins, and its memory and its processes are held to their limits by being looked at.
#[test]
fn a_box_in_namespaces_needs_no_cgroup() {
    if in_a_vm() {
        return;
    }
    use landlock::{asleep, mine};
    let dir = base("needs-no-cgroup");
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("said"), "from the folder\n").unwrap();
    let with = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("CARDBOARD_CGROUP", "none").stdin(std::process::Stdio::null());
        c
    };
    let said = |words: &[&str]| {
        let o = with(words).output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let sh = |script: &str| said(&["exec", "a", "--", "sh", "-c", script]);
    let quiet = |c: &mut Command| c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    assert_eq!(said(&["create", "a", "--dir", repo.to_str().unwrap()]).1, Some(0));
    assert_eq!(sh("cat said; echo by the box > made; exit 7"), ("from the folder".to_string(), Some(7)));
    let (record, _) = said(&["audit", "a"]);
    assert!(record.contains("with no cgroup, so its memory and its processes"), "{record}");

    // What a command leaves behind ends with it, also what starts others faster than they could be found one by one.
    let (left, brief) = (&mine("441."), &mine("0.05"));
    let script = format!("(setsid sh -c 'sleep {left} & sleep {left}' > /dev/null 2>&1 &); sleep 1");
    let mut leaves = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &script]));
    until("what the command starts to run", || asleep(left) == 2);
    leaves.wait().unwrap();
    assert_eq!(asleep(left), 0, "something was left when the command had ended");
    let storm = format!("(while :; do sleep {brief} & done) > /dev/null 2>&1 & sleep 0.6");
    quiet(&mut with(&["exec", "a", "--processes", "100000", "--", "sh", "-c", &storm])).wait().unwrap();
    assert_eq!(asleep(brief), 0);

    // A second command joins, a stop ends both, and a program that holds the box and is ended takes the box with it.
    let (first, second) = (&mine("442."), &mine("443."));
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let both = format!("sleep {first} & sleep {first}");
    let (text, code) = said(&["start", "a", "--", "sh", "-c", &both]);
    assert_eq!(code, Some(0), "{text}");
    until("the first command to run", || running.exists() && asleep(first) == 2);
    assert!(!fs::read_to_string(&running).unwrap().starts_with("/sys/fs/cgroup"), "a cgroup was had after all");
    assert_eq!(sh("cat made; ps ax -o args | grep -c '^sleep 442'"), ("by the box\n2".to_string(), Some(0)));
    let mut joined = quiet(&mut with(&["exec", "a", "--", "sleep", second]));
    until("the command that joined to run", || asleep(second) == 1);
    assert_eq!(said(&["stop", "a"]), ("stopped: a\nit ended with exit code 143".to_string(), Some(0)));
    joined.wait().unwrap();
    until("both to end", || asleep(first) == 0 && asleep(second) == 0);
    until("the box to be idle", || !running.exists());
    let mut holds = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &both]));
    until("the command to run", || asleep(first) == 2);
    holds.kill().unwrap();
    holds.wait().unwrap();
    until("what it held to end", || asleep(first) == 0);
    assert_eq!(sh("cat made"), ("by the box".to_string(), Some(0)));

    // Over its memory, its processes or its time it is ended whole, and it is said which it was.
    let eats = "import time\nkept = bytearray(300 << 20)\nfor at in range(0, len(kept), 4096): kept[at] = 1\ntime.sleep(20)";
    let (text, code) = said(&["exec", "a", "--memory", "128", "--", "python3", "-c", eats]);
    assert!(code == Some(137) && text.contains("memory"), "{code:?}: {text}");
    let (text, code) =
        said(&["exec", "a", "--memory", "600", "--", "python3", "-c", &eats.replace("sleep(20)", "sleep(1)")]);
    assert_eq!(code, Some(0), "{text}");
    // What two processes have in common is one's share for each, and not all of it for both.
    let shares = "import os, time\nkept = bytearray(200 << 20)\nfor at in range(0, len(kept), 4096): kept[at] = 1\n\
                  others = [os.fork() for _ in range(2)]\ntime.sleep(1)";
    assert_eq!(said(&["exec", "a", "--memory", "300", "--", "python3", "-c", shares]).1, Some(0));
    let many = format!("for n in $(seq 60); do sleep {second} & done; wait");
    let (text, code) = said(&["exec", "a", "--processes", "30", "--", "sh", "-c", &many]);
    assert!(code == Some(137) && text.contains("processes"), "{code:?}: {text}");
    let (_, code) = said(&["exec", "a", "--timeout", "1", "--", "sh", "-c", &many]);
    assert_eq!(code, Some(124));
    assert_eq!(asleep(second), 0);
    let (lines, _) = said(&["audit", "a", "--json"]);
    assert!(
        lines.contains("\"watched\":true") && !lines.contains("cpu_seconds"),
        "what nobody counted is not said: {lines}"
    );
    for over in ["memory", "processes", "time"] {
        assert!(lines.contains(&format!("\"over\":[\"{over}\"]")), "{over}: {lines}");
    }
    let (text, code) = said(&["exec", "a", "--cpus", "2", "--", "true"]);
    assert!(code == Some(4) && text.contains("this machine gives a no cgroup"), "{text}");

    // More memory is asked for from inside, and given to the command that runs.
    let grows = eats
        .replace(
            "import time\n",
            "import time, subprocess\nprint(subprocess.run(['cardboard', 'ask', 'memory', '600']).returncode)\n",
        )
        .replace("sleep(20)", "sleep(1)");
    let asks = ["exec", "a", "--memory", "128", "--ask", "--policy", "yes memory 700", "--", "python3", "-c", &grows];
    let (text, code) = said(&asks);
    assert!(code == Some(0) && text.contains('0'), "{code:?}: {text}");

    // What somebody started before the box is theirs: a program that a shell becomes has the shell's children. It is
    // not counted and not ended, by a box's own command, by one that joins, and by `cardboard run`.
    let (theirs, held) = (&mine("444."), &mine("445."));
    let program = built().0.display().to_string();
    let after = |words: &str| {
        let mut c = Command::new("sh");
        c.args(["-c", &format!("sleep {theirs} > /dev/null 2>&1 & exec {program} {words}")]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("CARDBOARD_CGROUP", "none");
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        c
    };
    assert!(after("in a --processes 12 -- true").status().unwrap().success());
    assert!(after("run --dir . -- true").current_dir(&repo).status().unwrap().success());
    assert_eq!(said(&["start", "a", "--", "sleep", held]).1, Some(0));
    until("the command to run", || running.exists() && asleep(held) == 1);
    assert!(after("in a -- true").status().unwrap().success());
    assert_eq!(asleep(theirs), 3, "a process that was somebody's own was ended");
    // A command that joined and was stopped where it stands does not hold up the end.
    let mut joined = quiet(&mut with(&["exec", "a", "--", "sleep", held]));
    until("the command that joined to run", || asleep(held) == 2);
    assert!(Command::new("kill").args(["-STOP", &joined.id().to_string()]).status().unwrap().success());
    let began = std::time::Instant::now();
    assert_eq!(said(&["stop", "a"]).1, Some(0));
    until("the box to be idle", || !running.exists());
    assert!(began.elapsed().as_secs() < 15 && asleep(held) == 0);
    joined.wait().unwrap();
    // A holder that is ended from outside takes all of the box with it, also with the whole network, and whoever comes
    // next finds it gone.
    for options in [&[][..], &["--network"], &["--allow", "example.com"]] {
        let mut holds = quiet(&mut with(&[&["exec", "a"][..], options, &["--", "sleep", held]].concat()));
        until("the command to run", || asleep(held) == 1);
        holds.kill().unwrap();
        holds.wait().unwrap();
        assert_eq!(sh("cat made"), ("by the box".to_string(), Some(0)), "{options:?}");
        assert_eq!(asleep(held), 0, "{options:?}: something was left of the box when the next command ran");
    }
    // So does whatever keeps it, when that is ended itself: the box is not idle before all of it is gone.
    for options in [&[][..], &["--network"]] {
        let mut holds = quiet(&mut with(&[&["exec", "a"][..], options, &["--", "sleep", held]].concat()));
        until("the command to run", || running.exists() && asleep(held) == 1);
        std::thread::sleep(std::time::Duration::from_millis(600));
        let keeper = PathBuf::from(fs::read_to_string(&running).unwrap()).join("keeper");
        let keeper = fs::read_to_string(keeper).unwrap().split(' ').next().unwrap().to_string();
        assert_eq!(fs::read_to_string(format!("/proc/{keeper}/comm")).unwrap(), "box-keeper\n");
        assert!(Command::new("kill").args(["-KILL", &keeper]).status().unwrap().success());
        assert_eq!(holds.wait().unwrap().code(), Some(137), "{options:?}");
        assert_eq!(asleep(held), 0, "{options:?}: something was left of the box when its holder was over");
    }
    assert_eq!(asleep(theirs), 3);
    assert!(Command::new("pkill").args(["-f", &format!("^sleep {theirs}")]).status().unwrap().success());

    // Its marks, and one command in a box of its own, are as they are anywhere.
    assert_eq!(said(&["tape", "a"]).0, "a@1");
    assert_eq!(
        said(&["run", "--dir", repo.to_str().unwrap(), "--unpack", "--", "sh", "-c", "echo taken > taken"]).1,
        Some(0)
    );
    assert_eq!(fs::read_to_string(repo.join("taken")).unwrap(), "taken\n");
    assert_eq!(said(&["rm", "a"]).1, Some(0));
}

/// What the running boxes use is said beside what they may, with a cgroup and without one.
#[test]
fn what_a_running_box_uses_is_said_beside_what_it_may() {
    let dir = base("usage");
    let eats = "import time\nkept = bytearray(100 << 20)\nfor at in range(0, len(kept), 4096): kept[at] = 1\n\
                until = time.time() + 1\nwhile time.time() < until: pass\nopen('big', 'wb').write(b'x' * (20 << 20))\ntime.sleep(60)";
    let mut runs = vec![];
    for (name, group) in [("a", ""), ("b", "none")] {
        assert!(cardboard(&dir, &["create", name]).status.success());
        let mut c = Command::new(&built().0);
        c.args(["exec", name, "--memory", "700", "--processes", "50", "--", "python3", "-c", eats]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("CARDBOARD_CGROUP", group);
        runs.push(c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap());
    }
    assert!(cardboard(&dir, &["create", "idle"]).status.success());
    let used = || -> Vec<serde_json::Value> {
        let said = out(&cardboard(&dir, &["usage", "--json"]));
        said.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    until("both to have written", || used().iter().filter(|one| one["disk_mb"].as_u64() >= Some(20)).count() == 2);
    for one in used() {
        assert_eq!((one["of_memory_mb"].as_u64(), one["of_processes"].as_u64()), (Some(700), Some(50)), "{one}");
        // The machine of a box with a kernel of its own counts too.
        let (memory, processes) = if in_a_vm() { (100..400, 1..40) } else { (100..200, 1..10) };
        assert!(memory.contains(&one["memory_mb"].as_u64().unwrap()), "{one}");
        assert!(processes.contains(&one["processes"].as_u64().unwrap()), "{one}");
        assert!((0.8..10.0).contains(&one["cpu_seconds"].as_f64().unwrap()), "{one}");
    }
    let o = cardboard(&dir, &["usage", "a", "idle"]);
    assert!(
        out(&o).starts_with(if in_a_vm() { "a  " } else { "a  1" }) && out(&o).contains(" MB of 700 of memory, "),
        "{}",
        out(&o)
    );
    assert_eq!((out(&o).lines().count(), err(&o).as_str()), (1, "idle runs no command now\n"));
    assert!(!cardboard(&dir, &["usage", "nope"]).status.success());
    for (name, mut run) in ["a", "b"].into_iter().zip(runs) {
        assert!(cardboard(&dir, &["stop", name]).status.success());
        run.wait().unwrap();
    }
    assert!(used().is_empty());
}

/// Several commands are started in one box, each under a name: each is read and stopped by itself, and all end with the
/// first.
#[test]
fn several_commands_are_started_in_one_box_under_names_of_their_own() {
    if in_a_vm() {
        return;
    }
    let dir = base("called");
    for (name, group) in [("a", ""), ("b", "none")] {
        let all = |words: &[&str]| {
            let mut c = Command::new(&built().0);
            c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
            let o = c.env("CARDBOARD_CGROUP", group).output().unwrap();
            (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
        };
        let started = |called: &str, line: &str| all(&["start", name, "--name", called, "--", "sh", "-c", line]);
        let serves =
            "import http.server; http.server.test(http.server.SimpleHTTPRequestHandler, port=8000, bind='127.0.0.1')";
        assert!(cardboard(&dir, &["create", name]).status.success());
        assert_eq!(started("base", "echo base is up; sleep 300"), (format!("started: {name} base"), Some(0)));
        let web = ["start", name, "--name", "web", "--", "python3", "-u", "-c", serves];
        assert_eq!(all(&web), (format!("started: {name} web"), Some(0)));
        let theirs = &landlock::mine(if group.is_empty() { "451." } else { "452." });
        let told = &format!("sleep {theirs} & trap 'echo told; exit 0' TERM; echo up; while :; do sleep 0.05; done");
        assert_eq!(started("third", told).1, Some(0));
        until("the server to answer", || {
            let asks = "import urllib.request; print(urllib.request.urlopen('http://127.0.0.1:8000').status)";
            all(&["exec", name, "--", "python3", "-c", asks]).0 == "200"
        });
        let listed =
            || -> serde_json::Value { serde_json::from_str(all(&["list", "--json"]).0.lines().last().unwrap()).unwrap() };
        assert_eq!(listed()["called"], serde_json::json!(["base", "third", "web"]));
        assert_eq!(all(&["logs", name, "base"]).0, "base is up");
        assert!(all(&["logs", name, "web"]).0.contains("GET / HTTP/1.1\" 200"), "{}", all(&["logs", name, "web"]).0);
        // One name runs once, one is stopped by itself, and the one that all stand by is not.
        assert!(started("web", "true").0.contains(&format!("{name} runs a command called web already")));
        until("what the third started to run", || landlock::asleep(theirs) == 1);
        assert_eq!(all(&["stop", name, "third"]), (format!("stopped: {name} third\nit ended with exit code 0"), Some(0)));
        assert_eq!(landlock::asleep(theirs), 0, "what it had started was left");
        let said = all(&["logs", name, "third"]).0;
        assert!(said.starts_with("up\n") && said.ends_with("told\nthe command has ended with exit code 0"), "{said}");
        assert_eq!(all(&["stop", name, "third"]), (format!("{name} was running nothing called third"), Some(0)));
        assert_eq!(listed()["called"], serde_json::json!(["base", "web"]));
        let (text, code) = all(&["stop", name, "base"]);
        assert!(code == Some(4) && text.contains("was started first"), "{text}");
        assert!(all(&["stop", name, "nope"]).0.contains("nothing called nope was started"));
        // It is started again, and one that is over at once or can't be started says so here.
        assert_eq!(started("third", "echo again; sleep 300").1, Some(0));
        until("what it says to be its own", || all(&["logs", name, "third"]).0 == "again");
        assert_eq!(started("brief", "echo no; exit 7"), ("no".to_string(), Some(7)));
        let (text, code) = all(&["start", name, "--name", "lost", "--", "no-such-program"]);
        assert!(code == Some(127) && text.contains("no-such-program"), "{code:?}: {text}");
        // What a shell had started is given its time too, once the shell itself is over.
        let ends_slowly = "import signal, time, sys\ndef end(*_):\n    time.sleep(0.8); print('closed', flush=True); sys.exit()\n\
                           signal.signal(signal.SIGTERM, end)\nprint('open', flush=True)\ntime.sleep(300)";
        let line = format!("python3 -c \"{ends_slowly}\"; echo over");
        assert_eq!(started("slow", &line).1, Some(0));
        until("it to be open", || all(&["logs", name, "slow"]).0 == "open");
        assert_eq!(all(&["stop", name, "slow"]).1, Some(0));
        assert!(all(&["logs", name, "slow"]).0.contains("closed"), "{}", all(&["logs", name, "slow"]).0);
        // A command that is stopped while its time runs out did not go over it.
        let slowly = "trap 'sleep 2.5; exit 0' TERM; echo up; while :; do sleep 0.05; done";
        assert_eq!(all(&["start", name, "--name", "late", "--timeout", "3", "--", "sh", "-c", slowly]).1, Some(0));
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(all(&["stop", name, "late"]).1, Some(0));
        let record = all(&["audit", name, "--json"]).0;
        assert!(!record.contains(r#""code":124"#) && !record.contains(r#""over":["time"]"#), "{record}");
        // Of two that are started at once under one name, one runs.
        let both = std::thread::scope(|at_once| {
            let one = || at_once.spawn(|| started("twin", "sleep 300").1);
            let both = [one(), one()];
            both.map(|one| one.join().unwrap())
        });
        assert!(both.contains(&Some(0)) && both.contains(&Some(4)), "{both:?}");
        assert_eq!(listed()["called"], serde_json::json!(["base", "third", "twin", "web"]));
        let (text, code) = all(&["start", name, "--name", "more", "--memory", "64", "--", "true"]);
        assert!(code == Some(4) && text.contains("leave out --memory"), "{text}");
        for (words, why) in [
            (vec!["start", name, "--name", "../x", "--", "true"], "can't be the name of a command"),
            (vec!["start", name, "--name", "--", "true"], "--name needs a name"),
            (vec!["logs", name, "nope"], "nothing called nope was started"),
            (vec!["start", name, "--", "true"], "is running a command already"),
        ] {
            let (text, code) = all(&words);
            assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
        }
        // What the others had said is not held against the next command's room on disk.
        assert_eq!(started("loud", "head -c 3000000 /dev/zero; sleep 300").1, Some(0));
        assert_eq!(all(&["stop", name]), (format!("stopped: {name}\nit ended with exit code 143"), Some(0)));
        assert_eq!(all(&["exec", name, "--disk", "2", "--", "sleep", "0.7"]).1, Some(0));
        until("all to have ended", || listed()["called"].is_null());
        assert!(all(&["audit", name]).0.contains("(called web, beside the command that was running)"));
        assert!(cardboard(&dir, &["rm", name]).status.success());
    }
}

/// A program that is replaced while it runs says so when it next starts a box. A server of tools goes on with the new one.
#[test]
fn a_program_that_is_replaced_while_it_runs_says_what_to_do() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let dir = base("replaced");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    let (own, next, agent) = (dir.join("own"), dir.join("next"), dir.join("slow.json"));
    let copied = |to: &Path| fs::copy(&built().0, to).unwrap();
    copied(&own);
    let begun = |words: &[&str]| {
        let mut c = Command::new(&own);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // A process that another test starts holds the copy open for writing until it is a program of its own.
        let busy = |e: &std::io::Error| e.kind() == std::io::ErrorKind::ExecutableFileBusy;
        for _ in 0..100 {
            match c.spawn() {
                Err(e) if busy(&e) => std::thread::sleep(std::time::Duration::from_millis(10)),
                begun => return begun.unwrap(),
            }
        }
        panic!("{} was held open for a second", own.display())
    };
    let steps = r#"{"image": "small", "steps": [{"what": "the first", "run": ["/bin/probe", "wait", "2"]},
        {"what": "the second", "run": ["/bin/probe", "wait", "0"]}]}"#;
    fs::write(&agent, steps).unwrap();
    let mut made = begun(&["create", "a", "--agent", agent.to_str().unwrap()]);
    let mut said = BufReader::new(made.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("the first") {
        line.clear();
        assert!(said.read_line(&mut line).unwrap() > 0, "it ended before its first step");
    }
    std::thread::sleep(std::time::Duration::from_millis(700));
    copied(&next);
    fs::rename(&next, &own).unwrap();
    let mut rest = String::new();
    std::io::Read::read_to_string(&mut said, &mut rest).unwrap();
    assert_eq!(made.wait().unwrap().code(), Some(4), "{rest}");
    assert!(rest.contains("replaced or deleted while it ran; run the same command again"), "{rest}");
    assert!(!out(&cardboard(&dir, &["list"])).contains('a'), "no box is made");

    let mut server = begun(&["mcp"]);
    let (mut to, mut from) = (server.stdin.take().unwrap(), BufReader::new(server.stdout.take().unwrap()));
    let mut asks = |message: &str| {
        writeln!(to, "{message}").unwrap();
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        line
    };
    let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"a test","version":"0"}}}"#;
    assert!(asks(hello).contains("cardboard"));
    copied(&next);
    fs::rename(&next, &own).unwrap();
    let call = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"box_create","arguments":{"name":"b","image":"small"}}}"#;
    let answered = asks(call);
    assert!(answered.contains("created: b"), "{answered}");
    drop(to);
    assert_eq!(server.wait().unwrap().code(), Some(0));
}

/// A folder that can't be read for an instant, as while a package is installed, is not taken for a full disk. One that
/// stays so ends the command, and what is said names the reason.
#[test]
fn a_folder_that_can_not_be_read_for_an_instant_does_not_end_a_command() {
    let dir = base("unread");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let run = |options: &[&str], line: &str| {
        let words = [&["exec", "a"], options, &["--", "sh", "-c", line]].concat();
        let o = cardboard(&dir, &words);
        (err(&o), o.status.code())
    };
    let (text, code) = run(&["--disk", "30"], "mkdir x; chmod 000 x; sleep 0.4; chmod 700 x; sleep 0.5");
    assert_eq!(code, Some(0), "{text}");
    let (text, code) = run(&["--disk", "30"], "chmod 000 x; sleep 20");
    assert!(code == Some(137) && text.contains("has a folder that can't be read"), "{code:?}: {text}");
    assert_eq!(run(&[], "chmod 700 x").1, Some(0));
    let (text, code) = run(&["--disk", "30"], "mkdir /tmp/x; chmod 000 /tmp/x; sleep 20");
    assert!(code == Some(137) && text.contains("has a folder that can't be read"), "{code:?}: {text}");
    // The next command has a /tmp with nothing in it all the same.
    assert_eq!(run(&[], "test -z \"$(ls -A /tmp)\""), (String::new(), Some(0)));
    // What can be read is counted all the same. Most of it is there before, so that the rest is written in no time.
    assert_eq!(run(&[], "head -c 2900000 /dev/zero > big").1, Some(0));
    let (text, code) = run(&["--disk", "3"], "mkdir /tmp/x; chmod 000 /tmp/x; head -c 900000 /dev/zero >> big; sleep 20");
    assert!(code == Some(137) && text.contains("went over its 3 MB of disk"), "{code:?}: {text}");
    assert_eq!(run(&[], "rm big").1, Some(0));
    let (text, code) = run(&["--disk", "3"], "head -c 9000000 /dev/zero > big; sleep 20");
    assert!(code == Some(137) && text.contains("went over its 3 MB of disk"), "{code:?}: {text}");
}

/// A shell in a box, and every name that a command or an option had up to 0.1.1.
#[test]
fn a_box_is_opened_and_the_names_of_before_still_work() {
    let dir = base("names-of-before");
    let repo = dir.join("repo").display().to_string();
    let both = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o).trim().to_string(), err(&o).trim().to_string(), o.status.code())
    };
    let is_now = |old: &str, new: &str| format!("cardboard: `cardboard {old}` is now `cardboard {new}`");
    let made = both(&["make", "a", "--of", &repo, "--ask", "--answer", "no"]);
    let said = format!("{}, and `--of` is now `--dir`, and `--answer` is now `--policy`", is_now("make", "create"));
    assert_eq!(made, ("created: a".into(), said, Some(0)));

    let open = |words: &[&str], typed: &str| {
        let mut shell = Command::new(&built().0);
        shell.arg("open").args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let mut shell = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        shell.stdin.take().unwrap().write_all(typed.as_bytes()).unwrap();
        let o = shell.wait_with_output().unwrap();
        (out(&o).trim().to_string(), err(&o).trim().to_string(), o.status.code())
    };
    assert_eq!(
        open(&["a"], "echo by the box > new; cat said; exit 7\n"),
        ("from the folder".into(), String::new(), Some(7))
    );
    assert_eq!(open(&["a", "--env", "HAS=it"], "echo $HAS\n").0, "it");
    let refused = open(&["a", "--", "ls"], "");
    assert!(refused.2 == Some(4) && refused.1.contains("`cardboard exec BOX -- COMMAND`"), "{refused:?}");
    assert!(open(&[], "").1.contains("write it as `cardboard open BOX [OPTIONS]`"));

    assert_eq!(both(&["in", "a", "--", "cat", "new"]), ("by the box".into(), String::new(), Some(0)));
    let (printed, note, code) = both(&["in", "a", "--seconds", "9", "--", "echo", "--of"]);
    assert_eq!((printed.as_str(), note.as_str(), code), ("--of", "cardboard: `--seconds` is now `--timeout`", Some(0)));
    assert_eq!(both(&["mark", "a", "said", "--take"]), ("a@1".into(), is_now("mark", "tape"), Some(0)));
    assert!(both(&["history", "a"]).0.contains("said --take"));
    for (words, new, prints) in [
        (&["changed", "a"][..], "status", "added    /work/new"),
        (&["back", "a", "0"], "restore", "a is as it began"),
        (&["back", "a", "1"], "restore", "a is as it was at mark 1"),
        (&["forget", "a", "1"], "prune", "a has only mark 1"),
        (&["with", "a"], "config", "a runs every command with: --ask --policy no"),
        (&["take", "a"], "unpack", "unpacked a into"),
        (&["asked", "a"], "requests", ""),
        (&["machine"], "doctor", ""),
        (&["drop", "a"], "rm", "removed: a"),
    ] {
        let (printed, note, code) = both(words);
        assert!(code == Some(0) && note.starts_with(&is_now(words[0], new)), "{words:?}: {note}");
        assert!(printed.contains(prints), "{words:?}: {printed}");
    }
    assert!(Path::new(&repo).join("new").exists());
    let (_, why, code) = both(&["log", "a"]);
    assert!(code == Some(4) && why.contains("`cardboard logs BOX`") && why.contains("`cardboard audit BOX`"), "{why}");
    assert!(both(&["help", "make"]).0.starts_with("cardboard create BOX"));

    // A box that 0.1.1 wrote down has the options of then, and is read, shown and entered with the ones of now.
    assert_eq!(both(&["create", "old", "--ask", "--policy", "no"]).2, Some(0));
    let written = dir.join("data/cardboard/boxes/old/box.json");
    let then = fs::read_to_string(&written).unwrap().replace("--policy", "--answer");
    assert!(then.contains("--answer"));
    fs::write(&written, then).unwrap();
    assert_eq!(both(&["config", "old"]).0, "old runs every command with: --ask --policy no");
    assert_eq!(both(&["exec", "old", "--", "echo", "still here"]), ("still here".into(), String::new(), Some(0)));
}

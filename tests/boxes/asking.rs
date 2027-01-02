//! Asking from inside for a host, a request, a limit or a value, and the answers.

use super::*;

/// The megabytes that a box is held to from outside where it may have so many: its machine takes some besides.
fn around(mb: u64) -> u64 {
    if in_a_vm() { mb + mb / 50 + 320 } else { mb }
}

#[test]
fn a_command_asks_from_inside_for_a_host_and_is_given_it_or_refused() {
    use serde_json::Value;
    let dir = base("asked");
    let linux = dir.join("linux");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let in_box = |words: &[&str]| inside(&dir, "a", &[], words);
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    // A host that this test is, at an address of this machine that is not its loopback: a box does not ask for
    // that one. Which address that is, is found without a packet being sent.
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let route = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    route.connect("192.0.2.1:9").expect("the test needs an address of this machine besides its loopback");
    let here = format!("{}:{}", route.local_addr().unwrap().ip(), listener.local_addr().unwrap().port());
    fn asks<'a>(more: &[&'a str]) -> Vec<&'a str> {
        [&["/run/bin/cardboard", "ask", "host"][..], more].concat()
    }

    // In a box that takes no askings, a command that asks is told that nobody is there.
    let (told, code) = in_box(&asks(&[&here]));
    assert!(code == Some(2) && told.contains("nobody is there to ask"), "{told}");
    // In one that does, and has no way out at all: a refusal says how to ask.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &["--ask"], &["/bin/probe", "wait", "60"]);
    until("the first command to run", || running.exists());
    let refusal = format!(
        "HTTP/1.1 403 Forbidden: cardboard: {here} is not among the hosts this box may reach. Ask for it with \
         `cardboard ask host {here} --why WORDS`"
    );
    assert_eq!(said(&["requests", "a"]), ("a asks for nothing now".to_string(), Some(0)));
    assert_eq!(in_box(&["/bin/probe", "connect", &here]).0, refusal);
    // The host that was tried is asked for by that alone: whoever started the box is shown it, and nobody in the
    // box waits.
    let tried = |n: u32, host: &str| {
        let line = format!("{n}  a way to {host}  (tried, and not asked for)");
        until("what was tried to be listed", || out(&cardboard(&dir, &["requests", "a"])).trim() == line);
    };
    tried(1, &here);
    let kept: Value = serde_json::from_str(&out(&cardboard(&dir, &["requests", "a", "--json"]))).unwrap();
    assert_eq!(
        (kept["for"].as_str(), kept["host"].as_str(), kept["tried"].as_bool()),
        (Some("host"), Some(here.as_str()), Some(true))
    );

    // It asks, and waits. Out here the asking is listed with what is asked for as this side read it, and the box's
    // reason as the box's own. A yes gives the host, and the command that asked is told so.
    let waits_for = |n: u32, host: &str| {
        let line = format!("{n}  a way to {host}");
        until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).starts_with(&line));
    };
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&[&here, "--why", "to reach the test"])));
        let asked = format!("2  a way to {here}  (in the box's own words: to reach the test)");
        until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).lines().any(|line| line == asked));
        let kept = out(&cardboard(&dir, &["requests", "a", "--json"]));
        let kept: Value = serde_json::from_str(kept.lines().last().unwrap()).unwrap();
        assert_eq!(
            (kept["n"].as_u64(), kept["for"].as_str(), kept["host"].as_str(), kept["tried"].as_bool()),
            (Some(2), Some("host"), Some(here.as_str()), None)
        );
        assert_eq!(said(&["approve", "a", "2"]).0, format!("a has a way to {here} for as long as its command runs"));
        let given = format!("given: {here} can be reached from this box for as long as its command runs");
        assert_eq!(asker.join().unwrap(), (given, Some(0)));
    });
    assert_eq!(in_box(&["/bin/probe", "connect", &here]).0, "HTTP/1.1 200 Connection established");
    assert_eq!(in_box(&asks(&[&here])), (format!("{here} is on this box's list already"), Some(0)));
    // What was tried is no longer asked for, now that the host is on the box's list.
    until("what was tried to be taken back", || said(&["requests", "a"]).0 == "a asks for nothing now");
    // A no, an asking that nobody answers in the time it gave, and one that is not understood.
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&["pypi.org"])));
        waits_for(3, "pypi.org");
        assert_eq!(said(&["deny", "a", "3"]).0, "a was refused a way to pypi.org");
        assert_eq!(asker.join().unwrap(), ("refused: pypi.org stays closed to this box".to_string(), Some(1)));
    });
    let (told, code) = in_box(&asks(&["example.org:8080", "--wait", "1"]));
    assert!(code == Some(2) && told.starts_with("no answer came, so example.org:8080 stays closed"), "{told}");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "network", "all"]);
    assert!(
        code == Some(4) && told.contains("`network` can't be asked for; a host, a request, a higher limit and a value can"),
        "{told}"
    );
    // More memory than the box was given: asked for with what it has beside it, and its limit is raised on a yes.
    let limit = || {
        let cgroup = PathBuf::from(fs::read_to_string(&running).unwrap().trim());
        fs::read_to_string(cgroup.join("memory.max")).unwrap().trim().parse::<u64>().unwrap() >> 20
    };
    assert_eq!(limit(), around(1024));
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&["/run/bin/cardboard", "ask", "memory", "2048", "--why", "the linker"]));
        until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).starts_with("5  "));
        let listed = out(&cardboard(&dir, &["requests", "a"]));
        let shown = "5  2048 MB of memory, where it has 1024 MB of memory  (in the box's own words: the linker)";
        assert_eq!(listed.trim(), shown);
        assert_eq!(said(&["approve", "a", "5"]).0, "a has 2048 MB of memory for as long as its command runs");
        let given = "given: this box has 2048 MB of memory for as long as its command runs";
        assert_eq!(asker.join().unwrap(), (given.to_string(), Some(0)));
    });
    assert_eq!(limit(), around(2048));
    let has = ("this box has 2048 MB of memory already".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "512"]), has);
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "processes", "512", "--wait", "1"]);
    assert!(code == Some(2) && told.starts_with("no answer came, so this box stays at 256 processes"), "{told}");
    // This machine itself is not asked for: whoever answered would read a host and open what listens out here.
    let (told, code) = in_box(&asks(&["127.0.0.1:6379"]));
    assert!(code == Some(1) && told.contains("a box does not ask for those"), "{told}");
    for (words, why) in [
        (vec!["approve", "a", "9"], "a is not asking 9, or no longer"),
        (vec!["approve", "a", "1"], "a is not asking 1, or no longer"),
        (vec!["approve", "a", "one"], "`one` is not a number that `cardboard requests a` shows"),
        (vec!["answer", "a", "1", "maybe"], "`answer` is two commands now"),
        (vec!["answer", "a", "1"], "`answer` is two commands now"),
        (vec!["deny", "a"], "write it as `cardboard deny BOX N`"),
        (vec!["requests", "nope"], "no box called nope"),
        (vec!["exec", "a", "--ask", "--network", "--", "true"], "give one of the two"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // A host that is tried and refused, and then given by whoever was shown it: the next try reaches it. One that
    // is refused stays closed, to a program that asks for it too, and is not shown again.
    let third = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let third = format!("{}:{}", route.local_addr().unwrap().ip(), third.local_addr().unwrap().port());
    assert!(in_box(&["/bin/probe", "connect", &third]).0.starts_with("HTTP/1.1 403 Forbidden"));
    tried(7, &third);
    // Answered for good, it is what the box is entered with from now on, written down by whoever runs its command.
    assert_eq!(said(&["config", "a"]).0, "a has no options of its own: each command runs with what it is given");
    let kept = format!("a has a way to {third}, now and for every command from now on");
    assert_eq!(said(&["approve", "a", "7", "--always"]).0, kept);
    assert_eq!(said(&["config", "a"]).0, format!("a runs every command with: --allow {third}"));
    until("the host to be reached", || {
        in_box(&["/bin/probe", "connect", &third]).0 == "HTTP/1.1 200 Connection established"
    });
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    tried(8, "tried.example:8443");
    assert_eq!(said(&["deny", "a", "8"]).0, "a was refused a way to tried.example:8443");
    // The refusal is in the record once it is kept, and from then on a program that asks is refused unasked.
    until("the refusal to be kept", || out(&cardboard(&dir, &["audit", "a"])).contains("tried to reach tried.example:8443"));
    let (told, code) = in_box(&asks(&["tried.example:8443"]));
    assert!(code == Some(1) && told.contains("it was refused before"), "{told}");
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    // A program that knows of no proxy asks for a name's address and is told that there is no such name. That name
    // is shown as well, and once it is given, it has an address.
    assert_eq!(in_box(&["/bin/probe", "lookup", "named.example"]).0, "no address");
    tried(9, "named.example");
    assert_eq!(said(&["approve", "a", "9"]).0, "a has a way to named.example for as long as its command runs");
    until("the name to have an address", || in_box(&["/bin/probe", "lookup", "named.example"]).0.starts_with("198.1"));
    // This machine is not shown when it is tried: the asking after this one has the number that follows the last.
    assert!(in_box(&["/bin/probe", "connect", "127.0.0.1:6379"]).0.starts_with("HTTP/1.1 403 Forbidden"));

    // An answer that holds for the box: the command has what it asked for, and every command after it is entered
    // with that, as `cardboard config` says. Of a limit there is one, and the one given last holds.
    let second = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let other = format!("{}:{}", route.local_addr().unwrap().ip(), second.local_addr().unwrap().port());
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&[&other])));
        waits_for(10, &other);
        let kept = format!("a has a way to {other}, now and for every command from now on");
        assert_eq!(said(&["approve", "a", "10", "--always"]).0, kept);
        let given = format!("given: {other} can be reached from this box for as long as its command runs");
        assert_eq!(asker.join().unwrap(), (given, Some(0)));
    });
    assert_eq!(in_box(&["/bin/probe", "connect", &other]).0, "HTTP/1.1 200 Connection established");
    for (n, amount) in [(11, "3072"), (12, "4096")] {
        std::thread::scope(|both| {
            let asker = both.spawn(|| in_box(&["/run/bin/cardboard", "ask", "memory", amount]));
            until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).starts_with(&format!("{n}  ")));
            let (text, code) = said(&["approve", "a", &n.to_string(), "--always"]);
            assert!(code == Some(0) && text.ends_with("now and for every command from now on"), "{text}");
            assert_eq!(asker.join().unwrap().1, Some(0));
        });
    }
    assert_eq!(limit(), around(4096));
    assert_eq!(
        said(&["config", "a"]).0,
        format!("a runs every command with: --allow {third} --allow {other} --memory 4096")
    );
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // What was given with a yes lasted as long as that command. The next one starts with what it is given itself,
    // and with what the box runs every command with: the host that was given for good, and the memory.
    let (told, code) = inside(&dir, "a", &["--ask"], &["/bin/probe", "connect", &here]);
    assert!(code == Some(0) && told.starts_with("HTTP/1.1 403 Forbidden"), "{told}");
    assert_eq!(in_box(&["/bin/probe", "connect", &other]).0, "HTTP/1.1 200 Connection established");
    let mut next = started(&dir, "a", &[], &["/bin/probe", "wait", "60"]);
    until("the next command to run", || running.exists());
    assert_eq!(limit(), around(4096));
    assert!(Command::new("kill").arg(next.id().to_string()).status().unwrap().success());
    let _ = next.wait();
    until("the box to be idle", || !running.exists());
    // Every asking is in the record, under the command that ran, with how it ended and who decided.
    let o = cardboard(&dir, &["audit", "a", "--json"]);
    let lines: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let command = lines.iter().find(|line| line["what"] == "command" && line["ask"] == true).unwrap();
    let asked: Vec<&Value> = lines.iter().filter(|line| line["what"] == "asked").collect();
    let short: Vec<(&str, &str, &str)> = asked
        .iter()
        .map(|line| {
            let what = line["host"].as_str().unwrap_or_else(|| line["for"].as_str().unwrap());
            (what, line["answer"].as_str().unwrap(), line["by"].as_str().unwrap())
        })
        .collect();
    let want = [
        (here.as_str(), "yes", "answer"),
        ("pypi.org", "no", "answer"),
        ("example.org:8080", "none", "nobody"),
        ("memory", "yes", "answer"),
        ("processes", "none", "nobody"),
        ("127.0.0.1:6379", "no", "rule"),
        (third.as_str(), "yes", "answer"),
        ("tried.example:8443", "no", "answer"),
        ("tried.example:8443", "no", "rule"),
        ("named.example", "yes", "answer"),
        (other.as_str(), "yes", "answer"),
        ("memory", "yes", "answer"),
        ("memory", "yes", "answer"),
    ];
    assert_eq!(short, want);
    assert_eq!((asked[3]["amount"].as_u64(), asked[3]["has"].as_u64()), (Some(2048), Some(1024)));
    let waited = |line: &&Value| line["by"] == "rule" || line["seconds"].as_f64().is_some();
    assert!(asked.iter().all(|line| line["id"] == command["id"] && waited(line)), "{asked:?}");
    assert_eq!(asked[0]["why"].as_str(), Some("to reach the test"));
    let told = said(&["audit", "a"]).0;
    let given = format!("asked for a way to {here} (in its own words: to reach the test): given");
    assert!(told.contains(&given) && told.contains("asked for a way to pypi.org: refused"), "{told}");
    assert!(told.contains(&format!("tried to reach {third}, which was not on its list: given")), "{told}");
    assert!(told.contains("tried to reach tried.example:8443, which was not on its list: refused"), "{told}");
    // An asking that a command left which is over is nobody's: no program is there to be given anything.
    let left = dir.join("data/cardboard/boxes/a/desk");
    fs::create_dir_all(&left).unwrap();
    fs::write(left.join("99.json"), r#"{"n": 99, "for": "host", "host": "left.example"}"#).unwrap();
    for always in [&[][..], &["--always"]] {
        let (told, code) = said(&[&["approve", "a", "99"], always].concat());
        assert!(code == Some(4) && told.contains("a runs no command now"), "{told}");
    }
    assert!(left.join("99.json").exists() && !said(&["config", "a"]).0.contains("left.example"));
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn what_was_said_beforehand_answers_a_box_and_nobody_is_asked() {
    use serde_json::Value;
    // The host of this test listens at an address of this machine that is not its loopback, where it has one.
    let Some(own) = an_address_of_this_machine() else {
        eprintln!("this machine has no address but its loopback: no host was given by what was said beforehand");
        return;
    };
    let dir = base("beforehand");
    let linux = dir.join("linux");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let in_box = |words: &[&str]| inside(&dir, "a", &[], words);
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let here = format!("{own}:{}", listener.local_addr().unwrap().port());

    // An answer is for a box whose commands may ask, and is written as an answer.
    let (told, code) = inside(&dir, "a", &["--policy", "no"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && told.contains("give --ask as well"), "{told}");
    let (told, code) = inside(&dir, "a", &["--ask", "--policy", "perhaps"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && told.contains("--policy 'perhaps': write `yes host HOST`"), "{told}");
    // That is said when a box is to keep one, too, and not when it is first entered.
    for words in [
        &["config", "a", "--ask", "--policy", "perhaps"][..],
        &["create", "b", "--image", "small", "--ask", "--policy", "yes"],
    ] {
        let (told, code) = said(words);
        assert!(code == Some(4) && told.contains("write `yes host HOST`"), "{told}");
    }
    for words in [&["config", "a", "--policy", "no"][..], &["create", "b", "--image", "small", "--policy", "no host"]] {
        let (told, code) = said(words);
        assert!(code == Some(4) && told.contains("give --ask as well"), "{told}");
    }
    assert_eq!(said(&["config", "a"]).0, "a has no options of its own: each command runs with what it is given");

    // The host of this test and memory up to 2048 MB are given, every other host and every asking for processes
    // is refused, and of the rest nothing is said.
    let yes = format!("yes host {here}");
    let answers =
        ["--ask", "--policy", &yes, "--policy", "yes memory 2048", "--policy", "no host", "--policy", "no processes"];
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &answers, &["/bin/probe", "wait", "60"]);
    until("the first command to run", || running.exists());
    // A program tries the host and is refused, as it is not on the list. That it tried is answered by what was
    // said, and its next try reaches the host.
    assert!(in_box(&["/bin/probe", "connect", &here]).0.starts_with("HTTP/1.1 403 Forbidden"));
    until("the host to be reached", || in_box(&["/bin/probe", "connect", &here]).0 == "HTTP/1.1 200 Connection established");
    until("that to be in the record", || out(&cardboard(&dir, &["audit", "a"])).contains("tried to reach"));
    // A host that the answers refuse: a program that asks is told so at once, and one that tries is left alone.
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "host", "other.example", "--why", "to see"]);
    assert!(code == Some(1) && told.contains("other.example stays closed to this box"), "{told}");
    assert!(told.contains("Whoever started the box said so beforehand, and nobody is asked"), "{told}");
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    // Memory up to what was said is given, and the limit is raised. More than that is asked of whoever is there,
    // who is nobody here.
    let limit = || {
        let cgroup = PathBuf::from(fs::read_to_string(&running).unwrap().trim());
        fs::read_to_string(cgroup.join("memory.max")).unwrap().trim().parse::<u64>().unwrap() >> 20
    };
    let given = ("given: this box has 2048 MB of memory for as long as its command runs".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "2048"]), given);
    assert_eq!(limit(), around(2048));
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "memory", "4096", "--wait", "1"]);
    assert!(code == Some(2) && told.starts_with("no answer came, so this box stays at 2048 MB of memory"), "{told}");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "processes", "512"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    // Nothing was asked of anybody but the one thing that no answer named, which has the first number.
    assert_eq!(said(&["requests", "a"]).0, "a asks for nothing now");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // The record has each with who decided: what was said beforehand, and nobody.
    let lines: Vec<Value> =
        out(&cardboard(&dir, &["audit", "a", "--json"])).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let asked: Vec<String> = lines
        .iter()
        .filter(|line| line["what"] == "asked")
        .map(|line| {
            let what = line["host"].as_str().unwrap_or_else(|| line["for"].as_str().unwrap());
            format!("{what} {} {} {}", line["answer"], line["by"], line["n"])
        })
        .collect();
    let want = [
        format!(r#"{here} "yes" "beforehand" null"#),
        r#"other.example "no" "beforehand" null"#.to_string(),
        r#"memory "yes" "beforehand" null"#.to_string(),
        r#"memory "none" "nobody" 1"#.to_string(),
        r#"processes "no" "beforehand" null"#.to_string(),
    ];
    assert_eq!(asked, want);
    let told = said(&["audit", "a"]).0;
    assert!(
        told.contains(&format!("tried to reach {here}, which was not on its list: given, as was said beforehand")),
        "{told}"
    );
    assert!(told.contains("asked for a way to other.example (in its own words: to see): refused, as was said beforehand"));

    // A box keeps its answers as it keeps what else it is entered with, and a command that is given nothing has them.
    assert_eq!(said(&["config", "a", "--ask", "--policy", "no host", "--policy", "yes memory 1536"]).1, Some(0));
    assert_eq!(said(&["config", "a"]).0, "a runs every command with: --ask --policy 'no host' --policy 'yes memory 1536'");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "host", "other.example"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    let given = ("given: this box has 1536 MB of memory for as long as its command runs".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "1536"]), given);
    // What a command is given itself comes before what the box runs every command with: its yes holds over the box's no.
    let own = ["--policy", "yes host named.example"];
    let (told, code) = inside(&dir, "a", &own, &["/run/bin/cardboard", "ask", "host", "named.example"]);
    assert_eq!(
        (told.as_str(), code),
        ("given: named.example can be reached from this box for as long as its command runs", Some(0))
    );
    let (told, code) = inside(&dir, "a", &own, &["/run/bin/cardboard", "ask", "host", "other.example"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_command_asks_for_the_use_of_a_value_that_was_offered_and_never_holds_it() {
    use serde_json::{Value, json};
    let dir = base("offered");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    // A value is offered for one host and not given. The box's command waits, and commands that join it do the work.
    let offer = format!("TOKEN@{host}");
    let entered = |options: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args([&["exec", "a"][..], options, &["--", "sleep", "60"]].concat());
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted);
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn().unwrap()
    };
    let without_asking = entered(&["--offer", &offer]).wait_with_output().unwrap();
    assert!(without_asking.status.code() == Some(4) && err(&without_asking).contains("give --ask as well"));
    let mut first = entered(&["--ask", "--offer", &offer]);
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    // Before it is given, the box holds a stand-in, and the host the value is for is not reached at all.
    assert!(in_box("echo $TOKEN").0.starts_with("cardboard-stand-in-"));
    let (unreached, _) = in_box(&format!("curl -sS -m 5 -o /dev/null https://{host}/early; echo \"curl ended with $?\""));
    assert!(!unreached.ends_with("curl ended with 0") && got.lock().unwrap().is_empty(), "{unreached}");
    // It asks for the use of it, by the name alone. Out here that is shown with the host it was offered for.
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box("cardboard ask value TOKEN --why 'to call the host'"));
        let shown = format!("1  the use of TOKEN on the way to {host}  (in the box's own words: to call the host)");
        until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).trim() == shown);
        // A value is given to one command and to no box for good, which is said before anything is answered.
        let (text, code) = said(&["approve", "a", "1", "--always"]);
        assert!(code == Some(4) && text.contains("a value is given to one command"), "{text}");
        let given = format!("a has the use of TOKEN on the way to {host} for as long as its command runs");
        assert_eq!(said(&["approve", "a", "1"]).0, given);
        let (told, code) = asker.join().unwrap();
        assert!(
            code == Some(0) && told.starts_with(&format!("given: TOKEN is put into this box's requests to {host}")),
            "{told}"
        );
    });
    // From then on a request to that host goes, with the value put in on the way. The box still holds the stand-in.
    let call = format!(
        r#"until curl -sS -m 5 -H "Authorization: Bearer $TOKEN" https://{host}/ok 2> /dev/null; do sleep 0.1; done"#
    );
    assert_eq!(in_box(&call).0, "from a host");
    let reached = got.lock().unwrap().clone();
    assert!(reached.len() == 1 && reached[0].contains("Bearer the real value\r\n"), "{reached:?}");
    assert!(in_box("echo $TOKEN").0.starts_with("cardboard-stand-in-"));
    assert_eq!(in_box("cardboard ask value TOKEN"), ("TOKEN is put into this box's requests already".to_string(), Some(0)));
    // A variable of whoever started the box that was not offered is asked of nobody.
    let (told, code) = in_box("cardboard ask value HOME");
    assert!(code == Some(1) && told.contains("HOME is no value this box may ask for the use of"), "{told}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // The record: what was offered, the asking and its answer, the request, and how often the value was put in. The
    // value is nowhere in it.
    let record = out(&cardboard(&dir, &["audit", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let of = |what: &str| -> Vec<&Value> { lines.iter().filter(|line| line["what"] == what).collect() };
    let command = of("command").into_iter().find(|line| line.get("joined").is_none()).unwrap();
    assert_eq!((&command["offers"], command.get("values")), (&json!([offer]), None), "{command}");
    let asked = of("asked");
    assert_eq!(
        (asked[0]["for"].as_str(), asked[0]["value"].as_str(), asked[0]["answer"].as_str()),
        (Some("value"), Some("TOKEN"), Some("yes"))
    );
    assert_eq!(
        (&asked[0]["hosts"], asked[1]["value"].as_str(), asked[1]["by"].as_str()),
        (&json!([host]), Some("HOME"), Some("rule"))
    );
    let requests = of("request");
    assert_eq!((requests.len(), requests[0]["path"].as_str(), &requests[0]["values"]), (1, Some("/ok"), &json!(["TOKEN"])));
    let ended = of("ended").into_iter().find(|line| line["id"] == command["id"]).unwrap();
    assert_eq!(ended["values"], json!([{"name": "TOKEN", "host": "127.0.0.1", "requests": 1}]));
    assert!(!record.contains("the real value"), "{record}");
    let told = out(&cardboard(&dir, &["audit", "a"]));
    assert!(
        told.contains(&format!(
            "asked for the use of TOKEN on the way to {host} (in its own words: to call the host): given"
        )),
        "{told}"
    );

    // A connection that stood before the yes. Here the host is read from the start, because a rule names it, so a
    // program reaches it and is sent on with the stand-in. One that makes several requests on one connection, as
    // most do, has the value put in from the request after the yes on, and not only on a connection it opens later.
    let rule = format!("GET {host}/*");
    let mut second = entered(&["--ask", "--request", &rule, "--offer", &offer]);
    until("the second command to run", || running.exists());
    let script = format!(
        r#"
import http.client, os, subprocess
one = http.client.HTTPSConnection("127.0.0.1", {port})
def get(path):
    one.request("GET", path, headers={{"Authorization": "Bearer " + os.environ["TOKEN"]}})
    return one.getresponse().read()
get("/again/before")
subprocess.run(["cardboard", "ask", "value", "TOKEN"], check=True, stdout=subprocess.DEVNULL)
get("/again/after")
print("both on one connection")
"#
    );
    std::thread::scope(|both| {
        let asker = both.spawn(|| {
            let ended = inside(&dir, "a", &[], &["python3", "-c", &script]);
            // Said where the test fails: how the program that was to ask ended.
            eprintln!("the program that asks: {ended:?}");
            ended
        });
        let listed = || out(&cardboard(&dir, &["requests", "a"]));
        until("the second asking to be listed", || listed().contains("the use of TOKEN"));
        let n = listed().split_whitespace().next().unwrap().to_string();
        assert_eq!(said(&["approve", "a", &n]).1, Some(0));
        assert_eq!(asker.join().unwrap(), ("both on one connection".to_string(), Some(0)));
    });
    let heard = got.lock().unwrap().clone();
    let again: Vec<&String> = heard.iter().filter(|request| request.starts_with("GET /again")).collect();
    assert_eq!(again.len(), 2, "{heard:?}");
    assert!(again[0].contains("Bearer cardboard-stand-in-") && again[1].contains("Bearer the real value\r\n"), "{again:?}");
    assert!(Command::new("kill").arg(second.id().to_string()).status().unwrap().success());
    let _ = second.wait();
    until("the box to be idle again", || !running.exists());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_command_asks_for_a_request_and_is_given_that_request_and_no_other() {
    use serde_json::Value;
    let dir = base("asked-request");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    // The box may read what lies under /ok on the host. What else it needs of the host, it asks for.
    let rule = format!("GET {host}/ok/*");
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--ask", "--request", &rule, "--", "sleep", "60"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
    let mut first = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answered = |method: &str, path: &str| {
        in_box(&format!(r#"curl -sS -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "https://{host}{path}""#)).0
    };
    assert_eq!((answered("GET", "/ok/1").as_str(), answered("POST", "/hook").as_str()), ("200", "403"));
    // The refusal names the command to ask with, so a program that reads what it is told finds it by itself.
    let refusal = in_box(&format!(r#"curl -sS -m 10 -X POST "https://{host}/hook""#)).0;
    assert!(refusal.contains(&format!("`cardboard ask request 'POST {host}/hook' --why WORDS` asks for it")), "{refusal}");
    // It asks for the one request, which is shown out here as it is written.
    std::thread::scope(|both| {
        // Nothing is asked yet, and a program that waits a second for an asking is told so after that second.
        let began = std::time::Instant::now();
        let o = cardboard(&dir, &["requests", "a", "--wait", "1"]);
        assert_eq!((out(&o).as_str(), err(&o).as_str()), ("", "a asked for nothing in 1 second\n"));
        assert!(began.elapsed() >= std::time::Duration::from_secs(1));
        let asker = both.spawn(|| in_box(&format!("cardboard ask request 'POST {host}/hook' --why 'to tell it'")));
        // Waited for, the asking is told as soon as it is there.
        let shown = format!("1  the request POST {host}/hook  (in the box's own words: to tell it)");
        assert_eq!(out(&cardboard(&dir, &["requests", "a", "--wait", "30"])).trim(), shown);
        let given = format!("a has the request POST {host}/hook, now and for every command from now on");
        assert_eq!(said(&["approve", "a", "1", "--always"]).0, given);
        let (told, code) = asker.join().unwrap();
        assert!(code == Some(0) && told.starts_with(&format!("given: POST {host}/hook may be made")), "{told}");
    });
    // That request goes from then on, and nothing else of the host does: not another path, and not another method.
    assert_eq!(answered("POST", "/hook"), "200");
    assert_eq!((answered("POST", "/other").as_str(), answered("GET", "/hook").as_str()), ("403", "403"));
    assert_eq!(
        in_box(&format!("cardboard ask request 'POST {host}/hook'")).0,
        format!("POST {host}/hook may be made already")
    );
    // The host as a whole is not asked for, and neither is a place of this machine that no rule names.
    let (told, code) = in_box(&format!("cardboard ask host {host}"));
    assert!(code == Some(1) && told.contains("is not opened as a whole"), "{told}");
    let (told, code) = in_box("cardboard ask request 'GET 127.0.0.1:9/admin'");
    assert!(code == Some(1) && told.contains("a box does not ask for those"), "{told}");
    // The host got the two requests that were passed on, and none of the three that were not.
    let heard = got.lock().unwrap().clone();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with("GET /ok/1 ") && heard[1].starts_with("POST /hook "), "{heard:?}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    // A box that runs nothing has nobody in it who could ask, and is not waited on.
    let o = cardboard(&dir, &["requests", "a", "--wait", "30"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("", "a runs no command that could ask\n"));

    // The record: the asking with its answer, the two that nobody was asked about, and each request as it was read.
    let record = out(&cardboard(&dir, &["audit", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let of = |what: &str| -> Vec<&Value> { lines.iter().filter(|line| line["what"] == what).collect() };
    let asked: Vec<String> =
        of("asked").iter().map(|line| format!("{} {} {}", line["for"], line["answer"], line["by"])).collect();
    assert_eq!(asked, [r#""request" "yes" "answer""#, r#""host" "no" "rule""#, r#""request" "no" "rule""#]);
    assert_eq!(of("asked")[0]["request"].as_str(), Some(format!("POST {host}/hook").as_str()));
    let requests: Vec<String> =
        of("request").iter().map(|line| format!("{} {} {}", line["method"], line["path"], line["refused"])).collect();
    let want = [
        r#""GET" "/ok/1" null"#,
        r#""POST" "/hook" "403 Forbidden""#,
        r#""POST" "/hook" "403 Forbidden""#,
        r#""POST" "/hook" null"#,
        r#""POST" "/other" "403 Forbidden""#,
        r#""GET" "/hook" "403 Forbidden""#,
    ];
    assert_eq!(requests, want);
    let told = out(&cardboard(&dir, &["audit", "a"]));
    assert!(
        told.contains(&format!("asked for the request POST {host}/hook (in its own words: to tell it): given")),
        "{told}"
    );
    // The answer was for the box: a command that is given nothing itself makes that request, and no other.
    assert_eq!(said(&["config", "a"]).0, format!("a runs every command with: --request 'POST {host}/hook'"));
    let later = |method: &str, path: &str| {
        let line = format!(r#"curl -sS -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "https://{host}{path}""#);
        let mut c = Command::new(&built().0);
        c.args(["exec", "a", "--", "sh", "-c", &line]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
        out(&c.output().unwrap()).trim().to_string()
    };
    assert_eq!((later("POST", "/hook").as_str(), later("GET", "/ok/1").as_str()), ("200", "403"));
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_box_that_was_given_no_request_asks_for_one_and_its_host_is_reached_for_that_alone() {
    // A box does not ask for this machine's loopback, so the host of this test listens at another address of the
    // machine, where it has one.
    let Some(own) = an_address_of_this_machine() else {
        eprintln!("this machine has no address but its loopback: a request to a host that no rule named was not asked for");
        return;
    };
    let dir = base("asked-first-request");
    let (trusted, port, got) = a_host_at(&dir, &own);
    let host = format!("{own}:{port}");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    // Entered with --ask and nothing else: no host, no rule and no value. It is set up to have requests read all
    // the same, since it may come to ask for one.
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--ask", "--", "sleep", "60"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
    let mut first = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answered = |method: &str, address: &str| {
        let asks = format!(
            r#"curl -s -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "{address}"; echo " and curl ended with $?""#
        );
        in_box(&asks).0
    };
    // Before it asks, the host is not reached at all. That it was tried is shown out here, as the first asking.
    let before = answered("GET", &format!("https://{host}/ok/1"));
    // Said where the test fails: what the program was told when it tried.
    eprintln!("before it asked: {before}");
    assert_ne!(before, "200 and curl ended with 0");
    assert!(got.lock().unwrap().is_empty());
    let tried = format!("1  a way to {host}  (tried, and not asked for)");
    until("what was tried to be listed", || out(&cardboard(&dir, &["requests", "a"])).trim() == tried);
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&format!("cardboard ask request 'GET {host}/ok/*' --why 'to read it'")));
        let shown = format!("2  the request GET {host}/ok/*  (in the box's own words: to read it)");
        until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).lines().any(|line| line == shown));
        assert!(cardboard(&dir, &["approve", "a", "2"]).status.success());
        let (told, code) = asker.join().unwrap();
        let given =
            format!("given: GET {host}/ok/* may be made for as long as its command runs. Any other request to {host} is");
        assert!(code == Some(0) && told.starts_with(&given), "{told}");
    });
    // The host is under a rule now, and what was tried of it is no longer asked: a yes to that would open it whole.
    until("what was tried to be taken back", || !out(&cardboard(&dir, &["requests", "a"])).contains("a way to"));
    let o = cardboard(&dir, &["approve", "a", "1"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("a is not asking 1, or no longer"), "{}", err(&o));
    // The request it asked for goes, read on its way. Nothing else of the host does: not another method, not
    // another path, not the same path in the clear, and not another port.
    assert_eq!(answered("GET", &format!("https://{host}/ok/1")), "200 and curl ended with 0");
    assert_eq!(answered("POST", &format!("https://{host}/ok/1")), "403 and curl ended with 0");
    assert_eq!(answered("GET", &format!("https://{host}/other")), "403 and curl ended with 0");
    assert_eq!(answered("GET", &format!("http://{host}/ok/1")), "403 and curl ended with 0");
    assert_ne!(answered("GET", &format!("https://{own}:{}/ok/1", port.wrapping_add(1))), "200 and curl ended with 0");
    let heard = got.lock().unwrap().clone();
    assert!(heard.len() == 1 && heard[0].starts_with("GET /ok/1 "), "{heard:?}");
    // The host as a whole is not asked for once it is under a rule.
    let (told, code) = in_box(&format!("cardboard ask host {host}"));
    assert!(code == Some(1) && told.contains("is not opened as a whole"), "{told}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_command_asks_for_more_disk_and_more_processor_time_and_goes_on() {
    let dir = base("asked-limits");
    let repo = dir.join("repo");
    assert!(cardboard(&dir, &["create", "a", "--dir", repo.to_str().unwrap()]).status.success());
    // 40 MB of disk and one processor's worth of time, in a box that may ask.
    let mut first = started(&dir, "a", &["--ask", "--disk", "40", "--cpus", "1"], &["sleep", "60"]);
    let note = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || note.exists());
    let group = PathBuf::from(fs::read_to_string(&note).unwrap().trim());
    assert_eq!(fs::read_to_string(group.join("cpu.max")).unwrap().trim(), "100000 100000");
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answers = |n: &str, asks: &str, shown: &str| {
        std::thread::scope(|both| {
            let asker = both.spawn(|| in_box(asks));
            until("the asking to be listed", || out(&cardboard(&dir, &["requests", "a"])).trim() == format!("{n}  {shown}"));
            assert!(cardboard(&dir, &["approve", "a", n]).status.success());
            asker.join().unwrap()
        })
    };
    // More of each is asked for beside what the box has, and is the box's from the yes on.
    let has_one = in_a_vm();
    if has_one {
        // The machine of a box has as many processors as it began with, and nobody is asked for more.
        let (said, code) = in_box("cardboard ask cpus 2");
        assert!(code == Some(1) && said.contains("the processors it began with"), "{said}");
        assert_eq!(out(&cardboard(&dir, &["requests", "a"])), "");
    } else {
        let given = answers("1", "cardboard ask cpus 2", "the time of 2 processors, where it has the time of 1 processor");
        let said = "given: this box has the time of 2 processors for as long as its command runs";
        assert_eq!(given, (said.to_string(), Some(0)));
        assert_eq!(fs::read_to_string(group.join("cpu.max")).unwrap().trim(), "200000 100000");
    }
    let given =
        answers(if has_one { "1" } else { "2" }, "cardboard ask disk 200", "200 MB of disk, where it has 40 MB of disk");
    assert_eq!(given, ("given: this box has 200 MB of disk for as long as its command runs".to_string(), Some(0)));
    assert_eq!(in_box("cardboard ask disk 100").0, "this box has 200 MB of disk already");
    // It writes more than it could have held before, and is still running after what watches it has looked again.
    assert_eq!(in_box("head -c 80000000 /dev/zero > /work/large && sleep 1.5 && echo still here").0, "still here");
    assert!(note.exists());
    // What it holds beyond the new limit ends it, and the limit that is named is the one it was raised to.
    let _ = in_box("head -c 200000000 /dev/zero > /work/larger; sleep 5");
    let ended = first.wait().unwrap();
    assert_eq!(ended.code(), Some(137));
    until("the box to be idle", || !note.exists());
    let record = out(&cardboard(&dir, &["audit", "a"]));
    assert!(
        (has_one || record.contains("asked for the time of 2 processors: given"))
            && record.contains("asked for 200 MB of disk: given"),
        "{record}"
    );
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_request_that_was_answered_beforehand_is_given_with_nobody_asked_and_no_other_with_it() {
    let Some(own) = an_address_of_this_machine() else {
        eprintln!("this machine has no address but its loopback: a request to a host that no rule named was not asked for");
        return;
    };
    let dir = base("answered-request");
    let (trusted, port, got) = a_host_at(&dir, &own);
    let host = format!("{own}:{port}");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let ask = |what: &str| format!("cardboard ask request '{what} {host}/ok/1'; echo \"asked: $?\"");
    let curl = |method: &str| format!("curl -s -o /dev/null -w '%{{http_code}} ' -X {method} https://{host}/ok/1");
    let script = format!("{}; {}; {}; {}", ask("DELETE"), ask("GET"), curl("GET"), curl("DELETE"));
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--ask", "--policy", &format!("yes request GET {host}/ok/*"), "--policy", "no"]);
    c.args(["--", "sh", "-c", &script]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
    let o = c.stdin(std::process::Stdio::null()).output().unwrap();
    let said = out(&o);
    assert!(said.starts_with("asked: 1\ngiven: GET") && said.ends_with("asked: 0\n200 403 "), "{said}{}", err(&o));
    let heard = got.lock().unwrap().clone();
    assert!(heard.len() == 1 && heard[0].starts_with("GET /ok/1 "), "{heard:?}");
    let record = out(&cardboard(&dir, &["audit", "a"]));
    let given = format!("asked for the request GET {host}/ok/1: given, as was said beforehand");
    assert!(record.contains(&given) && record.contains("refused, as was said beforehand"), "{record}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

/// A program that drives a box is told of each asking and of each line of the record as it comes, and need not look
/// again and again. Whoever stops reading leaves nothing running.
#[test]
fn askings_and_the_record_are_followed_as_they_come() {
    use std::io::{BufRead, BufReader};
    let dir = base("followed");
    let follows = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let mut child = c.stdout(std::process::Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines().map(|line| line.unwrap());
        (child, lines)
    };
    let what = |line: Option<String>| -> serde_json::Value { serde_json::from_str(&line.expect("a line more")).unwrap() };
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let (mut log, mut lines) = follows(&["audit", "a", "--json", "--follow"]);
    assert_eq!(what(lines.next())["what"], "made");
    let asks = "for host in one two; do cardboard ask host $host.example.com; done; sleep 1";
    let mut runs = started(&dir, "a", &["--ask"], &["sh", "-c", asks]);
    assert_eq!(what(lines.next())["what"], "command");
    until("the command to run", || dir.join("data/cardboard/boxes/a/cgroup").exists());
    let (mut asked, mut askings) = follows(&["requests", "a", "--json", "--follow"]);
    for (n, host, answer) in [("1", "one.example.com", "no"), ("2", "two.example.com", "yes")] {
        let asking = what(askings.next());
        assert_eq!((asking["n"].to_string().as_str(), asking["host"].as_str()), (n, Some(host)));
        let verb = if answer == "yes" { "approve" } else { "deny" };
        assert!(cardboard(&dir, &[verb, "a", n]).status.success());
        let line = what(lines.next());
        assert_eq!((line["what"].as_str(), line["answer"].as_str()), (Some("asked"), Some(answer)));
    }
    // The askings end with the command, and the record with the box.
    assert_eq!(what(lines.next())["what"], "ended");
    runs.wait().unwrap();
    assert!(askings.next().is_none() && asked.wait().unwrap().success());
    let o = cardboard(&dir, &["requests", "a", "--follow"]);
    assert!(o.status.success() && out(&o).is_empty(), "nothing runs that could ask");
    let (mut unread, some) = follows(&["audit", "a", "--follow"]);
    drop(some);
    assert!(unread.wait().unwrap().success(), "nobody reads it");
    let (reads, writes) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut c = Command::new(&built().0);
    c.args(["audit", "a", "--follow"]).env("XDG_DATA_HOME", dir.join("data")).stdout(std::os::fd::OwnedFd::from(writes));
    let mut unread = c.spawn().unwrap();
    drop((c, reads));
    assert!(unread.wait().unwrap().success(), "nobody reads the socket it writes to");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    assert!(lines.next().is_none() && log.wait().unwrap().success());
    for (words, why) in [
        (["audit", "a", "--follow", "--check"], "goes without --follow"),
        (["requests", "a", "--follow", "--wait=1"], "so it goes without --wait"),
    ] {
        let o = cardboard(&dir, &words);
        assert!(!o.status.success() && (err(&o).contains(why) || err(&o).contains("no box called a")), "{}", err(&o));
    }
}

/// Commands that run beside each other ask beside each other too, and a yes to less takes nothing away.
#[test]
fn several_commands_of_a_box_ask_at_the_same_time() {
    let dir = base("asked-at-once");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let mut runs = started(&dir, "a", &["--ask", "--memory", "600"], &["sleep", "60"]);
    let note = dir.join("data/cardboard/boxes/a/cgroup");
    until("the box to run", || note.exists());
    let list = || out(&cardboard(&dir, &["requests", "a"]));
    std::thread::scope(|all| {
        let asks = |what: &'static str| {
            let dir = &dir;
            all.spawn(move || inside(dir, "a", &[], &["sh", "-c", &format!("cardboard ask {what}")]))
        };
        let more = asks("memory 1500");
        until("the first to be asked", || list().contains("1  1500 MB"));
        let others =
            ["processes 512", "memory 900", "request 'GET rules.example/v1/*'", "host rules.example", "host example.com"];
        let others: Vec<_> = others
            .into_iter()
            .enumerate()
            .map(|(n, what)| {
                let one = asks(what);
                until("the next to be asked", || list().lines().count() == n + 2);
                one
            })
            .collect();
        for line in list().lines().map(String::from).collect::<Vec<_>>() {
            let n = line.split(' ').next().unwrap();
            let verb = if line.contains("example.com") { "deny" } else { "approve" };
            let always = line.contains("memory") || line.contains("processes");
            let words = [&[verb, "a", n][..], if always { &["--always"] } else { &[] }].concat();
            assert!(cardboard(&dir, &words).status.success(), "{line}");
            // An answer is there before it is acted on, and the next one is to come after that.
            if line.contains("GET rules.example") {
                let acted_on = "asked for the request GET rules.example/v1/*: given";
                until("the request to be given", || out(&cardboard(&dir, &["audit", "a"])).contains(acted_on));
            }
        }
        let ended: Vec<_> = [more].into_iter().chain(others).map(|one| one.join().unwrap()).collect();
        let codes: Vec<_> = ended.iter().map(|one| one.1).collect();
        assert_eq!(codes, [Some(0), Some(0), Some(0), Some(0), Some(2), Some(1)], "{ended:?}");
        assert!(ended[2].0.starts_with("given: this box has 1500 MB"), "{ended:?}");
        assert!(ended[4].0.contains("rules.example is under rules by now"), "{ended:?}");
    });
    let kept = out(&cardboard(&dir, &["config", "a"]));
    assert_eq!(kept.trim(), "a runs every command with: --memory 1500 --processes 512");
    let group = PathBuf::from(fs::read_to_string(&note).unwrap().trim());
    let most = fs::read_to_string(group.join("memory.max")).unwrap().trim().parse::<u64>().unwrap();
    assert_eq!(most >> 20, around(1500));
    assert!(cardboard(&dir, &["stop", "a"]).status.success());
    runs.wait().unwrap();
}

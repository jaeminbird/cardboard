//! Commands that run in one box at the same time, and what the end of each is to the others.

use super::*;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The three kinds of box, each with what a command in it is started with: in namespaces with a cgroup and without one,
/// and held by Landlock.
fn kinds(dir: &Path) -> Vec<(&'static str, Option<&'static str>)> {
    let mut kinds = vec![("cgroup", None), ("none", Some("none"))];
    for (name, _) in &kinds {
        assert!(cardboard(dir, &["create", name]).status.success());
    }
    if cardboard(dir, &["create", "alone", "--boundary", "landlock"]).status.success() {
        kinds.push(("alone", None));
    }
    kinds
}

fn given(dir: &Path, cgroup: Option<&str>, words: &[&str]) -> Command {
    let mut c = Command::new(&built().0);
    c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    c.envs(cgroup.map(|cgroup| ("CARDBOARD_CGROUP", cgroup))).stdin(Stdio::null()).stdout(Stdio::piped());
    c.stderr(Stdio::piped());
    c
}

fn sh(dir: &Path, cgroup: Option<&str>, name: &str, line: &str) -> std::process::Child {
    given(dir, cgroup, &["exec", name, "--", "sh", "-c", line]).spawn().unwrap()
}

fn said(o: Output) -> (String, String, Option<i32>) {
    (out(&o), err(&o), o.status.code())
}

/// Whether a box runs something, as `cardboard list` says it.
fn runs(dir: &Path, name: &str) -> bool {
    let all = out(&cardboard(dir, &["list", "--json"]));
    all.lines().any(|line| line.contains(&format!("\"name\":\"{name}\"")) && line.contains("\"running\":true"))
}

#[test]
fn of_many_commands_at_once_each_runs_to_its_own_end() {
    let dir = base("beside-many");
    for (name, cgroup) in kinds(&dir) {
        let all: Vec<_> = (0..24)
            .map(|n| sh(&dir, cgroup, name, &format!("sleep 0.0{}; echo {n} >> ~/all; echo {n}; exit {}", n % 7, n % 5)))
            .collect();
        for (n, one) in all.into_iter().enumerate() {
            let one = said(one.wait_with_output().unwrap());
            assert_eq!(one, (format!("{n}\n"), String::new(), Some(n as i32 % 5)), "{name}");
        }
        until("the box to be idle", || !runs(&dir, name));
        assert_eq!(said(sh(&dir, cgroup, name, "wc -l < ~/all").wait_with_output().unwrap()).0.trim(), "24", "{name}");
    }
}

#[test]
fn whoever_waits_for_the_first_command_is_let_go_and_the_others_go_on() {
    let dir = base("beside-first");
    for (name, cgroup) in kinds(&dir) {
        let first = sh(&dir, cgroup, name, "echo first; until test -e ~/go; do sleep 0.01; done; exit 3");
        until("the first to run", || runs(&dir, name));
        let second = sh(&dir, cgroup, name, "touch ~/go; sleep 1.2; echo second; exit 4");
        let began = Instant::now();
        // Its output is at its end too, which a program that reads all of it waits for.
        assert_eq!(said(first.wait_with_output().unwrap()), ("first\n".into(), String::new(), Some(3)), "{name}");
        assert!(in_a_vm() || began.elapsed() < Duration::from_secs(1), "{name}: it waited for the second");
        // One that comes now joins what goes on, and a mark waits for all of it.
        assert!(runs(&dir, name), "{name}");
        assert_eq!(said(sh(&dir, cgroup, name, "echo third").wait_with_output().unwrap()).0, "third\n", "{name}");
        assert!(err(&cardboard(&dir, &["tape", name])).contains("is running a command"), "{name}");
        assert_eq!(said(second.wait_with_output().unwrap()), ("second\n".into(), String::new(), Some(4)), "{name}");
        until("the box to be idle", || !runs(&dir, name));
        // The record has the first with its own end and its own time.
        let ended = || {
            let record = out(&cardboard(&dir, &["audit", name, "--json"]));
            let mut lines = record.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
            lines.find(|line| line["what"] == "ended" && line["code"] == 3)
        };
        until("its end to be written down", || ended().is_some());
        let line = ended().unwrap();
        assert!(in_a_vm() || line["seconds"].as_f64().unwrap() < 1.0, "{name}: {line}");
    }
}

#[test]
fn a_stop_of_one_command_leaves_the_others_and_a_stop_of_the_box_ends_all() {
    let dir = base("beside-stop");
    let told = |one: &std::process::Child| {
        assert!(Command::new("kill").arg(one.id().to_string()).status().unwrap().success());
    };
    for (name, cgroup) in kinds(&dir) {
        // The first is stopped by whoever waits for it, once with a command that ends by itself and once with one that
        // does not hear of it.
        for (line, code) in
            [("trap 'exit 5' TERM; touch ~/up; while :; do sleep 0.01; done", 5), ("touch ~/up; sleep 30", 143)]
        {
            let first = sh(&dir, cgroup, name, line);
            until("the box to run something", || runs(&dir, name));
            until("the first to run", || {
                said(sh(&dir, cgroup, name, "test -e ~/up").wait_with_output().unwrap()).2 == Some(0)
            });
            let second = sh(&dir, cgroup, name, "rm ~/up; until test -e ~/go; do sleep 0.01; done; rm ~/go; echo whole");
            until("the second to run", || {
                said(sh(&dir, cgroup, name, "test ! -e ~/up").wait_with_output().unwrap()).2 == Some(0)
            });
            told(&first);
            assert_eq!(said(first.wait_with_output().unwrap()).2, Some(code), "{name}");
            assert_eq!(said(sh(&dir, cgroup, name, "touch ~/go").wait_with_output().unwrap()).2, Some(0), "{name}");
            assert_eq!(said(second.wait_with_output().unwrap()), ("whole\n".into(), String::new(), Some(0)), "{name}");
            until("the box to be idle", || !runs(&dir, name));
        }
        // `cardboard stop` is for all of it: while the first runs, and once it is over.
        for first in ["sleep 30", "until test -e ~/go; do sleep 0.01; done"] {
            let first = sh(&dir, cgroup, name, first);
            until("the first to run", || runs(&dir, name));
            let second = sh(&dir, cgroup, name, "touch ~/go; sleep 30");
            until("the second to run", || {
                said(sh(&dir, cgroup, name, "test -e ~/go && rm ~/go").wait_with_output().unwrap()).2 == Some(0)
            });
            std::thread::sleep(Duration::from_millis(100));
            let began = Instant::now();
            assert_eq!(out(&cardboard(&dir, &["stop", name])), format!("stopped: {name}\n"));
            assert!(began.elapsed() < Duration::from_secs(5), "{name}: a stop took {:?}", began.elapsed());
            assert_ne!(said(second.wait_with_output().unwrap()).2, Some(0), "{name}");
            let _ = first.wait_with_output();
            assert!(!runs(&dir, name), "{name}");
        }
    }
}

#[test]
fn a_started_command_waits_for_those_that_are_waited_for_and_takes_the_named_ones_with_it() {
    if in_a_vm() {
        return;
    }
    let dir = base("beside-started");
    for (name, cgroup) in kinds(&dir) {
        let run = |words: &[&str]| said(given(&dir, cgroup, words).output().unwrap());
        let theirs = &landlock::mine(&format!("48{}.", name.len()));
        assert_eq!(run(&["start", name, "--", "sh", "-c", "until test -e ~/go; do sleep 0.01; done; exit 6"]).2, Some(0));
        assert_eq!(run(&["start", name, "--name", "db", "--", "sleep", theirs]).2, Some(0), "{name}");
        let beside = sh(&dir, cgroup, name, "touch ~/go; sleep 1; echo whole");
        // What was started has ended and says so, though the box goes on.
        until("the first to end", || run(&["logs", name]).1.contains("has ended with exit code 6"));
        assert!(runs(&dir, name) && landlock::asleep(theirs) == 1, "{name}");
        assert_eq!(said(beside.wait_with_output().unwrap()), ("whole\n".into(), String::new(), Some(0)), "{name}");
        until("the box to be idle", || !runs(&dir, name));
        until("the named one to end with the box", || landlock::asleep(theirs) == 0);
    }
}

#[test]
fn what_the_first_command_was_given_another_may_ask_for_too() {
    let dir = base("beside-same");
    for (name, cgroup) in kinds(&dir) {
        assert!(cardboard(&dir, &["config", name, "--processes", "99", "--memory", "800"]).status.success());
        let first = given(&dir, cgroup, &["exec", name, "--memory", "700", "--", "sleep", "30"]).spawn().unwrap();
        until("the first to run", || runs(&dir, name));
        for (options, why) in [
            (&["--memory", "700"][..], None),
            (&["--memory", "700", "--processes", "99", "--env", "A=b"], None),
            (&["--memory", "701"], Some("leave out --memory")),
            // What the box is entered with by itself does not hold where the first command was given another limit.
            (&["--memory", "800"], Some("leave out --memory")),
            (&["--memory", "800", "--memory", "700"], None),
            (&["--memory", "700", "--disk", "5"], Some("leave out --disk")),
        ] {
            let o = given(&dir, cgroup, &[&["exec", name], options, &["--", "true"]].concat()).output().unwrap();
            let right = why.map_or(o.status.success(), |why| o.status.code() == Some(4) && err(&o).contains(why));
            assert!(right, "{name} {options:?}: {}", err(&o));
        }
        assert!(cardboard(&dir, &["stop", name]).status.success());
        first.wait_with_output().unwrap();
        // One that comes in the moment in which a box goes is not refused for what it asks, unless that takes the box more
        // than the second for which it is waited, as on a machine that is short of time.
        for _ in 0..5 {
            let mut first = given(&dir, cgroup, &["exec", name, "--", "sleep", "30"]).spawn().unwrap();
            until("the first to run", || runs(&dir, name));
            first.kill().unwrap();
            let asked = std::time::Instant::now();
            let o = given(&dir, cgroup, &["exec", name, "--memory", "700", "--", "true"]).output().unwrap();
            let in_vain = asked.elapsed().as_millis() >= 1000 && err(&o).contains("leave out --memory");
            assert!(o.status.success() || in_vain, "{name}: {}", err(&o));
            until("the box to be idle", || !runs(&dir, name));
            first.wait_with_output().unwrap();
        }
    }
}

#[test]
fn a_command_that_joins_is_not_told_that_it_has_what_another_shell_gave() {
    let dir = base("beside-shell");
    for folder in ["one/sdk", "two/sdk"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let from = |folder: &str, value: &str, words: &[&str]| {
        let mut c = given(&dir, None, words);
        c.current_dir(dir.join(folder)).env("KEY", value);
        c
    };
    let options = ["exec", "a", "--tool", "./sdk", "--secret", "KEY@example.com", "--allow", "example.org", "--"];
    let first = from("one", "a", &[&options[..], &["sleep", "30"]].concat()).spawn().unwrap();
    until("the first to run", || runs(&dir, "a"));
    let asks = |folder: &str, options: &[&str]| {
        let o = from(folder, "b", &[&["exec", "a"], options, &["--", "true"]].concat()).output().unwrap();
        (o.status.code(), err(&o))
    };
    assert_eq!(asks("one", &["--tool", "./sdk", "--allow", "example.org"]).0, Some(0));
    for (folder, options, why) in
        [("two", ["--tool", "./sdk"], "leave out --tool"), ("one", ["--secret", "KEY@example.com"], "leave out --secret")]
    {
        let (code, told) = asks(folder, &options);
        assert!(code == Some(4) && told.contains(why), "{options:?}: {told}");
    }
    assert!(cardboard(&dir, &["stop", "a"]).status.success());
    first.wait_with_output().unwrap();
}

#[test]
fn whoever_reads_what_the_first_command_says_hears_of_its_end() {
    let dir = base("beside-ends");
    let of_all = kinds(&dir);
    let options: [&[&str]; 4] = [&[], &["--allow", "example.com"], &["--network"], &["--ask"]];
    let without_pasta = !Command::new("pasta").arg("--version").output().is_ok_and(|o| o.status.success());
    for ((name, cgroup), given_) in of_all.iter().flat_map(|kind| options.iter().map(move |given| (kind, given))) {
        if *name == "alone" && !given_.is_empty() || (without_pasta || in_a_vm()) && given_.contains(&"--network") {
            continue;
        }
        // It leaves something behind that is in its session, something that is not, and something nobody waited for. All of it
        // would hold the output open.
        let line = "sleep 30 & (setsid sleep 30 &); (exec true) & touch ~/up; until test -e ~/go; do sleep 0.01; done; rm ~/go; exit 3";
        let words = [&["exec", name][..], given_, &["--", "sh", "-c", line]].concat();
        // Whoever started it may have a file open besides, and wait for its end too.
        let mut c = Command::new("sh");
        c.args(["-c", "exec 7>&1; exec \"$@\"", "sh"]).arg(&built().0).args(&words);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.envs(cgroup.map(|cgroup| ("CARDBOARD_CGROUP", cgroup))).stdin(Stdio::null());
        let first = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        until("the first to run", || runs(&dir, name));
        // The second goes on until the end of the first was heard of, or for far longer than that takes.
        let goes_on = "until test -e ~/up; do sleep 0.01; done; rm ~/up; touch ~/go; n=0; \
                       until test -e ~/heard || test $n = 1500; do n=$((n + 1)); sleep 0.01; done; rm ~/heard; echo whole";
        let second = sh(&dir, *cgroup, name, goes_on);
        let home = dir.join("data/cardboard/boxes").join(name).join("home");
        until("the second to run", || !home.join("up").exists());
        let began = Instant::now();
        assert_eq!(said(first.wait_with_output().unwrap()), (String::new(), String::new(), Some(3)), "{name} {given_:?}");
        assert!(began.elapsed() < Duration::from_secs(12), "{name} {given_:?}: {:?}", began.elapsed());
        std::fs::write(home.join("heard"), "").unwrap();
        assert_eq!(
            said(second.wait_with_output().unwrap()),
            ("whole\n".into(), String::new(), Some(0)),
            "{name} {given_:?}"
        );
        until("the box to be idle", || !runs(&dir, name));
    }
}

#[test]
fn a_command_whose_caller_is_killed_ends_and_leaves_the_others() {
    if in_a_vm() {
        return;
    }
    let dir = base("beside-killed");
    for (name, cgroup) in kinds(&dir) {
        let theirs = &landlock::mine(&format!("49{}.", name.len()));
        let mut c = given(&dir, cgroup, &["exec", name, "--", "sleep", theirs]);
        let mut first = std::os::unix::process::CommandExt::process_group(&mut c, 0).spawn().unwrap();
        until("the first to run", || landlock::asleep(theirs) == 1);
        let second = sh(&dir, cgroup, name, "touch ~/up; sleep 1; echo whole");
        until("the second to run", || dir.join("data/cardboard/boxes").join(name).join("home/up").exists());
        // By its number, or with all of its group, as a harness ends what it started in a session of its own.
        let whom = first.id().to_string();
        let whom = if name == "none" { format!("-{whom}") } else { whom };
        assert!(Command::new("kill").args(["-KILL", "--", &whom]).status().unwrap().success());
        first.wait().unwrap();
        until("the first to end", || landlock::asleep(theirs) == 0);
        assert_eq!(said(second.wait_with_output().unwrap()), ("whole\n".into(), String::new(), Some(0)), "{name}");
        until("the box to be idle", || !runs(&dir, name));
    }
}

#[test]
fn a_stop_of_the_box_gives_every_command_time_to_end_by_itself() {
    let dir = base("beside-told");
    for (name, cgroup) in kinds(&dir) {
        let line = |n: &str| {
            format!("trap 'sleep 0.3; echo {n} ended well; exit 0' TERM; touch ~/{n}; while :; do sleep 0.01; done")
        };
        let first = sh(&dir, cgroup, name, "until test -e ~/two; do sleep 0.01; done");
        until("the first to run", || runs(&dir, name));
        let one = sh(&dir, cgroup, name, &line("one"));
        let named = ["start", name, "--name", "db", "--", "sh", "-c", &line("db")];
        assert_eq!(said(given(&dir, cgroup, &named).output().unwrap()).2, Some(0), "{name}");
        let two = sh(&dir, cgroup, name, &line("two"));
        let home = dir.join("data/cardboard/boxes").join(name).join("home");
        until("the others to run", || ["one", "two", "db"].iter().all(|one| home.join(one).exists()));
        assert_eq!(said(first.wait_with_output().unwrap()).2, Some(0), "{name}");
        assert_eq!(out(&cardboard(&dir, &["stop", name])), format!("stopped: {name}\n"));
        assert_eq!(said(one.wait_with_output().unwrap()).0, "one ended well\n", "{name}");
        assert_eq!(said(two.wait_with_output().unwrap()).0, "two ended well\n", "{name}");
        assert!(out(&cardboard(&dir, &["logs", name, "db"])).ends_with("db ended well\n"), "{name}");
    }
}

#[test]
fn the_time_of_the_first_command_is_not_the_others() {
    let dir = &base("beside-time");
    let one_kind = |name: &str, cgroup: Option<&str>| {
        let first = given(dir, cgroup, &["exec", name, "--timeout", "1", "--", "sleep", "30"]).spawn().unwrap();
        until("the first to run", || runs(dir, name));
        // The second is there for longer than the first had to end once it was told to.
        let second = sh(dir, cgroup, name, "sleep 12; echo whole");
        let why = format!("{name} went over its 1 second\n");
        assert_eq!(said(first.wait_with_output().unwrap()), (String::new(), why, Some(124)), "{name}");
        assert_eq!(said(second.wait_with_output().unwrap()), ("whole\n".into(), String::new(), Some(0)), "{name}");
        until("the box to be idle", || !runs(dir, name));
        // And one that is over before its time does not end what goes on when that time comes. In a machine that is itself in
        // one, with others beside it, a command takes its time to begin and to end.
        let (most, longer) = if in_a_vm() { ("4", "sleep 4.5; echo whole") } else { ("1", "sleep 1.5; echo whole") };
        let first = given(dir, cgroup, &["exec", name, "--timeout", most, "--", "sleep", "0.3"]).spawn().unwrap();
        until("the first to run", || runs(dir, name));
        let second = sh(dir, cgroup, name, longer);
        assert_eq!(said(first.wait_with_output().unwrap()).2, Some(0), "{name}");
        assert_eq!(said(second.wait_with_output().unwrap()), ("whole\n".into(), String::new(), Some(0)), "{name}");
        until("the box to be idle", || !runs(dir, name));
    };
    let one_kind = &one_kind;
    std::thread::scope(|at_once| {
        for (name, cgroup) in kinds(dir) {
            at_once.spawn(move || one_kind(name, cgroup));
        }
    });
}

/// A command that ends at once when it is told to is not looked for once more: that took three seconds, for some of many boxes
/// that are stopped at one moment. Thirty of them with a kernel of their own would take a small machine longer to start than this is about.
#[test]
fn boxes_whose_commands_end_when_they_are_told_to_are_stopped_at_once() {
    const BOXES: usize = 30;
    let dir = base("stops-at-once");
    let all_up = std::sync::Barrier::new(BOXES);
    let took: Vec<f64> = std::thread::scope(|all| {
        let boxes: Vec<_> = (0..BOXES)
            .map(|n| {
                let (dir, all_up) = (&dir, &all_up);
                all.spawn(move || {
                    let name = format!("b{n}");
                    let made = cardboard(dir, &["create", &name, "--boundary", "namespaces"]).status.success();
                    let up = dir.join(format!("data/cardboard/boxes/{name}/files/up"));
                    let mut runs = started(dir, &name, &[], &["sh", "-c", "echo up > up; exec sleep 300"]);
                    let began = std::time::Instant::now();
                    while !up.exists() && began.elapsed() < std::time::Duration::from_secs(60) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    let is_up = up.exists();
                    all_up.wait();
                    let began = std::time::Instant::now();
                    let stopped = cardboard(dir, &["stop", &name]).status.success();
                    let took = began.elapsed().as_secs_f64();
                    runs.wait().unwrap();
                    assert!(made && is_up && stopped, "{name}: {made} {is_up} {stopped}");
                    took
                })
            })
            .collect();
        boxes.into_iter().map(|one| one.join().unwrap()).collect()
    });
    let late: Vec<_> = took.iter().filter(|took| **took > 2.9).collect();
    assert!(late.len() < 2, "{} of {BOXES} stops were late: {late:?}", late.len());
}

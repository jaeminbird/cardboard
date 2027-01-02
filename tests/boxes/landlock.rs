//! A box held by Landlock, where no namespace is to be had: with and without a cgroup and a warden.

use super::*;

/// The version of Landlock this machine has, and whether the calls that Landlock does not hold are answered outside
/// a box here, or refused. Nothing where this machine can hold no box by Landlock.
fn landlock(dir: &Path) -> Option<(u32, bool)> {
    let said = out(&cardboard(dir, &["doctor"]));
    let version = said.lines().find_map(|line| line.split_once("Landlock is here, in its version "))?.1;
    let version = version.split(':').next()?.trim().parse().ok()?;
    Some((version, said.contains("are answered outside")))
}

#[test]
fn a_box_is_held_by_landlock_where_no_namespace_is_to_be_had() {
    use std::os::unix::fs::PermissionsExt;
    let dir = base("alone");
    let Some((version, answered)) = landlock(&dir) else {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    };
    let (repo, outside) = (fs::canonicalize(dir.join("repo")).unwrap(), fs::canonicalize(&dir).unwrap().join("outside"));
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret");
    fs::write(&secret, "not the box's\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let written = fs::metadata(&secret).unwrap().modified().unwrap();
    fs::write(repo.join("old"), "old\n").unwrap();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/boxes/alone.py"), repo.join("alone.py")).unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let folder = repo.to_str().unwrap();

    // What takes a namespace does not go with it, and that is said when the box is created.
    for (option, why) in [("--same-path", "works on a copy of the folder"), ("--frozen", "always on a copy")] {
        let (text, code) = said(&["create", "a", "--dir", folder, "--boundary", "landlock", option]);
        assert!(code == Some(4) && text.contains(&format!("does not go with {option}")) && text.contains(why), "{text}");
    }
    let (text, code) = said(&["create", "a", "--image", "small", "--boundary", "landlock"]);
    assert!(code == Some(4) && text.contains("does not go with --image"), "{text}");
    let (text, code) = said(&["create", "a", "--boundary", "walls"]);
    assert!(code == Some(4) && text.contains("a box is held by `namespaces`, by `landlock` or by a `vm`"), "{text}");
    assert_eq!(said(&["create", "a", "--dir", folder, "--boundary", "landlock"]).1, Some(0));
    let work = fs::canonicalize(dir.join("data/cardboard/boxes/a/files")).unwrap();
    let (listed, _) = said(&["list"]);
    let copied = format!("held by Landlock, on this machine's programs, with a copy of {folder} at {}", work.display());
    assert!(listed.contains(&copied), "{listed}");

    // A command starts in the box's copy of the folder, which lies where the box is kept, and runs this machine's
    // programs. What it writes is in the copy, and the folder is as it was.
    let sh = |script: &str| inside(&dir, "a", &[], &["sh", "-c", script]);
    assert_eq!(sh("pwd; cat said; echo $HOME; echo $TMPDIR"), {
        let kept = work.parent().unwrap().display();
        (format!("{}\nfrom the folder\n{kept}/home\n{kept}/tmp", work.display()), Some(0))
    });
    assert_eq!(
        sh("echo by the box > said && echo new > made && mkdir -p deep/er && rm old && touch ~/kept $TMPDIR/t").1,
        Some(0)
    );
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "from the folder\n");
    assert!(!repo.join("made").exists() && repo.join("old").exists());
    // What it changed is where the copy and the folder differ, as a list and as a patch.
    let (listed, code) = said(&["status", "a"]);
    let lines: Vec<String> = listed.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let at = |file: &str| format!("{}/{file}", work.display());
    let want = [
        format!("added {}", at("deep/er/")),
        format!("added {}", at("made")),
        format!("deleted {}", at("old")),
        format!("changed {}", at("said")),
    ];
    assert_eq!((lines, code), (want.to_vec(), Some(0)));
    let (patch, _) = said(&["diff", "a"]);
    assert!(patch.contains("--- a/said\n+++ b/said\n@@ -1 +1 @@\n-from the folder\n+by the box"), "{patch}");
    // What would take a network or a gate is not there yet.
    for option in ["--network", "--ask"] {
        let (text, code) = said(&["exec", "a", option, "--", "true"]);
        assert!(code == Some(4) && text.contains(&format!("leave out {option}")), "{text}");
    }
    let (text, code) = said(&["port", "a", "8080"]);
    assert!(code == Some(4) && text.contains("no network of its own"), "{text}");

    // What it is held from, tried from inside against a file, a folder and a process out here. A file of this
    // user's that the box was not given is neither read nor changed in any way, and neither is the process.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = other.id().to_string();
    let (checked, code) =
        inside(&dir, "a", &[], &["python3", "-S", "alone.py", secret.to_str().unwrap(), outside.to_str().unwrap(), &pid]);
    assert_eq!(code, Some(0), "{checked}");
    let answer = |name: &str| {
        let line = checked.lines().find_map(|line| line.strip_prefix(&format!("{name}: ")));
        line.unwrap_or_else(|| panic!("nothing about {name} in:\n{checked}")).to_string()
    };
    // Where this program answers the calls that Landlock does not hold, a file outside is refused as Landlock
    // refuses one. Where nobody can answer them, they are refused whatever they name.
    let (of_a_file, of_a_process) = if answered { ("EACCES", "done") } else { ("EPERM", "ESRCH") };
    let held = [
        ("read", "EACCES"),
        ("list", "EACCES"),
        ("write", "EACCES"),
        ("make", "EACCES"),
        ("rename", "EACCES"),
        ("read through a link", "EACCES"),
        ("mode", of_a_file),
        ("times", of_a_file),
        ("owner", of_a_file),
        ("watch", of_a_file),
        ("mode through a link", of_a_file),
        ("mode by a way up", of_a_file),
        ("watch on this machine's programs", of_a_file),
        ("emptied by being opened", "EACCES"),
        ("opened for neither reading nor writing", "EINVAL"),
        ("pair of sockets that send to a name", "ESOCKTNOSUPPORT"),
        ("the terminal of whoever started it", "ENXIO"),
        ("a session of its own", "done True"),
        ("rights in the kernel", "done none"),
        ("flags of a file", "ENOTTY"),
        ("how much of a file is left", "done"),
        ("attribute", "ENOTSUP"),
        ("attributes", "ENOTSUP"),
        ("shared memory", "ENOSYS"),
        ("queue", "ENOSYS"),
        ("limit of another", "ESRCH"),
        ("priority of another", "ESRCH"),
        ("processor of another", "ESRCH"),
        ("priority of everything", if answered { "EPERM" } else { "ESRCH" }),
        ("memory of another", "EACCES"),
        ("internet socket", "EAFNOSUPPORT"),
        ("local socket", "EAFNOSUPPORT"),
        ("namespace", "EPERM"),
        ("typing into a terminal", "EPERM"),
        // Its own, which it has as any program has: a pair of sockets, and its own limit and priority.
        ("pair of sockets", "done"),
        ("its own limit", "done"),
        ("its own priority", "done"),
        ("limit of its child", of_a_process),
    ];
    for (name, want) in held {
        assert_eq!(answer(name), want, "{name} in:\n{checked}");
    }
    // What an older Landlock does not hold is refused by another error or, for a signal, not at all, which
    // `cardboard doctor` says.
    for name in ["cut short", "link"] {
        assert_ne!(answer(name), "done", "{name}");
    }
    if version >= 6 {
        assert_eq!(answer("signal"), "EPERM");
    }
    let own = [
        ("its own mode", "done 0o640"),
        ("its own mode, by an open file", "done 0o604"),
        ("its own times", "done 7"),
        ("its own owner", "done"),
        ("its own watch", "done"),
        ("priority of its child", "done 3"),
    ];
    for (name, want) in own {
        let refused = if name.ends_with("child") { "ESRCH" } else { "EPERM" };
        assert_eq!(answer(name), if answered { want } else { refused }, "{name} in:\n{checked}");
    }
    let is = fs::metadata(&secret).unwrap();
    assert_eq!(fs::read_to_string(&secret).unwrap(), "not the box's\n");
    assert_eq!((is.permissions().mode() & 0o7777, is.modified().unwrap()), (0o600, written));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    let scheduled = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    assert_eq!(scheduled.rsplit_once(") ").unwrap().1.split(' ').nth(16), Some("0"), "{scheduled}");
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let files = limits.lines().find(|line| line.starts_with("Max open files")).unwrap();
    assert!(!files.split_whitespace().any(|word| word == "64"), "{files}");
    other.kill().unwrap();
    other.wait().unwrap();

    // Its limits are a cgroup's, as any box's.
    let big = "x = bytearray(300 << 20); print(len(x))";
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["python3", "-S", "-c", big]);
    assert!(code == Some(137) && text.contains("a went over its 64 MB of memory"), "{text}");

    // A second command beside one that runs is under the same boundary and in the same cgroup, and a stop reaches
    // the first.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["sleep", "30"]);
    until("the first command to run", || running.exists());
    let (text, code) = sh(&format!("cat made && cat {}", secret.display()));
    assert!(code == Some(1) && text.starts_with("new\n") && text.contains("Permission denied"), "{text}");
    let (theirs, _) = sh("cat /proc/self/cgroup");
    let ours = fs::read_to_string(&running).unwrap();
    assert!(ours.trim().ends_with(theirs.trim_start_matches("0::")), "{theirs} is not {ours}");
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["true"]);
    assert!(code == Some(4) && text.contains("leave out --memory"), "{text}");
    let began = std::time::Instant::now();
    assert_eq!(said(&["stop", "a"]), ("stopped: a".to_string(), Some(0)));
    first.wait().unwrap();
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "the command was not told to end");

    // Its work is taken into the folder as any box's. What was done in the folder since the box was created is not
    // the box's work, and stays as it is: a file made there, and one written again that the box only read.
    fs::write(repo.join("since"), "made out here since\n").unwrap();
    fs::write(repo.join("alone.py"), "written again out here\n").unwrap();
    let (text, code) = said(&["unpack", "a"]);
    assert!(code == Some(0) && text.starts_with(&format!("unpacked a into {folder}")), "{text}");
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "by the box\n");
    assert!(repo.join("deep/er").is_dir() && repo.join("made").exists() && !repo.join("old").exists());
    assert_eq!(fs::read_to_string(repo.join("since")).unwrap(), "made out here since\n");
    assert_eq!(fs::read_to_string(repo.join("alone.py")).unwrap(), "written again out here\n");
    // And then nothing of it is left to take.
    let (listed, _) = said(&["status", "a"]);
    assert!(!listed.contains(&at("said")) && !listed.contains(&at("made")) && !listed.contains("alone.py"), "{listed}");
    let (record, _) = said(&["audit", "a"]);
    assert!(record.lines().next().unwrap().contains("created to be held by Landlock"), "{record}");

    // When the program that holds the box is ended before its command, the warden over the command is told, and
    // ends everything the command started. The box is idle, and is removed.
    let mut first = started(&dir, "a", &[], &["sh", "-c", "sleep 300 & sleep 300"]);
    let left = || fs::read_to_string(fs::read_to_string(&running).unwrap_or_default().trim().to_string() + "/cgroup.procs");
    until("both of its processes to run", || left().is_ok_and(|processes| processes.lines().count() >= 3));
    let processes: Vec<String> = left().unwrap().lines().map(String::from).collect();
    first.kill().unwrap();
    first.wait().unwrap();
    let alive = |pid: &String| fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z"));
    if version >= 6 {
        until("the warden to end what was left", || !processes.iter().any(alive));
    }
    assert_eq!(said(&["rm", "a"]).1, Some(0));
    until("what was left to end", || !processes.iter().any(alive));
    assert!(!dir.join("data/cardboard/boxes/a").exists());
}

/// How many processes of this machine are `sleep` for this many seconds, which is how a test finds its own. So
/// the seconds have to be the test's own, also beside the same test run from another folder at the same time:
/// see `mine`.
pub fn asleep(seconds: &str) -> usize {
    let wanted = format!("sleep\0{seconds}\0");
    let processes = fs::read_dir("/proc").unwrap().flatten();
    processes
        .filter(|process| fs::read(process.path().join("cmdline")).is_ok_and(|words| words == wanted.as_bytes()))
        .count()
}

/// So many seconds, and a little more that no other run of the tests on this machine adds: a time to sleep by
/// which a test knows its own processes among all of the machine's.
pub fn mine(seconds: &str) -> String {
    format!("{seconds}{:05}", std::process::id() % 100_000)
}

#[test]
fn a_box_held_by_landlock_stands_where_no_cgroup_is_to_be_had() {
    with_no_cgroup("no-cgroup", true);
}

/// As on a kernel whose Landlock is older than its sixth version, which has no warden to set over a command.
#[test]
fn a_box_with_no_cgroup_and_no_warden_is_ended_by_who_started_whom() {
    with_no_cgroup("no-warden", false);
}

fn with_no_cgroup(test: &str, warden: bool) {
    let dir = base(test);
    let Some((version, _)) = landlock(&dir) else {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    };
    let warden = warden && version >= 6;
    // As the inside of most containers is: nothing to ask a cgroup of. Here it is asked for by a word.
    let with = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("CARDBOARD_CGROUP", "none").env("CARDBOARD_WARDEN", if warden { "" } else { "none" });
        c
    };
    let said = |words: &[&str]| {
        let o = with(words).output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let sh = |script: &str| said(&["exec", "a", "--", "sh", "-c", script]);
    let quiet = |c: &mut Command| c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let folder = fs::canonicalize(dir.join("repo")).unwrap();
    assert_eq!(said(&["create", "a", "--dir", folder.to_str().unwrap(), "--boundary", "landlock"]).1, Some(0));
    assert_eq!(sh("cat said && echo by the box > made && cat made"), ("from the folder\nby the box".to_string(), Some(0)));
    assert_eq!(sh("exit 7").1, Some(7));
    // No cgroup holds it to its limits, and cardboard looks after them. The record says so of each command. A share of
    // the processors is refused, and not passed over.
    let (record, _) = said(&["audit", "a"]);
    assert!(
        record.lines().any(|line| line.contains("exit 7") && line.contains("with no cgroup, so its memory")),
        "{record}"
    );
    let (lines, _) = said(&["audit", "a", "--json"]);
    assert!(lines.contains("\"watched\":true") && lines.contains("\"memory_mb\":1024"), "{lines}");
    let (text, code) = said(&["exec", "a", "--cpus", "2", "--", "true"]);
    assert!(code == Some(4) && text.contains("this machine gives a no cgroup") && text.contains("--cpus"), "{text}");
    let (text, code) = said(&[
        "exec",
        "a",
        "--processes",
        "12",
        "--",
        "sh",
        "-c",
        &format!("for n in $(seq 40); do sleep {} & done; wait", mine("431.")),
    ]);
    assert!(code == Some(137) && text.contains("processes"), "{code:?}: {text}");
    until("a box with too many processes to end", || asleep(&mine("431.")) == 0);
    // What a command started ends with it, also what left its session and lost its parents on the way. It is
    // seen to run first, or its being gone afterwards would say nothing.
    let seconds = &mine(if warden { "411." } else { "421." });
    let script = format!("(setsid sh -c 'sleep {seconds} & sleep {seconds}' > /dev/null 2>&1 &); sleep 1.5");
    let mut leaves = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &script]));
    until("what the command starts to run", || asleep(seconds) == 2);
    leaves.wait().unwrap();
    until("what the command left behind to end", || asleep(seconds) == 0);
    // With a warden, also what starts others faster than anybody could find them one by one.
    if warden {
        let brief = &mine("0.04");
        let storm = format!("(while :; do sleep {brief} & done) > /dev/null 2>&1 & sleep 0.6");
        let mut storms = quiet(&mut with(&["exec", "a", "--processes", "100000", "--", "sh", "-c", &storm]));
        until("the storm to begin", || asleep(brief) > 0);
        storms.wait().unwrap();
        until("the storm to be over", || asleep(brief) == 0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(asleep(brief), 0, "something went on starting processes after its command had ended");
    }

    // A command that is started is joined, and what the second started ends with the second. A stop ends the rest.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let (first, second, third) = if warden { ("412.", "413.", "415.") } else { ("422.", "423.", "425.") };
    let (first, second, third) = (&mine(first), &mine(second), &mine(third));
    let both = format!("sleep {first} & sleep {first}");
    let mut holds = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &both]));
    until("the first command to run", || running.exists() && asleep(first) == 2);
    assert!(!fs::read_to_string(&running).unwrap().starts_with("/sys/fs/cgroup"), "a cgroup was had after all");
    assert_eq!(sh(&format!("(sleep {second} > /dev/null 2>&1 &); cat made")).0, "by the box");
    until("what the second command left behind to end", || asleep(second) == 0);
    assert_eq!(asleep(first), 2);
    // With a warden, a command that joined and is ended from outside takes what it started with it as well.
    if warden {
        let mut joined = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &format!("sleep {third} & sleep {third}")]));
        until("the command that joined to run", || asleep(third) == 2);
        joined.kill().unwrap();
        joined.wait().unwrap();
        until("what the ended command had started to end", || asleep(third) == 0);
        assert_eq!(asleep(first), 2);
    }
    assert!(said(&["list", "--json"]).0.contains("\"running\":true"));
    assert_eq!(said(&["stop", "a"]), ("stopped: a".to_string(), Some(0)));
    holds.wait().unwrap();
    until("the first command's processes to end", || asleep(first) == 0);
    assert!(!running.exists());

    // When the program that holds the box is ended before its command: with a warden, the warden ends everything.
    // Without one, what the command started is still found, by the session it began and the home folder it was
    // given, and is ended by whoever next asks after the box.
    let fourth = &mine(if warden { "414." } else { "424." });
    let two = format!("sleep {fourth} & sleep {fourth}");
    let kill_the_holder = || {
        until("the first command to run", || running.exists() && asleep(fourth) == 2);
        let holder = fs::read_to_string(running.with_file_name("pid")).unwrap();
        assert!(Command::new("kill").args(["-KILL", holder.trim()]).status().unwrap().success());
    };
    // Where somebody waits for the command, whoever waits ends what is left.
    let mut waits = quiet(&mut with(&["exec", "a", "--", "sh", "-c", &two]));
    kill_the_holder();
    assert_eq!(waits.wait().unwrap().code(), Some(137));
    until("what was left to end", || asleep(fourth) == 0);
    // And where nobody does:
    assert_eq!(said(&["start", "a", "--", "sh", "-c", &two]).1, Some(0));
    kill_the_holder();
    match warden {
        true => until("the warden to end what was left", || asleep(fourth) == 0),
        false => assert!(asleep(fourth) > 0, "nothing was left running, so nothing is shown here"),
    }
    assert_eq!(said(&["rm", "a"]).1, Some(0));
    until("what was left to end", || asleep(fourth) == 0);
}

#[test]
fn a_box_held_by_landlock_is_marked_forked_and_gone_back_in() {
    let dir = base("whole-marks");
    if landlock(&dir).is_none() {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    }
    let repo = fs::canonicalize(dir.join("repo")).unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let sh = |name: &str, script: &str| inside(&dir, name, &[], &["sh", "-c", script]).0;
    assert_eq!(said(&["create", "a", "--dir", repo.to_str().unwrap(), "--boundary", "landlock"]).1, Some(0));
    let work = |name: &str| fs::canonicalize(dir.join("data/cardboard/boxes").join(name).join("files")).unwrap();
    let at = |name: &str, file: &str| format!("{}/{file}", work(name).display());
    // How it began is not kept unless it is marked then, and that is said with what to write.
    let (text, code) = said(&["restore", "a", "0"]);
    assert!(code == Some(4) && text.contains("`cardboard tape` before a box's first command keeps its beginning"), "{text}");
    // A mark is all the box holds, copied: its work and its home folder. Its first mark is taken whatever it holds,
    // and after that there is nothing to mark where nothing changed.
    assert_eq!(said(&["tape", "a", "as", "it", "began"]).0, "a@1");
    assert_eq!(said(&["tape", "a"]).0, "a@1: nothing has changed since");
    let first = "echo first > said && echo kept > ~/note && mkdir deep && echo x > deep/file && mkfifo pipe && echo done";
    assert_eq!(sh("a", first), "done");
    assert_eq!(said(&["tape", "a", "the", "first"]).0, "a@2");
    assert_eq!(said(&["tape", "a"]).0, "a@2: nothing has changed since");
    // Files and links are counted, and a folder is not a file.
    let (record, _) = said(&["audit", "a"]);
    let marked = record.lines().rev().find(|line| line.contains("mark 2")).unwrap_or_default();
    assert!(marked.contains("4 files written, 0 deleted"), "{record}");
    assert_eq!(sh("a", "echo second > said && rm -r deep && echo more > made && echo later > ~/note && echo done"), "done");
    assert_eq!(said(&["tape", "a"]).0, "a@3");
    // What changed between two marks is told by what each holds: what the later deleted of the earlier too.
    let lines = |words: &[&str]| -> Vec<String> {
        said(words).0.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    };
    let between = [
        format!("deleted {}", at("a", "deep/")),
        format!("deleted {}", at("a", "deep/file")),
        format!("added {}", at("a", "made")),
        format!("changed {}", at("a", "said")),
    ];
    assert_eq!(lines(&["status", "a", "2", "3"]), between);
    assert!(said(&["diff", "a", "2", "3"]).0.contains("-first\n+second"));
    // From a mark to what it holds now, where nothing has changed since: nothing. The pipe is the same pipe.
    assert_eq!(lines(&["status", "a", "3"]), ["nothing was changed"]);
    // Gone back to a mark, it holds what it held then, in its work and in its home folder, and again nothing is
    // told of it as changed since that mark, though every file of it is a new copy.
    assert_eq!(said(&["restore", "a", "2"]).0, "a is as it was at mark 2");
    assert_eq!(
        sh("a", "cat said deep/file ~/note; test -p pipe && echo a pipe; ls made 2>&1 | grep -c 'No such'"),
        "first\nx\nkept\na pipe\n1"
    );
    assert_eq!(lines(&["status", "a", "2"]), ["nothing was changed"]);
    assert_eq!(said(&["tape", "a"]).0, "a@2: nothing has changed since");
    assert_eq!(said(&["restore", "a", "2"]).0, "a is as it was at mark 2");
    // It goes on from there, and what it then writes is a mark over the one it went back to.
    assert_eq!(sh("a", "echo third > said && echo done"), "done");
    assert_eq!(said(&["tape", "a"]).0, "a@4");
    let (history, _) = said(&["history", "a"]);
    let fourth = history.lines().find(|line| line.trim_start_matches(['*', '|', ' ']).starts_with("4 ")).unwrap_or_default();
    assert!(fourth.contains("over mark 2"), "{history}");
    // Two marks that neither led to the other have nothing to tell of each other, and nothing of the one is taken
    // out as if it had come after the other.
    for words in [&["status", "a", "3", "4"][..], &["unpack", "a", "3", "4"], &["status", "a", "3"]] {
        let (text, code) = said(words);
        assert!(code == Some(4) && text.contains("mark 3 of a does not lead up to"), "{text}");
    }
    // What it wrote and did not mark is kept as a mark when it goes back, so that nothing is lost: a file's time
    // and a folder's mode among it.
    assert_eq!(sh("a", "echo unmarked > said && touch -d 2001-02-03 made 2>/dev/null; echo done"), "done");
    assert_eq!(said(&["restore", "a", "3"]).0, "a is as it was at mark 3. What it held before is saved as mark 5");
    assert_eq!(sh("a", "cat said made ~/note; ls deep 2>&1 | grep -c 'No such'"), "second\nmore\nlater\n1");
    assert_eq!(said(&["restore", "a", "5"]).0, "a is as it was at mark 5");
    assert_eq!(sh("a", "cat said"), "unmarked");
    // Back to how it began, which the first mark kept.
    assert_eq!(said(&["restore", "a", "1"]).0, "a is as it was at mark 1");
    assert_eq!(sh("a", "cat said; ls | wc -l"), "from the folder\n1");
    assert_eq!(said(&["restore", "a", "3"]).0, "a is as it was at mark 3");
    let (text, code) = said(&["restore", "a", "9"]);
    assert!(code == Some(4) && text.contains("a has no mark 9"), "{text}");
    // A file that its owner may not read stops a mark, with what to write, and nothing is lost by it. A command in
    // the box can make one where its calls are answered. Here it is made from outside.
    fs::write(work("a").join("closed"), "secret\n").unwrap();
    fs::set_permissions(work("a").join("closed"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let (text, code) = said(&["tape", "a"]);
    assert!(code == Some(4) && text.contains("can't be read") && text.contains("chmod -R u+rX "), "{text}");
    fs::remove_file(work("a").join("closed")).unwrap();

    // A fork begins with what the box holds, in a folder of its own, and knows the marks that led there.
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    assert_eq!(sh("b", "pwd; cat said ~/note"), format!("{}\nsecond\nlater", work("b").display()));
    assert_eq!(sh("b", "echo by the fork > said && echo done"), "done");
    assert_eq!(sh("a", "cat said"), "second");
    assert!(said(&["list"]).0.lines().any(|line| line.starts_with("b ") && line.contains("held by Landlock")));
    let (history, _) = said(&["history", "b"]);
    assert!(
        history.contains("\"as it began\"") && history.contains("\"the first\"") && history.lines().count() == 3,
        "{history}"
    );
    // The first box is removed, and the fork still goes back to a mark they shared.
    assert_eq!(said(&["rm", "a"]).1, Some(0));
    assert_eq!(said(&["restore", "b", "2"]).0, "b is as it was at mark 2. What it held before is saved as mark 4");
    assert_eq!(sh("b", "cat said deep/file"), "first\nx");
    // Its work is told against the folder and taken into it, as before there were marks: all of it, or what it
    // held at a mark, into its own folder or into another.
    let (listed, _) = said(&["status", "b"]);
    assert!(listed.contains(&format!("changed  {}", at("b", "said"))) && listed.contains(&at("b", "deep/file")), "{listed}");
    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    assert_eq!(said(&["unpack", "b", "0", "3", "--to", other.to_str().unwrap()]).1, Some(0));
    assert_eq!(fs::read_to_string(other.join("said")).unwrap(), "second\n");
    assert!(other.join("made").exists() && !other.join("deep").exists());
    assert_eq!(said(&["unpack", "b"]).1, Some(0));
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "first\n");
    assert_eq!(fs::read_to_string(repo.join("deep/file")).unwrap(), "x\n");
    assert!(!repo.join("made").exists());
    // With the last box gone, no layer of a mark is left.
    assert_eq!(said(&["rm", "b"]).1, Some(0));
    let left = fs::read_dir(dir.join("data/cardboard/layers")).map(|layers| layers.count()).unwrap_or(0);
    assert_eq!(left, 0, "a mark's layer was left behind");
}

/// What somebody meets who runs cardboard inside a container for the first time.
#[test]
fn where_namespaces_can_not_be_had_the_other_way_is_named() {
    let dir = base("lacking");
    let nowhere = dir.join("nothing-in-it");
    fs::create_dir(&nowhere).unwrap();
    let without_bubblewrap = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.env("PATH", &nowhere).output().unwrap();
        (err(&o), o.status.code())
    };
    // A release carries a bubblewrap of its own, which is used where the machine has none.
    let mut machine = Command::new(&built().0);
    machine.arg("doctor").env("PATH", &nowhere).env("XDG_CACHE_HOME", dir.join("cache"));
    if out(&machine.output().unwrap()).contains("the one cardboard carries") {
        assert_eq!(without_bubblewrap(&["create", "a"]).1, Some(0));
        return assert!(cardboard(&dir, &["rm", "a"]).status.success());
    }
    for words in [&["create", "a"][..], &["run", "--", "true"]] {
        let (said, code) = without_bubblewrap(words);
        assert!(code == Some(3) && said.contains("bubblewrap"), "{words:?}: {code:?} {said}");
        assert!(said.contains("--boundary landlock") || said.contains("`cardboard doctor` says what"), "{said}");
    }
    let boxes = dir.join("data/cardboard/boxes");
    assert_eq!(fs::read_dir(boxes).into_iter().flatten().count(), 0, "a box that could not run was created");
}

/// A command that is stopped by its name has its time to end, and what it had started ends with it, whoever wards it.
#[test]
fn a_named_command_in_a_box_held_by_landlock_is_told_before_it_is_ended() {
    let dir = base("landlock-told");
    if landlock(&dir).is_none() {
        return;
    }
    for (n, (group, warden)) in [("", ""), ("", "none"), ("none", ""), ("none", "none")].into_iter().enumerate() {
        let name = &format!("a{n}");
        let all = |words: &[&str]| {
            let mut c = Command::new(&built().0);
            c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
            let o = c.env("CARDBOARD_CGROUP", group).env("CARDBOARD_WARDEN", warden).output().unwrap();
            (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
        };
        assert_eq!(all(&["create", name, "--boundary", "landlock"]).1, Some(0));
        let until_over = "until test -e over; do sleep 0.05; done";
        assert_eq!(all(&["start", name, "--name", "base", "--", "sh", "-c", until_over]).1, Some(0));
        let theirs = &mine(&format!("46{n}."));
        let line =
            format!("sleep {theirs} & trap 'sleep 0.4; echo told; exit 0' TERM; echo up; while :; do sleep 0.05; done");
        let db = ["start", name, "--name", "db", "--timeout", "60", "--", "sh", "-c", &line];
        assert_eq!(all(&db).1, Some(0), "{group:?} {warden:?}");
        until("what it started to run", || asleep(theirs) == 1);
        assert_eq!(
            all(&["stop", name, "db"]),
            (format!("stopped: {name} db\nit ended with exit code 0"), Some(0)),
            "{group:?} {warden:?}"
        );
        assert_eq!(all(&["logs", name, "db"]).0, "up\ntold\nthe command has ended with exit code 0", "{group:?} {warden:?}");
        assert_eq!(asleep(theirs), 0, "what it had started was left: {group:?} {warden:?}");
        assert!(!all(&["audit", name]).0.contains("over its"), "{}", all(&["audit", name]).0);
        assert_eq!(all(&["exec", name, "--", "echo", "still there"]).0, "still there");
        // When the box itself is over, nobody with a name has ten seconds more, also not one that does not listen.
        let deaf = format!("trap '' TERM; sleep {theirs}; sleep {theirs}");
        assert_eq!(all(&["start", name, "--name", "deaf", "--", "sh", "-c", &deaf]).1, Some(0));
        until("the one that does not listen", || asleep(theirs) == 1);
        assert_eq!(all(&["exec", name, "--", "touch", "over"]).1, Some(0));
        let over = std::time::Instant::now();
        until("all to have ended", || asleep(theirs) == 0 && !all(&["list", "--json"]).0.contains("called"));
        assert!(over.elapsed().as_secs() < 6, "it went on after its box: {group:?} {warden:?}");
    }
}

/// The copy that such a box works on is made without what is hidden from it, and none of that is told or taken out.
#[test]
fn what_is_hidden_is_not_in_the_copy_of_a_box_held_by_landlock() {
    let dir = base("landlock-hides");
    let folder = dir.join("repo");
    fs::create_dir_all(folder.join("config")).unwrap();
    for path in [".env", "config/dev", "config/plain", "late"] {
        fs::write(folder.join(path), "KEY=topsecret\n").unwrap();
    }
    std::os::unix::fs::symlink("config/dev", folder.join("link")).unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)), o.status.code())
    };
    let of = folder.to_str().unwrap();
    let created = said(&["create", "a", "--dir", of, "--boundary", "landlock", "--hide", ".env", "--hide", "link"]);
    assert!(created.1 == Some(0) && created.0.contains("link leads to config/dev"), "{}", created.0);
    let copy = dir.join("data/cardboard/boxes/a/files");
    for path in [".env", "config/dev", "link"] {
        assert!(copy.join(path).symlink_metadata().is_err(), "{path}");
    }
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "cat config/plain; test ! -e .env"]), ("KEY=topsecret".into(), Some(0)));
    assert_eq!(said(&["status", "a"]).0, "nothing was changed\n");
    // What it has in the place of a hidden one stays its own, and what it took away with one in it stays too.
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo mine > .env; rm -r config; echo new > new"]).1, Some(0));
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    for name in ["a", "b"] {
        let (told, _) = said(&["diff", name]);
        assert!(!told.contains("mine") && told.contains("hidden from the box: .env, config/dev"), "{name}: {told}");
    }
    let (told, code) = said(&["unpack", "a"]);
    assert!(code == Some(0), "{told}");
    let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
    let now = [".env", "config/dev", "config/plain", "new"].map(holds);
    assert_eq!(now, ["KEY=topsecret\n", "KEY=topsecret\n", "", "new\n"]);
    // What the copy has can't be hidden any more, and what is hidden already is no news.
    let (told, code) = said(&["config", "a", "--hide", "late"]);
    assert!(code == Some(4) && told.contains("one of its own there from before"), "{told}");
    let (told, code) = inside(&dir, "a", &["--hide", "late"], &["cat", "late"]);
    assert!(code == Some(4) && !told.contains("topsecret"), "{told}");
    assert_eq!(inside(&dir, "a", &["--hide", ".env"], &["cat", ".env"]), ("mine".into(), Some(0)));
    assert_eq!(said(&["unpack", "a"]).1, Some(0));
    assert_eq!(holds(".env"), "KEY=topsecret\n");
    // Another folder is not written over either, and a link that is hidden for one command takes along what it leads to.
    let other = dir.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".env"), "other\n").unwrap();
    let (told, code) = said(&["unpack", "b", "--to", other.to_str().unwrap()]);
    assert!(code == Some(0) && fs::read_to_string(other.join("new")).unwrap() == "new\n", "{told}");
    assert_eq!(fs::read_to_string(other.join(".env")).unwrap(), "other\n");
    fs::write(folder.join("target"), "KEY=topsecret\n").unwrap();
    std::os::unix::fs::symlink("target", folder.join("second")).unwrap();
    assert_eq!(inside(&dir, "a", &["--hide", "second"], &["sh", "-c", "echo mine > target"]).1, Some(0));
    let (told, _) = said(&["diff", "a"]);
    assert!(!told.contains("topsecret") && !told.contains("mine"), "{told}");
}

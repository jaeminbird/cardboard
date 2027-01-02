//! A box with a kernel of its own: what is different of it, and that it is a box like any other in all else. Every other test
//! runs on such boxes too with `CARDBOARD_BOUNDARY=vm`.

use super::*;
use std::time::{Duration, Instant};

/// Whether this machine can hold such a box. Where it was asked for, it has to.
fn there(dir: &Path) -> bool {
    let said = out(&cardboard(dir, &["doctor"]));
    let there = said.contains("ok       a box with a kernel of its own");
    assert!(there || !in_a_vm(), "{said}");
    if !there {
        eprintln!("this machine can hold no box with a kernel of its own, so none was held here");
    }
    there
}

fn sh(dir: &Path, options: &[&str], line: &str) -> (String, Option<i32>) {
    inside(dir, "v", options, &["sh", "-c", line])
}

#[test]
fn a_box_has_a_kernel_of_its_own_and_is_a_box_in_all_else() {
    let dir = base("vm");
    if !there(&dir) {
        return;
    }
    let folder = dir.join("repo");
    let folder = folder.to_str().unwrap();
    assert!(cardboard(&dir, &["create", "v", "--dir", folder, "--boundary", "vm"]).status.success());
    assert!(out(&cardboard(&dir, &["list"])).contains("with a kernel of its own"));
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap();
    let (theirs, code) = sh(&dir, &[], "uname -r");
    assert!(code == Some(0) && !theirs.is_empty() && theirs != kernel.trim(), "{theirs}");
    // It is this user with nothing more, in the box's own name, and what it reads, writes and ends with is its own.
    // SAFETY: only reads a number.
    let user = unsafe { libc_getuid() };
    let script = "id -u; hostname; cat said; grep CapEff /proc/self/status; echo by the box > said; echo new > made; exit 3";
    let expected = format!("{user}\nv\nfrom the folder\nCapEff:\t0000000000000000");
    assert_eq!(sh(&dir, &[], script), (expected, Some(3)));
    assert_eq!(fs::read_to_string(dir.join("repo/said")).unwrap(), "from the folder\n");
    assert_eq!(out(&cardboard(&dir, &["status", "v"])), "added    /work/made\nchanged  /work/said\n");
    let much: Vec<u8> = (0..5_000_000u32).flat_map(|n| n.to_le_bytes()).collect();
    assert!(fed(&dir, "v", &["cat"], &much).stdout == much, "what went through it came out as something else");
    // What a program writes by way of its memory is there once it has ended, also where it was killed.
    let by_memory = "import mmap, os\nf = open('mapped', 'wb+'); f.truncate(1 << 20); m = mmap.mmap(f.fileno(), 0)\n\
                     m[:] = b'x' * (1 << 20); os.kill(os.getpid(), 9)";
    assert_eq!(inside(&dir, "v", &[], &["python3", "-c", by_memory]).1, Some(137));
    let mapped = dir.join("data/cardboard/boxes/v/files/mapped");
    assert!(fs::read(&mapped).unwrap() == vec![b'x'; 1 << 20], "what was written by way of memory is lost");
    assert_eq!(sh(&dir, &[], "rm mapped"), (String::new(), Some(0)));
    // Marks, forks and going back are what they are.
    assert_eq!(out(&cardboard(&dir, &["tape", "v"])), "v@1\n");
    assert_eq!(sh(&dir, &[], "rm made; echo more >> said"), (String::new(), Some(0)));
    assert!(cardboard(&dir, &["fork", "v", "w"]).status.success());
    assert!(cardboard(&dir, &["restore", "v", "1"]).status.success());
    assert_eq!(sh(&dir, &[], "cat said made"), ("by the box\nnew".into(), Some(0)));
    assert_eq!(inside(&dir, "w", &[], &["cat", "said"]).0, "by the box\nmore");
    assert!(cardboard(&dir, &["unpack", "w"]).status.success());
    assert_eq!(fs::read_to_string(dir.join("repo/said")).unwrap(), "by the box\nmore\n");
    let o = cardboard(&dir, &["exec", "v", "--network", "--", "true"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("--allow '*'"), "{}", err(&o));
    assert!(cardboard(&dir, &["rm", "v", "w"]).status.success());
}

#[test]
fn the_machine_of_a_box_shows_it_the_box_and_nothing_around_it() {
    let dir = base("vm-around");
    if !there(&dir) {
        return;
    }
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    // The parts of the machine, its sockets and the processor's own way to run one lie around it.
    let script = "ls /run; ls /run/ask /run/vm /dev/kvm /box 2>&1 | grep -c 'No such'; ls /proc/1/root 2>&1 | tail -1";
    let (said, _) = sh(&dir, &[], script);
    assert_eq!(said, "ask\nbin\ninside\n3\n/proc/1/root", "{said}");
    assert!(cardboard(&dir, &["create", "i", "--image", "small", "--boundary", "vm"]).status.success());
    let (said, code) = inside(&dir, "i", &["--as-root"], &["/bin/probe", "id"]);
    assert!(said.contains("0") && code == Some(0), "{said} {code:?}");
}

#[test]
fn the_machine_ends_with_its_box_however_that_ends_and_holds_it_to_its_limits() {
    let dir = base("vm-ends");
    if !there(&dir) {
        return;
    }
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let kept = dir.join("data/cardboard/boxes/v");
    let beats = || fs::metadata(kept.join("home/beats")).map_or(0, |is| is.len());
    let beating = "while :; do echo >> ~/beats; sleep 0.02; done";
    for killed in [false, true] {
        let _ = fs::remove_file(kept.join("home/beats"));
        let mut runs = started(&dir, "v", &[], &["sh", "-c", beating]);
        until("the command to run", || beats() > 2);
        // A second one runs beside it in the same machine.
        assert_eq!(sh(&dir, &[], "test -s ~/beats && echo beside"), ("beside".into(), Some(0)));
        match killed {
            true => runs.kill().unwrap(),
            false => assert!(cardboard(&dir, &["stop", "v"]).status.success()),
        }
        runs.wait().unwrap();
        until("the box to be idle", || !kept.join("cgroup").exists() || killed);
        std::thread::sleep(Duration::from_millis(300));
        let then = beats();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(beats(), then, "it goes on after its box has ended");
    }
    let began = Instant::now();
    assert_eq!(sh(&dir, &["--timeout", "1"], "sleep 30").1, Some(124));
    assert!(began.elapsed() < Duration::from_secs(10));
    for (mb, more) in [("100", 300), ("1131", 1300)] {
        let (said, code) = sh(&dir, &["--memory", mb], &format!("python3 -c 'x = bytearray({more} << 20)'"));
        assert!(code == Some(137) && said.contains(&format!("went over its {mb} MB of memory")), "{said} {code:?}");
    }
    // All of it is there from the first moment, though the machine is given most of it while it starts.
    let all = "python3 -c 'print(len(bytearray(2700 << 20)) >> 20)'; grep -c . /proc/cpuinfo > /dev/null";
    assert_eq!(sh(&dir, &["--memory", "3000"], all), ("2700".into(), Some(0)));
    let (said, _) = sh(&dir, &["--processes", "20"], "for i in $(seq 40); do sleep 1 & done; wait");
    assert!(said.contains("went over its 20 processes"), "{said}");
}

/// What was found by reading: each of these went wrong once.
#[test]
fn a_command_in_a_machine_ends_as_one_in_any_box_does() {
    let dir = base("vm-command");
    if !there(&dir) {
        return;
    }
    let folder = dir.join("repo");
    assert!(cardboard(&dir, &["create", "v", "--dir", folder.to_str().unwrap(), "--boundary", "vm"]).status.success());
    // It hears that nobody reads what it says any more, and what it leaves behind does not hold its end up.
    let program = built().0.display().to_string();
    let line = format!(
        "timeout 20 {program} exec v -- yes | head -n 1; timeout 20 {program} exec v -- sh -c 'yes & sleep 0.3; exit 6' | tail -c 2"
    );
    let mut c = Command::new("bash");
    c.args(["-c", &format!("{line}; echo ${{PIPESTATUS[0]}}")]);
    let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
    assert_eq!(out(&o), "y\ny\n6\n", "{}", err(&o));
    // Its input and its outputs can be opened by their names, as by a program whose log is a link to one.
    let names = "cat /dev/stdin > /dev/stdout; echo err > /dev/stderr; echo more > /proc/self/fd/1";
    let o = fed(&dir, "v", &["sh", "-c", names], b"in\n");
    assert_eq!((out(&o), err(&o), o.status.code()), ("in\nmore\n".into(), "err\n".into(), Some(0)));
    // It listens where a program listens that means every address, on a kernel that was built for a release.
    if sh(&dir, &[], "test -e /proc/net/if_inet6").1 == Some(0) {
        let listens = "import socket\ns = socket.create_server(('::', 0), family=socket.AF_INET6, dualstack_ipv6=True)\n\
                       for to in ('::1', '127.0.0.1'): socket.create_connection((to, s.getsockname()[1])); print(to)";
        assert_eq!(inside(&dir, "v", &[], &["python3", "-c", listens]), ("::1\n127.0.0.1".into(), Some(0)));
    }
    // It knows of more files than a shell may have open.
    let many = "mkdir many; cd many; seq 3000 | xargs touch; ls -l | wc -l; pwd; echo $PWD";
    let o = Command::new("bash")
        .args(["-c", "ulimit -Sn 512; exec \"$@\"", "sh"])
        .arg(&built().0)
        .args(["exec", "v", "--", "sh", "-c", many])
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .unwrap();
    assert_eq!(out(&o), "3001\n/work/many\n/work/many\n", "{}", err(&o));
    // One with a name takes all that it started with it, while the first goes on.
    let beats = dir.join("data/cardboard/boxes/v/home/beats");
    let beating = "(while :; do echo >> ~/beats; sleep 0.02; done) & wait";
    assert!(cardboard(&dir, &["start", "v", "--", "sleep", "60"]).status.success());
    assert!(cardboard(&dir, &["start", "v", "--name", "db", "--", "sh", "-c", beating]).status.success());
    let heard = || fs::metadata(&beats).map_or(0, |is| is.len());
    until("the named one to run", || heard() > 2);
    assert!(cardboard(&dir, &["stop", "v", "db"]).status.success());
    std::thread::sleep(Duration::from_millis(300));
    let then = heard();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(heard(), then, "what it started goes on without it");
    // One that joined says itself that it went over the box's memory, and a limit that one ran into is not the next one's.
    let (said, code) = sh(&dir, &[], "python3 -c 'x = bytearray(3000 << 20)'");
    assert!(code == Some(137) && said.contains("went over its 1024 MB of memory"), "{said} {code:?}");
    assert_eq!(sh(&dir, &[], "echo quiet"), ("quiet".into(), Some(0)));
    // What one left behind wrote by way of its memory is there when the box has ended.
    let by_memory = "import mmap, time\nf = open('left', 'wb+'); f.truncate(1 << 20); m = mmap.mmap(f.fileno(), 0)\n\
                     m[:] = b'x' * (1 << 20); open('ready', 'w').close(); time.sleep(60)";
    let leaves = format!("python3 -c \"{by_memory}\" > /dev/null 2>&1 & until test -e ready; do sleep 0.02; done");
    assert_eq!(sh(&dir, &[], &leaves).1, Some(0));
    assert!(cardboard(&dir, &["stop", "v"]).status.success());
    let left = dir.join("data/cardboard/boxes/v/files/left");
    assert!(fs::read(&left).unwrap() == vec![b'x'; 1 << 20], "what was written by way of memory is lost");
}

#[test]
fn the_gate_stands_outside_the_machine() {
    let dir = base("vm-gate");
    let Some(address) = an_address_of_this_machine().filter(|_| there(&dir)) else { return };
    let listener = std::net::TcpListener::bind((address.as_str(), 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for one in listener.incoming().flatten() {
            let (mut one, mut asked) = (one, [0u8; 1024]);
            let _ = one.read(&mut asked);
            let _ = one.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nthere");
        }
    });
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let (host, url) = (format!("{address}:{port}"), format!("http://{address}:{port}/"));
    let both = format!("curl -sS {url}; echo; curl -sS --noproxy '*' {url}");
    assert_eq!(sh(&dir, &["--allow", &host], &both), ("there\nthere".into(), Some(0)));
    let (said, code) = sh(&dir, &[], &both);
    assert!(code != Some(0) && !said.contains("there"), "{said}");
    // It is asked for from inside, and given while the command runs.
    let asks = format!("(cardboard ask host {host} && curl -sS --noproxy '*' {url}) > ~/got 2>&1");
    let mut runs = started(&dir, "v", &["--ask"], &["sh", "-c", &asks]);
    until("the asking to be listed", || out(&cardboard(&dir, &["requests", "v"])).contains(&host));
    assert!(cardboard(&dir, &["approve", "v", "1"]).status.success());
    let ended = runs.wait().unwrap();
    let got = fs::read_to_string(dir.join("data/cardboard/boxes/v/home/got")).unwrap();
    assert!(ended.success() && got.ends_with("as its command runs\nthere"), "{ended} {got}");
}

/// What runs the machine of a box, once it does.
fn runs_the_machine(kept: &Path) -> Option<String> {
    let group = fs::read_to_string(kept.join("cgroup")).ok()?;
    let all = fs::read_to_string(Path::new(group.trim()).join("cgroup.procs")).ok()?;
    let is = |pid: &&str| fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name.starts_with("cloud-hyp"));
    all.lines().find(is).map(String::from)
}

#[test]
fn a_command_that_comes_while_the_machine_starts_has_all_of_its_time() {
    let dir = base("vm-comes-early");
    if !there(&dir) {
        return;
    }
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let kept = dir.join("data/cardboard/boxes/v");
    // The machine comes up late, or not at all, or the command for which it was started is told to end before that, or is killed
    // while the machine hangs for good.
    for case in ["late", "never", "stopped", "killed"] {
        let mut first = started(&dir, "v", &[], &["sleep", "60"]);
        until("the machine to start", || runs_the_machine(&kept).is_some());
        let machine = runs_the_machine(&kept).unwrap();
        let tells = |signal: &str, whom: &str| {
            assert!(Command::new("kill").args([signal, whom]).status().unwrap().success(), "{case}");
        };
        tells("-STOP", &machine);
        let began = Instant::now();
        let second = std::thread::scope(|at_once| {
            let second = at_once.spawn(|| sh(&dir, &["--timeout", "1"], "echo here"));
            std::thread::sleep(Duration::from_secs(3));
            if case == "stopped" {
                tells("-INT", &first.id().to_string());
                std::thread::sleep(Duration::from_millis(200));
            }
            match case {
                "killed" => tells("-KILL", &first.id().to_string()),
                "never" => tells("-KILL", &machine),
                _ => tells("-CONT", &machine),
            }
            second.join().unwrap()
        });
        assert_eq!(second, ("here".into(), Some(0)), "{case}");
        assert!(began.elapsed() < Duration::from_secs(20), "{case}: after {:?}", began.elapsed());
        let _ = cardboard(&dir, &["stop", "v"]);
        first.wait().unwrap();
        until("the box to be idle", || !kept.join("cgroup").exists());
    }
}

#[test]
fn a_command_that_comes_while_the_machine_ends_has_one_of_its_own() {
    let dir = base("vm-comes-late");
    if !there(&dir) {
        return;
    }
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let kept = dir.join("data/cardboard/boxes/v");
    let waits = "touch ~/one; until test -e ~/two; do sleep 0.01; done; rm ~/one ~/two";
    let leaves = "sleep 60 > /dev/null 2>&1 & touch ~/two; while test -e ~/one; do sleep 0.01; done; sleep 0.2";
    // The first ends before the second, and the machine with the second. It is held still in the moment before it is gone.
    let caught = (0..20).filter(|round| {
        let mut first = started(&dir, "v", &[], &["sh", "-c", waits]);
        until("the first to run", || kept.join("home/one").exists());
        let machine = runs_the_machine(&kept).unwrap();
        assert_eq!(sh(&dir, &[], leaves), (String::new(), Some(0)), "round {round}");
        let held = Command::new("kill").args(["-STOP", &machine]).output().unwrap().status.success();
        assert_eq!(sh(&dir, &[], "sleep 0.1; echo here"), ("here".into(), Some(0)), "round {round}, held: {held}");
        first.wait().unwrap();
        held
    });
    assert_eq!(caught.take(2).count(), 2, "the machine was always gone too soon to be held");
}

#[test]
fn a_box_for_an_agent_has_a_kernel_of_its_own_where_one_can_be_had_and_says_where_not() {
    let dir = base("vm-agent");
    let there = there(&dir);
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    let agent = dir.join("agent.json");
    fs::write(&agent, r#"{"image": "small", "with": ["--memory", "512"], "steps": [], "then": ""}"#).unwrap();
    let (agent, nowhere) = (agent.to_str().unwrap(), dir.join("nowhere"));
    fs::create_dir(&nowhere).unwrap();
    // Nobody says which boundary: what is set for all boxes is not set here.
    let creates = |words: &[&str], parts: Option<&Path>| {
        let mut c = Command::new(&built().0);
        c.arg("create").args(words).env_remove("CARDBOARD_BOUNDARY");
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.envs(parts.map(|parts| ("CARDBOARD_VM", parts)));
        let o = c.output().unwrap();
        assert_eq!(out(&o), format!("created: {}\n", words[0]), "{}", err(&o));
        err(&o)
    };
    let has_its_own = |name: &str| {
        let list = out(&cardboard(&dir, &["list"]));
        list.lines().find(|line| line.starts_with(name)).unwrap().contains("with a kernel of its own")
    };
    let said = creates(&["a", "--agent", agent], None);
    assert_eq!((has_its_own("a"), said.contains("a shares this machine's kernel: ")), (there, !there), "{said}");
    // What looks like it is nobody else's is named, unless it is hidden.
    let folder = dir.join("repo");
    for file in [".env", ".env.local", ".env.example", "server.pem", "plain"] {
        fs::write(folder.join(file), "x").unwrap();
    }
    let said = creates(&["g", "--agent", agent, "--dir", folder.to_str().unwrap(), "--hide", "server.pem"], None);
    assert!(
        said.contains("can read .env .env.local. To keep them out, create the box with --hide .env --hide .env.local"),
        "{said}"
    );
    // Without the parts of a machine it is a box all the same, and says so.
    let said = creates(&["b", "--agent", agent], Some(&nowhere));
    assert!(said.contains("b shares this machine's kernel: ") && !has_its_own("b"), "{said}");
    let said = creates(&["c", "--agent", agent, "--network"], None);
    assert!(said.contains("c shares this machine's kernel: ") && !has_its_own("c"), "{said}");
    // Whoever means it is told nothing, and a box that is for no agent is what it was.
    let said = creates(&["d", "--agent", agent, "--boundary", "namespaces"], None);
    assert!(!said.contains("kernel") && !has_its_own("d"), "{said}");
    let said = creates(&["e", "--image", "small"], None);
    assert!(!said.contains("kernel") && !has_its_own("e"), "{said}");
    creates(&["f", "--image", "small", "--boundary", "strongest"], None);
    assert_eq!(has_its_own("f"), there);
    // What can't be done is said before anything is fetched or said for it.
    let o = cardboard(&dir, &["create", "a", "--agent", agent, "--boundary", "strongest", "--network"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("there is a box called a already"), "{}", err(&o));
    assert!(!err(&o).contains("kernel"), "{}", err(&o));
}

#[test]
fn what_an_agent_creates_by_the_tools_has_a_kernel_of_its_own_where_one_can_be_had() {
    use serde_json::{Value, json};
    use std::io::Write;
    let dir = base("vm-tools");
    let there = there(&dir);
    let mut c = Command::new(&built().0);
    c.arg("mcp").env_remove("CARDBOARD_BOUNDARY");
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut server = c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params":
        {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a test", "version": "0"}}});
    let call = |id: u32, name: &str, with: Value| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": with}});
    let mut to = server.stdin.take().unwrap();
    let command = json!({"command": ["uname", "-r"]});
    for message in [
        hello,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        call(2, "box_create", json!({"name": "a"})),
        call(3, "box_create", json!({"name": "b", "boundary": "namespaces"})),
        call(4, "box_run", command),
    ] {
        writeln!(to, "{message}").unwrap();
    }
    let lines = std::io::BufRead::lines(std::io::BufReader::new(server.stdout.take().unwrap()));
    let answers: Vec<Value> = lines.take(4).map(|line| serde_json::from_str(&line.unwrap()).unwrap()).collect();
    drop(to);
    assert!(server.wait().unwrap().success());
    let answer = |id: u64| &answers.iter().find(|answer| answer["id"] == id).unwrap()["result"];
    let told = answer(1)["instructions"].as_str().unwrap();
    assert_eq!(
        (told.contains("a kernel of its own"), told.contains("share this machine's kernel: ")),
        (there, !there),
        "{told}"
    );
    let list = out(&cardboard(&dir, &["list"]));
    let has_its_own =
        |name: &str| list.lines().any(|line| line.starts_with(name) && line.contains("with a kernel of its own"));
    assert_eq!((has_its_own("a"), has_its_own("b")), (there, false), "{list}");
    let (kernel, ran) = (fs::read_to_string("/proc/sys/kernel/osrelease").unwrap(), &answer(4)["structuredContent"]);
    assert_eq!((ran["code"].as_i64(), ran["err"].as_str()), (Some(0), Some("")), "{ran}");
    assert_eq!(ran["out"].as_str().unwrap() != kernel, there, "{ran}");
}

#[test]
fn a_box_that_is_there_can_be_given_a_kernel_of_its_own_and_keeps_all_it_has() {
    let dir = base("vm-given");
    let there = there(&dir);
    let config = |words: &[&str]| {
        let o = cardboard(&dir, &[&["config", "v"][..], words].concat());
        (format!("{}{}", out(&o), err(&o)), o.status.code())
    };
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap();
    assert!(cardboard(&dir, &["create", "v", "--boundary", "namespaces", "--env", "A=1"]).status.success());
    assert_eq!(sh(&dir, &[], "echo kept > ~/login; echo work > made"), (String::new(), Some(0)));
    assert_eq!(out(&cardboard(&dir, &["tape", "v"])), "v@1\n");
    let (said, code) = config(&["--boundary", "vm"]);
    if !there {
        assert!(code == Some(3) && said.contains("--boundary vm: "), "{code:?} {said}");
        let (said, code) = config(&["--boundary", "strongest"]);
        assert!(code == Some(0) && said.contains("v shares this machine's kernel: "), "{code:?} {said}");
        return;
    }
    assert_eq!((said.as_str(), code), ("v has a kernel of its own from its next command on\n", Some(0)));
    let (said, code) = sh(&dir, &[], "cat ~/login made; echo $A; uname -r");
    assert!(said.starts_with("kept\nwork\n1\n") && !said.contains(kernel.trim()) && code == Some(0), "{said}");
    assert!(out(&cardboard(&dir, &["audit", "v"])).contains("a kernel of its own"));
    // Its other options are set as ever, and what such a box can't have is refused.
    let (said, code) = config(&["--network"]);
    assert!(code == Some(4) && said.contains("--allow '*'"), "{said}");
    assert_eq!(config(&["--env", "A=2"]).1, Some(0));
    assert_eq!(sh(&dir, &[], "echo $A"), ("2".into(), Some(0)));
    // It is not changed under a command, and goes back where that is asked for.
    let mut runs = started(&dir, "v", &[], &["sleep", "60"]);
    until("the command to run", || dir.join("data/cardboard/boxes/v/cgroup").exists());
    assert_eq!(config(&["--boundary", "namespaces"]).1, Some(4));
    assert!(cardboard(&dir, &["stop", "v"]).status.success());
    runs.wait().unwrap();
    let (said, code) = config(&["--boundary", "namespaces", "--network"]);
    assert!(said.starts_with("v shares this machine's kernel from its next command on\n") && code == Some(0), "{said}");
    assert_eq!(sh(&dir, &[], "uname -r; cat made"), (format!("{}\nwork", kernel.trim()), Some(0)));
    let (said, code) = config(&["--boundary", "landlock"]);
    assert!(code == Some(4) && said.contains("a copy of its folder"), "{said}");
}

#[test]
fn a_machine_that_runs_is_given_more_when_its_box_asks_and_that_is_allowed() {
    let dir = base("vm-more");
    if !there(&dir) {
        return;
    }
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let has = ["--ask", "--memory", "600", "--processes", "60", "--cpus", "1"];
    let allowed = ["--policy", "yes memory 2000", "--policy", "yes processes 300", "--policy", "no"];
    let holds = |mb: u32| format!("python3 -c 'print(len(bytearray({mb} << 20)) >> 20)'");
    let many = "for i in $(seq 150); do sleep 1 & done; echo many; wait";
    let asks = format!(
        "cardboard ask memory 1900; {}; cardboard ask processes 250; {many}; cardboard ask memory 1000; cardboard ask memory 4000000; \
         cardboard ask cpus 999; cat /sys/fs/cgroup/memory.max",
        holds(1700)
    );
    let (said, code) = sh(&dir, &[&has[..], &allowed].concat(), &asks);
    let all = (1900u64 << 20).to_string();
    for line in ["1700", "many", "this box has 1900 MB of memory already", &all] {
        assert!(said.lines().any(|one| one == line), "{line}: {said}");
    }
    for begins in [
        "given: this box has 1900 MB of memory",
        "given: this box has 250 processes",
        "this machine has no more than ",
        "a box with a kernel of its own has the processors it began with, and may use the time of 1 processor",
    ] {
        assert!(said.lines().any(|one| one.starts_with(begins)), "{begins}: {said}");
    }
    assert!(said.lines().count() == 8 && code == Some(0), "{said} {code:?}");
    // The new limit is the box's: what goes over it is ended for that.
    let over = format!("cardboard ask memory 1000 > /dev/null; {}; echo not here", holds(1300));
    let (said, code) = sh(&dir, &[&has[..], &allowed].concat(), &format!("{over}; exit 5"));
    assert!(code == Some(5) && said.contains("not here") && !said.contains("1300"), "{said} {code:?}");
    assert!(said.contains("went over its 1000 MB of memory"), "{said}");
}

/// What a machine read of files is memory that this one is without, and it gives that back once its commands only wait.
#[test]
fn a_machine_that_rests_gives_back_what_it_read() {
    let dir = base("vm-rests");
    if !there(&dir) {
        return;
    }
    let folder = dir.join("repo");
    fs::File::create(folder.join("large")).unwrap().set_len(700 << 20).unwrap();
    let of = folder.to_str().unwrap();
    assert!(cardboard(&dir, &["create", "v", "--dir", of, "--boundary", "vm", "--memory", "2048"]).status.success());
    let mut waits = started(&dir, "v", &[], &["sh", "-c", "cat large > /dev/null; echo read > read; exec sleep 300"]);
    let own = dir.join("data/cardboard/boxes/v");
    until("the file to be read", || own.join("files/read").exists());
    let group = PathBuf::from(fs::read_to_string(own.join("cgroup")).unwrap().trim());
    let holds_mb = || {
        let all = fs::read_to_string(group.join("memory.stat")).unwrap();
        all.lines().find_map(|line| line.strip_prefix("shmem ")?.parse::<u64>().ok()).unwrap() >> 20
    };
    let held = holds_mb();
    assert!(held > 700, "{held}");
    let began = Instant::now();
    while holds_mb() > held - 600 {
        assert!(began.elapsed() < Duration::from_secs(100), "{held} MB, and {} MB after a while", holds_mb());
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(cardboard(&dir, &["stop", "v"]).status.success());
    waits.wait().unwrap();
}

/// A machine whose command waits lets this one's processors rest too: what looks again and again in there wakes them each time.
#[test]
fn an_idle_machine_wakes_up_seldom() {
    let dir = base("vm-idle");
    if !there(&dir) {
        return;
    }
    assert!(cardboard(&dir, &["create", "v", "--boundary", "vm"]).status.success());
    let mut waits = started(&dir, "v", &[], &["sh", "-c", "echo up; exec sleep 300"]);
    let note = dir.join("data/cardboard/boxes/v/cgroup");
    until("the box to run", || note.exists());
    let group = PathBuf::from(fs::read_to_string(&note).unwrap().trim());
    let wakes = || -> u64 {
        let all = fs::read_to_string(group.join("cgroup.procs")).unwrap();
        let of = |process: &str| fs::read_dir(format!("/proc/{process}/task")).into_iter().flatten().flatten();
        let count = |thread: fs::DirEntry| {
            let status = fs::read_to_string(thread.path().join("status")).unwrap_or_default();
            status.lines().find_map(|line| line.strip_prefix("voluntary_ctxt_switches:")?.trim().parse::<u64>().ok())
        };
        all.lines().flat_map(of).filter_map(count).sum()
    };
    std::thread::sleep(Duration::from_secs(4));
    let soonest = (0..3).map(|_| {
        let before = wakes();
        std::thread::sleep(Duration::from_secs(4));
        wakes().saturating_sub(before) / 4
    });
    let soonest = soonest.min().unwrap();
    assert!(soonest < 50, "an idle machine woke up {soonest} times a second");
    assert!(cardboard(&dir, &["stop", "v"]).status.success());
    waits.wait().unwrap();
}

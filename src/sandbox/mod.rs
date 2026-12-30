//! One throwaway sandbox: bubblewrap for files, network and processes, a cgroup for limits and usage.

mod bwrap;
mod calls;
mod cgroup;
pub mod direct;
mod filter;
pub mod inside;
mod join;
pub mod landlock;
pub mod parting;
pub mod places;
pub mod proxy;
mod scope;
pub mod secret;
pub mod tty;

pub use bwrap::{Root, check, find, maker, starts_anywhere};
pub use cgroup::{Bound, CGROUP, Cgroups, NO_LIMIT, OVER_TIME, Stand, bound, free_mb, raise, sleep, uses, wake, words};
pub use join::{Joined, NotJoined, forward, join};
pub use proxy::{Allow, Listed};

use bwrap::bwrap;
use cgroup::Cgroup;
use inside::{Plan, Told, ms};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Default)]
pub struct Run {
    pub told: Told,
    /// Why there is no answer, when the sandbox knows: one of a few words that never change.
    pub code: Option<&'static str>,
    /// From asking for the sandbox until it is gone.
    pub total_ms: f64,
    /// What isn't the program or the driver: making the sandbox, starting it, removing it.
    pub overhead_ms: f64,
    pub cpu_ms: f64,
    pub memory_mb: f64,
}

impl Run {
    /// Took seconds and hardly used the processor.
    pub fn idle(&self) -> bool {
        self.total_ms > 4000.0 && self.cpu_ms < self.total_ms / 4.0
    }
}

/// What one run may use before it is stopped.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub memory_mb: u64,
    pub processes: u64,
    pub seconds: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { memory_mb: 1024, processes: 256, seconds: 60 }
    }
}

/// The file of this program, to be started again or shown in a sandbox: the build that runs now, and no other.
pub fn this_program() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(during("finding this program"))?;
    match exe.exists() {
        true => Ok(exe),
        false => Err("the program's own file was replaced or deleted while it ran; run the same command again".to_string()),
    }
}

/// For `map_err`: the error with what was being done, or the file it was done to, in front.
fn during<E: std::fmt::Display>(what: impl std::fmt::Display) -> impl FnOnce(E) -> String {
    move |e| format!("{what}: {e}")
}

pub const WAITS: &str =
    "It mostly waited. If that isn't the driver's doing: a run has no network, so look for a download that is tried again";

/// What a sandbox shows of the host besides its programs and libraries, and whose programs and libraries those are.
pub struct Place<'a> {
    pub layers: &'a [&'a PathBuf],
    pub tools: &'a [PathBuf],
    pub env: &'a [(String, String)],
    /// Another Linux to show in place of the host's programs, libraries and system files.
    pub root: Option<&'a Root>,
    /// A system of the sandbox's own at `/`, which takes writes: a box's.
    pub system: Option<&'a System>,
    /// Where the layers and what is written over them are shown, and where a command starts: `/work`, or the path
    /// the folder has on this machine, so that a path which is kept out here means the same file in the sandbox.
    pub work: &'a Path,
    /// Where a command starts, when that is not where the work is shown: the folder an image means its command to
    /// start in.
    pub start: Option<&'a Path>,
    /// What the home folder lies over, from the bottom up: what was sealed of it before.
    pub home: &'a [PathBuf],
    /// Folders in the home folder that show what boxes share.
    pub caches: &'a [Cached],
    /// Held by Landlock and the filter alone, in no namespace of its own: for a machine that forbids them.
    pub alone: bool,
}

/// A folder in a sandbox's home folder that reads what others are shown too, with a top of the sandbox's own over it.
pub struct Cached {
    /// From the bottom up.
    pub layers: Vec<PathBuf>,
    pub top: PathBuf,
    /// The folder an overlay needs beside its top.
    pub beside: PathBuf,
    /// Where in the home folder.
    pub at: PathBuf,
}

/// A system that is a sandbox's own: layers that are only read, with a folder on top that takes what is written to
/// `/`, so that what a command installs is kept and no layer is changed.
pub struct System {
    /// From the bottom up.
    pub layers: Vec<PathBuf>,
    pub top: PathBuf,
    /// The folder an overlay needs beside its top, on the same file system.
    pub work: PathBuf,
    /// The command is root in the sandbox: id 0 in a user namespace that holds this one user.
    pub as_root: bool,
}

/// Passes on to no program that this one starts what this one was started with open, but for its input and its two
/// outputs: a folder that an editor or a shell had open would be a way out of the sandbox, to read and to write by.
pub fn keep_files_back() {
    const FROM: libc::c_int = 3;
    parting::came_along();
    // SAFETY: only marks this process's open files as not to be handed on. A file that one of its programs is to have
    // is unmarked in that program, before it begins.
    let marked = unsafe { libc::syscall(libc::SYS_close_range, FROM, libc::c_uint::MAX, 4u32) } == 0;
    if marked {
        return;
    }
    for file in fs::read_dir("/proc/self/fd").into_iter().flatten().flatten() {
        if let Some(file) =
            file.file_name().to_str().and_then(|name| name.parse::<libc::c_int>().ok()).filter(|n| *n >= FROM)
        {
            // SAFETY: as above, for a kernel that has no call for all of them at once.
            unsafe { libc::fcntl(file, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
}

/// Runs a build script in /work with a network.
pub fn build(
    cg: &Cgroups,
    place: &Place,
    scenario: &Path,
    out: &Path,
    downloads: &Path,
    keep: bool,
    script: &str,
) -> Result<(), String> {
    let mut c = bwrap(place, true);
    if place.layers.is_empty() {
        c.arg("--bind").arg(out.join("files")).arg("/work");
    } else {
        for l in place.layers {
            c.arg("--overlay-src").arg(l);
        }
        c.arg("--overlay").arg(out.join("files")).arg(out.join("work")).arg("/work");
    }
    c.arg("--ro-bind").arg(out).arg("/run/build").arg("--ro-bind").arg(scenario).arg("/scenario");
    if keep {
        c.arg("--bind").arg(downloads).arg("/cache");
    } else {
        c.arg("--overlay-src").arg(downloads);
        c.arg("--overlay").arg(out.join("got")).arg(out.join("got-work")).arg("/cache");
    }
    for (k, v) in [
        ("PIP_CACHE_DIR", "/cache/pip"),
        ("UV_CACHE_DIR", "/cache/uv"),
        ("CARGO_HOME", "/cache/cargo"),
        ("GOMODCACHE", "/cache/gomod"),
        ("GOCACHE", "/cache/gobuild"),
        ("npm_config_cache", "/cache/npm"),
        ("PIP_DISABLE_PIP_VERSION_CHECK", "1"),
        ("UV_COMPILE_BYTECODE", "1"),
    ] {
        c.args(["--setenv", k, v]);
    }
    c.args(["--chdir", "/work", "--", "/bin/sh", "-c", script]);
    let limits = Limits { memory_mb: (free_mb() * 3 / 4).max(1024), processes: 4096, seconds: 3600 };
    let group = cg.child(&limits)?;
    let (ok, out, err, _) = watch(c, &group, &limits)?;
    if ok {
        return Ok(());
    }
    let text = format!("{out}{err}");
    let lines: Vec<&str> = text.lines().collect();
    Err(lines[lines.len().saturating_sub(25)..].join("\n"))
}

/// One run of a plan in a sandbox of its own.
pub fn run(
    cg: &Cgroups,
    place: &Place,
    scenario: &Path,
    plan: &Plan,
    limits: &Limits,
    scratch: &Path,
) -> Result<Run, String> {
    let t = Instant::now();
    let exe = this_program()?;
    let group = cg.child(limits)?;
    let id = group.0.file_name().unwrap_or_default().to_string_lossy();
    let file = scratch.join(format!("{id}.tmp{}", std::process::id()));
    fs::write(&file, serde_json::to_vec(plan).map_err(during("the plan"))?).map_err(during(file.display()))?;
    let mut c = bwrap(place, false);
    for l in place.layers {
        c.arg("--overlay-src").arg(l);
    }
    c.args(["--tmp-overlay", "/work", "--ro-bind"]).arg(scenario).arg("/scenario");
    c.arg("--ro-bind").arg(&file).arg("/run/plan.json").arg("--ro-bind").arg(&exe).arg("/run/inside");
    c.args(["--chdir", "/work", "--", "/run/inside", "inside", "/run/plan.json"]);
    let result = watch(c, &group, limits);
    let _ = fs::remove_file(&file);
    let (_, out, err, late) = result?;
    let mut r = Run {
        cpu_ms: group.count("cpu.stat", "usage_usec ") as f64 / 1000.0,
        memory_mb: group.get("memory.peak").trim().parse::<f64>().unwrap_or(0.0) / 1048576.0,
        ..Run::default()
    };
    let killed = group.count("memory.events", "oom_kill ") > 0;
    let refused = group.count("pids.events", "max ") > 0;
    drop(group);
    r.total_ms = ms(t);
    r.told = match out.lines().last().and_then(|l| serde_json::from_str(l).ok()) {
        Some(told) => told,
        None => Told { problem: Some(format!("the sandbox gave no answer: {}", err.trim())), ..Told::default() },
    };
    r.code = r.told.problem.as_ref().map(|p| match (late, p.starts_with("the sandbox gave no answer")) {
        (true, _) => "out-of-time",
        (_, true) => "no-answer",
        _ => "could-not-start",
    });
    let idle = r.idle();
    if let (Some(p), true) = (&mut r.told.problem, idle) {
        p.push_str(". ");
        p.push_str(WAITS);
    }
    if refused {
        r.told.problem = Some(format!("went over its {} processes", limits.processes));
        r.code = Some("over-processes");
    }
    if killed {
        r.told.problem = Some(format!("went over its {} MB of memory", limits.memory_mb));
        r.code = Some("over-memory");
    }
    r.overhead_ms = r.total_ms - r.told.start_ms - r.told.drive_ms;
    Ok(r)
}

/// Starts a sandbox that does nothing, to see whether one starts on this machine.
pub fn probe(keep: Option<&Path>) -> Result<(), String> {
    let work = Path::new(places::WORK);
    let nothing = Place {
        layers: &[],
        tools: &[],
        env: &[],
        root: None,
        system: None,
        work,
        start: None,
        home: &[],
        caches: &[],
        alone: false,
    };
    let mut c = bwrap(&nothing, false);
    let mut script = "true";
    if let Some(keep) = keep {
        for d in ["base", "files", "work"] {
            fs::create_dir_all(keep.join(d)).map_err(during(keep.display()))?;
        }
        for f in ["base/changed", "base/deleted"] {
            fs::write(keep.join(f), "x").map_err(during(keep.display()))?;
        }
        c.arg("--overlay-src").arg(keep.join("base"));
        c.arg("--overlay").arg(keep.join("files")).arg(keep.join("work")).args(["/work", "--chdir", "/work"]);
        script = "echo y > new && echo y >> changed && rm deleted && test ! -e deleted";
    }
    let o = c.args(["--", "sh", "-c", script]).output().map_err(|e| format!("bwrap: {e}"))?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// How a sandbox that stays ended.
#[derive(Default)]
pub struct Stayed {
    /// The command's exit code, or 128 and the signal that ended it.
    pub code: i32,
    pub over_memory: bool,
    pub over_processes: bool,
    /// It was stopped for holding more on disk than it may.
    pub over_disk: bool,
    /// Of that, whether it was for a folder that can't be read, so that nobody can say what it holds.
    pub hides: bool,
    /// It was told to end for taking longer than it may.
    pub over_time: bool,
    /// The hosts and ports it asked for that were not on its list, each once.
    pub refused: Vec<String>,
    /// What became of the values it was to use and not to hold: which went into how many requests to which host.
    pub told: Vec<String>,
    /// The hosts and ports it asked for that were on its list, each once.
    pub allowed: Vec<String>,
    /// What `told` says, as numbers and names.
    pub counted: secret::Counted,
    /// The processor time that everything in it used, in thousandths of a second.
    pub cpu_ms: u64,
    /// The most memory it held at one time, in megabytes, where the kernel says.
    pub memory_mb: Option<u64>,
}

/// Where a "1" ends each sandbox that stays, for the signal handler.
static KILL: [AtomicI32; 4096] = [const { AtomicI32::new(-1) }; 4096];
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Where a stop is told to the one sandbox of this process that passes it on to its command before it is ended, and
/// the signal that came first. -1 and 0 when there is none.
static TOLD: AtomicI32 = AtomicI32::new(-1);
static STOPPED_BY: AtomicI32 = AtomicI32::new(0);

/// How long a command has to end by itself once a stop was passed on to it.
pub const TO_END: Duration = Duration::from_secs(10);

/// How long it has once it was killed, before all that is in its sandbox is.
const TO_KILL: Duration = Duration::from_secs(2);

/// How many looks in a row may find a folder that can't be read, as one is that is being installed, before what a sandbox
/// holds on disk is taken to be hidden.
const UNREAD_MOST: u32 = 4;

extern "C" fn end(signal: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
    let _ = STOPPED_BY.compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed);
    let told = TOLD.load(Ordering::Relaxed);
    if told >= 0 {
        // SAFETY: as below.
        unsafe { libc::write(told, c"s".as_ptr().cast(), 1) };
    }
    for place in &KILL {
        let fd = place.load(Ordering::Relaxed);
        if fd >= 0 {
            // SAFETY: write is allowed in a signal handler, and the file is open for as long as its number is here.
            unsafe { libc::write(fd, c"1".as_ptr().cast(), 1) };
        }
    }
}

/// Whether Ctrl-C or `kill` ended the sandboxes that stay.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
}

/// What a sandbox that stays may use besides its files.
pub struct Means<'a> {
    pub limits: &'a Limits,
    /// How many processors' worth of time, when that is limited.
    pub cpus: Option<f64>,
    /// How many megabytes the copy may hold on disk, when that is limited: its files, its home folder and /tmp.
    pub disk_mb: Option<u64>,
    /// More megabytes than that, should whoever holds this have raised the limit while the command runs: the higher
    /// of the two is what the copy may hold.
    pub more_disk: Option<&'a std::sync::atomic::AtomicU64>,
    /// A file out here that takes what the command says, where there is one: it counts as what the copy holds on
    /// disk, or a command could fill this machine's disk by what it prints.
    pub said: Option<&'a Path>,
    /// A way out to the network.
    pub network: bool,
    /// A way out to these hosts alone, through a proxy on this side of the sandbox.
    pub allow: Option<&'a Listed>,
    /// A file that takes what the command writes, in place of this process's own output.
    pub log: Option<&'a Path>,
    /// Values the command is to use and not to hold: it is given a stand-in for each, and the value is put in on
    /// the way to the hosts it is for.
    pub secrets: Option<&'a secret::Secrets>,
    /// The requests the command may make to the hosts that are named with them.
    pub rules: Option<&'a secret::Rules>,
    /// Who answers when a program in the sandbox asks this side a question, as `cardboard ask` does.
    pub asked: Option<&'a Asked<'a>>,
    /// Who is told of a host that a program in the sandbox tried to reach and was refused, where it can ask for
    /// more.
    pub tried: Option<&'a Tried<'a>>,
    /// A stop that is sent to this program (Ctrl-C, `kill`, a terminal that goes) is passed on to the command,
    /// which then has ten seconds to end by itself.
    pub gently: bool,
    /// How many seconds the command may take, when that is limited. It is told to end then, as by a stop.
    pub seconds: Option<u64>,
    /// Nobody uses what the sandbox wrote once its command is over, so that it is ended and not waited for.
    pub passing: bool,
    /// Told what the command ended with, when others that joined it still run and the sandbox goes on for them.
    pub parted: Option<&'a (dyn Fn(i32) + Sync + 'a)>,
    /// Who is told of each request to a host whose requests are read: a host a value is for, or one under rules.
    pub each: Option<&'a std::sync::Arc<secret::Each>>,
}

/// Answers a question from inside a sandbox: given its words, an exit code and what to say.
pub type Asked<'a> = dyn Fn(&[String], &dyn Fn() -> bool) -> (i32, String) + Sync + 'a;

/// Told of a place a program in a sandbox tried to reach and was refused: a name, or a host and its port.
pub type Tried<'a> = dyn Fn(&str, &dyn Fn() -> bool) + Sync + 'a;

/// Where a sandbox that stays finds the socket for its questions, and the program that asks them.
pub const ASK: &str = "/run/ask/s";

/// Waits for questions from the sandbox on a socket in the folder `ask`, and answers each with `asked`, one at a
/// time, until the sandbox is over.
fn answer(ask: &Path, asked: &Asked, over: &calls::Over) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    let folder = fs::File::open(ask).map_err(during(ask.display()))?;
    let listener = UnixListener::bind(format!("/proc/self/fd/{}/s", folder.as_raw_fd())).map_err(during("a socket"))?;
    listener.set_nonblocking(true).map_err(during("a socket"))?;
    loop {
        match over.waits(Some(listener.as_raw_fd())) {
            (_, true) => return Ok(()),
            (false, _) => continue,
            (true, _) => {}
        }
        let Ok((asker, _)) = listener.accept() else { continue };
        let _ = asker.set_nonblocking(false);
        let _ = asker.set_read_timeout(Some(Duration::from_secs(5)));
        let mut words = vec![];
        if (&asker).take(64 << 10).read_to_end(&mut words).is_err() {
            continue;
        }
        let words: Vec<String> =
            words.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        let waits = || {
            let mut end = [libc::pollfd { fd: asker.as_raw_fd(), events: 0, revents: 0 }];
            // SAFETY: one entry, as said, and no waiting.
            unsafe { libc::poll(end.as_mut_ptr(), 1, 0) };
            !over.set.load(Ordering::Relaxed) && end[0].revents & (libc::POLLHUP | libc::POLLERR) == 0
        };
        let (code, text) = asked(&words, &waits);
        let _ = (&asker).write_all(format!("{code}\n{text}").as_bytes());
    }
}

/// The address at which a sandbox with a network finds a resolver: pasta passes questions on to this machine's.
const RESOLVER: &str = "169.254.1.1";

/// Sends a signal to the command of a sandbox, by its number where that is known already, and else once it is there, unless
/// it is `over` by then. Whether it was sent.
fn tell(group: &Cgroup, started: &std::sync::atomic::AtomicU32, signal: libc::c_int, over: &dyn Fn() -> bool) -> bool {
    let began = Instant::now();
    let command = loop {
        match started.load(Ordering::Relaxed) {
            0 => match join::command_now(&group.0) {
                Ok(pid) => break pid,
                Err(_) if over() || !group.0.exists() || began.elapsed() > Duration::from_secs(3) => return false,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            },
            pid => break pid,
        }
    };
    // SAFETY: a signal to a process of this user's own, by its number.
    !over() && unsafe { libc::kill(command as libc::pid_t, signal) } == 0
}

/// What a stop is passed on by, for one sandbox that stays.
struct Stops<'a> {
    hears: &'a std::io::PipeReader,
    group: &'a Cgroup,
    /// The folder of its box, where those that joined are written down.
    keep: &'a Path,
    /// The command's process, where that is known.
    started: &'a std::sync::atomic::AtomicU32,
    /// The command has ended, and others go on.
    parted: &'a AtomicBool,
}

impl Stops<'_> {
    /// The next word, within so many thousandths of a second: `s` for a stop, `e` for the end of the sandbox.
    fn next(&self, most: libc::c_int) -> Option<u8> {
        let mut wait = [libc::pollfd { fd: self.hears.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        // SAFETY: one entry, as said.
        let came = unsafe { libc::poll(wait.as_mut_ptr(), 1, most) } > 0;
        let (mut word, mut hears) = ([0u8; 1], self.hears);
        came.then(|| hears.read(&mut word).map_or(b'e', |n| if n == 1 { word[0] } else { b'e' }))
    }

    /// Passes each stop on until the sandbox is over. One of whoever waits for the command is for the command alone, and
    /// any other for all that runs.
    fn pass_on(&self) {
        let mut word = self.next(-1);
        while word == Some(b's') {
            word = if parting::by_its_caller() { self.to_the_command() } else { self.to_all() };
        }
    }

    fn to_the_command(&self) -> Option<u8> {
        let first = STOPPED_BY.load(Ordering::Relaxed);
        let over = || self.parted.load(Ordering::Relaxed);
        for signal in [first, libc::SIGKILL] {
            if over() {
                return self.next(-1);
            }
            if signal != libc::SIGKILL && parting::has_no_caller() {
                continue;
            }
            let has =
                if tell(self.group, self.started, signal, &over) && signal != libc::SIGKILL { TO_END } else { TO_KILL };
            let told = Instant::now();
            while !over() && told.elapsed() < has {
                match self.next(50) {
                    Some(b's') if parting::by_its_caller() && signal == libc::SIGKILL => {}
                    Some(b's') if parting::by_its_caller() => break,
                    None => {}
                    other => return other,
                }
            }
        }
        if !over() {
            let _ = self.group.put("cgroup.kill", "1");
        }
        self.next(-1)
    }

    fn to_all(&self) -> Option<u8> {
        let (joined, over) = (parting::joined(self.keep), || self.parted.load(Ordering::Relaxed));
        let mut holds_up = if joined.is_empty() { None } else { parting::holds_up(self.keep) };
        for one in joined {
            // SAFETY: two signals to a program that was written down as having joined, and was just seen to be that one. The
            // second wakes one that was suspended, which hears of nothing else.
            unsafe {
                libc::kill(one as libc::pid_t, libc::SIGTERM);
                libc::kill(one as libc::pid_t, libc::SIGCONT);
            }
        }
        if tell(self.group, self.started, STOPPED_BY.load(Ordering::Relaxed), &over) {
            tell(self.group, self.started, libc::SIGCONT, &over);
        }
        let told = Instant::now();
        while told.elapsed() < TO_END {
            match self.next(if holds_up.is_some() { 20 } else { 500 }) {
                Some(b's') => break,
                None if parting::joined(self.keep).is_empty() => holds_up = None,
                None => {}
                other => return other,
            }
        }
        drop(holds_up);
        let _ = self.group.put("cgroup.kill", "1");
        self.next(-1)
    }
}

/// Puts pasta in front of a sandbox, and between the two this program, which closes what no box is to reach. A shell
/// starts it: Ubuntu's AppArmor profile lets pasta start the programs in /usr/bin and /bin and no other.
fn pasta(inner: &Command, exe: &Path) -> Result<Command, String> {
    let found = Command::new("pasta").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !found.is_ok_and(|s| s.success()) {
        return Err("--network needs pasta, which gives a box a way out and leaves its ports its own: install passt".into());
    }
    let mut c = Command::new(bwrap::found(Path::new("pasta")).ok_or("pasta is not on the PATH")?);
    c.env_clear().envs(inner.get_envs().filter_map(|(k, v)| Some((k, v?))));
    c.args(["--quiet", "--config-net", "--no-map-gw", "--dns-forward", RESOLVER]);
    c.args(["-t", "none", "-u", "none", "-T", "none", "-U", "none", "--"]);
    c.args(["/bin/sh", "-c", "exec \"$@\"", "sh"]);
    c.arg(exe).args(["inside", "--closes", "--"]).arg(inner.get_program()).args(inner.get_args());
    Ok(c)
}

/// A sandbox that lasts as long as its command and keeps what it writes: /work is the layers with `keep/files` on
/// top, and the home folder is `keep/home`.
pub fn stay(cg: &Cgroups, place: &Place, keep: &Path, means: &Means, command: &[String]) -> Result<Stayed, String> {
    keep_files_back();
    let (limits, cpus) = (means.limits, means.cpus);
    if let Some(mb) = means.disk_mb {
        let (bytes, whole) = takes(&["files", "home", "log", "caches", "system/top"].map(|part| keep.join(part)));
        let over = bytes > mb << 20;
        if over || !whole {
            return Ok(Stayed { code: 137, over_disk: true, hides: !over, ..Stayed::default() });
        }
    }
    let mut terminal = if means.log.is_none() { tty::Terminal::open() } else { None };
    let exe = this_program()?;
    let ask = keep.join("ask");
    let _ = fs::remove_dir_all(&ask);
    fs::create_dir_all(&ask).map_err(during(ask.display()))?;
    let group = cg.child(limits)?;
    if let Some(n) = cpus {
        group.put("cpu.max", &format!("{} 100000", (n * 100_000.0) as u64))?;
    }
    let which = fs::metadata(&group.0).map(|is| is.ino()).map_err(during(group.0.display()))?;
    parting::on_a_stop(end);
    let outside = parting::Outside::ready(keep, &ask, which)?;
    struct Noted(PathBuf, PathBuf);
    impl Drop for Noted {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_file(&self.1);
        }
    }
    let note = keep.join("cgroup");
    let noted = Noted(note.clone(), keep.join("cgroup.is"));
    fs::write(&noted.1, which.to_string()).map_err(during(noted.1.display()))?;
    fs::write(&note, group.0.as_os_str().as_bytes()).map_err(during(note.display()))?;
    let (home, tmp) = (keep.join("home"), keep.join("tmp"));
    let _ = fs::remove_dir_all(&tmp);
    for d in [&home, &tmp] {
        fs::create_dir_all(d).map_err(during(d.display()))?;
    }
    let (no_secrets, no_rules) = (secret::Secrets::default(), secret::Rules::default());
    let (secrets, rules) = (means.secrets.unwrap_or(&no_secrets), means.rules.unwrap_or(&no_rules));
    let secure = match (secrets.is_empty() && rules.is_empty(), means.allow) {
        (true, Some(_)) if means.asked.is_some() => secret::Secure::new(secrets, rules)
            .ok()
            .map(|secure| std::sync::Arc::new(secure.telling(means.each.cloned()).asking(means.asked.is_some()))),
        (true, _) => None,
        (false, None) => {
            return Err("requests are read on the way to their host, which needs the list of hosts a box may reach".into());
        }
        (false, Some(_)) => Some(std::sync::Arc::new(
            secret::Secure::new(secrets, rules)?.telling(means.each.cloned()).asking(means.asked.is_some()),
        )),
    };
    let authorities = keep.join("authorities.pem");
    if let Some(secure) = &secure {
        fs::write(&authorities, secure.list()).map_err(during(authorities.display()))?;
    }
    let proxied = match means.allow {
        Some(allow) => {
            let (ours, theirs) = UnixStream::pair().map_err(during("a socket for the proxy"))?;
            let agent = direct::start(&exe).ok();
            Some((proxy::serve(ours, allow, &keep.join("asked"), agent, &group.0, secure.clone())?, theirs))
        }
        None => None,
    };
    let mut env = vec![];
    if let Some(kind) = std::env::var("TERM").ok().filter(|_| terminal.is_some()) {
        env.push(("TERM".to_string(), kind));
    }
    if proxied.is_some() {
        let at = format!("http://127.0.0.1:{}", proxy::PORT);
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
            env.push((name.to_string(), at.clone()));
        }
        for name in ["NO_PROXY", "no_proxy"] {
            env.push((name.to_string(), "localhost,127.0.0.1,::1".to_string()));
        }
        env.push(("NODE_USE_ENV_PROXY".to_string(), "1".to_string()));
    }
    if secure.is_some() {
        for name in secret::ASKED_IN {
            env.push((name.to_string(), secret::LIST.to_string()));
        }
        env.extend(secrets.variables());
    }
    let apt = keep.join("apt.conf");
    let as_root = place.system.is_some_and(|system| system.as_root);
    if as_root {
        fs::write(&apt, "APT::Sandbox::User \"root\";\n").map_err(during(apt.display()))?;
        env.push(("APT_CONFIG".to_string(), "/run/apt.conf".to_string()));
    }
    env.extend(place.env.iter().cloned());
    let place = &Place { env: &env, ..*place };
    let of_caches: Vec<PathBuf> = place.caches.iter().map(|cached| cached.beside.join("work")).collect();
    let alone = place.alone;
    let answering = if alone { Some(UnixStream::pair().map_err(during("a socket for the command"))?) } else { None };
    let mut holds = landlock::held(place, &home, &tmp, &group.0);
    let apart = !alone && means.log.is_none();
    let ends = match (apart, &terminal) {
        (false, _) => None,
        (true, Some(terminal)) => Some(terminal.ends().map_err(during("a terminal for the command"))?),
        (true, None) => Some(own_ends().map_err(during("this program's input and output"))?),
    };
    let numbers: Vec<RawFd> = ends.iter().flatten().map(|end| end.as_raw_fd()).collect();
    let mut c = if let Some((_, theirs)) = &answering {
        landlock::command(&exe, place, &home, &tmp, theirs, command)
    } else {
        let mut c = bwrap(place, false);
        c.arg("--as-pid-1");
        if as_root {
            c.arg("--ro-bind").arg(&apt).arg("/run/apt.conf");
        }
        if let Some(system) = place.system {
            for list in secret::LISTS {
                let left = system.top.join(list.trim_start_matches('/'));
                if left.symlink_metadata().is_ok_and(|is| is.is_file() && is.len() == 0) {
                    let _ = fs::remove_file(&left);
                }
            }
            for folder in places::FOLDERS {
                places::real(&system.top, folder, true)?;
            }
            for file in places::FILES {
                places::real(&system.top, file, false)?;
            }
            for tool in place.tools {
                places::real(&system.top, tool, true)?;
            }
            let (hosts, resolver) = (keep.join("hosts"), keep.join("resolv.conf"));
            fs::write(&hosts, "127.0.0.1 localhost\n::1 localhost ip6-localhost\n").map_err(during(hosts.display()))?;
            fs::write(&resolver, "").map_err(during(resolver.display()))?;
            c.arg("--ro-bind").arg(&hosts).arg("/etc/hosts").arg("--bind").arg(&resolver).arg("/etc/resolv.conf");
        }
        let closed: &[&str] = if place.system.is_some() && !as_root { &["--remount-ro", "/"] } else { &[] };
        let mut who: Vec<String> = match (&ends, means.network) {
            (Some(_), false) => std::iter::once("--ends".to_string()).chain(numbers.iter().map(RawFd::to_string)).collect(),
            (Some(_), true) => vec!["--fetches-ends".to_string()],
            (None, _) => vec![],
        };
        who.extend(
            place
                .system
                .iter()
                .flat_map(|system| ["--as", if system.as_root { "root" } else { "system" }].map(String::from)),
        );
        for layer in place.home {
            c.arg("--overlay-src").arg(layer);
        }
        match place.home.is_empty() {
            true => c.arg("--bind").arg(&home).arg("/home/user"),
            false => {
                let beside = keep.join("home-work");
                fs::create_dir_all(&beside).map_err(during(beside.display()))?;
                c.arg("--overlay").arg(&home).arg(&beside).arg("/home/user")
            }
        };
        c.arg("--bind").arg(&tmp).arg("/tmp");
        for folder in [Some(place.work), place.start].into_iter().flatten() {
            let below = |own: &str| folder.strip_prefix(own).ok();
            match (below("/home/user"), below("/tmp"), place.system) {
                (Some(rest), _, _) => places::real(&home, rest, true)?,
                (_, Some(rest), _) => places::real(&tmp, rest, true)?,
                (_, _, Some(system)) => places::real(&system.top, folder, true)?,
                _ => {}
            }
        }
        for l in place.layers {
            c.arg("--overlay-src").arg(l);
        }
        match place.layers.is_empty() {
            true => c.arg("--bind").arg(keep.join("files")).arg(place.work),
            false => c.arg("--overlay").arg(keep.join("files")).arg(keep.join("work")).arg(place.work),
        };
        for cached in place.caches {
            places::real(&home, &cached.at, true)?;
            for layer in &cached.layers {
                c.arg("--overlay-src").arg(layer);
            }
            match cached.layers.is_empty() {
                true => c.arg("--bind").arg(&cached.top),
                false => c.arg("--overlay").arg(&cached.top).arg(&cached.beside),
            };
            c.arg(Path::new("/home/user").join(&cached.at));
        }
        c.arg("--ro-bind").arg(&exe).arg("/run/inside").arg("--chdir").arg(place.start.unwrap_or(place.work));
        c.arg("--ro-bind").arg(&exe).arg("/run/bin/verdict").arg("--ro-bind").arg(&exe).arg("/run/bin/cardboard");
        c.arg("--bind").arg(&ask).arg("/run/ask");
        if let Some((_, theirs)) = &proxied {
            let theirs = theirs.as_raw_fd();
            for &f in place.of_the_host(&["/etc/pki", "/etc/ca-certificates"]) {
                c.args(["--ro-bind-try", f, f]);
            }
            if secure.is_some() {
                c.arg("--ro-bind").arg(&authorities).arg(secret::LIST);
                let outside = place.root.map_or(Path::new("/"), |root| root.path());
                let kept = |list: &str| match place.system {
                    Some(system) => {
                        let has = |layer: &&PathBuf| layer.join(list.trim_start_matches('/')).symlink_metadata().is_ok();
                        system.layers.iter().rev().find(has).is_some_and(|layer| places::plain_file(layer, list))
                    }
                    None => places::plain_file(outside, list),
                };
                for list in secret::LISTS {
                    if kept(list) {
                        if let Some(system) = place.system {
                            places::real(&system.top, list, false)?;
                        }
                        c.arg("--ro-bind").arg(&authorities).arg(list);
                    }
                }
            }
            c.args(closed).args(["--", "/run/inside", "inside"]).args(who).args(["--proxy", &theirs.to_string()]);
        } else if means.network {
            // SAFETY: these only read numbers and can't fail.
            let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
            c.arg("--share-net");
            if !as_root {
                c.args(["--uid", &user.to_string(), "--gid", &group.to_string()]);
            }
            for &f in place.of_the_host(&["/etc/nsswitch.conf", "/etc/pki", "/etc/ca-certificates"]) {
                c.args(["--ro-bind-try", f, f]);
            }
            c.args(closed).args(["--", "/run/inside", "inside"]).args(who).args(["--resolver", RESOLVER]);
        } else {
            c.args(closed).args(["--", "/run/inside", "inside"]).args(who);
        }
        c.arg("--").args(command);
        if means.network { pasta(&c, &exe)? } else { c }
    };
    if !alone && !cg.real() {
        let mut keeper = Command::new(&exe);
        keeper.env_clear().envs(c.get_envs().filter_map(|(k, v)| Some((k, v?))));
        keeper.args(["inside", "--keeps"]).arg(&group.0).arg("--").arg(c.get_program()).args(c.get_args());
        c = keeper;
    }
    let handed_in: Vec<RawFd> = proxied
        .iter()
        .map(|(_, theirs)| theirs.as_raw_fd())
        .filter(|_| !alone)
        .chain(numbers.into_iter().filter(|_| !means.network))
        .collect();
    // SAFETY: fcntl is async-signal-safe. The sandbox's first program has to find these files open.
    unsafe {
        c.pre_exec(move || match handed_in.iter().all(|file| libc::fcntl(*file, libc::F_SETFD, 0) == 0) {
            true => Ok(()),
            false => Err(std::io::Error::last_os_error()),
        });
    }
    within(&mut c, &group)?;
    if means.gently && !alone {
        c.process_group(0);
    }
    if let Some(log) = means.log {
        let open = || fs::OpenOptions::new().create(true).append(true).open(log).map_err(during(log.display()));
        c.stdin(Stdio::null()).stdout(open()?).stderr(open()?);
    }
    if ends.is_some() {
        let names_it = terminal.as_ref().map(tty::Terminal::stdio).transpose().map_err(during("a terminal"))?;
        let names_it = names_it.map_or(Stdio::null(), |[one, ..]| one);
        c.stdin(Stdio::null()).stdout(names_it).stderr(Stdio::piped());
    } else if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
    }
    let hands_out = match (&ends, means.network) {
        (Some(_), true) => Some(parting::hands_out(&ask)?),
        _ => None,
    };
    let kill = fs::OpenOptions::new().write(true).open(group.0.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
    let told = if means.gently { std::io::pipe().ok() } else { None };
    let free = |place: &&AtomicI32, fd: RawFd| place.compare_exchange(-1, fd, Ordering::Relaxed, Ordering::Relaxed).is_ok();
    let told = told.filter(|(_, tell)| free(&&TOLD, tell.as_raw_fd()));
    let place = match told {
        Some(_) => None,
        None => {
            let place = KILL.iter().find(|place| free(place, kill.as_raw_fd()));
            Some(place.ok_or("more sandboxes at once than this program keeps count of")?)
        }
    };
    let (proxy, theirs) = proxied.unzip();
    let [over_disk, over_time, hides] = [const { AtomicBool::new(false) }; 3];
    let (ended, parted) = (AtomicBool::new(false), AtomicBool::new(false));
    let (woken, mut wake) = match (alone || means.asked.is_some()).then(std::io::pipe).and_then(Result::ok) {
        Some((woken, wake)) => (Some(woken), Some(wake)),
        None => (None, None),
    };
    let over = calls::Over { set: &ended, woken: woken.as_ref().map(|woken| woken.as_raw_fd()) };
    let started = std::sync::atomic::AtomicU32::new(0);
    let handed = std::sync::atomic::AtomicUsize::new(0);
    let status = std::thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let (in_time, late) = std::sync::mpsc::channel::<()>();
        let (unwatched, watched) = std::sync::mpsc::channel::<()>();
        if !cgroup::real(&group.0) {
            let group = &group;
            scope.spawn(move || Stand::watch(&group.0, &watched));
        }
        if let Some(asked) = means.asked {
            let (ask, over) = (&ask, &over);
            scope.spawn(move || {
                if let Err(e) = answer(ask, asked, over) {
                    eprintln!("nothing in the sandbox can ask this side a question: {e}");
                }
            });
        }
        if let (Some(tried), Some(allow)) = (means.tried, means.allow) {
            let (ended, handed) = (&ended, &handed);
            scope.spawn(move || {
                while let Some(places) = allow.tried(Duration::from_secs(1)) {
                    for place in places {
                        if ended.load(Ordering::Relaxed) || handed.fetch_add(1, Ordering::Relaxed) >= 32 {
                            handed.fetch_sub(1, Ordering::Relaxed);
                            continue;
                        }
                        let one = move || {
                            tried(&place, &|| !ended.load(Ordering::Relaxed));
                            handed.fetch_sub(1, Ordering::Relaxed);
                        };
                        if std::thread::Builder::new().spawn_scoped(scope, one).is_err() {
                            handed.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                }
            });
        }
        if let Some((hears, _)) = &told {
            let stops = Stops { hears, group: &group, keep, started: &started, parted: &parted };
            scope.spawn(move || stops.pass_on());
        }
        if let Some(seconds) = means.seconds {
            let (group, started, over_time, parted, ended) = (&group, &started, &over_time, &parted, &ended);
            scope.spawn(move || {
                let runs_on = |most: Duration| {
                    let began = Instant::now();
                    while !parted.load(Ordering::Relaxed) && began.elapsed() < most {
                        let look = Duration::from_millis(50).min(most - began.elapsed().min(most));
                        if late.recv_timeout(look) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                            return false;
                        }
                    }
                    !parted.load(Ordering::Relaxed)
                };
                let whole = late.recv_timeout(Duration::from_secs(seconds));
                if whole != Err(std::sync::mpsc::RecvTimeoutError::Timeout) || parted.load(Ordering::Relaxed) {
                    return;
                }
                over_time.store(true, Ordering::Relaxed);
                let over = || parted.load(Ordering::Relaxed) || ended.load(Ordering::Relaxed);
                for (signal, has) in [(libc::SIGTERM, TO_END), (libc::SIGKILL, TO_KILL)] {
                    let has = if tell(group, started, signal, &over) { has } else { TO_KILL };
                    if over() || !runs_on(has) {
                        return;
                    }
                }
                let _ = group.put("cgroup.kill", "1");
            });
        }
        if let Some(mb) = means.disk_mb {
            let mut folders = vec![
                keep.join("files"),
                home.clone(),
                tmp.clone(),
                keep.join("log"),
                keep.join("caches"),
                keep.join("system/top"),
            ];
            folders.extend(means.said.map(Path::to_path_buf));
            let called = [keep.join("called")];
            let mut before = takes(&called).0;
            let (group, over, hides) = (&group, &over_disk, &hides);
            scope.spawn(move || {
                let (mut pause, mut unread) = (Duration::from_millis(250), 0);
                while wait.recv_timeout(pause) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    let began = Instant::now();
                    let said = takes(&called).0;
                    before = before.min(said);
                    let (bytes, whole) = takes(&folders);
                    let most = mb.max(means.more_disk.map_or(0, |more| more.load(Ordering::Relaxed)));
                    unread = if whole { 0 } else { unread + 1 };
                    let too_much = bytes + said - before > most << 20;
                    if too_much || unread == UNREAD_MOST {
                        hides.store(!too_much, Ordering::Relaxed);
                        over.store(true, Ordering::Relaxed);
                        let _ = group.put("cgroup.kill", "1");
                        return;
                    }
                    let rest = if whole { began.elapsed() * 20 } else { Duration::ZERO };
                    pause = rest.max(Duration::from_millis(250));
                }
            });
        }
        if answering.is_some() {
            calls::adopts();
        }
        let begun = c.spawn();
        if begun.is_err() && answering.is_some() {
            calls::releases();
        }
        let status = begun.and_then(|mut child| {
            let (mut warded, mut holds_warden) = (false, 0);
            if let Some((ours, theirs)) = answering {
                drop(theirs);
                let (command, warden) = landlock::told(&ours).unwrap_or((child.id(), 0));
                started.store(command, Ordering::Relaxed);
                holds.warden = warden;
                holds_warden = warden;
                let stands = !cgroup::real(&group.0);
                warded = stands && warden > 0;
                if stands {
                    Stand::warded(&group.0, warden);
                    Stand::began(&group.0, command);
                }
                let takes_in = stands;
                landlock::noted(&ours);
                let first = child.id();
                match proxy::take(&ours) {
                    Ok(listener) => {
                        let (held, over) = (holds, &over);
                        scope.spawn(move || {
                            calls::answer(&listener, &held, over, first);
                            if !takes_in {
                                calls::releases();
                            }
                        });
                    }
                    Err(_) if takes_in => {
                        let (held, over) = (holds, &over);
                        scope.spawn(move || calls::minds(&held, over, first));
                    }
                    Err(_) => calls::releases(),
                }
            }
            drop(theirs);
            if !alone && !cg.real() {
                if let Err(e) = Stand::kept(&group.0, child.id()) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                warded = true;
            }
            if stopped() {
                let _ = group.put("cgroup.kill", "1");
            }
            if let (Some(there), Some(ends)) = (hands_out, &ends) {
                there.gives(ends, child.id());
            }
            drop(ends);
            let goes_on = |code: i32, terminal: Option<tty::Terminal>| {
                parted.store(true, Ordering::Relaxed);
                drop(terminal);
                if let Some(told) = means.parted {
                    told(if over_time.load(Ordering::Relaxed) { cgroup::OVER_TIME } else { code });
                }
            };
            let first = match &terminal {
                Some(terminal) => terminal.pass(child.id(), Some(&outside)),
                None => outside.first_end(child.id()),
            };
            if let Some(code) = first {
                goes_on(code, terminal.take());
            }
            let ended = child.wait();
            if let (true, Ok(status)) = (alone && outside.others(), &ended) {
                if holds_warden == 0 {
                    let of_the_command = started.load(Ordering::Relaxed);
                    parting::ends_the_session(of_the_command, &|| cgroup::processes(&group.0).unwrap_or_default());
                }
                goes_on(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)), terminal.take());
                outside.wait();
            }
            if warded && ended.as_ref().is_ok_and(|ended| ended.code().is_none()) {
                Stand::unwarded(&group.0);
            }
            if let Some(mut said) = child.stderr.take() {
                // SAFETY: changes how one open file is read: what is there, since a program that is left may hold it open.
                unsafe { libc::fcntl(said.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
                let mut text = vec![];
                let _ = said.read_to_end(&mut text);
                let _ = std::io::Write::write_all(&mut std::io::stderr(), &text);
            }
            ended
        });
        let _ = unwatched.send(());
        drop(terminal);
        let _ = done.send(());
        let _ = in_time.send(());
        ended.store(true, Ordering::Relaxed);
        if let Some(allow) = means.allow {
            allow.over();
        }
        drop(wake.take());
        if let Some((_, tell)) = &told {
            use std::io::Write;
            let mut tell: &std::io::PipeWriter = tell;
            let _ = tell.write_all(b"e");
        }
        status
    });
    match place {
        Some(place) => place.store(-1, Ordering::Relaxed),
        None => TOLD.store(-1, Ordering::Relaxed),
    }
    drop(told);
    drop(noted);
    for beside in
        ["work/work", "home-work/work", "system/work/work"].map(|beside| keep.join(beside)).into_iter().chain(of_caches)
    {
        let _ = fs::set_permissions(beside, fs::Permissions::from_mode(0o700));
    }
    let status = status.map_err(|e| format!("{}: {e}", if alone { "starting the command" } else { "bwrap" }))?;
    let (allowed, refused) = proxy.map(proxy::Proxy::end).unwrap_or_default();
    let stayed = Stayed {
        code: status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        over_memory: group.count("memory.events", "oom_kill ") > 0,
        over_processes: group.count("pids.events", "max ") > 0,
        over_disk: over_disk.load(Ordering::Relaxed),
        hides: hides.load(Ordering::Relaxed),
        over_time: over_time.load(Ordering::Relaxed),
        allowed,
        refused,
        told: secure.as_ref().map(|secure| secure.told()).unwrap_or_default(),
        counted: secure.map(|secure| secure.counted()).unwrap_or_default(),
        cpu_ms: group.count("cpu.stat", "usage_usec ") / 1000,
        memory_mb: group.get("memory.peak").trim().parse::<u64>().ok().map(|bytes| bytes >> 20),
    };
    if means.passing {
        group.let_go();
    }
    Ok(stayed)
}

/// This program's own input and outputs, as files beside the three places, where no program that is started has them.
fn own_ends() -> std::io::Result<[OwnedFd; 3]> {
    let beside = |end: RawFd| {
        // SAFETY: a call on a number. What it hands back is a file the kernel has just opened, or -1.
        let file = unsafe { libc::fcntl(end, libc::F_DUPFD_CLOEXEC, 3) };
        // SAFETY: that file, which is owned by nobody yet.
        (file >= 0).then(|| unsafe { OwnedFd::from_raw_fd(file) }).ok_or_else(std::io::Error::last_os_error)
    };
    Ok([beside(0)?, beside(1)?, beside(2)?])
}

/// What these files and folders take on disk, in bytes: none where a folder can't be read.
pub fn held(paths: &[PathBuf]) -> Option<u64> {
    let (bytes, whole) = takes(paths);
    whole.then_some(bytes)
}

/// The same as far as it can be read, and whether that was all.
pub fn takes(paths: &[PathBuf]) -> (u64, bool) {
    let (mut bytes, mut seen, mut left) = (0, std::collections::HashSet::new(), paths.to_vec());
    let mut whole = true;
    while let Some(path) = left.pop() {
        let Ok(found) = path.symlink_metadata() else { continue };
        if !found.is_dir() && found.nlink() > 1 && !seen.insert((found.dev(), found.ino())) {
            continue;
        }
        bytes += found.blocks() * 512;
        if found.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => left.extend(entries.flatten().map(|e| e.path())),
                Err(e) => whole &= e.kind() != std::io::ErrorKind::PermissionDenied,
            }
        }
    }
    (bytes, whole)
}

/// Lets this process have more files open than a shell gives it, once, and says what it was given: a fleet holds a
/// few for every copy, and a copy's proxy two for every connection.
fn more_files() -> libc::rlimit {
    static GIVEN: OnceLock<libc::rlimit> = OnceLock::new();
    *GIVEN.get_or_init(|| {
        let mut given = libc::rlimit { rlim_cur: 1024, rlim_max: 1024 };
        // SAFETY: both calls read or write one struct that lives here.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut given) == 0 {
                let more = libc::rlimit { rlim_cur: given.rlim_max.min(65536).max(given.rlim_cur), ..given };
                libc::setrlimit(libc::RLIMIT_NOFILE, &raw const more);
            }
        }
        given
    })
}

/// Makes the command start in the cgroup, so that nothing it does is outside the limits.
fn within(c: &mut Command, group: &Cgroup) -> Result<(), String> {
    let procs = std::ffi::CString::new(group.0.join("cgroup.procs").to_string_lossy().as_bytes())
        .map_err(during(group.0.display()))?;
    let files = more_files();
    // SAFETY: only async-signal-safe calls between fork and exec. "0" means the calling process.
    unsafe {
        c.pre_exec(move || {
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd < 0 || libc::write(fd, c"0".as_ptr().cast(), 1) != 1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(fd);
            libc::setrlimit(libc::RLIMIT_NOFILE, &raw const files);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    Ok(())
}

/// Whether it ended well, what it wrote and what it complained of, and whether it had to be stopped for taking too
/// long.
fn watch(mut c: Command, group: &Cgroup, limits: &Limits) -> Result<(bool, String, String, bool), String> {
    keep_files_back();
    within(&mut c, group)?;
    let mut child =
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("bwrap: {e}"))?;
    let (mut out, mut err) = (child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
    let read = |r: &mut dyn Read| {
        let mut b = vec![];
        let _ = r.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    };
    std::thread::scope(|s| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let late = s.spawn(move || {
            let late = wait.recv_timeout(Duration::from_secs(limits.seconds)).is_err();
            if late {
                let _ = group.put("cgroup.kill", "1");
            }
            late
        });
        let e = s.spawn(move || read(&mut err));
        let o = read(&mut out);
        let ok = child.wait().is_ok_and(|s| s.success());
        let _ = done.send(());
        let late = late.join().unwrap_or(false);
        let e = e.join().unwrap_or_default();
        Ok(if late {
            (false, String::new(), format!("not finished after {} s", limits.seconds), true)
        } else {
            (ok, o, e, false)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command's end waits for this thread, so every command of a box that may ask would take that much longer.
    #[test]
    fn whoever_waits_for_questions_is_let_go_at_once_when_the_sandbox_is_over() {
        let folder = std::env::temp_dir().join(format!("cardboard-asked-{}", std::process::id()));
        let let_go = (0..8).map(|_| {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let (set, (woken, wake)) = (AtomicBool::new(false), std::io::pipe().unwrap());
            let over = calls::Over { set: &set, woken: Some(woken.as_raw_fd()) };
            std::thread::scope(|scope| {
                let waits = scope.spawn(|| answer(&folder, &|_, _| (0, String::new()), &over));
                while !folder.join("s").exists() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(Duration::from_millis(5));
                let began = Instant::now();
                drop(wake);
                waits.join().unwrap().unwrap();
                began.elapsed()
            })
        });
        let soonest = let_go.min().unwrap();
        assert!(soonest < Duration::from_millis(100), "the soonest of eight ends took {soonest:?}");
        let _ = fs::remove_dir_all(&folder);
    }
}

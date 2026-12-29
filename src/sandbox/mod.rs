//! One throwaway sandbox: bubblewrap for files, network and processes, a cgroup for limits and usage.

mod bwrap;
mod calls;
mod cgroup;
pub mod direct;
mod filter;
pub mod inside;
mod join;
pub mod landlock;
pub mod places;
pub mod proxy;
pub mod secret;
pub mod tty;

pub use bwrap::{Root, check, find, maker, starts_anywhere};
pub use cgroup::{Bound, CGROUP, Cgroups, NO_LIMIT, Stand, bound, free_mb, raise, sleep, wake, words};
pub use join::{Joined, forward, join};
pub use proxy::{Allow, Listed};

use bwrap::bwrap;
use cgroup::Cgroup;
use inside::{Plan, Told, ms};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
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
    /// A system of the sandbox's own at `/`, which takes writes: a box's. In place of a root and of the host's.
    pub system: Option<&'a System>,
    /// Where the layers and what is written over them are shown, and where a command starts: `/work`, or the path
    /// the folder has on this machine, so that a path which is kept out here means the same file in the sandbox.
    pub work: &'a Path,
    /// Where a command starts, when that is not where the work is shown: the folder an image means its command to
    /// start in. It is made in the sandbox's system where the image does not have it.
    pub start: Option<&'a Path>,
    /// What the home folder lies over, from the bottom up: what was sealed of it before. Without any, the home
    /// folder is `keep/home` itself.
    pub home: &'a [PathBuf],
    /// Held by Landlock and the filter alone, in no namespace of its own: for a machine that forbids them. Nothing
    /// is mounted then. The work is a folder of this machine at its own path, the system is this machine's, and
    /// of the rest of a place only its tools, its variables and where a command starts are used.
    pub alone: bool,
}

/// A system that is a sandbox's own: layers that are only read, with a folder on top that takes what is written to
/// `/`, so that what a command installs is kept and no layer is changed.
pub struct System {
    /// From the bottom up. Each is the top of a Linux, or what a command wrote over one.
    pub layers: Vec<PathBuf>,
    pub top: PathBuf,
    /// The folder an overlay needs beside its top, on the same file system.
    pub work: PathBuf,
    /// The command is root in the sandbox: id 0 in a user namespace that holds this one user. It may write to every
    /// file of the system, since all of them are this user's out here, and the calls by which a package manager
    /// gives files to other users or becomes one are answered as done.
    pub as_root: bool,
}

/// Runs a build script in /work with a network. What it writes goes to `out`/files. With `keep` its downloads stay for
/// later builds; without, it only sees what is there, so a pull request can't change what the next one gets.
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
        // Otherwise every run compiles what it imports, and throws it away.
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

/// One run of a plan in a sandbox of its own. The plan is handed over as a file in `scratch`, which is gone afterwards.
pub fn run(
    cg: &Cgroups,
    place: &Place,
    scenario: &Path,
    plan: &Plan,
    limits: &Limits,
    scratch: &Path,
) -> Result<Run, String> {
    let t = Instant::now();
    let exe = std::env::current_exe().map_err(during("finding this program"))?;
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
    // When a service or the driver could not start, the runner inside says so itself.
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

/// Starts a sandbox that does nothing, to see whether one starts on this machine. With a folder, an overlay that
/// writes into it is mounted too, as for a copy, and is written to in the ways a copy writes: a new file, a changed
/// one, and a deleted one, which an overlay has to note in the folder.
pub fn probe(keep: Option<&Path>) -> Result<(), String> {
    let work = Path::new(places::WORK);
    let nothing =
        Place { layers: &[], tools: &[], env: &[], root: None, system: None, work, start: None, home: &[], alone: false };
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
    /// The hosts and ports it asked for that were not on its list, each once.
    pub refused: Vec<String>,
    /// What became of the values it was to use and not to hold: which went into how many requests to which host.
    pub told: Vec<String>,
    /// The hosts and ports it asked for that were on its list, each once. That one is here says that the asking
    /// was let through, not that the host answered.
    pub allowed: Vec<String>,
    /// What `told` says, as numbers and names.
    pub counted: secret::Counted,
    /// The processor time that everything in it used, in thousandths of a second.
    pub cpu_ms: u64,
    /// The most memory it held at one time, in megabytes, where the kernel says.
    pub memory_mb: Option<u64>,
}

/// Where a "1" ends each sandbox that stays, for the signal handler. A fleet has many at once. -1 is a free place.
static KILL: [AtomicI32; 4096] = [const { AtomicI32::new(-1) }; 4096];
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Where a stop is told to the one sandbox of this process that passes it on to its command before it is ended, and
/// the signal that came first. -1 and 0 when there is none.
static TOLD: AtomicI32 = AtomicI32::new(-1);
static STOPPED_BY: AtomicI32 = AtomicI32::new(0);

/// How long a command has to end by itself once a stop was passed on to it, in thousandths of a second. It is what
/// `docker stop` gives.
pub const TO_END: libc::c_int = 10_000;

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
    /// A way out to the network. Its ports stay its own either way.
    pub network: bool,
    /// A way out to these hosts alone, through a proxy on this side of the sandbox. Not together with `network`.
    /// Whoever holds the list may add to it while the command runs.
    pub allow: Option<&'a Listed>,
    /// A file that takes what the command writes, in place of this process's own output. It then has no input.
    pub log: Option<&'a Path>,
    /// Values the command is to use and not to hold: it is given a stand-in for each, and the value is put in on
    /// the way to the hosts it is for. They need the list of hosts, which names those hosts too.
    pub secrets: Option<&'a secret::Secrets>,
    /// The requests the command may make to the hosts that are named with them. To such a host nothing else goes.
    pub rules: Option<&'a secret::Rules>,
    /// Who answers when a program in the sandbox asks this side a question, as `cardboard ask` does. Without one,
    /// a program that asks is told that nobody is there.
    pub asked: Option<&'a Asked<'a>>,
    /// Who is told of a host that a program in the sandbox tried to reach and was refused, where it can ask for
    /// more. It is told in a thread of its own, and may wait there for as long as the sandbox runs, and no
    /// longer.
    pub tried: Option<&'a Tried<'a>>,
    /// A stop that is sent to this program (Ctrl-C, `kill`, a terminal that goes) is passed on to the command, which
    /// then has ten seconds to end by itself. After that, or at a second stop, everything in the sandbox is ended.
    /// Without this a stop ends everything at once. One sandbox of a process at a time is stopped this way; a
    /// second one meanwhile is ended at once.
    pub gently: bool,
    /// Who is told of each request to a host whose requests are read: a host a value is for, or one under rules.
    pub each: Option<&'a std::sync::Arc<secret::Each>>,
}

/// Answers a question from inside a sandbox: given its words, an exit code and what to say. It can ask whether
/// anyone still waits for the answer, and leave off when not: the program that asked has gone, or the sandbox has
/// ended.
pub type Asked<'a> = dyn Fn(&[String], &dyn Fn() -> bool) -> (i32, String) + Sync + 'a;

/// Told of a place a program in a sandbox tried to reach and was refused: a name, or a host and its port. It can
/// ask whether the sandbox still runs.
pub type Tried<'a> = dyn Fn(&str, &dyn Fn() -> bool) + Sync + 'a;

/// Where a sandbox that stays finds the socket for its questions, and the program that asks them.
pub const ASK: &str = "/run/ask/s";

/// Waits for questions from the sandbox on a socket in the folder `ask`, and answers each with `asked`, one at a
/// time, until `over` is set. A question is its words with a zero byte between them. The answer is the exit code on
/// a line of its own and then the text.
fn answer(ask: &Path, asked: &Asked, over: &AtomicBool) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    // A socket's path may be 107 bytes long and a copy's folder is often longer. Named through the open folder, it
    // is short wherever the folder lies.
    let folder = fs::File::open(ask).map_err(during(ask.display()))?;
    let listener = UnixListener::bind(format!("/proc/self/fd/{}/s", folder.as_raw_fd())).map_err(during("a socket"))?;
    listener.set_nonblocking(true).map_err(during("a socket"))?;
    while !over.load(Ordering::Relaxed) {
        let mut wait = [libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        // SAFETY: one entry, as said. It looks up again five times a second to see whether the sandbox has ended.
        if unsafe { libc::poll(wait.as_mut_ptr(), 1, 200) } <= 0 {
            continue;
        }
        let Ok((asker, _)) = listener.accept() else { continue };
        let _ = asker.set_nonblocking(false);
        let _ = asker.set_read_timeout(Some(Duration::from_secs(5)));
        // No more of a question is read than a command line holds.
        let mut words = vec![];
        if (&asker).take(64 << 10).read_to_end(&mut words).is_err() {
            continue;
        }
        let words: Vec<String> =
            words.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        // The program has said all it has to say and holds its end open for the answer. Once it lets go of that,
        // by its own choice or because it was ended, nobody waits.
        let waits = || {
            let mut end = [libc::pollfd { fd: asker.as_raw_fd(), events: 0, revents: 0 }];
            // SAFETY: one entry, as said, and no waiting.
            unsafe { libc::poll(end.as_mut_ptr(), 1, 0) };
            !over.load(Ordering::Relaxed) && end[0].revents & (libc::POLLHUP | libc::POLLERR) == 0
        };
        let (code, text) = asked(&words, &waits);
        let _ = (&asker).write_all(format!("{code}\n{text}").as_bytes());
    }
    Ok(())
}

/// The address at which a sandbox with a network finds a resolver: pasta passes questions on to this machine's.
const RESOLVER: &str = "169.254.1.1";

/// Puts pasta in front of a sandbox. It gives the sandbox an interface that leads out, through sockets that pasta opens
/// on this machine, and nothing that leads in: not from outside, and not to or from this machine's own localhost.
fn pasta(inner: &Command) -> Result<Command, String> {
    let found = Command::new("pasta").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !found.is_ok_and(|s| s.success()) {
        return Err("--network needs pasta, which gives a box a way out and leaves its ports its own: install passt".into());
    }
    let mut c = Command::new("pasta");
    c.env_clear().envs(inner.get_envs().filter_map(|(k, v)| Some((k, v?))));
    c.args(["--quiet", "--config-net", "--no-map-gw", "--dns-forward", RESOLVER]);
    c.args(["-t", "none", "-u", "none", "-T", "none", "-U", "none", "--"]);
    c.arg(inner.get_program()).args(inner.get_args());
    Ok(c)
}

/// A sandbox that lasts as long as its command and keeps what it writes: /work is the layers with `keep/files` on top,
/// and the home folder is `keep/home`. The command has this process's input and output. While it lasts, `keep/cgroup`
/// says where its cgroup is, for `sleep` and `wake`.
pub fn stay(cg: &Cgroups, place: &Place, keep: &Path, means: &Means, command: &[String]) -> Result<Stayed, String> {
    let (limits, cpus) = (means.limits, means.cpus);
    // A copy that holds more than it may already runs nothing, however short the command: the first look of the
    // one that watches comes too late for that. /tmp is left out, since it starts empty every time.
    if let Some(mb) = means.disk_mb
        && held(&[keep.join("files"), keep.join("home"), keep.join("log")]).is_none_or(|bytes| bytes > mb << 20)
    {
        return Ok(Stayed { code: 137, over_disk: true, ..Stayed::default() });
    }
    // Before anything else is opened: what watches the terminal must hold nothing but the terminal.
    let terminal = if means.log.is_none() { tty::Terminal::open() } else { None };
    let exe = std::env::current_exe().map_err(during("finding this program"))?;
    // The folder through which the command can ask this side a question. It starts empty every time.
    let ask = keep.join("ask");
    let _ = fs::remove_dir_all(&ask);
    fs::create_dir_all(&ask).map_err(during(ask.display()))?;
    let group = cg.child(limits)?;
    if let Some(n) = cpus {
        group.put("cpu.max", &format!("{} 100000", (n * 100_000.0) as u64))?;
    }
    // From here on a stop is this program's to act on. It is written down next that a command runs here, and a stop
    // that ended this program where it stood would leave that standing. Until the sandbox is there a stop is only
    // kept, and the sandbox is ended once it is.
    let handler = end as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only writes one byte to each file.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(signal, handler);
        }
    }
    // Where the sandbox is, for whoever asks while it runs, and which cgroup that is, should the name be given
    // to another later. Both go when this function is left, however it is left.
    struct Noted(PathBuf, PathBuf);
    impl Drop for Noted {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_file(&self.1);
        }
    }
    let note = keep.join("cgroup");
    let noted = Noted(note.clone(), keep.join("cgroup.is"));
    let which = fs::metadata(&group.0).map(|is| is.ino()).map_err(during(group.0.display()))?;
    fs::write(&noted.1, which.to_string()).map_err(during(noted.1.display()))?;
    fs::write(&note, group.0.as_os_str().as_bytes()).map_err(during(note.display()))?;
    // /tmp on disk: kept in memory it would count against the limit. It starts empty every time.
    let (home, tmp) = (keep.join("home"), keep.join("tmp"));
    let _ = fs::remove_dir_all(&tmp);
    for d in [&home, &tmp] {
        fs::create_dir_all(d).map_err(during(d.display()))?;
    }
    // With a list of hosts, the copy's programs are told of a proxy, and this side of a socket waits for the sandbox to
    // hand over the socket that listens there. What the caller set with --env comes later and so has the last word.
    // Values that stay on this side: an authority for this one command, which the copy is told to trust.
    let (no_secrets, no_rules) = (secret::Secrets::default(), secret::Rules::default());
    let (secrets, rules) = (means.secrets.unwrap_or(&no_secrets), means.rules.unwrap_or(&no_rules));
    let secure = match (secrets.is_empty() && rules.is_empty(), means.allow) {
        // A box that may ask may come to ask for a request, which is read on its way: the authority is made now and
        // the box told to trust it, where this machine has what that takes. Nothing is read until a rule names a host.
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
            // For the programs that know of no proxy. Without it, those that do are still served.
            let agent = direct::start(&exe).ok();
            Some((proxy::serve(ours, allow, &keep.join("asked"), agent, &group.0, secure.clone())?, theirs))
        }
        None => None,
    };
    let mut env = vec![];
    // A program on a terminal asks what kind it is.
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
        // Node asks the variables above only when told to.
        env.push(("NODE_USE_ENV_PROXY".to_string(), "1".to_string()));
    }
    if secure.is_some() {
        // Each program asks in its own variable which authorities to trust. All are told of the one list.
        for name in secret::ASKED_IN {
            env.push((name.to_string(), secret::LIST.to_string()));
        }
        env.extend(secrets.variables());
    }
    // apt gives its downloads to a user of its own and checks that it did, which a namespace of one user can't do.
    // Told to stay root, it works. Other package managers ask no such thing.
    let apt = keep.join("apt.conf");
    let as_root = place.system.is_some_and(|system| system.as_root);
    if as_root {
        fs::write(&apt, "APT::Sandbox::User \"root\";\n").map_err(during(apt.display()))?;
        env.push(("APT_CONFIG".to_string(), "/run/apt.conf".to_string()));
    }
    env.extend(place.env.iter().cloned());
    let place = &Place { env: &env, ..*place };
    let alone = place.alone;
    // In a sandbox that stands in no namespace, the calls that Landlock does not hold are answered here: the
    // command hands over the file they come through, by the one end of this, before it becomes the command.
    let answering = if alone { Some(UnixStream::pair().map_err(during("a socket for the command"))?) } else { None };
    let mut holds = landlock::held(place, &home, &tmp, &group.0);
    let mut c = if let Some((_, theirs)) = &answering {
        landlock::command(&exe, place, &home, &tmp, theirs, command)
    } else {
        let mut c = bwrap(place, false);
        if as_root {
            c.arg("--ro-bind").arg(&apt).arg("/run/apt.conf");
        }
        // A system of the sandbox's own keeps its /etc. The two files a sandbox needs its own of are laid over it from
        // out here, so that they are in no layer: the one that names this host, and the one that says where names are
        // asked, which the sandbox's first program writes.
        if let Some(system) = place.system {
            // What an earlier command with values or rules left where a system keeps its list of authorities: an empty
            // file, which this side laid its own list over. Left there, a command with neither would find its system's
            // list empty.
            for list in secret::LISTS {
                let left = system.top.join(list.trim_start_matches('/'));
                if left.symlink_metadata().is_ok_and(|is| is.is_file() && is.len() == 0) {
                    let _ = fs::remove_file(&left);
                }
            }
            // Every place where something is mounted is made real in the box's own top, which lies over every layer:
            // an image, or what the box's root wrote, may hold a link there, and a mount would follow it.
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
        // The system takes writes from root alone. For any other command it is closed once everything is in place:
        // /work, the home folder and /tmp are mounts of their own and stay open.
        let closed: &[&str] = if place.system.is_some() && !as_root { &["--remount-ro", "/"] } else { &[] };
        // What the sandbox's first program is told about whom it starts the command as.
        let who: &[&str] = match place.system {
            Some(system) if system.as_root => &["--as", "root"],
            Some(_) => &["--as", "system"],
            None => &[],
        };
        // The home folder: what was sealed of it before, with `keep/home` on top, or that folder alone.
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
        // Where the work is shown is a place something is mounted at, and is made real as the others are: in the home
        // folder or in /tmp when it lies in one of them, which are folders of this machine's that are mounted there, and
        // else in the top of the box's system.
        // The folder a command starts in is made the same way, so that it is there and no link leads out of it.
        for folder in [Some(place.work), place.start].into_iter().flatten() {
            let below = |own: &str| folder.strip_prefix(own).ok();
            match (below("/home/user"), below("/tmp"), place.system) {
                (Some(rest), _, _) => places::real(&home, rest, true)?,
                (_, Some(rest), _) => places::real(&tmp, rest, true)?,
                (_, _, Some(system)) => places::real(&system.top, folder, true)?,
                _ => {}
            }
        }
        // After the home folder and /tmp, for the same reason: mounted before them, it would lie under them.
        for l in place.layers {
            c.arg("--overlay-src").arg(l);
        }
        // With nothing under it, the work is the folder itself: an overlay needs something to lie on.
        match place.layers.is_empty() {
            true => c.arg("--bind").arg(keep.join("files")).arg(place.work),
            false => c.arg("--overlay").arg(keep.join("files")).arg(keep.join("work")).arg(place.work),
        };
        c.arg("--ro-bind").arg(&exe).arg("/run/inside").arg("--chdir").arg(place.start.unwrap_or(place.work));
        // The same program under the names a command in the sandbox knows it by, and the folder its questions go
        // through.
        c.arg("--ro-bind").arg(&exe).arg("/run/bin/verdict").arg("--ro-bind").arg(&exe).arg("/run/bin/cardboard");
        c.arg("--bind").arg(&ask).arg("/run/ask");
        if let Some((_, theirs)) = &proxied {
            let theirs = theirs.as_raw_fd();
            for &f in place.of_the_host(&["/etc/pki", "/etc/ca-certificates"]) {
                c.args(["--ro-bind-try", f, f]);
            }
            if secure.is_some() {
                // The list under a name of its own, and in place of the system's list wherever the copy's system keeps
                // one, for the programs that ask no variable.
                c.arg("--ro-bind").arg(&authorities).arg(secret::LIST);
                // Where the system keeps such a list as a file that no link leads to: in a box's system, in the highest
                // layer that has anything at that path; else under a root, or on this machine.
                let outside = place.root.map_or(Path::new("/"), |root| root.path());
                let kept = |list: &str| match place.system {
                    Some(system) => {
                        let has = |layer: &&PathBuf| layer.join(list.trim_start_matches('/')).symlink_metadata().is_ok();
                        system.layers.iter().rev().find(has).is_some_and(|layer| places::plain_file(layer, list))
                    }
                    None => places::plain_file(outside, list),
                };
                for list in secret::LISTS {
                    // In a box the place is made real in its top first, as every place is that something is laid over.
                    if kept(list) {
                        if let Some(system) = place.system {
                            places::real(&system.top, list, false)?;
                        }
                        c.arg("--ro-bind").arg(&authorities).arg(list);
                    }
                }
            }
            c.args(closed).args(["--", "/run/inside", "inside"]).args(who).args(["--proxy", &theirs.to_string()]);
            // SAFETY: fcntl is async-signal-safe. The sandbox's first program has to find this socket open.
            unsafe {
                c.pre_exec(move || match libc::fcntl(theirs, libc::F_SETFD, 0) {
                    0 => Ok(()),
                    _ => Err(std::io::Error::last_os_error()),
                });
            }
        } else if means.network {
            // pasta makes this process root in a user namespace of its own, so the sandbox is told who its user really is.
            // SAFETY: these only read numbers and can't fail.
            let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
            c.arg("--share-net");
            // Root in a box stays root: it was said so where the system was laid out.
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
        if means.network { pasta(&c)? } else { c }
    };
    within(&mut c, &group)?;
    // A stop that a terminal sends goes to every program of this one's group, and what makes the sandbox would end
    // of it, and the sandbox with it, before the command was told anything. In a group of its own it is told
    // nothing by the terminal, and the command is told by this program.
    // A sandbox in no namespace starts a session of its own, which is a group of its own too.
    if means.gently && !alone {
        c.process_group(0);
    }
    // Ctrl-C and `kill` end the sandbox, not this program, which then tidies up as it would anyway.
    if let Some(log) = means.log {
        let open = || fs::OpenOptions::new().create(true).append(true).open(log).map_err(during(log.display()));
        c.stdin(Stdio::null()).stdout(open()?).stderr(open()?);
    }
    if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
    }
    let kill = fs::OpenOptions::new().write(true).open(group.0.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
    // A sandbox that is stopped gently is told of a stop through a pipe, and is not among those a stop ends at once.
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
    // A stop may have come while this sandbox was still being made ready. The handler found nothing in it to end then,
    // so it is ended here, once its first process is in the cgroup.
    let (proxy, theirs) = proxied.unzip();
    let over_disk = AtomicBool::new(false);
    let ended = AtomicBool::new(false);
    // For whoever answers or minds a sandbox in no namespace: its other end is let go of when the command is over.
    let (woken, mut wake) = match alone.then(std::io::pipe).and_then(Result::ok) {
        Some((woken, wake)) => (Some(woken), Some(wake)),
        None => (None, None),
    };
    let over = calls::Over { set: &ended, woken: woken.as_ref().map(|woken| woken.as_raw_fd()) };
    // The process of the command itself, where that is the one that is started here.
    let started = std::sync::atomic::AtomicU32::new(0);
    // How many hosts that were tried are being told to whoever answers, each in a thread of its own.
    let handed = std::sync::atomic::AtomicUsize::new(0);
    let status = std::thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        if let Some(asked) = means.asked {
            let (ask, ended) = (&ask, &ended);
            scope.spawn(move || {
                if let Err(e) = answer(ask, asked, ended) {
                    eprintln!("nothing in the sandbox can ask this side a question: {e}");
                }
            });
        }
        // What was tried and refused is handed on, each in a thread of its own: whoever is told may wait there
        // for a person, for as long as the sandbox runs. No more of them at once than a command has such
        // askings and a few: a place that finds no room is in what the command was refused all the same.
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
            let (group, mut hears, ended, started) = (&group, hears, &ended, &started);
            scope.spawn(move || {
                let mut word = [0u8; 1];
                // One byte for a stop, and another one when the command has ended. A stop that comes as the command
                // ends finds nothing to pass on to, and nothing is looked for.
                if hears.read(&mut word).unwrap_or(0) != 1 || word[0] != b's' || ended.load(Ordering::Relaxed) {
                    return;
                }
                // The command is told what this program was told. Its process is found by its number out here.
                let signal = STOPPED_BY.load(Ordering::Relaxed);
                // SAFETY: a signal to a process of this user's own, by its number.
                // In a sandbox that stands in no namespace it is the process this program started.
                let command = match started.load(Ordering::Relaxed) {
                    0 => join::command_process(&group.0),
                    pid => Ok(pid),
                };
                let passed = command.is_ok_and(|pid| unsafe { libc::kill(pid as libc::pid_t, signal) } == 0);
                // Then it has a while to end by itself. A second stop, or the end of the while, ends everything.
                let mut wait = [libc::pollfd { fd: hears.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
                // SAFETY: one entry, as said.
                let came = passed && unsafe { libc::poll(wait.as_mut_ptr(), 1, TO_END) } > 0;
                if !(came && hears.read(&mut word).unwrap_or(0) == 1 && word[0] == b'e') {
                    let _ = group.put("cgroup.kill", "1");
                }
            });
        }
        if let Some(mb) = means.disk_mb {
            let mut folders = vec![keep.join("files"), home.clone(), tmp.clone(), keep.join("log")];
            folders.extend(means.said.map(Path::to_path_buf));
            let (group, over) = (&group, &over_disk);
            // Nothing in the kernel counts what an overlay's top folder holds for a user without root, so it is looked
            // at again and again from here. Looking takes longer the more was written, and never gets more than a
            // twentieth of the time.
            scope.spawn(move || {
                let mut pause = Duration::from_millis(250);
                while wait.recv_timeout(pause) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    let began = Instant::now();
                    // A folder that the copy closed to reading can't be counted, and is not a way around the limit.
                    // The limit is read after the count, which takes its time: a limit that was raised meanwhile is
                    // the one the count is held against.
                    let holds = held(&folders);
                    let most = mb.max(means.more_disk.map_or(0, |more| more.load(Ordering::Relaxed)));
                    if holds.is_none_or(|bytes| bytes > most << 20) {
                        over.store(true, Ordering::Relaxed);
                        let _ = group.put("cgroup.kill", "1");
                        return;
                    }
                    pause = (began.elapsed() * 20).max(Duration::from_millis(250));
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
            let mut warded = false;
            if let Some((ours, theirs)) = answering {
                drop(theirs);
                // What was started says who is who: the command, which is told of a stop, and the warden over
                // it, where there is one. One that could not get that far is the command itself.
                let (command, warden) = landlock::told(&ours).unwrap_or((child.id(), 0));
                started.store(command, Ordering::Relaxed);
                holds.warden = warden;
                let stands = !cgroup::real(&group.0);
                warded = stands && warden > 0;
                if stands {
                    Stand::warded(&group.0, warden);
                    // The session the command begins is its own number: for whoever finds this sandbox with
                    // nobody holding it.
                    Stand::began(&group.0, command);
                }
                // With no cgroup, what loses its parent stays this program's to take in until the last of the
                // sandbox's processes is ended, which is after this, when the group goes. A warden takes them
                // in first. Should it be ended before its work is done, they come here, and are found.
                let takes_in = stands;
                // Note is taken, and the command may go on.
                landlock::noted(&ours);
                // The process this program waits for is its own child, which nobody else lets go of.
                let first = child.id();
                // A command that could not be held says so and ends, and hands nothing over. Neither does one
                // whose calls are refused where they could be answered.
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
            // From here on only the sandbox holds the other end, so the proxy sees it go.
            drop(theirs);
            if stopped() {
                let _ = group.put("cgroup.kill", "1");
            }
            if let Some(terminal) = &terminal {
                terminal.pass(child.id());
            }
            let ended = child.wait();
            // A warden that was ended by a signal did not end by itself, which it does when its work is done. What
            // its command started is then found by who started whom, when the group goes.
            if warded && ended.as_ref().is_ok_and(|ended| ended.code().is_none()) {
                Stand::unwarded(&group.0);
            }
            ended
        });
        // The terminal is the user's again before anything more is said on it.
        drop(terminal);
        let _ = done.send(());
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
        // Before the pipe is closed: a stop that comes now finds nobody to tell.
        None => TOLD.store(-1, Ordering::Relaxed),
    }
    drop(told);
    drop(noted);
    // The kernel leaves this unreadable, which would stop anyone from deleting the folder.
    for beside in ["work/work", "home-work/work"] {
        let _ = fs::set_permissions(keep.join(beside), fs::Permissions::from_mode(0o700));
    }
    let status = status.map_err(|e| format!("{}: {e}", if alone { "starting the command" } else { "bwrap" }))?;
    let (allowed, refused) = proxy.map(proxy::Proxy::end).unwrap_or_default();
    Ok(Stayed {
        code: status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        over_memory: group.count("memory.events", "oom_kill ") > 0,
        over_processes: group.count("pids.events", "max ") > 0,
        over_disk: over_disk.load(Ordering::Relaxed),
        allowed,
        refused,
        told: secure.as_ref().map(|secure| secure.told()).unwrap_or_default(),
        counted: secure.map(|secure| secure.counted()).unwrap_or_default(),
        cpu_ms: group.count("cpu.stat", "usage_usec ") / 1000,
        memory_mb: group.get("memory.peak").trim().parse::<u64>().ok().map(|bytes| bytes >> 20),
    })
}

/// What these files and folders take on disk, in bytes. A file with several names counts once, and one that is gone by
/// the time it is looked at counts for nothing. `None` when a folder can't be looked into, so that nobody can say.
fn held(paths: &[PathBuf]) -> Option<u64> {
    let (mut bytes, mut seen, mut left) = (0, std::collections::HashSet::new(), paths.to_vec());
    while let Some(path) = left.pop() {
        let Ok(found) = path.symlink_metadata() else { continue };
        if !found.is_dir() && found.nlink() > 1 && !seen.insert((found.dev(), found.ino())) {
            continue;
        }
        bytes += found.blocks() * 512;
        if found.is_dir() {
            match fs::read_dir(&path) {
                Ok(entries) => left.extend(entries.flatten().map(|e| e.path())),
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return None,
                Err(_) => {}
            }
        }
    }
    Some(bytes)
}

/// Lets this process have more files open than a shell gives it, once, and says what it was given: a fleet holds a
/// few for every copy, and a copy's proxy two for every connection. What it starts gets the first number back.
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
            // Whatever stands between this program and the sandbox ends with this program, and the sandbox with it.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    Ok(())
}

/// Whether it ended well, what it wrote and what it complained of, and whether it had to be stopped for taking too long.
fn watch(mut c: Command, group: &Cgroup, limits: &Limits) -> Result<(bool, String, String, bool), String> {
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

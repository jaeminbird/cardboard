//! One throwaway sandbox: bubblewrap for files, network and processes, a cgroup for limits and usage.

mod bwrap;
mod calls;
mod cgroup;
pub mod direct;
mod filter;
pub mod inside;
mod join;
pub mod landlock;
pub mod opened;
pub mod parting;
pub mod places;
pub mod proxy;
mod scope;
pub mod secret;
mod stay;
pub mod tty;
pub mod vm;

pub use bwrap::{Root, check, find, maker, starts_anywhere};
pub use cgroup::{
    Bound, CGROUP, Cgroups, NO_LIMIT, OVER_TIME, Stand, bound, free_mb, raise, raise_a_machine, sleep, uses, wake, words,
};
pub use join::{Joined, NotJoined, forward, join};
pub use proxy::{Allow, Listed};
pub use stay::*;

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

/// The name this machine, or the sandbox this runs in, goes by.
fn own_name() -> String {
    let mut name = [0u8; 256];
    // SAFETY: a buffer of this function's own, with its length but for the zero that ends the name.
    let known = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } == 0;
    let name = name.split(|b| *b == 0).next().filter(|_| known).unwrap_or_default();
    String::from_utf8_lossy(name).to_ascii_lowercase()
}

/// Says why a command of a sandbox could not be started, and gives the exit code that a shell has for that.
fn not_started(program: &str, path: &std::ffi::OsStr, from: &Path, why: &std::io::Error) -> i32 {
    let (said, code) = why_not_started(program, path, from, why);
    eprintln!("{said}");
    code
}

/// The same as what to say and the code.
fn why_not_started(program: &str, path: &std::ffi::OsStr, from: &Path, why: &std::io::Error) -> (String, i32) {
    let at = if program.contains('/') { Some(from.join(program)) } else { bwrap::found_on(path, Path::new(program)) };
    let is = at.as_ref().and_then(|at| at.metadata().ok());
    let (there, folder) = (is.is_some(), is.as_ref().is_some_and(|is| is.is_dir()));
    let may_run = is.is_some_and(|is| is.permissions().mode() & 0o111 != 0);
    let (said, code) = match why.raw_os_error() {
        Some(libc::ENOENT) if !from.is_dir() => ("the folder it is to start in is not in this box", 127),
        Some(libc::ENOENT) if there => {
            ("what starts it, its loader or the program that its first line names, is not in this box", 127)
        }
        Some(libc::ENOENT) => ("there is no such program in this box", 127),
        Some(libc::EACCES) if folder => ("it is a folder", 126),
        Some(libc::EACCES) if may_run => ("this box may not run what lies there", 126),
        Some(libc::EACCES) => ("it is not a program that may be run: `chmod +x` makes a file one", 126),
        Some(libc::ENOEXEC) => ("it is no program for this machine, nor a script whose first line says what runs it", 126),
        _ => ("it could not be started", 126),
    };
    (format!("{program}: {said} ({why})"), code)
}

/// What a shell on a terminal shows before each line, so that one in a box is known for it.
fn prompt(name: &str) -> String {
    format!("{name}$ ")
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
    /// The parts of the virtual machine that it runs in, where it has a kernel of its own.
    pub vm: Option<&'a vm::parts::Parts>,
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
    /// A command that is not root may write to all of it, as an image's own command does.
    pub whole: bool,
    /// The folders that a command which is not root may write to where it may not write to all of it.
    pub open: Vec<opened::Opened>,
    /// The command may listen on the ports below 1024, as root may and as an image wants that names one.
    pub low_ports: bool,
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
        vm: None,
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

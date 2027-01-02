//! The cgroup this process may divide up, and one child of it per run: limits going in, usage coming out.

use super::{Limits, during};
use std::fs;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

mod stand;

use stand::{HEARS, STANDS, holds};
pub use stand::{IT_IS_OVER, Stand};

/// Set when systemd has started this program again in a cgroup it can divide up: the number of words it was first
/// started with.
const AGAIN: &str = "CARDBOARD_WORDS";
const WORD: &str = "CARDBOARD_WORD_";
static STARTED_AGAIN: AtomicBool = AtomicBool::new(false);

/// The words this program was started with, or what is said of one that is not text.
pub fn words() -> Result<Vec<String>, String> {
    let Some(count) = std::env::var(AGAIN).ok().and_then(|n| n.parse::<usize>().ok()) else {
        let text = |word: std::ffi::OsString| {
            word.into_string().map_err(|word| {
                format!("{word:?} is not text in UTF-8, which every word given to cardboard has to be; a script in the box may use it")
            })
        };
        return std::env::args_os().skip(1).map(text).collect();
    };
    let words = (0..count).map(|i| std::env::var(format!("{WORD}{i}")).unwrap_or_default()).collect();
    STARTED_AGAIN.store(true, Ordering::Relaxed);
    // SAFETY: this is the first thing the program does, before it has a second thread.
    unsafe {
        std::env::remove_var(AGAIN);
        for i in 0..count {
            std::env::remove_var(format!("{WORD}{i}"));
        }
    }
    Ok(words)
}

/// The cgroup this process has taken to divide up, once it has, and the number of the next child in it.
static TAKEN: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The cgroup this process may divide up.
pub struct Cgroups {
    root: PathBuf,
}

/// Where the kernel keeps its cgroups.
const KERNELS: &str = "/sys/fs/cgroup";

/// How a command ends that took longer than it may, whatever it ended with itself: as `timeout` has it.
pub const OVER_TIME: i32 = 124;

/// Whether a sandbox's group is a cgroup, and not a folder that stands in for one.
pub fn real(group: &Path) -> bool {
    group.starts_with(KERNELS)
}

/// The variable by which a sandbox in no namespace is given no cgroup where it could have one: `none`.
pub const CGROUP: &str = "CARDBOARD_CGROUP";

impl Cgroups {
    /// For a sandbox that stands in no namespace: a cgroup where one can be had, and a folder in `keep` to stand in
    /// for one where not.
    pub fn or_none(keep: &Path) -> Result<Cgroups, String> {
        if Cgroups::asked_for_none() {
            return Ok(Cgroups { root: keep.join("group") });
        }
        // SAFETY: getuid can't fail.
        let session = format!("/run/user/{}/systemd/private", unsafe { libc::getuid() });
        let asked = Path::new(&session).exists();
        match Cgroups::take() {
            Ok(taken) => Ok(taken),
            Err(_) if STARTED_AGAIN.load(Ordering::Relaxed) || !asked => Ok(Cgroups { root: keep.join("group") }),
            Err(_) => Cgroups::claim().or_else(|_| Ok(Cgroups { root: keep.join("group") })),
        }
    }

    /// For a box in namespaces: a cgroup, and a folder in `keep` to stand in for one where this machine has none to
    /// give, or where that was asked for.
    pub fn for_a_box(keep: &Path) -> Result<Cgroups, String> {
        let stands = || Cgroups { root: keep.join("group") };
        if Cgroups::asked_for_none() {
            return Ok(stands());
        }
        match Cgroups::take() {
            Ok(taken) => Ok(taken),
            Err(_) if !Cgroups::could_be_asked_for() => Ok(stands()),
            Err(_) => Cgroups::claim().map_err(|why| {
                format!("{why}. With {CGROUP}=none a box runs without a cgroup, and cardboard itself looks after its limits")
            }),
        }
    }

    /// Whether this user has a systemd that could be asked for a cgroup.
    fn could_be_asked_for() -> bool {
        let bus = || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some();
        let asks = |folder: PathBuf| folder.join("systemd-run").is_file();
        let has_one = || std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(asks));
        super::scope::there() || STARTED_AGAIN.load(Ordering::Relaxed) || bus() && has_one()
    }

    /// Whether this program is the one that `systemd-run` started for another, with the same words.
    pub fn started_again() -> bool {
        STARTED_AGAIN.load(Ordering::Relaxed)
    }

    pub fn asked_for_none() -> bool {
        std::env::var_os(CGROUP).is_some_and(|word| word == "none")
    }

    /// Whether the groups made of this are cgroups.
    pub fn real(&self) -> bool {
        real(&self.root)
    }

    /// The current cgroup if it can be divided, else a new one from the user's systemd. Where that can't be asked
    /// here, `systemd-run` asks it, which starts this program again.
    pub fn claim() -> Result<Cgroups, String> {
        Cgroups::take().or_else(|e| {
            if STARTED_AGAIN.load(Ordering::Relaxed) {
                return Err(format!("can't set limits: {e}"));
            }
            if super::scope::enter().is_ok()
                && let Ok(taken) = Cgroups::take()
            {
                return Ok(taken);
            }
            let exe = super::this_program()?;
            let mut c = Command::new("systemd-run");
            c.args(["--user", "--scope", "--quiet", "--property", "Delegate=yes", "--"]).arg(exe);
            let words: Vec<_> = std::env::args_os().skip(1).collect();
            c.env(AGAIN, words.len().to_string());
            c.envs(words.into_iter().enumerate().map(|(i, word)| (format!("{WORD}{i}"), word)));
            // SAFETY: getuid can't fail.
            let runtime = format!("/run/user/{}", unsafe { libc::getuid() });
            if std::env::var_os("XDG_RUNTIME_DIR").is_none() && Path::new(&runtime).exists() {
                c.env("XDG_RUNTIME_DIR", runtime);
            }
            Err(format!("systemd-run: {}. Memory and process limits need it", c.exec()))
        })
    }

    /// The current cgroup if it can be divided, and an error if not.
    pub fn here() -> Result<Cgroups, String> {
        Cgroups::take()
    }

    fn take() -> Result<Cgroups, String> {
        if let Some(root) = TAKEN.get() {
            return Ok(Cgroups { root: root.clone() });
        }
        let own = fs::read_to_string("/proc/self/cgroup").map_err(during("/proc/self/cgroup"))?;
        let own = own.lines().find_map(|l| l.strip_prefix("0::")).ok_or("needs cgroup v2")?;
        let root = Path::new("/sys/fs/cgroup").join(own.trim_start_matches('/'));
        let put = |p: PathBuf, v: &str| fs::write(&p, v).map_err(|e| format!("{}: {e}", p.display()));
        let own = root.join("tool");
        fs::create_dir(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        let ready =
            put(own.join("cgroup.procs"), "0").and_then(|()| put(root.join("cgroup.subtree_control"), "+memory +pids +cpu"));
        if let Err(e) = ready {
            let _ = put(root.join("cgroup.procs"), "0");
            let _ = fs::remove_dir(&own);
            return Err(e);
        }
        Ok(Cgroups { root: TAKEN.get_or_init(|| root).clone() })
    }

    pub(super) fn child(&self, l: &Limits) -> Result<Cgroup, String> {
        let dir = self.root.join(format!("run{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        if !self.real() {
            return Stand::up(&dir, l).map(|()| Cgroup(dir));
        }
        fs::create_dir(&dir).map_err(during(dir.display()))?;
        let c = Cgroup(dir);
        let most =
            l.memory_mb.checked_mul(1 << 20).ok_or(format!("{} MB is more than can be counted in bytes", l.memory_mb))?;
        c.put("memory.max", &most.to_string())?;
        let _ = c.put("memory.high", &(most - (most / 50).min(32 << 20)).to_string());
        let _ = c.put("memory.swap.max", "0");
        c.put("pids.max", &l.processes.to_string())?;
        Ok(c)
    }
}

/// Something a sandbox has a limit on that can be raised while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// The megabytes of memory it may hold.
    Memory,
    /// The processes it may have.
    Processes,
    /// The megabytes it may hold on disk.
    Disk,
    /// How many processors' worth of time it may use.
    Cpus,
}

/// What stands for no limit at all, where what a sandbox has of something is asked.
pub const NO_LIMIT: u64 = u64::MAX;

/// The cgroup of a sandbox that stays, read from the file in which it says where that is while it runs.
fn noted(note: &Path) -> Result<PathBuf, String> {
    let at = fs::read_to_string(note).map_err(|_| "no command is running in it".to_string())?;
    Ok(PathBuf::from(at.trim()))
}

/// What a running sandbox has of something it has a limit on.
pub fn bound(note: &Path, of: Bound) -> Option<u64> {
    let file = match of {
        Bound::Memory => "memory.max",
        Bound::Processes => "pids.max",
        Bound::Cpus => "cpu.max",
        Bound::Disk => return None,
    };
    let said = fs::read_to_string(noted(note).ok()?.join(file)).ok()?;
    if of == Bound::Cpus {
        let (most, period) = said.trim().split_once(' ')?;
        return if most == "max" {
            Some(NO_LIMIT)
        } else {
            Some(most.parse::<u64>().ok()? / period.parse::<u64>().ok()?.max(1))
        };
    }
    let now = said.trim().parse::<u64>().ok()?;
    Some(if of == Bound::Memory { now >> 20 } else { now })
}

/// Raises what a running sandbox may have of something, to so much.
pub fn raise(note: &Path, of: Bound, to: u64) -> Result<(), String> {
    if bound(note, of).is_some_and(|has| has >= to) {
        return Ok(());
    }
    put(note, of, to)
}

fn put(note: &Path, of: Bound, to: u64) -> Result<(), String> {
    let group = noted(note)?;
    let put = |file: &str, value: String| fs::write(group.join(file), value).map_err(|e| format!("{file}: {e}"));
    match of {
        Bound::Memory => {
            let most = to.checked_mul(1 << 20).ok_or(format!("{to} MB is more than can be counted in bytes"))?;
            put("memory.max", most.to_string())?;
            let _ = put("memory.high", (most - (most / 50).min(32 << 20)).to_string());
            Ok(())
        }
        Bound::Processes => put("pids.max", to.to_string()),
        Bound::Cpus => {
            let most = to.checked_mul(100_000).ok_or(format!("{to} processors are more than can be counted"))?;
            put("cpu.max", format!("{most} 100000"))
        }
        Bound::Disk => Err("what a sandbox holds on disk is counted by the program that started it".to_string()),
    }
}

/// Raises the same of the sandbox around a machine, which is for a box that may have so much, and then has the machine give that to
/// its box. Where the machine does not grow, the sandbox has no more than before; once it has grown it may use that, whatever its
/// box is given of it.
pub fn raise_a_machine(note: &Path, of: Bound, (began_mb, memory_mb, processes): (u64, u64, u64)) -> Result<(), String> {
    let around = super::vm::around(&Limits { memory_mb, processes, seconds: 0 });
    let before = bound(note, of);
    raise(note, of, if of == Bound::Memory { around.memory_mb } else { around.processes })?;
    let sandbox = super::join::ready_process(&noted(note)?);
    let grown = match of {
        Bound::Memory => sandbox.as_ref().map_err(String::clone).and_then(|at| super::vm::grows(*at, began_mb, memory_mb)),
        _ => Ok(()),
    };
    if let Err(why) = grown {
        before.into_iter().for_each(|before| _ = put(note, of, before));
        return Err(why);
    }
    super::vm::gives(sandbox?, memory_mb, processes)
}

pub(super) struct Cgroup(pub(super) PathBuf);

/// What a running sandbox uses now.
pub struct Uses {
    /// In bytes, without what the kernel keeps of files and would give back.
    pub memory: u64,
    pub processes: u64,
    /// The processor time of all that ran in it, in thousandths of a second: without a cgroup, less what a command
    /// that joined and is over had used.
    pub cpu_ms: u64,
}

pub fn uses(group: &Path) -> Result<Uses, String> {
    let all = processes(group)?;
    if !real(group) {
        // SAFETY: asks for a number of this system's.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        let ran = |pid: &u32| -> u64 {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let after = stat.rsplit_once(") ").map_or("", |(_, after)| after).split(' ');
            after.skip(11).take(4).filter_map(|n| n.parse::<u64>().ok()).sum()
        };
        let cpu_ms = all.iter().map(ran).sum::<u64>() * 1000 / ticks;
        return Ok(Uses { memory: all.iter().map(|pid| holds(*pid)).sum(), processes: all.len() as u64, cpu_ms });
    }
    let get = |file: &str| fs::read_to_string(group.join(file)).unwrap_or_default();
    let of = |file: &str, key: &str| {
        get(file).lines().find_map(|line| line.strip_prefix(key)?.trim().parse::<u64>().ok()).unwrap_or(0)
    };
    let number = |file: &str| get(file).trim().parse::<u64>().unwrap_or(0);
    let memory = number("memory.current").saturating_sub(of("memory.stat", "inactive_file "));
    Ok(Uses { memory, processes: number("pids.current"), cpu_ms: of("cpu.stat", "usage_usec ") / 1000 })
}

/// The processes in a sandbox's group, by their numbers out here.
pub fn processes(group: &Path) -> Result<Vec<u32>, String> {
    if !real(group) {
        return if group.exists() { Ok(Stand::processes(group)) } else { Err("its sandbox has ended".to_string()) };
    }
    let procs = fs::read_to_string(group.join("cgroup.procs")).map_err(during("cgroup.procs"))?;
    Ok(procs.lines().filter_map(|line| line.trim().parse().ok()).collect())
}

impl Cgroup {
    pub(super) fn put(&self, file: &str, v: &str) -> Result<(), String> {
        fs::write(self.0.join(file), v).map_err(|e| format!("{file}: {e}"))
    }

    pub(super) fn get(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }

    pub(super) fn count(&self, file: &str, key: &str) -> u64 {
        self.get(file).lines().find_map(|l| l.strip_prefix(key)?.trim().parse().ok()).unwrap_or(0)
    }
}

impl Cgroup {
    /// Ends what is left in it and leaves the rest to systemd, which clears a scope away once nothing is in it: for a
    /// sandbox whose files nobody uses again, so that the kernel's taking down of its mounts is waited for by nobody.
    pub(super) fn let_go(self) {
        if !real(&self.0) {
            return;
        }
        let _ = self.put("cgroup.kill", "1");
        let _ = fs::remove_dir(&self.0);
        std::mem::forget(self);
    }
}

/// How long the end of a sandbox is waited for before its cgroup is given up and left behind.
const LAST: Duration = Duration::from_secs(60);

impl Drop for Cgroup {
    fn drop(&mut self) {
        if !real(&self.0) {
            Stand::end(&self.0);
            let pipe = fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(self.0.join("cgroup.kill"));
            if let Ok(mut pipe) = pipe {
                let _ = std::io::Write::write_all(&mut pipe, b"q");
                let hears = HEARS.lock().unwrap_or_else(|e| e.into_inner()).take();
                let _ = hears.map(std::thread::JoinHandle::join);
            }
            let _ = fs::remove_dir_all(&self.0);
            STANDS.store(false, Ordering::SeqCst);
            return;
        }
        let (began, mut told) = (Instant::now(), false);
        while let Err(e) = fs::remove_dir(&self.0) {
            let waited = began.elapsed();
            if e.kind() == std::io::ErrorKind::NotFound || waited > LAST {
                return;
            }
            if !told {
                let _ = self.put("cgroup.kill", "1");
                told = true;
                continue;
            }
            std::thread::sleep(Duration::from_millis(if waited < Duration::from_secs(3) { 1 } else { 10 }));
        }
    }
}

/// What a sandbox held before it was put to sleep, what it holds now, and what of it is in swap, in megabytes.
pub struct Slept {
    pub before: f64,
    pub now: f64,
    pub swapped: f64,
}

/// Stops every process in a sandbox's cgroup where it stands, then asks the kernel to move its memory to swap.
pub fn sleep(cgroup: &Path) -> Result<Slept, String> {
    let put = |file: &str, v: &str| fs::write(cgroup.join(file), v);
    let get = |file: &str| fs::read_to_string(cgroup.join(file)).unwrap_or_default();
    let bytes = |file: &str| get(file).trim().parse::<u64>().unwrap_or(0);
    put("cgroup.freeze", "1").map_err(during("cgroup.freeze"))?;
    for _ in 0..2000 {
        if get("cgroup.events").lines().any(|l| l == "frozen 1") {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = bytes("memory.current");
    let _ = put("memory.swap.max", "max");
    let mut own_only = true;
    let mut ask = before;
    for _ in 0..64 {
        if ask < 1 << 20 {
            break;
        }
        let line = if own_only { format!("{ask} swappiness=max") } else { ask.to_string() };
        match put("memory.reclaim", &line).map_err(|e| e.raw_os_error()) {
            Ok(()) => ask = ask.min(bytes("memory.current")),
            Err(Some(libc::EAGAIN)) => ask /= 2,
            Err(Some(libc::EINVAL)) if own_only => own_only = false,
            Err(_) => break,
        }
    }
    let waiting =
        || get("memory.stat").lines().find_map(|l| l.strip_prefix("swapcached ")?.trim().parse::<u64>().ok()).unwrap_or(0);
    let (mut least, mut idle) = (u64::MAX, 0);
    while idle < 50 {
        let left = waiting();
        if left < 1 << 20 {
            break;
        }
        (least, idle) = if left < least { (left, 0) } else { (least, idle + 1) };
        let _ = put("memory.reclaim", &if own_only { format!("{left} swappiness=max") } else { left.to_string() });
        std::thread::sleep(Duration::from_millis(2));
    }
    let mb = |n: u64| n as f64 / 1048576.0;
    Ok(Slept { before: mb(before), now: mb(bytes("memory.current")), swapped: mb(bytes("memory.swap.current")) })
}

/// Lets a sleeping sandbox go on.
pub fn wake(cgroup: &Path) -> Result<(), String> {
    let put = |file: &str, v: &str| fs::write(cgroup.join(file), v).map_err(|e| format!("{file}: {e}"));
    let _ = put("memory.swap.max", "0");
    put("cgroup.freeze", "0")
}

pub fn free_mb() -> u64 {
    let info = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = info.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    kb.map_or(1024, |k| k / 1024)
}

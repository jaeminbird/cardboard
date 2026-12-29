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

/// Set when systemd has started this program again in a cgroup it can divide up: the number of words it was first
/// started with.
const AGAIN: &str = "CARDBOARD_WORDS";
const WORD: &str = "CARDBOARD_WORD_";
static STARTED_AGAIN: AtomicBool = AtomicBool::new(false);

/// The words this program was started with.
pub fn words() -> Vec<String> {
    let Some(count) = std::env::var(AGAIN).ok().and_then(|n| n.parse::<usize>().ok()) else {
        return std::env::args().skip(1).collect();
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
    words
}

/// The cgroup this process has taken to divide up, once it has, and the number of the next child in it.
static TAKEN: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The cgroup this process may divide up.
pub struct Cgroups {
    root: PathBuf,
}

/// The file by which this process holds the warden over its sandbox's command, where a folder stands in for the
/// cgroup.
static WARDEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Where the kernel keeps its cgroups.
const KERNELS: &str = "/sys/fs/cgroup";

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
            let exe = std::env::current_exe().map_err(during("finding this program"))?;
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
    let group = noted(note)?;
    if bound(note, of).is_some_and(|has| has >= to) {
        return Ok(());
    }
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

pub(super) struct Cgroup(pub(super) PathBuf);

/// Whether this process holds a sandbox for which a folder stands in for the cgroup. All that it started is then taken
/// for that sandbox's.
static STANDS: AtomicBool = AtomicBool::new(false);

/// The thread that hears when such a sandbox is to be ended.
static HEARS: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);

/// One process, by what the kernel says of it: its number, its parent's, and when it began.
struct One {
    pid: u32,
    parent: u32,
    began: u64,
    lives: bool,
}

impl One {
    fn of(pid: u32) -> Option<One> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after: Vec<&str> = stat.rsplit_once(") ")?.1.split(' ').collect();
        let (parent, began) = (after.get(1)?.parse().ok()?, after.get(19)?.parse().ok()?);
        Some(One { pid, parent, began, lives: Stand::lives(pid, after[0]) })
    }
}

/// A folder that stands in for a sandbox's cgroup.
pub struct Stand;

impl Stand {
    fn up(dir: &Path, l: &Limits) -> Result<(), String> {
        if STANDS.swap(true, Ordering::SeqCst) {
            return Err("one program holds one sandbox at a time where there is no cgroup".to_string());
        }
        Stand::made(dir, l).inspect_err(|_| STANDS.store(false, Ordering::SeqCst))
    }

    fn made(dir: &Path, l: &Limits) -> Result<(), String> {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir.join("beside")).map_err(during(dir.display()))?;
        let kill =
            std::ffi::CString::new(dir.join("cgroup.kill").to_string_lossy().as_bytes()).map_err(during("cgroup.kill"))?;
        // SAFETY: a string that ends in a zero.
        if unsafe { libc::mkfifo(kill.as_ptr(), 0o600) } != 0 {
            return Err(format!("{}: {}", dir.join("cgroup.kill").display(), std::io::Error::last_os_error()));
        }
        let most = l.memory_mb.saturating_mul(1 << 20).to_string();
        for (file, holds) in [
            ("cgroup.procs", ""),
            ("memory.max", most.as_str()),
            ("memory.events", "oom_kill 0"),
            ("pids.max", &l.processes.to_string()),
            ("pids.events", "max 0"),
        ] {
            fs::write(dir.join(file), holds).map_err(during(file))?;
        }
        fs::write(dir.join("holder"), std::process::id().to_string()).map_err(during("holder"))?;
        fs::write(dir.join("before"), Stand::own_children()).map_err(during("before"))?;
        let mut heard =
            fs::OpenOptions::new().read(true).write(true).open(dir.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
        let dir = dir.to_path_buf();
        let hears = std::thread::spawn(move || {
            let mut word = [0u8; 1];
            while heard.read(&mut word).is_ok_and(|n| n == 1) && word[0] != b'q' {
                Stand::end(&dir);
            }
        });
        *HEARS.lock().unwrap_or_else(|e| e.into_inner()) = Some(hears);
        Ok(())
    }

    /// Holds a sandbox to its memory and its processes as well as that can be done by looking: what it has is counted
    /// again and again, and all of it is ended once it has more. Until `over` says that it has ended by itself.
    pub fn watch(dir: &Path, over: &std::sync::mpsc::Receiver<()>) {
        let number = |file: &str| fs::read_to_string(dir.join(file)).ok().and_then(|n| n.trim().parse::<u64>().ok());
        let (mut pause, mut soon, mut inner, mut seen) = (LOOKS / 32, LOOKS / 32, String::new(), vec![]);
        while over.recv_timeout(pause) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let began = Instant::now();
            let all = Stand::processes(dir);
            if all != seen && dir.join("keeper").exists() {
                let firsts = all.iter().filter(|pid| first_of_its_own(**pid)).map(|pid| format!("{}\n", Stand::known(*pid)));
                let new: String = firsts.filter(|one| !inner.contains(one.as_str())).collect();
                if !new.is_empty() {
                    inner.push_str(&new);
                    let _ = fs::write(dir.join("inner"), &inner);
                }
            }
            let within = number("memory.max")
                .is_none_or(|most| all.iter().map(|pid| holds_at_most(*pid)).sum::<u64>() <= most / 8 * 7);
            let has_more = |most: &str, has: u64| number(most).is_some_and(|most| has > most);
            let event = if has_more("pids.max", all.len() as u64) {
                Some(("pids.events", "max 1"))
            } else if !within && has_more("memory.max", all.iter().map(|pid| holds(*pid)).sum()) {
                Some(("memory.events", "oom_kill 1"))
            } else {
                None
            };
            if let Some((file, holds)) = event {
                let _ = fs::write(dir.join(file), holds);
                Stand::end(dir);
                return;
            }
            seen = all;
            soon = (soon * 2).min(LOOKS);
            pause = (began.elapsed() * 20).max(soon);
        }
    }

    /// The processes of the sandbox itself: not the warden over its command.
    pub fn processes(dir: &Path) -> Vec<u32> {
        let first = Stand::number(dir, "warden").or(Stand::number(dir, "holder"));
        let heads: Vec<u32> = first.into_iter().chain(Stand::joiners(dir)).collect();
        Stand::below_now(&heads, &Stand::before(dir))
    }

    /// The children this process has now, one in a line: its number, and when it began, by which it is known again.
    fn own_children() -> String {
        let (all, own) = (Stand::everybody(), std::process::id());
        all.iter().filter(|one| one.parent == own).map(|one| format!("{} {}\n", one.pid, one.began)).collect()
    }

    /// What the holder and the commands that joined had started before the sandbox had anything to do with them: a
    /// program that a shell becomes has the shell's children.
    pub fn before(dir: &Path) -> Vec<(u32, u64)> {
        let beside = fs::read_dir(dir.join("beside")).into_iter().flatten().flatten().map(|entry| entry.path());
        let files = beside.chain([dir.join("before")]).filter_map(|file| fs::read_to_string(file).ok());
        let one = |line: &str| line.split_once(' ').and_then(|(pid, began)| Some((pid.parse().ok()?, began.parse().ok()?)));
        files.flat_map(|text| text.lines().filter_map(one).collect::<Vec<_>>()).collect()
    }

    /// Says which process keeps a sandbox in namespaces, so that it is told to end it, and found by whoever comes after.
    pub fn kept(dir: &Path, keeper: u32) -> std::io::Result<()> {
        fs::write(dir.join("keeper"), Stand::known(keeper))?;
        match Stand::warded(dir, keeper) {
            true => Ok(()),
            false => Err(std::io::Error::other("what keeps the box can't be told to end it")),
        }
    }

    /// A process as it is known again: its number, and when it began.
    pub fn known(pid: u32) -> String {
        let began = One::of(pid).map_or(0, |one| one.began);
        format!("{pid} {began}")
    }

    /// Which of the processes that were written down in a file have not ended.
    pub fn still(dir: &Path, file: &str) -> Vec<u32> {
        let known = fs::read_to_string(dir.join(file)).unwrap_or_default();
        let ones = known.lines().filter_map(|line| line.split_once(' ')).filter_map(|(pid, began)| {
            let (one, began) = (One::of(pid.parse().ok()?)?, began.trim().parse::<u64>().ok()?);
            (one.lives && one.began == began).then_some(one.pid)
        });
        ones.collect()
    }

    /// `inside --keeps DIR -- COMMAND`: starts a sandbox and stays its parent, and the parent of whatever loses its own
    /// in it, until all of it is gone. It ends all of it once the command is over, when told, and when its starter is
    /// gone. So a sandbox is what lies below this process, and nothing else is.
    pub fn keeps(dir: &Path, command: &[String]) -> i32 {
        let Some((program, args)) = command.split_first() else { return 127 };
        // SAFETY: sets of signals that live here, a name that ends in a zero, and flags of this process.
        let (wanted, before) = unsafe {
            let (mut wanted, mut before) = (std::mem::zeroed::<libc::sigset_t>(), std::mem::zeroed::<libc::sigset_t>());
            libc::prctl(libc::PR_SET_NAME, c"box-keeper".as_ptr(), 0, 0, 0);
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            libc::sigemptyset(&raw mut wanted);
            for signal in [libc::SIGTERM, libc::SIGCHLD, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&raw mut wanted, signal);
            }
            libc::sigprocmask(libc::SIG_BLOCK, &raw const wanted, &raw mut before);
            libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            (wanted, before)
        };
        // SAFETY: getppid can't fail.
        if Stand::number(dir, "holder") != Some(unsafe { libc::getppid() } as u32) {
            return 128 + libc::SIGKILL;
        }
        let mut c = Command::new(program);
        c.args(args);
        // SAFETY: two calls that are allowed between fork and exec, on a set that was copied into the closure.
        unsafe {
            c.pre_exec(move || {
                libc::sigprocmask(libc::SIG_SETMASK, &raw const before, std::ptr::null_mut());
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
        let first = match c.spawn() {
            Ok(child) => child.id() as libc::pid_t,
            Err(e) => {
                eprintln!("{program}: {e}");
                return 127;
            }
        };
        let _ = fs::write(dir.join("first"), Stand::known(first as u32));
        let (mut code, mut left) = (None, true);
        let reap = |code: &mut Option<i32>| loop {
            let mut status = 0;
            // SAFETY: a number of this function's own is written to. Every child of this process is its to wait for.
            match unsafe { libc::waitpid(-1, &raw mut status, libc::WNOHANG) } {
                0 => return true,
                pid if pid < 0 => return false,
                pid if pid == first => {
                    *code =
                        Some(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) });
                }
                _ => {}
            }
        };
        while code.is_none() && left {
            // SAFETY: waits for a signal of a set that lives here and is blocked.
            match unsafe { libc::sigwaitinfo(&raw const wanted, std::ptr::null_mut()) } {
                libc::SIGTERM => break,
                libc::SIGCHLD => left = reap(&mut code),
                _ => {}
            }
        }
        let (began, own) = (Instant::now(), std::process::id());
        let tell = |signal: libc::c_int| {
            for joiner in Stand::joiners(dir) {
                // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
                unsafe { libc::kill(joiner as libc::pid_t, signal) };
            }
        };
        tell(libc::SIGTERM);
        while reap(&mut code) && began.elapsed() < LAST {
            for pid in Stand::below_now(&[own], &[]) {
                // SAFETY: a signal to a process that is below this one.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
            if began.elapsed() > Duration::from_secs(1) {
                tell(libc::SIGKILL);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        code.unwrap_or(128 + libc::SIGKILL)
    }

    /// Says that a warden stands over the sandbox's command: `warden`, which this process started and has not
    /// waited for yet.
    pub fn warded(dir: &Path, warden: u32) -> bool {
        // SAFETY: a call on a number. What comes back is an open file or an error.
        let held = unsafe { libc::syscall(libc::SYS_pidfd_open, warden as libc::pid_t, 0) } as i32;
        if warden > 0 && held >= 0 {
            WARDEN.store(held, Ordering::Relaxed);
            let _ = fs::write(dir.join("warden"), warden.to_string());
            let _ = fs::write(dir.join("warded"), "");
            return true;
        }
        false
    }

    /// Says that the warden ended without having done its work: it was ended itself.
    pub fn unwarded(dir: &Path) {
        let _ = fs::remove_file(dir.join("warded"));
    }

    fn number(dir: &Path, file: &str) -> Option<u32> {
        fs::read_to_string(dir.join(file)).ok().and_then(|pid| pid.trim().parse::<u32>().ok())
    }

    /// The commands that joined and still live, by the programs that started them.
    fn joiners(dir: &Path) -> Vec<u32> {
        let mut joiners = vec![];
        for entry in fs::read_dir(dir.join("beside")).into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
            let Ok(file) = fs::File::open(entry.path()) else { continue };
            // SAFETY: an open file of this function's own.
            let gone = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
            match gone {
                true => _ = fs::remove_file(entry.path()),
                false => joiners.push(pid),
            }
        }
        joiners
    }

    /// The processes whose family the sandbox is, where no warden says: its holder, and every command that joined
    /// and still lives.
    pub fn heads(dir: &Path) -> Vec<u32> {
        Stand::number(dir, "holder").into_iter().chain(Stand::joiners(dir)).collect()
    }

    /// Writes a command that joins down, and gives the file whose lock says that it lives.
    pub fn joined(dir: &Path) -> Result<fs::File, String> {
        let (being, at) = (
            dir.join("beside").join(format!(".{}", std::process::id())),
            dir.join("beside").join(std::process::id().to_string()),
        );
        let file = fs::File::create(&being).map_err(during(being.display()))?;
        // SAFETY: an open file, which the caller keeps for as long as its command runs.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        fs::write(&being, Stand::own_children()).map_err(during(being.display()))?;
        fs::rename(&being, &at).map_err(during(at.display()))?;
        Ok(file)
    }

    /// Whether a process has not ended.
    fn lives(pid: u32, state: &str) -> bool {
        if state != "Z" && state != "X" {
            return true;
        }
        let threads = fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten();
        let state = |thread: fs::DirEntry| {
            let stat = fs::read_to_string(thread.path().join("stat")).unwrap_or_default();
            stat.rsplit_once(") ").and_then(|(_, after)| after.chars().next())
        };
        threads.filter_map(state).any(|state| state != 'Z' && state != 'X')
    }

    /// Every process there is, as the kernel says it.
    fn everybody() -> Vec<One> {
        let all = fs::read_dir("/proc").into_iter().flatten().flatten();
        all.filter_map(|entry| One::of(entry.file_name().to_str()?.parse().ok()?)).collect()
    }

    /// The same as `family`, asked of the kernel from each process down, so that it costs by what there is of the sandbox
    /// and not of the machine. A process may be missing while others end: whoever has to find all asks again.
    fn below_now(heads: &[u32], besides: &[(u32, u64)]) -> Vec<u32> {
        static SAYS: OnceLock<bool> = OnceLock::new();
        let own = || Path::new("/proc/self/task").join(std::process::id().to_string()).join("children").exists();
        if !SAYS.get_or_init(own) {
            return Stand::family(heads, besides);
        }
        let (mut family, mut next): (Vec<u32>, Vec<u32>) = (vec![], heads.to_vec());
        let mut seen: std::collections::HashSet<u32> = heads.iter().copied().collect();
        while let Some(parent) = next.pop() {
            for child in Stand::children(parent) {
                if !besides.contains(&(child.pid, child.began)) && seen.insert(child.pid) {
                    family.extend(child.lives.then_some(child.pid));
                    next.push(child.pid);
                }
            }
        }
        family
    }

    /// The children a process has now, as the kernel lists them for each of its threads.
    fn children(of: u32) -> Vec<One> {
        let threads = fs::read_dir(format!("/proc/{of}/task")).into_iter().flatten().flatten();
        let listed = threads.filter_map(|thread| fs::read_to_string(thread.path().join("children")).ok());
        let listed: Vec<u32> =
            listed.flat_map(|all| all.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<_>>()).collect();
        listed.into_iter().filter_map(One::of).filter(|one| one.parent == of).collect()
    }

    /// Every process that one of `heads` started, or that such a process started, and so on, that has not ended: but
    /// for those in `besides`, by their numbers and when they began, and what they started.
    pub fn family(heads: &[u32], besides: &[(u32, u64)]) -> Vec<u32> {
        let mut started: std::collections::BTreeMap<u32, Vec<One>> = std::collections::BTreeMap::new();
        for one in Stand::everybody() {
            started.entry(one.parent).or_default().push(one);
        }
        let (mut family, mut next): (Vec<u32>, Vec<u32>) = (vec![], heads.to_vec());
        while let Some(parent) = next.pop() {
            for child in started.remove(&parent).unwrap_or_default() {
                if !heads.contains(&child.pid) && !besides.contains(&(child.pid, child.began)) {
                    family.extend(child.lives.then_some(child.pid));
                    next.push(child.pid);
                }
            }
        }
        family
    }

    /// Whether a process is one of a sandbox's: whether its parents lead to one of the sandbox's heads.
    pub fn has(dir: &Path, pid: u32) -> bool {
        Stand::below(&Stand::heads(dir), &Stand::before(dir), pid)
    }

    /// Whether a process was started by one of `heads`, or by what such a process started, and so on.
    pub fn below(heads: &[u32], besides: &[(u32, u64)], pid: u32) -> bool {
        let mut at = pid;
        for _ in 0..4096 {
            let stat = fs::read_to_string(format!("/proc/{at}/stat")).unwrap_or_default();
            let after: Vec<&str> = stat.rsplit_once(") ").map_or(vec![], |(_, after)| after.split(' ').collect());
            let parent = after.get(1).and_then(|parent| parent.parse::<u32>().ok());
            let began = after.get(19).and_then(|began| began.parse::<u64>().ok()).unwrap_or(0);
            match parent {
                _ if besides.contains(&(at, began)) => return false,
                Some(parent) if heads.contains(&parent) => return true,
                Some(parent) if parent > 1 => at = parent,
                _ => return false,
            }
        }
        false
    }

    /// Ends every process of the families of `heads`, again and again until none is left: one that is ended may
    /// have started another a moment before.
    pub fn end_all(heads: &[u32], besides: &[(u32, u64)]) {
        let began = Instant::now();
        loop {
            let family = Stand::family(heads, besides);
            if family.is_empty() || began.elapsed() > LAST {
                return;
            }
            for pid in family {
                // SAFETY: a signal to a process that was found a moment ago among those to end.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ends every process of the sandbox.
    fn end(dir: &Path) {
        let warded = dir.join("warded").exists();
        let warden = WARDEN.load(Ordering::Relaxed);
        if warden >= 0 {
            // SAFETY: a signal through an open file of this process's.
            unsafe { libc::syscall(libc::SYS_pidfd_send_signal, warden, libc::SIGTERM, std::ptr::null::<u8>(), 0u32) };
        }
        for joiner in Stand::joiners(dir) {
            // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
            unsafe { libc::kill(joiner as libc::pid_t, libc::SIGTERM) };
        }
        match dir.join("keeper").exists() {
            true if !warded => Stand::end_the_keeper(dir),
            false if !warded => Stand::end_all(&Stand::heads(dir), &Stand::before(dir)),
            _ => {}
        }
    }

    /// Tells the keeper of a sandbox whose holder is gone to end it, should it not be about that already, and waits.
    fn end_the_keeper(dir: &Path) {
        let began = Instant::now();
        let end = |pid: u32, signal: libc::c_int| {
            // SAFETY: a signal to a process that was found a moment ago to be one that is meant.
            unsafe { libc::kill(pid as libc::pid_t, signal) };
        };
        for (file, signal, most) in
            [("keeper", libc::SIGTERM, 10), ("first", libc::SIGKILL, 15), ("inner", libc::SIGKILL, 20)]
        {
            loop {
                let left = Stand::still(dir, file);
                if left.is_empty() || began.elapsed() > Duration::from_secs(most) {
                    break;
                }
                left.into_iter().for_each(|pid| end(pid, signal));
                if began.elapsed() > Duration::from_secs(1) {
                    Stand::joiners(dir).into_iter().for_each(|pid| end(pid, libc::SIGKILL));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// For whoever finds a sandbox written down with nobody holding it: ends what is left of it, as far as that can
    /// be told.
    pub fn end_what_is_left(dir: &Path, home: &Path) {
        let Some(session) = fs::read_to_string(dir.join("session")).ok().and_then(|s| s.trim().parse::<u32>().ok()) else {
            Stand::end_the_keeper(dir);
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let its = format!("HOME={}", home.display());
        for joiner in Stand::joiners(dir) {
            // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
            unsafe { libc::kill(joiner as libc::pid_t, libc::SIGTERM) };
        }
        for _ in 0..200 {
            let mut left = vec![];
            for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
                let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
                let stat = fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
                let mut after = stat.rsplit_once(") ").map_or("", |(_, after)| after).split(' ');
                let (state, in_session) = (after.next(), after.nth(2).and_then(|s| s.parse::<u32>().ok()));
                let given = fs::read(entry.path().join("environ")).unwrap_or_default();
                let at_home = given.split(|byte| *byte == 0).any(|variable| variable == its.as_bytes());
                if in_session == Some(session) && state.is_some_and(|state| Stand::lives(pid, state)) && at_home {
                    left.push(pid);
                }
            }
            if left.is_empty() {
                break;
            }
            for pid in left {
                // SAFETY: a signal to a process that was found a moment ago among those to end.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = fs::remove_dir_all(dir);
    }

    /// Says which session a sandbox's command began.
    pub fn began(dir: &Path, session: u32) {
        let _ = fs::write(dir.join("session"), session.to_string());
    }
}

/// How often what a sandbox has is looked at where no cgroup counts it.
const LOOKS: Duration = Duration::from_millis(250);

/// The memory that is one process's own, in bytes, with its share of what it has in common with others where the kernel
/// says that.
fn holds(pid: u32) -> u64 {
    let of = |file: &str, key: &str| {
        let said = fs::read_to_string(format!("/proc/{pid}/{file}")).ok()?;
        said.lines().find_map(|line| line.strip_prefix(key)?.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok())
    };
    let shared = || Some(of("smaps_rollup", "Pss_Anon:")? + of("smaps_rollup", "Pss_Shmem:")?);
    shared().or_else(|| of("status", "RssAnon:")).unwrap_or(0) << 10
}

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

/// Whether a process is the first in a namespace of its own for processes, with which all in that ends.
fn first_of_its_own(pid: u32) -> bool {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let numbers = status.lines().find_map(|line| line.strip_prefix("NSpid:")).unwrap_or_default();
    numbers.split_whitespace().skip(1).last() == Some("1")
}

/// The memory a process holds with all that it shares with others and that the kernel could take back, in bytes: more
/// than its own, and said without counting.
fn holds_at_most(pid: u32) -> u64 {
    // SAFETY: asks for a number of this system's.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    let said = fs::read_to_string(format!("/proc/{pid}/statm")).unwrap_or_default();
    said.split(' ').nth(1).and_then(|pages| pages.parse::<u64>().ok()).unwrap_or(0) * page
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

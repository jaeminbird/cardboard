//! The cgroup this process may divide up, and one child of it per run: limits going in, usage coming out.

use super::{Limits, during};
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Set when systemd has started this program again in a cgroup it can divide up: the number of words it was first
/// started with. The words themselves are in variables named `WORD` and their place.
const AGAIN: &str = "CARDBOARD_WORDS";
const WORD: &str = "CARDBOARD_WORD_";
static STARTED_AGAIN: AtomicBool = AtomicBool::new(false);

/// The words this program was started with. After `Cgroups::claim` had it started again they come in variables, and
/// not on the command line: newer versions of systemd-run fill in `${NAME}` there from their own variables and make
/// one `$` of two, which would change a command meant for a sandbox before it got there.
pub fn words() -> Vec<String> {
    let Some(count) = std::env::var(AGAIN).ok().and_then(|n| n.parse::<usize>().ok()) else {
        return std::env::args().skip(1).collect();
    };
    let words = (0..count).map(|i| std::env::var(format!("{WORD}{i}")).unwrap_or_default()).collect();
    STARTED_AGAIN.store(true, Ordering::Relaxed);
    // Taken out again, so that nothing this program starts finds them and takes them for its own.
    // SAFETY: this is the first thing the program does, before it has a second thread.
    unsafe {
        std::env::remove_var(AGAIN);
        for i in 0..count {
            std::env::remove_var(format!("{WORD}{i}"));
        }
    }
    words
}

/// The cgroup this process has taken to divide up, once it has, and the number of the next child in it. A check of
/// several candidates asks for a cgroup once for each, and gets the same one every time.
static TAKEN: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The cgroup this process may divide up. Runs get a child each.
pub struct Cgroups {
    root: PathBuf,
}

impl Cgroups {
    /// The current cgroup if it can be divided, else a new one from systemd, which starts this program again inside it.
    pub fn claim() -> Result<Cgroups, String> {
        Cgroups::take().or_else(|e| {
            if STARTED_AGAIN.load(Ordering::Relaxed) {
                return Err(format!("can't set limits: {e}"));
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

    /// The current cgroup if it can be divided, and an error if not. Starts nothing.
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
        // A cgroup with processes of its own can't hand limits to children, so move out of the way first.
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
        fs::create_dir(&dir).map_err(during(dir.display()))?;
        let c = Cgroup(dir);
        let most =
            l.memory_mb.checked_mul(1 << 20).ok_or(format!("{} MB is more than can be counted in bytes", l.memory_mb))?;
        c.put("memory.max", &most.to_string())?;
        // A little below the limit the kernel starts to take memory back and to slow the programs down. Without it, a
        // program that writes a large file can be stopped for memory: what it wrote is held in memory until the disk
        // has it, and with no say over the disk, which a user's cgroup lacks, nothing slows the writing down before
        // the limit is reached. Two parts in a hundred, and no more than 32 MB: a program that really outgrows its
        // limit is stopped a quarter of a second later for it.
        let _ = c.put("memory.high", &(most - (most / 50).min(32 << 20)).to_string());
        // Swapping would hide a program that outgrows its limit. Not every kernel has the file.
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
    /// The megabytes it may hold on disk. No file of a cgroup holds that: whoever started the sandbox counts them.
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

/// What a running sandbox has of something it has a limit on. None when nothing runs in it, or it has no limit.
pub fn bound(note: &Path, of: Bound) -> Option<u64> {
    let file = match of {
        Bound::Memory => "memory.max",
        Bound::Processes => "pids.max",
        Bound::Cpus => "cpu.max",
        Bound::Disk => return None,
    };
    let said = fs::read_to_string(noted(note).ok()?.join(file)).ok()?;
    if of == Bound::Cpus {
        // So much time in every period, or `max` for as much as there is. Whole processors: the part of one over
        // that is left out, so that a box with half of one is not said to have one.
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

/// Raises what a running sandbox may have of something, to so much. A limit is never lowered this way: programs
/// that hold more than a new limit would be stopped for it.
pub fn raise(note: &Path, of: Bound, to: u64) -> Result<(), String> {
    // Written to by its path. A `Cgroup` is not made of it: that ends what runs in it when it goes.
    let group = noted(note)?;
    if bound(note, of).is_some_and(|has| has >= to) {
        return Ok(());
    }
    let put = |file: &str, value: String| fs::write(group.join(file), value).map_err(|e| format!("{file}: {e}"));
    match of {
        Bound::Memory => {
            let most = to.checked_mul(1 << 20).ok_or(format!("{to} MB is more than can be counted in bytes"))?;
            // The limit first, and then the mark below it at which the kernel starts to take memory back.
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

/// How long the end of a sandbox is waited for before its cgroup is given up and left behind.
const LAST: Duration = Duration::from_secs(60);

impl Drop for Cgroup {
    fn drop(&mut self) {
        // Removing it is also how it is asked whether anything is left in it. Only then is that ended: a second word
        // to a sandbox that has been told to end already, or that has ended by itself, is one more thing to wait in
        // line for when many end at once. On Linux 7.0 the removal itself waits for processes that are on their way
        // out, so one call is the whole of it there.
        //
        // The wait can be far longer than the ending. A process that waits for the disk is not ended before the disk
        // has answered, and as the last process of a sandbox lets go of the overlay, the kernel writes out the whole
        // filesystem that holds the copy's files. On a slow or busy disk either takes seconds. Giving up before
        // then leaves the cgroup behind, with a copy whose files are still mounted, so this waits a minute before
        // it does. After three seconds it is the disk that is waited for, and asking every hundredth of a second
        // is enough.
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

/// Stops every process in a sandbox's cgroup where it stands, then asks the kernel to move its memory to swap. Where
/// there is no swap, nothing can go and the processes still stand still. This is what Android does with apps in the
/// background: nothing is saved to a file, so it does not outlast a restart of the machine.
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
    // Awake, a sandbox may not swap: that would hide a program that outgrows its limit.
    let _ = put("memory.swap.max", "max");
    // Only what its programs made themselves is asked to go. What they read from files is shared with sandboxes that
    // are awake, which would have to read it again. Kernels before 6.16 don't know the word and are asked plainly.
    let mut own_only = true;
    // The kernel answers "try again" when it could not move all that was asked for, having moved what it could. Asking
    // for half and going on gets the rest.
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
    // A page that was written to swap stays in memory until the write is done, still counted against the sandbox, and
    // the kernel lets go of it only when asked once more. So it is asked until nothing is left waiting, or until
    // nothing more has come loose for a tenth of a second.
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

/// Lets a sleeping sandbox go on. Its memory comes back as it is touched.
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

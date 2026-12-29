//! The cgroup this process may divide up, and one child of it per run: limits going in, usage coming out.
//!
//! And what stands in for one where none can be had, which is the inside of most containers: a folder. It limits
//! nothing and counts nothing. What it still does is what a sandbox with no namespace for processes can't do
//! without: it says which processes are the sandbox's, by who started whom, and ends them all (see `Stand`).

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

/// The file by which this process holds the warden over its sandbox's command, where a folder stands in for the
/// cgroup. One such sandbox to a process.
static WARDEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Where the kernel keeps its cgroups. A sandbox's group that lies anywhere else is a folder that stands in for
/// one.
const KERNELS: &str = "/sys/fs/cgroup";

/// Whether a sandbox's group is a cgroup, and not a folder that stands in for one.
pub fn real(group: &Path) -> bool {
    group.starts_with(KERNELS)
}

/// The variable by which a sandbox in no namespace is given no cgroup where it could have one: `none`.
pub const CGROUP: &str = "CARDBOARD_CGROUP";

impl Cgroups {
    /// For a sandbox that stands in no namespace: a cgroup where one can be had, and a folder in `keep` to stand
    /// in for one where not. A cgroup can be had where this process's own can be divided, or where the user has a
    /// session of systemd's to ask for one, which is not asked where there is none: asking is this program
    /// starting again, and a start that fails ends it.
    pub fn or_none(keep: &Path) -> Result<Cgroups, String> {
        if std::env::var_os(CGROUP).is_some_and(|word| word == "none") {
            return Ok(Cgroups { root: keep.join("group") });
        }
        // SAFETY: getuid can't fail.
        let session = format!("/run/user/{}/systemd/private", unsafe { libc::getuid() });
        // A session to ask, and the program to ask it with: a folder of another machine's session that is shown
        // in a container has the one and not the other.
        let asks = |folder: std::path::PathBuf| folder.join("systemd-run").is_file();
        let asked = Path::new(&session).exists()
            && std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(asks));
        match Cgroups::take() {
            Ok(taken) => Ok(taken),
            Err(_) if STARTED_AGAIN.load(Ordering::Relaxed) || !asked => Ok(Cgroups { root: keep.join("group") }),
            Err(_) => Cgroups::claim(),
        }
    }

    /// Whether the groups made of this are cgroups.
    pub fn real(&self) -> bool {
        real(&self.root)
    }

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
        if !self.real() {
            return Stand::up(&dir).map(|()| Cgroup(dir));
        }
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

/// A folder that stands in for a sandbox's cgroup. It holds what whoever reads or writes a cgroup's files finds
/// there, as far as it can be had without one:
///
/// - `cgroup.kill` is a pipe. A word written to it ends every process of the sandbox, as with a cgroup. Whoever
///   holds the sandbox reads it, so it can be written from a signal's handler and by another program.
/// - `cgroup.procs` is a file that a process writes itself into and that means nothing.
/// - `holder` is the process that holds the sandbox, and `beside` has a file for each command that joined, which
///   that command holds a lock on for as long as it lives.
/// - `session` is the session the command started, for whoever finds the sandbox with nobody holding it.
///
/// The sandbox's processes are those that the holder or a command that joined started, and what those started.
/// Both take in what loses its parent, so nothing leaves that family by its parent ending.
pub struct Stand;

impl Stand {
    fn up(dir: &Path) -> Result<(), String> {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir.join("beside")).map_err(during(dir.display()))?;
        let kill =
            std::ffi::CString::new(dir.join("cgroup.kill").to_string_lossy().as_bytes()).map_err(during("cgroup.kill"))?;
        // SAFETY: a string that ends in a zero.
        if unsafe { libc::mkfifo(kill.as_ptr(), 0o600) } != 0 {
            return Err(format!("{}: {}", dir.join("cgroup.kill").display(), std::io::Error::last_os_error()));
        }
        fs::write(dir.join("cgroup.procs"), "").map_err(during("cgroup.procs"))?;
        fs::write(dir.join("holder"), std::process::id().to_string()).map_err(during("holder"))?;
        // Opened to be read and written, so that neither end waits for the other, and read for as long as this
        // process lives: `q` is the word to stop.
        let mut heard =
            fs::OpenOptions::new().read(true).write(true).open(dir.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
        let dir = dir.to_path_buf();
        std::thread::spawn(move || {
            let mut word = [0u8; 1];
            while heard.read(&mut word).is_ok_and(|n| n == 1) && word[0] != b'q' {
                Stand::end(&dir);
            }
        });
        Ok(())
    }

    /// Says that a warden stands over the sandbox's command: `warden`, which this process started and has not
    /// waited for yet. It is held by a file of the kernel's and not by its number, which is somebody else's as
    /// soon as it has ended and been waited for.
    pub fn warded(dir: &Path, warden: u32) {
        // SAFETY: a call on a number. What comes back is an open file or an error.
        let held = unsafe { libc::syscall(libc::SYS_pidfd_open, warden as libc::pid_t, 0) } as i32;
        if warden > 0 && held >= 0 {
            WARDEN.store(held, Ordering::Relaxed);
            let _ = fs::write(dir.join("warded"), "");
        }
    }

    /// Says that the warden ended without having done its work: it was ended itself. What its command started
    /// is then found the other way.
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
            // A name with a dot in front is being written down at this moment, and is not looked at.
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
            // Whoever joined holds a lock on its file. A file that can be locked is left from one that is gone,
            // and its number may be anybody's by now.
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

    /// The processes whose family the sandbox is, where no warden says: its holder, and every command that
    /// joined and still lives. The holder has more to its name than the sandbox, such as whatever watches its
    /// terminal.
    pub fn heads(dir: &Path) -> Vec<u32> {
        Stand::number(dir, "holder").into_iter().chain(Stand::joiners(dir)).collect()
    }

    /// Writes a command that joins down, and gives the file whose lock says that it lives. Written under another
    /// name and given its own once the lock is held: a file that is there and not locked is taken for one whose
    /// command is gone.
    pub fn joined(dir: &Path) -> Result<fs::File, String> {
        let (being, at) = (
            dir.join("beside").join(format!(".{}", std::process::id())),
            dir.join("beside").join(std::process::id().to_string()),
        );
        let file = fs::File::create(&being).map_err(during(being.display()))?;
        // SAFETY: an open file, which the caller keeps for as long as its command runs.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        fs::rename(&being, &at).map_err(during(at.display()))?;
        Ok(file)
    }

    /// Whether a process has not ended. One whose first thread has ended while others run is written down as
    /// ended, and is not: it is looked at thread by thread.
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

    /// Every process that one of `heads` started, or that such a process started, and so on, that has not ended:
    /// read from what the kernel says of each process's parent.
    pub fn family(heads: &[u32]) -> Vec<u32> {
        let mut started: std::collections::BTreeMap<u32, Vec<(u32, bool)>> = std::collections::BTreeMap::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
            // After the name, which may hold anything: the state, then the parent.
            let mut after = stat.rsplit_once(") ").map_or("", |(_, after)| after).split(' ');
            let (state, parent) = (after.next(), after.next().and_then(|parent| parent.parse::<u32>().ok()));
            if let (Some(state), Some(parent)) = (state, parent) {
                started.entry(parent).or_default().push((pid, Stand::lives(pid, state)));
            }
        }
        let (mut family, mut next): (Vec<u32>, Vec<u32>) = (vec![], heads.to_vec());
        while let Some(parent) = next.pop() {
            // What has ended is passed through and not counted: what it started may still have it as its parent.
            for (child, lives) in started.remove(&parent).unwrap_or_default() {
                if !heads.contains(&child) {
                    family.extend(lives.then_some(child));
                    next.push(child);
                }
            }
        }
        family
    }

    /// Whether a process is one of a sandbox's: whether its parents lead to one of the sandbox's heads.
    pub fn has(dir: &Path, pid: u32) -> bool {
        Stand::below(&Stand::heads(dir), pid)
    }

    /// Whether a process was started by one of `heads`, or by what such a process started, and so on. A head is
    /// not below itself.
    pub fn below(heads: &[u32], pid: u32) -> bool {
        let mut at = pid;
        // No family is this deep, and a number that was given to another process meanwhile may lead in a circle.
        for _ in 0..4096 {
            let stat = fs::read_to_string(format!("/proc/{at}/stat")).unwrap_or_default();
            let parent = stat.rsplit_once(") ").and_then(|(_, after)| after.split(' ').nth(1)?.parse::<u32>().ok());
            match parent {
                Some(parent) if heads.contains(&parent) => return true,
                Some(parent) if parent > 1 => at = parent,
                _ => return false,
            }
        }
        false
    }

    /// Ends every process of the families of `heads`, again and again until none is left: one that is ended may
    /// have started another a moment before.
    pub fn end_all(heads: &[u32]) {
        let began = Instant::now();
        loop {
            let family = Stand::family(heads);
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

    /// Ends every process of the sandbox. For whoever holds it.
    ///
    /// Where there is a warden, it is told, and ends everything of the command's with one call that the kernel
    /// answers for all of them at once. So is every program that started a command that joined: it ends, and
    /// its own warden with it. Where there is none, which is at a Landlock older than its sixth version, the
    /// family is gone through again and again, and a process that starts others faster than they are found
    /// outruns that until its time is up.
    fn end(dir: &Path) {
        // Looked at first: the warden is held before it is written down, so one that is written down is held.
        let warded = dir.join("warded").exists();
        // The warden, through the file that holds it: once it has ended, this reaches nobody.
        let warden = WARDEN.load(Ordering::Relaxed);
        if warden >= 0 {
            // SAFETY: a signal through an open file of this process's.
            unsafe { libc::syscall(libc::SYS_pidfd_send_signal, warden, libc::SIGTERM, std::ptr::null::<u8>(), 0u32) };
        }
        for joiner in Stand::joiners(dir) {
            // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
            unsafe { libc::kill(joiner as libc::pid_t, libc::SIGTERM) };
        }
        // Without a warden, or with one that was ended before it could do its work: by who started whom.
        if !warded {
            Stand::end_all(&Stand::heads(dir));
        }
    }

    /// For whoever finds a sandbox written down with nobody holding it: ends what is left of it, as far as that
    /// can be told. Its holder is gone, so nothing leads from it to what it started. What is left is what is still
    /// in the session the command began and still has, among the variables it was started with, the home folder
    /// it was given. A process that left the session or was started with other variables is not found.
    pub fn end_what_is_left(dir: &Path, home: &Path) {
        let Some(session) = fs::read_to_string(dir.join("session")).ok().and_then(|s| s.trim().parse::<u32>().ok()) else {
            return;
        };
        let its = format!("HOME={}", home.display());
        // A command that joined is somebody else's process, and lives on when the holder is gone. The program
        // that started it is told, and passes that on.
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
        // A folder that stands in for one: what it holds of processes is ended, whoever reads its pipe is told
        // to stop, and it goes.
        if !real(&self.0) {
            Stand::end(&self.0);
            let pipe = fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(self.0.join("cgroup.kill"));
            if let Ok(mut pipe) = pipe {
                let _ = std::io::Write::write_all(&mut pipe, b"q");
            }
            let _ = fs::remove_dir_all(&self.0);
            return;
        }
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

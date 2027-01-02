//! What happens when a sandbox's first command ends and others that joined it still run: the sandbox goes on until the
//! last of them has ended, and whoever waited for the first is let go at once.

use super::during;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

/// A file in a box's folder on which each command that joined and is waited for holds a lock, for as long as it runs.
const BESIDE: &str = "beside";

/// The pipe by which the first program in a sandbox says out here that the command has ended and others have not.
const OVER: &str = "over";

/// Where the first program in a sandbox finds both. It takes them away before the command starts.
const INSIDE: &str = "/run/ask";

/// The side of whoever holds a sandbox.
pub struct Outside {
    beside: File,
    over: File,
}

impl Outside {
    /// Makes both files, for a sandbox that is about to be started in the group `which` and that is shown the folder
    /// `shown`.
    pub fn ready(keep: &Path, shown: &Path, which: u64) -> Result<Outside, String> {
        let (beside, over) = (keep.join(BESIDE), shown.join(OVER));
        let _ = fs::remove_file(&beside);
        let mut lock = File::create(&beside).map_err(during(beside.display()))?;
        writeln!(lock, "in {which} by {}", std::process::id()).map_err(during(beside.display()))?;
        fs::hard_link(&beside, shown.join(BESIDE)).map_err(during(beside.display()))?;
        let name = std::ffi::CString::new(over.as_os_str().as_encoded_bytes()).map_err(during(over.display()))?;
        // SAFETY: a string that ends in a zero.
        if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
            return Err(format!("{}: {}", over.display(), std::io::Error::last_os_error()));
        }
        let mut how = fs::OpenOptions::new();
        let over = how.read(true).write(true).custom_flags(libc::O_NONBLOCK).open(&over).map_err(during(over.display()))?;
        Ok(Outside { beside: lock, over })
    }

    pub fn pipe(&self) -> RawFd {
        self.over.as_raw_fd()
    }

    /// Waits until a process ends, or until the command in its sandbox has ended and others go on: then what it ended with.
    pub fn first_end(&self, process: u32) -> Option<i32> {
        // SAFETY: a system call on a number. What it returns is an open file or -1.
        let ends = unsafe { libc::syscall(libc::SYS_pidfd_open, process as libc::pid_t, 0) } as RawFd;
        // SAFETY: a file the kernel has just opened for this process, owned by nobody yet.
        let ends = (ends >= 0).then(|| unsafe { OwnedFd::from_raw_fd(ends) })?;
        loop {
            let mut either = [ends.as_raw_fd(), self.pipe()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
            // SAFETY: two entries, as said.
            unsafe { libc::poll(either.as_mut_ptr(), 2, -1) };
            if let Some(code) = self.said() {
                return Some(code);
            }
            if either[0].revents != 0 {
                return None;
            }
        }
    }

    /// What the command ended with, where the sandbox has said so.
    pub fn said(&self) -> Option<i32> {
        let mut code = [0u8; 4];
        (&self.over).read_exact(&mut code).ok().map(|()| i32::from_ne_bytes(code))
    }

    /// Whether a command that joined still runs, for a sandbox with no first program of its own to look.
    pub fn others(&self) -> bool {
        !alone(&self.beside, false)
    }

    /// Waits until the last of them has ended.
    pub fn wait(&self) {
        alone(&self.beside, true);
    }
}

/// Takes the lock that everyone who joined shares: whether nobody has it, or once nobody has it any more.
fn alone(beside: &File, wait: bool) -> bool {
    let how = if wait { libc::LOCK_EX } else { libc::LOCK_EX | libc::LOCK_NB };
    loop {
        // SAFETY: an open file of the caller's.
        if unsafe { libc::flock(beside.as_raw_fd(), how) } == 0 {
            return true;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

/// What a command finds that is to join the sandbox of a box.
pub enum Beside {
    /// The sandbox waits for it for as long as this is held.
    Held(File),
    /// The sandbox is about to end, or is only just being made.
    Ends,
    /// It was started by a cardboard that knows nothing of this.
    Unknown,
}

/// Writes this process down as one that joins the sandbox of the box in this folder, and holds that up unless `named`: a
/// command with a name of its own ends with the others.
pub fn beside(keep: &Path, named: bool) -> Beside {
    let [which, holder] = ["cgroup.is", "pid"].map(|file| fs::read_to_string(keep.join(file)).unwrap_or_default());
    let Ok(mut file) = fs::OpenOptions::new().read(true).append(true).open(keep.join(BESIDE)) else {
        return Beside::Unknown;
    };
    let mut said = String::new();
    let _ = file.read_to_string(&mut said);
    if said.lines().next() != Some(&format!("in {} by {}", which.trim(), holder.trim())) {
        return if which.is_empty() { Beside::Ends } else { Beside::Unknown };
    }
    // SAFETY: an open file of this function's own.
    if !named && unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } != 0 {
        return Beside::Ends;
    }
    let whole_line = format!("{}\n", super::Stand::known(std::process::id()));
    match file.write_all(whole_line.as_bytes()) {
        Ok(()) => Beside::Held(file),
        Err(_) => Beside::Ends,
    }
}

/// The programs that joined the sandbox of the box in this folder and have not ended.
pub fn joined(keep: &Path) -> Vec<u32> {
    let mut all = super::Stand::still(keep, BESIDE);
    all.sort();
    all.dedup();
    all
}

/// Holds the sandbox of the box in this folder up, as a command that joined does.
pub fn holds_up(keep: &Path) -> Option<File> {
    let file = File::open(keep.join(BESIDE)).ok()?;
    // SAFETY: an open file of this function's own.
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } == 0).then_some(file)
}

/// Lets the first program in a sandbox end with what made the sandbox. That asks the same of the kernel, which forgets it where
/// a program begins under another AppArmor profile, as on Ubuntu.
pub fn goes_with_its_parent() {
    // SAFETY: asks for a number, and sets a flag of this process.
    unsafe {
        if libc::getpid() == 1 {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        }
    }
}

/// The name of the first program in a sandbox once the sandbox is ready to be joined.
pub const READY: &std::ffi::CStr = c"box";

/// The side of the first program in a sandbox: it starts the command and stays until that has ended, and until all that
/// joined have. Hands back what the command ended with. `beside` starts what is there for as long as the sandbox is, `over`
/// hears that the command has ended, and `last` ends the rest, when nobody can join any more.
pub fn stays(command: impl FnOnce() -> i32, beside: impl FnOnce(), over: impl FnOnce(), last: impl FnOnce()) -> i32 {
    let at = Path::new(INSIDE);
    let mut files = File::open(at.join(BESIDE)).ok().zip(fs::OpenOptions::new().write(true).open(at.join(OVER)).ok());
    for file in [BESIDE, OVER] {
        let _ = fs::remove_file(at.join(file));
    }
    // SAFETY: names this process with a string that ends in a zero, and makes a second one of it, which has no other
    // thread. In that one the command starts, and what it hands back is that it could not.
    let first = unsafe {
        libc::prctl(libc::PR_SET_NAME, READY.as_ptr(), 0, 0, 0);
        libc::fork()
    };
    match first {
        0 => {
            // SAFETY: a session of its own and a limit, by which what the command leaves behind is known. Then this process,
            // which is the second one, ends.
            unsafe {
                libc::setsid();
                let mut most: libc::rlimit = std::mem::zeroed();
                libc::getrlimit(libc::RLIMIT_MSGQUEUE, &raw mut most);
                most.rlim_cur = OF_THE_FIRST.min(most.rlim_max);
                libc::setrlimit(libc::RLIMIT_MSGQUEUE, &raw const most);
                libc::_exit(command())
            }
        }
        -1 => {
            eprintln!("starting the command: {}", std::io::Error::last_os_error());
            return 125;
        }
        _ => {
            lets_go_of_its_ends();
            beside();
        }
    }
    let code = ended(first);
    over();
    if let Some((beside, over)) = &mut files
        && !alone(beside, false)
    {
        ends_the_session(first as u32, &|| {
            let all = fs::read_dir("/proc").into_iter().flatten().flatten();
            all.filter_map(|entry| entry.file_name().to_str()?.parse().ok()).filter(|pid| *pid > 1).collect()
        });
        // SAFETY: what else ends in here from now on is nobody's to wait for.
        unsafe {
            libc::signal(libc::SIGCHLD, libc::SIG_IGN);
            while libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) > 0 {}
        }
        let _ = over.write_all(&code.to_ne_bytes());
        alone(beside, true);
    }
    last();
    std::mem::forget(files);
    code
}

/// What the command may hold in queues of messages, which no box has: every process that comes from it has the same limit, in
/// whatever session it is, and none that comes from a command that joined.
const OF_THE_FIRST: libc::rlim_t = 604_661;

/// Whether a process has that limit.
fn is_of_the_first(pid: u32) -> bool {
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap_or_default();
    let line = limits.lines().find_map(|line| line.strip_prefix("Max msgqueue size"));
    line.and_then(|line| line.split_whitespace().next()?.parse().ok()) == Some(OF_THE_FIRST)
}

/// Ends what a command had started and left running, which is what among these processes is in its session or has its limit:
/// whoever joined has neither.
pub fn ends_the_session(command: u32, all: &dyn Fn() -> Vec<u32>) {
    let is_left = |pid: &u32| {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let said: Vec<&str> = stat.rsplit_once(") ").map(|(_, after)| after.split(' ').collect()).unwrap_or_default();
        let ended = said.first().is_none_or(|state| !super::Stand::lives(*pid, state));
        let in_its_session = said.get(3).and_then(|session| session.parse().ok()) == Some(command);
        !ended && (in_its_session || is_of_the_first(*pid))
    };
    for _ in 0..200 {
        let left: Vec<u32> = all().into_iter().filter(is_left).collect();
        if left.is_empty() {
            return;
        }
        for pid in left {
            // SAFETY: a signal to a process of this sandbox, by its number.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Waits for the end of one child, and lets go of every other that ends meanwhile.
fn ended(first: libc::pid_t) -> i32 {
    loop {
        let mut status = 0;
        // SAFETY: a number of this function's own is written to. Every child of this process is its to wait for.
        let one = unsafe { libc::waitpid(-1, &raw mut status, 0) };
        if one == first {
            return if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) };
        }
        if one < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return 125;
        }
    }
}

/// Puts nothing in the place of this process's input and its two outputs: whoever reads them hears of their end when
/// the command is over, and not when this process is.
pub fn lets_go_of_its_ends() {
    let Ok(nothing) = fs::OpenOptions::new().read(true).write(true).open("/dev/null") else { return };
    for end in 0..3 {
        // SAFETY: two files that are open, of which the second is replaced.
        unsafe { libc::dup2(nothing.as_raw_fd(), end) };
    }
}

/// The values by which a stop that was passed on is known, and one that is for all that runs in the box.
const PASSED_ON: usize = 0x6361_7264;
const FOR_ALL: usize = 0x626f_7865;

/// How many stops were sent to this process, how many were passed on to it, and how many were for all of the box.
static SENT: AtomicUsize = AtomicUsize::new(0);
static PASSED: AtomicUsize = AtomicUsize::new(0);
static OF_ALL: AtomicUsize = AtomicUsize::new(0);

/// What is done about a stop.
static ABOUT_IT: AtomicUsize = AtomicUsize::new(0);

/// A stop to a whole group of processes comes twice where a program stands before this one: sent, and passed on. It is
/// one stop, so what is done about it is done when the higher of the two counts goes up.
extern "C" fn hears(signal: libc::c_int, how: *mut libc::siginfo_t, _: *mut libc::c_void) {
    if signal == NO_CALLER {
        LOST_ITS_CALLER.store(true, Ordering::Relaxed);
    }
    // SAFETY: the kernel hands a handler of this kind what it knows of the signal.
    let marked = unsafe { if (*how).si_code == libc::SI_QUEUE { (*how).si_value().sival_ptr as usize } else { 0 } };
    let (this, other) = match marked {
        FOR_ALL => (&OF_ALL, 0),
        _ if signal == NO_CALLER => (&PASSED, 0),
        PASSED_ON => (&PASSED, SENT.load(Ordering::Relaxed)),
        _ => (&SENT, PASSED.load(Ordering::Relaxed)),
    };
    let now = this.fetch_add(1, Ordering::Relaxed) + 1;
    let about_it = ABOUT_IT.load(Ordering::Relaxed);
    if now > other && about_it != 0 {
        // SAFETY: only `on_a_stop` stores here, and it stores a function of this kind.
        unsafe { std::mem::transmute::<usize, extern "C" fn(libc::c_int)>(about_it)(signal) };
    }
}

/// The signal by which the second of the two processes hears that the first was killed.
const NO_CALLER: libc::c_int = libc::SIGUSR2;

/// Whether that has come.
static LOST_ITS_CALLER: AtomicBool = AtomicBool::new(false);

/// Whether whoever waited for the command was killed, so that the command is ended and not told to end.
pub fn has_no_caller() -> bool {
    LOST_ITS_CALLER.load(Ordering::Relaxed)
}

/// Whether a program stands before this one, or did until the command had ended.
static HAS_A_CALLER: AtomicBool = AtomicBool::new(false);

/// Whether a stop is for the command alone: somebody waits for it, and nobody asked for the end of all in the box.
pub fn by_its_caller() -> bool {
    HAS_A_CALLER.load(Ordering::Relaxed) && OF_ALL.load(Ordering::Relaxed) == 0
}

/// Tells whoever holds a box to end all that runs in it.
pub fn end_all(holder: libc::pid_t) {
    queue(holder, libc::SIGTERM, FOR_ALL);
}

fn queue(process: libc::pid_t, signal: libc::c_int, mark: usize) {
    // SAFETY: a signal to a process by its number, with a number beside it.
    unsafe { libc::sigqueue(process, signal, libc::sigval { sival_ptr: mark as *mut libc::c_void }) };
}

/// Says what is done when this program is told to stop: by Ctrl-C, by `kill`, or by a terminal that goes.
pub fn on_a_stop(done: extern "C" fn(libc::c_int)) {
    ABOUT_IT.store(done as usize, Ordering::Relaxed);
    // SAFETY: the handler makes only calls that are allowed in one, as `done` does.
    unsafe {
        let mut how: libc::sigaction = std::mem::zeroed();
        how.sa_sigaction = hears as extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) as usize;
        how.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, NO_CALLER] {
            libc::sigaction(signal, &raw const how, std::ptr::null_mut());
        }
    }
}

/// The files besides its input and its two outputs that this program was started with: whoever handed them on may wait
/// for their end.
static CAME_ALONG: OnceLock<Vec<RawFd>> = OnceLock::new();

/// Notes which those are, at the first call.
pub fn came_along() {
    CAME_ALONG.get_or_init(|| open_files().into_iter().filter(|file| *file > 2).collect());
}

/// The files this process has open.
fn open_files() -> Vec<RawFd> {
    let named = fs::read_dir("/proc/self/fd").into_iter().flatten();
    let all: Vec<RawFd> = named.filter_map(|file| file.ok()?.file_name().to_str()?.parse().ok()).collect();
    // SAFETY: asks about a number. The one by which they were read is closed again.
    all.into_iter().filter(|file| unsafe { libc::fcntl(*file, libc::F_GETFD) } >= 0).collect()
}

/// Where the program that stands before this one hears what the command ended with. -1 where none does.
static BEFORE: AtomicI32 = AtomicI32::new(-1);

/// Makes a second process of this one, which goes on here. The first waits, passes on every stop, and ends when the second
/// does, or as soon as the second lets it go: then it has the code to end with, which the second never has.
pub fn stand_before() -> Option<i32> {
    let (hears, tells) = std::io::pipe().ok()?;
    // SAFETY: this program has one thread yet. The set of signals lives here, and is put back in the second process.
    let second = unsafe {
        let (mut stops, mut was) = (std::mem::zeroed::<libc::sigset_t>(), std::mem::zeroed::<libc::sigset_t>());
        libc::sigemptyset(&raw mut stops);
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::sigaddset(&raw mut stops, signal);
        }
        libc::sigprocmask(libc::SIG_BLOCK, &raw const stops, &raw mut was);
        let first = libc::getpid();
        let second = libc::fork();
        if second == 0 {
            libc::prctl(libc::PR_SET_PDEATHSIG, NO_CALLER);
            if libc::isatty(0) != 1 || libc::isatty(1) != 1 {
                libc::setpgid(0, 0);
            }
            if libc::getppid() != first {
                libc::_exit(128 + libc::SIGKILL);
            }
        }
        if second <= 0 {
            libc::sigprocmask(libc::SIG_SETMASK, &raw const was, std::ptr::null_mut());
        }
        let listens = if second > 0 { libc::signalfd(-1, &raw const stops, libc::SFD_CLOEXEC) } else { -1 };
        (second, listens)
    };
    match second {
        (0, _) => {
            for file in CAME_ALONG.get().into_iter().flatten() {
                // SAFETY: a file that this program was started with and never uses. The first process still holds it.
                unsafe { libc::close(*file) };
            }
            HAS_A_CALLER.store(true, Ordering::Relaxed);
            BEFORE.store(std::os::fd::IntoRawFd::into_raw_fd(tells), Ordering::Relaxed);
            None
        }
        (second, stops) if second > 0 => {
            drop(tells);
            Some(waits(second, hears, stops))
        }
        _ => None,
    }
}

/// The first of the two processes, until its end.
fn waits(second: libc::pid_t, mut hears: std::io::PipeReader, stops: RawFd) -> i32 {
    let ends = [hears.as_raw_fd(), stops];
    let came_along = CAME_ALONG.get().map_or(&[][..], Vec::as_slice);
    for other in open_files().into_iter().filter(|file| *file > 2 && !ends.contains(file) && !came_along.contains(file)) {
        // SAFETY: a lock or a file of the box, which is the second process's to hold. Nothing here uses it again.
        unsafe { libc::close(other) };
    }
    loop {
        let mut either = [hears.as_raw_fd(), stops].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY: two entries, as said. Then room for one stop, which is read from the file that has them.
        unsafe {
            libc::poll(either.as_mut_ptr(), 2, -1);
            if either[1].revents & libc::POLLIN != 0 {
                let mut stop: libc::signalfd_siginfo = std::mem::zeroed();
                let long = size_of::<libc::signalfd_siginfo>();
                if libc::read(stops, (&raw mut stop).cast(), long) == long as isize {
                    queue(second, stop.ssi_signo as libc::c_int, PASSED_ON);
                }
            }
        }
        if either[0].revents == 0 {
            continue;
        }
        let mut code = [0u8; 4];
        break match hears.read_exact(&mut code) {
            Ok(()) => i32::from_ne_bytes(code),
            Err(_) => ended(second),
        };
    }
}

/// Lets the program that stands before this one end with a code, and goes on without it, without a terminal and with
/// nobody to read what this one says. Whether there was one.
pub fn go_on_alone(code: i32) -> bool {
    let before = BEFORE.swap(-1, Ordering::Relaxed);
    if before < 0 {
        return false;
    }
    lets_go_of_its_ends();
    for stops in [&SENT, &PASSED] {
        stops.store(0, Ordering::Relaxed);
    }
    // SAFETY: the file is this process's own and is owned by nobody else. The two calls change this process alone.
    let mut before = unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, 0);
        libc::setsid();
        File::from_raw_fd(before)
    };
    let _ = before.write_all(&code.to_ne_bytes());
    true
}

/// A place in a sandbox's folder where its first program fetches the command's input and outputs: for a sandbox that is
/// started through a program which closes every file that is handed on.
pub struct HandsOut(std::os::unix::net::UnixListener);

/// The name of that place.
const ENDS: &str = "ends";

pub fn hands_out(shown: &Path) -> Result<HandsOut, String> {
    let folder = File::open(shown).map_err(during(shown.display()))?;
    let at = format!("/proc/self/fd/{}/{ENDS}", folder.as_raw_fd());
    std::os::unix::net::UnixListener::bind(at).map(HandsOut).map_err(during("a socket for the command's input and output"))
}

impl HandsOut {
    /// Hands them to the first who asks, unless the process that makes the sandbox ends before that.
    pub fn gives(self, ends: &[OwnedFd; 3], maker: u32) {
        // SAFETY: a system call on a number. What it returns is an open file or -1.
        let gone = unsafe { libc::syscall(libc::SYS_pidfd_open, maker as libc::pid_t, 0) } as RawFd;
        // SAFETY: a file the kernel has just opened for this process, owned by nobody yet.
        let gone = (gone >= 0).then(|| unsafe { OwnedFd::from_raw_fd(gone) });
        let gone = gone.as_ref().map_or(-1, |gone| gone.as_raw_fd());
        let mut either = [self.0.as_raw_fd(), gone].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY: two entries, as said.
        while unsafe { libc::poll(either.as_mut_ptr(), 2, -1) } < 0 {}
        if either[0].revents != 0
            && let Ok((asks, _)) = self.0.accept()
        {
            for end in ends {
                let _ = super::proxy::hand(asks.as_raw_fd(), end.as_raw_fd());
            }
        }
    }
}

/// Fetches the command's input and outputs, in the sandbox, and puts them in their places.
pub fn fetches_its_ends() -> std::io::Result<()> {
    let at = Path::new(INSIDE).join(ENDS);
    let there = std::os::unix::net::UnixStream::connect(&at)?;
    let _ = fs::remove_file(&at);
    for place in 0..3 {
        let end = super::proxy::take(&there)?;
        // SAFETY: two open files, of which the second is replaced.
        unsafe { libc::dup2(end.as_raw_fd(), place) };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file is shared for a moment with whatever another test starts, until that is a program of its own.
    fn soon(holds: &dyn Fn() -> bool) -> bool {
        (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            holds()
        })
    }

    #[test]
    fn a_sandbox_waits_for_whoever_joined_and_takes_in_nobody_once_it_ends() {
        let keep = std::env::temp_dir().join(format!("cardboard-parting-{}", std::process::id()));
        let _ = fs::remove_dir_all(&keep);
        fs::create_dir_all(keep.join("shown")).unwrap();
        let outside = Outside::ready(&keep, &keep.join("shown"), 7).unwrap();
        assert!(matches!(beside(&keep, false), Beside::Ends), "the sandbox is only just being made");
        fs::write(keep.join("pid"), std::process::id().to_string()).unwrap();
        fs::write(keep.join("cgroup.is"), "6").unwrap();
        assert!(matches!(beside(&keep, false), Beside::Unknown), "what was left there is of another sandbox");
        fs::write(keep.join("cgroup.is"), "7").unwrap();
        assert_eq!((outside.said(), joined(&keep)), (None, vec![]));
        let held = |named: bool| match beside(&keep, named) {
            Beside::Held(file) => file,
            _ => panic!("it could not join"),
        };
        let _named = held(true);
        assert!(soon(&|| !outside.others()), "a command with a name of its own held the sandbox up");
        // SAFETY: lets go of the lock that the look before took, as the end of a process would.
        unsafe { libc::flock(outside.beside.as_raw_fd(), libc::LOCK_UN) };
        let (one, other) = (held(false), held(false));
        assert!(outside.others() && joined(&keep) == [std::process::id()]);
        drop(one);
        assert!(outside.others());
        drop(other);
        assert!(soon(&|| !outside.others()));
        assert!(matches!(beside(&keep, false), Beside::Ends), "one joined a sandbox that had found itself alone");
        fs::OpenOptions::new().write(true).open(keep.join("shown/over")).unwrap().write_all(&7i32.to_ne_bytes()).unwrap();
        assert_eq!((outside.said(), outside.said()), (Some(7), None));
        fs::remove_dir_all(keep).unwrap();
    }
}

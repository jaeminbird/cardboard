//! The boundary for a machine that forbids namespaces, such as the inside of most containers: Landlock holds the
//! files, the signals and the network, and the filter on calls holds the rest.

use super::{Place, calls, during, filter, proxy};
use std::ffi::CString;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What may be done to a file or in a folder, as Landlock numbers it.
const EXECUTE: u64 = 1;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
/// Renaming and linking across folders, from the second version on.
const REFER: u64 = 1 << 13;
/// Cutting a file short, from the third.
const TRUNCATE: u64 = 1 << 14;
/// Asking a device for something, from the fifth.
const IOCTL_DEV: u64 = 1 << 15;
/// Everything the first version knows: the four above, removing and making of every kind.
const OF_THE_FIRST: u64 = (1 << 13) - 1;
/// What can be had of a file that is no folder.
const OF_A_FILE: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;

/// Read, and run what is there.
const RUN: u64 = EXECUTE | READ_FILE | READ_DIR;
const READ: u64 = READ_FILE | READ_DIR;
const DEVICE: u64 = READ_FILE | WRITE_FILE | IOCTL_DEV;

/// This machine's programs and libraries.
const PROGRAMS: [&str; 7] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"];
/// What programs read to find their libraries, their certificates, the time zone, and the name of their user.
const SETTINGS: [&str; 12] = [
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/alternatives",
    "/etc/ssl",
    "/etc/localtime",
    "/etc/passwd",
    "/etc/group",
    "/etc/nsswitch.conf",
    "/etc/hosts",
    "/proc",
    "/sys/devices/system/cpu",
];
/// The devices that hold nothing, and the command's own terminal.
const DEVICES: [&str; 6] = ["/dev/null", "/dev/zero", "/dev/full", "/dev/random", "/dev/urandom", "/dev/tty"];

/// The version of Landlock this kernel has.
pub fn version() -> Option<u32> {
    // SAFETY: asks the kernel for a number and hands it nothing to write to.
    let version = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<u8>(), 0usize, 1u32) };
    u32::try_from(version).ok().filter(|version| *version > 0)
}

/// Whether a command can be held this way on this machine: the version of Landlock it would be held by.
pub fn there() -> Result<u32, String> {
    let version = version().ok_or("this kernel has no Landlock, which holds a box where namespaces are forbidden")?;
    match super::filter::known() {
        true => Ok(version),
        false => {
            Err("this program has no filter on calls for this machine's processor, and Landlock alone holds too little"
                .into())
        }
    }
}

/// The variable by which a command is started with no warden over it where it could have one: `none`.
pub const WARDEN: &str = "CARDBOARD_WARDEN";

/// The variable by which the calls that Landlock does not hold are refused where they could be answered: `refused`.
pub const CALLS: &str = "CARDBOARD_CALLS";

/// Whether those calls are to be refused though a listener may be had: because that was asked for, or because this
/// machine lets no program read another's memory, not even one it started, and a call's path lies there.
fn refused_by_word() -> bool {
    let asked = std::env::var_os(CALLS).is_some_and(|word| word == "refused");
    let closed = std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").is_ok_and(|scope| scope.trim() > "1");
    asked || closed
}

/// Whether the calls that Landlock does not hold are answered out here on this machine, and not refused.
pub fn answers() -> bool {
    if refused_by_word() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let asked = Command::new(exe).args(["inside", "--listens"]).stdout(std::process::Stdio::null()).status();
    asked.is_ok_and(|ended| ended.success())
}

/// In a process of its own: 0 when this process may have a listener for its calls.
pub fn listens() -> i32 {
    i32::from(filter::put_on_and_listen(&filter::nothing()).is_err())
}

/// What a box that is held this way is not held from, at the version of Landlock this kernel has: said where a
/// machine is asked what it has, so that nobody takes the boundary for more than it is.
pub fn lacks(version: u32) -> Option<&'static str> {
    match version {
        0..=5 => Some("at this version a command in such a box can send signals to your other programs"),
        _ => None,
    }
}

/// Every right over files that this version knows.
fn known(version: u32) -> u64 {
    let (second, third, fifth) = (version >= 2, version >= 3, version >= 5);
    OF_THE_FIRST | if second { REFER } else { 0 } | if third { TRUNCATE } else { 0 } | if fifth { IOCTL_DEV } else { 0 }
}

/// The rights a ruleset is about.
#[repr(C)]
struct About {
    files: u64,
    /// Listening on a port and connecting to one over TCP, from the fourth version on.
    network: u64,
    /// Signals to processes outside, and sockets by a name that is no file's, from the sixth.
    reach: u64,
}

/// One rule: these rights to a file, or to a folder and everything below it.
#[repr(C, packed)]
struct Beneath {
    rights: u64,
    file: i32,
}

/// Adds a rule for one path.
fn allow(ruleset: i32, path: &Path, rights: u64, version: u32, has_to_be: bool) -> Result<(), String> {
    let Ok(name) = CString::new(path.as_os_str().as_bytes()) else { return Err(format!("{}: not a path", path.display())) };
    // SAFETY: a string that ends in a zero. The file is only named by what is opened, not read.
    let file = unsafe { libc::open(name.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if file < 0 {
        let why = std::io::Error::last_os_error();
        return if has_to_be { Err(format!("{}: {why}", path.display())) } else { Ok(()) };
    }
    // SAFETY: an open file, and room for what the kernel says of it.
    let folder = unsafe {
        let mut is: libc::stat = std::mem::zeroed();
        libc::fstat(file, &raw mut is) == 0 && is.st_mode & libc::S_IFMT == libc::S_IFDIR
    };
    let rights = rights & known(version) & if folder { u64::MAX } else { OF_A_FILE };
    let rule = Beneath { rights, file };
    // SAFETY: the rule is read by the kernel during the call. 1 is the kind of rule that is about a path.
    let added = rights == 0 || unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, 1, &raw const rule, 0u32) } == 0;
    let why = std::io::Error::last_os_error();
    // SAFETY: a file this function opened.
    unsafe { libc::close(file) };
    if added { Ok(()) } else { Err(format!("{}: {why}", path.display())) }
}

/// Puts the boundary on this process and on everything it starts: this machine's programs to read and to run, the
/// folders that are named to write in or to run from, nothing else of its files, no connection over TCP, no signal
/// to a process that is not under it.
fn put_on(write: &[PathBuf], run: &[PathBuf]) -> Result<(), String> {
    let version = version().ok_or("this kernel has no Landlock, and nothing else would hold the command")?;
    let about =
        About { files: known(version), network: if version >= 4 { 3 } else { 0 }, reach: if version >= 6 { 3 } else { 0 } };
    let size: usize = match version {
        1..=3 => 8,
        4 | 5 => 16,
        _ => 24,
    };
    // SAFETY: what the ruleset is about is read by the kernel during the call, for as many bytes as are said.
    let ruleset = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &raw const about, size, 0u32) } as i32;
    if ruleset < 0 {
        return Err(format!("Landlock: {}", std::io::Error::last_os_error()));
    }
    for path in PROGRAMS {
        allow(ruleset, Path::new(path), RUN, version, false)?;
    }
    for path in SETTINGS {
        allow(ruleset, Path::new(path), READ, version, false)?;
    }
    for path in DEVICES {
        allow(ruleset, Path::new(path), DEVICE, version, false)?;
    }
    for path in run {
        allow(ruleset, path, RUN, version, true)?;
    }
    for path in write {
        allow(ruleset, path, u64::MAX, version, true)?;
    }
    // SAFETY: changes this process alone. The first call is what lets a process without rights bind itself.
    let bound = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0u32) == 0
    };
    let why = std::io::Error::last_os_error();
    // SAFETY: a file this function was given by the kernel.
    unsafe { libc::close(ruleset) };
    if bound { Ok(()) } else { Err(format!("Landlock: {why}")) }
}

/// Gives up every right in the kernel that this process has, for good: a command that is started by root, as
/// everything is in most containers, would otherwise keep root's rights, which neither Landlock nor the filter is
/// about.
fn without_rights() -> Result<(), String> {
    #[repr(C)]
    struct Whose {
        version: u32,
        pid: i32,
    }
    let (whose, none) = (Whose { version: 0x2008_0522, pid: 0 }, [0u32; 6]);
    // SAFETY: calls that change this process alone, with what they read living for the call. The rights that could
    // ever be had go first, for which a right is needed that may not be there: then it stays as it is, and what is
    // held is given up all the same. Asking for one past the last that the kernel knows ends the going through.
    let given_up = unsafe {
        for right in 0..64 {
            if libc::prctl(libc::PR_CAPBSET_DROP, right, 0, 0, 0) != 0 && failed() == libc::EINVAL {
                break;
            }
        }
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::syscall(libc::SYS_capset, &raw const whose, none.as_ptr()) == 0
    };
    if given_up { Ok(()) } else { Err(format!("giving up this process's rights: {}", std::io::Error::last_os_error())) }
}

fn failed() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Who this process is after `warded`.
enum Warded {
    /// The warden, with the number of the command it wards.
    Warden(libc::pid_t),
    /// The command, with the pipe it reads before it goes on.
    Command(RawFd),
    /// The command, with no warden: this kernel's Landlock is older than its sixth version.
    Alone,
}

/// Puts this process under a lock that is about nothing but reach, and makes two of it: a warden that stays as it
/// is, and the command, which goes on to lock itself in further.
fn warded() -> Warded {
    if version().is_none_or(|version| version < 6) {
        return Warded::Alone;
    }
    let about = About { files: 0, network: 0, reach: 3 };
    // SAFETY: calls that change this process alone, with what they read living for the call; then one process
    // becomes two, each with a thread of its own and no other.
    unsafe {
        let ruleset = libc::syscall(libc::SYS_landlock_create_ruleset, &raw const about, 24usize, 0u32) as i32;
        if ruleset < 0 {
            return Warded::Alone;
        }
        let quietly = if version().is_some_and(|version| version >= 7) { 1u32 } else { 0 };
        let fenced = libc::syscall(libc::SYS_landlock_restrict_self, ruleset, quietly) == 0;
        let starter = libc::getppid();
        libc::close(ruleset);
        let mut pipe = [0 as RawFd; 2];
        if !fenced || libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return Warded::Alone;
        }
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
        match libc::fork() {
            0 => {
                libc::close(pipe[1]);
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Warded::Command(pipe[0])
            }
            command if command > 0 => {
                libc::close(pipe[0]);
                WAITED.store(pipe[1], std::sync::atomic::Ordering::Relaxed);
                let handler = ends_all as extern "C" fn(libc::c_int) as libc::sighandler_t;
                for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                    libc::signal(signal, handler);
                }
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                if libc::getppid() != starter {
                    ends_all(0);
                }
                Warded::Warden(command)
            }
            _ => {
                libc::close(pipe[0]);
                libc::close(pipe[1]);
                Warded::Alone
            }
        }
    }
}

/// The pipe the command waits on until the warden has said who is who.
static WAITED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Tells whoever started this which process is the command and which its warden, 0 for none, and lets the command
/// go on.
fn tell(outside: Option<RawFd>, command: u32, warden: u32) {
    let said = [command.to_ne_bytes(), warden.to_ne_bytes()].concat();
    // SAFETY: writes eight bytes that live for the call to a socket this process was started with, and closes a
    // pipe of its own.
    unsafe {
        if let Some(outside) = outside {
            libc::write(outside, said.as_ptr().cast(), said.len());
            if warden != 0 {
                let mut word = [0u8; 1];
                libc::read(outside, word.as_mut_ptr().cast(), 1);
            }
        }
        let waited = WAITED.swap(-1, std::sync::atomic::Ordering::Relaxed);
        if waited >= 0 {
            libc::write(waited, c"g".as_ptr().cast(), 1);
            libc::close(waited);
        }
    }
}

/// Ends everything under this process's lock but this process.
extern "C" fn ends_all(_signal: libc::c_int) {
    // SAFETY: one call, which is allowed in a signal's handler.
    unsafe { libc::kill(-1, libc::SIGKILL) };
}

/// The warden's whole life: it waits for the command and for whatever else of the command's ends.
fn wardens(command: libc::pid_t) -> i32 {
    let mut code = 1;
    // SAFETY: calls on this process alone, and room for what `waitpid` says.
    unsafe {
        libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32);
        loop {
            let mut how = 0;
            let ended = libc::waitpid(-1, &raw mut how, 0);
            if ended < 0 && failed() == libc::EINTR {
                continue;
            }
            if ended < 0 {
                break;
            }
            if ended == command && (libc::WIFEXITED(how) || libc::WIFSIGNALED(how)) {
                code = if libc::WIFEXITED(how) { libc::WEXITSTATUS(how) } else { 128 + libc::WTERMSIG(how) };
                ends_all(0);
            }
        }
    }
    code
}

/// In the process that is about to become the command: its rights given up, a warden set over it, the boundary,
/// then the filter, then the command in this process's place.
pub fn enter(words: &[String]) -> i32 {
    let dashes = words.iter().position(|word| word == "--").unwrap_or(words.len());
    let folders = |kind: &str| -> Vec<PathBuf> {
        words[..dashes].iter().filter_map(|word| word.strip_prefix(kind)).map(PathBuf::from).collect()
    };
    let Some((program, args)) = words.get(dashes + 1..).and_then(<[String]>::split_first) else { return 127 };
    let outside = words[..dashes].iter().find_map(|word| word.strip_prefix("l:")).and_then(|fd| fd.parse::<RawFd>().ok());
    let refused = words[..dashes].iter().any(|word| word == "l:refused");
    // SAFETY: calls that change this process alone, with a string that ends in a zero.
    unsafe {
        if libc::setsid() < 0 {
            let terminal = libc::open(c"/dev/tty".as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
            if terminal >= 0 {
                libc::ioctl(terminal, libc::TIOCNOTTY);
                libc::close(terminal);
            }
        }
    }
    if let Err(e) = without_rights() {
        eprintln!("getting the sandbox ready: {e}");
        return 125;
    }
    match if words[..dashes].iter().any(|word| word == "l:unwarded") { Warded::Alone } else { warded() } {
        Warded::Warden(command) => {
            tell(outside, command as u32, std::process::id());
            return wardens(command);
        }
        Warded::Command(waits) => {
            let mut word = [0u8; 1];
            // SAFETY: reads one byte from a pipe this process was left, into room of its own, and closes it.
            unsafe {
                if libc::read(waits, word.as_mut_ptr().cast(), 1) != 1 {
                    return 125;
                }
                libc::close(waits);
                libc::setsid();
            }
        }
        Warded::Alone => tell(outside, std::process::id(), 0),
    }
    let bound = put_on(&folders("w:"), &folders("x:")).and_then(|()| {
        let version = version().unwrap_or(0);
        let refusing = || filter::put_on(&filter::alone(version, false)).map_err(|e| format!("the filter: {e}"));
        let Some(outside) = outside else { return refusing() };
        let listened = if refused { None } else { Some(filter::put_on_and_listen(&filter::alone(version, true))) };
        let done = match listened {
            None => refusing(),
            Some(Ok(listener)) => {
                proxy::hand(outside, listener.as_raw_fd()).map_err(|e| format!("handing over the listener: {e}"))
            }
            Some(Err(e)) if e.raw_os_error() == Some(libc::EBUSY) => refusing(),
            Some(Err(e)) => Err(format!("the filter: {e}")),
        };
        // SAFETY: a file this process was started with, which nothing else here uses.
        unsafe { libc::close(outside) };
        done
    });
    if let Err(e) = bound {
        eprintln!("getting the sandbox ready: {e}");
        return 125;
    }
    // SAFETY: this process is about to become the command, and has no thread but this one. Whatever this program
    // was started with besides its input and output is not the command's: every other open file is closed.
    unsafe {
        super::tty::take();
        libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32);
    }
    eprintln!("{program}: {}", Command::new(program).args(args).exec());
    127
}

/// The command that starts a command under this boundary: this program again, told the folders, which then becomes
/// the command.
pub(super) fn command(
    exe: &Path,
    place: &Place,
    home: &Path,
    tmp: &Path,
    outside: &UnixStream,
    command: &[String],
) -> Command {
    let mut c = Command::new(exe);
    let outside = outside.as_raw_fd();
    c.env_clear().arg("inside").arg("--held").arg(format!("l:{outside}"));
    if refused_by_word() {
        c.arg("l:refused");
    }
    if std::env::var_os(WARDEN).is_some_and(|word| word == "none") {
        c.arg("l:unwarded");
    }
    // SAFETY: one call that may be made between starting a process and its becoming a program: the socket stays
    // open in the program that is started.
    unsafe {
        c.pre_exec(move || match libc::fcntl(outside, libc::F_SETFD, 0) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        });
    }
    for folder in [place.work, home, tmp] {
        c.arg(format!("w:{}", folder.display()));
    }
    for tool in place.tools {
        c.arg(format!("x:{}", tool.display()));
    }
    c.arg("--").args(command);
    let work = place.work.to_string_lossy();
    let mut path: Vec<String> = match work.contains(':') {
        true => vec![],
        false => vec![format!("{work}/bin"), format!("{work}/.venv/bin"), format!("{work}/node_modules/.bin")],
    };
    for tool in place.tools {
        let bin = if tool.ends_with("bin") { tool.clone() } else { tool.join("bin") };
        path.push(bin.display().to_string());
    }
    path.push("/usr/local/bin:/usr/bin:/bin".into());
    c.env("PATH", path.join(":")).env("HOME", home).env("LANG", "C.UTF-8").env("TMPDIR", tmp);
    c.env("GIT_CONFIG_NOSYSTEM", "1");
    c.envs(place.env.iter().map(|(name, value)| (name, value)));
    c.current_dir(place.start.unwrap_or(place.work));
    c
}

/// Reads what a command that was started says of who is who: the command and its warden, 0 for none.
pub(super) fn told(from: &UnixStream) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut said = [0u8; 8];
    let mut from = from;
    from.read_exact(&mut said).ok()?;
    let number = |at: usize| u32::from_ne_bytes([said[at], said[at + 1], said[at + 2], said[at + 3]]);
    Some((number(0), number(4)))
}

/// Says to what was started that note was taken of who is who: its warden waits for that before the command goes
/// on.
pub(super) fn noted(to: &UnixStream) {
    use std::io::Write;
    let mut to = to;
    let _ = to.write_all(b"k");
}

/// What the program outside holds such a sandbox's calls against: the folders it may write in, and its cgroup.
pub(super) fn held(place: &Place, home: &Path, tmp: &Path, cgroup: &Path) -> calls::Held {
    let write = calls::named([place.work.to_path_buf(), home.to_path_buf(), tmp.to_path_buf()]);
    calls::Held { write, cgroup: cgroup.to_path_buf(), warden: 0 }
}

/// What a stop to a program that joined is passed on to: the process it started.
static PASSED_ON: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// As what it is passed on: a word to end, to a warden, which then ends everything of its command's.
static PASSED_AS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(libc::SIGTERM);

/// The command that is told to end first, and has ten seconds to, where it was started under a name: 0 for none.
static TOLD_FIRST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

extern "C" fn passes_on(signal: libc::c_int) {
    let command = TOLD_FIRST.swap(0, std::sync::atomic::Ordering::Relaxed);
    if command > 0 && signal != super::cgroup::IT_IS_OVER {
        let again = passes_on as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY: calls that are allowed in a signal's handler. The command is its warden's to wait for, which ends right
        // after it, so that its number is another's only if it is given out again within that moment.
        unsafe {
            libc::signal(libc::SIGALRM, again);
            libc::kill(command, libc::SIGTERM);
            libc::alarm(super::TO_END as libc::c_uint / 1000);
        }
        return;
    }
    let to = PASSED_ON.load(std::sync::atomic::Ordering::Relaxed);
    if to > 0 {
        // SAFETY: one call, which is allowed in a signal's handler, to a process this one started and has not
        // waited for yet.
        unsafe { libc::kill(to, PASSED_AS.load(std::sync::atomic::Ordering::Relaxed)) };
    }
}

/// Runs a second command beside the one a box is running: under the same boundary, in the same cgroup, so that the
/// box's limits are its own too.
pub fn join(
    cgroup: &Path,
    place: &Place,
    home: &Path,
    tmp: &Path,
    command: &[String],
    seconds: Option<u64>,
    up: Option<std::fs::File>,
) -> Result<super::Joined, String> {
    use std::os::unix::process::ExitStatusExt;
    let terminal = super::tty::Terminal::open();
    let exe = super::this_program()?;
    let (ours, theirs) = UnixStream::pair().map_err(during("a socket for the command"))?;
    let mut c = self::command(&exe, place, home, tmp, &theirs, command);
    let stands = !super::cgroup::real(cgroup);
    let _written = if stands { Some(super::Stand::joined(cgroup)?) } else { None };
    let procs = CString::new(cgroup.join("cgroup.procs").as_os_str().as_bytes()).map_err(during(cgroup.display()))?;
    // SAFETY: only async-signal-safe calls between fork and exec. "0" means the calling process.
    unsafe {
        c.pre_exec(move || {
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd < 0 || libc::write(fd, c"0".as_ptr().cast(), 1) != 1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(fd);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            Ok(())
        });
    }
    if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
    }
    calls::adopts();
    let mut child = c.spawn().inspect_err(|_| calls::releases()).map_err(during("starting the command"))?;
    drop(theirs);
    let (its, warden) = told(&ours).unwrap_or((child.id(), 0));
    let takes_in = stands;
    PASSED_AS.store(if warden > 0 { libc::SIGTERM } else { libc::SIGKILL }, std::sync::atomic::Ordering::Relaxed);
    PASSED_ON.store(child.id() as i32, std::sync::atomic::Ordering::Relaxed);
    let mut takes = true;
    let handler = passes_on as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: a handler that makes one call, which is allowed in one.
    unsafe {
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(signal, handler);
        }
    }
    noted(&ours);
    super::join::time(its, seconds);
    if let Some(up) = &up {
        TOLD_FIRST.store(its as i32, std::sync::atomic::Ordering::Relaxed);
        let _ = up.set_len(0);
    }
    match proxy::take(&ours) {
        Ok(listener) => {
            let mut held = held(place, home, tmp, cgroup);
            held.warden = warden;
            let first = child.id();
            static NEVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            std::thread::spawn(move || calls::answer(&listener, &held, &calls::Over { set: &NEVER, woken: None }, first));
        }
        Err(_) if takes_in => {}
        Err(_) => {
            calls::releases();
            takes = false;
        }
    }
    if let Some(terminal) = &terminal {
        terminal.pass(child.id());
    }
    let ended = child.wait();
    TOLD_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    let over_time = super::join::timed();
    PASSED_ON.store(0, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: puts back what a signal does when nothing is said about it.
    unsafe {
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(signal, libc::SIG_DFL);
        }
    }
    if ended.is_err() && takes {
        calls::releases();
    }
    let ended = ended.map_err(during("waiting for the command"))?;
    if up.is_some() && warden == 0 {
        // SAFETY: a signal to the group that this process's own child began, which is its number until the last of it ends.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    if takes_in && (warden == 0 || ended.code().is_none()) {
        super::Stand::end_all(&[std::process::id()], &super::Stand::before(cgroup));
    }
    if takes {
        calls::releases();
    }
    drop(terminal);
    let code = ended.code().unwrap_or_else(|| 128 + ended.signal().unwrap_or(0));
    Ok(super::Joined { code, over_memory: None, over_time })
}

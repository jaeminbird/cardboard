//! The boundary for a machine that forbids namespaces, such as the inside of most containers: Landlock holds the
//! files, the signals and the network, and the filter on calls holds the rest. Nothing is mounted and no namespace
//! is made, so the command sees this machine's own paths: its work is a folder of this machine's, at the path it
//! has here.
//!
//! What this boundary does not hold, which the one of namespaces does, is said in `docs/boundary.md`.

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
/// What can be had of a file that is no folder. Asked of a file, anything else is an error.
const OF_A_FILE: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;

/// Read, and run what is there.
const RUN: u64 = EXECUTE | READ_FILE | READ_DIR;
const READ: u64 = READ_FILE | READ_DIR;
const DEVICE: u64 = READ_FILE | WRITE_FILE | IOCTL_DEV;

/// This machine's programs and libraries. Where `/bin` and the like are links into `/usr`, they lead to the same
/// folders, which is no harm.
const PROGRAMS: [&str; 7] = ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"];
/// What programs read to find their libraries, their certificates, the time zone, and the name of their user. And
/// what the kernel says of processes and processors: a process is shown the names and command lines of the others,
/// and nothing of them that takes the right to look into a process, which Landlock withholds.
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

/// The version of Landlock this kernel has. None when it has none, or has it switched off.
pub fn version() -> Option<u32> {
    // SAFETY: asks the kernel for a number and hands it nothing to write to.
    let version = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<u8>(), 0usize, 1u32) };
    u32::try_from(version).ok().filter(|version| *version > 0)
}

/// Whether a command can be held this way on this machine: the version of Landlock it would be held by. It can't
/// where the kernel has no Landlock, and where this program has no filter for the machine's instruction set, since
/// Landlock alone leaves namespaces and sockets open.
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

/// The variable by which the calls that Landlock does not hold are refused where they could be answered: `refused`.
pub const CALLS: &str = "CARDBOARD_CALLS";

/// Whether those calls are to be refused though a listener may be had: because that was asked for, or because this
/// machine lets no program read another's memory, not even one it started, and a call's path lies there.
fn refused_by_word() -> bool {
    let asked = std::env::var_os(CALLS).is_some_and(|word| word == "refused");
    let closed = std::fs::read_to_string("/proc/sys/kernel/yama/ptrace_scope").is_ok_and(|scope| scope.trim() > "1");
    asked || closed
}

/// Whether the calls that Landlock does not hold are answered out here on this machine, and not refused. They are
/// refused where a listener for calls can't be had, which a process finds out by putting a filter on itself: so a
/// process is started for it. `inside --listens` is that process.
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

/// The rights a ruleset is about. Whatever is among them and in no rule is refused.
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

/// Adds a rule for one path. A path that is not there is left out, unless it has to be there.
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
    // Only as much of it as this kernel knows of: more would be refused.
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
/// everything is in most containers, would otherwise keep root's rights, which neither Landlock nor the filter
/// is about. What it starts gets none back, since nothing it starts may gain rights from a file.
fn without_rights() -> Result<(), String> {
    #[repr(C)]
    struct Whose {
        version: u32,
        pid: i32,
    }
    // The third way of writing rights down: two words of each kind.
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

/// In the process that is about to become the command: its rights given up, the boundary, then the filter, then
/// the command in this process's place. The words are the folders it may write in (`w:PATH`) and run from (`x:PATH`), the socket by
/// which the filter's listener is handed to the program outside (`l:NUMBER`), `--`, and the command. A command
/// that could not be bound, or whose calls nobody would answer, is not run.
pub fn enter(words: &[String]) -> i32 {
    let dashes = words.iter().position(|word| word == "--").unwrap_or(words.len());
    let folders = |kind: &str| -> Vec<PathBuf> {
        words[..dashes].iter().filter_map(|word| word.strip_prefix(kind)).map(PathBuf::from).collect()
    };
    let Some((program, args)) = words.get(dashes + 1..).and_then(<[String]>::split_first) else { return 127 };
    let outside = words[..dashes].iter().find_map(|word| word.strip_prefix("l:")).and_then(|fd| fd.parse::<RawFd>().ok());
    // Told to refuse what could be answered outside, by whoever started this.
    let refused = words[..dashes].iter().any(|word| word == "l:refused");
    // A session of its own, before anything else: in the session it was started in, it could open the terminal of
    // whoever started it, also when that is not where its own input and output go, and take it for its own.
    // SAFETY: calls that change this process alone, with a string that ends in a zero.
    unsafe {
        if libc::setsid() < 0 {
            // A process that leads a group starts no session, and gives the terminal up instead.
            let terminal = libc::open(c"/dev/tty".as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
            if terminal >= 0 {
                libc::ioctl(terminal, libc::TIOCNOTTY);
                libc::close(terminal);
            }
        }
    }
    let bound = without_rights().and_then(|()| put_on(&folders("w:"), &folders("x:"))).and_then(|()| {
        let version = version().unwrap_or(0);
        let refusing = || filter::put_on(&filter::alone(version, false)).map_err(|e| format!("the filter: {e}"));
        let Some(outside) = outside else { return refusing() };
        let listened = if refused { None } else { Some(filter::put_on_and_listen(&filter::alone(version, true))) };
        let done = match listened {
            None => refusing(),
            Some(Ok(listener)) => {
                proxy::hand(outside, listener.as_raw_fd()).map_err(|e| format!("handing over the listener: {e}"))
            }
            // Something listens for every program on this machine already, and the kernel takes one listener.
            Some(Err(e)) if e.raw_os_error() == Some(libc::EBUSY) => refusing(),
            Some(Err(e)) => Err(format!("the filter: {e}")),
        };
        // Neither is the command's: it could answer its own calls with the one, and the other leads outside.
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
/// the command. It starts in the work, with a home folder and a folder for what is temporary of its own, and with
/// no variable of this shell's.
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
    // No variable of this shell's reaches the first program, so it is told in a word.
    if refused_by_word() {
        c.arg("l:refused");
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
    // The programs a project keeps for itself come first, as in a box of the other kind.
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
    c.envs(place.env.iter().map(|(name, value)| (name, value)));
    c.current_dir(place.start.unwrap_or(place.work));
    c
}

/// What the program outside holds such a sandbox's calls against: the folders it may write in, and its cgroup.
pub(super) fn held(place: &Place, home: &Path, tmp: &Path, cgroup: &Path) -> calls::Held {
    let write = calls::named([place.work.to_path_buf(), home.to_path_buf(), tmp.to_path_buf()]);
    calls::Held { write, cgroup: cgroup.to_path_buf() }
}

/// Runs a second command beside the one a box is running: under the same boundary, in the same cgroup, so that
/// the box's limits are its own too. Gives its exit code, or 128 and the signal that ended it.
pub fn join(cgroup: &Path, place: &Place, home: &Path, tmp: &Path, command: &[String]) -> Result<i32, String> {
    use std::os::unix::process::ExitStatusExt;
    // Before anything else is opened: what watches the terminal must hold nothing but the terminal.
    let terminal = super::tty::Terminal::open();
    let exe = std::env::current_exe().map_err(during("finding this program"))?;
    let (ours, theirs) = UnixStream::pair().map_err(during("a socket for the command"))?;
    let mut c = self::command(&exe, place, home, tmp, &theirs, command);
    let procs = CString::new(cgroup.join("cgroup.procs").as_os_str().as_bytes()).map_err(during(cgroup.display()))?;
    // SAFETY: only async-signal-safe calls between fork and exec. "0" means the calling process.
    unsafe {
        c.pre_exec(move || {
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd < 0 || libc::write(fd, c"0".as_ptr().cast(), 1) != 1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::close(fd);
            // It ends with the program that started it, as the first command does.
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
    // Its calls are answered for as long as this program is there, which is for as long as the command runs.
    match proxy::take(&ours) {
        Ok(listener) => {
            let (held, first) = (held(place, home, tmp, cgroup), child.id());
            let never = std::sync::atomic::AtomicBool::new(false);
            std::thread::spawn(move || calls::answer(&listener, &held, &never, first));
        }
        Err(_) => calls::releases(),
    }
    if let Some(terminal) = &terminal {
        terminal.pass(child.id());
    }
    let ended = child.wait().map_err(during("waiting for the command"))?;
    calls::releases();
    drop(terminal);
    Ok(ended.code().unwrap_or_else(|| 128 + ended.signal().unwrap_or(0)))
}

//! The calls of a sandbox in no namespace of its own that are answered out here.
//!
//! Landlock holds what a program opens. It does not hold what is done to a file without opening it: its mode, its
//! owner, its times, a watch on it. And a sandbox with no namespace for processes can name every process of this
//! user by its number, to change its limits or how it is scheduled. All of that was tried in such a sandbox, on a
//! kernel with Landlock in its seventh version, against a file and a process outside, and all of it worked.
//!
//! So the filter hands those calls here (`filter::alone`). For a call about a file, this program opens what the call
//! names, as the kernel would have for the caller, and looks at where that led. Where it led into a folder the
//! sandbox may write to, the change is made here, to the file that was opened: the caller has no second chance to
//! name another. A call about a process goes on when the process is one of the sandbox's.
//!
//! A process is told apart by its number, and the kernel then acts on the number: between the two, the process
//! could end and its number be given to another. The numbers of a machine are handed out in turn, so that takes
//! going through all of them in the moment between, and what would then be changed is the limits or the priority
//! of a process that the sandbox did not choose.

use super::filter::{self, Asked, Change, Clock, File};
#[cfg(test)]
use std::ffi::CStr;
use std::ffi::CString;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// What a sandbox may do, as far as the calls that are answered here go.
pub struct Held {
    /// The folders it may write in, as the kernel names them.
    pub write: Vec<PathBuf>,
    /// The cgroup its processes are in.
    pub cgroup: PathBuf,
    /// The warden over its command, or 0 where there is none.
    pub warden: u32,
}

/// A call as the kernel hands it over: which one, who made it, and what it was given.
#[repr(C)]
struct Call {
    id: u64,
    /// The thread that made it, by its number out here.
    pid: u32,
    flags: u32,
    number: i32,
    set: u32,
    at: u64,
    args: [u64; 6],
}

#[repr(C)]
struct Answer {
    id: u64,
    value: i64,
    /// An error's number with a minus, or 0.
    error: i32,
    flags: u32,
}

/// What the listener is asked: for the next call, to take an answer, and whether a call is still waiting.
const RECEIVE: u64 = 0xc050_2100;
const SEND: u64 = 0xc018_2101;
const STILL: u64 = 0x4008_2102;
/// In an answer: let the kernel do the call as it was made.
const GO_ON: u32 = 1;

/// Not following a link at the end of a path, as a watch says it.
const WATCH_THE_LINK: u32 = 0x0200_0000;

enum Outcome {
    /// The call was done here, and this is what it gives.
    Gives(i64),
    /// The kernel may do it.
    GoesOn,
}

fn failed() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(libc::EIO)
}

/// How many sandboxes of this process have their calls answered at this moment.
static ANSWERING: AtomicUsize = AtomicUsize::new(0);

/// From here on, what ends without its parent in a sandbox is this process's to wait for, and stays its
/// descendant: only of a descendant may this process read the memory, where the path of a call is. Called before
/// a sandbox's command is started, and taken back with `releases` when its calls are answered no more.
pub fn adopts() {
    if ANSWERING.fetch_add(1, Ordering::SeqCst) == 0 {
        // SAFETY: changes a flag of this process.
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
    }
}

pub fn releases() {
    if ANSWERING.fetch_sub(1, Ordering::SeqCst) == 1 {
        // SAFETY: as above.
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 0, 0, 0, 0) };
    }
}

/// Whoever waits here for a sandbox's calls or for its end is woken when the sandbox is over: by `over` being set,
/// which is looked at now and then, and at once by the other end of `woken` being closed, where there is one. A
/// command's end waits for whoever waits here, so it must not be a wait for the clock.
pub struct Over<'a> {
    pub set: &'a AtomicBool,
    pub woken: Option<RawFd>,
}

impl Over<'_> {
    /// Waits for something to read on `listener`, where there is one, for the end, or for a while. Says whether
    /// there is something to read, and whether it is over.
    fn waits(&self, listener: Option<RawFd>) -> (bool, bool) {
        let nothing = libc::pollfd { fd: -1, events: libc::POLLIN, revents: 0 };
        let mut waiting = [
            libc::pollfd { fd: listener.unwrap_or(-1), ..nothing },
            libc::pollfd { fd: self.woken.unwrap_or(-1), ..nothing },
        ];
        // Without a way to be woken, the flag is looked at often.
        let most = if self.woken.is_some() { 250 } else { 10 };
        // SAFETY: two entries, which live for the call. An entry with no file is passed over by the kernel.
        let ready = unsafe { libc::poll(waiting.as_mut_ptr(), 2, most) };
        let over = self.set.load(Ordering::Relaxed) || (ready > 0 && waiting[1].revents != 0);
        // Nothing left that could call is the end too.
        let gone = ready > 0 && waiting[0].revents != 0 && waiting[0].revents & libc::POLLIN == 0;
        (ready > 0 && waiting[0].revents & libc::POLLIN != 0, over || gone)
    }
}

/// Answers the calls of one sandbox until it is over or nothing with its filter is left. `first` is the command
/// itself: what else of the sandbox's ended and is this process's to wait for is let go of here, between calls,
/// and the command is left for whoever waits for it.
pub fn answer(listener: &OwnedFd, held: &Held, over: &Over, first: u32) {
    let fd = listener.as_raw_fd();
    let mut looked = Instant::now();
    loop {
        let (called, ended) = over.waits(Some(fd));
        if ended {
            return;
        }
        if looked.elapsed() > Duration::from_secs(1) {
            let_go(first, held);
            looked = Instant::now();
        }
        if !called {
            continue;
        }
        // SAFETY: the kernel wants it empty, and fills it.
        let mut call: Call = unsafe { std::mem::zeroed() };
        // SAFETY: a file of this process's and room for one call.
        if unsafe { libc::ioctl(fd, RECEIVE as _, &raw mut call) } != 0 {
            match failed() {
                // Whoever called is gone, or a signal came.
                libc::ENOENT | libc::EINTR => continue,
                _ => return,
            }
        }
        let waits = || still(fd, &call);
        let answer = match answered(&waits, call.pid, call.number, &call.args, held) {
            Ok(Outcome::Gives(value)) => Answer { id: call.id, value, error: 0, flags: 0 },
            Ok(Outcome::GoesOn) => Answer { id: call.id, value: 0, error: 0, flags: GO_ON },
            Err(error) => Answer { id: call.id, value: 0, error: -error, flags: 0 },
        };
        // SAFETY: as above. An answer to a caller that is gone is nobody's loss.
        unsafe { libc::ioctl(fd, SEND as _, &raw const answer) };
    }
}

/// For a sandbox whose calls nobody answers and whose processes are still this process's to take in: lets go of
/// those that ended, until `over` is set.
pub fn minds(held: &Held, over: &Over, first: u32) {
    let mut looked = Instant::now();
    while !over.waits(None).1 {
        if looked.elapsed() > Duration::from_millis(250) {
            let_go(first, held);
            looked = Instant::now();
        }
    }
}

/// Lets go of the sandbox's processes that ended and became this process's to wait for: those in the sandbox's
/// cgroup, other than `first`. Whatever else this process started is somebody else's to wait for. Where the kernel
/// does not list a process's children, nothing is let go of, and what ended stays until this process does.
fn let_go(first: u32, held: &Held) {
    let Ok(threads) = fs::read_dir("/proc/self/task") else { return };
    for thread in threads.flatten() {
        let Ok(children) = fs::read_to_string(thread.path().join("children")) else { continue };
        for pid in children.split_whitespace().filter_map(|pid| pid.parse::<u32>().ok()).filter(|pid| *pid != first) {
            let state = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let ended = state.rsplit_once(") ").is_some_and(|(_, rest)| rest.starts_with('Z'));
            if ended && ours(pid.into(), held).is_ok() {
                // SAFETY: a process that has ended, and that nobody else here waits for.
                unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG) };
            }
        }
    }
}

/// A path that begins at a process's own entry in `/proc`, as it reads for the process that named it: out here
/// the same words mean this process.
fn theirs(pid: u32, path: &[u8]) -> Vec<u8> {
    for own in [&b"/proc/self"[..], b"/proc/thread-self"] {
        match path.strip_prefix(own) {
            Some(rest) if rest.is_empty() || rest[0] == b'/' => return [format!("/proc/{pid}").as_bytes(), rest].concat(),
            _ => {}
        }
    }
    path.to_vec()
}

/// Whether a call is still waiting, as whoever answers it can tell.
type Waits<'a> = &'a dyn Fn() -> Result<(), i32>;

/// What a call is answered: `pid` is the thread that made it, `number` which call it is on this machine.
fn answered(waits: Waits, pid: u32, number: i32, args: &[u64; 6], held: &Held) -> Result<Outcome, i32> {
    match filter::asked(number).ok_or(libc::ENOSYS)? {
        Asked::File(file) => changed(waits, pid, args, &file, held),
        Asked::Process(number) => ours(args[number], held),
        // Of a group of processes or of everything of a user, which may be more than the sandbox's, nothing is changed.
        Asked::Priority(process) if args[0] as u32 != process => Err(libc::EPERM),
        Asked::Priority(_) => ours(args[1], held),
    }
}

/// Whether a process is one of the sandbox's: then the kernel may do what was asked of it. Any other is answered
/// as a process that is not there, which is what a sandbox with a namespace for processes would be told.
fn ours(pid: u64, held: &Held) -> Result<Outcome, i32> {
    let pid = pid as u32 as i32;
    // Never this program itself, in whatever role: a warden over another command of the box is this program, and
    // so is whoever holds the box. A command with no warden of its own is not told apart from them otherwise.
    let this = std::env::current_exe().ok();
    if this.is_some() && fs::read_link(format!("/proc/{pid}/exe")).ok() == this {
        return Err(libc::ESRCH);
    }
    // With a warden over the command, the command's processes are those below the warden, and nothing else is:
    // not the warden, whose limits would otherwise be the command's to lower until the kernel ends it, and not
    // what another command of the box started, which this one can't signal either.
    if held.warden > 0 {
        return match pid > 0 && super::Stand::below(&[held.warden], pid as u32) {
            true => Ok(Outcome::GoesOn),
            false => Err(libc::ESRCH),
        };
    }
    // Where a folder stands in for the cgroup, the sandbox's processes are told by who started whom.
    if !super::cgroup::real(&held.cgroup) {
        return match pid > 0 && super::Stand::has(&held.cgroup, pid as u32) {
            true => Ok(Outcome::GoesOn),
            false => Err(libc::ESRCH),
        };
    }
    let cgroup = fs::read_to_string(format!("/proc/{pid}/cgroup")).map_err(|_| libc::ESRCH)?;
    let within = cgroup.lines().find_map(|line| line.strip_prefix("0::")).ok_or(libc::ESRCH)?;
    let within = Path::new("/sys/fs/cgroup").join(within.trim_start_matches('/'));
    match pid > 0 && within.starts_with(&held.cgroup) {
        true => Ok(Outcome::GoesOn),
        false => Err(libc::ESRCH),
    }
}

/// Whether the call is still waiting for its answer. What was read of its caller's memory is the caller's only
/// when it is: a number may be another process's by now.
fn still(listener: RawFd, call: &Call) -> Result<(), i32> {
    // SAFETY: a file of this process's and a number the kernel reads.
    match unsafe { libc::ioctl(listener, STILL as _, &raw const call.id) } {
        0 => Ok(()),
        _ => Err(libc::ENOENT),
    }
}

/// Bytes of a process's memory, from an address on. Fewer than asked for when the memory ends before.
fn memory(pid: u32, address: u64, length: usize) -> Result<Vec<u8>, i32> {
    use std::os::unix::fs::FileExt;
    // Read as a file: the call that reads another process's memory is one that a container is often refused.
    let theirs = fs::File::open(format!("/proc/{pid}/mem")).map_err(|_| libc::EFAULT)?;
    let mut read = vec![0u8; length];
    let mut have = 0;
    while have < length {
        match theirs.read_at(&mut read[have..], address + have as u64) {
            Ok(0) | Err(_) => break,
            Ok(got) => have += got,
        }
    }
    read.truncate(have);
    if have == 0 { Err(libc::EFAULT) } else { Ok(read) }
}

/// A path as a process handed it to a call.
fn text(pid: u32, address: u64) -> Result<Vec<u8>, i32> {
    let mut read = memory(pid, address, libc::PATH_MAX as usize)?;
    let end = read.iter().position(|byte| *byte == 0).ok_or(libc::ENAMETOOLONG)?;
    read.truncate(end);
    Ok(read)
}

/// The two times a call sets, read from where its argument points.
fn times(pid: u32, address: u64, clock: Clock) -> Result<[libc::timespec; 2], i32> {
    let length = if clock == Clock::Seconds { 16 } else { 32 };
    let read = memory(pid, address, length)?;
    if read.len() < length {
        return Err(libc::EFAULT);
    }
    let number = |at: usize| i64::from_ne_bytes(read[at * 8..at * 8 + 8].try_into().unwrap_or_default());
    let time = |seconds: i64, part: i64| libc::timespec { tv_sec: seconds as _, tv_nsec: part as _ };
    match clock {
        Clock::Seconds => Ok([time(number(0), 0), time(number(1), 0)]),
        Clock::Nano => Ok([time(number(0), number(1)), time(number(2), number(3))]),
        Clock::Micro => match (number(1), number(3)) {
            (first @ 0..1_000_000, second @ 0..1_000_000) => {
                Ok([time(number(0), first * 1000), time(number(2), second * 1000)])
            }
            _ => Err(libc::EINVAL),
        },
    }
}

/// A call about a file: opens what it names as the kernel would have for the caller, and where that is the
/// sandbox's to change, changes it.
fn changed(waits: Waits, pid: u32, args: &[u64; 6], file: &File, held: &Held) -> Result<Outcome, i32> {
    let arg = |at: usize| args[at];
    let flags = file.flags.map_or(0, |at| arg(at) as u32 as i32);
    // With a flag that is not known here, the call would mean something that is not looked at here.
    if flags & !(libc::AT_SYMLINK_NOFOLLOW | libc::AT_EMPTY_PATH) != 0 {
        return Err(libc::EINVAL);
    }
    let follows = match (file.change, file.flags) {
        (Change::Watch(_, events), _) => arg(events) as u32 & WATCH_THE_LINK == 0,
        (_, Some(_)) => flags & libc::AT_SYMLINK_NOFOLLOW == 0,
        (_, None) => file.follows,
    };
    let path = match file.path {
        Some(at) if arg(at) != 0 => Some(text(pid, arg(at))?),
        // Only a call that sets times means the open file itself when it is given no path.
        Some(_) if !matches!(file.change, Change::Times(..)) => return Err(libc::EFAULT),
        _ => None,
    };
    let new_times = match file.change {
        Change::Times(at, clock) if arg(at) != 0 => Some(times(pid, arg(at), clock)?),
        _ => None,
    };
    waits()?;
    // Where the path starts from: the folder the caller is in, or a file it has open.
    let folder = file.folder.map_or(libc::AT_FDCWD, |at| arg(at) as u32 as i32);
    let from = match folder {
        libc::AT_FDCWD => format!("/proc/{pid}/cwd"),
        open => format!("/proc/{pid}/fd/{open}"),
    };
    let itself = |allowed: bool| match (allowed, folder) {
        (false, _) => Err(libc::ENOENT),
        (true, libc::AT_FDCWD) if path.is_none() => Err(libc::EBADF),
        (true, _) => Ok((from.clone().into_bytes(), true)),
    };
    let (name, follows) = match &path {
        None => itself(true)?,
        Some(path) if path.is_empty() => itself(flags & libc::AT_EMPTY_PATH != 0)?,
        Some(path) if path[0] == b'/' => (theirs(pid, path), follows),
        Some(path) => ([from.as_bytes(), b"/", path].concat(), follows),
    };
    let name = CString::new(name).map_err(|_| libc::EINVAL)?;
    let how = libc::O_PATH | libc::O_CLOEXEC | if follows { 0 } else { libc::O_NOFOLLOW };
    // SAFETY: a string that ends in a zero. Nothing of the file is read: it is only held, so that what is looked
    // at and what is changed are one file.
    let opened = unsafe { libc::open(name.as_ptr(), how) };
    if opened < 0 {
        return Err(failed());
    }
    // SAFETY: a file the kernel has just opened for this process.
    let opened = unsafe { OwnedFd::from_raw_fd(opened) };
    let this = format!("/proc/self/fd/{}", opened.as_raw_fd());
    let lies = fs::read_link(&this).map_err(|_| libc::EACCES)?;
    // A watch too is put on the sandbox's own folders alone: on this machine's programs it would tell which of
    // them the rest of the machine opens.
    if !held.write.iter().any(|folder| lies.starts_with(folder)) {
        return Err(libc::EACCES);
    }
    // The caller's folder and its open files were found by its number, which is its own for as long as it waits.
    waits()?;
    // The file that is held, by a name that leads to it and to nothing else.
    let this = CString::new(this).map_err(|_| libc::EINVAL)?;
    // SAFETY: strings that end in a zero, a file of this process's, and times that live for the call.
    let done = unsafe {
        match file.change {
            Change::Mode(mode) => libc::fchmodat(libc::AT_FDCWD, this.as_ptr(), arg(mode) as libc::mode_t, 0),
            Change::Owner(user, group) => {
                libc::fchownat(opened.as_raw_fd(), c"".as_ptr(), arg(user) as u32, arg(group) as u32, libc::AT_EMPTY_PATH)
            }
            Change::Times(..) => {
                let times = new_times.as_ref().map_or(std::ptr::null(), |times| times.as_ptr());
                libc::utimensat(libc::AT_FDCWD, this.as_ptr(), times, 0)
            }
            Change::Watch(watcher, events) => {
                return watch(waits, pid, arg(watcher) as u32 as i32, &this, arg(events) as u32).map(Outcome::Gives);
            }
        }
    };
    if done == 0 { Ok(Outcome::Gives(0)) } else { Err(failed()) }
}

/// Puts a watch on a file for a watcher that the caller has open: the watcher is taken from the caller for as long
/// as that takes, and is given the file that was looked at. Gives the watch's number.
fn watch(waits: Waits, pid: u32, watcher: i32, file: &CString, events: u32) -> Result<i64, i32> {
    // The number that came with the call is a thread's, and a process is held by its first thread's.
    let status = fs::read_to_string(format!("/proc/{pid}/status")).map_err(|_| libc::EBADF)?;
    let process = status.lines().find_map(|line| line.strip_prefix("Tgid:")).and_then(|pid| pid.trim().parse::<i32>().ok());
    let process = process.ok_or(libc::EBADF)?;
    let taken = |number: libc::c_long| match number {
        // SAFETY: a file the kernel has just opened for this process.
        0.. => Ok(unsafe { OwnedFd::from_raw_fd(number as RawFd) }),
        _ => Err(libc::EBADF),
    };
    // SAFETY: numbers alone. What comes back is a file of this process's or an error.
    let holds = taken(unsafe { libc::syscall(libc::SYS_pidfd_open, process, 0) })?;
    let watcher = taken(unsafe { libc::syscall(libc::SYS_pidfd_getfd, holds.as_raw_fd(), watcher, 0) })?;
    waits()?;
    // The name leads to the file itself, so nothing is left to follow.
    // SAFETY: a file of this process's and a string that ends in a zero.
    match unsafe { libc::inotify_add_watch(watcher.as_raw_fd(), file.as_ptr(), events & !WATCH_THE_LINK) } {
        number @ 0.. => Ok(number.into()),
        _ => Err(failed()),
    }
}

/// The folders as the kernel names them, for holding a path against. One that is not there is left out.
pub fn named(folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    folders.into_iter().filter_map(|folder| fs::canonicalize(folder).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    /// A folder that a sandbox may write in and a file beside it that it may not touch, and what the sandbox is
    /// held to. The cgroup is this process's own, so that this process and what it starts count as the sandbox's.
    fn stage(name: &str) -> (PathBuf, Held) {
        let dir = std::env::temp_dir().join(format!("cardboard-calls-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("in/deep")).unwrap();
        fs::create_dir_all(dir.join("read")).unwrap();
        for file in ["in/mine", "in/deep/file", "out", "read/tool"] {
            fs::write(dir.join(file), "x").unwrap();
            fs::set_permissions(dir.join(file), fs::Permissions::from_mode(0o600)).unwrap();
        }
        symlink(dir.join("out"), dir.join("in/to-out")).unwrap();
        symlink("mine", dir.join("in/to-mine")).unwrap();
        let own = fs::read_to_string("/proc/self/cgroup").unwrap();
        let own = own.lines().find_map(|line| line.strip_prefix("0::")).unwrap().trim_start_matches('/').to_string();
        let held = Held { write: named([dir.join("in")]), cgroup: Path::new("/sys/fs/cgroup").join(own), warden: 0 };
        (fs::canonicalize(&dir).unwrap(), held)
    }

    /// A call of this thread's own, as the kernel would hand it over.
    fn call(number: libc::c_long, args: [u64; 6], held: &Held) -> Result<i64, i32> {
        // SAFETY: asks for this thread's number.
        let thread = unsafe { libc::gettid() } as u32;
        match answered(&|| Ok(()), thread, number as i32, &args, held)? {
            Outcome::Gives(value) => Ok(value),
            Outcome::GoesOn => Ok(-1),
        }
    }

    fn text_of(path: &Path) -> CString {
        CString::new(path.as_os_str().as_encoded_bytes()).unwrap()
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().mode() & 0o7777
    }

    const HERE: u64 = libc::AT_FDCWD as u32 as u64;

    #[test]
    fn a_mode_is_changed_in_a_folder_of_the_sandbox_and_nowhere_else() {
        let (dir, held) = stage("mode");
        let chmod = |path: &Path, mode: u32| {
            let path = text_of(path);
            call(libc::SYS_fchmodat, [HERE, path.as_ptr() as u64, mode.into(), 0, 0, 0], &held)
        };
        assert_eq!(chmod(&dir.join("in/mine"), 0o640), Ok(0));
        assert_eq!(mode(&dir.join("in/mine")), 0o640);
        // Outside, by its own name, by a way up and out, and through a link the sandbox made: refused, and as it was.
        for path in ["out", "in/../out", "in/deep/../../out", "in/to-out", "read/tool"] {
            assert_eq!(chmod(&dir.join(path), 0o666), Err(libc::EACCES), "{path}");
        }
        assert_eq!((mode(&dir.join("out")), mode(&dir.join("read/tool"))), (0o600, 0o600));
        // A link to a file of its own is followed, and a way up that stays inside is taken.
        assert_eq!(chmod(&dir.join("in/to-mine"), 0o604), Ok(0));
        assert_eq!(chmod(&dir.join("in/deep/../mine"), 0o644), Ok(0));
        assert_eq!(mode(&dir.join("in/mine")), 0o644);
        assert_eq!(chmod(&dir.join("in/none"), 0o644), Err(libc::ENOENT));
        // From a folder that is open, and of an open file itself.
        let folder = fs::File::open(dir.join("in/deep")).unwrap();
        let from = |path: &CStr, mode: u32| {
            call(libc::SYS_fchmodat, [folder.as_raw_fd() as u64, path.as_ptr() as u64, mode.into(), 0, 0, 0], &held)
        };
        assert_eq!(from(c"file", 0o611), Ok(0));
        assert_eq!(mode(&dir.join("in/deep/file")), 0o611);
        assert_eq!(from(c"../../out", 0o611), Err(libc::EACCES));
        let (mine, out) = (fs::File::open(dir.join("in/mine")).unwrap(), fs::File::open(dir.join("out")).unwrap());
        assert_eq!(call(libc::SYS_fchmod, [mine.as_raw_fd() as u64, 0o700, 0, 0, 0, 0], &held), Ok(0));
        assert_eq!(call(libc::SYS_fchmod, [out.as_raw_fd() as u64, 0o700, 0, 0, 0, 0], &held), Err(libc::EACCES));
        assert_eq!((mode(&dir.join("in/mine")), mode(&dir.join("out"))), (0o700, 0o600));
        // A path that is no address, and a call that stopped waiting while it was read.
        assert_eq!(call(libc::SYS_fchmodat, [HERE, 8, 0o600, 0, 0, 0], &held), Err(libc::EFAULT));
        let path = text_of(&dir.join("in/mine"));
        // SAFETY: asks for this thread's number.
        let thread = unsafe { libc::gettid() } as u32;
        let gone = answered(
            &|| Err(libc::ENOENT),
            thread,
            libc::SYS_fchmodat as i32,
            &[HERE, path.as_ptr() as u64, 0, 0, 0, 0],
            &held,
        );
        assert!(matches!(gone, Err(libc::ENOENT)));
        assert_eq!(mode(&dir.join("in/mine")), 0o700);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_owner_and_times_are_changed_in_a_folder_of_the_sandbox_and_nowhere_else() {
        let (dir, held) = stage("times");
        let times = [libc::timespec { tv_sec: 5, tv_nsec: 6 }, libc::timespec { tv_sec: 7, tv_nsec: 8 }];
        let set = |path: &Path, flags: i32| {
            let path = text_of(path);
            call(libc::SYS_utimensat, [HERE, path.as_ptr() as u64, times.as_ptr() as u64, flags as u64, 0, 0], &held)
        };
        let written = |path: &Path| fs::symlink_metadata(path).map(|is| (is.mtime(), is.mtime_nsec())).unwrap();
        assert_eq!(set(&dir.join("in/mine"), 0), Ok(0));
        assert_eq!(written(&dir.join("in/mine")), (7, 8));
        assert_eq!(set(&dir.join("out"), 0), Err(libc::EACCES));
        assert_eq!(set(&dir.join("in/to-out"), 0), Err(libc::EACCES));
        assert_ne!(written(&dir.join("out")), (7, 8));
        // The link itself is the sandbox's, wherever it leads.
        assert_eq!(set(&dir.join("in/to-out"), libc::AT_SYMLINK_NOFOLLOW), Ok(0));
        assert_eq!(written(&dir.join("in/to-out")), (7, 8));
        assert_ne!(written(&dir.join("out")), (7, 8));
        // A flag that is not known here is not guessed at.
        assert_eq!(set(&dir.join("in/mine"), 0x800), Err(libc::EINVAL));
        // Of an open file, with no path, and with no times, which means now.
        let (mine, out) = (fs::File::open(dir.join("in/deep/file")).unwrap(), fs::File::open(dir.join("out")).unwrap());
        assert_eq!(call(libc::SYS_utimensat, [mine.as_raw_fd() as u64, 0, times.as_ptr() as u64, 0, 0, 0], &held), Ok(0));
        assert_eq!(written(&dir.join("in/deep/file")), (7, 8));
        assert_eq!(call(libc::SYS_utimensat, [mine.as_raw_fd() as u64, 0, 0, 0, 0, 0], &held), Ok(0));
        assert!(written(&dir.join("in/deep/file")).0 > 1_000_000_000);
        assert_eq!(call(libc::SYS_utimensat, [out.as_raw_fd() as u64, 0, 0, 0, 0, 0], &held), Err(libc::EACCES));
        assert_eq!(call(libc::SYS_utimensat, [HERE, 0, 0, 0, 0, 0], &held), Err(libc::EBADF));
        // The older ways of writing two times down.
        let seconds = [11i64, 12];
        let micro = [21i64, 500_000, 22, 250_000];
        assert_eq!(
            super::times(std::process::id(), seconds.as_ptr() as u64, Clock::Seconds).map(|t| (t[0].tv_sec, t[1].tv_sec)),
            Ok((11, 12))
        );
        assert_eq!(
            super::times(std::process::id(), micro.as_ptr() as u64, Clock::Micro).map(|t| (t[1].tv_sec, t[1].tv_nsec)),
            Ok((22, 250_000_000))
        );
        let wrong = [21i64, 1_000_000, 22, 0];
        assert!(matches!(super::times(std::process::id(), wrong.as_ptr() as u64, Clock::Micro), Err(libc::EINVAL)));
        // An owner: to the group this process is in already, which the kernel allows anybody.
        // SAFETY: asks for two numbers.
        let (nobody, group) = (u32::MAX as u64, unsafe { libc::getgid() } as u64);
        let own = |path: &Path, flags: i32| {
            let path = text_of(path);
            call(libc::SYS_fchownat, [HERE, path.as_ptr() as u64, nobody, group, flags as u64, 0], &held)
        };
        assert_eq!(own(&dir.join("in/mine"), 0), Ok(0));
        assert_eq!(own(&dir.join("out"), 0), Err(libc::EACCES));
        assert_eq!(own(&dir.join("in/to-out"), 0), Err(libc::EACCES));
        assert_eq!(own(&dir.join("in/to-out"), libc::AT_SYMLINK_NOFOLLOW), Ok(0));
        // An open file by an empty path, where the flag for that is given, and not without it.
        let empty = |file: &fs::File, flags: i32| {
            call(libc::SYS_fchownat, [file.as_raw_fd() as u64, c"".as_ptr() as u64, nobody, group, flags as u64, 0], &held)
        };
        assert_eq!(empty(&mine, libc::AT_EMPTY_PATH), Ok(0));
        assert_eq!(empty(&mine, 0), Err(libc::ENOENT));
        assert_eq!(empty(&out, libc::AT_EMPTY_PATH), Err(libc::EACCES));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_watch_is_put_on_what_the_sandbox_may_read_and_on_nothing_else() {
        let (dir, held) = stage("watch");
        // SAFETY: opens a watcher, which is closed when the test ends.
        let watcher = unsafe { OwnedFd::from_raw_fd(libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK)) };
        let watch = |path: &Path, events: u32| {
            let path = text_of(path);
            call(
                libc::SYS_inotify_add_watch,
                [watcher.as_raw_fd() as u64, path.as_ptr() as u64, events.into(), 0, 0, 0],
                &held,
            )
        };
        let made = watch(&dir.join("in"), libc::IN_CREATE);
        assert!(matches!(made, Ok(1..)), "{made:?}");
        for path in ["", "out", "in/to-out", "in/..", "read"] {
            assert_eq!(watch(&dir.join(path), libc::IN_CREATE | libc::IN_OPEN), Err(libc::EACCES), "{path}");
        }
        // The link itself, when that is asked for.
        assert!(matches!(watch(&dir.join("in/to-out"), libc::IN_ATTRIB | libc::IN_DONT_FOLLOW), Ok(1..)));
        // What is made in the folder is told to the watcher the caller holds, by the number that was given.
        fs::write(dir.join("in/fresh"), "").unwrap();
        let mut event = [0u8; 64];
        // SAFETY: reads into room of this function's own.
        let read = unsafe { libc::read(watcher.as_raw_fd(), event.as_mut_ptr().cast(), event.len()) };
        assert!(read >= 16, "nothing was told");
        assert_eq!(i64::from(i32::from_ne_bytes(event[..4].try_into().unwrap())), made.unwrap());
        assert_eq!(&event[16..21], b"fresh");
        // A file that is no watcher.
        let file = fs::File::open(dir.join("in/mine")).unwrap();
        let path = text_of(&dir.join("in"));
        let asked =
            call(libc::SYS_inotify_add_watch, [file.as_raw_fd() as u64, path.as_ptr() as u64, 0x100, 0, 0, 0], &held);
        assert_eq!(asked, Err(libc::EINVAL));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_process_of_the_sandbox_is_the_kernels_to_answer_for_and_any_other_is_not_there() {
        let (dir, held) = stage("process");
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        // Until it has become the program it was started as, it is this program still, which is never the
        // sandbox's own.
        let this = std::env::current_exe().unwrap();
        while fs::read_link(format!("/proc/{}/exe", child.id())).is_ok_and(|exe| exe == this) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let limit = |pid: u64, held: &Held| call(libc::SYS_prlimit64, [pid, 7, 0, 0, 0, 0], held);
        // -1 stands for a call that goes on to the kernel.
        assert_eq!(limit(child.id().into(), &held), Ok(-1));
        assert_eq!(limit(u64::from(u32::MAX), &held), Err(libc::ESRCH));
        assert_eq!(limit(0x7fff_fff0, &held), Err(libc::ESRCH));
        // The same process, seen from a sandbox whose cgroup is another.
        let other = Held { write: vec![], cgroup: held.cgroup.join("not-this-one"), warden: 0 };
        // With a warden, the sandbox's processes are those below it: here this process stands for the warden. It
        // is not one of them itself, and neither is anything that is not below it.
        let warded = Held { write: vec![], cgroup: other.cgroup.clone(), warden: std::process::id() };
        assert_eq!(limit(child.id().into(), &warded), Ok(-1));
        assert_eq!(limit(std::process::id().into(), &warded), Err(libc::ESRCH));
        assert_eq!(limit(1, &warded), Err(libc::ESRCH));
        let elsewhere = Held { write: vec![], cgroup: held.cgroup.clone(), warden: child.id() };
        assert_eq!(limit(child.id().into(), &elsewhere), Err(libc::ESRCH));
        assert_eq!(limit(child.id().into(), &other), Err(libc::ESRCH));
        assert_eq!(limit(1, &other), Err(libc::ESRCH));
        // How a process is scheduled: of one process that is the sandbox's, and of no group and no user.
        let priority = |kind: u64, who: u64| call(libc::SYS_setpriority, [kind, who, 5, 0, 0, 0], &held);
        assert_eq!(priority(libc::PRIO_PROCESS as u64, child.id().into()), Ok(-1));
        let elsewhere = call(libc::SYS_setpriority, [libc::PRIO_PROCESS as u64, child.id().into(), 5, 0, 0, 0], &other);
        assert_eq!(elsewhere, Err(libc::ESRCH));
        assert_eq!(priority(libc::PRIO_PGRP as u64, 0), Err(libc::EPERM));
        assert_eq!(priority(libc::PRIO_USER as u64, 0), Err(libc::EPERM));
        // A call that is not among those that are handed here.
        assert_eq!(call(libc::SYS_getpid, [0; 6], &held), Err(libc::ENOSYS));
        // What ended is let go of when it is the sandbox's, and is not the command itself or anybody else's.
        child.kill().unwrap();
        let ended = || fs::read_to_string(format!("/proc/{}/stat", child.id())).is_ok_and(|stat| stat.contains(") Z"));
        let began = Instant::now();
        while !ended() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let_go(child.id(), &held);
        let_go(0, &other);
        assert!(ended(), "the command was let go of, or another sandbox's process was");
        let_go(0, &held);
        assert!(!Path::new(&format!("/proc/{}", child.id())).exists(), "what ended was not let go of");
        // Nothing is left to wait for, which is the point.
        assert!(child.wait().is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_path_into_a_processes_own_entry_is_read_as_the_callers() {
        assert_eq!(theirs(41, b"/proc/self/fd/3"), b"/proc/41/fd/3");
        assert_eq!(theirs(41, b"/proc/thread-self/cwd"), b"/proc/41/cwd");
        assert_eq!(theirs(41, b"/proc/self"), b"/proc/41");
        for other in [&b"/proc/selfish/fd/3"[..], b"/proc/1/fd/3", b"proc/self/fd/3", b"/home/proc/self"] {
            assert_eq!(theirs(41, other), other);
        }
    }
}

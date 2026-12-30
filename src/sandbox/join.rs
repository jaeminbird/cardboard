//! A second command in a sandbox that is already there: it joins the first one's cgroup and namespaces, so it sees
//! the same files and ports and counts against the same limits, and it ends with the sandbox when the first command
//! does.

use super::during;
use super::proxy::pass;
use std::fs::{self, File};
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The kernel's request for the user namespace around a user namespace.
const PARENT: libc::c_ulong = 0xb702;

/// The process that the sandbox's command runs in, by its number out here.
pub(super) fn command_process(cgroup: &Path) -> Result<u32, String> {
    let began = Instant::now();
    loop {
        match now_in(cgroup) {
            Err(_) if cgroup.exists() && began.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(5))
            }
            found => return found,
        }
    }
}

fn now_in(cgroup: &Path) -> Result<u32, String> {
    let mut found: Option<(usize, u32)> = None;
    for pid in super::cgroup::processes(cgroup)? {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let Some(numbers) = status.lines().find_map(|l| l.strip_prefix("NSpid:")) else { continue };
        let numbers: Vec<&str> = numbers.split_whitespace().collect();
        if numbers.last() == Some(&"2") && numbers.len() > found.map_or(1, |(depth, _)| depth) {
            found = Some((numbers.len(), pid));
        }
    }
    found.map(|(_, pid)| pid).ok_or_else(|| "its sandbox is not up yet, or just ended".to_string())
}

fn enter(namespace: &File, kind: libc::c_int) -> bool {
    // SAFETY: setns is given an open file and changes only this process.
    unsafe { libc::setns(namespace.as_raw_fd(), kind) == 0 }
}

/// A namespace that a request about another one names, such as the user namespace around it.
fn related(namespace: &File, request: libc::c_ulong) -> Option<File> {
    // SAFETY: the request takes no argument and answers with a new open file, or with -1.
    let fd = unsafe { libc::ioctl(namespace.as_raw_fd(), request as _) };
    // SAFETY: a file the kernel has just opened for this process, owned by nobody yet.
    (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
}

/// Every kind of namespace a sandbox has besides its user namespaces.
const ALL: [(&str, libc::c_int); 6] = [
    ("net", libc::CLONE_NEWNET),
    ("ipc", libc::CLONE_NEWIPC),
    ("uts", libc::CLONE_NEWUTS),
    ("cgroup", libc::CLONE_NEWCGROUP),
    ("pid", libc::CLONE_NEWPID),
    ("mnt", libc::CLONE_NEWNS),
];

/// The way into a process's namespaces: its user namespaces from the outermost that this process is not in, and
/// those of the other kinds asked for that differ from this process's own.
struct Way {
    users: Vec<File>,
    others: Vec<(&'static str, libc::c_int, File)>,
}

impl Way {
    fn to(pid: u32, kinds: &[(&'static str, libc::c_int)]) -> Result<Way, String> {
        let open =
            |kind: &str| File::open(format!("/proc/{pid}/ns/{kind}")).map_err(during(format!("its {kind} namespace")));
        let mut others = vec![];
        for (kind, flag) in kinds {
            let (theirs, ours) = (open(kind)?, File::open(format!("/proc/self/ns/{kind}")).map_err(during(kind))?);
            let same = |a: &File, b: &File| a.metadata().ok().map(|m| m.ino()) == b.metadata().ok().map(|m| m.ino());
            if !same(&theirs, &ours) {
                others.push((*kind, *flag, theirs));
            }
        }
        let ours = File::open("/proc/self/ns/user").and_then(|own| own.metadata()).map_err(during("user namespace"))?;
        let mut users = vec![open("user")?];
        while let Some(around) = related(&users[0], PARENT) {
            if around.metadata().is_ok_and(|m| m.ino() == ours.ino()) {
                break;
            }
            users.insert(0, around);
        }
        Ok(Way { users, others })
    }

    /// Enters them.
    fn go(mut self) -> Result<(), String> {
        for user in &self.users {
            if !enter(user, libc::CLONE_NEWUSER) {
                return Err(format!("its user namespace can't be entered: {}", std::io::Error::last_os_error()));
            }
            self.others.retain(|(_, flag, namespace)| !enter(namespace, *flag));
        }
        match self.others.first() {
            Some((kind, _, _)) => Err(format!("its {kind} namespace can't be entered: {}", std::io::Error::last_os_error())),
            None => Ok(()),
        }
    }
}

/// Listens on a port of this machine and passes every connection on to a port in the sandbox whose cgroup this is,
/// until that sandbox is gone.
pub fn forward(cgroup: &Path, inside: u16, outside: u16, ready: impl FnOnce(u16)) -> Result<(), String> {
    let pid = command_process(cgroup)?;
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, outside)).map_err(|e| format!("port {outside} of this machine: {e}"))?;
    let port = listener.local_addr().map_err(during("the port"))?.port();
    let way = Way::to(pid, &[("net", libc::CLONE_NEWNET)])?;
    if command_process(cgroup)? != pid {
        return Err("its sandbox ended meanwhile".into());
    }
    way.go()?;
    ready(port);
    let _ = listener.set_nonblocking(true);
    let busy = Arc::new(AtomicUsize::new(0));
    loop {
        if !cgroup.exists() {
            return Ok(());
        }
        let full = busy.load(Ordering::Relaxed) >= 128;
        let mut wait = [libc::pollfd { fd: listener.as_raw_fd(), events: if full { 0 } else { libc::POLLIN }, revents: 0 }];
        // SAFETY: the one entry is this function's own. It looks again a little later either way.
        unsafe { libc::poll(wait.as_mut_ptr(), 1, 250) };
        let Ok((client, _)) = listener.accept() else { continue };
        let _ = client.set_nonblocking(false);
        let done = busy.clone();
        busy.fetch_add(1, Ordering::Relaxed);
        let one = move || {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, inside));
            if let Ok(there) = TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
                let (client, there) = (&client, &there);
                std::thread::scope(|both| {
                    both.spawn(|| pass(client, there));
                    pass(there, client);
                });
            }
            done.fetch_sub(1, Ordering::Relaxed);
        };
        if std::thread::Builder::new().stack_size(128 << 10).spawn(one).is_err() {
            busy.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// Drops every capability, for good: the command is to be what the first one is, an ordinary program of this user,
/// under the same filter on what it may ask the kernel for.
fn plain(filter: &[super::filter::Step]) -> std::io::Result<()> {
    // SAFETY: only async-signal-safe calls, on numbers and on two arrays that live through the call.
    unsafe {
        libc::setsid();
        super::tty::take();
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        for capability in 0..64 {
            libc::prctl(libc::PR_CAPBSET_DROP, capability, 0, 0, 0);
        }
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
        let (header, none) = ([0x2008_0522u32, 0], [0u32; 6]);
        if libc::syscall(libc::SYS_capset, header.as_ptr(), none.as_ptr()) != 0
            || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    super::filter::put_on(filter)
}

/// The command this process started in a sandbox it joined, by its number, or less than none for its whole group, and
/// how many stops have come.
static JOINED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static STOPS: AtomicUsize = AtomicUsize::new(0);

/// A stop that is sent to this process is passed on to its command, which is the one that was meant.
extern "C" fn pass_on(signal: libc::c_int) {
    let command = JOINED.load(Ordering::Relaxed);
    let again = STOPS.fetch_add(1, Ordering::Relaxed) > 0;
    if command != 0 {
        // SAFETY: kill is allowed in a signal handler, and the number is this process's own child's, or its group's.
        unsafe { libc::kill(command, if again { libc::SIGKILL } else { signal }) };
    }
    if command < 0 && !again && !OVER_TIME.load(Ordering::Relaxed) {
        let handler = time_is_over as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY: calls that are allowed in a signal handler. The ten seconds of a stop take the place of its time.
        unsafe {
            libc::signal(libc::SIGALRM, handler);
            libc::alarm(super::TO_END as libc::c_uint / 1000);
        }
    }
}

/// Why a command did not run in a sandbox that it was to join.
pub enum NotJoined {
    /// The sandbox ended before the command was in it, and nothing has changed for this process.
    Gone(String),
    Failed(String),
}

impl From<String> for NotJoined {
    fn from(why: String) -> NotJoined {
        NotJoined::Failed(why)
    }
}

/// How a command that joined a sandbox ended.
pub struct Joined {
    /// Its exit code, or 128 and the signal that ended it.
    pub code: i32,
    /// The megabytes the sandbox may hold, when something in it was stopped for going over them meanwhile.
    pub over_memory: Option<u64>,
    /// It was told to end for taking longer than it may.
    pub over_time: bool,
}

/// Whether the time of the command this process waits for is over.
static OVER_TIME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The first time the command is told to end, and ten seconds later it is ended.
extern "C" fn time_is_over(_: libc::c_int) {
    let command = JOINED.load(Ordering::Relaxed);
    if command < 0 && STOPS.load(Ordering::Relaxed) > 0 && !OVER_TIME.load(Ordering::Relaxed) {
        // SAFETY: as below. The command was stopped, and this is the end of the ten seconds it had.
        unsafe { libc::kill(command, libc::SIGKILL) };
        return;
    }
    let again = OVER_TIME.swap(true, Ordering::Relaxed);
    if command != 0 {
        // SAFETY: kill and alarm are allowed in a signal handler, and the number is this process's own child's, or its
        // group's.
        unsafe {
            libc::kill(command, if again { libc::SIGKILL } else { libc::SIGTERM });
            libc::alarm(super::TO_END as libc::c_uint / 1000);
        }
    }
}

/// Gives the command this process has started and waits for so many seconds. A process that has entered another's
/// namespaces can start no thread, so the kernel's own alarm is what tells it.
pub(super) fn time(command: u32, seconds: Option<u64>) {
    JOINED.store(command as i32, Ordering::Relaxed);
    let handler = time_is_over as extern "C" fn(libc::c_int) as libc::sighandler_t;
    if let Some(seconds) = seconds {
        // SAFETY: the handler makes only calls that are allowed in one.
        unsafe {
            libc::signal(libc::SIGALRM, handler);
            libc::alarm(seconds.min(libc::c_uint::MAX as u64) as libc::c_uint);
        }
    }
}

/// The command is over: whether its time was before that.
pub(super) fn timed() -> bool {
    // SAFETY: takes back this process's own alarm.
    unsafe { libc::alarm(0) };
    JOINED.store(0, Ordering::Relaxed);
    OVER_TIME.load(Ordering::Relaxed)
}

/// How often something in a cgroup was stopped for memory.
fn stopped_for_memory(events: &File) -> u64 {
    let mut text = [0u8; 512];
    let n = events.read_at(&mut text, 0).unwrap_or(0);
    let text = String::from_utf8_lossy(&text[..n]);
    text.lines().find_map(|l| l.strip_prefix("oom_kill ")?.trim().parse().ok()).unwrap_or(0)
}

/// What one read gives of a process's command line, which is one program's: a second read would go on in the words
/// of whatever program the process has become meanwhile.
fn in_one_read(mut line: impl Read) -> Option<Vec<u8>> {
    let mut words = vec![0u8; 64 << 10];
    let n = line.read(&mut words).ok().filter(|n| *n > 0)?;
    words.truncate(n);
    Some(words)
}

/// Runs a command in the sandbox whose cgroup this is, with the first command's variables and these on top, and
/// waits for it, for so many seconds at most where that is limited.
pub fn join(
    cgroup: &Path,
    work: &Path,
    env: &[(String, String)],
    command: &[String],
    seconds: Option<u64>,
    up: Option<File>,
) -> Result<Joined, NotJoined> {
    super::keep_files_back();
    let (program, args) = command.split_first().ok_or("no command".to_string())?;
    let terminal = super::tty::Terminal::open();
    let pid = command_process(cgroup).map_err(NotJoined::Gone)?;
    let gone = |why: String| match command_process(cgroup) {
        Ok(now) if now == pid => NotJoined::Failed(why),
        _ => NotJoined::Gone(why),
    };
    let began = Instant::now();
    let words = |pid: u32| File::open(format!("/proc/{pid}/cmdline")).ok().and_then(in_one_read);
    let not_yet = |pid: u32| {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let said = |key: &str| status.lines().find_map(|line| line.strip_prefix(key)).map(str::trim);
        let started_by = said("PPid:").and_then(|number| number.parse::<u32>().ok());
        match words(pid) {
            Some(its) => its.starts_with(b"/run/inside\0") || started_by.and_then(words).is_some_and(|theirs| theirs == its),
            None => said("State:").is_some_and(|state| !state.starts_with('Z')),
        }
    };
    while not_yet(pid) && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    let way = Way::to(pid, &ALL).map_err(gone)?;
    let mut given = vec![];
    let variables = File::open(format!("/proc/{pid}/environ")).map_err(during("its variables")).map_err(gone)?;
    let map = fs::read_to_string(format!("/proc/{pid}/uid_map")).unwrap_or_default();
    let root_inside = map.split_whitespace().next() == Some("0");
    variables.take(1 << 20).read_to_end(&mut given).map_err(during("its variables")).map_err(gone)?;
    if command_process(cgroup).map_err(NotJoined::Gone)? != pid {
        return Err(NotJoined::Gone("its sandbox ended meanwhile".into()));
    }
    let given: Vec<(String, String)> = given
        .split(|b| *b == 0)
        .filter_map(|pair| String::from_utf8_lossy(pair).split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect();
    let events = File::open(cgroup.join("memory.events")).map_err(during("memory.events")).map_err(gone)?;
    let limit = fs::read_to_string(cgroup.join("memory.max")).ok().and_then(|m| m.trim().parse::<u64>().ok());
    let before = stopped_for_memory(&events);
    // SAFETY: changes a flag of this process.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    let _written = match super::cgroup::real(cgroup) {
        true => {
            let itself = std::process::id().to_string();
            fs::write(cgroup.join("cgroup.procs"), itself).map_err(during("joining its cgroup")).map_err(gone)?;
            None
        }
        false => Some(super::Stand::joined(cgroup)?),
    };
    way.go()?;
    let mut c = Command::new(program);
    c.args(args).env_clear().envs(given).envs(env.iter().cloned()).current_dir(work);
    if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
        c.envs(std::env::var("TERM").ok().map(|kind| ("TERM", kind)));
    }
    let filter = super::filter::here(root_inside);
    // SAFETY: `plain` keeps to what may be called between fork and exec.
    unsafe { c.pre_exec(move || plain(&filter)) };
    let mut child = match c.spawn() {
        Ok(child) => child,
        Err(e) => {
            drop(terminal);
            eprintln!("{program}: {e}");
            return Ok(Joined { code: 127, over_memory: None, over_time: false });
        }
    };
    time(child.id(), seconds);
    if up.is_some() {
        JOINED.store(-(child.id() as i32), Ordering::Relaxed);
    }
    let handler = pass_on as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only sends a signal to a process by its number.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(signal, handler);
        }
    }
    if let Some(up) = &up {
        let _ = up.set_len(0);
    }
    if let Some(terminal) = &terminal {
        terminal.pass(child.id());
    }
    let status = loop {
        match child.wait() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            status => break status,
        }
    };
    if up.is_some() {
        let told = || STOPS.load(Ordering::Relaxed) > 0 || OVER_TIME.load(Ordering::Relaxed);
        let (began, most) = (Instant::now(), Duration::from_millis(super::TO_END as u64));
        // SAFETY: asks whether anything is left in the group that this process's own child began.
        let left = || unsafe { libc::kill(-(child.id() as libc::pid_t), 0) } == 0;
        while told() && STOPS.load(Ordering::Relaxed) < 2 && left() && began.elapsed() < most {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let over_time = timed();
    if up.is_some() {
        // SAFETY: a signal to the group that this process's own child began, which is its number until the last of it ends.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    drop(terminal);
    let status = status.map_err(during("waiting for the command"))?;
    let over_memory = limit.filter(|_| stopped_for_memory(&events) > before).map(|bytes| bytes >> 20);
    Ok(Joined { code: status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)), over_memory, over_time })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process that becomes another program between one read of its command line and the next.
    struct Becomes(Vec<&'static [u8]>);

    impl Read for Becomes {
        fn read(&mut self, room: &mut [u8]) -> std::io::Result<usize> {
            let now = if self.0.is_empty() { &[][..] } else { self.0.remove(0) };
            room[..now.len()].copy_from_slice(now);
            Ok(now.len())
        }
    }

    #[test]
    fn a_command_line_is_never_the_words_of_two_programs() {
        let becomes = Becomes(vec![b"bwrap\0--unshare-pid\0", b"--\0sleep\0"]);
        assert_eq!(in_one_read(becomes).as_deref(), Some(&b"bwrap\0--unshare-pid\0"[..]));
        assert_eq!(in_one_read(Becomes(vec![])), None);
    }
}

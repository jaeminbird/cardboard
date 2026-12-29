//! A second command in a sandbox that is already there: it joins the first one's cgroup and namespaces, so it sees the
//! same files and ports and counts against the same limits, and it ends with the sandbox when the first command does.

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

/// The process that the sandbox's command runs in, by its number out here. In the sandbox it is number 2: number 1 is
/// bubblewrap, and the helper that starts the command becomes the command.
pub(super) fn command_process(cgroup: &Path) -> Result<u32, String> {
    // A sandbox that was asked for a moment ago is waited for: its cgroup is there before its command is.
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
    let procs = fs::read_to_string(cgroup.join("cgroup.procs")).map_err(during("cgroup.procs"))?;
    let mut found: Option<(usize, u32)> = None;
    for pid in procs.lines().filter_map(|l| l.trim().parse::<u32>().ok()) {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let Some(numbers) = status.lines().find_map(|l| l.strip_prefix("NSpid:")) else { continue };
        let numbers: Vec<&str> = numbers.split_whitespace().collect();
        // The deepest one counts: with a network, the sandbox stands inside another program's namespaces.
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

/// The way into a process's namespaces: its user namespaces from the outermost that this process is not in, and those
/// of the other kinds asked for that differ from this process's own.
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

    /// Enters them. Each of the other namespaces belongs to one of the user namespaces and can be entered only from
    /// there, so each is tried after every step inwards. This process must not have started a thread.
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
/// until that sandbox is gone. The socket that listens is made here first. Then this process enters the sandbox's
/// network, where every connection it makes from then on begins. `ready` is called once it listens, with the port.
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
        // The cgroup goes when the sandbox's command has ended. Its path is still this machine's.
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
        // Version 3 of the call: a header, then two sets of three masks, all empty.
        let (header, none) = ([0x2008_0522u32, 0], [0u32; 6]);
        if libc::syscall(libc::SYS_capset, header.as_ptr(), none.as_ptr()) != 0
            || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    super::filter::put_on(filter)
}

/// The command this process started in a sandbox it joined, by its number, and how many stops have come.
static JOINED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
static STOPS: AtomicUsize = AtomicUsize::new(0);

/// A stop that is sent to this process is passed on to its command, which is the one that was meant. A second one
/// ends the command whatever it does about the first.
extern "C" fn pass_on(signal: libc::c_int) {
    let command = JOINED.load(Ordering::Relaxed);
    let again = STOPS.fetch_add(1, Ordering::Relaxed) > 0;
    if command > 0 {
        // SAFETY: kill is allowed in a signal handler, and the number is this process's own child's.
        unsafe { libc::kill(command, if again { libc::SIGKILL } else { signal }) };
    }
}

/// How a command that joined a sandbox ended.
pub struct Joined {
    /// Its exit code, or 128 and the signal that ended it.
    pub code: i32,
    /// The megabytes the sandbox may hold, when something in it was stopped for going over them meanwhile.
    pub over_memory: Option<u64>,
}

/// How often something in a cgroup was stopped for memory. Read through a file that was opened while the cgroup could
/// still be seen from here.
fn stopped_for_memory(events: &File) -> u64 {
    let mut text = [0u8; 512];
    let n = events.read_at(&mut text, 0).unwrap_or(0);
    let text = String::from_utf8_lossy(&text[..n]);
    text.lines().find_map(|l| l.strip_prefix("oom_kill ")?.trim().parse().ok()).unwrap_or(0)
}

/// Runs a command in the sandbox whose cgroup this is, with the first command's variables and these on top, and waits
/// for it. It starts in `work`, where the sandbox shows what it works on. This process must be able to move itself
/// into that cgroup, and must not have started a thread.
pub fn join(cgroup: &Path, work: &Path, env: &[(String, String)], command: &[String]) -> Result<Joined, String> {
    let (program, args) = command.split_first().ok_or("no command")?;
    // Before anything else is opened, and while this process is still outside the sandbox: the sandbox ends this
    // process with itself, and what watches the terminal is then the one to put it back.
    let terminal = super::tty::Terminal::open();
    let pid = command_process(cgroup)?;
    // The first program in a sandbox is this one's helper, which becomes the command once the sandbox is ready: its
    // way out, and who answers for names in it. A command that joins waits for that moment, or it would find the
    // sandbox half made.
    // And before it is that helper, for a moment, it is still bubblewrap, which started it: a process is the
    // program that started it until it has become its own, and is told from the command by having the very words
    // of the process that started it.
    let began = Instant::now();
    let words = |pid: u32| fs::read(format!("/proc/{pid}/cmdline")).ok().filter(|words| !words.is_empty());
    let not_yet = |pid: u32| {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let said = |key: &str| status.lines().find_map(|line| line.strip_prefix(key)).map(str::trim);
        let started_by = said("PPid:").and_then(|number| number.parse::<u32>().ok());
        match words(pid) {
            Some(its) => its.starts_with(b"/run/inside\0") || started_by.and_then(words).is_some_and(|theirs| theirs == its),
            // Between two programs a process has no words for an instant. One that has ended has none either, and
            // is not waited for.
            None => said("State:").is_some_and(|state| !state.starts_with('Z')),
        }
    };
    while not_yet(pid) && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    let way = Way::to(pid, &ALL)?;
    // What the first command was given: its PATH and tools, its proxy, what --env passed it.
    // No more of them than a megabyte: the command in the sandbox decides how long they are.
    let mut given = vec![];
    let variables = File::open(format!("/proc/{pid}/environ")).map_err(during("its variables"))?;
    // In a sandbox whose one user is root, a command that joins is root too, and is answered as root is. Read
    // while this process is still out here, where the sandbox's processes can be seen by their numbers.
    let map = fs::read_to_string(format!("/proc/{pid}/uid_map")).unwrap_or_default();
    let root_inside = map.split_whitespace().next() == Some("0");
    variables.take(1 << 20).read_to_end(&mut given).map_err(during("its variables"))?;
    if command_process(cgroup)? != pid {
        return Err("its sandbox ended meanwhile".into());
    }
    let given: Vec<(String, String)> = given
        .split(|b| *b == 0)
        .filter_map(|pair| String::from_utf8_lossy(pair).split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect();
    let events = File::open(cgroup.join("memory.events")).map_err(during("memory.events"))?;
    let limit = fs::read_to_string(cgroup.join("memory.max")).ok().and_then(|m| m.trim().parse::<u64>().ok());
    let before = stopped_for_memory(&events);
    // From here on a program in the sandbox may be able to see this process and the one it starts. Neither may be
    // read by it: they hold the variables of the shell that ran this program until the command takes their place.
    // SAFETY: changes a flag of this process.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    // Into the cgroup first, while its path can still be seen: from here on this process counts against the limits.
    fs::write(cgroup.join("cgroup.procs"), std::process::id().to_string()).map_err(during("joining its cgroup"))?;
    way.go()?;
    let mut c = Command::new(program);
    c.args(args).env_clear().envs(given).envs(env.iter().cloned()).current_dir(work);
    if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
        // The first command may have had no terminal, and then knows of no kind of one.
        c.envs(std::env::var("TERM").ok().map(|kind| ("TERM", kind)));
    }
    // Made here: between fork and exec nothing may ask for memory.
    let filter = super::filter::here(root_inside);
    // SAFETY: `plain` keeps to what may be called between fork and exec.
    unsafe { c.pre_exec(move || plain(&filter)) };
    // Entering a process namespace only counts for children, so the command is one. It ends with this process.
    let mut child = match c.spawn() {
        Ok(child) => child,
        Err(e) => {
            drop(terminal);
            eprintln!("{program}: {e}");
            return Ok(Joined { code: 127, over_memory: None });
        }
    };
    JOINED.store(child.id() as i32, Ordering::Relaxed);
    let handler = pass_on as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only sends a signal to a process by its number.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(signal, handler);
        }
    }
    if let Some(terminal) = &terminal {
        terminal.pass(child.id());
    }
    // A signal that is passed on cuts the wait short, and the wait is taken up again.
    let status = loop {
        match child.wait() {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            status => break status,
        }
    };
    drop(terminal);
    let status = status.map_err(during("waiting for the command"))?;
    let over_memory = limit.filter(|_| stopped_for_memory(&events) > before).map(|bytes| bytes >> 20);
    Ok(Joined { code: status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)), over_memory })
}

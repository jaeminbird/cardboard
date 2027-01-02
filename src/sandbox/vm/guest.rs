//! The side in the machine: the first program of its kernel, which is this program. It makes the system ready and runs the
//! commands it is asked for, each as the box's user, under the filter that every box has.

use super::talk::{self, End, Kind, May, Plan, hear, number, say};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Where the box's commands are counted and limited.
const COMMANDS: &str = "/dev/cardboard/box";

/// The groups of this machine, in a folder that no command of the box can look into.
const GROUPS: &str = "/dev/cardboard";

/// The host's number on the line between the two.
const HOST: u32 = 2;

/// How long the reason for which a machine did not come up has to be read out here, before the machine is gone.
const TO_BE_READ: Duration = Duration::from_millis(200);

/// What the kernel of the machine starts.
pub fn main() -> i32 {
    // SAFETY: only reads a number.
    if unsafe { libc::getpid() } != 1 {
        eprintln!("this is for the first program of a box's virtual machine");
        return 4;
    }
    super::takes_all_files();
    if let Err(why) = begins() {
        let _ = connects(talk::UP).and_then(|up| writeln!(File::from(up), "{why}"));
        std::thread::sleep(TO_BE_READ);
    }
    // SAFETY: ends the machine, which has no other use.
    unsafe { libc::reboot(libc::RB_AUTOBOOT) }
}

/// Makes a system of what the kernel has started with, which is the box's files and `/dev`, and takes commands from then on.
fn begins() -> Result<(), String> {
    for (kind, at, with) in [
        ("proc", "/proc", ""),
        ("sysfs", "/sys", ""),
        ("devpts", "/dev/pts", "ptmxmode=0666,mode=0620"),
        ("tmpfs", "/dev/shm", "mode=1777"),
        ("cgroup2", GROUPS, ""),
    ] {
        if at.starts_with("/dev/") {
            let _ = fs::create_dir(at);
        }
        mounts(kind, at, with)?;
    }
    for (name, to) in [("fd", "/proc/self/fd"), ("stdin", "fd/0"), ("stdout", "fd/1"), ("stderr", "fd/2")] {
        let _ = std::os::unix::fs::symlink(to, Path::new("/dev").join(name));
    }
    let _ = fs::remove_file("/dev/ptmx").and_then(|()| std::os::unix::fs::symlink("pts/ptmx", "/dev/ptmx"));
    loopback_up()?;
    fs::create_dir(COMMANDS).map_err(|e| format!("{COMMANDS}: {e}"))?;
    for folder in [GROUPS, COMMANDS] {
        let _ = fs::write(format!("{folder}/cgroup.subtree_control"), "+pids +memory +cpu");
    }
    shows_its_limits()?;
    let _ = fs::set_permissions(GROUPS, fs::Permissions::from_mode(0o700));
    std::thread::spawn(lets_go_of_what_ends);
    std::thread::spawn(gives_back_when_it_rests);
    let _ = fs::write("/proc/sys/vm/overcommit_memory", "1");
    let on_the_line = |e: std::io::Error| format!("the line to this machine's host: {e}");
    super::lines::mirrors().map_err(|e| format!("the network: {e}"))?;
    takes(talk::COMMANDS, |line| serves(File::from(line))).map_err(on_the_line)?;
    let mut up = File::from(connects(talk::UP).map_err(on_the_line)?);
    writeln!(up).map_err(on_the_line)?;
    loop {
        std::thread::park();
    }
}

/// How often the machine looks at what it had to do, and after how many looks at next to nothing it rests.
const LOOKS: Duration = Duration::from_secs(10);
const RESTS_AFTER: u32 = 3;

/// Lets go of what was read of files each time the machine has come to rest. The machine outside has those files, and can't
/// take the memory that they fill in here for anything else.
fn gives_back_when_it_rests() {
    let read = |file: &str| fs::read_to_string(file).unwrap_or_default();
    let (mut before, mut quiet) = (busy(&read("/proc/stat")), 0);
    loop {
        std::thread::sleep(LOOKS);
        let now = busy(&read("/proc/stat"));
        quiet = if next_to_nothing(now.saturating_sub(before)) { quiet + 1 } else { 0 };
        before = now;
        if quiet == RESTS_AFTER {
            let _ = fs::write("/proc/sys/vm/drop_caches", "1");
            quiet = 0;
        }
    }
}

/// How much its processors did since the machine began, in hundredths of a second, as `/proc/stat` has it.
fn busy(stat: &str) -> u64 {
    let all = stat.lines().next().unwrap_or_default();
    let of: Vec<u64> = all.split_whitespace().skip(1).map_while(|number| number.parse().ok()).collect();
    [0, 1, 2, 5, 6].iter().filter_map(|kind| of.get(*kind)).sum()
}

/// Whether so much between two looks is what a program does that waits: less than a twentieth of one processor.
fn next_to_nothing(busy: u64) -> bool {
    busy * 20 < LOOKS.as_secs() * 100
}

/// Takes connections from outside at a port of the line, and serves each in a thread of its own.
pub(super) fn takes(port: u32, serves: fn(OwnedFd)) -> std::io::Result<()> {
    let listener = listens(port)?;
    std::thread::spawn(move || {
        loop {
            // SAFETY: takes a connection from an open file, and wants to know of nobody who it is from.
            let line = unsafe {
                libc::accept4(listener.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC)
            };
            match super::lines::opened(line) {
                Ok(line) => _ = std::thread::Builder::new().spawn(move || serves(line)),
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    Ok(())
}

pub(super) fn mounts(kind: &str, at: &str, with: &str) -> Result<(), String> {
    let [kind_, at_, with_] = [kind, at, with].map(|text| CString::new(text).unwrap_or_default());
    let flags = if kind == "devpts" { libc::MS_NOSUID } else { libc::MS_NOSUID | libc::MS_NODEV };
    // SAFETY: strings that end in a zero and live through the call.
    match unsafe { libc::mount(kind_.as_ptr(), at_.as_ptr(), kind_.as_ptr(), flags, with_.as_ptr().cast()) } {
        0 => Ok(()),
        _ => Err(format!("{at}: {}", std::io::Error::last_os_error())),
    }
}

/// Shows the box's own group, to be read alone, where a program looks for what it may use.
fn shows_its_limits() -> Result<(), String> {
    let [from, to] = [COMMANDS, super::places::LIMITS].map(|text| CString::new(text).unwrap_or_default());
    let again = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | libc::MS_NOSUID | libc::MS_NODEV;
    // SAFETY: strings that end in a zero and live through both calls.
    let shown = unsafe {
        libc::mount(from.as_ptr(), to.as_ptr(), std::ptr::null(), libc::MS_BIND, std::ptr::null()) == 0
            && libc::mount(std::ptr::null(), to.as_ptr(), std::ptr::null(), again, std::ptr::null()) == 0
    };
    if shown { Ok(()) } else { Err(format!("{}: {}", super::places::LIMITS, std::io::Error::last_os_error())) }
}

/// Switches on the one network the machine has, which leads to itself.
fn loopback_up() -> Result<(), String> {
    // SAFETY: a socket of this function's own, and a request that is as large as the kernel reads and lives through the call.
    let up = unsafe {
        let socket = OwnedFd::from_raw_fd(libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0));
        let mut request: libc::ifreq = std::mem::zeroed();
        request.ifr_name[0] = b'l' as libc::c_char;
        request.ifr_name[1] = b'o' as libc::c_char;
        request.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_short;
        libc::ioctl(socket.as_raw_fd(), libc::SIOCSIFFLAGS as _, &raw const request)
    };
    if up == 0 { Ok(()) } else { Err(format!("the loopback: {}", std::io::Error::last_os_error())) }
}

/// An end of the line between a machine and its host, for that port.
fn end_of_line(number: u32, port: u32) -> std::io::Result<(OwnedFd, libc::sockaddr_vm)> {
    // SAFETY: a new socket, owned by nobody yet, and an address for which zeroes are valid.
    unsafe {
        let socket = libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if socket < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut address: libc::sockaddr_vm = std::mem::zeroed();
        address.svm_family = libc::AF_VSOCK as libc::sa_family_t;
        address.svm_cid = number;
        address.svm_port = port;
        Ok((OwnedFd::from_raw_fd(socket), address))
    }
}

fn listens(port: u32) -> std::io::Result<OwnedFd> {
    let (socket, address) = end_of_line(libc::VMADDR_CID_ANY, port)?;
    let length = size_of::<libc::sockaddr_vm>() as libc::socklen_t;
    // SAFETY: an open socket and an address of the length that is said.
    let bound = unsafe {
        libc::bind(socket.as_raw_fd(), (&raw const address).cast(), length) == 0
            && libc::listen(socket.as_raw_fd(), 128) == 0
    };
    if bound { Ok(socket) } else { Err(std::io::Error::last_os_error()) }
}

/// Connects to a port of the line outside.
pub(super) fn connects(port: u32) -> std::io::Result<OwnedFd> {
    let (socket, address) = end_of_line(HOST, port)?;
    let length = size_of::<libc::sockaddr_vm>() as libc::socklen_t;
    // SAFETY: as above.
    let there = unsafe { libc::connect(socket.as_raw_fd(), (&raw const address).cast(), length) == 0 };
    if there { Ok(socket) } else { Err(std::io::Error::last_os_error()) }
}

/// Who waits for the end of which process. It is held while one is started, so that none ends unknown.
static WAITED_FOR: Mutex<Option<HashMap<libc::pid_t, Sender<i32>>>> = Mutex::new(None);
static STARTED: Condvar = Condvar::new();

/// Lets go of every process that ends, as the first program of a system has to, and tells whoever waits for it.
fn lets_go_of_what_ends() {
    loop {
        // SAFETY: room for the answer. The process is left to be waited for below.
        let ended = unsafe {
            let mut how: libc::siginfo_t = std::mem::zeroed();
            let asked = libc::waitid(libc::P_ALL, 0, &raw mut how, libc::WEXITED | libc::WNOWAIT);
            (asked == 0).then(|| how.si_pid())
        };
        let mut waited_for = WAITED_FOR.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ended) = ended else {
            drop(STARTED.wait_timeout(waited_for, Duration::from_millis(20)));
            continue;
        };
        let mut status = 0;
        // SAFETY: a number of this function's own is written to. What started a command that did not begin may have waited for
        // it by now, and then there is none.
        if unsafe { libc::waitpid(ended, &raw mut status, libc::WNOHANG) } != ended {
            continue;
        }
        if let Some(waits) = waited_for.as_mut().and_then(|all| all.remove(&ended)) {
            let code = if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) };
            let _ = waits.send(code);
        }
    }
}

/// The group in which one command and what it starts are held.
struct Group(PathBuf);

impl Group {
    fn new() -> std::io::Result<Group> {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let group = Path::new(COMMANDS).join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
        fs::create_dir(&group).map(|()| Group(group))
    }

    fn ends(&self) {
        let _ = fs::write(self.0.join("cgroup.kill"), "1");
    }

    /// Takes it away, unless something that the command left behind still runs in it.
    fn goes_if_empty(&self) {
        let _ = fs::remove_dir(&self.0);
    }

    /// Waits until the last process in it is gone: with that, what it wrote by way of its memory is out of this machine.
    fn is_left(&self) {
        for _ in 0..1000 {
            if self.count("cgroup.events", "populated ") == 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn count(&self, file: &str, key: &str) -> u64 {
        let text = fs::read_to_string(self.0.join(file)).unwrap_or_default();
        text.lines().find_map(|line| line.strip_prefix(key)?.trim().parse().ok()).unwrap_or(0)
    }
}

/// The ends of a command's input and outputs that this program has.
struct Ends {
    input: OwnedFd,
    outputs: Vec<(Kind, OwnedFd)>,
    /// The pseudo-terminal, where the command has one.
    terminal: Option<RawFd>,
}

/// Runs one command for whoever is at the other end of the line.
fn serves(mut line: File) {
    let plan = match hear(&mut line) {
        Some((Kind::Plan, plan)) => plan,
        Some((Kind::End, _)) => {
            let all = Group(PathBuf::from(COMMANDS));
            all.ends();
            all.is_left();
            _ = say(&mut line, Kind::End, &[]);
            return;
        }
        Some((Kind::More, may)) => {
            if serde_json::from_slice::<May>(&may).is_ok_and(has_more) {
                _ = say(&mut line, Kind::More, &[]);
            }
            return;
        }
        _ => return,
    };
    let Ok(plan) = serde_json::from_slice::<Plan>(&plan) else { return };
    if let Some(May { memory_mb, processes, low_ports }) = plan.first {
        // SAFETY: a name with its length.
        unsafe { libc::sethostname(plan.host.as_ptr().cast(), plan.host.len()) };
        let _ = fs::write(format!("{COMMANDS}/pids.max"), processes.to_string());
        if low_ports {
            super::super::direct::opens_every_port();
        }
        let _ = fs::write(format!("{COMMANDS}/memory.max"), (memory_mb << 20).to_string());
    }
    let Ok(out) = line.try_clone() else { return };
    let out = Arc::new(Mutex::new(out));
    let tells = |kind: Kind, bytes: &[u8]| say(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), kind, bytes);
    let ends = |end: &End| _ = tells(Kind::End, &serde_json::to_vec(end).unwrap_or_default());
    let begun = Group::new().map_err(|e| (format!("a group for the command: {e}"), 125)).and_then(|group| {
        let (is_over, over) = std::io::pipe().map_err(|e| (format!("a pipe for the command's end: {e}"), 125))?;
        let (pid, held, waits) = starts(&plan, &group)?;
        Ok((group, pid, held, waits, Arc::new(is_over), over))
    });
    let (group, pid, held, waits, is_over, over) = match begun {
        Ok(begun) => begun,
        Err((why, code)) => {
            let _ = tells(Kind::Errors, format!("{why}\n").as_bytes());
            return ends(&End { code, ..End::default() });
        }
    };
    let refused = || Group(PathBuf::from(COMMANDS)).count("pids.events", "max ");
    let refused_before = refused();
    let passes: Vec<_> = held
        .outputs
        .into_iter()
        .map(|(kind, from)| {
            let (out, is_over) = (out.clone(), is_over.clone());
            std::thread::spawn(move || passes_output(&from, kind, &out, &is_over))
        })
        .collect();
    let (input, takes) = channel::<Vec<u8>>();
    let (to, terminal) = (out.clone(), held.terminal);
    std::thread::spawn(move || passes_input(held.input, terminal.is_some(), &takes, &to));
    let group = Arc::new(group);
    let (of_it, gone) = (group.clone(), Arc::new(AtomicBool::new(false)));
    let (ended, told) = (gone.clone(), Arc::new(AtomicBool::new(false)));
    let (was_told, whom) = (told.clone(), if plan.whole { -pid } else { pid });
    std::thread::spawn(move || {
        while let Some((kind, bytes)) = hear(&mut line) {
            match kind {
                Kind::Input => _ = input.send(bytes),
                Kind::Signal if !ended.load(Ordering::Relaxed) => {
                    let signal = number(&bytes).unwrap_or_default() as libc::c_int;
                    let to_end = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM].contains(&signal);
                    was_told.fetch_or(to_end, Ordering::Relaxed);
                    let _none_ends = WAITED_FOR.lock().unwrap_or_else(|e| e.into_inner());
                    if !ended.load(Ordering::Relaxed) {
                        // SAFETY: a signal to a process that is not let go of while the lock is held, or to its own group.
                        unsafe { libc::kill(whom, signal) };
                    }
                }
                Kind::Size => _ = terminal.zip(size(&bytes)).map(|(terminal, size)| resizes(terminal, size)),
                Kind::Signal => {}
                _ => break,
            }
        }
        if !ended.load(Ordering::Relaxed) {
            of_it.ends();
        }
    });
    let code = waits.recv().unwrap_or(125);
    gone.store(true, Ordering::Relaxed);
    if plan.first.is_some() || plan.whole || told.load(Ordering::Relaxed) {
        group.ends();
        group.is_left();
    }
    drop(over);
    passes.into_iter().for_each(|one| _ = one.join());
    let end =
        End { code, over_memory: group.count("memory.events", "oom_kill ") > 0, over_processes: refused() > refused_before };
    ends(&end);
    group.goes_if_empty();
}

/// How long a machine that was given more memory has to take it in.
const TAKES_IN: Duration = Duration::from_secs(8);

/// Lets the box have more than it had, once the machine has it.
fn has_more(May { memory_mb, processes, .. }: May) -> bool {
    let began = std::time::Instant::now();
    let there = || {
        let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let all =
            text.lines().find_map(|line| line.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
        all.is_some_and(|kb| kb >> 10 >= memory_mb)
    };
    while !there() {
        if began.elapsed() > TAKES_IN {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::write(format!("{COMMANDS}/pids.max"), processes.to_string()).is_ok()
        && fs::write(format!("{COMMANDS}/memory.max"), (memory_mb << 20).to_string()).is_ok()
}

fn size(bytes: &[u8]) -> Option<(u16, u16)> {
    let [a, b, c, d] = bytes.try_into().ok()?;
    Some((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
}

fn resizes(terminal: RawFd, (rows, columns): (u16, u16)) {
    let size = libc::winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: a size that lives through the call. The file is open for as long as the command's input is taken.
    unsafe { libc::ioctl(terminal, libc::TIOCSWINSZ, &raw const size) };
}

/// Hands on what a command writes until it has closed that, or is over, which `over` tells by its other end being gone: then what
/// was there at that moment, and nothing of what something that it left behind goes on to write.
fn passes_output(from: &OwnedFd, kind: Kind, out: &Mutex<File>, over: &std::io::PipeReader) {
    let mut buffer = vec![0u8; 64 << 10];
    let mut left: Option<usize> = None;
    let asks = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    loop {
        let mut either = [asks(from.as_raw_fd()), asks(over.as_raw_fd())];
        // SAFETY: two entries of this function's own.
        unsafe { libc::poll(either.as_mut_ptr(), 2, if left.is_some() { 0 } else { -1 }) };
        if left.is_none() && either[1].revents != 0 {
            let mut there: libc::c_int = 0;
            // SAFETY: asks how much there is to read, with room for the answer.
            unsafe { libc::ioctl(from.as_raw_fd(), libc::FIONREAD, &raw mut there) };
            left = Some(there.max(0) as usize);
            continue;
        }
        if left == Some(0) || left.is_some() && either[0].revents == 0 {
            return;
        }
        if either[0].revents == 0 {
            continue;
        }
        let most = left.unwrap_or(buffer.len()).min(buffer.len());
        // SAFETY: a buffer that is alive, and no more than it holds.
        let read = unsafe { libc::read(from.as_raw_fd(), buffer.as_mut_ptr().cast(), most) };
        match read {
            n if n > 0 => {
                left = left.map(|left| left.saturating_sub(n as usize));
                if say(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), kind, &buffer[..n as usize]).is_err() {
                    return;
                }
            }
            -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
            _ => return,
        }
    }
}

/// Gives a command its input, and says how much of it was taken.
fn passes_input(to: OwnedFd, a_terminal: bool, takes: &Receiver<Vec<u8>>, out: &Mutex<File>) {
    let mut to = File::from(to);
    while let Ok(bytes) = takes.recv() {
        if bytes.is_empty() && !a_terminal {
            break;
        }
        if to.write_all(&bytes).is_err() {
            break;
        }
        let _ = say(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), Kind::Took, &(bytes.len() as u32).to_le_bytes());
    }
    drop(to);
    while let Ok(bytes) = takes.recv() {
        let _ = say(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), Kind::Took, &(bytes.len() as u32).to_le_bytes());
    }
}

/// Starts a command in its group, as the box's user, and says who it is, what this program has of it, and where its end is
/// heard of; or why it did not start, with the exit code for that.
fn starts(plan: &Plan, group: &Group) -> Result<(libc::pid_t, Ends, Receiver<i32>), (String, i32)> {
    let failed = |what: &'static str| move |e: std::io::Error| (format!("{what}: {e}"), 125);
    let (program, args) = plan.command.split_first().ok_or(("no command".to_string(), 127))?;
    let mut c = Command::new(program);
    c.args(args).env_clear().envs(plan.env.iter().cloned()).current_dir(&plan.from);
    let mut waited_for = WAITED_FOR.lock().unwrap_or_else(|e| e.into_inner());
    let held = match plan.terminal {
        Some(size) => on_a_terminal(&mut c, plan.user, size).map_err(failed("a terminal for the command"))?,
        None => on_pipes(&mut c, plan.user, plan.one_output).map_err(failed("the command's input and output"))?,
    };
    let joins = File::options().write(true).open(group.0.join("cgroup.procs")).map_err(failed("the command's group"))?;
    let (user, of_users) = (plan.user, plan.group);
    let filter = super::super::filter::here(user == 0);
    let files = libc::rlimit { rlim_cur: 1024, rlim_max: 1 << 20 };
    // SAFETY: only calls that may be made between fork and exec, on numbers and on memory that lives through them.
    unsafe {
        c.pre_exec(move || {
            let own = libc::write(joins.as_raw_fd(), c"0".as_ptr().cast(), 1) == 1
                && libc::unshare(libc::CLONE_NEWCGROUP) == 0
                && libc::setrlimit(libc::RLIMIT_NOFILE, &raw const files) == 0
                && libc::setgroups(0, std::ptr::null()) == 0
                && libc::setresgid(of_users, of_users, of_users) == 0
                && libc::setresuid(user, user, user) == 0;
            if !own {
                return Err(std::io::Error::last_os_error());
            }
            super::super::join::plain(&filter)
        });
    }
    let (told, waits) = channel();
    let child = c.spawn().map_err(|e| {
        let path = c.get_envs().find(|(name, _)| *name == "PATH").and_then(|(_, path)| path).unwrap_or_default();
        super::super::why_not_started(program, path, Path::new(&plan.from), &e)
    })?;
    let pid = child.id() as libc::pid_t;
    waited_for.get_or_insert_default().insert(pid, told);
    STARTED.notify_all();
    Ok((pid, held, waits))
}

/// Pipes that are the command's own, so that it can open each by its name too.
fn on_pipes(c: &mut Command, user: u32, one_output: bool) -> std::io::Result<Ends> {
    let ((takes, input), (output, out)) = (std::io::pipe()?, std::io::pipe()?);
    let mut outputs = vec![(Kind::Output, OwnedFd::from(output))];
    let err = match one_output {
        true => out.try_clone()?,
        false => {
            let (errors, err) = std::io::pipe()?;
            outputs.push((Kind::Errors, OwnedFd::from(errors)));
            err
        }
    };
    for end in [takes.as_raw_fd(), out.as_raw_fd(), err.as_raw_fd()] {
        // SAFETY: a call on an open file of this function's own.
        unsafe { libc::fchown(end, user, libc::gid_t::MAX) };
    }
    c.stdin(Stdio::from(takes)).stdout(Stdio::from(out)).stderr(Stdio::from(err));
    Ok(Ends { input: input.into(), outputs, terminal: None })
}

fn on_a_terminal(c: &mut Command, user: u32, (rows, columns): (u16, u16)) -> std::io::Result<Ends> {
    let size = libc::winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    let (mut ours, mut theirs) = (0, 0);
    // SAFETY: room for two numbers and a size that lives through the call. Both files are nobody's yet when they are taken.
    let (ours, theirs) = unsafe {
        if libc::openpty(&raw mut ours, &raw mut theirs, std::ptr::null_mut(), std::ptr::null(), &raw const size) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        libc::fcntl(ours, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(theirs, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fchown(theirs, user, libc::gid_t::MAX);
        (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs))
    };
    c.stdin(Stdio::from(theirs.try_clone()?)).stdout(Stdio::from(theirs.try_clone()?)).stderr(Stdio::from(theirs));
    let terminal = Some(ours.as_raw_fd());
    Ok(Ends { input: ours.try_clone()?, outputs: vec![(Kind::Output, ours)], terminal })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_whose_programs_only_wait_has_next_to_nothing_to_do() {
        let stat = |user: u64, idle: u64| format!("cpu  {user} 2 30 {idle} 500 1 4 900 0 0\ncpu0 9 9 9 9 9 9 9 9 0 0\n");
        assert_eq!(busy(&stat(1000, 5000)), 1037);
        let did = |more: u64| busy(&stat(1000 + more, 9000)) - busy(&stat(1000, 5000));
        assert!(next_to_nothing(did(0)) && next_to_nothing(did(49)));
        assert!(!next_to_nothing(did(50)) && !next_to_nothing(did(4000)));
        assert_eq!(busy(""), 0);
    }
}

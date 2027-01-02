//! A box with a kernel of its own: a small virtual machine that runs in the sandbox of a box in namespaces, sees the box's
//! files through a server in there, and starts the box's commands. This is the side outside the machine.

pub mod guest;
pub mod lines;
pub mod parts;
mod talk;

use super::{during, places};
use parts::{KERNEL, Parts, RUNS, SERVES};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use talk::{End, Kind, May, Plan, hear, number, say};

/// Where the sandbox around a machine has the parts, the sockets by which they talk, and the box's files.
const HERE: &str = "/run/vm";
const FILES: &str = "/run/vm/files";
const TALK: &str = "/run/vm/talk";
const LOG: &str = "/run/vm/log";
const API: &str = "/run/vm/api";
/// There where the box's commands are root in it: around the machine nobody is.
const ROOT: &str = "/run/vm/as-root";
pub const BOX: &str = "/box";

/// Where the sandbox says out here what the box went over: the guest never sees this folder.
const WENT_OVER: &str = "/run/ask";

/// What the programs around a machine take besides what the box may have: megabytes, and threads.
const BESIDES_MB: u64 = KERNELS_MB + 192;
const BESIDES_THREADS: u64 = 640;

/// What the machine's kernel is given for itself, so that the box has all that it may.
const KERNELS_MB: u64 = 128;

/// What it takes besides to keep account of so many megabytes.
fn for_memory(memory_mb: u64) -> u64 {
    memory_mb / 50
}

/// How much of a machine's memory is there when its kernel begins, at least. The rest comes in blocks of this size.
const AT_FIRST_MB: u64 = 1152;
const BLOCK_MB: u64 = 128;

/// The steps in which a machine that runs can be given more.
const STEP_MB: u64 = 2;

/// What a machine has in all for a box that may have so much.
fn all_of(memory_mb: u64) -> u64 {
    memory_mb + for_memory(memory_mb) + KERNELS_MB
}

/// What Cloud Hypervisor is told of a machine's memory, which is so much and no more, until it is given more up to `most_mb`:
/// what is around the machine is held to that. Its kernel writes down every page that it begins with, one after the other, and
/// is much quicker with those that are added while it starts.
fn memory(all_mb: u64, most_mb: u64) -> String {
    let in_blocks = |mb: u64| mb / BLOCK_MB * BLOCK_MB;
    let rest = in_blocks(all_mb.saturating_sub(AT_FIRST_MB));
    let first = all_mb - rest;
    let room = most_mb.saturating_sub(first).next_multiple_of(BLOCK_MB).max(rest);
    let added = if rest > 0 { format!(",hotplugged_size={rest}M") } else { String::new() };
    match room {
        0 => format!("size={first}M,shared=on"),
        _ => format!("size={first}M,shared=on,hotplug_method=virtio-mem,hotplug_size={room}M{added}"),
    }
}

/// A path in the sandbox whose first process this is, for a process that is outside of it.
fn in_there(sandbox: u32, path: &str) -> std::path::PathBuf {
    format!("/proc/{sandbox}/root{path}").into()
}

/// Has a machine that runs become large enough for a box that may have so much. It began as one for `began_mb`.
pub fn grows(sandbox: u32, began_mb: u64, memory_mb: u64) -> Result<(), String> {
    let odd = all_of(began_mb) % STEP_MB;
    resizes(&in_there(sandbox, API), (all_of(memory_mb) - odd).next_multiple_of(STEP_MB) + odd)
}

/// Gives the box of a machine that runs so much memory and so many processes, once the machine has that.
pub fn gives(sandbox: u32, memory_mb: u64, processes: u64) -> Result<(), String> {
    let may = serde_json::to_vec(&May { memory_mb, processes, low_ports: false }).map_err(during("what it may have"))?;
    let guest = reaches(&in_there(sandbox, TALK), talk::COMMANDS, Some(GROWS_WITHIN));
    let mut guest = guest.map_err(during("reaching it"))?;
    say(&mut guest, Kind::More, &may).map_err(during("reaching it"))?;
    match hear(&mut guest) {
        Some((Kind::More, _)) => Ok(()),
        _ => Err("the box's virtual machine did not take in what it was given".to_string()),
    }
}

/// How long a machine has to become larger.
const GROWS_WITHIN: Duration = Duration::from_secs(10);

/// Tells the program that runs a machine how much memory that is to have.
fn resizes(api: &Path, all_mb: u64) -> Result<(), String> {
    let what = format!("{{\"desired_ram\":{}}}", all_mb << 20);
    let asks = format!(
        "PUT /api/v1/vm.resize HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{what}",
        what.len()
    );
    let mut there = UnixStream::connect(api).map_err(during("what runs the box's virtual machine"))?;
    there.set_read_timeout(Some(GROWS_WITHIN)).map_err(during("what runs it"))?;
    there.write_all(asks.as_bytes()).map_err(during("what runs it"))?;
    let mut answer = String::new();
    BufReader::new(there).read_line(&mut answer).map_err(during("what runs it"))?;
    match answer.split(' ').nth(1).is_some_and(|code| code.starts_with('2')) {
        true => Ok(()),
        false => Err(format!("what runs the box's virtual machine gives it no more memory: {}", answer.trim())),
    }
}

/// How many thousandths of a second a guest has to come up, on however slow a machine.
const UP_WITHIN: u64 = 60_000;

/// How many processors a machine has where nobody says: each takes its time to start.
const PROCESSORS_MOST: usize = 4;

/// What a box's machine is made with.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub memory_mb: u64,
    pub processes: u64,
    pub processors: u64,
    /// The box's commands are root in it.
    pub as_root: bool,
    /// There is a gate outside, and somebody to ask.
    pub gate: bool,
    pub asks: bool,
    /// Its programs may listen on the ports below 1024 though they are not root's.
    pub low_ports: bool,
    /// The memory that the box may come to have while it runs.
    pub most_mb: u64,
}

impl Shape {
    /// For a box with these limits, and with so many processors' worth of time where that is said.
    pub fn of(limits: &super::Limits, cpus: Option<f64>, asks: bool, low_ports: bool) -> Shape {
        let here = std::thread::available_parallelism().map_or(1, usize::from);
        let processors = cpus.map_or(here.min(PROCESSORS_MOST), |cpus| (cpus.ceil() as usize).clamp(1, here)) as u64;
        Shape {
            memory_mb: limits.memory_mb,
            processes: limits.processes,
            processors,
            as_root: false,
            gate: false,
            asks,
            low_ports,
            most_mb: if asks { most_mb().max(limits.memory_mb) } else { limits.memory_mb },
        }
    }

    fn words(&self) -> String {
        [self.memory_mb, self.processes, self.processors, self.asks.into(), self.low_ports.into(), self.most_mb]
            .map(|n| n.to_string())
            .join(",")
    }

    /// The same as the first program in the sandbox is told it.
    pub fn read(words: &str, as_root: bool, gate: bool) -> Option<Shape> {
        let numbers: Vec<u64> = words.split(',').map(str::parse).collect::<Result<_, _>>().ok()?;
        let [memory_mb, processes, processors, asks, low_ports, most_mb] = numbers.try_into().ok()?;
        let low_ports = gate || low_ports == 1;
        Some(Shape { memory_mb, processes, processors, as_root, gate, asks: asks == 1, low_ports, most_mb })
    }
}

/// The most memory that a box can come to have here: what this machine has, less what the box's own takes besides.
pub fn most_mb() -> u64 {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let all = text.lines().find_map(|line| line.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    let all = all.unwrap_or_default() >> 10;
    all.saturating_sub(for_memory(all) + BESIDES_MB)
}

/// The parts of a virtual machine, where they are here and this machine may run one.
pub fn there() -> Result<Parts, String> {
    runs_machines()?;
    parts::here()
}

/// Whether anybody has run such a machine on a processor of this kind, without which none is chosen for a box by itself.
pub fn was_tried() -> Result<(), String> {
    match cfg!(target_arch = "x86_64") {
        true => Ok(()),
        false => {
            Err("a virtual machine was not tried yet on a processor like this one's: `--boundary vm` asks for it"
                .to_string())
        }
    }
}

/// Whether the first box for an agent fetches what is missing here and has a kernel of its own then.
pub fn is_fetched_for_an_agent() -> bool {
    was_tried().and_then(|()| runs_machines()).is_ok() && parts::lacks_what_is_published()
}

/// The same, with what is missing fetched where this machine may run one and all else is here.
pub fn there_or_fetched(says: &dyn Fn(&str)) -> Result<Parts, String> {
    runs_machines()?;
    parts::here_or_fetched(says)
}

/// Whether the kernel here runs virtual machines for this user.
fn runs_machines() -> Result<(), String> {
    match fs::OpenOptions::new().read(true).write(true).open("/dev/kvm") {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Err("this user may not run virtual machines: `sudo usermod -aG kvm $USER` allows it from the next login on"
                .to_string())
        }
        Err(_) => {
            Err("this machine runs no virtual machines: it has no /dev/kvm. A processor that can, with that switched on, \
                       gives it one, and a virtual machine has it only where its host lets it nest others"
                .to_string())
        }
    }
}

/// What the sandbox around a machine may use, for a box that may use so much.
pub fn around(limits: &super::Limits) -> super::Limits {
    super::Limits {
        memory_mb: limits.memory_mb + for_memory(limits.memory_mb) + BESIDES_MB,
        processes: limits.processes + BESIDES_THREADS,
        seconds: limits.seconds,
    }
}

/// What a box has of a limit, where the sandbox around its machine has so much.
pub fn less_the_machine(of: super::Bound, has: u64) -> u64 {
    match of {
        super::Bound::Memory => (has.saturating_sub(BESIDES_MB) * 50).div_ceil(51),
        super::Bound::Processes => has.saturating_sub(BESIDES_THREADS),
        super::Bound::Disk | super::Bound::Cpus => has,
    }
}

/// How many words of bubblewrap's follow an option, and whether the last of them is a place in the sandbox.
fn takes(option: &OsStr) -> Option<(usize, bool)> {
    Some(match option.to_str()? {
        "--unshare-all" | "--unshare-user" | "--disable-userns" | "--die-with-parent" | "--new-session" | "--clearenv"
        | "--as-pid-1" => (0, false),
        "--cap-drop" | "--hostname" | "--uid" | "--gid" | "--overlay-src" => (1, false),
        "--setenv" => (2, false),
        "--proc" | "--dev" | "--dir" | "--tmpfs" | "--ro-overlay" | "--chdir" => (1, true),
        "--ro-bind" | "--ro-bind-try" | "--bind" | "--symlink" => (2, true),
        "--overlay" => (3, true),
        _ => return None,
    })
}

/// The command line of a box's sandbox, made into that of the sandbox around its machine: what the box would see lies in a
/// folder that the machine is served, and beside it are the parts of the machine and nothing else.
pub fn sandbox(of_box: &Command, parts: &Parts, shape: &Shape) -> Result<Command, String> {
    let mut words = of_box.get_args().map(OsStr::to_os_string);
    let mut c = Command::new(of_box.get_program());
    c.env_clear().envs(of_box.get_envs().filter_map(|(name, value)| Some((name, value?))));
    let (mut starts_in, mut inside, mut asks) = (OsString::from("/"), None, None);
    let at = |place: &OsStr| Path::new(BOX).join(Path::new(place).strip_prefix("/").unwrap_or(Path::new(place)));
    while let Some(option) = words.next().filter(|word| word != "--") {
        let (count, a_place) =
            takes(&option).ok_or_else(|| format!("a sandbox with {} has no place for a machine", option.display()))?;
        let mut its: Vec<OsString> = words.by_ref().take(count).collect();
        let last = its.last().cloned().unwrap_or_default();
        match option.to_str().unwrap_or_default() {
            "--chdir" => {
                starts_in = last;
                continue;
            }
            "--proc" | "--dev" => {
                c.arg("--dir").arg(at(&last));
                continue;
            }
            "--bind" if last == WENT_OVER => {
                asks = its.into_iter().next();
                continue;
            }
            "--uid" | "--gid" => continue,
            _ if a_place && [places::PROCESSORS, places::LIMITS].iter().any(|of_this| last == *of_this) => continue,
            "--ro-bind" if last == "/run/inside" => inside = its.first().cloned(),
            _ => {}
        }
        if a_place && let Some(place) = its.last_mut() {
            *place = at(place).into_os_string();
        }
        c.arg(option).args(its);
    }
    let (inside, asks) = inside.zip(asks).ok_or("a sandbox without cardboard in it has no place for a machine")?;
    c.arg("--dir").arg(at(OsStr::new("/sys"))).arg("--dir").arg(at(OsStr::new(WENT_OVER)));
    c.args(["--proc", "/proc", "--dev", "/dev", "--dev-bind", "/dev/kvm", "/dev/kvm", "--tmpfs", "/tmp", "--tmpfs", HERE]);
    for (part, name) in [(&parts.runs, RUNS), (&parts.serves, SERVES), (&parts.kernel, KERNEL)] {
        c.arg("--ro-bind").arg(part).arg(Path::new(HERE).join(name));
    }
    c.arg("--ro-bind").arg(inside).arg("/run/inside").arg("--bind").arg(asks).arg(WENT_OVER).args(["--chdir", "/", "--"]);
    let mut rest: Vec<OsString> = words.collect();
    let gate = rest.iter().position(|word| word == "--proxy").map(|at| rest.split_off(at)).unwrap_or_default();
    c.args(rest).args(["--vm", &shape.words()]).arg(starts_in).args(gate);
    Ok(c)
}

/// The words by which a command joins a box's machine, for a process that has entered the sandbox around it.
/// `whole` is for one that ends with all that it started, and `note` is where it says that it went over its memory.
pub fn joining(from: &Path, command: &[String], whole: bool, note: &str) -> Vec<String> {
    let begins = ["/run/inside", "inside", "--in-vm", if whole { "whole" } else { "alone" }, note].map(String::from);
    begins.into_iter().chain([from.display().to_string(), "--".to_string()]).chain(command.iter().cloned()).collect()
}

/// A machine that the first program of a sandbox is about to start.
pub struct Machine {
    shape: Shape,
    from: String,
    /// Where the guest says that it is up, and where the server of files is reached.
    up: UnixListener,
    lines: Option<lines::Outside>,
    files: UnixListener,
    /// Two pipes, one held open by what runs the machine and one by what serves it files, and by nobody else.
    lives: [(RawFd, RawFd); 2],
}

impl Machine {
    pub fn ready(shape: Shape, from: &str) -> Result<Machine, String> {
        if shape.as_root {
            fs::write(ROOT, "").map_err(during(ROOT))?;
        }
        let listener = |at: String| UnixListener::bind(&at).map_err(during(at));
        let pipe = || {
            let mut ends = [0; 2];
            // SAFETY: room for two numbers. Both files are closed by whoever has no use for them.
            match unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } {
                0 => Ok((ends[0], ends[1])),
                _ => Err(format!("a pipe for the machine: {}", std::io::Error::last_os_error())),
            }
        };
        Ok(Machine {
            shape,
            from: from.to_string(),
            lines: (shape.gate || shape.asks)
                .then(|| lines::Outside::ready(shape.asks))
                .transpose()
                .map_err(during("the lines out"))?,
            up: listener(format!("{TALK}_{}", talk::UP))?,
            files: listener(FILES.to_string())?,
            lives: [pipe()?, pipe()?],
        })
    }

    /// Starts the server of files and the machine, which end with the sandbox.
    pub fn starts(&mut self) {
        if let Some(lines) = self.lines.take() {
            // SAFETY: makes a second process of this one, which has no other thread. That one serves the machine's network
            // and nothing else.
            unsafe {
                if libc::fork() == 0 {
                    self.lets_go_of_the_pipes();
                    libc::close(self.files.as_raw_fd());
                    lines.serves();
                    libc::_exit(0);
                }
            }
        }
        let log = || File::options().create(true).append(true).open(LOG).map_or(Stdio::null(), Stdio::from);
        let begun = self.serves(&log).and_then(|()| self.runs(&log));
        if let Err(why) = begun {
            let _ = File::options().create(true).append(true).open(LOG).and_then(|mut log| writeln!(log, "{why}"));
        }
        self.lets_go_of_the_pipes();
        // SAFETY: closes a file of this process that is only the server's from here on.
        unsafe { libc::dup3(self.up.as_raw_fd(), self.files.as_raw_fd(), libc::O_CLOEXEC) };
    }

    fn lets_go_of_the_pipes(&self) {
        for (reads, holds) in self.lives {
            // SAFETY: closes this process's own ends, which nothing else here has.
            unsafe {
                libc::close(reads);
                libc::close(holds);
            }
        }
    }

    fn serves(&self, log: &dyn Fn() -> Stdio) -> Result<(), String> {
        let (files, lives) = (self.files.as_raw_fd(), self.lives[1].1);
        let mut c = Command::new(format!("{HERE}/{SERVES}"));
        c.args(["--fd", &files.to_string(), "--shared-dir", BOX, "--sandbox", "none", "--announce-submounts"]);
        c.args(["--inode-file-handles=never", "--cache=auto", "--rlimit-nofile=0", "--log-level=error"]);
        if self.shape.as_root {
            // SAFETY: these only read numbers and can't fail.
            let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
            c.arg(format!("--translate-uid=map:0:{user}:1")).arg(format!("--translate-gid=map:0:{group}:1"));
        }
        c.env_clear().stdin(Stdio::null()).stdout(log()).stderr(log());
        // SAFETY: calls that are async-signal-safe. The server is to find both files open, and room for one more for each file
        // that the box knows of.
        unsafe { c.pre_exec(move || stays_open(files).and_then(|()| stays_open(lives)).map(|()| takes_all_files())) };
        c.spawn().map(|_| ()).map_err(during(SERVES))
    }

    fn runs(&self, log: &dyn Fn() -> Stdio) -> Result<(), String> {
        let lives = self.lives[0].1;
        let mut c = Command::new(format!("{HERE}/{RUNS}"));
        c.arg("--kernel").arg(format!("{HERE}/{KERNEL}"));
        c.arg("--cpus").arg(format!("boot={}", self.shape.processors));
        c.arg("--memory").arg(memory(all_of(self.shape.memory_mb), all_of(self.shape.most_mb)));
        c.arg("--api-socket").arg(format!("path={API}"));
        c.arg("--fs").arg(format!("tag=box,socket={FILES},num_queues=1,queue_size=1024"));
        c.arg("--vsock").arg(format!("cid=3,socket={TALK}"));
        c.args(["--balloon", "size=0,free_page_reporting=on", "--console", "off", "--serial", "off"]);
        c.args(["--guest-reset-action", "exit-vmm"]);
        c.args([
            "--cmdline",
            "root=box rootfstype=virtiofs rw quiet loglevel=0 panic=-1 reboot=t memhp_default_state=online_kernel init=/run/inside -- inside --guest",
        ]);
        c.env_clear().stdin(Stdio::null()).stdout(log()).stderr(log());
        // SAFETY: as above.
        unsafe { c.pre_exec(move || stays_open(lives)) };
        c.spawn().map(|_| ()).map_err(during(RUNS))
    }

    /// Waits until the guest is up and runs the box's first command in it.
    pub fn begins(&self, command: &[String]) -> i32 {
        let hears = match signals() {
            Ok(hears) => hears,
            Err(why) => return did_not_start(&why),
        };
        // SAFETY: closes the ends that are for others, in the process that is to hear when those are gone.
        unsafe {
            self.lives.iter().for_each(|(_, holds)| _ = libc::close(*holds));
            libc::dup3(self.up.as_raw_fd(), self.files.as_raw_fd(), libc::O_CLOEXEC);
        }
        let failed = |why: Option<String>| {
            let log = fs::read_to_string(LOG).unwrap_or_default();
            let last = log.lines().rev().find(|line| !line.trim().is_empty()).map(String::from);
            why.or(last).unwrap_or_else(|| "it said nothing of why".to_string())
        };
        let ends = [self.lives[0].0, self.lives[1].0];
        let mut either =
            [self.up.as_raw_fd(), ends[0], ends[1]].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY: three entries, as said.
        while unsafe { libc::poll(either.as_mut_ptr(), 3, UP_WITHIN as libc::c_int) } < 0 {}
        if either[0].revents == 0 {
            return did_not_start(&failed(None));
        }
        let why = self.up.accept().ok().and_then(|(guest, _)| BufReader::new(guest).lines().next()?.ok());
        if why.as_deref() != Some("") {
            return did_not_start(&failed(why));
        }
        std::thread::spawn(move || {
            let mut either = ends.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
            // SAFETY: two entries, as said. Then this process ends, whose command is gone with the machine.
            unsafe {
                while libc::poll(either.as_mut_ptr(), 2, -1) < 0 {}
                eprintln!("the box's virtual machine ended while the command ran: {}", failed(None));
                libc::_exit(125)
            }
        });
        let _ = File::create(Path::new(WENT_OVER).join(IS_UP));
        // SAFETY: calls on this process's own terminal. It is the command's end out here and nothing else.
        unsafe { super::tty::take() };
        says_how_it_ended(asks_for(command, &self.from, Some(&self.shape), None, hears))
    }

    /// Has the guest end all that runs in it, before the machine is ended from out here: what a program wrote by way of its
    /// memory is written out when it ends, and lost with the machine else.
    pub fn is_over(&self) {
        let Ok(mut there) = reaches(Path::new(TALK), talk::COMMANDS, Some(ENDS_WITHIN)) else { return };
        let _ = say(&mut there, Kind::End, &[]);
        let _ = hear(&mut there);
    }
}

/// Says why a machine never came up, and gives the exit code for it.
fn did_not_start(why: &str) -> i32 {
    eprintln!(
        "the box's virtual machine did not start: {why}. A box that is created with `--boundary namespaces` takes none, and \
         shares this machine's kernel"
    );
    125
}

/// Tells whoever waits to join a box that its machine will not come up, where the command that was to begin in it is over and
/// that has not come about.
pub fn is_up_or_never_will_be() {
    if !Path::new(WENT_OVER).join(IS_UP).exists() {
        let _ = File::create(Path::new(WENT_OVER).join(IS_NOT_UP));
    }
}

/// How long a guest has to end what runs in it.
const ENDS_WITHIN: Duration = Duration::from_secs(3);

/// Lets this process have as many files open as it may at all.
pub fn takes_all_files() {
    // SAFETY: both calls read or write one struct that lives here.
    unsafe {
        let mut files: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut files) == 0 {
            files.rlim_cur = files.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &raw const files);
        }
    }
}

/// Lets a program that this one starts have a file.
fn stays_open(file: RawFd) -> std::io::Result<()> {
    // SAFETY: changes a flag of one open file.
    match unsafe { libc::fcntl(file, libc::F_SETFD, 0) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Asks the machine of the sandbox this process is in to run a command, and is that command to whoever started this process:
/// its input, its outputs, the signals it is sent and what it ends with. `joins` says whether it ends with all it started,
/// and where it says that it went over its memory.
pub fn runs(command: &[String], from: &str, joins: (bool, &str)) -> i32 {
    says_how_it_ended(signals().and_then(|hears| asks_for(command, from, None, Some(joins), hears)))
}

fn says_how_it_ended(end: Result<i32, String>) -> i32 {
    match end {
        Ok(end) => end,
        Err(why) => {
            eprintln!("the box's virtual machine is gone: {why}");
            125
        }
    }
}

/// Connects to a port of the guest's by the socket of its machine, which has so long for each answer where that is said.
fn reaches(talk: &Path, port: u32, answers_within: Option<Duration>) -> std::io::Result<UnixStream> {
    let mut there = UnixStream::connect(talk)?;
    there.set_read_timeout(answers_within)?;
    writeln!(there, "CONNECT {port}")?;
    let mut answer = vec![];
    let mut one = [0u8; 1];
    while answer.last() != Some(&b'\n') && answer.len() < 64 {
        there.read_exact(&mut one)?;
        answer.push(one[0]);
    }
    match answer.starts_with(b"OK ") {
        true => Ok(there),
        false => Err(std::io::Error::other("it takes no command")),
    }
}

/// The same for a command, which may come before the machine is up. Where that never is, the sandbox ends, and this process
/// with it.
fn reaches_for_a_command() -> std::io::Result<UnixStream> {
    let began = std::time::Instant::now();
    loop {
        match reaches(Path::new(TALK), talk::COMMANDS, None) {
            Err(_) if began.elapsed() < Duration::from_millis(UP_WITHIN) => std::thread::sleep(Duration::from_millis(5)),
            there => return there,
        }
    }
}

/// The same, where `first` is given for a box's first command and `joins` for any other. What is sent to this process comes
/// out of `hears`.
fn asks_for(
    command: &[String],
    from: &str,
    first: Option<&Shape>,
    joins: Option<(bool, &str)>,
    hears: OwnedFd,
) -> Result<i32, String> {
    let there = reaches_for_a_command().map_err(during("reaching it"))?;
    let terminal = Raw::on();
    // SAFETY: these only read numbers and can't fail.
    let own = unsafe { (libc::getuid(), libc::getgid()) };
    let (user, group) = if Path::new(ROOT).exists() { (0, 0) } else { own };
    let given = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    let env = given.filter(|(name, _)| name != "PWD").chain([("PWD".to_string(), from.to_string())]).collect();
    let plan = Plan {
        command: command.to_vec(),
        env,
        whole: joins.is_some_and(|(whole, _)| whole),
        from: from.to_string(),
        user,
        group,
        terminal: terminal.as_ref().map(|_| size()),
        host: super::own_name(),
        first: first.map(|&Shape { memory_mb, processes, low_ports, .. }| May { memory_mb, processes, low_ports }),
        one_output: goes_to_one_place(),
    };
    let plan = serde_json::to_vec(&plan).map_err(during("the command"))?;
    let out = Arc::new(Mutex::new(there.try_clone().map_err(during("its line"))?));
    let tells = |kind: Kind, bytes: &[u8]| say(&mut *out.lock().unwrap_or_else(|e| e.into_inner()), kind, bytes);
    tells(Kind::Plan, &plan).map_err(during("the command"))?;
    let on_its_way = Arc::new((Mutex::new(0usize), Condvar::new()));
    let (to, waits) = (out.clone(), on_its_way.clone());
    std::thread::spawn(move || passes_input(&to, &waits));
    let to = out.clone();
    std::thread::spawn(move || passes_signals(&hears, &to));
    let mut from_it = BufReader::with_capacity(64 << 10, there);
    while let Some((kind, bytes)) = hear(&mut from_it) {
        match kind {
            Kind::Output if !writes(1, &bytes) => return Ok(128 + libc::SIGPIPE),
            Kind::Errors if !writes(2, &bytes) => return Ok(128 + libc::SIGPIPE),
            Kind::Output | Kind::Errors => {}
            Kind::Took => {
                let mut ahead = on_its_way.0.lock().unwrap_or_else(|e| e.into_inner());
                *ahead = ahead.saturating_sub(number(&bytes).unwrap_or_default() as usize);
                on_its_way.1.notify_all();
            }
            Kind::End => {
                let end: End = serde_json::from_slice(&bytes).map_err(during("how the command ended"))?;
                drop(terminal);
                went_over(&end, joins.map(|(_, note)| note));
                return Ok(end.code);
            }
            _ => break,
        }
    }
    drop(terminal);
    Err("it ended while the command ran".to_string())
}

/// Writes to one of this process's own outputs, however long that takes, unless nobody reads it any more.
fn writes(to: RawFd, mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        // SAFETY: writes from a slice that is alive. Where the file takes nothing just now, one entry is waited for.
        let wrote = unsafe { libc::write(to, bytes.as_ptr().cast(), bytes.len()) };
        if let Ok(wrote) = usize::try_from(wrote) {
            bytes = &bytes[wrote..];
            continue;
        }
        match std::io::Error::last_os_error().kind() {
            std::io::ErrorKind::Interrupted => {}
            std::io::ErrorKind::WouldBlock => {
                let mut takes = libc::pollfd { fd: to, events: libc::POLLOUT, revents: 0 };
                // SAFETY: as above.
                unsafe { libc::poll(&raw mut takes, 1, -1) };
            }
            _ => return false,
        }
    }
    true
}

/// Notes that the box went over a limit, in the folder that whoever holds it reads: for its first command by the name of the
/// limit, and for one that joined by the name it was given for its memory.
fn went_over(end: &End, joins: Option<&str>) {
    let over = [("memory", end.over_memory), ("processes", end.over_processes && joins.is_none())];
    for (what, _) in over.into_iter().filter(|(_, over)| *over) {
        let _ = File::create(Path::new(WENT_OVER).join(joins.unwrap_or(what)));
    }
}

/// Whether a command that joined said by this name that it went over its memory, for a process that is in the sandbox too.
pub fn joined_over(note: &str) -> bool {
    said_over(Path::new(WENT_OVER), note)
}

/// The name of the note by which the machine of a box says that it is up.
const IS_UP: &str = "is-up";

/// The name of the one by which it says that it will not be.
const IS_NOT_UP: &str = "is-not-up";

/// Waits until the machine of a box is up, for whoever is to join it, unless it never will be or `is_over` says that the box
/// has ended.
pub fn comes_up(asks: &Path, is_over: &dyn Fn() -> bool) -> bool {
    let began = std::time::Instant::now();
    while !asks.join(IS_UP).exists() {
        if is_over() || asks.join(IS_NOT_UP).exists() || began.elapsed() > Duration::from_millis(UP_WITHIN) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Where that note comes to lie.
pub fn says_that_it_is_up(asks: &Path) -> std::path::PathBuf {
    asks.join(IS_UP)
}

/// Whether the machine of a box said that it went over a limit, in the folder that the sandbox around it was given.
pub fn said_over(asks: &Path, what: &str) -> bool {
    asks.join(what).exists()
}

/// Hands what this process is given as input on to the guest, no more of it ahead of the command than has a place there.
fn passes_input(to: &Mutex<UnixStream>, (ahead, took): &(Mutex<usize>, Condvar)) {
    let mut buffer = vec![0u8; 32 << 10];
    loop {
        {
            let mut now = ahead.lock().unwrap_or_else(|e| e.into_inner());
            while *now >= talk::AHEAD {
                now = took.wait(now).unwrap_or_else(|e| e.into_inner());
            }
        }
        // SAFETY: reads into a buffer that is alive, and no more than it holds.
        let n = unsafe { libc::read(0, buffer.as_mut_ptr().cast(), buffer.len()) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        let read = usize::try_from(n).unwrap_or_default();
        *ahead.lock().unwrap_or_else(|e| e.into_inner()) += read;
        let said = say(&mut *to.lock().unwrap_or_else(|e| e.into_inner()), Kind::Input, &buffer[..read]);
        if read == 0 || said.is_err() {
            return;
        }
    }
}

/// Where a signal is noted, for the thread that hands them on.
static HEARD: AtomicI32 = AtomicI32::new(-1);
static LOST: AtomicUsize = AtomicUsize::new(0);

extern "C" fn heard(signal: libc::c_int) {
    // SAFETY: write is allowed in a signal handler, and the file is open for as long as this process is.
    if unsafe { libc::write(HEARD.load(Ordering::Relaxed), [signal as u8].as_ptr().cast(), 1) } != 1 {
        LOST.fetch_add(1, Ordering::Relaxed);
    }
}

/// Hears every signal that a command could be sent, and gives the pipe they come through.
fn signals() -> Result<OwnedFd, String> {
    let mut pipe = [0; 2];
    // SAFETY: room for two numbers. The first file is taken here, and the second is the handler's for good.
    let hears = unsafe {
        if libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return Err(format!("a pipe for signals: {}", std::io::Error::last_os_error()));
        }
        OwnedFd::from_raw_fd(pipe[0])
    };
    HEARD.store(pipe[1], Ordering::Relaxed);
    let handler = heard as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in PASSED_ON.into_iter().chain([libc::SIGWINCH]) {
        // SAFETY: the handler makes only a call that is allowed in one.
        unsafe { libc::signal(signal, handler) };
    }
    Ok(hears)
}

const PASSED_ON: [libc::c_int; 7] =
    [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGUSR1, libc::SIGUSR2, libc::SIGCONT];

fn passes_signals(hears: &OwnedFd, to: &Mutex<UnixStream>) {
    let mut one = [0u8; 1];
    loop {
        // SAFETY: reads one byte into a variable of this function's own.
        match unsafe { libc::read(hears.as_raw_fd(), one.as_mut_ptr().cast(), 1) } {
            1 => {}
            -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => continue,
            _ => return,
        }
        let mut to = to.lock().unwrap_or_else(|e| e.into_inner());
        let said = match i32::from(one[0]) {
            libc::SIGWINCH => {
                let (rows, columns) = size();
                say(&mut *to, Kind::Size, &[rows.to_le_bytes(), columns.to_le_bytes()].concat())
            }
            signal => say(&mut *to, Kind::Signal, &(signal as u32).to_le_bytes()),
        };
        if said.is_err() {
            return;
        }
    }
}

/// Whether this process's output and its errors are one file.
fn goes_to_one_place() -> bool {
    let [out, err] = [1, 2].map(|end| fs::metadata(format!("/proc/self/fd/{end}")).map(|is| (is.dev(), is.ino())));
    out.ok().is_some_and(|out| err.ok() == Some(out))
}

/// How large the terminal is that this process has.
fn size() -> (u16, u16) {
    // SAFETY: zeroes are a valid size, and the kernel writes one into it.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        libc::ioctl(0, libc::TIOCGWINSZ, &raw mut size);
        size
    };
    (size.ws_row, size.ws_col)
}

/// This process's terminal, set to hand every key on as it is: the guest has the one that acts on them.
struct Raw(libc::termios);

impl Raw {
    fn on() -> Option<Raw> {
        // SAFETY: every call is given memory that lives through it.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::isatty(0) != 1 || libc::isatty(1) != 1 || libc::tcgetattr(0, &raw mut was) != 0 {
                return None;
            }
            let mut raw = was;
            libc::cfmakeraw(&raw mut raw);
            (libc::tcsetattr(0, libc::TCSANOW, &raw const raw) == 0).then_some(Raw(was))
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: the settings are the ones read from this terminal.
        unsafe { libc::tcsetattr(0, libc::TCSADRAIN, &raw const self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_has_all_its_memory_and_begins_with_enough_of_it() {
        assert_eq!(memory(300, 300), "size=300M,shared=on");
        assert_eq!(memory(1172, 1172), "size=1172M,shared=on");
        let more = ",hotplug_method=virtio-mem,hotplug_size=";
        assert_eq!(memory(4306, 4306), format!("size=1234M,shared=on{more}3072M,hotplugged_size=3072M"));
        assert_eq!(memory(1172, 9000), format!("size=1172M,shared=on{more}7936M"));
        for all in [512, 1172, 1280, 1281, 4306, 16000] {
            for most in [all, all + 1, 20000] {
                let said = memory(all, most);
                let number = |key: &str| {
                    let part = |part: &str| part.strip_prefix(key)?.strip_suffix('M')?.parse::<u64>().ok();
                    said.split(',').find_map(part).unwrap_or(0)
                };
                assert_eq!(number("size=") + number("hotplugged_size="), all, "{said}");
                assert_eq!(number("hotplug_size=") % BLOCK_MB, 0);
                let can_have = number("size=") + number("hotplug_size=");
                assert!((most..most + BLOCK_MB).contains(&can_have), "{said}");
            }
        }
    }
}

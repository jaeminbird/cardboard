//! A sandbox that lasts as long as its command and those that joined it, and keeps what it writes: a box's.

use super::*;

/// How a sandbox that stays ended.
#[derive(Default)]
pub struct Stayed {
    /// The command's exit code, or 128 and the signal that ended it.
    pub code: i32,
    pub over_memory: bool,
    pub over_processes: bool,
    /// It was stopped for holding more on disk than it may.
    pub over_disk: bool,
    /// Of that, whether it was for a folder that can't be read, so that nobody can say what it holds.
    pub hides: bool,
    /// It was told to end for taking longer than it may.
    pub over_time: bool,
    /// The hosts and ports it asked for that were not on its list, each once.
    pub refused: Vec<String>,
    /// What became of the values it was to use and not to hold: which went into how many requests to which host.
    pub told: Vec<String>,
    /// The hosts and ports it asked for that were on its list, each once.
    pub allowed: Vec<String>,
    /// What `told` says, as numbers and names.
    pub counted: secret::Counted,
    /// The processor time that everything in it used, in thousandths of a second.
    pub cpu_ms: u64,
    /// The most memory it held at one time, in megabytes, where the kernel says.
    pub memory_mb: Option<u64>,
}

/// Where a "1" ends each sandbox that stays, for the signal handler.
static KILL: [AtomicI32; 4096] = [const { AtomicI32::new(-1) }; 4096];
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Where a stop is told to the one sandbox of this process that passes it on to its command before it is ended, and
/// the signal that came first. -1 and 0 when there is none.
static TOLD: AtomicI32 = AtomicI32::new(-1);
static STOPPED_BY: AtomicI32 = AtomicI32::new(0);

/// How long a command has to end by itself once a stop was passed on to it.
pub const TO_END: Duration = Duration::from_secs(10);

/// How long it has once it was killed, before all that is in its sandbox is.
const TO_KILL: Duration = Duration::from_secs(2);

/// How many looks in a row may find a folder that can't be read, as one is that is being installed, before what a sandbox
/// holds on disk is taken to be hidden.
const UNREAD_MOST: u32 = 12;

extern "C" fn end(signal: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
    let _ = STOPPED_BY.compare_exchange(0, signal, Ordering::Relaxed, Ordering::Relaxed);
    let told = TOLD.load(Ordering::Relaxed);
    if told >= 0 {
        // SAFETY: as below.
        unsafe { libc::write(told, c"s".as_ptr().cast(), 1) };
    }
    for place in &KILL {
        let fd = place.load(Ordering::Relaxed);
        if fd >= 0 {
            // SAFETY: write is allowed in a signal handler, and the file is open for as long as its number is here.
            unsafe { libc::write(fd, c"1".as_ptr().cast(), 1) };
        }
    }
}

/// Whether Ctrl-C or `kill` ended the sandboxes that stay.
pub fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
}

/// What a sandbox that stays may use besides its files.
pub struct Means<'a> {
    pub limits: &'a Limits,
    /// How many processors' worth of time, when that is limited.
    pub cpus: Option<f64>,
    /// How many megabytes the copy may hold on disk, when that is limited: its files, its home folder and /tmp.
    pub disk_mb: Option<u64>,
    /// More megabytes than that, should whoever holds this have raised the limit while the command runs: the higher
    /// of the two is what the copy may hold.
    pub more_disk: Option<&'a std::sync::atomic::AtomicU64>,
    /// A file out here that takes what the command says, where there is one: it counts as what the copy holds on
    /// disk, or a command could fill this machine's disk by what it prints.
    pub said: Option<&'a Path>,
    /// A way out to the network.
    pub network: bool,
    /// A way out to these hosts alone, through a proxy on this side of the sandbox.
    pub allow: Option<&'a Listed>,
    /// A file that takes what the command writes, in place of this process's own output.
    pub log: Option<&'a Path>,
    /// Values the command is to use and not to hold: it is given a stand-in for each, and the value is put in on
    /// the way to the hosts it is for.
    pub secrets: Option<&'a secret::Secrets>,
    /// The requests the command may make to the hosts that are named with them.
    pub rules: Option<&'a secret::Rules>,
    /// Who answers when a program in the sandbox asks this side a question, as `cardboard ask` does.
    pub asked: Option<&'a Asked<'a>>,
    /// Who is told of a host that a program in the sandbox tried to reach and was refused, where it can ask for
    /// more.
    pub tried: Option<&'a Tried<'a>>,
    /// A stop that is sent to this program (Ctrl-C, `kill`, a terminal that goes) is passed on to the command,
    /// which then has ten seconds to end by itself.
    pub gently: bool,
    /// How many seconds the command may take, when that is limited. It is told to end then, as by a stop.
    pub seconds: Option<u64>,
    /// Nobody uses what the sandbox wrote once its command is over, so that it is ended and not waited for.
    pub passing: bool,
    /// Told what the command ended with, when others that joined it still run and the sandbox goes on for them.
    pub parted: Option<&'a (dyn Fn(i32, bool) + Sync + 'a)>,
    /// Who is told of each request to a host whose requests are read: a host a value is for, or one under rules.
    pub each: Option<&'a std::sync::Arc<secret::Each>>,
}

/// Answers a question from inside a sandbox: given its words, an exit code and what to say.
pub type Asked<'a> = dyn Fn(&[String], &dyn Fn() -> bool) -> (i32, String) + Sync + 'a;

/// Told of a place a program in a sandbox tried to reach and was refused: a name, or a host and its port.
pub type Tried<'a> = dyn Fn(&str, &dyn Fn() -> bool) + Sync + 'a;

/// Where a sandbox that stays finds the socket for its questions, and the program that asks them.
pub const ASK: &str = "/run/ask/s";

/// Waits for questions from the sandbox on a socket in the folder `ask`, and answers each with `asked`, several at a time, until
/// the sandbox is over.
fn answer(ask: &Path, asked: &Asked, over: &calls::Over) -> Result<(), String> {
    use std::os::unix::net::UnixListener;
    const AT_ONCE: usize = 32;
    let folder = fs::File::open(ask).map_err(during(ask.display()))?;
    let listener = UnixListener::bind(format!("/proc/self/fd/{}/s", folder.as_raw_fd())).map_err(during("a socket"))?;
    listener.set_nonblocking(true).map_err(during("a socket"))?;
    let busy = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        loop {
            match over.waits(Some(listener.as_raw_fd())) {
                (_, true) => return Ok(()),
                (false, _) => continue,
                (true, _) => {}
            }
            if busy.load(Ordering::Relaxed) >= AT_ONCE {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            let Ok((asker, _)) = listener.accept() else { continue };
            busy.fetch_add(1, Ordering::Relaxed);
            let busy = &busy;
            let one = move || {
                answers_one(&asker, asked, over);
                busy.fetch_sub(1, Ordering::Relaxed);
            };
            if std::thread::Builder::new().spawn_scoped(scope, one).is_err() {
                busy.fetch_sub(1, Ordering::Relaxed);
            }
        }
    })
}

/// Reads what one command in the sandbox asks, and writes the answer once there is one.
fn answers_one(asker: &UnixStream, asked: &Asked, over: &calls::Over) {
    use std::io::Write;
    let _ = asker.set_nonblocking(false);
    let _ = asker.set_read_timeout(Some(Duration::from_secs(5)));
    let (mut words, mut asker) = (vec![], asker);
    if asker.take(64 << 10).read_to_end(&mut words).is_err() {
        return;
    }
    let words: Vec<String> =
        words.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
    let waits = || {
        let mut end = [libc::pollfd { fd: asker.as_raw_fd(), events: 0, revents: 0 }];
        // SAFETY: one entry, as said, and no waiting.
        unsafe { libc::poll(end.as_mut_ptr(), 1, 0) };
        !over.set.load(Ordering::Relaxed) && end[0].revents & (libc::POLLHUP | libc::POLLERR) == 0
    };
    let (code, text) = asked(&words, &waits);
    let _ = asker.write_all(format!("{code}\n{text}").as_bytes());
}

/// The address at which a sandbox with a network finds a resolver: pasta passes questions on to this machine's.
const RESOLVER: &str = "169.254.1.1";

/// Sends signals to the command of a sandbox, by its number where that is known already, and else once it is there, unless
/// it is `over` by then. Whether the first was sent.
fn tell(group: &Cgroup, started: &std::sync::atomic::AtomicU32, signals: &[libc::c_int], over: &dyn Fn() -> bool) -> bool {
    let began = Instant::now();
    let command = loop {
        match started.load(Ordering::Relaxed) {
            0 => match join::command_now(&group.0) {
                Ok(pid) => break pid,
                Err(_) if over() || !group.0.exists() || began.elapsed() > Duration::from_secs(3) => return false,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            },
            pid => break pid,
        }
    };
    // SAFETY: a signal to a process of this user's own, by its number.
    let sent = |signal: &libc::c_int| !over() && unsafe { libc::kill(command as libc::pid_t, *signal) } == 0;
    signals.iter().map(sent).fold(None, |first, sent| first.or(Some(sent))).unwrap_or(false)
}

/// What a stop is passed on by, for one sandbox that stays.
struct Stops<'a> {
    hears: &'a std::io::PipeReader,
    group: &'a Cgroup,
    /// The folder of its box, where those that joined are written down.
    keep: &'a Path,
    /// The command's process, where that is known.
    started: &'a std::sync::atomic::AtomicU32,
    /// The command has ended, and others go on.
    parted: &'a AtomicBool,
    /// The sandbox is over.
    ended: &'a AtomicBool,
}

impl Stops<'_> {
    /// The next word, within so many thousandths of a second: `s` for a stop, `e` for the end of the sandbox.
    fn next(&self, most: libc::c_int) -> Option<u8> {
        let mut wait = [libc::pollfd { fd: self.hears.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        // SAFETY: one entry, as said.
        let came = unsafe { libc::poll(wait.as_mut_ptr(), 1, most) } > 0;
        let (mut word, mut hears) = ([0u8; 1], self.hears);
        came.then(|| hears.read(&mut word).map_or(b'e', |n| if n == 1 { word[0] } else { b'e' }))
    }

    /// Passes each stop on until the sandbox is over. One of whoever waits for the command is for the command alone, and
    /// any other for all that runs.
    fn pass_on(&self) {
        let mut word = self.next(-1);
        while word == Some(b's') {
            word = if parting::by_its_caller() { self.to_the_command() } else { self.to_all() };
        }
    }

    fn to_the_command(&self) -> Option<u8> {
        let first = STOPPED_BY.load(Ordering::Relaxed);
        let over = || self.parted.load(Ordering::Relaxed) || self.ended.load(Ordering::Relaxed);
        for signal in [first, libc::SIGKILL] {
            if over() {
                return self.next(-1);
            }
            if signal != libc::SIGKILL && parting::has_no_caller() {
                continue;
            }
            let has =
                if tell(self.group, self.started, &[signal], &over) && signal != libc::SIGKILL { TO_END } else { TO_KILL };
            let told = Instant::now();
            while !over() && told.elapsed() < has {
                match self.next(50) {
                    Some(b's') if parting::by_its_caller() && signal == libc::SIGKILL => {}
                    Some(b's') if parting::by_its_caller() => break,
                    None => {}
                    other => return other,
                }
            }
        }
        if !over() {
            let _ = self.group.put("cgroup.kill", "1");
        }
        self.next(-1)
    }

    fn to_all(&self) -> Option<u8> {
        let over = || self.parted.load(Ordering::Relaxed) || self.ended.load(Ordering::Relaxed);
        let joined = parting::joined(self.keep);
        let mut holds_up = if joined.is_empty() { None } else { parting::holds_up(self.keep) };
        for one in joined {
            // SAFETY: two signals to a program that was written down as having joined, and was just seen to be that one. The
            // second wakes one that was suspended, which hears of nothing else.
            unsafe {
                libc::kill(one as libc::pid_t, libc::SIGTERM);
                libc::kill(one as libc::pid_t, libc::SIGCONT);
            }
        }
        tell(self.group, self.started, &[STOPPED_BY.load(Ordering::Relaxed), libc::SIGCONT], &over);
        let told = Instant::now();
        while told.elapsed() < TO_END {
            match self.next(if holds_up.is_some() { 20 } else { 500 }) {
                Some(b's') => break,
                None if parting::joined(self.keep).is_empty() => holds_up = None,
                None => {}
                other => return other,
            }
        }
        drop(holds_up);
        let _ = self.group.put("cgroup.kill", "1");
        self.next(-1)
    }
}

/// Puts pasta in front of a sandbox, and between the two this program, which closes what no box is to reach. A shell
/// starts it: Ubuntu's AppArmor profile lets pasta start the programs in /usr/bin and /bin and no other.
fn pasta(inner: &Command, exe: &Path) -> Result<Command, String> {
    let found = Command::new("pasta").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !found.is_ok_and(|s| s.success()) {
        return Err(
            "--network needs pasta, which gives a box a way out and leaves its ports its own: install passt. Or give \
                    `--allow '*'`, which needs nothing installed and opens every host by its name on the ports of the web"
                .into(),
        );
    }
    let mut c = Command::new(bwrap::found(Path::new("pasta")).ok_or("pasta is not on the PATH")?);
    c.env_clear().envs(inner.get_envs().filter_map(|(k, v)| Some((k, v?))));
    c.args(["--quiet", "--config-net", "--no-map-gw", "--dns-forward", RESOLVER]);
    c.args(["-t", "none", "-u", "none", "-T", "none", "-U", "none", "--"]);
    c.args(["/bin/sh", "-c", "exec \"$@\"", "sh"]);
    c.arg(exe).args(["inside", "--closes", "--"]).arg(inner.get_program()).args(inner.get_args());
    Ok(c)
}

/// The files of a box's folder that hold the authorities its command trusts, and what apt is told in a box where it is root.
const AUTHORITIES: &str = "authorities.pem";
const APT: &str = "apt.conf";

/// How a command ends for which there is no room on disk from the start, where that is so.
fn too_full(keep: &Path, mb: u64) -> Option<Stayed> {
    let (bytes, whole) = takes(&["files", "home", "log", "caches", "system/top"].map(|part| keep.join(part)));
    let over = bytes > mb << 20;
    (over || !whole).then(|| Stayed { code: 137, over_disk: true, hides: !over, ..Stayed::default() })
}

/// The note in a box's folder of where its sandbox is, for as long as this is held.
struct Noted(PathBuf, PathBuf);

impl Noted {
    fn down(keep: &Path, group: &Cgroup, which: u64) -> Result<Noted, String> {
        let noted = Noted(keep.join("cgroup"), keep.join("cgroup.is"));
        fs::write(&noted.1, which.to_string()).map_err(during(noted.1.display()))?;
        fs::write(&noted.0, group.0.as_os_str().as_bytes()).map_err(during(noted.0.display()))?;
        Ok(noted)
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(&self.1);
    }
}

/// The name a box goes by to the programs in it, which is the box's own where that can be the name of a host, and never this
/// machine's: that often has its owner's in it.
fn host_name(keep: &Path) -> String {
    const MOST: usize = 63;
    let name = keep.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let name: String = name.chars().map(plain).take(MOST).collect();
    match name.trim_matches('-') {
        "" | "localhost" => "box".to_string(),
        name => name.to_string(),
    }
}

/// What stands between a sandbox and the hosts it may reach.
struct Gate {
    /// Who reads the requests to hosts that a value or a rule is for.
    secure: Option<std::sync::Arc<secret::Secure>>,
    /// The proxy at work, and the socket by which the sandbox hands it the place where it listens.
    passes: Option<(proxy::Proxy, UnixStream)>,
    /// What opens the ports below 1024 in a sandbox with no way out, and the pipe at which the sandbox waits for that.
    ports: Option<Ports>,
}

/// The process that opens a sandbox's ports, the socket it is told by, and the two ends of the pipe.
struct Ports {
    agent: (std::process::Child, UnixStream),
    waits: std::io::PipeReader,
    done: std::io::PipeWriter,
}

impl Ports {
    fn opened_for(place: &Place, means: &Means, exe: &Path) -> Option<Ports> {
        let own = means.allow.is_none() && !means.network && !place.alone;
        if !own || !place.system.is_some_and(|system| system.low_ports) {
            return None;
        }
        let (waits, done) = std::io::pipe().ok()?;
        Some(Ports { agent: direct::start(exe, false).ok()?, waits, done })
    }
}

impl Gate {
    fn of(place: &Place, means: &Means, keep: &Path, exe: &Path, group: &Cgroup) -> Result<Gate, String> {
        let (no_secrets, no_rules) = (secret::Secrets::default(), secret::Rules::default());
        let (secrets, rules) = (means.secrets.unwrap_or(&no_secrets), means.rules.unwrap_or(&no_rules));
        let secure = match (secrets.is_empty() && rules.is_empty(), means.allow) {
            (true, Some(_)) if means.asked.is_some() => secret::Secure::new(secrets, rules)
                .ok()
                .map(|secure| std::sync::Arc::new(secure.telling(means.each.cloned()).asking(means.asked.is_some()))),
            (true, _) => None,
            (false, None) => {
                return Err(
                    "requests are read on the way to their host, which needs the list of hosts a box may reach".into()
                );
            }
            (false, Some(_)) => Some(std::sync::Arc::new(
                secret::Secure::new(secrets, rules)?.telling(means.each.cloned()).asking(means.asked.is_some()),
            )),
        };
        let authorities = keep.join(AUTHORITIES);
        if let Some(secure) = &secure {
            fs::write(&authorities, secure.list()).map_err(during(authorities.display()))?;
        }
        let proxied = match means.allow {
            Some(allow) => {
                let (ours, theirs) = UnixStream::pair().map_err(during("a socket for the proxy"))?;
                let agent = direct::start(exe, true).ok();
                Some((proxy::serve(ours, allow, &keep.join("asked"), agent, &group.0, secure.clone())?, theirs))
            }
            None => None,
        };
        Ok(Gate { secure, passes: proxied, ports: Ports::opened_for(place, means, exe) })
    }
}

/// The variables a sandbox's command finds: those that lead it through the gate, and those it was given.
fn variables(
    place: &Place,
    means: &Means,
    keep: &Path,
    gate: &Gate,
    on_a_terminal: bool,
) -> Result<Vec<(String, String)>, String> {
    let mut env = vec![];
    if let Some(kind) = std::env::var("TERM").ok().filter(|_| on_a_terminal) {
        env.push(("TERM".to_string(), kind));
        env.push(("PS1".to_string(), prompt(&host_name(keep))));
    }
    if gate.passes.is_some() {
        let at = format!("http://127.0.0.1:{}", proxy::PORT);
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"] {
            env.push((name.to_string(), at.clone()));
        }
        for name in ["NO_PROXY", "no_proxy"] {
            env.push((name.to_string(), "localhost,127.0.0.1,::1".to_string()));
        }
        env.push(("NODE_USE_ENV_PROXY".to_string(), "1".to_string()));
    }
    if gate.secure.is_some() {
        for name in secret::ASKED_IN {
            env.push((name.to_string(), secret::LIST.to_string()));
        }
        env.extend(means.secrets.iter().flat_map(|secrets| secrets.variables()));
    }
    if place.system.is_some_and(|system| system.as_root) {
        let apt = keep.join(APT);
        fs::write(&apt, "APT::Sandbox::User \"root\";\n").map_err(during(apt.display()))?;
        env.push(("APT_CONFIG".to_string(), "/run/apt.conf".to_string()));
    }
    env.extend(place.env.iter().cloned());
    Ok(env)
}

/// Takes away the empty file that an earlier command left where something was laid over it, so that the image's shows.
fn is_shown_again(top: &Path, place: &str) {
    if places::left_empty(top, place) {
        let _ = fs::remove_file(top.join(place.trim_start_matches('/')));
    }
}

/// What a sandbox in namespaces is made with.
struct Shown<'a> {
    place: &'a Place<'a>,
    means: &'a Means<'a>,
    keep: &'a Path,
    home: &'a Path,
    tmp: &'a Path,
    ask: &'a Path,
    exe: &'a Path,
    gate: &'a Gate,
    group: &'a Path,
}

impl Shown<'_> {
    /// The bubblewrap command line, up to the words of the sandbox's own command.
    fn command(&self, ends: &Option<[OwnedFd; 3]>) -> Result<Command, String> {
        let Shown { place, means, keep, home, tmp, ask, exe, .. } = *self;
        let mut c = bwrap(place, false);
        c.args(["--as-pid-1", "--hostname", &host_name(keep)]);
        let as_root = place.system.is_some_and(|system| system.as_root);
        if as_root {
            c.arg("--ro-bind").arg(keep.join(APT)).arg("/run/apt.conf");
        }
        if let Some(system) = place.system {
            self.own_system(&mut c, system)?;
        }
        c.args(["--ro-bind-try", places::PROCESSORS, places::PROCESSORS]);
        if cgroup::real(self.group) {
            c.arg("--ro-bind").arg(self.group).arg(places::LIMITS);
        }
        let mut who: Vec<String> = match (ends, means.network) {
            (Some(ends), false) => {
                std::iter::once("--ends".to_string()).chain(ends.iter().map(|end| end.as_raw_fd().to_string())).collect()
            }
            (Some(_), true) => vec!["--fetches-ends".to_string()],
            (None, _) => vec![],
        };
        if let Some(ports) = &self.gate.ports {
            who.extend(["--waits".to_string(), ports.waits.as_raw_fd().to_string()]);
        }
        who.extend(
            place
                .system
                .iter()
                .flat_map(|system| ["--as", if system.as_root { "root" } else { "system" }].map(String::from)),
        );
        for layer in place.home {
            c.arg("--overlay-src").arg(layer);
        }
        match place.home.is_empty() {
            true => c.arg("--bind").arg(home).arg("/home/user"),
            false => {
                let beside = keep.join("home-work");
                fs::create_dir_all(&beside).map_err(during(beside.display()))?;
                c.arg("--overlay").arg(home).arg(&beside).arg("/home/user")
            }
        };
        c.arg("--bind").arg(tmp).arg("/tmp");
        for folder in [Some(place.work), place.start].into_iter().flatten() {
            let below = |own: &str| folder.strip_prefix(own).ok();
            match (below("/home/user"), below("/tmp"), place.system) {
                (Some(rest), _, _) => places::real(home, rest, true)?,
                (_, Some(rest), _) => places::real(tmp, rest, true)?,
                (_, _, Some(system)) if folder == place.work => {
                    let all = opened::all(&system.top, &system.layers);
                    opened::real(&system.top, &crate::changed::Stack::of(&all), folder, true)?
                }
                (_, _, Some(system)) => {
                    opened::starts_in(&system.layers, &system.top, folder)?;
                }
                _ => {}
            }
        }
        for l in place.layers {
            c.arg("--overlay-src").arg(l);
        }
        match place.layers.is_empty() {
            true => c.arg("--bind").arg(keep.join("files")).arg(place.work),
            false => c.arg("--overlay").arg(keep.join("files")).arg(keep.join("work")).arg(place.work),
        };
        for cached in place.caches {
            places::real(home, &cached.at, true)?;
            for layer in &cached.layers {
                c.arg("--overlay-src").arg(layer);
            }
            match cached.layers.is_empty() {
                true => c.arg("--bind").arg(&cached.top),
                false => c.arg("--overlay").arg(&cached.top).arg(&cached.beside),
            };
            c.arg(Path::new("/home/user").join(&cached.at));
        }
        c.arg("--ro-bind").arg(exe).arg("/run/inside").arg("--chdir").arg(place.start.unwrap_or(place.work));
        c.arg("--ro-bind").arg(exe).arg("/run/bin/verdict").arg("--ro-bind").arg(exe).arg("/run/bin/cardboard");
        c.arg("--bind").arg(ask).arg("/run/ask");
        if let Some((_, theirs)) = &self.gate.passes {
            let theirs = theirs.as_raw_fd();
            for &f in place.of_the_host(&["/etc/pki", "/etc/ca-certificates"]) {
                c.args(["--ro-bind-try", f, f]);
            }
            if self.gate.secure.is_some() {
                self.authorities(&mut c)?;
            }
            c.args(["--", "/run/inside", "inside"]).args(who).args(["--proxy", &theirs.to_string()]);
        } else if means.network {
            // SAFETY: these only read numbers and can't fail.
            let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
            c.arg("--share-net");
            if !as_root {
                c.args(["--uid", &user.to_string(), "--gid", &group.to_string()]);
            }
            for &f in place.of_the_host(&["/etc/nsswitch.conf", "/etc/pki", "/etc/ca-certificates"]) {
                c.args(["--ro-bind-try", f, f]);
            }
            c.args(["--", "/run/inside", "inside"]).args(who).args(["--resolver", RESOLVER]);
        } else {
            c.args(["--", "/run/inside", "inside"]).args(who);
        }
        Ok(c)
    }

    /// Makes real what is mounted in a system of the sandbox's own, and shows the files of it that are not the image's.
    fn own_system(&self, c: &mut Command, system: &System) -> Result<(), String> {
        for list in secret::LISTS {
            is_shown_again(&system.top, list);
        }
        for file in places::FILES {
            is_shown_again(&system.top, file);
        }
        let layers = opened::all(&system.top, &system.layers);
        let whole = crate::changed::Stack::of(&layers);
        for folder in places::FOLDERS {
            opened::real(&system.top, &whole, folder, true)?;
        }
        for file in places::FILES {
            let of_dnf = places::DNF.iter().any(|(at, _)| *at == file);
            let zone = Path::new("/").join(file) == Path::new(places::ZONE);
            if !of_dnf && !(zone && (system.as_root || places::has_a_zone_of_its_own(&system.top))) {
                opened::real(&system.top, &whole, file, false)?;
            }
        }
        match system.as_root {
            true => self.tells_dnf(c, system, &whole)?,
            false => self.names_the_user(c, &whole)?,
        }
        for tool in self.place.tools {
            opened::real(&system.top, &whole, tool, true)?;
        }
        let (hosts, resolver) = (self.keep.join("hosts"), self.keep.join("resolv.conf"));
        fs::write(&hosts, places::hosts(&host_name(self.keep))).map_err(during(hosts.display()))?;
        fs::write(&resolver, "").map_err(during(resolver.display()))?;
        c.arg("--ro-bind").arg(&hosts).arg("/etc/hosts").arg("--bind").arg(&resolver).arg("/etc/resolv.conf");
        Ok(())
    }

    /// Tells dnf, where a system has one, to leave out what a file may do beyond its user, which nobody in a box can give:
    /// a package with such a file would not be installed.
    fn tells_dnf(&self, c: &mut Command, system: &System, whole: &crate::changed::Stack) -> Result<(), String> {
        for (n, (file, says)) in places::DNF.iter().enumerate() {
            let read = Path::new(file).parent().and_then(|folder| whole.find(folder)).is_some_and(|(_, is)| is.is_dir());
            if read {
                opened::real(&system.top, whole, file, false)?;
                let own = self.keep.join(format!("dnf-{n}"));
                fs::write(&own, says).map_err(during(own.display()))?;
                c.arg("--ro-bind").arg(&own).arg(Path::new("/").join(file));
            }
        }
        Ok(())
    }

    /// Shows a system's lists of users and groups with a name for whoever runs the command, where it has such lists.
    fn names_the_user(&self, c: &mut Command, whole: &crate::changed::Stack) -> Result<(), String> {
        const LONGEST: u64 = 1 << 20;
        // SAFETY: these only read numbers and can't fail.
        let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
        for (list, id, rest) in [("passwd", user, format!("{group}::/home/user:/bin/sh")), ("group", group, String::new())] {
            let found = whole.find(&Path::new("etc").join(list)).filter(|(_, is)| is.is_file() && is.len() <= LONGEST);
            let Some(names) = found.and_then(|(at, _)| fs::read(at).ok()) else { continue };
            let own = self.keep.join(format!("etc-{list}"));
            let with = places::with_the_user(&String::from_utf8_lossy(&names), id, &rest);
            fs::write(&own, with).map_err(during(own.display()))?;
            c.arg("--ro-bind").arg(&own).arg(Path::new("/etc").join(list));
        }
        Ok(())
    }

    /// Shows the list of authorities that holds the gate's own, where programs look for such a list.
    fn authorities(&self, c: &mut Command) -> Result<(), String> {
        let (place, authorities) = (self.place, self.keep.join(AUTHORITIES));
        c.arg("--ro-bind").arg(&authorities).arg(secret::LIST);
        let outside = place.root.map_or(Path::new("/"), |root| root.path());
        let kept = |list: &str| match place.system {
            Some(system) => {
                let has = |layer: &&PathBuf| layer.join(list.trim_start_matches('/')).symlink_metadata().is_ok();
                system.layers.iter().rev().find(has).is_some_and(|layer| places::plain_file(layer, list))
            }
            None => places::plain_file(outside, list),
        };
        for list in secret::LISTS {
            if kept(list) {
                if let Some(system) = place.system {
                    let all = opened::all(&system.top, &system.layers);
                    opened::real(&system.top, &crate::changed::Stack::of(&all), list, false)?;
                }
                c.arg("--ro-bind").arg(&authorities).arg(list);
            }
        }
        Ok(())
    }
}

/// Hands a place that a program tried on to whoever can be asked for it, in a thread of its own, and so many at once at most.
fn hands_on<'s>(
    scope: &'s std::thread::Scope<'s, '_>,
    place: String,
    tried: &'s Tried,
    ended: &'s AtomicBool,
    handed: &'s std::sync::atomic::AtomicUsize,
) {
    const AT_ONCE: usize = 32;
    if ended.load(Ordering::Relaxed) || handed.fetch_add(1, Ordering::Relaxed) >= AT_ONCE {
        handed.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    let one = move || {
        tried(&place, &|| !ended.load(Ordering::Relaxed));
        handed.fetch_sub(1, Ordering::Relaxed);
    };
    if std::thread::Builder::new().spawn_scoped(scope, one).is_err() {
        handed.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Holds the command of a sandbox to its time.
struct Time<'a> {
    group: &'a Cgroup,
    started: &'a std::sync::atomic::AtomicU32,
    over_time: &'a AtomicBool,
    /// The command has ended, and others go on.
    parted: &'a AtomicBool,
    ended: &'a AtomicBool,
    /// Hears when the sandbox is over.
    late: std::sync::mpsc::Receiver<()>,
    /// What is there once the command could begin, where that takes a machine of its own.
    from: Option<PathBuf>,
}

impl Time<'_> {
    /// Tells the command to end once its time is over, ends it where it does not, and leaves whoever joined.
    fn holds(self, most: Duration) {
        let runs_on = |most: Duration| {
            let began = Instant::now();
            while !self.parted.load(Ordering::Relaxed) && began.elapsed() < most {
                let look = Duration::from_millis(50).min(most - began.elapsed().min(most));
                if self.late.recv_timeout(look) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    return false;
                }
            }
            !self.parted.load(Ordering::Relaxed)
        };
        while self.from.as_ref().is_some_and(|from| !from.exists()) {
            if self.late.recv_timeout(Duration::from_millis(10)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                return;
            }
        }
        let whole = self.late.recv_timeout(most);
        if whole != Err(std::sync::mpsc::RecvTimeoutError::Timeout) || self.parted.load(Ordering::Relaxed) {
            return;
        }
        self.over_time.store(true, Ordering::Relaxed);
        let over = || self.parted.load(Ordering::Relaxed) || self.ended.load(Ordering::Relaxed);
        for (signal, has) in [(libc::SIGTERM, TO_END), (libc::SIGKILL, TO_KILL)] {
            let has = if tell(self.group, self.started, &[signal], &over) { has } else { TO_KILL };
            if over() || !runs_on(has) {
                return;
            }
        }
        let _ = self.group.put("cgroup.kill", "1");
    }
}

/// How often what a sandbox holds on disk is looked at, at least where it may soon be too much, and at least in any case; and
/// more in a second than any program writes.
const LOOKS_AT_LEAST: Duration = Duration::from_millis(250);
const LOOKS_IN_ANY_CASE: Duration = Duration::from_secs(2);
const WRITTEN_IN_A_SECOND: u64 = 8 << 30;

/// When to look again, with so much left and after a look that took so long: no sooner than all of it could be written, and looking
/// takes a twentieth of the time at most.
fn until_the_next_look(left: u64, took: Duration) -> Duration {
    let soonest = Duration::from_secs_f64(left as f64 / WRITTEN_IN_A_SECOND as f64).min(LOOKS_IN_ANY_CASE);
    soonest.max(took * 20).max(LOOKS_AT_LEAST)
}

/// With more than this left, all of it is gone over only so often, unless the disk has less free by all that is left.
const FAR_FROM_IT: u64 = 1 << 30;
const GOES_OVER_ALL: Duration = Duration::from_secs(10);

/// What a sandbox was found to hold on disk, when all of it was gone over last.
struct Found {
    at: Instant,
    took: Duration,
    left: u64,
    /// What the disk had free just before.
    free: Option<u64>,
}

impl Found {
    /// How long after this all of it is to be gone over again, where the disk has so much free by now. A sandbox can't have
    /// added more than the disk has less, unless somebody else made room meanwhile, for which all of it is gone over all the same.
    fn holds_for(&self, free: Option<u64>) -> Duration {
        let less = self.free.zip(free).map(|(then, now)| then.saturating_sub(now));
        match self.left > FAR_FROM_IT && less.is_some_and(|less| less < self.left - FAR_FROM_IT) {
            true => GOES_OVER_ALL,
            false => until_the_next_look(self.left, self.took),
        }
    }
}

/// How much the disk under a folder has free, whoever it is for.
fn free_under(folder: &Path) -> Option<u64> {
    let folder = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: a string that ends in a zero, and room for the answer, which is read only when it was given.
    unsafe {
        let mut is = std::mem::zeroed::<libc::statvfs>();
        (libc::statvfs(folder.as_ptr(), &raw mut is) == 0).then(|| is.f_bfree as u64 * is.f_frsize as u64)
    }
}

/// Holds a sandbox to what it may keep on disk, by looking.
struct Disk<'a> {
    folders: Vec<PathBuf>,
    /// What started commands said, of which only what came since counts.
    called: [PathBuf; 1],
    before: u64,
    mb: u64,
    more: Option<&'a std::sync::atomic::AtomicU64>,
    group: &'a Cgroup,
    over: &'a AtomicBool,
    hides: &'a AtomicBool,
}

impl<'a> Disk<'a> {
    fn of(
        keep: &Path,
        means: &Means<'a>,
        mb: u64,
        (group, over, hides): (&'a Cgroup, &'a AtomicBool, &'a AtomicBool),
    ) -> Disk<'a> {
        let mut folders = vec![
            keep.join("files"),
            keep.join("home"),
            keep.join("tmp"),
            keep.join("log"),
            keep.join("caches"),
            keep.join("system/top"),
        ];
        folders.extend(means.said.map(Path::to_path_buf));
        let called = [keep.join("called")];
        let before = takes(&called).0;
        Disk { folders, called, before, mb, more: means.more_disk, group, over, hides }
    }

    /// Looks until the sandbox is over, and ends it where it has too much or hides what it has.
    fn holds(mut self, over: &std::sync::mpsc::Receiver<()>) {
        let (mut pause, mut unread, mut found) = (LOOKS_AT_LEAST, 0, None::<Found>);
        while over.recv_timeout(pause) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let free = free_under(&self.folders[0]);
            if found.as_ref().is_some_and(|found| found.at.elapsed() < found.holds_for(free)) {
                continue;
            }
            let began = Instant::now();
            let said = takes(&self.called).0;
            self.before = self.before.min(said);
            let (bytes, whole) = takes(&self.folders);
            let most = self.mb.max(self.more.map_or(0, |more| more.load(Ordering::Relaxed)));
            unread = if whole { 0 } else { unread + 1 };
            let too_much = bytes + said - self.before > most << 20;
            if too_much || unread == UNREAD_MOST {
                self.hides.store(!too_much, Ordering::Relaxed);
                self.over.store(true, Ordering::Relaxed);
                let _ = self.group.put("cgroup.kill", "1");
                return;
            }
            let (left, took) = ((most << 20).saturating_sub(bytes + said.saturating_sub(self.before)), began.elapsed());
            pause = if whole { until_the_next_look(left, Duration::ZERO) } else { LOOKS_AT_LEAST };
            found = whole.then(|| Found { at: Instant::now(), took, left, free });
        }
    }
}

/// A sandbox that lasts as long as its command and keeps what it writes: /work is the layers with `keep/files` on
/// top, and the home folder is `keep/home`.
pub fn stay(cg: &Cgroups, place: &Place, keep: &Path, means: &Means, command: &[String]) -> Result<Stayed, String> {
    keep_files_back();
    if let Some(full) = means.disk_mb.and_then(|mb| too_full(keep, mb)) {
        return Ok(full);
    }
    let mut terminal = if means.log.is_none() { tty::Terminal::open() } else { None };
    let exe = this_program()?;
    let ask = keep.join("ask");
    let _ = fs::remove_dir_all(&ask);
    fs::create_dir_all(&ask).map_err(during(ask.display()))?;
    let group = cg.child(&place.vm.map_or_else(|| means.limits.clone(), |_| vm::around(means.limits)))?;
    if let Some(n) = means.cpus {
        group.put("cpu.max", &format!("{} 100000", (n * 100_000.0) as u64))?;
    }
    let which = fs::metadata(&group.0).map(|is| is.ino()).map_err(during(group.0.display()))?;
    parting::on_a_stop(end);
    let outside = parting::Outside::ready(keep, &ask, which)?;
    let (home, tmp) = (keep.join("home"), keep.join("tmp"));
    crate::store::remove(&tmp);
    for d in [&home, &tmp] {
        fs::create_dir_all(d).map_err(during(d.display()))?;
    }
    let noted = Noted::down(keep, &group, which)?;
    let gate = Gate::of(place, means, keep, &exe, &group)?;
    let env = variables(place, means, keep, &gate, terminal.is_some())?;
    let place = &Place { env: &env, ..*place };
    let open = place.system.iter().flat_map(|system| &system.open).map(|opened| opened.beside.join("work"));
    let besides: Vec<PathBuf> = place.caches.iter().map(|cached| cached.beside.join("work")).chain(open).collect();
    let (alone, in_vm) = (place.alone, place.vm.is_some());
    let answering = if alone { Some(UnixStream::pair().map_err(during("a socket for the command"))?) } else { None };
    let mut holds = landlock::held(place, &home, &tmp, &group.0);
    let apart = !alone && means.log.is_none();
    let ends = match (apart, &terminal) {
        (false, _) => None,
        (true, Some(terminal)) => Some(terminal.ends().map_err(during("a terminal for the command"))?),
        (true, None) => Some(own_ends().map_err(during("this program's input and output"))?),
    };
    let mut c = if let Some((_, theirs)) = &answering {
        landlock::command(&exe, place, &home, &tmp, theirs, command)
    } else {
        let mut c = Shown { place, means, keep, home: &home, tmp: &tmp, ask: &ask, exe: &exe, gate: &gate, group: &group.0 }
            .command(&ends)?;
        if let Some(parts) = place.vm {
            c = vm::sandbox(
                &c,
                parts,
                &vm::Shape::of(
                    means.limits,
                    means.cpus,
                    means.asked.is_some(),
                    place.system.is_some_and(|system| system.low_ports),
                ),
            )?;
        }
        c.arg("--").args(command);
        if means.network { pasta(&c, &exe)? } else { c }
    };
    if !alone && !cg.real() {
        let mut keeper = Command::new(&exe);
        keeper.env_clear().envs(c.get_envs().filter_map(|(k, v)| Some((k, v?))));
        keeper.args(["inside", "--keeps"]).arg(&group.0).arg("--").arg(c.get_program()).args(c.get_args());
        c = keeper;
    }
    let mut handed_in: Vec<RawFd> = gate.passes.iter().map(|(_, theirs)| theirs.as_raw_fd()).filter(|_| !alone).collect();
    handed_in.extend(gate.ports.iter().map(|ports| ports.waits.as_raw_fd()));
    handed_in.extend(ends.iter().flatten().map(|end| end.as_raw_fd()).filter(|_| !means.network));
    // SAFETY: fcntl is async-signal-safe. The sandbox's first program has to find these files open.
    unsafe {
        c.pre_exec(move || match handed_in.iter().all(|file| libc::fcntl(*file, libc::F_SETFD, 0) == 0) {
            true => Ok(()),
            false => Err(std::io::Error::last_os_error()),
        });
    }
    within(&mut c, &group)?;
    if means.gently && !alone {
        c.process_group(0);
    }
    if let Some(log) = means.log {
        let open = || fs::OpenOptions::new().create(true).append(true).open(log).map_err(during(log.display()));
        c.stdin(Stdio::null()).stdout(open()?).stderr(open()?);
    }
    if ends.is_some() {
        let names_it = terminal.as_ref().map(tty::Terminal::stdio).transpose().map_err(during("a terminal"))?;
        let names_it = names_it.map_or(Stdio::null(), |[one, ..]| one);
        c.stdin(Stdio::null()).stdout(names_it).stderr(Stdio::piped());
    } else if let Some(terminal) = &terminal {
        let [keys, out, err] = terminal.stdio().map_err(during("a terminal for the command"))?;
        c.stdin(keys).stdout(out).stderr(err);
    }
    let hands_out = match (&ends, means.network) {
        (Some(_), true) => Some(parting::hands_out(&ask)?),
        _ => None,
    };
    let kill = fs::OpenOptions::new().write(true).open(group.0.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
    let told = if means.gently { std::io::pipe().ok() } else { None };
    let free = |place: &&AtomicI32, fd: RawFd| place.compare_exchange(-1, fd, Ordering::Relaxed, Ordering::Relaxed).is_ok();
    let told = told.filter(|(_, tell)| free(&&TOLD, tell.as_raw_fd()));
    let place = match told {
        Some(_) => None,
        None => {
            let place = KILL.iter().find(|place| free(place, kill.as_raw_fd()));
            Some(place.ok_or("more sandboxes at once than this program keeps count of")?)
        }
    };
    let Gate { secure, passes, ports } = gate;
    let (proxy, theirs) = passes.unzip();
    let [over_disk, over_time, hides] = [const { AtomicBool::new(false) }; 3];
    let (ended, parted) = (AtomicBool::new(false), AtomicBool::new(false));
    let (woken, mut wake) = match (alone || means.asked.is_some()).then(std::io::pipe).and_then(Result::ok) {
        Some((woken, wake)) => (Some(woken), Some(wake)),
        None => (None, None),
    };
    let over = calls::Over { set: &ended, woken: woken.as_ref().map(|woken| woken.as_raw_fd()) };
    let started = std::sync::atomic::AtomicU32::new(0);
    let handed = std::sync::atomic::AtomicUsize::new(0);
    let status = std::thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let (in_time, late) = std::sync::mpsc::channel::<()>();
        let (unwatched, watched) = std::sync::mpsc::channel::<()>();
        if !cgroup::real(&group.0) {
            let group = &group;
            scope.spawn(move || Stand::watch(&group.0, &watched));
        }
        if let Some(asked) = means.asked {
            let (ask, over) = (&ask, &over);
            scope.spawn(move || {
                if let Err(e) = answer(ask, asked, over) {
                    eprintln!("nothing in the sandbox can ask this side a question: {e}");
                }
            });
        }
        if let (Some(tried), Some(allow)) = (means.tried, means.allow) {
            let (ended, handed) = (&ended, &handed);
            scope.spawn(move || {
                while let Some(places) = allow.tried(Duration::from_secs(1)) {
                    places.into_iter().for_each(|place| hands_on(scope, place, tried, ended, handed));
                }
            });
        }
        if let Some((hears, _)) = &told {
            let stops = Stops { hears, group: &group, keep, started: &started, parted: &parted, ended: &ended };
            scope.spawn(move || stops.pass_on());
        }
        if let Some(seconds) = means.seconds {
            let time = Time {
                group: &group,
                started: &started,
                over_time: &over_time,
                parted: &parted,
                ended: &ended,
                late,
                from: in_vm.then(|| vm::says_that_it_is_up(&ask)),
            };
            scope.spawn(move || time.holds(Duration::from_secs(seconds)));
        }
        if let Some(mb) = means.disk_mb {
            let disk = Disk::of(keep, means, mb, (&group, &over_disk, &hides));
            scope.spawn(move || disk.holds(&wait));
        }
        if answering.is_some() {
            calls::adopts();
        }
        let begun = c.spawn();
        if let Some(Ports { agent: (agent, link), waits, done }) = ports {
            drop(waits);
            let (group, over) = (&group.0, begun.is_err());
            let ended = &ended;
            scope.spawn(move || {
                let is_over = || over || ended.load(Ordering::Relaxed);
                if let Err(e) = direct::opens_ports(agent, link, group, &is_over)
                    && !is_over()
                {
                    eprintln!("the ports below 1024 are not open in this box: {e}");
                }
                drop(done);
            });
        }
        if begun.is_err() && answering.is_some() {
            calls::releases();
        }
        let status = begun.and_then(|mut child| {
            let (mut warded, mut holds_warden) = (false, 0);
            if let Some((ours, theirs)) = answering {
                drop(theirs);
                let (command, warden) = landlock::told(&ours).unwrap_or((child.id(), 0));
                started.store(command, Ordering::Relaxed);
                holds.warden = warden;
                holds_warden = warden;
                let stands = !cgroup::real(&group.0);
                warded = stands && warden > 0;
                if stands {
                    Stand::warded(&group.0, warden);
                    Stand::began(&group.0, command);
                }
                let takes_in = stands;
                landlock::noted(&ours);
                let first = child.id();
                match proxy::take(&ours) {
                    Ok(listener) => {
                        let (held, over) = (holds, &over);
                        scope.spawn(move || {
                            calls::answer(&listener, &held, over, first);
                            if !takes_in {
                                calls::releases();
                            }
                        });
                    }
                    Err(_) if takes_in => {
                        let (held, over) = (holds, &over);
                        scope.spawn(move || calls::minds(&held, over, first));
                    }
                    Err(_) => calls::releases(),
                }
            }
            drop(theirs);
            if !alone && !cg.real() {
                if let Err(e) = Stand::kept(&group.0, child.id()) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                warded = true;
            }
            if stopped() {
                let _ = group.put("cgroup.kill", "1");
            }
            if let (Some(there), Some(ends)) = (hands_out, &ends) {
                there.gives(ends, child.id());
            }
            drop(ends);
            let goes_on = |code: i32, terminal: Option<tty::Terminal>| {
                parted.store(true, Ordering::Relaxed);
                drop(terminal);
                if let Some(told) = means.parted {
                    let late = over_time.load(Ordering::Relaxed);
                    told(if late { cgroup::OVER_TIME } else { code }, late);
                }
            };
            let first = match &terminal {
                Some(terminal) => terminal.pass(child.id(), Some(&outside)),
                None => outside.first_end(child.id()),
            };
            if let Some(code) = first {
                goes_on(code, terminal.take());
            }
            let ended = child.wait();
            if let (true, Ok(status)) = (alone && outside.others(), &ended) {
                if holds_warden == 0 {
                    let of_the_command = started.load(Ordering::Relaxed);
                    parting::ends_the_session(of_the_command, &|| cgroup::processes(&group.0).unwrap_or_default());
                }
                goes_on(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)), terminal.take());
                outside.wait();
            }
            if warded && ended.as_ref().is_ok_and(|ended| ended.code().is_none()) {
                Stand::unwarded(&group.0);
            }
            if let Some(mut said) = child.stderr.take() {
                // SAFETY: changes how one open file is read: what is there, since a program that is left may hold it open.
                unsafe { libc::fcntl(said.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
                let mut text = vec![];
                let _ = said.read_to_end(&mut text);
                let _ = std::io::Write::write_all(&mut std::io::stderr(), &text);
            }
            ended
        });
        let _ = unwatched.send(());
        drop(terminal);
        let _ = done.send(());
        let _ = in_time.send(());
        ended.store(true, Ordering::Relaxed);
        if let Some(allow) = means.allow {
            allow.over();
        }
        drop(wake.take());
        if let Some((_, tell)) = &told {
            use std::io::Write;
            let mut tell: &std::io::PipeWriter = tell;
            let _ = tell.write_all(b"e");
        }
        status
    });
    match place {
        Some(place) => place.store(-1, Ordering::Relaxed),
        None => TOLD.store(-1, Ordering::Relaxed),
    }
    drop(told);
    drop(noted);
    for beside in
        ["work/work", "home-work/work", "system/work/work"].map(|beside| keep.join(beside)).into_iter().chain(besides)
    {
        let _ = fs::set_permissions(beside, fs::Permissions::from_mode(0o700));
    }
    let status = status.map_err(|e| format!("{}: {e}", if alone { "starting the command" } else { "bwrap" }))?;
    let (allowed, refused) = proxy.map(proxy::Proxy::end).unwrap_or_default();
    let stayed = Stayed {
        code: status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        over_memory: group.count("memory.events", "oom_kill ") > 0 || in_vm && vm::said_over(&ask, "memory"),
        over_processes: if in_vm { vm::said_over(&ask, "processes") } else { group.count("pids.events", "max ") > 0 },
        over_disk: over_disk.load(Ordering::Relaxed),
        hides: hides.load(Ordering::Relaxed),
        over_time: over_time.load(Ordering::Relaxed),
        allowed,
        refused,
        told: secure.as_ref().map(|secure| secure.told()).unwrap_or_default(),
        counted: secure.map(|secure| secure.counted()).unwrap_or_default(),
        cpu_ms: group.count("cpu.stat", "usage_usec ") / 1000,
        memory_mb: group.get("memory.peak").trim().parse::<u64>().ok().map(|bytes| bytes >> 20),
    };
    if means.passing {
        group.let_go();
    }
    Ok(stayed)
}

/// This program's own input and outputs, as files beside the three places, where no program that is started has them.
fn own_ends() -> std::io::Result<[OwnedFd; 3]> {
    let beside = |end: RawFd| {
        // SAFETY: a call on a number. What it hands back is a file the kernel has just opened, or -1.
        let file = unsafe { libc::fcntl(end, libc::F_DUPFD_CLOEXEC, 3) };
        // SAFETY: that file, which is owned by nobody yet.
        (file >= 0).then(|| unsafe { OwnedFd::from_raw_fd(file) }).ok_or_else(std::io::Error::last_os_error)
    };
    Ok([beside(0)?, beside(1)?, beside(2)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_that_is_far_from_its_limit_is_looked_at_seldom_and_one_that_is_near_often() {
        let (gb, quick) = (1u64 << 30, Duration::from_millis(2));
        assert_eq!(until_the_next_look(10 << 20, quick), LOOKS_AT_LEAST);
        assert_eq!(until_the_next_look(0, quick), LOOKS_AT_LEAST);
        assert_eq!(until_the_next_look(8 * gb, quick), Duration::from_secs(1));
        assert_eq!(until_the_next_look(4000 * gb, quick), LOOKS_IN_ANY_CASE);
        assert_eq!(until_the_next_look(10 << 20, Duration::from_secs(1)), Duration::from_secs(20));
    }

    #[test]
    fn all_of_a_box_is_gone_over_seldom_while_the_disk_says_that_it_can_not_have_added_much() {
        let gb = 1u64 << 30;
        let found =
            |left: u64, free: Option<u64>| Found { at: Instant::now(), took: Duration::from_millis(200), left, free };
        let soon = Duration::from_secs(4);
        assert_eq!(found(10 * gb, Some(100 * gb)).holds_for(Some(100 * gb)), GOES_OVER_ALL);
        assert_eq!(found(10 * gb, Some(100 * gb)).holds_for(Some(120 * gb)), GOES_OVER_ALL);
        assert_eq!(found(10 * gb, Some(100 * gb)).holds_for(Some(92 * gb)), GOES_OVER_ALL);
        assert_eq!(found(10 * gb, Some(100 * gb)).holds_for(Some(91 * gb)), soon);
        assert_eq!(found(10 * gb, Some(100 * gb)).holds_for(None), soon);
        assert_eq!(found(10 * gb, None).holds_for(Some(100 * gb)), soon);
        assert_eq!(found(gb, Some(100 * gb)).holds_for(Some(100 * gb)), soon);
        assert!(free_under(Path::new("/")).is_some_and(|free| free > 0) && free_under(Path::new("/no/such")).is_none());
    }

    /// The command's end waits for this thread, so every command of a box that may ask would take that much longer.
    #[test]
    fn whoever_waits_for_questions_is_let_go_at_once_when_the_sandbox_is_over() {
        let folder = std::env::temp_dir().join(format!("cardboard-asked-{}", std::process::id()));
        let let_go = (0..8).map(|_| {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let (set, (woken, wake)) = (AtomicBool::new(false), std::io::pipe().unwrap());
            let over = calls::Over { set: &set, woken: Some(woken.as_raw_fd()) };
            std::thread::scope(|scope| {
                let waits = scope.spawn(|| answer(&folder, &|_, _| (0, String::new()), &over));
                while !folder.join("s").exists() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(Duration::from_millis(5));
                let began = Instant::now();
                drop(wake);
                waits.join().unwrap().unwrap();
                began.elapsed()
            })
        });
        let soonest = let_go.min().unwrap();
        assert!(soonest < Duration::from_millis(100), "the soonest of eight ends took {soonest:?}");
        let _ = fs::remove_dir_all(&folder);
    }
}

//! A folder that stands in for a sandbox's cgroup where a machine has none to give: what is of the sandbox, looking after
//! its limits, and ending all of it.

use super::*;

/// The file by which this process holds the warden over its sandbox's command, where a folder stands in for the
/// cgroup.
static WARDEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Whether this process holds a sandbox for which a folder stands in for the cgroup. All that it started is then taken
/// for that sandbox's.
pub(super) static STANDS: AtomicBool = AtomicBool::new(false);

/// The thread that hears when such a sandbox is to be ended.
pub(super) static HEARS: std::sync::Mutex<Option<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(None);

/// One process, by what the kernel says of it: its number, its parent's, and when it began.
struct One {
    pid: u32,
    parent: u32,
    began: u64,
    lives: bool,
}

impl One {
    fn of(pid: u32) -> Option<One> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let after: Vec<&str> = stat.rsplit_once(") ")?.1.split(' ').collect();
        let (parent, began) = (after.get(1)?.parse().ok()?, after.get(19)?.parse().ok()?);
        Some(One { pid, parent, began, lives: Stand::lives(pid, after[0]) })
    }
}

/// The signal by which a command that joined a sandbox hears that the sandbox is over.
pub const IT_IS_OVER: libc::c_int = libc::SIGHUP;

/// A folder that stands in for a sandbox's cgroup.
pub struct Stand;

impl Stand {
    pub(super) fn up(dir: &Path, l: &Limits) -> Result<(), String> {
        if STANDS.swap(true, Ordering::SeqCst) {
            return Err("one program holds one sandbox at a time where there is no cgroup".to_string());
        }
        Stand::made(dir, l).inspect_err(|_| STANDS.store(false, Ordering::SeqCst))
    }

    fn made(dir: &Path, l: &Limits) -> Result<(), String> {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir.join("beside")).map_err(during(dir.display()))?;
        let kill =
            std::ffi::CString::new(dir.join("cgroup.kill").to_string_lossy().as_bytes()).map_err(during("cgroup.kill"))?;
        // SAFETY: a string that ends in a zero.
        if unsafe { libc::mkfifo(kill.as_ptr(), 0o600) } != 0 {
            return Err(format!("{}: {}", dir.join("cgroup.kill").display(), std::io::Error::last_os_error()));
        }
        let most = l.memory_mb.saturating_mul(1 << 20).to_string();
        for (file, holds) in [
            ("cgroup.procs", ""),
            ("memory.max", most.as_str()),
            ("memory.events", "oom_kill 0"),
            ("pids.max", &l.processes.to_string()),
            ("pids.events", "max 0"),
        ] {
            fs::write(dir.join(file), holds).map_err(during(file))?;
        }
        fs::write(dir.join("holder"), std::process::id().to_string()).map_err(during("holder"))?;
        fs::write(dir.join("before"), Stand::own_children()).map_err(during("before"))?;
        let mut heard =
            fs::OpenOptions::new().read(true).write(true).open(dir.join("cgroup.kill")).map_err(during("cgroup.kill"))?;
        let dir = dir.to_path_buf();
        let hears = std::thread::spawn(move || {
            let mut word = [0u8; 1];
            while heard.read(&mut word).is_ok_and(|n| n == 1) && word[0] != b'q' {
                Stand::end(&dir);
            }
        });
        *HEARS.lock().unwrap_or_else(|e| e.into_inner()) = Some(hears);
        Ok(())
    }

    /// Holds a sandbox to its memory and its processes as well as that can be done by looking: what it has is counted
    /// again and again, and all of it is ended once it has more. Until `over` says that it has ended by itself.
    pub fn watch(dir: &Path, over: &std::sync::mpsc::Receiver<()>) {
        let number = |file: &str| fs::read_to_string(dir.join(file)).ok().and_then(|n| n.trim().parse::<u64>().ok());
        let (mut pause, mut soon, mut inner, mut seen) = (LOOKS / 32, LOOKS / 32, String::new(), vec![]);
        while over.recv_timeout(pause) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let began = Instant::now();
            let all = Stand::processes(dir);
            if all != seen && dir.join("keeper").exists() {
                let firsts = all.iter().filter(|pid| first_of_its_own(**pid)).map(|pid| format!("{}\n", Stand::known(*pid)));
                let new: String = firsts.filter(|one| !inner.contains(one.as_str())).collect();
                if !new.is_empty() {
                    inner.push_str(&new);
                    let _ = fs::write(dir.join("inner"), &inner);
                }
            }
            let within = number("memory.max")
                .is_none_or(|most| all.iter().map(|pid| holds_at_most(*pid)).sum::<u64>() <= most / 8 * 7);
            let has_more = |most: &str, has: u64| number(most).is_some_and(|most| has > most);
            let event = if has_more("pids.max", all.len() as u64) {
                Some(("pids.events", "max 1"))
            } else if !within && has_more("memory.max", all.iter().map(|pid| holds(*pid)).sum()) {
                Some(("memory.events", "oom_kill 1"))
            } else {
                None
            };
            if let Some((file, holds)) = event {
                let _ = fs::write(dir.join(file), holds);
                Stand::end(dir);
                return;
            }
            seen = all;
            soon = (soon * 2).min(LOOKS);
            pause = (began.elapsed() * 20).max(soon);
        }
    }

    /// The processes of the sandbox itself: not the warden over its command.
    pub fn processes(dir: &Path) -> Vec<u32> {
        let first = Stand::number(dir, "warden").or(Stand::number(dir, "holder"));
        let heads: Vec<u32> = first.into_iter().chain(Stand::joiners(dir)).collect();
        Stand::below_now(&heads, &Stand::before(dir))
    }

    /// The children this process has now, one in a line: its number, and when it began, by which it is known again.
    fn own_children() -> String {
        let (all, own) = (Stand::everybody(), std::process::id());
        all.iter().filter(|one| one.parent == own).map(|one| format!("{} {}\n", one.pid, one.began)).collect()
    }

    /// What the holder and the commands that joined had started before the sandbox had anything to do with them: a
    /// program that a shell becomes has the shell's children.
    pub fn before(dir: &Path) -> Vec<(u32, u64)> {
        let beside = fs::read_dir(dir.join("beside")).into_iter().flatten().flatten().map(|entry| entry.path());
        let files = beside.chain([dir.join("before")]).filter_map(|file| fs::read_to_string(file).ok());
        let one = |line: &str| line.split_once(' ').and_then(|(pid, began)| Some((pid.parse().ok()?, began.parse().ok()?)));
        files.flat_map(|text| text.lines().filter_map(one).collect::<Vec<_>>()).collect()
    }

    /// Says which process keeps a sandbox in namespaces, so that it is told to end it, and found by whoever comes after.
    pub fn kept(dir: &Path, keeper: u32) -> std::io::Result<()> {
        fs::write(dir.join("keeper"), Stand::known(keeper))?;
        match Stand::warded(dir, keeper) {
            true => Ok(()),
            false => Err(std::io::Error::other("what keeps the box can't be told to end it")),
        }
    }

    /// A process as it is known again: its number, and when it began.
    pub fn known(pid: u32) -> String {
        let began = One::of(pid).map_or(0, |one| one.began);
        format!("{pid} {began}")
    }

    /// Which of the processes that were written down in a file have not ended.
    pub fn still(dir: &Path, file: &str) -> Vec<u32> {
        let known = fs::read_to_string(dir.join(file)).unwrap_or_default();
        let ones = known.lines().filter_map(|line| line.split_once(' ')).filter_map(|(pid, began)| {
            let (one, began) = (One::of(pid.parse().ok()?)?, began.trim().parse::<u64>().ok()?);
            (one.lives && one.began == began).then_some(one.pid)
        });
        ones.collect()
    }

    /// `inside --keeps DIR -- COMMAND`: starts a sandbox and stays its parent, and the parent of whatever loses its own
    /// in it, until all of it is gone. It ends all of it once the command is over, when told, and when its starter is
    /// gone. So a sandbox is what lies below this process, and nothing else is.
    pub fn keeps(dir: &Path, command: &[String]) -> i32 {
        let Some((program, args)) = command.split_first() else { return 127 };
        // SAFETY: sets of signals that live here, a name that ends in a zero, and flags of this process.
        let (wanted, before) = unsafe {
            let (mut wanted, mut before) = (std::mem::zeroed::<libc::sigset_t>(), std::mem::zeroed::<libc::sigset_t>());
            libc::prctl(libc::PR_SET_NAME, c"box-keeper".as_ptr(), 0, 0, 0);
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            libc::sigemptyset(&raw mut wanted);
            for signal in [libc::SIGTERM, libc::SIGCHLD, libc::SIGINT, libc::SIGHUP] {
                libc::sigaddset(&raw mut wanted, signal);
            }
            libc::sigprocmask(libc::SIG_BLOCK, &raw const wanted, &raw mut before);
            libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            (wanted, before)
        };
        // SAFETY: getppid can't fail.
        if Stand::number(dir, "holder") != Some(unsafe { libc::getppid() } as u32) {
            return 128 + libc::SIGKILL;
        }
        let mut args = args.to_vec();
        let lives = std::io::pipe().ok();
        let shown = lives.as_ref().map(|(shown, _)| shown.as_raw_fd());
        if let Some((at, shown)) = args.windows(2).position(|two| two == ["/run/inside", "inside"]).zip(shown) {
            args.splice(at + 2..at + 2, ["--kept".to_string(), shown.to_string()]);
        }
        let own = args.windows(2).position(|two| two == ["/run/inside", "inside"]).map_or(&[][..], |at| &args[at..]);
        let ends = own.iter().take_while(|word| *word != "--").position(|word| word == "--ends");
        let ends = ends.and_then(|at| own.get(at + 1..at + 4)).unwrap_or_default();
        let ends: Vec<libc::c_int> = ends.iter().filter_map(|end| end.parse().ok()).collect();
        let mut c = Command::new(program);
        c.args(args);
        let keeper = std::process::id();
        // SAFETY: calls that are allowed between fork and exec, on a set that was copied into the closure.
        unsafe {
            c.pre_exec(move || {
                libc::sigprocmask(libc::SIG_SETMASK, &raw const before, std::ptr::null_mut());
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                if libc::getppid() as u32 != keeper {
                    libc::_exit(128 + libc::SIGKILL);
                }
                if let Some(shown) = shown {
                    libc::fcntl(shown, libc::F_SETFD, 0);
                }
                Ok(())
            });
        }
        let started = c.spawn();
        for end in ends {
            // SAFETY: a file this process was started with, which is the command's now.
            unsafe { libc::close(end) };
        }
        let first = match started {
            Ok(child) => child.id() as libc::pid_t,
            Err(e) => {
                eprintln!("{program}: {e}");
                return 127;
            }
        };
        let _ = fs::write(dir.join("first"), Stand::known(first as u32));
        let (mut code, mut left) = (None, true);
        let reap = |code: &mut Option<i32>| loop {
            let mut status = 0;
            // SAFETY: a number of this function's own is written to. Every child of this process is its to wait for.
            match unsafe { libc::waitpid(-1, &raw mut status, libc::WNOHANG) } {
                0 => return true,
                pid if pid < 0 => return false,
                pid if pid == first => {
                    *code =
                        Some(if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 128 + libc::WTERMSIG(status) });
                }
                _ => {}
            }
        };
        while code.is_none() && left {
            // SAFETY: waits for a signal of a set that lives here and is blocked.
            match unsafe { libc::sigwaitinfo(&raw const wanted, std::ptr::null_mut()) } {
                libc::SIGTERM => break,
                libc::SIGCHLD => left = reap(&mut code),
                _ => {}
            }
        }
        let (began, own) = (Instant::now(), std::process::id());
        let tell = |signal: libc::c_int| {
            for joiner in Stand::joiners(dir) {
                // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
                unsafe { libc::kill(joiner as libc::pid_t, signal) };
            }
        };
        tell(libc::SIGTERM);
        while reap(&mut code) && began.elapsed() < LAST {
            for pid in Stand::below_now(&[own], &[]) {
                // SAFETY: a signal to a process that is below this one.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            }
            if began.elapsed() > Duration::from_secs(1) {
                tell(libc::SIGKILL);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        code.unwrap_or(128 + libc::SIGKILL)
    }

    /// Says that a warden stands over the sandbox's command: `warden`, which this process started and has not
    /// waited for yet.
    pub fn warded(dir: &Path, warden: u32) -> bool {
        // SAFETY: a call on a number. What comes back is an open file or an error.
        let held = unsafe { libc::syscall(libc::SYS_pidfd_open, warden as libc::pid_t, 0) } as i32;
        if warden > 0 && held >= 0 {
            WARDEN.store(held, Ordering::Relaxed);
            let _ = fs::write(dir.join("warden"), warden.to_string());
            let _ = fs::write(dir.join("warded"), "");
            return true;
        }
        false
    }

    /// Says that the warden ended without having done its work: it was ended itself.
    pub fn unwarded(dir: &Path) {
        let _ = fs::remove_file(dir.join("warded"));
    }

    fn number(dir: &Path, file: &str) -> Option<u32> {
        fs::read_to_string(dir.join(file)).ok().and_then(|pid| pid.trim().parse::<u32>().ok())
    }

    /// Says to every command that joined that the sandbox is over, which is no stop that gives it time.
    fn tell_the_joiners(dir: &Path) {
        for joiner in Stand::joiners(dir) {
            // SAFETY: a signal to a program that is written down as having joined and still holds its lock.
            unsafe { libc::kill(joiner as libc::pid_t, IT_IS_OVER) };
        }
    }

    /// The commands that joined and still live, by the programs that started them.
    fn joiners(dir: &Path) -> Vec<u32> {
        let mut joiners = vec![];
        for entry in fs::read_dir(dir.join("beside")).into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else { continue };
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

    /// The processes whose family the sandbox is, where no warden says: its holder, and every command that joined
    /// and still lives.
    pub fn heads(dir: &Path) -> Vec<u32> {
        Stand::number(dir, "holder").into_iter().chain(Stand::joiners(dir)).collect()
    }

    /// Writes a command that joins down, and gives the file whose lock says that it lives.
    pub fn joined(dir: &Path) -> Result<fs::File, String> {
        let (being, at) = (
            dir.join("beside").join(format!(".{}", std::process::id())),
            dir.join("beside").join(std::process::id().to_string()),
        );
        let file = fs::File::create(&being).map_err(during(being.display()))?;
        // SAFETY: an open file, which the caller keeps for as long as its command runs.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        fs::write(&being, Stand::own_children()).map_err(during(being.display()))?;
        fs::rename(&being, &at).map_err(during(at.display()))?;
        Ok(file)
    }

    /// Whether a process has not ended.
    pub fn lives(pid: u32, state: &str) -> bool {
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

    /// Every process there is, as the kernel says it.
    fn everybody() -> Vec<One> {
        let all = fs::read_dir("/proc").into_iter().flatten().flatten();
        all.filter_map(|entry| One::of(entry.file_name().to_str()?.parse().ok()?)).collect()
    }

    /// The same as `family`, asked of the kernel from each process down, so that it costs by what there is of the sandbox
    /// and not of the machine. A process may be missing while others end: whoever has to find all asks again.
    fn below_now(heads: &[u32], besides: &[(u32, u64)]) -> Vec<u32> {
        static SAYS: OnceLock<bool> = OnceLock::new();
        let own = || Path::new("/proc/self/task").join(std::process::id().to_string()).join("children").exists();
        if !SAYS.get_or_init(own) {
            return Stand::family(heads, besides);
        }
        let (mut family, mut next): (Vec<u32>, Vec<u32>) = (vec![], heads.to_vec());
        let mut seen: std::collections::HashSet<u32> = heads.iter().copied().collect();
        while let Some(parent) = next.pop() {
            for child in Stand::children(parent) {
                if !besides.contains(&(child.pid, child.began)) && seen.insert(child.pid) {
                    family.extend(child.lives.then_some(child.pid));
                    next.push(child.pid);
                }
            }
        }
        family
    }

    /// The children a process has now, as the kernel lists them for each of its threads.
    fn children(of: u32) -> Vec<One> {
        let threads = fs::read_dir(format!("/proc/{of}/task")).into_iter().flatten().flatten();
        let listed = threads.filter_map(|thread| fs::read_to_string(thread.path().join("children")).ok());
        let listed: Vec<u32> =
            listed.flat_map(|all| all.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<_>>()).collect();
        listed.into_iter().filter_map(One::of).filter(|one| one.parent == of).collect()
    }

    /// Every process that one of `heads` started, or that such a process started, and so on, that has not ended: but
    /// for those in `besides`, by their numbers and when they began, and what they started.
    pub fn family(heads: &[u32], besides: &[(u32, u64)]) -> Vec<u32> {
        let mut started: std::collections::BTreeMap<u32, Vec<One>> = std::collections::BTreeMap::new();
        for one in Stand::everybody() {
            started.entry(one.parent).or_default().push(one);
        }
        let (mut family, mut next): (Vec<u32>, Vec<u32>) = (vec![], heads.to_vec());
        while let Some(parent) = next.pop() {
            for child in started.remove(&parent).unwrap_or_default() {
                if !heads.contains(&child.pid) && !besides.contains(&(child.pid, child.began)) {
                    family.extend(child.lives.then_some(child.pid));
                    next.push(child.pid);
                }
            }
        }
        family
    }

    /// Whether a process is one of a sandbox's: whether its parents lead to one of the sandbox's heads.
    pub fn has(dir: &Path, pid: u32) -> bool {
        Stand::below(&Stand::heads(dir), &Stand::before(dir), pid)
    }

    /// Whether a process was started by one of `heads`, or by what such a process started, and so on.
    pub fn below(heads: &[u32], besides: &[(u32, u64)], pid: u32) -> bool {
        let mut at = pid;
        for _ in 0..4096 {
            let stat = fs::read_to_string(format!("/proc/{at}/stat")).unwrap_or_default();
            let after: Vec<&str> = stat.rsplit_once(") ").map_or(vec![], |(_, after)| after.split(' ').collect());
            let parent = after.get(1).and_then(|parent| parent.parse::<u32>().ok());
            let began = after.get(19).and_then(|began| began.parse::<u64>().ok()).unwrap_or(0);
            match parent {
                _ if besides.contains(&(at, began)) => return false,
                Some(parent) if heads.contains(&parent) => return true,
                Some(parent) if parent > 1 => at = parent,
                _ => return false,
            }
        }
        false
    }

    /// Ends every process of the families of `heads`, again and again until none is left: one that is ended may
    /// have started another a moment before.
    pub fn end_all(heads: &[u32], besides: &[(u32, u64)]) {
        let began = Instant::now();
        loop {
            let family = Stand::family(heads, besides);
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

    /// Ends every process of the sandbox.
    pub(super) fn end(dir: &Path) {
        let warded = dir.join("warded").exists();
        let warden = WARDEN.load(Ordering::Relaxed);
        if warden >= 0 {
            // SAFETY: a signal through an open file of this process's.
            unsafe { libc::syscall(libc::SYS_pidfd_send_signal, warden, libc::SIGTERM, std::ptr::null::<u8>(), 0u32) };
        }
        Stand::tell_the_joiners(dir);
        match dir.join("keeper").exists() {
            true if !warded => Stand::end_the_keeper(dir),
            false if !warded => Stand::end_all(&Stand::heads(dir), &Stand::before(dir)),
            _ => {}
        }
    }

    /// Tells the keeper of a sandbox whose holder is gone to end it, should it not be about that already, and waits.
    fn end_the_keeper(dir: &Path) {
        let began = Instant::now();
        let end = |pid: u32, signal: libc::c_int| {
            // SAFETY: a signal to a process that was found a moment ago to be one that is meant.
            unsafe { libc::kill(pid as libc::pid_t, signal) };
        };
        for (file, signal, most) in
            [("keeper", libc::SIGTERM, 10), ("first", libc::SIGKILL, 15), ("inner", libc::SIGKILL, 20)]
        {
            loop {
                let left = Stand::still(dir, file);
                if left.is_empty() || began.elapsed() > Duration::from_secs(most) {
                    break;
                }
                left.into_iter().for_each(|pid| end(pid, signal));
                if began.elapsed() > Duration::from_secs(1) {
                    Stand::joiners(dir).into_iter().for_each(|pid| end(pid, libc::SIGKILL));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// For whoever finds a sandbox written down with nobody holding it: ends what is left of it, as far as that can
    /// be told.
    pub fn end_what_is_left(dir: &Path, home: &Path) {
        let Some(session) = fs::read_to_string(dir.join("session")).ok().and_then(|s| s.trim().parse::<u32>().ok()) else {
            Stand::end_the_keeper(dir);
            let _ = fs::remove_dir_all(dir);
            return;
        };
        let its = format!("HOME={}", home.display());
        Stand::tell_the_joiners(dir);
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

/// How often what a sandbox has is looked at where no cgroup counts it.
const LOOKS: Duration = Duration::from_millis(250);

/// The memory that is one process's own, in bytes, with its share of what it has in common with others where the kernel
/// says that.
pub(super) fn holds(pid: u32) -> u64 {
    let of = |file: &str, key: &str| {
        let said = fs::read_to_string(format!("/proc/{pid}/{file}")).ok()?;
        said.lines().find_map(|line| line.strip_prefix(key)?.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok())
    };
    let shared = || Some(of("smaps_rollup", "Pss_Anon:")? + of("smaps_rollup", "Pss_Shmem:")?);
    shared().or_else(|| of("status", "RssAnon:")).unwrap_or(0) << 10
}

/// Whether a process is the first in a namespace of its own for processes, with which all in that ends.
fn first_of_its_own(pid: u32) -> bool {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let numbers = status.lines().find_map(|line| line.strip_prefix("NSpid:")).unwrap_or_default();
    numbers.split_whitespace().skip(1).last() == Some("1")
}

/// The memory a process holds with all that it shares with others and that the kernel could take back, in bytes: more
/// than its own, and said without counting.
fn holds_at_most(pid: u32) -> u64 {
    // SAFETY: asks for a number of this system's.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
    let said = fs::read_to_string(format!("/proc/{pid}/statm")).unwrap_or_default();
    said.split(' ').nth(1).and_then(|pages| pages.parse::<u64>().ok()).unwrap_or(0) * page
}

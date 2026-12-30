//! One command tried several ways at once: a fork of a box for each way, a check of what each came to, and the first
//! that passes kept.

use super::*;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How many ways one race may have: each is a box with a command that runs.
pub const MOST_WAYS: usize = 64;

/// What is tried, and how it is told whether it came to anything.
pub struct Race<'a> {
    pub ways: usize,
    /// A line for a shell in the box, which ends with 0 where the way passed. Without one the command's own end says it.
    pub check: Option<&'a str>,
    /// Every way goes on to its end, and every box is kept.
    pub all: bool,
    /// The options each command is entered with, as `cardboard exec` takes them.
    pub options: &'a [String],
    pub command: &'a [String],
}

/// What one way came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Came {
    Passed,
    /// The command ended with something else than 0.
    Ended(i32),
    /// The command ended with 0 and the check with something else.
    Unchecked(i32),
    /// It passed too, a moment after the first, in a race that keeps one.
    Later,
    /// It was told to end, since another had passed or the race was stopped.
    Stopped,
}

/// One way that is over: its box, what it came to, and how long it took.
pub struct Way {
    pub name: String,
    pub came: Came,
    pub took: Duration,
}

/// How a race ended.
pub struct Raced {
    /// The boxes that passed, the first of them first.
    pub passed: Vec<String>,
    /// The boxes that are still there.
    pub kept: Vec<String>,
    /// It was stopped from outside, before a way had passed or before each was over that was to go on to its end.
    pub stopped: bool,
}

/// Set for the `cardboard exec` of a way: a command that ended with 0 since it was stopped, or that went over a limit
/// meanwhile, did not pass, and that program ends with 125 then.
pub const RACED: &str = "CARDBOARD_RACED";

/// Set by a signal that tells this program to end.
static TOLD: AtomicBool = AtomicBool::new(false);

extern "C" fn told(_: libc::c_int) {
    TOLD.store(true, Ordering::Relaxed);
}

/// `cardboard race BOX`: forks the box once for each way, runs the command in all of them, and says of each what it
/// came to as soon as that is known.
pub fn race(name: &str, race: &Race, each: &(dyn Fn(&Way) + Sync)) -> Result<Raced, String> {
    let found = found(name)?;
    let ways: Vec<String> = (1..=race.ways).map(|n| format!("{name}-{n}")).collect();
    for way in &ways {
        stays(way)?;
        if at(way)?.join("box.json").exists() {
            return Err(format!("there is a box called {way} already; `cardboard rm {way}` removes it"));
        }
    }
    // SAFETY: the handler only sets a flag.
    unsafe {
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            libc::signal(signal, told as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    for (n, way) in ways.iter().enumerate() {
        let stopped = TOLD.load(Ordering::Relaxed);
        let forked = if stopped { Ok(()) } else { fork(name, way) };
        if !stopped && forked.is_ok() {
            continue;
        }
        let left = apart(&ways[..n]);
        forked.map_err(|why| match left.is_empty() {
            true => why,
            false => format!("{why}; and what was forked is still there: {}", left.join(" ")),
        })?;
        return Ok(Raced { passed: vec![], kept: left, stopped });
    }
    let passed = std::sync::Mutex::new(vec![]);
    let later = std::sync::atomic::AtomicUsize::new(0);
    let [cut_short, won] = [const { AtomicBool::new(false) }; 2];
    let over = || TOLD.load(Ordering::Relaxed) || won.load(Ordering::Relaxed);
    std::thread::scope(|at_once| {
        for (n, way) in ways.iter().enumerate() {
            let (passed, later, over, cut_short, won) = (&passed, &later, &over, &cut_short, &won);
            at_once.spawn(move || {
                let began = Instant::now();
                let mut came = tried(way, n + 1, race, over).unwrap_or_else(|why| {
                    eprintln!("{way}: {}", record::safe(&why));
                    Came::Ended(4)
                });
                let took = began.elapsed();
                let mut passed = passed.lock().unwrap_or_else(|e| e.into_inner());
                match came {
                    Came::Passed if race.all || passed.is_empty() => {
                        won.store(!race.all, Ordering::Relaxed);
                        passed.push(way.clone());
                    }
                    Came::Passed => {
                        later.fetch_add(1, Ordering::Relaxed);
                        came = Came::Later;
                    }
                    Came::Stopped => cut_short.store(true, Ordering::Relaxed),
                    _ => {}
                }
                each(&Way { name: way.clone(), came, took });
            });
        }
    });
    let passed = passed.into_inner().unwrap_or_else(|e| e.into_inner());
    let stopped = cut_short.into_inner() && (race.all || passed.is_empty());
    let in_all = passed.len() + later.into_inner();
    let line = json!({"ways": race.ways, "first": passed.first(), "passed": in_all, "stopped": stopped.then_some(true)});
    keep(&found.dir, name, "raced", line);
    let (mut kept, rest): (Vec<String>, Vec<String>) =
        ways.into_iter().partition(|way| race.all || passed.first().is_none_or(|first| first == way));
    kept.extend(apart(&rest));
    kept.retain(|way| is_there(way));
    Ok(Raced { passed, kept, stopped })
}

/// What `RACED` holds for the check of a way, whose end is not the command's.
pub(super) const A_CHECK: &str = "check";

fn is_there(way: &str) -> bool {
    at(way).is_ok_and(|dir| dir.join("box.json").exists())
}

/// Takes boxes apart, each by itself, and says of those that are left why they are: somebody may look at one meanwhile,
/// or have dropped it.
fn apart(ways: &[String]) -> Vec<String> {
    let mut left = vec![];
    for way in ways.iter().filter(|way| is_there(way)) {
        if let Err(why) = remove(std::slice::from_ref(way), None) {
            eprintln!("{way} is still there, or a part of it: {}", record::safe(&why));
            left.extend(is_there(way).then(|| way.clone()));
        }
    }
    left
}

/// One way from its start to its end: the command, and the check where the command ended with 0.
fn tried(way: &str, n: usize, race: &Race, over: &dyn Fn() -> bool) -> Result<Came, String> {
    let said = at(way)?.join("said");
    let out =
        fs::OpenOptions::new().create(true).append(true).open(&said).map_err(|e| format!("{}: {e}", said.display()))?;
    match step(way, (n, "1"), race.options, race.command, &out, over)? {
        None => return Ok(Came::Stopped),
        Some(0) => {}
        Some(code) => return Ok(Came::Ended(code)),
    }
    let Some(check) = race.check else { return Ok(Came::Passed) };
    let check = ["sh", "-c", check].map(String::from);
    Ok(match step(way, (n, A_CHECK), race.options, &check, &out, over)? {
        None => Came::Stopped,
        Some(0) => Came::Passed,
        Some(code) => Came::Unchecked(code),
    })
}

/// Runs one command in the box of a way: its exit code, or nothing where it was told to end.
fn step(
    way: &str,
    (n, which): (usize, &str),
    options: &[String],
    command: &[String],
    out: &fs::File,
    over: &dyn Fn() -> bool,
) -> Result<Option<i32>, String> {
    use std::os::unix::process::CommandExt;
    let two = out.try_clone().and_then(|one| Ok((one, out.try_clone()?))).map_err(|e| format!("{way}: {e}"))?;
    let mut c = Command::new(sandbox::this_program()?);
    c.arg("exec").arg(way).args(options).arg("--env").arg(format!("CARDBOARD_WAY={n}"));
    if !command.is_empty() {
        c.arg("--").args(command);
    }
    c.stdin(Stdio::null()).stdout(two.0).stderr(two.1);
    c.env_remove(CALLED).env(STARTED, "1").env(RACED, which);
    let me = std::process::id() as libc::pid_t;
    // SAFETY: three calls that are allowed between fork and exec.
    unsafe {
        c.pre_exec(move || {
            libc::setsid();
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            if libc::getppid() != me {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            Ok(())
        });
    }
    if over() {
        return Ok(None);
    }
    let mut child = c.spawn().map_err(|e| format!("starting the command: {e}"))?;
    let mut was_told = false;
    loop {
        if let Some(ended) = child.try_wait().map_err(|e| format!("the command that was started: {e}"))? {
            return Ok((!was_told).then_some(ended.code().unwrap_or(1)));
        }
        if !was_told && over() {
            was_told = true;
            // SAFETY: a signal to this process's own child, which it has not waited for.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

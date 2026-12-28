//! The part that runs in the sandbox: start the services, wait until they listen, run the driver.

use super::{during, proxy};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// A program that has to be up before the driver starts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub name: String,
    pub command: Vec<String>,
    pub port: u16,
    /// Takes the place of something real, such as a hosted API. The report says so.
    #[serde(default)]
    pub stand_in: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Plan {
    pub services: Vec<Service>,
    pub drive: Vec<String>,
    pub case: Map<String, Value>,
    /// Give programs the same addresses every time, so that counts of their work repeat.
    pub steady: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Told {
    pub start_ms: f64,
    pub drive_ms: f64,
    /// Instructions run by the services and the driver, where the machine can count them.
    pub instructions: Option<u64>,
    pub exit: Option<i32>,
    pub out: String,
    pub err: String,
    /// Why the driver never ran.
    pub problem: Option<String>,
}

const OUT: &str = "/tmp/.driver.out";
const ERR: &str = "/tmp/.driver.err";

pub fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn tail(s: &str) -> String {
    let from = s.char_indices().rev().nth(3999).map_or(0, |(i, _)| i);
    s[from..].to_string()
}

fn start(s: &Service) -> Result<Child, String> {
    let path = format!("/tmp/{}.log", s.name);
    let log = File::create(&path).map_err(during(&path))?;
    let err = log.try_clone().map_err(during(&path))?;
    let (program, args) = s.command.split_first().ok_or("a service has no command")?;
    let run = Command::new(program).args(args).stdin(Stdio::null()).stdout(log).stderr(err).spawn();
    let mut child = run.map_err(|e| format!("{}: {program}: {e}", s.name))?;
    while TcpStream::connect((Ipv4Addr::LOCALHOST, s.port)).is_err() {
        if let Some(status) = child.try_wait().map_err(during(&s.name))? {
            let log = fs::read_to_string(format!("/tmp/{}.log", s.name)).unwrap_or_default();
            return Err(format!("{} stopped before listening ({status}): {}", s.name, tail(&log)));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(child)
}

/// Counts instructions of this process and all it starts from here on. Unlike time, the count hardly moves when the
/// machine is busy. It can't see waiting.
fn counter() -> Option<File> {
    // The first version of perf_event_attr: type, size, config, period, sample type, read format, flags, wakeup, breakpoint.
    #[repr(C)]
    struct Attr(u32, u32, [u64; 5], [u32; 2], u64);
    const INSTRUCTIONS: u64 = 1;
    const INHERIT_NO_KERNEL_NO_HYPERVISOR: u64 = 1 << 1 | 1 << 5 | 1 << 6;
    let a = Attr(0, size_of::<Attr>() as u32, [INSTRUCTIONS, 0, 0, 0, INHERIT_NO_KERNEL_NO_HYPERVISOR], [0; 2], 0);
    // SAFETY: the struct is as long as it says, and the kernel only reads it. A good result is a new file.
    unsafe {
        let fd = libc::syscall(libc::SYS_perf_event_open, &raw const a, 0, -1, -1, 0);
        (fd >= 0).then(|| File::from_raw_fd(fd as i32))
    }
}

fn act(plan: &Plan, told: &mut Told) -> Result<(), String> {
    if plan.steady {
        // SAFETY: only changes a flag of this process.
        unsafe { libc::personality(libc::ADDR_NO_RANDOMIZE as libc::c_ulong) };
    }
    let count = counter();
    // From here on: the counter above is one of the things no program in a sandbox may ask for.
    super::filter::put_on(&super::filter::here(false)).map_err(during("the filter on what may be asked of the kernel"))?;
    let t = Instant::now();
    let services = plan.services.iter().map(start).collect::<Result<Vec<_>, _>>();
    told.start_ms = ms(t);
    let _services = services?;
    let t = Instant::now();
    let (program, args) = plan.drive.split_first().ok_or("no drive command")?;
    // Files, not pipes: something the driver leaves running would hold a pipe open.
    let file = |p: &str| File::create(p).map_err(|e| format!("{p}: {e}"));
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(file(OUT)?)
        .stderr(file(ERR)?)
        .spawn()
        .map_err(|e| format!("drive: {program}: {e}"))?;
    let input = serde_json::to_vec(&plan.case).map_err(during("the input"))?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    // A driver that ignores its input may be gone already.
    let _ = stdin.write_all(&input);
    drop(stdin);
    let status = child.wait().map_err(during("the driver"))?;
    told.drive_ms = ms(t);
    told.exit = status.code();
    let mut n = [0; 8];
    told.instructions = count.and_then(|mut c| c.read_exact(&mut n).ok()).map(|()| u64::from_ne_bytes(n)).filter(|n| *n > 0);
    let text = |p: &str| fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{p}: {e}"));
    told.out = text(OUT)?;
    told.err = tail(&text(ERR)?);
    Ok(())
}

/// Whom a sandbox that stays starts its command as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// This user, in a sandbox that shows the host's system or a root's.
    User,
    /// This user, in a sandbox with a system of its own, which names its own users.
    InSystem,
    /// Root in a system of the sandbox's own.
    Root,
}

/// The words after `inside` on this program's command line, which a sandbox starts it with: what to make ready, and
/// then the command. Gives the exit code.
pub fn dispatch(words: &[String]) -> i32 {
    let (who, words) = match words {
        [flag, who, rest @ ..] if flag == "--as" => (if who == "root" { Who::Root } else { Who::InSystem }, rest),
        _ => (Who::User, words),
    };
    match words {
        // Whether a process on this machine may have a listener for its calls.
        [flag] if flag == "--listens" => super::landlock::listens(),
        [plan] => main(plan),
        [dashes, command @ ..] if dashes == "--" => enter(command, &Way::None, who),
        [flag, resolver, dashes, command @ ..] if flag == "--resolver" && dashes == "--" => {
            enter(command, &Way::Resolver(resolver), who)
        }
        // A command that is held by Landlock and the filter alone, with no sandbox around it to be the first program of.
        [flag, held @ ..] if flag == "--held" => super::landlock::enter(held),
        // The process that makes sockets in a sandbox's network, for its list of hosts.
        [flag, file] if flag == "--agent" => file.parse().map_or(4, super::direct::agent),
        [flag, file, dashes, command @ ..] if flag == "--proxy" && dashes == "--" => match file.parse() {
            Ok(file) => enter(command, &Way::Proxy(file), who),
            Err(_) => 4,
        },
        _ => 4,
    }
}

/// Programs look up `localhost` and the name of their user here. Nothing in it is the host's. A system of the
/// sandbox's own keeps its list of users.
fn etc(who: Who) -> std::io::Result<()> {
    // SAFETY: these only read numbers and can't fail.
    let (user, group) = unsafe { (libc::getuid(), libc::getgid()) };
    if who != Who::User {
        return Ok(());
    }
    fs::write("/etc/hosts", "127.0.0.1 localhost\n::1 localhost ip6-localhost\n")?;
    fs::write("/etc/passwd", format!("user:x:{user}:{group}::/home/user:/bin/sh\n"))?;
    // The groups this user is in outside all show as 65534 in here. Without a name for it, `id` and `ls -l` complain.
    fs::write("/etc/group", format!("user:x:{group}:\nnogroup:x:65534:\n"))
}

/// How a sandbox that stays gets out, when it does.
pub enum Way<'a> {
    None,
    /// Anywhere: programs are told where to ask for addresses.
    Resolver(&'a str),
    /// To the hosts on a list: the socket that the proxy listens on is made here, where the copy's programs can reach
    /// it, and handed out through this file to the side that holds the list.
    Proxy(RawFd),
}

/// Opens the proxy's port in the sandbox and hands the socket out. Nothing of the proxy stays in here.
fn listen(out: RawFd) -> std::io::Result<()> {
    // Names are asked for in the copy itself, where the other side answers for the hosts on the list.
    fs::write("/etc/resolv.conf", "nameserver 127.0.0.1\n")?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, proxy::PORT))?;
    proxy::hand(out, listener.as_raw_fd())?;
    // The command starts when the other side has said that every way out is open, or has gone.
    let mut word = 0u8;
    // SAFETY: reads one byte into a variable of this function's own.
    unsafe { libc::read(out, (&raw mut word).cast(), 1) };
    // SAFETY: the number came from the command line for this one use. The command must not find it open.
    unsafe { libc::close(out) };
    Ok(())
}

/// Why a question that was put to the side that holds the sandbox got no answer.
enum Unanswered {
    /// There is no socket to ask through, or nobody listens on it.
    NobodyThere,
    /// The other side went away before it had answered.
    CutShort,
}

/// Puts a question to the side that holds the sandbox: its words, and back come an exit code and what to say.
fn put(words: &[String]) -> Result<(i32, String), Unanswered> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mut there = UnixStream::connect(super::ASK).map_err(|_| Unanswered::NobodyThere)?;
    let mut said = String::new();
    let asked = there
        .write_all(words.join("\0").as_bytes())
        .and_then(|()| there.shutdown(std::net::Shutdown::Write))
        .and_then(|()| there.read_to_string(&mut said));
    let (code, text) = said.split_once('\n').filter(|_| asked.is_ok()).ok_or(Unanswered::CutShort)?;
    Ok((code.parse().unwrap_or(2), text.to_string()))
}

/// `verdict`, as a command in a copy finds this program: asks the side that holds the copy what it makes of what the
/// copy holds now, says what it is told, and ends with the code it is given. The inputs and whatever judges them are
/// out there, where nothing in the copy can change them.
pub fn ask(words: &[String]) -> i32 {
    use std::io::Write;
    let (code, text) = match put(words) {
        Ok(answer) => answer,
        Err(Unanswered::NobodyThere) => {
            eprintln!(
                "verdict: there is nothing to judge this by. Whoever put it up gave it no judge, and can put one up \
                 that has one"
            );
            return 4;
        }
        Err(Unanswered::CutShort) => {
            eprintln!("verdict: no answer came. The box's command may be ending");
            return 2;
        }
    };
    // A verdict is the answer that was asked for. Why there is none is said where problems are said.
    let _ =
        if code <= 2 { std::io::stdout().write_all(text.as_bytes()) } else { std::io::stderr().write_all(text.as_bytes()) };
    code
}

/// `cardboard ask`, as a command in a box finds this program: asks whoever started the box for something the box
/// was not given, waits for the answer, says it, and ends with 0 for yes, 1 for no, 2 when no answer came and 4
/// when the words were not understood. What is asked for is given out there or not at all: nothing in the box
/// decides it.
pub fn asks(words: &[String]) -> i32 {
    use std::io::Write;
    let (code, text) = match put(words) {
        Ok(answer) => answer,
        Err(Unanswered::NobodyThere) => {
            eprintln!(
                "cardboard ask: nobody is there to ask. A command in a box asks, and only in a box that was entered \
                 with --ask"
            );
            return 2;
        }
        Err(Unanswered::CutShort) => {
            eprintln!("cardboard ask: no answer came. The box's command may be ending");
            return 2;
        }
    };
    let _ = if code == 0 { writeln!(std::io::stdout(), "{text}") } else { writeln!(std::io::stderr(), "{text}") };
    code
}

/// For a sandbox that stays: the same small /etc, then the command in this process's place.
pub fn enter(command: &[String], way: &Way, who: Who) -> i32 {
    use std::os::unix::process::CommandExt;
    let Some((program, args)) = command.split_first() else { return 127 };
    let ready = etc(who).and_then(|()| match way {
        Way::None => Ok(()),
        Way::Resolver(r) => fs::write("/etc/resolv.conf", format!("nameserver {r}\n")),
        Way::Proxy(out) => listen(*out),
    });
    // Last, so that the command and all it starts are under it, and nothing of the getting ready is.
    let ready = ready.and_then(|()| super::filter::put_on(&super::filter::here(who == Who::Root)));
    if let Err(e) = ready {
        eprintln!("getting the sandbox ready: {e}");
        return 125;
    }
    // SAFETY: this process is about to become the command, and has no thread but this one.
    unsafe { super::tty::take() };
    eprintln!("{program}: {}", Command::new(program).args(args).exec());
    127
}

pub fn main(plan: &str) -> i32 {
    let mut told = Told::default();
    let result = etc(Who::User)
        .and_then(|()| fs::read_to_string(plan))
        .map_err(during(plan))
        .and_then(|t| serde_json::from_str(&t).map_err(during(plan)));
    told.problem = result.and_then(|p: Plan| act(&p, &mut told)).err();
    say!("{}", serde_json::to_string(&told).expect("plain data"));
    0
}

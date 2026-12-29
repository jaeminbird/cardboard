//! The way out for a copy that may reach only the hosts it was given. The copy has no route out at all. Its programs are
//! told of a proxy at 127.0.0.1:3128, and the socket that listens there is handed out of the sandbox to this side, where
//! each request is held against the list and passed on or refused. Nothing of it runs in the sandbox or counts against
//! the copy's limits.

use super::direct::Direct;
use super::during;
use super::secret::Secure;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Where programs in the copy find the proxy.
pub const PORT: u16 = 3128;

/// More requests at once than this wait their turn, so that a copy can't make this side hold any number of threads.
const AT_ONCE: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Ports {
    /// 80 and 443, when the list names a host alone.
    Web,
    Any,
    One(u16),
}

/// The hosts a copy may reach, and on which ports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Allow(Vec<(String, Ports)>);

impl Allow {
    /// `HOST` for ports 80 and 443, `HOST:PORT`, `HOST:*`, and `*.HOST` for every name below one.
    pub fn read(words: &[String]) -> Result<Allow, String> {
        let mut rules = vec![];
        for word in words {
            let how = "give a host such as api.example.com, *.example.com or example.com:8080";
            if word.contains('/') {
                let host = word.split("://").last().unwrap_or(word).split('/').next().unwrap_or_default();
                return Err(format!("`{word}` is an address, and a list of hosts takes the host alone: write `{host}`"));
            }
            let (host, port) = split(word).ok_or(format!("`{word}` is not a host; {how}"))?;
            let ports = match port {
                None => Ports::Web,
                Some("*") => Ports::Any,
                Some(p) => Ports::One(p.parse().ok().filter(|p| *p > 0).ok_or(format!("`{word}`: `{p}` is not a port"))?),
            };
            let name = host.strip_prefix("*.").unwrap_or(&host);
            let plain = |c: char| c.is_ascii_alphanumeric() || "-._:".contains(c) || c == '_';
            // No name begins as an option does, and only an address has colons in it: written out again, anything
            // else with a colon would read as a host and its port.
            let odd = name.starts_with('-') || (name.contains(':') && name.parse::<std::net::Ipv6Addr>().is_err());
            if name.is_empty() || odd || !name.chars().all(plain) {
                let all = if host == "*" { "; --network opens every host" } else { "" };
                return Err(format!("`{word}` is not a host; {how}{all}"));
            }
            rules.push((host, ports));
        }
        Ok(Allow(rules))
    }

    /// The ports a host by this name has for a program that knows of no proxy, which can only be waited for on ports
    /// that are known: those the list names for the host, and 80 and 443 where it names none or every one.
    pub(super) fn ports(&self, host: &str) -> Option<Vec<u16>> {
        let mut ports = vec![];
        for (_, given) in self.0.iter().filter(|(rule, _)| named(rule, host)) {
            match given {
                Ports::One(port) => ports.push(*port),
                Ports::Web | Ports::Any => ports.extend([80, 443]),
            }
        }
        ports.sort_unstable();
        ports.dedup();
        (!ports.is_empty()).then_some(ports)
    }

    /// One host and one port, as a list.
    pub(super) fn one(host: &str, port: u16) -> Allow {
        Allow(vec![(host.to_string(), Ports::One(port))])
    }

    /// Whether the list names this host at all, on whatever port.
    pub fn names(&self, host: &str) -> bool {
        self.0.iter().any(|(rule, _)| named(rule, host))
    }

    /// The hosts that are written out on the list as IPv4 addresses, each with its ports.
    pub(super) fn addresses(&self) -> Vec<(Ipv4Addr, Vec<u16>)> {
        let mut all: Vec<Ipv4Addr> = self.0.iter().filter_map(|(rule, _)| rule.parse().ok()).collect();
        all.sort_unstable();
        all.dedup();
        all.into_iter().filter_map(|address| Some((address, self.ports(&address.to_string())?))).collect()
    }

    /// This list and another as one.
    pub fn and(&self, other: &Allow) -> Allow {
        let mut both = self.0.clone();
        both.extend(other.0.iter().filter(|rule| !self.0.contains(rule)).cloned());
        Allow(both)
    }

    /// The list as it is written, for a record: each host with its port where it has one of its own.
    pub fn written(&self) -> Vec<String> {
        let one = |(host, ports): &(String, Ports)| match ports {
            Ports::Web => host.clone(),
            Ports::Any => format!("{}:*", address_of(host)),
            Ports::One(port) => format!("{}:{port}", address_of(host)),
        };
        self.0.iter().map(one).collect()
    }

    /// Every host, by whatever name: on the two ports of the web, on one port, or with `*` on every port. This is
    /// for what is said of hosts beforehand, in an answer. A list that a box is given takes no such thing.
    pub fn every(port: Option<&str>) -> Result<Allow, String> {
        let ports = match port {
            None => Ports::Web,
            Some("*") => Ports::Any,
            Some(port) => Ports::One(port.parse().ok().filter(|port| *port > 0).ok_or(format!("`{port}` is not a port"))?),
        };
        Ok(Allow(vec![("*".to_string(), ports)]))
    }

    /// The same hosts, each on every port where no port was named for it.
    pub fn whole(&self) -> Allow {
        let whole = |(host, ports): &(String, Ports)| match ports {
            Ports::Web => (host.clone(), Ports::Any),
            named => (host.clone(), named.clone()),
        };
        Allow(self.0.iter().map(whole).collect())
    }

    /// Whether everything another list names is on this one already.
    pub fn covers(&self, other: &Allow) -> bool {
        other.0.iter().all(|(host, ports)| match ports {
            Ports::Web => self.allows(host, 80) && self.allows(host, 443),
            Ports::One(port) => self.allows(host, *port),
            Ports::Any => self.0.iter().any(|(rule, given)| named(rule, host) && *given == Ports::Any),
        })
    }

    /// Whether the list is one host by its name or address, on the two ports of the web or on one port: what a
    /// program in a box may ask for, which is no pattern and no range.
    pub fn one_place(&self) -> bool {
        matches!(&self.0[..], [(host, ports)] if !host.starts_with('*') && *ports != Ports::Any)
    }

    pub(super) fn allows(&self, host: &str, port: u16) -> bool {
        self.0.iter().any(|(rule, ports)| {
            named(rule, host)
                && match ports {
                    Ports::Web => port == 80 || port == 443,
                    Ports::Any => true,
                    Ports::One(p) => *p == port,
                }
        })
    }
}

/// The list of hosts of one command, which whoever holds it out here may add to while the command runs: what a
/// program in the sandbox asked for and was given. Nothing in the sandbox holds it or can change it.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    list: Arc<RwLock<Allow>>,
    /// A program in the sandbox can ask for more, so a refusal tells it how.
    asking: bool,
    /// What a program in the sandbox tried to reach and was refused, where it can ask for more, until whoever
    /// holds the list takes these up: a name, or a host and its port. And whether the sandbox is over, when
    /// nobody takes anything up any more.
    tried: Arc<Tried>,
}

/// The places that were refused and that nobody has taken up yet, whether the sandbox is over, and what wakes
/// whoever waits for either.
#[derive(Debug, Default)]
struct Tried {
    kept: Mutex<(Vec<String>, bool)>,
    more: Condvar,
}

impl Listed {
    /// A list that stays as it is.
    pub fn fixed(allow: Allow) -> Listed {
        Listed { list: Arc::new(RwLock::new(allow)), asking: false, tried: Arc::default() }
    }

    /// A list that grows by what is asked for from inside and given.
    pub fn asking(allow: Allow) -> Listed {
        Listed { list: Arc::new(RwLock::new(allow)), asking: true, tried: Arc::default() }
    }

    /// The list as it is now.
    pub fn now(&self) -> Allow {
        self.list.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Keeps a place that was refused for whoever takes these up, in a sandbox that can ask for more. No more
    /// than a few wait at once: a program that tries one made-up host after the other fills nothing up.
    fn refused(&self, place: &str) {
        let more = &self.tried.more;
        let mut kept = self.tried.kept.lock().unwrap_or_else(|e| e.into_inner());
        if self.asking && kept.0.len() < 64 && !kept.0.iter().any(|one| one == place) {
            kept.0.push(place.to_string());
            more.notify_all();
        }
    }

    /// The places that were refused since this was last asked, each once: waited for no longer than this, and
    /// none at all once the sandbox is over.
    pub fn tried(&self, wait: Duration) -> Option<Vec<String>> {
        let more = &self.tried.more;
        let mut kept = self.tried.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.0.is_empty() && !kept.1 {
            kept = more.wait_timeout(kept, wait).unwrap_or_else(|e| e.into_inner()).0;
        }
        (!kept.1).then(|| std::mem::take(&mut kept.0))
    }

    /// The sandbox is over: whoever waits for what was tried is told so at once.
    pub fn over(&self) {
        self.tried.kept.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
        self.tried.more.notify_all();
    }

    /// Adds hosts to it. Connections that are asked for from now on are held against the longer list.
    pub fn add(&self, more: &Allow) {
        let mut list = self.list.write().unwrap_or_else(|e| e.into_inner());
        *list = list.and(more);
    }
}

/// Whether a rule of the list names a host: the same name, or with `*.` in front any name below it.
fn named(rule: &str, host: &str) -> bool {
    match rule.strip_prefix('*') {
        Some(below) => host.ends_with(below) && host.len() > below.len(),
        None => rule == host,
    }
}

/// A host and what follows its last colon, in small letters and without a closing dot. `[::1]:80` is an address with
/// colons of its own.
pub(super) fn split(word: &str) -> Option<(String, Option<&str>)> {
    let (host, port) = match word.strip_prefix('[') {
        Some(rest) => {
            let (host, after) = rest.split_once(']')?;
            (host, after.strip_prefix(':').or(after.is_empty().then_some(""))?)
        }
        None => match word.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => (host, port),
            _ => (word, ""),
        },
    };
    let mut host = host.trim_end_matches('.').to_ascii_lowercase();
    // An address with colons is kept as it is written out, however it was written: one address, one text.
    if let Ok(address) = host.parse::<std::net::Ipv6Addr>() {
        host = address.to_string();
    }
    // What ends in a number is an address, and is one only as four numbers with dots between them. A resolver
    // reads other spellings of an address too, one number or eight or sixteen to the digit, and nothing here
    // would know two of them for the same host.
    let last = host.rsplit('.').next().unwrap_or_default();
    let digits =
        |text: &str, sixteen: bool| text.bytes().all(|b| if sixteen { b.is_ascii_hexdigit() } else { b.is_ascii_digit() });
    let number = !last.is_empty() && (digits(last, false) || last.strip_prefix("0x").is_some_and(|rest| digits(rest, true)));
    if number && !host.contains(':') && host.parse::<Ipv4Addr>().is_err() {
        return None;
    }
    (!host.is_empty()).then_some((host, (!port.is_empty()).then_some(port)))
}

/// Hands an open file to whoever holds the other end of a socket. Used in the sandbox, for the socket that listens.
pub fn hand(over: RawFd, file: RawFd) -> io::Result<()> {
    let mut byte = [0u8; 1];
    let mut data = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    // Room for the header and one file's number, laid out as the kernel wants it.
    let mut room = [0u64; 4];
    // SAFETY: the message points at `data` and `room`, which outlive the call, and `room` holds one header and one
    // number with space to spare.
    unsafe {
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &raw mut data;
        m.msg_iovlen = 1;
        m.msg_control = room.as_mut_ptr().cast();
        m.msg_controllen = libc::CMSG_SPACE(4) as _;
        let header = libc::CMSG_FIRSTHDR(&raw const m);
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(4) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(header).cast::<RawFd>(), file);
        if libc::sendmsg(over, &raw const m, 0) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Takes the file that `hand` sent. Fails when the other end closed, or sent word without a file.
pub(super) fn take(from: &UnixStream) -> io::Result<OwnedFd> {
    let mut byte = [0u8; 1];
    let mut data = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
    let mut room = [0u64; 4];
    // SAFETY: as in `hand`. The number read is a file the kernel has just opened for this process, owned by nobody yet.
    unsafe {
        let mut m: libc::msghdr = std::mem::zeroed();
        m.msg_iov = &raw mut data;
        m.msg_iovlen = 1;
        m.msg_control = room.as_mut_ptr().cast();
        m.msg_controllen = size_of_val(&room) as _;
        let got = libc::recvmsg(from.as_raw_fd(), &raw mut m, libc::MSG_CMSG_CLOEXEC);
        if got < 0 {
            return Err(io::Error::last_os_error());
        }
        let header = libc::CMSG_FIRSTHDR(&raw const m);
        if got == 0 || header.is_null() || (*header).cmsg_type != libc::SCM_RIGHTS {
            return Err(io::Error::other("no socket was handed over"));
        }
        Ok(OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(header).cast::<RawFd>())))
    }
}

/// What the copy asked for: each host and port once, and whether it was allowed.
type Asked = Mutex<BTreeMap<String, bool>>;

/// A proxy at work for one command in a copy.
pub struct Proxy {
    thread: JoinHandle<()>,
    asked: Arc<Asked>,
    /// Closing this ends the proxy.
    stop: UnixStream,
}

impl Proxy {
    /// Ends the proxy, once the sandbox is gone, and says which hosts and ports were asked for, each once: first
    /// those that were on the list, then those that were refused.
    pub fn end(self) -> (Vec<String>, Vec<String>) {
        drop(self.stop);
        let _ = self.thread.join();
        let asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        let those =
            |were: bool| asked.iter().filter(|(_, allowed)| **allowed == were).map(|(what, _)| what.clone()).collect();
        (those(true), those(false))
    }
}

/// Starts the proxy for one command. `ours` is this side of a socket whose other side the sandbox was given: the
/// socket that listens in the sandbox comes over it. Every host and port asked for is added to the file `log` once,
/// with `allowed` or `refused` in front.
///
/// `agent` is the process that makes sockets in the copy's network, for the programs that know of no proxy, and
/// `cgroup` the sandbox's, by which its network is found. The sandbox's command starts once both ways are open.
pub fn serve(
    ours: UnixStream,
    allow: &Listed,
    log: &Path,
    agent: Option<(Child, UnixStream)>,
    cgroup: &Path,
    secure: Option<Arc<Secure>>,
) -> Result<Proxy, String> {
    let (allow, log, asked) = (allow.clone(), log.to_path_buf(), Arc::new(Asked::default()));
    let (theirs, cgroup) = (asked.clone(), cgroup.to_path_buf());
    let (stop, stopped) = UnixStream::pair().map_err(during("the proxy"))?;
    let work = move || {
        // Nothing comes when the sandbox never started: every holder of the other end is gone then, and this ends.
        let Ok(listener) = take(&ours).map(TcpListener::from) else { return };
        // The sandbox is there now, and waits for word before it starts its command. A program that knows of no
        // proxy needs names to be answered from the first moment on.
        let mut direct = agent.and_then(|(agent, link)| match Direct::enter(agent, link, &cgroup, &allow.now()) {
            Ok(direct) => Some(direct),
            Err(e) => {
                eprintln!("only programs that use the proxy can reach the hosts on the list: {e}");
                None
            }
        });
        let _ = (&ours).write_all(&[1]);
        drop(ours);
        // So that a connection that is gone again by the time it is taken does not hold this up.
        let _ = listener.set_nonblocking(true);
        let busy = Arc::new(AtomicUsize::new(0));
        // One connection, in a thread of its own. No more of them at once than there are places.
        let start = |task: Box<dyn FnOnce() + Send>| {
            let done = busy.clone();
            busy.fetch_add(1, Ordering::Relaxed);
            let one = move || {
                task();
                done.fetch_sub(1, Ordering::Relaxed);
            };
            if thread::Builder::new().stack_size(512 << 10).spawn(one).is_err() {
                busy.fetch_sub(1, Ordering::Relaxed);
            }
        };
        // A connection that is waiting at a socket, if one still is.
        let taken = |listener: &TcpListener| match listener.accept() {
            Ok((client, _)) => client.set_nonblocking(false).ok().map(|()| client),
            Err(e) => {
                // Out of open files, say: wait for some to be closed, and don't ask again at once.
                if e.kind() != io::ErrorKind::WouldBlock {
                    thread::sleep(Duration::from_millis(50));
                }
                None
            }
        };
        loop {
            // What was asked for from inside and given meanwhile is listened on from here on: an address, and
            // another port of a name that has its address already. A new name gets its address when it is asked for.
            if let (true, Some(direct)) = (allow.asking, &mut direct) {
                direct.written_out(&allow.now());
            }
            let full = busy.load(Ordering::Relaxed) >= AT_ONCE;
            let connections = if full { 0 } else { libc::POLLIN };
            let asks = |fd: RawFd, events: libc::c_short| libc::pollfd { fd, events, revents: 0 };
            let mut wait = vec![asks(stopped.as_raw_fd(), 0), asks(listener.as_raw_fd(), connections)];
            if let Some(direct) = &direct {
                wait.push(asks(direct.names.as_raw_fd(), libc::POLLIN));
                wait.extend(direct.open.iter().map(|(socket, _, _)| asks(socket.as_raw_fd(), connections)));
            }
            // With every place taken it looks again a little later, and so it does where the list may have grown.
            let patience = match (full, allow.asking) {
                (true, _) => 20,
                (false, true) => 250,
                (false, false) => -1,
            };
            // SAFETY: the entries are this function's own.
            let ready = unsafe { libc::poll(wait.as_mut_ptr(), wait.len() as _, patience) };
            if wait[0].revents != 0 || (ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted) {
                return;
            }
            if ready <= 0 {
                continue;
            }
            // A program that was told of the proxy.
            if wait[1].revents != 0
                && let Some(client) = taken(&listener)
            {
                let (allow, log, asked, secure) = (allow.clone(), log.clone(), theirs.clone(), secure.clone());
                start(Box::new(move || drop(answer(client, &allow, &log, &asked, secure.as_deref()))));
            }
            let Some(direct) = &mut direct else { continue };
            // One that was not: its connection came to an address that stands for a host on the list.
            for (at, (socket, host, port)) in direct.open.iter().enumerate() {
                if wait[3 + at].revents != 0
                    && let Some(client) = taken(socket)
                {
                    let (host, port, log, asked) = (host.clone(), *port, log.clone(), theirs.clone());
                    let secure = secure.clone();
                    start(Box::new(move || {
                        note(&log, &asked, &address(&host, port), true);
                        if let Ok(there) = reach(&host, port) {
                            onward(client, there, &[], &host, port, secure.as_deref());
                        }
                    }));
                }
            }
            // And its questions about names. A name that is not on the list is kept, to be said at the end.
            if wait[2].revents != 0 {
                direct.answer(&allow.now(), &mut |name: &str| {
                    note(&log, &theirs, name, false);
                    allow.refused(name);
                });
            }
        }
    };
    let thread = thread::Builder::new().spawn(work).map_err(during("the proxy"))?;
    Ok(Proxy { thread, asked, stop })
}

/// A host as it is written before a port: an address with colons of its own in brackets.
fn address_of(host: &str) -> String {
    if host.contains(':') { format!("[{host}]") } else { host.to_string() }
}

/// A host and a port as they are written.
fn address(host: &str, port: u16) -> String {
    format!("{}:{port}", address_of(host))
}

/// Connects to a host by its name or address. A name on the list that leads back to this machine itself, or to its
/// neighbours on the same wire, is not followed: whoever answers for the name could point it there. Written out as an
/// address, or as `localhost`, it is what the list says.
fn reach(host: &str, port: u16) -> io::Result<TcpStream> {
    let written_out = host == "localhost" || host.parse::<IpAddr>().is_ok();
    let mut last = io::Error::other("no address");
    for address in (host, port).to_socket_addrs()? {
        if !written_out && near(address.ip()) {
            last = io::Error::other("the name leads to this machine itself, which the list has to say in so many words");
            continue;
        }
        match TcpStream::connect_timeout(&address, Duration::from_secs(15)) {
            Ok(there) => return Ok(there),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Passes a connection on to the host it is for. One to a host that a value is for is read on the way, and the value
/// put in. Any other goes as it comes. `early` is what the copy's program has sent already.
fn onward(client: TcpStream, mut there: TcpStream, early: &[u8], host: &str, port: u16, secure: Option<&Secure>) {
    use super::secret::Reads;
    match secure.map_or(Reads::No, |secure| secure.reads(host, port, &client, early)) {
        Reads::Yes => super::secret::between(client, there, early, host, port, secure.expect("it said yes")),
        Reads::No => {
            if there.write_all(early).is_ok() {
                both_ways(&client, &there);
            }
        }
        // Closed, with nothing passed on.
        Reads::Refuses => {}
    }
}

/// Passes on what each side sends until both have ended.
fn both_ways(client: &TcpStream, there: &TcpStream) {
    thread::scope(|both| {
        if thread::Builder::new().stack_size(64 << 10).spawn_scoped(both, || pass(client, there)).is_ok() {
            pass(there, client);
        }
    });
}

/// Notes what was asked for the first time it is: a host and port, or a name alone that got no address.
fn note(log: &Path, asked: &Asked, what: &str, allowed: bool) {
    let what = what.to_string();
    let mut asked = asked.lock().unwrap_or_else(|e| e.into_inner());
    // No more than this many are kept: a program that asks for one made-up host after the other fills nothing up.
    if asked.len() >= 1000 && !asked.contains_key(&what) {
        return;
    }
    if asked.insert(what.clone(), allowed).is_none()
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log)
    {
        let _ = writeln!(file, "{} {what}", if allowed { "allowed" } else { "refused" });
    }
}

fn reply(client: &mut TcpStream, status: &str, text: &str) -> io::Result<()> {
    let body = format!("cardboard: {text}\n");
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    client.write_all(head.as_bytes())?;
    client.write_all(body.as_bytes())
}

/// The host of a place as it is written on a list, without its port: `[::1]:80` is `::1`.
pub fn host_of(place: &str) -> String {
    split(place).map_or_else(|| place.to_string(), |(host, _)| host)
}

/// Whether a host as it is written on a list is this machine itself or a neighbour on its wire: `localhost`, or
/// such an address written out. Whoever starts a sandbox may put that on its list. A sandbox does not ask for it.
pub fn this_machine(place: &str) -> bool {
    split(place).is_some_and(|(host, _)| host == "localhost" || host.parse::<IpAddr>().is_ok_and(near))
}

/// Whether an address is this machine itself or a neighbour on the same wire, such as the address at which a hosted
/// machine is told its secrets.
fn near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_unicast_link_local(),
    }
}

/// One connection from the copy: read what it asks for, hold it against the list, and pass it on or say no.
fn answer(mut client: TcpStream, allow: &Listed, log: &Path, asked: &Asked, secure: Option<&Secure>) -> io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut head = vec![];
    let end = loop {
        if let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        let mut more = [0u8; 4096];
        let n = client.read(&mut more)?;
        if n == 0 || head.len() > 64 << 10 {
            return reply(&mut client, "400 Bad Request", "the request has no end");
        }
        head.extend_from_slice(&more[..n]);
    };
    client.set_read_timeout(None)?;
    let (text, rest) = (String::from_utf8_lossy(&head[..end]).into_owned(), head[end..].to_vec());
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target, version) = (first.next().unwrap_or(""), first.next().unwrap_or(""), first.next().unwrap_or(""));
    let tunnel = method == "CONNECT";
    // A tunnel names a host and a port. Anything else names a whole address, and only plain http can be passed on.
    let (place, path) = if tunnel {
        (target, "")
    } else if let Some(after) = target.strip_prefix("http://") {
        after.find(['/', '?']).map_or((after, ""), |at| after.split_at(at))
    } else {
        return reply(&mut client, "400 Bad Request", "this is a proxy: ask it for a whole address, or to CONNECT");
    };
    // Only what a host's name or address is made of, and no longer than a name can be: what is asked for is kept and
    // shown, and it comes from the sandbox.
    let plain = |host: &str| host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c));
    let Some((host, port)) = split(place).filter(|(host, _)| plain(host)) else {
        return reply(&mut client, "400 Bad Request", "that is not a host");
    };
    let Some(port) = port.map_or(Some(if tunnel { 443 } else { 80 }), |p| p.parse().ok()) else {
        return reply(&mut client, "400 Bad Request", &format!("`{place}` has no port that can be read"));
    };
    let allowed = allow.now().allows(&host, port);
    note(log, asked, &address(&host, port), allowed);
    if !allowed {
        // Kept as it would be asked for: a name on the ports a name is given, and anything else with its port.
        let usual = [80, 443].contains(&port) && host.parse::<IpAddr>().is_err();
        allow.refused(&if usual { host.clone() } else { address(&host, port) });
        // What to do about it, for whoever reads this: in a box that takes askings, the program itself.
        let next = match allow.asking {
            true => format!("Ask for it with `cardboard ask host {} --why WORDS`", address(&host, port)),
            false => format!("Whoever started it can add --allow {host}"),
        };
        let why = format!("{host}:{port} is not among the hosts this box may reach. {next}");
        return reply(&mut client, "403 Forbidden", &why);
    }
    // A request in the clear to a host whose requests are under rules: nothing of it could be held against them.
    if !tunnel && secure.is_some_and(|secure| secure.ruled(&host)) {
        secure.expect("there is one").closes(format!("a request to {host}:{port} that was not encrypted"));
        let why =
            format!("requests to {host} are held against --request, and only encrypted ones can be: ask for https://{host}");
        return reply(&mut client, "403 Forbidden", &why);
    }
    let mut there = match reach(&host, port) {
        Ok(there) => there,
        Err(e) => return reply(&mut client, "502 Bad Gateway", &format!("{host}:{port} could not be reached: {e}")),
    };
    if tunnel {
        client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
        onward(client, there, &rest, &host, port, secure);
        return Ok(());
    } else {
        // The server is asked for the path alone and told to close after its answer: what came next on this connection
        // could name another host, and nobody would be here to hold that against the list.
        let mut ask =
            format!("{method} {} {version}\r\n", if path.starts_with('/') { path.into() } else { format!("/{path}") });
        for line in lines.filter(|l| !l.is_empty()) {
            let name = line.split(':').next().unwrap_or_default().to_ascii_lowercase();
            if name != "connection" && !name.starts_with("proxy-") {
                ask.push_str(line);
                ask.push_str("\r\n");
            }
        }
        ask.push_str("Connection: close\r\n\r\n");
        there.write_all(ask.as_bytes())?;
    }
    there.write_all(&rest)?;
    both_ways(&client, &there);
    Ok(())
}

/// Passes on what comes from one side until it ends, then tells the other side that nothing more will come.
pub(super) fn pass(mut from: &TcpStream, mut to: &TcpStream) {
    let mut some = vec![0u8; 16 << 10];
    while let Ok(n) = from.read(&mut some) {
        if n == 0 || to.write_all(&some[..n]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> Result<Allow, String> {
        Allow::read(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_host_alone_means_the_web_ports_and_a_star_means_every_name_below() {
        let allow =
            list(&["API.example.com", "*.npmjs.org", "example.org:8080", "local.test:*", "[::1]:9000", "10.0.0.7"]).unwrap();
        for (host, port, want) in [
            ("api.example.com", 443, true),
            ("api.example.com", 80, true),
            ("api.example.com", 8443, false),
            ("example.com", 443, false),
            ("evil-api.example.com", 443, false),
            ("registry.npmjs.org", 443, true),
            ("a.b.npmjs.org", 443, true),
            ("npmjs.org", 443, false),
            ("xnpmjs.org", 443, false),
            ("example.org", 8080, true),
            ("example.org", 443, false),
            ("local.test", 1, true),
            ("::1", 9000, true),
            ("::1", 443, false),
            ("10.0.0.7", 443, true),
            ("10.0.0.70", 443, false),
        ] {
            assert_eq!(allow.allows(host, port), want, "{host}:{port}");
        }
    }

    #[test]
    fn a_host_that_is_this_machine_is_known_as_it_is_written() {
        for (place, want) in [
            ("localhost", true),
            ("LOCALHOST:6379", true),
            ("127.0.0.1:8080", true),
            ("[::1]:80", true),
            ("169.254.169.254", true),
            ("0.0.0.0:22", true),
            ("10.0.0.7:5432", false),
            ("localhost.example.com", false),
            ("api.example.com:443", false),
        ] {
            assert_eq!(this_machine(place), want, "{place}");
        }
    }

    #[test]
    fn this_machine_and_its_neighbours_are_told_from_the_rest() {
        for (address, want) in [
            ("127.0.0.1", true),
            ("127.8.9.1", true),
            ("::1", true),
            ("::ffff:127.0.0.1", true),
            ("0.0.0.0", true),
            ("169.254.169.254", true),
            ("fe80::1", true),
            ("10.0.0.7", false),
            ("192.168.1.1", false),
            ("1.1.1.1", false),
            ("2606:4700:4700::1111", false),
        ] {
            assert_eq!(near(address.parse().unwrap()), want, "{address}");
        }
    }

    #[test]
    fn what_is_asked_for_is_read_the_way_the_list_is() {
        assert_eq!(split("Example.COM.:443"), Some(("example.com".into(), Some("443"))));
        assert_eq!(split("example.com"), Some(("example.com".into(), None)));
        assert_eq!(split("[2001:db8::1]:8443"), Some(("2001:db8::1".into(), Some("8443"))));
        assert_eq!(split("[::1]"), Some(("::1".into(), None)));
        assert_eq!(split("::1"), Some(("::1".into(), None)));
        assert_eq!(split(":80"), None);
        assert_eq!(split("[::1"), None);
    }

    #[test]
    fn a_program_that_asks_no_proxy_is_waited_for_on_the_ports_the_list_names() {
        let allow = list(&[
            "api.example.com",
            "*.npmjs.org:8080",
            "db.example.net:5432",
            "db.example.net",
            "any.test:*",
            "10.0.0.7:22",
        ])
        .unwrap();
        assert_eq!(allow.ports("api.example.com"), Some(vec![80, 443]));
        assert_eq!(allow.ports("registry.npmjs.org"), Some(vec![8080]));
        assert_eq!(allow.ports("db.example.net"), Some(vec![80, 443, 5432]));
        // Every port can't be waited on: such a host has the two for the web, and the proxy for the rest.
        assert_eq!(allow.ports("any.test"), Some(vec![80, 443]));
        assert_eq!((allow.ports("npmjs.org"), allow.ports("other.example.com")), (None, None));
        assert_eq!(allow.addresses(), [(Ipv4Addr::new(10, 0, 0, 7), vec![22])]);
        // Written again as it was given, for a record.
        let again =
            ["api.example.com", "*.npmjs.org:8080", "db.example.net:5432", "db.example.net", "any.test:*", "10.0.0.7:22"];
        assert_eq!(allow.written(), again);
        assert_eq!(list(&["[::1]:9000"]).unwrap().written(), ["[::1]:9000"]);
    }

    #[test]
    fn a_list_grows_by_what_is_added_and_knows_what_it_covers() {
        let listed = Listed::asking(list(&["api.example.com", "*.npmjs.org", "any.test:*"]).unwrap());
        let covers = |words: &[&str]| listed.now().covers(&list(words).unwrap());
        assert!(covers(&["api.example.com"]) && covers(&["api.example.com:443"]) && covers(&["registry.npmjs.org"]));
        assert!(covers(&["any.test:*"]) && covers(&["any.test:22"]) && covers(&["*.npmjs.org"]));
        assert!(!covers(&["api.example.com:22"]) && !covers(&["api.example.com:*"]) && !covers(&["pypi.org"]));
        // A second holder of the same list sees what the first adds.
        let other = listed.clone();
        listed.add(&list(&["pypi.org", "api.example.com:22"]).unwrap());
        assert!(other.now().allows("pypi.org", 443) && other.now().allows("api.example.com", 22));
        assert!(!other.now().allows("pypi.org", 22));
        // One host on the web's ports or on one port is one place. A pattern, every port, or two hosts are not.
        for (words, want) in [
            (&["pypi.org"][..], true),
            (&["pypi.org:8080"][..], true),
            (&["10.0.0.7:5432"][..], true),
            (&["*.pypi.org"][..], false),
            (&["pypi.org:*"][..], false),
            (&["pypi.org", "example.org"][..], false),
            (&[][..], false),
        ] {
            assert_eq!(list(words).unwrap().one_place(), want, "{words:?}");
        }
    }

    #[test]
    fn a_list_that_can_not_be_meant_is_refused_with_what_to_write() {
        for (word, why) in [
            ("*", "--network opens every host"),
            ("", "is not a host"),
            ("exa mple.com", "is not a host"),
            ("http://example.com", "takes the host alone: write `example.com`"),
            ("https://api.example.com:8443/v1/x", "write `api.example.com:8443`"),
            ("example.com/path", "write `example.com`"),
            ("example.com:0", "is not a port"),
            ("example.com:http", "is not a port"),
            ("*.", "is not a host"),
            // What would read as an option, or as another host and port, once it is written out and read again.
            ("--memory", "is not a host"),
            ("-x.example.com", "is not a host"),
            ("[registry.example.com:65536]", "is not a host"),
            ("[example.com:8443]:443", "is not a host"),
        ] {
            let e = list(&[word]).unwrap_err();
            assert!(e.contains(why), "{word:?}: {e}");
        }
        // An address with colons is one, with a port and without, and is written out as it is read again.
        for (word, written) in
            [("[2001:db8::1]:8443", "[2001:db8::1]:8443"), ("2001:db8::1", "2001:db8::1"), ("[::1]", "::1")]
        {
            let read = list(&[word]).unwrap();
            assert_eq!(read.written(), [written]);
            assert!(list(&[written]).unwrap().covers(&read) && read.covers(&list(&[written]).unwrap()), "{word}");
            assert_eq!(host_of(written), word.trim_start_matches('[').split(']').next().unwrap());
        }
    }
}

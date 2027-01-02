//! The way out for a copy that may reach only the hosts it was given.

use super::direct::Direct;
use super::during;
use super::secret::Secure;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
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
            let odd = name.starts_with('-') || (name.contains(':') && name.parse::<std::net::Ipv6Addr>().is_err());
            if name.is_empty() || odd || !name.chars().all(plain) {
                return Err(format!("`{word}` is not a host; {how}"));
            }
            rules.push((host, ports));
        }
        Ok(Allow(rules))
    }

    /// The same as `--allow` takes it, where `*` is every host by its name: on the two ports of the web, with `*:PORT` on
    /// one, and with `*:*` on every port. No value is given to that, so what a value is for is not read by this.
    pub fn read_or_every(words: &[String]) -> Result<Allow, String> {
        let mut all = Allow::default();
        for word in words {
            let one = match word.as_str() {
                "*" => Allow::every(None),
                _ => match word.strip_prefix("*:") {
                    Some(port) => Allow::every(Some(port)).map_err(|e| format!("`{word}`: {e}")),
                    None => Allow::read(std::slice::from_ref(word)),
                },
            };
            all = all.and(&one?);
        }
        Ok(all)
    }

    /// The ports a host by this name has for a program that knows of no proxy, which can only be waited for on
    /// ports that are known: those the list names for the host, and 80 and 443 where it names none or every one.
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

    /// Every host, by whatever name: on the two ports of the web, on one port, or with `*` on every port.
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
        other.0.iter().all(|(host, ports)| self.covers_one(host, ports))
    }

    /// Whether the ports that another list names are on this one, for a host by any name.
    pub fn covers_the_ports_of(&self, other: &Allow) -> bool {
        other.0.iter().all(|(_, ports)| self.covers_one("any", ports))
    }

    fn covers_one(&self, host: &str, ports: &Ports) -> bool {
        match ports {
            Ports::Web => self.allows(host, 80) && self.allows(host, 443),
            Ports::One(port) => self.allows(host, *port),
            Ports::Any => self.0.iter().any(|(rule, given)| named(rule, host) && *given == Ports::Any),
        }
    }

    /// Whether the list has names on it that anybody may register: by a `*` for every name, or for every one below a single word.
    pub fn has_names_of_anybody(&self) -> bool {
        self.0
            .iter()
            .any(|(rule, _)| rule.strip_prefix('*').is_some_and(|below| !below.trim_start_matches('.').contains('.')))
    }

    /// Whether the list has a host by its own name, or by one that it lies below, and not by a `*` for every name.
    pub fn has_by_name(&self, host: &str) -> bool {
        self.0.iter().any(|(rule, _)| rule != "*" && named(rule, host))
    }

    /// Whether whoever asks for one host has it already: it is on the list by name, or by a `*` that leads to it.
    pub fn has_already(&self, one: &Allow) -> bool {
        self.covers_by_name(one) || (self.covers(one) && !one.0.iter().any(|(host, _)| in_a_private_network(host)))
    }

    /// Whether everything another list names is on this one, and not by a `*` for every name.
    pub fn covers_by_name(&self, other: &Allow) -> bool {
        Allow(self.0.iter().filter(|(rule, _)| rule != "*").cloned().collect()).covers(other)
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
/// program in the sandbox asked for and was given.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    list: Arc<RwLock<Allow>>,
    /// A program in the sandbox can ask for more, so a refusal tells it how.
    asking: bool,
    /// What a program in the sandbox tried to reach and was refused, where it can ask for more, until whoever holds
    /// the list takes these up: a name, or a host and its port.
    tried: Arc<Tried>,
    /// The hosts on it that nobody named: they were given by an answer beforehand that is for every name.
    unnamed: Arc<RwLock<BTreeSet<String>>>,
    /// Whether what was added is listened for by now.
    opens: Arc<Opens>,
}

/// How often something was added to a list, up to where the gate has listened for it since, and what wakes the gate, where
/// there is one.
#[derive(Debug, Default)]
struct Opens {
    counts: Mutex<(u64, u64)>,
    done: Condvar,
    gate: Mutex<Option<UnixStream>>,
}

impl Opens {
    /// How long whoever adds something waits for the gate, which has nothing else to do.
    const MOST: Duration = Duration::from_secs(1);

    /// Has the gate listen for what was added, and waits until it does.
    fn now(&self) {
        let gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut gate) = gate.as_ref() else { return };
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        counts.0 += 1;
        let added = counts.0;
        if gate.write_all(&[1]).is_ok() {
            drop(self.done.wait_timeout_while(counts, Opens::MOST, |counts| counts.1 < added));
        }
    }

    /// The gate's end of what wakes it.
    fn wakes(&self) -> io::Result<UnixStream> {
        let (ours, theirs) = UnixStream::pair()?;
        ours.set_nonblocking(true)?;
        theirs.set_nonblocking(true)?;
        *self.gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(theirs);
        Ok(ours)
    }

    fn added(&self) -> u64 {
        self.counts.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    fn listens_for(&self, added: u64) {
        self.counts.lock().unwrap_or_else(|e| e.into_inner()).1 = added;
        self.done.notify_all();
    }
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
        Listed { list: Arc::new(RwLock::new(allow)), ..Listed::default() }
    }

    /// A list that grows by what is asked for from inside and given.
    pub fn asking(allow: Allow) -> Listed {
        Listed { list: Arc::new(RwLock::new(allow)), asking: true, ..Listed::default() }
    }

    /// The list as it is now.
    pub fn now(&self) -> Allow {
        self.list.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Keeps a place that was refused for whoever takes these up, in a sandbox that can ask for more.
    fn refused(&self, place: &str) {
        let more = &self.tried.more;
        let mut kept = self.tried.kept.lock().unwrap_or_else(|e| e.into_inner());
        if self.asking && kept.0.len() < 64 && !kept.0.iter().any(|one| one == place) {
            kept.0.push(place.to_string());
            more.notify_all();
        }
    }

    /// The places that were refused since this was last asked, each once: waited for no longer than this, and none
    /// at all once the sandbox is over.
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

    /// Adds hosts to it that somebody named.
    pub fn add(&self, more: &Allow) {
        self.unnamed.write().unwrap_or_else(|e| e.into_inner()).retain(|host| !more.names(host));
        {
            let mut list = self.list.write().unwrap_or_else(|e| e.into_inner());
            *list = list.and(more);
        }
        self.opens.now();
    }

    /// Adds hosts that nobody named, and that lead to no private network for that reason.
    pub fn add_unnamed(&self, more: &Allow) {
        let named = self.now();
        let hosts = more.0.iter().map(|(host, _)| host.clone()).filter(|host| !named.has_by_name(host));
        self.unnamed.write().unwrap_or_else(|e| e.into_inner()).extend(hosts);
        {
            let mut list = self.list.write().unwrap_or_else(|e| e.into_inner());
            *list = list.and(more);
        }
        self.opens.now();
    }

    /// Connects to a host on the list by its name or address.
    fn reach(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        let given_unnamed = self.unnamed.read().unwrap_or_else(|e| e.into_inner()).contains(host);
        reach(host, port, !given_unnamed && self.now().has_by_name(host))
    }
}

/// Whether a rule of the list names a host: the same name, or with `*.` in front any name below it. `*` alone is every
/// name, and neither an address nor this machine itself.
fn named(rule: &str, host: &str) -> bool {
    match rule.strip_prefix('*') {
        Some("") => !host.is_empty() && host != "localhost" && host.parse::<IpAddr>().is_err(),
        Some(below) => host.ends_with(below) && host.len() > below.len(),
        None => rule == host,
    }
}

/// A host and what follows its last colon, in small letters and without a closing dot.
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
    if let Ok(address) = host.parse::<std::net::Ipv6Addr>() {
        host = address.to_string();
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    let digits =
        |text: &str, sixteen: bool| text.bytes().all(|b| if sixteen { b.is_ascii_hexdigit() } else { b.is_ascii_digit() });
    let number = !last.is_empty() && (digits(last, false) || last.strip_prefix("0x").is_some_and(|rest| digits(rest, true)));
    if number && !host.contains(':') && host.parse::<Ipv4Addr>().is_err() {
        return None;
    }
    (!host.is_empty()).then_some((host, (!port.is_empty()).then_some(port)))
}

/// Hands an open file to whoever holds the other end of a socket.
pub fn hand(over: RawFd, file: RawFd) -> io::Result<()> {
    let mut byte = [0u8; 1];
    let mut data = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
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

/// Takes the file that `hand` sent.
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

/// Starts the proxy for one command.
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
        let Ok(listener) = take(&ours).map(TcpListener::from) else { return };
        let mut direct = agent.and_then(|(agent, link)| match Direct::enter(agent, link, &cgroup, &allow.now()) {
            Ok(direct) => Some(direct),
            Err(e) => {
                eprintln!("only programs that use the proxy can reach the hosts on the list: {e}");
                None
            }
        });
        let woken = if allow.asking { allow.opens.wakes().ok() } else { None };
        let _ = (&ours).write_all(&[1]);
        drop(ours);
        let _ = listener.set_nonblocking(true);
        let busy = Arc::new(AtomicUsize::new(0));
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
        let taken = |listener: &TcpListener| match listener.accept() {
            Ok((client, _)) => client.set_nonblocking(false).ok().map(|()| client),
            Err(e) => {
                if e.kind() != io::ErrorKind::WouldBlock {
                    thread::sleep(Duration::from_millis(50));
                }
                None
            }
        };
        loop {
            if allow.asking {
                let added = allow.opens.added();
                _ = direct.as_mut().map(|direct| direct.written_out(&allow.now()));
                allow.opens.listens_for(added);
            }
            let full = busy.load(Ordering::Relaxed) >= AT_ONCE;
            let connections = if full { 0 } else { libc::POLLIN };
            let asks = |fd: RawFd, events: libc::c_short| libc::pollfd { fd, events, revents: 0 };
            let mut wait = vec![asks(stopped.as_raw_fd(), 0), asks(listener.as_raw_fd(), connections)];
            if let Some(direct) = &direct {
                wait.push(asks(direct.names.as_raw_fd(), libc::POLLIN));
                wait.extend(direct.open.iter().map(|(socket, _, _)| asks(socket.as_raw_fd(), connections)));
            }
            wait.extend(woken.iter().map(|woken| asks(woken.as_raw_fd(), libc::POLLIN)));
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
            if let Some(mut woken) = woken.as_ref() {
                let _ = woken.read(&mut [0u8; 64]);
            }
            if wait[1].revents != 0
                && let Some(client) = taken(&listener)
            {
                let (allow, log, asked, secure) = (allow.clone(), log.clone(), theirs.clone(), secure.clone());
                start(Box::new(move || drop(answer(client, &allow, &log, &asked, secure.as_deref()))));
            }
            let Some(direct) = &mut direct else { continue };
            for (at, (socket, host, port)) in direct.open.iter().enumerate() {
                if wait[3 + at].revents != 0
                    && let Some(client) = taken(socket)
                {
                    let (host, port, log, asked) = (host.clone(), *port, log.clone(), theirs.clone());
                    let (secure, allow) = (secure.clone(), allow.clone());
                    start(Box::new(move || {
                        let there = allow.reach(&host, port);
                        note_reached(&log, &asked, &allow, (&host, port), &there);
                        if let Ok(there) = there {
                            onward(client, there, &[], &host, port, secure.as_deref());
                        }
                    }));
                }
            }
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

/// Connects to a host by its name or address. A name that nobody `named` leads to no private network.
fn reach(host: &str, port: u16, named: bool) -> io::Result<TcpStream> {
    let written_out = host == "localhost" || host.parse::<IpAddr>().is_ok();
    let mut last = io::Error::other("no address");
    for address in (host, port).to_socket_addrs()? {
        if let Some(why) = kept_from(address.ip(), named).filter(|_| !written_out) {
            last = io::Error::new(io::ErrorKind::PermissionDenied, why);
            continue;
        }
        match TcpStream::connect_timeout(&address, Duration::from_secs(15)) {
            Ok(there) => return Ok(there),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Passes a connection on to the host it is for.
fn onward(client: TcpStream, mut there: TcpStream, early: &[u8], host: &str, port: u16, secure: Option<&Secure>) {
    use super::secret::Reads;
    match secure.map_or(Reads::No, |secure| secure.reads(host, port, &client, early)) {
        Reads::Yes => super::secret::between(client, there, early, host, port, secure.expect("it said yes")),
        Reads::No => {
            if there.write_all(early).is_ok() {
                both_ways(&client, &there);
            }
        }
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
/// such an address written out.
pub fn this_machine(place: &str) -> bool {
    split(place).is_some_and(|(host, _)| host == "localhost" || host.parse::<IpAddr>().is_ok_and(near))
}

/// The addresses, besides those of the wire, at which the large clouds tell a machine its secrets: Azure's, Alibaba's
/// and Oracle's, and Amazon's two, Google's and Oracle's in IPv6.
const TOLD_SECRETS: [IpAddr; 7] = [
    IpAddr::V4(Ipv4Addr::new(168, 63, 129, 16)),
    IpAddr::V4(Ipv4Addr::new(100, 100, 100, 200)),
    IpAddr::V4(Ipv4Addr::new(192, 0, 0, 192)),
    IpAddr::V6(Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254)),
    IpAddr::V6(Ipv6Addr::new(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x23)),
    IpAddr::V6(Ipv6Addr::new(0xfd20, 0xce, 0, 0, 0, 0, 0, 0x254)),
    IpAddr::V6(Ipv6Addr::new(0xfd00, 0xc1, 0, 0, 0, 0, 0xa9fe, 0xa9fe)),
];

/// All of them, with those on the wire: the usual one, and the two of Amazon's containers.
pub(super) fn tell_secrets() -> impl Iterator<Item = IpAddr> {
    let on_the_wire = [Ipv4Addr::new(169, 254, 169, 254), Ipv4Addr::new(169, 254, 170, 2), Ipv4Addr::new(169, 254, 170, 23)];
    on_the_wire.into_iter().map(IpAddr::V4).chain(TOLD_SECRETS)
}

/// An address as the one it leads to: an IPv4 address that is written as an IPv6 one, also as networks that have
/// only IPv6 write it (`64:ff9b::/96`).
fn leads_to(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(six) if six.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0] => {
            let [.., a, b, c, d] = six.octets();
            Ipv4Addr::new(a, b, c, d).into()
        }
        ip => ip,
    }
}

/// The same, and also by an address that this machine has on a network.
pub fn of_this_machine(place: &str) -> bool {
    this_machine(place) || split(place).is_some_and(|(host, _)| host.parse::<IpAddr>().is_ok_and(own))
}

/// Whether an address is this machine itself or a neighbour on the same wire, or one at which a hosted machine is
/// told its secrets.
fn near(ip: IpAddr) -> bool {
    let ip = leads_to(ip);
    TOLD_SECRETS.contains(&ip)
        || match ip {
            IpAddr::V4(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_link_local(),
            IpAddr::V6(ip) => ip.is_loopback() || ip.is_unspecified() || ip.is_unicast_link_local(),
        }
}

/// Whether an address is one of this machine's own, by which it is reached from its network: a socket can be made
/// there. Where the machine lets one be made at any address, that says nothing.
fn own(ip: IpAddr) -> bool {
    let made = |ip: IpAddr| UdpSocket::bind((ip, 0)).is_ok();
    let nowhere: IpAddr = match ip {
        IpAddr::V4(_) => Ipv4Addr::new(192, 0, 2, 1).into(),
        IpAddr::V6(_) => Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(),
    };
    made(ip) && !made(nowhere)
}

/// Whether an address is on a network of somebody's own, which is not reached from elsewhere.
fn private(ip: IpAddr) -> bool {
    match leads_to(ip) {
        IpAddr::V4(ip) => ip.is_private() || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64),
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

/// Whether a name leads into a network of somebody's own and nowhere else.
fn in_a_private_network(host: &str) -> bool {
    let mut found = (host, 443).to_socket_addrs().map(|all| all.map(|at| at.ip()).collect::<Vec<_>>()).unwrap_or_default();
    let any = !found.is_empty();
    found.retain(|ip| !private(*ip));
    any && found.is_empty()
}

/// Why a name on the list may not lead to this address, where it may not.
fn kept_from(ip: IpAddr, named: bool) -> Option<&'static str> {
    match () {
        () if near(ip) || own(ip.to_canonical()) => {
            Some("the name leads to this machine itself, which the list has to say in so many words")
        }
        () if !named && private(ip) => Some(
            "the name leads into a private network, and nobody named it: it is open by a `*` for every name. \
             Whoever started the box can name it with --allow",
        ),
        () => None,
    }
}

/// Notes a host that is on the list as asked for, and as refused where its name leads to what the list does not open.
fn note_reached(log: &Path, asked: &Asked, allow: &Listed, (host, port): (&str, u16), there: &io::Result<TcpStream>) {
    let kept_from = there.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
    note(log, asked, &address(host, port), !kept_from);
    if kept_from {
        allow.refused(&if [80, 443].contains(&port) { host.to_string() } else { address(host, port) });
    }
}

/// One connection from the copy: read what it asks for, hold it against the list, and pass it on or say no.
fn answer(mut client: TcpStream, allow: &Listed, log: &Path, asked: &Asked, secure: Option<&Secure>) -> io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(60)))?;
    let (mut head, mut looked): (Vec<u8>, usize) = (vec![], 0);
    let end = loop {
        if let Some(at) = head[looked..].windows(4).position(|w| w == b"\r\n\r\n") {
            break looked + at + 4;
        }
        looked = head.len().saturating_sub(3);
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
    let (place, path) = if tunnel {
        (target, "")
    } else if let Some(after) = target.strip_prefix("http://") {
        after.find(['/', '?']).map_or((after, ""), |at| after.split_at(at))
    } else {
        return reply(&mut client, "400 Bad Request", "this is a proxy: ask it for a whole address, or to CONNECT");
    };
    let plain = |host: &str| host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c));
    let Some((host, port)) = split(place).filter(|(host, _)| plain(host)) else {
        return reply(&mut client, "400 Bad Request", "that is not a host");
    };
    let Some(port) = port.map_or(Some(if tunnel { 443 } else { 80 }), |p| p.parse().ok()) else {
        return reply(&mut client, "400 Bad Request", &format!("`{place}` has no port that can be read"));
    };
    if !allow.now().allows(&host, port) {
        note(log, asked, &address(&host, port), false);
        let usual = [80, 443].contains(&port) && host.parse::<IpAddr>().is_err();
        allow.refused(&if usual { host.clone() } else { address(&host, port) });
        let next = match allow.asking {
            true => format!("Ask for it with `cardboard ask host {} --why WORDS`", address(&host, port)),
            false if [80, 443].contains(&port) => format!("Whoever started it can add --allow {}", address_of(&host)),
            false => format!("Whoever started it can add --allow {}", address(&host, port)),
        };
        let why = format!("{host}:{port} is not among the hosts this box may reach. {next}");
        return reply(&mut client, "403 Forbidden", &why);
    }
    if !tunnel && secure.is_some_and(|secure| secure.ruled(&host)) {
        note(log, asked, &address(&host, port), true);
        secure.expect("there is one").closes(format!("a request to {host}:{port} that was not encrypted"));
        let why = format!(
            "requests to {host} are held against what may be sent there, and only encrypted ones can be: ask for https://{host}"
        );
        return reply(&mut client, "403 Forbidden", &why);
    }
    let there = allow.reach(&host, port);
    note_reached(log, asked, allow, (&host, port), &there);
    let mut there = match there {
        Ok(there) => there,
        Err(e) => return reply(&mut client, "502 Bad Gateway", &format!("{host}:{port} could not be reached: {e}")),
    };
    if tunnel {
        client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?;
        onward(client, there, &rest, &host, port, secure);
        return Ok(());
    } else {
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
            assert_eq!(kept_from(address.parse().unwrap(), true).is_some(), want, "{address}");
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
    fn a_star_is_every_name_and_no_address_and_names_none_of_them() {
        let read = |words: &[&str]| Allow::read_or_every(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        let all = read(&["*", "db.example.com:5432"]).unwrap();
        assert_eq!(all.written(), ["*", "db.example.com:5432"]);
        for (host, port, want) in [
            ("pypi.org", 443, true),
            ("pypi.org", 80, true),
            ("pypi.org", 22, false),
            ("db.example.com", 5432, true),
            ("192.0.2.7", 443, false),
            ("2001:db8::7", 443, false),
            ("localhost", 80, false),
            ("", 443, false),
        ] {
            assert_eq!(all.allows(host, port), want, "{host}:{port}");
        }
        assert!(all.has_by_name("db.example.com") && !all.has_by_name("pypi.org") && all.addresses().is_empty());
        assert_eq!((all.ports("pypi.org"), all.ports("127.0.0.1")), (Some(vec![80, 443]), None));
        assert!(read(&["*:22"]).unwrap().allows("example.com", 22) && !read(&["*:22"]).unwrap().allows("example.com", 443));
        assert!(read(&["*:*"]).unwrap().allows("example.com", 5432));
        for wrong in ["*:0", "*:", "*:http", "**", "*x"] {
            assert!(read(&[wrong]).is_err(), "{wrong}");
        }
        assert_eq!(read(&["example.com", "*.example.org:*"]), list(&["example.com", "*.example.org:*"]));
    }

    #[test]
    fn a_name_leads_to_no_address_of_this_machine_and_one_that_nobody_named_into_no_private_network() {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        if socket.connect("192.0.2.1:9").is_ok() {
            let this = socket.local_addr().unwrap().ip();
            assert!(kept_from(this, true).is_some_and(|why| why.contains("this machine itself")), "{this}");
        }
        for (address, private) in [
            ("10.255.0.7", true),
            ("172.31.255.7", true),
            ("192.168.255.7", true),
            ("100.64.0.7", true),
            ("::ffff:10.255.0.7", true),
            ("64:ff9b::10.255.0.7", true),
            ("64:ff9b::203.0.113.7", false),
            ("fd12:3456::7", true),
            ("100.128.0.7", false),
            ("172.32.0.7", false),
            ("203.0.113.7", false),
            ("2001:db8::7", false),
        ] {
            let address: IpAddr = address.parse().unwrap();
            assert_eq!((kept_from(address, true), kept_from(address, false).is_some()), (None, private), "{address}");
        }
        let with_a_star = Listed::asking(Allow::read_or_every(&["*".to_string()]).unwrap());
        with_a_star.add_unnamed(&list(&["other.example.com:5432"]).unwrap());
        assert!(with_a_star.unnamed.read().unwrap().contains("other.example.com"));
        let listed = Listed::asking(list(&["named.example.com"]).unwrap());
        listed.add_unnamed(&list(&["other.example.com"]).unwrap());
        assert!(listed.now().allows("other.example.com", 443));
        let unnamed = listed.unnamed.read().unwrap();
        assert!(unnamed.contains("other.example.com") && !unnamed.contains("named.example.com"));
        drop(unnamed);
        listed.add_unnamed(&list(&["named.example.com:22"]).unwrap());
        listed.add(&list(&["other.example.com:8080"]).unwrap());
        assert!(listed.unnamed.read().unwrap().is_empty() && listed.now().allows("named.example.com", 22));
        for address in ["fd00:ec2::23", "64:ff9b::169.254.169.254", "64:ff9b::127.0.0.1"] {
            assert!(near(address.parse().unwrap()), "{address}");
        }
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
        assert_eq!(allow.ports("any.test"), Some(vec![80, 443]));
        assert_eq!((allow.ports("npmjs.org"), allow.ports("other.example.com")), (None, None));
        assert_eq!(allow.addresses(), [(Ipv4Addr::new(10, 0, 0, 7), vec![22])]);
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
        let other = listed.clone();
        listed.add(&list(&["pypi.org", "api.example.com:22"]).unwrap());
        assert!(other.now().allows("pypi.org", 443) && other.now().allows("api.example.com", 22));
        assert!(!other.now().allows("pypi.org", 22));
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
            ("*", "`*` is not a host"),
            ("*:443", "is not a host"),
            ("", "is not a host"),
            ("exa mple.com", "is not a host"),
            ("http://example.com", "takes the host alone: write `example.com`"),
            ("https://api.example.com:8443/v1/x", "write `api.example.com:8443`"),
            ("example.com/path", "write `example.com`"),
            ("example.com:0", "is not a port"),
            ("example.com:http", "is not a port"),
            ("*.", "is not a host"),
            ("--memory", "is not a host"),
            ("-x.example.com", "is not a host"),
            ("[registry.example.com:65536]", "is not a host"),
            ("[example.com:8443]:443", "is not a host"),
        ] {
            let e = list(&[word]).unwrap_err();
            assert!(e.contains(why), "{word:?}: {e}");
        }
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

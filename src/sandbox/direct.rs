//! The way out for a program that knows nothing of a proxy.

use super::during;
use super::proxy::{Allow, hand, take};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// 198.18.0.0/15 is set aside for testing networks and is routed nowhere.
const RANGE: (Ipv4Addr, u8) = (Ipv4Addr::new(198, 18, 0, 0), 15);

/// No more names than this get an address in one copy: each holds a listener for every port it has.
const MOST: usize = 128;

const TCP: u8 = 0;
const UDP: u8 = 1;

/// Calls a range of addresses this network's own, on its loopback: a socket can then listen on any of them.
pub(super) fn local(address: Ipv4Addr, bits: u8) -> io::Result<()> {
    let own = [libc::RT_TABLE_LOCAL, libc::RTPROT_BOOT, libc::RT_SCOPE_HOST, libc::RTN_LOCAL];
    route(address.into(), bits, own, (libc::RTA_OIF, 1), libc::NLM_F_EXCL).or_else(|e| match e.raw_os_error() {
        Some(libc::EEXIST) => Ok(()),
        _ => Err(e),
    })
}

/// Leads one address nowhere in this network, before any other way to it: whoever connects to it is told at once
/// that there is none.
fn closed(address: IpAddr) -> io::Result<()> {
    let nowhere = [libc::RT_TABLE_MAIN, libc::RTPROT_BOOT, libc::RT_SCOPE_UNIVERSE, libc::RTN_UNREACHABLE];
    let bits = if address.is_ipv4() { 32 } else { 128 };
    let first = if address.is_ipv4() { 0 } else { 1 };
    route(address, bits, nowhere, (libc::RTA_PRIORITY, first), libc::NLM_F_REPLACE)
}

/// `inside --closes -- COMMAND`: closes the addresses at which clouds tell a machine its secrets in the network this
/// process is in and has rights over, and becomes the command.
pub fn closes(command: &[String]) -> i32 {
    let no_six = !Path::new("/proc/net/if_inet6").exists();
    for address in super::proxy::tell_secrets().filter(|address| address.is_ipv4() || !no_six) {
        if let Err(e) = closed(address) {
            eprintln!("{address}, at which a cloud tells a machine its secrets, could not be closed to the box: {e}");
            return 125;
        }
    }
    opens_every_port();
    let Some((program, args)) = command.split_first() else { return 127 };
    let mut next = Command::new(program);
    for told_by_a_shell in ["PWD", "OLDPWD", "SHLVL", "_"] {
        next.env_remove(told_by_a_shell);
    }
    eprintln!("{program}: {}", next.args(args).exec());
    127
}

/// Lets every program in the network that this process is in, and has rights over, listen on the ports below 1024 too: it
/// is a box's own, and nobody else's port is taken by it.
pub(super) fn opens_every_port() {
    let _ = std::fs::write("/proc/sys/net/ipv4/ip_unprivileged_port_start", "0");
}

/// Sets a route in this network: to so many bits of an address, in this table, by this protocol, scope and kind, with
/// one thing more that is said of it, and made anew or not as `how` says.
fn route(
    to: IpAddr,
    bits: u8,
    [table, protocol, scope, kind]: [u8; 4],
    (more, value): (u16, u32),
    how: libc::c_int,
) -> io::Result<()> {
    let (family, octets) = match to {
        IpAddr::V4(to) => (libc::AF_INET, to.octets().to_vec()),
        IpAddr::V6(to) => (libc::AF_INET6, to.octets().to_vec()),
    };
    let mut ask = vec![];
    ask.extend((40 + octets.len() as u32).to_ne_bytes());
    ask.extend((libc::RTM_NEWROUTE).to_ne_bytes());
    ask.extend(((libc::NLM_F_REQUEST | libc::NLM_F_ACK | libc::NLM_F_CREATE | how) as u16).to_ne_bytes());
    ask.extend(1u32.to_ne_bytes());
    ask.extend(0u32.to_ne_bytes());
    ask.extend([family as u8, bits, 0, 0, table, protocol, scope, kind]);
    ask.extend(0u32.to_ne_bytes());
    ask.extend((4 + octets.len() as u16).to_ne_bytes());
    ask.extend(libc::RTA_DST.to_ne_bytes());
    ask.extend(octets);
    ask.extend(8u16.to_ne_bytes());
    ask.extend(more.to_ne_bytes());
    ask.extend(value.to_ne_bytes());
    let mut said = [0u8; 256];
    // SAFETY: a socket of this function's own, a message that lives through the call, and room for the answer.
    let got = unsafe {
        let socket = libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE);
        if socket < 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = OwnedFd::from_raw_fd(socket);
        if libc::send(socket.as_raw_fd(), ask.as_ptr().cast(), ask.len(), 0) < 0 {
            return Err(io::Error::last_os_error());
        }
        libc::recv(socket.as_raw_fd(), said.as_mut_ptr().cast(), said.len(), 0)
    };
    if got < 20 {
        return Err(io::Error::other("the kernel gave no answer about the route"));
    }
    match i32::from_ne_bytes([said[16], said[17], said[18], said[19]]) {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(-error)),
    }
}

/// `inside --agent FILE`: the process that makes sockets in a copy's network. `inside --opens FILE` is the same process where
/// no socket is wanted, and opens the ports of that network alone.
pub fn agent(link: RawFd, sockets: bool) -> i32 {
    // SAFETY: the number came from the command line for this one use, and ends this process with its parent.
    let mut link = unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        UnixStream::from_raw_fd(link)
    };
    let enter = |link: &UnixStream| -> io::Result<()> {
        let (owner, network) = (take(link)?, take(link)?);
        for (space, kind) in [(owner, libc::CLONE_NEWUSER), (network, libc::CLONE_NEWNET)] {
            // SAFETY: an open file that names a namespace. This process has one thread.
            if unsafe { libc::setns(space.as_raw_fd(), kind) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        opens_every_port();
        if sockets { local(RANGE.0, RANGE.1) } else { Ok(()) }
    };
    let entered = enter(&link);
    if link.write_all(&[u8::from(entered.is_err())]).is_err() || entered.is_err() {
        return 1;
    }
    let mut ask = [0u8; 7];
    while link.read_exact(&mut ask).is_ok() {
        let (address, port) = (Ipv4Addr::new(ask[1], ask[2], ask[3], ask[4]), u16::from_be_bytes([ask[5], ask[6]]));
        let own = address.is_loopback() || local(address, 32).is_ok();
        let made = match (own, ask[0]) {
            (false, _) => Err(io::Error::other("not an address of the box's own")),
            (true, UDP) => UdpSocket::bind((address, port)).map(OwnedFd::from),
            (true, _) => TcpListener::bind((address, port)).map(OwnedFd::from),
        };
        let told = match made {
            Ok(socket) => hand(link.as_raw_fd(), socket.as_raw_fd()),
            Err(_) => link.write_all(&[1]),
        };
        if told.is_err() {
            break;
        }
    }
    0
}

/// Starts the process that will make the sockets, before there is a sandbox for it to enter.
pub fn start(exe: &Path, sockets: bool) -> io::Result<(Child, UnixStream)> {
    let (ours, theirs) = UnixStream::pair()?;
    let file = theirs.as_raw_fd();
    let mut c = Command::new(exe);
    c.args(["inside", if sockets { "--agent" } else { "--opens" }, &file.to_string()]);
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: fcntl is async-signal-safe. The process has to find its end of the socket open.
    unsafe {
        c.pre_exec(move || match libc::fcntl(file, libc::F_SETFD, 0) {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        });
    }
    Ok((std::os::unix::process::CommandExt::process_group(&mut c, 0).spawn()?, ours))
}

/// Asks the process for a socket in the copy's network.
fn ask(mut link: &UnixStream, kind: u8, address: Ipv4Addr, port: u16) -> io::Result<OwnedFd> {
    let (a, p) = (address.octets(), port.to_be_bytes());
    link.write_all(&[kind, a[0], a[1], a[2], a[3], p[0], p[1]])?;
    take(link)
}

/// Sends the process into the network of the sandbox whose cgroup this is.
fn enters(link: &UnixStream, cgroup: &Path, over: &dyn Fn() -> bool) -> Result<(), String> {
    let wait = Some(Duration::from_secs(5));
    link.set_read_timeout(wait).and_then(|()| link.set_write_timeout(wait)).map_err(during("the socket"))?;
    let pid = super::join::first_process_unless(cgroup, over)?;
    let network = File::open(format!("/proc/{pid}/ns/net")).map_err(during("the box's network"))?;
    // SAFETY: asks an open namespace file for the user namespace that owns it. The answer is a new open file.
    let owner = unsafe { libc::ioctl(network.as_raw_fd(), 0xb701 as _) };
    if owner < 0 {
        return Err(format!("the owner of the box's network: {}", io::Error::last_os_error()));
    }
    // SAFETY: just opened by the kernel for this process, owned by nobody yet.
    let owner = unsafe { OwnedFd::from_raw_fd(owner) };
    let mut entered = [1u8];
    hand(link.as_raw_fd(), owner.as_raw_fd())
        .and_then(|()| hand(link.as_raw_fd(), network.as_raw_fd()))
        .and_then(|()| (&mut { link }).read_exact(&mut entered))
        .map_err(during("the box's network"))?;
    if entered != [0] {
        return Err("the box's network could not be entered".into());
    }
    Ok(())
}

/// Opens the ports below 1024 in the network of the sandbox whose cgroup this is.
pub fn opens_ports(mut agent: Child, link: UnixStream, cgroup: &Path, over: &dyn Fn() -> bool) -> Result<(), String> {
    let entered = enters(&link, cgroup, over);
    drop(link);
    let _ = agent.wait();
    entered
}

/// The names that have an address in one copy, and the sockets that listen for them.
pub struct Direct {
    link: UnixStream,
    agent: Child,
    /// Where the copy's programs ask for names.
    pub names: UdpSocket,
    given: BTreeMap<String, Ipv4Addr>,
    /// How many addresses of the range have been looked at.
    used: u32,
    /// Each socket that listens, with the host and the port its connections are for.
    pub open: Vec<(TcpListener, String, u16)>,
}

/// What a name is answered with.
enum Found {
    At(Ipv4Addr),
    /// The name is on the list, and something else than its address was asked for.
    NoAddress,
    NoSuchName,
}

impl Direct {
    /// Sends the process into the network of the sandbox whose cgroup this is, and opens what the list names
    /// without a question: the place where names are asked for, and every address that is written out on the list.
    pub fn enter(agent: Child, link: UnixStream, cgroup: &Path, allow: &Allow) -> Result<Direct, String> {
        enters(&link, cgroup, &|| false)?;
        let names = ask(&link, UDP, Ipv4Addr::LOCALHOST, 53).map_err(during("the place where names are asked for"))?;
        let names = UdpSocket::from(names);
        let _ = names.set_nonblocking(true);
        let mut direct = Direct { link, agent, names, given: BTreeMap::new(), used: 0, open: vec![] };
        direct.written_out(allow);
        Ok(direct)
    }

    /// Listens for what the list names and is not listened for yet: every address that is written out on it, and
    /// every port of a name that has its address already.
    pub fn written_out(&mut self, allow: &Allow) {
        for (address, ports) in allow.addresses() {
            self.more(address, &address.to_string(), ports);
        }
        let given: Vec<(String, Ipv4Addr)> = self.given.iter().map(|(name, address)| (name.clone(), *address)).collect();
        for (name, address) in given {
            self.more(address, &name, allow.ports(&name).unwrap_or_default());
        }
    }

    /// Listens for a host on those of these ports that are not listened on for it yet.
    fn more(&mut self, address: Ipv4Addr, host: &str, ports: Vec<u16>) {
        let new: Vec<u16> =
            ports.into_iter().filter(|port| !self.open.iter().any(|(_, h, p)| h == host && p == port)).collect();
        self.listen(address, host, &new);
    }

    /// Listens on an address of the copy's own for a host, on each of these ports.
    fn listen(&mut self, address: Ipv4Addr, host: &str, ports: &[u16]) {
        for port in ports {
            if let Ok(socket) = ask(&self.link, TCP, address, *port) {
                let listener = TcpListener::from(socket);
                let _ = listener.set_nonblocking(true);
                self.open.push((listener, host.to_string(), *port));
            }
        }
    }

    /// The address of a name: the copy's own for itself (the name it goes by is in its `/etc/hosts`), one of the range for a name on
    /// the list, and none for any other.
    fn find(&mut self, (name, wants): (&str, bool), allow: &Allow, refused: &mut dyn FnMut(&str)) -> Found {
        if name == "localhost" {
            return Found::At(Ipv4Addr::LOCALHOST);
        }
        if let Some(address) = self.given.get(name).copied() {
            self.more(address, name, allow.ports(name).unwrap_or_default());
            return Found::At(address);
        }
        if name.ends_with(".in-addr.arpa") || name.ends_with(".ip6.arpa") {
            return Found::NoSuchName;
        }
        let Some(ports) = allow.ports(name) else {
            refused(name);
            return Found::NoSuchName;
        };
        if !wants {
            return Found::NoAddress;
        }
        if self.given.len() >= MOST {
            refused(name);
            return Found::NoSuchName;
        }
        let address = loop {
            self.used += 1;
            let next = u32::from(RANGE.0) + self.used;
            if ![0, 255].contains(&(next & 255)) {
                break Ipv4Addr::from(next);
            }
        };
        self.listen(address, name, &ports);
        self.given.insert(name.to_string(), address);
        Found::At(address)
    }

    /// Answers the questions that have come in.
    pub fn answer(&mut self, allow: &Allow, refused: &mut dyn FnMut(&str)) {
        let mut question = [0u8; 512];
        while let Ok((n, from)) = self.names.recv_from(&mut question) {
            if let Some(said) = reply(&question[..n], |asked| self.find(asked, allow, refused)) {
                let _ = self.names.send_to(&said, from);
            }
        }
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        let _ = self.link.shutdown(std::net::Shutdown::Both);
        let _ = self.agent.wait();
    }
}

/// The answer to one question about a name, as the domain name system writes them.
fn reply(question: &[u8], mut find: impl FnMut((&str, bool)) -> Found) -> Option<Vec<u8>> {
    let number = |at: usize| Some(u16::from_be_bytes([*question.get(at)?, *question.get(at + 1)?]));
    let (flags, questions) = (number(2)?, number(4)?);
    if flags & 0x8000 != 0 {
        return None;
    }
    let (mut at, mut name) = (12, String::new());
    loop {
        let length = *question.get(at)? as usize;
        at += 1;
        if length == 0 {
            break;
        }
        let part = question.get(at..at + length).filter(|_| length < 64)?;
        if !name.is_empty() {
            name.push('.');
        }
        name.extend(part.iter().map(|b| b.to_ascii_lowercase() as char));
        at += length;
        if name.len() > 253 {
            return None;
        }
    }
    let (kind, class) = (number(at)?, number(at + 2)?);
    let mut said = question.get(..at + 4)?.to_vec();
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
    let (code, address) = match (flags >> 11 & 15, questions, plain) {
        (0, 1, true) => match (find((&name, (kind, class) == (1, 1))), kind, class) {
            (Found::At(address), 1, 1) => (0, Some(address)),
            (Found::At(_) | Found::NoAddress, _, _) => (0, None),
            (Found::NoSuchName, _, _) => (3, None),
        },
        (0, 1, false) => (3, None),
        _ => (4, None),
    };
    said[2..4].copy_from_slice(&(0x8400 | (flags & 0x0100) | 0x0080 | code).to_be_bytes());
    said[4..6].copy_from_slice(&1u16.to_be_bytes());
    said[6..8].copy_from_slice(&u16::from(address.is_some()).to_be_bytes());
    said[8..12].fill(0);
    if let Some(address) = address {
        said.extend([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
        said.extend(address.octets());
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A question as a program's resolver sends it.
    fn question(name: &str, kind: u16) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for part in name.split('.') {
            q.push(part.len() as u8);
            q.extend(part.bytes());
        }
        q.push(0);
        q.extend(kind.to_be_bytes());
        q.extend([0, 1]);
        q
    }

    #[test]
    fn a_name_on_the_list_gets_an_address_and_any_other_none() {
        let known = |(name, _): (&str, bool)| {
            if name == "api.example.com" { Found::At(Ipv4Addr::new(198, 18, 0, 1)) } else { Found::NoSuchName }
        };
        let asked = question("API.example.com", 1);
        let said = reply(&asked, known).unwrap();
        assert_eq!(said[..12], [0x12, 0x34, 0x85, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
        assert_eq!(said[12..asked.len()], asked[12..]);
        assert_eq!(said[asked.len()..], [0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 18, 0, 1]);
        let said = reply(&question("api.example.com", 28), known).unwrap();
        assert_eq!((said[3] & 15, said[7], said.len()), (0, 0, question("api.example.com", 28).len()));
        let said = reply(&question("other.example.com", 1), known).unwrap();
        assert_eq!((said[3] & 15, said[7]), (3, 0));
    }

    #[test]
    fn what_is_not_a_question_about_a_name_gets_no_address() {
        let any = |_: (&str, bool)| Found::At(Ipv4Addr::LOCALHOST);
        assert!(reply(&question("a.example", 1)[..14], any).is_none());
        let mut answer = question("a.example", 1);
        answer[2] |= 0x80;
        assert!(reply(&answer, any).is_none());
        let mut pointing = question("a.example", 1);
        pointing[12] = 0xc0;
        assert!(reply(&pointing, any).is_none());
        let mut status = question("a.example", 1);
        status[2] = 0x10;
        assert_eq!(reply(&status, any).unwrap()[3] & 15, 4);
        let odd = reply(&question("a b.example", 1), any).unwrap();
        assert_eq!((odd[3] & 15, odd[7]), (3, 0));
    }
}

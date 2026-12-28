//! The way out for a program that knows nothing of a proxy. A name on a copy's list is answered, in the copy, with an
//! address of the copy's own, out of a range that leads nowhere. This side listens on that address, on the ports the
//! list gives the name, and passes each connection on to the real host. So `ssh`, a database client or any other
//! program reaches what is on the list by its name, and nothing else: the copy still has no route out.
//!
//! Two things in the copy's network need rights that neither the copy's programs nor an ordinary process out here
//! have: calling a range of addresses the copy's own, and listening below port 1024. A small process of this program
//! enters the user namespace that owns the copy's network, where it has those rights, and makes the sockets it is asked
//! for. It never reads anything the copy sends.

use super::during;
use super::proxy::{Allow, hand, take};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// 198.18.0.0/15 is set aside for testing networks and is routed nowhere. In a copy it is the copy's own.
const RANGE: (Ipv4Addr, u8) = (Ipv4Addr::new(198, 18, 0, 0), 15);

/// No more names than this get an address in one copy: each holds a listener for every port it has.
const MOST: usize = 128;

const TCP: u8 = 0;
const UDP: u8 = 1;

/// Calls a range of addresses this network's own, on its loopback: a socket can then listen on any of them.
fn local(address: Ipv4Addr, bits: u8) -> io::Result<()> {
    let mut ask = vec![];
    // The header: length, "a new route", "answer me, make it, and only if it is not there", a number, nobody.
    ask.extend(44u32.to_ne_bytes());
    ask.extend((libc::RTM_NEWROUTE).to_ne_bytes());
    ask.extend(((libc::NLM_F_REQUEST | libc::NLM_F_ACK | libc::NLM_F_CREATE | libc::NLM_F_EXCL) as u16).to_ne_bytes());
    ask.extend(1u32.to_ne_bytes());
    ask.extend(0u32.to_ne_bytes());
    // The route: IPv4, so many bits, the table of this machine's own addresses, set by hand, this host only, local.
    ask.extend([
        libc::AF_INET as u8,
        bits,
        0,
        0,
        libc::RT_TABLE_LOCAL,
        libc::RTPROT_BOOT,
        libc::RT_SCOPE_HOST,
        libc::RTN_LOCAL,
    ]);
    ask.extend(0u32.to_ne_bytes());
    // Where to, and through which interface: the loopback is the first one in a network of its own.
    ask.extend(8u16.to_ne_bytes());
    ask.extend(libc::RTA_DST.to_ne_bytes());
    ask.extend(address.octets());
    ask.extend(8u16.to_ne_bytes());
    ask.extend(libc::RTA_OIF.to_ne_bytes());
    ask.extend(1u32.to_ne_bytes());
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
    // The answer is a header and then a number: 0, or what went wrong, with a minus in front.
    match i32::from_ne_bytes([said[16], said[17], said[18], said[19]]) {
        0 => Ok(()),
        error if -error == libc::EEXIST => Ok(()),
        error => Err(io::Error::from_raw_os_error(-error)),
    }
}

/// `inside --agent FILE`: the process that makes sockets in a copy's network. It is given the user
/// namespace that owns that network, and the network, and then one request after the other: a kind, an address and a
/// port, answered with the socket or with a byte that says no. It ends when the other end closes.
pub fn agent(link: RawFd) -> i32 {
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
        local(RANGE.0, RANGE.1)
    };
    let entered = enter(&link);
    if link.write_all(&[u8::from(entered.is_err())]).is_err() || entered.is_err() {
        return 1;
    }
    let mut ask = [0u8; 7];
    while link.read_exact(&mut ask).is_ok() {
        let (address, port) = (Ipv4Addr::new(ask[1], ask[2], ask[3], ask[4]), u16::from_be_bytes([ask[5], ask[6]]));
        // An address that was written out on the list is made the copy's own first. One of the range is already.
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
pub fn start(exe: &Path) -> io::Result<(Child, UnixStream)> {
    let (ours, theirs) = UnixStream::pair()?;
    let file = theirs.as_raw_fd();
    let mut c = Command::new(exe);
    c.args(["inside", "--agent", &file.to_string()]).stdin(Stdio::null());
    // SAFETY: fcntl is async-signal-safe. The process has to find its end of the socket open.
    unsafe {
        c.pre_exec(move || match libc::fcntl(file, libc::F_SETFD, 0) {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        });
    }
    Ok((c.spawn()?, ours))
}

/// Asks the process for a socket in the copy's network.
fn ask(mut link: &UnixStream, kind: u8, address: Ipv4Addr, port: u16) -> io::Result<OwnedFd> {
    let (a, p) = (address.octets(), port.to_be_bytes());
    link.write_all(&[kind, a[0], a[1], a[2], a[3], p[0], p[1]])?;
    take(link)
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
    this_machine: String,
}

/// What a name is answered with.
enum Found {
    At(Ipv4Addr),
    NoSuchName,
}

impl Direct {
    /// Sends the process into the network of the sandbox whose cgroup this is, and opens what the list names without
    /// a question: the place where names are asked for, and every address that is written out on the list.
    pub fn enter(agent: Child, link: UnixStream, cgroup: &Path, allow: &Allow) -> Result<Direct, String> {
        let wait = Some(Duration::from_secs(5));
        link.set_read_timeout(wait).and_then(|()| link.set_write_timeout(wait)).map_err(during("the socket"))?;
        let pid = super::join::command_process(cgroup)?;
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
            .and_then(|()| (&link).read_exact(&mut entered))
            .map_err(during("the box's network"))?;
        if entered != [0] {
            return Err("the box's network could not be entered".into());
        }
        let mut name = [0u8; 256];
        // SAFETY: a buffer of this function's own, with its length.
        let named = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } == 0;
        let this_machine = String::from_utf8_lossy(name.split(|b| *b == 0).next().unwrap_or_default()).to_ascii_lowercase();
        let names = ask(&link, UDP, Ipv4Addr::LOCALHOST, 53).map_err(during("the place where names are asked for"))?;
        let names = UdpSocket::from(names);
        let _ = names.set_nonblocking(true);
        let this_machine = if named { this_machine } else { String::new() };
        let mut direct = Direct { link, agent, names, given: BTreeMap::new(), used: 0, open: vec![], this_machine };
        direct.written_out(allow);
        Ok(direct)
    }

    /// Listens for what the list names and is not listened for yet: every address that is written out on it, and
    /// every port of a name that has its address already. A list grows where a box may ask.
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

    /// Listens on an address of the copy's own for a host, on each of these ports. A port that something in the copy
    /// holds already is left to it.
    fn listen(&mut self, address: Ipv4Addr, host: &str, ports: &[u16]) {
        for port in ports {
            if let Ok(socket) = ask(&self.link, TCP, address, *port) {
                let listener = TcpListener::from(socket);
                let _ = listener.set_nonblocking(true);
                self.open.push((listener, host.to_string(), *port));
            }
        }
    }

    /// The address of a name: the copy's own for itself and for this machine's name, one of the range for a name on
    /// the list, and none for any other. `refused` is told of a name that is not on the list.
    fn find(&mut self, name: &str, allow: &Allow, refused: &mut dyn FnMut(&str)) -> Found {
        if name == "localhost" || (!name.is_empty() && name == self.this_machine) {
            return Found::At(Ipv4Addr::LOCALHOST);
        }
        if let Some(address) = self.given.get(name).copied() {
            // It may have been given another port since it got its address.
            self.more(address, name, allow.ports(name).unwrap_or_default());
            return Found::At(address);
        }
        let Some(ports) = allow.ports(name) else {
            // Questions about addresses, which programs ask about their own, are not a host asked for.
            if !name.ends_with(".arpa") {
                refused(name);
            }
            return Found::NoSuchName;
        };
        if self.given.len() >= MOST {
            return Found::NoSuchName;
        }
        // The next address of the range, past those that end in 0 or 255.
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

    /// Answers the questions that have come in. One that can't be read gets no answer.
    pub fn answer(&mut self, allow: &Allow, refused: &mut dyn FnMut(&str)) {
        let mut question = [0u8; 512];
        while let Ok((n, from)) = self.names.recv_from(&mut question) {
            if let Some(said) = reply(&question[..n], |name| self.find(name, allow, refused)) {
                let _ = self.names.send_to(&said, from);
            }
        }
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        // With its end of the socket closed, the process ends.
        let _ = self.link.shutdown(std::net::Shutdown::Both);
        let _ = self.agent.wait();
    }
}

/// The answer to one question about a name, as the domain name system writes them. A question for an address gets
/// the one `find` gives, or "no such name". A question for anything else about a name that is there gets an empty
/// answer, which sends a program that asked for an IPv6 address back to ask for the other kind.
fn reply(question: &[u8], mut find: impl FnMut(&str) -> Found) -> Option<Vec<u8>> {
    let number = |at: usize| Some(u16::from_be_bytes([*question.get(at)?, *question.get(at + 1)?]));
    let (flags, questions) = (number(2)?, number(4)?);
    // An answer is not a question.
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
        // A name in a question is written out: a length of 64 or more would point somewhere else.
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
    // 4: not done here. 3: no such name. 0 with nothing after it: the name is there and has none of what was asked.
    let (code, address) = match (flags >> 11 & 15, questions, plain) {
        (0, 1, true) => match (find(&name), kind, class) {
            (Found::At(address), 1, 1) => (0, Some(address)),
            (Found::At(_), _, _) => (0, None),
            (Found::NoSuchName, _, _) => (3, None),
        },
        (0, 1, false) => (3, None),
        _ => (4, None),
    };
    // An answer, from the one who knows, to a question that asked for the whole way to be gone, which it was.
    said[2..4].copy_from_slice(&(0x8400 | (flags & 0x0100) | 0x0080 | code).to_be_bytes());
    said[4..6].copy_from_slice(&1u16.to_be_bytes());
    said[6..8].copy_from_slice(&u16::from(address.is_some()).to_be_bytes());
    said[8..12].fill(0);
    if let Some(address) = address {
        // The name as in the question, an address, of the internet, good for a minute, four bytes long.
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
        let known =
            |name: &str| if name == "api.example.com" { Found::At(Ipv4Addr::new(198, 18, 0, 1)) } else { Found::NoSuchName };
        let asked = question("API.example.com", 1);
        let said = reply(&asked, known).unwrap();
        // The same number, "an answer, no error", one question, one answer, and the question as it was asked.
        assert_eq!(said[..12], [0x12, 0x34, 0x85, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]);
        assert_eq!(said[12..asked.len()], asked[12..]);
        assert_eq!(said[asked.len()..], [0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 18, 0, 1]);
        // Asked for an IPv6 address: the name is there and has none, so the program asks for the other kind.
        let said = reply(&question("api.example.com", 28), known).unwrap();
        assert_eq!((said[3] & 15, said[7], said.len()), (0, 0, question("api.example.com", 28).len()));
        // A name that is not on the list: no such name.
        let said = reply(&question("other.example.com", 1), known).unwrap();
        assert_eq!((said[3] & 15, said[7]), (3, 0));
    }

    #[test]
    fn what_is_not_a_question_about_a_name_gets_no_address() {
        let any = |_: &str| Found::At(Ipv4Addr::LOCALHOST);
        // Cut short, an answer, and a name that points somewhere else in the message.
        assert!(reply(&question("a.example", 1)[..14], any).is_none());
        let mut answer = question("a.example", 1);
        answer[2] |= 0x80;
        assert!(reply(&answer, any).is_none());
        let mut pointing = question("a.example", 1);
        pointing[12] = 0xc0;
        assert!(reply(&pointing, any).is_none());
        // Another kind of request, and a name with something in it that no name has: answered, with no address.
        let mut status = question("a.example", 1);
        status[2] = 0x10;
        assert_eq!(reply(&status, any).unwrap()[3] & 15, 4);
        let odd = reply(&question("a b.example", 1), any).unwrap();
        assert_eq!((odd[3] & 15, odd[7]), (3, 0));
    }
}

//! The network of a box with a kernel of its own. What listens in the sandbox around its machine, which is the gate, is
//! listened for in the machine too, and each connection is passed on out here, where the gate says what becomes of it.

use super::talk::{Kind, hear, number, say};
use super::{HERE, TALK, guest};
use crate::sandbox::{ASK, direct};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The ports of the line between the two: what listens out here with the questions for names, a connection to one of those,
/// and one to the socket for what a box asks for. The last is the guest's, for a connection to a port in the machine.
const LISTENS: u32 = 3;
const CONNECTS: u32 = 4;
const ASKS: u32 = 5;
pub const INTO: u32 = 6;

/// How many connections, and how many questions for names, are passed on at one time.
const AT_ONCE: usize = 128;
const QUESTIONS_AT_ONCE: usize = 64;

/// How often it is looked whether something else listens by now, since a box may be given more while it runs.
const LOOKS_AGAIN: Duration = Duration::from_millis(500);

const NAMES: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 53);

/// One end of a connection, of whatever kind, that is read and written by several and can be ended one way.
trait End: Read + Write + Send + 'static {
    fn another(&self) -> io::Result<Self>
    where
        Self: Sized;
    fn has_said_all(&self);
}

impl End for TcpStream {
    fn another(&self) -> io::Result<TcpStream> {
        self.try_clone()
    }
    fn has_said_all(&self) {
        let _ = self.shutdown(Shutdown::Write);
    }
}

impl End for UnixStream {
    fn another(&self) -> io::Result<UnixStream> {
        self.try_clone()
    }
    fn has_said_all(&self) {
        let _ = self.shutdown(Shutdown::Write);
    }
}

impl End for File {
    fn another(&self) -> io::Result<File> {
        self.try_clone()
    }
    fn has_said_all(&self) {
        // SAFETY: a call on an open file, which here is a socket of the line.
        unsafe { libc::shutdown(self.as_raw_fd(), libc::SHUT_WR) };
    }
}

/// Passes on what each of two ends says to the other, until both have said all.
fn joins(one: impl End, other: impl End) {
    let (Ok(from_one), Ok(from_other)) = (one.another(), other.another()) else { return };
    let back = std::thread::Builder::new().stack_size(128 << 10).spawn(move || passes(from_other, one));
    if let Ok(back) = back {
        passes(from_one, other);
        let _ = back.join();
    }
}

fn passes(mut from: impl End, mut to: impl End) {
    let _ = io::copy(&mut from, &mut to);
    to.has_said_all();
}

/// What comes to a listener, one after the other. Where none can be taken just now, it is tried again a little later.
fn comes<T>(mut takes: impl FnMut() -> io::Result<T>) -> impl Iterator<Item = T> {
    std::iter::repeat_with(move || takes().map_err(|_| std::thread::sleep(Duration::from_millis(5)))).flatten()
}

/// Does something in a thread of its own, once fewer than `most` are at it.
fn apart(busy: &Arc<AtomicUsize>, most: usize, one: impl FnOnce() + Send + 'static) {
    while busy.fetch_add(1, Ordering::Relaxed) >= most {
        busy.fetch_sub(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(5));
    }
    let done = busy.clone();
    let begun = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
        one();
        done.fetch_sub(1, Ordering::Relaxed);
    });
    if begun.is_err() {
        busy.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The sockets at which the guest reaches this side, made before its machine starts.
pub struct Outside {
    listens: UnixListener,
    connects: UnixListener,
    asks: Option<UnixListener>,
}

impl Outside {
    pub fn ready(asks: bool) -> io::Result<Outside> {
        let at = |port: u32| UnixListener::bind(format!("{TALK}_{port}"));
        Ok(Outside { listens: at(LISTENS)?, connects: at(CONNECTS)?, asks: if asks { Some(at(ASKS)?) } else { None } })
    }

    /// Serves the guest for as long as the sandbox is there. It is for a process of its own.
    pub fn serves(self) {
        super::takes_all_files();
        let busy = Arc::new(AtomicUsize::new(0));
        if let Some(asks) = self.asks {
            let busy = busy.clone();
            std::thread::spawn(move || {
                for (one, _) in comes(|| asks.accept()) {
                    apart(&busy, AT_ONCE, move || _ = UnixStream::connect(ASK).map(|there| joins(one, there)));
                }
            });
        }
        let (connects, for_these) = (self.connects, busy.clone());
        std::thread::spawn(move || {
            for (one, _) in comes(|| connects.accept()) {
                apart(&for_these, AT_ONCE, move || connects_here(one));
            }
        });
        for (one, _) in comes(|| self.listens.accept()) {
            says_what_listens(one);
        }
    }
}

/// Connects a guest's program to what it named, which can be nothing but what is in the sandbox around the machine.
fn connects_here(mut one: UnixStream) {
    let mut to = [0u8; 6];
    if one.read_exact(&mut to).is_err() {
        return;
    }
    if let Ok(there) = TcpStream::connect_timeout(&SocketAddr::V4(place(&to)), Duration::from_secs(5)) {
        let _ = there.set_nodelay(true);
        joins(one, there);
    }
}

fn place(bytes: &[u8; 6]) -> SocketAddrV4 {
    let [a, b, c, d, high, low] = *bytes;
    SocketAddrV4::new(Ipv4Addr::new(a, b, c, d), u16::from_be_bytes([high, low]))
}

fn as_bytes(at: &SocketAddrV4) -> [u8; 6] {
    let ([a, b, c, d], [high, low]) = (at.ip().octets(), at.port().to_be_bytes());
    [a, b, c, d, high, low]
}

/// What listens in this network, by the kernel's own list.
fn listening() -> Vec<SocketAddrV4> {
    let mut all = in_the_list(&fs::read_to_string("/proc/net/tcp").unwrap_or_default());
    all.sort();
    all.dedup();
    all
}

fn in_the_list(text: &str) -> Vec<SocketAddrV4> {
    const LISTENING: &str = "0A";
    let at = |line: &str| {
        let mut words = line.split_whitespace().skip(1);
        let (here, state) = (words.next()?, words.nth(1)?);
        let (address, port) = here.split_once(':')?;
        let address = u32::from_str_radix(address, 16).ok()?;
        let port = u16::from_str_radix(port, 16).ok()?;
        (state == LISTENING).then(|| SocketAddrV4::new(Ipv4Addr::from(address.to_ne_bytes()), port))
    };
    text.lines().skip(1).filter_map(at).collect()
}

/// Tells the guest what listens here, at once and whenever that has changed, and answers its questions for names, each after
/// it was told what listens for the answer.
fn says_what_listens(line: UnixStream) {
    let Ok(out) = line.try_clone() else { return };
    let said = Arc::new(Mutex::new((out, vec![])));
    let tells = |said: &Mutex<(UnixStream, Vec<SocketAddrV4>)>, answer: Option<&[u8]>, always: bool| {
        let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
        let now = listening();
        if always || now != said.1 {
            let bytes: Vec<u8> = now.iter().flat_map(as_bytes).collect();
            say(&mut said.0, Kind::Listens, &bytes)?;
            said.1 = now;
        }
        answer.map_or(Ok(()), |answer| say(&mut said.0, Kind::Answer, answer))
    };
    if tells(&said, None, true).is_err() {
        return;
    }
    let again = said.clone();
    std::thread::spawn(move || {
        while tells(&again, None, false).is_ok() {
            std::thread::sleep(LOOKS_AGAIN);
        }
    });
    let (busy, mut line) = (Arc::new(AtomicUsize::new(0)), line);
    while let Some((kind, question)) = hear(&mut line) {
        if kind == Kind::Now && tells(&said, None, false).is_ok() {
            let _ = say(&mut said.lock().unwrap_or_else(|e| e.into_inner()).0, Kind::Now, &[]);
            continue;
        }
        if kind != Kind::Question {
            return;
        }
        let said = said.clone();
        apart(&busy, QUESTIONS_AT_ONCE, move || {
            if let Some(answer) = asks_for_a_name(&question) {
                let _ = tells(&said, Some(&answer), false);
            }
        });
    }
}

/// Puts a question to who answers for names here: the number by which the guest knows it, and what was asked.
fn asks_for_a_name(question: &[u8]) -> Option<Vec<u8>> {
    let (known_by, asked) = question.split_at_checked(4)?;
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    socket.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    socket.connect(NAMES).ok()?;
    socket.send(asked).ok()?;
    let mut answer = [0u8; 1500];
    let n = socket.recv(&mut answer).ok()?;
    Some([known_by, &answer[..n]].concat())
}

/// The guest's side: listens for what listens outside, where there is a gate, before any command begins.
pub fn mirrors() -> io::Result<()> {
    guest::takes(INTO, |line| into_the_machine(File::from(line)))?;
    let Ok(line) = guest::connects(LISTENS) else { return Ok(()) };
    let (mut line, busy) = (File::from(line), Arc::new(AtomicUsize::new(0)));
    let mut open = HashMap::new();
    if let Some((Kind::Listens, first)) = hear(&mut line) {
        opens(&first, &mut open, &busy);
    }
    let names = Arc::new(UdpSocket::bind(NAMES)?);
    let asked: Arc<Mutex<HashMap<u32, SocketAddr>>> = Arc::default();
    let to = Arc::new(Mutex::new(line.try_clone()?));
    let known = Arc::new((Mutex::new(0u64), Condvar::new()));
    if let Ok(asks) = guest::connects(ASKS) {
        drop(asks);
        asks_outside(to.clone(), known.clone())?;
    }
    let (from, by) = (names.clone(), asked.clone());
    std::thread::spawn(move || {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut question = [0u8; 1500];
        while let Ok((n, who)) = from.recv_from(&mut question) {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let mut by = by.lock().unwrap_or_else(|e| e.into_inner());
            by.retain(|old, _| number.wrapping_sub(*old) < 4096);
            by.insert(number, who);
            drop(by);
            let whole = [&number.to_le_bytes()[..], &question[..n]].concat();
            if say(&mut *to.lock().unwrap_or_else(|e| e.into_inner()), Kind::Question, &whole).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || {
        while let Some((kind, bytes)) = hear(&mut line) {
            match kind {
                Kind::Listens => opens(&bytes, &mut open, &busy),
                Kind::Now => {
                    *known.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                    known.1.notify_all();
                }
                Kind::Answer => {
                    let Some((known_by, answer)) = bytes.split_at_checked(4) else { continue };
                    let who = number(known_by).and_then(|n| asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&n));
                    _ = who.map(|who| names.send_to(answer, who));
                }
                _ => return,
            }
        }
    });
    Ok(())
}

/// Listens in the machine for each of these that is not listened for yet.
fn opens(all: &[u8], open: &mut HashMap<SocketAddrV4, ()>, busy: &Arc<AtomicUsize>) {
    for bytes in all.as_chunks::<6>().0 {
        let at = place(bytes);
        if open.contains_key(&at) || !at.ip().is_loopback() && direct::local(*at.ip(), 32).is_err() {
            continue;
        }
        let Ok(listener) = TcpListener::bind(at) else { continue };
        open.insert(at, ());
        let (busy, to) = (busy.clone(), *bytes);
        std::thread::spawn(move || {
            for (one, _) in comes(|| listener.accept()) {
                apart(&busy, AT_ONCE, move || {
                    let there = guest::connects(CONNECTS).map(File::from);
                    let there = there.and_then(|mut there| there.write_all(&to).map(|()| there));
                    let _ = one.set_nodelay(true);
                    _ = there.map(|there| joins(one, there));
                });
            }
        });
    }
}

/// Puts the socket by which a command asks for something where it is looked for, and passes it on. An answer is given once what
/// it opened is open in here: `line` is asked for that, and `known` counts how often it was done.
fn asks_outside(line: Arc<Mutex<File>>, known: Arc<(Mutex<u64>, Condvar)>) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = Path::new(ASK).parent().unwrap_or(Path::new("/"));
    guest::mounts("tmpfs", &folder.to_string_lossy(), "mode=0755").map_err(io::Error::other)?;
    let listener = UnixListener::bind(ASK)?;
    fs::set_permissions(ASK, fs::Permissions::from_mode(0o666))?;
    let busy = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for (one, _) in comes(|| listener.accept()) {
            let (line, known) = (line.clone(), known.clone());
            apart(&busy, AT_ONCE, move || _ = asks_and_waits(one, &line, &known));
        }
    });
    Ok(())
}

/// Hands a question on and its answer back. Whoever goes away meanwhile has the other side hear of it.
fn asks_and_waits(mut asker: UnixStream, line: &Mutex<File>, known: &(Mutex<u64>, Condvar)) -> io::Result<()> {
    let there = File::from(guest::connects(ASKS)?);
    let mut question = vec![];
    asker.another()?.take(64 << 10).read_to_end(&mut question)?;
    there.another()?.write_all(&question)?;
    there.has_said_all();
    let (gone, end) = (asker.another()?, there.another()?);
    std::thread::spawn(move || {
        let mut left = libc::pollfd { fd: gone.as_raw_fd(), events: 0, revents: 0 };
        // SAFETY: one entry, as said, and then a call on an open socket. It waits for the asker to go or to be let go.
        unsafe {
            libc::poll(&raw mut left, 1, -1);
            libc::shutdown(end.as_raw_fd(), libc::SHUT_RDWR);
        }
    });
    let mut answer = vec![];
    there.another()?.read_to_end(&mut answer)?;
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let before = *known.0.lock().unwrap_or_else(|e| e.into_inner());
    say(&mut *line.lock().unwrap_or_else(|e| e.into_inner()), Kind::Now, &[])?;
    let now = known.0.lock().unwrap_or_else(|e| e.into_inner());
    drop(known.1.wait_timeout_while(now, Duration::from_secs(2), |now| *now == before));
    drop(_one);
    asker.write_all(&answer)?;
    asker.shutdown(Shutdown::Both)
}

/// A connection from outside to a port in the machine.
fn into_the_machine(mut line: File) {
    let mut port = [0u8; 2];
    if line.read_exact(&mut port).is_err() {
        return;
    }
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, u16::from_be_bytes(port)));
    if let Ok(there) = TcpStream::connect_timeout(&at, Duration::from_secs(5)) {
        joins(line, there);
    }
}

/// Passes a connection on to a port in the machine of the sandbox in which this process runs, from outside of it.
pub fn into(process: u32, client: TcpStream, port: u16) {
    let talk = format!("/proc/{process}/root{HERE}/talk");
    let there = super::reaches(Path::new(&talk), INTO, None);
    if let Ok(there) = there.and_then(|mut there| there.write_all(&port.to_be_bytes()).map(|()| there)) {
        joins(client, there);
    }
}

/// A file that a system call has just opened, or why it did not.
pub fn opened(file: libc::c_int) -> io::Result<OwnedFd> {
    // SAFETY: a file that the kernel has just opened for this process, owned by nobody yet.
    if file >= 0 { Ok(unsafe { OwnedFd::from_raw_fd(file) }) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_listens_is_read_from_the_kernels_list() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid\n\
                    0: 0100007F:0C38 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 1 1\n\
                    1: 010012C6:01BB 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 2 1\n\
                    2: 0100007F:0C38 0100007F:D2F0 01 00000000:00000000 00:00000000 00000000  1000        0 3 1\n";
        let at = |a, b, c, d, port| SocketAddrV4::new(Ipv4Addr::new(a, b, c, d), port);
        assert_eq!(in_the_list(text), [at(127, 0, 0, 1, 3128), at(198, 18, 0, 1, 443)]);
        assert_eq!(place(&as_bytes(&at(198, 18, 0, 1, 443))), at(198, 18, 0, 1, 443));
    }
}

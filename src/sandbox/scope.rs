//! A cgroup of this process's own, asked of the user's systemd over its socket: what `systemd-run --user --scope` does,
//! without another program and without starting this one again.

use super::during;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long systemd has for an answer, and for moving this process once it has said yes.
const PATIENCE: Duration = Duration::from_secs(5);

/// No longer answer than this is read: what systemd says to this one question is a hundred bytes or so.
const MOST: usize = 64 << 10;

/// A message of the protocol as it is written: each value begins at a multiple of its own size.
#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn even(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    fn number(&mut self, n: u32) {
        self.even(4);
        self.0.extend(n.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
    }

    /// The word that says of what kind the next value is.
    fn kind(&mut self, kind: &str) {
        self.0.push(kind.len() as u8);
        self.0.extend(kind.as_bytes());
        self.0.push(0);
    }

    /// A list, whose length in bytes stands before it and is counted from where its first entry begins.
    fn list(&mut self, each: usize, fill: impl FnOnce(&mut Message)) {
        self.number(0);
        let length = self.0.len() - 4;
        self.even(each);
        let from = self.0.len();
        fill(self);
        let bytes = (self.0.len() - from) as u32;
        self.0[length..length + 4].copy_from_slice(&bytes.to_le_bytes());
    }
}

/// The question: a scope by this name that holds this process and that the process may divide up.
fn asks(scope: &str, pid: u32) -> Vec<u8> {
    let mut body = Message::default();
    body.text(scope);
    body.text("fail");
    body.list(8, |all| {
        all.even(8);
        all.text("Description");
        all.kind("s");
        all.text("a box of cardboard's");
        all.even(8);
        all.text("Delegate");
        all.kind("b");
        all.number(1);
        all.even(8);
        all.text("PIDs");
        all.kind("au");
        all.list(4, |pids| pids.number(pid));
    });
    body.list(8, |_| {});
    let mut whole = Message(vec![b'l', 1, 0, 1]);
    whole.number(body.0.len() as u32);
    whole.number(1);
    whole.list(8, |fields| {
        for (field, kind, value) in [
            (1, "o", "/org/freedesktop/systemd1"),
            (2, "s", "org.freedesktop.systemd1.Manager"),
            (3, "s", "StartTransientUnit"),
            (6, "s", "org.freedesktop.systemd1"),
        ] {
            fields.even(8);
            fields.0.push(field);
            fields.kind(kind);
            fields.text(value);
        }
        fields.even(8);
        fields.0.push(8);
        fields.kind("g");
        fields.kind("ssa(sv)a(sa(sv))");
    });
    whole.even(8);
    whole.0.extend(body.0);
    whole.0
}

/// Reads one message: what it is, by the protocol's number for it, and its body.
fn message(from: &mut impl Read) -> Result<(u8, Vec<u8>), String> {
    let mut head = [0u8; 16];
    from.read_exact(&mut head).map_err(during("its answer"))?;
    let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize;
    let (body, fields) = (number(4), number(12));
    if head[0] != b'l' || body > MOST || fields > MOST {
        return Err("its answer can't be read".into());
    }
    let mut rest = vec![0u8; fields.next_multiple_of(8) + body];
    from.read_exact(&mut rest).map_err(during("its answer"))?;
    Ok((head[1], rest.split_off(fields.next_multiple_of(8))))
}

/// The text a body begins with.
fn first_text(body: &[u8]) -> String {
    let length = body.first_chunk::<4>().map_or(0, |length| u32::from_le_bytes(*length) as usize);
    String::from_utf8_lossy(body.get(4..).and_then(|text| text.get(..length)).unwrap_or_default()).into_owned()
}

/// Where the user's systemd is asked, where it runs.
fn socket() -> Option<PathBuf> {
    // SAFETY: getuid can't fail.
    let usual = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
    let named = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
    named.into_iter().chain([usual]).map(|dir| dir.join("systemd/private")).find(|socket| socket.exists())
}

/// Whether there is a systemd of this user's to ask.
pub fn there() -> bool {
    socket().is_some()
}

/// Moves this process into a scope of its own, which it may divide up, and comes back when it is there.
pub fn enter() -> Result<(), String> {
    let socket = socket().ok_or("this user has no systemd session")?;
    let mut systemd = UnixStream::connect(&socket).map_err(during(socket.display()))?;
    systemd
        .set_read_timeout(Some(PATIENCE))
        .and_then(|()| systemd.set_write_timeout(Some(PATIENCE)))
        .map_err(during("it"))?;
    // SAFETY: getuid can't fail.
    let user: String = unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
    systemd.write_all(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes()).map_err(during("it"))?;
    let mut said = vec![];
    while !said.ends_with(b"\r\n") && said.len() < 512 {
        let mut one = [0u8; 1];
        systemd.read_exact(&mut one).map_err(during("its answer"))?;
        said.push(one[0]);
    }
    if !said.starts_with(b"OK ") {
        return Err(format!("it does not take this user: {}", String::from_utf8_lossy(&said).trim()));
    }
    let pid = std::process::id();
    let began = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let scope = format!("cardboard-{pid}-{:x}.scope", began.as_nanos());
    let mut question = b"BEGIN\r\n".to_vec();
    question.extend(asks(&scope, pid));
    systemd.write_all(&question).map_err(during("it"))?;
    loop {
        match message(&mut systemd)? {
            (2, _) => break,
            (3, why) => return Err(format!("it says: {}", first_text(&why))),
            _ => {}
        }
    }
    let until = Instant::now() + PATIENCE;
    let there = |own: String| own.lines().any(|line| line.starts_with("0::") && line.ends_with(&format!("/{scope}")));
    while !std::fs::read_to_string("/proc/self/cgroup").is_ok_and(there) {
        if Instant::now() > until {
            return Err("it said yes, and this process is not in its scope".into());
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_written_as_the_protocol_has_it() {
        let whole = asks("a.scope", 7);
        assert_eq!(whole[..4], [b'l', 1, 0, 1]);
        let number = |at: usize| u32::from_le_bytes(whole[at..at + 4].try_into().unwrap()) as usize;
        let from = (16 + number(12)).next_multiple_of(8);
        assert_eq!(from + number(4), whole.len());
        let body = &whole[from..];
        assert_eq!(first_text(body), "a.scope");
        let at = body.windows(4).position(|w| w == b"PIDs").unwrap();
        assert_eq!(body[at + 4..at + 9], [0, 2, b'a', b'u', 0], "the end of the name, and the kind");
        let list = (at + 9).next_multiple_of(4);
        assert_eq!(body[list..list + 8], [4, 0, 0, 0, 7, 0, 0, 0]);
        assert_eq!(body[body.len() - 4..], [0; 4]);
    }

    #[test]
    fn an_answer_is_read_whole_or_not_at_all() {
        let mut answer = Message(vec![b'l', 3, 1, 1]);
        answer.number(9);
        answer.number(2);
        answer.number(5);
        answer.0.extend([1, 2, 3, 4, 5, 0, 0, 0]);
        answer.0.extend([4, 0, 0, 0, b'w', b'h', b'y', b'?', 0]);
        let (kind, body) = message(&mut &answer.0[..]).unwrap();
        assert_eq!((kind, first_text(&body).as_str()), (3, "why?"));
        assert!(message(&mut &answer.0[..answer.0.len() - 1]).is_err());
        answer.0[7] = 0xff;
        assert!(message(&mut &answer.0[..]).is_err_and(|why| why.contains("can't be read")));
        assert_eq!((first_text(&[]), first_text(&[9, 0, 0, 0, b'a'])), (String::new(), String::new()));
    }
}

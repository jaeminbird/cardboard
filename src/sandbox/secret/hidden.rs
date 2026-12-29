//! A test: requests made at random, read by the reader here and then as sixteen kinds of lenient server read them. No
//! server may see a request that was not read here, since that one was held against no rule.

use super::*;

/// How a server reads where the protocol's own text is not kept to.
#[derive(Debug, Clone, Copy)]
struct Server {
    /// A line ends at a line feed, with or without a carriage return before it.
    bare_line_feeds: bool,
    /// Every sign that moves a printer is a space, and not the space and the tab alone.
    any_space: bool,
    /// After a piece of a body it goes on at the next line, and not two bytes on.
    next_line_after_a_piece: bool,
    /// A body in pieces is one in HTTP/1.0 too.
    pieces_in_the_old_version: bool,
}

struct Reading<'a> {
    server: Server,
    text: &'a [u8],
    at: usize,
}

impl<'a> Reading<'a> {
    fn line(&mut self) -> Option<&'a [u8]> {
        let rest = &self.text[self.at..];
        let feed = |rest: &[u8]| rest.iter().position(|b| *b == b'\n');
        let both = |rest: &[u8]| rest.windows(2).position(|w| w == b"\r\n").map(|at| at + 1);
        let end = if self.server.bare_line_feeds { feed(rest) } else { both(rest) }?;
        self.at += end + 1;
        Some(rest[..end].strip_suffix(b"\r").unwrap_or(&rest[..end]))
    }

    fn space(&self, b: u8) -> bool {
        matches!(b, b' ' | b'\t') || (self.server.any_space && matches!(b, 0x0b | 0x0c | b'\r'))
    }

    fn trimmed(&self, text: &'a [u8]) -> &'a [u8] {
        let from = text.iter().position(|b| !self.space(*b)).unwrap_or(text.len());
        let to = text.iter().rposition(|b| !self.space(*b)).map_or(from, |at| at + 1);
        &text[from..to]
    }

    /// The method and the target of every request it comes to see, until it gives up.
    fn requests(mut self) -> Vec<String> {
        let mut seen = vec![];
        while let Some(()) = self.request(&mut seen) {}
        seen
    }

    fn request(&mut self, seen: &mut Vec<String>) -> Option<()> {
        let mut first = self.line()?;
        while first.is_empty() {
            first = self.line()?;
        }
        let words: Vec<&[u8]> = first.split(|b| self.space(*b)).filter(|word| !word.is_empty()).collect();
        let (method, target) = (words.first()?, words.get(1)?);
        let old = words.last()? == b"HTTP/1.0";
        let (mut length, mut pieces) = (0, false);
        loop {
            let line = self.line()?;
            if line.is_empty() {
                break;
            }
            let colon = line.iter().position(|b| *b == b':')?;
            let name = self.trimmed(&line[..colon]).to_ascii_lowercase();
            let value = String::from_utf8_lossy(self.trimmed(&line[colon + 1..])).to_ascii_lowercase();
            match &name[..] {
                b"content-length" => length = value.parse::<usize>().ok()?,
                b"transfer-encoding" => pieces = value == "chunked" && (!old || self.server.pieces_in_the_old_version),
                _ => {}
            }
        }
        seen.push(format!("{} {}", String::from_utf8_lossy(method), String::from_utf8_lossy(target)));
        if !pieces {
            self.at += length;
            return (self.at <= self.text.len()).then_some(());
        }
        loop {
            let line = self.line()?;
            let size = self.trimmed(line.split(|b| *b == b';').next()?);
            match usize::from_str_radix(std::str::from_utf8(size).ok()?, 16).ok()? {
                0 => break,
                n => self.at = self.at.checked_add(n).filter(|at| *at <= self.text.len())?,
            }
            match self.server.next_line_after_a_piece {
                true => _ = self.line()?,
                false => self.at = Some(self.at + 2).filter(|at| *at <= self.text.len())?,
            }
        }
        while !self.line()?.is_empty() {}
        Some(())
    }
}

/// Numbers that look like any others and are the same every time.
struct Chance(u64);

impl Chance {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }

    fn one_of(&mut self, all: &[&'static str]) -> &'static str {
        all[self.below(all.len())]
    }
}

const HIDDEN: &str = "GET /hidden HTTP/1.1\r\nHost: h\r\n\r\n";

/// Some requests, most of them right and the others nearly.
fn some(chance: &mut Chance) -> Vec<u8> {
    let mut text = String::new();
    for _ in 0..=chance.below(3) {
        let mut one = |right: &[&'static str], odd: &[&'static str]| {
            let odd_now = !odd.is_empty() && chance.below(12) == 0;
            text.push_str(chance.one_of(if odd_now { odd } else { right }));
            chance.below(3)
        };
        one(&["GET ", "POST ", "DELETE "], &["POST\t", "\u{b}GET ", "GET  "]);
        one(&["/ok/a", "/ok/a?b"], &["/ok/\u{b}/hidden", "/ok/\thidden", "/ok/a /hidden"]);
        one(&[" HTTP/1.1\r\n"], &[" HTTP/1.0\r\n", " HTTP/1.1\n"]);
        let kind = one(&["Host: h\r\n", "Host:h\r\n"], &["Host: h\u{b}\r\n", "Host: h\n"]);
        one(&["", "X-Any: one\r\n"], &["X-Any: one\rTransfer-Encoding: chunked\r\n", "X-Any: \0\r\n", "X-Any : 1\r\n"]);
        let odd = [
            "Transfer-Encoding:\u{b}chunked\r\n",
            "Transfer-Encoding: chunked\u{c}\r\n",
            "Transfer-Encoding: \u{a0}chunked\r\n",
            "Transfer-Encoding: chunked\r\nContent-Length: 5\r\n",
            "Transfer-Encoding: chunked\r\n",
            "Content-Length: 38\r\n",
            "Content-Length:\u{b}5\r\n",
        ];
        match kind {
            0 => {
                one(&["\r\n"], &odd);
            }
            1 => {
                one(&["Content-Length: 5\r\n"], &odd);
                one(&["\r\nhello"], &["\nhello", "\r\nhell", "\r\nhello\r\n", "\r\n5\r\nhello\r\n0\r\n\r\n"]);
            }
            _ => {
                one(&["Transfer-Encoding: chunked\r\n", "Transfer-Encoding: Chunked \r\n"], &odd);
                let mut pieces = one(&["\r\n"], &["\n"]);
                while pieces > 0 {
                    let odd =
                        ["5\r\nhello", "5\r\nhelloab", "5;a\nb\r\nhello\r\n", "2;\n12\r\n\r\n", "+5\r\nhello\r\n", "26\r\n"];
                    let more = one(&["5\r\nhello\r\n", "5;a=b\r\nhello\r\n", "02\r\n\r\n\r\n"], &odd);
                    pieces = more.min(pieces);
                }
                one(&["0\r\n\r\n", "0\r\nX-After: 1\r\n\r\n"], &["0\r\nX-After: 1\n\n", "0\n\n", "0;\n\r\n\r\n", "\r\n"]);
            }
        }
        one(&[""], &[HIDDEN]);
    }
    let mut text = text.into_bytes();
    if chance.below(4) == 0 {
        let at = chance.below(text.len());
        let odd = chance.one_of(&["\r", "\n", "\t", "\u{b}", "\u{c}", "\0", " ", ":", ";", "+", "0", "5", "a", ","]);
        match chance.below(3) {
            0 => text[at] = odd.as_bytes()[0],
            1 => text.insert(at, odd.as_bytes()[0]),
            _ => _ = text.remove(at),
        }
    }
    text
}

#[test]
fn no_server_sees_a_request_that_was_not_read_here() {
    let times = std::env::var("CARDBOARD_TRIES").ok().and_then(|n| n.parse().ok()).unwrap_or(40_000);
    let from = std::env::var("CARDBOARD_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0x9e37_79b9_7f4a_7c15);
    let servers: Vec<Server> = (0..16u8)
        .map(|n| Server {
            bare_line_feeds: n & 1 != 0,
            any_space: n & 2 != 0,
            next_line_after_a_piece: n & 4 != 0,
            pieces_in_the_old_version: n & 8 != 0,
        })
        .collect();
    let (mut chance, mut passed) = (Chance(from), 0);
    let mut wrong = std::collections::BTreeMap::new();
    for _ in 0..times {
        let came = some(&mut chance);
        let (mut requests, mut sent, mut read) = (Requests::new(), vec![], vec![]);
        let piece = 1 + chance.below(came.len());
        for piece in came.chunks(piece) {
            let (mut out, mut now) = (vec![], vec![]);
            let mut first = |raw: &[u8]| {
                let done = first_lines(raw, "h", 443, &[], &Rules::default(), &mut |_| {})?;
                now.push(String::from_utf8_lossy(raw).split(' ').take(2).collect::<Vec<_>>().join(" "));
                Ok(done)
            };
            if requests.take(piece, &mut out, &mut first).is_err() {
                break;
            }
            sent.extend(out);
            read.extend(now);
        }
        passed += read.len();
        for server in &servers {
            let seen = Reading { server: *server, text: &sent, at: 0 }.requests();
            if !read.starts_with(&seen) {
                let shortest =
                    wrong.entry(format!("{server:?}")).or_insert_with(|| (sent.clone(), read.clone(), seen.clone()));
                if sent.len() < shortest.0.len() {
                    *shortest = (sent.clone(), read.clone(), seen);
                }
            }
        }
    }
    let told = wrong.iter().map(|(server, (sent, read, seen))| {
        format!("{server}\n  was sent {:?}\n  read here: {read:?}\n  seen there: {seen:?}", String::from_utf8_lossy(sent))
    });
    assert!(wrong.is_empty(), "{}", told.collect::<Vec<_>>().join("\n"));
    assert!(passed > times / 2, "of {times} tries {passed} requests were passed on, which tries little");
}

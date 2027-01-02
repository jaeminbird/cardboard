//! A test: requests made at random, read by the reader here and then as sixteen kinds of lenient server read them. No
//! server may see a request that was not read here, since that one was held against no rule, nor one that somebody else asks
//! where one value alone is for the host.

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
    /// For every request, what it says of who is asking: the keys it has in its lines, in those that come last, and in its address.
    askers: Vec<Vec<String>>,
}

/// The lines in which the servers here look for a key. Each knows a line by its dashes and by its underscores.
const ASKS: [&str; 3] = ["authorization", "x-api-key", "cookie"];

impl<'a> Reading<'a> {
    fn asks(&mut self, line: &[u8]) {
        let Some(colon) = line.iter().position(|b| *b == b':') else { return };
        let name = String::from_utf8_lossy(line[..colon].trim_ascii()).to_ascii_lowercase().replace('_', "-");
        if let (true, Some(last)) = (ASKS.contains(&name.trim_matches(['\u{b}', '\u{c}'])), self.askers.last_mut()) {
            last.push(String::from_utf8_lossy(&line[colon + 1..]).into_owned());
        }
    }

    fn asks_in_the_address(&mut self, target: &[u8]) {
        let target = String::from_utf8_lossy(target).into_owned();
        let parts = target.split_once('?').map_or("", |(_, query)| query).split(['&', ';']);
        let keys = parts.filter_map(|part| part.split_once('=')).filter(|(name, _)| as_it_is_read(name) == "key");
        self.askers.push(keys.map(|(_, value)| value.to_string()).collect());
    }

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
    fn requests(mut self) -> (Vec<String>, Vec<Vec<String>>) {
        let mut seen = vec![];
        while let Some(()) = self.request(&mut seen) {}
        self.askers.truncate(seen.len());
        (seen, self.askers)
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
        self.asks_in_the_address(target);
        loop {
            let line = self.line()?;
            if line.is_empty() {
                break;
            }
            self.asks(line);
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
        loop {
            match self.line()? {
                b"" => return Some(()),
                last => self.asks(last),
            }
        }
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

/// How many requests are made, from which number on, and every kind of server that reads what is passed on.
fn tries() -> (usize, Chance, Vec<Server>) {
    let times = std::env::var("CARDBOARD_TRIES").ok().and_then(|n| n.parse().ok()).unwrap_or(40_000);
    let from = std::env::var("CARDBOARD_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0x9e37_79b9_7f4a_7c15);
    let servers = (0..16u8).map(|n| Server {
        bare_line_feeds: n & 1 != 0,
        any_space: n & 2 != 0,
        next_line_after_a_piece: n & 4 != 0,
        pieces_in_the_old_version: n & 8 != 0,
    });
    (times, Chance(from), servers.collect())
}

#[test]
fn no_server_sees_a_request_that_was_not_read_here() {
    let (times, mut chance, servers) = tries();
    let mut passed = 0;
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
            let (seen, _) = Reading { server: *server, text: &sent, at: 0, askers: vec![] }.requests();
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

/// The same with keys in them: the box's own, somebody else's, and both in ways that are nearly right.
fn some_that_ask(chance: &mut Chance) -> Vec<u8> {
    let text = String::from_utf8_lossy(&some(chance)).replace("Host:h\r\n", "Host: h\r\n");
    let mut out = String::new();
    for (n, part) in text.split_inclusive("Host: h\r\n").enumerate() {
        if n > 0 {
            let odd = chance.below(4) == 0;
            out.push_str(match odd {
                false => chance.one_of(&[
                    "Authorization: Bearer OWN\r\n",
                    "X-Api-Key: OWN\r\n",
                    "authorization:  OWN\r\nX-Any: 1\r\n",
                ]),
                true => chance.one_of(&[
                    "",
                    "X-Api-Key: THEIRS\r\n",
                    "Authorization: Bearer OWN\r\nX-Api-Key: THEIRS\r\n",
                    "Authorization: Bearer OWN\r\nx_api_key: THEIRS\r\n",
                    "Authorization: Bearer OWN\rX-Api-Key: THEIRS\r\n",
                    "Authorization: Bearer OWN\nX-Api-Key: THEIRS\r\n",
                    "Authorization: Bearer OWN\r\n Bearer THEIRS\r\n",
                    "Authorization: Bearer OWN, Bearer THEIRS\r\n",
                    "Authorization: Bearer OWN\r\nX-Api-Key : THEIRS\r\n",
                    "Authorization: Bearer OWN\r\nX-Api-Key\u{b}: THEIRS\r\n",
                    "Authorization: Bearer OWN\r\nCookie:THEIRS\r\n",
                    "X-Any: OWN\r\nX-Api-Key:\u{b}THEIRS\r\n",
                    "X-Any: OWN\r\n",
                ]),
            });
        }
        out.push_str(part);
    }
    let address = ["/ok/a?b", "/ok/a?b", "/ok/a?key=OWN", "/ok/a?key=THEIRS", "/ok/a?%6bey=THEIRS", "/ok/a?b;key=THEIRS"];
    let last = ["X-After: 1", "X-After: 1", "X-Api-Key: THEIRS", "x_api_key: THEIRS", "Authorization: THEIRS"];
    out.replace("/ok/a?b", chance.one_of(&address)).replace("X-After: 1", chance.one_of(&last)).into_bytes()
}

/// Where one value alone is for a host, every request that a server sees there has it, and none has another key.
#[test]
fn no_server_sees_a_request_of_somebody_else_where_one_value_alone_is_for_it() {
    let (times, mut chance, servers) = tries();
    let mut all = Secrets::only(&["KEY@h".to_string()], |_| Some("REAL".into())).unwrap();
    all.stand(|_| Ok("OWN".into())).unwrap();
    let (keys, mut passed, mut wrong) = (all.of("h", 443), 0, Option::<(Vec<u8>, String)>::None);
    for _ in 0..times {
        let came = some_that_ask(&mut chance);
        let (mut requests, mut sent) = (Requests::of_one_alone(true), vec![]);
        let piece = 1 + chance.below(came.len());
        for piece in came.chunks(piece) {
            let (mut out, mut now) = (vec![], 0);
            let mut first = |raw: &[u8]| {
                let done = first_lines(raw, "h", 443, &keys, &Rules::default(), &mut |_| {})?;
                now += 1;
                Ok(done)
            };
            if requests.take(piece, &mut out, &mut first).is_err() {
                break;
            }
            sent.extend(out);
            passed += now;
        }
        for server in &servers {
            let (seen, askers) = Reading { server: *server, text: &sent, at: 0, askers: vec![] }.requests();
            let own = |keys: &Vec<String>| {
                keys.iter().any(|key| key.contains("REAL")) && !keys.iter().any(|key| key.contains("THEIRS"))
            };
            if !askers.iter().all(own) && wrong.as_ref().is_none_or(|(shortest, _)| sent.len() < shortest.len()) {
                wrong = Some((sent.clone(), format!("{server:?}\n  seen there: {seen:?} {askers:?}")));
            }
        }
    }
    if let Some((sent, seen)) = wrong {
        panic!("was sent {:?}\n  {seen}", String::from_utf8_lossy(&sent));
    }
    assert!(passed > times / 4, "of {times} tries {passed} requests were passed on, which tries little");
}

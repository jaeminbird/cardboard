//! Values a copy is to use and never to hold. A token handed in with `--env` is in the copy, where everything the
//! copy runs can read it and send it to any host the copy may reach. A value named with `--secret` stays on this
//! side. The copy is given a stand-in of no worth, and on the way to the hosts the value is for, the stand-in in a
//! request is changed for the value.
//!
//! The request is encrypted by the program that sends it, so the copy's end of such a connection is ended here, by
//! an authority that is made for one command and that only this copy is told to trust. The request's first lines are
//! read, the value is put in, and the request goes on over a connection of this side's own, on which the host has
//! to show a certificate this machine trusts. Only the hosts of a value are read like this. Every other host on the
//! list is passed on as it comes, unread.

use super::during;
use super::proxy::Allow;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConfig, ClientConnection, Connection, RootCertStore, ServerConfig, ServerConnection};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// One value: the variable it is named by, what the copy is given in its place, and the hosts it is for.
#[derive(Clone)]
pub struct Secret {
    pub name: String,
    pub stand_in: String,
    value: String,
    hosts: Allow,
    /// Whether it is put in: from the start, or not until a command in the sandbox has asked for its use and was
    /// given it. Every copy of these values tells the same.
    given: Arc<std::sync::atomic::AtomicBool>,
}

/// The values of one command.
#[derive(Clone, Default)]
pub struct Secrets(Vec<Secret>);

impl Secrets {
    /// Each word is `NAME@HOST[,HOST]...`: the variable NAME, whose value `value` gives, for these hosts, which are
    /// written as on a list of hosts. The stand-ins are given later, by `stand`.
    pub fn read(words: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        Secrets::named("--secret", true, words, value)
    }

    /// The same for values that are offered and not given yet: a command in the sandbox holds a stand-in for each
    /// from the start, and the value is put in for its hosts only once the command has asked for that and was
    /// given it. Which hosts those are is said out here, and nothing in the sandbox has a say in it.
    pub fn offered(words: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        Secrets::named("--offer", false, words, value)
    }

    /// These values and others as one. A name is one value.
    pub fn and(mut self, others: Secrets) -> Result<Secrets, String> {
        if let Some(twice) = others.0.iter().find(|other| self.0.iter().any(|own| own.name == other.name)) {
            return Err(format!(
                "{} is named with --secret and with --offer: it is put in from the start, or once it is asked for; give \
                 one of the two",
                twice.name
            ));
        }
        self.0.extend(others.0);
        Ok(self)
    }

    fn named(
        option: &str,
        given: bool,
        words: &[String],
        value: impl Fn(&str) -> Option<String>,
    ) -> Result<Secrets, String> {
        let mut all: Vec<Secret> = vec![];
        for word in words {
            let how = &format!("name a variable and the hosts its value is for: {option} API_TOKEN@api.example.com");
            let Some((name, hosts)) = word.split_once('@') else {
                return Err(format!("{option} {word}: {how}"));
            };
            let named = !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !named || hosts.is_empty() {
                return Err(format!("{option} {word}: {how}"));
            }
            if all.iter().any(|s| s.name == name) {
                return Err(format!("{option} {word}: {name} is named twice; give its hosts with commas between them"));
            }
            let hosts: Vec<String> = hosts.split(',').map(String::from).collect();
            let hosts = Allow::read(&hosts).map_err(|e| format!("{option} {word}: {e}"))?;
            let Some(value) = value(name).filter(|v| !v.is_empty()) else {
                return Err(format!(
                    "{option} {word}: this shell has no variable {name}. The value is taken from the variable, so that \
                     it is never written on a command line"
                ));
            };
            if value.chars().any(|c| c.is_control()) {
                return Err(format!(
                    "{option} {word}: the value of {name} has a line break or another character no request can carry"
                ));
            }
            let given = Arc::new(std::sync::atomic::AtomicBool::new(given));
            all.push(Secret { name: name.to_string(), stand_in: String::new(), value, hosts, given });
        }
        Ok(Secrets(all))
    }

    /// Whether a value is put in by now.
    fn is_given(secret: &Secret) -> bool {
        secret.given.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// A value that is offered, by its name: the hosts it is for as they were written, and whether it was given
    /// already. None for a name that is no value of these.
    pub fn offer(&self, name: &str) -> Option<(Vec<String>, bool)> {
        self.0.iter().find(|s| s.name == name).map(|s| (s.hosts.written(), Secrets::is_given(s)))
    }

    /// Gives a value that was offered: from now on it is put in on the way to its hosts, which are handed back for
    /// the list of hosts the sandbox may reach.
    pub fn give(&self, name: &str) -> Option<Allow> {
        let secret = self.0.iter().find(|s| s.name == name)?;
        secret.given.store(true, std::sync::atomic::Ordering::Relaxed);
        Some(secret.hosts.clone())
    }

    /// Each value that is offered and not given, as it was named, for a record.
    pub fn offers(&self) -> Vec<String> {
        let waiting = self.0.iter().filter(|s| !Secrets::is_given(s));
        waiting.map(|s| format!("{}@{}", s.name, s.hosts.written().join(","))).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|s| s.name.as_str())
    }

    /// Gives each value its stand-in.
    pub fn stand(&mut self, mut of: impl FnMut(&str) -> Result<String, String>) -> Result<(), String> {
        for secret in &mut self.0 {
            secret.stand_in = of(&secret.name)?;
        }
        Ok(())
    }

    /// The hosts of the values that are put in: the copy has to be able to reach them. The hosts of a value that
    /// is only offered are reached once it is given.
    pub fn hosts(&self) -> Allow {
        self.0.iter().filter(|s| Secrets::is_given(s)).fold(Allow::default(), |all, s| all.and(&s.hosts))
    }

    /// Each value that is put in, as it was named, for a record: `NAME@HOST,HOST`. Never the value.
    pub fn written(&self) -> Vec<String> {
        let given = self.0.iter().filter(|s| Secrets::is_given(s));
        given.map(|s| format!("{}@{}", s.name, s.hosts.written().join(","))).collect()
    }

    /// What the copy finds in its variables: each name with its stand-in.
    pub fn variables(&self) -> Vec<(String, String)> {
        self.0.iter().map(|s| (s.name.clone(), s.stand_in.clone())).collect()
    }

    /// The values that are for a host and port.
    fn of(&self, host: &str, port: u16) -> Vec<&Secret> {
        self.0.iter().filter(|s| Secrets::is_given(s) && !s.stand_in.is_empty() && s.hosts.allows(host, port)).collect()
    }
}

/// One kind of request a copy may make: these methods, or any when none is named, to this host and port, for a path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    methods: Vec<String>,
    host: String,
    port: u16,
    /// As it is written, where `*` stands for any run of characters.
    path: String,
}

/// The requests a copy may make to the hosts that are named with them. To such a host nothing else is passed on.
/// They are one list wherever they were handed on to, and it can grow while a command runs: a command that asks
/// for a request and is given it has it from its next request on.
#[derive(Clone, Debug, Default)]
pub struct Rules(Arc<RwLock<Vec<Rule>>>);

impl PartialEq for Rules {
    fn eq(&self, other: &Rules) -> bool {
        self.all() == other.all()
    }
}

impl Eq for Rules {}

/// Whether a text is what a pattern describes, in which `*` stands for any run of characters, none included.
fn fits(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skipped| fits(rest, &text[skipped..])),
        Some((first, rest)) => text.first() == Some(first) && fits(rest, &text[1..]),
    }
}

impl Rules {
    /// Each word is `METHODS HOST[:PORT][/PATH]`: `GET api.example.com/v1/*`, `GET,POST example.com:8443/hook`,
    /// `* example.com/public/*`. Without a path, every path. Without a port, 443.
    pub fn read(words: &[String]) -> Result<Rules, String> {
        let mut rules = vec![];
        for word in words {
            let how = "name the methods, the host and the path: --request 'GET api.example.com/v1/*'";
            let Some((methods, place)) = word.trim().split_once(char::is_whitespace) else {
                return Err(format!("--request {word}: {how}"));
            };
            let place = place.trim();
            if place.contains("://") {
                let host = place.split("://").nth(1).unwrap_or_default();
                return Err(format!("--request {word}: leave out what stands before the host: `{methods} {host}`"));
            }
            let methods: Vec<String> = match methods {
                "*" => vec![],
                some => some.split(',').map(str::to_ascii_uppercase).collect(),
            };
            if methods.iter().any(|m| m.is_empty() || !m.chars().all(|c| c.is_ascii_alphabetic())) {
                return Err(format!("--request {word}: a method is a word such as GET, or `*` for every one; {how}"));
            }
            let (host, path) = place.find('/').map_or((place, "/*"), |at| place.split_at(at));
            let plain =
                |host: &str| !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c));
            let Some((host, port)) = super::proxy::split(host).filter(|(host, _)| plain(host)) else {
                return Err(format!("--request {word}: `{host}` is not one host; {how}"));
            };
            let port = match port {
                None => 443,
                Some(port) => {
                    port.parse().ok().filter(|p| *p > 0).ok_or(format!("--request {word}: `{port}` is not a port"))?
                }
            };
            if path.contains(char::is_whitespace) || path.contains('?') {
                return Err(format!("--request {word}: a path has no space in it, and what follows a `?` is not looked at"));
            }
            // A rule is shown to whoever answers for it, and written into records: it is letters a line holds.
            if path.chars().any(char::is_control) {
                let shown = crate::record::safe(word);
                return Err(format!("--request {shown}: a path has nothing in it that is not a letter or a sign"));
            }
            rules.push(Rule { methods, host, port, path: path.to_string() });
        }
        Ok(Rules(Arc::new(RwLock::new(rules))))
    }

    /// The rules as they are now.
    fn all(&self) -> Vec<Rule> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn is_empty(&self) -> bool {
        self.all().is_empty()
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.all().len()
    }

    /// The hosts that are under rules, each with its port: the copy has to be able to reach them.
    pub fn hosts(&self) -> Allow {
        self.all().iter().fold(Allow::default(), |all, rule| all.and(&Allow::one(&rule.host, rule.port)))
    }

    /// The names of those hosts.
    pub fn names(&self) -> Vec<String> {
        self.all().into_iter().map(|rule| rule.host).collect()
    }

    /// More rules, which hold from the next request on, on a connection that stands as on a new one.
    pub fn add(&self, more: &Rules) {
        let more = more.all();
        self.0.write().unwrap_or_else(|e| e.into_inner()).extend(more);
    }

    /// Whether every one of these is among them, as it is written.
    pub fn has(&self, these: &Rules) -> bool {
        let own = self.all();
        these.all().iter().all(|one| own.contains(one))
    }

    /// Each rule as it is written, for a record: `GET,POST api.example.com/v1/*`, with the port where it is not 443.
    pub fn written(&self) -> Vec<String> {
        let one = |rule: &Rule| {
            let methods = if rule.methods.is_empty() { "*".to_string() } else { rule.methods.join(",") };
            format!("{methods} {}{}", place(&rule.host, rule.port), rule.path)
        };
        self.all().iter().map(one).collect()
    }

    /// Whether requests to this host and port are held against rules.
    fn cover(&self, host: &str, port: u16) -> bool {
        self.all().iter().any(|rule| rule.host == host && rule.port == port)
    }

    /// Holds a request against the rules of its host. `target` is what the request's first line asks for.
    fn hold(&self, host: &str, port: u16, method: &str, target: &str) -> Result<(), Refused> {
        if !self.cover(host, port) {
            return Ok(());
        }
        let path = target.split('?').next().unwrap_or_default();
        // A server may read these as another path than the one that is written, and a rule is about what is written.
        let lower = path.to_ascii_lowercase();
        let two_ways = ["..", "\\", "%2e", "%2f", "%5c", "%25"].iter().any(|odd| lower.contains(odd));
        if !path.starts_with('/') || two_ways {
            return Err(bad(
                "the request's path could mean another path than the one it is written as, so it is held against no rule and not passed on",
            ));
        }
        let fitting = |rule: &&Rule| {
            rule.host == host
                && rule.port == port
                && (rule.methods.is_empty() || rule.methods.iter().any(|m| m == method))
                && fits(rule.path.as_bytes(), path.as_bytes())
        };
        if self.all().iter().any(|rule| fitting(&rule)) {
            return Ok(());
        }
        let asked = format!("{method} {}{path}", place(host, port));
        let why =
            format!("{asked} is not among the requests this box may make. Whoever started it can add --request '{asked}'");
        Err(Refused { status: "403 Forbidden", why, on_no_rule: Some(asked) })
    }
}

/// A stand-in: letters, digits and dashes, so that it is the same wherever a program writes it, in a header, in an
/// address or in a file, and long enough that nothing else is taken for it.
pub fn stand_in() -> Result<String, String> {
    let mut random = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).map_err(during("/dev/urandom"))?;
    Ok(format!("cardboard-stand-in-{}", random.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// What a sandbox is given in place of the value of a variable: the one it was given before, or a new one, which is
/// kept in `dir`, beside the sandbox's files, where nothing in the sandbox sees it. It is the same for every command
/// of one sandbox, so that what one command wrote into a settings file still works for the next.
pub fn stand_in_kept(dir: &Path, variable: &str) -> Result<String, String> {
    let file = dir.join("stand-ins");
    let known = std::fs::read_to_string(&file).unwrap_or_default();
    if let Some(given) = known.lines().filter_map(|l| l.split_once(' ')).find(|(name, _)| *name == variable) {
        return Ok(given.1.to_string());
    }
    let new = stand_in()?;
    std::fs::write(&file, format!("{known}{variable} {new}\n")).map_err(during(file.display()))?;
    Ok(new)
}

/// Why a request was not passed on.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refused {
    status: &'static str,
    why: String,
    /// The request, when it was held against the rules of its host and was on none: a method, the host and a path.
    on_no_rule: Option<String>,
}

fn refused(status: &'static str, why: String) -> Refused {
    Refused { status, why, on_no_rule: None }
}

fn bad(why: &str) -> Refused {
    refused("400 Bad Request", why.to_string())
}

/// A host as it is written in a rule: with its port, unless that is the usual one. An address with colons in it
/// stands in brackets, so that what is shown reads back as the same host and port.
fn place(host: &str, port: u16) -> String {
    let host = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
    if port == 443 { host } else { format!("{host}:{port}") }
}

/// What follows the first lines of a request.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// So many bytes of a body.
    Body(u64),
    Chunks,
    /// Another protocol, which is passed on as it comes.
    Unread,
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn base64(bytes: &[u8]) -> String {
    let mut text = String::new();
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        for at in 0..4 {
            text.push(if at <= three.len() { BASE64[(n >> (18 - 6 * at) & 63) as usize] as char } else { '=' });
        }
    }
    text
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut n, mut bits) = (vec![], 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        n = n << 6 | BASE64.iter().position(|b| *b == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((n >> bits) as u8);
        }
    }
    Some(bytes)
}

/// A value as it is written in an address: everything but letters, digits and four marks by its number.
fn in_an_address(value: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    value.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Every place where `from` stands, changed for `to`. Says whether there was one.
fn changed(text: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    let mut at = text.windows(from.len()).position(|w| w == from)?;
    let (mut out, mut rest) = (vec![], text);
    loop {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
        match rest.windows(from.len()).position(|w| w == from) {
            Some(next) => at = next,
            None => break,
        }
    }
    out.extend_from_slice(rest);
    Some(out)
}

/// Reads the first lines of a request that is for `host`, puts the values in where their stand-ins are, and says what
/// follows. `used` is told the name of each value that was put in.
///
/// It is strict about what it passes on. Where this side and the host could read one request in two ways, a second
/// request could hide in the first and reach the host unread, so a request that can be read in two ways is refused.
fn first_lines(
    raw: &[u8],
    host: &str,
    port: u16,
    keys: &[&Secret],
    rules: &Rules,
    used: &mut dyn FnMut(&str),
) -> Result<(Vec<u8>, Next), Refused> {
    // Without the empty line at the end, and the line break of the last line: every line then ends in a return.
    let text = raw.strip_suffix(b"\r\n\r\n").map(|text| &raw[..=text.len()]).ok_or_else(|| bad("the request has no end"))?;
    let mut lines = text.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r"));
    let first = lines.next().flatten().ok_or_else(|| bad("a line of the request does not end as lines of a request do"))?;
    if first.contains(&b'\r') {
        return Err(bad("the first line of the request can't be read"));
    }
    let words: Vec<&[u8]> = first.split(|b| *b == b' ').collect();
    let [method, target, version] = words[..] else {
        return Err(bad("the first line of the request is not a method, a path and a version"));
    };
    if ![&b"HTTP/1.1"[..], b"HTTP/1.0"].contains(&version) {
        return Err(bad("only HTTP/1.1 is read here"));
    }
    if method == b"CONNECT" {
        return Err(bad("a connection through this host to another is not passed on"));
    }
    // Held against the rules as the program wrote it, before anything is put into it.
    rules.hold(host, port, &String::from_utf8_lossy(method), &String::from_utf8_lossy(target))?;
    // In an address a value is written as an address writes it.
    let mut out = keys.iter().fold(first.to_vec(), |line, key| {
        match changed(&line, key.stand_in.as_bytes(), in_an_address(&key.value).as_bytes()) {
            Some(with) => {
                used(&key.name);
                with
            }
            None => line,
        }
    });
    out.extend_from_slice(b"\r\n");
    let (mut lengths, mut chunked, mut hosts, mut another) = (vec![], 0, vec![], false);
    for line in lines {
        let line = line.ok_or_else(|| bad("a line of the request does not end as lines of a request do"))?;
        let colon = line.iter().position(|b| *b == b':').ok_or_else(|| bad("a line of the request has no name"))?;
        let (name, value) = (&line[..colon], &line[colon + 1..]);
        // A name with a space in it, and a line that goes on from the one before, are read differently by different
        // servers.
        if name.is_empty() || line.contains(&b'\r') || !name.iter().all(|b| b.is_ascii_graphic()) {
            return Err(bad("a line of the request has a name no line of a request has"));
        }
        let name = String::from_utf8_lossy(name).to_ascii_lowercase();
        let said = String::from_utf8_lossy(value).trim().to_string();
        match name.as_str() {
            "content-length" => lengths.push(said.clone()),
            "transfer-encoding" => {
                if !said.eq_ignore_ascii_case("chunked") {
                    return Err(bad("the request's body is sent in a way that is not read here"));
                }
                chunked += 1;
            }
            "host" => hosts.push(said.to_ascii_lowercase()),
            "upgrade" => another = true,
            _ => {}
        }
        let mut line = line.to_vec();
        for key in keys {
            let stand_in = key.stand_in.as_bytes();
            // A name and a password are sent as one word in another alphabet, in which the stand-in can't be seen.
            let basic =
                said.split_once(' ').filter(|(kind, _)| name == "authorization" && kind.eq_ignore_ascii_case("basic"));
            let within = basic
                .and_then(|(_, word)| from_base64(word.trim()))
                .and_then(|both| changed(&both, stand_in, key.value.as_bytes()));
            if let Some(both) = within {
                line = format!("Authorization: Basic {}", base64(&both)).into_bytes();
                used(&key.name);
            } else if let Some(with) = changed(&line, stand_in, key.value.as_bytes()) {
                line = with;
                used(&key.name);
            }
        }
        out.extend_from_slice(&line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    // The request has to be for the host the value is for: a server that answers for many names would pass it, with
    // the value in it, to whichever of them the request names.
    let names = [host.to_string(), format!("{host}:{port}"), format!("[{host}]"), format!("[{host}]:{port}")];
    let for_this_host = match &hosts[..] {
        [] => version == b"HTTP/1.0",
        [one] => names.contains(one),
        _ => false,
    };
    if !for_this_host {
        let why = format!("the request names another host than {host}, which is the one this connection is to");
        return Err(refused("421 Misdirected Request", why));
    }
    // After a request that asks for another protocol, nothing on the connection is read here: where requests are
    // held against rules, what followed it would be held against none.
    if another && rules.cover(host, port) {
        let why = "the request asks for another protocol on its connection, after which nothing is read: to a host whose \
                   requests are under rules it is not passed on";
        return Err(refused("403 Forbidden", why.to_string()));
    }
    lengths.dedup();
    let next = match (&lengths[..], chunked, another) {
        (_, _, true) => Next::Unread,
        ([], 0, _) => Next::Body(0),
        ([], 1, _) => Next::Chunks,
        ([one], 0, _) if !one.is_empty() && one.bytes().all(|b| b.is_ascii_digit()) => {
            Next::Body(one.parse().map_err(|_| bad("the request's length is not a number"))?)
        }
        _ => return Err(bad("the request says in two ways how long it is")),
    };
    Ok((out, next))
}

/// The first lines of a request as they are to be sent on, and what follows them.
type Sent = Result<(Vec<u8>, Next), Refused>;

/// Where in a request the reading is.
#[derive(Debug, PartialEq, Eq)]
enum At {
    FirstLines,
    Body(u64),
    /// The line that says how long the next piece of a body in pieces is.
    Piece,
    /// So many bytes of a piece, with the end of line after it.
    InPiece(u64),
    /// The lines after the last piece, up to an empty one.
    Last,
    Unread,
}

/// The requests of one connection, as they come from the copy in pieces of any length.
pub(super) struct Requests {
    at: At,
    held: Vec<u8>,
}

/// No longer than this may the first lines of a request be, and half as long a single line between pieces.
const MOST: usize = 64 << 10;

impl Requests {
    pub(super) fn new() -> Requests {
        Requests { at: At::FirstLines, held: vec![] }
    }

    /// Whether the copy has sent a whole number of requests so far, with nothing begun.
    fn between(&self) -> bool {
        matches!(self.at, At::FirstLines | At::Unread) && self.held.is_empty()
    }

    /// Takes what came from the copy, and adds to `out` what is to go on to the host. `first` is given the first lines
    /// of each request and gives them back as they are to be sent.
    fn take(&mut self, more: &[u8], out: &mut Vec<u8>, first: &mut dyn FnMut(&[u8]) -> Sent) -> Result<(), Refused> {
        self.held.extend_from_slice(more);
        let mut at = 0;
        let line = |held: &[u8], from: usize| held[from..].windows(2).position(|w| w == b"\r\n").map(|end| from + end + 2);
        loop {
            let rest = self.held.len() - at;
            match self.at {
                At::Unread => {
                    out.extend_from_slice(&self.held[at..]);
                    at = self.held.len();
                    break;
                }
                At::FirstLines => {
                    let Some(end) = self.held[at..].windows(4).position(|w| w == b"\r\n\r\n").map(|e| at + e + 4) else {
                        if rest > MOST {
                            return Err(refused(
                                "431 Request Header Fields Too Large",
                                "the request's first lines are longer than is read here".into(),
                            ));
                        }
                        break;
                    };
                    let (lines, next) = first(&self.held[at..end])?;
                    out.extend_from_slice(&lines);
                    at = end;
                    self.at = match next {
                        Next::Body(0) => At::FirstLines,
                        Next::Body(n) => At::Body(n),
                        Next::Chunks => At::Piece,
                        Next::Unread => At::Unread,
                    };
                }
                At::Body(n) | At::InPiece(n) => {
                    if rest == 0 {
                        break;
                    }
                    let some = (n.min(rest as u64)) as usize;
                    out.extend_from_slice(&self.held[at..at + some]);
                    at += some;
                    let left = n - some as u64;
                    self.at = match (&self.at, left) {
                        (At::Body(_), 0) => At::FirstLines,
                        (At::Body(_), left) => At::Body(left),
                        (_, 0) => At::Piece,
                        (_, left) => At::InPiece(left),
                    };
                }
                At::Piece | At::Last => {
                    let Some(end) = line(&self.held, at) else {
                        if rest > MOST / 2 {
                            return Err(bad("a line between the pieces of the request's body is longer than is read here"));
                        }
                        break;
                    };
                    let text = &self.held[at..end - 2];
                    out.extend_from_slice(&self.held[at..end]);
                    at = end;
                    if self.at == At::Last {
                        if text.is_empty() {
                            self.at = At::FirstLines;
                        }
                        continue;
                    }
                    // The length in sixteens, and after a semicolon what nobody reads.
                    let length = text.split(|b| *b == b';').next().unwrap_or_default();
                    let length = std::str::from_utf8(length).ok().filter(|l| !l.is_empty() && l.len() <= 15);
                    let length = length.and_then(|l| u64::from_str_radix(l, 16).ok());
                    self.at = match length.ok_or_else(|| bad("a piece of the request's body does not say how long it is"))? {
                        0 => At::Last,
                        n => At::InPiece(n + 2),
                    };
                }
            }
        }
        self.held.drain(..at);
        Ok(())
    }
}

/// Who signs for the hosts of the values, for one command in one copy. The copy is told to trust it, and nothing else
/// is: its key is made here and is gone with this process.
pub struct Authority {
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
    /// Its certificate, as text.
    pem: String,
    /// What is shown for each host, made the first time the host is asked for.
    shown: Mutex<BTreeMap<String, Arc<ServerConfig>>>,
    /// How this side asks the hosts themselves, and whom it believes.
    onward: Arc<ClientConfig>,
    /// The authorities this machine trusts, as text: the copy is to trust them as before, and this one too.
    of_this_machine: String,
}

/// Where a copy finds the list of authorities it is to trust.
pub const LIST: &str = "/run/authorities.pem";

/// The variables in which programs ask for that list: OpenSSL and what is built on it, curl, git, Python's requests,
/// Node, cargo, pip, the AWS tools and Deno.
pub const ASKED_IN: [&str; 9] = [
    "SSL_CERT_FILE",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
    "CARGO_HTTP_CAINFO",
    "PIP_CERT",
    "AWS_CA_BUNDLE",
    "DENO_CERT",
];

/// Where the systems keep the list of authorities they trust, as one file.
pub const LISTS: [&str; 6] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/tls/cacert.pem",
    "/etc/ssl/cert.pem",
];

/// The cryptography under every connection that is read here. It is the one this program can be built with by a C
/// compiler alone, on every machine it is released for. rustls marks it as dated because it has no key exchange
/// that holds against a quantum computer; what goes over these connections is a token that is changed long before.
fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The day so many days from now, as a year, a month and a day.
fn day(from_now: i64) -> (i32, u8, u8) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    crate::store::date(now.div_euclid(86_400) + from_now)
}

/// What a certificate made here says besides its name: good from yesterday, for a year.
fn params(names: Vec<String>, called: &str) -> Result<rcgen::CertificateParams, String> {
    let mut params = rcgen::CertificateParams::new(names).map_err(during("a certificate"))?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    // A name in a certificate holds 64 letters. The host is in it a second time, at any length, where it counts.
    if called.len() <= 64 {
        params.distinguished_name.push(rcgen::DnType::CommonName, called);
    }
    let ((y, m, d), (y2, m2, d2)) = (day(-1), day(365));
    (params.not_before, params.not_after) = (rcgen::date_time_ymd(y, m, d), rcgen::date_time_ymd(y2, m2, d2));
    Ok(params)
}

impl Authority {
    pub fn new() -> Result<Authority, String> {
        let named = std::env::var_os("SSL_CERT_FILE").map(PathBuf::from);
        let list = named.into_iter().chain(LISTS.iter().map(PathBuf::from)).find(|p| p.is_file()).ok_or(
            "this machine has no list of the certificate authorities it trusts where such lists are kept, so a host \
             could not be told from a stranger and no value is sent to one; SSL_CERT_FILE can name the list",
        )?;
        let of_this_machine = std::fs::read_to_string(&list).map_err(during(list.display()))?;
        let mut roots = RootCertStore::empty();
        let read = CertificateDer::pem_slice_iter(of_this_machine.as_bytes()).filter_map(std::result::Result::ok);
        if roots.add_parsable_certificates(read).0 == 0 {
            return Err(format!("{} names no certificate authority that can be read", list.display()));
        }
        let provider = provider();
        let onward = ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions();
        let mut onward = onward.map_err(during("TLS"))?.with_root_certificates(roots).with_no_client_auth();
        // The requests are read line by line, which only this version of the protocol allows.
        onward.alpn_protocols = vec![b"http/1.1".to_vec()];
        let key = rcgen::KeyPair::generate().map_err(during("a key"))?;
        let mut own = params(vec![], "cardboard, for one command in one box")?;
        own.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        own.key_usages = vec![rcgen::KeyUsagePurpose::KeyCertSign, rcgen::KeyUsagePurpose::CrlSign];
        let pem = own.self_signed(&key).map_err(during("a certificate"))?.pem();
        let issuer = rcgen::Issuer::new(own, key);
        Ok(Authority { issuer, pem, shown: Mutex::default(), onward: Arc::new(onward), of_this_machine })
    }

    /// What the copy is to trust: what this machine trusts, and this authority.
    pub fn list(&self) -> String {
        format!("{}\n{}", self.of_this_machine.trim_end(), self.pem)
    }

    /// What is shown to the copy's program in place of a host's own certificate.
    fn shows(&self, host: &str) -> Result<Arc<ServerConfig>, String> {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(made) = shown.get(host) {
            return Ok(made.clone());
        }
        let key = rcgen::KeyPair::generate().map_err(during("a key"))?;
        let mut its = params(vec![host.to_string()], host)?;
        its.key_usages = vec![rcgen::KeyUsagePurpose::DigitalSignature];
        its.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        its.use_authority_key_identifier_extension = true;
        let certificate = its.signed_by(&key, &self.issuer).map_err(during("a certificate"))?;
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let provider = provider();
        let made = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions();
        let made = made.map_err(during("TLS"))?.with_no_client_auth().with_single_cert(vec![certificate.der().clone()], key);
        let mut made = made.map_err(during("a certificate"))?;
        made.alpn_protocols = vec![b"http/1.1".to_vec()];
        let made = Arc::new(made);
        shown.insert(host.to_string(), made.clone());
        Ok(made)
    }
}

/// What is done with a connection from the copy.
pub(super) enum Reads {
    /// Passed on as it comes.
    No,
    /// Read here, request by request.
    Yes,
    Refuses,
}

/// What was done with the requests of one command, as numbers and names, for a record.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Counted {
    /// Which value was put into how many requests to which host.
    pub values: Vec<Put>,
    /// How many requests were not passed on, being on no rule, and the first twenty of them, each once.
    pub kept_back: u64,
    pub kept_back_named: Vec<String>,
    /// The connections to hosts under rules that were closed unread, each kind once.
    pub closed: Vec<String>,
    /// The hosts for which a program would not take the certificate it was shown.
    pub not_taken: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Put {
    pub name: String,
    pub host: String,
    pub requests: u64,
}

/// One request to a host whose requests are read, as whoever keeps a record is told of it: what was asked for and
/// what was done with it here. Never what follows a `?`, never a header, never a body.
#[derive(Debug, PartialEq, Eq)]
pub struct Seen<'a> {
    /// The method and the path as the program wrote them, each cut at a length a record can hold.
    pub method: &'a str,
    pub path: &'a str,
    /// The host, with its port where that is not 443.
    pub host: &'a str,
    /// The status it was refused with here. None when its first lines were sent on to the host.
    pub refused: Option<&'a str>,
    /// The names of the values that were put into it.
    pub values: &'a [String],
}

/// Who is told of each request. It is called from the thread that reads the connection.
pub type Each = dyn Fn(&Seen) + Send + Sync;

/// The method and the path in the first line of a request, for a record: without what follows a `?`, and no longer
/// than a line of a record should be. Empty where the line is not a request's.
fn asked_for(raw: &[u8]) -> (String, String) {
    let first = raw.split(|b| *b == b'\r' || *b == b'\n').next().unwrap_or_default();
    let mut words = first.split(|b| *b == b' ');
    let cut =
        |word: Option<&[u8]>, most: usize| String::from_utf8_lossy(word.unwrap_or_default()).chars().take(most).collect();
    let (method, target): (String, String) = (cut(words.next(), 32), cut(words.next(), 1000));
    (method, target.split('?').next().unwrap_or_default().to_string())
}

/// The values of one command and what puts them in, with a count of what was done.
pub struct Secure {
    secrets: Secrets,
    rules: Rules,
    authority: Authority,
    /// Who is told of each request that is read.
    each: Option<Arc<Each>>,
    /// Whether a command in the copy may ask for what it was not given: a request on no rule is then told how.
    asks: bool,
    /// The requests that were on no rule, each once, and how many there were.
    kept_back: Mutex<(Vec<String>, u64)>,
    /// The connections to hosts under rules that were closed unread, each kind once.
    closed: Mutex<std::collections::BTreeSet<String>>,
    /// How many requests each value was put into, by its name and the host.
    put_in: Mutex<BTreeMap<(String, String), u64>>,
    /// The hosts for which a program in the copy would not take this side's certificate.
    not_taken: Mutex<BTreeMap<String, String>>,
}

/// Whether requests can be read on this machine at all: whether it has a list of the authorities it trusts, to tell
/// a host from a stranger by. A box that may ask for a request is set up to have its requests read from the start,
/// where that can be done, since a command can't be told to trust an authority later.
pub fn readable() -> bool {
    Authority::new().is_ok()
}

impl Secure {
    pub fn new(secrets: &Secrets, rules: &Rules) -> Result<Secure, String> {
        let (secrets, rules, authority) = (secrets.clone(), rules.clone(), Authority::new()?);
        let (put_in, not_taken, kept_back, closed) =
            (Mutex::default(), Mutex::default(), Mutex::default(), Mutex::default());
        Ok(Secure { secrets, rules, authority, each: None, asks: false, put_in, not_taken, kept_back, closed })
    }

    /// The same, for a copy whose commands may ask for what they were not given.
    pub fn asking(mut self, asks: bool) -> Secure {
        self.asks = asks;
        self
    }

    /// The same, with somebody who is told of each request as it is read.
    pub fn telling(mut self, each: Option<Arc<Each>>) -> Secure {
        self.each = each;
        self
    }

    /// Notes a request that was not passed on, for the end. No more than twenty are kept by name.
    fn keeps_back(&self, what: String) {
        let mut kept = self.kept_back.lock().unwrap_or_else(|e| e.into_inner());
        kept.1 += 1;
        if kept.0.len() < 20 && !kept.0.contains(&what) {
            kept.0.push(what);
        }
    }

    /// What the copy is to trust, as one file.
    pub fn list(&self) -> String {
        self.authority.list()
    }

    /// Whether a connection to this host and port is one to read: a value is for it or its requests are under
    /// rules, and the copy's program begins as an encrypted connection does. A value is never put into a request
    /// that is sent in the clear, and such a connection to a host under rules is not passed on at all: what goes
    /// over it could not be held against them.
    pub(super) fn reads(&self, host: &str, port: u16, client: &TcpStream, early: &[u8]) -> Reads {
        let ruled = self.rules.cover(host, port);
        // A host under rules is reached on the ports its rules name and on no other, however it came to be on the
        // list of hosts: on another port nothing would be held against them.
        if !ruled && self.ruled(host) {
            self.closes(format!("a connection to {host}:{port}, which is not a port that its --request names"));
            return Reads::Refuses;
        }
        if !ruled && self.secrets.of(host, port).is_empty() {
            return Reads::No;
        }
        let mut one = [0u8; 1];
        let begins = match early.first() {
            Some(first) => *first == 0x16,
            None => {
                let _ = client.set_read_timeout(Some(std::time::Duration::from_secs(30)));
                let begins = matches!(client.peek(&mut one), Ok(1)) && one[0] == 0x16;
                let _ = client.set_read_timeout(None);
                begins
            }
        };
        match (begins, ruled) {
            (true, _) => Reads::Yes,
            (false, false) => Reads::No,
            (false, true) => {
                self.closes(format!("a connection to {host}:{port} that was not encrypted, so that nothing on it could be held against its --request"));
                Reads::Refuses
            }
        }
    }

    /// Whether any rule names this host, on whatever port.
    pub(super) fn ruled(&self, host: &str) -> bool {
        self.rules.names().iter().any(|name| name == host)
    }

    /// Notes a connection that was closed unread, for the end.
    pub(super) fn closes(&self, what: String) {
        let mut closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        if closed.len() < 20 {
            closed.insert(what);
        }
    }

    /// The same as `told`, as numbers and names.
    pub fn counted(&self) -> Counted {
        let put_in = self.put_in.lock().unwrap_or_else(|e| e.into_inner());
        let kept = self.kept_back.lock().unwrap_or_else(|e| e.into_inner());
        let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        let not_taken = self.not_taken.lock().unwrap_or_else(|e| e.into_inner());
        let put =
            |((name, host), n): (&(String, String), &u64)| Put { name: name.clone(), host: host.clone(), requests: *n };
        Counted {
            values: put_in.iter().map(put).collect(),
            kept_back: kept.1,
            kept_back_named: kept.0.clone(),
            closed: closed.iter().cloned().collect(),
            not_taken: not_taken.keys().cloned().collect(),
        }
    }

    /// For whoever started the command: which value went into how many requests to which host, and where a program
    /// would not take the certificate, so that its requests never came.
    pub fn told(&self) -> Vec<String> {
        let put_in = self.put_in.lock().unwrap_or_else(|e| e.into_inner());
        let mut told: Vec<String> = put_in
            .iter()
            .map(|((name, host), n)| format!("{name} was put into {} to {host}", crate::count::of(*n as usize, "request")))
            .collect();
        let kept = self.kept_back.lock().unwrap_or_else(|e| e.into_inner());
        if kept.1 > 0 {
            let more = if kept.1 as usize > kept.0.len() { ", some of them more than once" } else { "" };
            told.push(format!(
                "{} not passed on, being on no --request{more}: {}",
                if kept.1 == 1 { "1 request was".to_string() } else { format!("{} requests were", kept.1) },
                kept.0.join(", ")
            ));
        }
        let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        told.extend(closed.iter().map(|what| format!("closed: {what}")));
        let not_taken = self.not_taken.lock().unwrap_or_else(|e| e.into_inner());
        told.extend(not_taken.iter().map(|(host, why)| {
            format!(
                "a program did not take the certificate shown for {host} ({why}), so its requests were not sent: it \
                 keeps its own list of authorities, and /run/authorities.pem is the list to give it"
            )
        }));
        told
    }
}

/// What went wrong on one side.
enum Trouble {
    /// The line broke.
    Line,
    Tls(rustls::Error),
}

/// One side of a connection that is read here: the copy's program, or the host.
struct Side {
    tls: Connection,
    socket: TcpStream,
    /// Nothing more comes from it.
    ended: bool,
    /// It was told that nothing more will come.
    told: bool,
}

impl Side {
    fn new(tls: Connection, socket: TcpStream) -> Result<Side, String> {
        socket.set_nonblocking(true).map_err(during("a connection"))?;
        let mut side = Side { tls, socket, ended: false, told: false };
        // What is held for a side is bounded by how this is driven: nothing more is read for it while it has
        // something left to send.
        side.tls.set_buffer_limit(None);
        Ok(side)
    }

    /// Takes what has come and adds what it says, in the clear, to `got`.
    fn read(&mut self, got: &mut Vec<u8>) -> Result<(), Trouble> {
        match self.tls.read_tls(&mut self.socket) {
            Ok(0) => self.ended = true,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => return Ok(()),
            Err(_) => return Err(Trouble::Line),
        }
        if let Err(e) = self.tls.process_new_packets() {
            // The other end is told why, if it still listens.
            let _ = self.tls.write_tls(&mut self.socket);
            return Err(Trouble::Tls(e));
        }
        let mut some = [0u8; 16 << 10];
        loop {
            match self.tls.reader().read(&mut some) {
                Ok(0) => self.ended = true,
                Ok(n) => {
                    got.extend_from_slice(&some[..n]);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                // Gone without a word: what came before it is still good.
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => self.ended = true,
                Err(_) => return Err(Trouble::Line),
            }
            return Ok(());
        }
    }

    /// Sends as much of what is waiting as the line takes now.
    fn write(&mut self) -> Result<(), Trouble> {
        while self.tls.wants_write() {
            match self.tls.write_tls(&mut self.socket) {
                Ok(_) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => break,
                Err(_) => return Err(Trouble::Line),
            }
        }
        Ok(())
    }

    /// What to wait for on this side: something to read, unless the other side still has to send what was read
    /// before, and room to send. Nothing at all is waited for on a file numbered -1.
    /// With `after_its_hello`, nothing is read from this side until the other side has finished saying hello: the
    /// copy's program is not listened to before the host has shown a certificate this machine trusts, so that no
    /// value is put into anything for a host that has not.
    fn waits(&self, other: &Side, after_its_hello: bool) -> libc::pollfd {
        let mut events = 0;
        if !self.ended && !other.tls.wants_write() && !(after_its_hello && other.tls.is_handshaking()) {
            events |= libc::POLLIN;
        }
        if self.tls.wants_write() {
            events |= libc::POLLOUT;
        }
        libc::pollfd { fd: if events == 0 { -1 } else { self.socket.as_raw_fd() }, events, revents: 0 }
    }
}

/// Says no to the copy's program in the words of the protocol it speaks, and ends the connection.
fn refuse(copy: &mut Side, refused: &Refused) {
    // Five seconds in all, for it to finish saying hello and then to hear this.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let drive = |copy: &mut Side, done: &dyn Fn(&Side) -> bool| {
        while !done(copy) && !copy.ended && std::time::Instant::now() < until {
            let events = libc::POLLIN | if copy.tls.wants_write() { libc::POLLOUT } else { 0 };
            let mut wait = [libc::pollfd { fd: copy.socket.as_raw_fd(), events, revents: 0 }];
            // SAFETY: one entry of this function's own.
            if unsafe { libc::poll(wait.as_mut_ptr(), 1, 500) } < 0 {
                break;
            }
            if copy.read(&mut vec![]).is_err() || copy.write().is_err() {
                break;
            }
        }
    };
    // Said before the hello is over, it would be lost: the end of the connection would come first.
    drive(copy, &|copy| !copy.tls.is_handshaking());
    if copy.tls.is_handshaking() {
        return;
    }
    let body = format!("cardboard: {}\n", refused.why);
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        refused.status,
        body.len()
    );
    let _ = copy.tls.writer().write_all(head.as_bytes());
    let _ = copy.tls.writer().write_all(body.as_bytes());
    copy.tls.send_close_notify();
    drive(copy, &|copy| !copy.tls.wants_write());
}

/// Stands between a program in the copy and a host one of the values is for. The program's connection ends here,
/// the first lines of each request are read and the values put in, and the request goes on to the host over a
/// connection of this side's own. What the host answers goes back as it comes. `early` is what the program had sent
/// before this was called.
pub(super) fn between(copy: TcpStream, there: TcpStream, early: &[u8], host: &str, port: u16, secure: &Secure) {
    let begin = || -> Result<(Side, Side), String> {
        let shown = secure.authority.shows(host)?;
        let name = ServerName::try_from(host.to_string()).map_err(during(host))?;
        let ours = ServerConnection::new(shown).map_err(during("TLS"))?;
        let theirs = ClientConnection::new(secure.authority.onward.clone(), name).map_err(during("TLS"))?;
        Ok((Side::new(Connection::Server(ours), copy)?, Side::new(Connection::Client(theirs), there)?))
    };
    let (mut copy, mut there) = match begin() {
        Ok(sides) => sides,
        Err(e) => {
            eprintln!("a connection to {host} could not be read, and was closed: {e}");
            return;
        }
    };
    let not_taken = |why: String| {
        let mut all = secure.not_taken.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(host.to_string()).or_insert(why);
    };
    let mut early = early;
    while !early.is_empty() {
        if copy.tls.read_tls(&mut early).is_err() || copy.tls.process_new_packets().is_err() {
            return;
        }
    }
    let (mut requests, mut asked) = (Requests::new(), false);
    // A program that is shown a certificate it does not take says so, or says nothing and goes, or drops the line.
    let gone = "it ended the connection without a request";
    loop {
        if copy.write().is_err() {
            if !asked {
                not_taken(gone.into());
            }
            return;
        }
        if there.write().is_err() {
            return;
        }
        if copy.ended && !asked {
            return not_taken(gone.into());
        }
        // What one side has ended, the other is told, once everything before it has been said.
        if copy.ended && !there.told {
            there.tls.send_close_notify();
            there.told = true;
            continue;
        }
        if there.ended && !copy.told {
            copy.tls.send_close_notify();
            copy.told = true;
            continue;
        }
        // With the host gone and its last words passed on, nothing more can come of this. With the copy's program
        // gone between two requests, nothing more is asked.
        if (there.ended || (copy.ended && requests.between())) && !copy.tls.wants_write() && !there.tls.wants_write() {
            return;
        }
        let mut wait = [copy.waits(&there, true), there.waits(&copy, false)];
        if wait.iter().all(|w| w.fd < 0) {
            return;
        }
        // An answer is waited for for ten minutes, and half a minute once the program has gone.
        let patience = if copy.ended { 30_000 } else { 600_000 };
        // SAFETY: two entries of this function's own.
        let ready = unsafe { libc::poll(wait.as_mut_ptr(), 2, patience) };
        if ready == 0 || (ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted) {
            return;
        }
        let comes = libc::POLLIN | libc::POLLHUP | libc::POLLERR;
        if wait[0].fd >= 0 && wait[0].events & libc::POLLIN != 0 && wait[0].revents & comes != 0 {
            let mut got = vec![];
            match copy.read(&mut got) {
                Ok(()) => {}
                // The program hung up on what it was shown: it trusts only what it brought along.
                Err(Trouble::Tls(e)) => return not_taken(e.to_string()),
                Err(Trouble::Line) => {
                    if !asked {
                        not_taken(gone.into());
                    }
                    return;
                }
            }
            asked |= !got.is_empty();
            let mut out = vec![];
            let mut first = |raw: &[u8]| {
                let mut names = std::collections::BTreeSet::new();
                // The values for this host as they are now: one that was offered may have been given since the
                // connection began, and is put in from the next request on.
                let keys = secure.secrets.of(host, port);
                let read =
                    first_lines(raw, host, port, &keys, &secure.rules, &mut |name| _ = names.insert(name.to_string()));
                if let Some(each) = &secure.each {
                    let ((method, path), values) = (asked_for(raw), names.iter().cloned().collect::<Vec<String>>());
                    let refused = read.as_ref().err().map(|refused| refused.status);
                    each(&Seen { method: &method, path: &path, host: &place(host, port), refused, values: &values });
                }
                let read = read.map_err(|mut refused| {
                    if let Some(asked) = &refused.on_no_rule {
                        secure.keeps_back(asked.clone());
                        // A refusal says how to ask, where there is somebody to ask.
                        if secure.asks {
                            refused.why = format!(
                                "{asked} is not among the requests this box may make. `cardboard ask request '{asked}' \
                                 --why WORDS` asks for it"
                            );
                        }
                    }
                    refused
                })?;
                let mut put_in = secure.put_in.lock().unwrap_or_else(|e| e.into_inner());
                for name in names {
                    *put_in.entry((name, host.to_string())).or_default() += 1;
                }
                Ok(read)
            };
            if let Err(refused) = requests.take(&got, &mut out, &mut first) {
                return refuse(&mut copy, &refused);
            }
            if there.tls.writer().write_all(&out).is_err() {
                return;
            }
        }
        if wait[1].fd >= 0 && wait[1].events & libc::POLLIN != 0 && wait[1].revents & comes != 0 {
            let mut got = vec![];
            match there.read(&mut got) {
                Ok(()) => {}
                // The host did not show what this machine trusts. The value stays here, and the program is told.
                Err(Trouble::Tls(e)) => {
                    let why =
                        format!("{host} did not show a certificate this machine trusts, so nothing was sent to it: {e}");
                    return refuse(&mut copy, &refused("502 Bad Gateway", why));
                }
                Err(Trouble::Line) => return,
            }
            if copy.tls.writer().write_all(&got).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secrets(words: &[&str]) -> Result<Secrets, String> {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let value = |name: &str| match name {
            "TOKEN" => Some("real value/+".to_string()),
            "OTHER" => Some("another".to_string()),
            "BROKEN" => Some("two\nlines".to_string()),
            _ => None,
        };
        let mut all = Secrets::read(&words, value)?;
        all.stand(|name| Ok(format!("stand-in-for-{}", name.to_ascii_lowercase())))?;
        Ok(all)
    }

    /// The first lines of a request as they are sent on, as text, or the status it was refused with.
    fn sent(request: &str, all: &Secrets) -> Result<(String, Next, Vec<String>), &'static str> {
        let mut used = vec![];
        let keys = all.of("api.example.com", 443);
        let none = Rules::default();
        let read =
            first_lines(request.as_bytes(), "api.example.com", 443, &keys, &none, &mut |name| used.push(name.to_string()));
        read.map(|(lines, next)| (String::from_utf8(lines).unwrap(), next, used)).map_err(|refused| refused.status)
    }

    #[test]
    fn what_a_record_is_told_of_a_request_is_its_method_and_its_path_alone() {
        let told = |raw: &str| asked_for(raw.as_bytes());
        assert_eq!(
            told("GET /repos/me/app?token=abc&x=1 HTTP/1.1\r\nAuthorization: Bearer abc\r\n\r\n"),
            ("GET".into(), "/repos/me/app".into())
        );
        assert_eq!(told("POST /gists HTTP/1.1\r\n\r\nthe body"), ("POST".into(), "/gists".into()));
        // What is no request's first line gives what there is, and nothing is as long as a program likes.
        assert_eq!(told("\r\n"), (String::new(), String::new()));
        assert_eq!(told("JUSTONEWORD"), ("JUSTONEWORD".into(), String::new()));
        let long = told(&format!("{} /{} HTTP/1.1\r\n\r\n", "M".repeat(100), "p".repeat(5000)));
        assert_eq!((long.0.len(), long.1.len()), (32, 1000));
    }

    #[test]
    fn a_secret_names_a_variable_and_its_hosts() {
        let all = secrets(&["TOKEN@api.example.com,*.example.org:8443", "OTHER@other.example.com"]).unwrap();
        assert_eq!(all.variables()[0], ("TOKEN".to_string(), "stand-in-for-token".to_string()));
        assert_eq!(all.of("api.example.com", 443).len(), 1);
        assert_eq!(all.of("deep.example.org", 8443)[0].name, "TOKEN");
        assert!(all.of("deep.example.org", 443).is_empty() && all.of("elsewhere.example.com", 443).is_empty());
        assert!(all.hosts().allows("other.example.com", 443));
        for (word, why) in [
            ("TOKEN", "name a variable and the hosts"),
            ("@api.example.com", "name a variable and the hosts"),
            ("TO KEN@api.example.com", "name a variable and the hosts"),
            ("TOKEN@", "name a variable and the hosts"),
            ("TOKEN@https://api.example.com/", "takes the host alone"),
            ("UNSET@api.example.com", "this shell has no variable UNSET"),
            ("BROKEN@api.example.com", "a line break"),
        ] {
            let said = secrets(&[word]).err().unwrap_or_default();
            assert!(said.contains(why), "{word}: {said}");
        }
        assert!(secrets(&["TOKEN@a.example", "TOKEN@b.example"]).err().unwrap().contains("named twice"));
        let made = stand_in().unwrap();
        assert!(made.len() == 51 && made.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "{made}");
        assert_ne!(made, stand_in().unwrap());
    }

    fn rules(words: &[&str]) -> Result<Rules, String> {
        Rules::read(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_request_is_held_against_the_rules_of_its_host() {
        let all = rules(&["GET api.example.com/repos/me/*", "get,POST api.example.com/gists", "* files.example.com:8443"])
            .unwrap();
        assert!(all.hosts().allows("api.example.com", 443) && !all.hosts().allows("api.example.com", 80));
        assert!(all.hosts().allows("files.example.com", 8443));
        let held =
            |host: &str, port: u16, method: &str, target: &str| all.hold(host, port, method, target).map_err(|r| r.status);
        for (method, target) in [
            ("GET", "/repos/me/app"),
            ("GET", "/repos/me/app/pulls?state=open&x=../.."),
            ("GET", "/repos/me/"),
            ("POST", "/gists"),
            ("GET", "/gists?since=1"),
        ] {
            assert_eq!(held("api.example.com", 443, method, target), Ok(()), "{method} {target}");
        }
        for (method, target) in [
            ("DELETE", "/repos/me/app"),
            ("POST", "/repos/me/app/pulls"),
            ("GET", "/repos/other/app"),
            ("GET", "/repos/me"),
            ("POST", "/gists/1"),
            ("GET", "/"),
        ] {
            assert_eq!(held("api.example.com", 443, method, target), Err("403 Forbidden"), "{method} {target}");
        }
        // Written one way and read another by some servers: held against no rule.
        for target in [
            "/repos/me/../other/app",
            "/repos/me/%2e%2e/other",
            "/repos/me/%2E%2e%2Fother",
            "/repos/me/..%5cother",
            "/repos/me\\..\\other",
            "/repos/me/%252e%252e/other",
            "http://other.example.com/repos/me/app",
            "*",
        ] {
            assert_eq!(held("api.example.com", 443, "GET", target), Err("400 Bad Request"), "{target}");
        }
        // Every method and every path, on its own port. A host and port that no rule names is not held at all.
        assert_eq!(held("files.example.com", 8443, "PUT", "/any/thing"), Ok(()));
        assert_eq!(held("files.example.com", 443, "PUT", "/any/thing"), Ok(()));
        assert_eq!(held("elsewhere.example.com", 443, "DELETE", "/"), Ok(()));
        let why = all.hold("api.example.com", 443, "DELETE", "/repos/me/app?x=1").unwrap_err().why;
        assert!(why.contains("DELETE api.example.com/repos/me/app is not among the requests this box may make"), "{why}");
        assert!(fits(b"/a/*/c", b"/a/b/c") && fits(b"*", b"") && fits(b"/a*", b"/a") && !fits(b"/a/*/c", b"/a/b/d"));
        // A request that fits a rule and asks for another protocol is not passed on: what followed it on the
        // connection would be read by nobody. To a host that no rule names it goes, and is followed no further.
        let upgrade = |host: &str| format!("GET /repos/me/app HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\n\r\n");
        let read = |host: &str| first_lines(upgrade(host).as_bytes(), host, 443, &[], &all, &mut |_| {});
        let refused = read("api.example.com").unwrap_err();
        assert!(refused.status == "403 Forbidden" && refused.why.contains("asks for another protocol"), "{}", refused.why);
        assert_eq!(read("elsewhere.example.com").unwrap().1, Next::Unread);
        // A rule is written back as it reads: an address with colons in it in brackets, with and without a port.
        let written = |rule: &str| rules(&[rule]).unwrap().written().join(" ");
        assert_eq!(written("GET [2001:db8::1]:8443/x"), "GET [2001:db8::1]:8443/x");
        assert_eq!(written("GET [2001:db8::1]/x"), "GET [2001:db8::1]/x");
        assert_eq!(written(&written("get,POST api.example.com:8443")), "GET,POST api.example.com:8443/*");
        // And it holds nothing that moves a terminal.
        assert!(rules(&["GET api.example.com/v1/\u{1b}[2J"]).is_err_and(|why| !why.contains('\u{1b}')));

        for (word, why) in [
            ("api.example.com/x", "name the methods, the host and the path"),
            ("GET https://api.example.com/x", "leave out what stands before the host: `GET api.example.com/x`"),
            ("GET,7 api.example.com/x", "a method is a word such as GET"),
            ("GET *.example.com/x", "is not one host"),
            ("GET /x", "is not one host"),
            ("GET api.example.com:0/x", "is not a port"),
            ("GET api.example.com/x?y=1", "what follows a `?` is not looked at"),
        ] {
            let said = rules(&[word]).err().unwrap_or_default();
            assert!(said.contains(why), "{word}: {said}");
        }
        // The first lines of a request are held as the program wrote them.
        let keys = [];
        let read = |request: &str| first_lines(request.as_bytes(), "api.example.com", 443, &keys, &all, &mut |_| {});
        assert!(read("GET /repos/me/app HTTP/1.1\r\nHost: api.example.com\r\n\r\n").is_ok());
        assert_eq!(
            read("DELETE /repos/me/app HTTP/1.1\r\nHost: api.example.com\r\n\r\n").unwrap_err().status,
            "403 Forbidden"
        );
    }

    #[test]
    fn the_value_is_put_in_where_the_stand_in_is() {
        let all = secrets(&["TOKEN@api.example.com", "OTHER@other.example.com"]).unwrap();
        // In a header, as it is. Another value's stand-in stays what it is: this host is not one of its hosts.
        let request = "GET /user HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer stand-in-for-token\r\n\
                       X-Other: stand-in-for-other\r\n\r\n";
        let (lines, next, used) = sent(request, &all).unwrap();
        assert!(
            lines.contains("\r\nAuthorization: Bearer real value/+\r\n") && lines.contains("X-Other: stand-in-for-other")
        );
        assert_eq!((next, used), (Next::Body(0), vec!["TOKEN".to_string()]));
        // As the password of a name and a password, which are sent in another alphabet.
        let both = base64(b"x-access-token:stand-in-for-token");
        let request = format!("GET / HTTP/1.1\r\nhost: API.example.com:443\r\nauthorization: basic {both}\r\n\r\n");
        let (lines, _, used) = sent(&request, &all).unwrap();
        let word = lines.split("Basic ").nth(1).unwrap().trim();
        assert_eq!(from_base64(word).unwrap(), b"x-access-token:real value/+");
        assert_eq!(used, ["TOKEN"]);
        // In the address, written as an address writes it.
        let (lines, _, _) =
            sent("GET /v1?key=stand-in-for-token&n=1 HTTP/1.1\r\nHost: api.example.com\r\n\r\n", &all).unwrap();
        assert!(lines.starts_with("GET /v1?key=real%20value%2F%2B&n=1 HTTP/1.1\r\n"), "{lines}");
        // A request without the stand-in goes on as it came.
        let plain = "POST /x HTTP/1.1\r\nHost: api.example.com\r\nContent-Length: 12\r\n\r\n";
        assert_eq!(sent(plain, &all).unwrap(), (plain.to_string(), Next::Body(12), vec![]));
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(from_base64("YWI=").unwrap(), b"ab");
    }

    #[test]
    fn a_request_that_can_be_read_in_two_ways_is_not_passed_on() {
        let all = secrets(&["TOKEN@api.example.com"]).unwrap();
        let host = "Host: api.example.com\r\n";
        for (request, status) in [
            // For another name on the same server.
            ("GET / HTTP/1.1\r\nHost: evil.example.com\r\n\r\n".to_string(), "421 Misdirected Request"),
            ("GET / HTTP/1.1\r\n\r\n".to_string(), "421 Misdirected Request"),
            (format!("GET / HTTP/1.1\r\n{host}Host: evil.example.com\r\n\r\n"), "421 Misdirected Request"),
            // Two lengths, a length and pieces, a way of sending that is not read here.
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: 1\r\nContent-Length: 2\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: gzip, chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: +1\r\n\r\n"), "400 Bad Request"),
            // Lines that servers read differently.
            (format!("GET / HTTP/1.1\r\n{host}X-A: 1\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A : 1\r\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A: 1\r\n  and more\r\n\r\n"), "400 Bad Request"),
            (format!("GET /a b HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/2\r\n{host}\r\n"), "400 Bad Request"),
            (format!("CONNECT other.example.com:443 HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
        ] {
            assert_eq!(sent(&request, &all).err(), Some(status), "{request:?}");
        }
        // The same length said twice is one length.
        let twice = format!("POST / HTTP/1.1\r\n{host}Content-Length: 3\r\nContent-Length: 3\r\n\r\n");
        assert_eq!(sent(&twice, &all).unwrap().1, Next::Body(3));
        assert_eq!(sent(&format!("GET /ws HTTP/1.1\r\n{host}Upgrade: websocket\r\n\r\n"), &all).unwrap().1, Next::Unread);
    }

    #[test]
    fn requests_are_followed_one_after_the_other_however_they_are_cut() {
        let all = secrets(&["TOKEN@api.example.com"]).unwrap();
        let keys = all.of("api.example.com", 443);
        let host = "Host: api.example.com\r\nAuthorization: Bearer stand-in-for-token\r\n";
        // A body of a known length that holds the stand-in, a body in pieces with lines after it, and a third request.
        let came = format!(
            "POST /a HTTP/1.1\r\n{host}Content-Length: 18\r\n\r\nstand-in-for-token\
             POST /b HTTP/1.1\r\n{host}Transfer-Encoding: chunked\r\n\r\n5;x=1\r\nhello\r\n3\r\nabc\r\n0\r\nX-After: 1\r\n\r\n\
             GET /c HTTP/1.1\r\n{host}\r\n"
        );
        let want = came.replace("Bearer stand-in-for-token", "Bearer real value/+");
        // Whole, byte by byte, and in pieces of seven.
        for size in [came.len(), 1, 7] {
            let (mut requests, mut out, mut count) = (Requests::new(), vec![], 0);
            for piece in came.as_bytes().chunks(size) {
                let mut first = |raw: &[u8]| {
                    count += 1;
                    first_lines(raw, "api.example.com", 443, &keys, &Rules::default(), &mut |_| {})
                };
                requests.take(piece, &mut out, &mut first).unwrap();
            }
            assert_eq!(String::from_utf8(out).unwrap(), want, "in pieces of {size}");
            assert!(count == 3 && requests.between());
        }
        // The value is put into the first lines and not into a body: what a body says is the program's own.
        assert!(want.contains("\r\n\r\nstand-in-for-token"));
        // First lines without an end, and a piece without a length.
        let mut requests = Requests::new();
        let long = vec![b'a'; MOST + 2];
        let mut first = |raw: &[u8]| first_lines(raw, "api.example.com", 443, &keys, &Rules::default(), &mut |_| {});
        assert_eq!(requests.take(&long, &mut vec![], &mut first).unwrap_err().status, "431 Request Header Fields Too Large");
        let mut requests = Requests::new();
        let odd = format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: chunked\r\n\r\nzz\r\n");
        assert_eq!(requests.take(odd.as_bytes(), &mut vec![], &mut first).unwrap_err().status, "400 Bad Request");
    }
}

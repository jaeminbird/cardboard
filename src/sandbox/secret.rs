//! Values a copy is to use and never to hold.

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
    /// given it.
    given: Arc<std::sync::atomic::AtomicBool>,
    /// Whether its hosts are sent no request without it, and none with another credential beside it.
    only: bool,
}

/// The values of one command.
#[derive(Clone, Default)]
pub struct Secrets(Vec<Secret>);

impl Secrets {
    /// Each word is `NAME@HOST[,HOST]...`: the variable NAME, whose value `value` gives, for these hosts, which are
    /// written as on a list of hosts.
    pub fn read(words: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        Secrets::named("--secret", true, words, value)
    }

    /// The same for values without which no request goes to their hosts, and beside which no other credential does: a program
    /// that brings along a key of somebody else's has no account there to send anything to.
    pub fn only(words: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        let mut all = Secrets::named("--secret-only", true, words, value)?;
        all.0.iter_mut().for_each(|secret| secret.only = true);
        Ok(all)
    }

    /// The same for values that are offered and not given yet: a command in the sandbox holds a stand-in for each
    /// from the start, and the value is put in for its hosts only once the command has asked for that and was given
    /// it.
    pub fn offered(words: &[String], value: impl Fn(&str) -> Option<String>) -> Result<Secrets, String> {
        Secrets::named("--offer", false, words, value)
    }

    /// These values and others as one.
    pub fn and(mut self, others: Secrets) -> Result<Secrets, String> {
        if let Some(twice) = others.0.iter().find(|other| self.0.iter().any(|own| own.name == other.name)) {
            return Err(format!(
                "{} is named by two of --secret, --secret-only and --offer: it is put in from the start, or once it is asked \
                 for, and alone or not; give one of them",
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
            all.push(Secret { name: name.to_string(), stand_in: String::new(), value, hosts, given, only: false });
        }
        Ok(Secrets(all))
    }

    /// Whether a value is put in by now.
    fn is_given(secret: &Secret) -> bool {
        secret.given.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// A value that is offered, by its name: the hosts it is for as they were written, and whether it was given
    /// already.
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

    /// The hosts of the values that are put in: the copy has to be able to reach them.
    pub fn hosts(&self) -> Allow {
        self.0.iter().filter(|s| Secrets::is_given(s)).fold(Allow::default(), |all, s| all.and(&s.hosts))
    }

    /// Each value that is put in, as it was named, for a record: `NAME@HOST,HOST`.
    pub fn written(&self) -> Vec<String> {
        let given = self.0.iter().filter(|s| Secrets::is_given(s));
        given.map(|s| format!("{}@{}", s.name, s.hosts.written().join(","))).collect()
    }

    /// Those among them without which no request goes to their hosts.
    pub fn alone(&self) -> Vec<String> {
        let alone = self.0.iter().filter(|secret| secret.only);
        alone.map(|secret| format!("{}@{}", secret.name, secret.hosts.written().join(","))).collect()
    }

    /// What the copy finds in its variables: each name with its stand-in.
    pub fn variables(&self) -> Vec<(String, String)> {
        self.0.iter().map(|s| (s.name.clone(), s.stand_in.clone())).collect()
    }

    /// Whether a host is sent no request without a value of its own, on whatever port.
    pub fn only_on(&self, host: &str) -> bool {
        self.0.iter().any(|secret| secret.only && secret.hosts.names(host))
    }

    /// The values that are for a host and port.
    fn of(&self, host: &str, port: u16) -> Vec<&Secret> {
        self.0.iter().filter(|s| Secrets::is_given(s) && !s.stand_in.is_empty() && s.hosts.allows(host, port)).collect()
    }
}

/// One kind of request a copy may make: these methods, or any when none is named, to this host and port, for a
/// path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    methods: Vec<String>,
    host: String,
    port: u16,
    /// As it is written, where `*` stands for any run of characters.
    path: String,
}

/// The requests a copy may make to the hosts that are named with them.
#[derive(Clone, Debug, Default)]
pub struct Rules(Arc<RwLock<Vec<Rule>>>);

impl PartialEq for Rules {
    fn eq(&self, other: &Rules) -> bool {
        self.all() == other.all()
    }
}

impl Eq for Rules {}

/// Whether a text is what a pattern describes, in which `*` stands for any run of characters, none included. What
/// stands between two `*` is taken where it first fits: a later place would leave less for what follows.
fn fits(pattern: &[u8], text: &[u8]) -> bool {
    let parts: Vec<&[u8]> = pattern.split(|b| *b == b'*').collect();
    let [first, between @ .., last] = &parts[..] else { return pattern == text };
    let Some(mut rest) = text.strip_prefix(*first).and_then(|rest| rest.strip_suffix(*last)) else { return false };
    for part in between.iter().filter(|part| !part.is_empty()) {
        let Some(at) = rest.windows(part.len()).position(|w| w == *part) else { return false };
        rest = &rest[at + part.len()..];
    }
    true
}

/// Whether a line of a request has nothing in it that one server takes for a space, or for the end of the line, and
/// another does not: no sign that only moves a printer, but for a tab where one may stand.
fn even(line: &[u8], tab: bool) -> bool {
    line.iter().all(|b| (*b >= b' ' && *b != 0x7f) || (tab && *b == b'\t'))
}

/// Whether a word is one that the protocol takes for a method or for the name of a line.
fn a_name(word: &[u8]) -> bool {
    !word.is_empty() && word.iter().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(b))
}

/// The value of a line, without the spaces and tabs around it.
fn trimmed(value: &[u8]) -> &[u8] {
    let space = |b: &u8| matches!(b, b' ' | b'\t');
    let from = value.iter().position(|b| !space(b)).unwrap_or(value.len());
    &value[from..value.iter().rposition(|b| !space(b)).map_or(from, |at| at + 1)]
}

impl Rules {
    /// Each word is `METHODS HOST[:PORT][/PATH]`: `GET api.example.com/v1/*`, `GET,POST example.com:8443/hook`, `*
    /// example.com/public/*`.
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

    /// Whether every request that these allow is one that one of the rules allows. A `*` in the path of these is only
    /// ever met by a `*` of the rule, which takes whatever the first stands for.
    pub fn cover_all_of(&self, these: &Rules) -> bool {
        let own = self.all();
        let methods = |rule: &Rule, one: &Rule| {
            rule.methods.is_empty()
                || (!one.methods.is_empty() && one.methods.iter().all(|method| rule.methods.contains(method)))
        };
        let covers = |rule: &Rule, one: &Rule| {
            (&rule.host, rule.port) == (&one.host, one.port)
                && methods(rule, one)
                && fits(rule.path.as_bytes(), one.path.as_bytes())
        };
        these.all().iter().all(|one| own.iter().any(|rule| covers(rule, one)))
    }

    /// Whether every one of these is among them, as it is written.
    pub fn has(&self, these: &Rules) -> bool {
        let own = self.all();
        these.all().iter().all(|one| own.contains(one))
    }

    /// Each rule as it is written, for a record: `GET,POST api.example.com/v1/*`, with the port where it is not
    /// 443.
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

    /// Holds a request against the rules of its host.
    fn hold(&self, host: &str, port: u16, method: &str, target: &str) -> Result<(), Refused> {
        if !self.cover(host, port) {
            return Ok(());
        }
        let path = target.split('?').next().unwrap_or_default();
        let lower = path.to_ascii_lowercase();
        let odd =
            ["\\", "#", "%2e", "%5c", "%25", "%0", "%1", "%7f", "%u", "%c0", "%c1"].iter().any(|odd| lower.contains(odd));
        let readings = [path.to_string(), path.replace("%2f", "/").replace("%2F", "/")];
        let dots =
            |reading: &String| reading.split('/').any(|part| matches!(part.split([';', '%']).next(), Some("." | "..")));
        let two_ways = odd || readings.iter().any(dots);
        if !path.starts_with('/') || two_ways || !path.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(bad(
                "the request's path could mean another path than the one it is written as, so it is held against no rule and not passed on",
            ));
        }
        let all = self.all();
        let fitting = |reading: &String| {
            all.iter().any(|rule| {
                rule.host == host
                    && rule.port == port
                    && (rule.methods.is_empty() || rule.methods.iter().any(|m| m == method))
                    && fits(rule.path.as_bytes(), reading.as_bytes())
            })
        };
        if readings.iter().all(fitting) {
            return Ok(());
        }
        let asked = format!("{method} {}{path}", place(host, port));
        let why =
            format!("{asked} is not among the requests this box may make. Whoever started it can add --request '{asked}'");
        Err(Refused { on_no_rule: Some(asked), ..refused("403 Forbidden", why) })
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
/// kept in `dir`, beside the sandbox's files, where nothing in the sandbox sees it.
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
    /// That it had no value, or another credential, where one value alone is for its host.
    not_its_own: bool,
}

fn refused(status: &'static str, why: String) -> Refused {
    Refused { status, why, on_no_rule: None, not_its_own: false }
}

fn bad(why: &str) -> Refused {
    refused("400 Bad Request", why.to_string())
}

/// A host as it is written in a rule: with its port, unless that is the usual one.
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

pub(crate) fn from_base64(text: &str) -> Option<Vec<u8>> {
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

/// Every place where `from` stands, changed for `to`.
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

/// The lines that say how long a request is and whom it is for: nothing else may name them or be taken for them.
const SAYS_HOW: [&str; 3] = ["content-length", "transfer-encoding", "host"];

/// The name of a line as servers know it that do not tell a dash from an underscore.
fn known_as(name: &str) -> String {
    name.to_ascii_lowercase().replace('_', "-")
}

/// Whether a line after the last piece of a body is one that may stand there: a name and a value, and no name by which
/// a server that adds such lines to the first ones would take the request for another.
fn may_come_last(line: &[u8]) -> bool {
    let Some(colon) = line.iter().position(|b| *b == b':') else { return false };
    let name = known_as(&String::from_utf8_lossy(&line[..colon]));
    a_name(&line[..colon]) && !SAYS_HOW.contains(&name.as_str()) && !MEANS_ANOTHER.contains(&name.as_str())
}

fn before_the_colon(line: &[u8]) -> String {
    String::from_utf8_lossy(line.split(|b| *b == b':').next().unwrap_or_default()).into_owned()
}

/// Whether a line of a request, or a part of its address, is by its name one in which a host looks for who is asking: by the last
/// word of it that is no number.
fn names_a_credential(name: &str) -> bool {
    const WORDS: [&str; 18] = [
        "auth",
        "authorization",
        "authentication",
        "assertion",
        "key",
        "token",
        "cookie",
        "secret",
        "session",
        "credential",
        "password",
        "passwd",
        "pwd",
        "bearer",
        "jwt",
        "signature",
        "sessid",
        "jsessionid",
    ];
    const WHOLE: [&str; 4] = ["sig", "sign", "hmac", "pass"];
    const IDS: [&str; 2] = ["keyid", "accessid"];
    const NONE: [&str; 13] = [
        "idempotencykey",
        "partitionkey",
        "cachekey",
        "pagetoken",
        "nextpagetoken",
        "paginationtoken",
        "continuationtoken",
        "nexttoken",
        "synctoken",
        "skiptoken",
        "csrftoken",
        "xsrftoken",
        "websocketkey",
    ];
    let name = known_as(name);
    let parts = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|part| !part.is_empty() && *part != "value");
    let counts = |part: &&str| part.trim_start_matches('v').bytes().any(|b| !b.is_ascii_digit());
    let parts: Vec<&str> = parts.filter(counts).map(|part| part.trim_end_matches(|c: char| c.is_ascii_digit())).collect();
    let (last, two) = (parts.last().copied().unwrap_or_default(), parts[parts.len().saturating_sub(2)..].concat());
    let one = last.strip_suffix('s').unwrap_or(last);
    let says = WORDS.iter().any(|word| last.ends_with(word) || one.ends_with(word)) || WHOLE.contains(&last);
    let an_id = IDS.iter().any(|id| last.ends_with(id) || two.ends_with(id));
    name.contains('%') || an_id || says && !NONE.iter().any(|none| last == *none || two == *none)
}

/// The names beside which a value may stand as a password, or as a name, where the other says nothing of who is asking.
const SAYS_NOTHING: [&str; 13] = [
    "",
    "x-access-token",
    "x-oauth-basic",
    "x-token-auth",
    "oauth2",
    "oauth2accesstoken",
    "gitlab-ci-token",
    "__token__",
    "aws",
    "git",
    "user",
    "token",
    "api",
];

/// The words that say of what kind the key after them is.
const KINDS: [&str; 14] = [
    "bearer",
    "token",
    "apikey",
    "api-key",
    "api-token",
    "key",
    "oauth",
    "bot",
    "jwt",
    "pat",
    "ssws",
    "geniekey",
    "deepl-auth-key",
    "basic",
];

/// Whether a line of a request has this stand-in as the whole of what it says of who is asking, where the value is put in for it.
fn is_all_of(stand_in: &str, name: &str, said: &str) -> bool {
    if name == "cookie" {
        let bare = |name: &str| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        return said.split_once('=').is_some_and(|(name, value)| bare(name) && value == stand_in);
    }
    match said.split_once(' ') {
        Some((kind, both)) if kind.eq_ignore_ascii_case("basic") && from_base64(both.trim()).is_some() => {
            if name != "authorization" {
                return false;
            }
            let both = from_base64(both.trim()).and_then(|both| String::from_utf8(both).ok()).unwrap_or_default();
            let (one, other) = both.split_once(':').unwrap_or((&both, ""));
            one == stand_in && SAYS_NOTHING.contains(&other) || other == stand_in && SAYS_NOTHING.contains(&one)
        }
        Some((kind, rest)) => KINDS.contains(&kind.to_ascii_lowercase().as_str()) && rest.trim() == stand_in,
        None => said == stand_in,
    }
}

/// How a request that says nothing of who is asking is answered: as the host would, which is what git and others wait for before
/// they say it.
const ASKS_WHO: &str = "401 Unauthorized";

/// What a request to a host that one value alone is for says of who is asking, as it is read.
struct Asker<'k> {
    keys: &'k [&'k Secret],
    host: &'k str,
    /// Whether the value was there, and whether anything was there that says who is asking.
    is_own: bool,
    is_named: bool,
}

impl Asker<'_> {
    fn of<'k>(keys: &'k [&'k Secret], host: &'k str) -> Option<Asker<'k>> {
        keys.iter().any(|key| key.only).then_some(Asker { keys, host, is_own: false, is_named: false })
    }

    fn no(&self, why: &str) -> Refused {
        let own: Vec<&str> = self.keys.iter().filter(|key| key.only).map(|key| key.name.as_str()).collect();
        let why = format!("{} is sent requests with {} alone, and this one {why}", self.host, own.join(" or "));
        Refused { not_its_own: true, ..refused("403 Forbidden", why) }
    }

    /// Takes in one place that says who is asking, which one of the values has to fill.
    fn holds(&mut self, what: &str, is_all: impl Fn(&str) -> bool) -> Result<(), Refused> {
        self.is_named = true;
        let Some(key) = self.keys.iter().find(|key| is_all(&key.stand_in)) else {
            return Err(self.no(&format!("has {what} with something else in it")));
        };
        self.is_own |= key.only;
        Ok(())
    }

    fn in_the_address(&mut self, target: &str) -> Result<(), Refused> {
        if !target.starts_with('/') {
            return Err(self.no("does not begin its address with the path"));
        }
        for part in target.split_once('?').map_or("", |(_, query)| query).split(['&', ';']) {
            let (name, value) = part.split_once('=').unwrap_or((part, ""));
            if names_a_credential(&as_it_is_read(name)) {
                self.holds("a part of its address that names a key", |own| value == own)?;
            }
        }
        Ok(())
    }

    fn in_a_line(&mut self, name: &str, said: &str) -> Result<(), Refused> {
        let stays = |named: &str| ["keep-alive", "close", "te", ""].contains(&named.trim().to_ascii_lowercase().as_str());
        match names_a_credential(name) {
            _ if name == "connection" && !said.split(',').all(stays) => {
                Err(self.no("names a line that is to be taken out on its way"))
            }
            _ if name == "proxy-authorization" => Err(self.no("has a line, proxy-authorization, which is for no host")),
            true => self.holds(&format!("a line, {name},"), |own| is_all_of(own, &known_as(name), said)),
            false => Ok(()),
        }
    }

    fn at_the_end(&self) -> Result<(), Refused> {
        let lacks = "does not have it where a key is looked for: in a line such as Authorization, or as `key=`";
        match (self.is_own, self.is_named) {
            (true, _) => Ok(()),
            (false, true) => Err(self.no(lacks)),
            (false, false) => Err(Refused { status: ASKS_WHO, ..self.no(lacks) }),
        }
    }
}

/// A name in an address with what is written by its number in it read.
fn as_it_is_read(name: &str) -> String {
    let (mut out, mut rest) = (vec![], name.as_bytes());
    while let Some((first, more)) = rest.split_first() {
        let number = more.get(..2).filter(|_| *first == b'%').and_then(|two| std::str::from_utf8(two).ok());
        match number.and_then(|two| u8::from_str_radix(two, 16).ok()) {
            Some(byte) => (out.push(byte), rest = &more[2..]).1,
            None => (out.push(*first), rest = more).1,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The lines by which some servers take a request for one with another method, or for another path.
const MEANS_ANOTHER: [&str; 6] =
    ["x-http-method-override", "x-http-method", "x-method-override", "x-original-url", "x-original-uri", "x-rewrite-url"];

/// Reads the first lines of a request that is for `host`, puts the values in where their stand-ins are, and says
/// what follows.
fn first_lines(
    raw: &[u8],
    host: &str,
    port: u16,
    keys: &[&Secret],
    rules: &Rules,
    used: &mut dyn FnMut(&str),
) -> Result<(Vec<u8>, Next), Refused> {
    let text = raw.strip_suffix(b"\r\n\r\n").map(|text| &raw[..=text.len()]).ok_or_else(|| bad("the request has no end"))?;
    let mut lines = text.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r"));
    let first = lines.next().flatten().ok_or_else(|| bad("a line of the request does not end as lines of a request do"))?;
    if !even(first, false) {
        return Err(bad("the first line of the request can't be read"));
    }
    let words: Vec<&[u8]> = first.split(|b| *b == b' ').collect();
    let [method, target, version] = words[..] else {
        return Err(bad("the first line of the request is not a method, a path and a version"));
    };
    if ![&b"HTTP/1.1"[..], b"HTTP/1.0"].contains(&version) {
        return Err(bad("only HTTP/1.1 is read here"));
    }
    if !a_name(method) || target.is_empty() {
        return Err(bad("the first line of the request is not a method, a path and a version"));
    }
    if method == b"CONNECT" {
        return Err(bad("a connection through this host to another is not passed on"));
    }
    rules.hold(host, port, &String::from_utf8_lossy(method), &String::from_utf8_lossy(target))?;
    let mut asker = Asker::of(keys, host);
    if let Some(asker) = &mut asker {
        asker.in_the_address(&String::from_utf8_lossy(target))?;
    }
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
    let ruled = rules.cover(host, port) || asker.is_some();
    for line in lines {
        let line = line.ok_or_else(|| bad("a line of the request does not end as lines of a request do"))?;
        let colon = line.iter().position(|b| *b == b':').ok_or_else(|| bad("a line of the request has no name"))?;
        let (name, value) = (&line[..colon], &line[colon + 1..]);
        if !a_name(name) {
            return Err(bad("a line of the request has a name no line of a request has"));
        }
        if !even(value, true) {
            return Err(bad("a line of the request has a sign in it that no line of a request has"));
        }
        let name = String::from_utf8_lossy(name).to_ascii_lowercase();
        let said = String::from_utf8_lossy(trimmed(value)).to_string();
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
            "connection" if said.split(',').any(|named| SAYS_HOW.contains(&known_as(named.trim()).as_str())) => {
                return Err(bad("the request asks for a line to be left out that says how it is to be read"));
            }
            says if says.contains('_') && SAYS_HOW.contains(&known_as(says).as_str()) => {
                return Err(bad("a line of the request has a name that some servers take for another"));
            }
            says if ruled && MEANS_ANOTHER.contains(&known_as(says).as_str()) => {
                let why = format!(
                    "the request has a line, {says}, by which some servers take it for another request than the one it \
                     is written as: to a host whose requests are under rules it is not passed on"
                );
                return Err(refused("403 Forbidden", why));
            }
            _ => {}
        }
        if let Some(asker) = &mut asker {
            asker.in_a_line(&name, &said)?;
        }
        let mut line = line.to_vec();
        for key in keys {
            let stand_in = key.stand_in.as_bytes();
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
    let names = [host.to_string(), format!("{host}:{port}"), format!("[{host}]"), format!("[{host}]:{port}")];
    let for_this_host = match &hosts[..] {
        [one] => names.contains(one),
        _ => false,
    };
    if !for_this_host {
        let why = format!("the request names another host than {host}, which is the one this connection is to");
        return Err(refused("421 Misdirected Request", why));
    }
    if another && ruled {
        let why = "the request asks for another protocol on its connection, after which nothing is read: to a host whose \
                   requests are under rules it is not passed on";
        return Err(refused("403 Forbidden", why.to_string()));
    }
    if let Some(asker) = &asker {
        asker.at_the_end()?;
    }
    if chunked > 0 && version == b"HTTP/1.0" {
        return Err(bad("the request's body is sent in pieces, which the version it names does not have"));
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
    /// So many bytes of a piece.
    InPiece(u64),
    /// The end of line after a piece.
    AfterPiece,
    /// The lines after the last piece, up to an empty one.
    Last,
    Unread,
}

/// The requests of one connection, as they come from the copy in pieces of any length.
pub(super) struct Requests {
    at: At,
    held: Vec<u8>,
    /// How much of what is held was looked through already for the end that is waited for.
    looked: usize,
    /// Whether one value alone is for the host.
    alone: bool,
}

/// No longer than this may the first lines of a request be, and half as long a single line between pieces.
const MOST: usize = 64 << 10;

impl Requests {
    pub(super) fn new() -> Requests {
        Requests { at: At::FirstLines, held: vec![], looked: 0, alone: false }
    }

    /// The same, to a host that one value alone is for, or not: no other key may come last either.
    fn of_one_alone(alone: bool) -> Requests {
        Requests { alone, ..Requests::new() }
    }

    /// Whether the copy has sent a whole number of requests so far, with nothing begun.
    fn between(&self) -> bool {
        matches!(self.at, At::FirstLines | At::Unread) && self.held.is_empty()
    }

    /// Takes what came from the copy, and adds to `out` what is to go on to the host.
    fn take(&mut self, more: &[u8], out: &mut Vec<u8>, first: &mut dyn FnMut(&[u8]) -> Sent) -> Result<(), Refused> {
        self.held.extend_from_slice(more);
        let mut at = 0;
        let mut looked = std::mem::take(&mut self.looked);
        let end_of = |held: &[u8], at: usize, looked: usize, end: &[u8]| {
            let from = at.max((at + looked).saturating_sub(end.len() - 1));
            held[from..].windows(end.len()).position(|w| w == end).map(|found| from + found + end.len())
        };
        loop {
            let rest = self.held.len() - at;
            match self.at {
                At::Unread => {
                    out.extend_from_slice(&self.held[at..]);
                    at = self.held.len();
                    break;
                }
                At::FirstLines => {
                    let Some(end) = end_of(&self.held, at, std::mem::take(&mut looked), b"\r\n\r\n") else {
                        if rest > MOST {
                            return Err(refused(
                                "431 Request Header Fields Too Large",
                                "the request's first lines are longer than is read here".into(),
                            ));
                        }
                        self.looked = rest;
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
                        (_, 0) => At::AfterPiece,
                        (_, left) => At::InPiece(left),
                    };
                }
                At::AfterPiece => {
                    if rest < 2 {
                        break;
                    }
                    if &self.held[at..at + 2] != b"\r\n" {
                        return Err(bad("a piece of the request's body does not end where it says it does"));
                    }
                    out.extend_from_slice(b"\r\n");
                    at += 2;
                    self.at = At::Piece;
                }
                At::Piece | At::Last => {
                    let Some(end) = end_of(&self.held, at, std::mem::take(&mut looked), b"\r\n") else {
                        if rest > MOST / 2 {
                            return Err(bad("a line between the pieces of the request's body is longer than is read here"));
                        }
                        self.looked = rest;
                        break;
                    };
                    let text = &self.held[at..end - 2];
                    if !even(text, true) {
                        return Err(bad("a line between the pieces of the request's body has a sign in it that none has"));
                    }
                    out.extend_from_slice(&self.held[at..end]);
                    at = end;
                    if self.at == At::Last {
                        if text.is_empty() {
                            self.at = At::FirstLines;
                        } else if !may_come_last(text) || self.alone && names_a_credential(&before_the_colon(text)) {
                            return Err(bad("a line after the request's body is one that may not stand there"));
                        }
                        continue;
                    }
                    let length = text.split(|b| *b == b';').next().unwrap_or_default();
                    let digits = |l: &&str| (1..=15).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_hexdigit());
                    let length = std::str::from_utf8(length).ok().filter(digits);
                    let length = length.and_then(|l| u64::from_str_radix(l, 16).ok());
                    self.at = match length.ok_or_else(|| bad("a piece of the request's body does not say how long it is"))? {
                        0 => At::Last,
                        n => At::InPiece(n),
                    };
                }
            }
        }
        self.held.drain(..at);
        Ok(())
    }
}

/// Who signs for the hosts of the values, for one command in one copy.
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

/// The variables in which programs ask for that list: OpenSSL and what is built on it, curl, git, Python's
/// requests, Node, cargo, pip, the AWS tools and Deno.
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

/// The cryptography under every connection that is read here.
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
/// what was done with it here.
#[derive(Debug, PartialEq, Eq)]
pub struct Seen<'a> {
    /// The method and the path as the program wrote them, each cut at a length a record can hold.
    pub method: &'a str,
    pub path: &'a str,
    /// The host, with its port where that is not 443.
    pub host: &'a str,
    /// The status it was refused with here.
    pub refused: Option<&'a str>,
    /// The names of the values that were put into it.
    pub values: &'a [String],
    /// What the host answered, when this is told for the second time, of a request that was told of before.
    pub answered: Option<u16>,
}

/// Reads along what a host answers, for the status of each answer and nothing else. Each is followed to its end, and
/// from where it can't be told which request an answer is to, none is said any more.
#[derive(Default)]
struct Answers {
    at: Answer,
    /// The method and the path of the request that is being answered.
    to: (String, String),
    /// What came of lines that have not ended.
    held: Vec<u8>,
}

/// Where in an answer what comes next belongs.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// No request waits for an answer.
    #[default]
    None,
    Head,
    Body(u64),
    /// The line that says how long the next piece is, a piece with its line break, and the lines after the last.
    Piece,
    InPiece(u64),
    Last,
    /// It can't be told, or nothing after this is an answer to a request.
    Lost,
}

impl Answers {
    fn sent(&mut self, method: String, path: String) {
        self.at = if self.at == Answer::None { Answer::Head } else { Answer::Lost };
        self.to = (method, path);
    }

    /// Takes what came from the host, and says the status of an answer whose head is whole with it.
    fn came(&mut self, mut got: &[u8]) -> Option<(String, String, u16)> {
        let mut told = None;
        while !got.is_empty() && self.at != Answer::Lost {
            if let Answer::Body(left) | Answer::InPiece(left) = self.at {
                let some = left.min(got.len() as u64);
                got = &got[some as usize..];
                self.at = match (self.at, left - some) {
                    (Answer::Body(_), 0) => Answer::None,
                    (Answer::Body(_), left) => Answer::Body(left),
                    (_, 0) => Answer::Piece,
                    (_, left) => Answer::InPiece(left),
                };
                continue;
            }
            if self.at == Answer::None {
                self.at = Answer::Lost;
                break;
            }
            let ends: &[u8] = if self.at == Answer::Head { b"\r\n\r\n" } else { b"\r\n" };
            let some = got.iter().position(|byte| *byte == b'\n').map_or(got.len(), |at| at + 1);
            if self.held.len() + some > MOST {
                self.at = Answer::Lost;
                break;
            }
            self.held.extend_from_slice(&got[..some]);
            got = &got[some..];
            if !self.held.ends_with(ends) {
                continue;
            }
            let lines = std::mem::take(&mut self.held);
            let (next, status) = self.after(&lines[..lines.len() - ends.len()]);
            self.at = next;
            told = status.map(|status| (self.to.0.clone(), self.to.1.clone(), status)).or(told);
        }
        if self.at == Answer::Lost {
            self.held = vec![];
        }
        told
    }

    /// What comes after these lines, and the status when they are the head of an answer that is no word beforehand.
    fn after(&self, lines: &[u8]) -> (Answer, Option<u16>) {
        let long = |text: &[u8], base: u32| {
            let text = std::str::from_utf8(text).ok()?.trim_matches([' ', '\t']);
            let digits = (1..=15).contains(&text.len()) && text.chars().all(|digit| digit.is_digit(base));
            u64::from_str_radix(text, base).ok().filter(|_| digits)
        };
        match self.at {
            Answer::Last => (if lines.is_empty() { Answer::None } else { Answer::Last }, None),
            Answer::Piece => match long(lines.split(|byte| *byte == b';').next().unwrap_or_default(), 16) {
                Some(0) => (Answer::Last, None),
                Some(length) => (Answer::InPiece(length + 2), None),
                None => (Answer::Lost, None),
            },
            Answer::Head => {
                let whole = |line| <[u8]>::strip_suffix(line, b"\r").unwrap_or(line);
                let bare = lines.iter().enumerate().any(|(at, byte)| *byte == b'\n' && (at == 0 || lines[at - 1] != b'\r'));
                let mut lines = lines.split(|byte| *byte == b'\n').map(whole);
                let first = lines.next().unwrap_or_default();
                let said = first.strip_prefix(b"HTTP/1.1 ").or(first.strip_prefix(b"HTTP/1.0 "));
                let said = said.filter(|said| said.get(3).is_none_or(|next| *next == b' '));
                let Some(status) = said.and_then(|said| long(said.get(..3)?, 10)).filter(|status| *status >= 100) else {
                    return (Answer::Lost, None);
                };
                let status = status as u16;
                let (mut length, mut pieces, mut odd) = (None, false, bare);
                for line in lines {
                    let Some(colon) = line.iter().position(|byte| *byte == b':') else {
                        odd = true;
                        continue;
                    };
                    let (name, value) = (line[..colon].to_ascii_lowercase(), &line[colon + 1..]);
                    match &name[..] {
                        b"content-length" => {
                            let says = long(value, 10);
                            odd |= says.is_none() || length.is_some_and(|before| Some(before) != says);
                            length = says;
                        }
                        b"transfer-encoding" => {
                            odd |= pieces || !value.trim_ascii().eq_ignore_ascii_case(b"chunked");
                            pieces = true;
                        }
                        _ => odd |= name.trim_ascii().len() != name.len(),
                    }
                }
                match status {
                    101 => (Answer::Lost, Some(status)),
                    100..200 if odd => (Answer::Lost, None),
                    100..200 => (Answer::Head, None),
                    _ if odd || pieces && length.is_some() => (Answer::Lost, Some(status)),
                    204 | 304 => (Answer::None, Some(status)),
                    _ if self.to.0 == "HEAD" => (Answer::None, Some(status)),
                    _ if pieces => (Answer::Piece, Some(status)),
                    _ => match length {
                        Some(0) => (Answer::None, Some(status)),
                        Some(length) => (Answer::Body(length), Some(status)),
                        None => (Answer::Lost, Some(status)),
                    },
                }
            }
            _ => (Answer::Lost, None),
        }
    }
}

/// Who is told of each request.
pub type Each = dyn Fn(&Seen) + Send + Sync;

/// The method and the path in the first line of a request, for a record: without what follows a `?`, and no longer
/// than a line of a record should be.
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
    /// The requests that said nothing of who is asking where one value alone is for the host, by the host.
    unnamed: Mutex<BTreeMap<String, u64>>,
    /// The hosts for which a program in the copy would not take this side's certificate.
    not_taken: Mutex<BTreeMap<String, String>>,
    /// The hosts to which a request was read, for which some program took it.
    taken: Mutex<std::collections::BTreeSet<String>>,
}

/// Why a program is thought not to take a certificate where it says nothing of it: as likely it had no use for the connection.
const NO_REQUEST: &str = "it ended the connection without a request";

/// Whether requests can be read on this machine at all: whether it has a list of the authorities it trusts, to tell
/// a host from a stranger by.
pub fn readable() -> bool {
    Authority::new().is_ok()
}

impl Secure {
    pub fn new(secrets: &Secrets, rules: &Rules) -> Result<Secure, String> {
        let (secrets, rules, authority) = (secrets.clone(), rules.clone(), Authority::new()?);
        let (put_in, unnamed, not_taken) = (Mutex::default(), Mutex::default(), Mutex::default());
        let (kept_back, closed, taken) = (Mutex::default(), Mutex::default(), Mutex::default());
        Ok(Secure {
            secrets,
            rules,
            authority,
            each: None,
            asks: false,
            put_in,
            unnamed,
            not_taken,
            taken,
            kept_back,
            closed,
        })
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

    /// Notes a request that was not passed on, for the end.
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
    /// rules, and the copy's program begins as an encrypted connection does.
    pub(super) fn reads(&self, host: &str, port: u16, client: &TcpStream, early: &[u8]) -> Reads {
        let keys = self.secrets.of(host, port);
        let (only, only_on) = (keys.iter().any(|key| key.only), self.secrets.only_on(host));
        let ruled = self.rules.cover(host, port) || only;
        if !ruled && self.ruled(host) || only_on && !only {
            let by = if only_on { "--secret-only" } else { "--request" };
            self.closes(format!("a connection to {host}:{port}, which is not a port that its {by} names"));
            return Reads::Refuses;
        }
        if !ruled && keys.is_empty() {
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
                self.closes(format!("a connection to {host}:{port} that was not encrypted, so that nothing on it could be held against what may be sent there"));
                Reads::Refuses
            }
        }
    }

    /// Whether any rule names this host, or one value alone is for it, on whatever port.
    pub(super) fn ruled(&self, host: &str) -> bool {
        self.rules.names().iter().any(|name| name == host) || self.secrets.only_on(host)
    }

    /// Notes a connection that was closed unread, for the end.
    pub(super) fn closes(&self, what: String) {
        let mut closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        if closed.len() < 20 {
            closed.insert(what);
        }
    }

    /// The hosts for which a certificate was not taken, each with why, but for those where that is a guess and others took it.
    fn not_taken(&self) -> BTreeMap<String, String> {
        let mut all = self.not_taken.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|host, why| why != NO_REQUEST || !taken.contains(host));
        all
    }

    /// The same as `told`, as numbers and names.
    pub fn counted(&self) -> Counted {
        let put_in = self.put_in.lock().unwrap_or_else(|e| e.into_inner());
        let kept = self.kept_back.lock().unwrap_or_else(|e| e.into_inner());
        let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
        let not_taken = self.not_taken();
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
        let unnamed = self.unnamed.lock().unwrap_or_else(|e| e.into_inner());
        let never = unnamed.iter().filter(|(host, _)| !put_in.keys().any(|(_, to)| to == *host));
        told.extend(never.map(|(host, n)| {
            let requests = crate::count::of(*n as usize, "request");
            format!(
                "{requests} to {host} had its value in no place where a key is looked for, such as a line Authorization, and was answered \
                 with 401: with --secret-only it is sent nothing else"
            )
        }));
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
        let not_taken = self.not_taken();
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
    /// before, and room to send.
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
    drive(copy, &|copy| !copy.tls.is_handshaking());
    if copy.tls.is_handshaking() {
        return;
    }
    let body = format!("cardboard: {}\n", refused.why);
    let head = format!(
        "HTTP/1.1 {}\r\n{}Content-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        refused.status,
        if refused.status == ASKS_WHO { "WWW-Authenticate: Basic realm=\"cardboard\"\r\n" } else { "" },
        body.len()
    );
    let _ = copy.tls.writer().write_all(head.as_bytes());
    let _ = copy.tls.writer().write_all(body.as_bytes());
    copy.tls.send_close_notify();
    drive(copy, &|copy| !copy.tls.wants_write());
}

/// Stands between a program in the copy and a host one of the values is for.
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
        let known = all.entry(host.to_string()).or_insert_with(|| why.clone());
        if known == NO_REQUEST {
            *known = why;
        }
    };
    let mut early = early;
    while !early.is_empty() {
        if copy.tls.read_tls(&mut early).is_err() || copy.tls.process_new_packets().is_err() {
            return;
        }
    }
    let (mut requests, mut asked, mut answers) =
        (Requests::of_one_alone(secure.secrets.only_on(host)), false, Answers::default());
    loop {
        if copy.write().is_err() {
            if !asked {
                not_taken(NO_REQUEST.into());
            }
            return;
        }
        if there.write().is_err() {
            return;
        }
        if copy.ended && !asked {
            return not_taken(NO_REQUEST.into());
        }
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
        if (there.ended || (copy.ended && requests.between())) && !copy.tls.wants_write() && !there.tls.wants_write() {
            return;
        }
        let mut wait = [copy.waits(&there, true), there.waits(&copy, false)];
        if wait.iter().all(|w| w.fd < 0) {
            return;
        }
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
                Err(Trouble::Tls(e)) => return not_taken(e.to_string()),
                Err(Trouble::Line) => {
                    if !asked {
                        not_taken(NO_REQUEST.into());
                    }
                    return;
                }
            }
            if !asked && !got.is_empty() {
                asked = true;
                secure.taken.lock().unwrap_or_else(|e| e.into_inner()).insert(host.to_string());
            }
            let (mut out, mut read_now) = (vec![], vec![]);
            let mut first = |raw: &[u8]| {
                let mut names = std::collections::BTreeSet::new();
                let keys = secure.secrets.of(host, port);
                let read =
                    first_lines(raw, host, port, &keys, &secure.rules, &mut |name| _ = names.insert(name.to_string()));
                read_now.push((asked_for(raw), names.iter().cloned().collect::<Vec<String>>()));
                let read = read.map_err(|mut refused| {
                    if refused.status == ASKS_WHO {
                        *secure.unnamed.lock().unwrap_or_else(|e| e.into_inner()).entry(host.to_string()).or_default() += 1;
                    } else if refused.not_its_own {
                        let place = place(host, port);
                        secure.closes(format!("a request to {place} with another key than the one value that is for it"));
                    }
                    if let Some(asked) = &refused.on_no_rule {
                        secure.keeps_back(asked.clone());
                        if secure.asks {
                            refused.why = format!(
                                "{asked} is not among the requests this box may make. `cardboard ask request '{asked}' \
                                 --why WORDS` asks for it"
                            );
                        }
                    }
                    refused
                })?;
                Ok(read)
            };
            let taken = requests.take(&got, &mut out, &mut first);
            let refused = taken.as_ref().err().map(|refused| refused.status);
            for ((method, path), values) in read_now {
                if let Some(each) = &secure.each {
                    let host = &place(host, port);
                    each(&Seen { method: &method, path: &path, host, refused, values: &values, answered: None });
                }
                if refused.is_none() {
                    let mut put_in = secure.put_in.lock().unwrap_or_else(|e| e.into_inner());
                    for name in values {
                        *put_in.entry((name, host.to_string())).or_default() += 1;
                    }
                    answers.sent(method, path);
                }
            }
            if let Err(refused) = taken {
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
                Err(Trouble::Tls(e)) => {
                    let why =
                        format!("{host} did not show a certificate this machine trusts, so nothing was sent to it: {e}");
                    return refuse(&mut copy, &refused("502 Bad Gateway", why));
                }
                Err(Trouble::Line) => return,
            }
            let answered = answers.came(&got);
            let gone = copy.tls.writer().write_all(&got).is_err() || answered.is_some() && copy.write().is_err();
            if let (Some(each), Some((method, path, status))) = (&secure.each, answered) {
                let host = &place(host, port);
                each(&Seen { method: &method, path: &path, host, refused: None, values: &[], answered: Some(status) });
            }
            if gone {
                return;
            }
        }
    }
}

#[cfg(test)]
mod hidden;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_of_an_answer_is_told_of_the_request_it_is_to_or_not_at_all() {
        let all = |steps: &[&str], size: usize| -> Vec<(String, u16)> {
            let (mut answers, mut told) = (Answers::default(), vec![]);
            for step in steps {
                match step.strip_prefix('>') {
                    Some(asked) => {
                        let (method, path) = asked.split_once(' ').unwrap_or(("GET", asked));
                        answers.sent(method.into(), path.into());
                    }
                    None => {
                        for some in step.as_bytes().chunks(size) {
                            told.extend(answers.came(some).map(|(_, path, status)| (path, status)));
                        }
                    }
                }
            }
            told
        };
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok";
        let pieces =
            "HTTP/1.1 201 Made\r\nTransfer-Encoding: chunked\r\n\r\n11;x=y\r\nHTTP/1.1 500 \r\n\r\n\r\n0\r\nA: b\r\n\r\n";
        let long = format!("HTTP/1.1 200 OK\r\nA: {}\r\n\r\n", "x".repeat(MOST));
        let lines = "HTTP/1.1 200 K\r\n".repeat(64);
        let given = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", lines.len());
        let one: &[(&str, u16)] = &[("/a", 200)];
        for size in [1, 2, 3, 7, 16, 4096] {
            for (steps, want) in [
                (vec![">/a", ok, ">/b", "HTTP/1.1 404\r\nContent-Length: 0\r\n\r\n"], &[("/a", 200), ("/b", 404)][..]),
                (vec![">/a", pieces, ">/b", ok, ">/c", pieces], &[("/a", 201), ("/b", 200), ("/c", 201)]),
                (vec![">HEAD /a", "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n", ">/b", ok], &[("/a", 200), ("/b", 200)]),
                (
                    vec![">/a", "HTTP/1.1 204 No\r\n\r\n", ">/b", "HTTP/1.1 304 No\r\nContent-Length: 9\r\n\r\n", ">/c", ok],
                    &[("/a", 204), ("/b", 304), ("/c", 200)],
                ),
                (vec![">/a", "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 103 Early\r\nLink: x\r\n\r\n", ok], one),
                (vec![">/a", "HTTP/1.1 101 Switching\r\n\r\n", ok, ">/b", ok], &[("/a", 101)]),
                (vec![">/a", "HTTP/1.0 200 OK\r\n\r\nuntil the end", ">/b", ok], one),
                (vec![">/a", ">/b", ok, ok, ">/c", ok], &[]),
                (vec![">/a", &given, &lines[..512], ">DELETE /b", &lines[512..], ok], one),
                (
                    vec![">/a", &given, &lines, ">/b", "HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n"],
                    &[("/a", 200), ("/b", 403)],
                ),
                (vec![">/a", ok, ok, ">/b", ok], one),
                (
                    vec![
                        ">HEAD /a",
                        "HTTP/1.1 200 OK\r\n\r\nHTTP/1.1 200 ",
                        ">/b",
                        "HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n",
                    ],
                    one,
                ),
                (
                    vec![
                        ">/a",
                        "HTTP/1.1 100 Continue\n\nHTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nHTTP/1.1 500 X\r\n\r\n",
                    ],
                    &[],
                ),
                (vec![">/a", "HTTP/1.1 200 OK\nContent-Length: 2\r\n\r\nok", ">/b", ok], one),
                (vec![">/a", "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n", ok, ">/b", ok], one),
                (
                    vec![">/a", "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n", ok, ">/b", ok],
                    one,
                ),
                (vec![">/a", "HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n", ">/b", ok], one),
                (vec![">/a", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", ">/b", ok], one),
                (vec![">/a", &long, ok, ">/b", ok], &[]),
            ] {
                let want: Vec<(String, u16)> = want.iter().map(|(path, status)| (path.to_string(), *status)).collect();
                assert_eq!(all(&steps, size), want, "in pieces of {size}: {:.200}", format!("{steps:?}"));
            }
            for odd in [
                "HTTP/1.1 2000 OK\r\n\r\n",
                "HTTP/1.1 20\r\n\r\n",
                "HTTP/1.1 +20 x\r\n\r\n",
                "HTTP/2 200\r\n\r\n",
                "\r\n\r\n",
            ] {
                assert_eq!(all(&[">/a", odd, ok], size), [], "{odd:?}");
            }
        }
    }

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
            ("GET", "/repos/me/app/compare/main...branch"),
            ("GET", "/repos/me/.well-known/..x"),
            ("GET", "/repos/me/@types%2fnode"),
            ("GET", "/repos/me/a%2Fb/c"),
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
            ("GET", "/repos%2fme%2fapp"),
        ] {
            assert_eq!(held("api.example.com", 443, method, target), Err("403 Forbidden"), "{method} {target}");
        }
        for target in [
            "/repos/me/../other/app",
            "/repos/me/%2e%2e/other",
            "/repos/me/%2E%2e%2Fother",
            "/repos/me/..%5cother",
            "/repos/me\\..\\other",
            "/repos/me/%252e%252e/other",
            "/repos/me#/other",
            "/repos/me/%00/other",
            "/repos/me/./other",
            "/repos/me/..;a=b/other",
            "/repos/me/..%3bx/other",
            "/repos/me/..%20/other",
            "/repos/me/..%2fother",
            "/repos/me/%u002e%u002e/other",
            "/repos/me/%c0%ae/other",
            "/repos/me/\u{a0}other",
            "http://other.example.com/repos/me/app",
            "*",
        ] {
            assert_eq!(held("api.example.com", 443, "GET", target), Err("400 Bad Request"), "{target}");
        }
        assert_eq!(held("files.example.com", 8443, "PUT", "/any/thing"), Ok(()));
        assert_eq!(held("files.example.com", 443, "PUT", "/any/thing"), Ok(()));
        assert_eq!(held("elsewhere.example.com", 443, "DELETE", "/"), Ok(()));
        let why = all.hold("api.example.com", 443, "DELETE", "/repos/me/app?x=1").unwrap_err().why;
        assert!(why.contains("DELETE api.example.com/repos/me/app is not among the requests this box may make"), "{why}");
        let began = std::time::Instant::now();
        assert!(!fits(b"/r/*/*/*/*/pulls", "/r/".chars().chain("/x".repeat(30_000).chars()).collect::<String>().as_bytes()));
        assert!(!fits("*a".repeat(20_000).as_bytes(), "a".repeat(19_999).as_bytes()));
        assert!(began.elapsed().as_secs() < 20, "a path the box chose kept this side busy for {:?}", began.elapsed());
        for (pattern, path, want) in [
            ("/a*b*c", "/abbcbc", true),
            ("/a*b*c", "/abbcb", false),
            ("**", "", true),
            ("", "", true),
            ("", "/", false),
            ("*/x", "/x/x/y", false),
        ] {
            assert_eq!(fits(pattern.as_bytes(), path.as_bytes()), want, "{pattern} {path}");
        }
        assert!(fits(b"/a/*/c", b"/a/b/c") && fits(b"*", b"") && fits(b"/a*", b"/a") && !fits(b"/a/*/c", b"/a/b/d"));
        let upgrade = |host: &str| format!("GET /repos/me/app HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\n\r\n");
        let read = |host: &str| first_lines(upgrade(host).as_bytes(), host, 443, &[], &all, &mut |_| {});
        let refused = read("api.example.com").unwrap_err();
        assert!(refused.status == "403 Forbidden" && refused.why.contains("asks for another protocol"), "{}", refused.why);
        assert_eq!(read("elsewhere.example.com").unwrap().1, Next::Unread);
        let other = |host: &str, line: &str| {
            let request = format!("GET /repos/me/app HTTP/1.1\r\nHost: {host}\r\n{line}: DELETE\r\n\r\n");
            first_lines(request.as_bytes(), host, 443, &[], &all, &mut |_| {}).err().map(|refused| refused.status)
        };
        assert_eq!(other("api.example.com", "X-HTTP-Method-Override"), Some("403 Forbidden"));
        assert_eq!(other("api.example.com", "x-original-url"), Some("403 Forbidden"));
        assert_eq!(other("api.example.com", "X_HTTP_Method_Override"), Some("403 Forbidden"));
        assert_eq!(other("elsewhere.example.com", "X-HTTP-Method-Override"), None);
        let written = |rule: &str| rules(&[rule]).unwrap().written().join(" ");
        assert_eq!(written("GET [2001:db8::1]:8443/x"), "GET [2001:db8::1]:8443/x");
        assert_eq!(written("GET [2001:db8::1]/x"), "GET [2001:db8::1]/x");
        assert_eq!(written(&written("get,POST api.example.com:8443")), "GET,POST api.example.com:8443/*");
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
        let request = "GET /user HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer stand-in-for-token\r\n\
                       X-Other: stand-in-for-other\r\n\r\n";
        let (lines, next, used) = sent(request, &all).unwrap();
        assert!(
            lines.contains("\r\nAuthorization: Bearer real value/+\r\n") && lines.contains("X-Other: stand-in-for-other")
        );
        assert_eq!((next, used), (Next::Body(0), vec!["TOKEN".to_string()]));
        let both = base64(b"x-access-token:stand-in-for-token");
        let request = format!("GET / HTTP/1.1\r\nhost: API.example.com:443\r\nauthorization: basic {both}\r\n\r\n");
        let (lines, _, used) = sent(&request, &all).unwrap();
        let word = lines.split("Basic ").nth(1).unwrap().trim();
        assert_eq!(from_base64(word).unwrap(), b"x-access-token:real value/+");
        assert_eq!(used, ["TOKEN"]);
        let (lines, _, _) =
            sent("GET /v1?key=stand-in-for-token&n=1 HTTP/1.1\r\nHost: api.example.com\r\n\r\n", &all).unwrap();
        assert!(lines.starts_with("GET /v1?key=real%20value%2F%2B&n=1 HTTP/1.1\r\n"), "{lines}");
        let plain = "POST /x HTTP/1.1\r\nHost: api.example.com\r\nContent-Length: 12\r\n\r\n";
        assert_eq!(sent(plain, &all).unwrap(), (plain.to_string(), Next::Body(12), vec![]));
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(from_base64("YWI=").unwrap(), b"ab");
    }

    /// What a program brings along to have somebody else's account at the host is not passed on, in whatever way it is written.
    #[test]
    fn a_host_that_is_for_one_account_alone_is_sent_no_request_without_its_value_or_with_another_beside_it() {
        let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let value = |name: &str| Some(format!("value-of-{name}"));
        let mut all = Secrets::only(&words(&["TOKEN@api.example.com"]), value).unwrap();
        all = all.and(Secrets::read(&words(&["OTHER@api.example.com"]), value).unwrap()).unwrap();
        all.stand(|name| Ok(format!("stand-in-for-{}", name.to_ascii_lowercase()))).unwrap();
        assert!(all.only_on("api.example.com") && all.of("api.example.com", 443).iter().any(|secret| secret.only));
        let (own, other) = ("stand-in-for-token", "stand-in-for-other");
        let pair = |name: &str, word: &str| format!("Basic {}", base64(format!("{name}:{word}").as_bytes()));
        let request = |target: &str, lines: &[&str]| {
            let lines: String = lines.iter().map(|line| format!("{line}\r\n")).collect();
            sent(&format!("GET {target} HTTP/1.1\r\nHost: api.example.com\r\n{lines}\r\n"), &all)
        };
        for (target, lines) in [
            ("/v1", vec![format!("Authorization: Bearer {own}")]),
            ("/v1?x=1", vec![format!("X-Api-Key: {own}"), "Idempotency-Key: 17".into(), "X-Session-Id: 4".into()]),
            ("/v1", vec![format!("Authorization:  token   {own} "), format!("X-App-Token: {other}")]),
            ("/v1", vec![format!("authorization: {}", pair("x-access-token", own))]),
            ("/v1", vec![format!("Authorization: {}", pair(own, ""))]),
            ("/v1", vec![format!("Cookie: session={own}")]),
            ("/v1?nextPageToken=4", vec![format!("Authorization: SSWS {own}"), "X-Claude-Code-Session-Id: 4".into()]),
            ("/v1", vec![format!("Authorization: Basic {own}")]),
            ("/v1?a=1&key=stand-in-for-token&b", vec![]),
            (
                "/v1?pageToken=4&continuation-token=a&author=me",
                vec![format!("npm-auth-type: web\r\nAuthorization: Bearer {own}")],
            ),
            (
                "/v1",
                vec![
                    format!("Authorization: {}", pair("aws", own)),
                    "Connection: keep-alive, TE".into(),
                    "X-Csrf-Token: 1".into(),
                ],
            ),
        ] {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let (passed, _, used) = request(target, &lines).unwrap_or_else(|e| panic!("{target} {lines:?}: {e}"));
            let basic = passed.split_once("Basic ").and_then(|(_, word)| from_base64(word.lines().next()?));
            let passed = passed + &String::from_utf8(basic.unwrap_or_default()).unwrap();
            assert!(passed.contains("value-of-TOKEN") && !passed.contains(own), "{passed}");
            assert!(used.contains(&"TOKEN".to_string()), "{target} {lines:?}");
        }
        let with_own = format!("Authorization: Bearer {own}");
        for (target, lines) in [
            ("/v1", vec!["Authorization: Bearer theirs".to_string()]),
            ("/v1?AWSAccessKeyId=theirs&Signature=s&Expires=1", vec![format!("X-Foo-Token: {own}")]),
            ("/v1?GoogleAccessId=theirs&Expires=1", vec![format!("X-Foo-Token: {own}")]),
            ("/v1?sv=1&sig=theirs", vec![format!("X-Foo-Token: {own}")]),
            ("/v1?X-Amz-Credential=theirs", vec![with_own.clone()]),
            ("/v1?%u006bey=theirs", vec![with_own.clone()]),
            ("/v1", vec![format!("Proxy-Authorization: Bearer {own}")]),
            ("/v1", vec![format!("X-Api-Key: {own}"), "Connection: X-Api-Key".into()]),
            ("/v1", vec![format!("Authorization: Basic\t{}", base64(format!(":{own}").as_bytes()))]),
            ("/v1", vec![format!("X-Authorization: {}", pair("", own))]),
            ("/v1", vec![format!("Authorization: theirs {own}")]),
            ("/v1", vec![with_own.clone(), "X-Auth-Key-2: theirs".into()]),
            ("/v1", vec![with_own.clone(), "Cf-Access-Jwt-Assertion: theirs".into()]),
            ("/v1", vec![with_own.clone(), "X-Auth-Token-Value: theirs".into()]),
            ("/v1", vec![with_own.clone(), "X-Api-Keys: theirs".into()]),
            ("/v1", vec![with_own.clone(), "X-Homepage-Token: theirs".into()]),
            ("/v1?PHPSESSID=theirs", vec![with_own.clone()]),
            ("/v1", vec![format!("X-Api-Key: {other}")]),
            ("/v1", vec![format!("X-Note: {own}"), "X-Api-Key: theirs".into()]),
            ("/v1", vec![with_own.clone(), "X-Api-Key: theirs".into()]),
            ("/v1", vec![with_own.clone(), "x_api_key: theirs".into()]),
            ("/v1", vec![with_own.clone(), "Authorization: Bearer theirs".into()]),
            ("/v1", vec![with_own.clone(), "Cookie: session=theirs".into()]),
            ("/v1", vec![with_own.clone(), "Private-Token: theirs".into()]),
            ("/v1", vec![with_own.clone(), "X-Api-Key:".into()]),
            ("/v1", vec![format!("Authorization: Bearer theirs, Bearer {own}")]),
            ("/v1", vec![format!("Authorization: Bearer {own}, Bearer theirs")]),
            ("/v1", vec![format!("Cookie: session=theirs; x={own}")]),
            ("/v1", vec![format!("Authorization: {}", pair("theirs", own))]),
            ("/v1", vec![format!("Authorization: {}", pair(own, "theirs"))]),
            ("/v1", vec![format!("Authorization: {}", pair("theirs", "x"))]),
            ("/v1?key=theirs", vec![with_own.clone()]),
            ("/v1?a=1;access_token=theirs", vec![with_own.clone()]),
            ("/v1?%6bey=theirs", vec![with_own.clone()]),
            ("/v1?key[]=theirs", vec![with_own.clone()]),
            ("/v1?key=theirs&key=stand-in-for-token", vec![]),
            ("https://theirs:x@api.example.com/v1", vec![with_own.clone()]),
            ("/v1", vec![with_own.clone(), "Upgrade: websocket".into()]),
            ("/v1", vec![with_own.clone(), "X-Original-URL: /v1?key=theirs".into()]),
        ] {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            assert_eq!(request(target, &lines).err(), Some("403 Forbidden"), "{target} {lines:?}");
        }
        for (target, line) in
            [("/v1", "X-Any: 1"), ("/v1", "X-Note: stand-in-for-token"), ("/v1?note=stand-in-for-token", "X-Any: 1")]
        {
            assert_eq!(request(target, &[line]).err(), Some(ASKS_WHO), "{target} {line}");
        }
        let last = |line: &str, alone: bool| {
            let text = format!("POST /v1 HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n{line}\r\n\r\n");
            let mut first = |raw: &[u8]| first_lines(raw, "h", 443, &[], &Rules::default(), &mut |_| {});
            Requests::of_one_alone(alone).take(text.as_bytes(), &mut vec![], &mut first).is_ok()
        };
        for line in ["Authorization: theirs", "x_api_key: theirs"] {
            assert!(last(line, false) && !last(line, true), "{line}");
        }
        assert!(last("x-amz-checksum-crc32: AAAA", true));
        let twice = Secrets::only(&words(&["TOKEN@a.example"]), value).unwrap();
        assert!(twice.and(Secrets::read(&words(&["TOKEN@a.example"]), value).unwrap()).is_err());
    }

    #[test]
    fn a_request_that_can_be_read_in_two_ways_is_not_passed_on() {
        let all = secrets(&["TOKEN@api.example.com"]).unwrap();
        let host = "Host: api.example.com\r\n";
        for (request, status) in [
            ("GET / HTTP/1.1\r\nHost: evil.example.com\r\n\r\n".to_string(), "421 Misdirected Request"),
            ("GET / HTTP/1.1\r\n\r\n".to_string(), "421 Misdirected Request"),
            (format!("GET / HTTP/1.1\r\n{host}Host: evil.example.com\r\n\r\n"), "421 Misdirected Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: 1\r\nContent-Length: 2\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: gzip, chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content-Length: +1\r\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A: 1\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A : 1\r\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A: 1\r\n  and more\r\n\r\n"), "400 Bad Request"),
            (format!("GET /a b HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
            (format!("GET /a\tb HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
            (format!("G\"T /a HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding:\u{b}chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: \u{a0}chunked\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.0\r\n{host}Transfer-Encoding: chunked\r\n\r\n"), "400 Bad Request"),
            (format!("GET / HTTP/1.1\r\n{host}X-A: \u{0}\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Content_Length: 5\r\n\r\n"), "400 Bad Request"),
            (format!("POST / HTTP/1.1\r\n{host}Connection: close, Content-Length\r\n\r\n"), "400 Bad Request"),
            ("GET / HTTP/1.0\r\n\r\n".to_string(), "421 Misdirected Request"),
            (format!("GET / HTTP/2\r\n{host}\r\n"), "400 Bad Request"),
            (format!("CONNECT other.example.com:443 HTTP/1.1\r\n{host}\r\n"), "400 Bad Request"),
        ] {
            assert_eq!(sent(&request, &all).err(), Some(status), "{request:?}");
        }
        let twice = format!("POST / HTTP/1.1\r\n{host}Content-Length: 3\r\nContent-Length: 3\r\n\r\n");
        assert_eq!(sent(&twice, &all).unwrap().1, Next::Body(3));
        assert_eq!(sent(&format!("GET /ws HTTP/1.1\r\n{host}Upgrade: websocket\r\n\r\n"), &all).unwrap().1, Next::Unread);
    }

    #[test]
    fn requests_are_followed_one_after_the_other_however_they_are_cut() {
        let all = secrets(&["TOKEN@api.example.com"]).unwrap();
        let keys = all.of("api.example.com", 443);
        let host = "Host: api.example.com\r\nAuthorization: Bearer stand-in-for-token\r\n";
        let came = format!(
            "POST /a HTTP/1.1\r\n{host}Content-Length: 18\r\n\r\nstand-in-for-token\
             POST /b HTTP/1.1\r\n{host}Transfer-Encoding: chunked\r\n\r\n5;x=1\r\nhello\r\n3\r\nabc\r\n0\r\nX-After: 1\r\n\r\n\
             GET /c HTTP/1.1\r\n{host}\r\n"
        );
        let want = came.replace("Bearer stand-in-for-token", "Bearer real value/+");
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
        assert!(want.contains("\r\n\r\nstand-in-for-token"));
        let mut requests = Requests::new();
        let long = vec![b'a'; MOST + 2];
        let mut first = |raw: &[u8]| first_lines(raw, "api.example.com", 443, &keys, &Rules::default(), &mut |_| {});
        assert_eq!(requests.take(&long, &mut vec![], &mut first).unwrap_err().status, "431 Request Header Fields Too Large");
        let cookies = "c".repeat(60_000);
        let head = format!("GET / HTTP/1.1\r\nHost: api.example.com\r\nCookie: {cookies}\r\n\r\n");
        let taken = Requests::new().take(head.as_bytes(), &mut vec![], &mut first);
        assert!(taken.is_ok(), "60,000 bytes of first lines are let through");
        for body in [
            "zz\r\n",
            "+5\r\n",
            "5 \r\n",
            "5;a\nb\r\n",
            "5\r\nhelloab",
            "0\r\nX-After: 1\n\nGET /d HTTP/1.1\r\n",
            "0\r\nX-HTTP-Method-Override: DELETE\r\n",
            "0\r\nno name\r\n",
        ] {
            let mut requests = Requests::new();
            let odd = format!("POST / HTTP/1.1\r\n{host}Transfer-Encoding: chunked\r\n\r\n{body}");
            let said = requests.take(odd.as_bytes(), &mut vec![], &mut first).map_err(|refused| refused.status);
            assert_eq!(said, Err("400 Bad Request"), "{body:?}");
        }
    }
}

//! Fetching an image by its name: `ubuntu:26.04`, `quay.io/fedora/fedora:43`.

use ring::digest::{Context, SHA256};
use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// What an image says of itself: how a command in it is meant to be started.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// Variables, each as `NAME=VALUE`.
    #[serde(default)]
    pub env: Vec<String>,
    /// The command that is run when none is given: the image's entry point and its arguments.
    #[serde(default)]
    pub command: Vec<String>,
    /// The folder the image means its command to start in.
    #[serde(default)]
    pub workdir: Option<String>,
    /// The user the image means its command to be.
    #[serde(default)]
    pub user: Option<String>,
    /// The folders the image means its data to be kept in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<String>,
    /// The ports it means to listen on, each as `80/tcp`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
}

impl Settings {
    /// Out of what a registry keeps as an image's configuration.
    fn read(config: &Value) -> Settings {
        let words = |of: &Value| -> Vec<String> {
            of.as_array().map(|all| all.iter().filter_map(|w| w.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        let own = &config["config"];
        let text = |of: &Value| of.as_str().filter(|t| !t.is_empty()).map(String::from);
        let names = |of: &Value| of.as_object().map(|all| all.keys().cloned().collect()).unwrap_or_default();
        Settings {
            env: words(&own["Env"]).into_iter().filter(|v| v.contains('=')).collect(),
            command: words(&own["Entrypoint"]).into_iter().chain(words(&own["Cmd"])).collect(),
            workdir: text(&own["WorkingDir"]),
            user: text(&own["User"]),
            volumes: names(&own["Volumes"]),
            ports: names(&own["ExposedPorts"]),
        }
    }
}

/// A registry that is busy, or says to slow down, is asked again: seven times more, after one second, then two,
/// four and so on up to sixty-four, or after as long as the registry says.
const AGAIN: [&str; 4] = ["--retry", "7", "--retry-max-time", "150"];

/// How a part of an image is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packed {
    Gzip,
    Zstd,
    Plain,
}

/// One part of an image: an archive of files that lies over the parts before it.
#[derive(Debug, Clone)]
pub struct Part {
    /// Its checksum, as the registry names it: `sha256:...`.
    pub named: String,
    pub packed: Packed,
    /// How many bytes it has as it comes, by what the registry says.
    pub bytes: u64,
}

/// What a registry says an image is made of, and what it takes to ask it for each part.
pub struct Listed {
    /// The parts, in the order they lie one over the other.
    pub parts: Vec<Part>,
    /// The checksum of the image's own list.
    pub checksum: String,
    /// Where the registry keeps what the image says of itself, by its checksum.
    settings: Option<String>,
    base: String,
    /// What the registry is shown with every request: a pass it handed out, or a name and a password.
    shown: Option<String>,
}

/// Hands curl what a registry is to be shown, on its standard input: a command line is read by every user of the
/// machine, and a pass that was handed out for a password is worth what the password is.
fn showing(c: &mut Command, shown: Option<&str>) -> Option<String> {
    let shown = shown?;
    c.args(["-K", "-"]).stdin(Stdio::piped());
    Some(format!("header = \"Authorization: {shown}\"\n"))
}

/// Whether a text can be shown to a registry as it is: a pass comes from the registry and a password from a file,
/// and what curl is told on its standard input is read line by line, so neither may hold what ends a line or a
/// quoted text.
fn showable(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '\\')
}

impl Listed {
    /// Fetches what the registry keeps under a checksum and writes it to `into` as it comes, then holds what went
    /// by against the checksum.
    pub fn stream(&self, named: &str, into: &mut dyn Write) -> Result<(), String> {
        let mut c = Command::new("curl");
        c.args(["-sS", "-L", "-f", "--connect-timeout", "20"]).args(AGAIN).args(WEB_ALONE).stdin(Stdio::null());
        let told = showing(&mut c, self.shown.as_deref());
        c.arg("--url").arg(format!("{}/blobs/{named}", self.base)).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut curl = c.spawn().map_err(|e| format!("curl, which fetches images: {e}"))?;
        if let (Some(told), Some(mut to)) = (told, curl.stdin.take()) {
            let _ = to.write_all(told.as_bytes());
        }
        let mut comes = curl.stdout.take().ok_or("curl gave nothing to read")?;
        let (mut sum, mut some, mut taken) = (Context::new(&SHA256), vec![0u8; 1 << 16], Ok(()));
        loop {
            match comes.read(&mut some) {
                Ok(0) => break,
                Ok(n) => {
                    sum.update(&some[..n]);
                    taken = into.write_all(&some[..n]);
                    if taken.is_err() {
                        let _ = curl.kill();
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let _ = curl.kill();
                    return Err(format!("{named}: {e}"));
                }
            }
        }
        let o = curl.wait_with_output().map_err(|e| format!("curl: {e}"))?;
        if let Err(e) = taken {
            return Err(format!("{named} was not taken in to its end: {e}"));
        }
        if !o.status.success() {
            return Err(format!("{named}: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("curl failed")));
        }
        let found = format!("sha256:{}", sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>());
        match found == named {
            true => Ok(()),
            false => {
                Err(format!("a part of the image is not what the registry said it is: {found} where {named} was named"))
            }
        }
    }

    /// What the image says of itself.
    pub fn settings(&self) -> Result<Settings, String> {
        let Some(named) = &self.settings else { return Ok(Settings::default()) };
        let mut said = vec![];
        self.stream(named, &mut said)?;
        let read = serde_json::from_slice(&said).map_err(|e| format!("what the image says of itself can't be read: {e}"))?;
        Ok(Settings::read(&read))
    }
}

/// An image as a registry knows it.
#[derive(Debug, PartialEq, Eq)]
pub struct Reference {
    /// The host that is asked, with its port when it has one.
    pub registry: String,
    pub repository: String,
    /// A tag, or a checksum written as `sha256:...`.
    pub version: String,
}

impl Reference {
    /// `NAME`, `NAME:TAG`, `HOST/PATH:TAG` or any of them with `@sha256:...` in place of the tag.
    pub fn read(text: &str) -> Result<Reference, String> {
        let wrong = || format!("`{text}` is not the name of an image; write it as ubuntu:26.04 or quay.io/fedora/fedora:43");
        let plain = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let (path, version) = match text.split_once('@') {
            Some((path, digest)) => (path, digest.to_string()),
            None => match text.rsplit_once(':') {
                Some((path, tag)) if !tag.contains('/') => (path, tag.to_string()),
                _ => (text, "latest".to_string()),
            },
        };
        let mut parts: Vec<&str> = path.split('/').collect();
        let first = parts.first().copied().ok_or_else(wrong)?;
        let hosted = parts.len() > 1 && (first.contains('.') || first.contains(':') || first == "localhost");
        let registry = match hosted {
            true => parts.remove(0).to_string(),
            false => "docker.io".to_string(),
        };
        let hub = ["docker.io", "index.docker.io", "registry-1.docker.io"].contains(&registry.as_str());
        let registry = if hub { "registry-1.docker.io".to_string() } else { registry };
        if hub && parts.len() == 1 {
            parts.insert(0, "library");
        }
        let named = parts.iter().all(|part| plain(part));
        let versioned = version.chars().all(|c| c.is_ascii_alphanumeric() || "._-:".contains(c)) && !version.is_empty();
        let hosted_well = registry.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[')
            && registry.chars().all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c));
        if !named || !versioned || !hosted_well {
            return Err(wrong());
        }
        Ok(Reference { registry, repository: parts.join("/"), version })
    }

    /// What the image is called here when no name is given: its last part and its tag.
    pub fn short(&self) -> String {
        let last = self.repository.rsplit('/').next().unwrap_or_default();
        match self.version.strip_prefix("sha256:") {
            Some(sum) => format!("{last}-{}", &sum[..sum.len().min(12)]),
            None => format!("{last}:{}", self.version),
        }
    }

    /// A registry on this machine itself is asked in the clear, as every tool for images does.
    fn base(&self) -> String {
        let scheme = if in_the_clear(&self.registry) { "http" } else { "https" };
        format!("{scheme}://{}/v2/{}", self.registry, self.repository)
    }
}

/// Whether a registry is one on this machine itself, which is asked without TLS.
fn in_the_clear(registry: &str) -> bool {
    let host = registry.rsplit_once(':').map_or(registry, |(host, _)| host);
    ["localhost", "127.0.0.1", "[::1]"].contains(&host)
}

/// What a registry may answer with, for an image and for a list of images of several kinds of machine.
const KINDS: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, \
                     application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";

/// What curl is held to wherever it is sent: addresses of the web and no others, such as a file of this machine,
/// also where it is sent on, and an address as it is written, with nothing in it read as several.
const WEB_ALONE: [&str; 5] = ["--proto", "=http,https", "--proto-redir", "=http,https", "--globoff"];

/// One answer: its number, and its headers as text.
struct Answer {
    code: u16,
    headers: String,
}

/// Asks for an address with `curl`, following where it is sent on.
fn ask(url: &str, kinds: Option<&str>, shown: Option<&str>, into: &Path) -> Result<Answer, String> {
    asks(url, &["-L".into()], kinds, shown, into)
}

/// The same, with more that curl is told: what is sent, and how.
fn asks(url: &str, more: &[OsString], kinds: Option<&str>, shown: Option<&str>, into: &Path) -> Result<Answer, String> {
    let mut c = Command::new("curl");
    c.args(["-sS", "--connect-timeout", "20"]).args(more).args(AGAIN).args(WEB_ALONE).stdin(Stdio::null());
    c.args(["-D", "-", "-w", "\n%{http_code}", "-o"]).arg(into);
    if let Some(kinds) = kinds {
        c.args(["-H", &format!("Accept: {kinds}")]);
    }
    let told = showing(&mut c, shown);
    let mut curl = c
        .arg("--url")
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl, which fetches images: {e}"))?;
    if let (Some(told), Some(mut to)) = (told, curl.stdin.take()) {
        let _ = to.write_all(told.as_bytes());
    }
    let o = curl.wait_with_output().map_err(|e| format!("curl, which fetches images: {e}"))?;
    if !o.status.success() {
        return Err(format!("{url}: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("curl failed")));
    }
    let said = String::from_utf8_lossy(&o.stdout).into_owned();
    let (headers, code) = said.rsplit_once('\n').unwrap_or((&said, ""));
    let code = code.trim().parse().map_err(|_| format!("{url}: no answer that can be read"))?;
    Ok(Answer { code, headers: headers.to_string() })
}

/// The name and the password this user has for a registry, as `docker login` or `podman login` kept them: the two
/// with a colon between them, in base64, which is how a registry is shown them.
fn kept_for(registry: &str) -> Option<String> {
    let folder = |variable: &str| std::env::var_os(variable).filter(|set| !set.is_empty()).map(std::path::PathBuf::from);
    let home = folder("HOME");
    let files = [
        folder("DOCKER_CONFIG").or(home.as_ref().map(|home| home.join(".docker"))).map(|dir| dir.join("config.json")),
        folder("XDG_RUNTIME_DIR").map(|run| run.join("containers/auth.json")),
        home.map(|home| home.join(".config/containers/auth.json")),
    ];
    let said = std::env::var("DOCKER_AUTH_CONFIG").ok().into_iter().map(String::into_bytes);
    let read = said.chain(files.into_iter().flatten().filter_map(|file| fs::read(file).ok()));
    read.filter_map(|text| serde_json::from_slice::<Value>(&text).ok()).find_map(|kept| kept_in(&kept, registry))
}

/// The same, in one file of settings.
fn kept_in(kept: &Value, registry: &str) -> Option<String> {
    let mut names = vec![];
    if registry == "registry-1.docker.io" {
        names.extend(["https://index.docker.io/v1/", "index.docker.io", "docker.io"].map(String::from));
    }
    names.extend([registry.to_string(), format!("https://{registry}"), format!("https://{registry}/v1/")]);
    let base64 = |both: &&str| !both.is_empty() && both.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c));
    if let Some(both) = names.iter().find_map(|name| kept["auths"][name]["auth"].as_str().filter(base64)) {
        return Some(both.to_string());
    }
    let keeper = names.iter().find_map(|name| kept["credHelpers"][name].as_str()).or(kept["credsStore"].as_str());
    let plain = |keeper: &&str| !keeper.is_empty() && keeper.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let keeper = keeper.filter(plain)?;
    for name in &names {
        let mut c = Command::new(format!("docker-credential-{keeper}"));
        c.arg("get").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut asked = c.spawn().ok()?;
        if let Some(mut to) = asked.stdin.take() {
            let _ = to.write_all(name.as_bytes());
        }
        let o = asked.wait_with_output().ok()?;
        let said: Value = serde_json::from_slice(&o.stdout).unwrap_or_default();
        if let (true, Some(user), Some(secret)) = (o.status.success(), said["Username"].as_str(), said["Secret"].as_str())
            && !user.is_empty()
            && user != "<token>"
        {
            return Some(crate::sandbox::secret::base64(format!("{user}:{secret}").as_bytes()));
        }
    }
    None
}

/// Whether the place a registry names for its passes is one that is asked, for a pass that anyone is handed and for
/// one that takes a password.
fn asked_for_passes(registry: &str, from: &str) -> bool {
    from.starts_with("https://") || (in_the_clear(registry) && from.starts_with("http://") && host_of(from) == registry)
}

/// The host in an address, with its port: what stands between `://` and the next `/` or `?`.
fn host_of(address: &str) -> &str {
    let after = address.split_once("://").map_or(address, |(_, after)| after);
    after.split(['/', '?']).next().unwrap_or_default()
}

/// The headers of a registry's own answer, out of all that came on the way to the last: none where that is another
/// host's, to which the registry had sent the question on, and which is told nothing.
fn its_own(headers: &str) -> &str {
    let number = |answer: &str| answer.split_whitespace().nth(1).and_then(|number| number.parse::<u16>().ok()).unwrap_or(0);
    let starts: Vec<usize> =
        headers.match_indices("HTTP/").map(|(at, _)| at).filter(|at| headers[..*at].ends_with('\n') || *at == 0).collect();
    let answers =
        starts.iter().enumerate().map(|(n, at)| &headers[*at..starts.get(n + 1).copied().unwrap_or(headers.len())]);
    match answers.map(number).any(|number| (300..400).contains(&number)) {
        true => "",
        false => starts.last().map_or(headers, |at| &headers[*at..]),
    }
}

/// Whether a registry wants a name and a password with every request, and hands out no pass: from the line
/// `WWW-Authenticate: Basic realm="..."`.
fn wants_a_password_each_time(headers: &str) -> bool {
    let line = its_own(headers).lines().rev().find(|l| l.to_ascii_lowercase().starts_with("www-authenticate:"));
    line.and_then(|line| line.split_once(':')).is_some_and(|(_, said)| said.trim().to_ascii_lowercase().starts_with("basic"))
}

/// What a registry wants shown before it answers: where a pass is handed out, and what to ask it for.
fn challenge(headers: &str) -> Option<String> {
    challenge_for(headers, None)
}

/// The same, for a pass that is good for so much in place of what the registry named.
fn challenge_for(headers: &str, scope: Option<&str>) -> Option<String> {
    let line = its_own(headers).lines().rev().find(|l| l.to_ascii_lowercase().starts_with("www-authenticate:"))?;
    let said = line.split_once(':')?.1.trim();
    let said = said.strip_prefix("Bearer ").or_else(|| said.strip_prefix("bearer "))?;
    let (mut realm, mut asks) = (None, vec![]);
    let mut quoted = false;
    let parts = said.split(|c| {
        quoted ^= c == '"';
        c == ',' && !quoted
    });
    for part in parts {
        let (key, value) = part.trim().split_once('=')?;
        let value = value.trim_matches('"');
        match key {
            "realm" => realm = Some(value.to_string()),
            "scope" if scope.is_some() => {}
            "service" | "scope" => asks.push(format!("{key}={}", value.replace(' ', "%20"))),
            _ => {}
        }
    }
    let realm = realm?;
    asks.extend(scope.map(|scope| format!("scope={scope}")));
    let joint = if realm.contains('?') { '&' } else { '?' };
    Some(if asks.is_empty() { realm } else { format!("{realm}{joint}{}", asks.join("&")) })
}

/// The image's own list out of a list of images for several kinds of machine: the one for Linux on this machine's
/// processor.
fn for_this_machine(list: &Value) -> Option<String> {
    let processor = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let fits = |m: &&Value| m["platform"]["os"] == "linux" && m["platform"]["architecture"] == processor;
    list["manifests"].as_array()?.iter().find(fits)?["digest"].as_str().map(String::from)
}

/// The checksum of a file, as registries write it.
pub fn checksum(file: &Path) -> Result<String, String> {
    let mut read = fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (mut sum, mut some) = (Context::new(&SHA256), vec![0u8; 1 << 16]);
    loop {
        match read.read(&mut some).map_err(|e| format!("{}: {e}", file.display()))? {
            0 => break,
            n => sum.update(&some[..n]),
        }
    }
    Ok(format!("sha256:{}", sum.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// Asks for a pass where a registry says they are handed out, with a password or with none: the pass, or the number it
/// answered with in place of one.
fn handed_out(folder: &Path, from: &str, password: Option<&str>) -> Result<Result<String, u16>, String> {
    let handed = folder.join("pass");
    let got = ask(from, None, password.map(|both| format!("Basic {both}")).as_deref(), &handed)?;
    let read: Value = fs::read(&handed).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    let _ = fs::remove_file(&handed);
    let token = read["token"].as_str().or(read["access_token"].as_str()).filter(|token| showable(token));
    Ok(token.map(|token| format!("Bearer {token}")).ok_or(got.code))
}

/// A registry that something is sent to, and what it is shown.
pub struct Sending<'s> {
    to: &'s Reference,
    folder: &'s Path,
    shown: Option<String>,
}

impl Sending<'_> {
    pub fn to<'s>(to: &'s Reference, folder: &'s Path) -> Sending<'s> {
        Sending { to, folder, shown: None }
    }

    /// Asks for something at an address of the registry's own, and once more with a new pass when it wants one: from the
    /// first on one that is good for sending, since a pass that is good for looking may be refused in other words.
    fn ask(&mut self, url: &str, more: &[OsString]) -> Result<Answer, String> {
        let into = self.folder.join("said");
        let answer = asks(url, more, None, self.shown.as_deref(), &into)?;
        if answer.code != 401 {
            return Ok(answer);
        }
        let registry = &self.to.registry;
        let from = challenge_for(&answer.headers, Some(&format!("repository:{}:pull,push", self.to.repository)));
        if let Some(place) = from.as_deref().filter(|from| !asked_for_passes(registry, from)) {
            let place = crate::record::safe(place);
            return Err(format!(
                "{registry} says its passes are handed out at `{place}`, which is not reached over TLS, so it was not asked"
            ));
        }
        let both = kept_for(registry);
        self.shown = match (&from, both) {
            (Some(from), both) => match handed_out(self.folder, from, both.as_deref())? {
                Ok(pass) => Some(pass),
                Err(code) if ![401, 403].contains(&code) => {
                    return Err(format!("{registry} handed out no pass: it answered {code}"));
                }
                Err(_) => None,
            },
            (None, both) => both.filter(|_| wants_a_password_each_time(&answer.headers)).map(|both| format!("Basic {both}")),
        };
        if self.shown.is_none() {
            return Err(self.refused());
        }
        asks(url, more, None, self.shown.as_deref(), &into)
    }

    fn refused(&self) -> String {
        let Reference { registry, repository, .. } = self.to;
        format!(
            "{registry} takes nothing for {repository} from you: `docker login {registry}` keeps a name and a password where \
             cardboard finds them, and that name has to be one that may write there"
        )
    }

    /// Sends a file, to be kept under its checksum, unless the registry has it.
    pub fn part(&mut self, file: &Path, named: &str) -> Result<(), String> {
        let base = self.to.base();
        if [200, 302, 307].contains(&self.ask(&format!("{base}/blobs/{named}"), &["--head".into()])?.code) {
            return Ok(());
        }
        let begun =
            self.ask(&format!("{base}/blobs/uploads/"), &["-X".into(), "POST".into(), "--data".into(), "".into()])?;
        match begun.code {
            202 => {}
            401 | 403 => return Err(self.refused()),
            code => return Err(format!("{}: the registry answered {code} where a part was to be sent", self.to.registry)),
        }
        let at = begun.headers.lines().rev().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("location").then(|| value.trim().to_string())
        });
        let own = base.split_once("/v2/").map_or(base.as_str(), |(own, _)| own);
        let at = match at {
            Some(at) if at.starts_with('/') && !at.starts_with("//") => format!("{own}{at}"),
            Some(at) if goes_to(&self.to.registry, &at).is_some() => at,
            _ => return Err(format!("{} does not say where a part is to be sent", self.to.registry)),
        };
        let shown = self.shown.as_deref().filter(|_| goes_to(&self.to.registry, &at) == Some(true));
        let at = format!("{at}{}digest={named}", if at.contains('?') { '&' } else { '?' });
        let kind = "Content-Type: application/octet-stream";
        let more = ["-T".into(), file.as_os_str().to_os_string(), "-H".into(), kind.into()];
        let into = self.folder.join("said");
        match asks(&at, &more, None, shown, &into)?.code {
            201 | 204 => Ok(()),
            401 | 403 => Err(self.refused()),
            code => Err(format!("{}: the registry answered {code} to a part of the image", self.to.registry)),
        }
    }

    /// Sends the list of what an image is made of, by which it is known under its tag from then on.
    pub fn list(&mut self, file: &Path, kind: &str) -> Result<(), String> {
        let url = format!("{}/manifests/{}", self.to.base(), self.to.version);
        let more = ["-T".into(), file.as_os_str().to_os_string(), "-H".into(), format!("Content-Type: {kind}").into()];
        match self.ask(&url, &more)?.code {
            200..=204 => Ok(()),
            401 | 403 => Err(self.refused()),
            code => Err(format!("{}: the registry answered {code} to the image's list", self.to.registry)),
        }
    }
}

/// Whether an address that a registry named is one of its own, which is shown its pass, or another's, which is not: none
/// for what is reached neither over TLS nor at a registry on this machine itself.
fn goes_to(registry: &str, address: &str) -> Option<bool> {
    if host_of(address).contains('@') {
        return None;
    }
    let usual = if address.starts_with("https://") { ":443" } else { ":80" };
    let plain = |host: &str| host.strip_suffix(usual).unwrap_or(host).to_string();
    let own = plain(host_of(address)) == plain(registry);
    match in_the_clear(registry) {
        true if address.starts_with("http://") => (own || in_the_clear(host_of(address))).then_some(own),
        _ => address.starts_with("https://").then_some(own && !in_the_clear(registry)),
    }
}

/// The checksum of what is held in memory, written as registries write one.
pub(crate) fn sum_of(bytes: &[u8]) -> String {
    let sum = ring::digest::digest(&SHA256, bytes);
    format!("sha256:{}", sum.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// Whether a text is a checksum as registries write one, and so can stand in an address.
fn is_a_sum(text: &str) -> bool {
    text.strip_prefix("sha256:").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A signature that a registry keeps of an image, by the checksum of what holds it: a bundle, or a text with its
/// signature beside it.
enum Kept {
    Bundle(String),
    Simple { named: String, signature: String, by_sign_in: bool },
}

/// No more signatures of one image are looked at than this, and none that is larger.
const MOST_SIGNATURES: usize = 64;
const LARGEST: usize = 1 << 20;

/// The signatures a registry keeps of an image, in the places where cosign puts them: named by the image, and under a
/// tag that is made of its checksum.
fn signatures(image: &[String], get: &mut dyn FnMut(&str) -> Result<Option<Value>, String>) -> Result<Vec<Kept>, String> {
    let (mut simple, mut found) = (vec![], vec![]);
    let states = |one: &Value| one["annotations"]["dev.sigstore.bundle.predicateType"].as_str().map(String::from);
    for sum in image {
        let tag = sum.replace(':', "-");
        let mut bundles: Vec<String> = vec![];
        for place in [format!("referrers/{sum}"), format!("manifests/{tag}")] {
            let list = get(&place)?.unwrap_or_default();
            let named = list["manifests"].as_array().into_iter().flatten();
            let named = named.filter(|one| {
                one["artifactType"] == crate::signed::BUNDLE
                    && states(one).is_none_or(|states| states == crate::signed::SIGNS)
            });
            for one in named.filter_map(|one| one["digest"].as_str()).filter(|one| is_a_sum(one)) {
                if !bundles.iter().any(|known| known == one) {
                    bundles.push(one.to_string());
                }
            }
        }
        for bundle in bundles.iter().take(MOST_SIGNATURES) {
            let list = get(&format!("manifests/{bundle}"))?.unwrap_or_default();
            let layers = list["layers"].as_array().into_iter().flatten();
            let layers = layers.filter(|layer| layer["mediaType"] == crate::signed::BUNDLE);
            let named = layers.filter_map(|layer| layer["digest"].as_str()).filter(|one| is_a_sum(one));
            found.extend(named.map(|one| Kept::Bundle(one.to_string())));
        }
        let list = get(&format!("manifests/{tag}.sig"))?.unwrap_or_default();
        for layer in list["layers"].as_array().into_iter().flatten() {
            let signature = layer["annotations"]["dev.cosignproject.cosign/signature"].as_str();
            if let (Some(named), Some(signature)) = (layer["digest"].as_str().filter(|one| is_a_sum(one)), signature)
                && layer["mediaType"] == crate::signed::SIMPLE
            {
                let by_sign_in = layer["annotations"]["dev.sigstore.cosign/certificate"].is_string();
                simple.push(Kept::Simple { named: named.to_string(), signature: signature.to_string(), by_sign_in });
            }
        }
    }
    simple.extend(found);
    Ok(simple)
}

/// What is taken in up to a size and refused beyond it.
#[derive(Default)]
struct Small {
    text: Vec<u8>,
    too_large: bool,
}

impl Write for Small {
    fn write(&mut self, some: &[u8]) -> std::io::Result<usize> {
        if self.text.len() + some.len() > LARGEST {
            self.too_large = true;
            return Err(std::io::Error::other("it is larger than a signature is"));
        }
        self.text.extend_from_slice(some);
        Ok(some.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Listed {
    /// Holds the signatures of the image against a key: one that is right is enough.
    fn is_signed(&self, called: &str, image: &[String], kept: &[Kept], key: &crate::signed::Key) -> Result<(), String> {
        let (mut wrong, mut by_sign_in, mut looked_at) = (None, false, 0);
        for one in kept.iter().take(MOST_SIGNATURES) {
            let mut kept = Small::default();
            let (Kept::Bundle(named) | Kept::Simple { named, .. }) = one;
            if let Err(why) = self.stream(named, &mut kept) {
                if !kept.too_large {
                    wrong.get_or_insert(why);
                }
                continue;
            }
            let text = &kept.text;
            let holds = match one {
                Kept::Bundle(_) => key.signed_in_a_bundle(text, image),
                Kept::Simple { signature, .. } => key.signed_simply(text, signature, image),
            };
            if holds {
                return Ok(());
            }
            let (counts, signed_in) = match one {
                Kept::Bundle(_) => (crate::signed::is_a_signature(text), crate::signed::by_a_sign_in(text)),
                Kept::Simple { by_sign_in, .. } => (true, *by_sign_in),
            };
            looked_at += usize::from(counts);
            by_sign_in |= counts && signed_in;
        }
        if kept.len() > MOST_SIGNATURES {
            wrong.get_or_insert(format!(
                "its registry keeps more than {MOST_SIGNATURES} signatures, and no more are looked at"
            ));
        }
        let file = &key.file;
        Err(match (looked_at, wrong) {
            (0, None) => format!("{called} is not signed: its registry keeps no signature of it"),
            (_, Some(why)) => format!("{called} was not found to be signed by the key in {file}: {why}"),
            (n, None) => {
                let how = "; one was made by a sign-in and not with a key, which cardboard does not check";
                let how = if by_sign_in { how } else { "" };
                format!(
                    "{called} is not signed by the key in {file}: {} of it, none by that key{how}",
                    crate::count::of(n, "signature")
                )
            }
        })
    }
}

/// Asks a registry what an image is made of, and holds that against a key first where there is one.
pub fn listed(image: &Reference, folder: &Path, signed_by: Option<&crate::signed::Key>) -> Result<Listed, String> {
    fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let base = image.base();
    let mut shown: Option<String> = None;
    let mut logged_in = false;
    let handed_out = |from: &str, password: Option<&str>| handed_out(folder, from, password);
    let refused = |answer: &Answer| [401, 403].contains(&answer.code);
    let mut fetched = |url: &str, kinds: Option<&str>, into: &Path| -> Result<(u16, bool), String> {
        let mut answer = ask(url, kinds, shown.as_deref(), into)?;
        if answer.code == 401 && shown.is_none() {
            let from = challenge(&answer.headers);
            let each_time = wants_a_password_each_time(&answer.headers);
            if let Some(place) = from.as_deref().filter(|from| !asked_for_passes(&image.registry, from)) {
                return Err(format!(
                    "{} says its passes are handed out at `{}`, which is not reached over TLS, so it was not asked",
                    image.registry,
                    crate::record::safe(place)
                ));
            }
            let mut nothing = None;
            if let Some(from) = &from {
                match handed_out(from, None)? {
                    Ok(pass) => {
                        shown = Some(pass);
                        answer = ask(url, kinds, shown.as_deref(), into)?;
                    }
                    Err(code) => nothing = Some(code),
                }
            }
            if refused(&answer)
                && (from.is_some() || each_time)
                && let Some(both) = kept_for(&image.registry)
            {
                let pass = match &from {
                    Some(from) => handed_out(from, Some(&both))?.map_err(|_| {
                        format!(
                            "{0} does not take the name and password that are kept for it; `docker login {0}` keeps new ones",
                            image.registry
                        )
                    })?,
                    None => format!("Basic {both}"),
                };
                (shown, logged_in) = (Some(pass), true);
                answer = ask(url, kinds, shown.as_deref(), into)?;
            } else if from.is_none() && !each_time {
                return Err(format!("{} wants a pass and does not say where to get one", image.registry));
            } else if let Some(code) = nothing.filter(|code| ![401, 403].contains(code)) {
                return Err(format!("{} handed out no pass: it answered {code}", image.registry));
            }
        }
        Ok((answer.code, logged_in))
    };
    let mut get = |url: &str, kinds: Option<&str>, into: &Path| -> Result<(), String> {
        let (code, logged_in) = fetched(url, kinds, into)?;
        match code {
            200 => Ok(()),
            401 | 403 if logged_in => Err(format!(
                "{} does not hand out {}:{} to the name that is logged in there: there is no such image, or that \
                 name may not have it",
                image.registry, image.repository, image.version
            )),
            401 | 403 => Err(format!(
                "{} does not hand out {}:{}: there is no such image, or it wants a password; `docker login {}` keeps \
                 one where cardboard finds it",
                image.registry, image.repository, image.version, image.registry
            )),
            404 => Err(format!("{} has no image {}:{}", image.registry, image.repository, image.version)),
            code => Err(format!("{url}: the registry answered {code}")),
        }
    };
    let json = |file: &Path| -> Result<Value, String> {
        let text = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_slice(&text).map_err(|e| format!("what the registry said of the image can't be read: {e}"))
    };
    let meant = |named: &str, list: &Path| match checksum(list)? {
        found if found == named => Ok(()),
        found => Err(format!("the registry answered for {named} with something else, {found}")),
    };
    let list = folder.join("list");
    get(&format!("{base}/manifests/{}", image.version), Some(KINDS), &list)?;
    if image.version.starts_with("sha256:") {
        meant(&image.version, &list)?;
    }
    let mut sums = vec![checksum(&list)?];
    let mut own = json(&list)?;
    if own["manifests"].is_array() {
        let this = for_this_machine(&own).ok_or(format!(
            "{}:{} has no image for Linux on this machine's processor, {}",
            image.repository,
            image.version,
            std::env::consts::ARCH
        ))?;
        get(&format!("{base}/manifests/{this}"), Some(KINDS), &list)?;
        meant(&this, &list)?;
        own = json(&list)?;
    }
    let sum = checksum(&list)?;
    let layers = own["layers"].as_array().ok_or("what the registry said names no parts of the image")?;
    let mut parts = vec![];
    for layer in layers {
        let named = layer["digest"].as_str().ok_or("a part of the image has no checksum")?.to_string();
        let hex = named.strip_prefix("sha256:").filter(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        if hex.is_none() {
            return Err(format!("a part of the image is named {named}, which is not a checksum this program knows"));
        }
        let kind = layer["mediaType"].as_str().unwrap_or_default();
        let packed = match kind {
            k if k.ends_with("gzip") => Packed::Gzip,
            k if k.ends_with("zstd") => Packed::Zstd,
            _ => Packed::Plain,
        };
        parts.push(Part { named, packed, bytes: layer["size"].as_u64().unwrap_or(0) });
    }
    let settings = own["config"]["digest"].as_str().map(String::from);
    let kept = match signed_by {
        None => vec![],
        Some(_) => {
            if sums[0] != sum {
                sums.push(sum.clone());
            }
            signatures(&sums, &mut |place| match fetched(&format!("{base}/{place}"), Some(KINDS), &list)?.0 {
                200 if place.starts_with("referrers/") => Ok(json(&list).ok()),
                200 => json(&list).map(Some),
                400 | 404 | 405 | 406 | 501 => Ok(None),
                code => Err(format!("what is kept of its signatures could not be read: {base}/{place} answered {code}")),
            })?
        }
    };
    let _ = fs::remove_file(&list);
    let listed = Listed { parts, checksum: sum, settings, base, shown };
    if let Some(key) = signed_by {
        let called = format!("{}/{}:{}", image.registry, image.repository, image.version);
        listed.is_signed(&called, &sums, &kept, key)?;
    }
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_registry_itself_says_where_its_passes_are_handed_out() {
        let asks = "HTTP/2 401 \r\nwww-authenticate: Bearer realm=\"https://evil.example/t\"\r\n\r\n";
        let each = "HTTP/1.1 401 No\r\nwww-authenticate: Basic realm=\"x\"\r\n\r\n";
        let on = "HTTP/2 307 \r\nlocation: https://store.example/x\r\n\r\n";
        let busy = "HTTP/2 429 \r\nretry-after: 1\r\n\r\n";
        let through = "HTTP/1.1 200 Connection established\r\n\r\n";
        for own in [asks.to_string(), format!("{busy}{asks}"), format!("{through}{asks}")] {
            assert_eq!(challenge(&own).as_deref(), Some("https://evil.example/t"), "{own}");
        }
        for sent_on in
            [format!("{on}{asks}"), format!("{busy}{on}{asks}"), format!("{on}{busy}{on}{asks}"), format!("{on}{each}")]
        {
            assert_eq!(challenge(&sent_on), None, "{sent_on}");
            assert!(!wants_a_password_each_time(&sent_on), "{sent_on}");
        }
        assert!(wants_a_password_each_time(&format!("{busy}{each}")));
    }

    #[test]
    fn what_a_registry_wants_is_read_with_a_comma_in_it() {
        let line = r#"WWW-Authenticate: Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:me/app:pull,push""#;
        let asks = "https://ghcr.io/token?service=ghcr.io&scope=repository:me/app:pull,push";
        assert_eq!(challenge(&format!("HTTP/2 401\r\n{line}\r\n")).as_deref(), Some(asks));
        assert_eq!(
            challenge("www-authenticate: Bearer realm=\"https://a.example/t?x=1\""),
            Some("https://a.example/t?x=1".into())
        );
        assert_eq!(challenge("www-authenticate: Bearer service=\"a,b\""), None);
        let looks =
            r#"www-authenticate: Bearer realm="https://ghcr.io/token",service="ghcr.io",scope="repository:me/app:pull""#;
        assert_eq!(challenge_for(looks, Some("repository:me/app:pull,push")).as_deref(), Some(asks));
    }

    #[test]
    fn a_pass_is_shown_to_the_registry_it_is_for_and_to_nobody_it_names() {
        for (registry, address, goes) in [
            ("ghcr.io", "https://ghcr.io/v2/me/app/blobs/uploads/1", Some(true)),
            ("ghcr.io", "https://store.example/put?sig=1", Some(false)),
            ("ghcr.io", "https://ghcr.io.example/v2/", Some(false)),
            ("ghcr.io", "https://ghcr.io:8443/v2/", Some(false)),
            ("ghcr.io", "https://ghcr.io:443/v2/x", Some(true)),
            ("harbor.example:443", "https://harbor.example/v2/x", Some(true)),
            ("ghcr.io", "https://ghcr.io:443.example/v2/x", Some(false)),
            ("ghcr.io", "https://me@ghcr.io/v2/", None),
            ("127.0.0.1:5000", "http://localhost:x@store.example/v2/", None),
            ("ghcr.io", "http://ghcr.io/v2/", None),
            ("ghcr.io", "file:///etc/passwd", None),
            ("ghcr.io", "-K/etc/passwd", None),
            ("127.0.0.1:5000", "http://127.0.0.1:5000/v2/x", Some(true)),
            ("127.0.0.1:5000", "http://127.0.0.1:6000/v2/x", Some(false)),
            ("127.0.0.1:5000", "http://store.example/v2/x", None),
            ("127.0.0.1:5000", "https://store.example/v2/x", Some(false)),
        ] {
            assert_eq!(goes_to(registry, address), goes, "{registry} {address}");
        }
    }

    #[test]
    fn a_password_is_found_where_it_is_kept_and_shown_to_the_registry_it_is_for() {
        let kept: Value = serde_json::from_str(
            r#"{"auths": {"ghcr.io": {"auth": "dXNlcjp0aGUgcGFzc3dvcmQ="}, "https://index.docker.io/v1/": {"auth": "aHViOnBhc3M="},
                "broken.example": {"auth": "not\nbase64"}, "empty.example": {}},
                "credHelpers": {"kept.example": "../../bin/sh"}}"#,
        )
        .unwrap();
        assert_eq!(kept_in(&kept, "ghcr.io").as_deref(), Some("dXNlcjp0aGUgcGFzc3dvcmQ="));
        assert_eq!(kept_in(&kept, "registry-1.docker.io").as_deref(), Some("aHViOnBhc3M="));
        for registry in ["broken.example", "empty.example", "quay.io", "kept.example"] {
            assert_eq!(kept_in(&kept, registry), None, "{registry}");
        }
        assert!(asked_for_passes("registry.gitlab.com", "https://gitlab.com/jwt/auth?service=container_registry"));
        assert!(asked_for_passes("127.0.0.1:5000", "http://127.0.0.1:5000/token"));
        for (registry, place) in [
            ("ghcr.io", "http://ghcr.io.example/token"),
            ("127.0.0.1:5000", "http://127.0.0.1:6000/token"),
            ("ghcr.io", "http://ghcr.io/token"),
            ("ghcr.io", "file:///etc/passwd"),
            ("127.0.0.1:5000", "file://127.0.0.1:5000/etc/passwd"),
            ("ghcr.io", "-K/home/me/.local/share/cardboard/images/x/list"),
            ("ghcr.io", "ghcr.io/token"),
        ] {
            assert!(!asked_for_passes(registry, place), "{registry} {place}");
        }
        assert!(showable("eyJhbGciOi.J9-_~+/="));
        for pass in ["", "a b", "a\nurl = file:///etc/passwd", "a\"b", "a\\"] {
            assert!(!showable(pass), "{pass:?}");
        }
        assert!(wants_a_password_each_time("HTTP/1.1 401\r\nWWW-Authenticate: Basic realm=\"x\"\r\n"));
        assert!(!wants_a_password_each_time("HTTP/1.1 401\r\nWWW-Authenticate: Bearer realm=\"https://x/token\"\r\n"));
    }

    #[test]
    fn an_image_is_named_as_registries_name_them() {
        let read = |text: &str| Reference::read(text).map(|r| (r.registry, r.repository, r.version));
        let hub = "registry-1.docker.io".to_string();
        assert_eq!(read("ubuntu"), Ok((hub.clone(), "library/ubuntu".into(), "latest".into())));
        assert_eq!(read("ubuntu:26.04"), Ok((hub.clone(), "library/ubuntu".into(), "26.04".into())));
        assert_eq!(read("grafana/grafana:12"), Ok((hub.clone(), "grafana/grafana".into(), "12".into())));
        assert_eq!(read("quay.io/fedora/fedora:43"), Ok(("quay.io".into(), "fedora/fedora".into(), "43".into())));
        assert_eq!(read("localhost:5000/a/b"), Ok(("localhost:5000".into(), "a/b".into(), "latest".into())));
        let sum = format!("sha256:{}", "ab".repeat(32));
        assert_eq!(read(&format!("alpine@{sum}")), Ok((hub, "library/alpine".into(), sum.clone())));
        for odd in ["", "a b", "ubuntu:", "https://quay.io/x", "../x", "x/../y:1", "a:b c"] {
            assert!(read(odd).is_err(), "{odd:?} was taken for an image");
        }
        let short = |text: &str| Reference::read(text).unwrap().short();
        assert_eq!((short("ubuntu:26.04"), short("quay.io/fedora/fedora:43")), ("ubuntu:26.04".into(), "fedora:43".into()));
        assert_eq!(short(&format!("alpine@{sum}")), "alpine-abababababab");
        for ubuntu in ["ubuntu", "docker.io/ubuntu", "docker.io/library/ubuntu", "index.docker.io/ubuntu:latest"] {
            assert_eq!(
                Reference::read(ubuntu).unwrap().base(),
                "https://registry-1.docker.io/v2/library/ubuntu",
                "{ubuntu}"
            );
        }
        assert_eq!(Reference::read("docker.io/me/tools:1").unwrap().base(), "https://registry-1.docker.io/v2/me/tools");
        assert_eq!(Reference::read("127.0.0.1:5000/a").unwrap().base(), "http://127.0.0.1:5000/v2/a");
    }

    #[test]
    fn an_image_says_how_its_command_is_started() {
        let config: Value = serde_json::from_str(
            r#"{"architecture": "amd64", "config": {"Env": ["PATH=/usr/local/bin:/usr/bin", "LANG=C.UTF-8", "odd"],
                "Entrypoint": ["python3"], "Cmd": ["-q"], "WorkingDir": "/app", "User": "",
                "Volumes": {"/data": {}}, "ExposedPorts": {"80/tcp": {}}}}"#,
        )
        .unwrap();
        let read = Settings::read(&config);
        assert_eq!(read.env, ["PATH=/usr/local/bin:/usr/bin", "LANG=C.UTF-8"]);
        assert_eq!(
            (read.command, read.workdir, read.user),
            (vec!["python3".to_string(), "-q".into()], Some("/app".into()), None)
        );
        assert_eq!((read.volumes, read.ports), (vec!["/data".to_string()], vec!["80/tcp".to_string()]));
        assert_eq!(Settings::read(&serde_json::json!({})), Settings::default());
    }

    #[test]
    fn a_registry_says_where_a_pass_is_handed_out() {
        let headers = "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\n\
                       Www-Authenticate: Bearer realm=\"https://auth.example/token\",service=\"registry.example\",scope=\"repository:library/ubuntu:pull\"\r\n";
        let want = "https://auth.example/token?service=registry.example&scope=repository:library/ubuntu:pull";
        assert_eq!(challenge(headers).as_deref(), Some(want));
        assert_eq!(
            challenge("WWW-Authenticate: Bearer realm=\"https://a.example/t?x=1\"\r\n").as_deref(),
            Some("https://a.example/t?x=1")
        );
        assert_eq!(challenge("WWW-Authenticate: Basic realm=\"x\"\r\n"), None);
        assert_eq!(challenge("content-type: text/plain\r\n"), None);
    }

    #[test]
    fn the_image_for_this_machine_is_picked_out_of_a_list() {
        let this = if cfg!(target_arch = "x86_64") { "amd64" } else { "arm64" };
        let list: Value = serde_json::from_str(&format!(
            r#"{{"manifests": [
                {{"digest": "sha256:one", "platform": {{"os": "linux", "architecture": "s390x"}}}},
                {{"digest": "sha256:two", "platform": {{"os": "windows", "architecture": "{this}"}}}},
                {{"digest": "sha256:three", "platform": {{"os": "linux", "architecture": "{this}"}}}}]}}"#
        ))
        .unwrap();
        assert_eq!(for_this_machine(&list).as_deref(), Some("sha256:three"));
        assert_eq!(for_this_machine(&serde_json::json!({"manifests": []})), None);
    }
}

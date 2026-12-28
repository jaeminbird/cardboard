//! Fetching an image by its name: `ubuntu:26.04`, `quay.io/fedora/fedora:43`. A registry is asked what the image is
//! made of, and each part is then streamed to whoever takes it in, held against its checksum as it goes by. The
//! parts are asked for at the same time, each by a `curl` of its own.
//!
//! The asking is done by `curl`, which every Linux has and which knows this machine's proxies and authorities.
//! Images that need a password are not fetched yet.

use ring::digest::{Context, SHA256};
use serde_json::Value;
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
    /// The folder the image means its command to start in. A box that works on no folder of the user's starts
    /// its commands there.
    #[serde(default)]
    pub workdir: Option<String>,
    /// The user the image means its command to be. A box's command is you, or root when asked: this is kept to be
    /// known.
    #[serde(default)]
    pub user: Option<String>,
}

impl Settings {
    /// Out of what a registry keeps as an image's configuration.
    fn read(config: &Value) -> Settings {
        let words = |of: &Value| -> Vec<String> {
            of.as_array().map(|all| all.iter().filter_map(|w| w.as_str().map(String::from)).collect()).unwrap_or_default()
        };
        let own = &config["config"];
        let text = |of: &Value| of.as_str().filter(|t| !t.is_empty()).map(String::from);
        Settings {
            env: words(&own["Env"]).into_iter().filter(|v| v.contains('=')).collect(),
            command: words(&own["Entrypoint"]).into_iter().chain(words(&own["Cmd"])).collect(),
            workdir: text(&own["WorkingDir"]),
            user: text(&own["User"]),
        }
    }
}

/// A registry that is busy, or says to slow down, is asked again: seven times more, after one second, then two, four
/// and so on up to sixty-four, or after as long as the registry says. Registries hold back whoever asks from an
/// address that many ask from, which a machine in a data centre is, and half a minute of asking again was seen not
/// to outlast that: Amazon's public registry answered 429 to hosted runners for longer.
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
    /// Fetches what the registry keeps under a checksum and writes it to `into` as it comes, then holds what went by
    /// against the checksum. Whoever takes it in has had all of it by then, so what was made of it is to be thrown
    /// away when this fails.
    pub fn stream(&self, named: &str, into: &mut dyn Write) -> Result<(), String> {
        let mut c = Command::new("curl");
        // Asked again only where nothing of the part has come yet: a registry that is busy says so before it sends.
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

    /// What the image says of itself. An image that says nothing is an image all the same.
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
    /// `NAME`, `NAME:TAG`, `HOST/PATH:TAG` or any of them with `@sha256:...` in place of the tag. Without a host it
    /// is Docker Hub's, where a name of one part is one of the library's. Without a tag it is `latest`.
    pub fn read(text: &str) -> Result<Reference, String> {
        let wrong = || format!("`{text}` is not the name of an image; write it as ubuntu:26.04 or quay.io/fedora/fedora:43");
        // A part of a name begins with a letter or a digit, so none of them is `..`.
        let plain = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        let (path, version) = match text.split_once('@') {
            Some((path, digest)) => (path, digest.to_string()),
            None => match text.rsplit_once(':') {
                // A colon before the last slash belongs to a host's port.
                Some((path, tag)) if !tag.contains('/') => (path, tag.to_string()),
                _ => (text, "latest".to_string()),
            },
        };
        let mut parts: Vec<&str> = path.split('/').collect();
        let first = parts.first().copied().ok_or_else(wrong)?;
        let hosted = parts.len() > 1 && (first.contains('.') || first.contains(':') || first == "localhost");
        let registry = match hosted {
            true => parts.remove(0).to_string(),
            false => "registry-1.docker.io".to_string(),
        };
        if !hosted && parts.len() == 1 {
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

/// One answer: its number, and its headers as text. What came with it is in the file that was named.
struct Answer {
    code: u16,
    headers: String,
}

/// Asks for an address with `curl`, following where it is sent on. `shown` is what the one who is asked is shown:
/// `Bearer` and a pass, or `Basic` and a name with its password.
fn ask(url: &str, kinds: Option<&str>, shown: Option<&str>, into: &Path) -> Result<Answer, String> {
    let mut c = Command::new("curl");
    c.args(["-sS", "-L", "--connect-timeout", "20"]).args(AGAIN).args(WEB_ALONE).stdin(Stdio::null());
    c.args(["-D", "-", "-w", "\n%{http_code}", "-o"]).arg(into);
    if let Some(kinds) = kinds {
        c.args(["-H", &format!("Accept: {kinds}")]);
    }
    let told = showing(&mut c, shown);
    // The address is told as one: part of it may be a registry's own words, which are not to be an option.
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
/// with a colon between them, in base64, which is how a registry is shown them. From the variable
/// `DOCKER_AUTH_CONFIG`, which holds what Docker's settings file would, from that file and from Podman's, and from
/// the program that Docker's settings name as the keeper of passwords, where they name one.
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
    // The names a registry is kept under. Docker's own is kept under the address of an older one.
    let mut names = vec![];
    if registry == "registry-1.docker.io" {
        names.extend(["https://index.docker.io/v1/", "index.docker.io", "docker.io"].map(String::from));
    }
    names.extend([registry.to_string(), format!("https://{registry}"), format!("https://{registry}/v1/")]);
    let base64 = |both: &&str| !both.is_empty() && both.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c));
    if let Some(both) = names.iter().find_map(|name| kept["auths"][name]["auth"].as_str().filter(base64)) {
        return Some(both.to_string());
    }
    // A keeper of passwords: a program that is asked for one registry and answers with a name and a secret.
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
        if let (true, Some(user), Some(secret)) = (o.status.success(), said["Username"].as_str(), said["Secret"].as_str()) {
            // A name of `<token>` is how a keeper says that it holds a pass of another kind, which is not shown so.
            if !user.is_empty() && user != "<token>" {
                return Some(crate::sandbox::secret::base64(format!("{user}:{secret}").as_bytes()));
            }
        }
    }
    None
}

/// Whether the place a registry names for its passes is one that is asked, for a pass that anyone is handed and
/// for one that takes a password. The registry names the place itself, and it is the one a kept password is for, so
/// a place on another host is taken, as Docker and Podman take it. But it has to be an address that is reached
/// over TLS. Only a registry on this machine is asked in the clear, and its place then has to be that registry.
/// Anything else a registry may say there is not asked: a file of this machine, or what curl would read as an
/// option.
fn asked_for_passes(registry: &str, from: &str) -> bool {
    from.starts_with("https://") || (in_the_clear(registry) && from.starts_with("http://") && host_of(from) == registry)
}

/// The host in an address, with its port: what stands between `://` and the next `/` or `?`.
fn host_of(address: &str) -> &str {
    let after = address.split_once("://").map_or(address, |(_, after)| after);
    after.split(['/', '?']).next().unwrap_or_default()
}

/// Whether a registry wants a name and a password with every request, and hands out no pass: from the line
/// `WWW-Authenticate: Basic realm="..."`.
fn wants_a_password_each_time(headers: &str) -> bool {
    let line = headers.lines().rev().find(|l| l.to_ascii_lowercase().starts_with("www-authenticate:"));
    line.and_then(|line| line.split_once(':')).is_some_and(|(_, said)| said.trim().to_ascii_lowercase().starts_with("basic"))
}

/// What a registry wants shown before it answers: where a pass is handed out, and what to ask it for. From the line
/// `WWW-Authenticate: Bearer realm="...",service="...",scope="..."`.
fn challenge(headers: &str) -> Option<String> {
    let line = headers.lines().rev().find(|l| l.to_ascii_lowercase().starts_with("www-authenticate:"))?;
    let said = line.split_once(':')?.1.trim();
    let said = said.strip_prefix("Bearer ").or_else(|| said.strip_prefix("bearer "))?;
    let (mut realm, mut asks) = (None, vec![]);
    for part in said.split(',') {
        let (key, value) = part.trim().split_once('=')?;
        let value = value.trim_matches('"');
        match key {
            "realm" => realm = Some(value.to_string()),
            "service" | "scope" => asks.push(format!("{key}={}", value.replace(' ', "%20"))),
            _ => {}
        }
    }
    let realm = realm?;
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

/// Asks a registry what an image is made of. `folder` takes what is asked for meanwhile.
pub fn listed(image: &Reference, folder: &Path) -> Result<Listed, String> {
    fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let base = image.base();
    let mut shown: Option<String> = None;
    // Whether the name and password that are kept for this registry were shown to it.
    let mut logged_in = false;
    // A pass from where the registry says passes are handed out, for whoever asks or for a name and a password.
    // An error when the place could not be asked at all, and the number it answered with when it handed out nothing.
    let handed_out = |from: &str, password: Option<&str>| -> Result<Result<String, u16>, String> {
        let handed = folder.join("pass");
        let got = ask(from, None, password.map(|both| format!("Basic {both}")).as_deref(), &handed)?;
        let read: Value = fs::read(&handed).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let _ = fs::remove_file(&handed);
        let token = read["token"].as_str().or(read["access_token"].as_str()).filter(|token| showable(token));
        Ok(token.map(|token| format!("Bearer {token}")).ok_or(got.code))
    };
    let refused = |answer: &Answer| [401, 403].contains(&answer.code);
    // Asked once without a pass. A registry that wants one says where it is handed out, and what it hands out to
    // anyone is tried first. When that is not enough, the name and password that are kept for the registry are
    // shown: to the place that hands out passes, or to the registry with every request, whichever it asks for.
    let mut get = |url: &str, kinds: Option<&str>, into: &Path| -> Result<(), String> {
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
            // What the place answered with when it handed nothing out to just anyone.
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
                // Not a place that wants a password, but one that is not handing out passes now.
                return Err(format!("{} handed out no pass: it answered {code}", image.registry));
            }
        }
        match answer.code {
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
    // What the registry says the image is made of is held against the checksum it was asked for by, where it was
    // asked for by one: the parts are held against that list, so the list has to be the one that was meant.
    let meant = |named: &str, list: &Path| match checksum(list)? {
        found if found == named => Ok(()),
        found => Err(format!("the registry answered for {named} with something else, {found}")),
    };
    let list = folder.join("list");
    get(&format!("{base}/manifests/{}", image.version), Some(KINDS), &list)?;
    if image.version.starts_with("sha256:") {
        meant(&image.version, &list)?;
    }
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
        // Its checksum is its name in the store, so it has to be what a checksum is and nothing else.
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
        parts.push(Part { named, packed });
    }
    let settings = own["config"]["digest"].as_str().map(String::from);
    let _ = fs::remove_file(&list);
    Ok(Listed { parts, checksum: sum, settings, base, shown })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_found_where_it_is_kept_and_shown_to_the_registry_it_is_for() {
        let kept: Value = serde_json::from_str(
            r#"{"auths": {"ghcr.io": {"auth": "dXNlcjp0aGUgcGFzc3dvcmQ="}, "https://index.docker.io/v1/": {"auth": "aHViOnBhc3M="},
                "broken.example": {"auth": "not\nbase64"}, "empty.example": {}},
                "credHelpers": {"kept.example": "../../bin/sh"}}"#,
        )
        .unwrap();
        assert_eq!(kept_in(&kept, "ghcr.io").as_deref(), Some("dXNlcjp0aGUgcGFzc3dvcmQ="));
        // Docker's own registry is kept under the address of an older one.
        assert_eq!(kept_in(&kept, "registry-1.docker.io").as_deref(), Some("aHViOnBhc3M="));
        // What is no base64 is not shown to anyone, a registry that is not there has none, and a keeper whose name
        // is a path is not run.
        for registry in ["broken.example", "empty.example", "quay.io", "kept.example"] {
            assert_eq!(kept_in(&kept, registry), None, "{registry}");
        }
        // A password goes where its registry says, and never in the clear to another host.
        assert!(asked_for_passes("registry.gitlab.com", "https://gitlab.com/jwt/auth?service=container_registry"));
        assert!(asked_for_passes("127.0.0.1:5000", "http://127.0.0.1:5000/token"));
        // Not in the clear: to another host, to another port of this machine, or to the registry's own name.
        for (registry, place) in [
            ("ghcr.io", "http://ghcr.io.example/token"),
            ("127.0.0.1:5000", "http://127.0.0.1:6000/token"),
            ("ghcr.io", "http://ghcr.io/token"),
            // And nothing that is no address of the web: a file of this machine, or an option of curl's.
            ("ghcr.io", "file:///etc/passwd"),
            ("127.0.0.1:5000", "file://127.0.0.1:5000/etc/passwd"),
            ("ghcr.io", "-K/home/me/.local/share/cardboard/images/x/list"),
            ("ghcr.io", "ghcr.io/token"),
        ] {
            assert!(!asked_for_passes(registry, place), "{registry} {place}");
        }
        // What a registry hands out is told to curl on a line of its own: a pass that would end the line is none.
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
        // What it is called here, and how its registry is asked.
        let short = |text: &str| Reference::read(text).unwrap().short();
        assert_eq!((short("ubuntu:26.04"), short("quay.io/fedora/fedora:43")), ("ubuntu:26.04".into(), "fedora:43".into()));
        assert_eq!(short(&format!("alpine@{sum}")), "alpine-abababababab");
        assert_eq!(Reference::read("ubuntu").unwrap().base(), "https://registry-1.docker.io/v2/library/ubuntu");
        assert_eq!(Reference::read("127.0.0.1:5000/a").unwrap().base(), "http://127.0.0.1:5000/v2/a");
    }

    #[test]
    fn an_image_says_how_its_command_is_started() {
        let config: Value = serde_json::from_str(
            r#"{"architecture": "amd64", "config": {"Env": ["PATH=/usr/local/bin:/usr/bin", "LANG=C.UTF-8", "odd"],
                "Entrypoint": ["python3"], "Cmd": ["-q"], "WorkingDir": "/app", "User": ""}}"#,
        )
        .unwrap();
        let read = Settings::read(&config);
        assert_eq!(read.env, ["PATH=/usr/local/bin:/usr/bin", "LANG=C.UTF-8"]);
        assert_eq!(
            (read.command, read.workdir, read.user),
            (vec!["python3".to_string(), "-q".into()], Some("/app".into()), None)
        );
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

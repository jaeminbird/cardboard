//! Boxes: a system of their own from an image, root inside, and taking them apart. Needs Linux with bubblewrap and
//! `systemd-run --user`, and Rust's musl target: under an image a program has to be linked statically, as a release
//! is, and the tests build one.
#![cfg(target_os = "linux")]

mod asking;
mod beside;
mod caches;
mod changes;
mod gate;
mod images;
mod landlock;
mod marks;
mod record;
mod running;
mod tools;
mod vm;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

fn target() -> String {
    format!("{}-unknown-linux-musl", std::env::consts::ARCH)
}

/// cardboard as a release has it, and the small program the tests run in a box. Both are built here, once.
fn built() -> &'static (PathBuf, PathBuf) {
    static BUILT: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    BUILT.get_or_init(|| {
        let target = target();
        let needs = format!("the tests of boxes build static programs; `rustup target add {target}` installs what it takes");
        let (source, tmp) = (Path::new(env!("CARGO_MANIFEST_DIR")), Path::new(env!("CARGO_TARGET_TMPDIR")));
        let all = tmp.parent().unwrap();
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args(["build", "--bin", "cardboard", "--target", &target, "--target-dir"]).arg(all).current_dir(source);
        let o = cargo.output().unwrap();
        assert!(o.status.success(), "{needs}\n{}", err(&o));
        let probe = tmp.join("probe");
        let mut rustc = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
        rustc.args(["--edition", "2024", "--target", &target, "-o"]).arg(&probe).arg(source.join("tests/boxes/probe.rs"));
        let o = rustc.output().unwrap();
        assert!(o.status.success(), "{needs}\n{}", err(&o));
        (all.join(target).join("debug/cardboard"), probe)
    })
}

/// Whether these tests are run on boxes with a kernel of their own, which `CARDBOARD_BOUNDARY=vm` asks for. A test that looks
/// for a box's processes out here, or that takes what such a box does not have, has nothing to look at then.
fn in_a_vm() -> bool {
    std::env::var("CARDBOARD_BOUNDARY").is_ok_and(|kind| kind == "vm")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn dir_of(test: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test)
}

/// A folder of this test's own with a folder to work on and the files of an image: a Linux that holds one program.
fn base(test: &str) -> PathBuf {
    let dir = dir_of(test);
    let _ = Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(&dir).output();
    let _ = fs::remove_dir_all(&dir);
    for folder in ["repo", "linux/bin", "linux/etc", "linux/usr/bin"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    fs::write(dir.join("repo/said"), "from the folder\n").unwrap();
    fs::write(dir.join("linux/etc/os"), "the image's own\n").unwrap();
    // The lists of users and groups that every real image has.
    fs::write(dir.join("linux/etc/passwd"), "root:x:0:0:root:/root:/bin/sh\n").unwrap();
    fs::write(dir.join("linux/etc/group"), "root:x:0:\n").unwrap();
    // Where a system keeps the authorities it trusts.
    fs::create_dir_all(dir.join("linux/etc/ssl/certs")).unwrap();
    fs::write(dir.join("linux/etc/ssl/certs/ca-certificates.crt"), "the image's own list\n").unwrap();
    fs::copy(&built().1, dir.join("linux/bin/probe")).unwrap();
    // As some systems have it: a folder that not even its owner may write to.
    Command::new("chmod").args(["555"]).arg(dir.join("linux/usr/bin")).status().unwrap();
    dir
}

fn cardboard(dir: &Path, words: &[&str]) -> Output {
    let mut c = Command::new(&built().0);
    c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap()
}

/// What a command in a box said, and how it ended.
fn inside(dir: &Path, name: &str, options: &[&str], command: &[&str]) -> (String, Option<i32>) {
    let o = cardboard(dir, &[&["exec", name][..], options, &["--"], command].concat());
    (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
}

unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

/// The checksum of a file, as a registry names it.
fn sum(file: &Path) -> String {
    let o = Command::new("sha256sum").arg(file).output().unwrap();
    format!("sha256:{}", out(&o).split_whitespace().next().unwrap())
}

/// An image of two parts in a registry of this test's own. The second part deletes a file of the first, starts a
/// folder of the first anew, and brings a folder that has no write bit. Gives the registry and where it listens.
/// A registry that is ended when the test is over, however it ends: left running, it would keep the test's output
/// open.
struct Served(std::process::Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn registry(dir: &Path) -> (Served, String) {
    let (one, two, served) = (dir.join("one"), dir.join("two"), dir.join("served"));
    for folder in ["one/bin", "one/etc", "one/usr/keep", "two/etc", "two/usr/keep", "two/usr/bin", "served/blobs"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    fs::copy(&built().1, one.join("bin/probe")).unwrap();
    for (file, text) in [("one/etc/os", "the first part's"), ("one/etc/old", "to be deleted"), ("one/usr/keep/a", "a")] {
        fs::write(dir.join(file), text).unwrap();
    }
    for (file, text) in [("two/etc/.wh.old", ""), ("two/etc/new", "the second part's"), ("two/usr/keep/.wh..wh..opq", "")] {
        fs::write(dir.join(file), text).unwrap();
    }
    fs::write(two.join("usr/keep/c"), "c").unwrap();
    Command::new("chmod").arg("555").arg(two.join("usr/bin")).status().unwrap();
    let mut layers = vec![];
    for part in [&one, &two] {
        let archive = dir.join("part.tar.gz");
        assert!(Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(part).arg(".").status().unwrap().success());
        let name = sum(&archive);
        fs::rename(&archive, served.join("blobs").join(name.trim_start_matches("sha256:"))).unwrap();
        layers.push(format!(r#"{{"mediaType": "application/vnd.oci.image.layer.v1.tar+gzip", "digest": "{name}"}}"#));
    }
    // What the image says of itself: two variables, and the command that is run when none is given.
    let settings = dir.join("settings.json");
    let said = r#"{"config": {"Env": ["PATH=/bin", "GREETING=from the image", "HOME=/root"], "Cmd": ["/bin/probe", "env", "GREETING"],
        "WorkingDir": "/srv/app"}}"#;
    fs::write(&settings, said).unwrap();
    let named = sum(&settings);
    fs::rename(&settings, served.join("blobs").join(named.trim_start_matches("sha256:"))).unwrap();
    let list = format!(r#"{{"schemaVersion": 2, "config": {{"digest": "{named}"}}, "layers": [{}]}}"#, layers.join(", "));
    fs::write(served.join("manifest.json"), list).unwrap();
    let processor = if cfg!(target_arch = "x86_64") { "amd64" } else { "arm64" };
    let index = format!(
        r#"{{"schemaVersion": 2, "manifests": [
            {{"digest": "sha256:0", "platform": {{"os": "linux", "architecture": "s390x"}}}},
            {{"digest": "{}", "platform": {{"os": "linux", "architecture": "{processor}"}}}}]}}"#,
        sum(&served.join("manifest.json"))
    );
    fs::write(served.join("index.json"), index).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/boxes/registry.py");
    let mut server = Command::new("python3").arg(script).arg(&served).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    use std::io::BufRead;
    std::io::BufReader::new(server.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let port = line.trim().strip_prefix("ready ").unwrap_or_else(|| panic!("the registry said {line:?}")).to_string();
    (Served(server), format!("127.0.0.1:{port}"))
}

/// Starts a command in a box and does not wait for it.
fn started(dir: &Path, name: &str, options: &[&str], command: &[&str]) -> std::process::Child {
    let mut c = Command::new(&built().0);
    c.args([&["exec", name][..], options, &["--"], command].concat());
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap()
}

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let began = std::time::Instant::now();
    while !holds() {
        assert!(began.elapsed() < std::time::Duration::from_secs(20), "waited 20 s for {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A command in a box that is given these bytes to read: what it wrote, what was said beside it, and how it ended.
fn fed(dir: &Path, name: &str, command: &[&str], bytes: &[u8]) -> Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut c = Command::new(&built().0);
    c.args([&["exec", name, "--"][..], command].concat());
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut input, bytes) = (child.stdin.take().unwrap(), bytes.to_vec());
    // Written beside the reading: more than a pipe holds would never be taken otherwise.
    let writer = std::thread::spawn(move || {
        let _ = input.write_all(&bytes);
    });
    let o = child.wait_with_output().unwrap();
    writer.join().unwrap();
    o
}

/// A host of this test's own that speaks TLS at 127.0.0.1: the list of authorities that names it, the port it
/// listens on, and the first lines of every request that reached it. It is set up with the ciphers cardboard itself
/// uses, which rustls marks as dated.
fn a_host_that_is_read(dir: &Path) -> (PathBuf, u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    a_host_at(dir, "127.0.0.1")
}

/// An address of this machine that is not its loopback, where it has one: what it would send from, were it to
/// send. Nothing is sent to find it.
fn an_address_of_this_machine() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(own) if !own.is_loopback() && !own.is_link_local() && !own.is_unspecified() => {
            Some(own.to_string())
        }
        _ => None,
    }
}

/// The same host, listening at an address of this machine that is given.
#[allow(deprecated)]
fn a_host_at(dir: &Path, address: &str) -> (PathBuf, u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};
    // A certificate that signs for itself, which is then the one authority the test tells cardboard to trust.
    let key = rcgen::KeyPair::generate().unwrap();
    let own = rcgen::CertificateParams::new(vec![address.to_string()]).unwrap().self_signed(&key).unwrap();
    let trusted = dir.join("trusted.pem");
    fs::write(&trusted, own.pem()).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let settings = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.der().clone()], key)
        .unwrap();
    let settings = Arc::new(settings);
    let listener = std::net::TcpListener::bind((address, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(vec![]));
    let heard = got.clone();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let (settings, heard) = (settings.clone(), heard.clone());
            std::thread::spawn(move || {
                let Ok(mut session) = rustls::ServerConnection::new(settings) else { return };
                let mut stream = rustls::Stream::new(&mut session, &mut client);
                // A request for /again is answered on a connection that stays, for a program that makes several
                // requests on one. Any other is answered and the connection closed.
                let mut head = loop {
                    let (mut head, mut some) = (vec![], [0u8; 4096]);
                    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                        match stream.read(&mut some) {
                            Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
                            _ => return,
                        }
                    }
                    if !head.starts_with(b"GET /again") {
                        break head;
                    }
                    heard.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nfrom a host\n");
                    let _ = stream.flush();
                };
                heard.lock().unwrap().push(String::from_utf8_lossy(&std::mem::take(&mut head)).into_owned());
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\nfrom a host\n");
                stream.conn.send_close_notify();
                let _ = stream.conn.write_tls(stream.sock);
            });
        }
    });
    (trusted, port, got)
}

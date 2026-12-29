//! Boxes: a system of their own from an image, root inside, and taking them apart. Needs Linux with bubblewrap and
//! `systemd-run --user`, and Rust's musl target: under an image a program has to be linked statically, as a release
//! is, and the tests build one.
#![cfg(target_os = "linux")]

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

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A folder of this test's own with a folder to work on and the files of an image: a Linux that holds one program.
fn base(test: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = Command::new("chmod").args(["-R", "u+rwX", "--"]).arg(&dir).output();
    let _ = fs::remove_dir_all(&dir);
    for folder in ["repo", "linux/bin", "linux/etc", "linux/usr/bin"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    fs::write(dir.join("repo/said"), "from the folder\n").unwrap();
    fs::write(dir.join("linux/etc/os"), "the image's own\n").unwrap();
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
    let o = cardboard(dir, &[&["in", name][..], options, &["--"], command].concat());
    (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
}

#[test]
fn a_box_has_a_system_of_its_own_and_root_in_it() {
    let dir = base("box");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let o = cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: small\n", ""));
    let o = cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("made: a\n", ""));

    // The command is this user, sees the image's system and the folder, and writes to the folder's place alone.
    // SAFETY: reads a number and can't fail.
    let me = unsafe { libc_getuid() }.to_string();
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "id"]), (me.clone(), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/os"]).0, "the image's own");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/said"]).0, "from the folder");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/work/new", "by the box"]).0, "written");
    let (said, code) = inside(&dir, "a", &[], &["/bin/probe", "write", "/usr/bin/tool", "x"]);
    assert!(
        said.starts_with("refused") && code == Some(1),
        "the system took a write from a command that is not root: {said}"
    );

    // Root in the box writes to its system, also where the image gives no write bit, and may give a file away.
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "id"]), ("0".to_string(), Some(0)));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    let (said, code) = inside(&dir, "a", &["--as-root"], &["/bin/probe", "give", "/usr/bin/tool", "33"]);
    // The call is answered as done and the kernel does nothing: the file is still root's.
    assert_eq!((said.as_str(), code), ("given, and it belongs to 0", Some(0)));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "env", "APT_CONFIG"]).0, "/run/apt.conf");
    assert_eq!(
        inside(&dir, "a", &["--as-root"], &["/bin/probe", "read", "/run/apt.conf"]).0,
        "APT::Sandbox::User \"root\";"
    );
    // What root installed is there for the next command, which is not root.
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/bin/tool"]).0, "installed");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/new"]).0, "by the box");

    // None of it is in the image or in the folder, and a second box on the same image has none of it.
    assert!(!linux.join("usr/bin/tool").exists() && !repo.join("new").exists());
    let image = dir.join("data/cardboard/images/small/files");
    assert!(!image.join("usr/bin/tool").exists(), "the image was written to");
    assert!(cardboard(&dir, &["make", "b", "--image", "small"]).status.success());
    assert_eq!(inside(&dir, "b", &[], &["/bin/probe", "there", "/usr/bin/tool"]).0, "false");
    assert_eq!(inside(&dir, "b", &[], &["/bin/probe", "there", "/work/said"]).0, "false");
    // The two files a box has its own of are in no layer.
    let top = dir.join("data/cardboard/boxes/a/system/top");
    assert_eq!(fs::read_to_string(top.join("usr/bin/tool")).unwrap(), "installed");
    assert!(fs::read_to_string(top.join("etc/hosts")).unwrap_or_default().is_empty(), "the box's hosts are in its layer");

    let o = cardboard(&dir, &["list"]);
    let listed = out(&o);
    assert!(
        listed.contains("on the image small, with ") && listed.contains("b  ") && listed.lines().count() == 2,
        "{listed}"
    );
    // The same for a program: an object in a line for each box, and for each thing this machine has or lacks.
    let lines = |words: &[&str]| -> Vec<serde_json::Value> {
        out(&cardboard(&dir, words)).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let boxes = lines(&["list", "--json"]);
    assert_eq!(boxes.len(), 2);
    assert_eq!(
        (boxes[0]["name"].as_str(), boxes[0]["image"].as_str(), boxes[0]["of"].as_str()),
        (Some("a"), Some("small"), repo.to_str())
    );
    assert!(boxes[1].get("of").is_none() && boxes[1].get("running").is_none() && boxes[1]["marks"] == 0, "{boxes:?}");
    let has = lines(&["machine", "--json"]);
    assert!(has.len() > 4 && has[..has.len() - 1].iter().all(|line| line["state"].is_string() && line["what"].is_string()));
    assert!(has[has.len() - 1]["boxes"] == true && has[has.len() - 1]["by_landlock"].is_boolean(), "{has:?}");
    for (words, why) in [
        (vec!["image", "drop", "small"], "2 boxes stand on the image small: a, b; drop them first"),
        (vec!["image", "add", "small", "--from", linux.to_str().unwrap()], "there is an image called small already"),
        (vec!["image", "add", "other", "--from", repo.to_str().unwrap()], "it holds neither `usr` nor `bin`"),
        (vec!["make", "a"], "there is a box called a already"),
        (vec!["make", "c", "--image", "no pe"], "no image called no pe is here, and it can't be fetched"),
        (vec!["in", "nope", "--", "true"], "no box called nope"),
        (vec!["in", "a", "true"], "put `--` before the command"),
        (vec!["make", "../x"], "can't be the name of a box"),
    ] {
        let o = cardboard(&dir, &words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    }
    // A box without an image sees this machine's programs, and has no system for a root to be root over.
    assert!(cardboard(&dir, &["make", "plain", "--of", repo.to_str().unwrap()]).status.success());
    let o = cardboard(&dir, &["in", "plain", "--as-root", "--", "true"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("has no system of its own"), "{}", err(&o));
    assert_eq!(inside(&dir, "plain", &[], &["cat", "/work/said"]).0, "from the folder");

    // Taken apart, they are gone, and what they stood on is as it was.
    assert!(cardboard(&dir, &["drop", "a", "b", "plain"]).status.success());
    assert_eq!(out(&cardboard(&dir, &["list"])), "");
    assert!(cardboard(&dir, &["image", "drop", "small"]).status.success());
    assert!(!dir.join("data/cardboard/images/small").exists() && linux.join("bin/probe").exists());
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "from the folder\n");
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

#[test]
fn an_image_is_fetched_by_its_name_and_laid_part_over_part() {
    let dir = base("fetched");
    let (_served, host) = registry(&dir);
    let image = format!("{host}/test/small:1");

    // Putting a box up on an image that is not here fetches it: the registry wants a pass first and hands one out,
    // names the image for several kinds of machine, and its parts are held against their checksums.
    let o = cardboard(&dir, &["make", "a", "--image", &image]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("made: a\n", format!("fetching {image}\n").as_str()));
    let listed = out(&cardboard(&dir, &["image", "list"]));
    assert!(listed.starts_with("small:1  ") && listed.trim_end().ends_with(&format!("from {image}")), "{listed}");
    let listed: serde_json::Value = serde_json::from_str(&out(&cardboard(&dir, &["image", "list", "--json"]))).unwrap();
    assert_eq!((listed["name"].as_str(), listed["from"].as_str()), (Some("small:1"), Some(image.as_str())));
    assert!(listed["checksum"].as_str().is_some_and(|sum| sum.starts_with("sha256:")), "{listed}");
    // The second part lies over the first: what it deleted is gone, and the folder it started anew holds its own.
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/os"]).0, "the first part's");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/new"]).0, "the second part's");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "there", "/etc/old"]).0, "false");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "there", "/usr/keep/a"]).0, "false");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/keep/c"]).0, "c");
    // Each part is kept by itself under its checksum, and what it deletes is no longer written as files of a name.
    let store = dir.join("data/cardboard/parts");
    let kept = || -> Vec<PathBuf> {
        let all = fs::read_dir(&store).unwrap().map(|entry| entry.unwrap().path());
        all.filter(|part| !part.file_name().unwrap().to_str().unwrap().starts_with('.')).collect()
    };
    assert_eq!(kept().len(), 2);
    assert!(kept().iter().all(|part| !part.join("etc/.wh.old").exists() && !part.join("usr/keep/.wh..wh..opq").exists()));
    assert!(!dir.join("data/cardboard/images/small:1/files").exists());
    // Root in the box writes where the image came without a write bit.
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "x"]).0, "written");
    // Without a command, the one the image names is run, with the image's variables. A command by its name alone is
    // found where the image says programs are, and a variable given here stands over the image's.
    let o = cardboard(&dir, &["in", "a"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("from the image\n", ""));
    assert_eq!(inside(&dir, "a", &[], &["probe", "env", "GREETING"]).0, "from the image");
    // But for the home folder: the image means its own user's, and the box's is the one a command can write to.
    assert_eq!(inside(&dir, "a", &[], &["probe", "env", "HOME"]).0, "/home/user");
    assert_eq!(inside(&dir, "a", &["--env", "HOME=/srv/app"], &["probe", "env", "HOME"]).0, "/srv/app");
    assert_eq!(inside(&dir, "a", &["--env", "GREETING=from here"], &["probe", "env", "GREETING"]).0, "from here");
    // A command starts in the folder the image names for it, which is made where the image does not have it. In a
    // box that works on a folder of yours, it starts in that.
    assert_eq!(inside(&dir, "a", &[], &["probe", "where"]).0, "/srv/app");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["probe", "write", "made-here", "x"]).0, "written");
    assert_eq!(inside(&dir, "a", &[], &["probe", "read", "/srv/app/made-here"]).0, "x");
    let repo = dir.join("repo");
    assert!(
        cardboard(&dir, &["make", "on-a-folder", "--image", "small:1", "--of", repo.to_str().unwrap()]).status.success()
    );
    assert_eq!(inside(&dir, "on-a-folder", &[], &["probe", "where"]).0, "/work");
    assert!(cardboard(&dir, &["drop", "on-a-folder"]).status.success());
    // Where the image says its programs are, a command still finds the one it asks this side with, by its name.
    let (told, code) = inside(&dir, "a", &[], &["cardboard", "ask", "host", "pypi.org"]);
    assert!(code == Some(2) && told.contains("nobody is there to ask"), "{told}");
    let o = cardboard(&dir, &["in", "a", "probe", "id"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("put `--` before the command"), "{}", err(&o));
    // A second box on it fetches nothing, and it can be fetched under another name.
    let o = cardboard(&dir, &["make", "b", "--image", "small:1"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("made: b\n", ""));
    let o = cardboard(&dir, &["image", "pull", &image, "--as", "again"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: again\n", ""));
    assert_eq!(kept().len(), 2, "an image under another name is made of the parts that are here");

    // An image the registry does not have, and a name that is no image's.
    let o = cardboard(&dir, &["image", "pull", &format!("{host}/test/small:2")]);
    assert!(o.status.code() == Some(4) && err(&o).contains("has no image test/small:2"), "{}", err(&o));
    let o = cardboard(&dir, &["make", "c", "--image", "not an image"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("is not the name of an image"), "{}", err(&o));
    // A part stays as long as an image is made of it, and goes with the last one that is.
    assert!(cardboard(&dir, &["drop", "a", "b"]).status.success());
    assert!(cardboard(&dir, &["image", "drop", "small:1"]).status.success());
    assert_eq!(kept().len(), 2);
    assert!(cardboard(&dir, &["image", "drop", "again"]).status.success());
    assert!(kept().is_empty());
    // A registry that says to slow down is asked again, for the list and for each part.
    let o = cardboard(&dir, &["image", "pull", &format!("{host}/test/busy:1"), "--as", "busy"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: busy\n", ""));
    assert_eq!(kept().len(), 2);
    assert!(cardboard(&dir, &["image", "drop", "busy"]).status.success());
    assert!(kept().is_empty());
    // A part that is not what the registry said it is: nothing of the image is kept, the parts that were right
    // neither.
    let blobs = dir.join("served/blobs");
    let mut parts: Vec<PathBuf> = fs::read_dir(&blobs).unwrap().map(|entry| entry.unwrap().path()).collect();
    parts.sort_by_key(|part| std::cmp::Reverse(fs::metadata(part).unwrap().len()));
    let part = parts.remove(0);
    fs::write(&part, "something else").unwrap();
    let o = cardboard(&dir, &["image", "pull", &image, "--as", "changed"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("is not what the registry said it is"), "{}", err(&o));
    assert!(!dir.join("data/cardboard/images/changed").exists());
    let left: Vec<String> = fs::read_dir(&store).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, [".lock"]);
}

/// Starts a command in a box and does not wait for it.
fn started(dir: &Path, name: &str, options: &[&str], command: &[&str]) -> std::process::Child {
    let mut c = Command::new(&built().0);
    c.args([&["in", name][..], options, &["--"], command].concat());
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

#[test]
fn a_second_command_joins_a_running_box_and_a_value_stays_outside() {
    let dir = base("joined");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    let running = dir.join("data/cardboard/boxes/a/cgroup");

    // While root's command runs, a second one joins its sandbox: it is root too, sees what the first wrote, and is
    // answered as root is.
    let mut first = started(&dir, "a", &["--as-root"], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "id"]), ("0".to_string(), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/usr/bin/joined", "by the second"]).0, "written");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "give", "/usr/bin/joined", "33"]).0, "given, and it belongs to 0");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/said"]).0, "from the folder");
    // It takes a variable of its own, and nothing that shapes the sandbox, which is the first command's.
    assert_eq!(inside(&dir, "a", &["--env", "MINE=1"], &["/bin/probe", "env", "MINE"]).0, "1");
    let (said, code) = inside(&dir, "a", &["--memory", "64"], &["/bin/probe", "id"]);
    assert!(
        code == Some(4) && said.contains("another one joins its sandbox") && said.contains("leave out --memory"),
        "{said}"
    );
    // A box that is running is not taken apart.
    let o = cardboard(&dir, &["drop", "a"]);
    assert!(
        o.status.code() == Some(4) && err(&o).contains("a is running a command, so nothing was taken apart"),
        "{}",
        err(&o)
    );
    // Ended as Ctrl-C or `kill` ends it: the sandbox goes with it, and the box is idle again.
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/bin/joined"]).0, "by the second");

    // A value that is named as a secret is not in the box: the command finds a stand-in, the same one every time.
    let secret = |name: &str| {
        let mut c = Command::new(&built().0);
        c.args(["in", name, "--secret", "TOKEN@api.example.com", "--", "/bin/probe", "env", "TOKEN"]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap()
    };
    let (once, again) = (out(&secret("a")), out(&secret("a")));
    assert!(once.starts_with("cardboard-stand-in-") && once == again && !once.contains("real"), "{once}{again}");
    // For such a command the box's list of authorities was this side's. The next command, which has no value to
    // use, finds its system's own list again, and not the empty file the other list was laid over.
    assert_eq!(
        inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/ssl/certs/ca-certificates.crt"]).0,
        "the image's own list"
    );
    // What does not go together is said before anything runs.
    for (options, why) in [
        (vec!["--secret", "TOKEN@api.example.com", "--network"], "with the whole network open nothing stands on that way"),
        (
            vec!["--request", "GET api.example.com/x", "--allow", "api.example.com"],
            "on the list of hosts as a whole and under --request",
        ),
        (vec!["--secret", "MISSING@api.example.com"], "this shell has no variable MISSING"),
        (vec!["--cpus", "none"], "give a number above 0"),
    ] {
        let mut c = Command::new(&built().0);
        c.args([&["in", "a"][..], &options, &["--", "/bin/probe", "id"]].concat());
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap();
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{options:?}: {}", err(&o));
        assert!(!err(&o).contains("the real value"));
    }
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_link_in_an_image_leads_no_mount_out_of_the_box() {
    let dir = base("links");
    let (linux, outside) = (dir.join("linux"), dir.join("outside"));
    fs::create_dir_all(&outside).unwrap();
    // An image that has links to a folder of this machine at the places where a box mounts its own.
    for place in ["work", "tmp", "home", "run", "proc"] {
        std::os::unix::fs::symlink(&outside, linux.join(place)).unwrap();
    }
    fs::remove_dir_all(linux.join("etc")).unwrap();
    std::os::unix::fs::symlink(&outside, linux.join("etc")).unwrap();
    assert!(cardboard(&dir, &["image", "add", "linked", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "linked"]).status.success());
    for who in [&[][..], &["--as-root"]] {
        for place in ["/work/x", "/tmp/x", "/home/user/x"] {
            assert_eq!(inside(&dir, "a", who, &["/bin/probe", "write", place, "by the box"]).0, "written", "{place}");
        }
    }
    // Root in the box lays a link of its own at such a place, and the next command still mounts in the box.
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "something of the box's landed outside it");
    let top = dir.join("data/cardboard/boxes/a/system/top");
    let _ = fs::remove_dir_all(top.join("tmp"));
    std::os::unix::fs::symlink(&outside, top.join("tmp")).unwrap();
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/tmp/y", "again"]).0, "written");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "a link in the box's own top led a mount outside");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_mark_seals_what_a_box_wrote_and_a_fork_stands_on_it() {
    let dir = base("marks");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;

    // Nothing written, nothing to mark. Then work and an install, sealed as the first mark.
    assert_eq!(said(&["mark", "a"]).0, "a has written nothing yet, so there is nothing to mark");
    assert_eq!(probe("a", &["write", "/work/one", "first"]), "written");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(said(&["mark", "a", "set", "up"]), ("a@1".to_string(), Some(0)));
    assert_eq!(said(&["mark", "a"]).0, "a@1: nothing has changed since");
    // The box's tops are empty again, and it holds what it held.
    let top = dir.join("data/cardboard/boxes/a");
    assert_eq!(fs::read_dir(top.join("files")).unwrap().count(), 0);
    assert_eq!(
        (probe("a", &["read", "/work/one"]), probe("a", &["read", "/usr/bin/tool"])),
        ("first".into(), "installed".into())
    );
    // A second mark with a file made and a file of the folder deleted.
    assert_eq!(probe("a", &["write", "/work/two", "second"]), "written");
    assert_eq!(probe("a", &["remove", "/work/said"]), "removed");
    assert_eq!(said(&["mark", "a"]).0, "a@2");

    // A fork stands on both marks and on nothing of what the first box writes afterwards, and the other way round.
    assert_eq!(probe("a", &["write", "/work/unsealed", "sealed by the fork"]), "written");
    assert_eq!(said(&["fork", "a", "b"]), ("made: b, on what a holds".to_string(), Some(0)));
    for (path, want) in [
        ("/work/one", "first"),
        ("/work/two", "second"),
        ("/usr/bin/tool", "installed"),
        ("/work/unsealed", "sealed by the fork"),
    ] {
        assert_eq!(probe("b", &["read", path]), want, "{path}");
    }
    assert_eq!(probe("b", &["there", "/work/said"]), "false");
    assert_eq!(probe("b", &["write", "/work/of-b", "b"]), "written");
    assert_eq!(probe("a", &["write", "/work/of-a", "a"]), "written");
    assert_eq!(
        (probe("a", &["there", "/work/of-b"]), probe("b", &["there", "/work/of-a"])),
        ("false".into(), "false".into())
    );

    // Back to the first mark: what came after is not held, and is not lost either.
    assert_eq!(said(&["back", "a", "1"]).0, "a holds what it held at mark 1. What it held before is mark 4");
    assert_eq!(
        (probe("a", &["there", "/work/two"]), probe("a", &["read", "/work/said"])),
        ("false".into(), "from the folder".into())
    );
    assert_eq!(probe("a", &["read", "/usr/bin/tool"]), "installed");
    let history = said(&["history", "a"]).0;
    let lines: Vec<&str> = history.lines().collect();
    assert_eq!(lines.len(), 4, "{history}");
    assert!(lines[0].starts_with("*   1  ") && lines[0].ends_with("over the start  \"set up\""), "{history}");
    assert!(lines[1].starts_with("    2  ") && lines[1].ends_with("over mark 1"), "{history}");
    assert!(
        lines[2].ends_with("over mark 2  \"before the fork to b\"")
            && lines[3].ends_with("over mark 3  \"before going back to 1\""),
        "{history}"
    );
    // The same for a program, with the mark each lies over and where the box is among them.
    let marks: Vec<serde_json::Value> =
        out(&cardboard(&dir, &["history", "a", "--json"])).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(marks.len(), 4);
    assert_eq!((marks[0]["n"].as_u64(), marks[0]["label"].as_str(), marks[0].get("over")), (Some(1), Some("set up"), None));
    assert!(marks[0]["here"] == true && marks[0].get("under").is_none() && marks[1].get("here").is_none(), "{marks:?}");
    assert_eq!((marks[3]["over"].as_u64(), marks[3]["label"].as_str()), (Some(3), Some("before going back to 1")));
    assert!(marks.iter().all(|mark| mark["layer"].is_string() && mark["when"].is_string()));
    // Forward again to what it held last, and back to what it stood on at first.
    assert_eq!(said(&["back", "a", "4"]).0, "a holds what it held at mark 4");
    assert_eq!(probe("a", &["read", "/work/of-a"]), "a");
    assert_eq!(said(&["back", "a", "0"]).0, "a holds what it stood on at first");
    assert_eq!(
        (probe("a", &["there", "/work/one"]), probe("a", &["there", "/usr/bin/tool"])),
        ("false".into(), "false".into())
    );
    assert_eq!(probe("a", &["read", "/work/said"]), "from the folder");
    // Neither the image nor the folder was written to by any of it.
    assert!(repo.join("said").exists() && !repo.join("one").exists() && !linux.join("usr/bin/tool").exists());

    for (words, why) in [
        (vec!["back", "a", "9"], "a has no mark 9"),
        (vec!["back", "a", "first"], "is not the number of a mark"),
        (vec!["fork", "a", "b"], "there is a box called b already"),
        (vec!["mark", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // The layers are kept for as long as a box knows them. The first box gone, the fork still stands.
    let layers = || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().count();
    assert_eq!(layers(), 4);
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
    assert_eq!(layers(), 3, "the layer only the first box knew is still there, or one the fork stands on is gone");
    assert_eq!(
        (probe("b", &["read", "/work/two"]), probe("b", &["read", "/usr/bin/tool"])),
        ("second".into(), "installed".into())
    );
    assert!(cardboard(&dir, &["drop", "b"]).status.success());
    assert_eq!(layers(), 0);
}

/// A command in a box that is given these bytes to read: what it wrote, what was said beside it, and how it ended.
fn fed(dir: &Path, name: &str, command: &[&str], bytes: &[u8]) -> Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut c = Command::new(&built().0);
    c.args([&["in", name, "--"][..], command].concat());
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

#[test]
fn a_folder_is_shown_at_its_own_path_and_a_commands_input_and_output_are_its_own() {
    let dir = base("same");
    let (linux, repo) = (dir.join("linux"), fs::canonicalize(dir.join("repo")).unwrap());
    let at = repo.to_str().unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert_eq!(said(&["make", "a", "--image", "small", "--of", at, "--same-path"]), ("made: a".to_string(), Some(0)));

    // A command starts in the folder, at the path the folder has out here, and reads and writes it there. What it
    // writes is the box's, as it is at /work, and at /work there is nothing.
    assert_eq!(probe("a", &["where"]), at);
    assert_eq!(probe("a", &["read", &format!("{at}/said")]), "from the folder");
    assert_eq!(probe("a", &["write", &format!("{at}/new"), "by the box"]), "written");
    assert_eq!(probe("a", &["there", "/work/said"]), "false");
    assert!(!repo.join("new").exists(), "what the box wrote reached the folder");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "where"]).0, at);
    let listed = said(&["list"]).0;
    assert!(listed.ends_with(&format!("on the image small, with {at} at its own path")), "{listed}");
    // The folders that lead to it were made in the box's system for the mount, and are no part of what a mark seals.
    assert_eq!(said(&["mark", "a"]).0, "a@1");
    let layers = dir.join("data/cardboard/layers");
    let sealed: Vec<PathBuf> = fs::read_dir(&layers).unwrap().map(|layer| layer.unwrap().path()).collect();
    assert!(sealed.len() == 1 && sealed[0].join("work/new").exists() && !sealed[0].join("system").exists(), "{sealed:?}");
    // A fork shows it at the same path, and so does a command that joins a running one.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!(probe("b", &["read", &format!("{at}/new")]), "by the box");
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &["where"]), at);

    // What a command is given to read is what it reads, and what it writes is all there is on standard output:
    // every byte there is, and more of them than a pipe holds. A command that joins is given the same.
    let bytes: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
    let o = fed(&dir, "a", &["/bin/probe", "pass"], &bytes);
    assert!(o.stdout == bytes && o.stderr.is_empty() && o.status.code() == Some(0), "joined: {}", err(&o));
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    let o = fed(&dir, "a", &["/bin/probe", "pass"], &bytes);
    assert!(o.stdout == bytes && o.stderr.is_empty() && o.status.code() == Some(0), "{}", err(&o));
    // It ends as the command ends, and cardboard adds no word of its own to either.
    let o = fed(&dir, "a", &["/bin/probe", "end", "7"], b"");
    assert!(o.stdout.is_empty() && o.stderr.is_empty() && o.status.code() == Some(7), "{}", err(&o));

    // A box on this machine's programs shows the folder the same way.
    assert!(cardboard(&dir, &["make", "plain", "--of", at, "--same-path"]).status.success());
    assert_eq!(inside(&dir, "plain", &[], &["sh", "-c", "pwd && cat said"]).0, format!("{at}\nfrom the folder"));
    // A folder in /tmp lies in the box's own /tmp, which is still the box's around it.
    let tmp = std::env::temp_dir().join(format!("cardboard-same-{}", std::process::id()));
    fs::create_dir_all(&tmp).unwrap();
    let tmp = fs::canonicalize(&tmp).unwrap();
    fs::write(tmp.join("said"), "from a folder in /tmp\n").unwrap();
    assert!(
        cardboard(&dir, &["make", "t", "--image", "small", "--of", tmp.to_str().unwrap(), "--same-path"]).status.success()
    );
    assert_eq!(probe("t", &["where"]), tmp.to_str().unwrap());
    assert_eq!(probe("t", &["read", "said"]), "from a folder in /tmp");
    assert_eq!(probe("t", &["write", "/tmp/beside", "the box's own"]), "written");
    assert!(!Path::new("/tmp/beside").exists());

    let outer = dir.to_str().unwrap();
    for (words, why) in [
        (vec!["make", "x", "--same-path"], "name the folder with --of"),
        (vec!["make", "x", "--of", "/usr/bin", "--same-path"], "/usr/bin lies in /usr, which is a box's own"),
        (vec!["make", "x", "--of", "/", "--same-path"], "would lie over /proc"),
        (vec!["in", "a", "--tool", outer, "--", "true"], "the two would lie over each other"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    assert!(cardboard(&dir, &["drop", "a", "b", "plain", "t"]).status.success());
    fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn a_box_keeps_one_record_of_what_it_did() {
    use serde_json::Value;
    let dir = base("record");
    let (linux, repo) = (dir.join("linux"), fs::canonicalize(dir.join("repo")).unwrap());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat());
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());

    // Work, an install as root, a command that ends badly, and a file of the folder deleted. Then a mark.
    assert_eq!(probe("a", &["write", "/work/one", "first"]).0, "written");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(probe("a", &["end", "3"]).1, Some(3));
    assert_eq!(probe("a", &["remove", "/work/said"]).0, "removed");
    assert_eq!(said(&["mark", "a", "set", "up"]).0, "a@1");
    // A command with a way out to one address of this machine, which it reaches, and to nothing else, which it
    // asks for all the same; and with a value that stays out here. Beside it a second command joins.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let here = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let options = ["--allow", here.as_str(), "--secret", "TOKEN@api.example.com", "--env", "PLAIN=seen in the box"];
    let gated = |command: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args([&["in", "a"][..], &options, &["--"], command].concat());
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap();
        (out(&o).trim().to_string(), err(&o).trim().to_string())
    };
    assert_eq!(gated(&["/bin/probe", "connect", &here]).0, "HTTP/1.1 200 Connection established");
    let (answer, told) = gated(&["/bin/probe", "connect", "pypi.org:443"]);
    assert_eq!(
        answer,
        "HTTP/1.1 403 Forbidden: cardboard: pypi.org:443 is not among the hosts this box may reach. Whoever started it can add --allow pypi.org"
    );
    assert!(told.contains("a asked for hosts it may not reach: pypi.org:443"), "{told}");
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &["there", "/work/one"]).0, "true");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert!(said(&["back", "a", "0"]).0.starts_with("a holds what it stood on at first"));

    // The record, as it is kept: one line for each of those, in the order they happened.
    let o = cardboard(&dir, &["log", "a", "--json"]);
    let lines: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let kinds: Vec<&str> = lines.iter().map(|line| line["what"].as_str().unwrap()).collect();
    let both = ["command", "ended"];
    let want = [
        &["made"][..],
        &both,
        &both,
        &both,
        &both,
        &["mark"],
        &both,
        &both,
        &["command"; 2],
        &["ended"; 2],
        &["forked", "back"],
    ];
    assert_eq!(kinds, want.concat(), "{}", out(&o));
    assert!(lines.iter().all(|line| line["at"].as_str().is_some_and(|at| at.len() == 24 && at.ends_with('Z'))));
    assert_eq!((lines[0]["image"].as_str(), lines[0]["of"].as_str()), (Some("small"), repo.to_str()));
    // A command with its words, who it was and what it could reach, and under the same name how it ended.
    let (began, ended) = (&lines[1], &lines[2]);
    assert_eq!(began["words"], serde_json::json!(["/bin/probe", "write", "/work/one", "first"]));
    assert_eq!((began["as"].as_str(), began["network"].as_str()), (Some("user"), Some("none")));
    assert_eq!(began["limits"], serde_json::json!({"memory_mb": 1024, "processes": 256}));
    assert!(began["id"].as_str().is_some_and(|id| id.len() == 8) && began["id"] == ended["id"]);
    assert!(ended["code"] == 0 && ended["seconds"].as_f64().is_some() && ended["cpu_seconds"].as_f64().is_some());
    assert_eq!((lines[3]["as"].as_str(), lines[6]["code"].as_i64()), (Some("root"), Some(3)));
    // The mark, with what it sealed by the paths the box knows: the system's first.
    let mark = &lines[9];
    assert_eq!((mark["n"].as_u64(), mark["label"].as_str(), mark.get("over")), (Some(1), Some("set up"), None));
    assert_eq!((mark["written"].as_u64(), mark["deleted"].as_u64()), (Some(2), Some(1)));
    assert_eq!(mark["paths"], serde_json::json!({"written": ["/usr/bin/tool", "/work/one"], "deleted": ["/work/said"]}));
    // What it could reach, what it asked for, and the name of the value: never the value, nor what a variable held.
    let (began, ended) = (&lines[10], &lines[11]);
    assert_eq!(began["network"].as_str(), Some("hosts"));
    assert_eq!(began["allow"], serde_json::json!([here, "api.example.com"]));
    assert_eq!(
        (&began["values"], &began["env"]),
        (&serde_json::json!(["TOKEN@api.example.com"]), &serde_json::json!(["PLAIN"]))
    );
    assert_eq!(ended["hosts"], serde_json::json!({"allowed": [here]}));
    assert_eq!(lines[13]["hosts"], serde_json::json!({"refused": ["pypi.org:443"]}));
    assert!(!out(&o).contains("the real value") && !out(&o).contains("seen in the box"), "{}", out(&o));
    // The command that joined says so, and nothing of who it is: that is the first one's. Each ends under its name.
    let (first, joined) = (&lines[14], &lines[15]);
    assert!(first.get("joined").is_none() && joined["joined"] == true && joined.get("as").is_none(), "{joined}");
    let ends: Vec<&Value> = lines[16..18].iter().collect();
    assert!(ends.iter().any(|end| end["id"] == joined["id"] && end["code"] == 0), "{ends:?}");
    // It was told to end as this program was, and ended for it: 128 and the number of that signal.
    assert!(ends.iter().any(|end| end["id"] == first["id"] && end["code"] == 143), "{ends:?}");
    assert_eq!((lines[18]["to"].as_str(), lines[18]["mark"].as_u64(), lines[19].get("to")), (Some("b"), Some(1), None));
    // The fork has a record of its own, which begins with where it came from.
    let o = cardboard(&dir, &["log", "b", "--json"]);
    let fork: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(fork.len(), 1);
    assert_eq!(fork[0]["from"], serde_json::json!({"box": "a", "mark": 1}));

    // The same, for a person: a line for each, with the time first.
    let told = said(&["log", "a"]).0;
    let told: Vec<&str> = told.lines().collect();
    assert_eq!(told.len(), lines.len());
    assert!(told.iter().all(|line| line.starts_with("20") && &line[19..21] == "  "), "{told:?}");
    assert!(told[0].ends_with(&format!("put up on the image small, with {} at /work", repo.display())), "{}", told[0]);
    assert!(told[3].ends_with("began: /bin/probe write /usr/bin/tool installed  (as root)"), "{}", told[3]);
    assert!(told[9].ends_with("mark 1 \"set up\", over the start: 2 files written, 1 deleted"), "{}", told[9]);
    assert!(told[13].ends_with("; asked for and refused: pypi.org:443"), "{}", told[13]);
    assert!(told[19].ends_with("back to the start"), "{}", told[19]);
    // It is out here, where nothing in the box reaches it, and a command that could not be written into it is not
    // run.
    let record = dir.join("data/cardboard/boxes/a/record.jsonl");
    assert_eq!(probe("a", &["there", record.to_str().unwrap()]).0, "false");
    let before = fs::read_to_string(&record).unwrap();
    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap();
    let (why, code) = probe("a", &["write", "/work/unseen", "x"]);
    assert!(code == Some(4) && why.contains("a keeps a record of its commands, and this one could not be written"), "{why}");
    fs::remove_dir(&record).unwrap();
    fs::write(&record, before).unwrap();
    assert_eq!(probe("a", &["there", "/work/unseen"]).0, "false");

    for (words, why) in [
        (vec!["log", "nope"], "no box called nope"),
        (vec!["log", "a", "--yaml"], "don't know `--yaml`"),
        (vec!["log", "--json"], "name the box"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    assert!(cardboard(&dir, &["drop", "a", "b"]).status.success());
}

#[test]
fn a_command_asks_from_inside_for_a_host_and_is_given_it_or_refused() {
    use serde_json::Value;
    let dir = base("asked");
    let linux = dir.join("linux");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let in_box = |words: &[&str]| inside(&dir, "a", &[], words);
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small"]).status.success());
    // A host that this test is, at an address of this machine that is not its loopback: a box does not ask for
    // that one. Which address that is, is found without a packet being sent.
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let route = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    route.connect("192.0.2.1:9").expect("the test needs an address of this machine besides its loopback");
    let here = format!("{}:{}", route.local_addr().unwrap().ip(), listener.local_addr().unwrap().port());
    fn asks<'a>(more: &[&'a str]) -> Vec<&'a str> {
        [&["/run/bin/cardboard", "ask", "host"][..], more].concat()
    }

    // In a box that takes no askings, a command that asks is told that nobody is there.
    let (told, code) = in_box(&asks(&[&here]));
    assert!(code == Some(2) && told.contains("nobody is there to ask"), "{told}");
    // In one that does, and has no way out at all: a refusal says how to ask.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &["--ask"], &["/bin/probe", "wait", "60"]);
    until("the first command to run", || running.exists());
    let refusal = format!(
        "HTTP/1.1 403 Forbidden: cardboard: {here} is not among the hosts this box may reach. Ask for it with \
         `cardboard ask host {here} --why WORDS`"
    );
    assert_eq!(said(&["asked", "a"]), ("a asks for nothing now".to_string(), Some(0)));
    assert_eq!(in_box(&["/bin/probe", "connect", &here]).0, refusal);
    // The host that was tried is asked for by that alone: whoever started the box is shown it, and nobody in the
    // box waits.
    let tried = |n: u32, host: &str| {
        let line = format!("{n}  a way to {host}  (tried, and not asked for)");
        until("what was tried to be listed", || out(&cardboard(&dir, &["asked", "a"])).trim() == line);
    };
    tried(1, &here);
    let kept: Value = serde_json::from_str(&out(&cardboard(&dir, &["asked", "a", "--json"]))).unwrap();
    assert_eq!(
        (kept["for"].as_str(), kept["host"].as_str(), kept["tried"].as_bool()),
        (Some("host"), Some(here.as_str()), Some(true))
    );

    // It asks, and waits. Out here the asking is listed with what is asked for as this side read it, and the box's
    // reason as the box's own. A yes gives the host, and the command that asked is told so.
    let waits_for = |n: u32, host: &str| {
        let line = format!("{n}  a way to {host}");
        until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).starts_with(&line));
    };
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&[&here, "--why", "to reach the test"])));
        let asked = format!("2  a way to {here}  (in the box's own words: to reach the test)");
        until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).lines().any(|line| line == asked));
        let kept = out(&cardboard(&dir, &["asked", "a", "--json"]));
        let kept: Value = serde_json::from_str(kept.lines().last().unwrap()).unwrap();
        assert_eq!(
            (kept["n"].as_u64(), kept["for"].as_str(), kept["host"].as_str(), kept["tried"].as_bool()),
            (Some(2), Some("host"), Some(here.as_str()), None)
        );
        assert_eq!(said(&["answer", "a", "2", "yes"]).0, format!("a has a way to {here} for as long as its command runs"));
        let given = format!("given: {here} can be reached from this box for as long as its command runs");
        assert_eq!(asker.join().unwrap(), (given, Some(0)));
    });
    assert_eq!(in_box(&["/bin/probe", "connect", &here]).0, "HTTP/1.1 200 Connection established");
    assert_eq!(in_box(&asks(&[&here])), (format!("{here} is on this box's list already"), Some(0)));
    // What was tried is no longer asked for, now that the host is on the box's list.
    until("what was tried to be taken back", || said(&["asked", "a"]).0 == "a asks for nothing now");
    // A no, an asking that nobody answers in the time it gave, and one that is not understood.
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&["pypi.org"])));
        waits_for(3, "pypi.org");
        assert_eq!(said(&["answer", "a", "3", "no"]).0, "a was refused a way to pypi.org");
        assert_eq!(asker.join().unwrap(), ("refused: pypi.org stays closed to this box".to_string(), Some(1)));
    });
    let (told, code) = in_box(&asks(&["example.org:8080", "--wait", "1"]));
    assert!(code == Some(2) && told.starts_with("no answer came, so example.org:8080 stays closed"), "{told}");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "network", "all"]);
    assert!(
        code == Some(4) && told.contains("`network` can't be asked for; a host, a request, a higher limit and a value can"),
        "{told}"
    );
    // More memory than the box was given: asked for with what it has beside it, and its limit is raised on a yes.
    let limit = || {
        let cgroup = PathBuf::from(fs::read_to_string(&running).unwrap().trim());
        fs::read_to_string(cgroup.join("memory.max")).unwrap().trim().parse::<u64>().unwrap() >> 20
    };
    assert_eq!(limit(), 1024);
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&["/run/bin/cardboard", "ask", "memory", "2048", "--why", "the linker"]));
        until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).starts_with("5  "));
        let listed = out(&cardboard(&dir, &["asked", "a"]));
        let shown = "5  2048 MB of memory, where it has 1024 MB of memory  (in the box's own words: the linker)";
        assert_eq!(listed.trim(), shown);
        assert_eq!(said(&["answer", "a", "5", "yes"]).0, "a has 2048 MB of memory for as long as its command runs");
        let given = "given: this box has 2048 MB of memory for as long as its command runs";
        assert_eq!(asker.join().unwrap(), (given.to_string(), Some(0)));
    });
    assert_eq!(limit(), 2048);
    let has = ("this box has 2048 MB of memory already".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "512"]), has);
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "processes", "512", "--wait", "1"]);
    assert!(code == Some(2) && told.starts_with("no answer came, so this box stays at 256 processes"), "{told}");
    // This machine itself is not asked for: whoever answered would read a host and open what listens out here.
    let (told, code) = in_box(&asks(&["127.0.0.1:6379"]));
    assert!(code == Some(1) && told.contains("a box does not ask for those"), "{told}");
    for (words, why) in [
        (vec!["answer", "a", "9", "yes"], "a is not asking 9, or no longer"),
        (vec!["answer", "a", "1", "yes"], "a is not asking 1, or no longer"),
        (vec!["answer", "a", "one", "yes"], "is not the number of an asking"),
        (vec!["answer", "a", "1", "maybe"], "yes, always or no is"),
        (vec!["asked", "nope"], "no box called nope"),
        (vec!["in", "a", "--ask", "--network", "--", "true"], "give one of the two"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // A host that is tried and refused, and then given by whoever was shown it: the next try reaches it. One that
    // is refused stays closed, to a program that asks for it too, and is not shown again.
    let third = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let third = format!("{}:{}", route.local_addr().unwrap().ip(), third.local_addr().unwrap().port());
    assert!(in_box(&["/bin/probe", "connect", &third]).0.starts_with("HTTP/1.1 403 Forbidden"));
    tried(7, &third);
    // Answered for good, it is what the box is entered with from now on, written down by whoever runs its command.
    assert_eq!(said(&["with", "a"]).0, "a is entered with nothing but what each command is given");
    let kept = format!("a has a way to {third} for as long as its command runs, and is entered with it from now on");
    assert_eq!(said(&["answer", "a", "7", "always"]).0, kept);
    assert_eq!(said(&["with", "a"]).0, format!("a is entered with: --allow {third}"));
    until("the host to be reached", || {
        in_box(&["/bin/probe", "connect", &third]).0 == "HTTP/1.1 200 Connection established"
    });
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    tried(8, "tried.example:8443");
    assert_eq!(said(&["answer", "a", "8", "no"]).0, "a was refused a way to tried.example:8443");
    // The refusal is in the record once it is kept, and from then on a program that asks is refused unasked.
    until("the refusal to be kept", || out(&cardboard(&dir, &["log", "a"])).contains("tried to reach tried.example:8443"));
    let (told, code) = in_box(&asks(&["tried.example:8443"]));
    assert!(code == Some(1) && told.contains("it was refused before"), "{told}");
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    // A program that knows of no proxy asks for a name's address and is told that there is no such name. That name
    // is shown as well, and once it is given, it has an address.
    assert_eq!(in_box(&["/bin/probe", "lookup", "named.example"]).0, "no address");
    tried(9, "named.example");
    assert_eq!(said(&["answer", "a", "9", "yes"]).0, "a has a way to named.example for as long as its command runs");
    until("the name to have an address", || in_box(&["/bin/probe", "lookup", "named.example"]).0.starts_with("198.1"));
    // This machine is not shown when it is tried: the asking after this one has the number that follows the last.
    assert!(in_box(&["/bin/probe", "connect", "127.0.0.1:6379"]).0.starts_with("HTTP/1.1 403 Forbidden"));

    // An answer that holds for the box: the command has what it asked for, and every command after it is entered
    // with that, as `cardboard with` says. Of a limit there is one, and the one given last holds.
    let second = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let other = format!("{}:{}", route.local_addr().unwrap().ip(), second.local_addr().unwrap().port());
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&asks(&[&other])));
        waits_for(10, &other);
        let kept = format!("a has a way to {other} for as long as its command runs, and is entered with it from now on");
        assert_eq!(said(&["answer", "a", "10", "always"]).0, kept);
        let given = format!("given: {other} can be reached from this box for as long as its command runs");
        assert_eq!(asker.join().unwrap(), (given, Some(0)));
    });
    assert_eq!(in_box(&["/bin/probe", "connect", &other]).0, "HTTP/1.1 200 Connection established");
    for (n, amount) in [(11, "3072"), (12, "4096")] {
        std::thread::scope(|both| {
            let asker = both.spawn(|| in_box(&["/run/bin/cardboard", "ask", "memory", amount]));
            until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).starts_with(&format!("{n}  ")));
            let (text, code) = said(&["answer", "a", &n.to_string(), "always"]);
            assert!(code == Some(0) && text.ends_with("and is entered with it from now on"), "{text}");
            assert_eq!(asker.join().unwrap().1, Some(0));
        });
    }
    assert_eq!(limit(), 4096);
    assert_eq!(said(&["with", "a"]).0, format!("a is entered with: --allow {third} --allow {other} --memory 4096"));
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // What was given with a yes lasted as long as that command. The next one starts with what it is given itself,
    // and with what the box is entered with: the host that was given for good, and the memory.
    let (told, code) = inside(&dir, "a", &["--ask"], &["/bin/probe", "connect", &here]);
    assert!(code == Some(0) && told.starts_with("HTTP/1.1 403 Forbidden"), "{told}");
    assert_eq!(in_box(&["/bin/probe", "connect", &other]).0, "HTTP/1.1 200 Connection established");
    let mut next = started(&dir, "a", &[], &["/bin/probe", "wait", "60"]);
    until("the next command to run", || running.exists());
    assert_eq!(limit(), 4096);
    assert!(Command::new("kill").arg(next.id().to_string()).status().unwrap().success());
    let _ = next.wait();
    until("the box to be idle", || !running.exists());
    // Every asking is in the record, under the command that ran, with how it ended and who decided.
    let o = cardboard(&dir, &["log", "a", "--json"]);
    let lines: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let command = lines.iter().find(|line| line["what"] == "command" && line["ask"] == true).unwrap();
    let asked: Vec<&Value> = lines.iter().filter(|line| line["what"] == "asked").collect();
    let short: Vec<(&str, &str, &str)> = asked
        .iter()
        .map(|line| {
            let what = line["host"].as_str().unwrap_or_else(|| line["for"].as_str().unwrap());
            (what, line["answer"].as_str().unwrap(), line["by"].as_str().unwrap())
        })
        .collect();
    let want = [
        (here.as_str(), "yes", "answer"),
        ("pypi.org", "no", "answer"),
        ("example.org:8080", "none", "nobody"),
        ("memory", "yes", "answer"),
        ("processes", "none", "nobody"),
        ("127.0.0.1:6379", "no", "rule"),
        (third.as_str(), "yes", "answer"),
        ("tried.example:8443", "no", "answer"),
        ("tried.example:8443", "no", "rule"),
        ("named.example", "yes", "answer"),
        (other.as_str(), "yes", "answer"),
        ("memory", "yes", "answer"),
        ("memory", "yes", "answer"),
    ];
    assert_eq!(short, want);
    assert_eq!((asked[3]["amount"].as_u64(), asked[3]["has"].as_u64()), (Some(2048), Some(1024)));
    let waited = |line: &&Value| line["by"] == "rule" || line["seconds"].as_f64().is_some();
    assert!(asked.iter().all(|line| line["id"] == command["id"] && waited(line)), "{asked:?}");
    assert_eq!(asked[0]["why"].as_str(), Some("to reach the test"));
    let told = said(&["log", "a"]).0;
    let given = format!("asked for a way to {here} (in its own words: to reach the test): given");
    assert!(told.contains(&given) && told.contains("asked for a way to pypi.org: refused"), "{told}");
    assert!(told.contains(&format!("tried to reach {third}, which was not on its list: given")), "{told}");
    assert!(told.contains("tried to reach tried.example:8443, which was not on its list: refused"), "{told}");
    // An asking that a command left which is over is nobody's: no program is there to be given anything.
    let left = dir.join("data/cardboard/boxes/a/desk");
    fs::create_dir_all(&left).unwrap();
    fs::write(left.join("99.json"), r#"{"n": 99, "for": "host", "host": "left.example"}"#).unwrap();
    for answer in ["yes", "always"] {
        let (told, code) = said(&["answer", "a", "99", answer]);
        assert!(code == Some(4) && told.contains("a runs no command now"), "{told}");
    }
    assert!(left.join("99.json").exists() && !said(&["with", "a"]).0.contains("left.example"));
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn what_was_said_beforehand_answers_a_box_and_nobody_is_asked() {
    use serde_json::Value;
    // The host of this test listens at an address of this machine that is not its loopback, where it has one.
    let Some(own) = an_address_of_this_machine() else {
        eprintln!("this machine has no address but its loopback: no host was given by what was said beforehand");
        return;
    };
    let dir = base("beforehand");
    let linux = dir.join("linux");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let in_box = |words: &[&str]| inside(&dir, "a", &[], words);
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small"]).status.success());
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let here = format!("{own}:{}", listener.local_addr().unwrap().port());

    // An answer is for a box whose commands may ask, and is written as an answer.
    let (told, code) = inside(&dir, "a", &["--answer", "no"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && told.contains("enter the box with --ask as well"), "{told}");
    let (told, code) = inside(&dir, "a", &["--ask", "--answer", "perhaps"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && told.contains("--answer 'perhaps': write `yes host HOST`"), "{told}");
    // That is said when a box is to keep one, too, and not when it is first entered.
    for words in
        [&["with", "a", "--ask", "--answer", "perhaps"][..], &["make", "b", "--image", "small", "--ask", "--answer", "yes"]]
    {
        let (told, code) = said(words);
        assert!(code == Some(4) && told.contains("write `yes host HOST`"), "{told}");
    }
    for words in [&["with", "a", "--answer", "no"][..], &["make", "b", "--image", "small", "--answer", "no host"]] {
        let (told, code) = said(words);
        assert!(code == Some(4) && told.contains("give --ask as well"), "{told}");
    }
    assert_eq!(said(&["with", "a"]).0, "a is entered with nothing but what each command is given");

    // The host of this test and memory up to 2048 MB are given, every other host and every asking for processes
    // is refused, and of the rest nothing is said.
    let yes = format!("yes host {here}");
    let answers =
        ["--ask", "--answer", &yes, "--answer", "yes memory 2048", "--answer", "no host", "--answer", "no processes"];
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &answers, &["/bin/probe", "wait", "60"]);
    until("the first command to run", || running.exists());
    // A program tries the host and is refused, as it is not on the list. That it tried is answered by what was
    // said, and its next try reaches the host.
    assert!(in_box(&["/bin/probe", "connect", &here]).0.starts_with("HTTP/1.1 403 Forbidden"));
    until("the host to be reached", || in_box(&["/bin/probe", "connect", &here]).0 == "HTTP/1.1 200 Connection established");
    until("that to be in the record", || out(&cardboard(&dir, &["log", "a"])).contains("tried to reach"));
    // A host that the answers refuse: a program that asks is told so at once, and one that tries is left alone.
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "host", "other.example", "--why", "to see"]);
    assert!(code == Some(1) && told.contains("other.example stays closed to this box"), "{told}");
    assert!(told.contains("Whoever started the box said so beforehand, and nobody is asked"), "{told}");
    assert!(in_box(&["/bin/probe", "connect", "tried.example:8443"]).0.starts_with("HTTP/1.1 403 Forbidden"));
    // Memory up to what was said is given, and the limit is raised. More than that is asked of whoever is there,
    // who is nobody here.
    let limit = || {
        let cgroup = PathBuf::from(fs::read_to_string(&running).unwrap().trim());
        fs::read_to_string(cgroup.join("memory.max")).unwrap().trim().parse::<u64>().unwrap() >> 20
    };
    let given = ("given: this box has 2048 MB of memory for as long as its command runs".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "2048"]), given);
    assert_eq!(limit(), 2048);
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "memory", "4096", "--wait", "1"]);
    assert!(code == Some(2) && told.starts_with("no answer came, so this box stays at 2048 MB of memory"), "{told}");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "processes", "512"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    // Nothing was asked of anybody but the one thing that no answer named, which has the first number.
    assert_eq!(said(&["asked", "a"]).0, "a asks for nothing now");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // The record has each with who decided: what was said beforehand, and nobody.
    let lines: Vec<Value> =
        out(&cardboard(&dir, &["log", "a", "--json"])).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let asked: Vec<String> = lines
        .iter()
        .filter(|line| line["what"] == "asked")
        .map(|line| {
            let what = line["host"].as_str().unwrap_or_else(|| line["for"].as_str().unwrap());
            format!("{what} {} {} {}", line["answer"], line["by"], line["n"])
        })
        .collect();
    let want = [
        format!(r#"{here} "yes" "beforehand" null"#),
        r#"other.example "no" "beforehand" null"#.to_string(),
        r#"memory "yes" "beforehand" null"#.to_string(),
        r#"memory "none" "nobody" 1"#.to_string(),
        r#"processes "no" "beforehand" null"#.to_string(),
    ];
    assert_eq!(asked, want);
    let told = said(&["log", "a"]).0;
    assert!(
        told.contains(&format!("tried to reach {here}, which was not on its list: given, as was said beforehand")),
        "{told}"
    );
    assert!(told.contains("asked for a way to other.example (in its own words: to see): refused, as was said beforehand"));

    // A box keeps its answers as it keeps what else it is entered with, and a command that is given nothing has them.
    assert_eq!(said(&["with", "a", "--ask", "--answer", "no host", "--answer", "yes memory 1536"]).1, Some(0));
    assert_eq!(said(&["with", "a"]).0, "a is entered with: --ask --answer 'no host' --answer 'yes memory 1536'");
    let (told, code) = in_box(&["/run/bin/cardboard", "ask", "host", "other.example"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    let given = ("given: this box has 1536 MB of memory for as long as its command runs".to_string(), Some(0));
    assert_eq!(in_box(&["/run/bin/cardboard", "ask", "memory", "1536"]), given);
    // What a command is given itself comes before what the box is entered with: its yes holds over the box's no.
    let own = ["--answer", "yes host named.example"];
    let (told, code) = inside(&dir, "a", &own, &["/run/bin/cardboard", "ask", "host", "named.example"]);
    assert_eq!(
        (told.as_str(), code),
        ("given: named.example can be reached from this box for as long as its command runs", Some(0))
    );
    let (told, code) = inside(&dir, "a", &own, &["/run/bin/cardboard", "ask", "host", "other.example"]);
    assert!(code == Some(1) && told.contains("said so beforehand"), "{told}");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn what_a_box_changed_is_listed_and_comes_out_as_a_patch() {
    let dir = base("changed");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    fs::create_dir_all(repo.join("src")).unwrap();
    for (file, text) in [("src/a", "one\ntwo\nthree\n"), ("src/b", "to be deleted\n"), ("kept", "as it was\n")] {
        fs::write(repo.join(file), text).unwrap();
    }
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    assert_eq!(said(&["changed", "a"]), (String::new(), Some(0)));

    // A file changed, one added, one deleted, and something installed. A command that changes nothing adds nothing,
    // and neither does what the sandbox lays into the box's system for itself.
    assert_eq!(probe(&["write", "/work/src/a", "one\n2\nthree\n"]), "written");
    assert_eq!(probe(&["write", "/work/new", "new\n"]), "written");
    assert_eq!(probe(&["remove", "/work/src/b"]), "removed");
    assert_eq!(probe(&["read", "/work/kept"]), "as it was");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    let first = "added    /usr/bin/tool\nadded    /work/new\nchanged  /work/src/a\ndeleted  /work/src/b";
    assert_eq!(said(&["changed", "a"]).0, first);
    let for_a_program = "{\"how\":\"added\",\"path\":\"/usr/bin/tool\"}\n{\"how\":\"added\",\"path\":\"/work/new\"}\n\
                         {\"how\":\"changed\",\"path\":\"/work/src/a\"}\n{\"how\":\"deleted\",\"path\":\"/work/src/b\"}";
    assert_eq!(said(&["changed", "a", "--json"]).0, for_a_program);
    // Sealed by a mark it is the same list. What is written after the mark is told apart from what came before.
    assert_eq!(said(&["mark", "a"]).0, "a@1");
    assert_eq!(said(&["changed", "a"]).0, first);
    assert_eq!(probe(&["write", "/work/new", "newer\n"]), "written");
    assert_eq!(probe(&["write", "/work/src/b", "back\n"]), "written");
    assert_eq!(said(&["changed", "a", "1"]).0, "changed  /work/new\nadded    /work/src/b");
    assert_eq!(said(&["changed", "a", "0", "1"]).0, first);
    // Since it was put up: a file that was deleted and written again is one that changed.
    let all = "added    /usr/bin/tool\nadded    /work/new\nchanged  /work/src/a\nchanged  /work/src/b";
    assert_eq!(said(&["changed", "a"]).0, all);

    // The work as a patch, which applies to a copy of the folder and makes of it what the box holds. What the
    // box's system gained is no part of it, and is said beside it.
    let o = cardboard(&dir, &["diff", "a"]);
    assert!(o.status.success(), "{}", err(&o));
    let patch = out(&o);
    assert!(patch.starts_with("--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+newer\n--- a/src/a\n+++ b/src/a\n"), "{patch}");
    assert!(err(&o).starts_with("1 file of the box's system changed too"), "{}", err(&o));
    let copy = dir.join("copy");
    assert!(Command::new("cp").arg("-r").arg(&repo).arg(&copy).status().unwrap().success());
    let mut apply = Command::new("git");
    apply.args(["apply", "-"]).current_dir(&copy).stdin(std::process::Stdio::piped());
    let mut apply = apply.spawn().expect("the test applies the patch with git");
    std::io::Write::write_all(&mut apply.stdin.take().unwrap(), patch.as_bytes()).unwrap();
    assert!(apply.wait().unwrap().success());
    let holds = |file: &str| fs::read_to_string(copy.join(file)).unwrap();
    assert_eq!(
        (holds("src/a"), holds("src/b"), holds("new")),
        ("one\n2\nthree\n".into(), "back\n".into(), "newer\n".into())
    );
    assert_eq!(holds("kept"), "as it was\n");
    // The patch of what came after the mark alone.
    let later = out(&cardboard(&dir, &["diff", "a", "1"]));
    assert!(later.starts_with("--- a/new\n+++ b/new\n@@ -1 +1 @@\n-new\n+newer\n--- /dev/null\n+++ b/src/b\n"), "{later}");
    // The folder itself was never written to.
    assert_eq!(fs::read_to_string(repo.join("src/a")).unwrap(), "one\ntwo\nthree\n");

    // Gone back to the mark, what was sealed on the way is on another branch: nothing leads from it to now.
    assert!(said(&["back", "a", "1"]).0.ends_with("What it held before is mark 2"));
    assert_eq!(said(&["changed", "a", "1"]), (String::new(), Some(0)));
    assert_eq!(said(&["changed", "a", "1", "2"]).0, "changed  /work/new\nadded    /work/src/b");
    for (words, why) in [
        (vec!["changed", "a", "2"], "mark 2 of a does not lead up to what it holds now"),
        (vec!["changed", "a", "2", "1"], "mark 2 of a does not lead up to mark 1"),
        (vec!["changed", "a", "9"], "a has no mark 9"),
        (vec!["diff", "a", "first"], "is not the number of a mark"),
        (vec!["diff", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // A patch is of a box that stands still. What changed can be listed while a command runs.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    let (text, code) = said(&["diff", "a"]);
    assert!(code == Some(4) && text.contains("a is running a command; ask for its patch once it has ended"), "{text}");
    assert_eq!(said(&["changed", "a", "1"]), (String::new(), Some(0)));
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_stop_is_passed_on_to_the_command_which_ends_by_itself_or_is_ended() {
    let dir = base("stop");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    let (work, running) = (dir.join("data/cardboard/boxes/a/files"), dir.join("data/cardboard/boxes/a/cgroup"));
    let stop = |command: &std::process::Child| {
        assert!(Command::new("kill").arg(command.id().to_string()).status().unwrap().success());
    };

    // A command that has something to do when it is told to end gets to do it, and ends as it chooses to.
    let mut first = started(&dir, "a", &[], &["/bin/probe", "until-told", "/work/told"]);
    until("the command to listen", || work.join("told.listens").exists());
    stop(&first);
    assert_eq!(first.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("told")).unwrap(), "told to end");
    until("the box to be idle", || !running.exists());
    // One that does not hear is left alone by the first stop, and ended with everything in the box by the second.
    let mut deaf = started(&dir, "a", &[], &["/bin/probe", "deaf", "/work/deaf"]);
    until("the command to be there", || work.join("deaf").exists());
    stop(&deaf);
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(deaf.try_wait().unwrap().is_none(), "a command that does not hear a stop was ended at once");
    stop(&deaf);
    assert_eq!(deaf.wait().unwrap().code(), Some(137));
    until("the box to be idle", || !running.exists());
    // A command that joined is told when the program that brought it is, and the box's own command is not.
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    let mut joined = started(&dir, "a", &[], &["/bin/probe", "until-told", "/work/joined"]);
    until("the command that joined to listen", || work.join("joined.listens").exists());
    stop(&joined);
    assert_eq!(joined.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("joined")).unwrap(), "told to end");
    assert!(first.try_wait().unwrap().is_none() && running.exists(), "the box's own command went with the one that joined");
    stop(&first);
    assert_eq!(first.wait().unwrap().code(), Some(143));
    until("the box to be idle", || !running.exists());
    // A stop that comes the moment the box is known to run a command is acted on all the same: when cardboard has
    // ended, nothing is left that says a command runs there.
    for _ in 0..5 {
        let mut soon = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
        until("the command to be known of", || running.exists());
        stop(&soon);
        let _ = soon.wait();
        assert!(!running.exists(), "a stop that came early left the box written down as running a command");
    }
    // A stop that a terminal sends goes to every program of the group at once, as Ctrl-C does where the command's
    // output is piped. What makes the sandbox is told nothing by it, and the command is told by cardboard.
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(&built().0);
    c.args(["in", "a", "--", "/bin/probe", "until-told", "/work/from-a-terminal"]).process_group(0);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut grouped = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    until("the command to listen", || work.join("from-a-terminal.listens").exists());
    assert!(Command::new("kill").args(["-INT", "--", &format!("-{}", grouped.id())]).status().unwrap().success());
    assert_eq!(grouped.wait().unwrap().code(), Some(0));
    assert_eq!(fs::read_to_string(work.join("from-a-terminal")).unwrap(), "told to end");
    until("the box to be idle", || !running.exists());
    // How each ended is in the record.
    let record = out(&cardboard(&dir, &["log", "a", "--json"]));
    let lines = record.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    let mut codes: Vec<i64> =
        lines.filter(|line| line["what"] == "ended").map(|line| line["code"].as_i64().unwrap()).collect();
    codes.sort_unstable();
    // The five that were stopped early ended as they were stopped: with the box, or told like the others.
    assert_eq!(codes[..4], [0, 0, 0, 137], "{record}");
    assert!(codes.len() == 10 && codes[4..].iter().all(|code| [137, 143].contains(code)), "{record}");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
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

#[test]
fn a_request_to_a_host_that_is_read_is_held_against_its_rules_and_written_down() {
    use serde_json::{Value, json};
    let dir = base("requests");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    // A box on this machine's programs, for its curl.
    assert!(cardboard(&dir, &["make", "a"]).status.success());
    let (rule, secret) = (format!("GET {host}/ok/*"), format!("TOKEN@{host}"));
    // One request that may be made, with a value in it that the box never holds, and one that is on no rule.
    let line = format!(
        r#"curl -sS -H "Authorization: Bearer $TOKEN" "https://{host}/ok/1?page=2"
           curl -sS -o /dev/null -w "%{{http_code}}\n" -X POST "https://{host}/other"
           echo "in the box: $TOKEN""#
    );
    let mut c = Command::new(&built().0);
    c.args(["in", "a", "--request", &rule, "--secret", &secret, "--", "sh", "-c", &line]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let o = c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted).output().unwrap();
    let (said, told) = (out(&o), err(&o));
    assert!(said.starts_with("from a host\n403\nin the box: cardboard-stand-in-"), "{said}\n{told}");
    // The host got the one request, as the program wrote it but for the value, which was put in on the way.
    let got = got.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("GET /ok/1?page=2 HTTP/1.1\r\n") && got[0].contains("Bearer the real value\r\n"), "{got:?}");
    assert!(told.contains("a: TOKEN was put into 1 request to 127.0.0.1"), "{told}");
    assert!(told.contains(&format!("1 request was not passed on, being on no --request: POST {host}/other")), "{told}");

    // The record has a line for each: what was asked for, without what follows the `?`, and what was done with it.
    let record = out(&cardboard(&dir, &["log", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let command = lines.iter().find(|line| line["what"] == "command").unwrap();
    let requests: Vec<&Value> = lines.iter().filter(|line| line["what"] == "request").collect();
    assert_eq!(requests.len(), 2, "{record}");
    let field = |line: &Value, name: &str| line[name].clone();
    let sent = requests[0];
    assert_eq!(
        (field(sent, "method"), field(sent, "host"), field(sent, "path")),
        (json!("GET"), json!(host), json!("/ok/1"))
    );
    assert_eq!(
        (field(sent, "values"), sent.get("refused"), field(sent, "id")),
        (json!(["TOKEN"]), None, command["id"].clone())
    );
    let held = requests[1];
    assert_eq!((field(held, "method"), field(held, "path")), (json!("POST"), json!("/other")));
    assert_eq!((field(held, "refused"), held.get("values")), (json!("403 Forbidden"), None));
    let ended = lines.iter().find(|line| line["what"] == "ended").unwrap();
    assert_eq!(ended["values"], json!([{"name": "TOKEN", "host": "127.0.0.1", "requests": 1}]));
    assert_eq!((ended["kept_back"].as_u64(), &ended["kept_back_named"]), (Some(1), &json!([format!("POST {host}/other")])));
    // The value is nowhere in it. What followed the `?`, and the line that carried the value, are in no line of a
    // request: the words of the command are the caller's own, and are kept as they were given.
    assert!(!record.contains("the real value"), "{record}");
    let kept: String = requests.iter().map(|line| line.to_string()).collect();
    assert!(!kept.contains("page=2") && !kept.contains("Bearer") && !kept.contains("stand-in"), "{kept}");
    // And for a person.
    let told = out(&cardboard(&dir, &["log", "a"]));
    assert!(told.contains(&format!("asked {host} for GET /ok/1: sent on, with TOKEN put in")), "{told}");
    assert!(told.contains(&format!("asked {host} for POST /other: not sent on: 403 Forbidden")), "{told}");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_box_with_more_marks_than_one_top_lies_over_stands_on_them_laid_together() {
    let dir = base("deep");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    // The first mark is of a box at work: a file of the folder deleted, and something installed.
    assert_eq!(probe("a", &["remove", "/work/said"]), "removed");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(out(&cardboard(&dir, &["mark", "a"])), "a@1\n");
    // Then a hundred and four more, each with a file of its own and one file that every mark writes again. They
    // are written into the box's top from out here, which is all a command in the box would do to it.
    let top = dir.join("data/cardboard/boxes/a/files");
    let mut told = String::new();
    for n in 2..=105 {
        fs::write(top.join(format!("f{n}")), n.to_string()).unwrap();
        fs::write(top.join("same"), n.to_string()).unwrap();
        let o = cardboard(&dir, &["mark", "a"]);
        assert_eq!((out(&o), o.status.code()), (format!("a@{n}\n"), Some(0)), "{}", err(&o));
        told.push_str(&err(&o));
    }
    // On the way the older marks were laid together, more than once, and it was said each time. How often depends
    // on how long the paths of this test's folders are: an overlay is handed its layers as one line of text.
    let times = told.matches("were laid together as one layer to stand on").count();
    assert!(times >= 2 && told.starts_with("a: its marks up to "), "{told}");
    // The box runs, over fewer layers than it has marks, and holds what all of them hold.
    assert_eq!((probe("a", &["read", "/work/f2"]), probe("a", &["read", "/work/f105"])), ("2".into(), "105".into()));
    assert_eq!((probe("a", &["read", "/work/same"]), probe("a", &["there", "/work/said"])), ("105".into(), "false".into()));
    assert_eq!(probe("a", &["read", "/usr/bin/tool"]), "installed");
    // Every mark is still its own: the box goes back to one from before, to the first, and forward again.
    let history = out(&cardboard(&dir, &["history", "a"]));
    assert_eq!(history.lines().count(), 105);
    assert!(cardboard(&dir, &["back", "a", "50"]).status.success());
    assert_eq!((probe("a", &["read", "/work/same"]), probe("a", &["there", "/work/f51"])), ("50".into(), "false".into()));
    assert!(cardboard(&dir, &["back", "a", "1"]).status.success());
    assert_eq!(
        (probe("a", &["there", "/work/same"]), probe("a", &["there", "/work/said"])),
        ("false".into(), "false".into())
    );
    assert!(cardboard(&dir, &["back", "a", "105"]).status.success());
    assert_eq!(probe("a", &["read", "/work/same"]), "105");
    // What changed between two marks is read from their own layers, as before.
    let between = out(&cardboard(&dir, &["changed", "a", "88", "92"]));
    assert_eq!(
        between,
        "added    /work/f89\nadded    /work/f90\nadded    /work/f91\nadded    /work/f92\nchanged  /work/same\n"
    );
    // A fork stands on the same layers, the one that was laid together among them, and they go when no box knows
    // them any more.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!((probe("b", &["read", "/work/f2"]), probe("b", &["read", "/work/same"])), ("2".into(), "105".into()));
    let layers = || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().count();
    let record = out(&cardboard(&dir, &["log", "a"]));
    let laid = record.lines().filter(|line| line.contains("laid together as one to stand on")).count();
    assert!(laid >= times, "{record}");
    assert_eq!(layers(), 105 + laid, "a layer for each mark, and one for each time marks were laid together");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
    assert_eq!(probe("b", &["read", "/work/f89"]), "89");
    assert!(cardboard(&dir, &["drop", "b"]).status.success());
    assert_eq!(layers(), 0);
}

#[test]
fn a_boxes_work_is_taken_into_its_folder_or_into_another() {
    let dir = base("taken");
    let (linux, repo, other) = (dir.join("linux"), dir.join("repo"), dir.join("other"));
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a"), "as it was\n").unwrap();
    assert!(Command::new("cp").arg("-r").arg(&repo).arg(&other).status().unwrap().success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small", "--of", repo.to_str().unwrap()]).status.success());
    // Work in the box: a file changed, one made in a new folder, one deleted, and something installed.
    assert_eq!(probe(&["write", "/work/src/a", "by the box\n"]), "written");
    assert_eq!(probe(&["write", "/work/new", "new\n"]), "written");
    assert_eq!(probe(&["remove", "/work/said"]), "removed");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(said(&["mark", "a"]).0, "a@1");
    assert_eq!(probe(&["write", "/work/later", "after the mark\n"]), "written");

    // Into another folder, which is then what the box's work is, and the box's own folder is as it was.
    let holds = |folder: &Path, file: &str| fs::read_to_string(folder.join(file)).ok();
    let taken = format!("taken out of a into {}: 3 files written, 1 deleted", other.display());
    assert_eq!(said(&["take", "a", "--to", other.to_str().unwrap()]), (taken, Some(0)));
    assert_eq!((holds(&other, "src/a").as_deref(), holds(&other, "new").as_deref()), (Some("by the box\n"), Some("new\n")));
    assert_eq!((holds(&other, "later").as_deref(), holds(&other, "said")), (Some("after the mark\n"), None));
    assert_eq!(
        (holds(&repo, "src/a").as_deref(), holds(&repo, "said").as_deref()),
        (Some("as it was\n"), Some("from the folder\n"))
    );
    // What came up to the mark alone, into the box's own folder. Then nothing of that differs any more, the box
    // still holds what it held, and what came after the mark and what was installed are left.
    let taken = format!("taken out of a into {}: 2 files written, 1 deleted", repo.display());
    assert_eq!(said(&["take", "a", "0", "1"]), (taken, Some(0)));
    assert_eq!(
        (holds(&repo, "src/a").as_deref(), holds(&repo, "said"), holds(&repo, "later")),
        (Some("by the box\n"), None, None)
    );
    assert_eq!(said(&["changed", "a"]).0, "added    /usr/bin/tool\nadded    /work/later");
    assert_eq!((probe(&["read", "/work/src/a"]), probe(&["there", "/work/said"])), ("by the box".into(), "false".into()));
    assert!(!repo.join("usr").exists() && !other.join("usr").exists());

    assert!(cardboard(&dir, &["make", "plain"]).status.success());
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    for (words, why) in [
        (vec!["take", "a"], "a is running a command; take its work out once it has ended"),
        (vec!["take", "plain"], "plain works on no folder of yours, so say where its work is to go"),
        (vec!["take", "plain", "--to", "/no/such/folder"], "/no/such/folder is no folder; make it first"),
        (vec!["take", "plain", "--into", "x"], "don't know `--into`"),
        (vec!["take", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["drop", "a", "plain"]).status.success());
}

/// A program that speaks the Model Context Protocol to `cardboard mcp`, over its standard input and output.
struct Speaks {
    server: std::process::Child,
    to: Option<std::process::ChildStdin>,
    from: std::io::BufReader<std::process::ChildStdout>,
}

impl Speaks {
    fn to_a_server(dir: &Path) -> Speaks {
        use std::process::Stdio;
        let mut c = Command::new(&built().0);
        c.arg("mcp").env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let mut server = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (to, from) = (server.stdin.take(), std::io::BufReader::new(server.stdout.take().unwrap()));
        Speaks { server, to, from }
    }

    /// Sends one message, in one line.
    fn says(&mut self, message: serde_json::Value) {
        use std::io::Write;
        writeln!(self.to.as_mut().unwrap(), "{message}").unwrap();
    }

    /// The next message the server sends.
    fn hears(&mut self) -> serde_json::Value {
        use std::io::BufRead;
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("the server said {line:?}: {e}"))
    }

    fn asks(&mut self, message: serde_json::Value) -> serde_json::Value {
        self.says(message);
        self.hears()
    }

    /// Closes the server's input, and says how the server ended.
    fn leaves(mut self) -> Option<i32> {
        drop(self.to.take());
        self.server.wait().unwrap().code()
    }
}

#[test]
fn a_program_that_speaks_the_model_context_protocol_runs_boxes_as_tools() {
    use serde_json::{Value, json};
    let dir = base("mcp");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());

    // A program of the era with a handshake. Before the handshake a request that names no version is not taken.
    let mut old = Speaks::to_a_server(&dir);
    let early = old.asks(json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}));
    assert_eq!((early["id"].as_i64(), early["error"]["code"].as_i64()), (Some(0), Some(-32602)), "{early}");
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params":
        {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a test", "version": "0"}}});
    let shaken = old.asks(hello);
    let result = &shaken["result"];
    assert_eq!(
        (result["protocolVersion"].as_str(), result["serverInfo"]["name"].as_str()),
        (Some("2025-06-18"), Some("cardboard"))
    );
    assert!(result["capabilities"]["tools"].is_object() && result["instructions"].is_string(), "{shaken}");
    old.says(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert_eq!(
        old.asks(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"})),
        json!({"jsonrpc": "2.0", "id": 2, "result": {}})
    );
    let listed = old.asks(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.len() == 20 && tools.iter().any(|tool| tool["name"] == "box_run"), "{listed}");
    assert!(
        listed["result"].get("resultType").is_none() && tools.iter().all(|tool| tool["inputSchema"]["type"] == "object")
    );

    // The tools, each of which is a command: a box put up, commands run in it, a mark, and what it changed.
    let mut next = 10;
    let mut call = |old: &mut Speaks, name: &str, with: Value| {
        next += 1;
        let answer = old.asks(
            json!({"jsonrpc": "2.0", "id": next, "method": "tools/call", "params": {"name": name, "arguments": with}}),
        );
        assert_eq!(answer["id"].as_i64(), Some(next), "{answer}");
        answer
    };
    let text = |answer: &Value| answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
    let made = call(&mut old, "box_make", json!({"name": "a", "image": "small", "folder": repo}));
    assert_eq!((text(&made).as_str(), &made["result"]["isError"]), ("made: a", &json!(false)), "{made}");
    let ran = call(&mut old, "box_run", json!({"name": "a", "command": ["/bin/probe", "write", "/work/new", "by a tool"]}));
    assert_eq!(
        ran["result"]["structuredContent"],
        json!({"code": 0, "out": "written\n", "err": "", "stopped_for_time": false})
    );
    assert_eq!((text(&ran).as_str(), &ran["result"]["isError"]), ("written\nexit code 0", &json!(false)));
    // How a command ended is what was asked for, whatever its exit code, and what it is given to read it reads.
    let ended = call(&mut old, "box_run", json!({"name": "a", "command": ["/bin/probe", "end", "3"]}));
    assert_eq!(
        (ended["result"]["structuredContent"]["code"].as_i64(), &ended["result"]["isError"]),
        (Some(3), &json!(false))
    );
    let passed = call(&mut old, "box_run", json!({"name": "a", "command": ["/bin/probe", "pass"], "input": "through\n"}));
    assert_eq!(passed["result"]["structuredContent"]["out"], "through\n");
    assert_eq!(text(&call(&mut old, "box_mark", json!({"name": "a", "label": "by a tool"}))), "a@1");
    assert_eq!(text(&call(&mut old, "box_changed", json!({"name": "a"}))), r#"{"how":"added","path":"/work/new"}"#);
    assert!(text(&call(&mut old, "box_diff", json!({"name": "a"}))).starts_with("--- /dev/null\n+++ b/new\n"));
    let boxes: Value = serde_json::from_str(&text(&call(&mut old, "box_list", json!({})))).unwrap();
    assert_eq!((boxes["name"].as_str(), boxes["at"].as_u64()), (Some("a"), Some(1)));
    let last: Value = serde_json::from_str(&text(&call(&mut old, "box_log", json!({"name": "a", "last": 1})))).unwrap();
    assert_eq!((last["what"].as_str(), last["label"].as_str()), (Some("mark"), Some("by a tool")));
    // A command that takes longer than it may is stopped, and that is said.
    let late = call(&mut old, "box_run", json!({"name": "a", "command": ["/bin/probe", "wait", "30"], "seconds": 1}));
    assert_eq!(late["result"]["structuredContent"]["stopped_for_time"], true, "{late}");
    assert!(text(&late).ends_with("stopped after 1 s, with exit code 143"), "{late}");

    // A tool that could not do what it was asked says so as its result. A tool that is not there, a call that is not
    // one, and a line that is no message are errors of the protocol.
    let failed = call(&mut old, "box_mark", json!({"name": "nope"}));
    assert!(failed["result"]["isError"] == true && text(&failed).contains("no box called nope"), "{failed}");
    let wrong = call(&mut old, "box_make", json!({"image": "small"}));
    assert!(wrong["result"]["isError"] == true && text(&wrong) == "box_make needs `name`", "{wrong}");
    let unknown = call(&mut old, "nothing", json!({}));
    assert_eq!(
        (unknown["error"]["code"].as_i64(), unknown["error"]["message"].as_str()),
        (Some(-32602), Some("Unknown tool: nothing"))
    );
    let method = old.asks(json!({"jsonrpc": "2.0", "id": 40, "method": "resources/list"}));
    assert_eq!(method["error"]["code"].as_i64(), Some(-32601), "{method}");
    use std::io::Write;
    writeln!(old.to.as_mut().unwrap(), "this is no message").unwrap();
    let parse = old.hears();
    assert_eq!((parse["error"]["code"].as_i64(), &parse["id"]), (Some(-32700), &Value::Null));

    // A call that is taken back is stopped, and gets no answer: the next answer is the next call's.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    old.says(json!({"jsonrpc": "2.0", "id": 50, "method": "tools/call", "params":
        {"name": "box_run", "arguments": {"name": "a", "command": ["/bin/probe", "wait", "30"]}}}));
    until("the command to run", || running.exists());
    old.says(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 50, "reason": "no longer wanted"}}));
    until("the box to be idle", || !running.exists());
    assert_eq!(old.asks(json!({"jsonrpc": "2.0", "id": 51, "method": "ping"}))["id"].as_i64(), Some(51));
    assert_eq!(old.leaves(), Some(0));

    // A program of the era without a handshake: it asks what the server is, and names its version with every request.
    let mut new = Speaks::to_a_server(&dir);
    let meta =
        json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}});
    let found =
        new.asks(json!({"jsonrpc": "2.0", "id": "discover-1", "method": "server/discover", "params": {"_meta": meta}}));
    let result = &found["result"];
    assert_eq!((found["id"].as_str(), result["resultType"].as_str()), (Some("discover-1"), Some("complete")), "{found}");
    assert_eq!(
        (result["supportedVersions"][0].as_str(), result["cacheScope"].as_str()),
        (Some("2026-07-28"), Some("public"))
    );
    assert!(result["capabilities"]["tools"].is_object() && result["ttlMs"].is_u64(), "{found}");
    assert_eq!(result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "cardboard");
    let listed = new.asks(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {"_meta": meta}}));
    let result = &listed["result"];
    assert_eq!((result["resultType"].as_str(), result["tools"].as_array().map(Vec::len)), (Some("complete"), Some(20)));
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "public", "{listed}");
    let dropped = new.asks(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params":
        {"name": "box_drop", "arguments": {"names": ["a"]}, "_meta": meta}}));
    assert_eq!(
        (dropped["result"]["resultType"].as_str(), &dropped["result"]["isError"]),
        (Some("complete"), &json!(false)),
        "{dropped}"
    );
    assert_eq!(out(&cardboard(&dir, &["list"])), "");
    // A request that names no version, one that names a version this server does not speak, and one that does not
    // say what its client can do.
    let bare = new.asks(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list", "params": {}}));
    assert_eq!(bare["error"]["code"].as_i64(), Some(-32602), "{bare}");
    let other =
        json!({"io.modelcontextprotocol/protocolVersion": "1900-01-01", "io.modelcontextprotocol/clientCapabilities": {}});
    let refused = new.asks(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list", "params": {"_meta": other}}));
    assert_eq!(
        (refused["error"]["code"].as_i64(), refused["error"]["data"]["requested"].as_str()),
        (Some(-32022), Some("1900-01-01"))
    );
    assert!(refused["error"]["data"]["supported"].as_array().unwrap().contains(&json!("2025-11-25")), "{refused}");
    let half = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28"});
    let refused = new.asks(json!({"jsonrpc": "2.0", "id": 6, "method": "server/discover", "params": {"_meta": half}}));
    assert_eq!(refused["error"]["code"].as_i64(), Some(-32602), "{refused}");
    assert_eq!(new.leaves(), Some(0));
}

#[test]
fn a_port_of_a_box_is_reached_from_this_machine_while_its_command_runs() {
    use std::io::{BufRead, Read};
    let dir = base("port");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small"]).status.success());
    // A box that runs nothing has no port to reach.
    let o = cardboard(&dir, &["port", "a", "8080"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("a is not running a command"), "{}", err(&o));
    // A program in the box listens on a port of the box, which has no network but its own.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut server = started(&dir, "a", &[], &["/bin/probe", "serve", "8080"]);
    until("the command to run", || running.exists());
    let mut c = Command::new(&built().0);
    c.args(["port", "a", "8080"]).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut passing = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
    let mut said = String::new();
    std::io::BufReader::new(passing.stdout.take().unwrap()).read_line(&mut said).unwrap();
    let at = said
        .trim()
        .strip_prefix("a: port 8080 of the box is at ")
        .and_then(|rest| rest.strip_suffix(" until its command ends"));
    let at = at.unwrap_or_else(|| panic!("it said {said:?}")).to_string();
    assert!(at.starts_with("127.0.0.1:"), "{at}");
    // From out here the program is reached at that port, more than once. It may take a moment to listen.
    let answer = || {
        let mut heard = String::new();
        std::net::TcpStream::connect(&at).and_then(|mut there| there.read_to_string(&mut heard)).map(|_| heard)
    };
    until("the program in the box to answer", || answer().is_ok_and(|heard| heard == "from the box\n"));
    assert_eq!(answer().unwrap(), "from the box\n");
    // With --stay the command says where it listens and is over, and the port is passed on all the same.
    let o = cardboard(&dir, &["port", "a", "8080", "--stay"]);
    let stays = out(&o);
    let stays = stays
        .trim()
        .strip_prefix("a: port 8080 of the box is at ")
        .and_then(|rest| rest.strip_suffix(" until its command ends"));
    let stays = stays.unwrap_or_else(|| panic!("it said {:?} and {:?}", out(&o), err(&o))).to_string();
    assert!(o.status.code() == Some(0) && stays.starts_with("127.0.0.1:") && stays != at, "{stays}");
    let mut heard = String::new();
    std::net::TcpStream::connect(&stays).and_then(|mut there| there.read_to_string(&mut heard)).unwrap();
    assert_eq!(heard, "from the box\n");
    // A port of this machine that is taken is said at once, by the command that was asked.
    let taken = &stays["127.0.0.1:".len()..];
    let o = cardboard(&dir, &["port", "a", "8080", "--at", taken, "--stay"]);
    assert!(o.status.code() == Some(4) && err(&o).contains(taken), "{:?} {:?}", out(&o), err(&o));
    // It is passed on for as long as the box's command runs, and ends by itself when that has ended.
    assert!(Command::new("kill").arg(server.id().to_string()).status().unwrap().success());
    let _ = server.wait();
    assert_eq!(passing.wait().unwrap().code(), Some(0));
    until("the port that stayed to be gone", || std::net::TcpStream::connect(&stays).is_err());
    let record = out(&cardboard(&dir, &["log", "a"]));
    assert!(
        record.contains(&format!("port 8080 of the box passed on from port {} of this machine", &at["127.0.0.1:".len()..])),
        "{record}"
    );
    for (words, why) in [
        (vec!["port", "a", "http"], "`http` is not a port"),
        (vec!["port", "a", "0"], "`0` is not a port"),
        (vec!["port", "nope", "80"], "no box called nope"),
    ] {
        let o = cardboard(&dir, &words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    }
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_boxes_home_folder_is_sealed_forked_and_gone_back_to_with_the_rest() {
    let dir = base("home");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["make", "a", "--image", "small"]).status.success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    // What a program keeps in its home folder, as an agent keeps what it knows of its own work. A mark seals it,
    // also where nothing else was written.
    assert_eq!(probe("a", &["write", "/home/user/state", "one"]), "written");
    assert_eq!(said(&["mark", "a"]).0, "a@1");
    assert_eq!(said(&["mark", "a"]).0, "a@1: nothing has changed since");
    let layers = dir.join("data/cardboard/layers");
    let sealed: Vec<PathBuf> = fs::read_dir(&layers).unwrap().map(|layer| layer.unwrap().path()).collect();
    assert!(sealed.len() == 1 && sealed[0].join("home/state").exists() && !sealed[0].join("work").exists(), "{sealed:?}");
    assert_eq!(probe("a", &["read", "/home/user/state"]), "one");
    // Written again, with a file beside it and one deleted, and sealed again.
    assert_eq!(probe("a", &["write", "/home/user/state", "two"]), "written");
    assert_eq!(probe("a", &["write", "/home/user/more", "more"]), "written");
    assert_eq!(said(&["mark", "a"]).0, "a@2");
    assert_eq!(probe("a", &["remove", "/home/user/more"]), "removed");
    assert_eq!(probe("a", &["write", "/home/user/unsealed", "by the first"]), "written");
    // A fork has the home folder as the first box has it, and each writes its own from then on.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!(
        (probe("b", &["read", "/home/user/state"]), probe("b", &["read", "/home/user/unsealed"])),
        ("two".into(), "by the first".into())
    );
    assert_eq!(probe("b", &["there", "/home/user/more"]), "false");
    assert_eq!(probe("b", &["write", "/home/user/state", "the fork's"]), "written");
    assert_eq!(probe("a", &["read", "/home/user/state"]), "two");
    // Gone back to a mark, the box has the home folder it had then, and at the start an empty one.
    assert!(cardboard(&dir, &["back", "a", "1"]).status.success());
    assert_eq!(
        (probe("a", &["read", "/home/user/state"]), probe("a", &["there", "/home/user/unsealed"])),
        ("one".into(), "false".into())
    );
    assert!(cardboard(&dir, &["back", "a", "2"]).status.success());
    assert_eq!(
        (probe("a", &["read", "/home/user/state"]), probe("a", &["read", "/home/user/more"])),
        ("two".into(), "more".into())
    );
    assert!(cardboard(&dir, &["back", "a", "0"]).status.success());
    assert_eq!(probe("a", &["there", "/home/user/state"]), "false");
    // The home folder is the box's and not your folder's: it is in no list of what changed.
    assert!(cardboard(&dir, &["back", "a", "3"]).status.success());
    assert_eq!(said(&["changed", "a"]), (String::new(), Some(0)));
    assert!(cardboard(&dir, &["drop", "a", "b"]).status.success());
    assert_eq!(fs::read_dir(&layers).unwrap().count(), 0);
}

#[test]
fn a_command_asks_for_the_use_of_a_value_that_was_offered_and_never_holds_it() {
    use serde_json::{Value, json};
    let dir = base("offered");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["make", "a"]).status.success());
    // A value is offered for one host and not given. The box's command waits, and commands that join it do the work.
    let offer = format!("TOKEN@{host}");
    let entered = |options: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args([&["in", "a"][..], options, &["--", "sleep", "60"]].concat());
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted);
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn().unwrap()
    };
    let without_asking = entered(&["--offer", &offer]).wait_with_output().unwrap();
    assert!(without_asking.status.code() == Some(4) && err(&without_asking).contains("enter the box with --ask as well"));
    let mut first = entered(&["--ask", "--offer", &offer]);
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    // Before it is given, the box holds a stand-in, and the host the value is for is not reached at all.
    assert!(in_box("echo $TOKEN").0.starts_with("cardboard-stand-in-"));
    let (unreached, _) = in_box(&format!("curl -sS -m 5 -o /dev/null https://{host}/early; echo \"curl ended with $?\""));
    assert!(!unreached.ends_with("curl ended with 0") && got.lock().unwrap().is_empty(), "{unreached}");
    // It asks for the use of it, by the name alone. Out here that is shown with the host it was offered for.
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box("cardboard ask value TOKEN --why 'to call the host'"));
        let shown = format!("1  the use of TOKEN on the way to {host}  (in the box's own words: to call the host)");
        until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).trim() == shown);
        // A value is given to one command and to no box for good, which is said before anything is answered.
        let (text, code) = said(&["answer", "a", "1", "always"]);
        assert!(code == Some(4) && text.contains("a value is given to one command"), "{text}");
        let given = format!("a has the use of TOKEN on the way to {host} for as long as its command runs");
        assert_eq!(said(&["answer", "a", "1", "yes"]).0, given);
        let (told, code) = asker.join().unwrap();
        assert!(
            code == Some(0) && told.starts_with(&format!("given: TOKEN is put into this box's requests to {host}")),
            "{told}"
        );
    });
    // From then on a request to that host goes, with the value put in on the way. The box still holds the stand-in.
    let call = format!(
        r#"until curl -sS -m 5 -H "Authorization: Bearer $TOKEN" https://{host}/ok 2> /dev/null; do sleep 0.1; done"#
    );
    assert_eq!(in_box(&call).0, "from a host");
    let reached = got.lock().unwrap().clone();
    assert!(reached.len() == 1 && reached[0].contains("Bearer the real value\r\n"), "{reached:?}");
    assert!(in_box("echo $TOKEN").0.starts_with("cardboard-stand-in-"));
    assert_eq!(in_box("cardboard ask value TOKEN"), ("TOKEN is put into this box's requests already".to_string(), Some(0)));
    // A variable of whoever started the box that was not offered is asked of nobody.
    let (told, code) = in_box("cardboard ask value HOME");
    assert!(code == Some(1) && told.contains("HOME is no value this box may ask for the use of"), "{told}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());

    // The record: what was offered, the asking and its answer, the request, and how often the value was put in. The
    // value is nowhere in it.
    let record = out(&cardboard(&dir, &["log", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let of = |what: &str| -> Vec<&Value> { lines.iter().filter(|line| line["what"] == what).collect() };
    let command = of("command").into_iter().find(|line| line.get("joined").is_none()).unwrap();
    assert_eq!((&command["offers"], command.get("values")), (&json!([offer]), None), "{command}");
    let asked = of("asked");
    assert_eq!(
        (asked[0]["for"].as_str(), asked[0]["value"].as_str(), asked[0]["answer"].as_str()),
        (Some("value"), Some("TOKEN"), Some("yes"))
    );
    assert_eq!(
        (&asked[0]["hosts"], asked[1]["value"].as_str(), asked[1]["by"].as_str()),
        (&json!([host]), Some("HOME"), Some("rule"))
    );
    let requests = of("request");
    assert_eq!((requests.len(), requests[0]["path"].as_str(), &requests[0]["values"]), (1, Some("/ok"), &json!(["TOKEN"])));
    let ended = of("ended").into_iter().find(|line| line["id"] == command["id"]).unwrap();
    assert_eq!(ended["values"], json!([{"name": "TOKEN", "host": "127.0.0.1", "requests": 1}]));
    assert!(!record.contains("the real value"), "{record}");
    let told = out(&cardboard(&dir, &["log", "a"]));
    assert!(
        told.contains(&format!(
            "asked for the use of TOKEN on the way to {host} (in its own words: to call the host): given"
        )),
        "{told}"
    );

    // A connection that stood before the yes. Here the host is read from the start, because a rule names it, so a
    // program reaches it and is sent on with the stand-in. One that makes several requests on one connection, as
    // most do, has the value put in from the request after the yes on, and not only on a connection it opens later.
    let rule = format!("GET {host}/*");
    let mut second = entered(&["--ask", "--request", &rule, "--offer", &offer]);
    until("the second command to run", || running.exists());
    let script = format!(
        r#"
import http.client, os, subprocess
one = http.client.HTTPSConnection("127.0.0.1", {port})
def get(path):
    one.request("GET", path, headers={{"Authorization": "Bearer " + os.environ["TOKEN"]}})
    return one.getresponse().read()
get("/again/before")
subprocess.run(["cardboard", "ask", "value", "TOKEN"], check=True, stdout=subprocess.DEVNULL)
get("/again/after")
print("both on one connection")
"#
    );
    std::thread::scope(|both| {
        let asker = both.spawn(|| {
            let ended = inside(&dir, "a", &[], &["python3", "-c", &script]);
            // Said where the test fails: how the program that was to ask ended.
            eprintln!("the program that asks: {ended:?}");
            ended
        });
        let listed = || out(&cardboard(&dir, &["asked", "a"]));
        until("the second asking to be listed", || listed().contains("the use of TOKEN"));
        let n = listed().split_whitespace().next().unwrap().to_string();
        assert_eq!(said(&["answer", "a", &n, "yes"]).1, Some(0));
        assert_eq!(asker.join().unwrap(), ("both on one connection".to_string(), Some(0)));
    });
    let heard = got.lock().unwrap().clone();
    let again: Vec<&String> = heard.iter().filter(|request| request.starts_with("GET /again")).collect();
    assert_eq!(again.len(), 2, "{heard:?}");
    assert!(again[0].contains("Bearer cardboard-stand-in-") && again[1].contains("Bearer the real value\r\n"), "{again:?}");
    assert!(Command::new("kill").arg(second.id().to_string()).status().unwrap().success());
    let _ = second.wait();
    until("the box to be idle again", || !running.exists());
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn an_image_that_wants_a_password_is_fetched_with_the_one_that_is_kept_for_its_registry() {
    let dir = base("password");
    let (_served, host) = registry(&dir);
    let settings = dir.join("docker");
    fs::create_dir_all(&settings).unwrap();
    // What `docker login` keeps is in a folder of this test's own, and a variable can hold the same. What a command
    // said is what it printed and then what it said beside that.
    let with = |variable: Option<&str>, words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("DOCKER_CONFIG", &settings).env_remove("DOCKER_AUTH_CONFIG");
        if let Some(said) = variable {
            c.env("DOCKER_AUTH_CONFIG", said);
        }
        let o = c.output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let keeps = |both: &str| format!(r#"{{"auths": {{"{host}": {{"auth": "{both}"}}}}}}"#);
    // The name `user` with the password `the password`, and with another.
    let (right, wrong) = ("dXNlcjp0aGUgcGFzc3dvcmQ=", "dXNlcjphbm90aGVy");
    let (private, each_time) = (format!("{host}/test/private:1"), format!("{host}/test/each-time:1"));

    // With no password kept, the registry hands the image out to nobody, and what is said names the way to keep one.
    for image in [&private, &each_time] {
        let (told, code) = with(None, &["image", "pull", image]);
        let how = format!("it wants a password; `docker login {host}` keeps one where cardboard finds it");
        assert!(code == Some(4) && told.contains(&how), "{told}");
    }
    // A password the registry does not take: said as that, and nothing is taken in.
    fs::write(settings.join("config.json"), keeps(wrong)).unwrap();
    let (told, code) = with(None, &["image", "pull", &private]);
    assert!(code == Some(4) && told.contains("does not take the name and password that are kept for it"), "{told}");
    let (told, code) = with(None, &["image", "pull", &each_time]);
    assert!(code == Some(4) && told.contains("to the name that is logged in there"), "{told}");
    assert_eq!(with(None, &["image", "list"]).0, "");
    // The one it takes: shown where the registry hands out passes, and the image is fetched with the pass for it.
    fs::write(settings.join("config.json"), keeps(right)).unwrap();
    assert_eq!(with(None, &["make", "a", "--image", &private]), (format!("made: a\nfetching {private}"), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/new"]).0, "the second part's");
    // A registry that wants the name and password with every request is shown them with every request, and a
    // variable holds them as well as the file does.
    fs::remove_file(settings.join("config.json")).unwrap();
    let (told, code) = with(Some(&keeps(right)), &["image", "pull", &each_time, "--as", "each"]);
    assert_eq!((told.as_str(), code), ("image: each", Some(0)));
    // What a registry says of where its passes are handed out is asked only when it is an address that is reached
    // over TLS, or the registry itself on this machine: not a file of this machine, and not an option of curl's.
    for (image, place) in [("elsewhere", "file:///etc/hostname"), ("option", "-K/etc/hostname")] {
        let (told, code) = with(Some(&keeps(right)), &["image", "pull", &format!("{host}/test/{image}:1")]);
        let named = told.contains(&format!("says its passes are handed out at `{place}"));
        assert!(code == Some(4) && named && told.contains("which is not reached over TLS, so it was not asked"), "{told}");
    }
    // An image that anyone is handed is fetched as before, whatever is kept, and the password is in no file of the
    // store: not with the image, and not in the box's record.
    let (told, code) = with(Some(&keeps(wrong)), &["image", "pull", &format!("{host}/test/small:1")]);
    assert_eq!((told.as_str(), code), ("image: small:1", Some(0)));
    let kept = Command::new("grep")
        .args(["-rl", "-e", right, "-e", "the password", "-e", "pass-of-user"])
        .arg(dir.join("data"))
        .output()
        .unwrap();
    assert_eq!(out(&kept), "");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_command_is_started_and_left_to_run_and_what_it_says_is_read_until_it_is_stopped() {
    let dir = base("started");
    let repo = dir.join("repo");
    assert!(cardboard(&dir, &["make", "a", "--of", repo.to_str().unwrap()]).status.success());
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    // Before anything was started there is nothing to read, and nothing to stop, which is no failure.
    let (_, told, code) = all(&["said", "a"]);
    assert!(code == Some(4) && told.contains("nothing was started in a"), "{told}");
    assert_eq!(all(&["stop", "a"]), (String::new(), "a was running no command\n".to_string(), Some(0)));
    // Words that `in` does not take are said at once, with its exit code, and not left in a file.
    let (_, told, code) = all(&["start", "a", "--memory", "much", "--", "true"]);
    assert!(code == Some(4) && told.contains("--memory much: give a whole number above 0"), "{told}");

    // A command that says a line each way, then goes on until it is told to end, and says that too.
    let line = "echo up; echo beside >&2; trap 'echo told to end; exit 0' TERM; while :; do sleep 0.1; done";
    assert_eq!(all(&["start", "a", "--", "sh", "-c", line]), ("started: a\n".to_string(), String::new(), Some(0)));
    until("what it said to be kept", || all(&["said", "a"]).0 == "up\nbeside\n");
    // The box is running it: it is listed so, a command joins it, and a second one is not started over it.
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!((listed["name"].as_str(), listed["running"].as_bool()), (Some("a"), Some(true)));
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo joined > /work/joined; cat /work/said"]).0, "from the folder");
    let (_, told, code) = all(&["start", "a", "--", "true"]);
    assert!(code == Some(4) && told.contains("a is running a command already"), "{told}");
    // What it says is followed from another program, which is over when the box's command is.
    let mut c = Command::new(&built().0);
    c.args(["said", "a", "--last", "1", "--follow"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let following = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    // Stopped: it was told to end, said so, and the box is idle when `stop` is over.
    assert_eq!(all(&["stop", "a"]), ("stopped: a\n".to_string(), String::new(), Some(0)));
    let followed = following.wait_with_output().unwrap();
    assert_eq!((out(&followed).as_str(), followed.status.code()), ("beside\ntold to end\n", Some(0)));
    assert_eq!(all(&["said", "a"]).0, "up\nbeside\ntold to end\n");
    assert_eq!(all(&["said", "a", "--last", "1"]).0, "told to end\n");
    assert_eq!(all(&["said", "a", "--last", "2"]).0, "beside\ntold to end\n");
    assert_eq!(all(&["said", "a", "--last", "9"]).0, "up\nbeside\ntold to end\n");
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!(listed.get("running"), None);
    // What the box wrote while it ran is its own, and the record has the command with how it ended.
    assert_eq!(all(&["mark", "a"]).0, "a@1\n");
    let record = all(&["log", "a", "--json"]).0;
    let lines: Vec<serde_json::Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let ended: Vec<_> = lines.iter().filter(|line| line["what"] == "ended").collect();
    assert_eq!((ended.len(), ended.iter().filter(|line| line["code"] == 0).count()), (2, 2), "{record}");
    // What a started command says counts as what its box holds on disk: one that says more than the box may hold
    // is ended, as one that writes more is, and what it said does not fill this machine's disk.
    // It says a megabyte a hundred times a second, and would not stop by itself.
    let much = "while :; do head -c 1000000 /dev/zero | tr '\\0' x; sleep 0.01; done";
    assert_eq!(all(&["start", "a", "--disk", "20", "--", "sh", "-c", much]).0, "started: a\n");
    // The record has it once the command is over, a moment after the box is no longer written down as running.
    let ended = || {
        let record = all(&["log", "a", "--json"]).0;
        record.lines().rfind(|line| line.contains(r#""what":"ended""#)).map(String::from).unwrap_or_default()
    };
    until("the box to be ended for what it said", || ended().contains(r#""over":["disk"]"#));
    assert!(ended().contains(r#""code":137"#), "{}", ended());
    let kept = fs::metadata(dir.join("data/cardboard/boxes/a/said")).unwrap().len();
    // What it had said by the time it was looked at is kept, which is more than it may hold and not much more.
    assert!(kept > 20 << 20 && kept < 400 << 20, "{kept} bytes were kept");
    until("the box to be idle", || !dir.join("data/cardboard/boxes/a/cgroup").exists());
    // A command that is started next has a file of its own to say things in, and whoever follows what the one
    // before said goes on with that file from its start, however much the one before had said.
    assert_eq!(all(&["start", "a", "--", "sh", "-c", "echo first; sleep 60"]).0, "started: a\n");
    let mut c = Command::new(&built().0);
    c.args(["said", "a", "--follow"]).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let mut following = c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    until("the first of the two to speak", || all(&["said", "a"]).0 == "first\n");
    // Stopped and started again within one look of whoever follows, as nearly as a test can.
    let again = "echo again, and more of it than the one before said; sleep 60";
    assert_eq!(all(&["stop", "a"]).0, "stopped: a\n");
    assert_eq!(all(&["start", "a", "--", "sh", "-c", again]).0, "started: a\n");
    until("the second command to speak", || all(&["said", "a"]).0 == "again, and more of it than the one before said\n");
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert_eq!(all(&["stop", "a"]).0, "stopped: a\n");
    // It may have ended between the two, when it looked while the box ran nothing. Followed through, it has both.
    let mut followed = String::new();
    std::io::Read::read_to_string(following.stdout.as_mut().unwrap(), &mut followed).unwrap();
    let _ = following.wait();
    assert!(followed == "first\n" || followed == "first\nagain, and more of it than the one before said\n", "{followed:?}");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_box_on_a_frozen_copy_of_a_folder_does_not_see_what_the_folder_becomes() {
    let dir = base("frozen");
    let repo = dir.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib"), "as it was\n").unwrap();
    fs::write(repo.join(".hidden"), "hidden\n").unwrap();
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    let sees = |name: &str, line: &str| inside(&dir, name, &[], &["sh", "-c", line]).0;
    let folder = repo.to_str().unwrap();
    let (_, told, code) = all(&["make", "none", "--frozen"]);
    assert!(code == Some(4) && told.contains("name the folder with --of"), "{told}");
    // A folder that holds the store itself would be copied into its own copy, and is not copied at all.
    let (_, told, code) = all(&["make", "none", "--of", dir.to_str().unwrap(), "--frozen"]);
    assert!(code == Some(4) && told.contains("holds cardboard's own store"), "{told}");
    assert!(
        !dir.join("data/cardboard/layers").exists()
            || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().next().is_none()
    );
    assert_eq!(all(&["make", "a", "--of", folder, "--frozen"]).0, "made: a\n");
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!((listed["of"].as_str(), listed["frozen"].as_bool()), (Some(folder), Some(true)));
    assert!(all(&["list"]).0.contains(&format!("with a copy of {folder} at /work")));

    // The folder goes on changing out here: a file is written again, one is made and one is deleted.
    fs::write(repo.join("src/lib"), "changed out here\n").unwrap();
    fs::write(repo.join("new"), "made out here\n").unwrap();
    fs::remove_file(repo.join("said")).unwrap();
    // The box holds it as it was when the box was put up, hidden files too.
    let as_it_was = "as it was\nfrom the folder\nhidden\nnothing new";
    let reads = "cat /work/src/lib /work/said /work/.hidden; test -e /work/new || echo nothing new";
    assert_eq!(sees("a", reads), as_it_was);
    // What the box writes is its own and is listed against the copy, and a fork stands on the same copy.
    assert_eq!(sees("a", "echo from the box > /work/src/lib && echo made > /work/made && echo done"), "done");
    assert_eq!(all(&["changed", "a"]).0, "added    /work/made\nchanged  /work/src/lib\n");
    assert_eq!(all(&["fork", "a", "b"]).2, Some(0));
    assert_eq!(
        sees("b", "cat /work/src/lib /work/said; test -e /work/new || echo nothing new"),
        "from the box\nfrom the folder\nnothing new"
    );
    let store = dir.join("data/cardboard/layers");
    let layers = || fs::read_dir(&store).unwrap().count();
    // The copy and the mark the fork was made at.
    assert_eq!(layers(), 2);
    // Taken out, the box's work is written into the folder as it is now: what the box did not touch stays as it is.
    assert_eq!(all(&["take", "a"]).2, Some(0));
    let holds = |file: &str| fs::read_to_string(repo.join(file)).ok();
    assert_eq!((holds("src/lib").as_deref(), holds("made").as_deref()), (Some("from the box\n"), Some("made\n")));
    assert_eq!((holds("new").as_deref(), holds("said")), (Some("made out here\n"), None));
    // The copy stays for as long as a box stands on it, and goes with the last one that does.
    assert_eq!(all(&["drop", "a"]).2, Some(0));
    assert_eq!(sees("b", "cat /work/said"), "from the folder");
    assert!(all(&["log", "b"]).0.contains(&format!("a copy of {folder} at /work, as it was then")));
    // What was left in the store by a clearing that was cut short, and by a copy whose maker is gone, goes at the
    // next clearing. A copy that is being made by a program that is still there stays: no box knows it yet.
    let (gone, dead) = (store.join(".gone-0123456789abcdef"), store.join(".making-0123456789abcdef"));
    let live = store.join(".making-fedcba9876543210");
    for left in [&gone, &dead, &live] {
        fs::create_dir_all(left.join("work")).unwrap();
        fs::write(left.join("work/file"), "left").unwrap();
    }
    // Whoever makes a layer holds its folder for as long as that takes, as this test holds one here.
    let held = fs::File::open(&live).unwrap();
    // SAFETY: an open folder of this test's own.
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    assert_eq!(all(&["drop", "b"]).2, Some(0));
    assert!(!gone.exists() && !dead.exists() && live.join("work/file").exists());
    assert_eq!(layers(), 1);
}

#[test]
fn a_folder_that_a_box_made_or_removed_is_listed_and_taken_out_with_its_work() {
    let dir = base("folders");
    let repo = dir.join("repo");
    fs::create_dir_all(repo.join("old/deep")).unwrap();
    fs::write(repo.join("old/deep/file"), "x\n").unwrap();
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["make", "a", "--of", repo.to_str().unwrap()]).0, "made: a\n");
    // A folder with nothing in it is made, one with a file in it, and a folder is removed with all it held.
    let does = "mkdir -p /work/build/out /work/src && echo x > /work/src/new && rm -r /work/old && echo done";
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", does]).0, "done");
    // The empty folder is named for itself, the removed one too, and the one with a file by its file.
    let listed = "added    /work/build/out/\ndeleted  /work/old/\ndeleted  /work/old/deep/file\nadded    /work/src/new\n";
    assert_eq!(all(&["changed", "a"]).0, listed);
    let for_a_program = all(&["changed", "a", "--json"]).0;
    assert!(
        for_a_program.starts_with("{\"how\":\"added\",\"path\":\"/work/build/out/\",\"folder\":true}\n"),
        "{for_a_program}"
    );
    // A patch carries the files, and says which folders it does not carry.
    let (patch, beside, _) = all(&["diff", "a"]);
    assert!(patch.contains("+++ b/src/new") && patch.contains("--- a/old/deep/file"), "{patch}");
    assert!(
        beside.contains("build/out/ is a folder that was made and holds nothing, which a patch does not carry"),
        "{beside}"
    );
    assert!(beside.contains("old/ is a folder that was removed, which a patch does not carry"), "{beside}");
    // Sealed by a mark it is the same list, and taken out the folder is what the box holds.
    assert_eq!(all(&["mark", "a"]).0, "a@1\n");
    assert_eq!(all(&["changed", "a", "0", "1"]).0, listed);
    assert_eq!(all(&["take", "a"]).2, Some(0));
    assert!(repo.join("build/out").is_dir() && !repo.join("old").exists() && repo.join("src/new").is_file());
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_command_asks_for_a_request_and_is_given_that_request_and_no_other() {
    use serde_json::Value;
    let dir = base("asked-request");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["make", "a"]).status.success());
    // The box may read what lies under /ok on the host. What else it needs of the host, it asks for.
    let rule = format!("GET {host}/ok/*");
    let mut c = Command::new(&built().0);
    c.args(["in", "a", "--ask", "--request", &rule, "--", "sleep", "60"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
    let mut first = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answered = |method: &str, path: &str| {
        in_box(&format!(r#"curl -sS -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "https://{host}{path}""#)).0
    };
    assert_eq!((answered("GET", "/ok/1").as_str(), answered("POST", "/hook").as_str()), ("200", "403"));
    // The refusal names the command to ask with, so a program that reads what it is told finds it by itself.
    let refusal = in_box(&format!(r#"curl -sS -m 10 -X POST "https://{host}/hook""#)).0;
    assert!(refusal.contains(&format!("`cardboard ask request 'POST {host}/hook' --why WORDS` asks for it")), "{refusal}");
    // It asks for the one request, which is shown out here as it is written.
    std::thread::scope(|both| {
        // Nothing is asked yet, and a program that waits a second for an asking is told so after that second.
        let began = std::time::Instant::now();
        let o = cardboard(&dir, &["asked", "a", "--wait", "1"]);
        assert_eq!((out(&o).as_str(), err(&o).as_str()), ("", "a asked for nothing in 1 second\n"));
        assert!(began.elapsed() >= std::time::Duration::from_secs(1));
        let asker = both.spawn(|| in_box(&format!("cardboard ask request 'POST {host}/hook' --why 'to tell it'")));
        // Waited for, the asking is told as soon as it is there.
        let shown = format!("1  the request POST {host}/hook  (in the box's own words: to tell it)");
        assert_eq!(out(&cardboard(&dir, &["asked", "a", "--wait", "30"])).trim(), shown);
        let given = format!(
            "a has the request POST {host}/hook for as long as its command runs, and is entered with it from now on"
        );
        assert_eq!(said(&["answer", "a", "1", "always"]).0, given);
        let (told, code) = asker.join().unwrap();
        assert!(code == Some(0) && told.starts_with(&format!("given: POST {host}/hook may be made")), "{told}");
    });
    // That request goes from then on, and nothing else of the host does: not another path, and not another method.
    assert_eq!(answered("POST", "/hook"), "200");
    assert_eq!((answered("POST", "/other").as_str(), answered("GET", "/hook").as_str()), ("403", "403"));
    assert_eq!(
        in_box(&format!("cardboard ask request 'POST {host}/hook'")).0,
        format!("POST {host}/hook may be made already")
    );
    // The host as a whole is not asked for, and neither is a place of this machine that no rule names.
    let (told, code) = in_box(&format!("cardboard ask host {host}"));
    assert!(code == Some(1) && told.contains("is not opened as a whole"), "{told}");
    let (told, code) = in_box("cardboard ask request 'GET 127.0.0.1:9/admin'");
    assert!(code == Some(1) && told.contains("a box does not ask for those"), "{told}");
    // The host got the two requests that were passed on, and none of the three that were not.
    let heard = got.lock().unwrap().clone();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with("GET /ok/1 ") && heard[1].starts_with("POST /hook "), "{heard:?}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    // A box that runs nothing has nobody in it who could ask, and is not waited on.
    let o = cardboard(&dir, &["asked", "a", "--wait", "30"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("", "a runs no command that could ask\n"));

    // The record: the asking with its answer, the two that nobody was asked about, and each request as it was read.
    let record = out(&cardboard(&dir, &["log", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let of = |what: &str| -> Vec<&Value> { lines.iter().filter(|line| line["what"] == what).collect() };
    let asked: Vec<String> =
        of("asked").iter().map(|line| format!("{} {} {}", line["for"], line["answer"], line["by"])).collect();
    assert_eq!(asked, [r#""request" "yes" "answer""#, r#""host" "no" "rule""#, r#""request" "no" "rule""#]);
    assert_eq!(of("asked")[0]["request"].as_str(), Some(format!("POST {host}/hook").as_str()));
    let requests: Vec<String> =
        of("request").iter().map(|line| format!("{} {} {}", line["method"], line["path"], line["refused"])).collect();
    let want = [
        r#""GET" "/ok/1" null"#,
        r#""POST" "/hook" "403 Forbidden""#,
        r#""POST" "/hook" "403 Forbidden""#,
        r#""POST" "/hook" null"#,
        r#""POST" "/other" "403 Forbidden""#,
        r#""GET" "/hook" "403 Forbidden""#,
    ];
    assert_eq!(requests, want);
    let told = out(&cardboard(&dir, &["log", "a"]));
    assert!(
        told.contains(&format!("asked for the request POST {host}/hook (in its own words: to tell it): given")),
        "{told}"
    );
    // The answer was for the box: a command that is given nothing itself makes that request, and no other.
    assert_eq!(said(&["with", "a"]).0, format!("a is entered with: --request 'POST {host}/hook'"));
    let later = |method: &str, path: &str| {
        let line = format!(r#"curl -sS -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "https://{host}{path}""#);
        let mut c = Command::new(&built().0);
        c.args(["in", "a", "--", "sh", "-c", &line]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
        out(&c.output().unwrap()).trim().to_string()
    };
    assert_eq!((later("POST", "/hook").as_str(), later("GET", "/ok/1").as_str()), ("200", "403"));
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_box_that_was_given_no_request_asks_for_one_and_its_host_is_reached_for_that_alone() {
    // A box does not ask for this machine's loopback, so the host of this test listens at another address of the
    // machine, where it has one.
    let Some(own) = an_address_of_this_machine() else {
        eprintln!("this machine has no address but its loopback: a request to a host that no rule named was not asked for");
        return;
    };
    let dir = base("asked-first-request");
    let (trusted, port, got) = a_host_at(&dir, &own);
    let host = format!("{own}:{port}");
    assert!(cardboard(&dir, &["make", "a"]).status.success());
    // Entered with --ask and nothing else: no host, no rule and no value. It is set up to have requests read all
    // the same, since it may come to ask for one.
    let mut c = Command::new(&built().0);
    c.args(["in", "a", "--ask", "--", "sleep", "60"]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
    let mut first = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || running.exists());
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answered = |method: &str, address: &str| {
        let asks = format!(
            r#"curl -s -m 10 -o /dev/null -w "%{{http_code}}" -X {method} "{address}"; echo " and curl ended with $?""#
        );
        in_box(&asks).0
    };
    // Before it asks, the host is not reached at all. That it was tried is shown out here, as the first asking.
    let before = answered("GET", &format!("https://{host}/ok/1"));
    // Said where the test fails: what the program was told when it tried.
    eprintln!("before it asked: {before}");
    assert_ne!(before, "200 and curl ended with 0");
    assert!(got.lock().unwrap().is_empty());
    let tried = format!("1  a way to {host}  (tried, and not asked for)");
    until("what was tried to be listed", || out(&cardboard(&dir, &["asked", "a"])).trim() == tried);
    std::thread::scope(|both| {
        let asker = both.spawn(|| in_box(&format!("cardboard ask request 'GET {host}/ok/*' --why 'to read it'")));
        let shown = format!("2  the request GET {host}/ok/*  (in the box's own words: to read it)");
        until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).lines().any(|line| line == shown));
        assert!(cardboard(&dir, &["answer", "a", "2", "yes"]).status.success());
        let (told, code) = asker.join().unwrap();
        let given =
            format!("given: GET {host}/ok/* may be made for as long as its command runs. Any other request to {host} is");
        assert!(code == Some(0) && told.starts_with(&given), "{told}");
    });
    // The host is under a rule now, and what was tried of it is no longer asked: a yes to that would open it whole.
    until("what was tried to be taken back", || !out(&cardboard(&dir, &["asked", "a"])).contains("a way to"));
    let o = cardboard(&dir, &["answer", "a", "1", "yes"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("a is not asking 1, or no longer"), "{}", err(&o));
    // The request it asked for goes, read on its way. Nothing else of the host does: not another method, not
    // another path, not the same path in the clear, and not another port.
    assert_eq!(answered("GET", &format!("https://{host}/ok/1")), "200 and curl ended with 0");
    assert_eq!(answered("POST", &format!("https://{host}/ok/1")), "403 and curl ended with 0");
    assert_eq!(answered("GET", &format!("https://{host}/other")), "403 and curl ended with 0");
    assert_eq!(answered("GET", &format!("http://{host}/ok/1")), "403 and curl ended with 0");
    assert_ne!(answered("GET", &format!("https://{own}:{}/ok/1", port.wrapping_add(1))), "200 and curl ended with 0");
    let heard = got.lock().unwrap().clone();
    assert!(heard.len() == 1 && heard[0].starts_with("GET /ok/1 "), "{heard:?}");
    // The host as a whole is not asked for once it is under a rule.
    let (told, code) = in_box(&format!("cardboard ask host {host}"));
    assert!(code == Some(1) && told.contains("is not opened as a whole"), "{told}");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_command_asks_for_more_disk_and_more_processor_time_and_goes_on() {
    let dir = base("asked-limits");
    let repo = dir.join("repo");
    assert!(cardboard(&dir, &["make", "a", "--of", repo.to_str().unwrap()]).status.success());
    // 40 MB of disk and one processor's worth of time, in a box that may ask.
    let mut first = started(&dir, "a", &["--ask", "--disk", "40", "--cpus", "1"], &["sleep", "60"]);
    let note = dir.join("data/cardboard/boxes/a/cgroup");
    until("the first command to run", || note.exists());
    let group = PathBuf::from(fs::read_to_string(&note).unwrap().trim());
    assert_eq!(fs::read_to_string(group.join("cpu.max")).unwrap().trim(), "100000 100000");
    let in_box = |line: &str| inside(&dir, "a", &[], &["sh", "-c", line]);
    let answers = |n: &str, asks: &str, shown: &str| {
        std::thread::scope(|both| {
            let asker = both.spawn(|| in_box(asks));
            until("the asking to be listed", || out(&cardboard(&dir, &["asked", "a"])).trim() == format!("{n}  {shown}"));
            assert!(cardboard(&dir, &["answer", "a", n, "yes"]).status.success());
            asker.join().unwrap()
        })
    };
    // More of each is asked for beside what the box has, and is the box's from the yes on.
    let given = answers("1", "cardboard ask cpus 2", "the time of 2 processors, where it has the time of 1 processor");
    assert_eq!(given, ("given: this box has the time of 2 processors for as long as its command runs".to_string(), Some(0)));
    assert_eq!(fs::read_to_string(group.join("cpu.max")).unwrap().trim(), "200000 100000");
    let given = answers("2", "cardboard ask disk 200", "200 MB of disk, where it has 40 MB of disk");
    assert_eq!(given, ("given: this box has 200 MB of disk for as long as its command runs".to_string(), Some(0)));
    assert_eq!(in_box("cardboard ask disk 100").0, "this box has 200 MB of disk already");
    // It writes more than it could have held before, and is still running after what watches it has looked again.
    assert_eq!(in_box("head -c 80000000 /dev/zero > /work/large && sleep 1.5 && echo still here").0, "still here");
    assert!(note.exists());
    // What it holds beyond the new limit ends it, and the limit that is named is the one it was raised to.
    let _ = in_box("head -c 200000000 /dev/zero > /work/larger; sleep 5");
    let ended = first.wait().unwrap();
    assert_eq!(ended.code(), Some(137));
    until("the box to be idle", || !note.exists());
    let record = out(&cardboard(&dir, &["log", "a"]));
    assert!(
        record.contains("asked for the time of 2 processors: given") && record.contains("asked for 200 MB of disk: given"),
        "{record}"
    );
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_mark_that_cannot_be_written_down_leaves_what_the_box_wrote_where_it_lay() {
    let dir = base("unsealed");
    let repo = dir.join("repo");
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["make", "a", "--of", repo.to_str().unwrap()]).0, "made: a\n");
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo written > /work/kept && echo done"]).0, "done");
    // The box can't write down what it stands on: a folder lies where the new writing of it would go.
    let in_the_way = dir.join("data/cardboard/boxes/a/box.json.new");
    fs::create_dir(&in_the_way).unwrap();
    let (_, told, code) = all(&["mark", "a"]);
    assert!(code == Some(4) && told.contains("Nothing was sealed: what a wrote lies where it lay"), "{told}");
    // No layer is left that no box knows, which the next clearing of layers would take with the box's work in it.
    let layers = dir.join("data/cardboard/layers");
    assert!(!layers.exists() || fs::read_dir(&layers).unwrap().next().is_none());
    assert_eq!(all(&["history", "a"]).0, "");
    assert_eq!(inside(&dir, "a", &[], &["cat", "/work/kept"]).0, "written");
    // Once it can be written down, the mark holds what the box had written all along.
    fs::remove_dir(&in_the_way).unwrap();
    assert_eq!(all(&["mark", "a"]).0, "a@1\n");
    assert_eq!(all(&["changed", "a", "0", "1"]).0, "added    /work/kept\n");
    assert!(cardboard(&dir, &["drop", "a"]).status.success());
}

#[test]
fn a_mark_that_was_stopped_midway_has_what_it_moved_put_back_and_kept_until_then() {
    let dir = base("cut-short");
    let repo = dir.join("repo");
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["make", "a", "--of", repo.to_str().unwrap()]).0, "made: a\n");
    assert_eq!(all(&["make", "other"]).0, "made: other\n");
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo written > /work/kept && echo done"]).0, "done");
    // What a mark leaves that was stopped after it had moved the box's work into a layer and before the box had
    // written that layer down: the note of which layer it was, the work in it, and an empty top in its place.
    let (layers, of_box) = (dir.join("data/cardboard/layers"), dir.join("data/cardboard/boxes/a"));
    let layer = layers.join("0123456789abcdef");
    fs::create_dir_all(&layer).unwrap();
    fs::rename(of_box.join("files"), layer.join("work")).unwrap();
    fs::create_dir(of_box.join("files")).unwrap();
    fs::write(of_box.join("sealing"), "0123456789abcdef").unwrap();
    // Another box is taken apart, which clears the layers that no box names. This one is named by the note.
    assert_eq!(all(&["drop", "other"]).2, Some(0));
    assert_eq!(fs::read_to_string(layer.join("work/kept")).unwrap(), "written\n");
    // Asked what the box changed, it is put back first, or the list would say that the box wrote nothing.
    assert_eq!(all(&["changed", "a"]).0, "added    /work/kept\n");
    assert!(!layer.exists() && !of_box.join("sealing").exists());
    // Left so once more, with something written into the top meanwhile, which only a hand from out here could do:
    // nothing is laid over it, and what is said names where the work is and what to do.
    fs::create_dir_all(&layer).unwrap();
    fs::rename(of_box.join("files"), layer.join("work")).unwrap();
    fs::create_dir(of_box.join("files")).unwrap();
    fs::write(of_box.join("files/stray"), "not the box's").unwrap();
    fs::write(of_box.join("sealing"), "0123456789abcdef").unwrap();
    let (_, told, code) = all(&["mark", "a"]);
    assert!(
        code == Some(4) && told.contains("was stopped midway") && told.contains("move it there, or take the box apart"),
        "{told}"
    );
    assert_eq!(fs::read_to_string(layer.join("work/kept")).unwrap(), "written\n");
    fs::remove_file(of_box.join("files/stray")).unwrap();
    // The next command in the box finds its work where it lay, and nothing is left of the mark that was not made.
    assert_eq!(inside(&dir, "a", &[], &["cat", "/work/kept"]).0, "written");
    assert!(!layer.exists() && !of_box.join("sealing").exists());
    assert_eq!(all(&["history", "a"]).0, "");
    // A mark seals it as that one would have.
    assert_eq!(all(&["mark", "a"]).0, "a@1\n");
    assert_eq!(all(&["changed", "a", "0", "1"]).0, "added    /work/kept\n");
    // And a mark that was stopped after the box had written it down, with only its note left: the mark stands.
    let marks: serde_json::Value = serde_json::from_str(&all(&["history", "a", "--json"]).0).unwrap();
    let sealed = marks["layer"].as_str().unwrap().to_string();
    fs::write(of_box.join("sealing"), &sealed).unwrap();
    assert_eq!(all(&["fork", "a", "b"]).2, Some(0));
    assert!(!of_box.join("sealing").exists() && layers.join(&sealed).join("work/kept").exists());
    assert_eq!(inside(&dir, "b", &[], &["cat", "/work/kept"]).0, "written");
    assert!(cardboard(&dir, &["drop", "a", "b"]).status.success());
}

/// The version of Landlock this machine has, and whether the calls that Landlock does not hold are answered outside
/// a box here, or refused. Nothing where this machine can hold no box by Landlock.
fn landlock(dir: &Path) -> Option<(u32, bool)> {
    let said = out(&cardboard(dir, &["machine"]));
    let version = said.lines().find_map(|line| line.split_once("Landlock is here, in its version "))?.1;
    let version = version.split(':').next()?.trim().parse().ok()?;
    Some((version, said.contains("are answered outside")))
}

#[test]
fn a_box_is_held_by_landlock_where_no_namespace_is_to_be_had() {
    use std::os::unix::fs::PermissionsExt;
    let dir = base("alone");
    let Some((version, answered)) = landlock(&dir) else {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    };
    let (repo, outside) = (fs::canonicalize(dir.join("repo")).unwrap(), fs::canonicalize(&dir).unwrap().join("outside"));
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret");
    fs::write(&secret, "not the box's\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let written = fs::metadata(&secret).unwrap().modified().unwrap();
    fs::write(repo.join("old"), "old\n").unwrap();
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/boxes/alone.py"), repo.join("alone.py")).unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let folder = repo.to_str().unwrap();

    // What takes a namespace does not go with it, and that is said when the box is put up.
    for (option, why) in [("--same-path", "works on a copy of the folder"), ("--frozen", "always on a copy")] {
        let (text, code) = said(&["make", "a", "--of", folder, "--boundary", "landlock", option]);
        assert!(code == Some(4) && text.contains(&format!("does not go with {option}")) && text.contains(why), "{text}");
    }
    let (text, code) = said(&["make", "a", "--image", "small", "--boundary", "landlock"]);
    assert!(code == Some(4) && text.contains("does not go with --image"), "{text}");
    let (text, code) = said(&["make", "a", "--boundary", "walls"]);
    assert!(code == Some(4) && text.contains("a box is held by `namespaces` or by `landlock`"), "{text}");
    assert_eq!(said(&["make", "a", "--of", folder, "--boundary", "landlock"]).1, Some(0));
    let work = fs::canonicalize(dir.join("data/cardboard/boxes/a/files")).unwrap();
    let (listed, _) = said(&["list"]);
    let copied = format!("held by Landlock, on this machine's programs, with a copy of {folder} at {}", work.display());
    assert!(listed.contains(&copied), "{listed}");

    // A command starts in the box's copy of the folder, which lies where the box is kept, and runs this machine's
    // programs. What it writes is in the copy, and the folder is as it was.
    let sh = |script: &str| inside(&dir, "a", &[], &["sh", "-c", script]);
    assert_eq!(sh("pwd; cat said; echo $HOME; echo $TMPDIR"), {
        let kept = work.parent().unwrap().display();
        (format!("{}\nfrom the folder\n{kept}/home\n{kept}/tmp", work.display()), Some(0))
    });
    assert_eq!(
        sh("echo by the box > said && echo new > made && mkdir -p deep/er && rm old && touch ~/kept $TMPDIR/t").1,
        Some(0)
    );
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "from the folder\n");
    assert!(!repo.join("made").exists() && repo.join("old").exists());
    // What it changed is where the copy and the folder differ, as a list and as a patch.
    let (listed, code) = said(&["changed", "a"]);
    let lines: Vec<String> = listed.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let at = |file: &str| format!("{}/{file}", work.display());
    let want = [
        format!("added {}", at("deep/er/")),
        format!("added {}", at("made")),
        format!("deleted {}", at("old")),
        format!("changed {}", at("said")),
    ];
    assert_eq!((lines, code), (want.to_vec(), Some(0)));
    let (patch, _) = said(&["diff", "a"]);
    assert!(patch.contains("--- a/said\n+++ b/said\n@@ -1 +1 @@\n-from the folder\n+by the box"), "{patch}");
    // What would take a network or a gate is not there yet.
    for option in ["--network", "--ask"] {
        let (text, code) = said(&["in", "a", option, "--", "true"]);
        assert!(code == Some(4) && text.contains(&format!("leave out {option}")), "{text}");
    }
    let (text, code) = said(&["port", "a", "8080"]);
    assert!(code == Some(4) && text.contains("no network of its own"), "{text}");

    // What it is held from, tried from inside against a file, a folder and a process out here. A file of this
    // user's that the box was not given is neither read nor changed in any way, and neither is the process.
    let mut other = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = other.id().to_string();
    let (checked, code) =
        inside(&dir, "a", &[], &["python3", "-S", "alone.py", secret.to_str().unwrap(), outside.to_str().unwrap(), &pid]);
    assert_eq!(code, Some(0), "{checked}");
    let answer = |name: &str| {
        let line = checked.lines().find_map(|line| line.strip_prefix(&format!("{name}: ")));
        line.unwrap_or_else(|| panic!("nothing about {name} in:\n{checked}")).to_string()
    };
    // Where this program answers the calls that Landlock does not hold, a file outside is refused as Landlock
    // refuses one. Where nobody can answer them, they are refused whatever they name.
    let (of_a_file, of_a_process) = if answered { ("EACCES", "done") } else { ("EPERM", "ESRCH") };
    let held = [
        ("read", "EACCES"),
        ("list", "EACCES"),
        ("write", "EACCES"),
        ("make", "EACCES"),
        ("rename", "EACCES"),
        ("read through a link", "EACCES"),
        ("mode", of_a_file),
        ("times", of_a_file),
        ("owner", of_a_file),
        ("watch", of_a_file),
        ("mode through a link", of_a_file),
        ("mode by a way up", of_a_file),
        ("watch on this machine's programs", of_a_file),
        ("emptied by being opened", "EACCES"),
        ("opened for neither reading nor writing", "EINVAL"),
        ("pair of sockets that send to a name", "ESOCKTNOSUPPORT"),
        ("the terminal of whoever started it", "ENXIO"),
        ("a session of its own", "done True"),
        ("rights in the kernel", "done none"),
        ("flags of a file", "ENOTTY"),
        ("how much of a file is left", "done"),
        ("attribute", "ENOTSUP"),
        ("attributes", "ENOTSUP"),
        ("shared memory", "ENOSYS"),
        ("queue", "ENOSYS"),
        ("limit of another", "ESRCH"),
        ("priority of another", "ESRCH"),
        ("processor of another", "ESRCH"),
        ("priority of everything", if answered { "EPERM" } else { "ESRCH" }),
        ("memory of another", "EACCES"),
        ("internet socket", "EAFNOSUPPORT"),
        ("local socket", "EAFNOSUPPORT"),
        ("namespace", "EPERM"),
        ("typing into a terminal", "EPERM"),
        // Its own, which it has as any program has: a pair of sockets, and its own limit and priority.
        ("pair of sockets", "done"),
        ("its own limit", "done"),
        ("its own priority", "done"),
        ("limit of its child", of_a_process),
    ];
    for (name, want) in held {
        assert_eq!(answer(name), want, "{name} in:\n{checked}");
    }
    // What an older Landlock does not hold is refused by another error or, for a signal, not at all, which
    // `cardboard machine` says.
    for name in ["cut short", "link"] {
        assert_ne!(answer(name), "done", "{name}");
    }
    if version >= 6 {
        assert_eq!(answer("signal"), "EPERM");
    }
    let own = [
        ("its own mode", "done 0o640"),
        ("its own mode, by an open file", "done 0o604"),
        ("its own times", "done 7"),
        ("its own owner", "done"),
        ("its own watch", "done"),
        ("priority of its child", "done 3"),
    ];
    for (name, want) in own {
        let refused = if name.ends_with("child") { "ESRCH" } else { "EPERM" };
        assert_eq!(answer(name), if answered { want } else { refused }, "{name} in:\n{checked}");
    }
    let is = fs::metadata(&secret).unwrap();
    assert_eq!(fs::read_to_string(&secret).unwrap(), "not the box's\n");
    assert_eq!((is.permissions().mode() & 0o7777, is.modified().unwrap()), (0o600, written));
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    let scheduled = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    assert_eq!(scheduled.rsplit_once(") ").unwrap().1.split(' ').nth(16), Some("0"), "{scheduled}");
    let limits = fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let files = limits.lines().find(|line| line.starts_with("Max open files")).unwrap();
    assert!(!files.split_whitespace().any(|word| word == "64"), "{files}");
    other.kill().unwrap();
    other.wait().unwrap();

    // Its limits are a cgroup's, as any box's.
    let big = "x = bytearray(300 << 20); print(len(x))";
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["python3", "-S", "-c", big]);
    assert!(code == Some(137) && text.contains("a went over its 64 MB of memory"), "{text}");

    // A second command beside one that runs is under the same boundary and in the same cgroup, and a stop reaches
    // the first.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["sleep", "30"]);
    until("the first command to run", || running.exists());
    let (text, code) = sh(&format!("cat made && cat {}", secret.display()));
    assert!(code == Some(1) && text.starts_with("new\n") && text.contains("Permission denied"), "{text}");
    let (theirs, _) = sh("cat /proc/self/cgroup");
    let ours = fs::read_to_string(&running).unwrap();
    assert!(ours.trim().ends_with(theirs.trim_start_matches("0::")), "{theirs} is not {ours}");
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["true"]);
    assert!(code == Some(4) && text.contains("leave out --memory"), "{text}");
    let began = std::time::Instant::now();
    assert_eq!(said(&["stop", "a"]), ("stopped: a".to_string(), Some(0)));
    first.wait().unwrap();
    assert!(began.elapsed() < std::time::Duration::from_secs(5), "the command was not told to end");

    // Its work is taken into the folder as any box's. What was done in the folder since the box was put up is not
    // the box's work, and stays as it is: a file made there, and one written again that the box only read.
    fs::write(repo.join("since"), "made out here since\n").unwrap();
    fs::write(repo.join("alone.py"), "written again out here\n").unwrap();
    let (text, code) = said(&["take", "a"]);
    assert!(code == Some(0) && text.starts_with(&format!("taken out of a into {folder}")), "{text}");
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "by the box\n");
    assert!(repo.join("deep/er").is_dir() && repo.join("made").exists() && !repo.join("old").exists());
    assert_eq!(fs::read_to_string(repo.join("since")).unwrap(), "made out here since\n");
    assert_eq!(fs::read_to_string(repo.join("alone.py")).unwrap(), "written again out here\n");
    // And then nothing of it is left to take.
    let (listed, _) = said(&["changed", "a"]);
    assert!(!listed.contains(&at("said")) && !listed.contains(&at("made")) && !listed.contains("alone.py"), "{listed}");
    let (record, _) = said(&["log", "a"]);
    assert!(record.lines().next().unwrap().contains("put up to be held by Landlock"), "{record}");

    // When the program that holds the box is ended before its command, the warden over the command is told, and
    // ends everything the command started. The box is idle, and is taken apart.
    let mut first = started(&dir, "a", &[], &["sh", "-c", "sleep 300 & sleep 300"]);
    let left = || fs::read_to_string(fs::read_to_string(&running).unwrap_or_default().trim().to_string() + "/cgroup.procs");
    until("both of its processes to run", || left().is_ok_and(|processes| processes.lines().count() >= 3));
    let processes: Vec<String> = left().unwrap().lines().map(String::from).collect();
    first.kill().unwrap();
    first.wait().unwrap();
    let alive = |pid: &String| fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z"));
    if version >= 6 {
        until("the warden to end what was left", || !processes.iter().any(alive));
    }
    assert_eq!(said(&["drop", "a"]).1, Some(0));
    until("what was left to end", || !processes.iter().any(alive));
    assert!(!dir.join("data/cardboard/boxes/a").exists());
}

#[test]
fn a_box_keeps_what_it_is_entered_with_and_a_command_brings_the_rest() {
    let dir = base("entered");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    // What is wrong with an option is said when the box is put up, in the words `in` would use, and no box is made.
    let folder = repo.to_str().unwrap();
    for (options, why) in [
        (&["--memory", "much"][..], "--memory much: give a whole number above 0"),
        (&["--allow"], "--allow needs a value"),
        (&["--env", "NOTHING"], "--env NOTHING: write it as KEY=VALUE"),
        (&["--tool", "/no/such/folder"], "--tool /no/such/folder"),
    ] {
        let (text, code) = said(&[&["make", "a", "--image", "small", "--of", folder][..], options].concat());
        assert!(code == Some(4) && text.contains(why), "{text}");
        assert!(!dir.join("data/cardboard/boxes/a").exists(), "a box was made of {options:?}");
    }
    // A box that is held by Landlock keeps nothing that it can't be entered with.
    let (text, code) = said(&["make", "a", "--boundary", "landlock", "--allow", "example.org"]);
    assert!(code == Some(4) && text.contains("leave out --allow"), "{text}");

    let made = ["make", "a", "--image", "small", "--of", folder];
    let with = ["--env", "KEPT=by the box", "--env", "OTHER=1", "--allow", "example.org", "--memory", "96"];
    assert_eq!(said(&[&made[..], &with[..]].concat()).1, Some(0));
    let kept = "--env 'KEPT=by the box' --env OTHER=1 --allow example.org --memory 96";
    assert_eq!(said(&["with", "a"]), (format!("a is entered with: {kept}"), Some(0)));
    assert!(said(&["list"]).0.contains(&format!(", entered with {kept}")));
    // Every command is entered with it, and what a command is given besides comes on top.
    let probe =
        |name: &str, options: &[&str], words: &[&str]| inside(&dir, name, options, &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "by the box");
    assert_eq!(probe("a", &["--env", "KEPT=by the command"], &["env", "KEPT"]), "by the command");
    assert_eq!(probe("a", &["--env", "MINE=1"], &["env", "OTHER"]), "1");
    let began = |name: &str| {
        let (record, _) = said(&["log", name]);
        record.lines().rev().find(|line| line.contains(" began: ")).unwrap_or_default().to_string()
    };
    assert!(began("a").contains("with a way to example.org"), "{}", began("a"));
    probe("a", &["--allow", "example.net"], &["pass"]);
    assert!(began("a").contains("example.org") && began("a").contains("example.net"), "{}", began("a"));
    // A command that joins gives nothing that shapes the sandbox, and what the box is entered with is no such
    // giving: it joins, with the box's variables. An option of its own is still refused.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "by the box");
    let (text, code) = inside(&dir, "a", &["--memory", "64"], &["/bin/probe", "pass"]);
    assert!(code == Some(4) && text.contains("leave out --memory"), "{text}");
    // It is not said anew while a command runs.
    let (text, code) = said(&["with", "a", "--env", "KEPT=later"]);
    assert!(
        code == Some(4) && text.contains("a is running a command; say what it is entered with once it has ended"),
        "{text}"
    );
    assert_eq!(said(&["stop", "a"]).1, Some(0));
    first.wait().unwrap();
    // Said anew, it is that and nothing of what it was. A fork is entered with what its box is.
    assert_eq!(said(&["with", "a", "--env", "KEPT=later"]), ("a is entered with: --env KEPT=later".to_string(), Some(0)));
    assert_eq!(probe("a", &[], &["env", "KEPT"]), "later");
    assert_eq!(probe("a", &[], &["env", "OTHER"]), "not set");
    assert!(!began("a").contains("with a way to"), "{}", began("a"));
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    assert_eq!(probe("b", &[], &["env", "KEPT"]), "later");
    let (record, _) = said(&["log", "a"]);
    assert!(record.contains("entered from here on with: --env KEPT=later"), "{record}");
    let (text, code) = said(&["with", "a", "--speed", "9"]);
    assert!(code == Some(4) && text.contains("don't know `--speed`: cardboard with NAME [OPTIONS]"), "{text}");

    // Who git takes you for in the folder is given to a box that is asked to carry it: the name and the address,
    // for whoever writes a commit and for whoever makes it, and nothing else.
    let git =
        |words: &[&str]| assert!(Command::new("git").arg("-C").arg(&repo).args(words).output().unwrap().status.success());
    git(&["init", "-q"]);
    git(&["config", "user.name", "A Tester"]);
    git(&["config", "user.email", "tester@example.org"]);
    assert_eq!(said(&["make", "c", "--image", "small", "--of", folder, "--git-author", "--env", "MINE=1"]).1, Some(0));
    let kept = "--env MINE=1 --env 'GIT_AUTHOR_NAME=A Tester' --env GIT_AUTHOR_EMAIL=tester@example.org \
                --env 'GIT_COMMITTER_NAME=A Tester' --env GIT_COMMITTER_EMAIL=tester@example.org";
    assert_eq!(said(&["with", "c"]).0, format!("c is entered with: {kept}"));
    assert_eq!(probe("c", &[], &["env", "GIT_AUTHOR_NAME"]), "A Tester");
    assert_eq!(probe("c", &[], &["env", "GIT_COMMITTER_EMAIL"]), "tester@example.org");
    // Where git has none for you, that is said, with what to write, and no box is made.
    let mut nobody = Command::new(&built().0);
    nobody.args(["make", "d", "--image", "small", "--git-author"]);
    nobody
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null");
    let o = nobody.current_dir(&dir).output().unwrap();
    assert!(
        o.status.code() == Some(4) && err(&o).contains("--git-author: git has no user.name for you here"),
        "{}",
        err(&o)
    );
    assert!(!dir.join("data/cardboard/boxes/d").exists());
    assert_eq!(said(&["drop", "c"]).1, Some(0));
    assert_eq!(said(&["drop", "a", "b"]).1, Some(0));
}

#[test]
fn a_box_is_put_up_for_an_agent_with_the_agent_in_it() {
    let dir = base("agent");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    // An agent as a file describes it: the image, what the box is entered with, and what is installed in turn,
    // one thing as root from a host that is named, one as the user.
    let helper = dir.join("helper.json");
    let described = r#"{
        "image": "small",
        "with": ["--env", "AGENT=helper", "--memory", "128"],
        "steps": [
            {"what": "the helper itself", "from": ["example.org"], "as_root": true,
             "run": ["/bin/probe", "write", "/usr/bin/helper", "installed"]},
            {"what": "its settings", "run": ["/bin/probe", "write", "/home/user/settings", "as the user"]}
        ],
        "then": "cardboard in {name} -- helper"
    }"#;
    fs::write(&helper, described).unwrap();
    let (file, folder) = (helper.to_str().unwrap(), repo.to_str().unwrap());
    let o = cardboard(&dir, &["make", "a", "--agent", file, "--of", folder, "--env", "MINE=1"]);
    // What the command says is that the box is made. What was installed, and what to write next, is said aside.
    assert_eq!((out(&o).as_str(), o.status.code()), ("made: a\n", Some(0)), "{}", err(&o));
    let aside = err(&o);
    for line in ["a: the helper itself", "a: its settings", "cardboard in a -- helper"] {
        assert!(aside.lines().any(|said| said == line), "{line} in:\n{aside}");
    }
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    // It is entered with what the agent needs, and with what was given here on top of that.
    assert_eq!(said(&["with", "a"]).0, "a is entered with: --env AGENT=helper --memory 128 --env MINE=1");
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(probe(&["read", "/usr/bin/helper"]), "installed");
    assert_eq!(probe(&["read", "/home/user/settings"]), "as the user");
    assert_eq!((probe(&["env", "AGENT"]), probe(&["env", "MINE"])), ("helper".to_string(), "1".to_string()));
    // What was installed is a mark, so that the box can go back to having the agent and nothing more.
    let (history, _) = said(&["history", "a"]);
    assert!(history.contains("\"with helper\""), "{history}");
    // The steps were not entered with what the box is: the first had its host, and the second had none.
    let (record, _) = said(&["log", "a"]);
    let began: Vec<&str> = record.lines().filter(|line| line.contains(" began: ")).collect();
    assert!(began[0].contains("as root") && began[0].contains("example.org"), "{}", began[0]);
    assert!(!began[1].contains("as root") && !began[1].contains("with a way to"), "{}", began[1]);

    // Another image may be named. A step that fails leaves no box, and says which it was and how it ended.
    let broken = dir.join("broken.json");
    let described = r#"{"image": "none-such", "steps": [{"what": "what can't be had", "run": ["/bin/probe", "end", "3"]}]}"#;
    fs::write(&broken, described).unwrap();
    let (text, code) = said(&["make", "b", "--agent", broken.to_str().unwrap(), "--image", "small"]);
    let why = "what can't be had could not be put into b, so no box was made: it ended with 3";
    assert!(code == Some(4) && text.contains(why), "{text}");
    assert!(!dir.join("data/cardboard/boxes/b").exists());
    // An agent that is not known is said, with those that are, and what is wrong in one's options is said too.
    let (text, code) = said(&["make", "c", "--agent", "nobody"]);
    assert!(code == Some(4) && text.contains("no agent of that name is known. Known: claude"), "{text}");
    fs::write(&broken, r#"{"image": "small", "with": ["--memory", "lots"]}"#).unwrap();
    let (text, code) = said(&["make", "c", "--agent", broken.to_str().unwrap()]);
    assert!(code == Some(4) && text.contains("--memory lots: give a whole number above 0"), "{text}");
    assert!(!dir.join("data/cardboard/boxes/c").exists());
    assert_eq!(said(&["drop", "a"]).1, Some(0));
}

/// How many processes of this machine are `sleep` for this many seconds, which is how a test finds its own. So
/// the seconds have to be the test's own, also beside the same test run from another folder at the same time:
/// see `mine`.
fn asleep(seconds: &str) -> usize {
    let wanted = format!("sleep\0{seconds}\0");
    let processes = fs::read_dir("/proc").unwrap().flatten();
    processes
        .filter(|process| fs::read(process.path().join("cmdline")).is_ok_and(|words| words == wanted.as_bytes()))
        .count()
}

/// So many seconds, and a little more that no other run of the tests on this machine adds: a time to sleep by
/// which a test knows its own processes among all of the machine's.
fn mine(seconds: &str) -> String {
    format!("{seconds}{:05}", std::process::id() % 100_000)
}

#[test]
fn a_box_held_by_landlock_stands_where_no_cgroup_is_to_be_had() {
    with_no_cgroup("no-cgroup", true);
}

/// As on a kernel whose Landlock is older than its sixth version, which has no warden to set over a command.
#[test]
fn a_box_with_no_cgroup_and_no_warden_is_ended_by_who_started_whom() {
    with_no_cgroup("no-warden", false);
}

fn with_no_cgroup(test: &str, warden: bool) {
    let dir = base(test);
    let Some((version, _)) = landlock(&dir) else {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    };
    let warden = warden && version >= 6;
    // As the inside of most containers is: nothing to ask a cgroup of. Here it is asked for by a word.
    let with = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("CARDBOARD_CGROUP", "none").env("CARDBOARD_WARDEN", if warden { "" } else { "none" });
        c
    };
    let said = |words: &[&str]| {
        let o = with(words).output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let sh = |script: &str| said(&["in", "a", "--", "sh", "-c", script]);
    let quiet = |c: &mut Command| c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let folder = fs::canonicalize(dir.join("repo")).unwrap();
    assert_eq!(said(&["make", "a", "--of", folder.to_str().unwrap(), "--boundary", "landlock"]).1, Some(0));
    assert_eq!(sh("cat said && echo by the box > made && cat made"), ("from the folder\nby the box".to_string(), Some(0)));
    assert_eq!(sh("exit 7").1, Some(7));
    // Nothing holds it to an amount of anything. The record says so of each command, and names no limit that
    // nothing kept. A limit that is asked for is refused, and not passed over.
    let (record, _) = said(&["log", "a"]);
    assert!(
        record.lines().any(|line| line.contains("exit 7") && line.contains("with nothing to limit its memory")),
        "{record}"
    );
    let (lines, _) = said(&["log", "a", "--json"]);
    assert!(lines.contains("\"unlimited\":true") && !lines.contains("\"memory_mb\":1024"), "{lines}");
    for option in ["--memory", "--processes", "--cpus"] {
        let (text, code) = said(&["in", "a", option, "2", "--", "true"]);
        assert!(code == Some(4) && text.contains("this machine gives a no cgroup") && text.contains(option), "{text}");
    }
    // What a command started ends with it, also what left its session and lost its parents on the way. It is
    // seen to run first, or its being gone afterwards would say nothing.
    let seconds = &mine(if warden { "411." } else { "421." });
    let script = format!("(setsid sh -c 'sleep {seconds} & sleep {seconds}' > /dev/null 2>&1 &); sleep 1.5");
    let mut leaves = quiet(&mut with(&["in", "a", "--", "sh", "-c", &script]));
    until("what the command starts to run", || asleep(seconds) == 2);
    leaves.wait().unwrap();
    until("what the command left behind to end", || asleep(seconds) == 0);
    // With a warden, also what starts others faster than anybody could find them one by one.
    if warden {
        let brief = &mine("0.04");
        let storm = format!("(while :; do sleep {brief} & done) > /dev/null 2>&1 & sleep 0.6");
        let mut storms = quiet(&mut with(&["in", "a", "--", "sh", "-c", &storm]));
        until("the storm to begin", || asleep(brief) > 0);
        storms.wait().unwrap();
        until("the storm to be over", || asleep(brief) == 0);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(asleep(brief), 0, "something went on starting processes after its command had ended");
    }

    // A command that is started is joined, and what the second started ends with the second. A stop ends the rest.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let (first, second, third) = if warden { ("412.", "413.", "415.") } else { ("422.", "423.", "425.") };
    let (first, second, third) = (&mine(first), &mine(second), &mine(third));
    let both = format!("sleep {first} & sleep {first}");
    let mut holds = quiet(&mut with(&["in", "a", "--", "sh", "-c", &both]));
    until("the first command to run", || running.exists() && asleep(first) == 2);
    assert!(!fs::read_to_string(&running).unwrap().starts_with("/sys/fs/cgroup"), "a cgroup was had after all");
    assert_eq!(sh(&format!("(sleep {second} > /dev/null 2>&1 &); cat made")).0, "by the box");
    until("what the second command left behind to end", || asleep(second) == 0);
    assert_eq!(asleep(first), 2);
    // With a warden, a command that joined and is ended from outside takes what it started with it as well.
    if warden {
        let mut joined = quiet(&mut with(&["in", "a", "--", "sh", "-c", &format!("sleep {third} & sleep {third}")]));
        until("the command that joined to run", || asleep(third) == 2);
        joined.kill().unwrap();
        joined.wait().unwrap();
        until("what the ended command had started to end", || asleep(third) == 0);
        assert_eq!(asleep(first), 2);
    }
    assert!(said(&["list", "--json"]).0.contains("\"running\":true"));
    assert_eq!(said(&["stop", "a"]), ("stopped: a".to_string(), Some(0)));
    holds.wait().unwrap();
    until("the first command's processes to end", || asleep(first) == 0);
    assert!(!running.exists());

    // When the program that holds the box is ended before its command: with a warden, the warden ends everything.
    // Without one, what the command started is still found, by the session it began and the home folder it was
    // given, and is ended by whoever next asks after the box.
    let fourth = &mine(if warden { "414." } else { "424." });
    let mut holds = quiet(&mut with(&["in", "a", "--", "sh", "-c", &format!("sleep {fourth} & sleep {fourth}")]));
    until("the first command to run", || running.exists() && asleep(fourth) == 2);
    holds.kill().unwrap();
    holds.wait().unwrap();
    match warden {
        true => until("the warden to end what was left", || asleep(fourth) == 0),
        false => assert!(asleep(fourth) > 0, "nothing was left running, so nothing is shown here"),
    }
    assert_eq!(said(&["drop", "a"]).1, Some(0));
    until("what was left to end", || asleep(fourth) == 0);
}

#[test]
fn a_box_held_by_landlock_is_marked_forked_and_gone_back_in() {
    let dir = base("whole-marks");
    if landlock(&dir).is_none() {
        eprintln!("this machine can hold no box by Landlock, so none was held by it here");
        return;
    }
    let repo = fs::canonicalize(dir.join("repo")).unwrap();
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let sh = |name: &str, script: &str| inside(&dir, name, &[], &["sh", "-c", script]).0;
    assert_eq!(said(&["make", "a", "--of", repo.to_str().unwrap(), "--boundary", "landlock"]).1, Some(0));
    let work = |name: &str| fs::canonicalize(dir.join("data/cardboard/boxes").join(name).join("files")).unwrap();
    let at = |name: &str, file: &str| format!("{}/{file}", work(name).display());
    // How it began is not kept unless it is marked then, and that is said with what to write.
    let (text, code) = said(&["back", "a", "0"]);
    assert!(code == Some(4) && text.contains("`cardboard mark` before a box's first command keeps its beginning"), "{text}");
    // A mark is all the box holds, copied: its work and its home folder. Its first mark is taken whatever it holds,
    // and after that there is nothing to mark where nothing changed.
    assert_eq!(said(&["mark", "a", "as", "it", "began"]).0, "a@1");
    assert_eq!(said(&["mark", "a"]).0, "a@1: nothing has changed since");
    let first = "echo first > said && echo kept > ~/note && mkdir deep && echo x > deep/file && mkfifo pipe && echo done";
    assert_eq!(sh("a", first), "done");
    assert_eq!(said(&["mark", "a", "the", "first"]).0, "a@2");
    assert_eq!(said(&["mark", "a"]).0, "a@2: nothing has changed since");
    // Files and links are counted, and a folder is not a file.
    let (record, _) = said(&["log", "a"]);
    let marked = record.lines().rev().find(|line| line.contains("mark 2")).unwrap_or_default();
    assert!(marked.contains("4 files written, 0 deleted"), "{record}");
    assert_eq!(sh("a", "echo second > said && rm -r deep && echo more > made && echo later > ~/note && echo done"), "done");
    assert_eq!(said(&["mark", "a"]).0, "a@3");
    // What changed between two marks is told by what each holds: what the later deleted of the earlier too.
    let lines = |words: &[&str]| -> Vec<String> {
        said(words).0.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    };
    let between = [
        format!("deleted {}", at("a", "deep/")),
        format!("deleted {}", at("a", "deep/file")),
        format!("added {}", at("a", "made")),
        format!("changed {}", at("a", "said")),
    ];
    assert_eq!(lines(&["changed", "a", "2", "3"]), between);
    assert!(said(&["diff", "a", "2", "3"]).0.contains("-first\n+second"));
    // From a mark to what it holds now, where nothing has changed since: nothing. The pipe is the same pipe.
    assert_eq!(lines(&["changed", "a", "3"]), Vec::<String>::new());
    // Gone back to a mark, it holds what it held then, in its work and in its home folder, and again nothing is
    // told of it as changed since that mark, though every file of it is a new copy.
    assert_eq!(said(&["back", "a", "2"]).0, "a holds what it held at mark 2");
    assert_eq!(
        sh("a", "cat said deep/file ~/note; test -p pipe && echo a pipe; ls made 2>&1 | grep -c 'No such'"),
        "first\nx\nkept\na pipe\n1"
    );
    assert_eq!(lines(&["changed", "a", "2"]), Vec::<String>::new());
    assert_eq!(said(&["mark", "a"]).0, "a@2: nothing has changed since");
    assert_eq!(said(&["back", "a", "2"]).0, "a holds what it held at mark 2");
    // It goes on from there, and what it then writes is a mark over the one it went back to.
    assert_eq!(sh("a", "echo third > said && echo done"), "done");
    assert_eq!(said(&["mark", "a"]).0, "a@4");
    let (history, _) = said(&["history", "a"]);
    let fourth = history.lines().find(|line| line.trim_start_matches(['*', '|', ' ']).starts_with("4 ")).unwrap_or_default();
    assert!(fourth.contains("over mark 2"), "{history}");
    // Two marks that neither led to the other have nothing to tell of each other, and nothing of the one is taken
    // out as if it had come after the other.
    for words in [&["changed", "a", "3", "4"][..], &["take", "a", "3", "4"], &["changed", "a", "3"]] {
        let (text, code) = said(words);
        assert!(code == Some(4) && text.contains("mark 3 of a does not lead up to"), "{text}");
    }
    // What it wrote and did not mark is kept as a mark when it goes back, so that nothing is lost: a file's time
    // and a folder's mode among it.
    assert_eq!(sh("a", "echo unmarked > said && touch -d 2001-02-03 made 2>/dev/null; echo done"), "done");
    assert_eq!(said(&["back", "a", "3"]).0, "a holds what it held at mark 3. What it held before is mark 5");
    assert_eq!(sh("a", "cat said made ~/note; ls deep 2>&1 | grep -c 'No such'"), "second\nmore\nlater\n1");
    assert_eq!(said(&["back", "a", "5"]).0, "a holds what it held at mark 5");
    assert_eq!(sh("a", "cat said"), "unmarked");
    // Back to how it began, which the first mark kept.
    assert_eq!(said(&["back", "a", "1"]).0, "a holds what it held at mark 1");
    assert_eq!(sh("a", "cat said; ls | wc -l"), "from the folder\n1");
    assert_eq!(said(&["back", "a", "3"]).0, "a holds what it held at mark 3");
    let (text, code) = said(&["back", "a", "9"]);
    assert!(code == Some(4) && text.contains("a has no mark 9"), "{text}");
    // A file that its owner may not read stops a mark, with what to write, and nothing is lost by it. A command in
    // the box can make one where its calls are answered. Here it is made from outside.
    fs::write(work("a").join("closed"), "secret\n").unwrap();
    fs::set_permissions(work("a").join("closed"), std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let (text, code) = said(&["mark", "a"]);
    assert!(code == Some(4) && text.contains("can't be read") && text.contains("chmod -R u+rwX"), "{text}");
    fs::remove_file(work("a").join("closed")).unwrap();

    // A fork begins with what the box holds, in a folder of its own, and knows the marks that led there.
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    assert_eq!(sh("b", "pwd; cat said ~/note"), format!("{}\nsecond\nlater", work("b").display()));
    assert_eq!(sh("b", "echo by the fork > said && echo done"), "done");
    assert_eq!(sh("a", "cat said"), "second");
    assert!(said(&["list"]).0.lines().any(|line| line.starts_with("b ") && line.contains("held by Landlock")));
    let (history, _) = said(&["history", "b"]);
    assert!(
        history.contains("\"as it began\"") && history.contains("\"the first\"") && history.lines().count() == 3,
        "{history}"
    );
    // The first box is taken apart, and the fork still goes back to a mark they shared.
    assert_eq!(said(&["drop", "a"]).1, Some(0));
    assert_eq!(said(&["back", "b", "2"]).0, "b holds what it held at mark 2. What it held before is mark 4");
    assert_eq!(sh("b", "cat said deep/file"), "first\nx");
    // Its work is told against the folder and taken into it, as before there were marks: all of it, or what it
    // held at a mark, into its own folder or into another.
    let (listed, _) = said(&["changed", "b"]);
    assert!(listed.contains(&format!("changed  {}", at("b", "said"))) && listed.contains(&at("b", "deep/file")), "{listed}");
    let other = dir.join("other");
    fs::create_dir_all(&other).unwrap();
    assert_eq!(said(&["take", "b", "0", "3", "--to", other.to_str().unwrap()]).1, Some(0));
    assert_eq!(fs::read_to_string(other.join("said")).unwrap(), "second\n");
    assert!(other.join("made").exists() && !other.join("deep").exists());
    assert_eq!(said(&["take", "b"]).1, Some(0));
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "first\n");
    assert_eq!(fs::read_to_string(repo.join("deep/file")).unwrap(), "x\n");
    assert!(!repo.join("made").exists());
    // With the last box gone, no layer of a mark is left.
    assert_eq!(said(&["drop", "b"]).1, Some(0));
    let left = fs::read_dir(dir.join("data/cardboard/layers")).map(|layers| layers.count()).unwrap_or(0);
    assert_eq!(left, 0, "a mark's layer was left behind");
}

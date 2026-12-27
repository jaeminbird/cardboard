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
    for (words, why) in [
        (vec!["image", "drop", "small"], "2 boxes stand on the image small: a, b; drop them first"),
        (vec!["image", "add", "small", "--from", linux.to_str().unwrap()], "there is an image called small already"),
        (vec!["image", "add", "other", "--from", repo.to_str().unwrap()], "it holds neither `usr` nor `bin`"),
        (vec!["make", "a"], "there is a box called a already"),
        (vec!["make", "c", "--image", "nope"], "no image called nope"),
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

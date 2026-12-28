//! The bubblewrap command line: the host's programs and libraries, or those of a root that was handed over, and none
//! of the host's settings or homes.

use super::Place;
use std::fs::{self, File};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The bubblewrap that the released program carries, as it was built for it. Empty in a program that carries none.
#[cfg(carried)]
static CARRIED: &[u8] = include_bytes!(env!("CARDBOARD_BWRAP_FILE"));
#[cfg(not(carried))]
static CARRIED: &[u8] = &[];

/// Which bubblewrap makes the sandboxes.
pub struct Maker {
    pub program: PathBuf,
    /// What it says its version is.
    pub version: String,
    /// It is the one this program carries, and what was wrong with the system's.
    pub carried: Option<String>,
}

/// What a bubblewrap says its version is, and whether that is new enough: overlays came with 0.11.
fn version(program: &Path) -> Result<(String, bool), String> {
    let o = Command::new(program).arg("--version").output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&o.stdout).trim().to_string();
    let mut v = text.trim_start_matches("bubblewrap ").split('.').map(|n| n.parse::<u32>().unwrap_or(0));
    let enough = (v.next(), v.next()) >= (Some(0), Some(11));
    Ok((text, enough))
}

/// The carried bubblewrap as a file that can be started: written once into the cache folder, under a name that says
/// what it holds, and written again when what is there is not it.
fn unpacked() -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::kept::cache()?;
    let file = dir.join(format!("bwrap-{}", crate::kept::hash(CARRIED)));
    if fs::read(&file).is_ok_and(|there| there == CARRIED) {
        return Ok(file);
    }
    let during = |e: std::io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(&dir).map_err(during)?;
    // Under another name first: a file that is half written is never the one that is started.
    let new = dir.join(format!("bwrap-{}.{}", crate::kept::hash(CARRIED), std::process::id()));
    fs::write(&new, CARRIED).map_err(during)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).map_err(during)?;
    fs::rename(&new, &file).map_err(during)?;
    Ok(file)
}

/// The system's bubblewrap when it is new enough, and else the one this program carries. A system's own is the one
/// its settings know: on Ubuntu it is the one that may make a sandbox without anything being switched off first.
/// `CARDBOARD_BWRAP_USE=carried` takes the carried one whatever the system has.
pub fn maker() -> Result<&'static Maker, String> {
    static MAKER: std::sync::OnceLock<Result<Maker, String>> = std::sync::OnceLock::new();
    let found = MAKER.get_or_init(|| {
        let system = version(Path::new("bwrap"));
        let asked = std::env::var_os("CARDBOARD_BWRAP_USE").is_some_and(|which| which == "carried");
        let wrong = match &system {
            Ok((text, true)) if !asked => {
                return Ok(Maker { program: "bwrap".into(), version: text.clone(), carried: None });
            }
            Ok((text, true)) => format!("this system has {text}, and the carried one was asked for"),
            Ok((text, false)) => format!("this system's is {text}"),
            Err(e) => format!("this system has none: {e}"),
        };
        if CARRIED.is_empty() {
            let carries = "the released cardboard carries one of its own, and this one was built without";
            return Err(match system {
                Ok((text, _)) => format!("needs bubblewrap 0.11 or later, this is {text}; {carries}"),
                Err(e) => format!("needs bubblewrap 0.11 or later: {e}; {carries}"),
            });
        }
        let program =
            unpacked().map_err(|e| format!("the bubblewrap this program carries could not be written out: {e}"))?;
        let (version, _) =
            version(&program).map_err(|e| format!("the bubblewrap this program carries does not start: {e}"))?;
        Ok(Maker { program, version, carried: Some(wrong) })
    });
    found.as_ref().map_err(String::clone)
}

/// Whether there is a bubblewrap that can make the sandboxes.
pub fn check() -> Result<(), String> {
    maker().map(|_| ())
}

/// Whether this program starts where this machine's libraries are not. The sandbox's first program is this one, and
/// under another Linux there is no loader and no libc but that Linux's.
pub fn starts_anywhere() -> Result<(), String> {
    let build = format!("`cargo build --release --target {}-unknown-linux-musl`", std::env::consts::ARCH);
    // By the name it was started under: a program that is built on this library says this of itself.
    let this = std::env::current_exe().ok().and_then(|exe| Some(exe.file_name()?.to_string_lossy().into_owned()));
    // Without what a test's own program has after its name.
    let this = this.map_or("program".into(), |name| name.split('-').next().unwrap_or_default().to_string());
    match needs_loader(Path::new("/proc/self/exe")) {
        Some(false) => Ok(()),
        Some(true) => Err(format!(
            "this {this} is not statically linked, so it can't start where this machine's libraries are not; \
             install the released program, or build this one with {build}"
        )),
        None => Err(format!(
            "this {this} can't read its own file to see whether it is statically linked, as it must be to \
             start where this machine's libraries are not; install the released program, or build this one with {build}"
        )),
    }
}

/// A folder that holds another Linux than the host's: an unpacked distribution, or what `docker export` wrote. A
/// sandbox that is given one shows its programs, libraries and system files where it would show the host's. It is
/// only read, and never copied.
#[derive(Debug, Clone)]
pub struct Root(PathBuf);

/// What a sandbox with a root does not take from the root. The first few are a running system's and not a folder's,
/// `/work` and the home folder are the copy's, the files in `/etc` are written for the sandbox by its first program,
/// and the time zone is the host's, so that a clock in a sandbox says what the clock beside it says.
const OWN: [&str; 12] = [
    "/proc",
    "/dev",
    "/sys",
    "/run",
    "/tmp",
    "/work",
    "/home/user",
    "/etc/hosts",
    "/etc/passwd",
    "/etc/group",
    "/etc/resolv.conf",
    "/etc/localtime",
];

impl Root {
    /// The folder, once it is found to be the top of a Linux that this program can start in. What is wrong with it is
    /// said as the end of a sentence that begins with the folder as it was given.
    pub fn at(dir: &Path) -> Result<Root, String> {
        let root = Root(top(dir)?);
        starts_anywhere().map(|()| root)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Where a path of the sandbox lies out here, when the root holds something there.
    pub fn find(&self, path: &str) -> Option<PathBuf> {
        find(&self.0, path)
    }

    /// The root at `/`, read-only, around the places that are the sandbox's own and around the tools.
    fn show(&self, c: &mut Command, tools: &[PathBuf], work: &Path) {
        let own: Vec<PathBuf> =
            OWN.iter().map(PathBuf::from).chain(tools.iter().cloned()).chain([work.to_path_buf()]).collect();
        under(c, &self.0, Path::new("/"), &own);
        // The sandbox's first program writes there, also under a root that has no such folder.
        c.args(["--dir", "/etc"]);
    }
}

/// Shows what one folder of a root holds, at this place in the sandbox. A folder is bound read-only as it is, and a
/// link is made again as the link it is, so that it leads to where it says inside the sandbox and never to a file of
/// the host. Where something of the sandbox's own lies below a folder, that folder is made new and holds the root's
/// entries one by one, without the one that is the sandbox's: nothing can be mounted in a folder that is read-only.
/// A link or a file that is in the way of something of the sandbox's own is left out, and so is what is neither a
/// folder, a file nor a link.
fn under(c: &mut Command, folder: &Path, at: &Path, own: &[PathBuf]) {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(folder).into_iter().flatten().flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let (from, to) = (entry.path(), at.join(entry.file_name()));
        if own.contains(&to) {
            continue;
        }
        // `file_type` does not follow a link.
        let Ok(kind) = entry.file_type() else { continue };
        if own.iter().any(|path| path.starts_with(&to)) {
            c.arg("--dir").arg(&to);
            if kind.is_dir() {
                under(c, &from, &to, own);
            }
        } else if kind.is_symlink() {
            if let Ok(target) = fs::read_link(&from) {
                c.arg("--symlink").arg(target).arg(&to);
            }
        } else if kind.is_dir() || kind.is_file() {
            c.arg("--ro-bind").arg(&from).arg(&to);
        }
    }
}

/// Where a path of a sandbox lies in the folder that is shown as its root, when something is there. Links are followed
/// as they would be inside: one that begins with `/` leads to the top of the folder, and none leads out of it. So
/// `/bin/sh` is found whether it is a file, a link to `busybox`, or a file behind a `bin` that is a link to `usr/bin`.
pub fn find(root: &Path, path: &str) -> Option<PathBuf> {
    use std::path::Component;
    let mut left: Vec<std::ffi::OsString> = Path::new(path).components().rev().map(|c| c.as_os_str().into()).collect();
    let (mut at, mut links) = (PathBuf::new(), 0);
    while let Some(part) = left.pop() {
        match Path::new(&part).components().next() {
            Some(Component::Normal(_)) => {}
            Some(Component::ParentDir) => {
                at.pop();
                continue;
            }
            _ => continue,
        }
        let here = root.join(&at).join(&part);
        if !here.symlink_metadata().ok()?.file_type().is_symlink() {
            at.push(part);
            continue;
        }
        // A link that leads to itself in the end leads nowhere.
        links += 1;
        if links > 40 {
            return None;
        }
        let target = fs::read_link(&here).ok()?;
        if target.is_absolute() {
            at = PathBuf::new();
        }
        left.extend(target.components().rev().map(|c| c.as_os_str().into()));
    }
    Some(root.join(at))
}

/// The folder by its real path, when it is the top of a Linux: it holds `usr` or `bin`.
fn top(dir: &Path) -> Result<PathBuf, String> {
    let unpacked = "give the folder a Linux was unpacked into";
    let Ok(real) = fs::canonicalize(dir) else {
        return Err(format!("there is no such folder; {unpacked}"));
    };
    if !real.is_dir() {
        return Err(format!(
            "a file, and a root is a folder; unpack it into one first, as `mkdir root && tar -xf {} -C root` does",
            dir.display()
        ));
    }
    let holds = |folder: &Path, names: &[&str]| names.iter().any(|name| folder.join(name).symlink_metadata().is_ok());
    let a_linux = |folder: &Path| holds(folder, &["usr", "bin"]);
    if a_linux(&real) {
        return Ok(real);
    }
    if holds(&real, &["manifest.json", "index.json", "oci-layout"]) {
        return Err("it holds an image as `docker save` writes one, and a root is the files of a container; write \
                    those with `docker export $(docker create IMAGE) | tar -x -C DIR`"
            .to_string());
    }
    // Unpacked one folder too deep, as an archive with a folder at its top is.
    let mut inner: Vec<PathBuf> = fs::read_dir(&real).into_iter().flatten().flatten().map(|e| e.path()).collect();
    inner.sort();
    Err(match inner.iter().find(|folder| folder.is_dir() && a_linux(folder)) {
        Some(folder) => format!(
            "neither `usr` nor `bin` is in it, so it is not the top of a Linux; give {}, which holds them",
            dir.join(folder.file_name().unwrap_or_default()).display()
        ),
        None => format!("neither `usr` nor `bin` is in it, so it is not the top of a Linux; {unpacked}"),
    })
}

/// Whether the kernel needs a loader from the file system to start this program, which is what its header says: a
/// program that is linked statically names none, and so starts under any root. `None` when the file can't be read as
/// a 64-bit program with the least significant byte first, which is what both machines this runs on have.
fn needs_loader(program: &Path) -> Option<bool> {
    /// The kind of a part of the program that names its loader.
    const LOADER: [u8; 4] = 3u32.to_le_bytes();
    let file = File::open(program).ok()?;
    let mut head = [0u8; 64];
    file.read_exact_at(&mut head, 0).ok()?;
    if head[..6] != [0x7f, b'E', b'L', b'F', 2, 1] {
        return None;
    }
    // Where the list of its parts begins, how long each entry is, and how many there are.
    let begins = u64::from_le_bytes(head[32..40].try_into().ok()?);
    let (each, count) = (u16::from_le_bytes([head[54], head[55]]), u16::from_le_bytes([head[56], head[57]]));
    if each < 4 {
        return None;
    }
    let mut parts = vec![0u8; usize::from(each) * usize::from(count)];
    file.read_exact_at(&mut parts, begins).ok()?;
    Some(parts.chunks(usize::from(each)).any(|part| part[..4] == LOADER))
}

impl Place<'_> {
    /// Those of the host's settings that a sandbox is shown: none of these when it has a root, which has its own.
    pub(super) fn of_the_host<'f>(&self, files: &'f [&'f str]) -> &'f [&'f str] {
        if self.root.is_some() || self.system.is_some() { &[] } else { files }
    }
}

/// The host's programs and libraries, or a root's, and none of the host's settings or homes. No network unless asked
/// for.
pub(super) fn bwrap(place: &Place, network: bool) -> Command {
    // Whether there is one was looked at before anything was asked of a sandbox. Should there be none, the system's
    // name is tried, and what the system says about that is what the user is told.
    let mut c = Command::new(maker().map_or(Path::new("bwrap"), |maker| maker.program.as_path()));
    // bwrap stays in the sandbox as process 1, where /proc shows the environment it was started with.
    c.env_clear().env("PATH", std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin".into()));
    c.args([
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--cap-drop",
        "ALL",
    ]);
    match (place.system, place.root) {
        (Some(system), _) => {
            for layer in &system.layers {
                c.arg("--overlay-src").arg(layer);
            }
            c.arg("--overlay").arg(&system.top).arg(&system.work).arg("/");
            if system.as_root {
                c.args(["--uid", "0", "--gid", "0"]);
            }
        }
        (None, Some(root)) => root.show(&mut c, place.tools, place.work),
        (None, None) => {
            c.args(["--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/sbin", "/sbin"]);
            c.args(["--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64"]);
        }
    }
    c.args(["--proc", "/proc", "--dev", "/dev"]);
    // What says where libraries, programs and certificates are is the root's own under a root. The time zone is a
    // file that every libc reads alike, and stays the host's.
    for &f in place.of_the_host(&["/etc/ld.so.cache", "/etc/alternatives", "/etc/ssl"]).iter().chain(&["/etc/localtime"]) {
        c.args(["--ro-bind-try", f, f]);
    }
    if network {
        c.arg("--share-net");
        // The network is the host's, and with it where names are looked up.
        let settings = place.of_the_host(&["/etc/nsswitch.conf", "/etc/pki", "/etc/ca-certificates"]);
        for &f in ["/etc/resolv.conf", "/etc/hosts"].iter().chain(settings) {
            c.args(["--ro-bind-try", f, f]);
        }
    }
    c.args(["--tmpfs", "/tmp", "--dir", "/home/user"]);
    // The programs a project keeps for itself come first. A folder with a colon in its path can't be named in a list
    // that colons divide, and is left out.
    let work = place.work.to_string_lossy();
    let mut path: Vec<String> = match work.contains(':') {
        true => vec![],
        false => vec![format!("{work}/bin"), format!("{work}/.venv/bin"), format!("{work}/node_modules/.bin")],
    };
    for t in place.tools {
        c.arg("--ro-bind").arg(t).arg(t);
        let bin = if t.ends_with("bin") { t.clone() } else { t.join("bin") };
        path.push(bin.display().to_string());
        if t.ends_with(".rustup") {
            c.arg("--setenv").arg("RUSTUP_HOME").arg(t);
        }
    }
    // A root keeps programs in more folders than a host whose /bin and /sbin are its /usr/bin: Alpine's `apk` is in
    // /sbin. These six are what a container is given when its image names none.
    path.push(match place.root.is_some() || place.system.is_some() {
        true => "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".into(),
        false => "/usr/local/bin:/usr/bin:/bin".into(),
    });
    // Last, so that nothing of the copy's or the system's is hidden by it: where a copy finds `verdict`.
    path.push("/run/bin".into());
    let path = path.join(":");
    for (k, v) in [("PATH", path.as_str()), ("HOME", "/home/user"), ("LANG", "C.UTF-8"), ("TMPDIR", "/tmp")] {
        c.args(["--setenv", k, v]);
    }
    for (k, v) in place.env {
        // What an image or the caller says of where programs are stands, with the place behind it where a command
        // in a sandbox finds this program: an image that names its folders names none of the sandbox's own.
        match k == "PATH" && !v.split(':').any(|folder| folder == "/run/bin") {
            true => c.args(["--setenv", k, &format!("{v}:/run/bin")]),
            false => c.args(["--setenv", k, v]),
        };
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A folder of this test's own, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cardboard-root-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn words(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    /// The words between the first that says how the sandbox is shut off and the first that sets a variable, as one
    /// text with a line for each mount.
    fn mounts(c: &Command) -> String {
        let words = words(c);
        let from = words.iter().position(|w| w == "ALL").unwrap() + 1;
        let to = words.iter().position(|w| w == "--setenv").unwrap();
        words[from..to].join(" ").replace(" --", "\n--")
    }

    #[test]
    fn without_a_root_the_sandbox_is_made_as_it_was() {
        let tools = [PathBuf::from("/opt/tool")];
        let work = Path::new(super::super::places::WORK);
        let place = Place {
            layers: &[],
            tools: &tools,
            env: &[],
            root: None,
            system: None,
            work,
            start: None,
            home: &[],
            alone: false,
        };
        let want = "--ro-bind /usr /usr\n--symlink usr/bin /bin\n--symlink usr/sbin /sbin\n--symlink usr/lib /lib\n\
                    --symlink usr/lib64 /lib64\n--proc /proc\n--dev /dev\n--ro-bind-try /etc/ld.so.cache /etc/ld.so.cache\n\
                    --ro-bind-try /etc/alternatives /etc/alternatives\n--ro-bind-try /etc/ssl /etc/ssl\n\
                    --ro-bind-try /etc/localtime /etc/localtime\n--share-net\n--ro-bind-try /etc/resolv.conf /etc/resolv.conf\n\
                    --ro-bind-try /etc/hosts /etc/hosts\n--ro-bind-try /etc/nsswitch.conf /etc/nsswitch.conf\n\
                    --ro-bind-try /etc/pki /etc/pki\n--ro-bind-try /etc/ca-certificates /etc/ca-certificates\n\
                    --tmpfs /tmp\n--dir /home/user\n--ro-bind /opt/tool /opt/tool";
        assert_eq!(mounts(&bwrap(&place, true)), want);
        let path = "/work/bin:/work/.venv/bin:/work/node_modules/.bin:/opt/tool/bin:/usr/local/bin:/usr/bin:/bin:/run/bin";
        assert!(words(&bwrap(&place, false)).windows(2).any(|w| w[0] == "PATH" && w[1] == path));
        // With the folder at a path of its own, the programs a project keeps for itself are looked for there.
        let place = Place { work: Path::new("/home/me/app"), ..place };
        let path = "/home/me/app/bin:/home/me/app/.venv/bin:/home/me/app/node_modules/.bin:/opt/tool/bin:\
                    /usr/local/bin:/usr/bin:/bin:/run/bin";
        assert!(words(&bwrap(&place, false)).windows(2).any(|w| w[0] == "PATH" && w[1] == path));
        let place = Place { work: Path::new("/home/me/a:b"), ..place };
        let path = "/opt/tool/bin:/usr/local/bin:/usr/bin:/bin:/run/bin";
        assert!(words(&bwrap(&place, false)).windows(2).any(|w| w[0] == "PATH" && w[1] == path));
        // Where an image says of itself where its programs are, the place this program is found at comes last.
        let env = [("PATH".to_string(), "/usr/local/bin:/bin".to_string()), ("LANG".to_string(), "C".to_string())];
        let place = Place { env: &env, ..place };
        let last = |name: &str| {
            words(&bwrap(&place, false)).windows(3).rev().find(|w| w[0] == "--setenv" && w[1] == name).map(|w| w[2].clone())
        };
        assert_eq!((last("PATH").as_deref(), last("LANG").as_deref()), (Some("/usr/local/bin:/bin:/run/bin"), Some("C")));
    }

    #[test]
    fn a_root_is_shown_around_what_is_the_sandboxes_own() {
        let dir = scratch("shown");
        for folder in ["usr/bin", "etc/ssl", "home/user", "home/node", "opt/kept", "proc", "run/lock", "work", "var"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["etc/os-release", "etc/passwd", "etc/hosts", "etc/group", "etc/resolv.conf", ".dockerenv"] {
            fs::write(dir.join(file), "the root's\n").unwrap();
        }
        // Links as distributions have them: one beside its target, one from the top, and one that leads to nothing.
        symlink("usr/bin", dir.join("bin")).unwrap();
        symlink("/usr/share/zoneinfo/Etc/UTC", dir.join("etc/localtime")).unwrap();
        symlink("/proc/mounts", dir.join("etc/mtab")).unwrap();
        let root = Root(dir.clone());
        let tools = [PathBuf::from("/opt/tool")];
        let work = Path::new(super::super::places::WORK);
        let place = Place {
            layers: &[],
            tools: &tools,
            env: &[],
            root: Some(&root),
            system: None,
            work,
            start: None,
            home: &[],
            alone: false,
        };
        let d = dir.display();
        let want = format!(
            "--ro-bind {d}/.dockerenv /.dockerenv\n--symlink usr/bin /bin\n--dir /etc\n--symlink /proc/mounts /etc/mtab\n\
             --ro-bind {d}/etc/os-release /etc/os-release\n--ro-bind {d}/etc/ssl /etc/ssl\n--dir /home\n\
             --ro-bind {d}/home/node /home/node\n--dir /opt\n--ro-bind {d}/opt/kept /opt/kept\n--ro-bind {d}/usr /usr\n\
             --ro-bind {d}/var /var\n--dir /etc\n--proc /proc\n--dev /dev\n--ro-bind-try /etc/localtime /etc/localtime\n\
             --tmpfs /tmp\n--dir /home/user\n--ro-bind /opt/tool /opt/tool"
        );
        assert_eq!(mounts(&bwrap(&place, false)), want);
        // With the host's network come the two files that say where its names are looked up, and no other.
        let shared = mounts(&bwrap(&place, true));
        assert!(
            shared.contains(
                "/etc/localtime\n--share-net\n--ro-bind-try /etc/resolv.conf /etc/resolv.conf\n\
                 --ro-bind-try /etc/hosts /etc/hosts\n--tmpfs"
            ),
            "{shared}"
        );
        let path = "/work/bin:/work/.venv/bin:/work/node_modules/.bin:/opt/tool/bin:\
                    /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/run/bin";
        assert!(words(&bwrap(&place, false)).windows(2).any(|w| w[0] == "PATH" && w[1] == path));
        // A link of the root that lies in the way of a tool gives way to it.
        symlink("var", dir.join("srv")).unwrap();
        let tools = [PathBuf::from("/srv/tool")];
        let place = Place {
            layers: &[],
            tools: &tools,
            env: &[],
            root: Some(&root),
            system: None,
            work,
            start: None,
            home: &[],
            alone: false,
        };
        let shown = mounts(&bwrap(&place, false));
        assert!(shown.contains("\n--dir /srv\n--ro-bind") && !shown.contains("--symlink var"), "{shown}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_that_is_not_the_top_of_a_linux_is_refused_with_what_to_give() {
        let dir = scratch("top");
        let said = |path: &Path| top(path).unwrap_err();
        assert!(said(&dir.join("missing")).starts_with("there is no such folder; give the folder"));
        fs::write(dir.join("alpine.tar"), "").unwrap();
        let file = said(&dir.join("alpine.tar"));
        assert!(file.starts_with("a file, and a root is a folder") && file.contains("alpine.tar -C root"), "{file}");
        assert!(said(&dir).ends_with("not the top of a Linux; give the folder a Linux was unpacked into"));
        // One folder too deep, and an image where its files belong.
        fs::create_dir_all(dir.join("rootfs/bin")).unwrap();
        let deep = said(&dir);
        assert!(deep.ends_with(&format!("give {}, which holds them", dir.join("rootfs").display())), "{deep}");
        fs::write(dir.join("manifest.json"), "[]").unwrap();
        assert!(said(&dir).contains("`docker save`") && said(&dir).contains("docker export $(docker create IMAGE)"));
        // `bin` alone makes one, as a link too, and the folder is known by its real path from then on.
        symlink("rootfs", dir.join("link")).unwrap();
        assert_eq!(top(&dir.join("link")).unwrap(), dir.join("rootfs"));
        symlink("usr/bin", dir.join("bin")).unwrap();
        assert_eq!(top(&dir).unwrap(), dir);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_path_is_found_in_a_root_as_the_sandbox_would_find_it() {
        let dir = scratch("find");
        fs::create_dir_all(dir.join("usr/bin")).unwrap();
        fs::create_dir_all(dir.join("usr/lib")).unwrap();
        fs::write(dir.join("usr/bin/busybox"), "").unwrap();
        fs::write(dir.join("usr/lib/os-release"), "NAME=tiny\n").unwrap();
        fs::create_dir_all(dir.join("etc")).unwrap();
        symlink("usr/bin", dir.join("bin")).unwrap();
        symlink("/bin/busybox", dir.join("usr/bin/sh")).unwrap();
        symlink("../usr/lib/os-release", dir.join("etc/os-release")).unwrap();
        symlink("../../../../etc/passwd", dir.join("etc/out")).unwrap();
        symlink("loop", dir.join("loop")).unwrap();
        assert_eq!(find(&dir, "/bin/sh"), Some(dir.join("usr/bin/busybox")));
        assert_eq!(find(&dir, "/etc/os-release"), Some(dir.join("usr/lib/os-release")));
        assert_eq!(find(&dir, "/usr/bin/../lib/./os-release"), Some(dir.join("usr/lib/os-release")));
        assert_eq!(find(&dir, "/"), Some(dir.clone()));
        // Nothing there, a link in a circle, and a link that would leave the folder: it stays inside, where this
        // root has no such file.
        assert_eq!(find(&dir, "/bin/bash"), None);
        assert_eq!(find(&dir, "/loop"), None);
        assert_eq!(find(&dir, "/etc/out"), None);
        fs::write(dir.join("etc/passwd"), "").unwrap();
        assert_eq!(find(&dir, "/etc/out"), Some(dir.join("etc/passwd")));
        fs::remove_dir_all(dir).unwrap();
    }

    /// The tests are linked as the program is, so what the header of this test says is known beforehand.
    #[test]
    fn a_program_says_in_its_header_whether_it_needs_a_loader() {
        assert_eq!(needs_loader(Path::new("/proc/self/exe")), Some(!cfg!(target_feature = "crt-static")));
        let dir = scratch("loader");
        fs::write(dir.join("text"), "#!/bin/sh\necho not a program of that kind\n".repeat(4)).unwrap();
        assert_eq!(needs_loader(&dir.join("text")), None);
        assert_eq!(needs_loader(&dir.join("missing")), None);
        // Cut off before the list of its parts ends.
        let whole = fs::read("/proc/self/exe").unwrap();
        fs::write(dir.join("short"), &whole[..80]).unwrap();
        assert_eq!(needs_loader(&dir.join("short")), None);
        fs::remove_dir_all(dir).unwrap();
    }
}

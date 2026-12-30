//! The places in a box's system where the sandbox mounts something of its own.

use std::fs;
use std::path::Path;

/// The addresses of a sandbox's own names, as `/etc/hosts` has them.
pub fn hosts(name: &str) -> String {
    format!("127.0.0.1 localhost {name}\n::1 localhost ip6-localhost {name}\n")
}

/// Where a box shows the folder it works on, unless it is told to show it at the path the folder has out here.
pub const WORK: &str = "/work";

/// A box's system and what a running system has.
const SYSTEMS: [&str; 10] = ["/proc", "/dev", "/sys", "/run", "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64"];

/// The two folders of a box's own that a folder of the user's may be shown in, and not at or over.
const HOLDING: [&str; 2] = ["/home/user", "/tmp"];

/// Whether a folder can be shown in a box at this path, which is the one it has on this machine.
pub fn shown(at: &Path) -> Result<(), String> {
    use std::path::Component;
    let instead = "leave out --same-path, and the folder is shown at /work";
    let plain = at.is_absolute() && at.components().skip(1).all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return Err(format!("{} is not a path from the top with every folder by its name; {instead}", at.display()));
    }
    if let Some(own) = SYSTEMS.iter().chain(&HOLDING).find(|own| Path::new(own).starts_with(at)) {
        return Err(format!("a folder shown at {} would lie over {own}, which is a box's own; {instead}", at.display()));
    }
    if let Some(system) = SYSTEMS.iter().find(|system| at.starts_with(system)) {
        return Err(format!("{} lies in {system}, which is a box's own; {instead}", at.display()));
    }
    Ok(())
}

/// The folders a box mounts over or makes mounts in.
pub const FOLDERS: [&str; 10] =
    ["proc", "dev", "sys/devices/system/cpu", "sys/fs/cgroup", "tmp", "work", "home/user", "run/bin", "run/ask", "etc"];

/// This machine's processors, which some programs do not start without, and where they look for their own limits.
pub const PROCESSORS: &str = "/sys/devices/system/cpu";
pub const LIMITS: &str = "/sys/fs/cgroup";

/// The file that says which time zone it is: this machine's, but for root in a box's own system. A package that brings
/// the time zones puts its own file in that place, which can't be done where one is mounted.
pub const ZONE: &str = "/etc/localtime";

/// Where dnf reads settings, by a folder in which each file is one more: dnf 5's, and the aliases of the dnf before it.
pub const DNF: [(&str, &str); 2] = [
    ("etc/dnf/libdnf5.conf.d/cardboard.conf", "[main]\ntsflags=nocaps\n"),
    (
        "etc/dnf/aliases.d/cardboard.conf",
        "[aliases]\n\
         install = \\install --setopt=tsflags=nocaps\n\
         reinstall = \\reinstall --setopt=tsflags=nocaps\n\
         upgrade = \\upgrade --setopt=tsflags=nocaps\n\
         update = \\upgrade --setopt=tsflags=nocaps\n\
         downgrade = \\downgrade --setopt=tsflags=nocaps\n\
         distro-sync = \\distro-sync --setopt=tsflags=nocaps\n\
         swap = \\swap --setopt=tsflags=nocaps\n\
         localinstall = \\localinstall --setopt=tsflags=nocaps\n\
         module = \\module --setopt=tsflags=nocaps\n\
         group = \\group --setopt=tsflags=nocaps\n\
         groupinstall = \\groupinstall --setopt=tsflags=nocaps\n",
    ),
];

/// A list of users or of groups with a line for the one who runs a command, before all others: `user`, or a name with the
/// number in it where the list has a `user` already.
pub fn with_the_user(list: &str, id: u32, rest: &str) -> String {
    let taken = list.lines().any(|line| line.starts_with("user:") && line.split(':').nth(2) != Some(&id.to_string()));
    let name = if taken { format!("user-{id}") } else { "user".to_string() };
    format!("{name}:x:{id}:{rest}\n{list}")
}

/// The files a box lays its own over.
pub const FILES: [&str; 10] = [
    "run/inside",
    "run/bin/verdict",
    "run/bin/cardboard",
    "run/apt.conf",
    "run/authorities.pem",
    "etc/hosts",
    "etc/resolv.conf",
    "etc/localtime",
    DNF[0].0,
    DNF[1].0,
];

/// Gives the folder that a place lies in its owner's bits again, where a box took them off.
fn reachable(at: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let Some(folder) = at.parent() else { return Ok(()) };
    let opened = folder.symlink_metadata().and_then(|is| {
        let mode = is.permissions().mode() & 0o7777;
        if is.is_dir() { fs::set_permissions(folder, fs::Permissions::from_mode(mode | 0o700)) } else { Ok(()) }
    });
    opened.map_err(|e| format!("{}: {e}", folder.display()))
}

/// Makes a place under `top` what it has to be: every folder on the way a real folder, and the place itself a real
/// folder or a real file.
pub fn real(top: &Path, place: impl AsRef<Path>, folder: bool) -> Result<(), String> {
    use std::path::Component;
    let during = |at: &Path| {
        let at = at.display().to_string();
        move |e: std::io::Error| format!("{at}: {e}")
    };
    let place = place.as_ref();
    let mut parts = vec![];
    for part in place.components() {
        match part {
            Component::Normal(name) => parts.push(name),
            Component::RootDir => {}
            _ => return Err(format!("{} is not a place in a box", place.display())),
        }
    }
    let mut at = top.to_path_buf();
    for (n, part) in parts.iter().enumerate() {
        at.push(part);
        if at.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
            reachable(&at)?;
        }
        let is = at.symlink_metadata().ok().map(|is| is.file_type());
        let want_folder = folder || n + 1 < parts.len();
        match (is, want_folder) {
            (Some(kind), true) if kind.is_dir() => {}
            (Some(kind), false) if kind.is_file() => {}
            (found, _) => {
                match found {
                    Some(kind) if kind.is_dir() => crate::store::remove(&at),
                    Some(_) => fs::remove_file(&at).map_err(during(&at))?,
                    None => {}
                }
                let deleted = want_folder && found.is_some_and(|kind| std::os::unix::fs::FileTypeExt::is_char_device(&kind));
                let make = || if want_folder { fs::create_dir(&at) } else { fs::write(&at, "") };
                let made = match make() {
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        reachable(&at)?;
                        make()
                    }
                    made => made,
                };
                made.map_err(during(&at))?;
                if deleted {
                    crate::together::starts_anew(&at).map_err(during(&at))?;
                }
            }
        }
    }
    Ok(())
}

/// What lies at a path under a folder, where it is reached through real folders alone: no link on the way.
pub fn plainly(under: &Path, place: impl AsRef<Path>) -> Option<fs::Metadata> {
    let mut at = under.to_path_buf();
    let mut found = None;
    for part in place.as_ref().components().filter(|part| !matches!(part, std::path::Component::RootDir)) {
        if found.is_some_and(|is: fs::Metadata| !is.is_dir()) {
            return None;
        }
        at.push(part);
        found = Some(at.symlink_metadata().ok()?);
    }
    found
}

/// Whether a path under a folder is a file that is reached through real folders alone: no link on the way, and none
/// at the end.
pub fn plain_file(under: &Path, place: &str) -> bool {
    plainly(under, place).is_some_and(|is| is.is_file())
}

/// Whether what lies at a place in a box's top is an empty file, as the sandbox leaves one where it lays its own over.
pub fn left_empty(top: &Path, place: impl AsRef<Path>) -> bool {
    plainly(top, place).is_some_and(|is| is.is_file() && is.len() == 0)
}

/// Whether root in a box has said which time zone it is, or that there is none: nothing is mounted over that.
pub fn has_a_zone_of_its_own(top: &Path) -> bool {
    plainly(top, ZONE).is_some() && !left_empty(top, ZONE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn whoever_runs_a_command_is_in_the_list_of_users_once_under_a_name_of_their_own() {
        let list = "root:x:0:0:root:/root:/bin/bash\n";
        let rest = "1001::/home/user:/bin/sh";
        assert_eq!(with_the_user(list, 1001, rest), format!("user:x:1001:1001::/home/user:/bin/sh\n{list}"));
        let has = format!("{list}user:x:1000:1000::/home/user:/bin/bash\n");
        assert_eq!(with_the_user(&has, 1001, rest), format!("user-1001:x:1001:1001::/home/user:/bin/sh\n{has}"));
        assert_eq!(with_the_user(&has, 1000, rest), format!("user:x:1000:1001::/home/user:/bin/sh\n{has}"));
    }

    #[test]
    fn a_place_is_made_real_whatever_was_in_the_way() {
        let top = std::env::temp_dir().join(format!("cardboard-places-{}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        let outside = top.join("outside");
        fs::create_dir_all(top.join("box/home")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let top_of_box = top.join("box");
        symlink(&outside, top_of_box.join("tmp")).unwrap();
        symlink(&outside, top_of_box.join("home/user")).unwrap();
        symlink(outside.join("hosts"), top_of_box.join("etc")).unwrap();
        fs::write(top_of_box.join("run"), "a file").unwrap();
        fs::create_dir_all(top_of_box.join("dev/inside")).unwrap();
        for folder in FOLDERS {
            real(&top_of_box, folder, true).unwrap();
        }
        for file in FILES {
            real(&top_of_box, file, false).unwrap();
        }
        real(&top_of_box, "dev/inside", false).unwrap();
        for folder in FOLDERS {
            assert!(top_of_box.join(folder).symlink_metadata().unwrap().is_dir(), "{folder}");
        }
        for file in FILES {
            let is = top_of_box.join(file).symlink_metadata().unwrap();
            assert!(is.is_file() && is.len() == 0, "{file}");
        }
        assert!(top_of_box.join("dev/inside").symlink_metadata().unwrap().is_file());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert!(real(&top_of_box, "../outside/x", true).is_err());
        real(&top_of_box, Path::new("/srv/code/app"), true).unwrap();
        assert!(top_of_box.join("srv/code/app").is_dir());
        for mode in [0o600, 0o500, 0o000] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(top_of_box.join("srv/code"), fs::Permissions::from_mode(mode)).unwrap();
            real(&top_of_box, Path::new("/srv/code/app"), true).unwrap();
            real(&top_of_box, Path::new(&format!("/srv/code/by-{mode:o}")), true).unwrap();
        }
        fs::write(outside.join("empty"), "").unwrap();
        symlink(&outside, top_of_box.join("etc/away")).unwrap();
        assert!(top_of_box.join("etc/away/empty").is_file() && !left_empty(&top_of_box, "etc/away/empty"));
        assert!(plainly(&top_of_box, "etc/away").is_some_and(|is| is.is_symlink()) && left_empty(&top_of_box, "/etc/hosts"));
        assert!(!has_a_zone_of_its_own(&top_of_box));
        fs::remove_file(top_of_box.join("etc/localtime")).unwrap();
        assert!(!has_a_zone_of_its_own(&top_of_box));
        symlink("/usr/share/zoneinfo/Europe/Berlin", top_of_box.join("etc/localtime")).unwrap();
        assert!(has_a_zone_of_its_own(&top_of_box));
        fs::write(top_of_box.join("etc/hosts"), "x").unwrap();
        assert!(plain_file(&top_of_box, "/etc/hosts") && !plain_file(&top_of_box, "/etc/none"));
        symlink(top_of_box.join("etc"), top_of_box.join("linked")).unwrap();
        symlink(top_of_box.join("etc/hosts"), top_of_box.join("etc/link")).unwrap();
        assert!(
            !plain_file(&top_of_box, "/linked/hosts")
                && !plain_file(&top_of_box, "/etc/link")
                && !plain_file(&top_of_box, "/etc")
        );
        fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_folder_is_shown_at_its_own_path_unless_that_is_a_place_of_the_boxes_own() {
        for at in ["/home/me/code/app", "/srv/app", "/work", "/tmp/app", "/home/user/code", "/var/lib/app", "/mnt/c/app"] {
            assert_eq!(shown(Path::new(at)), Ok(()), "{at}");
        }
        for (at, why) in [
            ("/", "would lie over /proc"),
            ("/home", "would lie over /home/user"),
            ("/home/user", "would lie over /home/user"),
            ("/tmp", "would lie over /tmp"),
            ("/usr", "would lie over /usr"),
            ("/usr/src/app", "lies in /usr"),
            ("/etc/app", "lies in /etc"),
            ("/run/user/1000/app", "lies in /run"),
            ("code/app", "is not a path from the top"),
            ("/home/me/../app", "is not a path from the top"),
        ] {
            let said = shown(Path::new(at)).unwrap_err();
            assert!(said.contains(why) && said.ends_with("the folder is shown at /work"), "{at}: {said}");
        }
        assert_eq!(shown(Path::new("/usrlocal/app")), Ok(()));
    }
}

//! The places in a box's system where the sandbox mounts something of its own. An image comes from somewhere else, and
//! so does what a box's root wrote: either may hold a link at one of these places, and a mount that follows a link
//! lands where the link leads. So before every command each of these places is made a real folder or a real file in
//! the box's own top, which lies over every layer: whatever a layer has there, the sandbox finds what was put here.
//!
//! bubblewrap before 0.12.0 is reported to follow such links out of the root it is given (see
//! the note on boundaries that `docs/design.md` names). This does not depend on which bubblewrap is used.

use std::fs;
use std::path::Path;

/// Where a box shows the folder it works on, unless it is told to show it at the path the folder has out here.
pub const WORK: &str = "/work";

/// A box's system and what a running system has. A folder of the user's is shown at none of them, in none of them
/// and over none of them.
const SYSTEMS: [&str; 10] = ["/proc", "/dev", "/sys", "/run", "/etc", "/usr", "/bin", "/sbin", "/lib", "/lib64"];

/// The two folders of a box's own that a folder of the user's may be shown in, and not at or over.
const HOLDING: [&str; 2] = ["/home/user", "/tmp"];

/// Whether a folder can be shown in a box at this path, which is the one it has on this machine. What is wrong with
/// it is said as the end of a sentence that begins with the option.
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
pub const FOLDERS: [&str; 8] = ["proc", "dev", "tmp", "work", "home/user", "run/bin", "run/ask", "etc"];

/// The files a box lays its own over. Each is made empty: what the command sees there is what is laid over it.
pub const FILES: [&str; 8] = [
    "run/inside",
    "run/bin/verdict",
    "run/bin/cardboard",
    "run/apt.conf",
    "run/authorities.pem",
    "etc/hosts",
    "etc/resolv.conf",
    "etc/localtime",
];

/// Makes a place under `top` what it has to be: every folder on the way a real folder, and the place itself a real
/// folder or a real file. What is in the way, a link or a thing of the other kind, is taken away first.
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
                match want_folder {
                    true => fs::create_dir(&at).map_err(during(&at))?,
                    false => fs::write(&at, "").map_err(during(&at))?,
                }
            }
        }
    }
    Ok(())
}

/// Whether a path under a folder is a file that is reached through real folders alone: no link on the way, and none
/// at the end.
pub fn plain_file(under: &Path, place: &str) -> bool {
    let parts: Vec<&str> = place.split('/').filter(|part| !part.is_empty()).collect();
    let mut at = under.to_path_buf();
    for (n, part) in parts.iter().enumerate() {
        at.push(part);
        let Ok(is) = at.symlink_metadata() else { return false };
        if (n + 1 < parts.len() && !is.is_dir()) || (n + 1 == parts.len() && !is.is_file()) {
            return false;
        }
    }
    !parts.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_place_is_made_real_whatever_was_in_the_way() {
        let top = std::env::temp_dir().join(format!("cardboard-places-{}", std::process::id()));
        let _ = fs::remove_dir_all(&top);
        let outside = top.join("outside");
        fs::create_dir_all(top.join("box/home")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let top_of_box = top.join("box");
        // Links where folders and files are wanted, a file where a folder is wanted, a folder where a file is.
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
        // Nothing was made where the links led.
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert!(real(&top_of_box, "../outside/x", true).is_err());
        // A place that is given as a path from the top is the same place.
        real(&top_of_box, Path::new("/srv/code/app"), true).unwrap();
        assert!(top_of_box.join("srv/code/app").is_dir());
        // A file behind real folders is plain. One behind a link, or one that is a link, is not.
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
        // A name that only begins as one of the box's own is another folder.
        assert_eq!(shown(Path::new("/usrlocal/app")), Ok(()));
    }
}

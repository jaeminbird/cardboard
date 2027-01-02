//! Putting a box up: on an image, on a folder, on a copy of one, and with an agent in it.

use super::*;
use std::collections::BTreeSet;

/// Copies what a folder holds into another that is there: files with their modes and the times they were written,
/// links as the links they are, folders, and pipes. Where something vanished meanwhile, the folder is gone over again for what
/// came in its place, as git writes a pack before it removes what is in it.
pub(super) fn copied(from: &Path, to: &Path) -> Result<(), String> {
    copied_but(from, to, &BTreeSet::new())
}

/// The same without what lies at these paths. What moved from a folder that was not read yet into one that was is seen in
/// neither, and nothing vanished: so the folder is gone over again as well where one of its folders was changed since it was read.
fn copied_but(from: &Path, to: &Path, but: &BTreeSet<PathBuf>) -> Result<(), String> {
    const TIMES: usize = 20;
    let mut was_whole = false;
    for _ in 0..TIMES {
        let mut read = vec![];
        let all_there = copied_of(from, from, to, but, &mut read)?;
        if all_there && read.iter().all(|(folder, was)| was.is_some() && *was == last_changed(folder)) {
            return Ok(());
        }
        was_whole |= all_there;
        std::thread::sleep(TICK);
    }
    let from = crate::record::safe(&from.display().to_string());
    match was_whole {
        true => {
            eprintln!("{from} changed all the while it was copied, so what moved in it meanwhile may be missing in the copy")
        }
        false => {
            return Err(format!("{from} keeps changing while it is copied; ask again once whatever changes it is done"));
        }
    }
    Ok(())
}

/// Changes of a folder that are less than this apart may have one time.
const TICK: std::time::Duration = std::time::Duration::from_millis(20);

/// When a folder was last changed, by the time that no program sets, where that is so long ago that another change now would have
/// another time.
fn last_changed(folder: &Path) -> Option<std::time::SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let is = folder.symlink_metadata().ok()?;
    let since = std::time::Duration::new(is.ctime().try_into().ok()?, is.ctime_nsec().try_into().ok()?);
    let changed = std::time::UNIX_EPOCH + since;
    changed.elapsed().map_or(true, |ago| ago > TICK).then_some(changed)
}

/// Goes over a folder at or below `top`, which is the one that is named where something in it can't be read, and copies
/// what is not copied yet. Says whether everything that it saw was still there when its turn came.
fn copied_of(
    top: &Path,
    from: &Path,
    to: &Path,
    but: &BTreeSet<PathBuf>,
    read: &mut Vec<(PathBuf, Option<std::time::SystemTime>)>,
) -> Result<bool, String> {
    use std::io::ErrorKind::{AlreadyExists, NotFound, PermissionDenied};
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt};
    read.push((from.to_path_buf(), last_changed(from)));
    let entries = match fs::read_dir(from) {
        Err(e) if e.kind() == NotFound && from != top => return Ok(false),
        entries => entries.map_err(|e| match e.kind() {
            PermissionDenied => crate::changed::open_it(top, from),
            _ => format!("{}: {e}", from.display()),
        })?,
    };
    let mut all_there = true;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let (was, at) = (entry.path(), to.join(entry.file_name()));
        if was.strip_prefix(top).is_ok_and(|path| but.contains(path)) {
            continue;
        }
        let said = |e: std::io::Error| match e.kind() {
            PermissionDenied => crate::changed::open_it(top, &was),
            _ => format!("{}: {e}", was.display()),
        };
        let is = match was.symlink_metadata() {
            Err(e) if e.kind() == NotFound => {
                all_there = false;
                continue;
            }
            is => is.map_err(said)?,
        };
        if !is.is_dir() && at.symlink_metadata().is_ok() {
            continue;
        }
        let written = fs::FileTimes::new().set_modified(is.modified().map_err(said)?);
        let mode = fs::Permissions::from_mode(is.permissions().mode() & 0o7777);
        match is.file_type() {
            kind if kind.is_dir() => {
                match fs::create_dir(&at) {
                    Err(e) if e.kind() == AlreadyExists => {
                        fs::set_permissions(&at, fs::Permissions::from_mode(0o700)).map_err(said)?;
                    }
                    made => made.map_err(said)?,
                }
                all_there &= copied_of(top, &was, &at, but, read)?;
                fs::set_permissions(&at, mode).map_err(said)?;
                fs::File::open(&at).and_then(|folder| folder.set_times(written)).map_err(said)?;
            }
            kind if kind.is_symlink() => match fs::read_link(&was) {
                Err(e) if e.kind() == NotFound => all_there = false,
                leads => std::os::unix::fs::symlink(leads.map_err(said)?, &at).map_err(said)?,
            },
            kind if kind.is_file() => {
                let how = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
                let mut read = match fs::OpenOptions::new().read(true).custom_flags(how).open(&was) {
                    Err(e) if e.kind() == NotFound => {
                        all_there = false;
                        continue;
                    }
                    read => read.map_err(said)?,
                };
                if !read.metadata().map_err(said)?.is_file() {
                    return Err(format!("{} was a file and is none any more; ask again", was.display()));
                }
                let mut made = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&at).map_err(said)?;
                std::io::copy(&mut read, &mut made).map_err(said)?;
                made.set_times(written).map_err(said)?;
                fs::set_permissions(&at, mode).map_err(said)?;
            }
            kind if kind.is_fifo() => {
                let name = std::ffi::CString::new(at.as_os_str().as_encoded_bytes())
                    .map_err(|e| format!("{}: {e}", at.display()))?;
                // SAFETY: a string that ends in a zero.
                if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
                    return Err(said(std::io::Error::last_os_error()));
                }
                fs::set_permissions(&at, mode).map_err(said)?;
            }
            _ => {}
        }
    }
    Ok(all_there)
}

/// Whether something was not done because this machine lacks what it takes.
static LACKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn lacked() -> bool {
    LACKING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Notes that this machine lacks something, which is said.
pub(super) fn lacking(why: String) -> String {
    LACKING.store(true, std::sync::atomic::Ordering::Relaxed);
    why
}

/// What is said where no box can be held by namespaces: why, and the other way where this machine has it.
pub(super) fn by_landlock(why: String) -> String {
    lacking(match sandbox::landlock::there() {
        Ok(_) => format!(
            "{why}. This machine can hold a box by Landlock: create it with `--boundary landlock`. `cardboard doctor` \
             says what such a box lacks, and what this machine does"
        ),
        Err(_) => format!("{why}. `cardboard doctor` says what this machine lacks, and what to do about it"),
    })
}

/// Whether a sandbox starts here, with its files over others in this store if they are to be, tried once and then known by what it
/// depends on.
fn starts_here(over_others: bool) -> Result<(), String> {
    let store = store::home()?;
    let maker = sandbox::maker()?;
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let on = std::os::unix::fs::MetadataExt::dev(&fs::metadata(&store).map_err(|e| format!("{}: {e}", store.display()))?);
    let known = crate::kept::cache().ok().map(|cache| {
        cache
            .join(format!("starts-{}", crate::kept::hash((&maker.program, &maker.version, kernel, &store, on, over_others))))
    });
    if known.as_ref().is_some_and(|known| known.exists()) {
        return Ok(());
    }
    let tried = store.join(format!(".starts-{}", std::process::id()));
    let starts = sandbox::probe(over_others.then_some(&tried));
    store::remove(&tried);
    if let Err(why) = starts {
        let itself_over = on_an_overlay(&store);
        return Err(match itself_over && sandbox::probe(None).is_ok() {
            true => format!(
                "cardboard keeps its boxes in {}, which lies on the file system of a container, and no box can lie over that: \
                 set XDG_DATA_HOME to a folder on a volume",
                store.display()
            ),
            false => by_landlock(format!("no sandbox starts here: {}", why.trim_end_matches('.'))),
        });
    }
    if let Some(known) = known {
        let _ = known.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&known, ""));
    }
    Ok(())
}

/// The store that is used here, where no box can lie over other files in it though a sandbox starts.
pub fn store_that_holds_no_box() -> Option<PathBuf> {
    let store = store::home().ok()?;
    (starts_here(true).is_err() && on_an_overlay(&store)).then_some(store)
}

/// Whether a folder lies on an overlay.
fn on_an_overlay(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(folder) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else { return false };
    // SAFETY: a string that ends in a zero, and room for the answer, which is read only when it was given.
    unsafe {
        let mut is = std::mem::zeroed::<libc::statfs>();
        libc::statfs(folder.as_ptr(), &raw mut is) == 0 && is.f_type as u64 == 0x794c_7630
    }
}

/// What was asked of a box, where nothing speaks against creating it.
pub struct Asked {
    /// Landlock alone is to hold it.
    alone: bool,
    /// The folder it works on, by its real path.
    of: Option<PathBuf>,
    /// Where that is shown, when that is not `/work`.
    shown: Option<PathBuf>,
}

/// The boundary that is meant where the strongest is asked for: a kernel of the box's own where this machine can give it one,
/// for which what that takes is fetched, and namespaces where not, which is said. Any other is what it is.
pub fn strongest<'a>(name: &str, boundary: Option<&'a str>, enters: &[String]) -> Option<&'a str> {
    if boundary != Some(STRONGEST) {
        return boundary;
    }
    let can = match not_for_a_vm(name, enters.iter().map(String::as_str)) {
        Ok(()) => sandbox::vm::was_tried()
            .and_then(|()| sandbox::starts_anywhere())
            .and_then(|()| sandbox::vm::there_or_fetched(&|line| eprintln!("{name}: {line}")).map(|_| ())),
        Err(_) => {
            Err("a box with one of its own has no --network yet, in place of which --allow '*' opens every host".into())
        }
    };
    let Err(why) = can else { return Some(VM) };
    eprintln!("{name} shares this machine's kernel: {why}. With `--boundary namespaces` that is meant, and not said");
    Some(NAMESPACES)
}

/// Whether a box that is entered with these options can have a kernel of its own here, and why not.
pub(super) fn can_have_a_machine(name: &str, enters: &[String]) -> Result<(), String> {
    not_for_a_vm(name, enters.iter().map(String::as_str))?;
    sandbox::starts_anywhere()?;
    sandbox::vm::there().map_err(|why| lacking(format!("--boundary vm: {why}"))).map(|_| ())
}

/// Holds what is asked of a box against what can be done, before anything is fetched, installed or made for it.
pub fn askable(
    name: &str,
    image: Option<&str>,
    of: Option<&Path>,
    (same_path, frozen): (bool, bool),
    boundary: Option<&str>,
    (enters, caches): (&[String], &[Shows]),
) -> Result<Asked, String> {
    let dir = at(name)?;
    if dir.join("box.json").exists() {
        return Err(format!("there is a box called {name} already; `cardboard rm {name}` removes it"));
    }
    let alone = match boundary {
        None | Some(NAMESPACES | VM) => false,
        Some(LANDLOCK) => true,
        Some(other) => {
            return Err(format!(
                "--boundary {other}: a box is held by `namespaces`, by `landlock` or by a `vm`, or by the `strongest`"
            ));
        }
    };
    if alone {
        let cant = match (image.is_some(), same_path, frozen) {
            (true, _, _) => Some("--image: an image is a system of the box's own at /, which takes namespaces to show"),
            (_, true, _) => Some("--same-path: such a box works on a copy of the folder, which lies where the box is kept"),
            _ if !caches.is_empty() => Some("--cache: nothing is mounted in such a box"),
            (_, _, true) => Some("--frozen: such a box is always on a copy of the folder as it is now"),
            _ => None,
        };
        if let Some(cant) = cant {
            return Err(format!("--boundary landlock does not go with {cant}"));
        }
        not_for_a_box_alone(name, enters)?;
        sandbox::landlock::there().map_err(lacking)?;
    } else {
        sandbox::check().map_err(by_landlock)?;
        starts_here(image.is_some() || of.is_some() || !caches.is_empty())?;
        if boundary == Some(VM) {
            can_have_a_machine(name, enters)?;
        }
    }
    let of = match of {
        Some(folder) => {
            let real = fs::canonicalize(folder).map_err(|e| format!("--dir {}: {e}", folder.display()))?;
            if !real.is_dir() {
                return Err(format!("--dir {}: a box's work is a folder", folder.display()));
            }
            Some(real)
        }
        None => None,
    };
    let shown = match (same_path, &of) {
        (false, _) => None,
        (true, Some(folder)) => {
            sandbox::places::shown(folder).map_err(|why| format!("--same-path: {why}"))?;
            Some(folder.clone())
        }
        (true, None) => {
            return Err("--same-path shows a folder at the path it has on this machine: name the folder with --dir".into());
        }
    };
    beside_each_other(caches, shown.as_deref())?;
    let to_hide = hides(enters);
    match of.as_ref().filter(|_| !to_hide.is_empty()) {
        Some(folder) => can_hide(folder, &to_hide, None, frozen || alone)?,
        None if !to_hide.is_empty() => return Err(nothing_to_hide()),
        None => {}
    }
    let store = store::home()?;
    let store = fs::canonicalize(&store).unwrap_or(store);
    match &of {
        _ if !frozen => {}
        None => return Err("--frozen is a copy of the folder as it is now: name the folder with --dir".into()),
        Some(folder) if store.starts_with(folder) => {
            return Err(format!(
                "--frozen: {} holds cardboard's own store, so a copy of it would hold itself; name a folder beside it or \
                 in it",
                folder.display()
            ));
        }
        Some(_) => {}
    }
    Ok(Asked { alone, of, shown })
}

/// The image a box is to stand on, and the key it is to be signed by.
pub struct On<'a> {
    pub image: &'a str,
    pub signed_by: Option<&'a crate::signed::Key>,
}

/// Creates a box.
pub fn create(
    name: &str,
    on: Option<On>,
    of: Option<&Path>,
    (same_path, frozen): (bool, bool),
    boundary: Option<&str>,
    (enters, caches): (&[String], &[Shows]),
) -> Result<(), String> {
    let (image, signed_by) = on.map_or((None, None), |on| (Some(on.image), on.signed_by));
    let Asked { alone, of, shown } = askable(name, image, of, (same_path, frozen), boundary, (enters, caches))?;
    let (dir, _claimed) = (at(name)?, claimed(name)?);
    let begun = changes::moment()?;
    let gave = of.as_deref().map(crate::changed::stands).unwrap_or_default();
    let image = match image {
        Some(named) if image::layers(named).is_ok() => Some(named.to_string()),
        Some(named) => {
            let reference = crate::fetch::Reference::read(named)
                .map_err(|e| format!("no image called {named} is here, and it can't be fetched: {e}"))?;
            let name = if store::named("an image", named).is_ok() { named.to_string() } else { reference.short() };
            match image::layers(&name).and_then(|_| image::found(&name)) {
                Err(_) => {
                    eprintln!("fetching {named}");
                    image::pull(&name, &reference, named, signed_by)?;
                }
                Ok(here) if crate::fetch::Reference::read(&here.from).is_ok_and(|from| from == reference) => {}
                Ok(here) => {
                    return Err(format!(
                        "the image {name} that is here is from {} and not from {named}: `cardboard image pull {named} --as \
                         NAME` fetches that one under a name of its own, for `--image NAME`",
                        here.from
                    ));
                }
            }
            Some(name)
        }
        None => None,
    };
    let _standing = image::standing()?;
    if let Some(image) = &image {
        let image = image::found(image)?;
        signed_by.map_or(Ok(()), |key| crate::signed::held_against(&image, key))?;
    }
    let frozen = match (frozen, &of) {
        (false, _) | (_, None) => None,
        (true, Some(folder)) => {
            let id = crate::kept::hash((name, "frozen", store::now(), std::process::id()));
            let (new, making) = being_made(&id)?;
            let into = new.join("work");
            fs::create_dir_all(&into).map_err(|e| format!("{}: {e}", into.display()))?;
            if let Err(why) = copied(folder, &into) {
                store::remove(&new);
                return Err(format!("--frozen: {} could not be copied: {why}", folder.display()));
            }
            Some((id, new, making))
        }
    };
    let _known = layers_held(false)?;
    let frozen = match frozen {
        Some((id, new, _making)) => {
            let kept = layer(&id)?;
            if let Err(e) = fs::rename(&new, &kept) {
                store::remove(&new);
                return Err(format!("{}: {e}", kept.display()));
            }
            Some(id)
        }
        None => None,
    };
    store::remove(&dir);
    for part in ["files", "work", "home", "system/top", "system/work"] {
        fs::create_dir_all(dir.join(part)).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let shown = match alone {
        false => shown,
        true => {
            let work = dir.join("files");
            if let Some(folder) = &of {
                let store = store::home()?;
                if fs::canonicalize(&store).unwrap_or(store).starts_with(folder) {
                    store::remove(&dir);
                    return Err(format!(
                        "--boundary landlock: {} holds cardboard's own store, so a copy of it would hold itself; name a \
                         folder beside it or in it",
                        folder.display()
                    ));
                }
                if let Err(why) = copied_but(folder, &work, &with_what_they_lead_to(folder, &hides(enters))) {
                    store::remove(&dir);
                    return Err(format!("--boundary landlock: {} could not be copied: {why}", folder.display()));
                }
            }
            let kept = crate::changed::began(&work).and_then(|began| crate::changed::keep(&began, &dir.join(BEGAN)));
            if let Err(why) = kept {
                store::remove(&dir);
                return Err(why);
            }
            Some(work)
        }
    };
    let boundary = boundary.filter(|kind| [LANDLOCK, VM].contains(kind)).map(String::from);
    let (enters, caches, now) = (enters.to_vec(), caches.to_vec(), store::now());
    let made = Made { image, of, shown, frozen, boundary, enters, caches, made: now, marks: vec![], at: None, given_up: 0 };
    if let Err(why) = not_over_the_start(&made.caches, made.start().as_deref()) {
        store::remove(&dir);
        return Err(why);
    }
    changes::Agreed { first: begun, since: begun, gave, left: Default::default() }.keep(&dir)?;
    save(&dir, &made)?;
    keep(&dir, name, "made", as_created(&made));
    if let Some(folder) = &made.of {
        let to_hide = hides(&made.enters);
        remembers(&dir, &made, &with_what_they_lead_to(folder, &to_hide))?;
        says_of_the_hidden(name, folder, &to_hide);
    }
    Ok(())
}

/// What a record says of a box that was created: what it stands on.
pub(super) fn as_created(made: &Made) -> serde_json::Value {
    let path = |path: &Option<PathBuf>| path.as_ref().map(|path| path.display().to_string());
    let enters = (!made.enters.is_empty()).then_some(&made.enters);
    json!({"image": made.image, "of": path(&made.of), "shown": path(&made.shown), "frozen": made.frozen.is_some().then_some(true),
        "boundary": made.boundary, "enters": enters, "caches": of_caches(made)})
}

/// The caches a box shows, by name.
pub(super) fn of_caches(made: &Made) -> Option<Vec<&str>> {
    (!made.caches.is_empty()).then(|| made.caches.iter().map(|shows| shows.cache.as_str()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_copied_whole_while_what_it_holds_is_moved_into_another_place() {
        let base = std::env::temp_dir().join(format!("cardboard-copied-{}", std::process::id()));
        const FILES: usize = 1500;
        for round in 0..12 {
            let _ = fs::remove_dir_all(&base);
            let (from, to, packed) = (base.join("from"), base.join("to"), format!("packed-{round}"));
            let mut both = [from.join(&packed), from.join("loose")];
            both.rotate_left(round % 2);
            both.iter().chain([&to]).for_each(|folder| fs::create_dir_all(folder).unwrap());
            (0..FILES).for_each(|n| fs::write(from.join(format!("loose/{n}")), n.to_string()).unwrap());
            std::thread::scope(|both| {
                both.spawn(|| {
                    for n in 0..FILES {
                        fs::write(from.join(&packed).join(n.to_string()), n.to_string()).unwrap();
                        fs::remove_file(from.join(format!("loose/{n}"))).unwrap();
                    }
                });
                while !from.join(&packed).join("50").exists() {
                    std::thread::yield_now();
                }
                copied(&from, &to).unwrap();
            });
            for n in 0..FILES {
                let has = [packed.as_str(), "loose"].iter().any(|place| to.join(place).join(n.to_string()).exists());
                assert!(has, "round {round}: {n} is in neither place");
            }
        }
        assert!(copied(&base.join("none"), &base.join("to")).is_err());
        fs::remove_dir_all(&base).unwrap();
    }
}

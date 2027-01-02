//! Marks, forks and going back: what a box wrote sealed as a layer, or copied whole for a box held by Landlock.

use super::*;

/// Takes out of a system's top what the sandbox put there for itself: the empty files it lays its own over, and the
/// folders it mounts in or starts commands in, the one the work is shown at among them, where nothing else is in
/// them.
pub(super) fn without_the_sandboxes_own(top: &Path, made: &Made) -> Result<(), String> {
    use crate::sandbox::places;
    use std::os::unix::fs::PermissionsExt;
    let open = made.image.as_deref().map(image::open_in_a_box).transpose()?.unwrap_or_default();
    let mut below = stood_on(made)?.system;
    below.reverse();
    let below = crate::changed::Stack::of(&below);
    let lists = sandbox::secret::LISTS.iter().map(|list| list.trim_start_matches('/'));
    for file in places::FILES.iter().copied().chain(lists) {
        if places::left_empty(top, file) {
            let _ = fs::remove_file(top.join(file));
        }
    }
    let (work, start) = (made.work(), made.start());
    let own = [Some(work), start.as_deref()].into_iter().flatten().map(|folder| folder.strip_prefix("/").unwrap_or(folder));
    let of_lists = sandbox::secret::LISTS.iter().filter_map(|list| Path::new(list.trim_start_matches('/')).parent());
    let of_files = places::FILES.iter().filter_map(|file| Path::new(file).parent());
    let mounted = places::FOLDERS
        .iter()
        .map(Path::new)
        .chain(own)
        .chain(of_lists)
        .chain(of_files)
        .chain(open.iter().map(|open| open.folder.as_path()));
    let mut folders: Vec<PathBuf> = mounted.flat_map(|f| f.ancestors().map(PathBuf::from)).collect();
    folders.retain(|f| !f.as_os_str().is_empty());
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    folders.dedup();
    for folder in folders {
        let at = top.join(&folder);
        let Some(is) = places::plainly(top, &folder).filter(|is| is.is_dir() && !made_anew(&at)) else { continue };
        let was = below.find(&folder).map(|(_, was)| was.permissions().mode() | 0o700);
        if !crate::together::was_below(&at) || was.is_none_or(|was| was == is.permissions().mode()) {
            let _ = fs::remove_dir(&at);
        }
    }
    Ok(())
}

/// Takes out of a home folder's top the folders the sandbox made there to show the work at, or to start commands
/// in, where the box put nothing in them.
pub(super) fn without_the_place_of_the_work(home: &Path, shown: impl IntoIterator<Item = Option<PathBuf>>) {
    let own = shown.into_iter().flatten().filter_map(|folder| folder.strip_prefix("/home/user").map(PathBuf::from).ok());
    let mut folders: Vec<PathBuf> =
        own.flat_map(|folder| folder.ancestors().map(PathBuf::from).collect::<Vec<_>>()).collect();
    folders.retain(|folder| !folder.as_os_str().is_empty());
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    folders.dedup();
    for folder in folders {
        let at = home.join(&folder);
        if sandbox::places::plainly(home, &folder).is_some_and(|is| is.is_dir()) && !made_anew(&at) {
            let _ = fs::remove_dir(&at);
        }
    }
}

/// Gives the top of what a box holds its owner's bits again where the box took them off: it is cardboard's own folder,
/// and nothing in it could be moved into a mark.
pub(super) fn opened(top: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let during = |e: std::io::Error| format!("{}: {e}", top.display());
    let mode = top.symlink_metadata().map_err(during)?.permissions().mode() & 0o7777;
    match mode & 0o700 {
        0o700 => Ok(()),
        _ => fs::set_permissions(top, fs::Permissions::from_mode(mode | 0o700)).map_err(during),
    }
}

/// Seals what an idle box has written since its last mark, as a layer, and lays new tops over it.
pub(super) fn seal(found: &mut Found, label: Option<&str>) -> Result<Option<u32>, String> {
    if found.made.alone() {
        return seal_whole(found, label);
    }
    let dir = &found.dir.clone();
    let (system, work, home) = (dir.join("system/top"), dir.join("files"), dir.join("home"));
    for top in [&system, &work, &home] {
        opened(top)?;
    }
    without_the_sandboxes_own(&system, &found.made)?;
    let of_caches = found.made.caches.iter().map(|shows| Some(shows.place()));
    let shown = [Some(found.made.work().to_path_buf()), found.made.start()];
    without_the_place_of_the_work(&home, shown.into_iter().chain(of_caches));
    let holds = |folder: &Path| fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some());
    let (has_system, has_work, has_home) = (holds(&system), holds(&work), holds(&home));
    if !has_system && !has_work && !has_home {
        return Ok(None);
    }
    make_room(found, 1)?;
    let n = found.made.next();
    let id = crate::kept::hash((&found.name, n, store::now(), std::process::id()));
    let kept = layer(&id)?;
    let during = |e: std::io::Error| format!("{}: {e}", kept.display());
    let _known = layers_held(false)?;
    let tops = [(&system, "system", has_system), (&work, "work", has_work), (&home, "home", has_home)];
    let (label_kept, over) = (label.map(String::from), found.made.at);
    fs::write(dir.join(SEALING), &id).map_err(|e| format!("{}: {e}", dir.join(SEALING).display()))?;
    let sealed = (|| -> Result<(), String> {
        fs::create_dir_all(&kept).map_err(during)?;
        for (top, part, has) in tops {
            if has {
                fs::rename(top, kept.join(part)).map_err(during)?;
                fs::create_dir(top).map_err(during)?;
            }
        }
        for beside in [dir.join("system/work"), dir.join("work"), dir.join("home-work")] {
            store::remove(&beside);
            fs::create_dir_all(&beside).map_err(during)?;
        }
        let _ = std::process::Command::new("chmod").args(["-R", "ug-s", "--"]).arg(&kept).output();
        let mark = Mark { n, parent: over, layer: id.clone(), when: store::now(), label: label_kept, whole: None };
        found.made.marks.push(mark);
        found.made.at = Some(n);
        save(dir, &found.made)
    })();
    if let Err(why) = sealed {
        found.made.marks.retain(|mark| mark.n != n);
        found.made.at = over;
        return Err(match put_back(dir, &found.made) {
            Ok(()) => format!("{why}. Nothing was saved: what {} wrote lies where it lay", found.name),
            Err(e) => format!(
                "{why}. Nothing was saved, and what {} wrote could not be put back yet ({e}): it is kept, and is put \
                 back before the box's next command or mark",
                found.name
            ),
        });
    }
    let _ = fs::remove_file(dir.join(SEALING));
    let record::Changed { written, deleted, paths } = record::changed(&kept, found.made.work());
    let line =
        json!({"n": n, "over": over, "label": label, "layer": id, "written": written, "deleted": deleted, "paths": paths});
    keep(dir, &found.name, "mark", line);
    Ok(Some(n))
}

/// What a box that is held by Landlock holds, and what a mark of it keeps of each: the folder in the box, the
/// folder in the mark's layer, and the file in which the folder is written down as it was at the mark.
pub(super) const HELD: [(&str, &str, &str); 2] = [("files", "work", BEGAN), ("home", "home", "began-home")];

/// What such a box's folders were written down as when it was last marked, or when it was created where it has no
/// mark: its work as the copy that was made of the folder, and its home folder empty.
pub(super) fn written_down(dir: &Path, made: &Made) -> Result<[Vec<crate::changed::Was>; 2], String> {
    let last = made.at.and_then(|at| made.marks.iter().find(|mark| mark.n == at));
    let read = |record: &str| match last {
        Some(mark) => crate::changed::kept(&layer(&mark.layer)?.join(record)),
        None if record == BEGAN => crate::changed::kept(&dir.join(BEGAN)),
        None => Ok(vec![]),
    };
    Ok([read(HELD[0].2)?, read(HELD[1].2)?])
}

/// A mark of a box that is held by Landlock.
pub(super) fn seal_whole(found: &mut Found, label: Option<&str>) -> Result<Option<u32>, String> {
    use crate::changed;
    let dir = found.dir.clone();
    let was = written_down(&dir, &found.made)?;
    let (mut written, mut deleted) = (vec![], vec![]);
    for ((folder, ..), was) in HELD.iter().zip(&was) {
        let at = dir.join(folder);
        let (new, gone) = changed::since(was, &at)?;
        let named = |(path, folder): &(PathBuf, bool)| {
            (format!("{}{}", at.join(path).display(), if *folder { "/" } else { "" }), *folder)
        };
        written.extend(new.iter().map(named));
        deleted.extend(gone.iter().map(named));
    }
    if written.is_empty() && deleted.is_empty() && !found.made.marks.is_empty() {
        return Ok(None);
    }
    let n = found.made.next();
    let id = crate::kept::hash((&found.name, n, store::now(), std::process::id()));
    let (new, _making) = being_made(&id)?;
    let copy = HELD.iter().try_for_each(|(folder, part, record)| {
        let (from, into) = (dir.join(folder), new.join(part));
        fs::create_dir_all(&into).map_err(|e| format!("{}: {e}", into.display()))?;
        let down = changed::began(&from)?;
        copied(&from, &into)?;
        let (written, gone) = changed::since(&down, &from)?;
        if !written.is_empty() || !gone.is_empty() {
            return Err(format!("{} changed while it was copied, though no command runs in the box", from.display()));
        }
        changed::keep(&down, &new.join(record))
    });
    let known = copy.and_then(|()| layers_held(false));
    let _known = match known {
        Ok(known) => known,
        Err(why) => {
            store::remove(&new);
            return Err(format!("{why}. Nothing was marked, and {} holds what it held", found.name));
        }
    };
    let kept = layer(&id)?;
    if let Err(e) = fs::rename(&new, &kept) {
        store::remove(&new);
        return Err(format!("{}: {e}. Nothing was marked, and {} holds what it held", kept.display(), found.name));
    }
    let over = found.made.at;
    let mark = Mark { n, parent: over, layer: id.clone(), when: store::now(), label: label.map(String::from), whole: None };
    found.made.marks.push(mark);
    found.made.at = Some(n);
    if let Err(why) = save(&dir, &found.made) {
        found.made.marks.retain(|mark| mark.n != n);
        found.made.at = over;
        store::remove(&kept);
        return Err(format!("{why}. Nothing was marked, and {} holds what it held", found.name));
    }
    let first = |paths: &[(String, bool)]| paths.iter().take(200).map(|(path, _)| path.clone()).collect::<Vec<_>>();
    let files = written.iter().filter(|(_, folder)| !folder).count();
    let paths = json!({"written": first(&written), "deleted": first(&deleted)});
    let counted = json!({"n": n, "over": over, "label": label, "layer": id, "written": files, "deleted": deleted.len(), "paths": paths});
    keep(&dir, &found.name, "mark", counted);
    Ok(Some(n))
}

/// Gives a box that is held by Landlock what a mark of it holds: its work and its home folder become copies of the
/// mark's.
pub(super) fn hold_again(dir: &Path, mark: &Mark) -> Result<(), String> {
    let kept = layer(&mark.layer)?;
    let coming = |folder: &str| dir.join(format!("{folder}.coming"));
    let exchanged = |folder: &str| -> Result<(), String> {
        let name = |path: &Path| {
            std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|e| format!("{}: {e}", path.display()))
        };
        let (one, other) = (name(&dir.join(folder))?, name(&coming(folder))?);
        // SAFETY: two strings that end in a zero. The 2 is the word for exchanging the two names.
        match unsafe {
            libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, one.as_ptr(), libc::AT_FDCWD, other.as_ptr(), 2u32)
        } {
            0 => Ok(()),
            _ => Err(format!("{}: {}", dir.join(folder).display(), std::io::Error::last_os_error())),
        }
    };
    let clear = || HELD.iter().for_each(|(folder, ..)| store::remove(&coming(folder)));
    let copies = HELD.iter().try_for_each(|(folder, part, _)| {
        store::remove(&coming(folder));
        fs::create_dir_all(coming(folder)).map_err(|e| format!("{}: {e}", coming(folder).display()))?;
        copied(&kept.join(part), &coming(folder))
    });
    let put = copies
        .and_then(|()| exchanged(HELD[0].0))
        .and_then(|()| exchanged(HELD[1].0).inspect_err(|_| _ = exchanged(HELD[0].0)));
    clear();
    put.map_err(|why| format!("{why}. The box holds what it held before"))
}

/// `cardboard tape BOX [WORDS]`: seals what the box wrote since its last mark.
pub fn tape(name: &str, label: Option<&str>) -> Result<String, String> {
    let (mut found, _held) = idle(name, "tape it")?;
    Ok(match (seal(&mut found, label)?, found.made.at) {
        (Some(n), _) => format!("{name}@{n}"),
        (None, Some(at)) => format!("{name}@{at}: nothing has changed since"),
        (None, None) => format!("{name} has written nothing yet, so there is nothing to tape"),
    })
}

/// `cardboard fork BOX NEW`: a second box over the same layers.
pub fn fork(name: &str, new: &str) -> Result<(), String> {
    let (dir, _claimed) = (at(new)?, claimed(new)?);
    let (mut found, _held) = idle(name, "fork it")?;
    seal(&mut found, Some(&format!("before the fork to {new}")))?;
    store::remove(&dir);
    for part in ["files", "work", "home", "system/top", "system/work"] {
        fs::create_dir_all(dir.join(part)).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if found.made.alone() {
        let begun = HELD.iter().try_for_each(|(folder, ..)| copied(&found.dir.join(folder), &dir.join(folder)));
        let begun =
            begun.and_then(|()| fs::copy(found.dir.join(BEGAN), dir.join(BEGAN)).map(|_| ()).map_err(|e| e.to_string()));
        if let Err(why) = begun {
            store::remove(&dir);
            return Err(format!("{new} could not be given what {name} holds: {why}"));
        }
    }
    if let Some(agreed) = changes::Agreed::of(&found.dir) {
        agreed.keep(&dir)?;
    }
    goes_with_a_fork(&found.dir, &dir)?;
    let marks = found.made.under().into_iter().cloned().collect();
    let Made { image, of, shown, frozen, boundary, enters, caches, at, .. } = &found.made;
    let (image, of, frozen, enters) = (image.clone(), of.clone(), frozen.clone(), enters.clone());
    let shown = if found.made.alone() { Some(dir.join("files")) } else { shown.clone() };
    let made = Made {
        image,
        of,
        shown,
        frozen,
        boundary: boundary.clone(),
        enters,
        caches: caches.clone(),
        made: store::now(),
        marks,
        at: *at,
        given_up: 0,
    };
    save(&dir, &made)?;
    let mut line = as_created(&made);
    line["from"] = json!({"box": name, "mark": at});
    keep(&dir, new, "made", line);
    keep(&found.dir, name, "forked", json!({"to": new, "mark": at}));
    Ok(())
}

/// `cardboard image add IMAGE --from-box BOX`: an image of what a box's system holds, on the layers the box has
/// sealed. Says whether the box's home folder holds something that is not in the image.
pub fn as_image(name: &str, claimed: image::Claimed, home: bool, agent: Option<image::Installed>) -> Result<bool, String> {
    let called = claimed.name.clone();
    let (mut found, _held) = idle(name, "make an image of it")?;
    let Some(over) = found.made.image.clone() else {
        return Err(format!(
            "{name} has no system of its own, which is what an image is: create a box with --image, install in it, \
             and make the image of that"
        ));
    };
    seal(&mut found, Some(&format!("as the image {called}")))?;
    if found.made.stands_on().len() > APART {
        lay_together(&mut found, 0)?;
    }
    let sealed: Vec<String> = found.made.stands_on().into_iter().map(String::from).collect();
    let mut at_home = !image::home(&over)?.is_empty();
    for id in &sealed {
        at_home |= layer(id)?.join("home").is_dir();
    }
    for sandbox::opened::Open { folder: open, .. } in
        agent.is_none().then(|| image::open_in_a_box(&over)).transpose()?.unwrap_or_default()
    {
        let holds = |id: &String| Ok::<_, String>(holds_a_file(&layer(id)?.join("system").join(&open)));
        if open != Path::new("var/tmp") && sealed.iter().map(holds).collect::<Result<Vec<_>, _>>()?.contains(&true) {
            eprintln!("note: what {name} wrote in /{} is part of {called}: some programs keep logins there", open.display());
        }
    }
    let from = match &agent {
        Some(agent) => format!("the agent {}", agent.called),
        None => format!("the box {name}"),
    };
    let settings = image::settings(&over);
    let line = json!({"image": called, "mark": found.made.at, "home": home.then_some(true)});
    let _known = layers_held(false)?;
    claimed.is(&image::Image {
        name: called,
        from,
        made: store::now(),
        settings,
        over: Some(over),
        sealed,
        home,
        agent,
        ..Default::default()
    })?;
    keep(&found.dir, name, "image", line);
    Ok(at_home && !home)
}

/// Whether there is a file anywhere in a folder of a layer.
fn holds_a_file(folder: &Path) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.into_iter().any(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => holds_a_file(&entry.path()),
        kind => kind.is_ok_and(|kind| kind.is_file()),
    })
}

/// `cardboard restore BOX N`: the box's tops lie over mark N again, or over nothing but the image and the folder for
/// 0.
pub fn restore(name: &str, n: u32) -> Result<String, String> {
    let (mut found, _held) = idle(name, "restore it")?;
    if n != 0 && !found.made.marks.iter().any(|m| m.n == n) {
        return Err(format!("{name} has no mark {n}; `cardboard history {name}` lists its marks"));
    }
    if n == 0 && found.made.alone() {
        return Err(format!(
            "{name} is held by Landlock, and such a box keeps what it held at each mark and not how it began, unless \
             it was marked then: `cardboard history {name}` lists its marks, and `cardboard tape` before a box's \
             first command keeps its beginning as mark 1"
        ));
    }
    let kept = seal(&mut found, Some(&format!("before going back to {n}")))?;
    if found.made.alone() {
        let mark = found.made.marks.iter().find(|mark| mark.n == n).cloned();
        hold_again(&found.dir, &mark.ok_or(format!("{name} has no mark {n}"))?)?;
    }
    if let Some(agreed) = changes::Agreed::of(&found.dir) {
        agreed.at_a_mark().keep(&found.dir)?;
    }
    found.made.at = (n != 0).then_some(n);
    save(&found.dir, &found.made)?;
    keep(&found.dir, name, "back", json!({"to": found.made.at}));
    let before = kept.map_or(String::new(), |k| format!(". What it held before is saved as mark {k}"));
    Ok(match n {
        0 => format!("{name} is as it began{before}"),
        n => format!("{name} is as it was at mark {n}{before}"),
    })
}

/// `cardboard prune BOX N`: the box keeps mark N, with what led up to it laid together as one layer, and the marks
/// that came from it. The others are given up, and what only they stood on is deleted.
pub fn prune(name: &str, n: u32) -> Result<String, String> {
    let (mut found, _held) = idle(name, "delete marks of it")?;
    let marks = found.made.marks.clone();
    if !marks.iter().any(|mark| mark.n == n) {
        return Err(format!("{name} has no mark {n}; `cardboard history {name}` lists its marks"));
    }
    let came_from = |mark: &Mark| found.made.up_to(Some(mark.n)).iter().any(|above| above.n == n);
    let kept: Vec<u32> = marks.iter().filter(|mark| came_from(mark)).map(|mark| mark.n).collect();
    if !found.made.at.is_some_and(|at| kept.contains(&at)) {
        return Err(format!(
            "{name} holds what did not come from mark {n}, so not everything else can be deleted: restore it to a mark that did \
             first, with `cardboard restore {name} {n}`, or name an earlier one"
        ));
    }
    let given_up = marks.len() - kept.len();
    if given_up == 0 {
        return Ok(format!("{name} has only mark {n} and what came from it, so nothing was deleted"));
    }
    if !found.made.alone() && found.made.up_to(Some(n)).len() > 1 {
        lay_up_to(&mut found, n)?;
    }
    found.made.marks.retain(|mark| kept.contains(&mark.n));
    if let Some(mark) = found.made.marks.iter_mut().find(|mark| mark.n == n) {
        mark.layer = mark.whole.take().unwrap_or(mark.layer.clone());
        mark.parent = None;
    }
    found.made.given_up = marks.iter().map(|mark| mark.n).max().unwrap_or(0).max(found.made.given_up);
    save(&found.dir, &found.made)?;
    keep(&found.dir, name, "forgot", json!({"up_to": n, "marks": given_up}));
    clear_layers()?;
    let marks = crate::count::of(given_up, "mark");
    Ok(format!("{name}: {marks} deleted; mark {n} and what came from it are kept"))
}

/// The marks of a box as a program reads them: each with the mark it lies over, and whether the box's tops lie over
/// it (`here`) or over one that came from it (`under`).
pub fn marks(name: &str) -> Result<Vec<serde_json::Value>, String> {
    let found = found(name)?;
    let under: Vec<u32> = found.made.under().iter().map(|m| m.n).collect();
    let one = |m: &Mark| {
        let here = (found.made.at == Some(m.n)).then_some(true);
        let below = (here.is_none() && under.contains(&m.n)).then_some(true);
        json!({"n": m.n, "over": m.parent, "when": m.when, "label": m.label, "layer": m.layer, "here": here, "under": below})
    };
    Ok(found.made.marks.iter().map(one).collect())
}

/// A box as a program reads it: what it stands on, the mark its tops lie over, and whether a command runs in it.
pub fn standing(found: &Found) -> serde_json::Value {
    let mut line = as_created(&found.made);
    let running = runs(&found.dir).is_some();
    line["name"] = json!(found.name);
    line["made"] = json!(found.made.made);
    line["at"] = json!(found.made.at);
    line["marks"] = json!(found.made.marks.len());
    line["running"] = json!(running.then_some(true));
    line["called"] = json!(called_now(&found.dir));
    line
}

/// `cardboard history BOX`: the marks of a box, which of them its tops lie over, and whether it has written since.
pub fn history(name: &str) -> Result<Vec<String>, String> {
    let found = found(name)?;
    let under: Vec<u32> = found.made.under().iter().map(|m| m.n).collect();
    let mut lines = vec![];
    for m in &found.made.marks {
        let here = if found.made.at == Some(m.n) {
            "*"
        } else if under.contains(&m.n) {
            "|"
        } else {
            " "
        };
        let over = m.parent.map_or("the start".to_string(), |p| format!("mark {p}"));
        let label = m.label.as_ref().map_or(String::new(), |l| format!("  \"{l}\""));
        lines.push(format!("{here} {:>3}  {}  over {over}{label}", m.n, m.when));
    }
    Ok(lines)
}

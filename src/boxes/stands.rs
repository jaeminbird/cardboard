//! The layers a box stands on: how many one mount takes, laying older ones together, and a mark that was stopped midway.

use super::*;
use crate::sandbox::opened::{LINE, line, written};

/// When a box's marks are laid together to keep its stack short, its latest ones stay apart, so many of them: a box
/// goes back to those most often, and laying together is done again the sooner the fewer stay.
pub(super) const APART: usize = 8;

/// No more requests of one command than this get a line of their own in the box's record.
pub(super) const REQUESTS_KEPT: usize = 10_000;

/// What a box's tops lie over, the lowest first.
pub(super) struct Stands {
    /// The parts of its image, and what its marks sealed of the system.
    pub(super) system: Vec<PathBuf>,
    /// The folder, and what its marks sealed of the work.
    pub(super) work: Vec<PathBuf>,
    /// What its marks sealed of the home folder.
    pub(super) home: Vec<PathBuf>,
}

/// The layer in a box's folder that lies right over the folder it works on, and says of what is hidden that it is not there.
const HIDDEN: &str = "hidden";

/// The paths that were ever hidden from a box, one in a line of JSON.
const HIDES: &str = "hides.json";

/// What is hidden from a box of its folder, and was for a command before: none of it is ever told or written over.
pub(super) fn hidden_from(dir: &Path, made: &Made) -> std::collections::BTreeSet<PathBuf> {
    let before = fs::read(dir.join(HIDES)).ok().and_then(|text| serde_json::from_slice::<Vec<String>>(&text).ok());
    let before = before.unwrap_or_default().into_iter().filter_map(|path| hidden(&path).ok());
    before.chain(hides(&made.enters)).collect()
}

/// Makes that layer anew for a command, where something is hidden from it. A path in a folder that is not there hides nothing.
pub(super) fn hide(dir: &Path, made: &Made, paths: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    let at = dir.join(HIDDEN);
    store::remove(&at);
    let Some(folder) = folder(made)?.filter(|_| !paths.is_empty()) else { return Ok(None) };
    let ever: Vec<String> = hidden_from(dir, made).iter().chain(paths).map(|path| path.display().to_string()).collect();
    let text = serde_json::to_vec(&ever).map_err(|e| e.to_string())?;
    fs::write(dir.join(HIDES), text).map_err(|e| format!("{}: {e}", dir.join(HIDES).display()))?;
    let wrong = |at: &Path| {
        let at = at.display().to_string();
        move |e: std::io::Error| format!("{at}: {e}")
    };
    let mut made_folders = vec![PathBuf::new()];
    fs::create_dir(&at).map_err(wrong(&at))?;
    for path in paths {
        let above: Vec<&Path> = path.ancestors().skip(1).filter(|above| !above.as_os_str().is_empty()).collect();
        let is = |above: &&&Path| folder.join(above).symlink_metadata().ok().map(|is| is.file_type());
        if let Some(link) = above.iter().find(|above| is(above).is_some_and(|is| is.is_symlink())) {
            return Err(format!("--hide {}: {} is a link, so name what it leads to", path.display(), link.display()));
        }
        if !above.iter().all(|above| is(&above).is_some_and(|is| is.is_dir())) {
            continue;
        }
        let covered = |above: &&Path| paths.iter().any(|other| other == above);
        if above.iter().any(covered) {
            continue;
        }
        for above in above.iter().rev().filter(|above| !at.join(above).exists()) {
            fs::create_dir(at.join(above)).map_err(wrong(&at))?;
            made_folders.push(above.to_path_buf());
        }
        store::remove(&at.join(path));
        made_folders.retain(|one| !one.starts_with(path));
        if at.join(path).symlink_metadata().is_err() {
            crate::together::deletes(&at.join(path)).map_err(wrong(&at.join(path)))?;
        }
    }
    for one in made_folders.iter().rev() {
        let is = fs::metadata(folder.join(one)).map_err(wrong(&folder.join(one)))?;
        let times = fs::File::open(at.join(one)).and_then(|made| made.set_modified(is.modified()?));
        times.and_then(|()| fs::set_permissions(at.join(one), is.permissions())).map_err(wrong(&at.join(one)))?;
    }
    Ok(Some(at))
}

/// Takes what is hidden from a box out of what it changed, with the folders that hidden ones lie in where it took those away: it
/// knows nothing of what is there. Gives what of it was changed.
pub(super) fn without_the_hidden(
    work: &mut Vec<crate::changed::Change>,
    hidden: &std::collections::BTreeSet<PathBuf>,
) -> Vec<PathBuf> {
    let mut touched = std::collections::BTreeSet::new();
    work.retain(|change| {
        let of = hidden.iter().find(|path| change.path.starts_with(path));
        let holds = hidden.iter().find(|path| change.folder && change.after.is_none() && path.starts_with(&change.path));
        touched.extend(of.or(holds).cloned());
        of.is_none() && holds.is_none()
    });
    touched.into_iter().collect()
}

/// What a box's work lies over: its folder, or the copy of it that was taken when the box was created.
pub(super) fn folder(made: &Made) -> Result<Option<PathBuf>, String> {
    match &made.frozen {
        Some(id) => Ok(Some(layer(id)?.join("work"))),
        None => Ok(made.of.clone()),
    }
}

pub(super) fn stood_on(made: &Made) -> Result<Stands, String> {
    let system = match &made.image {
        Some(image) => image::layers(image)?,
        None => vec![],
    };
    let home = made.image.as_deref().map(image::home).transpose()?.unwrap_or_default();
    let mut stands = Stands { system, work: folder(made)?.into_iter().collect(), home };
    for id in made.stands_on() {
        let kept = layer(id)?;
        if made.image.is_some() && kept.join("system").is_dir() {
            stands.system.push(kept.join("system"));
        }
        for (part, layers) in [("work", &mut stands.work), ("home", &mut stands.home)] {
            if kept.join(part).is_dir() {
                layers.push(kept.join(part));
            }
        }
    }
    Ok(stands)
}

/// Whether one top lies over what a box stands on, with so many more layers of marks: whether the line an overlay
/// is handed for its system, and the one for its work, each fit.
pub(super) fn fits(found: &Found, more: usize) -> Result<bool, String> {
    let Stands { system, work, home } = stood_on(&found.made)?;
    let another = written(&layer("0123456789abcdef")?.join("system")) + 1;
    let long = |layers: &[PathBuf], top: &str, beside: &str| {
        line(layers, &found.dir.join(top), &found.dir.join(beside)) + more * another
    };
    let fit = |layers: &[PathBuf], top: &str, beside: &str| long(layers, top, beside) <= LINE;
    if let Some(image) = &found.made.image {
        let of_the_image = image::layers(image)?;
        for sandbox::opened::Open { folder: open, .. } in image::open_in_a_box(image)? {
            let has = |layers: &[PathBuf]| {
                let has: Vec<PathBuf> = layers.iter().map(|layer| layer.join(&open)).filter(|at| at.is_dir()).collect();
                let deeper = more * (open.as_os_str().len() + 1);
                long(&has, &Path::new("system/top").join(&open).to_string_lossy(), "system/open/00") + deeper
            };
            if has(&of_the_image) <= LINE && has(&system) > LINE {
                return Ok(false);
            }
        }
    }
    let over_the_folder = (!hides(&found.made.enters).is_empty()).then(|| found.dir.join(HIDDEN));
    let work: Vec<PathBuf> = work.into_iter().chain(over_the_folder).collect();
    Ok(fit(&system, "system/top", "system/work") && fit(&work, "files", "work") && fit(&home, "home", "home-work"))
}

/// Makes a box stand on few enough layers for one top to lie over them and so many more: its older marks are laid
/// together, first but for the latest few, and then all of them.
pub(super) fn make_room(found: &mut Found, more: usize) -> Result<(), String> {
    let mut why = String::new();
    for apart in [APART, 0] {
        if fits(found, more)? {
            return Ok(());
        }
        match lay_together(found, apart) {
            Ok(Some(n)) => eprintln!(
                "{}: its marks up to {n} were laid together as one layer to stand on, since one top lies over no more \
                 layers than fit into one line. Each of them can still be gone back to",
                found.name
            ),
            Ok(None) => {}
            Err(e) => {
                why = format!(" Its older marks could not be laid together: {e}.");
                break;
            }
        }
    }
    if fits(found, more)? {
        return Ok(());
    }
    Err(format!(
        "{} stands on more layers than one top lies over: they are handed to an overlay as one line of text, and the \
         parts of its image with its marks make too long a one.{why} Go back to an earlier mark, or create a box on an \
         image of fewer parts",
        found.name
    ))
}

/// What a layer is called in the store while it is being made: a copy of a folder, or marks laid together.
pub(super) const BEING_MADE: &str = ".making-";

/// A folder for a layer that is being made, under a name that no clearing of layers takes for a layer, and held for
/// as long as what is handed back lives: whoever clears layers takes a folder of that name that nobody holds for
/// one whose maker is gone.
pub(super) fn being_made(id: &str) -> Result<(PathBuf, fs::File), String> {
    let new = store::home()?.join("layers").join(format!("{BEING_MADE}{id}"));
    match store::held(&new)? {
        Some(held) => Ok((new, held)),
        None => Err(format!("{}: it could not be held while it is made", new.display())),
    }
}

/// The file in a box's folder that names the layer a mark is moving the box's tops into, from before the first of
/// them is moved until the box has written the mark down.
pub(super) const SEALING: &str = "sealing";

/// Puts back what a mark moved and did not get to write down, for a box that is held.
pub(super) fn put_back(dir: &Path, made: &Made) -> Result<(), String> {
    let noted = dir.join(SEALING);
    let Ok(id) = fs::read_to_string(&noted) else { return Ok(()) };
    let id = id.trim();
    let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric());
    if plain && !made.marks.iter().any(|mark| mark.layer == id) {
        let kept = layer(id)?;
        for (top, part) in [("system/top", "system"), ("files", "work"), ("home", "home")] {
            let (top, moved) = (dir.join(top), kept.join(part));
            if moved.is_dir() {
                let _ = fs::remove_dir(&top);
                fs::rename(&moved, &top).map_err(|e| {
                    format!(
                        "a mark of this box was stopped midway, and what it had moved could not be put back: {}: {e}. \
                         It is kept in {}, and nothing is done to the box until it lies in {} again: move it there, or \
                         remove the box with `cardboard rm`, which gives it up",
                        top.display(),
                        moved.display(),
                        top.display()
                    )
                })?;
            } else if !top.is_dir() {
                fs::create_dir_all(&top).map_err(|e| format!("{}: {e}", top.display()))?;
            }
        }
        let _ = fs::remove_dir(&kept);
    }
    for beside in ["system/work", "work", "home-work"] {
        let _ = fs::create_dir_all(dir.join(beside));
    }
    fs::remove_file(&noted).map_err(|e| format!("{}: {e}", noted.display()))
}

/// Lays the marks a box stands on together as one layer, but for the latest `apart`, and notes that layer on the
/// last mark it holds, which it gives. Nothing where they are together already.
pub(super) fn lay_together(found: &mut Found, apart: usize) -> Result<Option<u32>, String> {
    let chain: Vec<Mark> = found.made.under().into_iter().cloned().collect();
    match chain.len().checked_sub(apart + 1).filter(|last| chain[*last].whole.is_none()) {
        Some(last) => lay_up_to(found, chain[last].n).map(|()| Some(chain[last].n)),
        None => Ok(None),
    }
}

/// Holds layers for reading: alone where a folder in one of them is closed, since that is opened meanwhile.
pub(super) fn to_be_read(layers: &[PathBuf]) -> Result<fs::File, String> {
    let shared = layers_read(false)?;
    if crate::changed::closed(layers, true).is_none() {
        return Ok(shared);
    }
    std::mem::drop(shared);
    layers_read(true)
}

/// Lays a mark and every mark that leads up to it together as one layer, and notes that layer on the mark.
pub(super) fn lay_up_to(found: &mut Found, n: u32) -> Result<(), String> {
    let chain: Vec<Mark> = found.made.up_to(Some(n)).into_iter().cloned().collect();
    let Some(last) = chain.len().checked_sub(1).filter(|last| chain[*last].whole.is_none()) else { return Ok(()) };
    let whole = chain[..last].iter().rposition(|mark| mark.whole.is_some());
    let apart = chain[whole.map_or(0, |at| at + 1)..=last].iter().map(|mark| mark.layer.clone());
    let ids: Vec<String> = whole.and_then(|at| chain[at].whole.clone()).into_iter().chain(apart).collect();
    let id = crate::kept::hash((&found.name, "whole", chain[last].n, store::now(), std::process::id()));
    let ((new, _making), kept) = (being_made(&id)?, layer(&id)?);
    let of_image = |layers: fn(&str) -> Result<Vec<PathBuf>, String>| found.made.image.as_deref().map(layers).transpose();
    let mut system = of_image(image::layers)?.unwrap_or_default();
    let mut home = of_image(image::home)?.unwrap_or_default();
    system.reverse();
    home.reverse();
    let work: Vec<PathBuf> = folder(&found.made)?.into_iter().collect();
    if let Some(away) = work.iter().find(|folder| !folder.is_dir()) {
        return Err(format!("{} is not there, and the box stands on it", away.display()));
    }
    let laid = (|| {
        let all = ids.iter().map(|id| layer(id)).collect::<Result<Vec<_>, _>>()?;
        let _reading = to_be_read(&all)?;
        for (part, below) in [("system", &system), ("work", &work), ("home", &home)] {
            let mut parts = vec![];
            for id in &ids {
                parts.push(layer(id)?.join(part));
            }
            parts.retain(|part| part.is_dir());
            if !parts.is_empty() {
                fs::create_dir_all(new.join(part)).map_err(|e| format!("{}: {e}", new.display()))?;
                crate::together::lay(&parts, below, &new.join(part))?;
            }
        }
        Ok(())
    })();
    if let Err(e) = laid {
        store::remove(&new);
        return Err(e);
    }
    let _known = layers_held(false)?;
    if let Err(e) = fs::rename(&new, &kept) {
        store::remove(&new);
        return Err(format!("{}: {e}", kept.display()));
    }
    let mut before = None;
    if let Some(mark) = found.made.marks.iter_mut().find(|mark| mark.n == n) {
        before = mark.whole.replace(id.clone());
    }
    if let Err(e) = save(&found.dir, &found.made) {
        if let Some(mark) = found.made.marks.iter_mut().find(|mark| mark.n == n) {
            mark.whole = before;
        }
        store::remove(&kept);
        return Err(e);
    }
    keep(&found.dir, &found.name, "laid_together", json!({"up_to": n, "layers": ids.len(), "layer": id}));
    Ok(())
}

/// A file in which a box or an image is written down and that can't be read, or a folder of them that can't be
/// listed, where there is one. What it stands on is not known then.
pub(super) fn unreadable(home: &Path) -> Option<PathBuf> {
    let not_there = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    type Reads = fn(&[u8]) -> bool;
    let reads: [(&str, &str, Reads); 3] = [
        ("caches", "cache.json", |text| serde_json::from_slice::<Cache>(text).is_ok()),
        ("boxes", "box.json", |text| serde_json::from_slice::<Made>(text).is_ok()),
        ("images", "image.json", |text| serde_json::from_slice::<image::Image>(text).is_ok()),
    ];
    for (all, file, reads) in reads {
        let all = home.join(all);
        let entries = match fs::read_dir(&all) {
            Ok(entries) => entries,
            Err(e) if not_there(&e) => continue,
            Err(_) => return Some(all),
        };
        for entry in entries {
            let Ok(entry) = entry else { return Some(all) };
            if !entry.path().is_dir() {
                continue;
            }
            let at = entry.path().join(file);
            match fs::read(&at) {
                Ok(text) if reads(&text) => {}
                Err(e) if not_there(&e) => {}
                _ => return Some(at),
            }
        }
    }
    None
}

/// Clears away the layers that no box and no image stands on, what of a box's own is in those that an image alone
/// stands on, and what a making that did not end left behind.
pub(crate) fn clear_layers() -> Result<(), String> {
    let layers = store::home()?.join("layers");
    {
        let _alone = layers_held(true)?;
        if let Some(file) = unreadable(&store::home()?) {
            eprintln!("no layer was cleared away: {} can't be read, so what it stands on is not known", file.display());
            return Ok(());
        }
        let of_a_mark = |m: &Mark| [Some(m.layer.clone()), m.whole.clone()].into_iter().flatten();
        let sealing = |b: &Found| fs::read_to_string(b.dir.join(SEALING)).ok().map(|id| id.trim().to_string());
        let of_a_box = |b: &Found| {
            b.made.marks.iter().flat_map(of_a_mark).chain(b.made.frozen.clone()).chain(sealing(b)).collect::<Vec<_>>()
        };
        let boxes = all()?;
        let mut of_boxes: Vec<String> = boxes.iter().flat_map(of_a_box).collect();
        of_boxes.extend(caches()?.into_iter().flat_map(|cache| cache.layers));
        for found in &boxes {
            match lies_over(&found.dir, &found.made) {
                Ok(ids) => of_boxes.extend(ids),
                Err(why) => {
                    eprintln!("no layer was cleared away: {why}, so what {} stands on is not known", found.name);
                    return Ok(());
                }
            }
        }
        let images = image::all()?;
        let away = |at: PathBuf, id: &str| _ = fs::rename(at, layers.join(format!(".gone-{id}")));
        for id in store::folders(&layers).into_iter().filter(|id| !of_boxes.contains(id)) {
            let on_it: Vec<&image::Image> = images.iter().filter(|image| image.sealed.contains(&id)).collect();
            if on_it.is_empty() {
                away(layers.join(&id), &id);
                continue;
            }
            for (part, kept) in [("work", false), ("home", on_it.iter().any(|image| image.home))] {
                if !kept && layers.join(&id).join(part).is_dir() {
                    away(layers.join(&id).join(part), &format!("{id}-{part}"));
                }
            }
        }
    }
    for left in fs::read_dir(&layers).into_iter().flatten().flatten() {
        let name = left.file_name().to_string_lossy().into_owned();
        if name.starts_with(".gone-") {
            store::remove(&left.path());
        } else if name.starts_with(BEING_MADE)
            && let Ok(folder) = fs::File::open(left.path())
            && taken(&folder)
        {
            store::remove(&left.path());
            std::mem::drop(folder);
        }
    }
    Ok(())
}

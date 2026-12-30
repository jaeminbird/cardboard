//! Caches that boxes share: what one box fetched, read by all that show the cache, and added to by nobody but whoever
//! owns the boxes.

use super::*;

/// The caches of package managers that are known by their name alone, and where each keeps it in a home folder.
pub const KNOWN_CACHES: [(&str, &str); 6] = [
    ("npm", ".npm"),
    ("pip", ".cache/pip"),
    ("uv", ".cache/uv"),
    ("cargo", ".cargo/registry"),
    ("go", "go/pkg/mod"),
    ("maven", ".m2/repository"),
];

/// The home folder as a box has it.
const HOME: &str = "/home/user";

/// A cache that a box shows, and where in its home folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shows {
    pub cache: String,
    pub at: PathBuf,
}

impl Shows {
    /// Reads `npm`, or `NAME:PATH` with a path in the box's home folder.
    pub fn read(word: &str) -> Result<Shows, String> {
        use std::path::Component;
        let known = || KNOWN_CACHES.map(|(name, _)| name).join(", ");
        let (name, at) = match word.split_once(':') {
            Some((name, at)) => (name, at.strip_prefix("~/").or(at.strip_prefix("/home/user/")).unwrap_or(at)),
            None => {
                let its = KNOWN_CACHES.iter().find(|(name, _)| *name == word);
                (
                    word,
                    its.ok_or(format!("--cache {word}: known by their name are {}; write any other as NAME:PATH", known()))?
                        .1,
                )
            }
        };
        store::named("a cache", name)?;
        let at = PathBuf::from(at);
        if at.as_os_str().is_empty() || !at.components().all(|part| matches!(part, Component::Normal(_))) {
            return Err(format!("--cache {word}: PATH is a folder in the box's home folder, as in {name}:.cache/{name}"));
        }
        Ok(Shows { cache: name.to_string(), at })
    }

    pub(super) fn place(&self) -> PathBuf {
        Path::new(HOME).join(&self.at)
    }
}

/// Holds the caches a box is to show against each other and against where its work is shown.
pub(super) fn beside_each_other(caches: &[Shows], work: Option<&Path>) -> Result<(), String> {
    let over = |one: &Path, other: &Path| one.starts_with(other) || other.starts_with(one);
    for (n, shows) in caches.iter().enumerate() {
        if let Some(other) = caches[..n].iter().find(|other| other.cache == shows.cache || over(&other.at, &shows.at)) {
            return Err(format!(
                "--cache {} and --cache {} are one cache, or lie over each other",
                other.cache, shows.cache
            ));
        }
        if let Some(work) = work.filter(|work| over(work, &shows.place())) {
            return Err(format!("--cache {}: it would lie over the work, at {}", shows.cache, work.display()));
        }
    }
    Ok(())
}

/// Holds them against the folder in which an image starts its commands, which is not there where a cache lies over it.
pub(super) fn not_over_the_start(caches: &[Shows], start: Option<&Path>) -> Result<(), String> {
    let hides = |shows: &&Shows, start: &Path| start != shows.place() && start.starts_with(shows.place());
    match start.and_then(|start| Some((caches.iter().find(|shows| hides(shows, start))?, start))) {
        Some((shows, start)) => Err(format!(
            "--cache {}: it would lie over {}, where the image starts its commands",
            shows.cache,
            start.display()
        )),
        None => Ok(()),
    }
}

/// What is kept of a cache: the layers that hold it, the lowest first.
#[derive(Debug, Serialize, Deserialize)]
pub struct Cache {
    pub name: String,
    /// When it was last added to.
    pub when: String,
    pub(super) layers: Vec<String>,
}

fn folder_of(cache: &str) -> Result<PathBuf, String> {
    Ok(store::home()?.join("caches").join(cache))
}

fn kept_of(cache: &str) -> Result<Option<Cache>, String> {
    let file = folder_of(cache)?.join("cache.json");
    match fs::read(&file) {
        Ok(text) => serde_json::from_slice(&text).map(Some).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Writes a file whole or not at all, by way of one whose name no cache can have.
fn write_down(file: &Path, is: &impl Serialize) -> Result<(), String> {
    let new = file.with_file_name(format!(".{}.new", file.file_name().unwrap_or_default().to_string_lossy()));
    let text = serde_json::to_vec(is).map_err(|e| e.to_string())?;
    fs::write(&new, text).and_then(|()| fs::rename(&new, file)).map_err(|e| format!("{}: {e}", file.display()))
}

/// Every cache there is, by name.
pub fn caches() -> Result<Vec<Cache>, String> {
    let names = store::folders(&store::home()?.join("caches"));
    names.iter().filter_map(|name| kept_of(name).transpose()).collect()
}

/// What a cache takes on disk, in bytes.
pub fn cache_takes(cache: &Cache) -> Result<u64, String> {
    let layers = cache.layers.iter().map(|id| layer(id)).collect::<Result<Vec<_>, _>>()?;
    Ok(sandbox::takes(&layers).0)
}

/// Of a cache that a box shows: the folder that takes what the box adds, the one an overlay needs beside it, and the
/// file that names the layers the first lies over.
fn of_a_box(dir: &Path, cache: &str) -> [PathBuf; 3] {
    let all = dir.join("caches");
    [all.join(cache), dir.join("caches-work").join(cache), dir.join("caches-on").join(cache)]
}

/// The file in a box's folder that names a cache and the layer that what the box added to it is being moved into, from
/// before it is moved until the cache has it.
const ADDING: &str = "caches-adding";

fn being_added(dir: &Path) -> Result<Option<(String, String)>, String> {
    let noted = dir.join(ADDING);
    match fs::read(&noted) {
        Ok(text) => serde_json::from_slice(&text).map(Some).map_err(|e| format!("{}: {e}", noted.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", noted.display())),
    }
}

/// What the file says that names the layers which a box's own additions to a cache lie over.
fn named_in(on: &Path) -> Result<Vec<String>, String> {
    match fs::read(on) {
        Ok(text) => serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", on.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{}: {e}", on.display())),
    }
}

/// Puts back what an adding to a cache moved out of a box that is held, where the cache did not get it: neither names it
/// now, nor has another box had it from there.
fn put_back_added(dir: &Path) -> Result<(), String> {
    let Some((cache, id)) = being_added(dir)? else { return Ok(()) };
    let ([top, ..], moved) = (of_a_box(dir, &cache), layer(&id)?.join("cache"));
    let has_it = kept_of(&cache)?.is_some_and(|cache| cache.layers.contains(&id));
    let mut had_it = false;
    for other in all()?.iter().filter(|other| !has_it && other.dir != dir) {
        let [.., on] = of_a_box(&other.dir, &cache);
        had_it |= named_in(&on)?.contains(&id);
    }
    if !has_it && !had_it && moved.is_dir() {
        let _ = fs::remove_dir(&top);
        fs::rename(&moved, &top).map_err(|e| {
            format!(
                "what this box added to the cache {cache} was being put into it when that was stopped, and could not be put back: {}: {e}. It is kept in {}",
                top.display(),
                moved.display()
            )
        })?;
        let _ = moved.parent().map(fs::remove_dir);
    }
    fs::remove_file(dir.join(ADDING)).map_err(|e| format!("{}: {e}", dir.join(ADDING).display()))
}

/// The layers of caches that a box's own additions lie over, or that the command it runs reads.
pub(super) fn lies_over(dir: &Path, made: &Made) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = being_added(dir)?.map(|(_, id)| id).into_iter().collect();
    let is_idle = || fs::File::open(dir.join("lock")).is_ok_and(|lock| nobody_holds(&lock));
    for shows in &made.caches {
        let [top, _, on] = of_a_box(dir, &shows.cache);
        let (ids, now) = (named_in(&on)?, kept_of(&shows.cache)?.map(|cache| cache.layers).unwrap_or_default());
        let added_nothing = || top.symlink_metadata().is_err() || holds_nothing(&top);
        if ids.iter().all(|id| now.contains(id)) || !added_nothing() || !is_idle() {
            all.extend(ids);
        }
    }
    Ok(all)
}

fn holds_nothing(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
}

/// The caches of a box that is held, for its next command: as they are now where the box has added nothing to one, and as
/// they were when it began to where it has.
pub(super) fn shown(dir: &Path, made: &Made) -> Result<Vec<sandbox::Cached>, String> {
    let mut all = vec![];
    put_back_added(dir)?;
    for shows in &made.caches {
        let _known = layers_held(false)?;
        let [top, beside, on] = of_a_box(dir, &shows.cache);
        store::remove(&beside);
        for folder in [Some(top.as_path()), Some(&beside), on.parent()].into_iter().flatten() {
            fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        opened(&top)?;
        if holds_nothing(&top) {
            write_down(&on, &kept_of(&shows.cache)?.map(|cache| cache.layers).unwrap_or_default())?;
        }
        let ids = named_in(&on)?;
        let layers = ids.iter().map(|id| Ok(layer(id)?.join("cache"))).collect::<Result<_, String>>()?;
        all.push(sandbox::Cached { layers, top, beside, at: shows.at.clone() });
    }
    Ok(all)
}

/// `cardboard cache add CACHE --from-box NAME`: what the box added to the cache is in it from now on, for every box. Says
/// whether there was anything.
pub fn add_to_cache(cache: &str, name: &str) -> Result<bool, String> {
    store::named("a cache", cache)?;
    let (found, _held) = idle(name, "add what it fetched to a cache")?;
    if !found.made.caches.iter().any(|shows| shows.cache == cache) {
        return Err(format!("{name} shows no cache called {cache}: a box shows one that it was put up with, by --cache"));
    }
    put_back_added(&found.dir)?;
    let [top, _, on] = of_a_box(&found.dir, cache);
    if !top.is_dir() {
        return Ok(false);
    }
    opened(&top)?;
    if holds_nothing(&top) {
        return Ok(false);
    }
    let dir = folder_of(cache)?;
    let Some(_one) = store::held(&dir)? else {
        return Err(format!("the cache {cache} is being added to or dropped at this moment; try again after it"));
    };
    let over = named_in(&on)?;
    let over = over.iter().rev().map(|id| Ok(layer(id)?.join("cache"))).collect::<Result<Vec<_>, String>>()?;
    crate::together::starts_only_what_was_there(&top, &over)?;
    let file = dir.join("cache.json");
    let mut is = kept_of(cache)?.unwrap_or(Cache { name: cache.to_string(), when: String::new(), layers: vec![] });
    if is.layers.len() >= APART {
        laid_together(&mut is, &file)?;
    }
    let id = crate::kept::hash((name, "cache", cache, store::now(), std::process::id()));
    let kept = layer(&id)?;
    {
        let _known = layers_held(false)?;
        let during = |e: std::io::Error| format!("{}: {e}", kept.display());
        let _ = std::process::Command::new("chmod").args(["-R", "ug-s", "--"]).arg(&top).output();
        write_down(&found.dir.join(ADDING), &(cache, &id))?;
        is.layers.push(id.clone());
        is.when = store::now();
        let added = fs::create_dir_all(&kept)
            .and_then(|()| fs::rename(&top, kept.join("cache")))
            .map_err(during)
            .and_then(|()| write_down(&file, &is));
        let put_back = put_back_added(&found.dir);
        added.and(put_back)?;
    }
    keep(&found.dir, name, "cached", json!({"cache": cache, "layer": id}));
    clear_layers()?;
    Ok(true)
}

/// Lays the layers of a cache together as one, so that no mount has more of them than it takes.
fn laid_together(is: &mut Cache, file: &Path) -> Result<(), String> {
    let id = crate::kept::hash((&is.name, "cache laid together", store::now(), std::process::id()));
    let ((new, _making), kept) = (being_made(&id)?, layer(&id)?);
    let all = is.layers.iter().map(|id| layer(id)).collect::<Result<Vec<_>, _>>()?;
    let parts: Vec<PathBuf> = all.iter().map(|layer| layer.join("cache")).collect();
    let laid = to_be_read(&all).and_then(|_reading| {
        fs::create_dir_all(new.join("cache")).map_err(|e| format!("{}: {e}", new.display()))?;
        crate::together::lay(&parts, &[], &new.join("cache"))
    });
    if let Err(why) = laid {
        store::remove(&new);
        return Err(format!("the cache {} could not be laid together as one layer: {why}", is.name));
    }
    let _known = layers_held(false)?;
    fs::rename(&new, &kept).map_err(|e| format!("{}: {e}", kept.display()))?;
    let before = std::mem::replace(&mut is.layers, vec![id]);
    write_down(file, is).inspect_err(|_| {
        is.layers = before;
        store::remove(&kept);
    })
}

/// `cardboard cache drop CACHE`: boxes that show it find it empty from their next command on, but for what they added.
pub fn drop_cache(cache: &str) -> Result<(), String> {
    store::named("a cache", cache)?;
    if kept_of(cache)?.is_none() {
        return Err(format!("no cache called {cache}; `cardboard cache list` says which there are"));
    }
    let dir = folder_of(cache)?;
    let Some(_one) = store::held(&dir)? else {
        return Err(format!("the cache {cache} is being added to or dropped at this moment; try again after it"));
    };
    store::remove(&dir);
    clear_layers()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cache_is_named_with_its_place_in_the_home_folder() {
        let read = |word: &str| Shows::read(word).map(|shows| (shows.cache.clone(), shows.place().display().to_string()));
        let is = |cache: &str, at: &str| Ok((cache.to_string(), at.to_string()));
        assert_eq!(read("npm"), is("npm", "/home/user/.npm"));
        for word in ["mine:.cache/x", "mine:~/.cache/x", "mine:/home/user/.cache/x"] {
            assert_eq!(read(word), is("mine", "/home/user/.cache/x"));
        }
        for word in ["pnpm", "mine:", "mine:..", "mine:a/../b", "mine:/etc", "../x:.npm", ":a", "--x:a"] {
            assert!(read(word).is_err(), "{word}");
        }
        let all = |words: &[&str]| words.iter().map(|word| Shows::read(word).unwrap()).collect::<Vec<_>>();
        assert!(beside_each_other(&all(&["npm", "pip"]), Some(Path::new("/work"))).is_ok());
        assert!(beside_each_other(&all(&["npm", "npm:.other"]), None).is_err());
        assert!(beside_each_other(&all(&["npm", "mine:.npm/in"]), None).is_err());
        assert!(beside_each_other(&all(&["npm"]), Some(Path::new("/home/user"))).is_err());
        assert!(beside_each_other(&all(&["npm"]), Some(Path::new("/home/user/.npm/app"))).is_err());
        let starts = |at: &str| not_over_the_start(&all(&["mine:app"]), Some(Path::new(at)));
        assert!(starts("/home/user").is_ok() && starts("/home/user/app").is_ok() && starts("/srv").is_ok());
        assert!(starts("/home/user/app/src").is_err());
    }
}

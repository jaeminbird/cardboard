//! What the boxes use: of memory, processes and time while they run, and of the disk.

use super::*;

/// What a box that runs a command uses now, beside what it may, as `cardboard usage --json` says it: none for a box
/// that runs nothing.
pub fn usage(found: &Found) -> Option<serde_json::Value> {
    let group = runs(&found.dir)?;
    let uses = sandbox::uses(&group).ok()?;
    let note = found.dir.join("cgroup");
    let its_own = |of, most| if found.made.vm() { sandbox::vm::less_the_machine(of, most) } else { most };
    let most = |of| sandbox::bound(&note, of).filter(|most| *most != sandbox::NO_LIMIT).map(|most| its_own(of, most));
    let tops = ["files", "home", "tmp", "said", "called", "caches", "system/top"].map(|part| found.dir.join(part));
    Some(json!({
        "name": found.name,
        "memory_mb": uses.memory >> 20, "of_memory_mb": most(sandbox::Bound::Memory),
        "processes": uses.processes, "of_processes": most(sandbox::Bound::Processes),
        "cpu_seconds": uses.cpu_ms as f64 / 1000.0,
        "disk_mb": sandbox::held(&tops).map(|bytes| bytes >> 20),
    }))
}

/// What one box, one image or one cache takes on disk, in bytes.
pub struct Takes {
    pub kind: &'static str,
    pub name: String,
    /// What goes with it: nothing else is made of it.
    pub own: u64,
    /// What other boxes and images are made of too, and stays until the last of them goes.
    pub shared: u64,
    /// Whether all of it was counted: a box can close a folder to reading.
    pub whole: bool,
}

/// What each box and each image takes on disk, the most of its own first, and what all of them take together. What a
/// box stands on is its image's.
pub fn disk() -> Result<(Vec<Takes>, u64), String> {
    let mut made_of: Vec<(&'static str, String, Vec<PathBuf>)> = vec![];
    for found in all()? {
        let layers = found.made.marks.iter().flat_map(|mark| [Some(&mark.layer), mark.whole.as_ref()]);
        let of_caches = lies_over(&found.dir, &found.made)?;
        let layers = layers.flatten().chain(&found.made.frozen).chain(&of_caches);
        let layers = layers.map(|id| layer(id)).collect::<Result<Vec<_>, _>>()?;
        made_of.push(("box", found.name, [vec![found.dir], layers].concat()));
    }
    for image in image::all()? {
        made_of.push(("image", image.name.clone(), image::made_of(&image)?));
    }
    for cache in caches()? {
        let layers = cache.layers.iter().map(|id| layer(id)).collect::<Result<Vec<_>, _>>()?;
        made_of.push(("cache", cache.name, layers));
    }
    let mut pieces: std::collections::BTreeMap<PathBuf, (u32, u64, bool)> = std::collections::BTreeMap::new();
    for (_, _, of) in &mut made_of {
        of.sort();
        of.dedup();
        for piece in of {
            let counted = pieces.entry(piece.clone()).or_insert_with(|| {
                let (bytes, whole) = sandbox::takes(std::slice::from_ref(piece));
                (0, bytes, whole)
            });
            counted.0 += 1;
        }
    }
    let mut takes: Vec<Takes> = vec![];
    for (kind, name, of) in made_of {
        let mut one = Takes { kind, name, own: 0, shared: 0, whole: true };
        for (by, bytes, whole) in of.iter().filter_map(|piece| pieces.get(piece)) {
            *if *by == 1 { &mut one.own } else { &mut one.shared } += bytes;
            one.whole &= whole;
        }
        takes.push(one);
    }
    takes.sort_by(|a, b| (a.kind, b.own, &a.name).cmp(&(b.kind, a.own, &b.name)));
    Ok((takes, pieces.values().map(|(_, bytes, _)| bytes).sum()))
}

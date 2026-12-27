//! A box: a system of its own at `/`, from an image, and a folder of yours at `/work`, each with a top that takes
//! what the box's commands write and belongs to the box alone. Putting one up writes down what it stands on and
//! copies nothing. Taking it apart deletes its tops.

use crate::sandbox::secret::{Rules, Secrets};
use crate::sandbox::{self, Allow, Cgroups, Limits, Means, Place, System};
use crate::{image, store};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

/// What a box stands on.
#[derive(Debug, Serialize, Deserialize)]
pub struct Made {
    /// The image its system is from. Without one it sees this machine's programs, read-only.
    pub image: Option<String>,
    /// The folder shown at `/work`, under the box's own writes. Without one `/work` starts empty.
    pub of: Option<PathBuf>,
    pub made: String,
}

pub struct Found {
    pub name: String,
    pub dir: PathBuf,
    pub made: Made,
}

fn at(name: &str) -> Result<PathBuf, String> {
    store::named("a box", name)?;
    Ok(store::home()?.join("boxes").join(name))
}

fn found(name: &str) -> Result<Found, String> {
    let dir = at(name)?;
    let Ok(text) = fs::read(dir.join("box.json")) else {
        return Err(format!("no box called {name}; `cardboard list` shows them, `cardboard make` puts one up"));
    };
    let made = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", dir.join("box.json").display()))?;
    Ok(Found { name: name.to_string(), dir, made })
}

/// Puts a box up.
pub fn make(name: &str, image: Option<&str>, of: Option<&Path>) -> Result<(), String> {
    let dir = at(name)?;
    if dir.join("box.json").exists() {
        return Err(format!("there is a box called {name} already; `cardboard drop {name}` takes it apart"));
    }
    // An image that is not here yet is fetched by its name, and kept under that name or, where the name has a
    // host or a path in it, under its last part.
    let image = match image {
        Some(named) if image::files(named).is_ok() => Some(named.to_string()),
        Some(named) => {
            let reference = crate::fetch::Reference::read(named)
                .map_err(|e| format!("no image called {named} is here, and it can't be fetched: {e}"))?;
            let name = if store::named("an image", named).is_ok() { named.to_string() } else { reference.short() };
            if image::files(&name).is_err() {
                eprintln!("fetching {named}");
                image::pull(&name, &reference, named)?;
            }
            Some(name)
        }
        None => None,
    };
    let of = match of {
        Some(folder) => {
            let real = fs::canonicalize(folder).map_err(|e| format!("--of {}: {e}", folder.display()))?;
            if !real.is_dir() {
                return Err(format!("--of {}: a box's work is a folder", folder.display()));
            }
            Some(real)
        }
        None => None,
    };
    store::remove(&dir);
    for part in ["files", "work", "home", "system/top", "system/work"] {
        fs::create_dir_all(dir.join(part)).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let made = Made { image, of, made: store::now() };
    let text = serde_json::to_vec(&made).map_err(|e| e.to_string())?;
    // Written last: a box without it was never put up.
    fs::write(dir.join("box.json"), text).map_err(|e| format!("{}: {e}", dir.display()))
}

/// What a command in a box may use and reach.
#[derive(Default)]
pub struct Room {
    pub as_root: bool,
    pub limits: Limits,
    /// How many processors' worth of time, when that is limited.
    pub cpus: Option<f64>,
    /// How many megabytes the box may hold on disk, when that is limited.
    pub disk_mb: Option<u64>,
    pub network: bool,
    pub allow: Option<Allow>,
    /// Values the command is to use and never to hold.
    pub secrets: Secrets,
    /// The requests it may make to the hosts that are named with them.
    pub requests: Rules,
    pub env: Vec<(String, String)>,
    /// Folders of this machine that the command sees at the same path, read-only.
    pub tools: Vec<PathBuf>,
    /// The options that were given and that shape the sandbox. A command that joins a running one has none.
    pub shaping: Vec<String>,
}

/// The list of hosts a command may reach, with the hosts of its values and of its rules on it: a value is put in,
/// and a request held against its rules, on the way to its host, so the way has to lead through this program.
pub fn way_out(room: &Room) -> Result<Option<Allow>, String> {
    if room.secrets.is_empty() && room.requests.is_empty() {
        return Ok(room.allow.clone());
    }
    if room.network {
        return Err("a secret is put in, and a request held against --request, on the way to its host, and with the \
                    whole network open nothing stands on that way: name the hosts in place of opening the network"
            .into());
    }
    if let Some(both) = room.requests.names().find(|host| room.allow.as_ref().is_some_and(|allow| allow.names(host))) {
        return Err(format!(
            "{both} is on the list of hosts as a whole and under --request; to a host under --request only the \
             requests that are named go, so take it off --allow"
        ));
    }
    if let Some(twice) = room.secrets.names().find(|name| room.env.iter().any(|(given, _)| given == name)) {
        return Err(format!(
            "{twice} is handed in as a variable and named as a secret; as a variable the box holds its value, as a \
             secret it never does, so give one of the two"
        ));
    }
    Ok(Some(room.allow.clone().unwrap_or_default().and(&room.secrets.hosts()).and(&room.requests.hosts())))
}

/// Runs a command in a box and waits for it. Gives its exit code.
pub fn run(name: &str, room: &Room, command: &[String]) -> Result<i32, String> {
    let Found { dir, made, .. } = found(name)?;
    if room.as_root && made.image.is_none() {
        return Err(format!(
            "{name} has no system of its own, and root in a box is root over the box's own system: put it up with --image"
        ));
    }
    let allow = way_out(room)?;
    let cg = Cgroups::claim()?;
    sandbox::check()?;
    // One sandbox for a box: two would both mount its tops. While a command runs in it, another one joins that
    // command's sandbox, with its files, its network and its limits.
    let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let began = std::time::Instant::now();
    // SAFETY: an open file of this function's own, which is closed when it returns.
    while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        let running = fs::read_to_string(dir.join("cgroup")).ok().map(|c| PathBuf::from(c.trim())).filter(|c| c.exists());
        if let Some(cgroup) = running {
            if let Some(option) = room.shaping.first() {
                return Err(format!(
                    "{name} is running a command, and another one joins its sandbox: who it is, its limits and its \
                     network are the first one's, so leave out {option}"
                ));
            }
            let joined = sandbox::join(&cgroup, &room.env, command).map_err(|e| format!("joining {name}: {e}"))?;
            if let Some(mb) = joined.over_memory {
                eprintln!("{name} went over its {mb} MB of memory");
            }
            return Ok(joined.code);
        }
        // Neither idle nor running: its command is only just starting or ending.
        if began.elapsed() > std::time::Duration::from_secs(3) {
            return Err(format!("{name} is in use by something that is not a command in it; try again in a moment"));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let system = match &made.image {
        Some(image) => {
            sandbox::starts_anywhere()?;
            let (top, work) = (dir.join("system/top"), dir.join("system/work"));
            Some(System { layers: vec![image::files(image)?], top, work, as_root: room.as_root })
        }
        None => None,
    };
    let layers: Vec<&PathBuf> = made.of.iter().collect();
    let place = Place { layers: &layers, tools: &room.tools, env: &room.env, root: None, system: system.as_ref() };
    // Each value's stand-in is the box's own and the same for every command in it.
    let mut secrets = room.secrets.clone();
    secrets.stand(|variable| sandbox::secret::stand_in_kept(&dir, variable))?;
    let means = Means {
        limits: &room.limits,
        cpus: room.cpus,
        disk_mb: room.disk_mb,
        network: room.network,
        allow: allow.as_ref(),
        log: None,
        secrets: Some(&secrets),
        rules: Some(&room.requests),
        asked: None,
    };
    let done = sandbox::stay(&cg, &place, &dir, &means, command)?;
    if done.over_memory {
        eprintln!("{name} went over its {} MB of memory", room.limits.memory_mb);
    }
    if done.over_processes {
        eprintln!("{name} went over its {}", crate::count::of(room.limits.processes as usize, "process"));
    }
    if let Some(mb) = room.disk_mb.filter(|_| done.over_disk) {
        eprintln!("{name} went over its {mb} MB of disk");
    }
    if !done.refused.is_empty() {
        eprintln!("{name} asked for hosts it may not reach: {}", done.refused.join(", "));
    }
    for line in &done.told {
        eprintln!("{name}: {line}");
    }
    Ok(done.code)
}

/// The boxes that are up, by name.
pub fn all() -> Result<Vec<Found>, String> {
    let dir = store::home()?.join("boxes");
    Ok(store::folders(&dir).iter().filter_map(|name| found(name).ok()).collect())
}

/// Takes boxes apart: all of them or none.
pub fn drop(names: &[String]) -> Result<(), String> {
    let mut held = vec![];
    for name in names {
        let Found { dir, .. } = found(name)?;
        let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
        // SAFETY: an open file that is kept until every box is gone.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(format!("{name} is running a command, so nothing was taken apart"));
        }
        held.push((dir, lock));
    }
    for (dir, _) in &held {
        // The mark of a box that is whole goes first: what is left if this is cut short is no box.
        let _ = fs::remove_file(dir.join("box.json"));
        store::remove(dir);
    }
    Ok(())
}

//! A command in a box: what it is given, starting it, joining it, stopping it, and what it said.

use super::*;

/// What a command in a box may use and reach.
#[derive(Default)]
pub struct Room {
    pub as_root: bool,
    pub limits: Limits,
    /// How many processors' worth of time, when that is limited.
    pub cpus: Option<f64>,
    /// How many megabytes the box may hold on disk, when that is limited.
    pub disk_mb: Option<u64>,
    /// How many seconds a command may take, when that is limited.
    pub seconds: Option<u64>,
    pub network: bool,
    pub allow: Option<Allow>,
    /// Values the command is to use and never to hold.
    pub secrets: Secrets,
    /// The requests it may make to the hosts that are named with them.
    pub requests: Rules,
    pub env: Vec<(String, String)>,
    /// Folders of this machine that the command sees at the same path, read-only.
    pub tools: Vec<PathBuf>,
    /// What is in the box's folder and not to be seen in the box, by its path from there.
    pub hides: Vec<PathBuf>,
    /// The options that were given and that shape the sandbox, each with its value.
    pub asks: Vec<String>,
    /// All of them that hold for the command, with what the box is entered with by itself.
    pub has: Vec<String>,
    /// A command in the box may ask for a host it was not given, and whoever started the box answers.
    pub ask: bool,
    /// What was said beforehand of what the command may come to ask for, which nobody is asked about then.
    pub answers: asking::Answers,
    /// What an answer that is to hold for the box is held against before it is kept: whether a command can be
    /// entered with the options the box would then have.
    pub fits: Option<Fits>,
    /// The box is removed as soon as the command is over, and nothing is taken out of it.
    pub passing: bool,
    /// Whoever waits for the command is let go when it ends, though others that joined it still run.
    pub lets_go: bool,
}

/// The name of an option that is kept with its value.
fn option(asks: &str) -> &str {
    asks.split(' ').next().unwrap_or_default()
}

/// The list of hosts a command may reach, with the hosts of its values and of its rules on it: a value is put in,
/// and a request held against its rules, on the way to its host, so the way has to lead through this program.
pub fn way_out(room: &Room) -> Result<Option<Allow>, String> {
    if room.ask && room.network {
        return Err("--ask lets a command ask for a host to be added to its list, and with the whole network open \
                    there is no list: give one of the two"
            .into());
    }
    if room.secrets.is_empty() && room.requests.is_empty() {
        return Ok(room.allow.clone().or(room.ask.then(Allow::default)));
    }
    if room.network {
        return Err("a secret is put in, and a request held against --request, on the way to its host, and with the \
                    whole network open nothing stands on that way: name the hosts in place of opening the network"
            .into());
    }
    let under = room.requests.names();
    let on_the_list = |host: &&String| room.allow.as_ref().is_some_and(|allow| allow.names(host));
    if let Some(both) = under.iter().find(on_the_list) {
        if room.allow.as_ref().is_some_and(|allow| !allow.has_by_name(both)) {
            return Err(format!(
                "--allow '*' opens {both} as a whole, and to a host under --request only the requests that are named go: \
                 name the hosts in place of `*`"
            ));
        }
        return Err(format!(
            "{both} is on the list of hosts as a whole and under --request; to a host under --request only the \
             requests that are named go, so take it off --allow"
        ));
    }
    let names_of_anybody =
        room.allow.as_ref().is_some_and(Allow::has_names_of_anybody) || room.answers.give_names_of_anybody();
    if names_of_anybody && !room.secrets.alone().is_empty() {
        return Err("--allow or --policy with `*` opens names that anybody may register, and by such a name a host of --secret-only \
                    would take any key: name the hosts in place of `*`"
            .into());
    }
    if let Some(twice) = room.secrets.names().find(|name| room.env.iter().any(|(given, _)| given == name)) {
        return Err(format!(
            "{twice} is handed in as a variable and named as a secret; as a variable the box holds its value, as a \
             secret it never does, so give one of the two"
        ));
    }
    Ok(Some(room.allow.clone().unwrap_or_default().and(&room.secrets.hosts()).and(&room.requests.hosts())))
}

/// A command that is on record as begun: the record, held open for how it ends, the name the command is kept under
/// there, and when it began.
pub(super) struct Begun {
    pub(super) record: record::Record,
    pub(super) id: String,
    pub(super) since: std::time::Instant,
    /// The file for its exit code, where the command was started and is not waited for: whoever joins a box finds no path
    /// of this machine afterwards.
    pub(super) end: Option<fs::File>,
    /// What it ended with and how many seconds it took, once that is known: the box may go on for others.
    pub(super) came: Option<(i64, f64)>,
}

impl Begun {
    /// Writes the exit code down for whoever asks for it later, once.
    fn ended(&mut self, code: i64) {
        self.came = self.came.or(Some((code, self.since.elapsed().as_secs_f64())));
        if let Some(mut end) = self.end.take() {
            let _ = std::io::Write::write_all(&mut end, code.to_string().as_bytes());
        }
    }
}

/// Writes into a box's record that a command is about to run.
pub(super) fn begins(
    dir: &Path,
    name: &str,
    room: &Room,
    allow: Option<&Allow>,
    command: &[String],
    joined: bool,
    watched: bool,
) -> Result<Begun, String> {
    let id = crate::kept::hash((name, std::process::id(), store::moment()))[..8].to_string();
    let names: Vec<&str> = room.env.iter().map(|(name, _)| name.as_str()).collect();
    let called = std::env::var(CALLED).ok();
    let mut line = json!({"id": id, "called": called, "words": command, "env": names, "ask": room.ask.then_some(true)});
    if joined {
        line["joined"] = json!(true);
    } else {
        let tools: Vec<String> = room.tools.iter().map(|tool| tool.display().to_string()).collect();
        line["as"] = json!(if room.as_root { "root" } else { "user" });
        line["network"] = json!(match (room.network, allow) {
            (true, _) => "all",
            (false, Some(_)) => "hosts",
            (false, None) => "none",
        });
        line["allow"] = json!(allow.map(Allow::written));
        line["values"] = json!(room.secrets.written());
        line["alone"] = json!(room.secrets.alone());
        line["offers"] = json!(room.secrets.offers());
        line["requests"] = json!(room.requests.written());
        line["tools"] = json!(tools);
        line["limits"] = json!({
            "memory_mb": room.limits.memory_mb, "processes": room.limits.processes, "cpus": room.cpus, "disk_mb": room.disk_mb
        });
        if watched {
            line["watched"] = json!(true);
        }
    }
    let kept = record::Record::open(dir).and_then(|mut record| record.note("command", line).map(|()| record));
    let record =
        kept.map_err(|e| format!("{name} keeps a record of its commands, and this one could not be written into it: {e}"))?;
    let end = match called {
        Some(called) => fs::File::create(end_of(dir, Some(&called))).ok(),
        None if std::env::var_os(RACED).is_some_and(|step| step == A_CHECK) => None,
        None => std::env::var_os(STARTED).and_then(|_| fs::File::create(end_of(dir, None)).ok()),
    };
    Ok(Begun { record, id, since: std::time::Instant::now(), end, came: None })
}

/// Writes into a box's record how a command ended, and beside what it said where it was started and not waited for.
pub(super) fn ends(name: &str, mut begun: Begun, how: serde_json::Value) {
    if let Some(code) = how["code"].as_i64() {
        begun.ended(code);
    }
    let seconds = begun.came.map_or_else(|| begun.since.elapsed().as_secs_f64(), |(_, seconds)| seconds);
    let seconds = (seconds * 1000.0).round() / 1000.0;
    let mut line = json!({"id": begun.id, "seconds": seconds});
    if let (Some(line), serde_json::Value::Object(how)) = (line.as_object_mut(), how) {
        line.extend(how);
        if let Some((code, _)) = begun.came {
            line.insert("code".to_string(), code.into());
        }
    }
    if let Err(e) = begun.record.note("ended", line) {
        eprintln!("{name}: how this command ended could not be written into its record: {e}");
    }
}

/// Listens on a port of this machine, at its own address alone, and passes every connection on to a port in the
/// box, for as long as the box's command runs.
pub fn port(name: &str, inside: u16, outside: u16, ready: impl FnOnce(u16)) -> Result<(), String> {
    let found = found(name)?;
    if found.made.alone() {
        return Err(not_alone(name, "no network of its own, so there is no port of it to reach, and it may open none yet"));
    }
    let noted = fs::read_to_string(found.dir.join("cgroup")).map(|cgroup| PathBuf::from(cgroup.trim()));
    let Some(cgroup) = noted.ok().filter(|cgroup| cgroup.exists()) else {
        return Err(format!(
            "{name} is not running a command, and a port of a box is there while one runs; start one with `cardboard exec \
             {name}` first"
        ));
    };
    sandbox::forward(&cgroup, inside, outside, found.made.vm(), |port| {
        keep(&found.dir, name, "port", json!({"inside": inside, "outside": port}));
        ready(port);
    })
}

/// The cgroup that is written down for a box, when it is there.
pub(super) fn noted(dir: &Path) -> Option<PathBuf> {
    fs::read_to_string(dir.join("cgroup")).ok().map(|cgroup| PathBuf::from(cgroup.trim())).filter(|cgroup| cgroup.exists())
}

/// Where a box's sandbox is, while a command runs in it.
pub(super) fn runs(dir: &Path) -> Option<PathBuf> {
    let cgroup = noted(dir)?;
    let Ok(lock) = fs::File::open(dir.join("lock")) else { return Some(cgroup) };
    if !taken(&lock) {
        return Some(cgroup);
    }
    ends_what_was_left(dir);
    None
}

/// Ends what a box still runs though nobody holds it any more: whoever did was killed, and not all of it hears of that.
fn ends_what_nobody_holds(dir: &Path) {
    if noted(dir).is_some() {
        runs(dir);
    }
}

/// Ends what runs in the cgroup that is written down for a box, and lets go of the cgroup.
pub(super) fn ends_what_was_left(dir: &Path) {
    use std::os::unix::fs::MetadataExt;
    let Some(cgroup) = noted(dir) else { return };
    let which = fs::read_to_string(dir.join("cgroup.is")).ok().and_then(|which| which.trim().parse::<u64>().ok());
    let the_same = fs::metadata(&cgroup).is_ok_and(|is| Some(is.ino()) == which);
    let _ = fs::remove_file(dir.join("cgroup"));
    let _ = fs::remove_file(dir.join("cgroup.is"));
    if !the_same {
        return;
    }
    if !cgroup.starts_with("/sys/fs/cgroup") {
        sandbox::Stand::end_what_is_left(&cgroup, &dir.join("home"));
        return;
    }
    let _ = fs::write(cgroup.join("cgroup.kill"), "1");
    let began = std::time::Instant::now();
    let holds = || fs::read_to_string(cgroup.join("cgroup.procs")).is_ok_and(|processes| !processes.trim().is_empty());
    while holds() && began.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = fs::remove_dir(&cgroup);
}

/// Set for the `cardboard exec` that `cardboard start` starts: should a command have got into the box first, this one
/// is not to join it and be waited for.
pub(super) const STARTED: &str = "CARDBOARD_STARTED";

pub(super) fn running_already(name: &str) -> String {
    format!(
        "{name} is running a command already: `cardboard exec {name} -- COMMAND` runs one beside it, and `cardboard stop \
         {name}` ends it"
    )
}

/// Set for the `cardboard exec` of a command that was started under a name of its own: the name.
pub(super) const CALLED: &str = "CARDBOARD_CALLED";

/// A file of a command that was started under a name of its own: what it `said`, the `pid` of the program that runs it,
/// `up`, which holds something until it runs beside others, and `lock`, which whoever starts it holds meanwhile.
fn of_called(dir: &Path, called: &str, file: &str) -> PathBuf {
    dir.join("called").join(format!("{called}.{file}"))
}

/// The file that has the exit code of a command that was started, once it has ended.
fn end_of(dir: &Path, called: Option<&str>) -> PathBuf {
    called.map_or(dir.join("ended"), |called| of_called(dir, called, "ended"))
}

/// Whether it is known how such a command ended: whoever ran it may go on for others that joined.
fn has_ended(dir: &Path, called: Option<&str>) -> bool {
    fs::metadata(end_of(dir, called)).is_ok_and(|end| end.len() > 0)
}

/// What a command ended with that was started with `cardboard start`, once it has ended and where that is known.
pub fn ended_with(name: &str, called: Option<&str>) -> Result<Option<i32>, String> {
    let (file, began) = (end_of(&found(name)?.dir, called), std::time::Instant::now());
    let just_now = || file.metadata().and_then(|is| is.modified()).is_ok() && began.elapsed().as_millis() < 500;
    loop {
        let code = fs::read_to_string(&file).unwrap_or_default();
        if !code.is_empty() || !just_now() {
            return Ok(code.parse().ok());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The program that runs such a command, while it does.
fn runs_called(dir: &Path, called: &str) -> Option<u32> {
    if has_ended(dir, Some(called)) {
        return None;
    }
    sandbox::Stand::still(&dir.join("called"), &format!("{called}.pid")).first().copied()
}

/// The names of the commands that were started under one and still run.
pub(super) fn called_now(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir.join("called")).into_iter().flatten().flatten();
    let names = files.filter_map(|file| file.file_name().to_str()?.strip_suffix(".pid").map(String::from));
    let mut now: Vec<String> = names.filter(|called| runs_called(dir, called).is_some()).collect();
    now.sort();
    now
}

/// The names that commands were started under in a box, also of those that are over.
pub fn called(name: &str) -> Vec<String> {
    let files = found(name).ok().and_then(|found| fs::read_dir(found.dir.join("called")).ok());
    let names = files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| file.file_name().to_str().and_then(|file| file.strip_suffix(".said")).map(String::from));
    let mut all: Vec<String> = names.collect();
    all.sort();
    all
}

/// `cardboard start BOX ...`: a command in the box that goes on when this program has ended. One that is `called`
/// something joins what the box runs already, where it runs something.
pub fn start(name: &str, called: Option<&str>, words: &[String]) -> Result<Option<i32>, String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let found = found(name)?;
    let mut _starting = None;
    if let Some(called) = called {
        store::named("a command", called)?;
        fs::create_dir_all(found.dir.join("called")).map_err(|e| format!("{}: {e}", found.dir.display()))?;
        let lock = fs::File::create(of_called(&found.dir, called, "lock")).map_err(|e| format!("{called}: {e}"))?;
        if !taken(&lock) {
            return Err(format!("a command called {called} is being started in {name} at this moment"));
        }
        _starting = Some(lock);
        if runs_called(&found.dir, called).is_some() {
            return Err(format!("{name} runs a command called {called} already: `cardboard stop {name} {called}` ends it"));
        }
        fs::write(of_called(&found.dir, called, "up"), "not yet").map_err(|e| format!("{called}: {e}"))?;
    } else if runs(&found.dir).is_some() {
        return Err(running_already(name));
    }
    let said = called.map_or(found.dir.join("said"), |called| of_called(&found.dir, called, "said"));
    let _ = fs::remove_file(&said);
    let _ = fs::remove_file(end_of(&found.dir, called));
    let kept = fs::File::create(&said).and_then(|out| Ok((out.try_clone()?, out)));
    let (out, err) = kept.map_err(|e| format!("{}: {e}", said.display()))?;
    let me = sandbox::this_program()?;
    let mut c = Command::new(me);
    c.arg("exec").arg(name).args(words).stdin(Stdio::null()).stdout(out).stderr(err);
    c.env_remove(STARTED).env_remove(CALLED).env_remove(RACED);
    match called {
        Some(called) => c.env(CALLED, called),
        None => c.env(STARTED, "1"),
    };
    // SAFETY: one call that is allowed between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("starting the command: {e}"))?;
    let its = child.id().to_string();
    if let Some(called) = called
        && let Err(e) = fs::write(of_called(&found.dir, called, "pid"), sandbox::Stand::known(child.id()))
    {
        // SAFETY: a signal to this process's own child, which it has not waited for.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
        return Err(format!("{}: {e}", found.dir.display()));
    }
    let joins = || called.is_some_and(|called| fs::read(of_called(&found.dir, called, "up")).is_ok_and(|up| up.is_empty()));
    let held_by_it = || fs::read_to_string(found.dir.join("pid")).is_ok_and(|pid| pid.trim() == its);
    loop {
        let up = joins() || runs(&found.dir).is_some() && held_by_it();
        if up {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let over = child.try_wait().map_err(|e| format!("the command that was started: {e}"))?;
        if over.is_none() && up {
            return Ok(None);
        }
        if let Some(ended) = over {
            return Ok(Some(ended.code().unwrap_or(1)));
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Whether a box is running a command now.
pub fn running(name: &str) -> Result<bool, String> {
    Ok(runs_now(&found(name)?))
}

pub fn runs_now(found: &Found) -> bool {
    runs(&found.dir).is_some()
}

/// The name of its own that the command was started under with which the box began, where it has one.
pub fn began_with(name: &str) -> Result<Option<String>, String> {
    let dir = found(name)?.dir;
    let first = fs::read_to_string(dir.join("pid")).ok().and_then(|pid| pid.trim().parse::<u32>().ok());
    Ok(called_now(&dir).into_iter().find(|called| first.is_some() && runs_called(&dir, called) == first))
}

/// Whether what `said` shows may still become more.
pub fn goes_on(name: &str, called: Option<&str>) -> Result<bool, String> {
    match called {
        Some(called) => Ok(runs_called(&found(name)?.dir, called).is_some()),
        None => {
            let dir = found(name)?.dir;
            if has_ended(&dir, None) {
                return Ok(false);
            }
            let Some(pid) = runs(&dir).and_then(|_| fs::read_to_string(dir.join("pid")).ok()) else { return Ok(false) };
            let (said, open) = (dir.join("said"), fs::read_dir(format!("/proc/{}/fd", pid.trim())));
            let said = fs::canonicalize(&said).unwrap_or(said);
            Ok(open.into_iter().flatten().flatten().any(|file| fs::read_link(file.path()).is_ok_and(|at| at == said)))
        }
    }
}

/// The file that keeps what a command that was started with `cardboard start` has said.
pub fn logs(name: &str, called: Option<&str>) -> Result<PathBuf, String> {
    let dir = found(name)?.dir;
    if let Some(called) = called {
        store::named("a command", called)?;
        let said = of_called(&dir, called, "said");
        return said.exists().then_some(said).ok_or(format!(
            "nothing called {called} was started in {name}: `cardboard start {name} --name {called} -- COMMAND` does that"
        ));
    }
    let said = dir.join("said");
    match said.exists() {
        true => Ok(said),
        false => Err(format!(
            "nothing was started in {name}: `cardboard start {name} -- COMMAND` starts a command and keeps what it says"
        )),
    }
}

/// Ends one command that was started under a name of its own, and leaves what else the box runs: whether it ran.
pub fn stop_called(name: &str, called: &str) -> Result<bool, String> {
    store::named("a command", called)?;
    let found = found(name)?;
    let Some(pid) = runs_called(&found.dir, called) else { return logs(name, Some(called)).map(|_| false) };
    let first = fs::read_to_string(found.dir.join("pid")).is_ok_and(|first| first.trim() == pid.to_string());
    if first && runs(&found.dir).is_some() {
        return Err(format!(
            "{called} was started first, and whatever {name} runs ends with it: `cardboard stop {name}` ends all of it"
        ));
    }
    for seconds in [sandbox::TO_END.as_secs() + 5, 10] {
        // SAFETY: a signal to a process that was found a moment ago to be the one that is meant.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        let began = std::time::Instant::now();
        while began.elapsed() < std::time::Duration::from_secs(seconds) {
            if runs_called(&found.dir, called).is_none() {
                return Ok(true);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    Err(format!("{called} in {name} was told to end twice and has not ended"))
}

/// `cardboard stop BOX`: ends the command a box is running, however it was started.
pub fn stop(name: &str) -> Result<bool, String> {
    let found = found(name)?;
    let lock = fs::File::open(found.dir.join("lock")).ok();
    let idle = || lock.as_ref().is_none_or(nobody_holds);
    if idle() {
        let _ = runs(&found.dir);
        return Ok(false);
    }
    let holder = || -> Option<i32> {
        let pid: i32 = fs::read_to_string(found.dir.join("pid")).ok()?.trim().parse().ok()?;
        let lock = fs::canonicalize(found.dir.join("lock")).ok()?;
        let open = fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
        open.flatten().any(|file| fs::read_link(file.path()).is_ok_and(|at| at == lock)).then_some(pid)
    };
    let waited = |seconds: u64| {
        let began = std::time::Instant::now();
        while began.elapsed() < std::time::Duration::from_secs(seconds) {
            if idle() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    let mut told = false;
    for seconds in [sandbox::TO_END.as_secs() + 5, 10] {
        let Some(pid) = holder() else {
            return match waited(3) {
                true => Ok(told),
                false => Err(format!(
                    "{name} is in use, and by nothing that `cardboard exec {name}` started; try again in a moment"
                )),
            };
        };
        told = true;
        sandbox::parting::end_all(pid);
        if waited(seconds) {
            return Ok(true);
        }
    }
    Err(format!("{name} was told to end twice and has not ended"))
}

/// In a box's folder: the options that what it runs was given, so that another command may ask for the same and join.
const GIVEN: &str = "given";

/// Holds options against what a command takes: whether a box can be entered with them and nothing besides.
pub type Fits = fn(&[String]) -> Result<(), String>;

/// How a command in a box ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Ended {
    /// Its exit code, or 128 and the signal that ended it, or 124 when it went over its time.
    pub code: i32,
    /// Something in the box was stopped or refused for going over a limit meanwhile.
    pub over: bool,
}

/// Whether a box of this kind can be entered with what a command is given.
pub fn takes_it(name: &str, room: &Room) -> Result<(), String> {
    let Found { made, dir, .. } = found(name)?;
    if room.as_root && made.image.is_none() {
        return Err(format!(
            "{name} has no system of its own, and root in a box is root over the box's own system: create it with --image"
        ));
    }
    way_out(room)?;
    if let Some(option) = room.asks.iter().map(|asks| option(asks)).find(|name| made.alone() && NOT_ALONE.contains(name)) {
        return Err(format!(
            "{name} is held by Landlock, and such a box has no network and nothing is asked from inside it yet, and its \
             system is this machine's: leave out {option}"
        ));
    }
    if made.vm() {
        not_for_a_vm(name, room.asks.iter().map(|asks| option(asks)))?;
    }
    if !room.hides.is_empty() {
        let folder = folder(&made)?.ok_or_else(nothing_to_hide)?;
        can_hide(&folder, &room.hides.iter().cloned().collect(), Some((&dir, &made)), made.on_a_copy())?;
    }
    let work = made.work();
    if let Some(tool) = room.tools.iter().find(|tool| tool.starts_with(work) || work.starts_with(tool)) {
        return Err(format!(
            "--tool {}: {name} shows what it works on at {}, and the two would lie over each other; give a folder \
             that is apart from it",
            tool.display(),
            work.display()
        ));
    }
    Ok(())
}

/// How long whoever comes as a box goes is made to wait before it is refused for what it asks, and how often it looks.
const GOES_SOON: std::time::Duration = std::time::Duration::from_secs(1);
const LOOKS_AGAIN: std::time::Duration = std::time::Duration::from_millis(20);

/// How many times a command tries to join a box that is ending what it ran.
const JOINS_MOST: u32 = 300;

/// What came of trying to join what a box runs.
enum Joining {
    Ended(Ended),
    /// The box was about to end: it is asked again, and may be this command's own by then.
    Again,
}

/// The lock on a box, for the command that begins there, or how a command ended that joined what the box runs already.
enum Entered {
    First(fs::File),
    Beside(Ended),
}

/// Runs a command in a box and waits for it.
pub fn run(name: &str, room: &Room, command: &[String]) -> Result<Ended, String> {
    takes_it(name, room)?;
    let Found { dir, made, .. } = found(name)?;
    let cg = groups(name, &dir, &made, room)?;
    let _lock = match entered(name, &dir, &made, room, command)? {
        Entered::First(lock) => lock,
        Entered::Beside(ended) => return Ok(ended),
    };
    if let Some(of) = made.of.as_ref().filter(|of| made.frozen.is_none() && !made.alone() && !of.is_dir()) {
        return Err(format!(
            "{name} works on the folder {}, which is not there any more: put it back. `cardboard unpack {name} --to DIR` writes \
             what the box wrote into another",
            of.display()
        ));
    }
    let waited_for = [STARTED, CALLED, RACED].iter().all(|by| std::env::var_os(by).is_none());
    if room.lets_go
        && waited_for
        && let Some(code) = sandbox::parting::stand_before()
    {
        ends_what_nobody_holds(&dir);
        std::process::exit(code);
    }
    ends_what_was_left(&dir);
    let _ = fs::write(dir.join("pid"), std::process::id().to_string());
    begin(name, &dir, &cg, room, command)
}

/// Where the limits of a box's command are held: a cgroup, or what stands in for one.
fn groups(name: &str, dir: &Path, made: &Made, room: &Room) -> Result<Cgroups, String> {
    let cg = match made.alone() {
        true => {
            sandbox::landlock::there().map_err(lacking)?;
            Cgroups::or_none(dir)?
        }
        false => {
            sandbox::check().map_err(by_landlock)?;
            Cgroups::for_a_box(dir)?
        }
    };
    if !cg.real() && room.cpus.is_some() {
        return Err(format!(
            "this machine gives {name} no cgroup, so nothing can hold it to a share of the processors: leave out --cpus. \
             `cardboard config {name}` shows the options that the box has of its own"
        ));
    }
    Ok(cg)
}

/// Takes the box for a command, or joins what it runs until that command has ended.
fn entered(name: &str, dir: &Path, made: &Made, room: &Room, command: &[String]) -> Result<Entered, String> {
    let lock = fs::File::create(dir.join("lock")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let (began, mut joins_left) = (std::time::Instant::now(), JOINS_MOST);
    let mut nothing_ran_since = began;
    while !taken(&lock) {
        let running = fs::read_to_string(dir.join("cgroup")).ok().map(|c| PathBuf::from(c.trim())).filter(|c| c.exists());
        if let Some(cgroup) = running {
            if let Joining::Ended(ended) = joins(name, dir, made, &cgroup, room, command, (began, joins_left))? {
                return Ok(Entered::Beside(ended));
            }
            joins_left = joins_left.saturating_sub(1);
            nothing_ran_since = std::time::Instant::now();
        } else if nothing_ran_since.elapsed() > std::time::Duration::from_secs(3) {
            return Err(format!("{name} is in use by something that is not a command in it; try again in a moment"));
        }
        std::thread::sleep(LOOKS_AGAIN);
    }
    Ok(Entered::First(lock))
}

/// Joins what a box runs, unless that is about to end. `began` says since when it was tried, and how often it still may be.
fn joins(
    name: &str,
    dir: &Path,
    made: &Made,
    cgroup: &Path,
    room: &Room,
    command: &[String],
    (began, left): (std::time::Instant, u32),
) -> Result<Joining, String> {
    use sandbox::parting::Beside;
    let _beside = match sandbox::parting::beside(dir, std::env::var_os(CALLED).is_some()) {
        Beside::Held(file) => file,
        _ if left > 0 => return Ok(Joining::Again),
        Beside::Ends => return Err(format!("{name} is ending what it ran, which takes long; try again in a moment")),
        Beside::Unknown => {
            return Err(format!(
                "what {name} runs was started by another version of cardboard, which this one can't join: `cardboard stop \
                 {name}` ends it"
            ));
        }
    };
    let has = fs::read(dir.join(GIVEN)).ok().and_then(|given| serde_json::from_slice::<Vec<String>>(&given).ok());
    let has = has.unwrap_or_default();
    if let Some(option) = room.asks.iter().find(|asks| !has.contains(asks)).map(|asks| option(asks)) {
        if began.elapsed() < GOES_SOON {
            return Ok(Joining::Again);
        }
        let why = match option {
            "--secret" | "--secret-only" | "--offer" => "first one's, and a value is given to nobody else",
            _ => "first one's, which was not given the same",
        };
        return Err(format!(
            "{name} is running a command, and another one joins its sandbox: who it is, its limits and its network are the \
             {why}, so leave out {option}"
        ));
    }
    if std::env::var_os(STARTED).is_some() {
        return Err(running_already(name));
    }
    let up = std::env::var(CALLED).ok().map(|called| fs::OpenOptions::new().write(true).open(of_called(dir, &called, "up")));
    let up = up.transpose().map_err(|e| format!("{name}: {e}"))?;
    let settings = made.image.as_deref().map(image::settings).unwrap_or_default();
    if command.is_empty() && has.iter().any(|given| given == "--as-root") && serves_something(&settings.command) {
        let all = sandbox::opened::all(&dir.join("system/top"), &stood_on(made)?.system);
        if image::begins_again(&settings, &all) {
            return Err(format!(
                "{name} runs a command of root's, and the image's own beside it would become a user of its own and begin again, \
                 which goes round for ever in a box, where there is no other user: `cardboard stop {name}`, and start the \
                 image's own by itself, without --as-root"
            ));
        }
    }
    let command = &what_runs(&settings, command)[..];
    if made.vm() && !sandbox::vm::comes_up(&dir.join("ask"), &|| !cgroup.exists()) {
        return Ok(Joining::Again);
    }
    let begun = begins(dir, name, room, None, command, true, false)?;
    let joined = match made.alone() {
        false => {
            let can = |start: &PathBuf| {
                stood_on(made).is_ok_and(|on| sandbox::opened::can_start_in(&on.system, &dir.join("system/top"), start))
            };
            let start = made.start().filter(can);
            let start = start.as_deref().unwrap_or(made.work());
            match made.vm() {
                true => {
                    let note = format!("over-{}", crate::kept::hash((store::now(), std::process::id())));
                    let has = sandbox::bound(&dir.join("cgroup"), sandbox::Bound::Memory).unwrap_or_default();
                    let command = sandbox::vm::joining(start, command, up.is_some(), &note);
                    sandbox::join(cgroup, Path::new("/"), &room.env, &command, room.seconds, up).map(|mut joined| {
                        if sandbox::vm::joined_over(&note) {
                            joined.over_memory = Some(sandbox::vm::less_the_machine(sandbox::Bound::Memory, has));
                        }
                        joined
                    })
                }
                false => sandbox::join(cgroup, start, &room.env, command, room.seconds, up),
            }
        }
        true => joins_alone(dir, made, cgroup, room, command, up).map_err(sandbox::NotJoined::Failed),
    };
    let over = |joined: &sandbox::Joined| [("memory", joined.over_memory.is_some()), ("time", joined.over_time)];
    let line = match &joined {
        Ok(joined) => json!({"code": if joined.over_time { OVER_TIME } else { joined.code }, "over": went(&over(joined))}),
        Err(sandbox::NotJoined::Failed(why)) => json!({"problem": format!("joining {name}: {why}")}),
        Err(sandbox::NotJoined::Gone(why)) => {
            json!({"problem": format!("the box's command ended before this one had joined it: {why}")})
        }
    };
    let problem = line["problem"].as_str().map(String::from);
    ends(name, begun, line);
    let joined = match joined {
        Ok(joined) => joined,
        Err(sandbox::NotJoined::Gone(_)) if left > 0 => return Ok(Joining::Again),
        Err(_) => return Err(problem.unwrap_or_default()),
    };
    if let Some(mb) = joined.over_memory {
        eprintln!("{name} went over its {mb} MB of memory");
    }
    if let Some(ended) = over_its_time(name, room, joined.over_time) {
        return Ok(Joining::Ended(ended));
    }
    Ok(Joining::Ended(Ended { code: joined.code, over: joined.over_memory.is_some() }))
}

/// The same for a box that is held by Landlock.
fn joins_alone(
    dir: &Path,
    made: &Made,
    cgroup: &Path,
    room: &Room,
    command: &[String],
    up: Option<fs::File>,
) -> Result<sandbox::Joined, String> {
    let tools: Vec<PathBuf> =
        fs::read_to_string(dir.join("tools")).ok().and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default();
    let (tools, env) = (&tools[..], &room.env[..]);
    let place = Place {
        layers: &[],
        tools,
        env,
        root: None,
        system: None,
        work: made.work(),
        start: None,
        home: &[],
        caches: &[],
        alone: true,
        vm: None,
    };
    sandbox::landlock::join(cgroup, &place, &dir.join("home"), &dir.join("tmp"), command, room.seconds, up)
}

/// The names of what something went over.
fn went(over: &[(&'static str, bool)]) -> Vec<&'static str> {
    over.iter().filter(|(_, went)| *went).map(|(what, _)| *what).collect()
}

/// How a command ended that took longer than it may, which is said.
fn over_its_time(name: &str, room: &Room, over: bool) -> Option<Ended> {
    let seconds = room.seconds.filter(|_| over)?;
    eprintln!("{name} went over its {}", crate::count::of(seconds as usize, "second"));
    Some(Ended { code: OVER_TIME, over: true })
}

/// What a box's command stands on and sees, made ready.
struct Ready {
    made: Made,
    stands: Stands,
    env: Vec<(String, String)>,
    command: Vec<String>,
    start: Option<PathBuf>,
    caches: Vec<sandbox::Cached>,
    /// The command is the image's own, which the image means root to run, and it is run by somebody else.
    wants_root: bool,
    /// The command is the image's own.
    its_own: bool,
}

/// What is said of an entry point that root is not to begin.
fn goes_round(name: &str) -> String {
    format!(
        "{name}: the image's own command, begun by root, becomes a user of its own and begins again, which goes round for ever \
         in a box, where there is no other user: leave out --as-root. `cardboard config {name}` says whether the box \
         has it as an option of its own"
    )
}

/// Whether an image's own command is more than a shell, which is somebody's to type in.
fn serves_something(command: &[String]) -> bool {
    const SHELLS: [&str; 7] = ["sh", "bash", "ash", "dash", "zsh", "fish", "ksh"];
    const BEFORE_OTHERS: [&str; 3] = ["tini", "dumb-init", "catatonit"];
    let is = |word: &String, one_of: &[&str]| {
        Path::new(word).file_name().and_then(|name| name.to_str()).is_some_and(|name| one_of.contains(&name))
    };
    let mut words = command;
    if words.first().is_some_and(|first| is(first, &BEFORE_OTHERS)) {
        let options = words[1..].iter().take_while(|word| word.starts_with('-')).count();
        words = &words[1 + options..];
    }
    match words {
        [] => false,
        [first, options @ ..] => {
            let of_a_shell = |word: &String| word.starts_with("--") || (word.starts_with('-') && !word.contains('c'));
            let ends_in_a_shell = options.last().is_some_and(|last| is(last, &SHELLS));
            !ends_in_a_shell && !(is(first, &SHELLS) && options.iter().all(of_a_shell))
        }
    }
}

/// The command that is given, or what the image runs when none is, or a shell.
fn what_runs(settings: &crate::fetch::Settings, command: &[String]) -> Vec<String> {
    match (command, &settings.command[..]) {
        ([], []) => vec!["sh".to_string()],
        ([], of_the_image) => of_the_image.to_vec(),
        (given, _) => given.to_vec(),
    }
}

impl Ready {
    fn of(name: &str, dir: &Path, room: &Room, command: &[String]) -> Result<Ready, String> {
        let mut held = found(name)?;
        put_back(dir, &held.made)?;
        let alone = held.made.alone();
        if !alone {
            make_room(&mut held, 0)?;
        }
        let made = held.made;
        let stands = match alone {
            true => Stands { system: vec![], work: vec![], home: vec![] },
            false => stood_on(&made)?,
        };
        if alone {
            let kept = serde_json::to_string(&room.tools).unwrap_or_default();
            fs::write(dir.join("tools"), kept).map_err(|e| format!("{}: {e}", dir.join("tools").display()))?;
        }
        if made.image.is_some() {
            sandbox::starts_anywhere()?;
        }
        let settings = made.image.as_deref().map(image::settings).unwrap_or_default();
        let named = |pair: &String| pair.split_once('=').map(|(name, value)| (name.to_string(), value.to_string()));
        let of_the_image = settings.env.iter().filter_map(named).filter(|(name, _)| name != "HOME");
        let env = of_the_image.chain(room.env.iter().cloned()).collect();
        let its_own = command.is_empty() && serves_something(&settings.command);
        let by_root =
            settings.user.as_deref().is_none_or(|user| ["root", "0"].contains(&user.split(':').next().unwrap_or(user)));
        let begins_again = its_own && {
            let all = sandbox::opened::all(&dir.join("system/top"), &stands.system);
            image::begins_again(&settings, &all)
        };
        if begins_again && room.as_root {
            return Err(goes_round(name));
        }
        let by_root = by_root && !settings.ports.is_empty() && !begins_again;
        let command = what_runs(&settings, command);
        let of_no_folder = its_own && made.of.is_none();
        let start = made.start().or_else(|| of_no_folder.then(|| PathBuf::from("/")));
        let (top, below) = (dir.join("system/top"), &stands.system);
        let starts = start.as_ref().map(|start| sandbox::opened::starts_in(below, &top, start)).transpose()?;
        let start = start.filter(|_| starts == Some(true));
        let caches = shown(dir, &made)?;
        Ok(Ready { made, stands, env, command, start, caches, wants_root: its_own && by_root && !room.as_root, its_own })
    }

    /// The box's own system, where it is on an image.
    fn system(&self, dir: &Path, room: &Room) -> Result<Option<System>, String> {
        let Some(image) = &self.made.image else { return Ok(None) };
        let (layers, top, work) = (self.stands.system.clone(), dir.join("system/top"), dir.join("system/work"));
        sandbox::opened::makes_what_is_named(&layers, &top, &image::named_in_words(image))?;
        let whole = self.its_own;
        let open = match room.as_root || whole {
            true => vec![],
            false => sandbox::opened::ready(&layers, &top, &dir.join("system/open"), &image::open_in_a_box(image)?)?,
        };
        let low =
            |port: &String| port.split('/').next().and_then(|port| port.parse().ok()).is_some_and(|port: u16| port < 1024);
        let low_ports = room.as_root || whole || image::settings(image).ports.iter().any(low);
        Ok(Some(System { layers, top, work, as_root: room.as_root, whole, open, low_ports }))
    }
}

/// Runs the command with which a box begins, for whoever holds the box.
fn begin(name: &str, dir: &Path, cg: &Cgroups, room: &Room, command: &[String]) -> Result<Ended, String> {
    let of_no_shell =
        room.has.iter().filter(|has| !["--secret", "--secret-only", "--offer"].contains(&option(has))).collect::<Vec<_>>();
    let given = serde_json::to_vec(&of_no_shell).map_err(|e| e.to_string())?;
    fs::write(dir.join(GIVEN), given).map_err(|e| format!("{}: {e}", dir.join(GIVEN).display()))?;
    let (allow, ready) = (way_out(room)?, Ready::of(name, dir, room, command)?);
    let (system, command) = (ready.system(dir, room)?, &ready.command[..]);
    let hides = hide(dir, &ready.made, &room.hides)?;
    let mut layers: Vec<&PathBuf> = ready.stands.work.iter().collect();
    hides.iter().for_each(|over_the_folder| layers.insert(1, over_the_folder));
    let vm = ready.made.vm().then(sandbox::vm::there).transpose().map_err(|why| lacking(format!("{name}: {why}")))?;
    let place = Place {
        layers: &layers,
        tools: &room.tools,
        env: &ready.env,
        root: None,
        system: system.as_ref(),
        work: ready.made.work(),
        start: ready.start.as_deref(),
        home: &ready.stands.home,
        caches: &ready.caches,
        alone: ready.made.alone(),
        vm: vm.as_ref(),
    };
    let mut secrets = room.secrets.clone();
    secrets.stand(|variable| sandbox::secret::stand_in_kept(dir, variable))?;
    let listed =
        allow.as_ref().map(|allow| if room.ask { Listed::asking(allow.clone()) } else { Listed::fixed(allow.clone()) });
    let desk = if room.ask { Some(asking::Desk::open(dir)?) } else { None };
    let begun = begins(dir, name, room, allow.as_ref(), command, false, !cg.real())?;
    let (of_box, id, id_of_it) = (dir.to_path_buf(), begun.id.clone(), begun.id.clone());
    let lines: [std::sync::atomic::AtomicUsize; 2] = Default::default();
    let each: std::sync::Arc<sandbox::secret::Each> = std::sync::Arc::new(move |seen: &sandbox::secret::Seen| {
        let answered = seen.answered.is_some();
        if lines[usize::from(answered)].fetch_add(1, std::sync::atomic::Ordering::Relaxed) < REQUESTS_KEPT {
            let line = json!({"id": id, "method": seen.method, "host": seen.host, "path": seen.path,
                "refused": seen.refused, "values": seen.values, "status": seen.answered});
            let _ = record::note(&of_box, if answered { "answered" } else { "request" }, line);
        }
    });
    let ruled = |host: &str| room.requests.names().iter().any(|under| under == host);
    let alone = |host: &str| room.secrets.only_on(host);
    let reads = room.ask && sandbox::secret::readable();
    let (offer, give) = (|name: &str| secrets.offer(name), |name: &str| secrets.give(name));
    let note = dir.join("cgroup");
    let raised = std::sync::Mutex::new((room.limits.memory_mb, room.limits.processes));
    let said = std::env::var_os(STARTED).map(|_| dir.join("said"));
    let in_vm = ready.made.vm();
    let more_disk = std::sync::atomic::AtomicU64::new(0);
    let disk_now = || room.disk_mb.map(|mb| mb.max(more_disk.load(std::sync::atomic::Ordering::Relaxed)));
    let has = |of: sandbox::Bound| match of {
        sandbox::Bound::Disk => Some(disk_now().unwrap_or(sandbox::NO_LIMIT)),
        sandbox::Bound::Cpus if room.cpus.is_none() => Some(sandbox::NO_LIMIT),
        sandbox::Bound::Memory if in_vm => Some(raised.lock().unwrap_or_else(|e| e.into_inner()).0),
        sandbox::Bound::Processes if in_vm => Some(raised.lock().unwrap_or_else(|e| e.into_inner()).1),
        _ => sandbox::bound(&note, of),
    };
    let raise = |of: sandbox::Bound, to: u64| {
        if of == sandbox::Bound::Disk {
            more_disk.fetch_max(to, std::sync::atomic::Ordering::Relaxed);
            return Ok(());
        }
        let mut raised = raised.lock().unwrap_or_else(|e| e.into_inner());
        let now = match of {
            sandbox::Bound::Memory => (raised.0.max(to), raised.1),
            sandbox::Bound::Processes => (raised.0, raised.1.max(to)),
            sandbox::Bound::Disk | sandbox::Bound::Cpus => *raised,
        };
        match in_vm && of != sandbox::Bound::Cpus {
            true if now == *raised => {}
            true => sandbox::raise_a_machine(&note, of, (room.limits.memory_mb, now.0, now.1))?,
            false => sandbox::raise(&note, of, to)?,
        }
        *raised = now;
        Ok(())
    };
    // SAFETY: asks about an open file.
    let end = if unsafe { libc::isatty(2) } == 1 { "\r\n" } else { "\n" };
    let notice = |text: &str| {
        use std::io::Write as _;
        let _ = write!(std::io::stderr(), "{text}{end}");
    };
    let keeping = std::sync::Mutex::new(());
    let keep_more = |words: &[String]| {
        let _one = keeping.lock().unwrap_or_else(|e| e.into_inner());
        entered_with_more(dir, name, words, room.fits)
    };
    let most = |of: sandbox::Bound| match of {
        sandbox::Bound::Memory if in_vm => Some(sandbox::vm::most_mb().max(room.limits.memory_mb)),
        sandbox::Bound::Cpus if in_vm => Some(sandbox::vm::Shape::of(&room.limits, room.cpus, true, false).processors),
        _ => None,
    };
    let held = desk.as_ref().zip(listed.as_ref()).map(|(desk, listed)| asking::Held {
        desk,
        of_box: dir,
        name,
        command: &id_of_it,
        listed,
        ruled: &ruled,
        alone: &alone,
        rules: &room.requests,
        reads,
        has: &has,
        raise: &raise,
        offer: &offer,
        give: &give,
        notice: &notice,
        keep: &keep_more,
        answers: &room.answers,
        most: &most,
    });
    let answers = |words: &[String], waits: &dyn Fn() -> bool| match &held {
        Some(held) => asking::serve(held, words, waits),
        None => (2, "nobody is there to ask".to_string()),
    };
    let tries = |place: &str, waits: &dyn Fn() -> bool| {
        if let Some(held) = &held {
            asking::tried(held, place, waits)
        }
    };
    let begun = std::sync::Mutex::new(begun);
    let late = std::sync::Mutex::new(None);
    let parted = |code: i32, over_time: bool| {
        *late.lock().unwrap_or_else(|e| e.into_inner()) = over_its_time(name, room, over_time);
        begun.lock().unwrap_or_else(|e| e.into_inner()).ended(code.into());
        if [STARTED, CALLED].iter().any(|by| std::env::var_os(by).is_some()) {
            sandbox::parting::lets_go_of_its_ends();
        } else if !sandbox::parting::go_on_alone(code) {
            notice(&format!("{name}: the command has ended with exit code {code}, and this waits for those that joined it"));
        }
    };
    let means = Means {
        parted: Some(&parted),
        limits: &room.limits,
        cpus: room.cpus,
        disk_mb: room.disk_mb,
        more_disk: Some(&more_disk),
        said: said.as_deref(),
        network: room.network,
        allow: listed.as_ref(),
        log: None,
        secrets: Some(&secrets),
        rules: Some(&room.requests),
        asked: held.is_some().then_some(&answers),
        tried: held.is_some().then_some(&tries),
        gently: true,
        seconds: room.seconds,
        passing: room.passing,
        each: Some(&each),
    };
    let done = sandbox::stay(cg, &place, dir, &means, command);
    let line = done.as_ref().map_or_else(|why| json!({"problem": why}), |done| ended_line(done, cg.real()));
    ends(name, begun.into_inner().unwrap_or_else(|e| e.into_inner()), line);
    let done = done?;
    let (memory_mb, processes) = *raised.lock().unwrap_or_else(|e| e.into_inner());
    says_what_came(name, &done, (memory_mb, processes, disk_now()));
    if ready.wants_root && (1..127).contains(&done.code) && !done.over_time {
        eprintln!(
            "{name}: the image's own command, which it means root to run, ended with {}; --as-root runs it so",
            done.code
        );
    }
    let late = late.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(ended) = late.or_else(|| over_its_time(name, room, done.over_time)) {
        return Ok(ended);
    }
    Ok(Ended { code: done.code, over: done.over_memory || done.over_processes || done.over_disk })
}

/// What a record says of how the command with which a box began ended.
fn ended_line(done: &sandbox::Stayed, counted_by_the_kernel: bool) -> serde_json::Value {
    let over = [
        ("memory", done.over_memory),
        ("processes", done.over_processes),
        ("disk", done.over_disk),
        ("time", done.over_time),
    ];
    let counted = &done.counted;
    json!({
        "code": if done.over_time { OVER_TIME } else { done.code },
        "cpu_seconds": counted_by_the_kernel.then_some(done.cpu_ms as f64 / 1000.0),
        "memory_mb": done.memory_mb,
        "over": went(&over),
        "hosts": {"allowed": done.allowed, "refused": done.refused},
        "values": counted.values,
        "kept_back": (counted.kept_back > 0).then_some(counted.kept_back),
        "kept_back_named": counted.kept_back_named,
        "closed": counted.closed,
        "not_taken": counted.not_taken,
    })
}

/// Tells whoever waited for a command which limits it went over, which hosts it asked for in vain and what became of the
/// values it was to use.
fn says_what_came(name: &str, done: &sandbox::Stayed, (memory_mb, processes, disk_mb): (u64, u64, Option<u64>)) {
    if done.over_memory {
        eprintln!("{name} went over its {memory_mb} MB of memory");
    }
    if done.over_processes {
        eprintln!("{name} went over its {}", crate::count::of(processes as usize, "process"));
    }
    if let Some(mb) = disk_mb.filter(|_| done.over_disk) {
        match done.hides {
            false => eprintln!("{name} went over its {mb} MB of disk"),
            true => eprintln!(
                "{name} has a folder that can't be read, so nobody can say whether it keeps to its {mb} MB of disk; \
                 make it readable with a command that is given no --disk"
            ),
        }
    }
    if !done.refused.is_empty() {
        eprintln!("{name} asked for hosts it may not reach: {}", done.refused.join(", "));
    }
    for line in &done.told {
        eprintln!("{name}: {line}");
    }
}

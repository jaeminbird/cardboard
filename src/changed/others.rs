//! What of a box's work other programs than git run by themselves, as soon as its folder is opened or something is committed
//! there: the settings of editors and agents, the hooks that a repository was given, and a repository without a `.git`.

use super::git::is_there_already;
use super::*;
use std::process::{Command, Stdio};

/// Folders and files that set up a program which runs what they name without being told to.
const RUN: [&str; 28] = [
    ".vscode",
    ".vscode-insiders",
    ".vscodium",
    ".idea",
    ".fleet",
    ".zed",
    ".helix",
    ".devcontainer",
    ".devcontainer.json",
    ".claude",
    ".mcp.json",
    ".codex",
    ".cursor",
    ".gemini",
    ".windsurf",
    ".continue",
    ".opencode",
    "opencode.json",
    "opencode.jsonc",
    ".exrc",
    ".vimrc",
    ".nvimrc",
    ".nvim.lua",
    ".husky",
    ".pre-commit-config.yaml",
    ".lefthook",
    ".overcommit.yml",
    ".git-hooks",
];

/// The names of a manager of hooks, which takes its settings in one of many forms.
const HOOKS: [&str; 4] = ["lefthook", ".lefthook", "lefthook-local", ".lefthook-local"];
const FORMS: [&str; 5] = ["yml", "yaml", "toml", "json", "jsonc"];

/// How many links are followed on the way to one place, and how deep repositories are looked for that no change is near.
const LINKS_MOST: usize = 32;
const DEEP: usize = 2;

/// The places of a folder where its own programs look, besides those that have such a name: where the links with such a name
/// lead, and where the repositories in it have their hooks, each with the links on the way.
struct Elsewhere(BTreeSet<PathBuf>);

impl Elsewhere {
    fn of(into: &Path, changes: &[Change]) -> Elsewhere {
        let Ok(top) = fs::canonicalize(into) else { return Elsewhere(BTreeSet::new()) };
        let near = changes.iter().flat_map(|change| change.path.ancestors().skip(1)).map(Path::to_path_buf);
        let mut folders: BTreeSet<PathBuf> = near.collect();
        let mut next = vec![PathBuf::new()];
        for _ in 0..=DEEP {
            let below = next.iter().flat_map(|folder| folders_in(&top, folder)).collect();
            folders.extend(std::mem::replace(&mut next, below));
        }
        let root = Path::new("/");
        let everywhere = says(root, &["config", "--get", "core.hooksPath"])
            .or_else(|| says(root, &["config", "--get-regexp", "^includeif\\."]))
            .is_some();
        let (mut all, of_git) = (BTreeSet::new(), [".git", "HEAD", "objects", "refs"]);
        for folder in &folders {
            let (here, mut has) = (top.join(folder), [false; 4]);
            for entry in fs::read_dir(&here).into_iter().flatten().flatten() {
                let (name, is) = (entry.file_name(), entry.file_type());
                if is_named(&name) {
                    all.extend(links_in(&entry.path(), DEEP).iter().flat_map(|link| on_the_way(&top, link)));
                }
                if let Some(at) = of_git.iter().position(|one| name == *one) {
                    has[at] = true;
                    if at == 0 && is.is_ok_and(|is| is.is_dir()) {
                        all.extend(hooks_in(&top, &entry.path().join("hooks"), false));
                    }
                }
            }
            let git = if has[0] { here.join(".git") } else { here.clone() };
            let of_one = has[0] || has[1..].iter().all(|part| *part);
            if of_one && !has[0] {
                all.extend(hooks_in(&top, &here.join("hooks"), false));
            }
            if folder.as_os_str().is_empty() || of_one && (everywhere || sets_hooks(&git)) {
                all.extend(hooks(&here).into_iter().flat_map(|hooks| hooks_in(&top, &hooks, true)));
            }
        }
        for change in changes.iter().filter(|change| change.how != How::Deleted && change.path.ends_with("config")) {
            let of = change.path.parent().map(|git| if git.ends_with(".git") { git.parent().unwrap_or(git) } else { git });
            let (of, settings) = (top.join(of.unwrap_or(root)), change.after.as_deref().filter(|after| names_hooks(after)));
            let at = settings
                .and_then(Path::to_str)
                .and_then(|file| says(&top, &["config", "--file", file, "--type=path", "--get", "core.hooksPath"]));
            all.extend(at.into_iter().flat_map(|at| hooks_in(&top, &of.join(at), true)));
        }
        Elsewhere(all.iter().map(|place| plain(place)).collect())
    }

    /// The place that a path lies in, or that lies in what is at this path.
    fn of_path(&self, path: &Path) -> Option<&PathBuf> {
        let (path, lone) = (plain(path), path.components().count() == 1 && path.extension().is_none());
        self.0.iter().find(|place| match place.as_os_str().is_empty() {
            true => lone,
            false => path.starts_with(place) || place.starts_with(&path),
        })
    }
}

/// A path by which two are the same where they differ in how they are capitalized alone, as on a disk of Windows.
fn plain(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

/// A path itself where it is a link, and the links in it where it is a folder, so many folders deep.
fn links_in(at: &Path, deep: usize) -> Vec<PathBuf> {
    let Ok(is) = at.symlink_metadata() else { return vec![] };
    if is.file_type().is_symlink() {
        return vec![at.to_path_buf()];
    }
    let below = fs::read_dir(at).ok().filter(|_| is.is_dir() && deep > 0).into_iter().flatten().flatten();
    below.flat_map(|entry| links_in(&entry.path(), deep - 1)).collect()
}

/// The places by which hooks come to be run that lie in this folder: where links in it lead, and where it lies itself if that
/// `is_told` and not where git looks by itself.
fn hooks_in(top: &Path, hooks: &Path, is_told: bool) -> Vec<PathBuf> {
    let real = fs::canonicalize(hooks).unwrap_or_else(|_| hooks.to_path_buf());
    let itself = is_told.then(|| hooks.to_path_buf());
    itself.into_iter().chain(links_in(&real, 1)).flat_map(|at| on_the_way(top, &at)).collect()
}

fn is_file(at: &Path) -> bool {
    at.symlink_metadata().is_ok_and(|is| is.is_file())
}

/// Whether the settings of a repository may say where its hooks are: they name that, or lie somewhere else.
fn sets_hooks(git: &Path) -> bool {
    is_file(git) || is_file(&git.join("config.worktree")) || names_hooks(&git.join("config"))
}

/// Whether a file of settings names where hooks are, or another file that may.
fn names_hooks(config: &Path) -> bool {
    let text = if is_file(config) { fs::read(config).unwrap_or_default().to_ascii_lowercase() } else { vec![] };
    let names = |word: &[u8]| text.windows(word.len()).any(|one| one == word);
    names(b"hookspath") || names(b"include")
}

/// The folders in a folder in which a repository may be.
fn folders_in(top: &Path, folder: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(top.join(folder)).into_iter().flatten().flatten();
    let may = all.filter(|entry| entry.file_type().is_ok_and(|is| is.is_dir()));
    may.map(|entry| entry.file_name())
        .filter(|name| name != ".git" && name != "node_modules")
        .map(|name| folder.join(name))
        .collect()
}

/// The places in a folder by which a path leads to where it ends, whether or not that is there: each link on the way, and
/// the end.
fn on_the_way(top: &Path, to: &Path) -> Vec<PathBuf> {
    let (mut at, mut all, mut links) = (PathBuf::from("/"), vec![], 0);
    let mut next: Vec<std::ffi::OsString> = parts(to);
    while let Some(part) = next.pop() {
        if part == ".." {
            at.pop();
            continue;
        }
        at.push(&part);
        if let Some(leads) = fs::read_link(&at).ok().filter(|_| links < LINKS_MOST) {
            links += 1;
            all.push(at.clone());
            at.pop();
            if leads.is_absolute() {
                at = PathBuf::from("/");
            }
            next.extend(parts(&leads));
        }
    }
    all.push(at);
    all.into_iter().filter_map(|at| at.strip_prefix(top).ok().map(Path::to_path_buf)).collect()
}

/// What a path is made of, the last first.
fn parts(path: &Path) -> Vec<std::ffi::OsString> {
    use std::path::Component::{Normal, ParentDir};
    let named = path.components().filter(|part| matches!(part, Normal(_) | ParentDir));
    named.map(|part| part.as_os_str().to_os_string()).rev().collect()
}

fn is_named(name: &std::ffi::OsStr) -> bool {
    let workspace = Path::new(name).extension().is_some_and(|kind| kind.eq_ignore_ascii_case("code-workspace"));
    let of_hooks = || {
        let (stem, form) = (Path::new(name).file_stem(), Path::new(name).extension());
        let one_of = |part: Option<&std::ffi::OsStr>, all: &[&str]| {
            part.is_some_and(|part| all.iter().any(|one| part.eq_ignore_ascii_case(one)))
        };
        one_of(stem, &HOOKS) && one_of(form, &FORMS)
    };
    workspace || RUN.iter().any(|one| name.eq_ignore_ascii_case(one)) || of_hooks()
}

/// What git says in a folder, where it says anything.
fn says(folder: &Path, words: &[&str]) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut git = Command::new("git");
    let mut said = git.arg("-C").arg(folder).args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?.stdout;
    said.pop_if(|last| *last == b'\n');
    (!said.is_empty()).then(|| OsString::from_vec(said).into())
}

/// Where git looks for the hooks of the repository that a folder is in, when it was told to look elsewhere than in `.git`.
fn hooks(folder: &Path) -> Option<PathBuf> {
    let at = says(folder, &["config", "--type=path", "--get", "core.hooksPath"])?;
    if at.is_absolute() {
        return Some(at);
    }
    let top = says(folder, &["rev-parse", "--show-toplevel"]);
    Some(top.or_else(|| says(folder, &["rev-parse", "--absolute-git-dir"]))?.join(at))
}

/// Whether git takes a folder for a repository without a `.git`, by what `is_there` says of a path.
fn is_bare(top: &Path, is_there: &dyn Fn(&Path) -> bool) -> bool {
    let has = |part: &str| is_there(&top.join(part));
    has("HEAD") && (has("objects") && has("refs") || has("commondir"))
}

/// Which of these changes put something in a folder that a program outside may run without being told to, and that the folder
/// does not hold already, and which delete what that would take the place of: each with what it is told as. `before` is what was
/// left out before for that reason, which a folder that was changed since may not show any more.
pub fn run_by_others(
    changes: &[Change],
    into: Option<&Path>,
    before: &BTreeMap<PathBuf, PathBuf>,
) -> BTreeMap<PathBuf, PathBuf> {
    const SETS: [&str; 3] = ["config", "config.worktree", "commondir"];
    let here = |at: &Path| into.is_some_and(|into| into.join(at).symlink_metadata().is_ok());
    let elsewhere = into.map_or(Elsewhere(BTreeSet::new()), |into| Elsewhere::of(into, changes));
    let of = |deleted: bool| changes.iter().filter(move |change| (change.how == How::Deleted) == deleted);
    let gone: BTreeSet<PathBuf> = of(true).map(|change| plain(&change.path)).collect();
    let made: BTreeSet<PathBuf> = of(false).flat_map(|change| change.path.ancestors()).map(plain).collect();
    let is_there = |at: &Path| made.contains(&plain(at)) || !gone.contains(&plain(at)) && here(at);
    let called = |at: &Path, names: &[&str]| {
        at.file_name().is_some_and(|name| names.iter().any(|one| name.eq_ignore_ascii_case(one)))
    };
    let hooks_of_one = |path: &Path| path.ancestors().find(|at| called(at, &["hooks"])).map(Path::to_path_buf);
    let sets_a_bare_one = |path: &Path| {
        let sets = if called(path, &SETS) { Some(path.to_path_buf()) } else { hooks_of_one(path) };
        sets.filter(|sets| sets.parent().is_some_and(|top| is_bare(top, &is_there)))
    };
    let finishes_a_bare_one = |path: &Path| {
        let top = path.ancestors().find(|at| called(at, &["HEAD", "objects", "refs"])).and_then(Path::parent)?;
        let is_set = || SETS.iter().chain(&["hooks"]).any(|name| here(&top.join(name)));
        (is_bare(top, &is_there) && !is_bare(top, &here) && is_set()).then(|| top.to_path_buf())
    };
    let named = |path: &Path| path.iter().position(is_named).map(|at| path.iter().take(at + 1).collect::<PathBuf>());
    let elsewhere = |path: &Path| {
        let place = elsewhere.of_path(path)?.components().count();
        Some(path.iter().take(place.max(1)).collect::<PathBuf>())
    };
    let whose = |path: &Path| {
        let now = named(path).or_else(|| elsewhere(path)).or_else(|| sets_a_bare_one(path));
        now.or_else(|| finishes_a_bare_one(path)).or_else(|| before.get(path).cloned())
    };
    let mut held = BTreeMap::new();
    for change in of(false).filter(|change| !is_gits(&change.path)) {
        let whose = whose(&change.path).filter(|_| !into.is_some_and(|into| is_there_already(change, into)));
        let told = whose.map(|whose| if whose.as_os_str().is_empty() { change.path.clone() } else { whose });
        held.extend(told.map(|told| (change.path.clone(), told)));
    }
    let tops: BTreeSet<PathBuf> = held.values().chain(held.keys()).cloned().collect();
    for change in of(true).filter(|change| !is_gits(&change.path)) {
        let whose = change.path.ancestors().find(|at| tops.contains(*at)).map(Path::to_path_buf);
        let whose = whose.or_else(|| before.get(&change.path).filter(|_| here(&change.path)).cloned());
        held.extend(whose.map(|whose| (change.path.clone(), whose)));
    }
    held
}

/// What these are told as, the nearest to the top first.
pub fn told_as(held: &BTreeMap<PathBuf, PathBuf>) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = held.values().cloned().collect::<BTreeSet<_>>().into_iter().collect();
    all.sort_by_key(|path| path.components().count());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, how: How) -> Change {
        Change { how, folder: false, path: path.into(), before: None, after: None }
    }

    #[test]
    fn what_is_run_by_others_is_known_by_its_name_at_any_depth_and_not_when_it_is_deleted() {
        let nowhere = Some(Path::new("/no/such/folder"));
        let changes = [
            change("a/.VSCode/tasks.json", How::Added),
            change(".claude/hooks/x", How::Changed),
            change(".idea/x", How::Deleted),
            change("my.code-workspace", How::Added),
            change("LeftHook.toml", How::Added),
            change("lefthook.go", How::Added),
            change("src/vscode/x", How::Added),
            change(".git/hooks/pre-commit", How::Added),
            change(".github/workflows/ci.yml", How::Added),
            change("bare/HEAD", How::Added),
            change("bare/objects/ab", How::Added),
            change("bare/config", How::Added),
        ];
        let held = run_by_others(&changes, nowhere, &BTreeMap::new());
        let named = |path: &str| held.contains_key(Path::new(path));
        assert_eq!(held.len(), 4, "{held:?}");
        assert!(
            named("a/.VSCode/tasks.json")
                && named(".claude/hooks/x")
                && named("my.code-workspace")
                && named("LeftHook.toml")
        );
        let whole = [&changes[..], &[change("bare/refs/heads/main", How::Added)]].concat();
        assert!(
            run_by_others(&whole, nowhere, &BTreeMap::new()).contains_key(Path::new("bare/config")),
            "it is a repository now"
        );
        let told = told_as(&held);
        assert_eq!(told, [".claude", "LeftHook.toml", "my.code-workspace", "a/.VSCode"].map(PathBuf::from));
    }
}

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

/// Names that begin so are of a manager of hooks, which takes its settings in one of many forms.
const BEGIN: [&str; 4] = ["lefthook.", ".lefthook.", "lefthook-local.", ".lefthook-local."];

/// How many links are followed from one that has such a name.
const LINKS_MOST: usize = 16;

/// The places of a folder where its own programs look, besides those that have such a name: where the links with such a name
/// lead, and where the repositories in it have their hooks.
struct Elsewhere(BTreeSet<PathBuf>);

impl Elsewhere {
    fn of(into: &Path, changes: &[Change]) -> Elsewhere {
        let Ok(top) = fs::canonicalize(into) else { return Elsewhere(BTreeSet::new()) };
        let folders: BTreeSet<&Path> = changes.iter().flat_map(|change| change.path.ancestors().skip(1)).collect();
        let mut all = BTreeSet::new();
        for folder in folders.into_iter().chain([Path::new("")]) {
            let mut a_repository = folder.as_os_str().is_empty();
            for entry in fs::read_dir(top.join(folder)).into_iter().flatten().flatten() {
                let name = entry.file_name();
                a_repository |= name == ".git";
                if is_named(&name) && entry.file_type().is_ok_and(|is| is.is_symlink()) {
                    all.extend(leads_through(&top, &folder.join(name)));
                }
            }
            if a_repository {
                let hooks = hooks(&top.join(folder)).unwrap_or_default();
                let real = fs::canonicalize(&hooks).ok();
                let within = [Some(hooks), real].into_iter().flatten();
                all.extend(within.filter_map(|at| at.strip_prefix(&top).ok().map(straight)));
            }
        }
        Elsewhere(all)
    }

    /// Whether a path lies in such a place, or is what such a place lies in.
    fn has(&self, path: &Path) -> bool {
        let at_the_top = || path.components().count() == 1 && path.extension().is_none();
        self.0.iter().any(|place| match place.as_os_str().is_empty() {
            true => at_the_top(),
            false => path.starts_with(place) || place.starts_with(path),
        })
    }
}

/// A path with no `.` and no `..` in it.
fn straight(path: &Path) -> PathBuf {
    let mut all = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => _ = all.pop(),
            std::path::Component::CurDir => {}
            other => all.push(other),
        }
    }
    all
}

/// The places in a folder to which a link in it leads, each link on the way followed by its words, whether or not anything
/// is there yet.
fn leads_through(top: &Path, link: &Path) -> Vec<PathBuf> {
    let (mut at, mut all) = (link.to_path_buf(), vec![]);
    for _ in 0..LINKS_MOST {
        let Ok(to) = fs::read_link(top.join(&at)) else { break };
        let to = straight(&top.join(at.parent().unwrap_or(Path::new(""))).join(to));
        let Ok(within) = to.strip_prefix(top) else { break };
        at = within.to_path_buf();
        all.push(at.clone());
    }
    let real = fs::canonicalize(top.join(link)).ok();
    all.extend(real.and_then(|real| real.strip_prefix(top).ok().map(Path::to_path_buf)));
    all
}

fn is_named(name: &std::ffi::OsStr) -> bool {
    let workspace = Path::new(name).extension().is_some_and(|kind| kind.eq_ignore_ascii_case("code-workspace"));
    let begins = |with: &&str| {
        name.to_str().and_then(|name| name.get(..with.len())).is_some_and(|begins| begins.eq_ignore_ascii_case(with))
    };
    workspace || RUN.iter().any(|one| name.eq_ignore_ascii_case(one)) || BEGIN.iter().any(|with| begins(&with))
}

/// Where git looks for the hooks of the repository that a folder is in, when it was told to look elsewhere than in `.git`.
fn hooks(folder: &Path) -> Option<PathBuf> {
    let asks = |words: &[&str]| {
        let mut git = Command::new("git");
        let said = git.arg("-C").arg(folder).args(words).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let said = String::from_utf8_lossy(&said.stdout).trim_end_matches('\n').to_string();
        (!said.is_empty()).then(|| PathBuf::from(said))
    };
    let at = asks(&["config", "--type=path", "--get", "core.hooksPath"])?;
    match at.is_absolute() {
        true => Some(at),
        false => asks(&["rev-parse", "--show-toplevel"]).map(|top| top.join(at)),
    }
}

/// Whether git takes a folder for a repository without a `.git`, by what `is_there` says of a path.
fn is_bare(top: &Path, is_there: &dyn Fn(&Path) -> bool) -> bool {
    let has = |part: &str| is_there(&top.join(part));
    has("HEAD") && (has("objects") && has("refs") || has("commondir"))
}

/// Which of these changes put something in a folder that a program outside may run without being told to, and that the folder
/// does not hold already.
pub fn run_by_others(changes: &[Change], into: Option<&Path>) -> BTreeSet<PathBuf> {
    const SETS: [&str; 3] = ["config", "config.worktree", "commondir"];
    let here = |at: &Path| into.is_some_and(|into| into.join(at).symlink_metadata().is_ok());
    let elsewhere = into.map_or(Elsewhere(BTreeSet::new()), |into| Elsewhere::of(into, changes));
    let gone: BTreeSet<&Path> =
        changes.iter().filter(|change| change.how == How::Deleted).map(|change| change.path.as_path()).collect();
    let made: BTreeSet<&Path> =
        changes.iter().filter(|change| change.how != How::Deleted).flat_map(|change| change.path.ancestors()).collect();
    let is_there = |at: &Path| made.contains(at) || !gone.contains(at) && here(at);
    let called = |at: &Path, names: &[&str]| {
        at.file_name().is_some_and(|name| names.iter().any(|one| name.eq_ignore_ascii_case(one)))
    };
    let sets_a_bare_one = |path: &Path| {
        let hooks = path.ancestors().find(|at| called(at, &["hooks"]));
        let sets = if called(path, &SETS) { Some(path) } else { hooks };
        sets.and_then(Path::parent).is_some_and(|top| is_bare(top, &is_there))
    };
    let finishes_a_bare_one = |path: &Path| {
        let part = path.ancestors().find(|at| called(at, &["HEAD", "objects", "refs"]));
        part.and_then(Path::parent).is_some_and(|top| {
            let is_set = || SETS.iter().chain(&["hooks"]).any(|name| here(&top.join(name)));
            is_bare(top, &is_there) && !is_bare(top, &here) && is_set()
        })
    };
    let runs = |change: &&Change| {
        let path = change.path.as_path();
        change.how != How::Deleted
            && !is_gits(path)
            && (path.iter().any(is_named) || elsewhere.has(path) || sets_a_bare_one(path) || finishes_a_bare_one(path))
            && !into.is_some_and(|into| is_there_already(change, into))
    };
    changes.iter().filter(runs).map(|change| change.path.clone()).collect()
}

/// The same with each that lies in a folder of settings told by that folder, the nearest to the top first.
pub fn told_by_their_folder(paths: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
    let folder = |path: &PathBuf| {
        let at = path.iter().position(is_named);
        at.map_or_else(|| path.clone(), |at| path.iter().take(at + 1).collect::<PathBuf>())
    };
    let mut all: Vec<PathBuf> = paths.iter().map(folder).collect::<BTreeSet<_>>().into_iter().collect();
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
            change("src/vscode/x", How::Added),
            change(".git/hooks/pre-commit", How::Added),
            change(".github/workflows/ci.yml", How::Added),
            change("bare/HEAD", How::Added),
            change("bare/objects/ab", How::Added),
            change("bare/config", How::Added),
        ];
        let held = run_by_others(&changes, nowhere);
        let named = |path: &str| held.contains(Path::new(path));
        assert_eq!(held.len(), 4, "{held:?}");
        assert!(
            named("a/.VSCode/tasks.json")
                && named(".claude/hooks/x")
                && named("my.code-workspace")
                && named("LeftHook.toml")
        );
        let whole = [&changes[..], &[change("bare/refs/heads/main", How::Added)]].concat();
        assert!(run_by_others(&whole, nowhere).contains(Path::new("bare/config")), "it is a repository now");
        let told = told_by_their_folder(&held);
        assert_eq!(told, [".claude", "LeftHook.toml", "my.code-workspace", "a/.VSCode"].map(PathBuf::from));
    }
}

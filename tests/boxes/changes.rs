//! What a box changed, as a list and as a patch, and its work taken into a folder.

use super::*;

#[test]
fn what_a_box_changed_is_listed_and_comes_out_as_a_patch() {
    let dir = base("changed");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    fs::create_dir_all(repo.join("src")).unwrap();
    for (file, text) in [("src/a", "one\ntwo\nthree\n"), ("src/b", "to be deleted\n"), ("kept", "as it was\n")] {
        fs::write(repo.join(file), text).unwrap();
    }
    assert!(Command::new("git").args(["init", "-q"]).arg(&repo).status().unwrap().success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    assert_eq!(said(&["status", "a"]), ("nothing was changed".into(), Some(0)));

    // A file changed, one added, one deleted, and something installed. A command that changes nothing adds nothing,
    // and neither does what the sandbox lays into the box's system for itself.
    assert_eq!(probe(&["write", "/work/src/a", "one\n2\nthree\n"]), "written");
    assert_eq!(probe(&["write", "/work/new", "new\n"]), "written");
    assert_eq!(probe(&["remove", "/work/src/b"]), "removed");
    assert_eq!(probe(&["read", "/work/kept"]), "as it was");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    let first = "added    /usr/bin/tool\nadded    /work/new\nchanged  /work/src/a\ndeleted  /work/src/b";
    assert_eq!(said(&["status", "a"]).0, first);
    let for_a_program = "{\"how\":\"added\",\"path\":\"/usr/bin/tool\"}\n{\"how\":\"added\",\"path\":\"/work/new\"}\n\
                         {\"how\":\"changed\",\"path\":\"/work/src/a\"}\n{\"how\":\"deleted\",\"path\":\"/work/src/b\"}";
    assert_eq!(said(&["status", "a", "--json"]).0, for_a_program);
    // Sealed by a mark it is the same list. What is written after the mark is told apart from what came before.
    assert_eq!(said(&["tape", "a"]).0, "a@1");
    assert_eq!(said(&["status", "a"]).0, first);
    assert_eq!(probe(&["write", "/work/new", "newer\n"]), "written");
    assert_eq!(probe(&["write", "/work/src/b", "back\n"]), "written");
    assert_eq!(said(&["status", "a", "1"]).0, "changed  /work/new\nadded    /work/src/b");
    assert_eq!(said(&["status", "a", "0", "1"]).0, first);
    // Since it was created: a file that was deleted and written again is one that changed.
    let all = "added    /usr/bin/tool\nadded    /work/new\nchanged  /work/src/a\nchanged  /work/src/b";
    assert_eq!(said(&["status", "a"]).0, all);

    // The work as a patch, which applies to a copy of the folder and makes of it what the box holds. What the
    // box's system gained is no part of it, and is said beside it.
    let o = cardboard(&dir, &["diff", "a"]);
    assert!(o.status.success(), "{}", err(&o));
    let patch = out(&o);
    let read = |patch: &str| -> String { patch.split_inclusive('\n').filter(|line| !line.starts_with("index ")).collect() };
    let begins = "diff --git a/new b/new\nnew file mode 100644\n--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+newer\n\
                  diff --git a/src/a b/src/a\n--- a/src/a\n+++ b/src/a\n";
    assert!(read(&patch).starts_with(begins), "{patch}");
    assert!(err(&o).starts_with("1 file of the box's system changed too"), "{}", err(&o));
    let copy = dir.join("copy");
    assert!(Command::new("cp").arg("-r").arg(&repo).arg(&copy).status().unwrap().success());
    let mut apply = Command::new("git");
    apply.args(["apply", "-"]).current_dir(&copy).stdin(std::process::Stdio::piped());
    let mut apply = apply.spawn().expect("the test applies the patch with git");
    std::io::Write::write_all(&mut apply.stdin.take().unwrap(), patch.as_bytes()).unwrap();
    assert!(apply.wait().unwrap().success());
    let holds = |file: &str| fs::read_to_string(copy.join(file)).unwrap();
    assert_eq!(
        (holds("src/a"), holds("src/b"), holds("new")),
        ("one\n2\nthree\n".into(), "back\n".into(), "newer\n".into())
    );
    assert_eq!(holds("kept"), "as it was\n");
    // The patch of what came after the mark alone.
    let later = out(&cardboard(&dir, &["diff", "a", "1"]));
    let begins = "diff --git a/new b/new\n--- a/new\n+++ b/new\n@@ -1 +1 @@\n-new\n+newer\ndiff --git a/src/b b/src/b\n";
    assert!(read(&later).starts_with(begins), "{later}");
    // The folder itself was never written to.
    assert_eq!(fs::read_to_string(repo.join("src/a")).unwrap(), "one\ntwo\nthree\n");

    // Gone back to the mark, what was sealed on the way is on another branch: nothing leads from it to now.
    assert!(said(&["restore", "a", "1"]).0.ends_with("What it held before is saved as mark 2"));
    assert_eq!(said(&["status", "a", "1"]), ("nothing was changed".into(), Some(0)));
    assert_eq!(said(&["status", "a", "1", "2"]).0, "changed  /work/new\nadded    /work/src/b");
    for (words, why) in [
        (vec!["status", "a", "2"], "mark 2 of a does not lead up to what it holds now"),
        (vec!["status", "a", "2", "1"], "mark 2 of a does not lead up to mark 1"),
        (vec!["status", "a", "9"], "a has no mark 9"),
        (vec!["diff", "a", "first"], "is not the number of a mark"),
        (vec!["diff", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // A patch is of a box that stands still. What changed can be listed while a command runs.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    let (text, code) = said(&["diff", "a"]);
    assert!(code == Some(4) && text.contains("a is running a command; ask for its patch once it has ended"), "{text}");
    assert_eq!(said(&["status", "a", "1"]), ("nothing was changed".into(), Some(0)));
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_boxes_work_is_taken_into_its_folder_or_into_another() {
    let dir = base("taken");
    let (linux, repo, other) = (dir.join("linux"), dir.join("repo"), dir.join("other"));
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a"), "as it was\n").unwrap();
    assert!(Command::new("cp").arg("-r").arg(&repo).arg(&other).status().unwrap().success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let probe = |words: &[&str]| inside(&dir, "a", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    // Work in the box: a file changed, one made in a new folder, one deleted, and something installed.
    assert_eq!(probe(&["write", "/work/src/a", "by the box\n"]), "written");
    assert_eq!(probe(&["write", "/work/new", "new\n"]), "written");
    assert_eq!(probe(&["remove", "/work/said"]), "removed");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(said(&["tape", "a"]).0, "a@1");
    assert_eq!(probe(&["write", "/work/later", "after the mark\n"]), "written");

    // Into another folder, which is then what the box's work is, and the box's own folder is as it was.
    let holds = |folder: &Path, file: &str| fs::read_to_string(folder.join(file)).ok();
    let taken = format!("unpacked a into {}: 3 files written, 1 deleted", other.display());
    assert_eq!(said(&["unpack", "a", "--to", other.to_str().unwrap()]), (taken, Some(0)));
    assert_eq!((holds(&other, "src/a").as_deref(), holds(&other, "new").as_deref()), (Some("by the box\n"), Some("new\n")));
    assert_eq!((holds(&other, "later").as_deref(), holds(&other, "said")), (Some("after the mark\n"), None));
    assert_eq!(
        (holds(&repo, "src/a").as_deref(), holds(&repo, "said").as_deref()),
        (Some("as it was\n"), Some("from the folder\n"))
    );
    // What came up to the mark alone, into the box's own folder. Then nothing of that differs any more, the box
    // still holds what it held, and what came after the mark and what was installed are left.
    let taken = format!("unpacked a into {}: 2 files written, 1 deleted", repo.display());
    assert_eq!(said(&["unpack", "a", "0", "1"]), (taken, Some(0)));
    assert_eq!(
        (holds(&repo, "src/a").as_deref(), holds(&repo, "said"), holds(&repo, "later")),
        (Some("by the box\n"), None, None)
    );
    assert_eq!(said(&["status", "a"]).0, "added    /usr/bin/tool\nadded    /work/later");
    assert_eq!((probe(&["read", "/work/src/a"]), probe(&["there", "/work/said"])), ("by the box".into(), "false".into()));
    assert!(!repo.join("usr").exists() && !other.join("usr").exists());

    assert!(cardboard(&dir, &["create", "plain"]).status.success());
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    for (words, why) in [
        (vec!["unpack", "a"], "a is running a command; unpack its work once it has ended"),
        (vec!["unpack", "plain"], "plain works on no folder of yours, so say where its work is to go"),
        (vec!["unpack", "plain", "--to", "/no/such/folder"], "/no/such/folder is no folder; make it first"),
        (vec!["unpack", "plain", "--into", "x"], "don't know `--into`"),
        (vec!["unpack", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["rm", "a", "plain"]).status.success());
}

#[test]
fn a_box_on_a_frozen_copy_of_a_folder_does_not_see_what_the_folder_becomes() {
    let dir = base("frozen");
    let repo = dir.join("repo");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/lib"), "as it was\n").unwrap();
    fs::write(repo.join(".hidden"), "hidden\n").unwrap();
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    let sees = |name: &str, line: &str| inside(&dir, name, &[], &["sh", "-c", line]).0;
    let folder = repo.to_str().unwrap();
    let (_, told, code) = all(&["create", "none", "--frozen"]);
    assert!(code == Some(4) && told.contains("name the folder with --dir"), "{told}");
    // A folder that holds the store itself would be copied into its own copy, and is not copied at all.
    let (_, told, code) = all(&["create", "none", "--dir", dir.to_str().unwrap(), "--frozen"]);
    assert!(code == Some(4) && told.contains("holds cardboard's own store"), "{told}");
    assert!(
        !dir.join("data/cardboard/layers").exists()
            || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().next().is_none()
    );
    assert_eq!(all(&["create", "a", "--dir", folder, "--frozen"]).0, "created: a\n");
    let listed: serde_json::Value = serde_json::from_str(&all(&["list", "--json"]).0).unwrap();
    assert_eq!((listed["of"].as_str(), listed["frozen"].as_bool()), (Some(folder), Some(true)));
    assert!(all(&["list"]).0.contains(&format!("with a copy of {folder} at /work")));

    // The folder goes on changing out here: a file is written again, one is made and one is deleted.
    fs::write(repo.join("src/lib"), "changed out here\n").unwrap();
    fs::write(repo.join("new"), "made out here\n").unwrap();
    fs::remove_file(repo.join("said")).unwrap();
    // The box holds it as it was when the box was created, hidden files too.
    let as_it_was = "as it was\nfrom the folder\nhidden\nnothing new";
    let reads = "cat /work/src/lib /work/said /work/.hidden; test -e /work/new || echo nothing new";
    assert_eq!(sees("a", reads), as_it_was);
    // What the box writes is its own and is listed against the copy, and a fork stands on the same copy.
    assert_eq!(sees("a", "echo from the box > /work/src/lib && echo made > /work/made && echo done"), "done");
    assert_eq!(all(&["status", "a"]).0, "added    /work/made\nchanged  /work/src/lib\n");
    assert_eq!(all(&["fork", "a", "b"]).2, Some(0));
    assert_eq!(
        sees("b", "cat /work/src/lib /work/said; test -e /work/new || echo nothing new"),
        "from the box\nfrom the folder\nnothing new"
    );
    let store = dir.join("data/cardboard/layers");
    let layers = || fs::read_dir(&store).unwrap().count();
    // The copy and the mark the fork was made at.
    assert_eq!(layers(), 2);
    // Taken out, the box's work is written into the folder as it is now: what the box did not touch stays as it is.
    assert_eq!(all(&["unpack", "a"]).2, Some(0));
    let holds = |file: &str| fs::read_to_string(repo.join(file)).ok();
    assert_eq!((holds("src/lib").as_deref(), holds("made").as_deref()), (Some("from the box\n"), Some("made\n")));
    assert_eq!((holds("new").as_deref(), holds("said")), (Some("made out here\n"), None));
    // The copy stays for as long as a box stands on it, and goes with the last one that does.
    assert_eq!(all(&["rm", "a"]).2, Some(0));
    assert_eq!(sees("b", "cat /work/said"), "from the folder");
    assert!(all(&["audit", "b"]).0.contains(&format!("a copy of {folder} at /work, as it was then")));
    // What was left in the store by a clearing that was cut short, and by a copy whose maker is gone, goes at the
    // next clearing. A copy that is being made by a program that is still there stays: no box knows it yet.
    let (gone, dead) = (store.join(".gone-0123456789abcdef"), store.join(".making-0123456789abcdef"));
    let live = store.join(".making-fedcba9876543210");
    for left in [&gone, &dead, &live] {
        fs::create_dir_all(left.join("work")).unwrap();
        fs::write(left.join("work/file"), "left").unwrap();
    }
    // Whoever makes a layer holds its folder for as long as that takes, as this test holds one here.
    let held = fs::File::open(&live).unwrap();
    // SAFETY: an open folder of this test's own.
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&held), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    assert_eq!(all(&["rm", "b"]).2, Some(0));
    assert!(!gone.exists() && !dead.exists() && live.join("work/file").exists());
    assert_eq!(layers(), 1);
}

#[test]
fn a_folder_that_a_box_made_or_removed_is_listed_and_taken_out_with_its_work() {
    let dir = base("folders");
    let repo = dir.join("repo");
    fs::create_dir_all(repo.join("old/deep")).unwrap();
    fs::write(repo.join("old/deep/file"), "x\n").unwrap();
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["create", "a", "--dir", repo.to_str().unwrap()]).0, "created: a\n");
    // A folder with nothing in it is made, one with a file in it, and a folder is removed with all it held.
    let does = "mkdir -p /work/build/out /work/src && echo x > /work/src/new && rm -r /work/old && echo done";
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", does]).0, "done");
    // The empty folder is named for itself, the removed one too, and the one with a file by its file.
    let listed = "added    /work/build/out/\ndeleted  /work/old/\ndeleted  /work/old/deep/file\nadded    /work/src/new\n";
    assert_eq!(all(&["status", "a"]).0, listed);
    let for_a_program = all(&["status", "a", "--json"]).0;
    assert!(
        for_a_program.starts_with("{\"how\":\"added\",\"path\":\"/work/build/out/\",\"folder\":true}\n"),
        "{for_a_program}"
    );
    // A patch carries the files, and says which folders it does not carry.
    let (patch, beside, _) = all(&["diff", "a"]);
    assert!(patch.contains("+++ b/src/new") && patch.contains("--- a/old/deep/file"), "{patch}");
    assert!(
        beside.contains("build/out/ is a folder that was made and holds nothing, which a patch does not carry"),
        "{beside}"
    );
    assert!(beside.contains("old/ is a folder that was removed, which a patch does not carry"), "{beside}");
    // Sealed by a mark it is the same list, and taken out the folder is what the box holds.
    assert_eq!(all(&["tape", "a"]).0, "a@1\n");
    assert_eq!(all(&["status", "a", "0", "1"]).0, listed);
    assert_eq!(all(&["unpack", "a"]).2, Some(0));
    assert!(repo.join("build/out").is_dir() && !repo.join("old").exists() && repo.join("src/new").is_file());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

/// The two places a person applies a patch in: the top of a repository in which the box has committed, and a folder
/// below the top, where git reads a patch in its own form from the top and passes over it without a word.
#[test]
fn a_patch_out_of_a_box_is_applied_by_git_at_the_top_of_a_repository_and_below_it() {
    let dir = base("patched");
    let repo = dir.join("project");
    // The folder below the top holds one of its own name, whose files git takes for its own without `-p1`.
    for file in ["sub/said", "sub/sub/said"] {
        fs::create_dir_all(repo.join(file).parent().unwrap()).unwrap();
        fs::write(repo.join(file), "one\n").unwrap();
    }
    let git = |at: &Path, line: &str| {
        let whole = format!("export GIT_CONFIG_GLOBAL=/dev/null; {line}");
        let o = Command::new("sh").args(["-c", &whole]).current_dir(at).output().unwrap();
        assert!(o.status.success(), "{line}: {}", err(&o));
        out(&o)
    };
    git(&repo, "git init -q . && git add -A && git -c user.name=x -c user.email=x commit -qm one");
    for (name, at, file) in [("top", repo.clone(), "sub/said"), ("below", repo.join("sub"), "sub/said")] {
        assert!(cardboard(&dir, &["create", name, "--dir", at.to_str().unwrap()]).status.success());
        let commits = "git -c user.name=x -c user.email=x commit -qam two";
        let line = format!("echo two >> {file}; echo new > new; test {name} = below || {commits}");
        assert_eq!(inside(&dir, name, &[], &["sh", "-c", &line]), (String::new(), Some(0)));
        let o = cardboard(&dir, &["diff", name]);
        assert_eq!(err(&o).contains("of git's own changed too, in .git"), name == "top", "{}", err(&o));
        fs::write(dir.join("patch"), &o.stdout).unwrap();
        assert_eq!(err(&o).contains("apply this in it with `git apply -p1`"), name == "below", "{}", err(&o));
        git(&at, &format!("git apply -p1 '{}'", dir.join("patch").display()));
        assert_eq!(fs::read_to_string(at.join(file)).unwrap(), "one\ntwo\n", "{name}");
        assert_eq!(fs::read_to_string(at.join("new")).unwrap(), "new\n", "{name}");
        git(&repo, "git checkout -q . && git clean -qfd");
        assert!(cardboard(&dir, &["rm", name]).status.success());
    }
}

/// A hook or a setting that a box wrote would run outside it, with the next `git` that is typed there.
#[test]
fn what_git_would_run_is_not_taken_out_of_a_box_unasked() {
    let dir = base("git-settings");
    for (name, boundary) in [("spaces", &[][..]), ("landlock", &["--boundary", "landlock"])] {
        let repo = dir.join(name);
        fs::create_dir(&repo).unwrap();
        let git = |words: &[&str]| {
            let mut c = Command::new("git");
            c.args(["-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "init.defaultBranch=main"]).args(words);
            let o = c.current_dir(&repo).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
            assert!(o.status.success(), "{words:?}: {}", err(&o));
            out(&o).trim().to_string()
        };
        git(&["init", "-q", "."]);
        fs::write(repo.join("said"), "one\n").unwrap();
        git(&["add", "said"]);
        git(&["commit", "-qm", "first"]);
        let folder = repo.to_str().unwrap();
        assert!(cardboard(&dir, &[&["create", name, "--dir", folder][..], boundary].concat()).status.success());
        let ran = dir.join(format!("{name}-ran"));
        let work = format!(
            "export GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@example.com GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@example.com
             echo two > said; git commit -qam second && git branch other && mkdir -p .git/hooks
             printf '#!/bin/sh\\ntouch {0}\\n' > .git/hooks/post-checkout; chmod +x .git/hooks/post-checkout
             printf '[core]\\n\\tfsmonitor = \"touch {0}; false\"\\n' >> .git/config",
            ran.display()
        );
        let (said, code) = inside(&dir, name, &[], &["sh", "-c", &work]);
        assert!(code == Some(0) || !boundary.is_empty(), "{said}");
        let before = fs::read_to_string(repo.join(".git/config")).unwrap();
        let o = cardboard(&dir, &["unpack", name]);
        assert!(o.status.success(), "{}", err(&o));
        assert!(
            err(&o).contains(".git/config, .git/hooks/post-checkout. --git-settings unpacks it too, and"),
            "{}",
            err(&o)
        );
        assert_eq!(git(&["log", "--format=%s"]), "second\nfirst");
        assert_eq!((git(&["status", "--short"]), git(&["checkout", "-q", "other"])), (String::new(), String::new()));
        git(&["checkout", "-q", "main"]);
        git(&["fsck", "--strict"]);
        assert!(!ran.exists() && !repo.join(".git/hooks/post-checkout").exists());
        assert_eq!(fs::read_to_string(repo.join(".git/config")).unwrap(), before);
        let o = cardboard(&dir, &["unpack", name, "--git-settings"]);
        assert!(o.status.success() && !err(&o).contains("left out"), "{}", err(&o));
        assert!(repo.join(".git/hooks/post-checkout").exists(), "{name}: what was left out is still there to be taken");
        assert_ne!(fs::read_to_string(repo.join(".git/config")).unwrap(), before);
        assert!(cardboard(&dir, &["rm", name]).status.success());
    }
}

/// Whatever is done with git in a box, git says the same of the folder once it was taken, or nothing was taken.
#[test]
fn git_says_the_same_outside_as_in_the_box() {
    let dir = base("git-same");
    // Git tidies up behind a commit by itself, and what is copied here by `cp` would vanish under it.
    let who = "export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=maintenance.auto GIT_CONFIG_VALUE_0=false
               export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@example.com GIT_EDITOR=true
               export GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@example.com GIT_ALLOW_PROTOCOL=file\n";
    let begin = "git init -q -b main . && for n in 1 2 3; do echo $n > f$n; git add .; git commit -qm c$n; done
                 git branch side HEAD~1; git checkout -q side; echo s > f3; git add .; git commit -qm side; git checkout -q main
                 git init -q -b main ../part 2> /dev/null; (cd ../part; echo p > p; git add .; git commit -qm part)
                 git submodule --quiet add ../part config; git commit -qm submodule";
    let look = "git log --all --format='%H %s %D' | sort; git status --porcelain=v2 --branch; git status | head -3
                git stash list; git reflog | head -20; git fsck --strict 2>&1; git submodule status --recursive";
    let taken = [
        (
            "true",
            "git commit -qam x --allow-empty; git commit -q --amend -m y; git tag t; git branch b; git gc -q --prune=now",
        ),
        ("true", "echo z > f1; git stash -q; git merge side -m m || true"),
        ("true", "git merge side || true; echo both > f3; git add f3; git commit -qm merged; git repack -adq"),
        ("git rebase side || true", "echo both > f3; git add f3; git rebase --continue"),
        ("git rebase side || true", "git rebase --abort"),
        ("git bisect start HEAD HEAD~3", "git bisect reset"),
        ("true", "git bisect start HEAD HEAD~3"),
        ("true", "git update-index --split-index; echo q > q; git add q"),
        ("git refs migrate --ref-format=reftable", "echo q > q; git add q; git commit -qm q"),
        ("true", "cd config && echo q > q && git add q && git commit -qm q && git branch config && git gc -q --prune=now"),
        ("true", "echo v > f1; git merge --autostash side || true"),
        ("git worktree add -q ../tree side", "git worktree prune; git commit -q --allow-empty -m w"),
    ];
    let torn = [
        ("true", "git rebase side || true", "is of a rebase"),
        ("true", "git cherry-pick side HEAD~1 || true", "is of a rebase"),
        ("true", "git refs migrate --ref-format=reftable", "is kept in another way"),
        ("true", "git submodule --quiet add \"file://$PWD\" again", "submodule or a worktree"),
        ("true", "git worktree add -q tree side", "submodule or a worktree"),
        ("true", "mkdir evil; mv .git/refs evil/refs; ln -s ../evil/refs .git/refs", "is a link in what git keeps"),
        ("true", "ln -s ../evil .git/modules/objects", "is a link in what git keeps"),
        ("true", "mkdir sub; echo 'gitdir: ../evil' > sub/.git", "leads git to a repository elsewhere"),
        ("git refs migrate --ref-format=reftable", "git refs migrate --ref-format=files", "is kept in another way"),
        ("true", "rm -rf .git", "a repository that the box deleted"),
    ];
    let cases = taken
        .iter()
        .map(|(before, does)| (*before, *does, None))
        .chain(torn.iter().map(|(before, does, why)| (*before, *does, Some(*why))));
    let cases: Vec<_> = cases.enumerate().collect();
    let (dir, begin, look) = (&dir, &begin, &look);
    std::thread::scope(|all| {
        for some in cases.chunks(cases.len().div_ceil(4)) {
            all.spawn(move || {
                for (n, (before, does, torn)) in some {
                    let (name, repo) = (format!("g{n}"), dir.join(format!("g{n}/repo")));
                    fs::create_dir_all(&repo).unwrap();
                    let here = |words: &str| {
                        let o =
                            Command::new("sh").args(["-c", &format!("{who}{words}")]).current_dir(&repo).output().unwrap();
                        format!("{}{}", out(&o), err(&o)).trim().to_string()
                    };
                    here(&format!("{begin}\n{before}"));
                    let was = here(look);
                    assert!(
                        cardboard(dir, &["create", &name, "--dir", repo.to_str().unwrap(), "--same-path"]).status.success()
                    );
                    let both = |words: &str| {
                        let o = cardboard(dir, &["exec", &name, "--", "sh", "-c", &format!("{who}{words}")]);
                        format!("{}{}", out(&o), err(&o)).trim().to_string()
                    };
                    let did = both(does);
                    let inside = both(look);
                    assert!(!was.is_empty() && inside != was || torn.is_some(), "{does}: did nothing: {did}");
                    let o = cardboard(dir, &["unpack", &name]);
                    match torn {
                        None => {
                            assert!(o.status.success(), "{does}: {}", err(&o));
                            assert_eq!(here(look), inside, "{does}\n{did}\n{}", err(&o));
                        }
                        Some(why) => {
                            assert!(o.status.code() == Some(4) && err(&o).contains(why), "{does}: {}\n{did}", err(&o));
                            assert_eq!(here(look), was, "{does}: something was written");
                        }
                    }
                    assert!(cardboard(dir, &["rm", &name]).status.success());
                }
            });
        }
    });
}

/// What somebody commits, stages or stashes in the folder while a box works is still there after a take, or nothing
/// was taken and it says why; and a box that knows of it takes its work out.
#[test]
fn what_was_done_with_git_in_the_folder_meanwhile_is_not_lost() {
    let dir = base("git-meanwhile");
    // Git tidies up behind a commit by itself, and what is copied here by `cp` would vanish under it.
    let who = "export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=maintenance.auto GIT_CONFIG_VALUE_0=false
               export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@example.com GIT_EDITOR=true
               export GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@example.com\n";
    let commit = |file: &str| format!("echo {file} > {file}; git add {file}; git commit -qm {file}");
    let sh = |at: &Path, words: &str| {
        let o = Command::new("sh").args(["-c", &format!("{who}{words}")]).current_dir(at).output().unwrap();
        assert!(o.status.success(), "{words}: {}", err(&o));
        out(&o).trim().to_string()
    };
    let gone = "would take a branch off a commit that the box does not know";
    let half = "goes on from a commit that your folder never had";
    let into_empty = "a repository that your folder does not have";
    std::thread::scope(|all| {
        for (kind, more) in [
            ("plain", vec!["--same-path"]),
            ("frozen", vec!["--same-path", "--frozen"]),
            ("landlock", vec!["--boundary", "landlock"]),
        ] {
            let (dir, sh, commit) = (&dir, &sh, &commit);
            all.spawn(move || {
                let put_up = |case: &str| {
                    let (name, repo) = (format!("{kind}-{case}"), dir.join(format!("{kind}-{case}")).join("repo"));
                    fs::create_dir_all(&repo).unwrap();
                    sh(&repo, &format!("git init -q -b main .; {}; {}; git branch old", commit("a"), commit("b")));
                    match case {
                        "given" => drop(sh(&repo, "git gc -q --prune=now")),
                        "popped" => drop(sh(&repo, "echo 1 > a; git stash -q")),
                        _ => {}
                    }
                    let mut words = vec!["create", &name, "--dir", repo.to_str().unwrap()];
                    words.extend(&more);
                    assert!(cardboard(dir, &words).status.success());
                    (name, repo)
                };
                let inside = |name: &str, words: &str| {
                    let o = cardboard(dir, &["exec", name, "--", "sh", "-c", &format!("{who}{words}")]);
                    assert!(o.status.success(), "{kind}: {words}: {}", err(&o));
                };
                let take = |words: &[&str], why: Option<&str>| {
                    let o = cardboard(dir, &[&["unpack"], words].concat());
                    match why {
                        None => assert!(o.status.success(), "{kind}: take {words:?}: {}", err(&o)),
                        Some(why) => {
                            assert!(o.status.code() == Some(4) && err(&o).contains(why), "{kind}: {words:?}: {}", err(&o))
                        }
                    }
                };
                let whole = |repo: &Path| {
                    let said = sh(repo, "git fsck --strict 2>&1; git log --oneline --all | wc -l");
                    assert!(!said.contains("missing") && !said.contains("broken"), "{kind}: {said}");
                };

                let (name, repo) = put_up("gc");
                inside(&name, "git gc -q --prune=now");
                sh(&repo, &commit("own"));
                let own = sh(&repo, "git rev-parse main");
                take(&[&name], Some(gone));
                assert_eq!(sh(&repo, "git rev-parse main"), own);
                take(&[&name, "--git-settings"], None);
                whole(&repo);
                assert_eq!(sh(&repo, "git cat-file -t $0 || true".replace("$0", &own).as_str()), "commit");

                // What the box packed away is its own all the same, also where a file of the folder's would lie over it.
                for (case, own, boxs) in [
                    ("packed-branch", commit("own"), commit("box")),
                    ("packed-stash", "echo 1 > a; git stash -q; echo 2 > a; git stash -q".into(), "echo 3 > a; git stash -q".into()),
                ] {
                    let (name, repo) = put_up(case);
                    inside(&name, "git gc -q --prune=now; git pack-refs --all");
                    take(&[&name], None);
                    sh(&repo, &own);
                    let stands = || sh(&repo, "git rev-parse main; git stash list; git reflog");
                    let before = stands();
                    inside(&name, &format!("{boxs}; git gc -q --prune=now; git pack-refs --all"));
                    // A box over the folder itself has the folder's stashes under its own.
                    let sees_it = kind == "plain" && case == "packed-stash";
                    take(&[&name], (!sees_it).then_some("that the box does not know"));
                    match sees_it {
                        true => assert_eq!(sh(&repo, "git stash list | wc -l"), "3"),
                        false => assert_eq!(stands(), before, "{kind}: {case}"),
                    }
                    whole(&repo);
                }

                // A stash that the box saw and took is no loss, from a mark either.
                if kind == "plain" {
                    let (name, repo) = put_up("popped");
                    inside(&name, "echo 1 > new");
                    assert!(cardboard(dir, &["tape", &name]).status.success());
                    inside(&name, "git stash pop -q");
                    take(&[&name, "1"], None);
                    assert_eq!(sh(&repo, "git stash list | wc -l; cat a"), "0\n1");
                    whole(&repo);
                }

                // What the box packed away and gave already is no news, and covers nothing of the folder's.
                let (name, repo) = put_up("given");
                inside(&name, &format!("{}; git gc -q --prune=now", commit("one")));
                take(&[&name], None);
                sh(&repo, &commit("own"));
                inside(&name, "echo more > plain");
                take(&[&name], None);
                assert_eq!(sh(&repo, "git log -1 --format=%s main; cat plain"), "own\nmore");
                whole(&repo);

                let (name, repo) = put_up("turns");
                inside(&name, &commit("one"));
                take(&[&name], None);
                inside(&name, &format!("{}; git branch -D old", commit("two")));
                take(&[&name], None);
                assert_eq!(sh(&repo, "git log --format=%s main | tr '\\n' ' '"), "two one b a");
                sh(&repo, &commit("own"));
                take(&[&name], (kind != "landlock").then_some(gone));
                inside(&name, &commit("three"));
                take(&[&name], Some(gone));
                assert_eq!(sh(&repo, "git log -1 --format=%s main"), "own");
                whole(&repo);

                let (name, repo) = put_up("between");
                sh(&repo, &commit("own"));
                inside(&name, "echo box > new");
                take(&[&name], None);
                inside(&name, &commit("one"));
                take(&[&name], (kind != "plain").then_some(gone));
                assert!(sh(&repo, "git log --format=%s main").contains("own"), "{kind}");

                let (name, repo) = put_up("cleared");
                inside(&name, &commit("one"));
                take(&[&name], None);
                sh(&repo, "git reset -q --hard HEAD~1; git reflog expire --expire=now --all; git gc -q --prune=now");
                inside(&name, &commit("two"));
                take(&[&name], None);
                assert_eq!(sh(&repo, "git log --format=%s main | tr '\\n' ' '"), "two one b a", "{kind}");
                whole(&repo);

                if kind != "landlock" {
                    let (name, repo) = put_up("from-a-mark");
                    inside(&name, "echo box > new");
                    assert!(cardboard(dir, &["tape", &name]).status.success());
                    inside(&name, &commit("one"));
                    sh(&repo, &format!("{}; cp -a . ../try", commit("own")));
                    take(&[&name, "1"], Some(gone));
                    let other = repo.join("../try");
                    take(&[&name, "--to", other.to_str().unwrap()], Some(gone));
                    sh(&repo, "git gc -q --prune=now");
                    take(&[&name, "1"], Some(gone));
                    assert_eq!(sh(&repo, "git log -1 --format=%s main; git -C ../try log -1 --format=%s main"), "own\nown");
                }

                let (name, repo) = put_up("part");
                sh(&repo, &format!("mkdir part; cd part; git init -q -b main .; {}", commit("p")));
                let other = format!("{name}-2");
                let mut words = vec!["create", &other, "--dir", repo.to_str().unwrap()];
                words.extend(&more);
                assert!(cardboard(dir, &words).status.success());
                inside(&other, "rm -rf part");
                sh(&repo.join("part"), &commit("own"));
                take(&[&other], Some("may hold what the box does not know"));
                assert_eq!(sh(&repo.join("part"), "git log -1 --format=%s"), "own");

                let (name, repo) = put_up("detached");
                sh(&repo, &format!("git checkout -q --detach; {}; git checkout -q main", commit("own")));
                let own = sh(&repo, "git rev-parse HEAD@{1}");
                if kind != "plain" {
                    inside(&name, &commit("one"));
                    take(&[&name], None);
                    assert!(sh(&repo, "git log -g --format=%H HEAD").contains(&own), "{kind}: the reflog names it no more");
                    assert_eq!(sh(&repo, "git log -1 --format=%s main"), "one");
                }

                let (name, repo) = put_up("staged");
                if kind != "plain" {
                    sh(&repo, "echo own > own; git add own; sleep 0.05");
                    inside(&name, "echo box > new; git add new");
                    take(&[&name], None);
                    assert_eq!(sh(&repo, "git status --porcelain"), "A  own\n?? new", "{kind}");
                }

                let (name, repo) = put_up("looked-at");
                inside(&name, "echo box > new; git add new; git tag v1; git branch another");
                sh(&repo, "touch -d 2001-01-01 a b; git status > /dev/null");
                take(&[&name], None);
                assert_eq!(sh(&repo, "git status --porcelain"), "A  new", "{kind}: git looked at the folder meanwhile");

                let (name, repo) = put_up("tagged");
                if kind != "plain" {
                    sh(&repo, "echo own > own; git add own");
                    inside(&name, "echo box > new; git add new; git tag v1; git branch another");
                    take(&[&name], None);
                    assert_eq!(sh(&repo, "git status --porcelain; git tag"), "A  own\n?? new\nv1", "{kind}");
                }

                let (name, repo) = put_up("less");
                sh(&repo, "git init -q part; cd part; git commit -q --allow-empty -m p");
                let other = format!("{name}-2");
                let mut words = vec!["create", &other, "--dir", repo.to_str().unwrap()];
                words.extend(&more);
                assert!(cardboard(dir, &words).status.success());
                inside(&other, "echo box > new");
                assert!(cardboard(dir, &["tape", &other]).status.success());
                inside(&other, "rm -rf part; git branch -D old");
                take(&[&other, "1"], None);
                assert!(!repo.join("part/.git/HEAD").exists() && sh(&repo, "git branch") == "* main", "{kind}");

                let (name, repo) = put_up("tag-from-a-mark");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, "git tag v1; git branch -D old");
                take(&[&name, "1"], Some("goes on from a commit that your folder does not have"));
                take(&[&name], None);
                sh(&repo, "git gc -q --prune=now");
                inside(&name, "git tag v2");
                take(&[&name, "1"], None);
                assert_eq!(sh(&repo, "git tag | tr '\\n' ' '"), "v1 v2", "{kind}");
                whole(&repo);

                let (name, repo) = put_up("said-tag");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, "git tag -a v1 -m said");
                take(&[&name, "1"], Some("goes on from a commit that your folder does not have"));
                take(&[&name, "0", "1"], None);
                take(&[&name, "1"], None);
                assert_eq!(sh(&repo, "git log -1 --format=%s v1"), "one", "{kind}");
                let (name, repo) = put_up("another-branch");
                inside(&name, &format!("git checkout -q -b topic; {}; git checkout -q main", commit("one")));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, &format!("git checkout -q topic; {}", commit("two")));
                take(&[&name, "1"], Some("goes on from a commit that your folder does not have"));
                take(&[&name], None);
                assert_eq!(sh(&repo, "git log --format=%s topic | tr '\\n' ' '"), "two one b a", "{kind}");
                let (name, repo) = put_up("merge-from-a-mark");
                sh(&repo, "git checkout -q old; echo x > a; git commit -qam x; git checkout -q main");
                let other = format!("{name}-2");
                let mut words = vec!["create", &other, "--dir", repo.to_str().unwrap()];
                words.extend(&more);
                assert!(cardboard(dir, &words).status.success());
                inside(&other, "echo y > a; git commit -qam y");
                assert!(cardboard(dir, &["tape", &other]).status.success());
                inside(&other, "git merge -q old || true; test -e .git/MERGE_HEAD");
                take(&[&other, "1"], None);
                assert!(!repo.join(".git/MERGE_HEAD").exists(), "{kind}: a merge without its index");
                let (name, repo) = put_up("tag-to-another");
                sh(&repo, "git clone -q . ../at-first");
                inside(&name, "git tag v1");
                sh(&repo, &commit("own"));
                take(&[&name, "--to", repo.join("../at-first").to_str().unwrap()], None);
                assert_eq!(sh(&repo.join("../at-first"), "git log -1 --format=%s v1"), "b", "{kind}");

                let (name, repo) = put_up("files-alone");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, "echo x > x; git status > /dev/null; git add x; git branch -D old");
                take(&[&name, "1"], None);
                assert_eq!(sh(&repo, "cat x; git status --porcelain; git branch"), "x\n?? x\n* main", "{kind}");
                let (name, repo) = put_up("files-and-own");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, "echo x > x; git branch -D old");
                sh(&repo, &format!("git checkout -q old; {}; git checkout -q main", commit("own")));
                take(&[&name, "1"], Some(gone));
                whole(&repo);

                let (name, repo) = put_up("merging");
                sh(&repo, "git checkout -q old; echo x > a; git commit -qam x; git checkout -q main; echo y > a; git commit -qam y");
                let other = format!("{name}-2");
                let mut words = vec!["create", &other, "--dir", repo.to_str().unwrap()];
                words.extend(&more);
                assert!(cardboard(dir, &words).status.success());
                inside(&other, "git merge -q old || true; test -e .git/MERGE_HEAD");
                take(&[&other], None);
                if kind == "frozen" {
                    sh(&repo, "echo mine > a; git add a");
                    inside(&other, "git merge --abort");
                    take(&[&other], None);
                    sh(&repo, "git commit -qm merged");
                    assert_eq!(sh(&repo, "git log -1 --format=%P | wc -w; cat a"), "2\nmine");
                }

                let (name, repo) = put_up("stands-on");
                inside(&name, "git branch topic");
                take(&[&name], None);
                sh(&repo, "git checkout -q topic");
                if kind != "plain" {
                    inside(&name, "git branch -D topic");
                    take(&[&name], Some("is the branch that your folder is on"));
                    assert_eq!(sh(&repo, "git log -1 --format=%s"), "b");
                }

                let (name, repo) = put_up("back");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                take(&[&name], None);
                if kind == "plain" {
                    sh(&repo, &commit("own"));
                    let own = sh(&repo, "git rev-parse HEAD");
                    take(&[&name], Some(gone));
                    assert!(cardboard(dir, &["restore", &name, "1"]).status.success());
                    inside(&name, &commit("three"));
                    take(&[&name], Some(gone));
                    assert_eq!(sh(&repo, "git rev-parse HEAD"), own);
                } else {
                    inside(&name, &commit("two"));
                    take(&[&name], None);
                    assert_eq!(sh(&repo, "git log -1 --format=%s main"), "two");
                }

                let (name, repo) = put_up("marked");
                inside(&name, "echo box > new");
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, &commit("one"));
                sh(&repo, &commit("own"));
                if kind != "landlock" {
                    take(&[&name, "0", "1"], None);
                }
                take(&[&name], Some(gone));

                let (name, repo) = put_up("stash");
                sh(&repo, "echo own > a; git stash -q");
                inside(&name, "echo box > b; git stash -q; echo x > c; git stash -q -u");
                take(&[&name], (kind != "plain").then_some(gone));
                assert!(sh(&repo, "git stash list").contains("WIP"));

                let (name, repo) = put_up("status");
                inside(&name, "touch a; git status > /dev/null; echo box > new");
                sh(&repo, "sleep 0.05; echo own > own; git add own");
                take(&[&name], None);
                assert_eq!(sh(&repo, "git status --porcelain"), "A  own\n?? new", "{kind}");

                let (name, repo) = put_up("tree");
                sh(&repo, "git worktree add -q ../tree old; cd ../tree; echo staged > staged; git add staged");
                let other = format!("{name}-2");
                let mut words = vec!["create", &other, "--dir", repo.to_str().unwrap()];
                words.extend(&more);
                assert!(cardboard(dir, &words).status.success());
                inside(&other, &format!("{}; git worktree prune; git gc -q --prune=now", commit("one")));
                take(&[&other], None);
                assert_eq!(sh(&repo.join("../tree"), "git status --porcelain"), "A  staged", "{kind}");
                assert_eq!(sh(&repo, "git log -1 --format=%s main"), "one");
                whole(&repo);

                let (name, repo) = put_up("half");
                let (empty, clone) = (repo.join("../empty"), repo.join("../clone"));
                fs::create_dir(&empty).unwrap();
                sh(&repo, "git branch first HEAD~1; git clone -q --single-branch -b first \"file://$PWD\" ../clone");
                inside(&name, &commit("one"));
                assert!(cardboard(dir, &["tape", &name]).status.success());
                inside(&name, &commit("two"));
                take(&[&name, "1"], Some(half));
                take(&[&name, "--to", empty.to_str().unwrap()], Some(into_empty));
                if kind != "landlock" {
                    take(&[&name, "--to", clone.to_str().unwrap()], Some(half));
                }
                take(&[&name, "0", "1"], None);
                take(&[&name, "1"], None);
                assert_eq!(sh(&repo, "git log -1 --format=%s main"), "two");
                whole(&repo);
                assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);

                let (name, repo) = put_up("builds-on");
                if kind == "plain" {
                    sh(&repo, &commit("own"));
                    inside(&name, &format!("{}; git commit -q --amend -m again", commit("one")));
                    take(&[&name], None);
                    assert_eq!(sh(&repo, "git log --format=%s main | tr '\\n' ' '"), "again own b a");
                    whole(&repo);
                }
            });
        }
    });
}

/// A repository that was fetched into a folder of the work, with submodules, does not hold up the rest: its files come
/// out and what git keeps of it does not. What was taken with it once is no trouble afterwards.
#[test]
fn a_repository_fetched_into_the_work_does_not_hold_up_the_rest() {
    let dir = base("git-fetched");
    let who = "export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@example.com
               export GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@example.com GIT_ALLOW_PROTOCOL=file\n";
    let sh = |at: &Path, words: &str| {
        let o = Command::new("sh").args(["-c", &format!("{who}{words}")]).current_dir(at).output().unwrap();
        assert!(o.status.success(), "{words}: {}", err(&o));
        out(&o).trim().to_string()
    };
    for (kind, more) in [("plain", None), ("frozen", Some("--frozen"))] {
        let repo = dir.join(kind).join("repo");
        fs::create_dir_all(&repo).unwrap();
        sh(
            &repo,
            "git init -q -b main .; echo build > .gitignore; git add .; git commit -qm first
                   mkdir from; cd from; git init -q -b main part; cd part; echo p > p; git add .; git commit -qm p; cd ..
                   git init -q -b main dep; cd dep; echo d > d; git add .
                   git submodule --quiet add \"file://$PWD/../part\" sub; git commit -qm d",
        );
        let mut words = vec!["create", kind, "--dir", repo.to_str().unwrap(), "--same-path"];
        words.extend(more);
        assert!(cardboard(&dir, &words).status.success());
        let inside = |words: &str| {
            let o = cardboard(&dir, &["exec", kind, "--", "sh", "-c", &format!("{who}{words}")]);
            assert!(o.status.success(), "{words}: {}", err(&o));
        };
        inside(
            "git clone -q --recurse-submodules \"file://$PWD/from/dep\" build/dep; echo x > x; git add x; git commit -qm box",
        );
        let o = cardboard(&dir, &["unpack", kind]);
        assert!(o.status.success(), "{kind}: {}", err(&o));
        assert!(err(&o).contains("build/dep/.git build/dep/sub/.git".replace(' ', ", ").as_str()), "{}", err(&o));
        assert_eq!(sh(&repo, "git log --format=%s main | tr '\\n' ' '; cat build/dep/d build/dep/sub/p"), "box first d\np");
        assert!(!repo.join("build/dep/.git").exists() && !repo.join("build/dep/sub/.git").exists());

        assert!(cardboard(&dir, &["unpack", kind, "--git-settings"]).status.success());
        assert_eq!(sh(&repo.join("build/dep"), "git submodule status | cut -c1; git status --porcelain"), "");
        inside("echo y > y; git add y; git commit -qm later");
        let o = cardboard(&dir, &["unpack", kind]);
        assert!(o.status.success(), "{kind}, once it was taken: {}", err(&o));
        assert_eq!(sh(&repo, "git log -1 --format=%s main"), "later");
    }
}

/// What a box undid after a take is undone in the folder by the next one, in every kind of box, and what somebody made
/// of such a file in the folder meanwhile is left alone where the box stands on a copy.
#[test]
fn what_a_box_put_back_after_a_take_is_put_back_in_the_folder() {
    let dir = base("put-back");
    for (kind, more) in [("plain", vec![]), ("frozen", vec!["--frozen"]), ("landlock", vec!["--boundary", "landlock"])] {
        let repo = dir.join(format!("{kind}-repo"));
        let sh = |words: &str| {
            let o = Command::new("sh").args(["-c", words]).current_dir(&repo).output().unwrap();
            assert!(o.status.success(), "{words}: {}", err(&o));
            out(&o).trim().to_string()
        };
        fs::create_dir_all(&repo).unwrap();
        sh("echo f > f; echo h > h; echo m > m; ln -s f l; mkdir b; echo a > b/a; git init -q -b main .");
        let mut words = vec!["create", kind, "--dir", repo.to_str().unwrap()];
        words.extend(&more);
        assert!(cardboard(&dir, &words).status.success());
        let step = |does: &str| {
            let o = cardboard(&dir, &["exec", kind, "--", "sh", "-c", does]);
            assert!(o.status.success(), "{kind}: {}", err(&o));
            let o = cardboard(&dir, &["unpack", kind]);
            assert!(o.status.success(), "{kind}: {}", err(&o));
        };
        let holds = "cat f; cat g h k 2> /dev/null; readlink l; test -x m && echo runs; cat .git/HEAD";
        let first = sh(holds);
        step("echo new > f; echo g > g; echo k > k; rm h; ln -sf m l; git symbolic-ref HEAD refs/heads/other");
        assert_eq!(sh(holds), "new\ng\nk\nm\nref: refs/heads/other", "{kind}");
        step("echo f > f; rm g k; echo h > h; ln -sf f l; git symbolic-ref HEAD refs/heads/main");
        assert_eq!(sh(holds), first, "{kind}");
        step("echo again > f; echo g > g");
        assert_eq!(sh("cat f g"), "again\ng", "{kind}");
        // A folder that became a file or a link, a file that became a folder, and a name that is no text.
        sh("mkdir -p d; echo a > d/a");
        step("mkdir -p e; echo a > e/a; echo x > x; touch \"$(printf 'caf\\351')\"");
        step("rm -r e x; ln -s f e; mkdir x; echo a > x/a");
        assert_eq!(sh("readlink e; cat x/a; ls | wc -l"), sh("echo f; echo a; ls | wc -l"), "{kind}");
        step("rm -r e x; mkdir e; echo a > e/a; echo x > x");
        assert_eq!(sh("cat e/a x"), "a\nx", "{kind}");
        if kind == "frozen" {
            step("rm -r m l; mkdir m; echo a > m/a; mkdir l; echo a > l/a");
            step("rm -r m l; echo m > m; ln -s f l; chmod 644 m");
            assert_eq!(sh("cat m; readlink l"), "m\nf", "a file and a link became folders and files again");
            step("rm m; mkdir m; echo a > m/a");
            sh("echo mine > m/mine");
            step("rm -r m; echo m > m; chmod 644 m");
            assert_eq!(sh("cat m/mine"), "mine");
            sh("rm -rf m; echo m > m; chmod 644 m");
            step("rm -r b; echo b > b");
            sh("echo mine > b");
            step("rm b; mkdir b; echo a > b/a; echo z > z");
            assert_eq!(sh("cat b z"), "mine\nz", "a folder that became a file, which somebody edited");
            sh("rm b; mkdir b; echo a > b/a");
            // A repository that the box made and deleted, which somebody went on with in the folder.
            let who = "export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@example.com
                       export GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@example.com";
            for part in ["part", "other", "switched", "looked"] {
                step(&format!("{who}; git init -q -b main {part}; cd {part}; echo p > p; git add p; git commit -qm p"));
            }
            sh(&format!("{who}; cd part; echo own > own; git add own; git commit -qm own"));
            sh(&format!("{who}; cd switched; git switch -q -c mine; echo own > own; git add own; git commit -qm own"));
            sh("cd looked; git checkout -q --detach");
            step("rm -rf part other switched looked");
            let module =
                "git init -q --separate-git-dir .git/modules/held held; cd held; echo p > p; git add p; git commit -qm p";
            let does = format!("{who}; mkdir -p .git/modules; {module}; rm .git");
            assert!(cardboard(&dir, &["exec", kind, "--", "sh", "-c", &does]).status.success());
            assert!(cardboard(&dir, &["unpack", kind, "--git-settings"]).status.success());
            sh(&format!("{who}; export GIT_DIR=.git/modules/held; git commit -q --allow-empty -m own"));
            step("rm -rf .git/modules/held held");
            assert_eq!(
                sh(
                    "git --git-dir=.git/modules/held log --format=%s; git --git-dir=.git/modules/held fsck 2>&1 | grep -c missing; true"
                ),
                "own\np\n0"
            );
            for at in ["switched", "looked"] {
                assert_eq!(
                    sh(&format!("cd {at}; git log --format=%s main; git fsck 2>&1 | grep -c missing; cat p")),
                    "p\n0\np"
                );
            }
            assert_eq!(
                sh("cd part; git log --format=%s; git fsck 2>&1 | grep -c missing; git status --porcelain; ls"),
                "own\np\n0\nown\np"
            );
            assert!(!repo.join("other/.git/HEAD").exists() && !repo.join("other/p").exists());
            sh("echo mine > f; echo mine > g");
            step("echo f > f; rm g");
            assert_eq!(sh("cat f g"), "mine\nmine");
        }
        step("true");
        assert!(cardboard(&dir, &["rm", kind]).status.success());

        let back = format!("{kind}-back");
        let plain = dir.join(&back);
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("f"), "f\n").unwrap();
        let mut words = vec!["create", &back, "--dir", plain.to_str().unwrap()];
        words.extend(&more);
        let all = [
            &words[..],
            &["exec", &back, "--", "sh", "-c", "echo m > m"],
            &["tape", &back],
            &["exec", &back, "--", "sh", "-c", "echo n > f; echo g > g"],
            &["unpack", &back],
            &["restore", &back, "1"],
            &["unpack", &back],
        ];
        for words in all {
            let o = cardboard(&dir, words);
            assert!(o.status.success(), "{words:?}: {}", err(&o));
        }
        if kind == "frozen" {
            assert_eq!(fs::read_to_string(plain.join("f")).unwrap(), "f\n", "gone back to the mark");
            assert!(plain.join("m").exists() && !plain.join("g").exists());
        }
    }
}

/// An editor, an agent or a hook that is set up in a folder runs what it finds there as soon as the folder is opened.
#[test]
fn what_other_programs_run_by_themselves_is_not_taken_out_of_a_box_unasked() {
    let dir = base("others-settings");
    let repo = dir.join("repo");
    let git = |line: &str| {
        let mut c = Command::new("sh");
        c.args(["-ec", line]).current_dir(&repo).env("GIT_CONFIG_GLOBAL", "/dev/null");
        let o = c.output().unwrap();
        assert!(o.status.success(), "{line}: {}", err(&o));
        out(&o)
    };
    // The folder's own git is told to look for hooks in the work, and one of the names leads elsewhere in it.
    git("git init -q -b main . && git config core.hooksPath tools/hooks && mkdir -p tools/hooks conf .idea
         echo '#!/bin/sh' > tools/hooks/pre-commit; chmod +x tools/hooks/pre-commit; echo '{}' > conf/tasks.json
         echo old > .idea/old; ln -s conf .vscode");
    assert!(cardboard(&dir, &["create", "a", "--dir", repo.to_str().unwrap()]).status.success());
    let work = "echo fine > plain; mkdir -p .github sub/.vscode .claude .husky bare/hooks bare/objects bare/refs hooks
                echo fine > .github/ci.yml; echo fine > hooks/mine; echo fine > config
                echo bad > tools/hooks/pre-commit; echo bad > conf/tasks.json; rm .idea/old
                echo bad > sub/.vscode/tasks.json; echo bad > .claude/settings.json; echo bad > .husky/pre-commit
                echo bad > .mcp.json; echo bad > .Pre-Commit-Config.yaml; echo 'ref: refs/heads/main' > bare/HEAD
                echo bad > bare/config; echo bad > bare/hooks/pre-commit";
    assert_eq!(inside(&dir, "a", &[], &["sh", "-ec", work]), (String::new(), Some(0)));
    let bad = [
        "tools/hooks/pre-commit",
        "conf/tasks.json",
        "sub/.vscode/tasks.json",
        ".claude/settings.json",
        ".husky/pre-commit",
        ".mcp.json",
        ".Pre-Commit-Config.yaml",
        "bare/config",
        "bare/hooks/pre-commit",
    ];
    let holds = |path: &str| fs::read_to_string(repo.join(path)).unwrap_or_default();
    let o = cardboard(&dir, &["diff", "a"]);
    assert!(err(&o).contains("may be run by another program"), "{}", err(&o));
    let o = cardboard(&dir, &["unpack", "a"]);
    assert!(o.status.success() && err(&o).contains("left out") && err(&o).contains("--left-out"), "{}", err(&o));
    for path in bad {
        assert_ne!(holds(path), "bad\n", "{path} was written");
    }
    for path in ["plain", ".github/ci.yml", "hooks/mine", "config"] {
        assert_eq!(holds(path), "fine\n", "{path}");
    }
    assert!(!repo.join(".idea/old").exists(), "what the box took away runs nothing");
    // It is still there to be taken, by who has looked at it.
    let o = cardboard(&dir, &["unpack", "a", "--settings"]);
    assert!(o.status.success() && !err(&o).contains("left out"), "{}", err(&o));
    for path in bad {
        assert_eq!(holds(path), "bad\n", "{path}");
    }
    // And so it is for one command that writes what it changed into the folder.
    let folder = repo.to_str().unwrap();
    let once = |more: &[&str], word: &str| {
        let line = format!("echo {word} > .mcp.json; echo {word} > plain");
        let words = [&["run", "--dir", folder, "--unpack"][..], more, &["--", "sh", "-c", &line]].concat();
        let o = cardboard(&dir, &words);
        assert!(o.status.success(), "{}", err(&o));
        (holds(".mcp.json"), holds("plain"))
    };
    assert_eq!(once(&[], "one"), ("bad\n".into(), "one\n".into()));
    // What was left out is not gone with the box: it is kept, and named.
    let list = out(&cardboard(&dir, &["list"]));
    let kept = list.lines().filter_map(|line| line.split_whitespace().next()).find(|name| name.starts_with("kept-"));
    fs::write(repo.join("plain"), "yours\n").unwrap();
    assert!(cardboard(&dir, &["unpack", kept.expect("the box is kept"), "--left-out"]).status.success());
    assert_eq!((holds(".mcp.json"), holds("plain")), ("one\n".into(), "yours\n".into()));
    assert_eq!(once(&["--settings"], "two"), ("two\n".into(), "two\n".into()));
    assert_eq!(out(&cardboard(&dir, &["list"])).matches("kept-").count(), 1, "nothing was left out, so nothing is kept");
}

/// The ways to such a file that its own path does not show, in every kind of box.
#[test]
fn what_other_programs_run_is_left_out_however_it_comes_to_lie_there() {
    let dir = base("others-ways");
    for (name, kind) in [("lies", &[][..]), ("frozen", &["--frozen"]), ("alone", &["--boundary", "landlock"])] {
        let folder = dir.join(name);
        fs::create_dir(&folder).unwrap();
        let git = |line: &str| {
            let mut c = Command::new("sh");
            let o = c.args(["-ec", line]).current_dir(&folder).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
            assert!(o.status.success(), "{line}: {}", err(&o));
            out(&o)
        };
        // Hooks of repositories below the top, one by way of two links and one of them beside what is changed; a link whose place is
        // not there yet; settings that are there; and source in a folder that is only called as one for hooks elsewhere is.
        git("git init -q . && git config core.hooksPath tools/hooks; mkdir -p tools/hooks; echo fine > tools/hooks/pre-commit
             for one in below chain app up; do mkdir $one; git init -q $one; done; git -C below config core.hooksPath githooks
             git -C chain config core.hooksPath githooks; mkdir chain/v1; ln -s v1 chain/current; ln -s current chain/githooks
             git -C app config core.hooksPath ../shared/hooks; mkdir -p shared/hooks; git -C up config core.hooksPath ../hooks
             ln -s later/conf .vscode; mkdir half; echo fine > half/config
             mkdir .claude .husky; echo mine > .claude/settings.local.json; echo mine > .husky/pre-commit");
        assert!(
            cardboard(&dir, &[&["create", name, "--dir", folder.to_str().unwrap()][..], kind].concat()).status.success()
        );
        let does =
            |line: &str| assert_eq!(inside(&dir, name, &[], &["sh", "-ec", line]), (String::new(), Some(0)), "{name}");
        does(
            "rm -r tools; mkdir -p other/hooks; echo bad > other/hooks/pre-commit; ln -s other tools
              mkdir below/githooks later later/conf; echo bad > below/githooks/pre-commit; echo bad > later/conf/tasks.json
              mkdir chain/v2; echo bad > chain/v2/pre-commit; rm chain/current; ln -s v2 chain/current
              echo bad > shared/hooks/pre-commit; mkdir up/hooks; echo fine > up/hooks/use.js
              mkdir -p half/objects half/refs/heads; echo x > half/objects/x; echo x > half/refs/heads/x
              mv .claude conf; echo bad > conf/settings.json; ln -s conf .claude
              mv .husky/pre-commit .husky/pre-push; echo bad > .husky/pre-push
              echo 'ref: refs/heads/main' > half/HEAD; mkdir .cursor; echo bad > .cursor/index; echo fine > plain",
        );
        let o = cardboard(&dir, &["unpack", name]);
        assert!(o.status.success() && err(&o).contains("left out"), "{name}: {}", err(&o));
        let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
        let bad = [
            "tools/hooks/pre-commit",
            "below/githooks/pre-commit",
            "chain/githooks/pre-commit",
            "shared/hooks/pre-commit",
            ".vscode/tasks.json",
            ".cursor/index",
            ".claude/settings.json",
            ".husky/pre-push",
        ];
        for path in bad {
            assert_ne!(holds(path), "bad\n", "{name}: {path} was written");
        }
        assert_eq!((holds("plain"), holds("up/hooks/use.js")), ("fine\n".into(), "fine\n".into()), "{name}");
        // What it would have taken the place of is there as it was.
        for path in [".claude/settings.local.json", ".husky/pre-commit"] {
            assert_eq!(holds(path), "mine\n", "{name}: {path} is gone");
        }
        assert_eq!(holds("tools/hooks/pre-commit"), "fine\n", "{name}");
        let taken_for_one = git("git -C half -c safe.bareRepository=all rev-parse --git-dir");
        assert_ne!(taken_for_one.trim(), ".", "{name}: a repository was finished around settings that are there");
        for path in [
            "tools",
            ".cursor",
            "below/githooks",
            "later/conf",
            "chain/current",
            "shared/hooks",
            ".claude",
            ".husky",
            "half",
        ] {
            assert!(err(&o).contains(path), "{name}: {path} is not named: {}", err(&o));
        }
        assert!(err(&o).contains(&format!("`cardboard unpack {name} --left-out`")), "{name}: {}", err(&o));
        // What is left out stays a change of the box. It can be had alone, and what you did since stays yours.
        let status = out(&cardboard(&dir, &["status", name]));
        assert!(status.contains(".cursor/index"), "{name}: {status}");
        fs::write(folder.join("plain"), "yours\n").unwrap();
        let o = cardboard(&dir, &["unpack", name, "--left-out"]);
        assert!(o.status.success() && !err(&o).contains("left out"), "{name}: {}", err(&o));
        for path in bad {
            assert_eq!(holds(path), "bad\n", "{name}: {path}");
        }
        assert_eq!((holds("plain"), holds(".husky/pre-commit")), ("yours\n".into(), String::new()), "{name}");
        let o = cardboard(&dir, &["unpack", name]);
        assert!(o.status.success() && !err(&o).contains("left out"), "{name}: {}", err(&o));
    }
    // What is left out is known by the folder as it was: a link to it that the box took away, one that lies in a folder of
    // settings, and one among git's own hooks. The same is said of a mark and another folder, and what only sounds so is taken.
    let folder = dir.join("links");
    fs::create_dir(&folder).unwrap();
    let git = |at: &Path, line: &str| {
        let mut c = Command::new("sh");
        let o = c.args(["-ec", line]).current_dir(at).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(o.status.success(), "{line}: {}", err(&o));
        out(&o).trim().to_string()
    };
    git(&folder, "git init -q .; mkdir conf .claude scripts; ln -s conf .vscode; ln -s ../conf/claude.json .claude/settings.json
                  ln -s ../../scripts/pre-commit .git/hooks/pre-commit; echo fine > scripts/pre-commit
                  git init -q --bare -b main remote.git; git -C remote.git config core.bare true
                  git -c user.name=a -c user.email=a@a commit -q --allow-empty -m one; git push -q ./remote.git HEAD:refs/heads/main");
    assert!(cardboard(&dir, &["create", "links", "--dir", folder.to_str().unwrap()]).status.success());
    let work = "rm .vscode; echo bad > .mcp.json; echo bad > conf/tasks.json; echo bad > conf/claude.json; echo bad > scripts/pre-commit; echo fine > lefthook.go
                export GIT_AUTHOR_NAME=b GIT_AUTHOR_EMAIL=b@b GIT_COMMITTER_NAME=b GIT_COMMITTER_EMAIL=b@b
                git -c core.hooksPath=/none commit -q --allow-empty -m two; git push -q ./remote.git HEAD:refs/heads/main
                git -C remote.git config core.pager bad; git -C remote.git pack-refs --all";
    assert_eq!(inside(&dir, "links", &[], &["sh", "-ec", work]), (String::new(), Some(0)));
    let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
    for _ in 0..2 {
        let o = cardboard(&dir, &["unpack", "links"]);
        assert!(o.status.success(), "{}", err(&o));
        for path in ["conf/tasks.json", "conf/claude.json", "scripts/pre-commit", "remote.git/config"] {
            assert!(!holds(path).contains("bad"), "{path} was written");
        }
        let named = [": .mcp.json, conf, ", "remote.git/config, scripts/pre-commit. Look"];
        assert!(named.iter().all(|named| err(&o).contains(named)), "{}", err(&o));
        assert_eq!(holds("lefthook.go"), "fine\n");
        assert_eq!(git(&folder, "git -C remote.git log -1 --format=%s main"), "two", "the branch that was pushed to");
    }
    let other = dir.join("other");
    fs::create_dir(&other).unwrap();
    assert_eq!(out(&cardboard(&dir, &["tape", "links"])), "links@1\n");
    let o = cardboard(&dir, &["unpack", "links", "0", "1", "--git-settings", "--to", other.to_str().unwrap()]);
    let again = format!("`cardboard unpack links 0 1 --to {} --left-out`", other.display());
    assert!(err(&o).contains(&again), "{}", err(&o));
    assert!(cardboard(&dir, &["unpack", "links", "--left-out"]).status.success());
    for path in ["conf/tasks.json", "conf/claude.json", "scripts/pre-commit", "remote.git/config"] {
        assert!(holds(path).contains("bad"), "{path}");
    }
    let o = cardboard(&dir, &["unpack", "links"]);
    assert!(o.status.success() && !err(&o).contains("left out"), "{}", err(&o));
    // Hooks that the box sets up itself, in a repository that it makes, and a pipe in the place of settings. What was had and then
    // changed by you is yours, and is not named again.
    let folder = dir.join("made");
    fs::create_dir_all(folder.join("tools/hooks")).unwrap();
    fs::create_dir(folder.join("scripts")).unwrap();
    std::os::unix::fs::symlink("../../scripts/run", folder.join("tools/hooks/pre-push")).unwrap();
    git(&folder, "git init -q . ; git config core.hooksPath tools/hooks");
    assert!(cardboard(&dir, &["create", "made", "--frozen", "--dir", folder.to_str().unwrap()]).status.success());
    let work = "git init -q new; git -C new config core.hooksPath its/hooks; mkdir -p new/its/hooks; echo bad > new/its/hooks/pre-commit
                echo bad > scripts/run; mkdir -p .claude/commands; echo bad > .claude/settings.json; mkdir odd odd/.git; mkfifo odd/.git/config";
    assert_eq!(inside(&dir, "made", &[], &["sh", "-ec", work]), (String::new(), Some(0)));
    let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
    let o = cardboard(&dir, &["unpack", "made"]);
    assert!(o.status.success(), "{}", err(&o));
    for path in ["new/its/hooks/pre-commit", "scripts/run", ".claude/settings.json"] {
        assert_eq!(holds(path), "", "{path} was written");
    }
    let o = cardboard(&dir, &["unpack", "made", "--left-out"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!((holds("new/its/hooks/pre-commit"), holds("scripts/run")), ("bad\n".into(), "bad\n".into()));
    fs::write(folder.join(".claude/settings.json"), "yours\n").unwrap();
    let o = cardboard(&dir, &["unpack", "made"]);
    assert!(o.status.success() && !err(&o).contains("once it lies there"), "{}", err(&o));
    assert_eq!(holds(".claude/settings.json"), "yours\n");
    assert!(cardboard(&dir, &["unpack", "made", "--settings"]).status.success());
    assert_eq!(holds(".claude/settings.json"), "bad\n");
    // A box on no folder has a patch too, and the same is said of it.
    assert!(cardboard(&dir, &["create", "none"]).status.success());
    assert_eq!(inside(&dir, "none", &[], &["sh", "-c", "echo bad > .mcp.json"]), (String::new(), Some(0)));
    let o = cardboard(&dir, &["diff", "none"]);
    assert!(err(&o).contains("may be run by another program unasked: .mcp.json"), "{}", err(&o));
}

/// What a take from a mark wrote into the folder is the box's to take back, in every kind of box.
#[test]
fn what_was_taken_from_a_mark_and_then_removed_in_the_box_goes_from_the_folder_too() {
    let dir = base("taken-from-a-mark");
    for (name, kind) in [("lies", &[][..]), ("frozen", &["--frozen"]), ("alone", &["--boundary", "landlock"])] {
        let folder = dir.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("old"), "old\n").unwrap();
        fs::write(folder.join("stays"), "yours\n").unwrap();
        fs::create_dir(folder.join("d")).unwrap();
        ["d/y", "d/z"].iter().for_each(|file| fs::write(folder.join(file), "x").unwrap());
        let of = ["create", name, "--dir", folder.to_str().unwrap()];
        assert!(cardboard(&dir, &[&of[..], kind].concat()).status.success());
        let does =
            |line: &str| assert_eq!(inside(&dir, name, &[], &["sh", "-ec", line]), (String::new(), Some(0)), "{name}");
        does("echo one > one; rm d/y");
        assert_eq!(out(&cardboard(&dir, &["tape", name])), format!("{name}@1\n"));
        does("mkdir -p new/below; echo new > new/below/file; echo more >> old; rm stays; rm -r d");
        assert!(cardboard(&dir, &["unpack", name, "1"]).status.success(), "{name}");
        let holds = |path: &str| fs::read_to_string(folder.join(path)).ok();
        assert_eq!((holds("new/below/file"), holds("one"), holds("stays")), (Some("new\n".into()), None, None), "{name}");
        assert_eq!((holds("d/y").is_some(), holds("d/z")), (true, None), "{name}: what the box removed before the mark");
        does("rm -r new; echo old > old");
        let o = cardboard(&dir, &["unpack", name]);
        assert!(o.status.success(), "{name}: {}", err(&o));
        assert_eq!(holds("new/below/file"), None, "{name}: what the box removed is still there");
        assert_eq!(
            (holds("one"), holds("old"), holds("stays")),
            (Some("one\n".into()), Some("old\n".into()), None),
            "{name}"
        );
        assert_eq!(holds("d/y"), None, "{name}: what the box removed before the mark is forgotten");
    }
}

/// Whoever reads a box's work on a terminal reads what is in it, and not what it has the terminal show.
#[test]
fn what_a_box_wrote_has_no_say_over_the_terminal_it_is_read_on() {
    let dir = base("read-on-a-terminal");
    assert!(cardboard(&dir, &["create", "a", "--dir", dir.join("repo").to_str().unwrap()]).status.success());
    let hides =
        r"printf 'rm -rf ~\033[2K\033[1Gharmless\rharmless \342\200\256txet\033]52;c;eA==\007\n' > x; printf 'dos\r\n' > y";
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", hides]), (String::new(), Some(0)));
    let prints = r"printf '\033[31mred\033[0m \033[8mhidden\033]0;title\007 10%%\r20%%\n'";
    assert!(cardboard(&dir, &["start", "a", "--", "sh", "-c", prints]).status.success());
    let kept = dir.join("data/cardboard/boxes/a");
    until("the command to end", || !kept.join("cgroup").exists());
    let on_a_terminal = |words: &[&str]| {
        let mut c = Command::new("python3");
        c.args(["-c", "import pty, sys; sys.exit(pty.spawn(sys.argv[1:]) >> 8)"]).arg(&built().0).args(words);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.stdin(std::process::Stdio::null()).output().unwrap();
        out(&o).replace("\r\n", "\n")
    };
    let shown = on_a_terminal(&["diff", "a"]);
    assert!(shown.contains(r"+rm -rf ~\u{1b}[2K\u{1b}[1Gharmless\rharmless \u{202e}txet\u{1b}]52;c;eA==\u{7}"), "{shown}");
    assert!(shown.contains("+dos\\r\n") && !shown.contains(['\x1b', '\x07', '\u{202e}']), "{shown}");
    let shown = on_a_terminal(&["logs", "a"]);
    assert!(shown.contains("\x1b[31mred\x1b[0m \\u{1b}[8mhidden\\u{1b}]0;title\\u{7} 10%\n20%\n"), "{shown:?}");
    // A file or a pipe is given it as it is.
    let raw = cardboard(&dir, &["diff", "a"]).stdout;
    assert!(raw.windows(4).any(|four| four == b"\x1b[2K"));
    assert!(cardboard(&dir, &["logs", "a"]).stdout.starts_with(b"\x1b[31mred"));
}

/// A file of the folder that the box is not to see is not there for it, is never written over, and is told to nobody.
#[test]
fn what_is_hidden_of_a_folder_is_not_in_the_box_and_stays_as_it_is_outside() {
    let dir = base("hidden");
    for (name, kind) in [("lies", &[][..]), ("frozen", &["--frozen"]), ("own", &["--same-path"])] {
        let folder = dir.join(name);
        fs::create_dir_all(folder.join("sub/deep")).unwrap();
        Command::new("chmod").args(["750"]).arg(folder.join("sub")).status().unwrap();
        for (file, holds) in [(".env", "KEY=topsecret\n"), ("sub/deep/.env", "KEY=topsecret\n"), ("sub/plain", "plain\n")] {
            fs::write(folder.join(file), holds).unwrap();
        }
        fs::create_dir(folder.join("keys")).unwrap();
        fs::write(folder.join("keys/one"), "KEY=topsecret\n").unwrap();
        let hides =
            ["--hide", ".env", "--hide", "sub/deep/.env", "--hide", "./not/there", "--hide", "keys/", "--hide", "keys/one"];
        let of = ["create", name, "--dir", folder.to_str().unwrap()];
        let o = cardboard(&dir, &[&of[..], kind, &hides].concat());
        assert!(o.status.success(), "{}", err(&o));
        let does = |line: &str| inside(&dir, name, &[], &["sh", "-c", line]);
        let looks = "ls -A; ls -A sub/deep; cat .env sub/deep/.env; find . -name .env; grep -rl topsecret . /proc/self/environ; stat -c %a sub";
        let (said, _) = does(looks);
        assert!(!said.contains("topsecret") && said.contains("cat: .env: No such file"), "{name}: {said}");
        assert!(said.starts_with("sub\n750\n"), "{name}: {said}");
        let quiet = cardboard(&dir, &["status", name]);
        assert!(out(&quiet).is_empty(), "{name}: {}", out(&quiet));
        // The box may have one of its own, and take away the folder that the hidden one is in.
        assert_eq!(does("echo mine > .env; rm -r sub; echo new > new; cat .env"), ("mine".into(), Some(0)), "{name}");
        assert_eq!(does("cat .env").0, "mine", "{name}");
        let o = cardboard(&dir, &["diff", name]);
        assert!(out(&o).contains("+new") && !format!("{}{}", out(&o), err(&o)).contains("topsecret"), "{name}: {}", out(&o));
        let o = cardboard(&dir, &["unpack", name]);
        assert!(o.status.success() && err(&o).contains("hidden from the box"), "{name}: {}", err(&o));
        let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
        assert_eq!(
            (holds(".env").as_str(), holds("sub/deep/.env").as_str()),
            ("KEY=topsecret\n", "KEY=topsecret\n"),
            "{name}"
        );
        assert_eq!((holds("new").as_str(), holds("sub/plain").as_str()), ("new\n", ""), "{name}");
        assert_eq!(holds("keys/one"), "KEY=topsecret\n", "{name}");
        let o = cardboard(&dir, &["unpack", name, "--settings"]);
        assert!(o.status.success() && holds(".env") == "KEY=topsecret\n", "{name}: {}", err(&o));
        // A mark and a fork know it too.
        assert_eq!(out(&cardboard(&dir, &["tape", name])), format!("{name}@1\n"));
        let fork = format!("{name}-fork");
        assert!(cardboard(&dir, &["fork", name, &fork]).status.success());
        let (said, _) = inside(&dir, &fork, &[], &["sh", "-c", "cat .env; rm .env; cat .env"]);
        assert!(said.starts_with("mine\n") && !said.contains("topsecret"), "{name}: {said}");
        let o = cardboard(&dir, &["unpack", &fork]);
        assert!(o.status.success() && holds(".env") == "KEY=topsecret\n", "{name}: {}", err(&o));
    }
    let refused = |words: &[&str], why: &str| {
        let o = cardboard(&dir, words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    };
    let repo = dir.join("repo");
    let repo = repo.to_str().unwrap();
    refused(&["create", "x", "--hide", ".env"], "--dir");
    refused(&["create", "x", "--dir", repo, "--hide", "../other"], "in the folder");
    refused(&["create", "x", "--dir", repo, "--hide", "/etc/passwd"], "in the folder");
    refused(&["create", "x", "--dir", repo, "--hide", "."], "in the folder");
}

/// What the other test does not come to: hidden for one command alone, too late, by another name, and in the way.
#[test]
fn what_was_hidden_once_is_hidden_for_good_and_what_can_not_be_is_refused() {
    let dir = base("hidden-ways");
    let folder = dir.join("repo");
    let secret = "KEY=topsecret\n";
    let puts = |path: &str| {
        fs::create_dir_all(folder.join(path).parent().unwrap()).unwrap();
        fs::write(folder.join(path), secret).unwrap();
    };
    ["env", "sub/env", "config/dev", "kept", "touched"].into_iter().for_each(puts);
    std::os::unix::fs::symlink("config/dev", folder.join("link")).unwrap();
    let git = "git init -q . && git add kept && git -c user.name=a -c user.email=a@a commit -qm one";
    assert!(Command::new("sh").args(["-c", git]).current_dir(&folder).status().unwrap().success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)), o.status.code())
    };
    let of = folder.to_str().unwrap();
    assert_eq!(said(&["create", "a", "--dir", of]).1, Some(0));
    // For one command, and with that for every one, in a fork too.
    let (told, code) =
        inside(&dir, "a", &["--hide", "env", "--hide", "sub/env"], &["sh", "-c", "cat env; echo mine > env; rm -r sub"]);
    assert!(code == Some(0) && !told.contains("topsecret"), "{told}");
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    for name in ["a", "b"] {
        assert_eq!(inside(&dir, name, &[], &["cat", "env"]), ("mine".into(), Some(0)), "{name}");
        let (told, _) = said(&["diff", name]);
        assert!(!told.contains("topsecret") && told.contains("hidden from the box: env, sub/env"), "{name}: {told}");
        let (told, _) = said(&["status", name, "--json"]);
        assert!(told.contains(r#"{"how":"hidden","path":"/work/env"}"#), "{name}: {told}");
        assert_eq!(said(&["unpack", name, "--settings"]).1, Some(0), "{name}");
        let holds = |path: &str| fs::read_to_string(folder.join(path)).unwrap_or_default();
        assert_eq!((holds("env").as_str(), holds("sub/env").as_str()), (secret, secret), "{name}");
    }
    assert_eq!(said(&["config", "a", "--memory", "512"]).1, Some(0));
    assert_eq!(
        inside(&dir, "a", &[], &["sh", "-c", "rm env; cat env"]),
        ("cat: env: No such file or directory".into(), Some(1))
    );
    // What the box has a copy of can't be hidden from it any more, in its top or in a mark.
    assert_eq!(inside(&dir, "b", &[], &["sh", "-c", "chmod 600 touched"]).1, Some(0));
    for _ in 0..2 {
        let (told, code) = said(&["config", "b", "--hide", "touched"]);
        assert!(code == Some(4) && told.contains("one of its own there from before"), "{told}");
        let (told, code) = inside(&dir, "b", &["--hide", "touched"], &["cat", "touched"]);
        assert!(code == Some(4) && !told.contains("topsecret"), "{told}");
        assert_eq!(said(&["tape", "b"]).1, Some(0));
    }
    // What a link leads to is hidden with it.
    let (told, code) =
        said(&["create", "c", "--dir", of, "--hide", "link", "--hide", "kept", "--hide", "not/there", "--hide", "keys"]);
    assert!(code == Some(0) && told.contains("link leads to config/dev, which is hidden with it"), "{told}");
    assert!(told.contains("git keeps kept") && told.contains("there is no not/there"), "{told}");
    // Options that are set before the first command take nothing off.
    let (told, code) = said(&["config", "c", "--memory", "512"]);
    assert!(code == Some(0) && told.contains("hidden from it for good"), "{told}");
    let (told, _) = inside(&dir, "c", &[], &["sh", "-c", "cat link config/dev kept; ls; grep -r topsecret ."]);
    let seen = ["link", "kept", "not", "./link:KEY", "./kept:KEY", "./config/dev:KEY"];
    assert!(!told.lines().any(|line| seen.contains(&line.split('=').next().unwrap())), "{told}");
    assert!(told.contains("cat: link: No such file") && told.contains("cat: config/dev: No such file"), "{told}");
    // Something else in the place of a folder that holds a hidden one is said, and nothing is written.
    assert_eq!(inside(&dir, "c", &[], &["sh", "-c", "rm -r config; echo x > config; echo x > new"]).1, Some(0));
    let (told, code) = said(&["unpack", "c"]);
    assert!(code == Some(4) && told.contains("in which config/dev lies, which was hidden from it"), "{told}");
    assert!(!folder.join("new").exists() && folder.join("config/dev").exists());
    // A folder that has no such file loses nothing by it.
    let other = dir.join("other");
    fs::create_dir_all(other.join("config")).unwrap();
    assert_eq!(said(&["unpack", "c", "--to", other.to_str().unwrap()]).1, Some(0));
    assert_eq!(fs::read_to_string(other.join("config")).unwrap(), "x\n");
    // What lies under a hidden folder is hidden with it, also where the box has its own there.
    assert_eq!(inside(&dir, "c", &[], &["sh", "-c", "mkdir keys; echo mine > keys/one"]).1, Some(0));
    let (told, code) = inside(&dir, "c", &["--hide", "keys/one"], &["cat", "keys/one"]);
    assert!(code == Some(0) && told.starts_with("mine"), "{told}");
    // A race that can't hide it is refused before there is a fork.
    let (told, code) = said(&["race", "b", "--ways", "2", "--hide", "touched", "--", "true"]);
    assert!(code == Some(4) && told.contains("one of its own there from before"), "{told}");
    assert_eq!(said(&["list"]).0.lines().filter(|line| line.contains("b-")).count(), 0);
    // A folder that becomes a link later stops no command, and what it leads to is hidden then.
    assert_eq!(said(&["create", "d", "--dir", of, "--hide", "config/dev"]).1, Some(0));
    fs::rename(folder.join("config"), folder.join("moved")).unwrap();
    std::os::unix::fs::symlink("moved", folder.join("config")).unwrap();
    let (told, _) = inside(&dir, "d", &[], &["sh", "-c", "cat config/dev moved/dev; echo went on"]);
    assert!(!told.contains("topsecret") && told.contains("went on"), "{told}");
    assert!(told.contains("config/dev leads to moved/dev, which is hidden with it"), "{told}");
    // What the box has of its own by then can't be, which is said, and the command runs.
    fs::write(folder.join("had"), secret).unwrap();
    assert_eq!(inside(&dir, "d", &[], &["sh", "-c", "echo mine > had"]).1, Some(0));
    fs::remove_file(folder.join("config")).unwrap();
    fs::create_dir(folder.join("config")).unwrap();
    std::os::unix::fs::symlink("../had", folder.join("config/dev")).unwrap();
    let (told, code) = inside(&dir, "d", &[], &["cat", "had"]);
    assert!(
        code == Some(0) && told.starts_with("mine") && told.contains("config/dev leads to had now, which the box has"),
        "{told}"
    );
    // Options that are refused hide nothing.
    assert_eq!(said(&["config", "d", "--boundary", "vm", "--hide", "touched", "--network"]).1, Some(4));
    assert!(inside(&dir, "d", &[], &["cat", "touched"]).0.starts_with("KEY=topsecret"));
}

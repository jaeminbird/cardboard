//! Marks, forks and going back, and a mark that could not be finished.

use super::*;

#[test]
fn a_mark_seals_what_a_box_wrote_and_a_fork_stands_on_it() {
    let dir = base("marks");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;

    // Nothing written, nothing to mark. Then work and an install, sealed as the first mark.
    assert_eq!(said(&["tape", "a"]).0, "a has written nothing yet, so there is nothing to tape");
    assert_eq!(probe("a", &["write", "/work/one", "first"]), "written");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(said(&["tape", "a", "set", "up"]), ("a@1".to_string(), Some(0)));
    assert_eq!(said(&["tape", "a"]).0, "a@1: nothing has changed since");
    // The box's tops are empty again, and it holds what it held.
    let top = dir.join("data/cardboard/boxes/a");
    assert_eq!(fs::read_dir(top.join("files")).unwrap().count(), 0);
    assert_eq!(
        (probe("a", &["read", "/work/one"]), probe("a", &["read", "/usr/bin/tool"])),
        ("first".into(), "installed".into())
    );
    // A second mark with a file made and a file of the folder deleted.
    assert_eq!(probe("a", &["write", "/work/two", "second"]), "written");
    assert_eq!(probe("a", &["remove", "/work/said"]), "removed");
    assert_eq!(said(&["tape", "a"]).0, "a@2");

    // A fork stands on both marks and on nothing of what the first box writes afterwards, and the other way round.
    assert_eq!(probe("a", &["write", "/work/unsealed", "sealed by the fork"]), "written");
    assert_eq!(said(&["fork", "a", "b"]), ("created: b, from what a holds".to_string(), Some(0)));
    for (path, want) in [
        ("/work/one", "first"),
        ("/work/two", "second"),
        ("/usr/bin/tool", "installed"),
        ("/work/unsealed", "sealed by the fork"),
    ] {
        assert_eq!(probe("b", &["read", path]), want, "{path}");
    }
    assert_eq!(probe("b", &["there", "/work/said"]), "false");
    assert_eq!(probe("b", &["write", "/work/of-b", "b"]), "written");
    assert_eq!(probe("a", &["write", "/work/of-a", "a"]), "written");
    assert_eq!(
        (probe("a", &["there", "/work/of-b"]), probe("b", &["there", "/work/of-a"])),
        ("false".into(), "false".into())
    );

    // Back to the first mark: what came after is not held, and is not lost either.
    assert_eq!(said(&["restore", "a", "1"]).0, "a is as it was at mark 1. What it held before is saved as mark 4");
    assert_eq!(
        (probe("a", &["there", "/work/two"]), probe("a", &["read", "/work/said"])),
        ("false".into(), "from the folder".into())
    );
    assert_eq!(probe("a", &["read", "/usr/bin/tool"]), "installed");
    let history = said(&["history", "a"]).0;
    let lines: Vec<&str> = history.lines().collect();
    assert_eq!(lines.len(), 4, "{history}");
    assert!(lines[0].starts_with("*   1  ") && lines[0].ends_with("over the start  \"set up\""), "{history}");
    assert!(lines[1].starts_with("    2  ") && lines[1].ends_with("over mark 1"), "{history}");
    assert!(
        lines[2].ends_with("over mark 2  \"before the fork to b\"")
            && lines[3].ends_with("over mark 3  \"before going back to 1\""),
        "{history}"
    );
    // The same for a program, with the mark each lies over and where the box is among them.
    let marks: Vec<serde_json::Value> =
        out(&cardboard(&dir, &["history", "a", "--json"])).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(marks.len(), 4);
    assert_eq!((marks[0]["n"].as_u64(), marks[0]["label"].as_str(), marks[0].get("over")), (Some(1), Some("set up"), None));
    assert!(marks[0]["here"] == true && marks[0].get("under").is_none() && marks[1].get("here").is_none(), "{marks:?}");
    assert_eq!((marks[3]["over"].as_u64(), marks[3]["label"].as_str()), (Some(3), Some("before going back to 1")));
    assert!(marks.iter().all(|mark| mark["layer"].is_string() && mark["when"].is_string()));
    // Forward again to what it held last, and back to what it stood on at first.
    assert_eq!(said(&["restore", "a", "4"]).0, "a is as it was at mark 4");
    assert_eq!(probe("a", &["read", "/work/of-a"]), "a");
    assert_eq!(said(&["restore", "a", "0"]).0, "a is as it began");
    assert_eq!(
        (probe("a", &["there", "/work/one"]), probe("a", &["there", "/usr/bin/tool"])),
        ("false".into(), "false".into())
    );
    assert_eq!(probe("a", &["read", "/work/said"]), "from the folder");
    // Neither the image nor the folder was written to by any of it.
    assert!(repo.join("said").exists() && !repo.join("one").exists() && !linux.join("usr/bin/tool").exists());

    for (words, why) in [
        (vec!["restore", "a", "9"], "a has no mark 9"),
        (vec!["restore", "a", "first"], "is not the number of a mark"),
        (vec!["fork", "a", "b"], "there is a box called b already"),
        (vec!["tape", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // The layers are kept for as long as a box knows them. The first box gone, the fork still stands.
    let layers = || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().count();
    assert_eq!(layers(), 4);
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    assert_eq!(layers(), 3, "the layer only the first box knew is still there, or one the fork stands on is gone");
    assert_eq!(
        (probe("b", &["read", "/work/two"]), probe("b", &["read", "/usr/bin/tool"])),
        ("second".into(), "installed".into())
    );
    assert!(cardboard(&dir, &["rm", "b"]).status.success());
    assert_eq!(layers(), 0);
}

#[test]
fn a_box_with_more_marks_than_one_top_lies_over_stands_on_them_laid_together() {
    let dir = base("deep");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    // The first mark is of a box at work: a file of the folder deleted, and something installed.
    assert_eq!(probe("a", &["remove", "/work/said"]), "removed");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(out(&cardboard(&dir, &["tape", "a"])), "a@1\n");
    // Then a hundred and four more, each with a file of its own and one file that every mark writes again. They
    // are written into the box's top from out here, which is all a command in the box would do to it.
    let top = dir.join("data/cardboard/boxes/a/files");
    let mut told = String::new();
    for n in 2..=105 {
        fs::write(top.join(format!("f{n}")), n.to_string()).unwrap();
        fs::write(top.join("same"), n.to_string()).unwrap();
        let o = cardboard(&dir, &["tape", "a"]);
        assert_eq!((out(&o), o.status.code()), (format!("a@{n}\n"), Some(0)), "{}", err(&o));
        told.push_str(&err(&o));
    }
    // On the way the older marks were laid together, more than once, and it was said each time. How often depends
    // on how long the paths of this test's folders are: an overlay is handed its layers as one line of text.
    let times = told.matches("were laid together as one layer to stand on").count();
    assert!(times >= 2 && told.starts_with("a: its marks up to "), "{told}");
    // The box runs, over fewer layers than it has marks, and holds what all of them hold.
    assert_eq!((probe("a", &["read", "/work/f2"]), probe("a", &["read", "/work/f105"])), ("2".into(), "105".into()));
    assert_eq!((probe("a", &["read", "/work/same"]), probe("a", &["there", "/work/said"])), ("105".into(), "false".into()));
    assert_eq!(probe("a", &["read", "/usr/bin/tool"]), "installed");
    // Every mark is still its own: the box goes back to one from before, to the first, and forward again.
    let history = out(&cardboard(&dir, &["history", "a"]));
    assert_eq!(history.lines().count(), 105);
    assert!(cardboard(&dir, &["restore", "a", "50"]).status.success());
    assert_eq!((probe("a", &["read", "/work/same"]), probe("a", &["there", "/work/f51"])), ("50".into(), "false".into()));
    assert!(cardboard(&dir, &["restore", "a", "1"]).status.success());
    assert_eq!(
        (probe("a", &["there", "/work/same"]), probe("a", &["there", "/work/said"])),
        ("false".into(), "false".into())
    );
    assert!(cardboard(&dir, &["restore", "a", "105"]).status.success());
    assert_eq!(probe("a", &["read", "/work/same"]), "105");
    // What changed between two marks is read from their own layers, as before.
    let between = out(&cardboard(&dir, &["status", "a", "88", "92"]));
    assert_eq!(
        between,
        "added    /work/f89\nadded    /work/f90\nadded    /work/f91\nadded    /work/f92\nchanged  /work/same\n"
    );
    // A fork stands on the same layers, the one that was laid together among them, and they go when no box knows
    // them any more.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!((probe("b", &["read", "/work/f2"]), probe("b", &["read", "/work/same"])), ("2".into(), "105".into()));
    let layers = || fs::read_dir(dir.join("data/cardboard/layers")).unwrap().count();
    let record = out(&cardboard(&dir, &["audit", "a"]));
    let laid = record.lines().filter(|line| line.contains("laid together as one to stand on")).count();
    assert!(laid >= times, "{record}");
    assert_eq!(layers(), 105 + laid, "a layer for each mark, and one for each time marks were laid together");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    assert_eq!(probe("b", &["read", "/work/f89"]), "89");
    assert!(cardboard(&dir, &["rm", "b"]).status.success());
    assert_eq!(layers(), 0);
}

#[test]
fn a_boxes_home_folder_is_sealed_forked_and_gone_back_to_with_the_rest() {
    let dir = base("home");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat()).0;
    // What a program keeps in its home folder, as an agent keeps what it knows of its own work. A mark seals it,
    // also where nothing else was written.
    assert_eq!(probe("a", &["write", "/home/user/state", "one"]), "written");
    assert_eq!(said(&["tape", "a"]).0, "a@1");
    assert_eq!(said(&["tape", "a"]).0, "a@1: nothing has changed since");
    let layers = dir.join("data/cardboard/layers");
    let sealed: Vec<PathBuf> = fs::read_dir(&layers).unwrap().map(|layer| layer.unwrap().path()).collect();
    assert!(sealed.len() == 1 && sealed[0].join("home/state").exists() && !sealed[0].join("work").exists(), "{sealed:?}");
    assert_eq!(probe("a", &["read", "/home/user/state"]), "one");
    // Written again, with a file beside it and one deleted, and sealed again.
    assert_eq!(probe("a", &["write", "/home/user/state", "two"]), "written");
    assert_eq!(probe("a", &["write", "/home/user/more", "more"]), "written");
    assert_eq!(said(&["tape", "a"]).0, "a@2");
    assert_eq!(probe("a", &["remove", "/home/user/more"]), "removed");
    assert_eq!(probe("a", &["write", "/home/user/unsealed", "by the first"]), "written");
    // A fork has the home folder as the first box has it, and each writes its own from then on.
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert_eq!(
        (probe("b", &["read", "/home/user/state"]), probe("b", &["read", "/home/user/unsealed"])),
        ("two".into(), "by the first".into())
    );
    assert_eq!(probe("b", &["there", "/home/user/more"]), "false");
    assert_eq!(probe("b", &["write", "/home/user/state", "the fork's"]), "written");
    assert_eq!(probe("a", &["read", "/home/user/state"]), "two");
    // Gone back to a mark, the box has the home folder it had then, and at the start an empty one.
    assert!(cardboard(&dir, &["restore", "a", "1"]).status.success());
    assert_eq!(
        (probe("a", &["read", "/home/user/state"]), probe("a", &["there", "/home/user/unsealed"])),
        ("one".into(), "false".into())
    );
    assert!(cardboard(&dir, &["restore", "a", "2"]).status.success());
    assert_eq!(
        (probe("a", &["read", "/home/user/state"]), probe("a", &["read", "/home/user/more"])),
        ("two".into(), "more".into())
    );
    assert!(cardboard(&dir, &["restore", "a", "0"]).status.success());
    assert_eq!(probe("a", &["there", "/home/user/state"]), "false");
    // The home folder is the box's and not your folder's: it is in no list of what changed.
    assert!(cardboard(&dir, &["restore", "a", "3"]).status.success());
    assert_eq!(said(&["status", "a"]), ("nothing was changed".into(), Some(0)));
    assert!(cardboard(&dir, &["rm", "a", "b"]).status.success());
    assert_eq!(fs::read_dir(&layers).unwrap().count(), 0);
}

#[test]
fn a_mark_that_cannot_be_written_down_leaves_what_the_box_wrote_where_it_lay() {
    let dir = base("unsealed");
    let repo = dir.join("repo");
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["create", "a", "--dir", repo.to_str().unwrap()]).0, "created: a\n");
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo written > /work/kept && echo done"]).0, "done");
    // The box can't write down what it stands on: a folder lies where the new writing of it would go.
    let in_the_way = dir.join("data/cardboard/boxes/a/box.json.new");
    fs::create_dir(&in_the_way).unwrap();
    let (_, told, code) = all(&["tape", "a"]);
    assert!(code == Some(4) && told.contains("Nothing was saved: what a wrote lies where it lay"), "{told}");
    // No layer is left that no box knows, which the next clearing of layers would take with the box's work in it.
    let layers = dir.join("data/cardboard/layers");
    assert!(!layers.exists() || fs::read_dir(&layers).unwrap().next().is_none());
    assert_eq!(all(&["history", "a"]).0, "");
    assert_eq!(inside(&dir, "a", &[], &["cat", "/work/kept"]).0, "written");
    // Once it can be written down, the mark holds what the box had written all along.
    fs::remove_dir(&in_the_way).unwrap();
    assert_eq!(all(&["tape", "a"]).0, "a@1\n");
    assert_eq!(all(&["status", "a", "0", "1"]).0, "added    /work/kept\n");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_mark_that_was_stopped_midway_has_what_it_moved_put_back_and_kept_until_then() {
    let dir = base("cut-short");
    let repo = dir.join("repo");
    let all = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (out(&o), err(&o), o.status.code())
    };
    assert_eq!(all(&["create", "a", "--dir", repo.to_str().unwrap()]).0, "created: a\n");
    assert_eq!(all(&["create", "other"]).0, "created: other\n");
    assert_eq!(inside(&dir, "a", &[], &["sh", "-c", "echo written > /work/kept && echo done"]).0, "done");
    // What a mark leaves that was stopped after it had moved the box's work into a layer and before the box had
    // written that layer down: the note of which layer it was, the work in it, and an empty top in its place.
    let (layers, of_box) = (dir.join("data/cardboard/layers"), dir.join("data/cardboard/boxes/a"));
    let layer = layers.join("0123456789abcdef");
    fs::create_dir_all(&layer).unwrap();
    fs::rename(of_box.join("files"), layer.join("work")).unwrap();
    fs::create_dir(of_box.join("files")).unwrap();
    fs::write(of_box.join("sealing"), "0123456789abcdef").unwrap();
    // Another box is removed, which clears the layers that no box names. This one is named by the note.
    assert_eq!(all(&["rm", "other"]).2, Some(0));
    assert_eq!(fs::read_to_string(layer.join("work/kept")).unwrap(), "written\n");
    // Asked what the box changed, it is put back first, or the list would say that the box wrote nothing.
    assert_eq!(all(&["status", "a"]).0, "added    /work/kept\n");
    assert!(!layer.exists() && !of_box.join("sealing").exists());
    // Left so once more, with something written into the top meanwhile, which only a hand from out here could do:
    // nothing is laid over it, and what is said names where the work is and what to do.
    fs::create_dir_all(&layer).unwrap();
    fs::rename(of_box.join("files"), layer.join("work")).unwrap();
    fs::create_dir(of_box.join("files")).unwrap();
    fs::write(of_box.join("files/stray"), "not the box's").unwrap();
    fs::write(of_box.join("sealing"), "0123456789abcdef").unwrap();
    let (_, told, code) = all(&["tape", "a"]);
    assert!(
        code == Some(4) && told.contains("was stopped midway") && told.contains("move it there, or remove the box"),
        "{told}"
    );
    assert_eq!(fs::read_to_string(layer.join("work/kept")).unwrap(), "written\n");
    fs::remove_file(of_box.join("files/stray")).unwrap();
    // The next command in the box finds its work where it lay, and nothing is left of the mark that was not made.
    assert_eq!(inside(&dir, "a", &[], &["cat", "/work/kept"]).0, "written");
    assert!(!layer.exists() && !of_box.join("sealing").exists());
    assert_eq!(all(&["history", "a"]).0, "");
    // A mark seals it as that one would have.
    assert_eq!(all(&["tape", "a"]).0, "a@1\n");
    assert_eq!(all(&["status", "a", "0", "1"]).0, "added    /work/kept\n");
    // And a mark that was stopped after the box had written it down, with only its note left: the mark stands.
    let marks: serde_json::Value = serde_json::from_str(&all(&["history", "a", "--json"]).0).unwrap();
    let sealed = marks["layer"].as_str().unwrap().to_string();
    fs::write(of_box.join("sealing"), &sealed).unwrap();
    assert_eq!(all(&["fork", "a", "b"]).2, Some(0));
    assert!(!of_box.join("sealing").exists() && layers.join(&sealed).join("work/kept").exists());
    assert_eq!(inside(&dir, "b", &[], &["cat", "/work/kept"]).0, "written");
    assert!(cardboard(&dir, &["rm", "a", "b"]).status.success());
}

#[test]
fn a_box_gives_up_old_marks_and_what_only_they_held() {
    let dir = base("forget");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &["--as-root"], &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(said(&["image", "add", "small", "--from", linux.to_str().unwrap()]).1, Some(0));
    assert_eq!(said(&["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).1, Some(0));
    // Four marks one after the other, a branch from the second, and something since.
    for n in ["1", "2", "3", "4"] {
        probe("a", &["write", "/usr/bin/tool", n]);
        probe("a", &["write", &format!("/work/of-{n}"), &format!("only here {n}")]);
        probe("a", &["write", "/home/user/kept", n]);
        assert_eq!(said(&["tape", "a"]).0, format!("a@{n}"));
    }
    assert_eq!(said(&["fork", "a", "b"]).1, Some(0));
    assert_eq!(said(&["restore", "a", "2"]).1, Some(0));
    probe("a", &["write", "/work/branch", "a branch"]);
    assert_eq!(said(&["tape", "a"]).0, "a@5");
    let (text, code) = said(&["prune", "a", "3"]);
    assert!(code == Some(4) && text.contains("holds what did not come from mark 3"), "{text}");
    assert_eq!(said(&["restore", "a", "4"]).1, Some(0));
    probe("a", &["write", "/work/of-3", "written over"]);

    assert_eq!(said(&["prune", "a", "3"]).0, "a: 3 marks deleted; mark 3 and what came from it are kept");
    let holds = |name: &str| ["of-1", "of-2", "of-3", "of-4"].map(|file| probe(name, &["read", &format!("/work/{file}")]));
    assert_eq!(holds("a"), ["only here 1", "only here 2", "written over", "only here 4"]);
    assert_eq!((probe("a", &["read", "/usr/bin/tool"]), probe("a", &["read", "/home/user/kept"])), ("4".into(), "4".into()));
    assert_eq!(out(&cardboard(&dir, &["history", "a", "--json"])).lines().count(), 2, "marks 3 and 4");
    assert!(said(&["audit", "a"]).0.contains("3 marks deleted, all but mark 3"));
    // No number is given twice, not even that of a mark that is gone.
    assert_eq!(said(&["tape", "a"]).0, "a@6");
    // It goes back to what it kept and to its beginning, what it changed is told as before, and the fork has all.
    assert_eq!(said(&["restore", "a", "3"]).1, Some(0));
    assert_eq!((probe("a", &["read", "/usr/bin/tool"]), probe("a", &["there", "/work/of-4"])), ("3".into(), "false".into()));
    let all = "added    /usr/bin/tool\nadded    /work/of-1\nadded    /work/of-2\nadded    /work/of-3";
    assert_eq!(said(&["status", "a"]).0, all);
    let (text, code) = said(&["restore", "a", "2"]);
    assert!(code == Some(4) && text.contains("a has no mark 2"), "{text}");
    assert_eq!(said(&["restore", "b", "1"]).1, Some(0));
    assert_eq!((probe("b", &["read", "/usr/bin/tool"]), probe("b", &["there", "/work/of-2"])), ("1".into(), "false".into()));
    // What only the marks of before held is on the disk no more once nothing else stands on it.
    assert_eq!(said(&["rm", "b"]).1, Some(0));
    let layers = dir.join("data/cardboard/layers");
    let left = |text: &str| Command::new("grep").args(["-rlq", "--", text]).arg(&layers).status().unwrap().success();
    assert!(!left("a branch") && left("only here 1"));
    assert_eq!(said(&["restore", "a", "0"]).1, Some(0));
    assert_eq!(probe("a", &["there", "/work/of-1"]), "false");
    assert!(said(&["prune", "a", "9"]).0.contains("a has no mark 9"));
    assert_eq!(said(&["rm", "a"]).1, Some(0));
    assert_eq!(fs::read_dir(&layers).unwrap().count(), 0);
}

/// What a box takes on disk is its own until a fork is made of the same marks, and is again when that fork is gone.
#[test]
fn what_a_box_takes_on_disk_is_told_apart_from_what_it_shares() {
    let dir = base("disk");
    let linux = dir.join("linux");
    let takes = || -> std::collections::BTreeMap<String, (f64, f64)> {
        let o = cardboard(&dir, &["disk", "--json"]);
        assert!(o.status.success(), "{}", err(&o));
        let lines = out(&o).lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()).collect::<Vec<_>>();
        let of = |line: &serde_json::Value, key: &str| line[key].as_f64().unwrap_or(-1.0);
        let named = |line: &serde_json::Value| {
            let name = ["box", "image"].iter().find_map(|kind| line[*kind].as_str()).unwrap_or("all").to_string();
            let own = if name == "all" { of(line, "all_mb") } else { of(line, "own_mb") };
            (name, (own, of(line, "shared_mb")))
        };
        lines.iter().map(named).collect()
    };
    let writes = |name: &str, file: &str, mb: u32| {
        let o = cardboard(
            &dir,
            &["exec", name, "--", "dd", "if=/dev/zero", &format!("of={file}"), "bs=1M", &format!("count={mb}")],
        );
        assert!(o.status.success(), "{}", err(&o));
    };
    let near = |is: f64, mb: f64| (mb..mb + 1.5).contains(&is);
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    writes("a", "first", 20);
    assert!(near(takes()["a"].0, 20.0) && takes()["a"].1 == 0.0, "{:?}", takes());
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    writes("b", "second", 5);
    let now = takes();
    assert!(near(now["a"].0, 0.0) && near(now["a"].1, 20.0), "{now:?}");
    assert!(near(now["b"].0, 5.0) && near(now["b"].1, 20.0), "{now:?}");
    assert!(now["small"].0 > 0.0 && near(now["all"].0, 25.0 + now["small"].0), "{now:?}");
    let said = out(&cardboard(&dir, &["disk"]));
    assert!(said.starts_with("box  b  5.") && said.contains(" MB shared\n") && said.contains("\nimage  small  "), "{said}");
    assert!(cardboard(&dir, &["rm", "b"]).status.success());
    let now = takes();
    assert!(near(now["a"].0, 20.0) && now["a"].1 == 0.0 && !now.contains_key("b"), "{now:?}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    assert!(cardboard(&dir, &["image", "rm", "small"]).status.success());
    assert!(takes()["all"].0 < 0.1);
}

/// One command is tried several ways at once: the first that passes is kept, the others end and go, and the folder and
/// the box that was forked are as they were.
#[test]
fn a_command_is_raced_and_the_first_that_passes_is_kept() {
    let dir = base("race");
    for (name, group, boundary) in [("a", "", ""), ("b", "none", ""), ("c", "none", "landlock")] {
        let of = dir.join("repo");
        let command = |words: &[&str]| {
            let mut c = Command::new(&built().0);
            c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
            c.env("CARDBOARD_CGROUP", group);
            c
        };
        let all = |words: &[&str]| {
            let o = command(words).output().unwrap();
            (out(&o), err(&o), o.status.code())
        };
        let there = || -> Vec<String> {
            let lines = all(&["list", "--json"]).0;
            let names = lines.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["name"].clone());
            names.map(|name| name.as_str().unwrap().to_string()).filter(|its| its.starts_with(name)).collect()
        };
        let mut make = vec!["create", name, "--dir", of.to_str().unwrap()];
        if !boundary.is_empty() {
            make.extend(["--boundary", boundary]);
        }
        assert!(command(&make).status().unwrap().success());
        let way = |n: u32| format!("{name}-{n}");
        // The second passes, and what the others had started is over with them.
        let theirs = &landlock::mine(&format!("47{}.", name.as_bytes()[0] - b'a'));
        let line =
            format!("echo way $CARDBOARD_WAY > new; test $CARDBOARD_WAY = 2 || {{ sleep {theirs} & sleep {theirs}; }}");
        let (said, beside, code) = all(&["race", name, "--ways", "3", "--", "sh", "-c", &line]);
        assert!(code == Some(0) && said.contains(&format!("{}: passed after", way(2))), "{said}{beside}");
        assert!(said.ends_with(&format!("first: {}\n", way(2))) && said.matches(": stopped after").count() == 2, "{said}");
        assert_eq!((there(), landlock::asleep(theirs)), (vec![name.to_string(), way(2)], 0));
        assert!(!of.join("new").exists() && !all(&["status", name]).0.contains("new"));
        assert!(all(&["audit", name]).0.contains(&format!("raced 3 ways: {} passed first", way(2))));
        let into = dir.join(format!("into-{name}"));
        fs::create_dir_all(&into).unwrap();
        assert_eq!(all(&["unpack", &way(2), "--to", into.to_str().unwrap()]).2, Some(0));
        assert_eq!(fs::read_to_string(into.join("new")).unwrap(), "way 2\n");
        // A name that is taken is found before anything is forked.
        let (_, beside, code) = all(&["race", name, "--ways", "3", "--", "true"]);
        assert!(code == Some(4) && beside.contains(&format!("there is a box called {} already", way(2))), "{beside}");
        assert_eq!(there(), [name.to_string(), way(2)]);
        assert_eq!(all(&["rm", &way(2)]).2, Some(0));
        // The check says who passed, in the box as the command left it.
        let line = "echo $CARDBOARD_WAY > new; test $CARDBOARD_WAY != 1 || { echo no luck; exit 7; }";
        let check = ["race", name, "--ways", "3", "--check", "grep -q 3 new || { echo not three; exit 5; }"];
        let (said, beside, code) = all(&[&check[..], &["--all", "--", "sh", "-c", line]].concat());
        assert!(code == Some(0) && said.ends_with(&format!("first: {}\n", way(3))), "{said}{beside}");
        assert!(said.lines().any(|l| l.starts_with(&format!("{}: ended with 7", way(1))) && l.ends_with(": no luck")));
        let unchecked = format!("{}: the check ended with 5", way(2));
        assert!(said.lines().any(|l| l.starts_with(&unchecked) && l.ends_with(": not three")), "{said}");
        assert_eq!(there(), [name.to_string(), way(1), way(2), way(3)]);
        assert_eq!(all(&["logs", &way(2)]).0, "not three\n");
        assert_eq!(all(&["rm", &way(1), &way(2), &way(3)]).2, Some(0));
        // Where none passes, all are kept to look at.
        let (said, beside, code) = all(&["race", name, "--ways", "2", "--", "false"]);
        assert!(code == Some(1) && !said.contains("first") && beside.contains("none passed"), "{said}{beside}");
        assert_eq!(there(), [name.to_string(), way(1), way(2)]);
        assert!(all(&["audit", name]).0.contains("raced 2 ways: none passed"));
        assert_eq!(all(&["rm", &way(1), &way(2)]).2, Some(0));
        if in_a_vm() {
            continue;
        }
        // A way that somebody stops did not pass, though its command ends with 0 then, and one that is dropped meanwhile
        // or that somebody has open does not keep the others there.
        let line = "trap 'exit 0' TERM; case $CARDBOARD_WAY in 1) while :; do sleep 0.02; done;; 2) exit 3;; 3) exit 4;; esac; until test -e go; do sleep 0.02; done";
        let mut race = command(&["race", name, "--ways", "4", "--", "sh", "-c", line]);
        let race = race.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        until("the second and the third to be over", || {
            let ended = |way: &str| all(&["audit", way]).0.contains("ended with");
            there().len() == 5 && ended(&way(2)) && ended(&way(3))
        });
        assert_eq!(all(&["stop", &way(1)]).2, Some(0));
        assert_eq!(all(&["rm", &way(2)]).2, Some(0));
        let mut open = command(&["exec", &way(3), "--", "sleep", theirs]);
        let mut open = open.stdout(std::process::Stdio::null()).spawn().unwrap();
        until("somebody to look at the third", || landlock::asleep(theirs) == 1);
        assert_eq!(all(&["exec", &way(4), "--", "touch", "go"]).2, Some(0));
        let race = race.wait_with_output().unwrap();
        let (said, beside) = (out(&race), err(&race));
        assert!(race.status.code() == Some(0) && said.ends_with(&format!("first: {}\n", way(4))), "{said}{beside}");
        assert!(
            said.contains(&format!("{}: ended with 125", way(1))) && said.contains(": the command was stopped"),
            "{said}"
        );
        assert!(beside.contains(&format!("{} is still there", way(3))), "{beside}");
        assert!(beside.contains(&format!("`cardboard rm {}` removes them", way(3))), "{beside}");
        assert_eq!(there(), [name.to_string(), way(3), way(4)]);
        assert_eq!(all(&["stop", &way(3)]).2, Some(0));
        open.wait().unwrap();
        assert_eq!(all(&["rm", &way(3), &way(4)]).2, Some(0));
        // A race for all that is stopped once one has passed says so by its end too.
        let line = format!("test $CARDBOARD_WAY = 1 || sleep {theirs}");
        let mut race = command(&["race", name, "--ways", "2", "--all", "--", "sh", "-c", &line]);
        let race = race.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        until("the first to pass", || landlock::asleep(theirs) == 1 && all(&["audit", &way(1)]).0.contains("ended with 0"));
        assert!(Command::new("kill").arg(race.id().to_string()).status().unwrap().success());
        let race = race.wait_with_output().unwrap();
        assert!(race.status.code() == Some(1) && err(&race).contains("before every way was over"), "{}", err(&race));
        assert_eq!(all(&["rm", &way(1), &way(2)]).2, Some(0));
        // A race that is stopped, or killed, leaves nothing running.
        for signal in ["-TERM", "-KILL"] {
            let mut race = command(&["race", name, "--ways", "2", "--", "sleep", theirs]);
            let mut race = race.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
            until("both ways to run", || landlock::asleep(theirs) == 2);
            assert!(Command::new("kill").args([signal, &race.id().to_string()]).status().unwrap().success());
            assert_eq!(race.wait().unwrap().code(), (signal == "-TERM").then_some(1));
            until("both ways to be over", || landlock::asleep(theirs) == 0);
            assert_eq!(there(), [name.to_string(), way(1), way(2)]);
            until("both boxes to be let go", || all(&["rm", &way(1), &way(2)]).2 == Some(0));
        }
        for (words, why) in [
            (vec!["race", name, "--", "true"], "say how many ways"),
            (vec!["race", name, "--ways", "0", "--", "true"], "give a number from 1 to 64"),
            (vec!["race", name, "--ways", "65", "--", "true"], "give a number from 1 to 64"),
            (vec!["race", name, "--ways", "2"], "write what each way runs"),
            (vec!["race", name, "--ways", "2", "--memory", "none", "--", "true"], "give a whole number above 0"),
            (vec!["race", name, "--ways", "2", "--colour", "--", "true"], "don't know `--colour`"),
            (vec!["race", name, "--ways", "2", "--as-root", "--", "true"], "has no system of its own"),
            (vec!["race", name, "--ways", "2", "--policy", "no", "--", "true"], "give --ask as well"),
            (vec!["race", "nobody", "--ways", "2", "--", "true"], "no box called nobody"),
        ] {
            let (_, beside, code) = all(&words);
            assert!(code == Some(4) && beside.contains(why), "{words:?}: {beside}");
        }
        assert_eq!(there(), [name.to_string()]);
        assert_eq!(all(&["exec", name, "--", "cat", "said"]).0, "from the folder\n");
    }
}

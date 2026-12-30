//! Caches that boxes share: read by all, changed by none, and added to on purpose.

use super::*;

#[test]
fn what_one_box_fetched_is_there_for_every_box_and_none_can_change_it() {
    let dir = base("caches");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let ok = |words: &[&str]| {
        let (text, code) = said(words);
        assert_eq!(code, Some(0), "{words:?}: {text}");
        text
    };
    let sh = |name: &str, line: &str| inside(&dir, name, &[], &["sh", "-c", line]).0;
    let layers = || cardboard_layers(&dir);
    ok(&["image", "add", "small", "--from", linux.to_str().unwrap()]);
    for name in ["a", "b"] {
        ok(&["create", name, "--dir", repo.to_str().unwrap(), "--cache", "npm", "--cache", "mine:.cache/mine"]);
    }
    assert_eq!(said(&["cache", "add", "npm", "--from-box", "a"]).0, "a has added nothing to the cache npm");
    assert!(ok(&["cache", "list"]).starts_with("no cache holds anything"));

    // What one box writes there is its own, until it is added.
    assert_eq!(sh("a", "echo one > ~/.npm/one; mkdir ~/.npm/in; echo two > ~/.npm/in/two; echo x > ~/.cache/mine/x"), "");
    assert_eq!(sh("b", "ls -A ~/.npm ~/.cache/mine | tr '\\n' ' '"), "/home/user/.cache/mine:  /home/user/.npm:");
    assert_eq!(ok(&["cache", "add", "npm", "--from-box", "a"]), "cache: npm, with what a added");
    assert!(ok(&["audit", "a"]).contains("what it added to the cache npm was put into it, for others to read"));
    for name in ["a", "b"] {
        assert_eq!(sh(name, "cat ~/.npm/one ~/.npm/in/two | tr '\\n' ' '"), "one two");
    }
    assert_eq!(sh("b", "ls -A ~/.cache/mine"), "");

    // What another does to it there changes nothing for the first, also through a second name for the same file.
    assert_eq!(
        sh("b", "rm -r ~/.npm/in; ln ~/.npm/one ~/.npm/link; echo changed > ~/.npm/link; cat ~/.npm/link"),
        "changed"
    );
    assert_eq!(sh("a", "cat ~/.npm/one ~/.npm/in/two; ls ~/.npm | tr '\\n' ' '"), "one\ntwo\nin one");
    // A box that wrote there stands on the cache as it was, and one that did not has what was added since.
    assert_eq!(sh("a", "echo three > ~/.npm/three"), "");
    ok(&["cache", "add", "npm", "--from-box", "a"]);
    assert_eq!((sh("a", "cat ~/.npm/three"), sh("b", "ls ~/.npm | tr '\\n' ' '")), ("three".into(), "link one".into()));

    // It is no part of what a box is marked, forked, changed or made an image of, and a fork shows it.
    assert_eq!(ok(&["tape", "a"]), "a has written nothing yet, so there is nothing to mark");
    assert_eq!(ok(&["status", "a"]), "nothing was changed");
    ok(&["fork", "a", "c"]);
    assert_eq!(sh("c", "cat ~/.npm/three"), "three");
    let listed = ok(&["list", "--json"]);
    assert_eq!(listed.matches(r#""caches":["npm","mine"]"#).count(), 3, "{listed}");

    // The place in a home folder that was sealed before, and a box with a system and a network of no kind.
    ok(&["create", "d", "--image", "small", "--cache", "npm:.deep/er/npm"]);
    let probe = |words: &[&str]| inside(&dir, "d", &[], &[&["/bin/probe"][..], words].concat()).0;
    assert_eq!(probe(&["read", "/home/user/.deep/er/npm/three"]), "three");
    assert_eq!(probe(&["write", "/home/user/beside", "x"]), "written");
    assert_eq!(ok(&["tape", "d"]), "d@1");
    assert_eq!(probe(&["read", "/home/user/.deep/er/npm/one"]), "one");
    assert_eq!(probe(&["write", "/home/user/.deep/er/npm/from-d", "d"]), "written");
    assert_eq!(ok(&["tape", "d"]), "d@1: nothing has changed since");

    // An adding that was stopped midway is put back, whether its cache had it by then or not.
    let of_c = |file: &str| dir.join("data/cardboard/boxes/c").join(file);
    assert_eq!(sh("c", "echo four > ~/.npm/four"), "");
    fs::create_dir_all(dir.join("data/cardboard/layers/stopped")).unwrap();
    fs::rename(of_c("caches/npm"), dir.join("data/cardboard/layers/stopped/cache")).unwrap();
    fs::write(of_c("caches-adding"), r#"["npm","stopped"]"#).unwrap();
    ok(&["create", "gone"]);
    ok(&["rm", "gone"]);
    assert_eq!(sh("c", "cat ~/.npm/four ~/.npm/three | tr '\n' ' '"), "four three");
    assert!(!of_c("caches-adding").exists() && !dir.join("data/cardboard/layers/stopped").exists());
    assert_eq!(sh("c", "rm ~/.npm/four"), "");
    // What a box added counts against its room on disk before a command starts, and a closed folder on the way is opened.
    assert_eq!(sh("c", "head -c 3000000 /dev/urandom > ~/.npm/large"), "");
    let (text, code) = inside(&dir, "c", &["--disk", "2"], &["true"]);
    assert!(code != Some(0) && text.contains("disk"), "{code:?}: {text}");
    assert_eq!(sh("c", "rm ~/.npm/large; mkdir -p ~/.cache; chmod 600 ~/.cache"), "");
    assert_eq!(sh("c", "ls ~/.cache/mine; cat ~/.npm/three"), "three");

    // Many addings are laid together, and nothing that is still read is cleared away.
    for n in 0..10 {
        assert_eq!(sh("c", &format!("echo {n} > ~/.npm/n{n}; echo {n} > ~/.npm/last; rm -f ~/.npm/n{}", n - 2)), "");
        ok(&["cache", "add", "npm", "--from-box", "c"]);
    }
    assert_eq!(
        sh("a", "cat ~/.npm/last ~/.npm/one ~/.npm/in/two; ls ~/.npm | tr '\\n' ' '"),
        "9\none\ntwo\nin last n8 n9 one three"
    );
    assert_eq!(sh("b", "ls ~/.npm | tr '\\n' ' '"), "link one");
    assert!(ok(&["cache", "list"]).starts_with("npm  ") && ok(&["disk"]).contains("cache  npm  "));
    assert!(layers() <= 12, "{} layers", layers());

    // A folder that was deleted and is there again, and that a box makes anew, has what that box put there alone.
    for line in ["mkdir ~/.npm/q; echo 1 > ~/.npm/q/1", "rm -r ~/.npm/q", "mkdir ~/.npm/q; echo 2 > ~/.npm/q/2"] {
        assert_eq!(sh("c", line), "");
        ok(&["cache", "add", "npm", "--from-box", "c"]);
    }
    assert_eq!(sh("c", "rm -r ~/.npm/q; mkdir ~/.npm/q; echo 3 > ~/.npm/q/3; chmod 555 ~/.npm/q"), "");
    ok(&["cache", "add", "npm", "--from-box", "c"]);
    assert_eq!(sh("a", "ls ~/.npm/q; stat -c %a ~/.npm/q"), "3\n555");

    // Dropped, it is empty for a box that wrote nothing there, and as it was for one that did.
    ok(&["cache", "rm", "npm"]);
    assert_eq!((sh("a", "ls -A ~/.npm"), sh("b", "cat ~/.npm/one")), (String::new(), "changed".into()));
    assert_eq!(probe(&["read", "/home/user/.deep/er/npm/three"]), "three");
    ok(&["rm", "a", "b", "c", "d"]);
    assert_eq!(layers(), 0);
    // An idle box that added nothing keeps no layer of a cache that is gone.
    ok(&["create", "g", "--cache", "npm"]);
    ok(&["create", "h", "--cache", "npm", "--cache", "npm.new:.y"]);
    assert_eq!(sh("g", "echo g > ~/.npm/g"), "");
    ok(&["cache", "add", "npm", "--from-box", "g"]);
    assert_eq!((sh("g", "cat ~/.npm/g"), sh("h", "echo y > ~/.y/y; cat ~/.npm/g")), ("g".into(), "g".into()));
    assert_eq!(sh("h", "cat ~/.y/y ~/.npm/g | tr '\n' ' '"), "y g");
    ok(&["cache", "rm", "npm"]);
    assert_eq!(layers(), 0);
    ok(&["rm", "g", "h"]);
    // Nor does the one that was added from, before its next command. And what an adding moved stays where another box had
    // it from the cache.
    ok(&["create", "g", "--cache", "npm"]);
    ok(&["create", "h", "--cache", "npm"]);
    assert_eq!(sh("g", "echo g > ~/.npm/g"), "");
    ok(&["cache", "add", "npm", "--from-box", "g"]);
    ok(&["cache", "rm", "npm"]);
    assert_eq!(layers(), 0);
    assert_eq!(sh("g", "echo g > ~/.npm/g"), "");
    ok(&["cache", "add", "npm", "--from-box", "g"]);
    assert_eq!(sh("h", "echo h > ~/.npm/h; cat ~/.npm/g"), "g");
    let on = fs::read_to_string(dir.join("data/cardboard/boxes/h/caches-on/npm")).unwrap();
    let id = on.trim_matches(['[', ']', '"']);
    fs::write(dir.join("data/cardboard/boxes/g/caches-adding"), format!(r#"["npm","{id}"]"#)).unwrap();
    ok(&["cache", "rm", "npm"]);
    assert_eq!((sh("g", "ls ~/.npm"), sh("h", "cat ~/.npm/g ~/.npm/h | tr '\\n' ' '")), (String::new(), "g h".into()));
    ok(&["rm", "g", "h"]);

    // One command in a box of its own has it too, and one that is added from while it runs is refused.
    ok(&["create", "e", "--cache", "pip"]);
    assert_eq!(sh("e", "echo wheel > ~/.cache/pip/wheel"), "");
    let mut runs = started(&dir, "e", &[], &["sleep", "300"]);
    until("the box to run", || said(&["list", "--json"]).0.contains(r#""running":true"#));
    let (text, code) = said(&["cache", "add", "pip", "--from-box", "e"]);
    assert!(code == Some(4) && text.contains("is running a command"), "{text}");
    ok(&["stop", "e"]);
    let _ = runs.wait();
    ok(&["cache", "add", "pip", "--from-box", "e"]);
    assert_eq!(ok(&["run", "--cache", "pip", "--", "cat", "/home/user/.cache/pip/wheel"]), "wheel");
    for (words, why) in [
        (vec!["create", "f", "--cache", "pnpm"], "known by their name are npm, pip"),
        (vec!["create", "f", "--cache", "npm", "--cache", "npm"], "are one cache"),
        (vec!["create", "f", "--cache", "x:../x"], "is a folder in the box's home folder"),
        (vec!["create", "f", "--cache", "npm", "--boundary", "landlock"], "nothing is mounted in such a box"),
        (vec!["cache", "add", "npm", "--from-box", "e"], "e shows no cache called npm"),
        (vec!["cache", "add", "npm", "--from-box", "nobody"], "no box called nobody"),
        (vec!["cache", "rm", "npm"], "no cache called npm"),
        (vec!["cache", "rm", "../boxes"], "can't be the name of a cache"),
        (vec!["cache", "clear"], "cardboard cache add CACHE"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
}

/// How many layers the store of a test holds.
fn cardboard_layers(dir: &Path) -> usize {
    fs::read_dir(dir.join("data/cardboard/layers")).map_or(0, |all| all.count())
}

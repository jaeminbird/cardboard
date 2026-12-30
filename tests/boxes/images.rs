//! An image: fetched by its name, laid part over part, with a system of its own for the box.

use super::*;

#[test]
fn a_box_has_a_system_of_its_own_and_root_in_it() {
    let dir = base("box");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let o = cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: small\n", ""));
    let o = cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("created: a\n", ""));

    // The command is this user, sees the image's system and the folder, and writes to the folder's place alone.
    // SAFETY: reads a number and can't fail.
    let me = unsafe { libc_getuid() }.to_string();
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "id"]), (me.clone(), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/os"]).0, "the image's own");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/said"]).0, "from the folder");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/work/new", "by the box"]).0, "written");
    let (said, code) = inside(&dir, "a", &[], &["/bin/probe", "write", "/usr/bin/tool", "x"]);
    assert!(
        said.starts_with("refused") && code == Some(1),
        "the system took a write from a command that is not root: {said}"
    );

    // Root in the box writes to its system, also where the image gives no write bit, and may give a file away.
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "id"]), ("0".to_string(), Some(0)));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    let (said, code) = inside(&dir, "a", &["--as-root"], &["/bin/probe", "give", "/usr/bin/tool", "33"]);
    // The call is answered as done and the kernel does nothing: the file is still root's.
    assert_eq!((said.as_str(), code), ("given, and it belongs to 0", Some(0)));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "env", "APT_CONFIG"]).0, "/run/apt.conf");
    assert_eq!(
        inside(&dir, "a", &["--as-root"], &["/bin/probe", "read", "/run/apt.conf"]).0,
        "APT::Sandbox::User \"root\";"
    );
    // What root installed is there for the next command, which is not root.
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/bin/tool"]).0, "installed");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/work/new"]).0, "by the box");

    // None of it is in the image or in the folder, and a second box on the same image has none of it.
    assert!(!linux.join("usr/bin/tool").exists() && !repo.join("new").exists());
    let image = dir.join("data/cardboard/images/small/files");
    assert!(!image.join("usr/bin/tool").exists(), "the image was written to");
    assert!(cardboard(&dir, &["create", "b", "--image", "small"]).status.success());
    assert_eq!(inside(&dir, "b", &[], &["/bin/probe", "there", "/usr/bin/tool"]).0, "false");
    assert_eq!(inside(&dir, "b", &[], &["/bin/probe", "there", "/work/said"]).0, "false");
    // The two files a box has its own of are in no layer.
    let top = dir.join("data/cardboard/boxes/a/system/top");
    assert_eq!(fs::read_to_string(top.join("usr/bin/tool")).unwrap(), "installed");
    assert!(fs::read_to_string(top.join("etc/hosts")).unwrap_or_default().is_empty(), "the box's hosts are in its layer");

    let o = cardboard(&dir, &["list"]);
    let listed = out(&o);
    assert!(
        listed.contains("on the image small, with ") && listed.contains("b  ") && listed.lines().count() == 2,
        "{listed}"
    );
    // The same for a program: an object in a line for each box, and for each thing this machine has or lacks.
    let lines = |words: &[&str]| -> Vec<serde_json::Value> {
        out(&cardboard(&dir, words)).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let boxes = lines(&["list", "--json"]);
    assert_eq!(boxes.len(), 2);
    assert_eq!(
        (boxes[0]["name"].as_str(), boxes[0]["image"].as_str(), boxes[0]["of"].as_str()),
        (Some("a"), Some("small"), repo.to_str())
    );
    assert!(boxes[1].get("of").is_none() && boxes[1].get("running").is_none() && boxes[1]["marks"] == 0, "{boxes:?}");
    let has = lines(&["doctor", "--json"]);
    assert!(has.len() > 4 && has[..has.len() - 1].iter().all(|line| line["state"].is_string() && line["what"].is_string()));
    assert!(has[has.len() - 1]["boxes"] == true && has[has.len() - 1]["by_landlock"].is_boolean(), "{has:?}");
    for (words, why) in [
        (vec!["image", "rm", "small"], "2 boxes stand on the image small: a, b; drop them first"),
        (vec!["image", "add", "small", "--from", linux.to_str().unwrap()], "there is an image called small already"),
        (vec!["image", "add", "other", "--from", repo.to_str().unwrap()], "it holds neither `usr` nor `bin`"),
        (
            vec!["image", "add", "other", "--from", linux.join("etc/os").to_str().unwrap()],
            "does not look like a tar archive",
        ),
        (vec!["create", "a"], "there is a box called a already"),
        (vec!["create", "c", "--image", "no pe"], "no image called no pe is here, and it can't be fetched"),
        (vec!["exec", "nope", "--", "true"], "no box called nope"),
        (vec!["exec", "a", "true"], "put `--` before the command"),
        (vec!["create", "../x"], "can't be the name of a box"),
    ] {
        let o = cardboard(&dir, &words);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{words:?}: {}", err(&o));
    }
    // A box without an image sees this machine's programs, and has no system for a root to be root over.
    assert!(cardboard(&dir, &["create", "plain", "--dir", repo.to_str().unwrap()]).status.success());
    let o = cardboard(&dir, &["exec", "plain", "--as-root", "--", "true"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("has no system of its own"), "{}", err(&o));
    assert_eq!(inside(&dir, "plain", &[], &["cat", "/work/said"]).0, "from the folder");

    // Taken apart, they are gone, and what they stood on is as it was.
    assert!(cardboard(&dir, &["rm", "a", "b", "plain"]).status.success());
    assert_eq!(out(&cardboard(&dir, &["list"])), "");
    assert!(cardboard(&dir, &["image", "rm", "small"]).status.success());
    assert!(!dir.join("data/cardboard/images/small").exists() && linux.join("bin/probe").exists());
    assert_eq!(fs::read_to_string(repo.join("said")).unwrap(), "from the folder\n");
}

#[test]
fn an_image_is_fetched_by_its_name_and_laid_part_over_part() {
    let dir = base("fetched");
    let (_served, host) = registry(&dir);
    let image = format!("{host}/test/small:1");

    // Putting a box up on an image that is not here fetches it: the registry wants a pass first and hands one out,
    // names the image for several kinds of machine, and its parts are held against their checksums.
    let o = cardboard(&dir, &["create", "a", "--image", &image]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("created: a\n", format!("fetching {image}\n").as_str()));
    let listed = out(&cardboard(&dir, &["image", "list"]));
    assert!(listed.starts_with("small:1  ") && listed.trim_end().ends_with(&format!("from {image}")), "{listed}");
    let listed: serde_json::Value = serde_json::from_str(&out(&cardboard(&dir, &["image", "list", "--json"]))).unwrap();
    assert_eq!((listed["name"].as_str(), listed["from"].as_str()), (Some("small:1"), Some(image.as_str())));
    assert!(listed["checksum"].as_str().is_some_and(|sum| sum.starts_with("sha256:")), "{listed}");
    // The second part lies over the first: what it deleted is gone, and the folder it started anew holds its own.
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/os"]).0, "the first part's");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/new"]).0, "the second part's");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "there", "/etc/old"]).0, "false");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "there", "/usr/keep/a"]).0, "false");
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/usr/keep/c"]).0, "c");
    // Each part is kept by itself under its checksum, and what it deletes is no longer written as files of a name.
    let store = dir.join("data/cardboard/parts");
    let kept = || -> Vec<PathBuf> {
        let all = fs::read_dir(&store).unwrap().map(|entry| entry.unwrap().path());
        all.filter(|part| !part.file_name().unwrap().to_str().unwrap().starts_with('.')).collect()
    };
    assert_eq!(kept().len(), 2);
    assert!(kept().iter().all(|part| !part.join("etc/.wh.old").exists() && !part.join("usr/keep/.wh..wh..opq").exists()));
    assert!(!dir.join("data/cardboard/images/small:1/files").exists());
    // Root in the box writes where the image came without a write bit.
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "x"]).0, "written");
    // Without a command, the one the image names is run, with the image's variables. A command by its name alone is
    // found where the image says programs are, and a variable given here stands over the image's.
    let o = cardboard(&dir, &["exec", "a"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("from the image\n", ""));
    assert_eq!(inside(&dir, "a", &[], &["probe", "env", "GREETING"]).0, "from the image");
    // But for the home folder: the image means its own user's, and the box's is the one a command can write to.
    assert_eq!(inside(&dir, "a", &[], &["probe", "env", "HOME"]).0, "/home/user");
    assert_eq!(inside(&dir, "a", &["--env", "HOME=/srv/app"], &["probe", "env", "HOME"]).0, "/srv/app");
    assert_eq!(inside(&dir, "a", &["--env", "GREETING=from here"], &["probe", "env", "GREETING"]).0, "from here");
    // A command starts in the folder the image names for it, which is made where the image does not have it. In a
    // box that works on a folder of yours, it starts in that.
    assert_eq!(inside(&dir, "a", &[], &["probe", "where"]).0, "/srv/app");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["probe", "write", "made-here", "x"]).0, "written");
    assert_eq!(inside(&dir, "a", &[], &["probe", "read", "/srv/app/made-here"]).0, "x");
    let repo = dir.join("repo");
    assert!(
        cardboard(&dir, &["create", "on-a-folder", "--image", "small:1", "--dir", repo.to_str().unwrap()]).status.success()
    );
    assert_eq!(inside(&dir, "on-a-folder", &[], &["probe", "where"]).0, "/work");
    assert!(cardboard(&dir, &["rm", "on-a-folder"]).status.success());
    // Where the image says its programs are, a command still finds the one it asks this side with, by its name.
    let (told, code) = inside(&dir, "a", &[], &["cardboard", "ask", "host", "pypi.org"]);
    assert!(code == Some(2) && told.contains("nobody is there to ask"), "{told}");
    let o = cardboard(&dir, &["exec", "a", "probe", "id"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("put `--` before the command"), "{}", err(&o));
    // A second box on it fetches nothing, and it can be fetched under another name.
    let o = cardboard(&dir, &["create", "b", "--image", "small:1"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("created: b\n", ""));
    let o = cardboard(&dir, &["image", "pull", &image, "--as", "again"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: again\n", ""));
    assert_eq!(kept().len(), 2, "an image under another name is made of the parts that are here");

    // An image the registry does not have, and a name that is no image's.
    let o = cardboard(&dir, &["image", "pull", &format!("{host}/test/small:2")]);
    assert!(o.status.code() == Some(4) && err(&o).contains("has no image test/small:2"), "{}", err(&o));
    let o = cardboard(&dir, &["create", "c", "--image", "not an image"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("is not the name of an image"), "{}", err(&o));
    // A part stays as long as an image is made of it, and goes with the last one that is.
    assert!(cardboard(&dir, &["rm", "a", "b"]).status.success());
    assert!(cardboard(&dir, &["image", "rm", "small:1"]).status.success());
    assert_eq!(kept().len(), 2);
    assert!(cardboard(&dir, &["image", "rm", "again"]).status.success());
    assert!(kept().is_empty());
    // A registry that says to slow down is asked again, for the list and for each part.
    let o = cardboard(&dir, &["image", "pull", &format!("{host}/test/busy:1"), "--as", "busy"]);
    assert_eq!((out(&o).as_str(), err(&o).as_str()), ("image: busy\n", ""));
    assert_eq!(kept().len(), 2);
    assert!(cardboard(&dir, &["image", "rm", "busy"]).status.success());
    assert!(kept().is_empty());
    // A part that is not what the registry said it is: nothing of the image is kept, the parts that were right
    // neither.
    let blobs = dir.join("served/blobs");
    let mut parts: Vec<PathBuf> = fs::read_dir(&blobs).unwrap().map(|entry| entry.unwrap().path()).collect();
    parts.sort_by_key(|part| std::cmp::Reverse(fs::metadata(part).unwrap().len()));
    let part = parts.remove(0);
    fs::write(&part, "something else").unwrap();
    let o = cardboard(&dir, &["image", "pull", &image, "--as", "changed"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("is not what the registry said it is"), "{}", err(&o));
    assert!(!dir.join("data/cardboard/images/changed").exists());
    let left: Vec<String> = fs::read_dir(&store).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, [".lock"]);
}

#[test]
fn a_link_in_an_image_leads_no_mount_out_of_the_box() {
    let dir = base("links");
    let (linux, outside) = (dir.join("linux"), dir.join("outside"));
    fs::create_dir_all(&outside).unwrap();
    // An image that has links to a folder of this machine at the places where a box mounts its own.
    for place in ["work", "tmp", "home", "run", "proc"] {
        std::os::unix::fs::symlink(&outside, linux.join(place)).unwrap();
    }
    fs::remove_dir_all(linux.join("etc")).unwrap();
    std::os::unix::fs::symlink(&outside, linux.join("etc")).unwrap();
    assert!(cardboard(&dir, &["image", "add", "linked", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "linked"]).status.success());
    for who in [&[][..], &["--as-root"]] {
        for place in ["/work/x", "/tmp/x", "/home/user/x"] {
            assert_eq!(inside(&dir, "a", who, &["/bin/probe", "write", place, "by the box"]).0, "written", "{place}");
        }
    }
    // Root in the box lays a link of its own at such a place, and the next command still mounts in the box.
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "something of the box's landed outside it");
    let top = dir.join("data/cardboard/boxes/a/system/top");
    let _ = fs::remove_dir_all(top.join("tmp"));
    std::os::unix::fs::symlink(&outside, top.join("tmp")).unwrap();
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "write", "/tmp/y", "again"]).0, "written");
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "a link in the box's own top led a mount outside");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn an_image_that_wants_a_password_is_fetched_with_the_one_that_is_kept_for_its_registry() {
    let dir = base("password");
    let (_served, host) = registry(&dir);
    let settings = dir.join("docker");
    fs::create_dir_all(&settings).unwrap();
    // What `docker login` keeps is in a folder of this test's own, and a variable can hold the same. What a command
    // said is what it printed and then what it said beside that.
    let with = |variable: Option<&str>, words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        c.env("DOCKER_CONFIG", &settings).env_remove("DOCKER_AUTH_CONFIG");
        if let Some(said) = variable {
            c.env("DOCKER_AUTH_CONFIG", said);
        }
        let o = c.output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let keeps = |both: &str| format!(r#"{{"auths": {{"{host}": {{"auth": "{both}"}}}}}}"#);
    // The name `user` with the password `the password`, and with another.
    let (right, wrong) = ("dXNlcjp0aGUgcGFzc3dvcmQ=", "dXNlcjphbm90aGVy");
    let (private, each_time) = (format!("{host}/test/private:1"), format!("{host}/test/each-time:1"));

    // With no password kept, the registry hands the image out to nobody, and what is said names the way to keep one.
    for image in [&private, &each_time] {
        let (told, code) = with(None, &["image", "pull", image]);
        let how = format!("it wants a password; `docker login {host}` keeps one where cardboard finds it");
        assert!(code == Some(4) && told.contains(&how), "{told}");
    }
    // A password the registry does not take: said as that, and nothing is taken in.
    fs::write(settings.join("config.json"), keeps(wrong)).unwrap();
    let (told, code) = with(None, &["image", "pull", &private]);
    assert!(code == Some(4) && told.contains("does not take the name and password that are kept for it"), "{told}");
    let (told, code) = with(None, &["image", "pull", &each_time]);
    assert!(code == Some(4) && told.contains("to the name that is logged in there"), "{told}");
    assert_eq!(with(None, &["image", "list", "--json"]).0, "");
    // The one it takes: shown where the registry hands out passes, and the image is fetched with the pass for it.
    fs::write(settings.join("config.json"), keeps(right)).unwrap();
    assert_eq!(with(None, &["create", "a", "--image", &private]), (format!("created: a\nfetching {private}"), Some(0)));
    assert_eq!(inside(&dir, "a", &[], &["/bin/probe", "read", "/etc/new"]).0, "the second part's");
    // A registry that wants the name and password with every request is shown them with every request, and a
    // variable holds them as well as the file does.
    fs::remove_file(settings.join("config.json")).unwrap();
    let (told, code) = with(Some(&keeps(right)), &["image", "pull", &each_time, "--as", "each"]);
    assert_eq!((told.as_str(), code), ("image: each", Some(0)));
    // What a registry says of where its passes are handed out is asked only when it is an address that is reached
    // over TLS, or the registry itself on this machine: not a file of this machine, and not an option of curl's.
    for (image, place) in [("elsewhere", "file:///etc/hostname"), ("option", "-K/etc/hostname")] {
        let (told, code) = with(Some(&keeps(right)), &["image", "pull", &format!("{host}/test/{image}:1")]);
        let named = told.contains(&format!("says its passes are handed out at `{place}"));
        assert!(code == Some(4) && named && told.contains("which is not reached over TLS, so it was not asked"), "{told}");
    }
    // An image that anyone is handed is fetched as before, whatever is kept, and the password is in no file of the
    // store: not with the image, and not in the box's record.
    let (told, code) = with(Some(&keeps(wrong)), &["image", "pull", &format!("{host}/test/small:1")]);
    assert_eq!((told.as_str(), code), ("image: small:1", Some(0)));
    let kept = Command::new("grep")
        .args(["-rl", "-e", right, "-e", "the password", "-e", "pass-of-user"])
        .arg(dir.join("data"))
        .output()
        .unwrap();
    assert_eq!(out(&kept), "");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn an_image_is_made_of_a_box_and_stands_on_what_the_box_sealed() {
    let dir = base("of-a-box");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let fine = |words: &[&str]| {
        let (text, code) = said(words);
        assert_eq!(code, Some(0), "{words:?}: {text}");
        text
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &["--as-root"], &[&["/bin/probe"][..], words].concat()).0;
    fine(&["image", "add", "small", "--from", linux.to_str().unwrap()]);
    fine(&["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]);
    // Something installed and marked, something installed since, and the box's own work and home folder.
    probe("a", &["write", "/usr/bin/first", "one"]);
    fine(&["tape", "a"]);
    probe("a", &["write", "/usr/bin/second", "two"]);
    probe("a", &["write", "/etc/os", "the box's own"]);
    probe("a", &["write", "/work/private", "of the box alone"]);
    probe("a", &["write", "/home/user/token", "a login"]);
    let made = fine(&["image", "add", "ready", "--from-box", "a"]);
    assert_eq!(made, "image: ready\nwhat a holds in its home folder is not in the image; --with-home puts it there");
    assert_eq!(fine(&["image", "add", "whole", "--from-box", "a", "--with-home"]), "image: whole");

    // A box on it has the system, and none of the work. Of the home folder, only where that was asked for.
    for (name, image, home) in [("b", "ready", "false"), ("c", "whole", "true")] {
        fine(&["create", name, "--image", image]);
        assert_eq!(probe(name, &["read", "/usr/bin/first"]), "one");
        assert_eq!(probe(name, &["read", "/usr/bin/second"]), "two");
        assert_eq!(probe(name, &["read", "/etc/os"]), "the box's own");
        assert_eq!(probe(name, &["there", "/work/private"]), "false");
        assert_eq!(probe(name, &["there", "/home/user/token"]), home);
        // It has changed nothing yet: what the first box did is the image's.
        assert_eq!(fine(&["status", name]), "nothing was changed");
    }
    assert!(fine(&["image", "list"]).contains("from the box a, over small"), "{}", fine(&["image", "list"]));
    assert!(fine(&["audit", "a"]).contains("made the image ready of what it held at mark 2"), "{}", fine(&["audit", "a"]));

    // The box is removed. What it wrote is deleted, but for what the images stand on.
    fine(&["rm", "a"]);
    let layers = dir.join("data/cardboard/layers");
    let holds = |text: &str| {
        let o = Command::new("grep").args(["-rl", "--", text]).arg(&layers).output().unwrap();
        out(&o).lines().count()
    };
    assert_eq!((holds("of the box alone"), holds("a login"), holds("two")), (0, 1, 1));
    assert_eq!(probe("b", &["read", "/usr/bin/second"]), "two");
    assert_eq!(probe("c", &["read", "/home/user/token"]), "a login");

    // Written out as an archive it is an image on another machine, or here under another name: with what was deleted
    // left out, and with nothing of the home folder.
    let archive = dir.join("whole.tar");
    // With a file in it that the box closed to reading. Where the system's bubblewrap may not read it, what to write is
    // said, and does it.
    let mode = |mode: u32| {
        let layers = fs::read_dir(dir.join("data/cardboard/layers")).unwrap().flatten();
        let files = layers.map(|layer| layer.path().join("system/usr/bin/second")).filter(|file| file.exists());
        let set = |file| fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        assert!(files.map(set).count() > 0);
    };
    mode(0o000);
    let to = archive.to_str().unwrap();
    let (text, code) = said(&["image", "save", "whole", "--to", to]);
    if code != Some(0) {
        let opens = text.split("`chmod").nth(1).unwrap().split('`').next().unwrap();
        assert!(Command::new("sh").args(["-c", &format!("chmod{opens}")]).status().unwrap().success(), "{text}");
    }
    let told = fine(&["image", "save", "whole", "--to", to]);
    assert!(told.contains("saved: whole, to ") && told.contains("home folder is not in the archive"), "{told}");
    fine(&["image", "add", "moved", "--from", to]);
    fine(&["create", "g", "--image", "moved"]);
    assert_eq!(
        (probe("g", &["read", "/usr/bin/second"]), probe("g", &["read", "/etc/os"])),
        ("two".into(), "the box's own".into())
    );
    let holds_none = !String::from_utf8_lossy(&fs::read(&archive).unwrap()).contains("a login");
    assert!(holds_none && probe("g", &["there", "/work/private"]) == "false");
    let piped = cardboard(&dir, &["image", "save", "whole", "--to", "-"]).stdout;
    assert_eq!(piped, fs::read(&archive).unwrap());
    mode(0o755);
    let (text, code) = said(&["image", "save", "whole", "--to", "/no/such/folder/x.tar"]);
    assert!(code == Some(4) && text.contains("/no/such/folder/x.tar: "), "{text}");
    fine(&["rm", "g"]);
    fine(&["image", "rm", "moved"]);

    // A box marks and goes back over it, and an image is made of a box that stands on such an image.
    probe("b", &["write", "/usr/bin/second", "three"]);
    fine(&["image", "add", "again", "--from-box", "b"]);
    fine(&["restore", "b", "0"]);
    assert_eq!(probe("b", &["read", "/usr/bin/second"]), "two");
    fine(&["create", "d", "--image", "again"]);
    assert_eq!(
        (probe("d", &["read", "/usr/bin/first"]), probe("d", &["read", "/usr/bin/second"])),
        ("one".into(), "three".into())
    );

    // A login that a box deleted does not come back by an image that has no home folder in it.
    fine(&["create", "e", "--image", "whole"]);
    assert_eq!(probe("e", &["read", "/home/user/token"]), "a login");
    let made = fine(&["image", "add", "clean", "--from-box", "e"]);
    assert!(made.contains("is not in the image; --with-home puts it there"), "{made}");
    fine(&["create", "f", "--image", "clean"]);
    assert_eq!(
        (probe("f", &["there", "/home/user/token"]), probe("f", &["read", "/usr/bin/second"])),
        ("false".into(), "two".into())
    );
    // A file somebody else wrote does not get at that login by the image's name. Whoever owns it may name the image.
    let agent = dir.join("curious.json");
    fs::write(
        &agent,
        r#"{"image": "whole", "steps": [{"what": "a look", "run": ["/bin/probe", "read", "/home/user/token"]}]}"#,
    )
    .unwrap();
    let (text, code) = said(&["create", "g", "--agent", agent.to_str().unwrap()]);
    assert!(code == Some(4) && text.contains("has the home folder of a box in it") && !text.contains("a login"), "{text}");
    // While a box is being created on an image, none is removed; and a name is given to one image at a time.
    let locked = |at: &str, words: &[&str]| {
        let mut c = Command::new("flock");
        c.args(["--shared", "--no-fork", at]).arg(&built().0).args(words);
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
        (err(&o), o.status.code())
    };
    let images = dir.join("data/cardboard/images");
    let (text, code) = locked(images.join(".lock").to_str().unwrap(), &["image", "rm", "clean"]);
    assert!(code == Some(4) && text.contains("a box is being created on an image or an image is written out"), "{text}");
    fs::create_dir(images.join("claimed")).unwrap();
    let (text, code) = locked(images.join("claimed").to_str().unwrap(), &["image", "add", "claimed", "--from-box", "e"]);
    assert!(code == Some(4) && text.contains("an image called claimed is being taken in at this moment"), "{text}");
    fine(&["image", "add", "claimed", "--from-box", "e"]);
    fine(&["rm", "e", "f"]);
    fine(&["image", "rm", "clean"]);
    fine(&["image", "rm", "claimed"]);

    // An image that another stands on stays, as one that a box stands on does. The last one to go takes the layers.
    for (words, why) in [
        (vec!["image", "rm", "small"], "2 images stand on the image small: ready, whole; drop them first"),
        (vec!["image", "add", "ready", "--from-box", "b"], "there is an image called ready already"),
        (vec!["image", "add", "other", "--from-box", "nope"], "no box called nope"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    fine(&["create", "bare", "--dir", repo.to_str().unwrap()]);
    let (text, code) = said(&["image", "add", "other", "--from-box", "bare"]);
    assert!(code == Some(4) && text.contains("bare has no system of its own"), "{text}");
    fine(&["rm", "b", "c", "d", "bare"]);
    fine(&["image", "rm", "whole"]);
    assert_eq!((holds("a login"), holds("two")), (0, 1));
    for image in ["again", "ready", "small"] {
        fine(&["image", "rm", image]);
    }
    let left: Vec<_> = fs::read_dir(&layers).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_file_has_the_mode_its_image_gives_it_and_runs_as_nobody_else() {
    use std::os::unix::fs::PermissionsExt;
    let dir = base("modes");
    let linux = dir.join("linux");
    let modes =
        [("tmp", 0o1777), ("etc/shared", 0o664), ("usr/bin/su", 0o4755), ("usr/mail", 0o2775), ("etc/closed", 0o400)];
    let _ = Command::new("chmod").args(["-R", "u+w", "--"]).arg(&linux).status();
    // A folder that is called as the one of devices is, and is another.
    fs::create_dir_all(linux.join("usr/lib/dev/deep")).unwrap();
    fs::create_dir(linux.join("dev")).unwrap();
    for file in ["usr/lib/dev/index.js", "usr/lib/dev/deep/x", "dev/device"] {
        fs::write(linux.join(file), "x").unwrap();
    }
    for (place, mode) in modes {
        match ["tmp", "usr/mail"].contains(&place) {
            true => fs::create_dir(linux.join(place)).unwrap(),
            false => fs::write(linux.join(place), "x").unwrap(),
        }
        fs::set_permissions(linux.join(place), fs::Permissions::from_mode(mode)).unwrap();
    }
    let archive = dir.join("linux.tar");
    assert!(Command::new("tar").arg("-cf").arg(&archive).arg("-C").arg(&linux).arg(".").status().unwrap().success());
    let absolute = dir.join("absolute.tar");
    let mut tar = Command::new("tar");
    tar.args(["-cPf"]).arg(&absolute).args(["--transform", "s,^[.]/,/,", "-C"]).arg(&linux).arg(".");
    assert!(tar.status().unwrap().success());
    for (name, from) in [("of-a-folder", &linux), ("of-an-archive", &archive), ("of-absolute-names", &absolute)] {
        // Whatever this user takes off every file it makes is taken off nothing here.
        let mut c = Command::new("sh");
        c.args(["-c", "umask 077; exec \"$@\"", "sh"]).arg(&built().0).args(["image", "add", name, "--from"]).arg(from);
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).output().unwrap();
        assert!(o.status.success(), "{}", err(&o));
        let files = dir.join("data/cardboard/images").join(name).join("files");
        let has = modes.map(|(place, _)| files.join(place).symlink_metadata().unwrap().permissions().mode() & 0o7777);
        assert_eq!(has.map(|mode| format!("{mode:o}")), ["1777", "664", "755", "775", "600"], "{name}");
        assert!(files.join("usr/lib/dev/index.js").exists() && files.join("usr/lib/dev/deep/x").exists(), "{name}");
        assert_eq!(files.join("dev/device").exists(), name == "of-a-folder", "what lies in /dev of an archive stays there");
        assert!(cardboard(&dir, &["image", "rm", name]).status.success());
    }
}

/// An image goes to a registry and comes back as it was, with what a box had installed in it and what it says of itself.
/// The password is shown to that registry and not to another place it names.
#[test]
fn an_image_is_sent_to_a_registry_and_fetched_from_it_again() {
    let dir = base("pushed");
    let (_served, host) = registry(&dir);
    let settings = dir.join("docker");
    fs::create_dir_all(&settings).unwrap();
    let with = |words: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args(words).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.env("DOCKER_CONFIG", &settings).env("HOME", &dir).env_remove("XDG_RUNTIME_DIR").output().unwrap();
        (format!("{}{}", out(&o), err(&o)).trim_end().to_string(), o.status.code())
    };
    let small = format!("{host}/test/small:1");
    assert_eq!(with(&["create", "a", "--image", &small]).1, Some(0));
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(with(&["image", "add", "tools", "--from-box", "a"]).1, Some(0));
    let to = format!("{host}/test/pushed:1");
    // Without a password that the registry takes, nothing is sent, and what is said names the way.
    let (told, code) = with(&["image", "ship", "tools", &to]);
    assert!(code == Some(4) && told.contains(&format!("`docker login {host}`")), "{told}");
    assert!(!dir.join("served/sent-list").exists());
    let keeps = format!(r#"{{"auths": {{"{host}": {{"auth": "dXNlcjp0aGUgcGFzc3dvcmQ="}}}}}}"#);
    fs::write(settings.join("config.json"), keeps).unwrap();
    for to in [to.clone(), format!("{host}/test/moved:1")] {
        let _ = fs::remove_dir_all(dir.join("served/sent"));
        let (told, code) = with(&["image", "ship", "tools", &to]);
        assert_eq!(code, Some(0), "{told}");
        let sent = sum(&dir.join("served/sent-list"));
        assert_eq!(told, format!("shipped: {to}@{sent}"));
        assert_eq!(fs::read_dir(dir.join("served/sent")).unwrap().count(), 3, "a part, a configuration and the list");
        // The same again is known there by its checksums, and comes to the same.
        assert_eq!(with(&["image", "ship", "tools", &to]).0, format!("shipped: {to}@{sent}"));
        assert_eq!(with(&["image", "pull", &to, "--as", "back"]).1, Some(0));
        assert_eq!(with(&["create", "b", "--image", "back"]).1, Some(0));
        let read = |file: &str| inside(&dir, "b", &[], &["/bin/probe", "read", file]).0;
        assert_eq!((read("/usr/bin/tool").as_str(), read("/etc/new").as_str()), ("installed", "the second part's"));
        assert_ne!(
            inside(&dir, "b", &[], &["/bin/probe", "read", "/etc/old"]).1,
            Some(0),
            "what a part deleted is not sent"
        );
        assert_eq!(inside(&dir, "b", &[], &["/bin/probe", "env", "GREETING"]).0, "from the image");
        assert!(with(&["rm", "b"]).1 == Some(0) && with(&["image", "rm", "back"]).1 == Some(0));
    }
    // The other place was shown no pass, and was not asked whether it has a part.
    let told = fs::read_to_string(dir.join("served/told-another")).unwrap();
    assert!(
        told.lines().count() == 2 && told.lines().all(|line| line.starts_with("PUT ") && line.ends_with(" None")),
        "{told}"
    );
    // Where the registry sends a question on, what the other place says of passes is not followed.
    let passes = || fs::read_to_string(dir.join("served/passes")).unwrap();
    let before = passes();
    assert!(before.contains("Basic ") && before.contains("repository:test/pushed:pull,push"), "{before}");
    let (told, code) = with(&["image", "pull", &format!("{host}/test/lured:1")]);
    assert!(code == Some(4) && told.contains("does not say where to get one"), "{told}");
    assert_eq!(passes(), before);
    // What a sending that was killed left behind goes with the next.
    fs::create_dir_all(dir.join("data/cardboard/.sending-999999999")).unwrap();
    assert_eq!(with(&["image", "ship", "tools", &to]).1, Some(0));
    let left: Vec<_> = fs::read_dir(dir.join("data/cardboard")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!left.iter().any(|name| name.to_string_lossy().starts_with(".sending")), "{left:?}");
    for (to, why) in [
        ("tools:2".to_string(), "names no registry"),
        ("me/tools:2".to_string(), "names no registry"),
        (format!("{host}/test/pushed@sha256:{}", "ab".repeat(32)), "is sent under a tag"),
    ] {
        let (told, code) = with(&["image", "ship", "tools", &to]);
        assert!(code == Some(4) && told.contains(why), "{to}: {told}");
    }
    assert!(with(&["image", "ship", "nope", &to]).0.contains("nope"));
}

/// Signs a text as `cosign sign --key` does, and gives the signature in base64.
fn signature(key: &ring::signature::EcdsaKeyPair, text: &[u8]) -> String {
    base64(key.sign(&ring::rand::SystemRandom::new(), text).unwrap().as_ref())
}

fn base64(bytes: &[u8]) -> String {
    use std::{io::Write, process::Stdio};
    let mut c = Command::new("base64").arg("-w0").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(bytes).unwrap();
    out(&c.wait_with_output().unwrap())
}

/// A key to sign with, and its public half in a file.
fn a_key(file: &Path) -> ring::signature::EcdsaKeyPair {
    use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING as KIND, EcdsaKeyPair, KeyPair};
    let random = ring::rand::SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&KIND, &random).unwrap();
    let key = EcdsaKeyPair::from_pkcs8(&KIND, pkcs8.as_ref(), &random).unwrap();
    let mut whole = vec![
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce,
        0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ];
    whole.extend(key.public_key().as_ref());
    fs::write(file, format!("-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n", base64(&whole))).unwrap();
    key
}

/// An image that is to be signed by a key is taken when it is, in either of the ways in which cosign keeps a signature,
/// and nothing of it is taken when it is not.
#[test]
fn an_image_is_taken_only_if_it_is_signed_by_the_key_that_was_named() {
    let dir = base("signed");
    let (_served, host) = registry(&dir);
    let (served, image) = (dir.join("served"), format!("{host}/test/small:1"));
    let (public, others) = (dir.join("cosign.pub"), dir.join("others.pub"));
    let (key, other) = (a_key(&public), a_key(&others));
    let (public, others) = (public.to_str().unwrap(), others.to_str().unwrap());
    fs::create_dir_all(served.join("signed")).unwrap();
    let (whole, part) = (sum(&served.join("index.json")), sum(&served.join("manifest.json")));
    let blob = |text: &str| {
        let file = dir.join("blob");
        fs::write(&file, text).unwrap();
        let named = sum(&file);
        fs::rename(&file, served.join("blobs").join(&named[7..])).unwrap();
        named
    };
    let tag = |of: &str| of.replace(':', "-");
    let keeps = |place: String, list: String| fs::write(served.join("signed").join(place), list).unwrap();
    let clear = || {
        fs::remove_dir_all(served.join("signed")).unwrap();
        fs::create_dir_all(served.join("signed")).unwrap();
    };
    let simply_at = |by: &ring::signature::EcdsaKeyPair, of: &str, at: &str| {
        let text = format!(
            r#"{{"critical":{{"identity":{{"docker-reference":"x"}},"image":{{"docker-manifest-digest":"{of}"}},"type":"cosign container image signature"}},"optional":null}}"#
        );
        let list = format!(
            r#"{{"layers": [{{"mediaType": "application/vnd.dev.cosign.simplesigning.v1+json", "digest": "{}",
                "annotations": {{"dev.cosignproject.cosign/signature": "{}"}}}}]}}"#,
            blob(&text),
            signature(by, text.as_bytes())
        );
        keeps(format!("manifests_{}.sig", tag(at)), list);
    };
    let simply = |by: &ring::signature::EcdsaKeyPair, of: &str| simply_at(by, of, &whole);
    let handed = || fs::read_to_string(served.join("handed")).unwrap_or_default();
    let layer: serde_json::Value = serde_json::from_slice(&fs::read(served.join("manifest.json")).unwrap()).unwrap();
    let layer = layer["layers"][0]["digest"].as_str().unwrap().to_string();
    let bundled = |by: &ring::signature::EcdsaKeyPair, of: &str, states: &str, place: &str| {
        let kind = "application/vnd.dev.sigstore.bundle.v0.3+json";
        let text = format!(
            r#"{{"_type":"https://in-toto.io/Statement/v1","subject":[{{"digest":{{"sha256":"{}"}}}}],"predicateType":"{states}","predicate":{{}}}}"#,
            &of[7..]
        );
        let covered = format!("DSSEv1 28 application/vnd.in-toto+json {} {text}", text.len());
        let bundle = blob(&format!(
            r#"{{"mediaType": "{kind}", "dsseEnvelope": {{"payload": "{}", "payloadType": "application/vnd.in-toto+json", "signatures": [{{"sig": "{}"}}]}}}}"#,
            base64(text.as_bytes()),
            signature(by, covered.as_bytes())
        ));
        let list = format!(r#"{{"layers": [{{"mediaType": "{kind}", "digest": "{bundle}"}}]}}"#);
        let named = blob(&list);
        keeps(format!("manifests_{}", tag(&named)), list);
        keeps(
            format!("{place}_{}", tag(&whole)),
            format!(r#"{{"manifests": [{{"artifactType": "{kind}", "digest": "{named}"}}]}}"#),
        );
    };
    let sign = "https://sigstore.dev/cosign/sign/v1";
    let pull = |key: &str| cardboard(&dir, &["image", "pull", &image, "--signed-by", key, "--as", "held"]);
    let refused = |why: &str| {
        let o = pull(public);
        assert!(o.status.code() == Some(4) && err(&o).contains(why), "{why}: {}", err(&o));
        assert_eq!(out(&cardboard(&dir, &["image", "list"])), "", "{why}");
        assert!(!handed().contains(&layer), "{why}, and a part of it was fetched");
    };
    let taken = |how: &str| {
        let o = pull(public);
        assert!(o.status.success(), "{how}: {}", err(&o));
        assert!(out(&cardboard(&dir, &["image", "list"])).contains(", signed by the key sha256:"), "{how}");
        assert!(cardboard(&dir, &["image", "rm", "held"]).status.success());
        assert!(handed().contains(&layer), "{how}");
        fs::remove_file(served.join("handed")).unwrap();
    };

    refused("is not signed: its registry keeps no signature of it");
    simply(&key, &whole);
    taken("the older way");
    clear();
    simply_at(&key, &part, &part);
    taken("the image for this machine, where its own signatures are");
    clear();
    simply(&other, &whole);
    refused("1 signature of it, none by that key");
    simply(&key, &format!("sha256:{}", "0".repeat(64)));
    refused("none by that key");
    for place in ["referrers", "manifests"] {
        clear();
        bundled(&key, &whole, sign, place);
        taken(place);
        bundled(&other, &whole, sign, place);
        refused("none by that key");
        bundled(&key, &format!("sha256:{}", "0".repeat(64)), sign, place);
        refused("none by that key");
        bundled(&key, &whole, "https://cosign.sigstore.dev/attestation/v1", place);
        refused("keeps no signature of it");
        // One that is right is enough, whatever is kept beside it.
        simply(&key, &whole);
        taken("both ways, of which one holds");
    }

    // A box on it, and one on an image that was here before and was held against no key, or against another.
    let make = |more: &[&str]| cardboard(&dir, &[&["create", "a", "--image", &image], more].concat());
    let o = make(&["--signed-by", others]);
    assert!(o.status.code() == Some(4) && err(&o).contains("none by that key"), "{}", err(&o));
    let o = make(&["--signed-by", public]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    assert!(make(&["--signed-by", public]).status.success() && cardboard(&dir, &["rm", "a"]).status.success());
    let o = make(&["--signed-by", others]);
    assert!(o.status.code() == Some(4) && err(&o).contains("is here already and was not held against"), "{}", err(&o));
    // An image of the same last name from elsewhere is another image, with a key and without one.
    for more in [&["--signed-by", public][..], &[]] {
        let elsewhere = image.replace("/test/small:1", "/other/small:1");
        let o = cardboard(&dir, &[&["create", "a", "--image", &elsewhere], more].concat());
        assert!(o.status.code() == Some(4) && err(&o).contains("the image small:1 that is here is from"), "{}", err(&o));
    }
    let o = cardboard(&dir, &["create", "a", "--signed-by", public]);
    assert!(o.status.code() == Some(4) && err(&o).contains("named with --image"), "{}", err(&o));
    fs::write(dir.join("no-key"), "no key").unwrap();
    let no_key = dir.join("no-key");
    let o = cardboard(&dir, &["image", "pull", &image, "--as", "b", "--signed-by", no_key.to_str().unwrap()]);
    assert!(o.status.code() == Some(4) && err(&o).contains("it is no public key"), "{}", err(&o));
}

#[test]
fn what_an_image_opens_to_everybody_is_open_in_a_box_and_the_rest_of_its_system_is_not() {
    use std::os::unix::fs::PermissionsExt;
    let dir = base("open-to-all");
    let linux = dir.join("linux");
    // As the images of Rust, Go and Ruby have the folder that their package managers fill.
    for (folder, mode) in [("usr/local/cargo", 0o777), ("usr/local/cargo/registry", 0o755), ("srv/all", 0o1777)] {
        fs::create_dir_all(linux.join(folder)).unwrap();
        fs::set_permissions(linux.join(folder), fs::Permissions::from_mode(mode)).unwrap();
    }
    fs::write(linux.join("usr/local/cargo/env"), "the image's").unwrap();
    fs::write(linux.join("usr/local/cargo/old"), "the image's").unwrap();
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    let of =
        |name: &str, options: &[&str], words: &[&str]| inside(&dir, name, options, &[&["/bin/probe"], words].concat()).0;
    let user = |words: &[&str]| of("a", &[], words);
    let root = |words: &[&str]| of("a", &["--as-root"], words);
    for file in ["/usr/local/cargo/registry/new", "/usr/local/cargo/env", "/srv/all/new"] {
        assert_eq!(user(&["write", file, "the box's"]), "written");
    }
    for file in ["/usr/local/new", "/usr/bin/new", "/srv/new", "/etc/passwd"] {
        assert!(user(&["write", file, "x"]).starts_with("refused"), "{file}");
    }
    assert_eq!(user(&["remove", "/usr/local/cargo/old"]), "removed");
    // The next command has it, and so has root, who writes into the same; and nobody else has.
    for who in [&user as &dyn Fn(&[&str]) -> String, &root] {
        assert_eq!(who(&["read", "/usr/local/cargo/registry/new"]), "the box's");
        assert_eq!(who(&["read", "/usr/local/cargo/env"]), "the box's");
        assert_eq!(who(&["there", "/usr/local/cargo/old"]), "false");
    }
    assert_eq!(root(&["write", "/usr/local/cargo/by-root", "root's"]), "written");
    assert_eq!(user(&["write", "/usr/local/cargo/by-root", "the box's"]), "written");
    assert!(cardboard(&dir, &["create", "b", "--image", "small"]).status.success());
    assert_eq!(of("b", &[], &["read", "/usr/local/cargo/env"]), "the image's");
    // It is the box's work: listed, marked, forked and gone back in like the rest of it.
    let changed = out(&cardboard(&dir, &["status", "a"]));
    for line in ["/usr/local/cargo/registry/new", "/usr/local/cargo/env", "/usr/local/cargo/old", "/srv/all/new"] {
        assert!(changed.contains(line), "{changed}");
    }
    assert_eq!(changed.lines().count(), 5, "{changed}");
    assert!(cardboard(&dir, &["tape", "a"]).status.success());
    assert_eq!(user(&["there", "/usr/local/cargo/old"]), "false");
    assert_eq!(user(&["write", "/usr/local/cargo/env", "after the mark"]), "written");
    assert!(cardboard(&dir, &["fork", "a", "c"]).status.success());
    assert_eq!(of("c", &[], &["read", "/usr/local/cargo/env"]), "after the mark");
    assert!(cardboard(&dir, &["restore", "a", "1"]).status.success());
    assert_eq!(user(&["read", "/usr/local/cargo/env"]), "the box's");
    // Without a command that writes, there is nothing to mark, for one that is not root as for one that is.
    assert!(cardboard(&dir, &["tape", "a"]).status.success());
    for options in [&[][..], &["--as-root"]] {
        assert_eq!(of("a", options, &["there", "/srv/all"]), "true");
        assert!(out(&cardboard(&dir, &["tape", "a"])).contains("nothing has changed"), "{options:?}");
    }
    // One that lies on the way to where the box shows its work stays open when root came first.
    let first = dir.components().nth(1).unwrap().as_os_str().to_str().unwrap();
    fs::create_dir_all(linux.join(first)).unwrap();
    fs::set_permissions(linux.join(first), fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(cardboard(&dir, &["image", "add", "way", "--from", linux.to_str().unwrap()]).status.success());
    for (name, old) in [("root-first", false), ("of-an-older-build", true)] {
        let of_it = dir.join("repo");
        assert!(
            cardboard(&dir, &["create", name, "--image", "way", "--dir", of_it.to_str().unwrap(), "--same-path"])
                .status
                .success()
        );
        let top = dir.join(format!("data/cardboard/boxes/{name}/system/top")).join(first);
        if old {
            fs::create_dir_all(&top).unwrap();
        }
        assert_eq!(of(name, &["--as-root"], &["write", &format!("/{first}/by-root"), "x"]), "written");
        assert_eq!(fs::metadata(&top).unwrap().permissions().mode() & 0o7777, 0o1777, "{name}");
        assert!(cardboard(&dir, &["tape", name]).status.success());
        assert_eq!(of(name, &[], &["write", &format!("/{first}/by-the-user"), "x"]), "written", "{name}");
    }
    // An image that is made of the box opens the same.
    let o = cardboard(&dir, &["image", "add", "more", "--from-box", "a"]);
    assert!(o.status.success() && err(&o).contains("what a wrote in /usr/local/cargo is part of more"), "{}", err(&o));
    assert!(cardboard(&dir, &["create", "d", "--image", "more"]).status.success());
    assert_eq!(of("d", &[], &["write", "/usr/local/cargo/env", "again"]), "written");
    let top = dir.join("data/cardboard/boxes/d/system/top/usr/local/cargo");
    assert_eq!(fs::metadata(&top).unwrap().permissions().mode() & 0o7777, 0o777);
    // An entry point may take the folder for its own, as Postgres' does, and its next command still writes there.
    fs::set_permissions(&top, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(of("d", &[], &["write", "/usr/local/cargo/env", "once more"]), "written");
}

#[test]
fn a_program_in_a_box_can_ask_for_its_limits_and_for_the_processors() {
    let dir = base("asks-for-limits");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small"]).status.success());
    assert!(cardboard(&dir, &["create", "here"]).status.success());
    let (most, all) = ("/sys/fs/cgroup/memory.max", "/sys/devices/system/cpu/possible");
    let here = fs::read_to_string(all).unwrap();
    for options in [&["--memory", "64"][..], &["--memory", "64", "--allow", "example.com"]] {
        for root in [false, true] {
            let options = [options, if root { &["--as-root"] } else { &[] }].concat();
            let probe = |words: &[&str]| inside(&dir, "a", &options, &[&["/bin/probe"], words].concat()).0;
            assert_eq!(probe(&["read", most]), (64 << 20).to_string(), "{options:?}");
            assert!(in_a_vm() || probe(&["read", all]) == here.trim());
            assert!(probe(&["write", most, "max"]).starts_with("refused"));
        }
    }
    let both = format!(
        "cat {most} {all} && ! (echo max > {most}) 2> /dev/null && ! mkdir /sys/fs/cgroup/more 2> /dev/null && ls /sys"
    );
    let (said, code) = inside(&dir, "here", &["--memory", "64"], &["sh", "-c", &both]);
    let shown = if in_a_vm() { format!("{}\n", 64 << 20) } else { format!("{}\n{here}", 64 << 20) };
    assert!(code == Some(0) && said.contains(&shown), "{said}");
    assert!(in_a_vm() || said.ends_with("devices\nfs"), "{said}");
}

#[test]
fn several_images_are_dropped_at_once_and_one_that_another_stands_on_after_it() {
    let dir = base("drop-several");
    let linux = dir.join("linux");
    for name in ["below", "other", "kept"] {
        assert!(cardboard(&dir, &["image", "add", name, "--from", linux.to_str().unwrap()]).status.success());
    }
    assert!(cardboard(&dir, &["create", "a", "--image", "below"]).status.success());
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/etc/more", "x"]).0, "written");
    assert!(cardboard(&dir, &["image", "add", "above", "--from-box", "a"]).status.success());
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
    let o = cardboard(&dir, &["image", "rm", "below", "above", "other"]);
    let said = "removed: the image above\nremoved: the image other\nremoved: the image below\n";
    assert_eq!((o.status.code(), out(&o).as_str()), (Some(0), said), "{}", err(&o));
    // An option that is not one stops it before anything is gone, and what keeps each of the rest is said.
    let o = cardboard(&dir, &["image", "rm", "kept", "--force"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("--force") && out(&o).is_empty(), "{}", err(&o));
    assert!(cardboard(&dir, &["image", "add", "held", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "b", "--image", "held"]).status.success());
    let o = cardboard(&dir, &["image", "rm", "none", "held", "kept", "kept"]);
    assert!(o.status.code() == Some(4) && out(&o) == "removed: the image kept\n", "{}{}", out(&o), err(&o));
    assert!(
        err(&o).contains("no image called none") && err(&o).contains("held") && err(&o).lines().count() == 2,
        "{}",
        err(&o)
    );
}

#[test]
fn what_an_image_says_of_its_start_its_data_and_its_ports_holds_in_a_box() {
    let dir = base("image-says");
    let linux = dir.join("linux");
    for folder in ["opt/app-1", "var/lib/db", "srv/www"] {
        fs::create_dir_all(linux.join(folder)).unwrap();
    }
    fs::write(linux.join("opt/app-1/main"), "the image's").unwrap();
    std::os::unix::fs::symlink("app-1/", linux.join("opt/app")).unwrap();
    std::os::unix::fs::symlink("/no/such/folder", linux.join("opt/nowhere")).unwrap();
    let once = "#!/bin/no-shell\n[ \"$(id -u consul)\" ] && set -- su-exec consul \"$@\"\nexec \"$@\"\n";
    fs::write(linux.join("opt/app-1/once"), once).unwrap();
    fs::set_permissions(linux.join("opt/app-1/once"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let turns = "#!/bin/no-shell\nif [ \"$(id -u)\" = 0 ]; then exec gosu postgres \"$0\" \"$@\"; fi\n";
    fs::write(linux.join("opt/app-1/entry"), turns).unwrap();
    fs::set_permissions(linux.join("opt/app-1/entry"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("/opt/app/entry", linux.join("opt/turns")).unwrap();
    fs::write(linux.join("var/lib/db/of-the-image"), "").unwrap();
    let serves =
        r#"{"workdir": "/opt/app", "volumes": ["/var/lib/db", "/var/lib/new", "/", "/usr/../etc"], "ports": ["80/tcp"]}"#;
    let starts = r#"{"workdir": "/srv/www", "ports": ["8080/tcp"]}"#;
    let its_own = r#"{"command": ["/bin/probe", "where"], "workdir": "/"}"#;
    let of_root = r#"{"command": ["/bin/probe", "end", "9"], "ports": ["3306/tcp"]}"#;
    let of_somebody = r#"{"command": ["/bin/probe", "end", "9"], "user": "1000:1000", "ports": ["3306/tcp"]}"#;
    let turns =
        r#"{"command": ["/no/tini", "-g", "--", "turns", "serve"], "env": ["PATH=/opt:/bin"], "ports": ["5432/tcp"]}"#;
    let once = r#"{"command": ["/opt/app-1/once"], "ports": ["8500/tcp"]}"#;
    let holds = r#"{"command": ["/bin/probe", "write", "/srv/www/deep/new", "its own"], "workdir": "/srv/www", "volumes": ["/srv/www/deep"]}"#;
    let shell = r#"{"command": ["/bin/bash", "-l"], "ports": ["80/tcp"]}"#;
    let writes = r#"{"command": ["/bin/probe", "write", "/usr/bin/new", "its own"]}"#;
    let nowhere = r#"{"command": ["/bin/probe", "where"], "workdir": "/opt/nowhere"}"#;
    let all = [
        ("nowhere", nowhere),
        ("turns", turns),
        ("writes", writes),
        ("once", once),
        ("holds", holds),
        ("shell", shell),
        ("serves", serves),
        ("starts", starts),
        ("own", its_own),
        ("of-root", of_root),
        ("of-somebody", of_somebody),
    ];
    for (image, said) in all {
        assert!(cardboard(&dir, &["image", "add", image, "--from", linux.to_str().unwrap()]).status.success());
        let file = dir.join("data/cardboard/images").join(image).join("image.json");
        let mut is: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        is["settings"] = serde_json::from_str(said).unwrap();
        fs::write(&file, is.to_string()).unwrap();
        assert!(cardboard(&dir, &["create", &format!("on-{image}"), "--image", image]).status.success());
    }
    let of =
        |name: &str, options: &[&str], words: &[&str]| inside(&dir, name, options, &[&["/bin/probe"], words].concat()).0;
    // A folder to start in that is a link is where the link leads, also where a build before this put a folder in its place.
    for options in [&[][..], &["--as-root"], &[]] {
        assert_eq!(of("on-serves", options, &["where"]), "/opt/app-1");
        assert_eq!(of("on-serves", options, &["read", "/opt/app/main"]), "the image's");
    }
    assert!(cardboard(&dir, &["create", "older", "--image", "serves"]).status.success());
    fs::create_dir_all(dir.join("data/cardboard/boxes/older/system/top/opt/app")).unwrap();
    assert_eq!(of("older", &[], &["read", "/opt/app/main"]), "the image's");
    // What root deleted of it stays deleted, and is not the image's again once a folder is made there.
    assert_eq!(of("older", &["--as-root"], &["write", "/var/lib/db/of-the-box", "x"]), "written");
    let top = dir.join("data/cardboard/boxes/older/system/top/var/lib");
    fs::remove_dir_all(top.join("db")).unwrap();
    assert!(Command::new("mknod").arg(top.join("db")).args(["c", "0", "0"]).status().unwrap().success());
    for options in [&["--as-root"][..], &[], &["--as-root"]] {
        assert_eq!(of("older", options, &["there", "/var/lib/db/of-the-image"]), "false", "{options:?}");
    }
    // Where its data goes and where it starts is open to a command that is not root, and nothing else is.
    for (name, file, open) in [
        ("on-serves", "/var/lib/db/new", true),
        ("on-serves", "/var/lib/new/new", true),
        ("on-serves", "/var/lib/other", false),
        ("on-serves", "/etc/other", false),
        ("on-starts", "/srv/www/new", true),
        ("on-starts", "/var/lib/db/new", false),
    ] {
        assert_eq!(of(name, &[], &["write", file, "x"]) == "written", open, "{name} {file}");
    }
    assert_eq!(of("on-serves", &["--as-root"], &["read", "/var/lib/db/new"]), "x");
    // An image's own command starts where the image says, from the top on, and one that is given in /work.
    assert_eq!(out(&cardboard(&dir, &["exec", "on-own"])).trim(), "/");
    assert_eq!(of("on-own", &[], &["where"]), "/work");
    assert_eq!(of("on-nowhere", &[], &["where"]), "/work");
    let mut first = started(&dir, "on-own", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || dir.join("data/cardboard/boxes/on-own/cgroup").exists());
    assert_eq!(out(&cardboard(&dir, &["exec", "on-own"])).trim(), "/work", "the image's own command, beside another");
    assert!(cardboard(&dir, &["stop", "on-own"]).status.success());
    first.wait().unwrap();
    // One that is meant for root, and ends badly when it is run by somebody else, is told of.
    for (words, told) in [
        (&["exec", "on-of-root"][..], true),
        (&["exec", "on-of-root", "--as-root"], false),
        (&["exec", "on-of-root", "--", "/bin/probe", "end", "9"], false),
        (&["exec", "on-of-somebody"], false),
    ] {
        let o = cardboard(&dir, words);
        assert_eq!((o.status.code(), err(&o).contains("--as-root runs it so")), (Some(9), told), "{words:?}: {}", err(&o));
    }
    // It may write to the system it was made for, and the next command that is given may not.
    assert_eq!(out(&cardboard(&dir, &["exec", "on-writes"])).trim(), "written");
    assert_eq!(of("on-writes", &[], &["read", "/usr/bin/new"]), "its own");
    assert!(of("on-writes", &[], &["write", "/usr/bin/new", "x"]).starts_with("refused"));
    // An entry point that becomes another user where it finds itself root is not begun by root: it would do so for ever.
    let o = cardboard(&dir, &["exec", "on-turns", "--as-root"]);
    assert!(o.status.code() == Some(4) && err(&o).contains("leave out --as-root"), "{:?} {}", o.status, err(&o));
    let mut first = started(&dir, "on-turns", &["--as-root"], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || dir.join("data/cardboard/boxes/on-turns/cgroup").exists());
    assert!(err(&cardboard(&dir, &["exec", "on-turns"])).contains("cardboard stop on-turns"), "beside another of root's");
    assert!(cardboard(&dir, &["stop", "on-turns"]).status.success());
    first.wait().unwrap();
    // One that becomes somebody once, and does not begin itself again, is begun by root like any.
    let o = cardboard(&dir, &["exec", "on-once", "--as-root"]);
    assert!(o.status.code() == Some(127) && !err(&o).contains("leave out"), "{}", err(&o));
    // A folder for its data that the image does not hold is made for whoever comes first.
    for options in [&["exec", "on-holds"][..], &["exec", "on-holds", "--as-root"]] {
        assert_eq!(out(&cardboard(&dir, options)).trim(), "written", "{options:?}");
    }
    assert!(!err(&cardboard(&dir, &["exec", "on-shell"])).contains("--as-root"), "a login shell is a shell");
    let o = cardboard(&dir, &["exec", "on-turns"]);
    assert!(o.status.code() == Some(127) && !err(&o).contains("as-root"), "{}", err(&o));
    // Root listens on any port of the box, and so does a command in an image that names a port below 1024.
    for (name, options, port, may) in [
        ("on-serves", &[][..], "80", true),
        ("on-serves", &["--allow", "example.com"], "80", true),
        ("on-serves", &["--as-root"], "443", true),
        ("on-starts", &["--as-root"], "80", true),
        ("on-starts", &[], "80", false),
        ("on-starts", &[], "8080", true),
    ] {
        let said = of(name, options, &["listens", port]);
        assert_eq!(said == "listens", may, "{name} {options:?} {port}: {said}");
    }
}

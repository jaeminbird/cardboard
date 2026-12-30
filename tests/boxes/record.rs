//! The one record of what a box did.

use super::*;

#[test]
fn a_box_keeps_one_record_of_what_it_did() {
    use serde_json::Value;
    let dir = base("record");
    let (linux, repo) = (dir.join("linux"), fs::canonicalize(dir.join("repo")).unwrap());
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        (format!("{}{}", out(&o), err(&o)).trim().to_string(), o.status.code())
    };
    let probe = |name: &str, words: &[&str]| inside(&dir, name, &[], &[&["/bin/probe"][..], words].concat());
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    assert!(cardboard(&dir, &["create", "a", "--image", "small", "--dir", repo.to_str().unwrap()]).status.success());

    // Work, an install as root, a command that ends badly, and a file of the folder deleted. Then a mark.
    assert_eq!(probe("a", &["write", "/work/one", "first"]).0, "written");
    assert_eq!(inside(&dir, "a", &["--as-root"], &["/bin/probe", "write", "/usr/bin/tool", "installed"]).0, "written");
    assert_eq!(probe("a", &["end", "3"]).1, Some(3));
    assert_eq!(probe("a", &["remove", "/work/said"]).0, "removed");
    assert_eq!(said(&["tape", "a", "set", "up"]).0, "a@1");
    // A command with a way out to one address of this machine, which it reaches, and to nothing else, which it
    // asks for all the same; and with a value that stays out here. Beside it a second command joins.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let here = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let options = ["--allow", here.as_str(), "--secret", "TOKEN@api.example.com", "--env", "PLAIN=seen in the box"];
    let gated = |command: &[&str]| {
        let mut c = Command::new(&built().0);
        c.args([&["exec", "a"][..], &options, &["--"], command].concat());
        let o = c.env("XDG_DATA_HOME", dir.join("data")).env("TOKEN", "the real value").output().unwrap();
        (out(&o).trim().to_string(), err(&o).trim().to_string())
    };
    assert_eq!(gated(&["/bin/probe", "connect", &here]).0, "HTTP/1.1 200 Connection established");
    let (answer, told) = gated(&["/bin/probe", "connect", "pypi.org:443"]);
    assert_eq!(
        answer,
        "HTTP/1.1 403 Forbidden: cardboard: pypi.org:443 is not among the hosts this box may reach. Whoever started it can add --allow pypi.org"
    );
    assert!(told.contains("a asked for hosts it may not reach: pypi.org:443"), "{told}");
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    let mut first = started(&dir, "a", &[], &["/bin/probe", "wait", "30"]);
    until("the first command to run", || running.exists());
    assert_eq!(probe("a", &["there", "/work/one"]).0, "true");
    assert!(Command::new("kill").arg(first.id().to_string()).status().unwrap().success());
    let _ = first.wait();
    until("the box to be idle", || !running.exists());
    assert!(cardboard(&dir, &["fork", "a", "b"]).status.success());
    assert!(said(&["restore", "a", "0"]).0.starts_with("a holds what it stood on at first"));

    // The record, as it is kept: one line for each of those, in the order they happened.
    let o = cardboard(&dir, &["audit", "a", "--json"]);
    let lines: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let kinds: Vec<&str> = lines.iter().map(|line| line["what"].as_str().unwrap()).collect();
    let both = ["command", "ended"];
    let want = [
        &["made"][..],
        &both,
        &both,
        &both,
        &both,
        &["mark"],
        &both,
        &both,
        &["command"; 2],
        &["ended"; 2],
        &["forked", "back"],
    ];
    assert_eq!(kinds, want.concat(), "{}", out(&o));
    assert!(lines.iter().all(|line| line["at"].as_str().is_some_and(|at| at.len() == 24 && at.ends_with('Z'))));
    assert_eq!((lines[0]["image"].as_str(), lines[0]["of"].as_str()), (Some("small"), repo.to_str()));
    // A command with its words, who it was and what it could reach, and under the same name how it ended.
    let (began, ended) = (&lines[1], &lines[2]);
    assert_eq!(began["words"], serde_json::json!(["/bin/probe", "write", "/work/one", "first"]));
    assert_eq!((began["as"].as_str(), began["network"].as_str()), (Some("user"), Some("none")));
    assert_eq!(began["limits"], serde_json::json!({"memory_mb": 1024, "processes": 256}));
    assert!(began["id"].as_str().is_some_and(|id| id.len() == 8) && began["id"] == ended["id"]);
    assert!(ended["code"] == 0 && ended["seconds"].as_f64().is_some() && ended["cpu_seconds"].as_f64().is_some());
    assert_eq!((lines[3]["as"].as_str(), lines[6]["code"].as_i64()), (Some("root"), Some(3)));
    // The mark, with what it sealed by the paths the box knows: the system's first.
    let mark = &lines[9];
    assert_eq!((mark["n"].as_u64(), mark["label"].as_str(), mark.get("over")), (Some(1), Some("set up"), None));
    assert_eq!((mark["written"].as_u64(), mark["deleted"].as_u64()), (Some(2), Some(1)));
    assert_eq!(mark["paths"], serde_json::json!({"written": ["/usr/bin/tool", "/work/one"], "deleted": ["/work/said"]}));
    // What it could reach, what it asked for, and the name of the value: never the value, nor what a variable held.
    let (began, ended) = (&lines[10], &lines[11]);
    assert_eq!(began["network"].as_str(), Some("hosts"));
    assert_eq!(began["allow"], serde_json::json!([here, "api.example.com"]));
    assert_eq!(
        (&began["values"], &began["env"]),
        (&serde_json::json!(["TOKEN@api.example.com"]), &serde_json::json!(["PLAIN"]))
    );
    assert_eq!(ended["hosts"], serde_json::json!({"allowed": [here]}));
    assert_eq!(lines[13]["hosts"], serde_json::json!({"refused": ["pypi.org:443"]}));
    assert!(!out(&o).contains("the real value") && !out(&o).contains("seen in the box"), "{}", out(&o));
    // The command that joined says so, and nothing of who it is: that is the first one's. Each ends under its name.
    let (first, joined) = (&lines[14], &lines[15]);
    assert!(first.get("joined").is_none() && joined["joined"] == true && joined.get("as").is_none(), "{joined}");
    let ends: Vec<&Value> = lines[16..18].iter().collect();
    assert!(ends.iter().any(|end| end["id"] == joined["id"] && end["code"] == 0), "{ends:?}");
    // It was told to end as this program was, and ended for it: 128 and the number of that signal.
    assert!(ends.iter().any(|end| end["id"] == first["id"] && end["code"] == 143), "{ends:?}");
    assert_eq!((lines[18]["to"].as_str(), lines[18]["mark"].as_u64(), lines[19].get("to")), (Some("b"), Some(1), None));
    // The fork has a record of its own, which begins with where it came from.
    let o = cardboard(&dir, &["audit", "b", "--json"]);
    let fork: Vec<Value> = out(&o).lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(fork.len(), 1);
    assert_eq!(fork[0]["from"], serde_json::json!({"box": "a", "mark": 1}));

    // The same, for a person: a line for each, with the time first.
    let told = said(&["audit", "a"]).0;
    let told: Vec<&str> = told.lines().collect();
    assert_eq!(told.len(), lines.len());
    assert!(told.iter().all(|line| line.starts_with("20") && &line[19..21] == "  "), "{told:?}");
    assert!(told[0].ends_with(&format!("created on the image small, with {} at /work", repo.display())), "{}", told[0]);
    assert!(told[3].ends_with("began: /bin/probe write /usr/bin/tool installed  (as root)"), "{}", told[3]);
    assert!(told[9].ends_with("mark 1 \"set up\", over the start: 2 files written, 1 deleted"), "{}", told[9]);
    assert!(told[13].ends_with("; asked for and refused: pypi.org:443"), "{}", told[13]);
    assert!(told[19].ends_with("back to the start"), "{}", told[19]);
    // Each line holds the one before it, also those of commands beside each other, and one that is changed is found.
    let (sum, code) = said(&["audit", "a", "--check"]);
    assert!(code == Some(0) && sum.len() == 64, "{sum}");
    assert_eq!(probe("a", &["there", "/work/one"]).1, Some(0));
    assert_eq!(said(&["audit", "a", "--check", &sum]), (format!("a: as it was up to line {}", lines.len()), Some(0)));
    let kept = dir.join("data/cardboard/boxes/a/record.jsonl");
    let text = fs::read_to_string(&kept).unwrap();
    fs::write(&kept, text.replace("/usr/bin/tool", "/usr/bin/fool")).unwrap();
    let (why, code) = said(&["audit", "a", "--check", &sum]);
    assert!(code == Some(4) && why.contains("the record of a is not whole: what line 5 was written after"), "{why}");
    fs::write(&kept, text).unwrap();
    // It is out here, where nothing in the box reaches it, and a command that could not be written into it is not
    // run.
    let record = dir.join("data/cardboard/boxes/a/record.jsonl");
    assert_eq!(probe("a", &["there", record.to_str().unwrap()]).0, "false");
    let before = fs::read_to_string(&record).unwrap();
    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap();
    let (why, code) = probe("a", &["write", "/work/unseen", "x"]);
    assert!(code == Some(4) && why.contains("a keeps a record of its commands, and this one could not be written"), "{why}");
    fs::remove_dir(&record).unwrap();
    fs::write(&record, before).unwrap();
    assert_eq!(probe("a", &["there", "/work/unseen"]).0, "false");

    for (words, why) in [
        (vec!["audit", "nope"], "no box called nope"),
        (vec!["audit", "a", "--yaml"], "don't know `--yaml`"),
        (vec!["audit", "--json"], "name the box"),
        (vec!["audit", "a", "--file", "x"], "name a box or a file, not both"),
        (vec!["audit", "a", "--json", "--check"], "goes without --json"),
        (vec!["audit", "a", "--check", "9f2c"], "`9f2c` is not a checksum"),
        (vec!["rm", "--records", "x"], "name the boxes"),
        (vec!["rm", "a", "b", "--records", "/no/such/folder"], "so nothing was removed"),
    ] {
        let (text, code) = said(&words);
        assert!(code == Some(4) && text.contains(why), "{words:?}: {text}");
    }
    // Another program that holds a lock on the record holds a command up for a while and not for good, and it is said.
    let record = dir.join("data/cardboard/boxes/a/record.jsonl");
    let holder = fs::File::open(&record).unwrap();
    holder.lock_shared().unwrap();
    let (why, code) = probe("a", &["there", "/work/one"]);
    assert!(code == Some(4) && why.contains("another program holds a lock on it"), "{why}");
    std::mem::drop(holder);
    assert_eq!(probe("a", &["there", "/work/one"]).1, Some(0));
    // A record outlives its box where a folder for it is named, and is laid over nothing that is there.
    let (sum, records) = (said(&["audit", "a", "--check"]).0, dir.join("records"));
    fs::create_dir(&records).unwrap();
    fs::write(records.join("b.jsonl"), "somebody's").unwrap();
    let records = records.to_str().unwrap();
    let (text, code) = said(&["rm", "a", "b", "--records", records]);
    assert!(code == Some(4) && text.contains("b.jsonl: ") && text.contains("nothing was removed"), "{text}");
    assert!(!Path::new(records).join("a.jsonl").exists() && said(&["audit", "b"]).1 == Some(0));
    fs::remove_file(Path::new(records).join("b.jsonl")).unwrap();
    let within = dir.join("data/cardboard/boxes/a/files");
    let (text, code) = said(&["rm", "a", "b", "--records", within.to_str().unwrap()]);
    assert!(code == Some(4) && text.contains("goes with the box, so nothing was removed"), "{text}");
    let told = said(&["audit", "a"]).0;
    assert_eq!(said(&["rm", "a", "b", "--records", records]).1, Some(0));
    let kept = format!("{records}/a.jsonl");
    assert_eq!(said(&["audit", "--file", &kept]).0, told);
    assert_eq!(said(&["audit", "--file", &kept, "--check"]).0, sum);
    assert!(said(&["audit", "a"]).0.contains("no box called a"));
}

/// The value of a variable is in no line of a record: not of one command's, nor of what the box is entered with.
#[test]
fn the_value_of_a_variable_is_in_no_record() {
    let dir = base("no-values");
    let said = |words: &[&str]| {
        let o = cardboard(&dir, words);
        assert!(o.status.success(), "{words:?}: {}", err(&o));
        out(&o)
    };
    said(&["create", "a", "--env", "TOKEN=one-hidden=two-hidden", "--env", "PLAIN=three-hidden"]);
    said(&["exec", "a", "--env", "OTHER=four-hidden", "--", "true"]);
    said(&["config", "a", "--env", "TOKEN=five-hidden", "--memory", "900"]);
    said(&["fork", "a", "b"]);
    assert_eq!(said(&["exec", "b", "--", "sh", "-c", "echo $TOKEN"]), "five-hidden\n");
    for name in ["a", "b"] {
        let (told, record) = (said(&["audit", name]), said(&["audit", name, "--json"]));
        assert!(!told.contains("hidden") && !record.contains("hidden"), "{told}{record}");
        assert!(record.contains(r#""--env","TOKEN","--memory","900""#), "{record}");
    }
    // Also where a word was forgotten, and what the options are read as is not what was meant.
    let _ = cardboard(&dir, &["config", "a", "--allow", "--env", "--env", "TOKEN=six-hidden"]);
    assert!(!said(&["audit", "a", "--json"]).contains("hidden"));
}

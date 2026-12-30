//! The commands as tools, for a program that speaks the Model Context Protocol.

use super::*;

/// A program that speaks the Model Context Protocol to `cardboard mcp`, over its standard input and output.
struct Speaks {
    server: std::process::Child,
    to: Option<std::process::ChildStdin>,
    from: std::io::BufReader<std::process::ChildStdout>,
}

impl Speaks {
    fn to_a_server(dir: &Path) -> Speaks {
        use std::process::Stdio;
        let mut c = Command::new(&built().0);
        c.arg("mcp").env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let mut server = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (to, from) = (server.stdin.take(), std::io::BufReader::new(server.stdout.take().unwrap()));
        Speaks { server, to, from }
    }

    /// Sends one message, in one line.
    fn says(&mut self, message: serde_json::Value) {
        use std::io::Write;
        writeln!(self.to.as_mut().unwrap(), "{message}").unwrap();
    }

    /// The next message the server sends.
    fn hears(&mut self) -> serde_json::Value {
        use std::io::BufRead;
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("the server said {line:?}: {e}"))
    }

    fn asks(&mut self, message: serde_json::Value) -> serde_json::Value {
        self.says(message);
        self.hears()
    }

    /// Closes the server's input, and says how the server ended.
    fn leaves(mut self) -> Option<i32> {
        drop(self.to.take());
        self.server.wait().unwrap().code()
    }
}

#[test]
fn a_program_that_speaks_the_model_context_protocol_runs_boxes_as_tools() {
    use serde_json::{Value, json};
    let dir = base("mcp");
    let (linux, repo) = (dir.join("linux"), dir.join("repo"));
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());

    // A program of the era with a handshake. Before the handshake a request that names no version is not taken.
    let mut old = Speaks::to_a_server(&dir);
    let early = old.asks(json!({"jsonrpc": "2.0", "id": 0, "method": "tools/list"}));
    assert_eq!((early["id"].as_i64(), early["error"]["code"].as_i64()), (Some(0), Some(-32602)), "{early}");
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params":
        {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a test", "version": "0"}}});
    let shaken = old.asks(hello);
    let result = &shaken["result"];
    assert_eq!(
        (result["protocolVersion"].as_str(), result["serverInfo"]["name"].as_str()),
        (Some("2025-06-18"), Some("cardboard"))
    );
    assert!(result["capabilities"]["tools"].is_object() && result["instructions"].is_string(), "{shaken}");
    old.says(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert_eq!(
        old.asks(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"})),
        json!({"jsonrpc": "2.0", "id": 2, "result": {}})
    );
    let listed = old.asks(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list", "params": {}}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert!(tools.len() == 25 && tools.iter().any(|tool| tool["name"] == "box_exec"), "{listed}");
    assert!(
        listed["result"].get("resultType").is_none() && tools.iter().all(|tool| tool["inputSchema"]["type"] == "object")
    );

    // The tools, each of which is a command: a box created, commands run in it, a mark, and what it changed.
    let mut next = 10;
    let mut call = |old: &mut Speaks, name: &str, with: Value| {
        next += 1;
        let answer = old.asks(
            json!({"jsonrpc": "2.0", "id": next, "method": "tools/call", "params": {"name": name, "arguments": with}}),
        );
        assert_eq!(answer["id"].as_i64(), Some(next), "{answer}");
        answer
    };
    let text = |answer: &Value| answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
    let made = call(&mut old, "box_create", json!({"name": "a", "image": "small", "folder": repo}));
    assert_eq!((text(&made).as_str(), &made["result"]["isError"]), ("created: a", &json!(false)), "{made}");
    let ran = call(&mut old, "box_exec", json!({"name": "a", "command": ["/bin/probe", "write", "/work/new", "by a tool"]}));
    assert_eq!(
        ran["result"]["structuredContent"],
        json!({"code": 0, "out": "written\n", "err": "", "stopped_for_time": false})
    );
    assert_eq!((text(&ran).as_str(), &ran["result"]["isError"]), ("written\nexit code 0", &json!(false)));
    // How a command ended is what was asked for, whatever its exit code, and what it is given to read it reads.
    let ended = call(&mut old, "box_exec", json!({"name": "a", "command": ["/bin/probe", "end", "3"]}));
    assert_eq!(
        (ended["result"]["structuredContent"]["code"].as_i64(), &ended["result"]["isError"]),
        (Some(3), &json!(false))
    );
    let passed = call(&mut old, "box_exec", json!({"name": "a", "command": ["/bin/probe", "pass"], "input": "through\n"}));
    assert_eq!(passed["result"]["structuredContent"]["out"], "through\n");
    assert_eq!(text(&call(&mut old, "box_tape", json!({"name": "a", "label": "by a tool"}))), "a@1");
    assert_eq!(text(&call(&mut old, "box_status", json!({"name": "a"}))), r#"{"how":"added","path":"/work/new"}"#);
    assert!(text(&call(&mut old, "box_diff", json!({"name": "a"}))).contains("--- /dev/null\n+++ b/new\n"));
    let boxes: Value = serde_json::from_str(&text(&call(&mut old, "box_list", json!({})))).unwrap();
    assert_eq!((boxes["name"].as_str(), boxes["at"].as_u64()), (Some("a"), Some(1)));
    let last: Value = serde_json::from_str(&text(&call(&mut old, "box_audit", json!({"name": "a", "last": 1})))).unwrap();
    assert_eq!((last["what"].as_str(), last["label"].as_str()), (Some("mark"), Some("by a tool")));
    // What is told of what to do next names tools, and a call that has nothing to show says what it came to.
    let race = json!({"name": "a", "ways": 2, "all": true, "command": ["/bin/probe", "pass"]});
    let raced = text(&call(&mut old, "box_race", race));
    assert!(
        raced.contains("`box_status a-") && raced.contains("`box_unpack a-") && !raced.contains("`cardboard"),
        "{raced}"
    );
    let record = text(&call(&mut old, "box_audit", json!({"name": "a", "last": 1})));
    assert!(record.contains("\"passed\":2"), "{record}");
    let start = json!({"name": "a", "command": ["/bin/probe", "wait", "60"]});
    assert_eq!(text(&call(&mut old, "box_start", start)), "started: a");
    let said = call(&mut old, "box_logs", json!({"name": "a"}));
    assert_eq!(
        (text(&said).as_str(), &said["result"]["content"][1]["text"]),
        ("nothing so far", &json!("the command is still running, and has printed nothing yet"))
    );
    let busy = call(&mut old, "box_start", json!({"name": "a", "command": ["/bin/probe", "wait", "60"]}));
    assert!(busy["result"]["isError"] == true && text(&busy).contains("`box_stop a`"), "{busy}");
    assert_eq!(text(&call(&mut old, "box_stop", json!({"name": "a"}))), "stopped: a\nit ended with exit code 143");
    let said = call(&mut old, "box_logs", json!({"name": "a"}));
    assert_eq!(said["result"]["content"][1]["text"], "the command has ended with exit code 143");
    let mut another = started(&dir, "a", &[], &["/bin/probe", "wait", "60"]);
    until("another command to run", || dir.join("data/cardboard/boxes/a/cgroup").exists());
    let said = call(&mut old, "box_logs", json!({"name": "a"}));
    assert_eq!(said["result"]["content"][1]["text"], "the command has ended with exit code 143", "not what runs now");
    let left = text(&call(&mut old, "box_rm", json!({"names": ["a"]})));
    assert!(left.contains("nothing was removed; `box_stop a` ends it"), "{left}");
    assert_eq!(text(&call(&mut old, "box_stop", json!({"name": "a"}))), "stopped: a");
    another.wait().unwrap();
    assert_eq!(text(&call(&mut old, "box_rm", json!({"names": ["a-1", "a-2"]}))), "removed: a-1, a-2");
    // A command that takes longer than it may is stopped, and that is said.
    // One command in a box of its own, whose change lands in the folder, and nothing is left of the box.
    let folder = dir.join("repo");
    let once = |command: &[&str]| json!({"folder": folder.to_str().unwrap(), "unpack": true, "command": command});
    let ran = call(&mut old, "box_run", once(&["sh", "-c", "echo said; echo x > by-once"]));
    assert_eq!(
        (&ran["result"]["structuredContent"]["code"], &ran["result"]["structuredContent"]["out"]),
        (&json!(0), &json!("said\n")),
        "{ran}"
    );
    assert!(folder.join("by-once").exists());
    let failed = call(&mut old, "box_run", once(&["sh", "-c", "rm by-once; exit 5"]));
    assert!(failed["result"]["structuredContent"]["code"] == 5 && folder.join("by-once").exists(), "{failed}");
    let mut slow = once(&["sleep", "30"]);
    slow["timeout"] = json!(1);
    let slow = call(&mut old, "box_run", slow);
    assert_eq!(slow["result"]["structuredContent"]["stopped_for_time"], true, "{slow}");
    let late = call(&mut old, "box_exec", json!({"name": "a", "command": ["/bin/probe", "wait", "30"], "timeout": 1}));
    assert_eq!(late["result"]["structuredContent"]["stopped_for_time"], true, "{late}");
    assert!(text(&late).ends_with("stopped after 1 s, with exit code 143"), "{late}");

    // A tool that could not do what it was asked says so as its result. A tool that is not there, a call that is not
    // one, and a line that is no message are errors of the protocol.
    let failed = call(&mut old, "box_tape", json!({"name": "nope"}));
    assert!(failed["result"]["isError"] == true && text(&failed).contains("no box called nope"), "{failed}");
    let wrong = call(&mut old, "box_create", json!({"image": "small"}));
    assert!(wrong["result"]["isError"] == true && text(&wrong) == "box_create needs `name`", "{wrong}");
    let unknown = call(&mut old, "nothing", json!({}));
    assert_eq!(
        (unknown["error"]["code"].as_i64(), unknown["error"]["message"].as_str()),
        (Some(-32602), Some("Unknown tool: nothing"))
    );
    let method = old.asks(json!({"jsonrpc": "2.0", "id": 40, "method": "resources/list"}));
    assert_eq!(method["error"]["code"].as_i64(), Some(-32601), "{method}");
    use std::io::Write;
    writeln!(old.to.as_mut().unwrap(), "this is no message").unwrap();
    let parse = old.hears();
    assert_eq!((parse["error"]["code"].as_i64(), &parse["id"]), (Some(-32700), &Value::Null));

    // A call that is taken back is stopped, and gets no answer: the next answer is the next call's.
    let running = dir.join("data/cardboard/boxes/a/cgroup");
    old.says(json!({"jsonrpc": "2.0", "id": 50, "method": "tools/call", "params":
        {"name": "box_exec", "arguments": {"name": "a", "command": ["/bin/probe", "wait", "30"]}}}));
    until("the command to run", || running.exists());
    old.says(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 50, "reason": "no longer wanted"}}));
    until("the box to be idle", || !running.exists());
    assert_eq!(old.asks(json!({"jsonrpc": "2.0", "id": 51, "method": "ping"}))["id"].as_i64(), Some(51));
    assert_eq!(old.leaves(), Some(0));

    // A program of the era without a handshake: it asks what the server is, and names its version with every request.
    let mut new = Speaks::to_a_server(&dir);
    let meta =
        json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}});
    let found =
        new.asks(json!({"jsonrpc": "2.0", "id": "discover-1", "method": "server/discover", "params": {"_meta": meta}}));
    let result = &found["result"];
    assert_eq!((found["id"].as_str(), result["resultType"].as_str()), (Some("discover-1"), Some("complete")), "{found}");
    assert_eq!(
        (result["supportedVersions"][0].as_str(), result["cacheScope"].as_str()),
        (Some("2026-07-28"), Some("public"))
    );
    assert!(result["capabilities"]["tools"].is_object() && result["ttlMs"].is_u64(), "{found}");
    assert_eq!(result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "cardboard");
    let listed = new.asks(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {"_meta": meta}}));
    let result = &listed["result"];
    assert_eq!((result["resultType"].as_str(), result["tools"].as_array().map(Vec::len)), (Some("complete"), Some(25)));
    assert!(result["ttlMs"].is_u64() && result["cacheScope"] == "public", "{listed}");
    let dropped = new.asks(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params":
        {"name": "box_rm", "arguments": {"names": ["a"]}, "_meta": meta}}));
    assert_eq!(
        (dropped["result"]["resultType"].as_str(), &dropped["result"]["isError"]),
        (Some("complete"), &json!(false)),
        "{dropped}"
    );
    assert_eq!(out(&cardboard(&dir, &["list"])), "");
    // A request that names no version, one that names a version this server does not speak, and one that does not
    // say what its client can do.
    let bare = new.asks(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/list", "params": {}}));
    assert_eq!(bare["error"]["code"].as_i64(), Some(-32602), "{bare}");
    let other =
        json!({"io.modelcontextprotocol/protocolVersion": "1900-01-01", "io.modelcontextprotocol/clientCapabilities": {}});
    let refused = new.asks(json!({"jsonrpc": "2.0", "id": 5, "method": "tools/list", "params": {"_meta": other}}));
    assert_eq!(
        (refused["error"]["code"].as_i64(), refused["error"]["data"]["requested"].as_str()),
        (Some(-32022), Some("1900-01-01"))
    );
    assert!(refused["error"]["data"]["supported"].as_array().unwrap().contains(&json!("2025-11-25")), "{refused}");
    let half = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28"});
    let refused = new.asks(json!({"jsonrpc": "2.0", "id": 6, "method": "server/discover", "params": {"_meta": half}}));
    assert_eq!(refused["error"]["code"].as_i64(), Some(-32602), "{refused}");
    assert_eq!(new.leaves(), Some(0));
}

#[test]
fn calls_that_are_made_at_once_each_come_back_with_their_own_end() {
    use serde_json::{Value, json};
    let dir = base("mcp-at-once");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let mut client = Speaks::to_a_server(&dir);
    client.asks(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params":
        {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a test", "version": "0"}}}));
    client.says(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let run = |id: u64, more: Value, line: String| {
        let mut given = json!({"name": "a", "command": ["sh", "-c", line], "memory_mb": 700, "allow": ["example.com"]});
        given.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "box_exec", "arguments": given}})
    };
    // One that runs too long, one that is taken back, and six that are left alone, all with the same options.
    client.says(run(1, json!({"timeout": 1}), "(setsid sleep 3 &); sleep 30".into()));
    client.says(run(2, json!({}), "sleep 30".into()));
    for id in 3..9 {
        client.says(run(id, json!({}), format!("sleep 2.{id}; echo {id}; exit {id}")));
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    client.says(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 2}}));
    let began = std::time::Instant::now();
    let mut came: Vec<(u64, Value)> = (0..7)
        .map(|_| client.hears())
        .map(|answer| (answer["id"].as_u64().unwrap(), answer["result"]["structuredContent"].clone()))
        .collect();
    // The one that runs too long left a program behind that holds its output, and is answered all the same.
    let first_at = came.iter().position(|(id, _)| *id == 1).unwrap();
    assert!(first_at < 6 && began.elapsed().as_secs() < 10, "{first_at} {:?}: {came:?}", began.elapsed());
    came.sort_by_key(|(id, _)| *id);
    assert!(came[0].0 == 1 && came[0].1["stopped_for_time"] == true, "{came:?}");
    for ((id, end), wanted) in came[1..].iter().zip(3u64..) {
        let whole = json!({"code": wanted, "out": format!("{wanted}\n"), "err": "", "stopped_for_time": false});
        assert_eq!((*id, end), (wanted, &whole));
    }
    assert_eq!(client.leaves(), Some(0));
}

//! The gate: a request held against its rules on its way to a host.

use super::*;

#[test]
fn a_request_to_a_host_that_is_read_is_held_against_its_rules_and_written_down() {
    use serde_json::{Value, json};
    let dir = base("requests");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    // A box on this machine's programs, for its curl.
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let (rule, secret) = (format!("GET {host}/ok/*"), format!("TOKEN@{host}"));
    // One request that may be made, with a value in it that the box never holds, and one that is on no rule.
    let line = format!(
        r#"curl -sS -H "Authorization: Bearer $TOKEN" "https://{host}/ok/1?page=2"
           curl -sS -o /dev/null -w "%{{http_code}}\n" -X POST "https://{host}/other"
           echo "in the box: $TOKEN""#
    );
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--request", &rule, "--secret", &secret, "--", "sh", "-c", &line]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let o = c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted).output().unwrap();
    let (said, told) = (out(&o), err(&o));
    assert!(said.starts_with("from a host\n403\nin the box: cardboard-stand-in-"), "{said}\n{told}");
    // The host got the one request, as the program wrote it but for the value, which was put in on the way.
    let got = got.lock().unwrap().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("GET /ok/1?page=2 HTTP/1.1\r\n") && got[0].contains("Bearer the real value\r\n"), "{got:?}");
    assert!(told.contains("a: TOKEN was put into 1 request to 127.0.0.1"), "{told}");
    assert!(told.contains(&format!("1 request was not passed on, being on no --request: POST {host}/other")), "{told}");

    // The record has a line for each: what was asked for, without what follows the `?`, and what was done with it.
    let record = out(&cardboard(&dir, &["audit", "a", "--json"]));
    let lines: Vec<Value> = record.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let command = lines.iter().find(|line| line["what"] == "command").unwrap();
    let requests: Vec<&Value> = lines.iter().filter(|line| line["what"] == "request").collect();
    assert_eq!(requests.len(), 2, "{record}");
    let field = |line: &Value, name: &str| line[name].clone();
    let sent = requests[0];
    assert_eq!(
        (field(sent, "method"), field(sent, "host"), field(sent, "path")),
        (json!("GET"), json!(host), json!("/ok/1"))
    );
    assert_eq!(
        (field(sent, "values"), sent.get("refused"), field(sent, "id")),
        (json!(["TOKEN"]), None, command["id"].clone())
    );
    let answered: Vec<&Value> = lines.iter().filter(|line| line["what"] == "answered").collect();
    assert_eq!(answered.len(), 1, "{record}");
    assert_eq!(
        (field(answered[0], "status"), field(answered[0], "path"), field(answered[0], "id")),
        (json!(200), json!("/ok/1"), command["id"].clone())
    );
    let held = requests[1];
    assert_eq!((field(held, "method"), field(held, "path")), (json!("POST"), json!("/other")));
    assert_eq!((field(held, "refused"), held.get("values")), (json!("403 Forbidden"), None));
    let ended = lines.iter().find(|line| line["what"] == "ended").unwrap();
    assert_eq!(ended["values"], json!([{"name": "TOKEN", "host": "127.0.0.1", "requests": 1}]));
    assert_eq!((ended["kept_back"].as_u64(), &ended["kept_back_named"]), (Some(1), &json!([format!("POST {host}/other")])));
    // The value is nowhere in it. What followed the `?`, and the line that carried the value, are in no line of a
    // request: the words of the command are the caller's own, and are kept as they were given.
    assert!(!record.contains("the real value"), "{record}");
    let kept: String = requests.iter().map(|line| line.to_string()).collect();
    assert!(!kept.contains("page=2") && !kept.contains("Bearer") && !kept.contains("stand-in"), "{kept}");
    // And for a person.
    let told = out(&cardboard(&dir, &["audit", "a"]));
    assert!(told.contains(&format!("asked {host} for GET /ok/1: sent on, with TOKEN put in")), "{told}");
    assert!(told.contains(&format!("had 200 from {host} for GET /ok/1")), "{told}");
    assert!(told.contains(&format!("asked {host} for POST /other: not sent on: 403 Forbidden")), "{told}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

/// Ubuntu's AppArmor profile for pasta lets it start what lies in /usr/bin and /bin and nothing else, and this program
/// lies elsewhere. A pasta that holds to that by itself stands in for the profile, which not every machine has.
#[test]
fn pasta_is_given_no_program_that_its_profile_keeps_it_from() {
    if in_a_vm() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let dir = base("profile");
    let Ok(found) = Command::new("sh").args(["-c", "command -v pasta"]).output() else { return };
    if !found.status.success() {
        eprintln!("this machine has no pasta, so no box with the whole network was created");
        return;
    }
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let held = format!(
        "#!/bin/sh\nafter=\nfor word; do\n  [ -n \"$after\" ] && break\n  [ \"$word\" = -- ] && after=yes\ndone\n\
         case \"$after$word\" in yes/usr/bin/*|yes/bin/*|--version) exec {} \"$@\";; esac\n\
         echo \"kept from starting $word\" >&2; exit 1\n",
        out(&found).trim()
    );
    fs::write(bin.join("pasta"), held).unwrap();
    fs::set_permissions(bin.join("pasta"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut c = Command::new(&built().0);
    c.args(["run", "--network", "--", "sh", "-c", "echo runs; tr '\\0' '\\n' < /proc/1/environ | grep PWD"]);
    c.env("PATH", path).env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let o = c.output().unwrap();
    assert_eq!(out(&o), "runs\nPWD=/work\n", "{}", err(&o));
}

/// Nothing is sent: what is tried has no way in the box's network, which is what this is about.
#[test]
fn a_box_with_the_whole_network_does_not_reach_where_a_cloud_tells_a_machine_its_secrets() {
    if in_a_vm() {
        return;
    }
    let dir = base("metadata");
    if Command::new("pasta").arg("--version").output().is_err() {
        eprintln!("this machine has no pasta, so no box with the whole network was created");
        return;
    }
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let script = "
import errno, socket
for address in ['169.254.169.254', '169.254.170.2', '168.63.129.16', '100.100.100.200', 'fd00:ec2::254']:
    s = socket.socket(socket.AF_INET6 if ':' in address else socket.AF_INET); s.settimeout(3)
    try: s.connect((address, 80)); print(address, 'reached')
    except OSError as e: print(address, errno.errorcode.get(e.errno, e))
";
    let o = cardboard(&dir, &["exec", "a", "--network", "--", "python3", "-c", script]);
    let (said, code) = (out(&o), o.status.code());
    let closed = |line: &str| ["EHOSTUNREACH", "ENETUNREACH", "EADDRNOTAVAIL"].iter().any(|why| line.ends_with(why));
    assert!(code == Some(0) && said.lines().count() == 5 && said.lines().all(closed), "{code:?}: {said}{}", err(&o));
    assert!(said.starts_with("169.254.169.254 EHOSTUNREACH"), "{said}");
    assert!(cardboard(&dir, &["rm", "a"]).status.success());
}

#[test]
fn a_star_opens_every_host_by_its_name_and_neither_this_machine_nor_an_address() {
    let dir = base("every-host");
    assert!(cardboard(&dir, &["create", "a", "--dir", dir.join("repo").to_str().unwrap()]).status.success());
    // Something listens on this machine, at its loopback and at whatever other address it has.
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let away = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let own = away.connect("192.0.2.1:9").ok().and_then(|()| away.local_addr().ok()).map(|at| at.ip().to_string());
    let called = out(&Command::new("uname").arg("-n").output().unwrap()).trim().to_string();
    let places: Vec<String> = ["127.0.0.1", "localhost", &called].iter().map(|at| at.to_string()).chain(own).collect();
    let tries = format!(
        "import socket\nfor host in {places:?}:\n    s = socket.create_connection(('127.0.0.1', 3128))\n    \
         s.sendall(f'CONNECT {{host}}:{port} HTTP/1.1\\r\\n\\r\\n'.encode())\n    print(s.recv(99).split()[1].decode())\n\
         print(socket.gethostbyname('any.example').startswith('198.18.'))\n\
         try: print(socket.gethostbyaddr('192.0.2.7'))\nexcept OSError: print('no name')"
    );
    let (said, code) = inside(&dir, "a", &["--allow", "*:*"], &["python3", "-c", &tries]);
    let lines: Vec<&str> = said.lines().collect();
    assert!(code == Some(0) && lines[places.len()..].starts_with(&["True", "no name"]), "{said}");
    assert!(lines[..places.len()].iter().all(|status| ["403", "502"].contains(status)), "{places:?}: {said}");
    assert!(listener.accept().is_err(), "something in the box reached this machine");
    let began = out(&cardboard(&dir, &["audit", "a", "--json"]));
    assert!(began.contains(r#""network":"hosts""#) && began.contains(r#""allow":["*:*"]"#), "{began}");
    // A value goes to a host that has a name, and rules hold a host that is not open already.
    for (options, why) in [
        (&["--secret", "KEY@*"][..], "is not a host"),
        (&["--allow", "*", "--request", "GET api.example.com/v1/*"], "name the hosts in place of `*`"),
    ] {
        let (said, code) = inside(&dir, "a", options, &["true"]);
        assert!(code != Some(0) && said.contains(why), "{options:?}: {said}");
    }
}

/// Somebody else's key gets a program nowhere at a host that is for one value alone, by whatever way it goes there.
#[test]
fn a_host_that_is_for_one_value_alone_takes_no_request_with_another_key() {
    let dir = base("own-account");
    let (trusted, port, got) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let other = format!("127.0.0.1:{}", other.local_addr().unwrap().port());
    assert!(cardboard(&dir, &["create", "a", "--allow", &other, "--allow", &host]).status.success());
    let line = format!(
        r#"asks() {{ curl -sS -m 10 -o /dev/null -w '%{{http_code}}\n' "$@" 2> /dev/null; }}
           asks -H "X-Api-Key: $TOKEN" https://{host}/own
           asks https://{host}/none
           asks -H 'X-Api-Key: theirs' https://{host}/theirs
           asks -H "X-Api-Key: $TOKEN" -H 'Authorization: Bearer theirs' https://{host}/both
           asks -H "Authorization: Bearer $TOKEN" "https://{host}/both?api_key=theirs"
           asks -H "Authorization: Bearer $TOKEN" http://{host}/clear
           asks -H 'X-Api-Key: theirs' http://{other}/elsewhere
           curl -sS -m 10 -H 'X-Api-Key: theirs' https://{host}/theirs"#
    );
    let run = |secret: &str| {
        let mut c = Command::new(&built().0);
        c.args(["exec", "a", secret, &format!("TOKEN@{host}"), "--", "sh", "-c", &line]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
        let o = c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted).output().unwrap();
        (out(&o), err(&o))
    };
    let (said, told) = run("--secret-only");
    let codes: Vec<&str> = said.lines().take(5).collect();
    assert_eq!(codes, ["200", "401", "403", "403", "403"], "{said}\n{told}");
    assert!(said.contains("is sent requests with TOKEN alone, and this one has a line, x-api-key,"), "{said}");
    let heard = std::mem::take(&mut *got.lock().unwrap());
    assert!(heard.len() == 1 && heard[0].starts_with("GET /own ") && heard[0].contains("the real value"), "{heard:?}");
    assert!(
        told.contains(&format!("closed: a request to {host} with another key than the one value that is for it")),
        "{told}"
    );
    assert!(told.contains(&format!("closed: a connection to {host} that was not encrypted")), "{told}");
    assert!(
        told.contains(&format!("closed: a connection to {other}, which is not a port that its --secret-only names")),
        "{told}"
    );
    // Git asks with no key first, and says who it is once it is asked that, as the host itself would.
    let git = format!("git ls-remote https://x-access-token:$TOKEN@{host}/repo 2>&1");
    let mut c = Command::new(&built().0);
    c.args(["exec", "a", "--secret-only", &format!("TOKEN@{host}"), "--", "sh", "-c", &git]);
    c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache"));
    let o = c.env("TOKEN", "the real value").env("SSL_CERT_FILE", &trusted).output().unwrap();
    let heard = std::mem::take(&mut *got.lock().unwrap());
    assert!(
        heard.len() == 1 && heard[0].contains("authorization: basic ") || heard[0].contains("Authorization: Basic "),
        "{heard:?}"
    );
    assert!(!err(&o).contains("another key") && err(&o).contains("TOKEN was put into 1 request"), "{}", err(&o));
    // Every name is not opened beside it, and no asking opens another port of the host.
    for opens in [&["--allow", "*"][..], &["--allow", "*.com"], &["--ask", "--policy", "yes host *"]] {
        let only = ["--secret-only", &format!("HOME@{host}"), "--", "true"];
        let o = cardboard(&dir, &[&["exec", "a"][..], opens, &only].concat());
        assert!(o.status.code() == Some(4) && err(&o).contains("name the hosts in place of `*`"), "{opens:?}: {}", err(&o));
    }
    // With the value and nothing said of others, they go.
    let (said, _) = run("--secret");
    assert!(said.starts_with("200\n200\n200\n200\n200\n"), "{said}");
}

/// Who has a key for an agent in the shell is told how the agent uses it without holding it.
#[test]
fn a_key_that_an_agent_could_have_is_named_when_its_box_is_created() {
    let dir = base("agents-key");
    let linux = dir.join("linux");
    assert!(cardboard(&dir, &["image", "add", "small", "--from", linux.to_str().unwrap()]).status.success());
    let file = dir.join("agent.json");
    let agent = r#"{"image": "small", "with": ["--allow", "api.example.com"], "signs_in_at": ["sign.example.com"],
                    "keys": ["THEIR_KEY@api.example.com"]}"#;
    fs::write(&file, agent).unwrap();
    let creates = |name: &str, more: &[&str], key: &str| {
        let mut c = Command::new(&built().0);
        c.args(["create", name, "--boundary", "namespaces", "--agent", file.to_str().unwrap()]).args(more);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("THEIR_KEY", key);
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", err(&o));
        (err(&o), out(&cardboard(&dir, &["config", name])))
    };
    let (told, with) = creates("a", &[], "the real value");
    assert!(told.contains("--secret-only THEIR_KEY@api.example.com") && !told.contains("the real value"), "{told}");
    assert!(with.contains("--allow sign.example.com"), "{with}");
    let (told, with) = creates("b", &["--secret-only", "THEIR_KEY@api.example.com"], "the real value");
    assert!(!told.contains("your shell has a key") && !with.contains("sign.example.com"), "{told} {with}");
    assert!(!creates("c", &[], "").0.contains("your shell has a key"));
}

/// A program that opens a connection it then has no use for, as npm does, took the certificate where requests came on others.
#[test]
fn a_connection_without_a_request_is_told_of_only_where_no_request_came_at_all() {
    let dir = base("spare");
    let (trusted, port, _) = a_host_that_is_read(&dir);
    let host = format!("127.0.0.1:{port}");
    assert!(cardboard(&dir, &["create", "a"]).status.success());
    let opens = format!(
        r#"import os, socket, ssl
at = os.environ["https_proxy"].split("//")[1].strip("/").split(":")
s = socket.create_connection((at[0], int(at[1])))
s.sendall(b"CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n\r\n")
s.recv(4096)
ssl.create_default_context(cafile="/run/authorities.pem").wrap_socket(s, server_hostname="127.0.0.1").close()"#
    );
    fs::write(dir.join("data/cardboard/boxes/a/files/opens.py"), opens).unwrap();
    let run = |line: &str| {
        let mut c = Command::new(&built().0);
        c.args(["exec", "a", "--request", &format!("GET {host}/*"), "--", "sh", "-c", line]);
        c.env("XDG_DATA_HOME", dir.join("data")).env("XDG_CACHE_HOME", dir.join("cache")).env("SSL_CERT_FILE", &trusted);
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", err(&o));
        err(&o)
    };
    assert!(run("python3 opens.py").contains("did not take the certificate"));
    let told = run(&format!("python3 opens.py; curl -sS -o /dev/null https://{host}/a; python3 opens.py"));
    assert!(!told.contains("did not take the certificate"), "{told}");
}

//! `cardboard mcp`: the same calls for a program that speaks the Model Context Protocol, over standard input and
//! output.

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The revision without a handshake, and the ones with one, the latest first.
const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER: &str = "io.modelcontextprotocol/serverInfo";

/// What a client is told this server is for.
const INSTRUCTIONS: &str = "Boxes for coding agents. For one command, box_run creates a box and removes it afterwards. \
    For more, create a box on an image and a folder with box_create, run commands in it with box_exec, save its state \
    with box_tape, try another way with box_fork or box_restore, read what it changed with box_status and box_diff, \
    write its work into the folder with box_unpack, and remove it with box_rm. A box has no network unless box_exec \
    is given one, and what a box writes never reaches the folder until it is unpacked.";

/// What a client is told of the kernel that boxes have here, and the boundary for those that are created without one: what an
/// agent runs is to have one of its own where that can be had.
fn of_their_kernel() -> (String, Option<&'static str>) {
    if let Some(set) = std::env::var_os(crate::boxes::BOUNDARY).filter(|set| !set.is_empty()) {
        return (format!("Boxes are created with the boundary `{}`, unless another is named.", set.display()), None);
    }
    match crate::sandbox::vm::was_tried().and_then(|()| crate::sandbox::vm::there()) {
        Ok(_) => {
            let says = "A box has a kernel of its own, in a virtual machine, unless box_create is given another boundary or \
                        box_run the whole network. Such a box takes no `network`: `allow` with `*` opens every host by its \
                        name, and a box that needs more is created with the boundary `namespaces`. Each box_exec starts the \
                        machine anew, in about a third of a second: for many in turn, keep it up with box_start of `sleep \
                        infinity`, and end that with box_stop before you tape, fork, diff or unpack the box.";
            (says.into(), Some(crate::boxes::STRONGEST))
        }
        Err(why) => (
            format!(
                "Boxes share this machine's kernel: {why}. So run no code in them that is known to be hostile. \
                      A box with an `agent` in it is created with the boundary `strongest` all the same, and box_create says what it has."
            ),
            None,
        ),
    }
}

/// No more of what a command wrote is handed back than this, from its end, for each of its two outputs.
const MOST: usize = 100 << 10;

/// So many seconds more than its command may take has a call that creates a box for it, which may have to fetch an
/// image, and removes the box.
const CREATING: u64 = 900;

/// One thing a tool takes: its name, what kind of value it is, and what it means.
struct Takes(&'static str, &'static str, &'static str);

struct Tool {
    name: &'static str,
    title: &'static str,
    says: &'static str,
    takes: &'static [Takes],
    needs: &'static [&'static str],
}

const NAME: Takes = Takes("name", "string", "The box's name.");
const SIGNED_BY: Takes =
    Takes("signed_by", "string", "A public key, as a file of this machine: the image is taken only if it is signed by it.");
const COMMAND_NAME: Takes = Takes("command_name", "string", "The name of its own that a started command has beside others.");
const FROM: Takes = Takes("from", "integer", "The mark to start from. Without it, from when the box was created.");
const TO: Takes = Takes("to", "integer", "The mark to end at. Without it, what the box holds now.");

/// What a command in a box is given, for the tools that run one: what each takes first, and what it takes besides.
macro_rules! runs {
    ($($first:expr),*; $($more:expr),*) => {
        &[
            $($first,)*
            Takes("command", "strings", "The command and its arguments, one word each."),
            Takes("as_root", "boolean", "Run as root in the box, to install packages. Needs a box with an image."),
            Takes("network", "boolean", "A way out to the whole network."),
            Takes("allow", "strings", "Hosts the command may reach, and no others: HOST, HOST:PORT or *.HOST, or * for every host by its name on ports 80 and 443."),
            Takes(
                "requests",
                "strings",
                "Requests it may make to a host, in place of everything on it: 'GET api.example.com/v1/*'.",
            ),
            Takes(
                "secrets",
                "strings",
                "Values it may use and never hold: NAME@HOST, where NAME is a variable of this server's own.",
            ),
            Takes(
                "secrets_only",
                "strings",
                "Values as with `secrets`, without which no request goes to their hosts, and none with another key beside it.",
            ),
            Takes(
                "offers",
                "strings",
                "Values as with `secrets`, put in only once a command in the box has asked for their use. Needs `ask`.",
            ),
            Takes(
                "policy",
                "strings",
                "Answers given beforehand, so that nobody is asked: `yes host HOST`, `no host HOST`, `yes memory MB`, `no`. Needs `ask`.",
            ),
            Takes(
                "ask",
                "boolean",
                "Let a command in the box ask for a host, a request or a higher limit, to be answered with box_approve or box_deny.",
            ),
            Takes("env", "map", "Variables for the command."),
            Takes("memory_mb", "integer", "The memory it may hold. 1024 unless given."),
            Takes("processes", "integer", "The processes it may have. 256 unless given."),
            $($more),*
        ]
    };
}

const REQUEST: Takes = Takes("request", "integer", "The number of the request, as box_requests gives it.");

const HIDE: Takes = Takes(
    "hide",
    "strings",
    "Files or folders in the folder that the box is not to see, by their paths from there, such as .env. They stay as they are outside.",
);

static TOOLS: [Tool; 25] = [
    Tool {
        name: "box_create",
        title: "Create a box",
        says: "Creates a box: a system of its own from an image, and a folder shown at /work, under what the box writes. \
               Commands start in the folder. Nothing is copied. An image that is not here yet is fetched by its name.",
        takes: &[
            NAME,
            Takes(
                "image",
                "string",
                "An image by its name, such as ubuntu:26.04. Without one the box sees this machine's programs, read-only.",
            ),
            SIGNED_BY,
            Takes("folder", "string", "A folder of this machine to work on. What the box writes never reaches it."),
            Takes("same_path", "boolean", "Show the folder at the path it has on this machine, in place of /work."),
            Takes(
                "frozen",
                "boolean",
                "Stand on a copy of the folder as it is now: what changes in the folder later is not seen.",
            ),
            HIDE,
            Takes(
                "options",
                "strings",
                "Options that every command in the box runs with, as they are written, one word each: [\"--allow\", \"api.example.com\", \"--memory\", \"4096\"]. box_exec then needs none of them.",
            ),
            Takes(
                "agent",
                "string",
                "A box with an agent in it: `claude`, or the path of a file that describes another. The box stands on the agent's image, may reach the hosts the agent talks to, and has the agent installed.",
            ),
            Takes("fresh", "boolean", "Install the agent anew, in place of taking it as it was last installed."),
            Takes(
                "caches",
                "strings",
                "Caches of packages that boxes share, shown in the box's home folder: npm, pip, uv, cargo, go, maven, or NAME:PATH. What the box adds is its own.",
            ),
            Takes(
                "boundary",
                "string",
                "`vm`: a kernel of its own, in a virtual machine, which a box has without this where the instructions of this server say so. It takes no `network`, and `allow` with `*` in its place. `namespaces`: it shares this machine's kernel, starts sooner and may be given the whole network. `landlock` for a machine that forbids namespaces: a box on this machine's programs and a whole copy of the folder, with no image and no network. A mark of it is a whole copy.",
            ),
        ],
        needs: &["name"],
    },
    Tool {
        name: "box_exec",
        title: "Run a command in a box",
        says: "Runs a command in a box and waits for it. Gives what it wrote and its exit code. The box has no \
               network unless `network` or `allow` gives it one. To write a file, give its text as `input` to a command \
               such as [\"sh\", \"-c\", \"cat > src/new.py\"]. Several calls for one box may be made at \
               once: each runs to its own end.",
        takes: runs![
            NAME;
            Takes("input", "string", "What the command reads on its standard input."),
            Takes("timeout", "integer", "How long it may run before it is stopped. 600 unless given.")
        ],
        needs: &["name", "command"],
    },
    Tool {
        name: "box_run",
        title: "Run one command in a box of its own",
        says: "Creates a box for one command, runs it, and removes the box. Gives what it wrote and its exit code. With \
               `unpack`, what it changed is written into the folder if it ended with 0, and nothing if it did not. Where \
               something is left out, as with box_unpack, the box is kept under the name that is said: tell the person. For \
               several commands that go on from each other, use box_create and box_exec.",
        takes: runs![
            Takes(
                "image",
                "string",
                "An image by its name, such as python:3.13. Without one the command sees this machine's programs, read-only."
            ),
            SIGNED_BY,
            Takes("folder", "string", "A folder of this machine to work on, where the command starts."),
            Takes("same_path", "boolean", "Show the folder at the path it has on this machine, in place of /work."),
            HIDE,
            Takes("unpack", "boolean", "Write what the command changed into the folder, if it ended with 0. Needs `folder`.");
            Takes("input", "string", "What the command reads on its standard input."),
            Takes("timeout", "integer", "How long it may take before it is told to end. 600 unless given.")
        ],
        needs: &["command"],
    },
    Tool {
        name: "box_start",
        title: "Start a command in a box",
        says: "Starts a command in a box and does not wait for it: a server, a long build, or `sleep infinity` to keep \
               a box running. What it prints is read with box_logs, box_exec runs commands beside it, and box_stop ends \
               it. The options are those of box_exec. With `command_name` it joins what the box runs already, so that a \
               database, a server and more can run in one box: those end with the command that was started first.",
        takes: runs![NAME, COMMAND_NAME;],
        needs: &["name", "command"],
    },
    Tool {
        name: "box_logs",
        title: "What a started command has printed",
        says: "What the command that box_start started has written so far, to standard output and standard error, and whether \
               it still runs or what it ended with. It can be read until the next one is started.",
        takes: &[NAME, COMMAND_NAME, Takes("last", "integer", "Only so many of its last lines. 200 unless given.")],
        needs: &["name"],
    },
    Tool {
        name: "box_stop",
        title: "Stop a box's command",
        says: "Ends the command a box is running: it is told to end and has ten seconds. The box and what it wrote stay. \
               With `command_name`, the one command that was started under that name, and the others go on.",
        takes: &[NAME, COMMAND_NAME],
        needs: &["name"],
    },
    Tool {
        name: "box_port",
        title: "Reach a port of a box",
        says: "Passes a port of this machine, at 127.0.0.1, on to a port in the box, until the box's command ends, and \
               says which port it is: for a server that box_start started. It leads into the box and not out of it.",
        takes: &[
            NAME,
            Takes("port", "integer", "The port in the box."),
            Takes("at", "integer", "The port of this machine. A free one unless given."),
        ],
        needs: &["name", "port"],
    },
    Tool {
        name: "box_tape",
        title: "Tape a box: save its state",
        says: "Saves what the box holds now as its next mark, which is never written to again. The box goes on from there. Nothing is copied. \
               Gives NAME@N; where another tool takes a mark, it takes the number N.",
        takes: &[NAME, Takes("label", "string", "A few words to know the mark by.")],
        needs: &["name"],
    },
    Tool {
        name: "box_fork",
        title: "Fork a box",
        says: "Creates a second box from what the first holds now, which is saved as a mark of the first. The two go on \
               apart from each other. Nothing is copied.",
        takes: &[NAME, Takes("new", "string", "The name of the second box.")],
        needs: &["name", "new"],
    },
    Tool {
        name: "box_race",
        title: "Try a command several ways at once",
        says: "Forks a box once for each way, as BOX-1 to BOX-N, which saves what it holds as a mark of it, runs the command in all of them at once, and keeps the \
               first that passes. The others are told to end and are removed, unless `all` is set or none passed. Gives \
               a line for each way and the name of the first that passed: read its work with box_diff and write it into \
               the folder with box_unpack. In each box CARDBOARD_WAY is the way's number, for a command that is to do \
               something else in each.",
        takes: runs![
            NAME;
            Takes("ways", "integer", "How many, 64 at most. Each has the memory and the processes of a box of its own."),
            Takes(
                "check",
                "string",
                "A line for a shell in the box, such as `npm test`, that ends with 0 where a way passed. Without it the command's own end says it."
            ),
            Takes("all", "boolean", "Let every way go on to its end and keep all of them, to compare."),
            Takes("timeout", "integer", "How long the command, and then the check, may take in each. 600 unless given.")
        ],
        needs: &["name", "ways", "command"],
    },
    Tool {
        name: "box_restore",
        title: "Restore a box to a mark",
        says: "Makes the box hold what it held at a mark again, or what it began with for 0. What it wrote since \
               its last mark is saved as a mark first, so nothing is lost.",
        takes: &[NAME, Takes("mark", "integer", "The mark to go back to, or 0.")],
        needs: &["name", "mark"],
    },
    Tool {
        name: "box_prune",
        title: "Delete old marks",
        says: "Deletes every mark of a box but one and those that came from it, and what only they held. The box \
               holds what it held, and can still be restored to the mark that is kept.",
        takes: &[NAME, Takes("mark", "integer", "The mark to keep, with all that came from it.")],
        needs: &["name", "mark"],
    },
    Tool {
        name: "box_rm",
        title: "Remove boxes",
        says: "Removes boxes and what they wrote. The images and folders they stood on are not touched.",
        takes: &[
            Takes("names", "strings", "The boxes to remove."),
            Takes("stop", "boolean", "End what they run first. Without it a box that runs a command is left as it is."),
        ],
        needs: &["names"],
    },
    Tool {
        name: "box_list",
        title: "List the boxes",
        says: "The boxes there are, one JSON object in a line.",
        takes: &[],
        needs: &[],
    },
    Tool {
        name: "box_usage",
        title: "What running boxes use",
        says: "What each box that runs a command uses now, one JSON object in a line: memory and processes beside what it may \
               have, processor time, and what it holds on disk.",
        takes: &[],
        needs: &[],
    },
    Tool {
        name: "box_history",
        title: "The marks of a box",
        says: "The marks of a box, one JSON object in a line, with the mark each lies over (`over`), which the box stands \
               on (`under`) and where it is now (`here`).",
        takes: &[NAME],
        needs: &["name"],
    },
    Tool {
        name: "box_status",
        title: "What a box changed",
        says: "The files the box added, changed and deleted, by the paths the box knows, one JSON object in a line. `hidden` is a path that \
               was hidden from the box and is left as it is outside, whatever the box has there.",
        takes: &[NAME, FROM, TO],
        needs: &["name"],
    },
    Tool {
        name: "box_diff",
        title: "A box's work as a patch",
        says: "The box's work as a patch for its folder. What a patch does not carry is said after it.",
        takes: &[NAME, FROM, TO],
        needs: &["name"],
    },
    Tool {
        name: "box_unpack",
        title: "Unpack a box's work",
        says: "Writes the box's work into its folder, or into another: what was added or changed is written there and \
               what was deleted is deleted there. Commits come along. What git may run or be set by, such as hooks and \
               .git/config, is left out and named, and nothing is written in the middle of a rebase and the like: \
               finish it in the box first. What an editor, an agent or a hook would run by itself, such as .vscode, .claude and .husky, is \
               left out and named too. A person who has looked at it has it with `cardboard unpack BOX --left-out`.",
        takes: &[NAME, FROM, TO, Takes("into", "string", "A folder to write into, in place of the box's own.")],
        needs: &["name"],
    },
    Tool {
        name: "box_audit",
        title: "What a box did",
        says: "The record of what a box did, the oldest first, one JSON object in a line: its commands with how they \
               ended, the hosts they asked for, its marks. Its times are UTC, and `after` is the checksum of the lines \
               before, by which `cardboard audit --check` tells whether any was changed.",
        takes: &[NAME, Takes("last", "integer", "Only so many of the latest lines.")],
        needs: &["name"],
    },
    Tool {
        name: "box_requests",
        title: "What a box asks for",
        says: "What a command in the box asks for now and waits to be answered, one JSON object in a line. With \
               `wait` the tool comes back as soon as something is asked, so that nothing has to look again and again.",
        takes: &[
            NAME,
            Takes("wait", "integer", "The seconds to wait for a request, 3600 at most. Without it, what is asked now."),
        ],
        needs: &["name"],
    },
    Tool {
        name: "box_approve",
        title: "Give a box what it asks for",
        says: "Gives a box what it asks for, for as long as its command runs.",
        takes: &[NAME, REQUEST, Takes("always", "boolean", "Give it to every command of the box from now on too.")],
        needs: &["name", "request"],
    },
    Tool {
        name: "box_deny",
        title: "Refuse a box what it asks for",
        says: "Refuses a box what it asks for. The command that asked is told so and goes on.",
        takes: &[NAME, REQUEST],
        needs: &["name", "request"],
    },
    Tool {
        name: "image_list",
        title: "List the images",
        says: "The images that are here, one JSON object in a line.",
        takes: &[],
        needs: &[],
    },
    Tool {
        name: "doctor",
        title: "What this machine has for boxes",
        says: "What this machine has for boxes and what is missing, one JSON object in a line.",
        takes: &[],
        needs: &[],
    },
];

/// A tool as a client is told of it.
fn described(tool: &Tool) -> Value {
    let mut takes = Map::new();
    for Takes(name, kind, says) in tool.takes {
        let shape = match *kind {
            "strings" => json!({"type": "array", "items": {"type": "string"}, "description": says}),
            "map" => json!({"type": "object", "additionalProperties": {"type": "string"}, "description": says}),
            kind => json!({"type": kind, "description": says}),
        };
        takes.insert(name.to_string(), shape);
    }
    let takes = json!({"type": "object", "properties": takes, "required": tool.needs, "additionalProperties": false});
    json!({"name": tool.name, "title": tool.title, "description": tool.says, "inputSchema": takes})
}

/// What a call of a tool comes to: the words this program is started with, what the command reads, and how long it
/// may run.
struct Words {
    words: Vec<String>,
    input: Option<String>,
    seconds: Option<u64>,
    /// Only so many of the last lines of what it wrote are handed back.
    last: Option<usize>,
}

/// Reads what a tool was given into the words of a command.
fn words(tool: &Tool, given: &Map<String, Value>) -> Result<Words, String> {
    if let Some(unknown) = given.keys().find(|name| !tool.takes.iter().any(|takes| takes.0 == name.as_str())) {
        return Err(format!("{} takes no `{unknown}`", tool.name));
    }
    if let Some(missing) = tool.needs.iter().find(|name| given.get(**name).is_none_or(Value::is_null)) {
        return Err(format!("{} needs `{missing}`", tool.name));
    }
    let text = |name: &str| match given.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("`{name}` is a text")),
    };
    let named = |name: &str| match text(name)? {
        Some(word) if word.starts_with('-') || word.is_empty() => Err(format!("`{word}` can't be the name of a box")),
        Some(word) => Ok(word),
        None => Err(format!("{} needs `{name}`", tool.name)),
    };
    let number = |name: &str| match given.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or(format!("`{name}` is a whole number, 0 or more")),
    };
    let flag = |name: &str| match given.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(set)) => Ok(*set),
        Some(_) => Err(format!("`{name}` is true or false")),
    };
    let list = |name: &str| match given.get(name) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(all)) => {
            all.iter().map(|one| one.as_str().map(String::from).ok_or(format!("`{name}` is a list of texts"))).collect()
        }
        Some(_) => Err(format!("`{name}` is a list of texts")),
    };
    let mut words: Vec<String> = vec![];
    let mut call = Words { words: vec![], input: None, seconds: None, last: None };
    let marks = |words: &mut Vec<String>| -> Result<(), String> {
        match (number("from")?, number("to")?) {
            (from, Some(to)) => words.extend([from.unwrap_or(0).to_string(), to.to_string()]),
            (Some(from), None) => words.push(from.to_string()),
            (None, None) => {}
        }
        Ok(())
    };
    match tool.name {
        "box_create" => {
            words.extend(["create".to_string(), named("name")?]);
            for (name, option) in [("image", "--image"), ("signed_by", "--signed-by"), ("folder", "--dir")] {
                if let Some(value) = text(name)? {
                    words.extend([option.to_string(), value]);
                }
            }
            for (name, option) in [("same_path", "--same-path"), ("frozen", "--frozen")] {
                if flag(name)? {
                    words.push(option.into());
                }
            }
            if let Some(boundary) = text("boundary")? {
                words.extend(["--boundary".to_string(), boundary]);
            }
            if let Some(agent) = text("agent")? {
                words.extend(["--agent".to_string(), agent]);
            }
            if flag("fresh")? {
                words.push("--fresh".into());
            }
            for cache in list("caches")? {
                words.extend(["--cache".to_string(), cache]);
            }
            for path in list("hide")? {
                words.extend(["--hide".to_string(), path]);
            }
            words.extend(list("options")?);
        }
        "box_exec" | "box_start" | "box_run" | "box_race" => {
            let seconds = number("timeout")?.filter(|seconds| *seconds > 0).unwrap_or(600).min(86_400);
            match tool.name {
                "box_exec" => words.extend(["exec".to_string(), named("name")?]),
                "box_start" => {
                    words.extend(["start".to_string(), named("name")?]);
                    if text("command_name")?.is_some() {
                        words.extend(["--name".to_string(), named("command_name")?]);
                    }
                }
                "box_race" => {
                    let ways = number("ways")?.ok_or("`ways` is how many ways to try")?;
                    words.extend(["race".to_string(), named("name")?, "--ways".to_string(), ways.to_string()]);
                    if let Some(check) = text("check")? {
                        words.extend(["--check".to_string(), check]);
                    }
                    if flag("all")? {
                        words.push("--all".into());
                    }
                    words.extend(["--timeout".to_string(), seconds.to_string()]);
                }
                _ => {
                    words.push("run".into());
                    for (name, option) in [("image", "--image"), ("signed_by", "--signed-by"), ("folder", "--dir")] {
                        if let Some(value) = text(name)? {
                            words.extend([option.to_string(), value]);
                        }
                    }
                    for (name, option) in [("same_path", "--same-path"), ("unpack", "--unpack")] {
                        if flag(name)? {
                            words.push(option.into());
                        }
                    }
                    words.extend(["--timeout".to_string(), seconds.to_string()]);
                }
            }
            for (name, option) in [("as_root", "--as-root"), ("network", "--network"), ("ask", "--ask")] {
                if flag(name)? {
                    words.push(option.into());
                }
            }
            let lists = [
                ("allow", "--allow"),
                ("requests", "--request"),
                ("secrets", "--secret"),
                ("secrets_only", "--secret-only"),
                ("offers", "--offer"),
                ("policy", "--policy"),
                ("hide", "--hide"),
            ];
            for (name, option) in lists {
                for value in list(name)? {
                    words.extend([option.to_string(), value]);
                }
            }
            for (name, option) in [("memory_mb", "--memory"), ("processes", "--processes")] {
                if let Some(value) = number(name)? {
                    words.extend([option.to_string(), value.to_string()]);
                }
            }
            match given.get("env") {
                None | Some(Value::Null) => {}
                Some(Value::Object(all)) => {
                    for (name, value) in all {
                        let value =
                            value.as_str().ok_or(format!("`env` gives each variable a text, and {name} has none"))?;
                        words.extend(["--env".to_string(), format!("{name}={value}")]);
                    }
                }
                Some(_) => return Err("`env` is variables with their values".into()),
            }
            let command = list("command")?;
            if command.is_empty() {
                return Err("`command` is the command and its arguments, and has none".into());
            }
            words.push("--".into());
            words.extend(command);
            if ["box_exec", "box_run"].contains(&tool.name) {
                call.input = text("input")?;
            }
            call.seconds = match tool.name {
                "box_exec" => Some(seconds),
                "box_run" => Some(seconds + CREATING),
                "box_race" => Some(2 * seconds + CREATING),
                _ => None,
            };
        }
        "box_logs" => {
            let last = number("last")?.filter(|last| *last > 0).unwrap_or(200);
            words.extend(["logs".to_string(), named("name")?]);
            if text("command_name")?.is_some() {
                words.push(named("command_name")?);
            }
            words.extend(["--last".to_string(), last.to_string()]);
        }
        "box_stop" => {
            words.extend(["stop".to_string(), named("name")?]);
            if text("command_name")?.is_some() {
                words.push(named("command_name")?);
            }
        }
        "box_port" => {
            let port = number("port")?.ok_or("`port` is the port in the box")?;
            words.extend(["port".to_string(), named("name")?, port.to_string()]);
            if let Some(at) = number("at")? {
                words.extend(["--at".to_string(), at.to_string()]);
            }
            words.push("--stay".into());
        }
        "box_tape" => {
            words.extend(["tape".to_string(), named("name")?]);
            words.extend(text("label")?);
        }
        "box_fork" => words.extend(["fork".to_string(), named("name")?, named("new")?]),
        "box_prune" => {
            let n = number("mark")?.ok_or("`mark` is the mark to keep")?;
            words.extend(["prune".to_string(), named("name")?, n.to_string()]);
        }
        "box_restore" => words.extend(["restore".to_string(), named("name")?, number("mark")?.unwrap_or(0).to_string()]),
        "box_rm" => {
            let names = list("names")?;
            if names.is_empty() || names.iter().any(|name| name.starts_with('-') || name.is_empty()) {
                return Err("`names` are the names of boxes".into());
            }
            words.push("rm".into());
            words.extend(names);
            if given.get("stop").and_then(Value::as_bool) == Some(true) {
                words.push("--stop".into());
            }
        }
        "box_list" => words.extend(["list".to_string(), "--json".to_string()]),
        "box_usage" => words.extend(["usage".to_string(), "--json".to_string()]),
        "box_history" => words.extend(["history".to_string(), named("name")?, "--json".to_string()]),
        "box_status" | "box_diff" => {
            words.extend([tool.name.trim_start_matches("box_").to_string(), named("name")?]);
            marks(&mut words)?;
            if tool.name == "box_status" {
                words.push("--json".into());
            }
        }
        "box_unpack" => {
            words.extend(["unpack".to_string(), named("name")?]);
            marks(&mut words)?;
            if let Some(into) = text("into")? {
                words.extend(["--to".to_string(), into]);
            }
        }
        "box_audit" => {
            words.extend(["audit".to_string(), named("name")?, "--json".to_string()]);
            call.last = number("last")?.map(|last| last as usize);
        }
        "box_requests" => {
            words.extend(["requests".to_string(), named("name")?, "--json".to_string()]);
            if let Some(seconds) = number("wait")? {
                words.extend(["--wait".to_string(), seconds.to_string()]);
                call.seconds = Some(seconds.min(3600) + 30);
            }
        }
        "box_approve" | "box_deny" => {
            let verb = tool.name.trim_start_matches("box_").to_string();
            words.extend([verb, named("name")?, number("request")?.unwrap_or(0).to_string()]);
            if tool.name == "box_approve" && flag("always")? {
                words.push("--always".into());
            }
        }
        "image_list" => words.extend(["image".to_string(), "list".to_string(), "--json".to_string()]),
        _ => words.extend(["doctor".to_string(), "--json".to_string()]),
    }
    call.words = words;
    Ok(call)
}

/// The end of a text, where it is longer than is handed back, with a line that says so in front.
fn end_of(bytes: &[u8]) -> String {
    let from = bytes.len().saturating_sub(MOST);
    let text = String::from_utf8_lossy(&bytes[from..]).into_owned();
    if from == 0 { text } else { format!("(the first {from} bytes are left out)\n{text}") }
}

/// The calls that are running, each with the process it started, and the ones a client took back.
#[derive(Default)]
struct Running {
    started: Mutex<BTreeMap<String, u32>>,
    taken_back: Mutex<BTreeSet<String>>,
    /// The boundary of a box that is created without one.
    boundary: Option<&'static str>,
}

fn stop(process: u32) {
    // SAFETY: a signal to a process this one started, by its number. It is passed on to the box's command.
    unsafe { libc::kill(process as libc::pid_t, libc::SIGTERM) };
}

/// How long the output of a command that has ended is waited for: what it left running may hold it open.
const READ_AFTER: Duration = Duration::from_millis(500);

/// What a command writes, read to its end by a thread of its own. What comes once it was asked for is thrown away.
struct Reads {
    all: std::sync::Arc<Mutex<Option<Vec<u8>>>>,
    ends: std::sync::mpsc::Receiver<()>,
}

impl Reads {
    fn all_of(mut from: impl Read + Send + 'static) -> Reads {
        let (all, (over, ends)) = (std::sync::Arc::new(Mutex::new(Some(vec![]))), std::sync::mpsc::channel());
        let into = all.clone();
        std::thread::spawn(move || {
            let mut some = [0u8; 16 << 10];
            while let Ok(n) = from.read(&mut some)
                && n > 0
            {
                if let Some(all) = into.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    all.extend_from_slice(&some[..n]);
                }
            }
            let _ = over.send(());
        });
        Reads { all, ends }
    }

    /// All of it, or what there is at that moment.
    fn so_far(self, until: Instant) -> Vec<u8> {
        let _ = self.ends.recv_timeout(until.saturating_duration_since(Instant::now()));
        self.all.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default()
    }
}

/// Starts this program again with the words of a command and waits for it: what it wrote, how it ended, and whether
/// it had to be stopped for taking too long.
fn started(
    exe: &std::path::Path,
    call: &Words,
    key: &str,
    running: &Running,
) -> Result<(Vec<u8>, Vec<u8>, i32, bool), String> {
    let mut c = Command::new(exe);
    c.args(&call.words).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.envs(running.boundary.map(|boundary| (crate::boxes::BOUNDARY, boundary)));
    c.stdin(if call.input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    running.started.lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), child.id());
    if running.taken_back.lock().unwrap_or_else(|e| e.into_inner()).contains(key) {
        stop(child.id());
    }
    let (out, err) = (child.stdout.take().ok_or("no output")?, child.stderr.take().ok_or("no output")?);
    let (input, feed) = (call.input.clone(), child.stdin.take());
    let read = [Reads::all_of(out), Reads::all_of(err)];
    std::thread::spawn(move || {
        if let (Some(mut feed), Some(input)) = (feed, input) {
            let _ = feed.write_all(input.as_bytes());
        }
    });
    let until = call.seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds));
    let (mut late, mut stopped_at) = (false, None::<Instant>);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(e) => break Err(format!("waiting for the command: {e}")),
        }
        if until.is_some_and(|until| Instant::now() >= until) && stopped_at.is_none() {
            late = true;
            stop(child.id());
            stopped_at = Some(Instant::now());
        }
        if stopped_at.is_some_and(|at| at.elapsed() > Duration::from_secs(15)) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let until = Instant::now() + READ_AFTER;
    let [out, err] = read.map(|read| read.so_far(until));
    let done = status.map(|status| {
        use std::os::unix::process::ExitStatusExt;
        (out, err, status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)), late)
    });
    running.started.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    done
}

/// Calls a tool.
fn called(exe: &std::path::Path, tool: &Tool, given: &Map<String, Value>, key: &str, running: &Running) -> Value {
    let failed = |why: String| json!({"content": [{"type": "text", "text": why}], "isError": true});
    let call = match words(tool, given) {
        Ok(call) => call,
        Err(why) => return failed(why),
    };
    let (out, err, code, late) = match started(exe, &call, key, running) {
        Ok(done) => done,
        Err(why) => return failed(why),
    };
    let (mut out, err) = (end_of(&out), end_of(&err));
    if let Some(last) = call.last {
        let lines: Vec<&str> = out.lines().collect();
        out = lines[lines.len().saturating_sub(last)..].join("\n");
    }
    if ["box_exec", "box_run"].contains(&tool.name) {
        let mut text = out.clone();
        if !err.trim().is_empty() {
            text.push_str(&format!(
                "{}--- on standard error ---\n{err}",
                if text.is_empty() || text.ends_with('\n') { "" } else { "\n" }
            ));
        }
        let over = tool.name == "box_run" && code == 124;
        let ended = match (late, over) {
            (true, _) => format!("stopped after {} s, with exit code {code}", call.seconds.unwrap_or(0)),
            (_, true) => format!("stopped for the time it took, with exit code {code}"),
            _ => format!("exit code {code}"),
        };
        let late = late || over;
        text.push_str(&format!("{}{ended}", if text.is_empty() || text.ends_with('\n') { "" } else { "\n" }));
        let whole = json!({"code": code, "out": out, "err": err, "stopped_for_time": late});
        return json!({"content": [{"type": "text", "text": text}], "structuredContent": whole, "isError": false});
    }
    match code {
        0 => {
            let is_of_its_state = tool.name == "box_logs";
            let beside = if is_of_its_state { String::new() } else { as_tools(&err) };
            let text = [out.trim_end(), beside.trim_end()].iter().filter(|part| !part.is_empty()).fold(
                String::new(),
                |text, part| if text.is_empty() { part.to_string() } else { format!("{text}\n{part}") },
            );
            let text = if text.is_empty() { came_to(tool.name) } else { text };
            let mut content = vec![json!({"type": "text", "text": text})];
            if is_of_its_state {
                let state = if err.trim().is_empty() { "the command is still running" } else { err.trim() };
                content.push(json!({"type": "text", "text": state}));
            }
            json!({"content": content, "isError": false})
        }
        _ => failed(format!("{}{}", out, as_tools(&err)).trim().to_string()),
    }
}

/// What a call that worked and wrote nothing came to.
fn came_to(tool: &str) -> String {
    match tool {
        "box_list" => "there is no box yet".into(),
        "box_usage" => "no box runs a command".into(),
        "box_status" | "box_diff" => "nothing was changed".into(),
        "box_history" => "it has no marks".into(),
        "box_logs" => "nothing so far".into(),
        "box_requests" => "nothing is asked for".into(),
        "image_list" => "no image is here".into(),
        _ => "done".into(),
    }
}

/// What this program tells a person to write next, told to a client that has the tools in place of a shell: a command
/// between backticks becomes the tool that does it, where there is one and the command has no option.
fn as_tools(text: &str) -> String {
    let mut said = String::new();
    for (n, part) in text.split('`').enumerate() {
        if n > 0 {
            said.push('`');
        }
        let command = part.strip_prefix("cardboard ").filter(|_| n % 2 == 1);
        let tool = command.and_then(|command| {
            let (verb, rest) = command.split_once(' ').map_or((command, ""), |(verb, rest)| (verb, rest));
            if rest.split(' ').any(|word| word.starts_with("--") && word.len() > 2) {
                return None;
            }
            let name = match verb {
                "doctor" => verb.to_string(),
                "image" if rest.starts_with("list") => return Some("image_list".to_string()),
                _ => format!("box_{verb}"),
            };
            TOOLS
                .iter()
                .any(|tool| tool.name == name)
                .then(|| format!("{name}{}{rest}", if rest.is_empty() { "" } else { " " }))
        });
        said.push_str(tool.as_deref().unwrap_or(part));
    }
    said
}

fn refusal(id: &Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({"code": code, "message": message});
    if let Some(data) = data {
        error["data"] = data;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

/// Which era a request is of: the one that names its version, or the one that came after a handshake.
fn era(id: &Value, params: &Value, shaken: bool) -> Result<bool, Value> {
    let meta = params.get("_meta").and_then(Value::as_object);
    match meta.and_then(|meta| meta.get(VERSION)) {
        Some(version) if version == MODERN => {
            match meta.and_then(|meta| meta.get(CAPABILITIES)).is_some_and(Value::is_object) {
                true => Ok(true),
                false => Err(refusal(
                    id,
                    -32602,
                    &format!("a request says what its client can do in `_meta`, under {CAPABILITIES}"),
                    None,
                )),
            }
        }
        Some(version) => {
            let supported: Vec<&str> = std::iter::once(MODERN).chain(LEGACY).collect();
            Err(refusal(
                id,
                -32022,
                "Unsupported protocol version",
                Some(json!({"supported": supported, "requested": version})),
            ))
        }
        None if shaken => Ok(false),
        None => Err(refusal(
            id,
            -32602,
            &format!("a request says its protocol version in `_meta`, under {VERSION}, or follows an `initialize`"),
            None,
        )),
    }
}

/// Serves until standard input ends.
pub fn serve() -> i32 {
    let Ok(exe) = std::env::current_exe() else { return 3 };
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = |out: &Mutex<std::io::Stdout>, message: &Value| {
        let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    };
    let (of_kernel, boundary) = of_their_kernel();
    let instructions = format!("{INSTRUCTIONS} {of_kernel}");
    let running = Arc::new(Running { boundary, ..Running::default() });
    let server = json!({"name": "cardboard", "title": "cardboard", "version": env!("CARGO_PKG_VERSION")});
    let (mut shaken, mut calls) = (false, vec![]);
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            say(&out, &refusal(&Value::Null, -32700, "Parse error", None));
            continue;
        };
        let Some(object) = message.as_object() else {
            say(&out, &refusal(&Value::Null, -32600, "a message is one JSON object", None));
            continue;
        };
        let Some(method) = object.get("method").and_then(Value::as_str) else { continue };
        let params = object.get("params").cloned().unwrap_or(json!({}));
        let Some(id) = object.get("id").filter(|id| !id.is_null()) else {
            if method == "notifications/cancelled" {
                let key = params.get("requestId").map(Value::to_string).unwrap_or_default();
                running.taken_back.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone());
                if let Some(process) = running.started.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
                    stop(*process);
                }
            }
            continue;
        };
        let answer = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
        let with_kind = |mut result: Value, modern: bool| {
            if modern {
                result["resultType"] = json!("complete");
            }
            result
        };
        match method {
            "initialize" => {
                shaken = true;
                let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
                let version = LEGACY.iter().find(|version| **version == asked).unwrap_or(&LEGACY[0]);
                say(
                    &out,
                    &answer(
                        json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": server, "instructions": instructions}),
                    ),
                );
            }
            "ping" => say(&out, &answer(json!({}))),
            "server/discover" => match era(id, &params, false) {
                Ok(_) => {
                    let supported: Vec<&str> = std::iter::once(MODERN).chain(LEGACY).collect();
                    say(
                        &out,
                        &answer(
                            json!({"resultType": "complete", "supportedVersions": supported, "capabilities": {"tools": {}},
                        "instructions": instructions, "_meta": {SERVER: server}, "ttlMs": 3_600_000, "cacheScope": "public"}),
                        ),
                    );
                }
                Err(refused) => say(&out, &refused),
            },
            "tools/list" => match era(id, &params, shaken) {
                Ok(modern) => {
                    let mut result = json!({"tools": TOOLS.iter().map(described).collect::<Vec<Value>>()});
                    if modern {
                        result["ttlMs"] = json!(3_600_000);
                        result["cacheScope"] = json!("public");
                    }
                    say(&out, &answer(with_kind(result, modern)));
                }
                Err(refused) => say(&out, &refused),
            },
            "tools/call" => match era(id, &params, shaken) {
                Ok(modern) => {
                    let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
                    let Some(tool) = TOOLS.iter().find(|tool| tool.name == name) else {
                        say(&out, &refusal(id, -32602, &format!("Unknown tool: {name}"), None));
                        continue;
                    };
                    let given = params.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
                    let (exe, out, running, id) = (exe.clone(), out.clone(), running.clone(), id.clone());
                    calls.push(std::thread::spawn(move || {
                        let key = id.to_string();
                        let result = called(&exe, tool, &given, &key, &running);
                        if !running.taken_back.lock().unwrap_or_else(|e| e.into_inner()).remove(&key) {
                            let mut result = result;
                            if modern {
                                result["resultType"] = json!("complete");
                            }
                            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
                            let _ = writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": id, "result": result}));
                            let _ = out.flush();
                        }
                    }));
                }
                Err(refused) => say(&out, &refused),
            },
            _ => say(&out, &refusal(id, -32601, &format!("Method not found: {method}"), None)),
        }
    }
    for process in running.started.lock().unwrap_or_else(|e| e.into_inner()).values() {
        stop(*process);
    }
    for call in calls {
        let _ = call.join();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn tool(name: &str) -> &'static Tool {
        TOOLS.iter().find(|tool| tool.name == name).unwrap()
    }

    #[test]
    fn a_call_becomes_the_words_a_person_would_type() {
        let said = |name: &str, with: Value| words(tool(name), &given(with)).map(|call| call.words.join(" "));
        assert_eq!(
            said("box_create", json!({"name": "a", "image": "ubuntu:26.04", "folder": "/home/me/app", "same_path": true})),
            Ok("create a --image ubuntu:26.04 --dir /home/me/app --same-path".to_string())
        );
        assert_eq!(
            said("box_create", json!({"name": "a", "folder": "/home/me/app", "frozen": true})),
            Ok("create a --dir /home/me/app --frozen".to_string())
        );
        let entered = json!({"name": "a", "agent": "claude", "fresh": true, "options": ["--allow", "example.org", "--memory", "2048"]});
        assert_eq!(
            said("box_create", entered),
            Ok("create a --agent claude --fresh --allow example.org --memory 2048".to_string())
        );
        let run = json!({"name": "a", "command": ["sh", "-c", "echo a b"], "as_root": true, "allow": ["pypi.org", "example.org:8080"],
            "env": {"CI": "1"}, "memory_mb": 2048, "ask": true, "secrets": ["KEY@api.example.com"]});
        assert_eq!(
            said("box_exec", run),
            Ok("exec a --as-root --ask --allow pypi.org --allow example.org:8080 --secret KEY@api.example.com --memory 2048 \
                --env CI=1 -- sh -c echo a b"
                .to_string())
        );
        let call =
            words(tool("box_exec"), &given(json!({"name": "a", "command": ["cat"], "input": "x", "timeout": 5}))).unwrap();
        assert_eq!((call.input.as_deref(), call.seconds), (Some("x"), Some(5)));
        assert_eq!(words(tool("box_exec"), &given(json!({"name": "a", "command": ["true"]}))).unwrap().seconds, Some(600));
        let once = json!({"image": "python:3.13", "folder": "/home/me/app", "unpack": true, "command": ["pytest", "-q"],
            "allow": ["pypi.org"], "timeout": 60, "input": "x"});
        let call = words(tool("box_run"), &given(once)).unwrap();
        assert_eq!(
            call.words.join(" "),
            "run --image python:3.13 --dir /home/me/app --unpack --timeout 60 --allow pypi.org -- pytest -q"
        );
        assert_eq!((call.input.as_deref(), call.seconds), (Some("x"), Some(60 + CREATING)));
        let start =
            json!({"name": "a", "command": ["npm", "run", "dev"], "allow": ["registry.npmjs.org"], "memory_mb": 2048});
        let call = words(tool("box_start"), &given(start)).unwrap();
        assert_eq!(call.words.join(" "), "start a --allow registry.npmjs.org --memory 2048 -- npm run dev");
        assert_eq!((call.input, call.seconds), (None, None));
        let refused = words(tool("box_start"), &given(json!({"name": "a", "command": ["cat"], "input": "x"})));
        assert!(refused.is_err_and(|why| why.contains("input")));
        assert_eq!(said("box_logs", json!({"name": "a"})), Ok("logs a --last 200".to_string()));
        assert_eq!(said("box_logs", json!({"name": "a", "last": 5})), Ok("logs a --last 5".to_string()));
        assert_eq!(said("box_stop", json!({"name": "a"})), Ok("stop a".to_string()));
        assert_eq!(said("box_stop", json!({"name": "a", "command_name": "db"})), Ok("stop a db".to_string()));
        assert_eq!(said("box_logs", json!({"name": "a", "command_name": "db"})), Ok("logs a db --last 200".to_string()));
        assert!(said("box_logs", json!({"name": "a", "command_name": "--follow"})).is_err());
        let db = json!({"name": "a", "command_name": "db", "command": ["postgres"]});
        assert_eq!(said("box_start", db), Ok("start a --name db -- postgres".to_string()));
        assert_eq!(said("box_requests", json!({"name": "a"})), Ok("requests a --json".to_string()));
        assert_eq!(said("box_requests", json!({"name": "a", "wait": 60})), Ok("requests a --json --wait 60".to_string()));
        let long = words(tool("box_requests"), &given(json!({"name": "a", "wait": u64::MAX}))).unwrap();
        assert_eq!(long.seconds, Some(3630));
        let long = words(tool("box_exec"), &given(json!({"name": "a", "command": ["true"], "timeout": u64::MAX}))).unwrap();
        assert_eq!(long.seconds, Some(86_400));
        assert_eq!(said("box_port", json!({"name": "a", "port": 3000})), Ok("port a 3000 --stay".to_string()));
        assert_eq!(
            said("box_port", json!({"name": "a", "port": 3000, "at": 8080})),
            Ok("port a 3000 --at 8080 --stay".to_string())
        );
        assert_eq!(said("box_tape", json!({"name": "a", "label": "set up"})), Ok("tape a set up".to_string()));
        assert_eq!(said("box_fork", json!({"name": "a", "new": "b"})), Ok("fork a b".to_string()));
        let race = json!({"name": "a", "ways": 3, "check": "npm test", "command": ["fix"], "memory_mb": 512, "timeout": 9});
        let call = words(tool("box_race"), &given(race)).unwrap();
        assert_eq!(call.words.join(" "), "race a --ways 3 --check npm test --timeout 9 --memory 512 -- fix");
        assert_eq!(call.seconds, Some(18 + CREATING));
        assert_eq!(said("box_prune", json!({"name": "a", "mark": 2})), Ok("prune a 2".to_string()));
        assert_eq!(said("box_restore", json!({"name": "a", "mark": 2})), Ok("restore a 2".to_string()));
        assert_eq!(said("box_rm", json!({"names": ["a", "b"]})), Ok("rm a b".to_string()));
        assert_eq!(said("box_status", json!({"name": "a"})), Ok("status a --json".to_string()));
        assert_eq!(said("box_status", json!({"name": "a", "from": 2})), Ok("status a 2 --json".to_string()));
        assert_eq!(said("box_status", json!({"name": "a", "to": 3})), Ok("status a 0 3 --json".to_string()));
        assert_eq!(said("box_diff", json!({"name": "a", "from": 1, "to": 3})), Ok("diff a 1 3".to_string()));
        assert_eq!(said("box_unpack", json!({"name": "a", "into": "/tmp/out"})), Ok("unpack a --to /tmp/out".to_string()));
        assert_eq!(said("box_deny", json!({"name": "a", "request": 2})), Ok("deny a 2".to_string()));
        let always = json!({"name": "a", "request": 3, "always": true});
        assert_eq!(said("box_approve", always), Ok("approve a 3 --always".to_string()));
        assert_eq!(said("box_list", json!({})), Ok("list --json".to_string()));
        assert_eq!(said("doctor", json!({})), Ok("doctor --json".to_string()));
        assert_eq!(words(tool("box_audit"), &given(json!({"name": "a", "last": 5}))).unwrap().last, Some(5));
        for (name, with, why) in [
            ("box_create", json!({}), "box_create needs `name`"),
            ("box_create", json!({"name": "--image"}), "`--image` can't be the name of a box"),
            ("box_create", json!({"name": "a", "color": "red"}), "box_create takes no `color`"),
            ("box_create", json!({"name": 7}), "`name` is a text"),
            ("box_exec", json!({"name": "a", "command": []}), "has none"),
            ("box_exec", json!({"name": "a", "command": "ls"}), "`command` is a list of texts"),
            ("box_exec", json!({"name": "a", "command": ["ls"], "env": {"A": 1}}), "A has none"),
            ("box_exec", json!({"name": "a", "command": ["ls"], "network": "yes"}), "`network` is true or false"),
            ("box_restore", json!({"name": "a", "mark": -1}), "`mark` is a whole number"),
            ("box_rm", json!({"names": ["a", "--json"]}), "`names` are the names of boxes"),
        ] {
            let said = words(tool(name), &given(with)).map(|call| call.words).unwrap_err();
            assert!(said.contains(why), "{name}: {said}");
        }
    }

    #[test]
    fn a_tool_is_described_with_what_it_takes() {
        let all: Vec<Value> = TOOLS.iter().map(described).collect();
        let names: BTreeSet<&str> = all.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), TOOLS.len());
        for tool in &all {
            let takes = &tool["inputSchema"];
            assert!(
                takes["type"] == "object" && takes["additionalProperties"] == false && tool["description"].is_string(),
                "{tool}"
            );
            for need in takes["required"].as_array().unwrap() {
                assert!(takes["properties"].get(need.as_str().unwrap()).is_some(), "{tool}");
            }
        }
        let run = all.iter().find(|tool| tool["name"] == "box_exec").unwrap();
        assert_eq!(run["inputSchema"]["properties"]["command"]["items"]["type"], "string");
        assert_eq!(run["inputSchema"]["properties"]["env"]["additionalProperties"]["type"], "string");
        assert_eq!(run["inputSchema"]["required"], json!(["name", "command"]));
    }

    #[test]
    fn a_request_is_of_the_era_it_says_or_of_the_handshake_before_it() {
        let id = json!(1);
        let modern = json!({"_meta": {VERSION: MODERN, CAPABILITIES: {}}});
        assert_eq!((era(&id, &modern, false), era(&id, &modern, true)), (Ok(true), Ok(true)));
        assert_eq!(era(&id, &json!({}), true), Ok(false));
        let code = |params: Value, shaken: bool| era(&id, &params, shaken).unwrap_err()["error"]["code"].as_i64().unwrap();
        assert_eq!(code(json!({}), false), -32602);
        assert_eq!(code(json!({"_meta": {VERSION: MODERN}}), false), -32602);
        let other = era(&id, &json!({"_meta": {VERSION: "1900-01-01", CAPABILITIES: {}}}), true).unwrap_err();
        assert_eq!(other["error"]["code"], -32022);
        assert_eq!(other["error"]["data"]["requested"], "1900-01-01");
        assert_eq!(other["error"]["data"]["supported"][0], MODERN);
        let long = vec![b'x'; MOST + 10];
        assert!(end_of(&long).starts_with("(the first 10 bytes are left out)\nxxx") && end_of(b"short") == "short");
    }
}

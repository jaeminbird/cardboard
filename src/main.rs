//! `cardboard`: boxes for coding agents.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

use cardboard::sandbox::secret::{Rules, Secrets};
use cardboard::sandbox::{self, Allow, Limits};
use cardboard::{agents, boxes, image};
use std::io::Write as _;
use std::path::Path;

/// What is said to somebody who names no command.
const SHORT: &str = "\
cardboard: boxes for coding agents, quick to put up and take apart

  cardboard run --image python:3.13 --of . -- pytest     one command in a box of its own, and nothing left
  cardboard make NAME --image ubuntu:26.04 --of DIR      a box that stays, over a folder that is not written to
  cardboard make NAME --agent claude --of DIR            the same with Claude Code in it
  cardboard in NAME -- COMMAND                           a command in it
  cardboard changed NAME, diff NAME, take NAME           what it changed, as a patch, written into the folder
  cardboard mark NAME, fork NAME NEW, back NAME N        a snapshot, a second box from it, going back to one
  cardboard list, usage, log NAME, drop NAME             the boxes, what they use, what one did, taking it apart
  cardboard machine                                      what this machine has for boxes and what it lacks

`cardboard help COMMAND` says all that a command takes, and `cardboard help` says it of every command.
";

const USAGE: &str = "\
cardboard: boxes for coding agents, quick to put up and take apart

  cardboard image pull IMAGE [--as NAME] [--signed-by KEY]
      fetch an image by its name from its registry: ubuntu:26.04, quay.io/fedora/fedora:43. It is kept under
      that name, or under its last part where the name has a host or a path in it. Needs curl and tar.
      An image that its registry hands out to you alone is fetched with what `docker login` or `podman
      login` kept for that registry, or what the variable DOCKER_AUTH_CONFIG holds
    --signed-by KEY   take the image only if it is signed by this key, and nothing of it otherwise: KEY is the
                      file `cosign.pub` of whoever signs it with `cosign sign --key`. With `make`, an image
                      that is here already has to have been fetched so
  cardboard image add NAME --from DIR|ARCHIVE|-
      take an image in: the files of a Linux, from a folder or from an archive of one, as
      `docker export` writes, or from such an archive on standard input
  cardboard image add NAME --from-box BOX [--with-home]
      an image of what a box's system holds, for other boxes to stand on: what was installed in one is then
      in all of them. The box's work is not in it, and neither is its home folder, where
      programs keep their logins, unless --with-home puts it there
  cardboard image push NAME HOST/PATH:TAG
      send an image to a registry, as one part with all that `image save` writes and what the image says of
      itself, for others to fetch by that name. What `docker login` keeps for the registry is shown to it.
      Look first at what the image holds: whoever may fetch it has all of it
  cardboard image save NAME --to FILE|-
      write an image out as an archive of a whole Linux, also one that was made of a box: `image add NAME
      --from FILE` takes it in on another machine, and `docker import FILE NAME`. A box's home folder is not
      in it, and neither is what an image says of itself, such as its variables
  cardboard image list [--json]
  cardboard image drop NAME

  cardboard make NAME [--agent AGENT [--fresh]] [--image IMAGE [--signed-by KEY]]
                      [--of DIR [--same-path] [--frozen]] [--git-author]
                      [--cache CACHE]... [--boundary landlock] [OPTIONS]
      put a box up. Its system is the image's, with what the box installs kept on top, or this machine's
      programs, read-only, without one. An image that is not here yet is fetched by its name. DIR is shown
      at /work, under what the box writes. Nothing is copied
    --same-path       DIR is shown at the path it has on this machine, in place of /work, and commands start
                      there: a path that an agent or an editor holds means the same file in the box
    --frozen          the box stands on a copy of DIR as it is now, and nothing you change in DIR afterwards
                      is seen in it. Without it, change nothing in DIR that the box has read while a command
                      runs. The copy shares what the files hold with DIR where the file system can do that,
                      and is a whole copy where it can't
    --cache CACHE     show a cache that boxes share, in the box's home folder: npm, pip, uv, cargo, go or maven,
                      or NAME:PATH for another, such as mine:.cache/mine. The box reads what is in it and
                      can't change that. What the box adds is its own, until you write `cardboard cache add`
    --boundary landlock  for a machine that forbids namespaces, such as the inside of most containers: the
                      box is held by Landlock and a filter on calls, and nothing is mounted. It runs this
                      machine's programs, works on a whole copy of DIR at the path where the box is kept,
                      and has no network and no asking yet. A mark of it is a whole copy too. `cardboard
                      machine` says whether this machine can hold such a box
    OPTIONS           any option of `cardboard in`, such as --allow HOST or --memory MB: the box is entered
                      with them by every command, so that `cardboard in NAME -- COMMAND` is all it takes
    --git-author      commits made in the box carry your name and address: the two that git has for you in
                      DIR, or anywhere without one, are given to every command in the box, and nothing else
                      of what git is set up with. Without it a box knows nothing of who you are
    --agent AGENT     a box for an agent, with the agent in it: on the image the agent needs, entered with
                      the hosts it talks to and no other, and with the agent installed, each thing fetched
                      from the hosts it comes from and no other. AGENT is `claude`, or the path of a file
                      that describes another. It says what to write to start the agent. What was installed is
                      kept as an image, and the next box for the same agent has it at once
    --fresh           install the agent anew, for a later version of it, and keep that for the next box
  cardboard cache add CACHE --from-box BOX
      put what a box added to a cache into it: packages that one box fetched are then there for every box
      that shows it and added none of its own, also with no network. They all read what this one wrote
      there, so add from a box that you trust
  cardboard cache list [--json]
  cardboard cache drop CACHE
  cardboard run [--take] [OPTIONS of make] [-- COMMAND [ARG]...]
      run one command in a box that is put up for it and taken apart after it, and end with its exit code.
      Every option of `cardboard make` says what the box is, such as --image, --of, --agent and --allow
    --take            when the command ends with 0, write what it changed of DIR into DIR, as `cardboard take`
                      does. When it ends otherwise, was stopped or went over a limit, nothing of it reaches DIR
    --git-settings    with --take, also what git may run or be set by, as with `cardboard take`
  cardboard with NAME [OPTIONS]
      say what a box is entered with by every command, or with options, set it to those. What a command
      is given besides comes on top: a list grows, and of a limit the command's own holds. A fork is
      entered with what its box is
  cardboard in NAME [OPTIONS] [-- COMMAND [ARG]...]
      run a command in the box and wait for it. It ends with the command's exit code. Without a command,
      the one the box's image names is run, or a shell. The image's variables are the command's, but for
      HOME, under the ones given here. Standard input and output are the command's alone: cardboard
      reads nothing and writes nothing there, and says what it has to say on standard error
    --as-root         the command is root in the box: it may install packages and change the box's system,
                      and what it changes is the box's own. Needs a box with an image
    --network         a way out to the network. Without it there is none
    --allow HOST      a way out to this host alone: HOST, HOST:PORT or *.HOST. May be given more than once
    --secret NAME@HOST  a value the command is to use and never to hold: this shell's variable NAME, for this
                      host. In the box NAME holds a stand-in, which is changed for the value on the way to
                      the host and nowhere else
    --request 'METHODS HOST/PATH'  the requests it may make to a host, in place of everything on it:
                      'GET api.example.com/v1/*'. Any other request to that host is answered with 403
    --memory MB       what it may hold before it is stopped. 1024 unless given
    --processes N     how many processes it may have. 256 unless given
    --cpus N          how many processors' worth of time it may use, such as 2 or 0.5
    --disk MB         what the box may hold on disk: its work, its home folder, /tmp, what was installed in
                      it since its last mark, and what started commands say
    --seconds N       how long the command may take. It is told to end then and has ten seconds to, and
                      cardboard ends with 124 whatever the command ended with
    --env KEY=VALUE   a variable for the command. It sees no other of this shell's
    --tool DIR        a folder of this machine, shown at the same path and read-only, with its bin on the PATH
    --ask             a command in the box may ask for what it was not given, and waits for your answer:
                      in the box, `cardboard ask host HOST[:PORT] --why WORDS`, `cardboard ask request
                      'METHODS HOST/PATH'` for that request and no other to the host, and `cardboard ask
                      memory MB`, `processes N`, `disk MB` or `cpus N` for a higher limit. A yes holds for
                      as long as the command runs. No answer is a no. A host that a program tried and was
                      refused is asked for by that alone, and nobody waits. Not together with --network
    --offer NAME@HOST   a value as with --secret, which is put in only once a command in the box has asked
                      for its use, with `cardboard ask value NAME`, and you said yes. Needs --ask
    --answer ANSWER   your answer beforehand, so that nobody is asked: `yes host HOST` or `no host HOST`,
                      with a host as --allow takes one or * for every name, for one that is asked for or
                      tried. A yes is for ports 80 and 443 unless it names a port, or `:*` for all; a no
                      is for every port unless it names one; and an address is given only by a yes that
                      names it. `yes memory MB`, and so for processes, disk and cpus, for up to so much;
                      `yes request METHODS HOST/PATH` for that request and any that is part of it;
                      `no memory`, `no host`, `no request`, `no value` for all of a kind; and `no` for
                      all the rest. The first that names what is asked for holds, a command's own before
                      the box's. What none names is asked of you. Needs --ask
    While a command runs in the box, another `in` joins it: the same files, network and limits, and no
    option of its own but --env and --seconds. It ends when the first command does
  cardboard start NAME [--called WORD] [OPTIONS] [-- COMMAND [ARG]...]
      run a command in the box and do not wait for it: a server, a long build, or `sleep infinity` to keep
      a box standing for the commands that join it. The options are those of `in`. It reads nothing, what
      it says is kept, and it goes on when this terminal is closed. What could not be started, or was
      over at once, is said here with its exit code. With --called it has a name of its own and joins what
      the box runs already: a database, a server and an agent in one box. The box ends when the command that
      was started first ends
  cardboard said NAME [WORD] [--last N] [--follow]
      what the command that was started has said so far, or the last N lines of it. With --follow, also
      what it says from then on, as it says it, until the box's command is over, or with WORD that one
  cardboard stop NAME [WORD]
      end the command the box is running, however it was started, and all beside it: it is told to end and
      has ten seconds. With the WORD that a command was started under, that one alone
  cardboard mark NAME [WORDS]...
      seal what the box wrote since its last mark, as a layer that is never written to again. A rename:
      nothing is copied. Prints NAME@N
  cardboard fork NAME NEW
      a second box over the same layers as the first, with a top of its own. What the first wrote since its
      last mark is sealed first. Nothing is copied
  cardboard race NAME --ways N [--check LINE] [--all] [OPTIONS of in] -- COMMAND [ARG]...
      try a command several ways at once: the box is forked as NAME-1 to NAME-N, the command runs in each,
      and the first that passes is kept as a box. The others are told to end and are taken apart. Nothing
      reaches your folder: `cardboard take NAME-2` does that. In the box CARDBOARD_WAY is the way's number,
      `cardboard said NAME-2` is what one has said so far, and each has limits of its own, such as --memory.
      NAME stays as it was, but for a mark of what it holds. When none passes, all are kept to look at
    --ways N          how many, 64 at most
    --check LINE      what tells whether a way passed, once its command ended with 0: a line for a shell in
                      its box, such as 'npm test', that ends with 0 too. It runs on the files that the command
                      left, tests that it changed among them, but not /tmp, which is emptied for each
                      command. Without it the command's own end says it
    --all             let every way go on to its end and keep all of them, to compare
  cardboard back NAME N
      the box holds what it held at mark N again, or what it stood on at first for 0. What it wrote since
      its last mark is sealed first, so nothing is lost
  cardboard forget NAME N
      give up every mark but N and those that came from it, and delete what only they held. What led up to
      N is laid together as one layer first, so the box holds what it held, and still goes back to N
  cardboard history NAME [--json]
      the marks of a box. * is the one its top lies over, | those under that one
  cardboard changed NAME [FROM [TO]] [--json]
      the files the box added, changed and deleted, by the paths the box knows: from mark FROM to mark TO,
      without TO to what the box holds now, and without both since it was put up. An empty folder that
      it made in its work, and a folder that it removed there, is named with a / at its end
  cardboard diff NAME [FROM [TO]]
      the same for the box's work, as a patch: in your folder, `cardboard diff NAME | git apply -p1`
      or `| patch -p1` brings the work out of the box. What a patch does not carry is said on standard
      error: files that are not text, and folders that hold nothing. Needs diff
  cardboard take NAME [FROM [TO]] [--to DIR] [--git-settings]
      write the box's work into your folder: what `changed` lists of the work is written or deleted
      there, also what a patch does not carry. With --to, into DIR in place of the box's folder.
      Nothing is written through a link, and what the box's system gained is not taken. What git may run
      or be set by, such as hooks and .git/config, is left out and said, and nothing is written where the
      repository would be in pieces without the rest, as in a rebase. --git-settings takes all of it, and
      still deletes no commits and no worktree
  cardboard port NAME PORT [--at PORT] [--stay]
      reach a port of the box from this machine: listens at 127.0.0.1, on a free port or the one named with
      --at, and passes every connection on to that port in the box, for as long as the box's command runs.
      With --stay it says where it listens and is over, and the port stays until the box's command ends
  cardboard asked NAME [--json] [--wait SECONDS | --follow]
      what the command in the box asks for now and waits to be answered, each with its number, and the
      hosts its programs tried and were refused. With --wait
      it comes back as soon as something is asked, or after so many seconds, or when the box's command is
      over. With --follow it goes on with each asking as it comes, until the box's command is over: a
      program that started a box is told of an asking without looking again and again
  cardboard answer NAME N yes|always|no
      answer the asking that has this number. A yes holds for as long as the command runs. With always,
      the box is entered with what was asked for by every command from now on, as `cardboard with` says
  cardboard log NAME|--file FILE [--json] [--follow | --check [SUM]]
      what the box did, the oldest first: that it was put up, each command with how it ended, what it
      used, the hosts it asked for and the values that were put in, each mark with what it sealed, each
      fork and each going back. Times are UTC. It is kept outside the box, and no command runs that
      could not be written into it. With --json, the lines as they are kept, each one JSON object. With
      --follow it goes on with each line as it is written, until the box is dropped.
      Each line has the checksum of what came before: --check holds them against each other and prints the
      last one's, which stands for all. Keep that elsewhere, and --check SUM says later whether everything
      up to it is as it was. --file reads a record that `cardboard drop --records` kept
  cardboard list [--json]
  cardboard usage [NAME...] [--json]
      what each box that runs a command uses now: memory and processes, each beside what it may have, the
      processor time since its command began, and what it holds on disk that no mark has sealed
  cardboard disk [--json]
      what each box, image and cache takes on disk: what goes with it when it is dropped, and what others
      are made of too, such as the marks that a box and its forks have in common
  cardboard drop NAME... [--records DIR]
      take boxes apart: what they wrote is deleted, and what they stood on is not touched. With --records,
      the record of each is kept in that folder, as NAME.jsonl
  cardboard machine [--json]
      what this machine has for boxes, and what to do about what is missing
  cardboard mcp
      serve these commands as tools to a program that speaks the Model Context Protocol, over standard
      input and output, until its input ends: an editor or a harness starts it as it starts any such server

With --json, what a command lists is written for a program to read: one JSON object in a line, with what has
nothing in it left out. `log` and `asked` take it too. --help prints this, `cardboard help COMMAND` what is said
of one command, and --version the version.

exit codes: the command's own from `in` and `run`, 124 when it went over its --seconds, and 125 from
            `run --take` when it ended with 0 and nothing was written all the same; 0 done;
            1 from `race` when no way passed, or when it was stopped, and in its lines 125 for a way that
            ended with 0 since somebody stopped it, or that went over a limit;
            3 this machine lacks something a box needs;
            4 the words were not understood or the thing is not there
";

/// What the usage text says of one command: each place where it stands at the beginning of a line, with all that is
/// said below.
fn usage_of(verb: &str) -> Option<String> {
    let begins = |line: &str| line.strip_prefix("  cardboard ").map(|rest| rest.split(' ').next() == Some(verb));
    let (mut said, mut within) = (String::new(), false);
    for line in USAGE.lines() {
        within = match begins(line) {
            Some(its) => its,
            None => within && !line.is_empty(),
        };
        if within {
            said.push_str(line);
            said.push('\n');
        }
    }
    (!said.is_empty()).then_some(said)
}

/// `cardboard port NAME PORT --stay`: the same command without `--stay`, in a session of its own.
fn staying(name: &str, inside: u16, outside: u16) -> Result<i32, String> {
    use std::io::{BufRead, Read};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let me = cardboard::sandbox::this_program()?;
    let mut c = Command::new(me);
    c.args(["port", name, &inside.to_string()]);
    if outside != 0 {
        c.args(["--at", &outside.to_string()]);
    }
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // SAFETY: one call that is allowed between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut passing = c.spawn().map_err(|e| format!("starting it: {e}"))?;
    let (out, mut err) = (passing.stdout.take().ok_or("no output")?, passing.stderr.take().ok_or("no output")?);
    let mut line = String::new();
    let _ = std::io::BufReader::new(out).read_line(&mut line);
    if line.trim().is_empty() {
        let mut why = String::new();
        let _ = err.read_to_string(&mut why);
        eprint!("{why}");
        return Ok(passing.wait().ok().and_then(|ended| ended.code()).unwrap_or(4));
    }
    say(line.trim_end());
    Ok(0)
}

/// A line to standard output, for a caller that may have closed it.
fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

/// The same, and whether it was taken.
fn says(line: &str) -> bool {
    let mut out = std::io::stdout();
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// Whether somebody may still read what goes to standard output: a pipe or a socket whose other end is closed says so.
fn heard() -> bool {
    let mut out = [libc::pollfd { fd: 1, events: 0, revents: 0 }];
    // SAFETY: the one entry is this function's own.
    unsafe { libc::poll(out.as_mut_ptr(), 1, 0) };
    out[0].revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP) == 0
}

/// One line for a program that reads what this one lists: an object as JSON, without what has nothing in it.
fn told(line: serde_json::Value) -> String {
    cardboard::record::line(line)
}

/// The words without `--json`, and whether it was among them: a list is then written for a program to read, one
/// object in a line.
fn for_a_program(words: &[String]) -> (Vec<String>, bool) {
    let rest: Vec<String> = words.iter().filter(|word| *word != "--json").cloned().collect();
    let asked = rest.len() != words.len();
    (rest, asked)
}

/// The value that follows an option.
fn value<'a>(words: &mut impl Iterator<Item = &'a String>, option: &str) -> Result<&'a String, String> {
    words.next().ok_or(format!("{option} needs a value"))
}

fn images(words: &[String]) -> Result<i32, String> {
    match words {
        [verb, name, flag, from] if verb == "add" && flag == "--from" => {
            image::add(name, from)?;
            say(&format!("image: {name}"));
        }
        [verb, name, flag, of, rest @ ..]
            if verb == "add" && flag == "--from-box" && (rest.is_empty() || rest == ["--with-home"]) =>
        {
            let left_out = boxes::as_image(of, image::claimed(name)?, !rest.is_empty(), None)?;
            say(&format!("image: {name}"));
            if left_out {
                eprintln!("what {of} holds in its home folder is not in the image; --with-home puts it there");
            }
        }
        [verb, name, flag, to] if verb == "save" && flag == "--to" => {
            image::save(name, to)?;
            if !image::home(name)?.is_empty() {
                eprintln!("what {name} has of a box's home folder is not in the archive");
            }
            if to != "-" && Path::new(to).is_file() {
                say(&format!("saved: {name}, to {to}"));
            }
        }
        [verb, image, rest @ ..]
            if verb == "pull"
                && rest.chunks(2).all(|two| two.len() == 2 && ["--as", "--signed-by"].contains(&two[0].as_str()))
                && rest.len() <= 4
                && (rest.len() < 4 || rest[0] != rest[2]) =>
        {
            let given = |option: &str| rest.chunks(2).find(|two| two[0] == option).map(|two| &two[1]);
            let key = given("--signed-by").map(|file| cardboard::signed::Key::read(file)).transpose()?;
            let reference = cardboard::fetch::Reference::read(image)?;
            let fits = cardboard::store::named("an image", image).is_ok();
            let name = given("--as").cloned().unwrap_or(if fits { image.clone() } else { reference.short() });
            image::pull(&name, &reference, image, key.as_ref())?;
            say(&format!("image: {name}"));
        }
        [verb, name, to] if verb == "push" => {
            let reference = cardboard::fetch::Reference::read(to)?;
            if !to.split_once('/').is_some_and(|(host, _)| host.contains(['.', ':']) || host == "localhost") {
                return Err(format!("`{to}` names no registry: write its host first, as ghcr.io/me/tools:1"));
            }
            let sum = image::push(name, &reference)?;
            say(&format!("pushed: {to}@{sum}"));
        }
        [verb, rest @ ..] if verb == "list" && (rest.is_empty() || rest == ["--json"]) => {
            for i in image::all()? {
                say(&match rest.is_empty() {
                    true => {
                        let over = i.over.map_or(String::new(), |over| format!(", over {over}"));
                        let signed = i.signed_by.map_or(String::new(), |key| format!(", signed by the key {key}"));
                        format!("{}  {}  from {}{over}{signed}", i.name, i.made, i.from)
                    }
                    false => told(serde_json::json!({"name": i.name, "made": i.made, "from": i.from,
                        "checksum": i.checksum, "signed_by": i.signed_by, "over": i.over, "home": i.home.then_some(true)})),
                });
            }
        }
        [verb, name] if verb == "drop" => image::drop(name)?,
        _ => {
            let how = "cardboard image pull IMAGE [--as NAME] [--signed-by KEY], image add NAME --from DIR|ARCHIVE|-, image add NAME --from-box BOX [--with-home], image save NAME --to FILE|-, image push NAME HOST/PATH:TAG, image list [--json], or image drop NAME";
            return Err(how.into());
        }
    }
    Ok(0)
}

/// `cardboard cache`: what boxes share of what they fetched.
fn caches(words: &[String]) -> Result<i32, String> {
    match words {
        [verb, cache, flag, name] if verb == "add" && flag == "--from-box" => match boxes::add_to_cache(cache, name)? {
            true => say(&format!("cache: {cache}, with what {name} added")),
            false => eprintln!("{name} has added nothing to the cache {cache}"),
        },
        [verb, rest @ ..] if verb == "list" && (rest.is_empty() || rest == ["--json"]) => {
            for cache in boxes::caches()? {
                let mb = (boxes::cache_takes(&cache)? as f64 / 104_857.6).round() / 10.0;
                say(&match rest.is_empty() {
                    true => format!("{}  {}  {mb:.1} MB", cache.name, cache.when),
                    false => told(serde_json::json!({"name": cache.name, "when": cache.when, "mb": mb})),
                });
            }
        }
        [verb, cache] if verb == "drop" => boxes::drop_cache(cache)?,
        _ => {
            return Err("cardboard cache add CACHE --from-box BOX, cache list [--json], or cache drop CACHE".into());
        }
    }
    Ok(0)
}

/// `cardboard make NAME`: a box that stays.
fn make(words: &[String]) -> Result<i32, String> {
    let PutUp { name, then, .. } = put_up(words, None)?;
    say(&format!("made: {name}"));
    if !then.is_empty() {
        eprintln!("{}", then.replace("{name}", &name));
    }
    Ok(0)
}

/// `cardboard run`: one command in a box that is put up for it and taken apart after it.
fn once(words: &[String]) -> Result<i32, String> {
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    if dashes < words.len() && command.is_empty() {
        return Err(format!("no command after `--`: {HOW_RUN}"));
    }
    let alone = before.windows(2).any(|two| two[0] == "--boundary" && two[1] == boxes::LANDLOCK);
    match alone {
        true => _ = sandbox::Cgroups::or_none(Path::new(""))?,
        false => _ = sandbox::Cgroups::for_a_box(Path::new(""))?,
    }
    boxes::clear_passing();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let PutUp { name, take, git_settings, .. } = put_up(before, Some(format!("run-{now}-{}", std::process::id())))?;
    let mut entering = vec![name.clone()];
    if !command.is_empty() {
        entering.push("--".to_string());
        entering.extend_from_slice(command);
    }
    let ended = enter(&entering, !take);
    let apart = |name: &String| {
        if let Err(why) = boxes::drop(std::slice::from_ref(name), None) {
            eprintln!("{name} is still there: {why}. `cardboard drop {name}` takes it apart");
        }
    };
    let why_not = match &ended {
        _ if !take => None,
        Err(_) => None,
        Ok(boxes::Ended { code, .. }) if *code != 0 => Some(format!("the command ended with {code}")),
        Ok(_) if sandbox::stopped() => Some("the command was stopped".to_string()),
        Ok(boxes::Ended { over: true, .. }) => Some("the command went over a limit".to_string()),
        Ok(_) => {
            let kept = &name.replacen("run-", "kept-", 1);
            let renamed = boxes::rename(&name, kept).map_err(|why| {
                format!("what the command changed was not written: {why}. It is in the box {name} until the next `cardboard run`: `cardboard fork {name} NEW` keeps it")
            });
            let taken = renamed.and_then(|()| {
                taken_out(kept, 0, None, None, git_settings).map_err(|why| {
                    format!("{why}. What the command changed is kept in the box {kept}: `cardboard take {kept}`")
                })
            });
            let (into, written, deleted) = match taken {
                Ok(taken) => taken,
                Err(why) => {
                    wrong(&why);
                    return Ok(NOT_TAKEN);
                }
            };
            let files = cardboard::count::of(written, "file");
            eprintln!("written into {}: {files}, and {deleted} deleted", into.display());
            apart(kept);
            return Ok(0);
        }
    };
    apart(&name);
    match (why_not, ended) {
        (Some(why), Ok(ended)) => {
            eprintln!("nothing was written into the folder: {why}");
            Ok(if ended.code == 0 { NOT_TAKEN } else { ended.code })
        }
        (_, ended) => ended.map(|ended| ended.code),
    }
}

/// What `cardboard run --take` ends with when the command ended with 0 and nothing of it was written all the same.
const NOT_TAKEN: i32 = 125;

/// A box that was put up.
struct PutUp {
    name: String,
    /// What the agent in it is started with, where there is one.
    then: String,
    /// What is done in it is to be taken out of it once it is done.
    take: bool,
    /// Also what git runs or is set by.
    git_settings: bool,
}

const HOW_RUN: &str = "cardboard run [--take] [OPTIONS of make] [-- COMMAND [ARG]...]";

/// Puts a box up as the words say: under the name among them, or for one command, under the name it is given.
fn put_up(words: &[String], once: Option<String>) -> Result<PutUp, String> {
    let how = "cardboard make NAME [--agent AGENT [--fresh]] [--image IMAGE [--signed-by KEY]] [--of DIR [--same-path] [--frozen]] [--cache CACHE]... [--boundary landlock] [OPTIONS of in]";
    let how = if once.is_some() { HOW_RUN } else { how };
    let (mut name, mut image, mut of, mut same_path, mut frozen, mut boundary) = (None, None, None, false, false, None);
    let (mut take, mut git_settings, mut signed_by) = (false, false, None);
    let (mut agent, mut git_author, mut fresh) = (None, false, false);
    let (mut with, mut caches): (Vec<String>, Vec<boxes::Shows>) = (vec![], vec![]);
    let mut words = words.iter();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--cache" => caches.push(boxes::Shows::read(value(&mut words, w)?)?),
            option if WITH_A_VALUE.contains(&option) => with.extend([w.clone(), value(&mut words, w)?.clone()]),
            option if WITHOUT.contains(&option) => with.push(w.clone()),
            "--image" => image = Some(value(&mut words, w)?),
            "--signed-by" => signed_by = Some(cardboard::signed::Key::read(value(&mut words, w)?)?),
            "--of" => of = Some(value(&mut words, w)?),
            "--same-path" => same_path = true,
            "--frozen" => frozen = true,
            "--boundary" => boundary = Some(value(&mut words, w)?),
            "--agent" => agent = Some(agents::read(value(&mut words, w)?)?),
            "--git-author" => git_author = true,
            "--fresh" => fresh = true,
            "--take" if once.is_some() => take = true,
            "--git-settings" if once.is_some() => git_settings = true,
            _ if !w.starts_with('-') && once.is_some() => return Err(format!("put `--` before the command: {how}")),
            _ if !w.starts_with('-') && name.is_none() => name = Some(w),
            _ => return Err(format!("don't know `{w}`: {how}")),
        }
    }
    if let (None, Some(name)) = (&once, name) {
        boxes::stays(name)?;
    }
    let name = &once.or(name.cloned()).ok_or(format!("name the box: {how}"))?;
    if take && of.is_none() {
        return Err("--take writes what the command changed into the folder it worked on: name that with --of".into());
    }
    if git_settings && !take {
        return Err("--git-settings says what --take brings: write both, or neither".into());
    }
    if signed_by.is_some() && (image.is_none() || agent.is_some()) {
        return Err("--signed-by is the key of the image that is named with --image. For a box with an agent in it, fetch \
             that image first: `cardboard image pull IMAGE --signed-by KEY`"
            .into());
    }
    let folder = of.map(|dir| Path::new(dir.as_str()));
    if git_author {
        with.extend(author(folder)?);
    }
    let (flags, boundary) = ((same_path, frozen), boundary.map(String::as_str));
    let Some(agent) = agent else {
        if fresh {
            return Err("--fresh installs an agent anew: name it with --agent".into());
        }
        let with = kept(&with, how)?;
        let on = image.map(|image| boxes::On { image, signed_by: signed_by.as_ref() });
        boxes::make(name, on, folder, flags, boundary, (&with, &caches))?;
        return Ok(PutUp { name: name.clone(), then: String::new(), take, git_settings });
    };
    let with = kept(&[agent.with.clone(), with].concat(), how)?;
    let mut lots = vec![];
    for lot in agent.lots.iter().filter(|lot| !lot.steps.is_empty()) {
        let steps = lot.steps.iter().map(|step| {
            let mut words: Vec<String> = step.from.iter().flat_map(|host| ["--allow".to_string(), host.clone()]).collect();
            words.extend(step.as_root.then(|| "--as-root".to_string()));
            let mut read = Entered::default();
            entered(&mut read, &words).and_then(|()| room(read)).map(|room| (step, room))
        });
        let steps = steps.collect::<Result<Vec<_>, String>>().map_err(|why| format!("--agent {}: {why}", lot.called))?;
        lots.push((lot, steps));
    }
    let base = image.map_or(agent.image.as_str(), String::as_str);
    boxes::askable(name, Some(base), folder, flags, boundary, (&with, &caches))?;
    if image.is_none() && image::of_somebody(base) {
        return Err(format!(
            "--agent: it names your image {base}, which has the home folder of a box in it. A file does not say that: \
             name the image yourself, with --image {base}"
        ));
    }
    let (mut on, mut standing, mut installed) = (base.to_string(), vec![], vec![]);
    for (lot, steps) in &lots {
        let how = serde_json::json!({"image": on, "steps": lot.steps}).to_string();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let agent = image::Installed { called: lot.called.clone(), how, when: now.as_millis() as u64 };
        let (image, held) = with_agent(name, &on, &agent, steps, fresh)?;
        on = image;
        standing.push(held);
        installed.push(agent);
    }
    boxes::make(name, Some(boxes::On { image: &on, signed_by: None }), folder, flags, boundary, (&with, &caches))?;
    drop(standing);
    for agent in installed.iter().rev() {
        image::supersedes(agent)?;
    }
    Ok(PutUp { name: name.clone(), then: agent.then, take, git_settings })
}

/// The image an agent is installed in, held so that it stays: the one that is here from the last time it was
/// installed in the same way, or one that is made now, of a box that is put up for that and taken apart.
fn with_agent(
    name: &String,
    base: &str,
    agent: &image::Installed,
    steps: &[(&agents::Step, boxes::Room)],
    fresh: bool,
) -> Result<(String, std::fs::File), String> {
    let standing = image::standing()?;
    if let Some(here) = image::installed(&agent.how)?.filter(|_| !fresh) {
        let (called, when, image) = (&agent.called, here.made, here.name);
        eprintln!("{name}: {called} as it was installed on {when} (the image {image}); --fresh installs it anew");
        return Ok((image, standing));
    }
    drop(standing);
    _ = sandbox::Cgroups::for_a_box(Path::new(""))?;
    boxes::clear_passing();
    let installing = &format!("installing-{}-{}", agent.when, std::process::id());
    boxes::make(installing, Some(boxes::On { image: base, signed_by: None }), None, (false, false), None, (&[], &[]))?;
    let install = || -> Result<(String, std::fs::File), String> {
        for (step, room) in steps {
            eprintln!("{name}: {}", step.what);
            let ended = aside(|| boxes::run(installing, room, &step.run)).map(|ended| ended.code);
            if ended != Ok(0) {
                let why = ended.map_or_else(|why| why, |code| format!("it ended with {code}"));
                return Err(format!("{} could not be put into {name}, so no box was made: {why}", step.what));
            }
        }
        let claimed = image::claimed_for_agent(&agent.called)?;
        let (image, standing) = (claimed.name.clone(), image::standing()?);
        boxes::as_image(installing, claimed, true, Some(agent.clone()))?;
        Ok((image, standing))
    };
    let installed = install();
    if let Err(why) = boxes::drop(std::slice::from_ref(installing), None) {
        eprintln!("{name}: the box it was installed in is still there: {why}. `cardboard drop {installing}`");
    }
    installed
}

/// Writes the work of a box into its folder, or into `to`: which that was, and how many files were written and deleted.
fn taken_out(
    name: &str,
    from: u32,
    till: Option<u32>,
    to: Option<&Path>,
    git_settings: bool,
) -> Result<(std::path::PathBuf, usize, usize), String> {
    boxes::changes(name, from, till, Some("take its work out"), |changes| {
        let into = to.map(Path::to_path_buf).or(changes.of.clone()).ok_or(format!(
            "{name} works on no folder of yours, so say where its work is to go: cardboard take NAME [FROM [TO]] [--to DIR]"
        ))?;
        if !into.is_dir() {
            return Err(format!("{} is no folder; make it first, and the box's work is written into it", into.display()));
        }
        let sorted = || -> Result<_, String> {
            let going = changes.as_they_go(&into)?;
            let (mut left, mut kept, mut work) = (vec![], vec![], vec![]);
            for (change, of) in cardboard::changed::of_git(going.as_ref().unwrap_or(&changes.work), &changes.goes(&into)) {
                match of {
                    cardboard::changed::OfGit::Torn(why) if !git_settings => {
                        let path = cardboard::record::as_typed(&[change.path.display().to_string()]);
                        return Err(format!(
                            "nothing was written, since your repository would lose something or be left in pieces: {path} \
                             {why}. Finish or undo that in the box, or bring the work over without its commits: `cardboard \
                             diff {name}` writes it as a patch. `cardboard take {name} --git-settings` takes all of it as \
                             it is, so look at it first"
                        ));
                    }
                    cardboard::changed::OfGit::Kept => kept.push(change.path.clone()),
                    cardboard::changed::OfGit::Left if !git_settings => left.push(change.path.clone()),
                    _ => work.push(change.clone()),
                }
            }
            Ok((left, kept, work))
        };
        let (left, kept, work) = sorted()?;
        let still = || {
            let (left_now, kept_now, work_now) = sorted()?;
            let paths =
                |work: &[cardboard::changed::Change]| -> Vec<_> { work.iter().map(|one| one.path.clone()).collect() };
            match left_now == left && kept_now == kept && paths(&work_now) == paths(&work) {
                true => Ok(()),
                false => Err("nothing was written, since the folder was changed meanwhile: take again".to_string()),
            }
        };
        let (written, deleted) = cardboard::changed::take(&work, &into, &still)?;
        let told = left.iter().filter(|path| path.extension().is_none_or(|kind| kind != "sample"));
        let told: std::collections::BTreeSet<_> = told.map(|path| cardboard::changed::left_as(path, &into)).collect();
        if !told.is_empty() {
            let shown: Vec<String> =
                told.iter().take(5).map(|path| cardboard::record::as_typed(&[path.display().to_string()])).collect();
            let more = if told.len() > 5 { format!(" and {} more", told.len() - 5) } else { String::new() };
            eprintln!(
                "left out, since git may run it or be set by it: {}{more}. With --git-settings it would be taken too",
                shown.join(", ")
            );
        }
        for change in &work {
            let is = change.after.as_ref().and_then(|after| after.symlink_metadata().ok());
            if is.is_some_and(|is| !is.is_file() && !is.is_dir() && !is.file_type().is_symlink()) {
                let path = cardboard::record::safe(&change.path.display().to_string());
                eprintln!("{path} is neither a file nor a link, and was not taken");
            }
        }
        changes.taken(&into, &work, &left.into_iter().chain(kept).collect())?;
        Ok((into, written, deleted))
    })
}

/// Who git takes you for, as variables for every command in a box: the name and the address that a commit made in
/// `folder`, or anywhere when there is none, would carry.
fn author(folder: Option<&Path>) -> Result<Vec<String>, String> {
    let asked = |key: &str| -> Result<String, String> {
        let mut git = std::process::Command::new("git");
        if let Some(folder) = folder {
            git.arg("-C").arg(folder);
        }
        let said = git.args(["config", "--get", key]).output().map_err(|e| format!("--git-author: git: {e}"))?;
        let value = String::from_utf8_lossy(&said.stdout).trim().to_string();
        match value.is_empty() {
            false => Ok(value),
            true => Err(format!(
                "--git-author: git has no {key} for you here; `git config --global {key} ...` gives it one, or leave \
                 out --git-author"
            )),
        }
    };
    let (name, email) = (asked("user.name")?, asked("user.email")?);
    let variables = [
        ("GIT_AUTHOR_NAME", &name),
        ("GIT_AUTHOR_EMAIL", &email),
        ("GIT_COMMITTER_NAME", &name),
        ("GIT_COMMITTER_EMAIL", &email),
    ];
    Ok(variables.iter().flat_map(|(variable, value)| ["--env".to_string(), format!("{variable}={value}")]).collect())
}

/// Runs something with what it writes to standard output sent to standard error.
fn aside<T>(run: impl FnOnce() -> T) -> T {
    // SAFETY: standard output is put aside, standard error is put in its place, and afterwards it is put back.
    unsafe {
        let kept = libc::dup(1);
        libc::dup2(2, 1);
        let ended = run();
        libc::dup2(kept, 1);
        libc::close(kept);
        ended
    }
}

const HOW_IN: &str = "cardboard in NAME [OPTIONS] [-- COMMAND [ARG]...]";

/// The options of `cardboard in` that take a value, and those that take none.
const WITH_A_VALUE: [&str; 12] = [
    "--seconds",
    "--secret",
    "--offer",
    "--request",
    "--disk",
    "--cpus",
    "--tool",
    "--allow",
    "--memory",
    "--processes",
    "--env",
    "--answer",
];
const WITHOUT: [&str; 3] = ["--as-root", "--ask", "--network"];

/// What the words before a command say of how a box is entered, as far as they were read.
#[derive(Default)]
struct Entered {
    name: Option<String>,
    room: boxes::Room,
    allow: Vec<String>,
    secrets: Vec<String>,
    requests: Vec<String>,
    offers: Vec<String>,
    answers: Vec<String>,
}

/// Reads words into what was read so far: a list grows, and of a limit that is given twice the later one holds.
fn entered(read: &mut Entered, words: &[String]) -> Result<(), String> {
    let (how, room) = (HOW_IN, &mut read.room);
    let mut before = words.iter();
    while let Some(w) = before.next() {
        let whole =
            |v: &String| v.parse::<u64>().ok().filter(|n| *n > 0).ok_or(format!("{w} {v}: give a whole number above 0"));
        if w.starts_with("--") && w != "--env" && w != "--seconds" {
            room.shaping.push(w.clone());
        }
        match w.as_str() {
            "--secret" => read.secrets.push(value(&mut before, w)?.clone()),
            "--offer" => read.offers.push(value(&mut before, w)?.clone()),
            "--answer" => read.answers.push(value(&mut before, w)?.clone()),
            "--request" => read.requests.push(value(&mut before, w)?.clone()),
            "--seconds" => room.seconds = Some(whole(value(&mut before, w)?)?),
            "--disk" => room.disk_mb = Some(whole(value(&mut before, w)?)?),
            "--cpus" => {
                let v = value(&mut before, w)?;
                let given = v.parse::<f64>().ok().filter(|n| *n > 0.0);
                room.cpus = Some(given.ok_or(format!("--cpus {v}: give a number above 0"))?);
            }
            "--tool" => {
                let v = value(&mut before, w)?;
                room.tools.push(std::fs::canonicalize(v).map_err(|e| format!("--tool {v}: {e}"))?);
            }
            "--as-root" => room.as_root = true,
            "--ask" => room.ask = true,
            "--network" => room.network = true,
            "--allow" => read.allow.push(value(&mut before, w)?.clone()),
            "--memory" => room.limits = Limits { memory_mb: whole(value(&mut before, w)?)?, ..room.limits },
            "--processes" => room.limits = Limits { processes: whole(value(&mut before, w)?)?, ..room.limits },
            "--env" => {
                let v = value(&mut before, w)?;
                let (key, value) =
                    v.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or(format!("--env {v}: write it as KEY=VALUE"))?;
                room.env.push((key.to_string(), value.to_string()));
            }
            _ if !w.starts_with('-') && read.name.is_none() => read.name = Some(w.clone()),
            _ if !w.starts_with('-') => return Err(format!("put `--` before the command: {how}")),
            _ => return Err(format!("don't know `{w}`: {how}")),
        }
    }
    Ok(())
}

/// What all that was read comes to: the hosts as a list, and the values and the rules read from where they are.
fn room(read: Entered) -> Result<boxes::Room, String> {
    let Entered { mut room, allow, secrets, requests, offers, answers, .. } = read;
    if room.network && !allow.is_empty() {
        return Err("the network is open to every host, or to the hosts that are named: give one of the two".into());
    }
    if !allow.is_empty() {
        room.allow = Some(Allow::read(&allow)?);
    }
    if !offers.is_empty() && !room.ask {
        return Err(
            "a value that is offered is given when a command in the box asks for it: enter the box with --ask as well"
                .into(),
        );
    }
    room.answers = cardboard::asking::Answers::read(&answers)?;
    if !room.answers.is_empty() && !room.ask {
        return Err("an answer is given to a command that asks, or tries a host: enter the box with --ask as well".into());
    }
    let here = |variable: &str| std::env::var(variable).ok();
    room.secrets = Secrets::read(&secrets, here)?.and(Secrets::offered(&offers, here)?)?;
    room.requests = Rules::read(&requests)?;
    Ok(room)
}

fn enter(words: &[String], passing: bool) -> Result<boxes::Ended, String> {
    let how = HOW_IN;
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    if dashes < words.len() && command.is_empty() {
        return Err(format!("no command after `--`: {how}"));
    }
    let mut given = Entered::default();
    entered(&mut given, before)?;
    let name = given.name.ok_or(format!("name the box: {how}"))?;
    let room = boxes::Room { fits: Some(fits), passing, ..with_its_own(&name, before)? };
    boxes::run(&name, &room, command)
}

/// What a command in a box is given: what the box is entered with, and these words on top of it.
fn with_its_own(name: &str, words: &[String]) -> Result<boxes::Room, String> {
    let mut all = Entered::default();
    entered(&mut all, &boxes::enters(name)?)?;
    all.room.shaping.clear();
    let of_the_box = all.answers.len();
    entered(&mut all, words)?;
    all.answers.rotate_left(of_the_box);
    room(all)
}

/// Whether a box can be entered with these options and nothing besides: what an answer gives a box for good is held
/// against this before it is kept.
fn fits(enters: &[String]) -> Result<(), String> {
    let mut read = Entered::default();
    entered(&mut read, enters)?;
    boxes::way_out(&room(read)?).map(|_| ())
}

/// `cardboard with NAME [OPTIONS]`: says what a box is entered with, or sets it.
fn with(words: &[String]) -> Result<i32, String> {
    let how = "cardboard with NAME [OPTIONS]";
    let (name, options) =
        words.split_first().filter(|(name, _)| !name.starts_with('-')).ok_or(format!("name the box: {how}"))?;
    if options.is_empty() {
        match boxes::enters(name)?.as_slice() {
            [] => say(&format!("{name} is entered with nothing but what each command is given")),
            kept => say(&format!("{name} is entered with: {}", cardboard::record::as_typed(kept))),
        }
        return Ok(0);
    }
    boxes::enter_with(name, &kept(options, how)?)?;
    say(&format!("{name} is entered with: {}", cardboard::record::as_typed(&boxes::enters(name)?)));
    Ok(0)
}

/// `cardboard race NAME`: one command tried several ways at once, each in a fork of the box.
fn race(words: &[String]) -> Result<i32, String> {
    let how = "cardboard race NAME --ways N [--check LINE] [--all] [OPTIONS of in] -- COMMAND [ARG]...";
    let dashes = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let (before, command) = (&words[..dashes], words.get(dashes + 1..).unwrap_or_default());
    let (name, before) =
        before.split_first().filter(|(name, _)| !name.starts_with('-')).ok_or(format!("name the box: {how}"))?;
    if command.is_empty() {
        return Err(format!("write what each way runs after `--`: {how}"));
    }
    let (mut ways, mut check, mut all, mut options) = (None, None, false, vec![]);
    let mut before = before.iter();
    while let Some(w) = before.next() {
        match w.as_str() {
            "--ways" => {
                let n = value(&mut before, w)?;
                let given = n.parse::<usize>().ok().filter(|n| (1..=boxes::MOST_WAYS).contains(n));
                ways = Some(given.ok_or(format!("--ways {n}: give a number from 1 to {}", boxes::MOST_WAYS))?);
            }
            "--check" => check = Some(value(&mut before, w)?.as_str()),
            "--all" => all = true,
            _ => {
                options.push(w.clone());
                if WITH_A_VALUE.contains(&w.as_str()) {
                    options.push(value(&mut before, w)?.clone());
                }
            }
        }
    }
    let ways = ways.ok_or(format!("say how many ways with --ways: {how}"))?;
    let options = &understood(&options, how)?.0[..];
    boxes::takes_it(name, &with_its_own(name, options)?)?;
    let raced = boxes::race(name, &boxes::Race { ways, check, all, options, command }, &|way| {
        let took = format!("after {:.1} s", way.took.as_secs_f64());
        say(&match way.came {
            boxes::Came::Passed => format!("{}: passed {took}", way.name),
            boxes::Came::Ended(code) => format!("{}: ended with {code} {took}{}", way.name, last_words(&way.name)),
            boxes::Came::Unchecked(code) => {
                format!("{}: the check ended with {code} {took}{}", way.name, last_words(&way.name))
            }
            boxes::Came::Later => format!("{}: passed too {took}, and is not kept", way.name),
            boxes::Came::Stopped => format!("{}: stopped {took}", way.name),
        });
    })?;
    match raced.passed.first() {
        Some(first) => {
            say(&format!("first: {first}"));
            eprintln!(
                "`cardboard changed {first}` says what it did, and `cardboard take {first}` writes it into your folder"
            );
        }
        None => {
            let why = if raced.stopped { "the race was stopped before one passed" } else { "none passed" };
            let look = raced.kept.first().map_or(String::new(), |way| format!(". `cardboard said {way}` is what one said"));
            eprintln!("{why}{look}");
        }
    }
    if raced.stopped && !raced.passed.is_empty() {
        eprintln!("the race was stopped before every way was over");
    }
    let did_not: Vec<&str> = raced.kept.iter().filter(|way| !raced.passed.contains(way)).map(String::as_str).collect();
    if !did_not.is_empty() {
        eprintln!("still there, and did not pass: `cardboard drop {}` takes them apart", did_not.join(" "));
    }
    Ok(i32::from(raced.stopped || raced.passed.is_empty()))
}

/// The last line that a way has said, for whoever reads that it did not pass.
fn last_words(way: &str) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let end = |file: &Path| -> std::io::Result<Vec<u8>> {
        let (mut file, mut end) = (std::fs::File::open(file)?, vec![]);
        let from = file.metadata()?.len().saturating_sub(4096);
        file.seek(SeekFrom::Start(from))?;
        file.take(4096).read_to_end(&mut end).map(|_| end)
    };
    let said = boxes::said(way, None).ok().and_then(|said| end(&said).ok()).unwrap_or_default();
    let said = String::from_utf8_lossy(&said).into_owned();
    let last = said.lines().rev().map(str::trim).find(|line| !line.is_empty());
    last.map_or(String::new(), |last| format!(": {}", cardboard::record::safe(&last.chars().take(200).collect::<String>())))
}

/// The options a box is to be entered with, held against what `cardboard in` takes before they are kept.
fn kept(options: &[String], how: &str) -> Result<Vec<String>, String> {
    let (kept, read) = understood(options, how)?;
    if !cardboard::asking::Answers::read(&read.answers)?.is_empty() && !read.room.ask {
        return Err("an answer is given to a command that asks, or tries a host: give --ask as well".into());
    }
    Ok(kept)
}

/// Options as `cardboard in` takes them, with each folder by its whole path, and what they were read as.
fn understood(options: &[String], how: &str) -> Result<(Vec<String>, Entered), String> {
    let mut read = Entered::default();
    entered(&mut read, options).map_err(|why| why.replace(HOW_IN, how))?;
    if let Some(word) = &read.name {
        return Err(format!("don't know `{word}`: {how}"));
    }
    let mut kept = options.to_vec();
    for at in (1..kept.len()).filter(|at| options[at - 1] == "--tool") {
        kept[at] =
            std::fs::canonicalize(&options[at]).map_err(|e| format!("--tool {}: {e}", options[at]))?.display().to_string();
    }
    Ok((kept, read))
}

/// The first line of what a program says of itself.
fn first_line(program: &str, word: &str) -> Option<String> {
    let o = std::process::Command::new(program).arg(word).stderr(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().next().map(|line| line.trim().to_string()).filter(|_| o.status.success())
}

/// `cardboard machine`: what this machine has for each way of holding a box.
fn machine(json: bool) -> i32 {
    let limits = sandbox::Cgroups::here().or_else(|_| {
        let scope = ["--user", "--scope", "--quiet", "--property", "Delegate=yes", "--", "true"];
        match std::process::Command::new("systemd-run").args(scope).output() {
            Ok(tried) if tried.status.success() => sandbox::Cgroups::claim(),
            Ok(tried) => Err(format!("systemd-run: {}", String::from_utf8_lossy(&tried.stderr).trim())),
            Err(e) => Err(format!("systemd-run: {e}")),
        }
    });
    let mut missing = 0;
    let mut line = |state: &str, what: &str, how: &str| {
        if json {
            say(&told(serde_json::json!({"state": state, "what": what, "how": (!how.is_empty()).then_some(how)})));
        } else {
            say(&format!("{state:<8} {what}"));
            for more in how.lines() {
                say(&format!("           {more}"));
            }
        }
        missing += usize::from(state == "missing");
    };
    line("ok", &format!("Linux {}", first_line("uname", "-r").unwrap_or_default()), "");
    match sandbox::maker() {
        Ok(maker) => match &maker.carried {
            Some(why) => line("ok", &format!("{}, the one cardboard carries: {why}", maker.version), ""),
            None => line("ok", &maker.version, ""),
        },
        Err(e) => line("missing", &e, "install bubblewrap 0.11 or later: it makes the sandboxes"),
    }
    if sandbox::maker().is_ok() {
        match sandbox::probe(None) {
            Ok(()) => {
                line("ok", "a sandbox starts: user namespaces work", "");
                if let Some(store) = boxes::store_that_holds_no_box() {
                    line(
                        "missing",
                        &format!(
                            "a box on an image or on a folder: cardboard keeps its boxes in {}, on the file system of a \
                             container, and none can lie over that",
                            store.display()
                        ),
                        "set XDG_DATA_HOME to a folder on a volume",
                    );
                }
            }
            Err(e) => line(
                "missing",
                &format!("a sandbox does not start: {e}"),
                "user namespaces are switched off for a program like this one. On Ubuntu 24.04 and later:\n\
                 sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0\n\
                 A box held by Landlock, inside a container or out of one, needs none",
            ),
        }
    }
    match limits {
        Ok(_) => line("ok", "limits: a cgroup of this user's own", ""),
        Err(e) => line(
            "note",
            &format!("limits: no cgroup for this user: {e}"),
            "a systemd user session gives one: `systemctl --user status` should answer.\n\
             A box runs without one: cardboard then looks at its memory and its processes four times a second",
        ),
    }
    match sandbox::starts_anywhere() {
        Ok(()) => line("ok", "a box on an image: this program starts where this machine's libraries are not", ""),
        Err(e) => line("note", &format!("a box on an image: {e}"), ""),
    }
    let tools: Vec<&str> = ["curl", "tar"].into_iter().filter(|tool| first_line(tool, "--version").is_none()).collect();
    match tools.is_empty() {
        true => line("ok", "fetching an image by its name: curl and tar are here", ""),
        false => line("note", &format!("fetching an image by its name: {} is not installed", tools.join(" and ")), ""),
    }
    match first_line("diff", "--version") {
        Some(_) => line("ok", "a box's work as a patch: diff is here", ""),
        None => line("note", "a box's work as a patch: diff is not installed", ""),
    }
    match sandbox::landlock::there() {
        Ok(version) => {
            let lacks = sandbox::landlock::lacks(version).map_or(String::new(), |lacks| format!("; {lacks}"));
            let how = "a box is held by it where namespaces are forbidden, when it is put up with --boundary landlock";
            line("ok", &format!("Landlock is here, in its version {version}: {how}{lacks}"), "");
            match sandbox::landlock::answers() {
                true => {
                    line("ok", "in such a box, a file's mode, owner and times and a watch on it are answered outside", "")
                }
                false => line(
                    "note",
                    "in such a box, a file's mode, owner and times are not changed and nothing is watched: those calls are \
                     refused here and not answered. Either something listens for every program's calls on this machine \
                     already, as WSL 2 does, and the kernel takes one listener; or this machine lets no program read \
                     another's memory; or CARDBOARD_CALLS says so",
                    "",
                ),
            }
        }
        Err(why) => line("note", &format!("no box can be held by Landlock: {why}"), ""),
    }
    let kvm = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm");
    match (kvm, std::path::Path::new("/dev/kvm").exists()) {
        (Ok(_), _) => line("note", "/dev/kvm can be opened: a box in a machine of its own could be held", ""),
        (Err(_), true) => line("note", "/dev/kvm is here and not for this user: the group `kvm` may open it", ""),
        (Err(_), false) => line("note", "/dev/kvm is not here", ""),
    }
    let alone = sandbox::landlock::there().is_ok();
    match (json, missing, alone) {
        (true, ..) => say(&told(serde_json::json!({"boxes": missing == 0, "by_landlock": alone}))),
        (false, 0, _) => say("boxes can be put up on this machine"),
        (false, _, true) => say("a box can be put up on this machine with --boundary landlock, and no other kind yet"),
        (false, _, false) => say("boxes can't be put up on this machine yet"),
    }
    if missing == 0 || alone { 0 } else { 3 }
}

fn run(words: &[String]) -> Result<i32, String> {
    let Some((verb, rest)) = words.split_first() else {
        eprint!("{SHORT}");
        return Ok(4);
    };
    let of_the_program = rest.iter().take_while(|word| *word != "--");
    if of_the_program.into_iter().any(|word| word == "--help" || word == "-h")
        && let Some(said) = usage_of(verb)
    {
        say(said.trim_end());
        return Ok(0);
    }
    match verb.as_str() {
        "image" => images(rest),
        "cache" => caches(rest),
        "make" => make(rest),
        "in" => enter(rest, false).map(|ended| match std::env::var_os(boxes::RACED) {
            Some(_) if ended.code == 0 && sandbox::stopped() => {
                eprintln!("the command was stopped");
                NOT_TAKEN
            }
            Some(_) if ended.code == 0 && ended.over => NOT_TAKEN,
            _ => ended.code,
        }),
        "run" => once(rest),
        "race" => race(rest),
        "with" if !rest.is_empty() => with(rest),
        "list" if rest.is_empty() || rest == ["--json"] => {
            for b in boxes::all()? {
                if !rest.is_empty() {
                    say(&told(boxes::standing(&b)));
                    continue;
                }
                let system =
                    b.made.image.as_deref().map_or("this machine's programs".to_string(), |i| format!("the image {i}"));
                if b.made.alone() {
                    let of =
                        b.made.of.as_ref().map_or("an empty folder".to_string(), |of| format!("a copy of {}", of.display()));
                    let at = b.made.work().display();
                    say(&format!(
                        "{}  {}  held by Landlock, on this machine's programs, with {of} at {at}",
                        b.name, b.made.made
                    ));
                    continue;
                }
                let copied = if b.made.frozen.is_some() { "a copy of " } else { "" };
                let with = if b.made.enters.is_empty() {
                    String::new()
                } else {
                    format!(", entered with {}", cardboard::record::as_typed(&b.made.enters))
                };
                let work =
                    b.made.of.as_ref().map_or("an empty folder".to_string(), |of| format!("{copied}{}", of.display()));
                let at =
                    if b.made.shown.is_some() { "its own path".to_string() } else { b.made.work().display().to_string() };
                say(&format!("{}  {}  on {system}, with {work} at {at}{with}", b.name, b.made.made));
            }
            Ok(0)
        }
        "usage" => {
            let (names, json) = for_a_program(rest);
            if let Some(odd) = names.iter().find(|name| name.starts_with('-')) {
                return Err(format!("don't know `{odd}`: cardboard usage [NAME...] [--json]"));
            }
            let named: Vec<boxes::Found> = names.iter().map(|name| boxes::found(name)).collect::<Result<_, _>>()?;
            for found in if names.is_empty() { boxes::all()? } else { named } {
                match boxes::usage(&found) {
                    Some(uses) if json => say(&told(uses)),
                    Some(uses) => {
                        let of = |what: &str| uses[what].as_u64().map_or(String::new(), |most| format!(" of {most}"));
                        let disk = uses["disk_mb"].as_u64().map_or("a folder it closed".into(), |mb| format!("{mb} MB"));
                        say(&format!(
                            "{}  {} MB{} of memory, {}{} processes, {:.1} s of processor time, {disk} on disk",
                            found.name,
                            uses["memory_mb"],
                            of("of_memory_mb"),
                            uses["processes"],
                            of("of_processes"),
                            uses["cpu_seconds"].as_f64().unwrap_or(0.0)
                        ));
                    }
                    None if names.is_empty() => {}
                    None => eprintln!("{} runs no command now", found.name),
                }
            }
            Ok(0)
        }
        "disk" if rest.is_empty() || rest == ["--json"] => {
            let (takes, all) = boxes::disk()?;
            let mb = |bytes: u64| (bytes as f64 / 104_857.6).round() / 10.0;
            for one in takes {
                if !rest.is_empty() {
                    let mut line = serde_json::json!({"own_mb": mb(one.own), "shared_mb": mb(one.shared)});
                    line[one.kind] = one.name.into();
                    line["closed"] = (!one.whole).then_some(true).into();
                    say(&told(line));
                    continue;
                }
                let shared = if one.shared > 0 { format!(", {:.1} MB shared", mb(one.shared)) } else { String::new() };
                let least = if one.whole { "" } else { ", and folders it closed to reading" };
                say(&format!("{}  {}  {:.1} MB of its own{shared}{least}", one.kind, one.name, mb(one.own)));
            }
            let home = cardboard::store::home()?;
            say(&match rest.is_empty() {
                true => format!("in all  {:.1} MB in {}", mb(all), home.display()),
                false => told(serde_json::json!({"all_mb": mb(all), "in": home})),
            });
            Ok(0)
        }
        "mark" if !rest.is_empty() => {
            let label = (rest.len() > 1).then(|| rest[1..].join(" "));
            say(&boxes::mark(&rest[0], label.as_deref())?);
            Ok(0)
        }
        "fork" if rest.len() == 2 => {
            boxes::stays(&rest[1])?;
            boxes::fork(&rest[0], &rest[1])?;
            say(&format!("made: {}, on what {} holds", rest[1], rest[0]));
            Ok(0)
        }
        "back" if rest.len() == 2 => {
            let n =
                rest[1].parse().map_err(|_| format!("`{}` is not the number of a mark: cardboard back NAME N", rest[1]))?;
            say(&boxes::back(&rest[0], n)?);
            Ok(0)
        }
        "forget" if rest.len() == 2 => {
            let n = rest[1]
                .parse()
                .map_err(|_| format!("`{}` is not the number of a mark: cardboard forget NAME N", rest[1]))?;
            say(&boxes::forget(&rest[0], n)?);
            Ok(0)
        }
        "history" if rest.len() == 2 && rest.contains(&"--json".to_string()) => {
            let (rest, _) = for_a_program(rest);
            let name = rest.first().ok_or("name the box: cardboard history NAME [--json]")?;
            for mark in boxes::marks(name)? {
                say(&told(mark));
            }
            Ok(0)
        }
        "history" if rest.len() == 1 => {
            let lines = boxes::history(&rest[0])?;
            if lines.is_empty() {
                eprintln!("{} has no marks yet: `cardboard mark {}` makes one", rest[0], rest[0]);
            }
            for line in lines {
                say(&line);
            }
            Ok(0)
        }
        "changed" | "diff" if !for_a_program(rest).0.is_empty() && for_a_program(rest).0.len() <= 3 => {
            let (rest, json) = for_a_program(rest);
            let (rest, json) = (&rest[..], json && verb == "changed");
            let how = format!("cardboard {verb} NAME [FROM [TO]]");
            let mark =
                |word: &String| word.parse::<u32>().map_err(|_| format!("`{word}` is not the number of a mark: {how}"));
            let (from, to) = (rest.get(1).map(mark).transpose()?, rest.get(2).map(mark).transpose()?);
            if verb == "changed" {
                return boxes::changes(&rest[0], from.unwrap_or(0), to, None, |changes| {
                    let line = |under: &Path, change: &cardboard::changed::Change| {
                        let how = match change.how {
                            cardboard::changed::How::Added => "added",
                            cardboard::changed::How::Changed => "changed",
                            cardboard::changed::How::Deleted => "deleted",
                        };
                        let stroke = if change.folder { "/" } else { "" };
                        let path = format!("{}{stroke}", under.join(&change.path).display());
                        say(&match json {
                            true => {
                                told(serde_json::json!({"how": how, "path": path, "folder": change.folder.then_some(true)}))
                            }
                            false => cardboard::record::safe(&format!("{how:<7}  {path}")),
                        });
                    };
                    changes.system.iter().for_each(|change| line(Path::new("/"), change));
                    changes.work.iter().for_each(|change| line(&changes.work_at, change));
                    Ok(0)
                });
            }
            boxes::changes(&rest[0], from.unwrap_or(0), to, Some("ask for its patch"), |changes| {
                let (mut out, mut of_git) = (vec![], 0);
                let plain = changes.of.as_deref().is_some_and(cardboard::changed::below_a_repository);
                let gone = |change: &&cardboard::changed::Change| change.how == cardboard::changed::How::Deleted;
                let (first, then) = (changes.work.iter().filter(gone), changes.work.iter().filter(|change| !gone(change)));
                for change in first.chain(then) {
                    if change.path.iter().any(|part| part == ".git") {
                        of_git += 1;
                        continue;
                    }
                    cardboard::changed::patch(change, plain, &mut out, &mut |aside| {
                        eprintln!("{}", cardboard::record::safe(&aside))
                    })?;
                }
                let _ = std::io::stdout().lock().write_all(&out);
                if plain && !out.is_empty() {
                    eprintln!("your folder is not the top of its repository: apply this in it with `git apply -p1`");
                }
                if of_git > 0 {
                    eprintln!(
                        "{} of git's own changed too, in .git, which no patch carries: `cardboard take` brings what was \
                         committed in the box",
                        cardboard::count::of(of_git, "file")
                    );
                }
                if !changes.system.is_empty() {
                    let files = cardboard::count::of(changes.system.len(), "file");
                    eprintln!(
                        "{files} of the box's system changed too, which a patch for your folder leaves out; `cardboard changed {}` names them",
                        rest[0]
                    );
                }
                Ok(0)
            })
        }
        "take" if !rest.is_empty() => {
            let how = "cardboard take NAME [FROM [TO]] [--to DIR] [--git-settings]";
            let (mut plain, mut to, mut git_settings) = (vec![], None, false);
            let mut words = rest.iter();
            while let Some(w) = words.next() {
                match w.as_str() {
                    "--to" => to = Some(std::path::PathBuf::from(value(&mut words, w)?)),
                    "--git-settings" => git_settings = true,
                    _ if !w.starts_with('-') && plain.len() < 3 => plain.push(w),
                    _ => return Err(format!("don't know `{w}`: {how}")),
                }
            }
            let name = plain.first().ok_or(format!("name the box: {how}"))?;
            let mark =
                |word: &&String| word.parse::<u32>().map_err(|_| format!("`{word}` is not the number of a mark: {how}"));
            let (from, till) = (plain.get(1).map(mark).transpose()?, plain.get(2).map(mark).transpose()?);
            let (into, written, deleted) = taken_out(name, from.unwrap_or(0), till, to.as_deref(), git_settings)?;
            let files = cardboard::count::of(written, "file");
            say(&format!("taken out of {name} into {}: {files} written, {deleted} deleted", into.display()));
            Ok(0)
        }
        "port" if rest.len() >= 2 && !rest[0].starts_with('-') => {
            let how = "cardboard port NAME PORT [--at PORT] [--stay]";
            let port = |word: &String| {
                word.parse::<u16>().ok().filter(|port| *port > 0).ok_or(format!("`{word}` is not a port: {how}"))
            };
            let (name, inside) = (&rest[0], port(&rest[1])?);
            let (mut outside, mut stay) = (0, false);
            let mut more = rest[2..].iter();
            while let Some(w) = more.next() {
                match w.as_str() {
                    "--at" => outside = port(value(&mut more, w)?)?,
                    "--stay" => stay = true,
                    _ => return Err(format!("don't know `{w}`: {how}")),
                }
            }
            if stay {
                return staying(name, inside, outside);
            }
            boxes::port(name, inside, outside, |at| {
                say(&format!("{name}: port {inside} of the box is at 127.0.0.1:{at} until its command ends"))
            })?;
            Ok(0)
        }
        "start" if rest.first().is_some_and(|name| !name.starts_with('-')) => {
            let name = &rest[0];
            let (mut called, mut words) = (None, rest[1..].to_vec());
            let options = words.iter().position(|word| word == "--").unwrap_or(words.len());
            if let Some(at) = words[..options].iter().position(|word| word == "--called") {
                let word = words.get(at + 1).filter(|word| *word != "--").ok_or("--called needs a name for the command")?;
                called = Some(word.clone());
                words.drain(at..at + 2);
            }
            let called = called.as_deref();
            match boxes::start(name, called, &words)? {
                None => {
                    say(&format!("started: {name}{}", called.map_or(String::new(), |called| format!(" {called}"))));
                    Ok(0)
                }
                Some(code) => {
                    let said = boxes::said(name, called).and_then(|said| std::fs::read(&said).map_err(|e| e.to_string()))?;
                    let _ = std::io::stderr().write_all(&said);
                    if code == 0 {
                        eprintln!("the command in {name} is over already");
                    }
                    Ok(code)
                }
            }
        }
        "said" if !rest.is_empty() => {
            let how = "cardboard said NAME [WORD] [--last N] [--follow]";
            let (mut name, mut called, mut last, mut follow) = (None, None, None, false);
            let mut words = rest.iter();
            while let Some(w) = words.next() {
                match w.as_str() {
                    "--last" => {
                        let n = value(&mut words, w)?;
                        last = Some(n.parse::<usize>().map_err(|_| format!("--last {n}: give a number of lines: {how}"))?);
                    }
                    "--follow" => follow = true,
                    _ if !w.starts_with('-') && name.is_none() => name = Some(w),
                    _ if !w.starts_with('-') && called.is_none() => called = Some(w.as_str()),
                    _ => return Err(format!("don't know `{w}`: {how}")),
                }
            }
            let name = name.ok_or(format!("name the box: {how}"))?;
            let file = boxes::said(name, called)?;
            let mut more = std::fs::File::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let mut said = vec![];
            std::io::Read::read_to_end(&mut more, &mut said).map_err(|e| format!("{}: {e}", file.display()))?;
            let from = match last {
                Some(last) => {
                    let body = said.strip_suffix(b"\n").unwrap_or(&said);
                    let breaks = body.iter().enumerate().rev().filter(|(_, byte)| **byte == b'\n').map(|(at, _)| at + 1);
                    last.checked_sub(1).map_or(said.len(), |before| breaks.clone().nth(before).unwrap_or(0))
                }
                None => 0,
            };
            let mut out = std::io::stdout();
            let _ = out.write_all(&said[from..]).and_then(|()| out.flush());
            if follow {
                loop {
                    let running = boxes::goes_on(name, called)?;
                    let mut some = vec![];
                    let _ = std::io::Read::read_to_end(&mut more, &mut some);
                    let another = |one: std::fs::Metadata, other: std::fs::Metadata| {
                        use std::os::unix::fs::MetadataExt;
                        (one.dev(), one.ino()) != (other.dev(), other.ino())
                    };
                    if let (Ok(one), Ok(other)) = (more.metadata(), std::fs::metadata(&file))
                        && another(one, other)
                        && let Ok(new) = std::fs::File::open(&file)
                    {
                        more = new;
                        let _ = std::io::Read::read_to_end(&mut more, &mut some);
                    }
                    if out.write_all(&some).and_then(|()| out.flush()).is_err() || (some.is_empty() && !running) {
                        break;
                    }
                    if some.is_empty() {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
            }
            Ok(0)
        }
        "stop" if rest.len() == 1 => {
            let name = &rest[0];
            match boxes::stop(name)? {
                true => say(&format!("stopped: {name}")),
                false => eprintln!("{name} was running no command"),
            }
            Ok(0)
        }
        "stop" if rest.len() == 2 => {
            let (name, called) = (&rest[0], &rest[1]);
            match boxes::stop_called(name, called)? {
                true => say(&format!("stopped: {name} {called}")),
                false => eprintln!("{name} was running nothing called {called}"),
            }
            Ok(0)
        }
        "ask" => Ok(sandbox::inside::asks(rest)),
        "asked" if !rest.is_empty() => {
            let how = "cardboard asked NAME [--json] [--wait SECONDS | --follow]";
            let (mut name, mut json, mut wait, mut follow) = (None, false, None, false);
            let mut words = rest.iter();
            while let Some(w) = words.next() {
                match w.as_str() {
                    "--json" => json = true,
                    "--follow" => follow = true,
                    "--wait" => {
                        let seconds = value(&mut words, w)?;
                        let most = seconds.parse::<u64>().ok().filter(|seconds| (1..=3600).contains(seconds));
                        wait = Some(most.ok_or(format!("--wait {seconds}: give the seconds to wait, 3600 at most: {how}"))?);
                    }
                    _ if !w.starts_with('-') && name.is_none() => name = Some(w),
                    _ => return Err(format!("don't know `{w}`: {how}")),
                }
            }
            let name = name.ok_or(format!("name the box: {how}"))?;
            let shown = |asking: &serde_json::Value| match json {
                true => asking.to_string(),
                false => cardboard::asking::told(asking),
            };
            if follow {
                if wait.is_some() {
                    return Err(format!(
                        "--follow waits for as long as the box's command runs, so it goes without --wait: {how}"
                    ));
                }
                return boxes::asked_on(name, &mut |asking| says(&shown(asking)), &heard).map(|()| 0);
            }
            let waiting = match wait {
                None => {
                    let waiting = boxes::asked(name)?;
                    if waiting.is_empty() {
                        eprintln!("{name} asks for nothing now");
                    }
                    waiting
                }
                Some(seconds) => {
                    let (waiting, running) = boxes::asked_within(name, seconds)?;
                    match (waiting.is_empty(), running) {
                        (false, _) => {}
                        (true, true) => {
                            eprintln!("{name} asked for nothing in {}", cardboard::count::of(seconds as usize, "second"))
                        }
                        (true, false) => eprintln!("{name} runs no command that could ask"),
                    }
                    waiting
                }
            };
            for asking in waiting {
                say(&shown(&asking));
            }
            Ok(0)
        }
        "answer" => {
            let how = "cardboard answer NAME N yes|always|no";
            let [name, n, answer] = rest else { return Err(format!("name the box, the asking and the answer: {how}")) };
            let n = n.parse().map_err(|_| format!("`{n}` is not the number of an asking: {how}"))?;
            let (yes, always) = match answer.as_str() {
                "yes" => (true, false),
                "always" => (true, true),
                "no" => (false, false),
                _ => return Err(format!("`{answer}` is no answer; yes, always or no is: {how}")),
            };
            let (asked, kept) = boxes::answer(name, n, yes, always)?;
            let asked = cardboard::record::safe(&asked);
            match (yes, kept) {
                (true, Some(Ok(()))) => {
                    say(&format!("{name} has {asked} for as long as its command runs, and is entered with it from now on"))
                }
                (true, Some(Err(why))) => {
                    return Err(cardboard::record::safe(&format!(
                        "{name} was answered yes, and is not entered with {asked} from now on: {why}. `cardboard with \
                         {name}` says what it is entered with"
                    )));
                }
                (true, None) => say(&format!("{name} has {asked} for as long as its command runs")),
                (false, _) => say(&format!("{name} was refused {asked}")),
            }
            Ok(0)
        }
        "log" if !rest.is_empty() => {
            let (mut name, mut json, mut file, mut check, mut follow) = (None, false, None, None, false);
            let how = "cardboard log NAME|--file FILE [--json] [--follow | --check [SUM]]";
            let is_sum = |w: &&String| w.len() == 64 && w.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
            let mut words = rest.iter().peekable();
            while let Some(w) = words.next() {
                match w.as_str() {
                    "--json" => json = true,
                    "--follow" => follow = true,
                    "--check" => {
                        check = Some(words.next_if(is_sum));
                        let other = words.peek().filter(|w| (name.is_some() || file.is_some()) && !w.starts_with('-'));
                        if let (Some(None), Some(other)) = (check, other) {
                            return Err(format!("`{other}` is not a checksum that --check printed: 64 of 0-9 and a-f"));
                        }
                    }
                    "--file" => file = Some(words.next().ok_or(format!("--file needs a file: {how}"))?),
                    _ if !w.starts_with('-') && name.is_none() => name = Some(w),
                    _ => return Err(format!("don't know `{w}`: {how}")),
                }
            }
            let (name, record) = match (name, file) {
                (Some(name), None) => (name, boxes::record(name)?),
                (None, Some(file)) if Path::new(file).is_file() => (file, Path::new(file).to_path_buf()),
                (None, Some(file)) => return Err(format!("{file} is not a file")),
                (Some(_), Some(_)) => return Err(format!("name a box or a file, not both: {how}")),
                (None, None) => return Err(format!("name the box: {how}")),
            };
            let shown = |line: &str| if json { line.to_string() } else { cardboard::record::told(line) };
            if follow && check.is_none() {
                return cardboard::record::follow(&record, &mut |line| says(&shown(line)), &heard).map(|()| 0);
            }
            if let Some(wanted) = check {
                if follow {
                    return Err(format!("--check looks at the record as it is, so it goes without --follow: {how}"));
                }
                if json {
                    return Err(format!("--check prints no lines, so it goes without --json: {how}"));
                }
                let is = cardboard::record::whole(&record, wanted.map(String::as_str))
                    .map_err(|why| format!("the record of {name} is not whole: {why}"))?;
                if is.loose > 0 {
                    let lines = cardboard::count::of(is.loose, "line");
                    eprintln!("{lines} without a checksum of what came before, from an earlier build or cut off");
                }
                if let Some(wrong) = &is.wrong {
                    eprintln!("what came after is not whole: {wrong}");
                }
                match is.at {
                    Some(at) => say(&format!("{name}: as it was up to line {at}")),
                    None => say(&is.last),
                }
                return Ok(0);
            }
            let lines = cardboard::record::kept(&record)?;
            if lines.is_empty() {
                eprintln!("{name} has no record: it was put up by a cardboard that kept none");
            }
            for line in lines {
                say(&shown(&line));
            }
            Ok(0)
        }
        "drop" if !rest.is_empty() => {
            let (mut names, mut keep) = (vec![], None);
            let mut words = rest.iter();
            while let Some(w) = words.next() {
                match w.as_str() {
                    "--records" => keep = Some(words.next().ok_or("--records needs a folder to keep them in")?),
                    _ => names.push(w.clone()),
                }
            }
            if names.is_empty() {
                return Err("name the boxes: cardboard drop NAME... [--records DIR]".into());
            }
            boxes::drop(&names, keep.map(Path::new)).map(|()| 0)
        }
        "machine" if rest.is_empty() || rest == ["--json"] => Ok(machine(!rest.is_empty())),
        "mcp" if rest.is_empty() => Ok(cardboard::mcp::serve()),
        "help" if rest.len() == 1 => {
            let of = &rest[0];
            say(usage_of(of)
                .ok_or(format!("`{of}` is not something cardboard does; `cardboard help` says what is"))?
                .trim_end());
            Ok(0)
        }
        "help" | "--help" | "-h" => {
            say(USAGE.trim_end());
            Ok(0)
        }
        "--version" => {
            say(&format!("cardboard {}", env!("CARGO_PKG_VERSION")));
            Ok(0)
        }
        _ => Err(format!("`{verb}` is not something cardboard does; `cardboard help` says what is")),
    }
}

/// Says what went wrong, with nothing in it that a terminal acts on: a box chooses the names of its files.
fn wrong(why: &str) {
    let lines: Vec<String> = why.lines().map(cardboard::record::safe).collect();
    eprintln!("cardboard: {}", lines.join("\n"));
}

fn main() {
    let words = sandbox::words();
    if let Some((inside, rest)) = words.split_first()
        && inside == "inside"
    {
        std::process::exit(sandbox::inside::dispatch(rest));
    }
    sandbox::keep_files_back();
    std::process::exit(run(&words).unwrap_or_else(|e| {
        wrong(&e);
        if boxes::lacked() { 3 } else { 4 }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_command_is_told_by_itself_and_all_of_it() {
        let run = usage_of("run").unwrap();
        assert!(run.starts_with("  cardboard run ") && run.contains("--take") && !run.contains("cardboard with"), "{run}");
        assert_eq!(usage_of("image").unwrap().matches("  cardboard image ").count(), 7);
        assert!(usage_of("in").unwrap().contains("--seconds N"));
        assert!(usage_of("nothing").is_none() && usage_of("").is_none());
        let commands: Vec<&str> =
            USAGE.lines().filter_map(|line| line.strip_prefix("  cardboard ")?.split(' ').next()).collect();
        for verb in &commands {
            assert!(usage_of(verb).is_some_and(|said| said.lines().count() < 90), "{verb}");
        }
        for line in SHORT.lines().filter_map(|line| line.strip_prefix("  cardboard ")) {
            assert!(commands.contains(&line.split([' ', ',']).next().unwrap()), "{line}");
        }
        let long = SHORT.lines().chain(USAGE.lines()).find(|line| line.chars().count() > 112);
        assert!(SHORT.lines().count() < 20 && long.is_none(), "{long:?}");
    }
}

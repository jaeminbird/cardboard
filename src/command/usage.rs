//! How each command is written, as `cardboard help` says it and as somebody is told who wrote it otherwise.

use cardboard::near;

/// What is said to somebody who names no command.
pub const SHORT: &str = "\
cardboard: boxes for coding agents, quick to create and to throw away

  cardboard run --image node:24 --dir . -- npm test       one command in a box of its own, and nothing left
  cardboard create BOX --image ubuntu:26.04 --dir DIR     a box that stays, over a folder that is not written to
  cardboard create BOX --agent claude --dir DIR           the same with Claude Code in it
  cardboard open BOX                                      a shell in it
  cardboard exec BOX -- COMMAND                           one command in it
  cardboard status BOX, diff BOX, unpack BOX              what it changed, as a patch, written into the folder
  cardboard tape BOX, fork BOX NEW, restore BOX N         save its state, a second box from it, go back to one
  cardboard list, usage, audit BOX, rm BOX                the boxes, what they use, what one did, removing it
  cardboard doctor                                        what this machine has for boxes and what it lacks

`cardboard help COMMAND` says all that a command takes, and `cardboard help` says it of every command.
";

pub const USAGE: &str = "\
cardboard: boxes for coding agents, quick to create and to throw away

Create a box, open it, tape it to save its state, unpack its work into your folder, and remove it.

BOXES

  cardboard create BOX [--agent AGENT [--fresh]] [--image IMAGE [--signed-by KEY]]
                       [--dir DIR [--same-path] [--frozen]] [--git-author]
                       [--cache CACHE]... [--boundary strongest|vm|namespaces|landlock] [OPTIONS]
      create a box. Its system is the image's, and what the box installs is kept on top; without an image it
      is this machine's programs, read-only. An image that is not here yet is fetched by its name. DIR is
      shown at /work, under what the box writes. Nothing is copied
    --dir DIR         the folder to work on. The box sees it and never writes to it
    --same-path       DIR is shown at the path it has on this machine, in place of /work, and commands start
                      there: a path that an agent or an editor holds means the same file in the box
    --frozen          the box works on a copy of DIR as it is now, and nothing you change in DIR afterwards
                      is seen in it. Without it, change nothing in DIR that the box has read while a command
                      runs. The copy shares what the files hold with DIR where the file system can do that,
                      and is a whole copy where it can't
    --cache CACHE     show a cache that boxes share, in the box's home folder: npm, pip, uv, cargo, go or maven,
                      or NAME:PATH for another, such as mine:.cache/mine. The box reads what is in it and
                      can't change that. What the box adds is its own, until you write `cardboard cache add`
    --boundary landlock  for a machine that forbids namespaces, such as the inside of most containers: the
                      box is held by Landlock and a filter on calls, and nothing is mounted. It runs this
                      machine's programs, works on a copy of DIR without what --hide names, at the path
                      where the box is kept, and has no network and no asking yet. A mark of it is a whole
                      copy too. `cardboard doctor` says whether this machine can hold such a box
    --boundary vm     for code that may be hostile: the box has a kernel of its own, in a small virtual machine
                      that itself runs in a box like any other. Everything else is as in other boxes, but
                      for --network, in place of which --allow '*' opens every host. It takes a processor that
                      runs virtual machines, as `cardboard doctor` says, and `cardboard vm pull` once. With
                      CARDBOARD_BOUNDARY=vm set, every box that names no boundary is created so, and with
                      CARDBOARD_BOUNDARY=strongest where it can be
    --boundary strongest  a kernel of its own where this machine can give the box one, for which the parts
                      are fetched if they are not here, and namespaces where not, which is said. A box with
                      an --agent is created so, and one that an agent creates by `cardboard mcp` where the
                      parts are here
    --boundary namespaces  the box shares this machine's kernel, as one that is for no agent does unless told
                      otherwise. It starts in hundredths of a second, and may be given the whole --network
    OPTIONS           any option of `cardboard exec`, such as --allow HOST or --memory MB. The box keeps them,
                      and every command in it runs with them
    --git-author      commits made in the box carry your name and address: the two that git has for you in
                      DIR, or anywhere without one, are given to every command in the box, and nothing else
                      of what git is set up with. Without it a box knows nothing of who you are
    --agent AGENT     a box for an agent, with the agent in it: on the image the agent needs, with a way to
                      the hosts it talks to and no other, and with the agent installed, each thing fetched
                      from the hosts it comes from and no other. AGENT is `claude`, or the path of a file
                      that describes another. It says what to write to start the agent. What was installed is
                      kept as an image, and the next box for the same agent has it at once
    --fresh           install the agent anew, for a later version of it, and keep that for the next box
  cardboard config BOX [--boundary strongest|vm|namespaces] [OPTIONS]
      show the options that every command in the box runs with, or with OPTIONS, set them to those. What a
      command is given besides comes on top: a list grows, and of a limit the command's own holds. A fork
      starts with the options of its box. --boundary gives a box that is there a kernel of its own, or takes
      it back: the box keeps its work, its marks, its home folder and its other options
  cardboard list [--json]
      the boxes, what each stands on, and whether it runs a command
  cardboard usage [BOX...] [--json]
      what each box that runs a command uses now: memory and processes, each beside what it may have, the
      processor time since its command began, and what it holds on disk that no mark has saved
  cardboard disk [--json]
      what each box, image and cache takes on disk: what is freed when it is removed, and what it shares
      with others, such as the marks that a box and its forks have in common
  cardboard rm BOX... [--stop] [--records DIR]
      remove boxes and what they wrote. The images and folders they stood on are not touched. With --records,
      the record of each is kept in that folder, as BOX.jsonl. A box that runs a command is left alone, and
      with --stop the command is ended first, as `cardboard stop` does

COMMANDS IN A BOX

  cardboard run [--unpack] [OPTIONS of create] [-- COMMAND [ARG]...]
      create a box for one command, run it, and remove the box. It ends with the command's exit code. Every
      option of `cardboard create` may be given, such as --image, --dir, --agent and --allow
    --unpack          when the command ends with 0, write what it changed of DIR into DIR, as `cardboard unpack`
                      does. When it ends otherwise, was stopped or went over a limit, nothing of it reaches DIR.
                      Where something was left out, the box is kept and named
    --git-settings    with --unpack, also what git may run or be set by, as with `cardboard unpack`
    --settings        with --unpack, also what editors, agents and hooks run by themselves, as there
  cardboard open BOX [OPTIONS]
      open a shell in the box: bash where the box has it, and sh otherwise. The options are those of `exec`
  cardboard exec BOX [OPTIONS] [-- COMMAND [ARG]...]
      run a command in the box and wait for it; `cardboard in` is short for it. It ends with the command's
      exit code. Without a command, it runs the one the box's image names, or a shell. The image's variables
      are the command's, but for HOME, under the ones given here. Standard input and output are the
      command's alone: what cardboard has to say goes to standard error
    --as-root         the command is root in the box: it may install packages and change the box's system,
                      and what it changes is the box's own. Needs a box with an image
    --network         a way out to the network. Without it there is none
    --allow HOST      a way out to this host alone: HOST, HOST:PORT or *.HOST. May be given more than once.
                      '*' is every host by its name, on the ports of the web, and nothing in your own network
    --secret NAME@HOST  a value the command is to use and never to hold: this shell's variable NAME, for this
                      host. In the box NAME holds a stand-in, which is changed for the value on the way to
                      the host and nowhere else
    --secret-only NAME@HOST  the same, and no request goes to that host without the value, or with another key
                      beside it: what runs in the box can't use an account of somebody else's there. For a
                      host that takes its key in a line such as Authorization, or as `key=` in the address
    --request 'METHODS HOST/PATH'  the requests it may make to a host, in place of everything on it:
                      'GET api.example.com/v1/*'. Any other request to that host is answered with 403
    --memory MB       what it may hold before it is stopped. 1024 unless given
    --processes N     how many processes it may have. 256 unless given
    --cpus N          how many processors' worth of time it may use, such as 2 or 0.5
    --disk MB         what the box may hold on disk: its work, its home folder, /tmp, what was installed in
                      it since its last mark, and what started commands print
    --timeout SECONDS  how long the command may take. It is told to end then and has ten seconds to, and
                      cardboard ends with 124 whatever the command ended with
    --env KEY=VALUE   a variable for the command. It sees no other of this shell's
    --hide PATH       what is in the box's folder and not to be seen in the box, such as .env: a file or a
                      folder by its path from there. To the box it is not there, and it stays as it is in
                      your folder, whatever the box has in its place. What was hidden from a box once is
                      hidden from it for good
    --tool DIR        a folder of this machine, shown at the same path and read-only, with its bin on the PATH
    --ask             a command in the box may ask for what it was not given, and waits for your answer:
                      in the box, `cardboard ask host HOST[:PORT] --why WORDS`, `cardboard ask request
                      'METHODS HOST/PATH'` for that request and no other to the host, and `cardboard ask
                      memory MB`, `processes N`, `disk MB` or `cpus N` for a higher limit. A yes holds for
                      as long as the command runs. No answer is a no. A host that a program tried and was
                      refused is asked for by that alone, and nobody waits. Not together with --network
    --offer NAME@HOST   a value as with --secret, which is put in only once a command in the box has asked
                      for its use, with `cardboard ask value NAME`, and you said yes. Needs --ask
    --policy RULE     an answer given beforehand, so that nobody is asked, such as 'yes host *.npmjs.org' or
                      'no'. `yes host HOST` and `no host HOST` are for a host that is asked for or tried,
                      written as --allow takes one, or * for every name. A yes is for ports 80 and 443
                      unless it names a port, or `:*` for all; a no is for every port unless it names one;
                      and an address is given only by a yes that names it. `yes memory MB`, and so for
                      processes, disk and cpus, for up to so much; `yes request METHODS HOST/PATH` for that
                      request and any that is part of it; `no memory`, `no host`, `no request`, `no value`
                      for all of a kind; and `no` for all the rest. The first that names what is asked for
                      holds, a command's own before the box's. What none names is asked of you. Needs --ask
    While a command runs in the box, another joins it: the same files, network and limits, and no option
    of its own but --env, --timeout and what the first was given too. Each runs to its own end, whichever
    ends first, and Ctrl-C or `kill` ends the one it is sent to. `cardboard stop` ends all
  cardboard start BOX [--name WORD] [OPTIONS] [-- COMMAND [ARG]...]
      start a command in the box and do not wait for it: a server, a long build, or `sleep infinity` to keep
      a box running for the commands that join it. The options are those of `exec`. It reads nothing, what
      it prints is kept, and it goes on when this terminal is closed. What could not be started, or was
      over at once, is said here with its exit code. With --name it has a name of its own and joins what
      the box runs already: a database, a server and an agent in one box. Those that have a name end when the
      command that was started first has ended and no `cardboard exec` runs any more
  cardboard logs BOX [WORD] [--last N] [--follow]
      what the started command has printed so far, or the last N lines of it; with WORD, the command that was
      started with that --name. With --follow, also what it prints from then on, until it is over. Once it has
      ended, its exit code is said on standard error. What the box itself did is in `cardboard audit`
  cardboard stop BOX [WORD]
      end the command the box is running, however it was started, and all beside it: it is told to end and
      has ten seconds. With the WORD that a command was started under, that one alone
  cardboard port BOX PORT [--at PORT] [--stay]
      reach a port of the box from this machine: listens at 127.0.0.1, on a free port or the one named with
      --at, and passes every connection on to that port in the box, for as long as the box's command runs.
      With --stay it says where it listens and is over, and the port stays until the box's command ends
  cardboard race BOX --ways N [--check LINE] [--all] [OPTIONS of exec] -- COMMAND [ARG]...
      try a command several ways at once: the box is forked as BOX-1 to BOX-N, the command runs in each,
      and the first that passes is kept as a box. The others are told to end and are removed. Nothing
      reaches your folder: `cardboard unpack BOX-2` does that. In the box CARDBOARD_WAY is the way's number,
      `cardboard logs BOX-2` is what one has printed so far, and each has limits of its own, such as --memory.
      BOX stays as it was, but for a mark of what it holds. When none passes, all are kept to look at
    --ways N          how many, 64 at most
    --check LINE      what tells whether a way passed, once its command ended with 0: a line for a shell in
                      its box, such as 'npm test', that ends with 0 too. It runs on the files that the command
                      left, tests that it changed among them, but not /tmp, which is emptied for each
                      command. Without it the command's own end says it
    --all             let every way go on to its end and keep all of them, to compare

MARKS: SAVED STATES OF A BOX

  cardboard tape BOX [WORDS]...
      tape the box: save what it holds now as its next mark, which is never written to again. The box goes on
      from there. Nothing is copied. WORDS are a label to know the mark by. Prints BOX@N
  cardboard history BOX [--json]
      the marks of a box. * is the one it goes on from, | those that led up to that one
  cardboard restore BOX N
      make the box hold what it held at mark N again, or what it began with for 0. What it wrote since its
      last mark is saved as a mark first, so nothing is lost
  cardboard fork BOX NEW
      create a second box from what the first holds now, which is saved as a mark of the first. The two go on
      apart from each other. Nothing is copied
  cardboard prune BOX N
      keep mark N and the marks that came from it, and delete every other one, with what only they held. The
      box holds what it held, and can still be restored to N

A BOX'S WORK

  cardboard status BOX [FROM [TO]] [--json]
      the files the box added, changed and deleted, by the paths the box knows: from mark FROM to mark TO,
      without TO to what the box holds now, and without both since it was created. An empty folder that
      it made in its work, and a folder that it removed there, is named with a / at its end. Whether a box
      runs a command is in `cardboard list`
  cardboard diff BOX [FROM [TO]]
      the same for the box's work, as a patch: in your folder, `cardboard diff BOX | git apply -p1`
      or `| patch -p1` brings the work out of the box. What a patch does not carry is said on standard
      error: files that are not text, and folders that hold nothing. Needs diff
  cardboard unpack BOX [FROM [TO]] [--to DIR] [--git-settings] [--settings] [--left-out]
      write the box's work into your folder: what `status` lists of the work is written or deleted
      there, also what a patch does not carry. With --to, into DIR in place of the box's folder.
      Nothing is written through a link, and what the box's system gained stays in the box. What git may run
      or be set by, such as hooks and .git/config, is left out and said, and nothing is written where the
      repository would be in pieces without the rest, as in a rebase. --git-settings brings all of it, and
      still deletes no commits and no worktree. What another program runs by itself once the folder is open
      is left out and said too: the settings of editors and agents, such as .vscode and .claude, dev
      containers, the settings of a bare repository, and hooks that lie in the work, such as .husky.
      --settings brings it too. --left-out writes what was left out, once you have looked at it, and
      nothing else

WHAT A BOX ASKS FOR, AND WHAT IT DID

  cardboard requests BOX [--json] [--wait SECONDS | --follow]
      what a command in the box asks for now and waits to be answered, each with its number, and the
      hosts its programs tried and were refused. With --wait it comes back as soon as something is asked,
      or after so many seconds, or when the box's command is over. With --follow it goes on with each
      request as it comes, until the box's command is over
  cardboard approve BOX N [--always]
      give the box what it asked for under this number, for as long as its command runs. With --always, the
      box keeps it as an option, and every command has it from now on, as `cardboard config` shows
  cardboard deny BOX N
      refuse the box what it asked for under this number
  cardboard audit BOX|--file FILE [--json] [--follow | --check [SUM]]
      the record of what the box did, the oldest first: that it was created, each command with how it ended
      and what it used, the hosts it asked for and the values that were put in, each mark with what it
      saved, each fork and each going back. Times are UTC. It is kept outside the box, and no command runs
      that could not be written into it. With --json, the lines as they are kept, each one JSON object. With
      --follow it goes on with each line as it is written, until the box is removed.
      Each line has the checksum of what came before: --check holds them against each other and prints the
      last one's, which stands for all. Keep that elsewhere, and --check SUM says later whether everything
      up to it is as it was. --file reads a record that `cardboard rm --records` kept

IMAGES AND CACHES

  cardboard image pull IMAGE [--as NAME] [--signed-by KEY]
      fetch an image by its name from its registry: ubuntu:26.04, quay.io/fedora/fedora:43. It is kept under
      that name, or under its last part where the name has a host or a path in it. Needs curl and tar.
      An image that its registry hands out to you alone is fetched with what `docker login` or `podman
      login` kept for that registry, or what the variable DOCKER_AUTH_CONFIG holds
    --signed-by KEY   take the image only if it is signed by this key, and nothing of it otherwise: KEY is the
                      file `cosign.pub` of whoever signs it with `cosign sign --key`. With `create`, an image
                      that is here already has to have been fetched so
  cardboard image add NAME --from DIR|ARCHIVE|-
      take an image in: the files of a Linux, from a folder or from an archive of one, as
      `docker export` writes, or from such an archive on standard input
  cardboard image add NAME --from-box BOX [--with-home]
      make an image of what a box's system holds, for other boxes to stand on: what was installed in one is
      then in all of them. The box's work is not in it, and neither is its home folder, where
      programs keep their logins, unless --with-home puts it there. A few keep them in a folder of
      the image that is open to everybody, as `cargo` does in Rust's: what is in one of those is named
  cardboard image ship NAME HOST/PATH:TAG
      send an image to a registry, as one part with all that `image save` writes and what the image says of
      itself, for others to fetch by that name; `image push` does the same. What `docker login` keeps for the
      registry is shown to it. Look first at what the image holds: whoever may fetch it has all of it
  cardboard image save NAME --to FILE|-
      write an image out as an archive of a whole Linux, also one that was made of a box: `image add NAME
      --from FILE` takes it in on another machine, and `docker import FILE NAME`. A box's home folder is not
      in it, and neither is what an image says of itself, such as its variables
  cardboard image list [--json]
  cardboard image rm NAME...
  cardboard cache add CACHE --from-box BOX
      put what a box added to a cache into it: packages that one box fetched are then there for every box
      that shows it and added none of its own, also with no network. They all read what this one wrote
      there, so add from a box that you trust
  cardboard cache list [--json]
  cardboard cache rm CACHE

THE REST

  cardboard doctor [--json]
      what this machine has for boxes, and what to do about what is missing
  cardboard vm pull
      fetch the parts of a virtual machine, once, for boxes that are created with --boundary vm: the program
      that runs it and its kernel, from those who publish them, each held against its checksum
  cardboard completions bash|zsh|fish
      what that shell reads to finish commands, options, and the names of boxes, images and marks at the Tab
      key. For bash, a line in ~/.bashrc: `eval \"$(cardboard completions bash)\"`. For zsh, in ~/.zshrc
      after compinit: `source <(cardboard completions zsh)`. For fish, in ~/.config/fish/config.fish:
      `cardboard completions fish | source`
  cardboard mcp
      serve these commands as tools to a program that speaks the Model Context Protocol, over standard
      input and output, until its input ends: an editor or a harness starts it as it starts any such server

An option and its value may also be written as one word: --memory=2048.

With --json, what a command lists is written for a program to read: one JSON object in a line, with what has
nothing in it left out. --help prints this, `cardboard help COMMAND` what is said of one command, and
--version the version.

Commands and options that had other names up to 0.1.1, such as `make` and `take`, still work by those,
but for `log`: that is `logs` or `audit` now.

exit codes: the command's own from `exec`, `open` and `run`, 124 when it went over its --timeout, and 125 from
            `run --unpack` when it ended with 0 and nothing was written all the same; 0 done;
            1 from `race` when no way passed, or when it was stopped, and in its lines 125 for a way that
            ended with 0 since somebody stopped it, or that went over a limit;
            3 this machine lacks something a box needs;
            4 the words were not understood or the thing is not there
";

/// What the usage text says of one command: each place where it stands at the beginning of a line, with all that is
/// said below.
pub fn usage_of(verb: &str) -> Option<String> {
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

/// Every command, by the word it begins with.
pub fn commands() -> impl Iterator<Item = &'static str> {
    USAGE.lines().filter_map(|line| line.strip_prefix("  cardboard ")?.split(' ').next())
}

/// The ways in which a command is written, each in one line, as the usage text has them before it says what they do.
fn synopses(verb: &str) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let mut open = false;
    for line in USAGE.lines() {
        if let Some(rest) = line.strip_prefix("  cardboard ") {
            open = rest.split(' ').next() == Some(verb);
            if open {
                found.push(line.trim().to_string());
            }
        } else if open && line.starts_with("         ") {
            if let Some(last) = found.last_mut() {
                last.push(' ');
                last.push_str(line.trim());
            }
        } else {
            open = false;
        }
    }
    found
}

/// How a command is written, all of it in one line.
pub fn how(verb: &str) -> String {
    synopses(verb).join(", or ")
}

/// The options that a command takes, as the usage text names them.
pub fn options(verb: &str) -> Vec<String> {
    let as_in = ["create", "run", "open", "config", "start", "race"].contains(&verb).then(|| usage_of("exec")).flatten();
    let said = usage_of(verb).unwrap_or_default() + &as_in.unwrap_or_default();
    let words = said.split(|c: char| !c.is_ascii_lowercase() && c != '-');
    words.filter(|word| word.len() > 2 && word.starts_with("--")).map(str::to_string).collect()
}

/// Whether an option is followed by a value: the usage text then has what the value is right after it.
pub fn takes_a_value(option: &str) -> bool {
    let after = |at: usize| USAGE[at + option.len()..].strip_prefix(' ').and_then(|rest| rest.chars().next());
    let whole = |at: usize| !USAGE[..at].ends_with('-');
    option.len() > 2
        && USAGE
            .match_indices(option)
            .filter(|(at, _)| whole(*at))
            .filter_map(|(at, _)| after(at))
            .any(|first| first.is_ascii_uppercase() || first == '\'' || option == "--boundary")
}

/// What is said of the first word before a command that is no option of `cardboard VERB NAME`, where there is one.
pub fn odd_word(verb: &str, name: &str, before: &[String]) -> Option<String> {
    let (known, mut is_a_value) = (options(verb), false);
    for (at, word) in before.iter().enumerate() {
        if is_a_value {
            is_a_value = false;
        } else if !word.starts_with('-') {
            return Some(put_dashes(verb, &[&[name.to_string()], before].concat(), at + 1));
        } else if !known.contains(word) {
            return Some(does_not_know(word, verb));
        } else {
            is_a_value = takes_a_value(word);
        }
    }
    None
}

/// What is said of a word that a command does not take.
pub fn does_not_know(word: &str, verb: &str) -> String {
    let options = options(verb);
    match near::of(word, options.iter().map(String::as_str)).filter(|_| word.starts_with('-')) {
        Some(near) => format!("don't know `{word}`; did you mean `{near}`? `cardboard help {verb}` says all it takes"),
        None => format!("don't know `{word}`: {}", how(verb)),
    }
}

/// What is said where a command to run stands without the `--` before it, which is the word at `at`.
pub fn put_dashes(verb: &str, words: &[String], at: usize) -> String {
    let (before, command) = words.split_at(at);
    let before = [&["cardboard".to_string(), verb.to_string()], before].concat();
    let typed = cardboard::record::as_typed;
    format!("put `--` before the command: `{} -- {}`", typed(&before), typed(command))
}

/// What is said where a command has too few words, or too many.
pub fn write_it_as(verb: &str) -> String {
    match synopses(verb).as_slice() {
        [way] => format!("write it as `{way}`"),
        ways => format!("write it as one of these:\n  {}", ways.join("\n  ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_command_is_told_by_itself_and_all_of_it() {
        let run = usage_of("run").unwrap();
        assert!(
            run.starts_with("  cardboard run ") && run.contains("--unpack") && !run.contains("cardboard config"),
            "{run}"
        );
        assert_eq!(usage_of("image").unwrap().matches("  cardboard image ").count(), 7);
        assert!(usage_of("exec").unwrap().contains("--timeout SECONDS"));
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

    #[test]
    fn how_a_command_is_written_comes_from_the_usage_text_alone() {
        assert_eq!(how("fork"), "cardboard fork BOX NEW");
        assert_eq!(how("list"), "cardboard list [--json]");
        assert_eq!(
            how("create"),
            "cardboard create BOX [--agent AGENT [--fresh]] [--image IMAGE [--signed-by KEY]] [--dir DIR [--same-path] \
             [--frozen]] [--git-author] [--cache CACHE]... [--boundary \
             strongest|vm|namespaces|landlock] [OPTIONS]"
        );
        assert!(
            write_it_as("cache")
                .starts_with("write it as one of these:\n  cardboard cache add CACHE --from-box BOX\n  card")
        );
        assert_eq!(write_it_as("fork"), "write it as `cardboard fork BOX NEW`");
    }

    #[test]
    fn an_option_takes_a_value_where_the_usage_text_names_one() {
        let every: std::collections::BTreeSet<String> = USAGE
            .split(|c: char| !c.is_ascii_lowercase() && c != '-')
            .filter(|word| word.len() > 2 && word.starts_with("--") && *word != "--key")
            .map(str::to_string)
            .collect();
        let without: Vec<&str> = every.iter().map(String::as_str).filter(|option| !takes_a_value(option)).collect();
        assert_eq!(
            without,
            [
                "--all",
                "--always",
                "--as-root",
                "--ask",
                "--follow",
                "--fresh",
                "--frozen",
                "--git-author",
                "--git-settings",
                "--help",
                "--json",
                "--left-out",
                "--network",
                "--same-path",
                "--settings",
                "--stay",
                "--stop",
                "--unpack",
                "--version",
                "--with-home"
            ]
        );
        assert!(!takes_a_value("--") && !takes_a_value("--nothing") && !takes_a_value("--mem"));
    }

    #[test]
    fn a_word_that_is_not_taken_is_answered_with_the_one_that_was_meant() {
        assert!(does_not_know("--memroy", "create").starts_with("don't know `--memroy`; did you mean `--memory`? "));
        assert!(
            does_not_know("--colour", "config")
                .ends_with("`--colour`: cardboard config BOX [--boundary strongest|vm|namespaces] [OPTIONS]")
        );
        let words = ["fix", "--memory", "512", "sh", "-c", "ls | wc"].map(str::to_string);
        assert_eq!(
            put_dashes("exec", &words, 3),
            "put `--` before the command: `cardboard exec fix --memory 512 -- sh -c 'ls | wc'`"
        );
    }
}

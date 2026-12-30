//! How each command is written, as `cardboard help` says it and as somebody is told who wrote it otherwise.

use cardboard::near;

/// What is said to somebody who names no command.
pub const SHORT: &str = "\
cardboard: boxes for coding agents, quick to put up and take apart

  cardboard run --image node:24 --of . -- npm test       one command in a box of its own, and nothing left
  cardboard make NAME --image ubuntu:26.04 --of DIR      a box that stays, over a folder that is not written to
  cardboard make NAME --agent claude --of DIR            the same with Claude Code in it
  cardboard in NAME -- COMMAND                           a command in it
  cardboard changed NAME, diff NAME, take NAME           what it changed, as a patch, written into the folder
  cardboard mark NAME, fork NAME NEW, back NAME N        a snapshot, a second box from it, going back to one
  cardboard list, usage, log NAME, drop NAME             the boxes, what they use, what one did, taking it apart
  cardboard machine                                      what this machine has for boxes and what it lacks

`cardboard help COMMAND` says all that a command takes, and `cardboard help` says it of every command.
";

pub const USAGE: &str = "\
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
      programs keep their logins, unless --with-home puts it there. A few keep them in a folder of
      the image that is open to everybody, as `cargo` does in Rust's: what is in one of those is named
  cardboard image push NAME HOST/PATH:TAG
      send an image to a registry, as one part with all that `image save` writes and what the image says of
      itself, for others to fetch by that name. What `docker login` keeps for the registry is shown to it.
      Look first at what the image holds: whoever may fetch it has all of it
  cardboard image save NAME --to FILE|-
      write an image out as an archive of a whole Linux, also one that was made of a box: `image add NAME
      --from FILE` takes it in on another machine, and `docker import FILE NAME`. A box's home folder is not
      in it, and neither is what an image says of itself, such as its variables
  cardboard image list [--json]
  cardboard image drop NAME...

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
    --allow HOST      a way out to this host alone: HOST, HOST:PORT or *.HOST. May be given more than once.
                      '*' is every host by its name, on the ports of the web, and nothing in your own network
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
    option of its own but --env, --seconds and what the first was given too. Each runs to its own end,
    whichever ends first, and Ctrl-C or `kill` ends the one it is sent to. `cardboard stop` ends all
  cardboard start NAME [--called WORD] [OPTIONS] [-- COMMAND [ARG]...]
      run a command in the box and do not wait for it: a server, a long build, or `sleep infinity` to keep
      a box standing for the commands that join it. The options are those of `in`. It reads nothing, what
      it says is kept, and it goes on when this terminal is closed. What could not be started, or was
      over at once, is said here with its exit code. With --called it has a name of its own and joins what
      the box runs already: a database, a server and an agent in one box. Those that have a name end when the
      command that was started first has ended and no `cardboard in` runs any more
  cardboard said NAME [WORD] [--last N] [--follow]
      what the command that was started has said so far, or the last N lines of it. With --follow, also
      what it says from then on, as it says it, until the box's command is over, or with WORD that one.
      Once the command has ended, what it ended with is said on standard error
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
  cardboard drop NAME... [--stop] [--records DIR]
      take boxes apart: what they wrote is deleted, and what they stood on is not touched. With --records,
      the record of each is kept in that folder, as NAME.jsonl. A box that runs a command is left alone, and
      with --stop the command is ended first, as `cardboard stop` does
  cardboard machine [--json]
      what this machine has for boxes, and what to do about what is missing
  cardboard completions bash|zsh|fish
      what that shell reads to finish commands, options, and the names of boxes, images and marks at the Tab
      key. For bash, a line in ~/.bashrc: `eval \"$(cardboard completions bash)\"`
  cardboard mcp
      serve these commands as tools to a program that speaks the Model Context Protocol, over standard
      input and output, until its input ends: an editor or a harness starts it as it starts any such server

An option and its value may also be written as one word: --memory=2048.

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
    let as_in = ["make", "run", "with", "start", "race"].contains(&verb).then(|| usage_of("in")).flatten();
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

    #[test]
    fn how_a_command_is_written_comes_from_the_usage_text_alone() {
        assert_eq!(how("fork"), "cardboard fork NAME NEW");
        assert_eq!(how("list"), "cardboard list [--json]");
        assert_eq!(
            how("make"),
            "cardboard make NAME [--agent AGENT [--fresh]] [--image IMAGE [--signed-by KEY]] [--of DIR [--same-path] \
             [--frozen]] [--git-author] [--cache CACHE]... [--boundary landlock] [OPTIONS]"
        );
        assert!(
            write_it_as("cache")
                .starts_with("write it as one of these:\n  cardboard cache add CACHE --from-box BOX\n  card")
        );
        assert_eq!(write_it_as("fork"), "write it as `cardboard fork NAME NEW`");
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
                "--as-root",
                "--ask",
                "--follow",
                "--fresh",
                "--frozen",
                "--git-author",
                "--git-settings",
                "--help",
                "--json",
                "--network",
                "--same-path",
                "--stay",
                "--stop",
                "--take",
                "--version",
                "--with-home"
            ]
        );
        assert!(!takes_a_value("--") && !takes_a_value("--nothing") && !takes_a_value("--mem"));
    }

    #[test]
    fn a_word_that_is_not_taken_is_answered_with_the_one_that_was_meant() {
        assert!(does_not_know("--memroy", "make").starts_with("don't know `--memroy`; did you mean `--memory`? "));
        assert!(does_not_know("--colour", "with").ends_with("`--colour`: cardboard with NAME [OPTIONS]"));
        let words = ["fix", "--memory", "512", "sh", "-c", "ls | wc"].map(str::to_string);
        assert_eq!(
            put_dashes("in", &words, 3),
            "put `--` before the command: `cardboard in fix --memory 512 -- sh -c 'ls | wc'`"
        );
    }
}

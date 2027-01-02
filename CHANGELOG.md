# Changelog

## Unreleased

**What an agent runs is held further apart from your machine.** A box may have a kernel of its own, and one for an agent has it by itself. A file of
your project can be kept out of a box, and a host opened for your key alone. What would run by itself does not come out of a box unasked.

A kernel of its own:

- **A box may have a kernel of its own,** for code that may be hostile: `cardboard create BOX --boundary vm`. Its commands run in a
  small virtual machine, and that machine runs in a box like any other, so what gets out of the one is still in the other.
  Images, root, marks, forks, `unpack`, limits, the list of hosts, values that stay outside, requests, asking and the audit are as in
  every box, and it may be given more memory and processes while it runs; there is no `--network` for it, and `--allow '*'`, or `'*:*'` for every port, takes its place. It takes a processor that runs virtual machines, and
  `cardboard vm pull` once, which fetches what runs the machine and its kernel. `CARDBOARD_BOUNDARY=vm` creates every box so.
  The kernel is Cloud Hypervisor's Linux, built with a release of cardboard: with IPv6, and without what a box has no use for.
  A cardboard up to 0.1.2 does not know such boxes and would run their commands without the machine: use none on a store that has one.
- **A box for an agent has a kernel of its own by itself,** where the machine can give it one: `create --agent`, and what an agent
  creates through `cardboard mcp`. An agent may write or install bad code without meaning to. What it takes is fetched with the first box
  for an agent, and for `cardboard mcp` by `cardboard vm pull`. Where it can't be had the box is created as before, and cardboard says that it shares your kernel, and why.
  `--boundary strongest` asks for the same for any box, and `--boundary namespaces` for a box that shares your kernel.
- **A box that is there can be given a kernel of its own,** or have it taken back: `cardboard config BOX --boundary vm`, and `namespaces`. It
  keeps its work, its marks, its home folder and its options.
- **The GitHub Action makes a runner ready for boxes with a kernel of their own** where it can run virtual machines, as GitHub's for x86-64 can.
  `kernel: false` leaves that out.
- A box with a kernel of its own gives back what it read of files once its commands have only waited for half a minute. An agent that waited for you held all that
  its last build had read, up to all the memory it may have.
- Boxes with a kernel of their own take next to nothing of the processors while their commands wait, also many of them.

What a box sees, and where it may send it:

- **`--hide PATH` keeps a file or a folder of your project out of a box,** such as `.env`: to the box it is not there, and it stays as it is outside, whatever the
  box has in its place. What was hidden once is hidden from that box for good, and what a link leads to is hidden with it. A box for an agent names the files at the
  top of its folder that look like ones to hide.
- **`--secret-only NAME@HOST` opens a host for your account alone.** It is `--secret`, and no request goes to that host without the value or with another
  key beside it. A package that an agent ran could have sent your code to its own author's account at the host the agent needs. A box for
  an agent that is given such a value, or one with `--secret`, goes without the hosts that only a sign-in needs.
- The documents say how Claude Code works with a key or a token that is not in its box, and that a sign-in made in the box can be read by whatever runs there.
- The documents say how a box reads packages from a registry and can publish none there, with what was tried for npm, pnpm, pip, cargo, go and gem.

What comes out of a box:

- **What a program of yours would run by itself does not come out of a box unasked.** `cardboard unpack` and `run --unpack` left out what
  git runs. They leave out and name the settings of editors and agents too, `.vscode`, `.idea`, `.claude`, `.mcp.json` and others, dev
  containers, the settings of a bare repository, and hooks that lie in the work, such as `.husky` and wherever `core.hooksPath` leads.
  Once you have looked at them, `cardboard unpack BOX --left-out` writes what was left out and nothing else; `--settings` brings them at
  once, and `cardboard diff` names them. `run --unpack` keeps the box where something was left out.
- **A file can't hide what is in it from whoever reads `cardboard diff` on a terminal.** Control characters, and those that turn the direction of a
  line round, are written out as text, in `diff` and in `logs`, which keeps its colours. In a pipe or a file both are as they were.
- **`unpack` could drop a stash of yours from the list of stashes,** in a box held by Landlock or on a `--frozen` copy: where you stashed something and the box,
  which did not know of it, had stashed something too and then ran `git gc`. And where the box had moved a branch and `git gc` had packed it away, a commit of yours on
  that branch hid the box's from you without a word. Both are refused now, as any other branch that went two ways.
- **A copy of a folder could lack a file that was moved in it meanwhile,** as `git gc` moves what it packs: `--frozen`, a box held by Landlock and its marks and forks.
  It was found in neither place, and nothing was said. The folder is gone over again now where any of it was changed.
- In a box held by Landlock, what `unpack BOX MARK` had written into the folder stayed there when the box removed it afterwards and was
  unpacked again. After a commit was amended, that left a branch in the folder at the older commit.

Commands, limits and asking:

- A box for Claude Code may hold 20,480 MB on disk, unless you say otherwise. What watches that looks when the limit could first be reached,
  four times a second only near it, and goes over the files of a box that is far from it every ten seconds, unless the disk has less free by what is left: an idle box with
  many files cost a processor something all the time.
- With `--disk`, a folder that can't be read ends a command after three seconds and not after one: on a slow machine a package that was being
  installed could take as long.
- `cardboard stop` took three seconds now and then where the command ended as soon as it was told to, most often with many boxes stopped at once.
- Commands that run beside each other in a box ask beside each other: the second asking was not shown until the first was answered. Of two limits that are answered for good, the higher is kept.
- A host that a box asked for and was given is there at once. A program that went to it without the proxy could be refused for up to
  a quarter of a second after the yes.
- Where a program opened a connection and had no use for it, as npm does, cardboard said that it did not take the certificate and that its requests were not sent, though
  others had gone. It says so only where none came.
- A command that went over its `--timeout` while others ran beside it in the box ended with 124 and did not say why. It says so.
- A folder in `/tmp` that a command had closed to reading was still there for the next one, which is to find nothing in `/tmp`.

## 0.1.2, 2026-12-30

**Commands have plainer names.** A box is created, opened, taped, unpacked and removed, and the rest is called what other
programs call it. Every old name still works and says the new one on standard error; `cardboard log` alone does not, since
`logs` and `audit` are two things now, and says which is which. A box that an earlier build made keeps working.

| Until 0.1.1 | Now |
|---|---|
| `make`, `drop` | `cardboard create`, `cardboard rm`, and so `image rm` and `cache rm` |
| `in` | `cardboard exec`; `in` stays as a short form of it |
| | `cardboard open BOX`: a shell in the box, bash where it has one |
| `said`, `log` | `cardboard logs`, what a started command printed, and `cardboard audit`, the record of the box |
| `mark`, `back`, `forget` | `cardboard tape`, `cardboard restore`, `cardboard prune` |
| `changed`, `take` | `cardboard status`, `cardboard unpack` |
| `asked`, `answer` | `cardboard requests`, and `cardboard approve BOX N [--always]` or `cardboard deny BOX N` |
| `with`, `machine` | `cardboard config`, `cardboard doctor` |
| `image push` | `cardboard image ship`; `image push` does the same |
| `--of`, `--take`, `--seconds` | `--dir`, `--unpack`, `--timeout` |
| `--called`, `--answer` | `--name`, `--policy` |

- **The tools of `cardboard mcp` are called as the commands are,** and by no other name: `box_create`, `box_exec` for a command in a
  box, `box_run` for one in a box of its own (it was `box_once`, and `box_run` was what `box_exec` is), `box_logs`, `box_tape`,
  `box_restore`, `box_prune`, `box_rm`, `box_status`, `box_unpack`, `box_audit`, `box_requests`, `box_approve`, `box_deny` and
  `doctor`. Of what they take, `with` is `options`, `called` is `command_name`, `seconds` is `timeout`, `answers` is `policy` and
  `take` is `unpack`. A client that was told which tools it may use without asking has to be told again.
- `cardboard help` lists the commands by what they are for, and what the program says is in plainer sentences. The lines of a
  record, the files of a box and what `--json` prints are as they were.
- For a program built on the library, the functions beneath have the new names too, as `boxes::create` and `boxes::remove`.

**What people do with images, packages and projects was held against Docker, by hundreds of tries on hosted runners.** Most of
what follows came of that.

Images and what is installed in them:

- **Images that serve something start in a box,** with `cardboard start BOX` and the settings they ask for: Postgres, MariaDB,
  Redis, Mongo, RabbitMQ, Elasticsearch, nginx, Apache, WordPress and more. An image's own command may write to the box's
  system and listen on the ports below 1024, and root in a box may listen there too. `docs/agents.md` has a database for an
  agent in a box of its own, whose data is saved and forked with it.
- An entry point that becomes another user where it finds itself root and then begins itself again went round for ever in a
  box. It is refused as root, with what to write. As you, it starts.
- **`cargo`, `go` and `gem` work on the images of Rust, Go and Ruby.** What an image opens to everybody, and where it says that
  its data goes and its commands start, is open to a command that is not root, but for a folder that is reached by a link.
  An image that 0.1.1 fetched does not have the last two written down: remove it and fetch it again.
- **`apt-get install python3` works on Ubuntu,** and so does whatever else needs `tzdata`: that package replaces the file which
  says the time zone, and a box had this machine's mounted there.
- **`dnf install httpd` works on Fedora and CentOS Stream,** and so does every other package with a file that may do more than
  its user, such as `iputils`: rpm stopped at such a file, and dnf is told to leave out what a box can't give.
- **A command in a box on an image has a name.** It was a number that the image did not know, so `initdb`, `psql`, `whoami`,
  `ssh` and others stopped. It is `user`, with `/home/user`, as in a box without an image.
- An image whose commands start in a folder that is reached by a link found that folder empty, as Solr's. A box that 0.1.1 made
  so is mended with its next command.
- An image that holds one program and no system, such as `nats` or `hello-world`, can be fetched and started.
- `docs/boundary.md` says why `hostname`, `dig`, `man` and MySQL's server do not start in a box on an image under Ubuntu 26.04,
  which is a matter of Ubuntu's own profiles for them, and what can be done.

Commands and boxes:

- **Commands that run in one box at the same time each run to their own end.** The box, and every command in it, was ended
  when the first command ended, so that of twelve short commands sent at once most were killed. Now whoever waits for the
  first is let go when it ends, and the box goes on until the last has ended. Ctrl-C, `kill` and `--timeout` end the command
  they are for and not those beside it. `cardboard stop` ends all, and each has ten seconds to end by itself. A command that
  was started with a name still ends with the box.
- A command that joins a running box may be given the options that the first was given: two calls at once with `--network` each
  were one call and a refusal. With no command it runs the image's own or a shell, where it failed. It finds its terminal by a
  name, which `tmux`, `screen` and `gpg` want. One that is stopped takes the processes of its group with it, and one that comes
  at the moment when the box ends starts in the box by itself.
- **`--allow '*'` opens every host by its name,** on the ports of the web: with nothing to install, where `--network` wants
  `pasta`, with your own network closed, and with each host in the record. It goes together with `--secret`.
- **Programs find the box's limits** where they look for them, at `/sys/fs/cgroup`: Java, Node and Go took the whole machine's
  memory for theirs and were ended at the box's limit. The processors are at `/sys/devices/system/cpu`, without which MongoDB
  did not start.
- A box goes by its own name: the box `fix` is the host `fix`, that name leads to the box itself, and a shell on a terminal
  shows it. It was this machine's name before, which often has its owner's in it, and led nowhere.
- A command that can't be started says why: that there is no such program in the box, that what starts it is missing, that it
  may not be run, or that it is for another machine. The last two end with 126, as in a shell, where they ended with 127.
- A box without an image starts on a machine whose `/bin` is a folder of its own and not a link into `/usr`, as Alpine's.
- With `--network` on Ubuntu, what `cardboard exec` runs ends at once where the process that holds the box is killed outright,
  and not when somebody next uses the box.
- Of several `cardboard create` or `fork` for one new name at the same moment, one makes the box and the others say so. They
  wrote over each other, and each said that it had made it.
- A command that came in the instant in which another began, in a box held by Landlock, found no `/tmp` and ended with 125.
- `cardboard create --frozen` and `--boundary landlock` copy a folder in which something vanishes meanwhile, as beside an editor
  or git's own tidying: they go over it again for what came in its place. They stopped with an error.
- A box whose folder is not there any more says so. It showed an error of bubblewrap's and ended with 1, as a command might.

At the keyboard:

- `cardboard completions bash`, `zsh` and `fish`: commands, options, boxes, images, marks and what else fits are finished at
  the Tab key.
- What is written wrong is answered with what was meant: `--memroy` with `--memory`, `cardboard ps` with `cardboard list`,
  the name of a box that is not there with one that is, and a command without the `--` before it with the whole line as it
  should be. A command that was given too few words says how it is written.
- An option and its value may be one word, `--memory=2048`, and `cardboard version` and `-V` are `--version`.
- On a terminal, fetching an image shows how much of it has come.
- `cardboard logs` says on standard error what a started command ended with, or that it still runs where it has said nothing,
  and `cardboard stop` what the command that it stopped ended with. `box_logs` and `box_stop` say the same.
- `cardboard start` looks a tenth of a second longer whether the command goes on, and so says of one that fails at once what
  it ended with, where it mostly said `started`.
- `cardboard list` says whether a box runs a command. A list that has nothing in it says so, and what fills it, on standard
  error; with `--json` it stays empty.
- `cardboard rm BOX --stop` ends what the box runs first, `cardboard image rm` takes several names in any order, and
  `rm`, `image rm` and `cache rm` say what they did.
- `cardboard doctor` has a line for `pasta`, and `image add` from a file that is no archive says that it is none.
- A word that is not text in UTF-8 is refused with a sentence and not with a crash, and `--cpus` and `--processes` say
  what they take where the kernel would not take what was given.

Around it:

- This repository is a GitHub Action: `uses: JaeMinBird/cardboard@TAG` installs the latest release, or the one that `version`
  names, and makes a Linux runner ready for boxes, those with `--network` too.
- A tool call of `cardboard mcp` is answered when its command ends, though something it left behind holds its output open.
- The record says of a command that may ask for hosts and was given none that it has a way to no host yet.
- A release is rehearsed on ten Linux systems with nothing prepared on them.

## 0.1.1, 2026-12-30

Update if you use images from more than one registry: 0.1.0 could take one for another. The command that installs
cardboard also updates it.

- `make` and `run` no longer take an image of the same last name from another registry for the one that is named: with
  `small:1` here from one place, `--image other.example/small:1` says so and names what fetches the other.
- `cardboard image pull IMAGE --signed-by KEY`, and the same with `make` and `run`: the image is taken only if it was signed
  with `cosign sign --key` by whoever has the other half of the key, and nothing of it is fetched otherwise. Both ways in
  which cosign keeps a signature are read. Signatures made by a sign-in and not with a key are not checked yet.
- Each archive of a release is signed as made by this repository's release workflow; `SECURITY.md` says how to check it.
- `cardboard mcp`, after Claude Code did a whole task with nothing but its tools: the hints that come with an answer name a tool
  where there is one, a call that has nothing to show says what it came to, box_said says whether the command still runs,
  and the descriptions say where the folder is, how a file is written, and that a fork and a race seal a mark.
- The record of a race says how many ways passed in all. It counted the first alone.
- `cardboard machine` says when no box can lie in the store that is used, as in a container without a volume.

## 0.1.0, 2026-12-30

The first release: sandboxes for coding agents on Linux, with no daemon and no root. A box holds a command's files,
processes, network and limits, is marked, forked and gone back in within milliseconds, and hands its work over only when
you take it. Start with the [README](https://github.com/JaeMinBird/cardboard#readme). It limits the damage of mistakes
and is not made for code that was written to break out: no one has searched it for ways out as an attacker would.

What follows is what was built and put right on the way here, newest first. cardboard began on 2026-12-27 as a
crate in another project's repository and has been a repository of its own since 2026-12-28.

- `--network` works again where AppArmor holds `pasta` to its profile, as on Ubuntu 26.04: `pasta` may start only what
  lies in `/usr/bin` and `/bin`, and cardboard is now started through a shell there.
- Alpine's packages run their scripts in a box on Ubuntu 26.04. Its package manager runs them from memory, which Ubuntu's
  AppArmor profile for bubblewrap refuses; it is told so when it asks for the memory now, and writes a file instead.
- git works in a box held by Landlock on a machine that has an `/etc/gitconfig`. Such a box may not read that file, which
  git took for an error; it is told now to leave the machine's own settings out, as in any other box.
- A release file has the licenses of all that is in the program, and the source of the bubblewrap it carries is beside
  it.
- **A way out of a box is closed: `cardboard take` and `run --take` leave out what git may run or be set by,** and say so:
  hooks, `.git/config` and the like, which a box could write and your next `git` command ran outside it. Where a
  repository would be in pieces without them, as in a rebase that is not over, nothing is written. `--git-settings`
  takes all of it.
- `cardboard take` no longer takes a branch off commits that you made in the folder meanwhile and that the box does not
  know of: it writes nothing and says so. It deletes no commits and no worktree of yours where the box ran `git gc`,
  and out of a box held by Landlock it brings again what your own `git gc` cleared away since the last take. A repository
  with submodules that the box fetched into a folder of the work is taken as files, without its `.git`.
- `cardboard take` out of a `--frozen` box also undoes in the folder what the box undid since the last take. It said that
  nothing had changed. A file that you changed meanwhile stays. After `cardboard back` it does so where the box gave the
  folder nothing of git's.
- What a box changed is told sooner where there are many files: a folder is looked up once, and not once for each file.
- The record says what a host answered to a request that is read: a line `answered` with the number, as 200 or 404. Each
  answer is followed to its end, so that a box can't pass a part of one off as another.
- **`cardboard make NAME --cache npm` shows a cache of packages that boxes share,** and `cardboard cache add npm --from-box
  NAME` puts what one box fetched into it for all, so that the next box has it at once and without a network. A box can't
  change what others read. `cardboard cache list` and `cache drop` are about them, and `cardboard disk` counts them.
- **`cardboard race NAME --ways N -- COMMAND` tries a command several ways at once** and keeps the first that passes. The box
  is forked for each way, which copies nothing, `--check LINE` says in each box whether it passed, and the others are
  told to end and are taken apart. `--all` lets every way go on and keeps them all. In a box `CARDBOARD_WAY` is the way's
  number. `box_race` is the same for an agent.
- **A box needs no systemd.** Where a machine has no cgroup to give, a box in namespaces runs too, and cardboard itself
  looks after its memory and its processes, four times a second. Boxes held by Landlock had no such limits there and
  have them now. `CARDBOARD_CGROUP=none` asks for that anywhere.
- `cardboard log NAME --follow` and `cardboard asked NAME --follow` go on with each line of the record and each asking as
  it comes, so that a program that drives a box need not ask again and again.
- `cardboard usage` says what each running box uses: memory and processes beside what it may have, processor time and disk.
  `box_usage` is the same for an agent.
- `cardboard image push NAME HOST/PATH:TAG` sends an image to a registry, also one that was made of a box, for others to
  fetch by its name.
- `cardboard disk` says what each box and each image takes on disk: what goes with it when it is dropped, and what others
  are made of too.
- `cardboard start NAME --called WORD` gives a started command a name of its own and lets it join what the box runs
  already, so that a database, a server and an agent run in one box. `said NAME WORD` and `stop NAME WORD` are about it.
- The record leaves out the values of variables that a box is entered with, as `docs/record.md` says it does. It had them.
- `--disk` counts what was installed in a box since its last mark too. Root in a box could fill the disk past it.
- In a box without a cgroup the command does not begin when cardboard's process that keeps the box was killed while the
  box was being put up. It went on with nobody to end it, as it still may with `--network`.
- `cardboard stop NAME WORD` gives a command in a box held by Landlock ten seconds to end, as in any other box.
- `--disk` no longer ends a command for a folder that can't be read at one instant, as folders are while a package is
  installed. Where one stays so for a second, the command is ended as before, and what is said names that reason.
- A command that starts several boxes one after the other, as `make --agent` does, says so when the program was replaced
  meanwhile, as by an update, and says to run it again. It ended with an error of bubblewrap's that named a file.
- What went wrong is said with nothing in it that a terminal acts on, also where a box chose the name of a file.
- `docs/risks.md` says which kind of box is for which risk, what comes out of a box, and what nobody has looked at.
- What makes a sandbox is started with a plain `PATH`. A program in a box could read yours, and with it which programs
  are installed on this machine and what your user is called.
- Each line of a box's record has the checksum of what came before. `cardboard log NAME --check` holds them against each
  other and prints the last, and `--check SUM` says whether everything up to a checksum that was kept is as it was.
- `cardboard drop NAME --records DIR` keeps the record of a box that is taken apart, and `cardboard log --file FILE`
  reads it.
- Where a box can't be held by namespaces, `cardboard make` says so and puts none up, in place of the first command in
  it, names `--boundary landlock` where that would do, and ends with 3.
- `cardboard help COMMAND`, or `--help` after a command, prints what that one takes, and `cardboard` alone the few
  commands to begin with.
- `cardboard --help` prints what every command takes, and `cardboard --version` the version.
- `cardboard image pull IMAGE [--as NAME]`, `image add NAME --from DIR|ARCHIVE|-`, `image list`, `image drop`. An image is
  fetched by its name from its registry. Its parts are fetched and unpacked at the same time, each in a sandbox
  that can write to that part's folder alone, held against its checksum as it goes by, and kept once under that
  checksum. A registry that is busy is asked again, for about two minutes.
- An image that its registry hands out to one name alone is fetched with the name and password that are kept
  for that registry: in Docker's settings (`docker login`), in Podman's (`podman login`), with the keeper of
  passwords that Docker's settings name, or in the variable `DOCKER_AUTH_CONFIG`. They are shown only once the
  registry has refused what it hands out to anyone, never in the clear to another host, and never on a command
  line. Nothing of them is kept in the store.
- `cardboard make NAME [--image IMAGE] [--of DIR]`: a box, with the image's system at `/` and the folder at
  `/work`, each under a layer of the box's own. An image that is not here is fetched.
- `cardboard in NAME [OPTIONS] [-- COMMAND]`: a command in the box, as you or with `--as-root` as root over the
  box's own system, which installs with apt, apk and dnf. Without a command, the one the image names, or a shell.
  The image's variables are the command's, but for `HOME`, which is the box's own home folder. A second `in`
  joins a running box.
- `--network`, `--allow HOST`, `--request 'METHODS HOST/PATH'` and `--secret NAME@HOST`: what a box may reach, held
  outside it.
- `--memory`, `--processes`, `--cpus`, `--disk`, `--env`, `--tool`.
- `cardboard mark`, `fork`, `back` and `history`: what a box wrote is sealed by a rename as a layer that is never
  written to again, a second box stands on the same layers, and a box goes back to any mark with nothing lost.
- `cardboard make NAME --of DIR --same-path`: the folder is shown at the path it has on this machine, in place
  of `/work`, and commands start there, so that a path an agent or an editor holds means the same file in the box.
- Standard input and output of `cardboard in` are the command's alone, which is now tested: an agent or an MCP
  server that speaks over them is started as `cardboard in NAME -- PROGRAM`.
- `cardboard log NAME [--json]`: one record of what a box did, kept outside it as lines of JSON. That it was put
  up, each command with its words, how it ended, what it used, the hosts it asked for and the values that were
  put in, each mark with the files it sealed, each fork and each going back. No command runs that could not be
  written into it.
- `cardboard in NAME --ask`: a command in the box asks for a host it was not given, with
  `cardboard ask host HOST[:PORT] [--why WORDS] [--wait SECONDS]`, and waits. `cardboard asked NAME [--json]`
  lists what is asked and `cardboard answer NAME N yes|no` answers it. A yes adds the host for as long as the
  box's command runs. No answer is a no, and every asking is in the record.
- In a box that is entered with `--ask`, a host that a program tried to reach and was refused is asked for by
  that alone: `cardboard asked` lists it with a number, as tried and not asked for, and a yes or an `always`
  opens it for the next try. Nobody in the box waits for it. So a program that knows nothing of asking, and one
  that asks for a name's address without a proxy, is seen out here while it runs and not only in the record
  afterwards.
- `--answer ANSWER`, on `cardboard in`, `make` and `with`: an answer given beforehand, so that nobody is asked.
  `yes host HOST` and `no host HOST`, with a host as `--allow` takes one or `*` for every host, answer a host
  that is asked for or tried; `yes memory MB`, and so for processes, disk and cpus, gives up to so much; `no
  host`, `no memory`, `no request` and `no value` refuse all of a kind, and `no` everything. The first that
  names what is asked for holds, a command's own before the box's, and what none names is asked as before. A
  yes to a host is for the ports it names, 80 and 443 where it names none; a no to a host is for every port of
  it; `*` is every name, and an address is given only by a yes that names it. A hundred hosts at most are given
  to one command this way. The record says `beforehand` for who decided. `box_run` and `box_start` of the MCP
  server take `answers`.
- A host that is written as one number, or with numbers to the eight or the sixteen, is no host, on a list of
  hosts or in an answer: a resolver would read it as an address, and nothing would know it for the same host
  as that address written with dots. An address with colons is kept in one spelling however it was written.
- `cardboard answer NAME N always`: a yes that holds for the box. What was asked for, a host, a request or a
  higher limit, is added to what the box is entered with by every command from then on, as `cardboard with NAME`
  says. The use of a value is given to one command alone, and `always` is refused for it. `box_answer` of the MCP
  server takes `always`. What is kept is written down by the program that runs the box's command and held
  against what a command takes first, and `cardboard answer` says how that went.
- `cardboard answer` refuses an asking that a command left which is over: nobody is there to be given anything.
- A list of hosts takes no name that begins with a dash, and nothing with a colon in it that is no address.
  `cardboard with` and `cardboard list` print what a box is entered with as it would be typed again in a shell.
- `cardboard changed NAME [FROM [TO]]` lists the files a box added, changed and deleted, since it was put up or
  between two marks, and `cardboard diff NAME [FROM [TO]]` writes the same for its work as a patch that
  `git apply` and `patch -p1` take in your folder.
- Every request to a host whose requests are read has a line in the record: its method, its host and its path
  up to a `?`, which values were put in, and the status it was refused with when it was not sent on.
- In a box that was entered with `--ask`, `cardboard ask request 'METHODS HOST/PATH'` asks for one kind of request
  to a host. On a yes that request may be made, and anything else to the host is answered with 403. A box that
  may ask is set up from the start of its command to have its requests read, where the machine has a list of the
  authorities it trusts. A host that is under rules is no longer said to be on the box's list when a command asks
  for it as a whole.
- A layer that was just made, by a mark, by laying marks together or as a frozen copy, could be cleared away by
  a `cardboard drop` of another box that ran at that moment, before its own box had written it down. Whoever
  makes a layer known and whoever clears layers hold one lock for that now. A frozen copy is made under another
  name until it is whole. What a clearing could not remove, and a copy whose maker is gone, go at the next one.
- `cardboard make --of DIR --frozen` refuses a folder that holds cardboard's own store.
- `cardboard take` removes a folder that the box removed from the deepest folder up and only while each is empty,
  so a file that is written into it at that moment stays.
- A mark that could not be written down, on a full disk for one, or that was stopped midway, left what the box
  had written in a layer that no box knew, which the next `cardboard drop` cleared away. A box now notes which
  layer a mark is moving its work into before anything is moved. A layer that is so noted is not cleared, and
  what was moved is put back: at once when the mark fails, and before the box's next command or mark when the
  mark was stopped.
- `cardboard said NAME --follow` goes on printing what a started command says, until the box's command is over.
- What a command that was started with `cardboard start` says counts as what its box holds on disk, so a box with
  `--disk` can't fill the machine's disk by what it prints.
- `cardboard asked NAME --wait SECONDS` comes back as soon as the box's command asks for something, or after that
  long, or when the command is over. `box_asked` of `cardboard mcp` takes `wait`.
- `cardboard ask disk MB` and `cardboard ask cpus N` ask for more disk and for more processor time, as memory and
  processes are asked for. A box that was given no limit on either is told so.
- A request with an `Upgrade` line to a host whose requests are under rules is answered with 403 and not passed
  on: after it, what followed on the connection was read by nobody and held against no rule. A rule is written
  back with an IPv6 address in brackets, and holds nothing that moves a terminal.
- `cardboard port NAME PORT --stay` says where it listens and is over, and the port stays until the box's command
  ends. As a tool of `cardboard mcp` it is `box_port`.
- `cardboard changed` names a folder of the work for itself where no file names it: an empty folder that the box
  made, and a folder that it removed, each with a `/` at its end. `cardboard take` makes the one and removes the
  other, unless it holds a file by then that the box did not have. `cardboard diff` says that a patch carries
  neither.
- `cardboard make NAME --of DIR --frozen`: the box stands on a copy of the folder as it is now, and what is
  changed in the folder afterwards is not seen in it. The copy is a layer that a fork shares. It shares what the
  files hold with the folder where the file system can do that, and is a whole copy where it can't.
- `cardboard start NAME [OPTIONS] [-- COMMAND]` runs a command in a box and does not wait for it, with the
  options of `in`: a server, a long build, or a box kept standing for the commands that join it. What it says is
  kept, and `cardboard said NAME [--last N]` prints it. `cardboard stop NAME` ends the command a box is running,
  however it was started: it is told to end and has ten seconds. As tools of `cardboard mcp`: `box_start`,
  `box_said` and `box_stop`.
- `cardboard in NAME --ask --offer NAME@HOST` offers a value: the box holds a stand-in, and the value is put in
  and its host reached only once a command has asked with `cardboard ask value NAME` and was told yes. The box
  names no host, and a variable that was not offered is asked of nobody.
- In a box that was entered with `--ask`, `cardboard ask memory MB` and `cardboard ask processes N` ask for a
  higher limit. On a yes the limit of the running box is raised.
- A stop that is sent to `cardboard in` is passed on to the command, which has ten seconds to end by itself
  before everything in the box is ended. A second stop ends it at once. It used to be ended at once.
- `--json` on `list`, `history`, `changed`, `image list` and `machine`, as on `log` and `asked`: one JSON object
  in a line for a program to read.
- A box has as many marks as are made. When it would stand on more layers than one mount takes, its older marks
  are laid together as one layer to stand on, and each can still be gone back to. What bounds a mount is the
  length of the line of text it is handed, about fifty layers in a store under a home folder, and not the hundred
  layers that were counted before: a box with fifty marks did not start.
- `cardboard take NAME [FROM [TO]] [--to DIR]` writes a box's work into its folder or into another: what a
  patch carries and what it does not. Nothing is written through a link.
- `cardboard mcp`: the commands as tools for a program that speaks the Model Context Protocol, over standard
  input and output. It speaks the revision of 2026-07-28, which has no handshake, and the ones before it, which
  begin with one.
- A command in a box that works on no folder of yours starts in the folder its image names, as it does in a
  container. It is made where the image does not have it.
- Found by a second reading of these changes, and fixed before any release: raising a limit could end the box
  it was raised for, and a number too large to count in bytes could lower it; a box could ask for this machine's
  own `localhost`; a port given later to a host that had its address was not listened on; a file name with a
  line break in it could write lines of its own into a patch; a stop from a terminal ended a box at once; a
  socket in a mark brought back the file it hid when marks were laid together, and a file its owner had closed
  to reading stopped them from being laid together; a command without values found its system's list of
  authorities empty after a command with one.
- `cardboard port NAME PORT [--at PORT]` passes connections from a port of this machine, at 127.0.0.1, on to a
  port in the box, for as long as the box's command runs.
- A box's home folder is sealed by a mark, stood on by a fork and brought back by going back, as its work and
  its system are. It was one folder for the life of the box, and a fork began with an empty one.
- `cardboard list`, `drop`, `machine`.
- `cardboard make NAME [--of DIR] --boundary landlock` puts up a box that stands in no namespace, for machines
  that forbid them: on this machine's programs and a whole copy of the folder, held by Landlock, by a filter that
  refuses what namespaces would have held, and by cardboard itself, which answers from outside the calls about a
  file's mode, owner, times and watches that Landlock does not hold. Where a program can have no listener for its
  calls, as in WSL 2, those are refused, and `CARDBOARD_CALLS=refused` asks for that anywhere. `changed`, `diff`
  and `take` tell what the box changed since its copy was made, by what was written down of the copy then, and
  leave alone what became of the folder meanwhile, also when the work is taken a second time. Such a box has no
  image and no network yet. `cardboard machine` says whether this machine can hold one and which way
  its calls go.
- A box that is held by Landlock runs where no cgroup can be had, which is the inside of most containers: as
  root in a Docker container it starts, and `cardboard machine` says that it can. Its copy of the folder is made by cardboard
  itself and as whoever makes it, so that root, having given up its rights, can write to it, and so that it is
  made the same where `cp` is BusyBox's.
- A box that is held by Landlock is marked, forked and gone back in. It stands on no layers, so its mark is a
  whole copy of its work and its home folder, going back gives it a copy of what a mark holds, and a fork begins
  with a copy of what its box holds. What changed between two marks is told by what each holds. How such a box
  began is kept by its first mark, which is taken whatever the box holds, and `cardboard back NAME 0` says so.
- `cardboard make --git-author` gives a box the name and the address that git has for you, as variables for
  every command, so that commits made in the box carry them. Nothing else of what git is set up with goes in.
- The record says `watched` of a command whose memory and processes cardboard looked after, where a box ran with no
  cgroup.
- `box_make` of the MCP server takes `with`: what the box is entered with by every command.
- The copy that `cardboard make --frozen` stands a box on is made by cardboard itself, and no longer by `cp` with
  options that only GNU's has. It carries files, links, folders and pipes with their modes and times, and not
  that two names were one file, nor extended attributes.
- A command in a box that is held by Landlock has a warden over it, from Landlock's sixth version on: its parent,
  under a lock of its own, which ends everything the command started with one call when the command is over,
  when it is told to, and when cardboard itself is gone. Nothing of the command's can signal it. Before, a box
  with no cgroup could be outrun by a process that starts others quickly, and what a box had started lived on
  when cardboard was killed.
- `cardboard make NAME --agent claude` puts a box up with Claude Code in it: on the image it needs, entered with
  the hosts it talks to and no other, and with the agent, git and ripgrep installed, each fetched from where it
  comes from and no other host. Another agent is described by a file, which `--agent FILE` takes.
- What `--agent` installed is kept as an image, and the next box for the same agent has it at once. `--fresh`
  installs it anew. Nothing of yours, no folder and no variable, is in the box while an agent is installed.
- A file that describes an agent can go on from another with `"on"`: from `claude`, or from a file beside it. A
  project checks one in, and everybody who works on it has the same box with `cardboard make NAME --agent FILE`.
- `cardboard image add NAME --from-box BOX [--with-home]`: an image of what a box's system holds, which stands on
  the layers the box sealed. Nothing is copied. The box's work is not in it, and its home folder only when asked.
- `cardboard make` takes every option of `cardboard in`, and the box is then entered with them by every command:
  its hosts, its limits, its variables. `cardboard with NAME [OPTIONS]` says what a box is entered with, or sets
  it. What a command is given besides comes on top, and a fork is entered with what its box is.
- A command in a box that is held by Landlock gives up every right in the kernel before it starts. Started by
  root, as in most containers, it kept root's.
- `cardboard take` no longer takes a file away where the box left a pipe, a socket or a device in its place, which
  it writes nowhere.
- A command that joins a box in the moment the box's own command starts waits until that one runs, always. It could
  take a process that was becoming another program for one that had, and then ran with no way out.
- With `--network` a box reaches all that this machine does but the addresses at which a cloud tells a machine its
  secrets (`169.254.169.254` and its like): an agent on a hosted machine could take that machine's own credentials.
- `--answer 'yes request METHODS HOST/PATH'`: a request that a command asks for is given without anybody being asked,
  that one and any that is part of it. `no host HOST` refuses requests to that host too.
- `cardboard forget NAME N` gives up every mark of a box but N and those that came from it, and deletes what only they
  held. A box that lived for days kept everything it had ever sealed.
- `cardboard image save NAME --to FILE|-` writes an image out as an archive, also one that was made of a box, for
  `cardboard image add` on another machine or for `docker import`.
- **A way out of a box is closed.** A file or a folder that the program which starts `cardboard` had open, and had not
  marked as its own, was open in the box: through a folder, a command could read and write what is outside. Nothing but
  the command's input and its two outputs is handed on now. Boxes with `--network` and boxes held by Landlock were not
  affected.
- An image that is fetched from now on has the modes the image gives its files: `/tmp` is open to all. Write bits for the group and for others
  were taken off, as this user's own habit for new files has it. What an image would have run as its owner does not.
- A box whose older marks were laid together could list a file that was not there: something that had been deleted, in
  a folder of which nothing lay below.
- `cardboard changed`, `diff` and `take` say that something of the box's work can't be read, where the box closed it, and
  what opens it. What was in such a folder was left out without a word.
- What a box deleted from your folder stays deleted when its marks are laid together while your folder does not have the
  folder it was in, as on another branch.
- An image has what lies in its folders called `dev`, other than the one at its top. All of it was left out when an
  image was fetched or taken in from an archive. An image that is here already stays as it is, and so
  does every box on it: `image pull NAME --as ANOTHER` fetches it anew, and one from an archive is taken in again under
  another name. The two share nothing on the disk.
- `cardboard diff` writes a patch as git does: with files that hold nothing, with links, and with whether a file may be
  run. A folder that had become a file could not be patched where an empty file was in it.
- `cardboard take` from a box held by Landlock takes a folder out that the box replaced by a file or a link: it was
  refused every time. And a folder that a box had removed before a mark and made again after it no longer keeps, in
  your folder, the empty folders that were in it. Both were found by a script that does things to files at random and
  holds what is taken out against what the box sees.
- `cardboard take` lays every file ready in the folder before any is put in its place, so that what can't be written
  leaves the folder as it was. It deleted and wrote one file after the other before.
- `cardboard run [--take] [OPTIONS] -- COMMAND`: one command in a box that is put up for it and taken apart after it.
  With `--take`, what it changed is written into the folder when it ended with 0, and nothing when it did not. The
  MCP server has it as `box_once`.
- `--seconds N`: how long a command may take. It is told to end then, has ten seconds to, and `cardboard` ends with 124.
- A command in a box starts and ends in a fifth of the time it took. cardboard asks the user's systemd for a cgroup
  over its socket, where it started `systemd-run` and was then started again by it, and it starts bubblewrap to
  learn its version once and not with every command. Where the socket gives no answer, `systemd-run` is used.
- Under `--request`, and to a host that a value is for, a request is read more strictly. A second request could be
  hidden from the rules behind a line feed among the lines after a body in pieces, and be read by a server that ends
  lines there. Signs that some servers take for a space are refused in every line, and so are a body in pieces in
  HTTP/1.0, a piece that does not end where it says, and lines such as `X-HTTP-Method-Override`.
- A rule with several `*` in its path is held against a path in one pass. A box could keep a processor outside its
  limits busy for hours with one long path.
- A name on a list of hosts that leads to an address of this machine on its network is refused, as one that leads to
  its loopback is, and so are the addresses at which Azure, Alibaba, Oracle and, in IPv6, Amazon and Google tell a
  machine its secrets. A host that is open by `--answer 'yes host *'` alone is not followed into a private network.
- A command in a box entered with `--ask` is over when it ends, and not up to a fifth of a second later.
- A box that is written down as running while nobody holds it has what is left of its sandbox ended by whoever
  next asks after it.
- A filter on calls in every box, and every place a box mounts something made real in its own top layer first, so
  that a link in an image decides nothing.
- The sandbox is a library too, `cardboard::sandbox`, which shaketable's copies and checks run in.

Changed when it became a repository of its own: `CARDBOARD_BWRAP` and `CARDBOARD_BWRAP_USE` are what
`SHAKETABLE_BWRAP` and `SHAKETABLE_BWRAP_USE` were, and the stand-in for a value is spelled
`cardboard-stand-in-...`.

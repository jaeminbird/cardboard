# An agent in a box

A box is made to be the place an agent itself runs. The agent, the tools it starts and the servers it talks to
are then all in the box and behind [the gate](gate.md), and none of them runs on your machine outside it.

```console
$ cardboard create fix --image node:24 --dir ~/code/app --same-path --allow api.example.com
$ cardboard exec fix -- agent "Fix the failing test"
```

## A box with the agent in it

```console
$ cardboard create fix --agent claude --dir ~/code/app
fix: git and ripgrep, from Debian
fix: Claude Code, from npm
created: fix
cardboard exec fix -- claude
$ cardboard exec fix -- claude
```

`--agent` creates a box for an agent that cardboard knows, with the agent in it. One is known so far: `claude`,
which is Claude Code.

- **It has a kernel of its own** where this machine can give it one, since an agent may write or install bad code without
  meaning to: it runs in a small virtual machine, [inside a box like any other](boundary.md#a-box-with-a-kernel-of-its-own). What
  that takes is fetched with the first such box. Where it can't be had, as where there is no `/dev/kvm`, or with `--network`, cardboard
  says so, and the box shares your kernel. `--boundary namespaces` asks for that. An agent's box from before is given a kernel by `cardboard
  config BOX --boundary vm`, after `cardboard vm pull` once, and keeps the sign-in.
- **The image** is the one the agent needs, unless you name another with `--image`.
- **Your folder is there with all that is in it,** a `.env` with your keys too, and a package that the agent installs can read what the agent can.
  `--hide .env` keeps a file or a folder out: to the box it is not there, in every kind of box. It stays as it is in your folder,
  also where the box makes one of its own by that name, which `status`, `diff` and `unpack` then leave out and say so.
  What was hidden from a box once, and be it for one command, is hidden from it and its forks for good; what a box has changed already can't be hidden from it any more, and a
  box held by Landlock has a copy of all that was not hidden when it was created. What a link in the folder leads to is hidden with it, also where you lead it
  elsewhere later, which the next command says. On a disk that takes a name for the same in capitals, `--hide` wants a `--frozen` box. Files at the top of the folder that look
  like such are named when an agent's box is created. What git keeps of a file is in `.git`, and is not hidden with it, and git in the box takes the file for deleted: you are told where that is so.
- **The options the box keeps** are the hosts the agent talks to and no other, and the room it needs. For
  Claude Code: `api.anthropic.com`, and for the sign-in `claude.ai`, `claude.com` and `platform.claude.com`, 4,096 MB, 1,024 processes, 20,480 MB of disk,
  and the two variables that switch off its updates and what it sends that it does not need to. What you give
  besides comes on top, and `cardboard config BOX` shows or sets all of it afterwards.
- **What is installed** is fetched from the hosts it comes from and no other, each thing by a command of its own.
  Nothing of yours is there while that runs: no folder, no variable, no value.
- **It is installed once.** What was installed is kept as an image, which `cardboard image list` names, and the next
  box for the same agent stands on it and is there at once. `--fresh` installs it anew, for a later version, and
  the image from before is removed with that if no box stands on it. `cardboard restore BOX 0` brings a box back to having the
  agent and nothing more.
- **You sign in yourself,** in the box, the first time you start the agent. What it is given lies in the box's
  home folder, which is the box's own and goes with its marks and forks. Whatever runs in the box can read it there; see
  [below](#an-agents-key-that-stays-outside) for a way in which it is not in the box at all.
- **Who you are to git is not in the box unless you say so.** An agent that commits needs a name and an address,
  and `--git-author` gives the box yours: the two that git has for you in the folder, as variables for every
  command, and nothing else of what git is set up with. No key, no token and no other setting goes with them.
  Without it the box knows nothing of who you are, and an agent makes something up or fails to commit.

### An agent's key that stays outside

An agent runs what packages bring along, as itself. What it signed in with in the box is a file that they can read too. A key or a
token that you give with `--secret` is not in the box: the agent holds a stand-in for it, and the real one is put into its requests on
their way to that host and no other.

```console
$ read -rs CLAUDE_CODE_OAUTH_TOKEN && export CLAUDE_CODE_OAUTH_TOKEN   # what `claude setup-token` gave you, or ANTHROPIC_API_KEY
$ cardboard create fix --agent claude --dir ~/code/app --secret-only CLAUDE_CODE_OAUTH_TOKEN@api.anthropic.com
$ cardboard exec fix -- claude -p 'fix the failing test'
```

With `--secret-only` the agent's host takes no other key either, so what runs in the box can't use
[somebody else's account there](gate.md#a-host-for-your-account-alone) by a line of a request or its address, and the hosts that only a sign-in needs, such as `claude.ai`, are not
opened. Where your shell has such a
variable and the box is created without it, cardboard says so. The box keeps the option and not the value, so each command takes it from your variables. A program in the box can still make requests with it
for as long as a command runs, and `cardboard audit fix` has each of them. This was tried on 2027-01-02 with values that are nobody's:
`claude -p` sent the stand-in for either variable in every request it made, the value was put in, none was held back, and the host refused it as an
invalid one. With a real one, and in the agent's own full screen, it was not tried.

### An agent of your own

Another agent is described by a file, and `--agent ./mine.json` takes it:

```json
{
  "image": "node:24-slim",
  "with": ["--allow", "api.example.com", "--memory", "2048"],
  "steps": [
    {"what": "the agent, from npm", "from": ["registry.npmjs.org"], "as_root": true,
     "run": ["npm", "install", "--global", "example-agent"]}
  ],
  "then": "cardboard exec {name} -- example-agent"
}
```

A file can go on from another, with `on`: from an agent that is known, or from a file beside it. A project that has
such a file checked in gives everybody who works on it the same box, with one command:

```json
{
  "on": "claude",
  "with": ["--request", "GET,HEAD registry.npmjs.org/*", "--memory", "8192"],
  "steps": [
    {"what": "a compiler", "from": ["deb.debian.org"], "as_root": true,
     "run": ["sh", "-c", "apt-get update -qq && apt-get install -y -qq gcc make"]}
  ]
}
```

```console
$ cardboard create fix --agent ./cardboard.json --dir .
```

Hosts that the agent talks to for a sign-in alone are named apart, with `"signs_in_at": ["example.com"]`: a box that is given a key for the agent
goes without them. `"keys": ["EXAMPLE_API_KEY@api.example.com"]` names the variables that it takes a key from. The box has what both install and the options of both. The image is the first file's unless the second
names one, and so is the line that says how to start the agent. What each installs is kept by itself, so that a
second project on Claude Code installs its own part alone.

With such a `--request` the box [reads packages and publishes none](gate.md#packages-to-read-and-none-to-publish).

Everything in such a file is done in a box and to a box. It runs nothing on your machine, and gives the box nothing
of yours: a file that says `--tool`, `--secret`, `--secret-only` or `--offer`, that opens this machine, by `localhost` or by an address it has, also with `--policy`, or that names an image of yours
with a box's home folder in it, is refused, and you give those with `cardboard create`. What it goes on from lies beside
it or below.
A step that fails leaves no box, and says which step it was. A file whose image or steps have changed is another
installing, and is done. The image of the one before stays until you remove it with `cardboard image rm`.

Taken once on the development machine, with the image there already: 13.3 s from the command to a box with Claude
Code 2.1.358, git and ripgrep in it, and 0.004 s to a second one.

## A set-up of your own, for every box

An agent is one thing to install. What a project needs besides, its compilers and its tools, is installed in one
box as root, and made an image that other boxes stand on:

```console
$ cardboard create setup --image ubuntu:26.04
$ cardboard exec setup --as-root --allow archive.ubuntu.com --allow security.ubuntu.com -- \
    sh -c 'apt-get update && apt-get install -y gcc make'
$ cardboard image add with-gcc --from-box setup
$ cardboard rm setup
$ cardboard create fix --image with-gcc --dir ~/code/app
```

- **Nothing is copied.** The image stands on the layers the box had sealed, over the image that box stood on. That
  one can't be removed while the new one is there. Only a box with more than eight marks has them laid together as
  one layer first.
- **What is in it** is the box's system. The box's work is not, and is deleted with the box. Neither is its home
  folder, where programs keep their logins and what they remember, nor what the image below has there:
  `--with-home` puts both in, and every box on the image then has them. A folder that the image below opens to everybody
  belongs to the system, and `cargo login` on Rust's image keeps its word in one: `image add` names each that holds a file.
- **What a box may reach is no part of an image.** No host, limit or value goes with it: those are said with each
  box, and a fork of a box has them.
- **It goes to others through a registry:** `cardboard image ship with-gcc ghcr.io/me/with-gcc:1` sends it, and there
  `cardboard create BOX --image ghcr.io/me/with-gcc:1` stands on it. It goes as one part with all that is in it, so look at
  what the box left there first. The name and the password that `docker login` keeps are shown to that registry and to no
  other place it names. Docker and Podman take the image too. A home folder that is part of an image stays here.
- **It goes to another machine as an archive:** `cardboard image save with-gcc --to with-gcc.tar` writes one, and there
  `cardboard image add with-gcc --from with-gcc.tar` takes it in, or `docker import with-gcc.tar with-gcc`. Every file
  is root's in it, none runs as its owner, and a home folder that was put in is left out, as is what an image says of
  itself: its variables, its command, its folder. It is sent to no registry.

## Packages that boxes share

A package manager keeps what it fetched in the home folder, and a new box has a home folder of its own, so each would fetch
everything again. Show them one cache instead:

```console
$ cardboard create fix --image node:24 --dir ~/code/app --cache npm --request 'GET,HEAD registry.npmjs.org/*'
$ cardboard exec fix -- npm ci
$ cardboard cache add npm --from-box fix  # from now on every box that shows the cache has it
$ cardboard run --image node:24 --dir ~/code/app --cache npm -- npm ci --offline
```

- **`npm`, `pip`, `uv`, `cargo`, `go` and `maven` are known by name:** `~/.npm`, `~/.cache/pip`, `~/.cache/uv`,
  `~/.cargo/registry`, `~/go/pkg/mod` and `~/.m2/repository`. Any other is `--cache NAME:PATH`, with a path in the box's
  home folder. An image that tells its package manager to use another folder, as Rust's and Go's do with `CARGO_HOME` and
  `GOPATH`, needs a variable that says otherwise, such as `--env GOPATH=/home/user/go`.
- **A box reads a cache and never changes it.** What it adds, replaces or deletes there is its own. So one agent can't hand
  files to another through a cache.
- **You add to it, from a box you trust.** From then on every box that shows the cache reads what that box wrote there. Not
  every package manager holds what it finds in its cache against a checksum, so do not add from a box in which something ran
  that you would not run in the others.
- **A box that added nothing has the cache as it is when a command starts.** One that did goes on with the cache as it was
  when it began to, until what it added is put into the cache or the box is removed.
- **It is no part of the box's work or history.** A mark does not seal it, `cardboard restore` does not change it, an image
  made of the box leaves it out, and a fork begins with what the cache holds. What a box added goes with the box.
- **What a box deleted of the cache is deleted from it** when the box is added from. Where two boxes have the same file, the
  one that was added last holds. `cardboard cache list` says how large each
  cache is, and `cardboard cache rm npm` starts anew. A box held by Landlock shows none.

## One command, and nothing left

```console
$ cardboard run --image python:3.13 --dir ~/code/app -- python -m unittest
$ cardboard run --unpack --dir ~/code/app --timeout 600 --allow registry.npmjs.org -- npm update
written into /home/me/code/app: 2 files, and 0 deleted
```

`cardboard run` creates a box for one command, runs it, ends with its exit code and removes the box. It takes
every option of `cardboard create`, and what the command writes to its output is all that is written there.

- **`--unpack` is all or nothing.** What the command changed is written into the folder when it ended with 0. When it
  failed, was stopped or went over a limit, the folder is as it was. Every file is laid ready beside the others first
  and then renamed into place, so a disk that is full, a folder that can't be written to, or a folder in the place of
  a file leave yours as it was too, and the work is kept in a box and you are told which. So it is where something was left out, since
  [git or another program would run it](risks.md#what-comes-out-of-a-box) by itself: the rest is written, and what is left is in that box. Where nothing was written
  though the command ended with 0, `cardboard` ends with 125. What can still leave it
  half done is cardboard itself being killed between two renames: the box is there then, and `cardboard unpack` ends it.
- **`--timeout N`** ends a command that takes longer: it is told to end, has ten seconds to, and `cardboard` ends
  with 124. A box can keep it as an option too, as any other limit.

## One task, several ways at once

An agent that is given one task twice does it in two ways, and one of them may be wrong. Create a box, and let it try
as often as you like at the same time:

```console
$ cardboard race fix --ways 4 --check 'npm test' -- agent "Fix the failing test"
fix-3: the check ended with 1 after 41.0 s: 1 failing
fix-2: passed after 63.8 s
fix-1: stopped after 63.9 s
fix-4: stopped after 63.9 s
first: fix-2
$ cardboard diff fix-2
$ cardboard unpack fix-2
```

- **Each way is a fork of the box,** `fix-1` to `fix-4`, on the same layers: what was installed in it, its work so far and
  its home folder are in all of them, and nothing is copied. For a box held by Landlock a fork is a whole copy. What
  the box itself wrote since its last mark is saved as a mark first, as by `cardboard fork`, and it is not changed otherwise.
- **`--check` is a line for a shell in the box,** run once the command ended with 0, on the files the command left there,
  but for `/tmp`, which each command of a box finds empty, and with nothing running that it had started. A way
  passed when it ends with 0 too. Without `--check` the command's own exit code says it. The check runs in the box
  because it runs the box's work. So it is only as good as what it runs: a command that may write the tests can make
  them pass. Read what was changed before you take it.
- **The first that passes ends the race.** The others are told to end, have ten seconds to, and are removed with all
  that they did. One in which something runs in that moment, or whose work is being taken, stays and
  is named. A way that somebody stopped, or that went
  over a limit, did not pass, whatever its command ended with. With `--all` each goes on to its end and all are kept, so that you can compare them.
- **Nothing reaches your folder** until you write `cardboard unpack` with the way you want.
- **When none passes, all are kept,** so that you can look at why: `cardboard logs fix-1` is what one printed, and
  `cardboard status fix-1` what it changed. `cardboard race` ends with 1 then. It is the same when you stop the race before
  one passed, or with `--all` before each was over. Stopped while the box is still being forked, it leaves nothing.
- **`CARDBOARD_WAY` is the way's number in its box,** for a command that is to do something else in each: another
  prompt, another model, another seed.
- **All ways share one sign-in.** Each has a copy of the box's home folder, and with it of the agent's login. An agent
  that finds its login due renews it, and several that do so at once may sign each other out. Before a race in a box
  that has rested for some hours, ask the agent something small in the box itself, such as
  `cardboard exec fix -- claude -p hello`: it renews the login there, and the forks begin with the new one.
- **Every option of `cardboard exec` holds for each way by itself.** Four ways with `--memory 4096` may hold four times that
  together. In a race with `--ask` each box asks for itself, and `cardboard requests fix-2` lists what the second wants.

## The options a box keeps

A box is created with any option of `cardboard exec`, and every command in it then runs with it: the hosts it may
reach, its limits, its variables, the values it uses and never holds. `cardboard exec BOX -- COMMAND` is then all
that a command takes, whoever gives it: you, a script, or a program that starts boxes.

```console
$ cardboard create fix --image node:24 --dir ~/code/app --allow api.example.com --memory 4096 --env CI=1
$ cardboard config fix
fix runs every command with: --allow api.example.com --memory 4096 --env CI=1
$ cardboard exec fix --allow registry.npmjs.org -- npm install  # that host too, for this command
$ cardboard config fix --allow api.example.com --allow registry.npmjs.org --memory 4096
```

- **What a command is given besides comes on top.** A list grows by it: hosts, variables, values. Of a limit,
  the command's own holds.
- **`cardboard config BOX OPTIONS` sets them anew,** as a whole, for the commands from then on. It is refused while a
  command runs in the box.
- **A fork starts with the options of its box.**
- **A value is kept by its name,** as `--secret NAME@HOST` names it, and read from your shell when a command
  starts. What it holds is written nowhere.
- **Why.** Without it, what a box may reach is said again with every command, and a command that leaves it out
  runs with no way out. A second command in a running box has to leave it out, since the sandbox is the first
  one's: when the first has just ended, that second command is the box's only one, and has nothing. This was
  found with the first agent that was run in a box.

## The folder at its own path

`cardboard create BOX --dir DIR --same-path` shows the folder at the path it has on your machine, in place of
`/work`, and commands start there.

- **Why.** An editor that starts an agent sends it paths as the editor knows them. An agent writes paths into its
  own records, and a compiler into its messages. With the folder at the same path in the box, each of those means
  the same file on both sides.
- **What the box writes still never reaches the folder.** It is the same layer of the box's own, shown at another
  place. Marks, forks and going back work as they do at `/work`, and a fork shows the folder at the same path.
- **The rest of your machine is not there.** The home folder in a box is `/home/user`, whatever yours is, and it
  is the box's own.
- **Where it can't be.** A box has a system of its own, so a folder is not shown at `/`, `/home`, `/home/user`
  or `/tmp`, nor at or in `/usr`, `/etc`, `/run`, `/proc`, `/dev`, `/sys`, `/bin`, `/sbin`, `/lib` or `/lib64`.
  A folder that lies in `/tmp` or in `/home/user` is shown, with the box's own `/tmp` or home folder around it.
  `--tool DIR` can't name a folder that holds the work or lies in it.

## The folder as it was

A box's work lies over your folder as the folder is, with nothing copied. That holds while the folder holds
still. An overlay does not say what a box sees of a file that is changed under it once the box has read it: the
old file, the new one, or neither. You go on working in the folder while an agent works for an hour in a box.

`cardboard create BOX --dir DIR --frozen` puts the box on a copy of the folder as it is at that moment.

- **What you change in the folder afterwards is not seen in the box,** and what the box writes still never
  reaches the folder. `--same-path` shows the copy at the folder's own path all the same.
- **The copy costs what the file system makes it cost.** Where two files can share what they hold (Btrfs, XFS,
  bcachefs), only names are written. On ext4 it is a whole copy, with the time and the room of one.
- **It is a layer, as a mark's is.** A fork stands on the same copy, and the copy goes when the last box that
  stands on it is removed.
- **Taking the work out writes into the folder as it is by then.** `cardboard unpack` writes the files the box
  changed, and leaves alone what the box did not touch, your later changes among them. Where both of you changed
  one file, the box's is written. `cardboard diff BOX | git apply -p1` is the way that refuses instead. Commits are
  [not written over](#what-it-changed-and-taking-its-work-out).

## A program that speaks over standard input and output

An editor starts an agent, and an agent starts an MCP server, as a program whose standard input and output carry
a protocol. In a box that is the same command line with a few words in front:

```json
{ "command": "cardboard", "args": ["in", "fix", "--", "the-server", "--stdio"] }
```

- **Standard input and output are the command's alone.** cardboard reads nothing from the one and writes nothing
  to the other. Bytes go through as they are.
- **What cardboard has to say goes to standard error,** when the command has ended: a limit that was gone over,
  hosts that were asked for and refused, which values were put into how many requests.
- **It ends as the command ends:** with its exit code, or with 128 and the number of the signal that ended it.
- **When its input is closed, the command sees the end of it** and can finish as it would anywhere.
- **A stop is passed on to the command first.** `kill`, a terminal that goes away, and Ctrl-C where the command
  has no terminal of its own reach cardboard as a signal, and the command is sent the same one. It then has ten seconds to
  write down what it has to and end by itself, which is what a container has under `docker stop`. After that, or
  at a second stop, it is ended.
- **Such a stop is for one command,** the one whose `cardboard exec` it was sent to. Whatever else runs in the box goes on.
  `cardboard stop fix` ends all of it, and tells each command first.
- **A terminal of its own, when there is one.** If cardboard's input and output are both a terminal, the command
  gets a terminal of the box's own. If either is a pipe or a file, it gets them as they are.
- **A second command joins.** While the agent runs, `cardboard exec fix -- COMMAND` runs beside it: the same files,
  the same network, the same limits.
- **Commands may be sent all at once,** as agents do with calls that don't depend on each other. Each runs to its own end and
  comes back with its own exit code then, whichever was first and whichever ends first. The box is idle again when the last
  has ended. Who the commands are, the limits and the network stay the first one's until then: a command may ask for the same
  again, and is refused what the first was not given, and `--secret`, `--secret-only` and `--offer` in any case. A limit that the box goes over,
  on memory, processes or disk, is for all of them.

## What an agent keeps

- **Its home folder,** `/home/user`, is the box's own, as its work and its system are. An agent keeps what it
  knows of its own work there. A mark seals what was written to it, a fork has it as the first box had it, and
  going back to a mark brings it back as it was then, so that what the agent remembers and what the files hold
  are of the same moment. The place of a [cache that boxes share](#packages-that-boxes-share) is left out of all three. The home
  folder is in no list of what changed and in no patch: those are about your folder. An
  image that names another home (`HOME=/root`) means its own user's, which is not followed: `HOME` in a box is
  `/home/user` unless you give another with `--env`.
- **A key for its model** is best named with `--secret-only NAME@HOST`, or `--secret`: the agent then holds a stand-in, and the value
  is put in on the way to that host. That works for a key that is sent in a header or in the address. A sign-in
  that lives in a file in your own home folder is not in the box.

## What it changed, and taking its work out

What a box writes never reaches your folder. It comes out when you take it out.

```console
$ cardboard status fix
added    /usr/bin/rg
added    /home/me/code/app/tests/test_parse.py
changed  /home/me/code/app/src/parse.py
$ cd ~/code/app && cardboard diff fix | git apply -p1  # as a patch, to read first
$ cardboard unpack fix                                 # or all of it, written into the folder
unpacked fix into /home/me/code/app: 2 files written, 0 deleted
```

- **`cardboard status BOX [FROM [TO]]`** lists the files the box added, changed and deleted, by the paths the box
  knows, its system's first. Without a mark it is everything since the box was created, with what it has written
  since its last mark. `FROM` and `TO` are marks: `cardboard status fix 2` is what came after mark 2, and
  `cardboard status fix 1 2` what lies between the two. It can be asked while a command runs.
- **`cardboard diff BOX [FROM [TO]]`** writes the same for the box's work as a patch, with paths as a patch for
  your folder has them, in the form git writes them: with files that hold nothing, with links, and with whether a file
  may be run as a program. `git apply` takes it, and `git apply --3way` where your folder has moved on and git knows of it. `patch -p1` takes
  most of it, and says what it does not. Where your folder lies in a repository and is not its top, git would pass
  over such a patch without a word, so there it is the lines that differ and nothing else, for `git apply -p1`, and links, files that hold
  nothing and who may run a file are said on standard error. It needs the program `diff`, and a box in which
  no command is running.
- **`cardboard unpack BOX [FROM [TO]] [--to DIR]`** writes the box's work into its folder, or into `DIR`: every
  file `status` lists of the work is written there as the box has it or deleted there, with its mode, and a link
  as the link it is. A file or a folder that the box closed to reading is not left out: nothing is written, and the
  command that opens it is said. Of a mark that is so in every fork that shares it. It carries what a patch does not. Nothing is written through a link in the folder, and where
  the box has a file and the folder still has a folder with files in it, nothing is thrown away and it says so.
  A folder that is left empty stays. It needs a box in which no command is running.
- **Commits, branches, tags, stashes and the index are taken,** with a merge or a bisect that is going on, and also of a
  submodule or a worktree that your folder has. What git may run or be set by is left out and named: hooks, the
  configuration, `.git/info/exclude`, and any file in a `.git` that cardboard does not know. The next `git` you type runs
  outside the box, as you, and what a box wrote there would run with it. So a branch that was pushed in the box has no
  upstream outside.
- **What another program would run by itself is left out and named as well,** whether it was committed or not: the settings of editors and
  agents, dev containers, and hooks that lie in the work. [`risks.md`](risks.md#what-comes-out-of-a-box) has the list. Where the box committed
  such a file, git shows it as changed or deleted in your folder, so look at it before you commit there. `cardboard unpack BOX
  --left-out` then writes what was left out and nothing else, what git may run among it, so that what you did meanwhile stays; `--settings` brings it with the rest. A file of
  yours that such a one would have replaced stays too. `cardboard diff` has them in its patch, and says so on standard error.
- **Nothing at all is written where half of it would leave the repository in pieces,** and it says which file that is: a
  rebase or a cherry-pick of several that is not over, a submodule or a worktree that was made in the box, a repository
  in another format than yours or one that fetches what it lacks from elsewhere, a repository that the box deleted,
  git-annex, any link or `.git` file that leads git elsewhere, and, with a mark or with `--to`, a folder that never had
  the commits the box went on from. A rebase can be finished in the box and taken then. The others can be undone there,
  or the work brought over without its commits, by `cardboard diff`.
- **A repository that the box fetched into a folder of the work holds nothing up.** Where git would need more of it than is
  taken, as with submodules of its own, its files are taken and its `.git` is left out and named.
- **What you committed meanwhile is not written over.** Where you committed, stashed or moved a branch in the folder and
  the box did not know of it, a take that would move that branch writes nothing and says so. The box knows of a commit
  when it is in the box's own reflog, so without reflogs it refuses more often. After `cardboard restore` it knows what it
  knew at that mark, so that work which you took from it after the mark counts as yours. To have both, bring the box's work over
  with `cardboard diff BOX | git apply --3way`. What you staged since stays where the box itself committed nothing, and
  then what the box staged is not taken; where it did commit, the box's index is written, and your files stay.
- **Commits and worktrees are never deleted.** When the box ran `git gc` or `git worktree prune`, your folder keeps what
  it had, and git clears it at its next `gc`. A repository in a folder below the top goes when the box deleted it,
  unless you went on with it meanwhile: then nothing is written.
- **`cardboard unpack BOX --git-settings` takes all of it as it is,** and moves your branches to where the box has them. It
  still deletes no commits and no worktree, and leaves what you staged where the box committed nothing.
  Look at it first: `cardboard status BOX` lists it.
- **What a patch does not carry is said on standard error:** a file that is not text, a folder that holds nothing, and
  what git keeps in `.git`: `unpack` brings a commit that was made in the box. Nothing a link leads to is ever read. What the box's system gained is no part of a
  patch for your folder; `status` names it.
- **A file that was written again with what it held is no change,** and a file whose mode changed is one.
- **From one mark to another only where the one leads up to the other.** After `cardboard restore`, what was sealed
  on the way lies on another branch, and `status` says so.
- **A folder of the work is named for itself where no file names it:** an empty folder that the box made, and a
  folder that it removed, each with a `/` at its end. Of folders that were removed one inside the other, the
  highest is named. `unpack` makes the one and removes the other. A folder goes once the files that `status`
  lists under it are deleted, from the deepest folder up and only while each is empty, and stays where it holds
  a file that is not on that list. With a box on a frozen copy, or with `--to` another folder, that is every file
  the box never had. A box that stands on the folder itself sees the folder as it is now: a file that you put
  into a folder the box had removed is hidden from the box with the rest, is listed as deleted, and is deleted
  by `unpack`. `cardboard status` says so beforehand. A patch carries neither kind of folder, and says so. A
  folder that only lost its files is still there, in the box and after `unpack`. Of a box's system, folders are
  not named.

## A command that goes on

A server, a build that takes an hour, or nothing but a box that stands for the commands that join it:
`cardboard start` runs a command in a box and does not wait for it.

```console
$ cardboard start fix --allow registry.npmjs.org -- npm run dev
started: fix
$ cardboard logs fix --last 2
> dev
ready on http://localhost:3000
$ cardboard exec fix -- npm test
$ cardboard stop fix
stopped: fix
it ended with exit code 143
```

- **It is `cardboard exec`, not waited for.** The options are the same, and so is everything else: who the command
  is, its limits, what it may reach, its line in the record. It reads nothing, and it goes on when the terminal it
  was started from is closed.
- **`start` comes back when the box runs the command.** What could not be started, or was over at once, is said
  right there, with its exit code.
- **What it ended with is known afterwards.** `cardboard logs BOX` says it on standard error once the command is over, and
  `cardboard stop` when it is what ended it. 143 is a command that ended because it was told to.
- **What it says is kept** in a file of the box, standard output and standard error as they came, and
  `cardboard logs BOX` prints it, or with `--last N` its last lines, and with `--follow` goes on printing what
  comes until the box's command is over, or with a name until the one of that name is. It is kept until the next `start` in that
  box, or until the box is removed. It counts as what the box holds on disk: with `--disk`, a command that says
  more than the box may hold is ended, as one that writes more is. Without `--disk` nothing bounds it but the
  disk, as nothing bounds what the box writes.
- **Several at once have names.** `cardboard start fix --name db -- postgres -D data` and then
  `cardboard start fix --name web -- npm run dev` run beside each other in one box, on one `localhost`, and so does
  whatever `cardboard exec fix` runs. `cardboard logs fix db` and `cardboard stop fix db` are about that one. To stop
  one ends what it had started too, all of it told and given ten seconds, but for what made itself a session of its own. In a
  box held by Landlock the command alone is told, and what it had started ends with it.
  When the command that was started first has ended, and no `cardboard exec` runs any more, the others end too. So start the
  one that is to last first, or `sleep infinity`. `cardboard stop fix` ends it and all the others, and `cardboard stop fix WORD` is refused
  for it. Who the commands are, the limits and the network are the first one's. `cardboard list --json` has the names of
  those that run, as `called`.
- **Commands join it** as they join any running box, and a box that runs something already is not started in without
  `--name`.
  `cardboard start BOX -- sleep infinity` keeps a box running, and every `cardboard exec` after it joins, with no
  sandbox to set up: [`measured.md`](measured.md) has what twenty commands in a box that stands took.
- **`cardboard stop BOX` ends it,** and any command of a box, however it was started: the command is told to
  end and has ten seconds, as with a stop from a terminal. The box, and what it wrote, stay. A box that runs
  nothing is not an error. `cardboard rm BOX --stop` does this and removes the box, which is otherwise refused
  while a command runs in it.
- **No program of cardboard's is left behind to watch.** What goes on is the one `cardboard exec` of that box, and
  it ends with its command.

## A port of the box, from this machine

A box's network is its own, with nothing in it. A server that an agent starts in the box listens there and
nowhere else. To look at it from out here:

```console
$ cardboard port fix 3000
fix: port 3000 of the box is at 127.0.0.1:41873 until its command ends
```

- It listens at `127.0.0.1` alone, on a free port, or on the one you name with `--at PORT`, and passes every
  connection on to that port in the box.
- It runs for as long as the box's command does and ends by itself when that has ended. Stop it sooner as you
  stop any program.
- With `--stay` the command says where it listens and is over, and the port stays until the box's command ends:
  for a script, or an agent, that goes on to use the port.
- It leads into the box and not out of it: nothing in the box reaches this machine through it.
- The record of the box has a line for it.

## A database for the agent, in a box of its own

```console
$ cardboard create db --image postgres:18
$ cardboard start db --env POSTGRES_PASSWORD=secret      # the image's own command; the data is the box's
$ cardboard port db 5432 --at 5432 --stay                # at 127.0.0.1 of this machine, and nowhere else
$ cardboard exec fix --allow 127.0.0.1:5432 -- npm test  # the agent, or its tests, find it at 127.0.0.1:5432
```

- **The agent's box reaches that one port of this machine** and nothing else of it. In both boxes the database is at
  `127.0.0.1:5432`.
- **It is there once `cardboard exec db -- pg_isready -h 127.0.0.1` ends with 0.** After a `stop` and a `start`,
  `cardboard port` is said again, since a port lasts as long as the command it leads to.
- **The data is kept with the box** through `stop` and `start`, and can be marked and forked like any work: stop the
  database once it holds what a test needs, `cardboard tape db ready`, and `cardboard fork db db-2` is a second one that
  copied nothing. `cardboard restore db 1` has the data as it was.
- **So do most images that serve something:** `cardboard create web --image nginx`, then `cardboard start web`. What is started
  is the image's own command, as you, and [`boundary.md`](boundary.md#root-in-a-box) says what it may do.

## What it needs and was not given

Give the box `--ask`, and the agent can ask for a host while it works,
`cardboard ask host HOST --why WORDS`, for one kind of request to a host and nothing else of it,
`cardboard ask request 'POST HOST/PATH'`, for more memory or more processes than the box was given, and for the
use of a value you offered with `--offer NAME@HOST`, which is then put in for that host and no other. The
refusal it gets for a host that is not on its list names the command to ask with, so an agent that reads what
its tools print finds it by itself. You answer with `cardboard approve` or `deny`.
See [`gate.md`](gate.md#asking-from-inside).

## What it did

Everything above is written down as it happens, outside the box: each command with how it ended, the hosts it
asked for, the values that were put in, and each mark with the files it sealed. `cardboard audit BOX` reads it.
See [`record.md`](record.md).

## For a program that starts boxes

A harness starts boxes with the same commands a person types. What it reads back comes as JSON, one object in a
line, with what has nothing in it left out:

| Command | One line for each |
|---|---|
| `cardboard list --json` | box: `name`, `made`, `image`, `of`, `shown`, `frozen`, `boundary`, `enters` (the options it keeps), `caches`, `at` (the mark its tops lie over), `marks`, `running` while a command runs in it, and `called`, the names of the started ones that have one |
| `cardboard history BOX --json` | mark: `n`, `over`, `when`, `label`, `layer`, and `here` or `under` for where the box is |
| `cardboard status BOX [FROM [TO]] --json` | file: `how` (`added`, `changed` or `deleted`; `hidden` for a path that was hidden from the box, where the box has something of its own there or removed the folder it lies in) and `path`; and `folder`, true for a folder that is named for itself |
| `cardboard usage [BOX...] --json` | box that runs a command: `name`, `memory_mb` and `processes` with `of_memory_mb` and `of_processes`, what it may have, `cpu_seconds` since its command began, and `disk_mb`, what it holds that no mark has saved, which for a box held by Landlock is its whole copy. Memory is without what the kernel keeps of files. [Without a cgroup](boundary.md#where-no-cgroup-is-to-be-had) `cpu_seconds` leaves out commands that joined and are over |
| `cardboard cache list --json` | cache: `name`, `when` it was last added to, and `mb` |
| `cardboard disk --json` | box, image and cache: `box`, `image` or `cache` with its name, `own_mb`, what goes with it when it is removed, `shared_mb`, what others are made of too, and `closed` where a folder in it can't be read. The last line has `all_mb` and the folder they are `in` |
| `cardboard audit BOX --json [--follow]` | thing the box did, see [`record.md`](record.md); with `--follow`, each as it happens, until the box is removed or nobody reads any more |
| `cardboard requests BOX --json [--wait SECONDS \| --follow]` | asking that waits, see [`gate.md`](gate.md#asking-from-inside); with `--wait`, as soon as there is one; with `--follow`, each once as it comes, until the box's command ends |
| `cardboard image list --json` | image: `name`, `made`, `from`, `checksum`, `signed_by`, the checksum of the key it was held against, `over`, the image it stands on, and `home` where a box's home folder is in it |
| `cardboard doctor --json` | thing this machine has or lacks: `state`, `what`, `how`; and last `boxes`, `by_landlock` and `by_vm`, each true or false |

A command in a box is `cardboard exec`: its output is the command's, its exit code the command's, and what else there
is to know of it is in the record under the command's `id`. What a command lists is no interface to build on
without `--json`: the words may change.

## As tools, for an agent that speaks the Model Context Protocol

`cardboard mcp` serves most of these commands as tools, over standard input and output. Images and caches are
added, sent and removed from a shell, and so are `config` and `disk` used. An editor or a harness is told
of it as of any such server, and its agent then works in boxes of its own making:

```json
{ "mcpServers": { "cardboard": { "command": "cardboard", "args": ["mcp"] } } }
```

| Tool | What it is |
|---|---|
| `box_create` | `cardboard create`: `name`, `image`, `signed_by`, `folder`, `same_path`, `frozen`, `boundary`, `hide`, `agent`, `fresh`, `caches`, and `options` for those that every command in the box runs with |
| `box_port` | `cardboard port --stay`: `name`, `port`, and `at` for a port of this machine of your choosing |
| `box_start`, `box_logs`, `box_stop` | each with `command_name` for one of several; `cardboard start` with what `box_exec` takes but `input` and `timeout`; `cardboard logs` with `last`, 200 lines unless given; `cardboard stop` |
| `box_run` | `cardboard run`: `command`, `image`, `signed_by`, `folder`, `same_path`, `hide`, `unpack`, and all that `box_exec` takes but `name` |
| `box_exec` | `cardboard exec`: `name`, `command` as a list of words, and `input`, `as_root`, `network`, `allow`, `requests`, `secrets`, `secrets_only`, `offers`, `policy`, `ask`, `env`, `memory_mb`, `processes`, `timeout`, which is in seconds |
| `box_race` | `cardboard race`: `name`, `ways`, `check`, `all`, and all that `box_exec` takes but `input`. `timeout` is for the command and for the check, each |
| `box_tape`, `box_fork`, `box_restore`, `box_prune`, `box_rm` | the commands of those names, with `name`, and `label` for a mark, `new` for a fork, `mark` for the two that name one, and `names` for `box_rm`, with `stop` to end what they run first |
| `box_list`, `box_usage`, `box_history`, `box_status`, `box_audit`, `box_requests`, `image_list`, `doctor` | what those commands print with `--json`. `box_requests` takes `wait`, the seconds to wait for an asking, `box_audit` takes `last`, and `box_status` takes `from` and `to` |
| `box_diff`, `box_unpack` | the box's work as a patch, and written into its folder, or `into` another: both take `from` and `to` |
| `box_approve`, `box_deny` | `cardboard approve` and `deny`: `name`, `request`, the number that `box_requests` gives, and for a yes `always` |

- **A tool is the command.** Each call starts cardboard again with the words you would type, so a tool does what
  the command does and nothing more, and the record of a box has it as it has any command.
- **What a client creates has a kernel of its own** where this machine can give it one and `cardboard vm pull` was run, which a box
  with an `agent` does by itself, and the
  instructions that the client is given when it connects say whether that is so. `boundary` names another, and `CARDBOARD_BOUNDARY` in
  the server's surroundings another for all.
- **`box_run` is for one command and `box_exec` for several.** The first creates a box, runs the command and removes the
  box, with `unpack` for all that it changed or none. The second goes on in a box from `box_create`.
- **Both give what the command wrote and how it ended:** as text, and as `code`, `out`, `err` and
  `stopped_for_time`. A command that ends with another code than 0 is no error of the tool. No more than the last
  100 kB of each output is handed back. After `timeout` seconds, 600 unless given, the command is stopped as a stop
  stops it.
- **A command that is to go on is started with `box_start`,** which comes back at once: a server, or what takes
  longer than a call should. `box_logs` reads what it has printed so far, `box_exec` runs commands beside it,
  `box_port` says where a port of it is reached from this machine, and `box_stop` ends it.
- **A tool that could not do what it was asked says so as its result,** in the words the command says it in. Only
  a tool that is not there is an error of the protocol.
- **Calls run beside each other,** so a command in a box that asks for a host waits while another call,
  `box_approve` or `box_deny`, gives the answer. A call that the client takes back is stopped and gets no answer.
- **Values stay where they are.** `secrets` names variables of the server's own surroundings. No value is ever a
  tool's argument or in its result.
- **Both eras of the protocol are spoken.** The revision of 2026-07-28 has no handshake: a request names its
  version, and `server/discover` says what the server is. The revisions of 2025-11-25, 2025-06-18, 2025-03-26 and
  2024-11-05 begin with `initialize`. Nothing is offered but tools.
- The server ends when its input ends, and tells what still runs to end first.

It has been run against a test that speaks both eras to it, on real boxes, and used by Claude Code. It has not been run under
an editor.

## What has been run

The tests run a program in a box that hands on what it reads, with every value a byte can have and more bytes than
a pipe holds, as the first command of a box and as one that joins. The `box` job of CI runs Python in a real image
at the folder's own path, beside Docker and Podman; [`measured.md`](measured.md) has its timings.

One agent has been run in a box from start to end: Claude Code, which fixed failing tests and committed, and whose
commit was in the folder once its work was taken out. No other has.

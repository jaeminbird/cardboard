# What a box is for, and what it is not for

This page says which risk each kind of box holds, what comes out of a box all the same, and what nobody has looked at.
How each thing is held is in [`boundary.md`](boundary.md) and [`gate.md`](gate.md).

## Who is trusted with what

| | Trusted | Not trusted |
|---|---|---|
| You, and every program that runs as you outside a box | With everything: they can read and write the boxes, their marks and their records | |
| A program in a box, the agent among them | With what it was given: a copy or a view of the folder, the hosts and requests you named, the use of the values you named | With anything else of this machine |
| An image, and whoever made it | With what runs in the box | With where a mount lands, or with a file outside the box |
| A host on the list | With what a box sends it | With leading a box to this machine or its neighbours by its name |
| The kernel of this machine, bubblewrap, and `pasta` with `--network` | With holding the box | |
| With `--boundary vm`, KVM, Cloud Hypervisor, virtiofsd, and the kernel that runs in there | The first three with holding the box as well | The kernel in there, once a program in the box may have taken it over |

## Which box for which risk

| What you fear | A box in namespaces | A box held by Landlock |
|---|---|---|
| An agent deletes or breaks files by mistake | Held: your folder is not written to until you say so | Held: it works on a copy |
| A package's install script reads your keys, your browser's files or your other projects | Held: they are not there | Held: they can't be opened. That they exist, how large they are and when they changed can be asked |
| An agent was talked into sending your code somewhere | Held to the hosts and requests you name. With `--secret-only` a host takes your key alone, [as far as a key can be told](gate.md#a-host-for-your-account-alone). With `--network` nothing is held | Held: it has no network |
| An agent was talked into using your credential for something else | Held with `--secret` to the hosts, and with `--request` to the requests. The credential itself is never in the box | It is given none |
| A package that the agent runs takes the agent's own sign-in | **Not held for a sign-in made in the box:** that is a file in its home folder, which everything in the box can read, and use at the hosts it may reach. Held where the agent's key or token [stays outside](agents.md#an-agents-key-that-stays-outside) | It has no network to sign in by |
| A program takes all memory or processes | Held to 1,024 MB and 256 processes unless you say otherwise | The same |
| A program fills the disk | Held only with `--disk`, which a box for Claude Code has: 20,480 MB | Held only with `--disk` |
| Somebody wrote code to break out of just such a box | **Not what it is for.** It shares this machine's kernel, and one fault in it that the filter does not cover is a way out. `--boundary vm` is, see below | **Not what it is for,** and it holds less apart |

Where a machine has no cgroup to give, as without systemd and in most containers, memory and processes are [looked at four
times a second](boundary.md#where-no-cgroup-is-to-be-had) and not held by the kernel: that stops a mistake, and not a
program that means to take all there is.

**For the last line there is a box with a kernel of its own,** `cardboard create BOX --boundary vm`. Nobody has to mean harm for that line
to matter: an agent that installs the wrong package runs what its author wrote. So a box for an agent has such a kernel without your
asking, where the machine can give it one, and where not cardboard says that it has none. Its programs speak to the kernel
of a small virtual machine and never to this machine's. Whoever means to get out has to get the better of that kernel, then of the
program that runs the machine or the one that serves it files, or of the part of this machine's kernel that runs virtual machines
(KVM). The first two of those lead into a box in namespaces, with all that the table says of one. KVM is the kernel itself, and a
fault in it is a way past both. So this is the kind of wall that clouds put between their customers, and not a proof: it is new
here, nobody outside this project has looked at it, and what it takes from others, KVM, Cloud Hypervisor and virtiofsd, has had
faults before. Everything else on this page holds for it as for a box in namespaces, though what such a box learns of a kernel,
of processors and of memory is of its own machine.

## What comes out of a box

The work of a box is written by programs you do not trust, and taking it out is where it reaches you.

- **What you run of it runs as you.** A test, a build file, a script in `package.json`, an editor's tasks: read what
  `cardboard diff` shows before you run it outside a box, or run it in one.
- **What git would run by itself is left out** of `cardboard unpack`, unless you ask with `--git-settings`, or with `--left-out`,
  which writes all that was left out, so look at all that was named before: hooks, the
  configuration and the like in any `.git`, and [links there](agents.md) stop it.
- **What other programs run by themselves is left out too,** until you ask for it with `--left-out` or `--settings`: the settings of editors
  (`.vscode`, `*.code-workspace`, `.idea`, `.fleet`, `.zed`, `.helix`, and a Vim's own), of agents (`.claude`, `.mcp.json`, `.codex`, `.cursor`,
  `.gemini`, `.windsurf`, `.continue`, `.opencode`), dev containers, the settings and hooks of a repository without a `.git`, which
  git calls bare and takes its settings from when it is started in that folder, and hooks that lie in the work: `.husky`, `.pre-commit-config.yaml`,
  `lefthook.yml` and the like, and wherever the git of a repository in the folder is told by `core.hooksPath` to look for them. They are known by
  their names, in any folder of the work, and a link of such a name that you have is followed. Repositories and links are looked for
  beside what the box changed and in the three highest levels of the folder, but for those in `node_modules`. A program that
  is not on this list is not held, nor what such a setting of your own leads to, as a script that your `.vscode` starts.
  `.envrc` comes along: direnv runs one that was changed only after you allow it again.
- **What a box prints** goes to your terminal as it is when its command runs there. Read later, by `cardboard logs`, it has its colours
  and nothing else that a terminal acts on, and `cardboard diff` shows what is in a file as text, so that a file can't hide a line from who
  reads it: a control character, and one that turns the direction of a line round, is written out, as `\u{1b}`. In a file or a pipe both are
  what they are. What cardboard itself says of a
  box's names and words has nothing in it that a terminal acts on.
- **The use of a value is still use.** A program that may make a request with your credential can make as many as it
  likes, and what the host answers is the program's to read.
- **A list of hosts does not say what is sent, nor to whom.** A box that may reach a host can send it whatever it holds, and with a key that a
  program brought along that may be somebody else's account. Name the requests with `--request` where that matters, as for a registry of packages, where
  [reading is enough](gate.md#packages-to-read-and-none-to-publish), and have the host take
  [your key alone](gate.md#a-host-for-your-account-alone) with `--secret-only`.

## What a box can learn of this machine

- **In namespaces:** the kernel's version and how it was started, how many processors and how much memory there are,
  how long the machine has been up, and the paths at which cardboard keeps the box and at which your folder lies, which
  often have your user name in them. Without an image, the programs in `/usr`.
- **Held by Landlock:** more, see
  [`boundary.md`](boundary.md#what-such-a-box-sees-that-a-box-in-namespaces-does-not).

- **All of the folder it works on,** and what it may reach it can tell of that: a `.env`, a key, the history of the repository. `--hide PATH` keeps a file or
  a folder of it out of the box.

## What was looked at, and what was not

- **Nobody outside this project has reviewed it.** Two ways by which a box could reach outside
  were found and closed on 2026-12-29: files that whoever started cardboard had open, which were open in the box from
  the beginning, and what git runs of a repository, which `cardboard unpack` brought out from its first day. That is a
  reason to expect others.
- **Tried by tests on every change, from inside real boxes:** files, processes and folders outside, open files that were
  handed on, hosts, requests and values that were not given, the table of what Landlock does not hold, and what git would
  run. The filter on calls is tried as a filter: each call on its list is held against it, and is not made in a box.
  Requests made at random are read as careless servers would read them, to find one that a rule would take
  for another.
- **Tried by hand, once, on 2026-12-29:** some fifty calls to the kernel that ways out of containers have begun with,
  as a user and as root in a box, on Linux 6.18 in WSL 2. Those that mattered were refused.
- **Not done:** a search for ways out by somebody whose work that is, a proof or a fuzzing of the filter on calls, and
  any trial of side channels: what a box can tell from how long something takes was not looked at, and nothing is
  claimed of it.

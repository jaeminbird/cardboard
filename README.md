# cardboard

A container system built for coding agents. Like a cardboard box, a box here is quick to put up and take apart,
light, and of whatever shape the task needs.

```console
$ cardboard make fix --agent claude --of ~/code/app         # a box with Claude Code in it, your folder at /work
fetching node:24-slim
fix: git and ripgrep, from Debian
fix: Claude Code, from npm
made: fix
$ cardboard in fix -- claude                                # sign in once. It reaches Anthropic's hosts and no other
$ cardboard in fix -- claude -p "Fix the failing test" --permission-mode bypassPermissions
$ cardboard changed fix                                     # what it did to your files, which it never touched
changed  /work/src/tally.js
$ cardboard diff fix                                        # the same as a patch
$ cardboard take fix                                        # its work, written into your folder when you say so
```

The agent asks no questions there, because the box is what holds it: your folder is under a layer of the box's
own, your machine's other files are not in it, and the only hosts it reaches are the ones it was put up with.
A box is for anything else you would rather not run on your machine, too:

```console
$ cardboard make fix --image ubuntu:26.04 --of ~/code/app   # an image by its name, your folder at /work
fetching ubuntu:26.04
made: fix
$ cardboard in fix -- make test                             # as you, in the image's system
$ cardboard in fix --as-root --network -- apt-get install -y ripgrep
$ cardboard in fix -- rg --version                          # what root installed is the box's own
$ cardboard mark fix set up                                 # sealed by a rename: nothing is copied
fix@1
$ cardboard fork fix try-2                                  # a second box on the same layers
$ cardboard back fix 1                                      # what it held at the mark, and nothing is lost
$ cardboard in fix --ask --allow api.example.com -- agent "Fix the failing test"
$ cardboard changed fix                                     # what the agent did to your files, which it never touched
changed  /work/src/parse.py
$ cardboard log fix                                         # and everything else it did, in the order it did it
$ cardboard take fix                                        # its work, written into your folder when you say so
$ cardboard drop fix try-2                                  # gone; the image was not touched
```

One static program. No daemon, no root on your machine, no image to build. Linux only.

**Status:** version 0.1.0, not released yet, and this repository is private. It began on 2026-12-27 as a crate in
[shaketable](https://github.com/JaeMinBird/shaketable), whose copies and checks run in its sandbox, and has been a
repository of its own since 2026-12-28. [`docs/design.md`](docs/design.md) has the design and what is built of
it.

## What a box is

- **An image by its name.** `ubuntu:26.04`, `quay.io/fedora/fedora:43`, anything a registry hands out: to anyone,
  or to the name you are logged in with there, by `docker login` or `podman login`. Its parts are fetched and unpacked at the same time, each streamed into a sandbox that can write to that
  part's folder and nothing else, and held against its checksum as it goes by. A part is kept once, under its
  checksum: two images that share a part share it on disk. A box stands on the parts as they are, so nothing is
  merged or copied. An image also comes from a folder or from an archive such as `docker export` writes.
- **Your folder at `/work`,** under a layer of the box's own. What the box writes never reaches the folder. With
  `--frozen` the box stands on a copy of the folder as it is now, so that you can go on working in it.
- **Root inside, without root outside.** `--as-root` installs with apt, apk or dnf, and what it installs is in the
  box's layer. To a command that is not root the system is closed.
- **Marks, forks and going back,** none of which copies a file. A mark seals what the box wrote as a layer that is
  never written to again. A fork is a second box over the same layers. `cardboard history` lists the marks. A box
  has as many marks as you make: when there are more than one mount takes, about fifty, the older ones are laid
  together as one layer to stand on, and each can still be gone back to.
- **No network unless you say so,** and then as narrow as you say: all of it, the hosts you name, or the requests
  you name. A value such as a token can be used by the box and never held by it. See [`docs/gate.md`](docs/gate.md).
- **Limits:** memory, processes, processor time and disk.
- **A box with the agent in it:** `cardboard make NAME --agent claude --of DIR` puts up a box with Claude Code
  installed, entered with the hosts it talks to and no other. See [`docs/agents.md`](docs/agents.md).
- **A box keeps what it is entered with:** put up with `--allow`, `--memory` or any other option of
  `cardboard in`, it is entered with that by every command, and `cardboard with NAME` says or sets it.
- **What an image says of itself is honoured:** its variables, the command that `cardboard in NAME` runs when
  you give none, and the folder its commands start in, for a box that works on no folder of yours.
- **A second command joins a running box:** the same files, network and limits. `cardboard start` runs a command
  and does not wait for it, `cardboard said` reads what it has said, and `cardboard stop` ends it.
  `cardboard port NAME PORT` lets you reach a port of the box from this machine, for a server that runs in it.
- **One record of what it did,** kept outside the box: each command with how it ended and what it used, the
  hosts it asked for, each request to a host that is read, the values that were put in, each asking and who
  answered it, each mark with the files it sealed. `cardboard log NAME` reads
  it, and `--json` gives it to a program. See [`docs/record.md`](docs/record.md).
- **What a box changed, and its work as a patch.** `cardboard changed NAME` lists the files a box added, changed
  and deleted, since it was put up or between any two marks. `cardboard diff NAME | git apply`, in your folder,
  brings the box's work out as a patch, and `cardboard take NAME` writes all of it there.
- **Asking from inside.** A command in a box that was entered with `--ask` asks for a host it was not given,
  with `cardboard ask host HOST --why WORDS`, for one kind of request to a host, for a higher limit,
  or for the use of a value you offered it, and waits. You answer with `cardboard answer`, and a program answers the same way. No answer is a
  no, and every asking is in the record.
- **Tools for an agent.** `cardboard mcp` serves all of this to a program that speaks the Model Context Protocol:
  an agent puts boxes up, runs commands in them, marks, forks, goes back and reads what changed, as tools.
- **A place for the agent itself to run.** With `--same-path` your folder is at the path it has on your machine,
  and a command's standard input and output are its own, so an editor or a harness starts an agent or an MCP
  server as `cardboard in NAME -- PROGRAM`. See [`docs/agents.md`](docs/agents.md).

What holds a box, and what a box is not, is in [`docs/boundary.md`](docs/boundary.md).

## How it compares

Two rounds on 2026-12-28, each on a hosted runner of its own with 2 processors and 7.9 GB. From an image's name to
a command in it, with the image not yet fetched:

| Image | cardboard | `docker run` | `podman run` |
|---|--:|--:|--:|
| Ubuntu 26.04 | 1.41 s, 1.78 s | 2.16 s, 1.49 s | 1.86 s, 2.97 s |
| Python 3.13, slim | 1.32 s, 1.69 s | 5.24 s, 3.36 s | 1.76 s, 2.79 s |
| Node 24 | 6.52 s, 29.0 s | 28.1 s, 45.4 s | 14.7 s, 18.4 s |

Two hundred at once, each running a program that waits:

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| Until all 200 ran | 6.4 s, 12.6 s | 22.0 s, 34.8 s | 196 of 200 after 6 minutes |
| What the machine had less of memory meanwhile | 197 MB, 134 MB | 1,080 MB, 876 MB | 2,952 MB, 3,411 MB |
| Until all were ended | 0.33 s, 0.34 s | 14.2 s, 21.0 s | 4 min 43 s, 4 min 44 s |

- A second box on a fetched image and its first command took 0.018 to 0.043 s, where `docker run` took 0.18 to
  0.29 s and `podman run` 0.087 to 0.62 s.
- Work inside a box took what it takes in a Docker or a Podman container, or less: Python's library compiled in
  1.42 s and 2.29 s, where Docker took 1.55 s and 2.53 s, Podman 1.55 s and 2.58 s, and gVisor 1.86 s and 2.92 s.
- A program was stopped at 502 MB of the 512 it was given and at 253 of 256 processes, where Docker and Podman
  stopped it at 503 and 255.
- One idle box by itself held 2,116 kB in the program that stays for it and 1.2 MB in its cgroup, in both rounds.
  A Docker container held 11,096 kB and 10,920 kB in its shim and 0.6 MB in its cgroup, and a Podman container
  519 kB and 517 kB in `conmon` and 0.3 MB and 0.6 MB in its cgroup: less than a box.
- On the machine's own programs, which is where Sandlock and Firejail run: 5,000 small files made, read and
  removed took 0.27 s and 0.47 s in a box, 0.18 s and 0.31 s with no sandbox and under Firejail, which writes to
  the folder itself, and 33 s and 73 s under Sandlock 0.9.3 with its work folder copied on a write, as a box's
  is. The other three pieces of work, the same on ARM64, and the limits are in
  [`docs/measured.md`](docs/measured.md).
- Twenty commands one after the other in a box that stands took 0.5 to 1.0 s, where `docker run` took 5.8 to 8.5 s
  and `podman run` 2.7 to 4.3 s (three earlier rounds). A mark of 4,000 files and 200 MB took 0.019 s, and a fork
  0.005 s, on the development machine.

Where another tool did better: `docker run` was the sooner for Ubuntu in the second round, and `podman run` for
Node 24; one idle Podman container held less than one idle box; and with no image, no sandbox and Firejail read
a tree and made files a little quicker than a box did. [`docs/measured.md`](docs/measured.md) has all of it, with where each number was taken, what was not
looked into and what has not been measured.

## Building it

There is no release yet. With Rust 1.89 or later:

```console
$ rustup target add x86_64-unknown-linux-musl
$ cargo build --release --target x86_64-unknown-linux-musl
$ target/x86_64-unknown-linux-musl/release/cardboard machine
```

It has to be linked statically, as that target makes it: a box's first program is cardboard itself, and in an image
there is no library of your machine's.

## What it needs

Linux with user namespaces, bubblewrap 0.11 or later, and a systemd user session for the limits. Fetching an image
takes `curl` and `tar`, and a patch of a box's work takes `diff`. `cardboard machine` says what your machine has
and what to do about what is missing. A released program carries a bubblewrap of its own for the systems whose
own is too old or missing.

## Not there yet

A machine of its own for code you do not trust at all. And the boundary for machines that forbid namespaces is
begun and not whole: `cardboard make NAME --of DIR --boundary landlock` puts up a box that is held by Landlock,
also inside a container, with no network and no marks yet, see
[`docs/boundary.md`](docs/boundary.md#where-namespaces-are-forbidden-a-box-held-by-landlock).
[`docs/design.md`](docs/design.md) says in which stage each comes.

## Licence

MIT. A released program carries bubblewrap, which is under the LGPL, version 2 or later; its licence is in the
release file beside the program.

# cardboard

**Containers built for coding agents: quick to put up, quick to take apart, and of whatever shape the task needs.**

[Quickstart](#quickstart) · [How a box works](#how-a-box-works) · [Security model](#security-model) · [Documentation](#documentation)

> [!WARNING]
> cardboard is version 0.1.0 and has not been released. Its commands, its files on disk and its record may change
> before a first release. It shares your machine's kernel with what runs in it, and is not yet a boundary for
> code you do not trust at all.

```console
$ cardboard make fix --agent claude --of ~/code/app      # a box with Claude Code in it, your folder at /work
$ cardboard in fix -- claude                             # sign in once. It reaches Anthropic's hosts and no other
$ cardboard in fix -- claude -p "Fix the failing test"   # the agent works in the box, not on your machine
$ cardboard changed fix                                  # what it did to your files, which it never touched
changed  /work/src/tally.js
$ cardboard take fix                                     # its work, written into your folder when you say so
$ cardboard drop fix                                     # gone
```

## What is cardboard?

cardboard is a container system for coding agents. It runs an agent, or anything else you would rather not run
on your machine, in a box: an isolated place with a system of its own, your project under a layer of its own,
and no way out to the network but the one you give it. It is one static program for Linux, with no daemon, no
root on your machine and no image to build.

An agent that may run any command needs a place where any command is safe to run. In a box the agent installs
what it wants as root, edits your project, and breaks things, and none of it reaches your machine: what it
wrote lies in the box's own layer until you read it, take it or throw it away. Because nothing is copied, a box
on an image that is already here is put up, marked, forked and taken apart in hundredths of a second (see
[Performance](#performance)).

cardboard is not a virtual machine and not a replacement for Docker in production. It builds no images and
runs no services for other machines. It takes the images Docker and Podman use, by their names, and is built
for the hour or the afternoon that an agent works on a task.

## How a box works

**A box is an ordinary process on your machine that runs in isolation.** It has its own files, its own
processes, users and host name, its own network with nothing in it, and limits on what it may use. It is not a
virtual machine: there is no second kernel and nothing to boot, which is why a command in a box starts as fast
as a command outside one. The price is that the isolation is the kernel's, and a box is as strong as that.

**Where do its files come from? From an image.** An image is a package of everything a system needs to run: its
programs, its libraries and its settings. `ubuntu:26.04` is one, and any registry hands them out by name. An
image is made of layers, each a set of files added, changed or removed over the one before, and a layer is kept
once on your disk however many images and boxes stand on it.

**A box adds one thin layer of its own on top.** The image's layers are never written to. Whatever a command in
the box writes, a package it installs or a file it edits, goes into the box's layer. Delete the box and nothing
else on your machine has changed.

**Your project is in the box the same way.** Your folder is shown at `/work`, under a second layer of the box's
own. The box reads your files as they are and writes beside them, never into them. `cardboard changed` lists
what it wrote, `cardboard diff` gives it as a patch, and `cardboard take` writes it into your folder.

**A mark seals a layer, and a fork stands on it.** `cardboard mark` turns what the box wrote so far into a layer
that is never written to again, by renaming a folder. `cardboard back` returns the box to any mark, and
`cardboard fork` makes a second box over the same layers. Neither copies a file, so trying something three ways
costs three thin layers.

**The network is closed until you open it.** A box reaches no host at all, the hosts you name, or only the
requests you name. What it was refused, it can ask for, and you answer.

## Security model

A box is held from outside, by things a command in it can't take off. [`docs/boundary.md`](docs/boundary.md)
says what holds a box and what a box is not, and [`docs/gate.md`](docs/gate.md) covers the network.

- **Isolation by the kernel:** each box has namespaces of its own for processes, mounts, network, users and
  host name, no capabilities, and a filter that refuses the system calls that ways out of a sandbox begin with.
  Where namespaces are forbidden, such as inside another container, a box is held by Landlock instead.
- **Your files are never written to:** the box works over a layer of its own. Nothing reaches your folder until
  you run `cardboard take`.
- **Root inside, without root outside:** `--as-root` installs with apt, apk or dnf into the box's own layer.
  To your machine that command is still you.
- **No network by default:** a box is given all of the network, the hosts you name with `--allow`, or the
  single requests you name with `--request`, and nothing else leaves it.
- **Credentials stay outside:** with `--secret NAME@HOST` the box holds a stand-in, and the real value is put
  into its requests on their way to that host alone. The box can use a token and never read it.
- **Asking, and answering:** a command in a box entered with `--ask` asks for a host, a request, a higher limit
  or the use of a value, and waits. A host a program merely tried shows up the same way. You answer once, for
  good, or beforehand by rule. No answer is a no.
- **Limits:** memory, processes, processor time and disk, kept by a cgroup.
- **One record:** every command, host, request, asking, answer and mark of a box is written down outside it,
  where nothing in the box can change it. `cardboard log` reads it.

A box shares your machine's kernel. A machine of its own for code you do not trust at all is planned and not
built. To report a weakness, see [`SECURITY.md`](SECURITY.md).

## Performance

Measured on 2026-12-28 in two rounds, each on a hosted runner with 2 processors and 7.9 GB, beside Docker 29 and
Podman 5. [`docs/measured.md`](docs/measured.md) has every number, where it was taken and what was not measured.

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| A second box on a fetched image, to its first command | 0.02 to 0.04 s | 0.18 to 0.29 s | 0.09 to 0.62 s |
| Python 3.13 by its name, not yet fetched, to a first command | 1.32 s, 1.69 s | 5.24 s, 3.36 s | 1.76 s, 2.79 s |
| Two hundred at once, until all ran | 6.4 s, 12.6 s | 22.0 s, 34.8 s | 196 of 200 after 6 minutes |
| Memory the machine had less of meanwhile | 197 MB, 134 MB | 1,080 MB, 876 MB | 2,952 MB, 3,411 MB |
| Until all two hundred were ended | 0.33 s, 0.34 s | 14.2 s, 21.0 s | 4 min 43 s, 4 min 44 s |

A mark of 4,000 files and 200 MB took 0.019 s and a fork 0.005 s, on the development machine in one round. Work
inside a box took what it takes in a Docker or Podman container, or less. Not every measurement goes
cardboard's way: Docker fetched Ubuntu sooner in one round and Podman fetched Node 24 sooner in one, and a
single idle Podman container holds less memory than a single idle box.

## Agents and compatibility

- **Claude Code** is set up by one command, `cardboard make NAME --agent claude --of DIR`: the image, git and
  the agent, entered with the hosts it talks to and no other.
- **Any other agent** is described by a short file and put up with `--agent FILE`. See
  [`docs/agents.md`](docs/agents.md).
- **The Model Context Protocol:** `cardboard mcp` serves the commands as tools, so an agent puts boxes up, runs
  commands in them, marks, forks and reads what changed.
- **Editors and harnesses:** with `--same-path` your folder has the path it has on your machine, and a command's
  input and output are its own, so a harness starts an agent as `cardboard in NAME -- PROGRAM`.
- **Images** come from any registry by name, with what `docker login` or `podman login` kept where one wants a
  password, or from a folder or archive with `cardboard image add NAME --from DIR`.

## Status and requirements

Stages 1, 2 and 4 of [the design](docs/design.md) are built: images, boxes, marks and forks, the gate and the
record. Stage 3, a box held by Landlock where namespaces are forbidden, runs inside a container and has no
network yet. Stage 5, a machine of its own, is not begun.

cardboard needs Linux with user namespaces, bubblewrap 0.11 or later, and a systemd user session for the
limits. Fetching an image takes `curl` and `tar`, and a patch takes `diff`. It is tested on x86-64 with every
change, and built and tested on ARM64 by the release workflow. `cardboard machine` says what your machine has
and what to do about what is missing.

## Quickstart

There is no release yet, so cardboard is built from source, with Rust 1.89 or later.

1. Build it. It is linked statically, because a box's first program is cardboard itself, and an image has none
   of your machine's libraries.

   ```console
   $ rustup target add x86_64-unknown-linux-musl
   $ cargo build --release --target x86_64-unknown-linux-musl
   $ install -m 755 target/x86_64-unknown-linux-musl/release/cardboard ~/.local/bin/
   ```

2. Check your machine.

   ```console
   $ cardboard machine
   ```

3. Put up a box on an image, with your project in it, and work there.

   ```console
   $ cardboard make fix --image ubuntu:26.04 --of ~/code/app   # an image by its name, your folder at /work
   $ cardboard in fix -- make test                             # a command, as you, in the image's system
   $ cardboard in fix --as-root --network -- apt-get install -y ripgrep
   $ cardboard mark fix set up                                 # sealed by a rename: nothing is copied
   $ cardboard fork fix try-2                                  # a second box on the same layers
   $ cardboard in fix --ask --allow api.example.com -- agent "Fix the failing test"
   $ cardboard changed fix                                     # what was done to your files
   $ cardboard log fix                                         # and everything else, in the order it happened
   $ cardboard back fix 1                                      # what it held at the mark, and nothing is lost
   $ cardboard drop fix try-2                                  # gone; the image was not touched
   ```

## Commands

`cardboard --help` prints what every command takes, and `cardboard --version` the version.

| To | Use |
|---|---|
| Fetch, add, list and remove images | `cardboard image pull IMAGE [--as NAME]`, `image add NAME --from DIR`, `image list`, `image drop` |
| Put a box up and take it apart | `cardboard make`, `cardboard list`, `cardboard drop` |
| Run in a box | `cardboard in`, and `cardboard start`, `said`, `stop` and `port` for what is not waited for |
| Keep and return to a moment | `cardboard mark`, `fork`, `back`, `history` |
| See and take a box's work | `cardboard changed`, `diff`, `take` |
| Answer what a box asks for | `cardboard asked`, `answer`, and `--answer` beforehand |
| Read what a box did | `cardboard log` |
| Say what a box is entered with | `cardboard with` |
| Serve all of it to an agent | `cardboard mcp` |

## Documentation

- [`docs/design.md`](docs/design.md): why cardboard is built this way, its five stages, and which are built.
- [`docs/boundary.md`](docs/boundary.md): what holds a box, root in a box, and the box held by Landlock.
- [`docs/gate.md`](docs/gate.md): hosts, requests and values, and how a box asks and is answered.
- [`docs/agents.md`](docs/agents.md): an agent in a box, a file that describes one, and the MCP server.
- [`docs/record.md`](docs/record.md): every line a box's record can hold, for a person and for a program.
- [`docs/measured.md`](docs/measured.md): every measurement, with its machine and its rounds.
- [`CHANGELOG.md`](CHANGELOG.md): what there is, command by command.

## Contributing

[`CONTRIBUTING.md`](CONTRIBUTING.md) says how a change goes in, and [`AGENTS.md`](AGENTS.md) how the program is
laid out and which rules it keeps. The rules a machine can check are tests in `tests/rules.rs`, and a change
that breaks one is told what to do about it.

## License

MIT, see [`LICENSE`](LICENSE). A released program carries bubblewrap, which is under the LGPL, version 2 or
later; its license is in the release file beside the program.

<img src="docs/assets/logo.svg" alt="The logo: an open cardboard box with a terminal prompt on it" width="112">

# cardboard

A container system for coding agents: one static program for Linux, with no daemon and no root.

[Performance](#performance) · [Install](#install) · [How a box works](#how-a-box-works) · [Security model](#security-model) · [Documentation](#documentation)

> [!NOTE]
> cardboard is new: 0.1.0 is its first release. Its commands and its files on disk may still change.

A coding agent that may run any command needs a place where any command is safe to run. cardboard gives it a
box: an isolated system from any container image, with your project under a layer of its own and no network
but the one you allow. A box is up in hundredths of a second, and in about a third of one where it has a kernel of its
own, so every task, and every attempt at a task, gets a fresh one.

## Performance

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/two-hundred-dark.svg">
  <img alt="Two hundred boxes or containers at once, two rounds. Until all were running: cardboard 9.6 s and 4.5 s, Docker 18.3 s and 13.1 s, Podman 196 of 200 after 6 minutes in both rounds. Memory the machine had less of while they ran: cardboard 498 MB and 461 MB, Docker 1,225 MB and 1,472 MB, Podman 3,373 MB and 3,220 MB. Until all were ended: cardboard 0.30 s and 0.17 s, Docker 10.7 s and 8.4 s, Podman 2 min 41 s in both rounds." src="docs/assets/two-hundred-light.svg" width="760">
</picture>

*Two hundred at once on one machine, each on the Python 3.13 image and running a program that waits. Shorter is
better. Hosted CI runners with 4 processors and 16 GB, Ubuntu 26.04, Docker 29.4.2, Podman 5.7.0; two rounds
on 2026-12-30, one bar each. A box has no network unless it is given one, and the containers had their
default network.*

An agent's day is many short-lived environments, often several at once. Those are the cases measured here,
on the same runners and in the same two rounds:

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| A second box or container on an image that is here, to its first command | 0.025 to 0.028 s | 0.20 to 0.25 s | 0.10 to 0.21 s |
| Python 3.13 by its name, not yet fetched, to its first command | 2.40 s, 3.24 s | 3.74 s, 4.06 s | 3.10 s, 2.93 s |
| Python's library compiled again inside | 2.26 s, 1.68 s | 2.21 s, 1.65 s | 2.14 s, 1.72 s |
| Two hundred at once, until all ran | 9.6 s, 4.5 s | 18.3 s, 13.1 s | 196 of 200 after 6 minutes |
| Memory the machine had less of while they ran | 498 MB, 461 MB | 1,225 MB, 1,472 MB | 3,373 MB, 3,220 MB |
| Until all two hundred were ended | 0.30 s, 0.17 s | 10.7 s, 8.4 s | 2 min 41 s, 2 min 41 s |
| Twenty throwaway ones, one after the other | 1.34 s, 1.35 s | 4.37 s, 3.72 s | 2.35 s, 1.96 s |
| Twenty commands beside a program that is running | 0.14 s, 0.10 s | 0.95 s, 0.79 s | 1.93 s, 1.87 s |

- **What was run.** A first command is `cardboard create BOX --image IMAGE && cardboard exec BOX -- true` beside
  `docker run --rm IMAGE true` and `podman run --rm IMAGE true`. The two hundred are `cardboard exec BOX -- sleep
  900` beside `docker run -d --rm IMAGE sleep 900` and the same for Podman, after the two hundred boxes were put
  up in 0.31 s and 0.25 s. Docker's and Podman's last figure for them includes removing the containers. The twenty are
  `cardboard run`, `docker run --rm` and `podman run --rm`, then `cardboard exec`, `docker exec` and `podman exec`, in two
  other runs of the same day on the same kind of runner.
- **Not every measurement goes cardboard's way.** In one of the two rounds Docker fetched Ubuntu sooner, and Podman Python
  and Node 24. Work inside takes what it takes in a container. And a single idle Podman container holds less memory than a
  single idle box.
- **Take them again.** [`docs/measured.md`](docs/measured.md) has every number with where it was taken and what
  was not measured, and [`measure.yml`](.github/workflows/measure.yml) is the workflow that took them.

## A task, start to end

```console
$ cardboard create fix --agent claude --dir ~/code/app  # a box with Claude Code in it, your folder at /work
$ cardboard exec fix -- claude                          # sign in once. It reaches Anthropic's hosts and no other
$ cardboard exec fix -- claude -p "Fix the failing test" --permission-mode bypassPermissions  # in a box it need not ask
$ cardboard status fix                                  # what it did to your files, which it never touched
changed  /work/src/tally.js
$ cardboard unpack fix                                  # its work, written into your folder when you say so
$ cardboard rm fix                                      # the box is gone, and the image was not touched
```

## What you get

- **Any image, by its name.** `ubuntu:26.04`, `python:3.13-slim`, whatever Docker or Podman would pull. There is
  nothing to build, and a layer is kept once however many boxes stand on it.
- **Your files are not written to until you say so.** A box works over a layer of its own. `cardboard status` lists what it
  did, `cardboard diff` gives it as a patch, and `cardboard unpack` writes it into your folder when you say so.
- **Snapshots and forks that copy nothing.** `cardboard tape` saves what a box holds, `cardboard restore` returns to
  any mark, and `cardboard fork` starts a second box on the same layers. A database in a box is forked with all its data
  [the same way](docs/agents.md#a-database-for-the-agent-in-a-box-of-its-own), one for each try.
- **One task, several tries at once.** `cardboard race fix --ways 4 --check 'npm test' -- claude -p "Fix it"` runs an agent in
  four forks of a box and keeps the first whose work passes the check. The others leave nothing.
- **Set up once.** `cardboard image add NAME --from-box BOX` makes what was installed in one box an image for
  every other, and an agent that was installed for one box is there at once for the next.
- **Packages fetched once.** `cardboard cache add npm --from-box fix` keeps what one box fetched, and every box that is made
  with `--cache npm` has it, also with no network. A box reads a cache and can't change it: only you add to one.
- **A throwaway box in one line.** `cardboard run --image python:3.13 --dir . -- python -m unittest` creates a box, runs the
  command and leaves nothing. With `--unpack`, what it changed lands in your folder if it succeeded, and only then.
- **Root inside, not outside.** The agent installs with apt, apk or dnf as root in its box. On your machine
  that command is still you.
- **A network that is closed until you open it.** All of it, the hosts you name, or single requests. A token
  can be used by a box and never read by it.
- **An agent that asks, and an owner who answers.** A command asks for a host, a request or more memory, and
  waits. A host a tool merely tried shows up the same way. Answer once, for good, or beforehand by rule.
- **One record of everything.** Each command, host, request, answer and snapshot is written down outside the
  box, where nothing in it can change it.
- **Made for agents to drive.** `cardboard create BOX --agent claude` puts Claude Code in a box, and
  `cardboard mcp` serves what an agent needs of it as tools over the Model Context Protocol.

## Install

cardboard needs Linux with user namespaces, on x86-64 or ARM64. A release brings the bubblewrap that it needs. The kernel keeps a box's limits where there
is a systemd user session; [without one](docs/boundary.md#where-no-cgroup-is-to-be-had) cardboard looks after them
itself. Fetching an image takes `curl` and `tar`, and `--network` takes `pasta`, from the package `passt`.

```console
$ curl -fsSL https://raw.githubusercontent.com/JaeMinBird/cardboard/main/install.sh | sh
$ cardboard doctor  # what this machine has, and what to do about the rest
```

Before a release, the script and a first hour with it are tried on Ubuntu 26.04 and 24.04, Debian 13 and 12, Fedora 43,
CentOS Stream 10, Rocky 9, Arch, openSUSE and Alpine, as containers with nothing installed but `curl`.

The script checks the release file against its checksum and puts one program into `~/.local/bin`. Each archive of a release
after 0.1.0 is also signed as made by this repository's own workflow, which
[`SECURITY.md`](SECURITY.md#checking-a-release) says how to check. With `eval "$(cardboard completions bash)"` in `~/.bashrc`,
the Tab key finishes commands, options and the names of boxes and images; zsh and fish have theirs, which
`cardboard help completions` says where to put. This page describes `main`: what the latest release does not have yet is under
Unreleased in the [changelog](CHANGELOG.md).

Or build it from source, with Rust 1.89 or later and a C compiler for musl (`musl-tools` on Debian and Ubuntu). It then uses
the system's bubblewrap, which has to be 0.11 or later. On ARM64 the target begins with `aarch64`:

```console
$ rustup target add x86_64-unknown-linux-musl
$ cargo build --release --target x86_64-unknown-linux-musl
$ install -m 755 target/x86_64-unknown-linux-musl/release/cardboard ~/.local/bin/
```

It is linked statically because a box's first program is cardboard itself, and an image has none of your
machine's libraries. Then create a box on an image, with your project in it:

```console
$ cardboard create tidy --image ubuntu:26.04 --dir ~/code/app  # an image by its name, your folder at /work
$ cardboard exec tidy -- ls /work                              # a command, as you, in the image's system
$ cardboard exec tidy --as-root --allow '*' -- sh -c 'apt-get update && apt-get install -y ripgrep'
$ cardboard tape tidy set up                                   # a snapshot, which copies nothing
$ cardboard fork tidy try-2                                    # a second box on the same layers
$ cardboard exec tidy -- sh -c 'rm -r src && ls'               # whatever happens in it
$ cardboard audit tidy                                         # everything it did, in the order it happened
$ cardboard restore tidy 1                                     # what it held at the snapshot, and nothing is lost
$ cardboard rm tidy try-2
```

## How a box works

```mermaid
flowchart TB
    folder["Your folder: read as it is, never written to"]
    subgraph box["A box"]
        direction TB
        top["The box's own layer: everything its commands write"]
        marks["Marks: sealed layers, never written to again"]
        image["Image layers: fetched once, shared by every box"]
        top --- marks --- image
    end
    gate["The gate: hosts, requests, values and what the box asks for"]
    record["The record: kept outside the box"]
    folder --> box
    box <--> gate
    box --> record
```

**A box is an ordinary process on your machine that runs in isolation.** It is what other tools call a
container: its own files, processes, users and host name, its own network with nothing in it, and limits on
what it may use. There is no second kernel and nothing to boot, unless you ask for that or the box is for an agent, and
without one a command in a box starts as fast as a command outside it.

**Its files come from an image.** An image is a package of everything a system needs to run: its programs, its
libraries and its settings. It is made of layers, each a set of files added, changed or removed over the one
before, and a layer is kept once on your disk however many images and boxes stand on it.

**A box adds one thin layer of its own on top.** The image's layers are never written to. Whatever a command
writes, a package it installs or a file it edits, goes into the box's layer. Delete the box and nothing else on
your machine has changed. Your project is in the box the same way: shown at `/work`, under a second layer of
the box's own.

**Taping a box saves its state.** `cardboard tape` turns what the box wrote so far into a mark: a layer that is never written
to again, by renaming a folder. Going back to a mark, or forking a second box from one, copies no file, so
trying something three ways costs three thin layers.

**cardboard is not a virtual machine,** and not a replacement for Docker in production. A box shares your
machine's kernel unless you give it one of its own, cardboard builds no images, and it runs no services for other machines. It takes the images
Docker and Podman use and is built for the hour or the afternoon that an agent works on a task.

## Security model

A box is held from outside, by things a command in it can't take off. [`docs/boundary.md`](docs/boundary.md)
says what holds a box, [`docs/risks.md`](docs/risks.md) which risks it is for and which not, and
[`docs/gate.md`](docs/gate.md) covers the network.

- **Isolation by the kernel.** Each box has namespaces of its own for processes, mounts, network, users and
  host name, no capabilities, and a filter that refuses the system calls that ways out of a sandbox begin with.
  Where namespaces are forbidden, such as inside another container, a box is held by Landlock instead.
- **No network by default.** A box is given all of the network, the hosts you name with `--allow`, or the single
  requests you name with `--request`, and nothing else leaves it.
- **What is not the box's to see is not there.** `--hide .env` keeps a file of your folder out of the box, and a box for an agent says which
  files at the top of it look like ones to hide.
- **A host for your account alone.** With `--secret-only NAME@HOST` a request with somebody else's key in a line or in its address does not go to
  that host, so a bad package has [no account of its author's](docs/gate.md#a-host-for-your-account-alone) at the host that your agent needs.
- **Credentials stay outside.** With `--secret NAME@HOST` the box holds a stand-in, and the real value is put
  into its requests on their way to that host alone.
- **Limits.** Memory, processes and processor time, kept by a cgroup where there is one, and disk, which cardboard counts.
- **A record the box can't change.** `cardboard audit` reads every command, host, request, answer and mark.

**A box for an agent has a kernel of its own where your machine can give it one,** since an agent runs code that nobody has read: what it
wrote, and what it installed. Any other box has one with `cardboard create BOX --boundary vm`, after `cardboard vm pull` once, and every box that you or an
agent of yours creates from a shell has one where it can, with `export CARDBOARD_BOUNDARY=strongest` in its profile.
Its commands run in a small virtual machine, and that machine runs in a box like any other. It takes a processor that runs virtual
machines and about a third of a second a command. Without it a box shares your machine's kernel. No wall is proof, and nobody outside
this project has reviewed this one: [`docs/risks.md`](docs/risks.md#which-box-for-which-risk) says what each kind holds. To report a weakness, see [`SECURITY.md`](SECURITY.md); please do
not open an issue for one.

## Agents and platforms

| Agent or client | How | Status |
|---|---|---|
| Claude Code | `cardboard create BOX --agent claude --dir DIR` | Run end to end: it fixed failing tests in a box and its commit was taken out |
| Any other agent | A short file and `--agent FILE`, see [`docs/agents.md`](docs/agents.md) | Not yet run by us |
| A program that speaks the Model Context Protocol | `cardboard mcp` | Tested against the protocol, and used by Claude Code |
| An editor or a harness | `cardboard exec BOX -- PROGRAM`, with `--same-path` | Tested |

| Platform | Status |
|---|---|
| Linux on x86-64 | Tested with every change, on Ubuntu 26.04 |
| Linux on ARM64 | Built and tested by the release workflow, but for a box with a kernel of its own, which nobody has run there yet: an agent's box shares your kernel unless you ask for one |
| Ubuntu 24.04, whose bubblewrap is too old | A release carries a bubblewrap of its own; tested by the release workflow |
| Inside a container, or wherever user namespaces are forbidden | `--boundary landlock`: files and processes are held, and there is no network yet |
| GitHub Actions | `- uses: JaeMinBird/cardboard@main` installs the latest release on a Linux runner and makes the runner ready, for boxes with a kernel of their own too |
| Windows, through WSL 2 | Works; it is where cardboard is developed |
| macOS, and Windows itself | Not supported |

Images come from any registry by name, with what `docker login` or `podman login` kept where one wants a
password, or from a folder or archive with `cardboard image add NAME --from DIR`. With `--signed-by cosign.pub` an image
is taken only if whoever has that key signed it with `cosign sign --key`, and nothing of it is fetched otherwise.

## Commands

Commands that had other names up to 0.1.1, such as `make`, `mark` and `take`, still work and say what they are called now, but for `log`, which is
`logs` or `audit`.
`cardboard --help` prints what every command takes, `cardboard help COMMAND` what one takes, and `cardboard --version`
the version.

| To | Use |
|---|---|
| Fetch, add, list and remove images | `cardboard image pull IMAGE [--as NAME] [--signed-by KEY]`, `image add NAME --from DIR`, `image add NAME --from-box BOX`, `image save NAME --to FILE`, `image ship NAME HOST/PATH:TAG`, `image list`, `image rm` |
| Create a box, see what it uses and remove it | `cardboard create`, `cardboard list`, `cardboard usage`, `cardboard disk`, `cardboard rm` |
| Share what package managers fetched between boxes | `cardboard create --cache npm`, `cardboard cache add npm --from-box BOX`, `cache list`, `cache rm` |
| Run one command and leave nothing | `cardboard run`, with `--unpack` to keep what it changed if it succeeded |
| Run in a box | `cardboard open` for a shell, `cardboard exec` for one command, and `cardboard start`, `logs`, `stop` and `port` for what is not waited for |
| Snapshot, fork and go back | `cardboard tape`, `fork`, `restore`, `history`, and `prune` for marks that are not needed any more |
| Try a command several ways at once and keep the first that passes | `cardboard race BOX --ways N`, with `--check LINE`, and `--all` to compare them |
| See a box's work and unpack it into your folder | `cardboard status`, `diff`, `unpack` |
| Answer what a box asks for | `cardboard requests`, `approve` (`--always` for good), `deny`, and `--policy` beforehand |
| Read what a box did | `cardboard audit` |
| Show or set the options that every command in a box runs with | `cardboard config` |
| Serve boxes to an agent as tools | `cardboard mcp` |

## Documentation

- [`docs/design.md`](docs/design.md): why cardboard is built this way, and what is built of it.
- [`docs/boundary.md`](docs/boundary.md): what holds a box, root in a box, and the box held by Landlock.
- [`docs/risks.md`](docs/risks.md): which box for which risk, what comes out of a box, and what nobody has looked at.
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

MIT, see [`LICENSE`](LICENSE). A released program carries [bubblewrap](https://github.com/containers/bubblewrap),
unchanged, which is under the LGPL, version 2 or later, and which cardboard starts as a program of its own. Its
source is beside each release as `...-bubblewrap-source.tar.gz`, with that of the two libraries in it, and
[`packaging/bwrap.sh`](packaging/bwrap.sh) builds it. So it is with [virtiofsd](https://gitlab.com/virtio-fs/virtiofsd), which serves a box with
a kernel of its own its files, and with that kernel, which is Linux, under the GPL, version 2, and is fetched by `cardboard vm pull`:
[`packaging/virtiofsd.sh`](packaging/virtiofsd.sh) and [`packaging/kernel.sh`](packaging/kernel.sh). The folder `licenses` in the release file has the licenses of
bubblewrap, of those libraries and of every Rust package in the program.

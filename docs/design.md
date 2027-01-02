# cardboard: a container system built for agents

Written on 2026-12-27 as the plan the owner agreed to in outline, in shaketable's repository, where cardboard began
as a crate. It is kept up to date here: "Where it stands" below says what is built. The experiments it stands on are summed
up in [`measured.md`](measured.md#the-experiments-the-design-stands-on).

## What it is for

The owner's words: "easy teardown and spinup like a copy w the benefits of a container", and "beat docker and
sandlock on their own turf". And the name: cardboard, because a cardboard box is quick to put up and take apart,
light, and can be made into whatever shape the task needs.

Those are the three tests of every decision here:

| Property | What it means here | Where it is measured |
|---|---|---|
| Quick to put up and take apart | A box from nothing to its first command in hundredths of a second, gone as fast | First command, 200 at once, ending 200 |
| Light | One file to install, no daemon, no root, no image to build | What it adds to a clean machine |
| Any shape | The same box on a machine with namespaces, without them, or behind its own kernel; from any image; with or without root inside | Which machines it starts on, and what each shape costs |

## Why not go on from the copy

shaketable's copy is one folder of changes over one built folder, in a sandbox made of namespaces. Two things the
owner wants do not fit that:

- **What a container has:** an image by name, root inside, installing as it goes. Each would be one more special
  case beside the one folder of changes.
- **Where Sandlock starts:** on a machine that forbids namespaces a copy has nothing to fall back on.

So two parts of the design become things that can vary, where the copy had one fixed answer for each.

## The design

### 1. What a box holds is a stack of layers

A layer is a folder of files and a few lines about it. There are three kinds:

| Kind | Where it comes from | Written to? |
|---|---|---|
| Image | Unpacked from an image by its name, once, for every box that names it | Never |
| Folder | A folder of yours, used where it lies: your built repository | Never by a box |
| Step | The top of a box, sealed | Never again |

A box is a short list of mounts. Each mount is a place in the box (`/`, `/work`, the home folder), a stack of
layers, and a top that takes the writes and belongs to the box alone.

- **Creating a box** is writing down its stacks. Nothing is copied.
- **Forking** is a new box over the same stacks.
- **A mark** seals the tops: each becomes a step layer and a new, empty top is laid over it. Between two commands
  that is a rename. While a command runs the layers under it cannot change, so a mark then is a copy of what
  changed, as shaketable's marks are now.
- **Installing** as root writes into the top of `/`. Sealed, that is a layer other boxes can stand on: an agent's
  set-up, done once.
- **A stack stays short.** An overlay is handed its layers as one line of text that has to fit into a page of
  memory, so how many it takes depends on how long their paths are: about fifty in a store under a home folder.
  When a box would stand on more, its older marks are laid together as one layer, with what they delete carried
  along, and the box stands on that. The marks keep their own layers, so the box still goes back to each.

### 2. What holds a box is a boundary, and there are three

| Boundary | Made of | Starts where | Costs |
|---|---|---|---|
| Namespaces | bubblewrap, an overlay, a network of its own, a cgroup | Where user namespaces are allowed | Work 1.1 to 1.25 times no sandbox, the first command 0.02 to 0.03 s |
| Landlock | Landlock, a seccomp filter, and a whole copy of the files | Wherever the kernel is 5.13 or later: also inside most containers, where the first does not start | Work at the speed of no sandbox; putting up 3 s and 1.3 GB for a 1.3 GB repository |
| A machine of its own | A small virtual machine on KVM, in the sandbox of the first | Where `/dev/kvm` can be opened | About 0.3 s a command and 100 MB, on one machine, and [work on many small files takes longer](boundary.md#a-box-with-a-kernel-of-its-own) |

The same box, the same commands, the same gate. A box says which boundary it wants, or takes the first that this
machine has. A box for an agent takes the strongest: an agent may write or install bad code without meaning to. `cardboard doctor` says which those are.

Inside the namespace boundary a command is either the user it is outside, or root: id 0 in a namespace of one id,
with the filter that answers "done" to `chown` and to becoming another user. That is enough for apt, apk and dnf
(see the experiments). Where the machine has `newuidmap`, a range of ids can come later, for the programs that
check what they were given.

### 3. One gate outside every boundary

What shaketable has already, moved to stand outside whichever boundary is in use: the list of hosts, the values
that stay outside (`--secret`), the requests that may be made (`--request`). Two things are new:

- **Requests from inside.** A command asks for a host, a value or more memory. Whoever started the box, a person or
  a program, says yes or no. Every asking is kept.
- **A timeline.** Every command, every change to the files and every request of a box, in one list.

### 4. No daemon, no root

As now: nothing runs while no command runs, everything a box is lies in files under the user's own folder, and the
program is one static file.

## What it is held against

Each stage ends with these measured on hosted runners, in one table, beside Docker, Podman, gVisor and Sandlock:

| | Now, as shaketable | Docker | Sandlock 0.9.3 | What cardboard has to reach |
|---|--:|--:|--:|---|
| Added to a clean machine | 0 packages, 2 MB | 43 packages, 109 MB | 0 packages, 14.5 MB | Stay under 5 MB |
| The first command, in a new box | 0.03 s | 0.25 s with the image there | 0.01 s | 0.03 s by namespaces; as Sandlock by Landlock |
| 200 serving | 8.8 s | 22.2 s | 7.2 to 7.5 s | No slower than now |
| Ending 200 | 0.2 to 0.9 s | 9.5 s | 0.14 s | No slower than now |
| The twelve tasks | 1.1 to 1.25 times | 1.2 to 1.4 times | 9 to 19 times | No slower than now |
| From an image's name to a command in it | not there | measured with stage 1 | not there | No slower than `docker run` with the image not yet fetched |
| Installing git as root inside | not there | 14.5 s on Ubuntu | not there | No slower than in a container |
| Starts on a machine that forbids namespaces | no | no | yes | yes, by Landlock |

## The stages

Each one ships by itself and leaves shaketable working.

| Stage | What is built | Done when |
|---|---|---|
| 1. Layers and boxes | A crate `cardboard` beside shaketable in one workspace: the layer store, an image by name, a box with `/` and `/work`, a command in it as the user or as root | `cardboard run --image ubuntu:26.04 --as-root --network -- apt-get install -y git` works on a hosted runner, and the table above has its two new rows |
| 2. Marks, forks and shaketable on top | Marks as sealed layers, fork, going back; shaketable's copies become boxes | shaketable's own tests pass on cardboard, and its history costs a rename where it cost a copy |
| 3. The Landlock boundary | A box where namespaces are forbidden | The same commands pass inside a Docker container, where a copy does not start |
| 4. The gate | Requests from inside, and the timeline | An agent asks for a host from inside, is given it, and the timeline shows it |
| 5. A machine of its own | The third boundary | A box on KVM runs the twelve tasks, and its cost is in the table |

## Where it stands, 2027-01-02

| Stage | State |
|---|---|
| 1. Layers and boxes | Done: images by name or from a folder, their parts kept by checksum and fetched at once, a box with `/` and `/work`, a command as you or as root, joining, `cardboard doctor`. Images are made of boxes, written out and sent to a registry. No systemd is needed: where a machine has no cgroup to give, cardboard [looks after the limits itself](boundary.md#where-no-cgroup-is-to-be-had). A repository of its own since 2026-12-28 |
| 2. Marks, forks and shaketable on top | Marks, forks, going back and history are Done, and what changed between any two marks as a list and as a patch. Old marks are laid together when a box stands on more layers than one mount takes. Planned: shaketable's copies as boxes |
| 3. The Landlock boundary | Begun: `cardboard create --boundary landlock` creates a box in no namespace, on this machine's programs and a whole copy of the folder, held by Landlock, a longer filter, and this program answering the calls about a file that Landlock does not hold; see [`boundary.md`](boundary.md#where-namespaces-are-forbidden-a-box-held-by-landlock). It runs inside a Docker container, as root and with no cgroup. Marks, forks and going back are whole copies there. Planned: a network through the gate |
| 4. The gate | The hosts, the values and the requests are there for boxes, one record of what a box did with what each host answered, which can be followed as it is written, and asking from inside for a host, for a request, for a higher limit and for the use of a value that was offered |
| 5. A machine of its own | Begun: `create --boundary vm`, a virtual machine in the sandbox of a box, with all that a box has but `--network`, and what a box for an agent is without being asked; a box that is there can be given one; see [`boundary.md`](boundary.md#a-box-with-a-kernel-of-its-own). Planned: the twelve tasks measured in it, and a start from a machine that stands ready. Not planned: the whole network, for which a program outside the box would have to read whatever the machine sends, with nothing between it and the addresses at which a cloud hands out credentials; `--allow '*:*'` goes through the gate |

Measured against the table above, one round each on a hosted runner: from an image's name to a command in it with
the image not yet fetched, 1.6 s for Python 3.13 where `docker run` took 4.6 s, 7.8 s for Node 24 where it took
29.1 s, and 2.0 s for Ubuntu 26.04 where it took 2.0 s. Installing git as root in a box took 17.3 s on Ubuntu,
1.0 s on Alpine and 18.1 s on Fedora. All of it is in [`measured.md`](measured.md).

## What the research added

Three notes were written from primary sources on 2026-12-27 and 28:
on boundaries, on layers and on what the tools built for agents do. They are working notes and are not in this
repository. Nothing in them was run. What was taken from them, and what is next:

| From | What | State |
|---|---|---|
| Boundaries | A link in an image must not decide where a box mounts: every such place is made real in the box's top first | Done |
| Boundaries | The filter: netlink for routing alone, socket pairs local alone, no out-of-band data, a ceiling on call numbers | Done |
| Layers | The store is the user's alone; set-user-ID bits are dropped from a sealed layer; an image's own list is held against its checksum | Done |
| Layers | Marks by rename, never changing a sealed layer, layers removed by a rename first | Done |
| For agents | What an image says of itself is honoured: its variables and its command | Done |
| For agents | The box as the place the agent itself runs: the folder at its outside path, nothing of cardboard's own on standard output | Done, see [`agents.md`](agents.md). A real agent has been run in a box from start to end: Claude Code, which mended three failing tests and committed, and whose commit was in the folder once its work was taken out. What that run showed is built: a box keeps what it is entered with, `cardboard create --agent claude` creates a box with the agent in it, and `--git-author` gives it the owner's name for commits. Planned: a second and a third agent |
| For agents | The timeline, as lines of JSON outside the box: commands, file changes, connections, values put in | Done, see [`record.md`](record.md) |
| For agents | Requests from inside: hosts and requests first, then values, then limits | Done: hosts, requests, the limits on memory, processes, disk and processor time, and values that were offered, see [`gate.md`](gate.md#asking-from-inside) |
| For agents | One command in a box of its own, with all of its changes or none; and one file that a project checks in for the box its agents work in | Done: `cardboard run --unpack`, and `create --agent FILE` with `"on"`, see [`agents.md`](agents.md#one-command-and-nothing-left) |
| For agents | One task tried several ways at once, and the first that passes kept | Done: `cardboard race`, see [`agents.md`](agents.md#one-task-several-ways-at-once). Planned: a judge that compares those that passed |
| For agents | The same calls for programs: `--json` everywhere, then an MCP server | Done: `--json` on every command that lists or reads, and `cardboard mcp`, see [`agents.md`](agents.md#for-a-program-that-starts-boxes) |
| Layers | An image's parts kept apart by checksum and fetched at once, so that two images share what they share | Done |
| Layers | A box's set-up as an image that other boxes stand on, so that an agent is installed once | Done: `cardboard image add NAME --from-box BOX`, and `create --agent` keeps what it installed, see [`agents.md`](agents.md#a-set-up-of-your-own-for-every-box) |
| Layers | A package cache as layers that boxes share, added to on purpose and by no box | Done: `create --cache` and `cardboard cache add`, see [`agents.md`](agents.md#packages-that-boxes-share). What it saves with real package managers was not measured |
| Layers | Merging old marks into a new layer, with what they delete carried along | Done |
| Layers | Saying that `/work` stands on a folder that may change under it, and offering a frozen copy | Done: `create --dir DIR --frozen`, see [`agents.md`](agents.md#the-folder-as-it-was) |
| Boundaries | The Landlock boundary with a filter that depends on the kernel's version | Begun: the filter refuses what namespaces would have held, and what Landlock's version on the machine does not hold yet. Found on the way: Landlock holds no change to a file's mode, owner or times, so those calls are answered outside |
| Boundaries | A machine of its own. libkrun was to be the first to try; its second version was days old, and Cloud Hypervisor is published as one static program for both processors | Done with Cloud Hypervisor, stage 5 |

What the notes say cardboard should leave alone: being an OCI runtime, speaking Docker's API, building Dockerfiles,
lazy image formats that need a daemon or root, CRIU, and a supervisor that answers calls.

What they found that nobody has in one tool: an image by name with root inside, no daemon, no root on the machine
and no KVM, with the whole agent behind the gate. And two things they found nowhere: one way of asking from inside
that covers hosts, values and limits alike, and one open list of everything a box did.

## What is not decided

- When shaketable takes cardboard from this repository. It carries a copy of the crate as it was on 2026-12-28.
- When the repository is made public, and whether the crate goes to crates.io. Both are the owner's to say.
- The fleet across several machines, which is what Agent Substrate is. One machine first.

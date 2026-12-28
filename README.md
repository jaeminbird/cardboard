# cardboard

A container system built for coding agents. A box is quick to put up and take apart, light, and of whatever shape
the task needs. It grew out of shaketable's copies, and shaketable's sandbox is this crate's.

The design, what it is held against and the stages are in
[`../research/2026-12-27-cardboard/design.md`](../research/2026-12-27-cardboard/design.md). This is stage 1, in
part.

## What works

```console
$ cardboard machine                                      # what this machine has for boxes
$ cardboard make fix --image ubuntu:26.04 --of ~/code/app
fetching ubuntu:26.04
made: fix
$ cardboard in fix -- make test                          # as you, in the image's system, in a copy of the folder
$ cardboard in fix --as-root --network -- apt-get install -y ripgrep
$ cardboard in fix -- rg --version                       # what root installed is the box's own
$ cardboard mark fix set up                              # sealed: a rename, nothing is copied
fix@1
$ cardboard fork fix try-2                               # a second box on the same layers
$ cardboard back fix 1                                   # what it held at the mark, and nothing is lost
$ cardboard drop fix try-2                               # gone, and neither the image nor the folder was touched
```

- **An image** is the files of a Linux, kept once and only read. It is fetched by its name the first time a box
  names it (`ubuntu:26.04`, `quay.io/fedora/fedora:43`), or with `cardboard image pull`. Its parts are fetched and
  unpacked at the same time, each streamed into a sandbox that can write to that part's folder and nothing else,
  and held against its checksum as it goes by. A part is kept once, under its checksum: two images that share a
  part share it on disk, and a part that is here is not fetched again. A box stands on the parts as they are, so
  nothing is merged or copied. An image also comes from a folder or from an archive such as `docker export` writes
  (`cardboard image add`). Images that want a password are not fetched yet.
- **What an image says of itself is honoured:** its variables are the command's, under the ones you give, and
  `cardboard in NAME` with no command runs the one the image names, or a shell. Two things an image says are kept
  and not followed: its folder to start in, since a box starts in `/work`, and its user, since a box's command is
  you, or root when you ask.
- **A box** has the image's system at `/` and your folder at `/work`, each under a top of its own that takes what
  the box writes. Putting one up takes milliseconds and copies nothing.
- **Root in a box** is root over the box's own system: it installs with apt, apk or dnf, and what it installs is in
  the box's layer. No daemon, and no root on this machine. To a command that is not root the system is closed.
- **No network unless you say so:** `--network` for all of it, `--allow HOST` for the hosts you name.
- **Values that stay outside,** `--secret NAME@HOST`, and **only the requests you name,** `--request 'GET HOST/PATH'`,
  as shaketable's copies have them: the same code. See [`../docs/copies.md`](../docs/copies.md#a-value-the-copy-uses-and-never-holds).
- **Limits:** `--memory`, `--processes`, `--cpus` and `--disk`, the first three held by a cgroup.
- **A mark** seals what the box wrote since the mark before, the system and the work alike, as a layer that is
  never written to again, and lays an empty top over it. **A fork** is a second box over the same layers. **Going
  back** says which mark the top lies over, after sealing what was there, so nothing is lost. `cardboard history`
  lists the marks. None of these copies a file. A layer is kept for as long as a box knows it.
- **A link in an image leads no mount out of the box.** Before every command, each place where the box mounts
  something is made a real folder or file in the box's own top, whatever an image or the box's root left there.
- **A second command joins a running box:** the same files, network and limits. In a box whose command is root it
  is root too.

On the development machine, one round each, with an Ubuntu 26.04 image and a folder of 1.15 GB in 42,668 entries:

| | |
|---|--:|
| A box put up on the image and the folder | 0.005 s |
| Its first command | 0.05 s |
| A mark, with 4,000 files and 200 MB written since the last | 0.019 s |
| A fork, and the fork's first command | 0.005 s, 0.044 s |
| A command in a box that lies over 21 marks | 0.041 s |
| Going back to the first mark | 0.003 s |
| Two boxes taken apart | 0.032 s |

On a hosted runner, from an image's name to a command in it with the image not yet fetched, one round each:

| Image | Parts | cardboard | `docker run` |
|---|--:|--:|--:|
| Alpine 3.25 | 1 | 0.88 s | 1.29 s in the round before; 30 s in this one, the first thing Docker did on the machine |
| Ubuntu 26.04 | 1 | 2.00 s | 2.00 s |
| Python 3.13, slim | 4 | 1.64 s | 4.57 s |
| Node 24 | 8 | 7.82 s | 29.13 s |

A second box on a fetched image and its first command: 0.02 to 0.11 s, where `docker run` took 0.25 to 0.26 s.
A second Python, 3.12, on the same Debian as the first: 1.28 s, with three parts fetched and one that was there.
Why Docker took as long as it did with the larger images was not looked into.

## What it needs

What shaketable needs: Linux with user namespaces and a systemd user session. `cardboard machine` says what this
machine has and what to do about what is missing. Fetching an image takes `curl` and `tar`. A box on an image also needs
cardboard itself to be linked statically, as `cargo build --release --target x86_64-unknown-linux-musl` makes it:
the box's first program is cardboard, and in an image there is no library of this machine's.

## Not there yet

Images that want a password, merging old marks into one (a top lies over 100 at most), what changed in a box as
a list and as a diff, a mark of what is in memory, the boundary of Landlock alone, and the machine of its own. The
design says in which stage each comes.

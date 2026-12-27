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
$ cardboard drop fix                                     # gone, and neither the image nor the folder was touched
```

- **An image** is the files of a Linux, kept once and only read. It is fetched by its name the first time a box
  names it (`ubuntu:26.04`, `quay.io/fedora/fedora:43`), or with `cardboard image pull`. Each part is held against
  its checksum and unpacked in a sandbox that can write to the image's own folder and nothing else. An image also
  comes from a folder or from an archive such as `docker export` writes (`cardboard image add`). Images that want a
  password are not fetched yet.
- **A box** has the image's system at `/` and your folder at `/work`, each under a top of its own that takes what
  the box writes. Putting one up takes milliseconds and copies nothing.
- **Root in a box** is root over the box's own system: it installs with apt, apk or dnf, and what it installs is in
  the box's layer. No daemon, and no root on this machine. To a command that is not root the system is closed.
- **No network unless you say so:** `--network` for all of it, `--allow HOST` for the hosts you name.
- **Values that stay outside,** `--secret NAME@HOST`, and **only the requests you name,** `--request 'GET HOST/PATH'`,
  as shaketable's copies have them: the same code. See [`../docs/copies.md`](../docs/copies.md#a-value-the-copy-uses-and-never-holds).
- **Limits:** `--memory`, `--processes`, `--cpus` and `--disk`, the first three held by a cgroup.
- **A second command joins a running box:** the same files, network and limits. In a box whose command is root it
  is root too.

On the development machine an Ubuntu 26.04 image was taken in in 1.7 s, a box on it was put up in 2 ms, its first
command ran in 0.04 s, and three boxes were taken apart in 5 ms. One round each.

## What it needs

What shaketable needs: Linux with user namespaces and a systemd user session. `cardboard machine` says what this
machine has and what to do about what is missing. Fetching an image takes `curl` and `tar`. A box on an image also needs
cardboard itself to be linked statically, as `cargo build --release --target x86_64-unknown-linux-musl` makes it:
the box's first program is cardboard, and in an image there is no library of this machine's.

## Not there yet

Marks and forks, images that want a password, the boundary of Landlock alone, and the machine of its own. The
design says in which stage each comes.

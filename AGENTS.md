# Working on cardboard

Linux only. [`README.md`](README.md) says what it is, and [`docs/design.md`](docs/design.md) why it is built this
way, what is built of it and what comes next.

## Layout

```
src/main.rs        the `cardboard` command: where it begins, and the exit code for each kind of error
src/command/mod.rs       which command is which, and what they share: lines said to a person or to a program
src/command/usage.rs     the usage text, and how each command is written, which is read from that text
src/command/entering.rs  the options a command in a box takes: `open`, `exec` and `config`
src/command/making.rs    `create` and `run`: a new box, with an agent in it where one is named
src/command/images.rs    `image` and `cache`
src/command/started.rs   `start`, `logs`, `stop` and `port`
src/command/marks.rs     `tape`, `fork`, `restore`, `prune` and `history`
src/command/race.rs      `race`
src/command/work.rs      `status`, `diff` and `unpack`
src/command/requests.rs  `requests`, `approve` and `deny`
src/command/audit.rs     `audit`
src/command/lists.rs     `list`, `usage`, `disk` and `rm`
src/command/doctor.rs    `doctor`
src/command/vm.rs        `vm pull`
src/command/completions.rs  `completions`: what a shell offers at the Tab key
src/lib.rs         what a program built on cardboard uses: `cardboard::sandbox`, `cardboard::count`
src/boxes/mod.rs       a box as it is written down and found: what it stands on, its marks, its lock, list, drop
src/boxes/making.rs    creating a box: on an image, on a folder or a copy of one, with an agent in it
src/boxes/running.rs   a command in a box: what it is given, starting, joining, stopping, what it said
src/boxes/marks.rs     tape, fork, restore, prune, history: a layer sealed by a rename, or a whole copy under Landlock
src/boxes/race.rs      one command tried several ways at once, each in a fork, and the first that passes kept
src/boxes/stands.rs    the layers a box stands on: how many one mount takes, and a mark stopped midway
src/boxes/hidden.rs    what of a box's folder is not to be seen in the box: the layer that says so, and all that leaves it alone
src/boxes/changes.rs   what a box changed between any two of its moments
src/boxes/caches.rs    caches of packages that boxes read together, and what one box added kept for all
src/boxes/uses.rs      what the boxes use: memory, processes and time while they run, and the disk
src/boxes/requests.rs  what a box asks for and how it is answered, from this side of the desk
src/together.rs    several layers written out as the one layer that reads the same, for a box with many marks
src/changed.rs     what a box changed: layers read as an overlay reads them, the files that differ, a patch,
                   and the same written into a folder
src/changed/git.rs what of a box's work is git's: taken, left out, kept as the folder has it, or refused
src/changed/others.rs  what of it editors, agents and hooks run by themselves, which is left out unless it is asked for
src/plainly.rs     what a box wrote, shown on a terminal with nothing in it that the terminal acts on
src/mcp.rs         `cardboard mcp`: the commands as tools, in both eras of the Model Context Protocol
src/asking.rs      asking from inside: what a box asks for, the desk it waits on, the answer and what it changes
src/image.rs       images: taken in from a folder or an archive, or fetched; the parts kept by checksum, what a
                   part deletes turned into what an overlay reads, clearing parts no image is made of
src/fetch.rs       a registry: an image's name, the pass, a password that is kept for it, the list for this
                   machine, a part streamed and held against its checksum, what an image says of itself
src/signed.rs      whether an image was signed by a key: the two ways cosign writes that down, held against both
src/record.rs      one record of what a box did: the lines, what a sealed layer holds, a line as a sentence
src/store.rs       where images, parts, layers and boxes are kept, names that are safe as folder names, the time
src/kept.rs        the cache folder, for what can be made again
src/agents.rs      what it takes to put a known agent into a box, as a file describes it; `src/agents/` holds
                   the file for each agent this program knows
src/count.rs       a number with its noun, in the singular when there is one
src/renamed.rs     what commands and options were called up to 0.1.1, which still work
src/near.rs        the name that was meant, where one is near to what was written
src/sandbox/mod.rs     one sandbox: what it is given (`Place`, `System`, `Means`), how it is started and what it
                       says when it is over (`Stayed`)
src/sandbox/stay.rs    a box's sandbox from its start to its end: what is mounted, who watches its limits, who is told
src/sandbox/bwrap.rs   the bubblewrap command line, the bubblewrap that is used (the system's or the carried one)
src/sandbox/vm.rs      a box with a kernel of its own, out here: the sandbox around its machine, and a command that runs in there
src/sandbox/vm/guest.rs  the first program in the machine, which is this one: its system, its limits, its commands
src/sandbox/vm/lines.rs  its network: what listens around the machine is listened for in it, and passed on
src/sandbox/vm/parts.rs  what the machine is made of: fetched once, held against a checksum, and unpacked
src/sandbox/vm/talk.rs  what the two sides say to each other
src/sandbox/inside.rs  the first program in a sandbox, which is this program: who the command is, the filter, exec
src/sandbox/filter.rs  the filter on calls, written out as BPF for x86-64, ARM64 and 32-bit x86
src/sandbox/places.rs  every place a box mounts something, made real in the box's top before a command
src/sandbox/opened.rs  the folders an image opens to everybody, open to a command that is not root too
src/sandbox/cgroup.rs  the limits, in a cgroup of the user's systemd, and what a box uses
src/sandbox/cgroup/stand.rs  the folder that stands in where no cgroup is: what is the box's, its limits, its end
src/sandbox/scope.rs   asking the user's systemd for that cgroup, over its socket
src/sandbox/proxy.rs   the list of hosts, for programs that ask a proxy
src/sandbox/direct.rs  the list of hosts, for programs that do not: names answered inside, sockets held outside
src/sandbox/secret.rs  values that stay outside and requests that are named: the box's TLS ended outside it
src/sandbox/secret/hidden.rs  a test: requests made at random, which no careless server may read as other requests
src/sandbox/join.rs    a second command in a running sandbox
src/sandbox/parting.rs   the first command's end while others go on: who waits for whom, and who is let go
src/sandbox/landlock.rs  a sandbox in no namespace, for where they are forbidden: Landlock's rules, its command
src/sandbox/calls.rs   the calls of such a sandbox that are answered out here: a file's mode, owner, times, watches
src/sandbox/tty.rs     the terminal a command gets when this program is on one
build.rs           lets a build carry a bubblewrap, named by CARDBOARD_BWRAP, and a virtiofsd, by CARDBOARD_VIRTIOFSD
action.yml         the GitHub Action: installs a release on a runner and makes the runner ready
packaging/bwrap.sh builds that bubblewrap, statically, at a commit that is written there, and packs its source and
                   its licences; bwrap-inside.sh is the part that runs in a container
packaging/kernel.sh  builds the kernel of a box with a kernel of its own; kernel-inside.sh is the part that runs in a container, and
                   kernel-settings what is changed in Cloud Hypervisor's settings and why
packaging/clean-systems.sh  a first hour with a build on ten Linux systems with nothing prepared, in containers
packaging/notices.py  the licences of every Rust package in the program, for the release file
tests/boxes/        real boxes, a file for each area (images, running, beside, marks, caches, changes, gate, asking,
                   record, tools, landlock) and main.rs for what they share: the built program, a folder for each
                   test, a registry of their own (registry.py), a small static program that is run inside
                   (probe.rs), somebody at a terminal (terminal.py), a TLS host of their own, and what is tried from inside a box that Landlock
                   holds (alone.py)
tests/rules.rs     the rules of this repository that a machine can hold, each with what to do when it fails
docs/              design.md, gate.md (hosts, requests, values), boundary.md (what holds a box), risks.md (which box
                   for which risk), agents.md (an agent in a box), record.md (what a box did), measured.md
```

## Commands

CI runs exactly this, on Ubuntu 26.04:

```
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo check --locked --target x86_64-unknown-linux-musl     # what a release is built for
cargo test --locked
```

The tests start real sandboxes. They need bubblewrap 0.11 or later, pasta, python3, curl, tar, diff, git,
`systemd-run --user` and Rust's musl target (`rustup target add x86_64-unknown-linux-musl`), with which they build
the static program that runs in a box. `cardboard doctor` says whether a machine has what they need. Run them in
a tree that is a git repository: the tests' folders lie under `target/`.

The lint needs Linux too: one dependency, ring, has C code.

## Rules

**What a machine can hold is held by `tests/rules.rs` and by the lint,** and each says what to do when it fails:

- No comment in the program but `// SAFETY:` above unsafe code. Say it in the code, by a name, a type, an
  assertion or a test, and put what a reader of the design needs into `docs/`.
- A doc comment says what a thing is, in one sentence of three lines at most.
- An option or a command is in the usage text in `src/command/usage.rs`, in `README.md` or a file in `docs/`, and in
  `CHANGELOG.md`.
- Six dependencies. No emoji. A line in the layout above for every file of the program.

When you are corrected, or correct someone, make it a check there before you make it a sentence here.

**What takes judgment:**

- **No test reaches the network.** Fetching is tested against `tests/boxes/registry.py`. Real registries are for
  the `box` job in CI, which is where the timings beside Docker come from.
- **Every number names its machine and how many rounds it was.** What was not measured is said. No number is
  worked out from two others.
- **Held against several tools, never one:** Docker, Podman, gVisor, Sandlock, Firejail, Agent Substrate, whichever
  a reader would otherwise reach for. And no section on what other tools do better: close the gap, or say once
  what the design needs.
- A message says what to write next, as one instruction.
- After touching `src/sandbox/` or `src/fetch.rs`, rehearse the release (`gh workflow run release.yml`): it is the
  only place where the program is built and the tests run on ARM64, and where the carried bubblewrap is used on
  an Ubuntu whose own is too old.
- Commit messages are plain sentences that say what changed, and no line names a tool as an author.

## Done means

1. The commands above pass.
2. What you did not run, you say you did not run.
3. A change goes in by a branch and a pull request, merged after its checks have passed and not before:
   `gh pr checks N --watch` ends with 0 and lists no failure.

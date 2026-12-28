# What was measured

Every number here is one round unless it says otherwise, with the machine it was taken on. Most were taken on
GitHub's hosted runners (4 processors, 16 GB, Ubuntu 26.04), so that anyone can take them again.

## Boxes, measured as cardboard

From an image's name to a command in it, with the image not yet fetched, beside `docker run` of the same image
from the same registry. Two rounds on 2026-12-28, each on a hosted runner of its own, in the `box` job of `ci.yml`,
which takes them again on every change:

| Image | Parts | cardboard | `docker run` |
|---|--:|--:|--:|
| Alpine 3.25 | 1 | 0.88 s, 0.89 s | 30.4 s, 1.46 s |
| Ubuntu 26.04 | 1 | 2.00 s, 1.45 s | 2.00 s, 1.70 s |
| Python 3.13, slim | 4 | 1.64 s, 1.67 s | 4.57 s, 4.10 s |
| Node 24 | 8 | 7.82 s, 6.33 s | 29.1 s, 49.2 s |

- Alpine is the first image in the job, so Docker's time for it has in it whatever Docker does the first time it
  is used on a machine. In the first round that was 30 s. It is no measure of fetching.
- A second box on a fetched image and its first command: 0.02 to 0.11 s, where `docker run` took 0.18 to 0.26 s.
- A second Python, 3.12, on the same Debian as the first: 1.28 s and 1.07 s, with three parts fetched and one that
  was there.
- Installing git as root in a box: 17.3 s and 13.9 s on Ubuntu 26.04 with apt, 1.0 s and 1.0 s on Alpine 3.25 with
  apk, 18.1 s and 16.3 s on Fedora 43 with dnf. In the experiment before cardboard was built, the same in a Docker
  container took 14.5 s, 1.2 s and 15.3 s.
- Why Docker took as long as it did with the larger images was not looked into.

Commands in a box that stands, as an editor or a harness starts them, beside containers with the folder mounted at
its own path. Three rounds on 2026-12-28, each on a hosted runner of its own, in the `box` job, on Python 3.13
slim. Each figure is the time of 20 commands one after the other, and the command was `true`:

| 20 commands | cardboard | Docker | Podman |
|---|--:|--:|--:|
| Each in a sandbox of its own: `cardboard in`, `docker run --rm`, `podman run --rm` | 1.01 s, 0.49 s, 0.73 s | 8.45 s, 6.38 s, 5.78 s | 3.50 s, 4.28 s, 2.71 s |
| Beside a program that is running: `cardboard in`, `docker exec`, `podman exec` | 0.26 s, 0.20 s, 0.27 s | 1.04 s, 0.97 s, 1.16 s | 4.72 s, 4.24 s, 2.14 s |

- The third round was taken with a record kept of every command, which adds two lines to a file for each. The
  first two were taken before boxes kept one.

- Docker and Podman were the runner's own. Which versions they were was not written down.
- Why Podman took longer beside a running container than for a container of its own was not looked into.
- gVisor and Sandlock were not timed this way.

On the development machine (WSL 2, one round each), with an Ubuntu 26.04 image and a folder of 1.15 GB in 42,668
entries:

| | |
|---|--:|
| A box put up on the image and the folder | 0.005 s |
| Its first command | 0.05 s |
| A mark, with 4,000 files and 200 MB written since the last | 0.019 s |
| Such a mark with its files read for the box's record, in another round on another day | 0.029 s |
| A fork, and the fork's first command | 0.005 s, 0.044 s |
| A command in a box that lies over 21 marks | 0.041 s |
| Going back to the first mark | 0.003 s |
| Two boxes taken apart | 0.032 s |

Laying marks together, on the same machine (one round, a build that is not optimised, ext4, the store under a
home folder): the 56th mark of a box was the first for which the line was too long. It laid 47 marks together,
one of them of 4,000 files and 200 MB, in 0.136 s, where a mark that lays nothing together took 0.005 s. The
store then held the 200 MB twice, since ext4 shares nothing between two files. A command in the box afterwards
took 0.06 s.

What a box changed, on the same machine (one round, with a build that is not optimised), over a folder of 1.5 GB
in 51,303 entries:

| | |
|---|--:|
| Listing three files changed and one added | 0.001 s |
| Their patch, 25 lines | 0.003 s |
| Listing 4,004 changes, after 4,000 small files were added | 0.043 s |
| Their patch, 16,025 lines | 1.85 s |

- Neither depends on what the folder holds, only on what the box wrote. A patch starts `diff` once for each file.
- Not held against `docker container diff`, which lists and writes no patch, nor against `git status`.

## The sandbox, measured through shaketable

A box is held by the sandbox that shaketable's copies run in: the same code, which was moved here. These were
taken with `shaketable`, before cardboard had a command of its own. The scripts and the raw results are in
shaketable's repository, under `bench/` and `bench/results/`. They have not been taken again with `cardboard`,
and what differs is that a box on an image has one more overlay, for its system.

**Work inside.** Twelve tasks of a developer's day (a build, a test suite, a search, an archive and the like), as
a multiple of the same tasks with no sandbox:

| | One at a time | Eight at once |
|---|--:|--:|
| No sandbox | 3.8 s | 26 s |
| The sandbox | 4.7 s, 1.25 times | 33 s |
| Docker | 5.1 s | 34 s |
| Podman | 4.9 s | 36 s |
| gVisor | 13.7 s | not taken |
| Sandlock 0.9.3 | 73.5 s | 144 s |

Across three machines the sandbox took 1.09 to 1.25 times the bare time and Docker 1.18 to 1.36 times.

**Limits.** With 512 MB and 256 processes asked for: the sandbox, Docker and Podman stop a program at 496 MB and
at about 255 threads. gVisor and Sandlock let 2,000 threads through.

**What it adds to a clean Ubuntu 26.04.** shaketable with the sandbox: no packages, 2.0 MB fetched, 4.2 MB on
disk. Sandlock: 14.5 MB fetched, 42 MB on disk. Docker from Ubuntu: 38 packages, 76 MB, 287 MB. Docker from
Docker: 43 packages, 109 MB, 428 MB. Podman: 92 packages, 104 MB, 334 MB. Firejail: 94 packages, 88 MB, 399 MB.
The first command after installing: 0.03 s, where Docker took 0.25 to 0.68 s and Podman 0.12 to 0.87 s.

**Beside Agent Substrate,** which keeps agents in pods on Kubernetes, on gVisor or in small virtual machines, on
a hosted runner: it took 2.1 GB and 7 minutes to install and ran 27 pods when idle. A new environment and its first
command took 0.33 s, where the sandbox took 0.036 s. Fifty at once took 12.8 s after 4.3 s to create them, and 46
of the 50 came up, where the sandbox took 1.55 s for 50. An idle environment held 12 to 20 MB, where the sandbox
held 2.2 MB. Its suspend gives all of an environment's memory back, which nothing here does.

## The experiments the design stands on

Run on hosted runners on 2026-12-27, before cardboard was built; the scripts are working notes and are not in
this repository. Package managers as root in a sandbox of the user's own, which calls they are refused and what makes them work; a boundary
of Landlock alone, which ran the twelve tasks at about native speed; what hosted runners and the development
machine have for a machine of its own (KVM for root on x86-64 runners, none on ARM64); and how many layers one
overlay takes (100 were mounted and 400 were not).

That last number was taken with short paths, and it is not a number of layers. On 2026-12-28 a box with 50 marks
did not start on the development machine: bubblewrap hands an overlay its layers as one line of text, with the
folders it writes to, and at 4,629 characters the line was longer than a page of 4,096 bytes. In a store under a
home folder that is about fifty layers. cardboard measures the line now, and lays a box's older marks together
when it would be too long.

## What has not been measured

- The twelve tasks, the limits and 200 at once in a box on an image.
- Memory held by an idle box.
- Fetching beside Podman, and beside Docker with its other image store.
- Anything on ARM64 but the test suite.

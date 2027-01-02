# What was measured

Every number here is one round unless it says otherwise, with the machine it was taken on. Most were taken on
GitHub's hosted runners, so that anyone can take them again. shaketable's were taken on runners with 4 processors
and 16 GB. The runners this repository gets said of themselves on 2026-12-28 that they have 2 processors and
7.9 GB; for the rounds taken here before that day's last, it was not written down. Since the repository is public, which
was on 2026-12-30, they say 4 processors and 16 GB. So figures of the two days are not to be held against each other.

## Boxes beside Docker, Podman and gVisor

Taken on 2026-12-30 with `.github/workflows/measure.yml`, which anyone with the repository can start again. Two rounds,
each on a hosted runner of its own, and both figures are given, the first round's first. The runners said of themselves: 4
processors, 15,983 MB, Ubuntu 26.04 with kernel 7.0.0-1024-azure, Docker 29.4.2, Podman 5.7.0, gVisor's `runsc`
release-20261230.0 as a runtime of Docker. cardboard was the commit `f2610ea`, which is after 0.1.1. The images came from
Google's mirror of Docker's library.

**From an image's name to a command in it,** with the image not yet fetched, and then a second box or container on the
image that is there:

| Image | cardboard | `docker run` | `podman run` |
|---|--:|--:|--:|
| Alpine 3.25 | 1.57 s, 1.86 s | 2.61 s, 2.48 s | 2.28 s, 2.23 s |
| Ubuntu 26.04 | 2.21 s, 2.73 s | 2.55 s, 2.52 s | 3.34 s, 2.97 s |
| Python 3.13, slim | 2.40 s, 3.24 s | 3.74 s, 4.06 s | 3.10 s, 2.93 s |
| Node 24 | 8.69 s, 11.5 s | 13.3 s, 17.3 s | 11.8 s, 9.76 s |
| A second one, on any of the four | 0.025 to 0.028 s | 0.197 to 0.249 s | 0.096 to 0.206 s |

- In the second round Docker was the sooner for Ubuntu, and Podman for Python and for Node 24.

**Work inside,** three pieces of it in the Python image, each timed by the program that does it, so that putting the
sandbox up is not in the figure. 4 GB of memory were asked for with each:

| | cardboard | Docker | Podman | gVisor |
|---|--:|--:|--:|--:|
| Python's library compiled again: many small files read and written | 2.26 s, 1.68 s | 2.21 s, 1.65 s | 2.14 s, 1.72 s | 2.89 s, 2.05 s |
| `/usr` put into an archive in `/tmp` | 0.26 s, 0.23 s | 0.24 s, 0.20 s | 0.21 s, 0.18 s | 0.67 s, 0.44 s |
| Thirty million squares added up | 3.37 s, 1.72 s | 3.31 s, 1.69 s | 3.26 s, 1.71 s | 3.24 s, 1.70 s |

**Limits,** with 512 MB and 256 processes asked for. A program that takes memory a megabyte at a time was stopped when it
held 502 MB in a box, 503 MB in a Docker container, 502 and 503 MB in a Podman container, and 484 MB under gVisor. A
program that starts threads was refused one after 253 in a box and after 255 in a Docker and in a Podman container, in
both rounds.

**Two hundred at once,** each on the Python image and running a program that waits:

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| Until all 200 ran | 9.6 s, 4.5 s | 18.3 s, 13.1 s | 196 of 200 after 6 minutes, in both rounds |
| What the machine had less of memory while they ran | 498 MB, 461 MB | 1,225 MB, 1,472 MB | 3,373 MB, 3,220 MB |
| Until all were ended | 0.30 s, 0.17 s | 10.7 s, 8.4 s with removing them | 2 min 41 s in both rounds, with removing them |

- The 200 boxes were created in 0.31 s and 0.25 s before that, and removed in 0.41 s and 0.48 s after.
- Memory is what `/proc/meminfo` calls available, before and after, with the kernel's own caches given back first.
- **What two hundred boxes hold moves with the machine and the moment.** On two more such runners the same day, three
  builds took turns, twice each: the one that the tables of 2026-12-28 are of, 0.1.1, and this day's. They held 304 to
  426 MB, 248 to 322 MB and 238 to 319 MB. So what those tables have, 197 and 134 MB, is of runners with half the
  processors and is not to be had here, and the program did not come to need more.
- The boxes had no network, and the containers had their default one.
- **Taken again later that day** with what the day had changed (the commit `94afda6`), two rounds on two more such runners: 200
  boxes ran after 5.7 s and 5.9 s and took 464 MB and 465 MB, and 200 Docker containers after 14.0 s and 17.2 s and 1,552 MB
  and 1,318 MB.

**One of each by itself,** on the Python image, running a program that waits, with no network:

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| The program that stays for it | 2,842 kB, 2,838 kB: cardboard itself | 10,792 kB, 10,916 kB: its shim | 510 kB, 505 kB: `conmon` |
| Its cgroup | 1,114,112 bytes, 1,183,744 bytes | 1,077,248 bytes, 794,624 bytes | 774,144 bytes, 770,048 bytes |

**Twenty commands, one after the other,** each `true` on the Python image with a folder of the machine's, in the `box` job
of `ci.yml`, two runs of it the same day, on runners like these:

| 20 commands | cardboard | Docker | Podman |
|---|--:|--:|--:|
| Each in a box created for it and removed: `cardboard run`; `docker run --rm`, `podman run --rm` | 1.34 s, 1.35 s | 4.37 s, 3.72 s | 2.35 s, 1.96 s |
| Each in a box that stands: `cardboard exec` | 0.60 s, 0.64 s | | |
| Beside a program that is running: `cardboard exec`, `docker exec`, `podman exec` | 0.14 s, 0.10 s | 0.95 s, 0.79 s | 1.93 s, 1.87 s |

## The same on smaller runners, two days before

Taken on 2026-12-28 with `.github/workflows/measure.yml`, which anyone with the repository can start again. Two
rounds, each on a hosted runner of its own, and both figures are given, the first round's first. The runners said
of themselves: 2 processors, 7,931 MB, Ubuntu 26.04, Docker 29.4.2, Podman 5.7.0, gVisor's `runsc`
release-20261228.0 as a runtime of Docker. The second runner was the slower of the two in everything.

**From an image's name to a command in it,** with the image not yet fetched, from Amazon's copy of Docker's
library, and then a second box or container on the image that is there:

| Image | cardboard | `docker run` | `podman run` |
|---|--:|--:|--:|
| Alpine 3.25 | 0.74 s, 0.88 s | 1.07 s, 1.16 s | 1.07 s, 3.23 s |
| Ubuntu 26.04 | 1.41 s, 1.78 s | 2.16 s, 1.49 s | 1.86 s, 2.97 s |
| Python 3.13, slim | 1.32 s, 1.69 s | 5.24 s, 3.36 s | 1.76 s, 2.79 s |
| Node 24 | 6.52 s, 29.0 s | 28.1 s, 45.4 s | 14.7 s, 18.4 s |
| A second one, on any of the four | 0.018 to 0.043 s | 0.18 to 0.29 s | 0.087 to 0.62 s |

- In the second round Node 24 took cardboard 29.0 s, where it took 6.5 s in the first, and Podman was the sooner
  there. Why was not looked into. A registry that says to slow down is asked again after a wait, and that
  registry said so to these runners several times that day.
- In the second round Ubuntu took Docker 1.49 s and cardboard 1.78 s.

**Work inside,** three pieces of it in the Python image, each timed by the program that does it, so that putting
the sandbox up is not in the figure. 4 GB of memory were asked for with each:

| | cardboard | Docker | Podman | gVisor |
|---|--:|--:|--:|--:|
| Python's library compiled again: many small files read and written | 1.42 s, 2.29 s | 1.55 s, 2.53 s | 1.55 s, 2.58 s | 1.86 s, 2.92 s |
| `/usr` put into an archive in `/tmp` | 0.20 s, 0.27 s | 0.74 s, 1.17 s | 0.82 s, 1.18 s | 0.66 s, 0.86 s |
| Thirty million squares added up | 1.62 s, 3.25 s | 1.51 s, 3.27 s | 1.58 s, 4.37 s | 1.52 s, 4.18 s |

- A box's `/tmp` is a folder of the machine's, and a container's lies on its overlay. That is probably the
  archive's difference, and it was not looked into.
- No sandbox at all was not timed beside them: the same files are not on the runner.

**Limits,** with 512 MB and 256 processes asked for. A program that takes memory a megabyte at a time was stopped
when it held 502 MB in a box, 503 MB in a Docker and in a Podman container, and 484 and 492 MB under gVisor. A
program that starts threads was refused one after 253 in a box and after 255 in a Docker and in a Podman
container, in both rounds. Under gVisor that program gave no number, and why was not looked into.

**Two hundred at once,** each on the Python image and running a program that waits:

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| Until all 200 ran | 6.4 s, 12.6 s | 22.0 s, 34.8 s | 196 of 200 after 6 minutes, in both rounds |
| What the machine had less of memory while they ran | 197 MB, 134 MB | 1,080 MB, 876 MB | 2,952 MB, 3,411 MB |
| Until all were ended | 0.33 s, 0.34 s | 14.2 s, 21.0 s with removing them | 4 min 43 s, 4 min 44 s with removing them |

- The 200 boxes were created in 0.56 s and 0.75 s before that, and removed in 0.011 s and 0.023 s after.
- Memory is what `/proc/meminfo` calls available, before and after, with the kernel's own caches given back
  first. It is everything the 200 cost the machine: the programs that wait, what holds them, and what the tool
  keeps running for each.
- With Podman, no longer than five minutes was waited for the last of the 200, and four never ran.
- gVisor was not taken 200 at once.

**One of each by itself,** on the Python image, running a program that waits, with no network. Taken in a later
run of the same workflow that day, two rounds on two runners like the ones above. Two things are read for each:
the memory of its cgroup, and the proportional set size of the one program outside the cgroup that stays for as
long as it runs.

| | cardboard | Docker | Podman |
|---|--:|--:|--:|
| The program that stays for it | 2,116 kB, 2,116 kB: cardboard itself | 11,096 kB, 10,920 kB: its shim | 519 kB, 517 kB: `conmon` |
| Its cgroup | 1,155,072 bytes, 1,167,360 bytes | 655,360 bytes, 614,400 bytes | 335,872 bytes, 561,152 bytes |

- A Podman container held less than a box, by both figures. What the 1.2 MB of a box's cgroup is made of beside
  the program that waits was not looked into.
- On ARM64, two rounds on runners with 2 processors and 7,905 MB: a box held 1,920 kB in the program that stays
  for it, in both rounds, and 958,464 and 962,560 bytes in its cgroup. A Docker container: 10,836 and 10,580 kB
  in its shim, 679,936 and 565,248 bytes. A Podman container: 495 and 499 kB in `conmon`, 307,200 and 503,808
  bytes.
- Docker's daemon, which all its containers share, is in neither figure.
- These are one of each. Two hundred together are in the table above, where the containers had a network and
  the boxes had none: the two do not say the same thing, and neither was worked out from the other.

## A box on the machine's own programs, beside Sandlock, Firejail and no sandbox

Sandlock and Firejail put no image under a command: they hold it on the machine's own system. So does a box that
is created without an image, and that is where the three are held against each other, and against nothing at all.
Taken on 2026-12-28 with `.github/workflows/measure.yml` on branches named `measure/part-4` and
`measure/part-arm-4`, two rounds each, every round on a hosted runner of its own. Both figures are given, the
first round's first. The same steps were run three times before that day, on other runners, as rows were added.
Those runs show what these show, but for the two things that are said below of them.

Four pieces of work with the runner's own Python, each timed by the program that does it, and done once before
any of it was timed, so that no tool was the one that read the files from the disk.

On x86-64: 2 processors, 7,930 MB and 7,931 MB, Ubuntu 26.04 with kernel 7.0.0-1024-azure, Sandlock 0.9.3,
Firejail 0.9.72.

| | Compiling Python's library | Reading it and `/usr/include` into an archive | 5,000 small files made, read, removed | Counting |
|---|--:|--:|--:|--:|
| No sandbox | 1.30 s, 1.13 s | 0.21 s, 0.28 s | 0.18 s, 0.31 s | 1.42 s, 1.51 s |
| No sandbox, in a cgroup like a box's | 1.30 s, 1.15 s | 0.23 s, 0.27 s | 0.18 s, 0.31 s | 1.46 s, 1.35 s |
| cardboard | 1.32 s, 1.18 s | 0.28 s, 0.38 s | 0.27 s, 0.47 s | 1.67 s, 1.70 s |
| cardboard, made by a bubblewrap outside AppArmor | 1.46 s, 1.26 s | 0.23 s, 0.28 s | 0.25 s, 0.44 s | 1.50 s, 1.43 s |
| Sandlock, its work folder copied on a write | 1.94 s, 2.07 s | 2.27 s, 3.17 s | 33.24 s, 72.61 s | 1.44 s, 1.37 s |
| Sandlock, writing to the folder | 1.75 s, 1.64 s | 2.10 s, 2.94 s | 1.22 s, 1.84 s | 1.47 s, 1.38 s |
| Firejail | 1.29 s, 1.13 s | 0.22 s, 0.28 s | 0.18 s, 0.31 s | 1.46 s, 1.44 s |

On ARM64: 2 processors, 7,905 MB, Ubuntu 26.04 with the same kernel, Firejail 0.9.72. Sandlock 0.9.3 has no
program for that processor among the files of its release.

| | Compiling Python's library | Reading it and `/usr/include` into an archive | 5,000 small files made, read, removed | Counting |
|---|--:|--:|--:|--:|
| No sandbox | 0.80 s, 1.22 s | 0.14 s, 0.20 s | 0.13 s, 0.18 s | 1.62 s, 2.21 s |
| No sandbox, in a cgroup like a box's | 0.81 s, 1.24 s | 0.15 s, 0.20 s | 0.13 s, 0.18 s | 1.55 s, 2.22 s |
| cardboard | 0.83 s, 1.28 s | 0.18 s, 0.26 s | 0.18 s, 0.28 s | 1.64 s, 2.30 s |
| cardboard, made by a bubblewrap outside AppArmor | 0.92 s, 1.30 s | 0.14 s, 0.20 s | 0.17 s, 0.26 s | 1.65 s, 2.30 s |
| Firejail | 0.81 s, 1.27 s | 0.14 s, 0.21 s | 0.13 s, 0.19 s | 1.55 s, 2.22 s |

- **What each was given.** A box: a layer of its own over the folder, so that nothing it writes reaches the
  folder, no network, 4 GB, and its filter on calls. Sandlock in its first row: the same promise about the folder,
  by copying on a write, and 4 GB. Sandlock in its second row and Firejail write into the folder itself. Firejail
  had no network and no profile, and no limit on memory. The cgroup of the second row has what a box's has: 4 GB
  of memory, 256 processes, and processor time shared out among groups.
- **Where a box was behind, and why.** At reading the tree a box was behind no sandbox and Firejail in every
  round. On Ubuntu the system's bubblewrap runs under an AppArmor profile, which it has by its path, and so does
  everything it starts: a program in such a box said of itself that it runs under `bwrap//&unpriv_bwrap`, in
  enforce mode, and every file it opens is looked at. The same box made by a copy of that bubblewrap at another
  path runs under no profile, and read the tree in what the two rows without a sandbox took, in all four rounds:
  0.23 s and 0.28 s where those took 0.21 to 0.28 s, and on ARM64 0.14 s and 0.20 s where those took 0.14 to
  0.20 s. The cgroup is not it: with nothing around the work but a cgroup like a box's, it took what it takes
  with none. cardboard
  uses the system's bubblewrap on Ubuntu because by Ubuntu's settings it is the only program that may make such
  a sandbox, and these runners had that setting switched off.
- **At making files a box was behind in every round, under either bubblewrap.** It is the only one of the quick
  ones that writes to a layer and not to the folder.
- **At counting a box was behind on x86-64 in this run,** 1.67 s and 1.70 s where no sandbox took 1.42 s and
  1.51 s, and level with it when made outside AppArmor. In the three runs before, a box was level with no
  sandbox at counting in four rounds on x86-64 and behind it in two (2.27 s to 1.82 s, and 2.25 s to 1.79 s).
  On ARM64 it took 1.64 s and 2.30 s in this run, where no sandbox took 1.62 s and 2.21 s. Counting by itself
  is not slower in a box. In one more run on x86-64, two rounds, it was done alone, three times each and in
  turns: 1.48 s, 1.41 s and 1.41 s with no sandbox, 1.40 s, 1.40 s and 1.41 s in a box, and 1.42 s each time in
  a box made outside AppArmor, in the first round, and in the second 0.94 s, 0.90 s and 0.90 s, 0.94 s, 0.90 s
  and 0.91 s, and 1.00 s, 0.91 s and 0.89 s. In the table it is counted by the program that has just made and
  removed the files. What of that work was still going on in a box, and took time from the counting on a runner
  of two processors, was not looked into.
- **At compiling the box outside AppArmor was the slowest of the quick ones,** in all four rounds. Why was not
  looked into.
- **Sandlock's copy-on-write.** In the first run of that day the files were 20,000, and nothing was done once
  first. One round got through it: 515 s under Sandlock with its work folder copied on a write, where it took
  0.74 s with no sandbox, 1.21 s in a box and 0.74 s under Firejail. The other round was stopped while Sandlock
  was at it.
- **Limits under Sandlock,** with 512 MB and 256 processes asked for, as they were read for the others above:
  the program that takes memory was stopped at 505 MB in both rounds, and the program that starts threads had
  started 8,355 and 8,359 when it was refused one. What its limit on processes counts was not looked into.
- Two hundred at once were not taken with Sandlock or Firejail.

## Many boxes at once, with a kernel of their own and without

Taken on 2027-01-02, two rounds on one hosted runner, which is a virtual machine itself: 4 processors, 15,982 MB, Ubuntu 26.04 with kernel
7.0.0-1024-azure. Each box stood on Alpine and ran `sh -c 'echo up; exec sleep 300'` with 1,024 MB. All were started at one moment, looked at 5 s after
the last had said that it was up, and stopped at one moment. Both figures are given. The processors' time is that of the whole machine.

| | At once | All up after | The machine had less memory by | Processor time in 10 s of doing nothing | All stopped after |
|---|--:|--:|--:|--:|--:|
| A kernel of its own | 1 | 0.52, 0.46 s | 47, 100 MB | 0.10, 0.20 s | 0.07, 0.05 s |
| | 10 | 2.64, 2.61 s | 961, 963 MB | 0.15, 0.18 s | 0.18, 0.17 s |
| | 20 | 5.42, 5.41 s | 1,901, 1,886 MB | 0.36, 0.27 s | 0.32, 0.30 s |
| | 40 | 11.7, 11.3 s | 3,789, 3,769 MB | 0.45, 0.39 s | 0.63, 0.67 s |
| This machine's | 1 | 0.08, 0.08 s | none | 0.15, 0.11 s | 0.03, 0.03 s |
| | 10 | 0.14, 0.14 s | none | 0.10, 0.09 s | 0.03, 0.03 s |
| | 20 | 0.22, 0.22 s | 3 MB, none | 0.11, 0.18 s | 0.04, 0.04 s |
| | 40 | 0.46, 0.43 s | 16, 19 MB | 0.12, 0.14 s | 0.06, 0.06 s |

- "None" is where more memory was free than before, which is what else the runner does.
- A kernel has to start, and four processors start four at a time. So it is the starting of many at one moment that costs, and little once they are up.
- This was not held against other tools that give a kernel of its own, and not measured on a machine that is not a virtual one.

## A box held by Landlock, beside a box in namespaces, Firejail, Docker, Podman and no sandbox

Taken on 2026-12-28 on the development machine, three rounds, all three given: 20 processors, 15.9 GB, kernel
6.18 in WSL 2, ext4, Landlock in its seventh version, Docker and Podman with `ubuntu:26.04` already there,
Firejail with `--noprofile --net=none`. On this machine a box held by Landlock has the calls that Landlock does
not hold refused and not answered; with them answered it was not measured. The folder was `/usr/include` copied
once: 2,603 files, 30 MB. Each figure is one command with its start, but for the first row, which is twenty. The
work was done once in each before anything was timed.

| | No sandbox | Firejail | A box held by Landlock | A box in namespaces | `docker run --rm` | `podman run --rm` |
|---|---|---|---|---|---|---|
| Twenty commands, one after the other | 0.01, 0.01, 0.01 s | 0.03, 0.02, 0.02 s | 0.37, 0.24, 0.20 s | 1.07, 1.06, 1.20 s | 6.45, 7.19, 6.82 s | 7.04, 7.57, 7.68 s |
| 5,000 files of 2 bytes made, read and removed | 0.07, 0.07, 0.07 s | 0.08, 0.07, 0.08 s | 0.09, 0.13, 0.12 s | 0.19, 0.18, 0.16 s | 0.39, 0.42, 0.38 s | 0.41, 0.40, 0.42 s |
| Counting to 300,000 in the shell | 0.21, 0.21, 0.21 s | 0.21, 0.21, 0.21 s | 0.25, 0.26, 0.25 s | 0.26, 0.26, 0.25 s | 0.53, 0.51, 0.49 s | 0.54, 0.58, 0.53 s |
| Reading the tree | 0.03, 0.03, 0.03 s | 0.03, 0.03, 0.03 s | 0.09, 0.07, 0.05 s | 0.09, 0.11, 0.09 s | 0.34, 0.34, 0.34 s | 0.31, 0.35, 0.37 s |

Creating a box on that folder and removing it: 0.01 s and under 0.01 s in namespaces, in all three rounds,
and 0.09 s and 0.01, 0.02 and 0.02 s held by Landlock, which copies the folder and reads every file of it once
for its checksum. Taken again when a command got a warden over it, which is what these figures are with.

- **A command in a box held by Landlock starts sooner than in a box in namespaces** on this machine, and both far
  sooner than a container that is made for each command. Firejail and no sandbox are sooner than either.
- **Firejail and Docker and Podman wrote to the folder itself here.** A box wrote to its own top or its own copy.
- **Inside a container,** as root in a Docker container of `ubuntu:26.04` on the same machine, with no cgroup to
  be had, three rounds: twenty commands took 0.05, 0.05 and 0.05 s in a box held by Landlock and 0.01 s in every
  round with no sandbox; 5,000 small files 0.11 s in every round in a box and 0.10, 0.11 and 0.11 s with none;
  reading a tree of 3,513 files 0.04, 0.05 and 0.04 s in a box and 0.04 s in every round with none. A box in
  namespaces does not start in such a container. Firejail, Docker and Podman were not tried in one, so this
  stands beside no sandbox alone.
- Not measured: a file system that shares what two files hold, and any of it on a hosted runner or on ARM64. A
  large folder is in the table of earlier rounds below: 2.26 to 2.66 s to create a box on 1.5 GB.

## The same images as Docker's, file by file

Held against each other on 2026-12-29 on the development machine: every file, folder and link of an image as cardboard
lays its parts together, and as `docker export` writes a container of the same image. Kind, mode, size, SHA-256 and
where a link leads. Left out are owners, since in a box everything is the user's; the bits by which a file runs as its
owner or group, which cardboard takes off; the owner's own bits, which it adds where an image leaves them out; and
what Docker lays into every container.

| Image | Parts | Files, folders and links | Different |
|---|--:|--:|--:|
| Alpine 3.25 | 1 | 514 | 0 |
| Ubuntu 26.04 | 2 | 6,653 | 0 |
| Python 3.13, slim | 4 | 5,626 | 0 |
| Node 24, slim | 5 | 7,206 | 0 |
| Fedora 43 | 1 | 8,810 | 0 |

## What a command costs, since cardboard asks systemd itself

Taken on 2026-12-29 on the development machine: 20 processors, 15.9 GB, kernel 6.18 in WSL 2, Ubuntu 26.04, Docker
and Podman with the image there and no network, release builds. "Before" is cardboard as it was the day before, which
started `systemd-run` for a cgroup and bubblewrap for its version with every command. Not taken on a hosted runner,
where the other tables are from: those are of cardboard as it was before.

| Twenty, one after the other | Rounds | |
|---|--:|--:|
| A command in a box that is there, before | 4 | 0.96 to 1.23 s |
| A command in a box that is there | 4 | 0.20 s in every round |
| `cardboard run --image ubuntu -- true`: a box created, a command in it, the box removed | 3 | 0.20 to 0.24 s |
| `docker run --rm ubuntu:26.04 true` | 3 | 6.51 to 6.62 s |
| `podman run --rm ubuntu:26.04 true` | 3 | 6.26 to 6.69 s |

| Two hundred boxes on that image at once, three rounds | Before | Now |
|---|--:|--:|
| Put up | 0.40 s in every round | 0.14 to 0.15 s |
| Until all ran | 4.00 to 4.01 s | 3.07 to 3.11 s |
| Memory the machine had less of while they ran | 333 to 471 MB | 343 to 416 MB |
| Until all were ended | 0.08 to 0.14 s | 0.09 to 0.21 s |

- **What a box that stays still waits for.** The kernel writes a file system's journal when an overlay on it is
  taken down, and a box's next command can't begin before that. A command in a box on an image took a median of
  11 to 16 ms on this machine, and up to 120 ms where that write fell due. `cardboard run` does not wait for it.

## Boxes, measured as cardboard: earlier rounds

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
| Each in a sandbox of its own: `cardboard exec`, `docker run --rm`, `podman run --rm` | 1.01 s, 0.49 s, 0.73 s | 8.45 s, 6.38 s, 5.78 s | 3.50 s, 4.28 s, 2.71 s |
| Beside a program that is running: `cardboard exec`, `docker exec`, `podman exec` | 0.26 s, 0.20 s, 0.27 s | 1.04 s, 0.97 s, 1.16 s | 4.72 s, 4.24 s, 2.14 s |

- The third round was taken with a record kept of every command, which adds two lines to a file for each. The
  first two were taken before boxes kept one.

- Docker and Podman were the runner's own. Which versions they were was not written down.
- Why Podman took longer beside a running container than for a container of its own was not looked into.
- gVisor and Sandlock were not timed this way.

On the development machine (WSL 2, one round each), with an Ubuntu 26.04 image and a folder of 1.15 GB in 42,668
entries:

| | |
|---|--:|
| A box created on the image and the folder | 0.005 s |
| Its first command | 0.05 s |
| A mark, with 4,000 files and 200 MB written since the last | 0.019 s |
| Such a mark with its files read for the box's record, in another round on another day | 0.029 s |
| A fork, and the fork's first command | 0.005 s, 0.044 s |
| A command in a box that lies over 21 marks | 0.041 s |
| Going back to the first mark | 0.003 s |
| Two boxes removed | 0.032 s |
| A box created on a frozen copy of a folder of 1.5 GB in 47,440 files, on ext4, where it is a whole copy: three rounds on 2026-12-28 on the development machine, with the files in memory already, the copy made by cardboard itself | 1.12 s, 1.24 s, 1.25 s; with a build that is not optimised 1.57 s, 1.32 s, 1.31 s. Made by `cp`, as it was until that day, a folder of 1.2 GB in 40,241 files had taken 0.94 s, 0.95 s, 1.24 s with a build that is not optimised |
| A box held by Landlock created on the same folder, which copies it and reads every file once more for its checksum: three rounds, the same day and machine | 2.26 s, 2.28 s, 2.66 s; with a build that is not optimised 2.75 s, 2.77 s, 2.66 s |
| The same box created on the folder itself, that day | 0.003 s |

One command tried several ways at once with `cardboard race --all -- true`, on the same machine on 2026-12-29 (three
rounds), in a box on this machine's programs that had written 2,000 files. From the start of `cardboard race` to its
end, with each way forked, its command run and its box kept:

| Ways | |
|--:|--:|
| 1 | 0.067 s, 0.065 s, 0.064 s |
| 4 | 0.056 s, 0.056 s, 0.057 s |
| 16 | 0.219 s, 0.231 s, 0.220 s |
| 64 | 0.863 s, 0.835 s, 0.833 s |

The first of each round also sealed what the box had written since its last mark, where there was something. What the
ways do is not in it: an agent's work takes as long as it takes.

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

- The twelve tasks in a box on an image, and anything beside no sandbox at all for a box on an image.
- Sandlock and Firejail two hundred at once. gVisor two hundred at once.
- A frozen copy on a file system that shares what two files hold, where it should copy names alone.
- One idle box with a network, and what the 1.2 MB of an idle box's cgroup is.
- Fetching beside Docker with its other image store.
- What a command costs with the record kept against without it, on one machine.
- On ARM64: anything on an image, two hundred at once, and Sandlock.
- A box made by the carried bubblewrap of a release, which is outside AppArmor as the copy in the table is.

# What holds a box

A box is held by three things at once. (Where namespaces are forbidden it is held another way, by
[Landlock](#where-namespaces-are-forbidden-a-box-held-by-landlock).) Each is put on before the command starts, covers everything the command
starts and a command that joins, and can't be taken off from inside.

1. **Namespaces.** The box has its own processes, its own mounts, its own network with nothing in it, its own host
   name, which is the box's name and not this machine's, and its own users. It sees the image's system at `/`, your folder at `/work` or at the path it has on
   this machine, a home folder and a `/tmp` of its own, and nothing else of this machine.
2. **No rights in the kernel.** A command in a box has no capabilities, and can make no namespace in which it would
   have some.
3. **A filter on calls.** The calls that ways out of a sandbox of this kind have begun with are answered with an
   error before the kernel does anything for them.

Of what the program that starts cardboard has open, a box is handed the command's input and its two outputs and nothing
else. An editor or a harness that had a folder open would otherwise have given the box a way to all that is in it.

And a cgroup holds what the box may use: memory, processes and processor time, with a limit on disk beside it.

On Ubuntu there is a fourth, which is the system's and not cardboard's: the system's bubblewrap runs under an
AppArmor profile that it has by its path, and everything it starts runs under that profile's own for what a
sandbox holds (`bwrap//&unpriv_bwrap`). cardboard uses the system's bubblewrap there, since by Ubuntu's
settings no other program may make such a sandbox. It costs something where many files are opened:
[`measured.md`](measured.md#a-box-on-the-machines-own-programs-beside-sandlock-firejail-and-no-sandbox) has what.

Ubuntu 26.04 has profiles by path for some small programs too, and in a box on an image those programs do not start. Seen
with `hostname`, `dig`, `nslookup`, `man`, `who`, `lsblk` and `mysqld`: `libc.so.6: cannot apply additional memory protection after
relocation`. The kernel's log says that such a profile can't tell where the image's library lies (`disconnected path`). A
box on the machine's own programs starts them. An install that runs one stops there, as PostgreSQL's does on Ubuntu and
Debian images with `hostname`. The profile can be taken off, which takes it off that program everywhere on your machine:

```
sudo ln -s /etc/apparmor.d/hostname /etc/apparmor.d/disable/
sudo apparmor_parser -R /etc/apparmor.d/hostname
```

## Root in a box

`--as-root` makes the command user 0 in the box's own users. To this machine it is still you: it can write what you
can write, which in a box is the box's own layer. It installs with apt, apk or dnf, and what it installs is there
for the next command.

- **Giving a file to another user** is answered as done and changes nothing: a box has one user to give files to.
  Package managers ask for it and go on.
- **What a file may do beyond its user** (its capabilities, as `ping` and web servers have them) can't be given in a box, and
  rpm stops at a package that has such a file. So dnf is told to leave them out (`tsflags=nocaps`), by a file of cardboard's
  that root in the box finds among dnf's settings. For the older dnf, as CentOS Stream 9 and 10 have it, which reads no such file, it is
  an alias for each of its commands that install. `rpm` by itself wants `--nocaps`.
- **To a command that is not root the system is closed:** it is mounted read-only for that command. What stays open are the
  folders that the image itself opens to everybody, as those of Rust, Go and Ruby do with the folder that `cargo`, `go` and
  `gem` fill, those in which it says that its data goes (`VOLUME`), and the one its commands start in (`WORKDIR`), but for a folder that is reached by a link. What is written there is the box's work like what root installs, and the image has none of it. Of the
  first kind the uppermost are looked for once, when an image is taken in, and 64 at most. They stay open whatever mode a
  command in the box gives them.
- **A command that is not root is `user`,** with `/home/user`, whatever image it is: the image's lists of users and
  groups are shown to it with that name before all others. Where the image has another `user`, it is `user-` and its number.
- **Set-user-ID bits are taken off** what a mark seals, of the system, the work and the home folder alike.

- **Every port of the box is root's,** those below 1024 too, and also a command's that is not root where the image names such a
  port (`EXPOSE`), as nginx's names 80, or where the box has a way out. The network is the box's own, so no port of this machine is taken: `cardboard port`
  leads from one of this machine's to one of the box's.
- **An image's own command,** which is what runs when none is given, may write to all of the box's system and listen on every
  port of the box, whoever it is: it was made for that system, as nginx's, which keeps files in `/var/cache`. Its lists of users
  and of hosts it may only read. What it writes is the box's work like the rest. A shell that an image names is no such
  command, and one that is given in words is not either. The first command says how the system is for all that join it: beside
  an image's own the others may write to it too, and an image's own that joins another may not.
- **An image's `USER` is not followed.** A command is you, or root when you say so. Most that serve something start as you. An
  entry point that becomes a user of its own where it finds itself root, and then begins itself again, is refused as root:
  it would become nobody else in a box, and begin again for ever. Postgres, MariaDB, Redis and Mongo have such a one. Some
  others refuse root themselves, such as Solr and Kibana.

## What a box is told of the machine

Below `/sys` a box finds two things, both to be read and not written: its own cgroup at `/sys/fs/cgroup`, where Java, Node
and Go look for how much memory and how many processors they may use, and the machine's processors at
`/sys/devices/system/cpu`, without which some programs do not start. How many processors there are, and which, is in
`/proc/cpuinfo` too. A box that runs without a cgroup finds none there. A box held by Landlock reads all of this machine's `/sys`.

## A link in an image leads nowhere outside

An image is files from somewhere else. Before every command, each place where the box mounts something (`/proc`,
`/dev`, `/tmp`, the place your folder is shown at, the home folder, `/etc/hosts`, `/etc/resolv.conf` and the
rest) is made a real folder or file in the box's own top layer, whatever an image or the box's root left there.
So a link in an image does not decide where a mount lands.

An image's parts are unpacked in a sandbox that can write to that part's own folder and to nothing else, with no
network, and each part is held against the checksum the registry named it by.

A checksum says that an image is the one its registry named, and not whose it is. `--signed-by KEY`, with `cardboard image
pull`, `create` and `run`, holds it against a key first: KEY is the public half, a file such as `cosign.pub`, and the image is
taken only if a signature by that key names it, as `cosign sign --key` writes one. What is asked and what is not:

- **The signature names a checksum:** that of what the name led to, which for most images is a list of images for several
  machines, or that of the image for this machine in it. Either is enough. The name that was signed is not looked at, so an
  image that was copied to another registry with its signatures is taken there too.
- **Any image that the key has signed is taken,** an older one and another one too. A registry that hands out last year's
  image under today's name, or the same signer's database for their web server, hands out one that was signed. Name the
  image by its checksum where that matters.
- **What else a key has stated of an image** is not a signature of it, and is passed over: what it is made of, who built it.
- **The public log is not asked,** and neither is whether a key was given up since. A signature that was made by signing in,
  without a key, is not checked yet: such an image is refused with a line that says so.
- **An image that is here already** is not fetched again, and one of the same last name from another place is refused. With `--signed-by` it has to have been held against that key when
  it was. `cardboard image list` shows which was, by the checksum of the key.

## What it can not ask the kernel for

A box shares this machine's kernel unless it has [one of its own](#a-box-with-a-kernel-of-its-own), so the kernel is what stands between a box and the machine. A box's programs
have no rights in it: no capabilities, and no way to make a namespace in which they would have some. On top of that
there is a filter on the calls themselves. A call on its list is answered with an error before the kernel does
anything for it. The filter is put on before the command starts, covers everything the command starts and a command
that joins, and can't be taken off from inside.

| Refused | Why | Answer |
|---|---|---|
| `bpf`, `perf_event_open`, `userfaultfd` | Tools for looking into the kernel and for holding it still at a chosen moment | not permitted |
| `io_uring_setup`, `io_uring_enter`, `io_uring_register` | A large and young part of the kernel that no build needs | no such call, as on a kernel without it: programs go back to what they did before |
| `add_key`, `request_key`, `keyctl` | The kernel's store of keys | not permitted |
| `mount`, `umount2`, `pivot_root`, `open_tree`, `move_mount`, `fsopen`, `fsconfig`, `fsmount`, `fspick`, `mount_setattr`, `open_tree_attr`, `open_by_handle_at`, `fanotify_init`, `syslog`, `kexec_load`, `kexec_file_load`, `init_module`, `finit_module`, `delete_module` | A box has no right to any of them as it is. The filter is the second lock | not permitted |
| `socket` for any family but local sockets, IPv4, IPv6 and netlink | The other families are not kept apart by a network of the box's own. Among them are the sockets to a hypervisor, which a box with no network could open before, and those to the kernel's ciphers and to radio and bus hardware | family not supported |
| A netlink socket for anything but routing | Its other kinds set up firewalls, auditing and encryption in the kernel, which is where several of its faults were | protocol not supported |
| `socketpair` for any family but local sockets | Asking for a pair of another family makes the kernel load that family's code | family not supported |
| Sending or receiving out-of-band data | Nothing a build runs uses it, and a fault of 2025 in local sockets needed it | not supported |
| `memfd_create` for a file that is to be run, and only under Ubuntu's AppArmor profile for bubblewrap | The profile lets nothing be started from memory. A program that learns it when it asks writes a real file instead, as Alpine's package manager does with the scripts of its packages. A command that joins a box is not under that profile and is not refused it | not allowed, as from a kernel that is set so |
| Any call numbered 512 or more | No kernel has one today. A call the kernel gains later is one nobody has looked at here | no such call |

- **What is not on the list:** `ptrace`, so `strace` and `gdb` work on the box's own processes, and `seccomp` and
  `landlock`, so a program can lock itself in further.
- **A 32-bit program on x86-64** numbers its calls differently, and is held against the same list by its own
  numbers. Through the older `socketcall` it gets no new socket and no pair of them, because the family is then
  written where a filter can't read; what it sends through that call is not looked at for out-of-band data. A program linked against a C library from before 2016 that opens a socket is the one case this
  stops. On ARM64 a 32-bit program does not run in a box.
- `strace -f` in a box shows a refused call with its error, which is how to tell that the filter was the reason.

## A box with a kernel of its own

`cardboard create BOX --boundary vm` is for code that may be hostile. An agent may write or install such code without meaning to,
so a box with an `--agent` is created with `--boundary strongest` unless you say otherwise: this boundary where the machine can have it, and
namespaces where not, which cardboard says. On ARM64 that is namespaces, since nobody has run such a box there yet. So is one that an agent creates by `cardboard mcp`, which fetches nothing for that unless the
box is to have an `agent` in it: run `cardboard vm pull` once. An agent that runs outside and calls `cardboard run` or `create` from a shell gets what anybody gets there:
`export CARDBOARD_BOUNDARY=strongest` in the shell's profile makes that the strongest too. The box's commands run in a small virtual machine, and the
machine runs in the sandbox of a box as this page has described it so far:

```
this machine
  the sandbox of a box: namespaces, the filter on calls, limits, no capability, no network
    what runs the machine (Cloud Hypervisor), what serves it files (virtiofsd), /dev/kvm, and nothing else
      a Linux kernel of the box's own
        the box's commands, under the same filter on calls
```

- **A box that is there can be given one:** `cardboard config BOX --boundary vm`, between two commands, once `cardboard vm pull` has fetched what it takes. It keeps its work, its marks, its home
  folder with the sign-ins in it, and its options, and `--boundary namespaces` takes the kernel back.
- **What it has.** `cardboard vm pull` fetches Cloud Hypervisor from the project that publishes it and the kernel from cardboard's own release, once, and
  holds each against a checksum that is written in cardboard. That takes `curl` and `gzip`. The kernel is Cloud Hypervisor's Linux with IPv6 switched on and with what
  drives other devices, or what no box may ask for, switched off; [`packaging/kernel-settings`](../packaging/kernel-settings) says what and why, and its source lies
  beside it. A cardboard that you build yourself takes the kernel that Cloud Hypervisor publishes, which has no IPv6: a program that listens on `[::]` stops there. The released cardboard carries virtiofsd. `CARDBOARD_VM` names a folder with
  parts of your own, called `cloud-hypervisor`, `virtiofsd` and `kernel`. It takes `/dev/kvm`, which the group `kvm` may open.
- **Its files** are the box's layers, mounted out here as in every box, so that marks, forks, `status`, `diff` and `unpack` are the same.
  The machine sees that one folder. The sandbox around it holds nothing else of yours, and the parts are there to be read alone.
- **Its network** is the gate's. What the gate listens at in the sandbox is listened for in the machine, and each connection is passed on
  to it, so the list of hosts, the values that stay outside, the requests and the asking are held out here. The machine itself has no
  network card. `--network` is refused, and `--allow '*'` takes its place.
- **Its limits.** The box's commands are held to `--memory` and `--processes` by a cgroup in the machine, and the sandbox around it to
  that and what the machine itself takes: 320 MB, a fiftieth of the box's memory and 640 threads more. A command with `--ask` may ask for more memory and
  processes while it runs, and the machine grows by what it is given. It can't be given more processors. A machine has four processors, or as many as `--cpus` says. `cardboard usage` counts what the machine
  takes too, so a box can be shown to use more than it may have. `--timeout` counts from when the machine is up.
- **Many commands one after the other are quicker while the machine stands,** which it does for as long as anything runs in the box. So start
  something that only waits, and stop it before the box is taped, forked, diffed or unpacked:

  ```console
  $ cardboard start fix --name stays -- sleep infinity
  $ cardboard exec fix -- npm test   # and as many more as you like
  $ cardboard stop fix
  ```

  On the development machine twenty commands in turn took 7.5 to 7.7 s, each with a machine of its own, and 0.6 to 0.8 s while one stood (three rounds by turns).
- **Many at once:** forty of them, started at one moment on a hosted runner with 4 processors, were up after 11.7 and 11.3 s, took some 95 MB each, and next to
  nothing of the processors while they waited; [`measured.md`](measured.md#many-boxes-at-once-with-a-kernel-of-their-own-and-without) has all of it.
- **It gives memory back.** What programs in it let go is this machine's again within some seconds. What they read of files stays in the
  machine's memory to be read again, until its commands have only waited for half a minute: then that is given back too, so that an agent
  that waits for you does not hold what its last build read. On the development machine (Windows with WSL 2, kernel 6.18, 2027-01-02, one machine with
  4 GB, one round) reading 10,000 files of 6 kB again took 1.31 to 1.33 s, and 1.40 and 1.43 s after such a rest.
- **It ends with the box.** The first program of the sandbox is the parent of all of it, and the kernel here ends it whole. Before that
  it has the machine end what still runs there. Where a box is ended at once, for going over `--disk` or after the ten seconds of a
  stop, what a program had written by way of mapped memory and not yet closed is lost, which in other boxes it is not.
- **A command takes its input before it reads it,** up to 256 kB. In a loop that reads a list, give it none: `< /dev/null`.
- **It is slower to start, and larger.** On the development machine, itself a virtual one, a command in such a box took 0.27 to 0.34 s
  where it takes 0.01 s in a box that shares the kernel (ten and three rounds, 20 processors, 15.9 GB), and an idle one held about
  100 MB. A second command beside a running one took 0.11 s, once. With 4 GB, as an agent's box has, it took 0.25 to 0.35 s there (four rounds), and on a hosted
  runner 0.48 to 0.52 s, as with 1 GB (five rounds by turns). Nothing was measured yet on a machine that is not a virtual one.
- **Work on many small files takes longer in it, and work that computes hardly does.** Each file that is opened goes through the server of
  files and back: about 0.15 ms to open, read and close one, in five questions of 30 thousandths of a millisecond. On the development
  machine, three rounds: 10,000 small files were read in 1.8 to 1.9 s where a box that shares the kernel took 0.13 to 0.14 s, 5,000 were
  written in 1.7 to 1.9 s and 0.16 to 0.24 s, `git status` on 5,000 files took 0.3 s and 0.01 s, compiling 5,000 files of Python
  3.8 to 4.0 s and 0.9 to 1.1 s, and a loop that only counts 0.37 to 0.41 s and 0.30 to 0.34 s. An agent mostly waits for its
  model. For a build or an install of very many files that you trust, `--boundary namespaces` is the quicker box.
- **What an install costs,** on a hosted runner on 2027-01-02 (Ubuntu 26.04, 4 processors, 15.7 GB, itself a virtual machine), by turns, three rounds, with
  typescript, eslint, vite and react, 1,565 files, on the image of Node 24: `npm install` took 9.2, 6.2 and 5.5 s in such a box, 5.3, 1.6 and 1.6 s in
  one that shares the kernel, both with what they had fetched before, and 3.7 to 3.8 s in Docker, which fetched anew each time; `npm ci` from the cache 3.4 to 3.5 s, 0.8 s and 0.65 s.

What this holds and what not is in [`risks.md`](risks.md).

## Where namespaces are forbidden: a box held by Landlock

Inside most containers no program may make a namespace, and the box above does not start. There a box is created
with `cardboard create BOX --dir DIR --boundary landlock`. It stands in no namespace and nothing is mounted for it.

- **Its programs are this machine's,** read and run where they are: `/usr` and what links into it, the few files
  of `/etc` that programs read to find their libraries, certificates, time zone and users, `/proc`, and the
  devices that hold nothing.
- **Its work is a whole copy of `DIR`,** but for what `--hide` names, in the folder where the box is kept, and that is where a command starts.
  Where the file system can share what two files hold, nothing is copied but names. Beside it the box has a home
  folder and a folder for temporary files. Those three are all it can write to.
- **`cardboard status`, `diff` and `unpack` tell what the box changed since its copy was made.** The copy is
  written down when the box is created, every file with its checksum and with the time the kernel last saw it
  change, which no program sets. What became of the folder meanwhile is not the box's work: `unpack` writes the
  box's work into the folder and leaves the rest of it as it is, and then writes the copy down anew, so that
  taking a second time undoes nothing that was done to the folder in between. A file whose mode alone the box
  changed gets that mode where the folder still holds what the copy holds, and is left alone where it was
  written again out here.
- **A command starts in a session of its own,** so the terminal of whoever started it is not its to open.

Four things hold it, each put on before the command starts and each covering everything the command starts and a
command that joins, and a fifth [ends it](#how-everything-of-a-commands-is-ended). Before any of them, the command gives up every right in the kernel that it was started with,
for good: in most containers everything is started by root.

1. **Landlock,** the kernel's own lock for a program without rights. Nothing of this machine's files is opened
   to be read but what is named above, and no file is made, renamed, linked or removed outside the three folders,
   or opened there to be written. From its fourth version on, no connection is made or taken over TCP, which the
   filter sees to in every version by leaving the box no socket to make one with. From its sixth version on, no
   signal reaches a process outside the box. No process outside is looked into, at any version.
2. **The filter on calls,** with the list above and more, since nothing else stands in for the namespaces: see the
   table below.
3. **This program, outside,** which answers the calls about a file that Landlock does not hold.
4. **A cgroup,** for memory, processes and processor time, as for any box, where one can be had. Where none
   can, which is the inside of most containers, see below.

### What Landlock does not hold, and who does

Landlock holds what a program opens. It was tried what a box can do with Landlock and the list above alone, on the
development machine (kernel 6.18, Landlock in its seventh version, one run): from inside, a file of this user's
that the box could not open had its mode changed from 600 to 666, its times set, its group changed and an
attribute written and read; a folder outside was watched for what was made in it; shared memory, a queue and a
semaphore were made that every program of the machine could find; and a process outside had its limit on open
files lowered, its priority changed and its processor chosen. None of that is opening a file.

| A box held by Landlock asks for | Answer |
|---|---|
| `unshare`, `setns`, and a new process with a namespace of its own | not permitted |
| `clone3` | no such call: what it asks for is written where a filter can't read, and a C library then starts its process the older way |
| A socket of any family but netlink for routing | family not supported |
| A pair of local sockets of a kind that can send to a socket by its name. A pair that is each other's end for good is had: a stream, or packets in order | kind of socket not supported |
| Typing into a terminal (`TIOCSTI`, `TIOCLINUX`) | not permitted |
| Anything else that is asked of an open file (`ioctl`), but what terminals, pipes and sockets are asked, sharing what two files hold, and reading a file's flags and where it lies. So a file's flags are not set and no snapshot of a folder is made: those go by the user's rights, which a file that may only be read still gives | not for this (`ENOTTY`) |
| A file's flags by its name: `file_getattr`, `file_setattr` | no such call |
| Opening a file for neither reading nor writing. Landlock asks what a file is opened for and holds those two, so a file that is opened for neither is opened whatever it is: any terminal of yours, to be asked things, or any file, to be locked | not a way to open (`EINVAL`) |
| `openat2`, which says how it opens where a filter can't read | no such call: programs open the older way |
| Shared memory, queues and semaphores by a number or a name: the twelve calls of System V and the six of `mq_open` | no such call |
| An extended attribute by a file's name, and setting or removing one in any way | not supported, as on a file system that keeps none |
| A file's mode, owner or times, and a watch on a file: `chmod`, `fchmod`, `fchmodat`, `fchmodat2`, `chown`, `fchown`, `lchown`, `fchownat`, `utime`, `utimes`, `futimesat`, `utimensat`, `inotify_add_watch` | answered outside, see below |
| Another process's limits, priority or processor: `prlimit64`, `sched_setaffinity`, `sched_setscheduler`, `sched_setparam`, `sched_setattr`, `setpriority`, `ioprio_set`. About itself a process asks the kernel | answered outside: one of the box's own processes is the kernel's to answer for, and any other is not there |
| Where Landlock is older than its third version, which holds neither: cutting a file short by its name, and emptying one by opening it only to be read | not permitted; not allowed |
| Anything at all, from a 32-bit program | no such call |

**Answered outside** means that the filter stops the call and hands it to cardboard, out here. cardboard opens
what the call names, as the kernel would have for the caller: from the folder the caller is in or the file it has
open, through whatever links and ways up the path takes. It looks at where that led. Where it led into one of the
box's three folders, cardboard makes the change itself, to the file it has open, so the caller has no second
chance to name another. Where it led anywhere else, the answer is the one Landlock gives: permission denied. That
goes for a watch too: on this machine's programs it would tell which of them the rest of the machine opens.

**Where nobody can listen, those calls are refused.** The kernel gives a program one listener for its calls, and
on some machines every program has one already: WSL 2 is one. `cardboard doctor` says which way it is. In a box
there, no file's mode, owner or times is changed after the file is made, nothing is watched, and a process sets
limits and priority for itself alone. That holds as much, and less works: `chmod +x` and `touch -d` fail, `cp -a`
and `tar` say that they could not keep a time, and what a linker writes is not marked as a program. Setting
`CARDBOARD_CALLS=refused` asks for the same on any machine.

### What such a box sees that a box in namespaces does not

- **Whether a path is there.** A box can ask of any path your user can reach whether it is a file, how large, how
  old and whose, and where a link leads. It can enter a folder. It can not list a folder, open a file or read an
  attribute outside what it was given.
- **Which programs run, and more of the machine.** `/proc` shows the names and command lines of this machine's
  processes, and nothing of them that takes the right to look into a process. It also shows the machine's
  connections, its mounts and how its kernel was started.
- **This machine's own `/etc/passwd`, `/etc/group` and `/etc/hosts`.**
- **Signals, at a Landlock older than its sixth version** (a kernel before 6.12): a box can send one to any
  process of your user. `cardboard doctor` says so on such a machine.

### How everything of a command's is ended

A box in namespaces ends with the first process of its own namespace, and a cgroup can end everything in it at
once. That first process is cardboard's own: it starts the command, and when the command has ended it ends whatever the
command had started and left, waits for the commands that joined and are waited for, and then goes, and the box with it. It
runs under the same filter and has no more rights than the command. A box held by Landlock has no namespace for processes, and inside most containers no cgroup either. What it
has from Landlock's sixth version on (a kernel from 6.12) is a warden.

- **The warden is the command's parent,** under a lock of its own that is about nothing but reach. The command
  locks itself in further, inside that lock. The kernel lets a process signal those under its own lock and under
  the locks inside it, and no other. So the warden can end everything of the command's, and nothing of the
  command's can signal the warden, look into it, or leave its lock.
- **It ends them with one call,** which the kernel answers for every process at once, so that none is started
  meanwhile and missed. A process that starts others as fast as it can, one that starts a session of its own and
  loses its parents on the way, and one whose first thread has ended are all ended with the rest.
- **When:** when the command is over; when cardboard tells it to, at `cardboard stop` or when the disk is full;
  and when cardboard itself is gone, however it went. A command that joined has a warden of its own, which does
  the same for what that command started, also when the program that started it is killed.
- **A command's own processes are those below its warden,** and that is what the calls about another process
  are held against: a command may change the limits and the priority of what it started, and not of its warden,
  of what another command of the box started, or of anything else.
- **A warden that is itself ended by a signal** has not done its work. cardboard sees that it ended so, and then
  ends what is left the older way, below.

At an older Landlock there is no warden. The box's processes are then told by who started whom: cardboard takes
in every process that loses its parent, and goes through the whole family again and again until none is left.
That is weaker in three ways, and `CARDBOARD_WARDEN=none` asks for it anywhere:

- A process that starts others faster than they are found outruns it, until cardboard gives up after a minute.
- A command that joined and is killed from outside leaves what it started running.
- When cardboard itself is killed, only the command's first process ends with it. What is left is ended by
  whoever next asks after the box, with a cgroup. Without one it is found by the session the command began and
  the home folder it was started with, and a process that left that session is not found.

### Marks, forks and going back, as whole copies

A box in namespaces stands on layers, and a mark of it is a rename. A box held by Landlock stands on none, so
its mark is all that it holds, copied: its work and its home folder. Going back gives the box a copy of what
the mark holds, and a fork begins with a copy of what its box holds and knows the marks that led there.

- **What a mark keeps:** files with their modes and the times they were written, links, folders with their
  modes, and pipes. Not that two names were one file, not extended attributes, and no sockets or devices.
- **How it began is kept by its first mark,** which is taken whatever the box holds: `cardboard tape BOX` before
  a box's first command. `cardboard restore BOX 0` says so, since nothing else keeps the beginning.
- **Nothing is lost by going back:** what the box holds and has not marked is marked first, as for any box. Both
  folders are copied before either is put in place, each is put in place in one step, and should the second
  step fail the first is taken back.
- **What changed between two marks** is told by what each holds, where the earlier led up to the later, and from
  how the box began, by the folder.
- **It costs a copy each time.** Taken on 2026-12-28 on the development machine, three rounds, on a box whose work
  is 1.5 GB in 47,440 files, on ext4: a mark took 2.81, 3.13 and 2.83 s, and a fork 2.37, 2.33 and 2.43 s. Going
  back took 1.73, 2.67 and 4.46 s: the third went back from files that were themselves copies, and those are read
  once more to see that nothing of them is unmarked. A mark where nothing had changed took 0.20 s in every
  round, since what the box has not touched is not read. One box, three forks and three marks of it held
  10.8 GB. Where the file system can share what two files hold, a copy is names alone, which was not run.
- **After going back, the first `cardboard status` reads every file** (1.19 to 1.20 s on that box): the files
  are new copies, and what they were written down as when the box was created names the old ones.
- **A file that its owner may not read stops a mark,** which says so and what to write. Nothing is lost by it.

### Where no cgroup is to be had

A cgroup comes from systemd, and a machine without it has none to give an ordinary user, nor have most containers. A
box of either kind runs there all the same, and `cardboard doctor` says so.

- **Its limits are looked after, and not held.** Four times a second cardboard counts the box's processes and the memory
  that is their own, and ends all of the box once it has more than `--memory` or `--processes` say, or than the 1,024 MB
  and 256 processes of a box that says nothing. A cgroup refuses the first byte and the first process too many. This
  finds them up to a quarter of a second later, or later still on a machine that is short of time, and by then a program
  that means to can have taken what the machine has. What the box holds in the kernel, as in files that lie in memory, is
  not counted.
- **`--cpus` is refused** with a sentence. `--disk` holds as ever.
- **It ends whole.** A process of cardboard's own keeps such a box: it is the parent of the box's first process and of
  whatever loses its own in there, and it ends all of it once the command is over, when told, and when cardboard is gone.
  What is not below it is not the box's, and is neither counted nor ended. Where somebody kills that process with
  `kill -9` in the few thousandths of a second in which bubblewrap sets the box up, the box can stay behind: seldom, and
  more often with `--network`. A box held by Landlock has its warden for that.
- **One program holds one such box at a time.** That is of interest only to a program built on cardboard's own library.
- **Looking costs a little,** by what there is of the box and not of the machine. Two hundred boxes that did nothing used a
  quarter of one processor, where with cgroups they used 2 to 6 hundredths of one (the development machine, 20
  processors, WSL 2, 2026-12-29, one round of ten seconds without cgroups and two with).
- **Nothing counts it afterwards:** the record has no memory and no processor time for its commands, and says `watched`.

`CARDBOARD_CGROUP=none` asks for a box without a cgroup on any machine.

**In a container** a box in namespaces also needs the right to make them, which Docker gives with `--privileged`, and a
place for its boxes that is not the container's own file system, since no overlay lies over another: a volume, with
`XDG_DATA_HOME` set to a folder on it. `cardboard create` tries both the first time and says what is missing. A box held by
Landlock needs neither.

Taken on 2026-12-28 on the development machine, as root in a Docker container of `ubuntu:26.04` with no network,
three rounds, all three given, with the calls that Landlock does not hold refused: twenty commands one after the
other took 0.05, 0.05 and 0.05 s in a box and 0.01, 0.01 and 0.01 s with no sandbox. Making, reading and removing
5,000 small files took 0.11 s in every round in a box, and 0.10, 0.11 and 0.11 s with none. Reading a tree of
3,513 files took 0.04, 0.05 and 0.04 s in a box and 0.04 s in every round with none. Creating a box on that
tree of 15 MB took 0.17 s in every round, which is the copy and its checksums.

### Two things that are not as in namespaces

- **A folder of its copy that a box made unreadable stops `status`, `diff` and `unpack`,** which say so and how to
  put it right. What lies under it is not taken for deleted.
- **A command that joins is held apart from the first.** Each is under a lock of its own, so from Landlock's sixth
  version on neither can signal the other's processes or look into them. They share the files and, where there is
  one, the cgroup. What a command that joined started ends with it, where in namespaces it would stay until the
  last command in the box has ended.

### What such a box does not have

- No image, and so no root: its system is this machine's.
- No network, no hosts, values or requests, and no asking from inside. Those need the gate to stand where a box
  with no network of its own can reach it and nothing else, which is not built.
- No `cardboard port`.
- No memory shared by a name (`/dev/shm`), so Python's `multiprocessing` has no locks, and no terminals of its
  own to hand out.

What was run of this: the tests create such a box and try the lines of the table from inside, against a file, a
folder and a process outside, and create one with no cgroup, with a warden and without. A step of the checks
that every change goes through creates one as root inside a Docker container. The answering of calls is
run on the hosted runners alone, on x86-64 and ARM64: the development machine is WSL 2, where the kernel hands none over. Nothing was run on a kernel
whose Landlock is older than its seventh version, so what the filter does there in Landlock's place is tested as
a filter and not as a box.

## What a box is not

- **It shares this machine's kernel,** unless it has [one of its own](#a-box-with-a-kernel-of-its-own). A box that shares it limits the damage of mistakes and of an agent that was talked into
  something. It is not the place for code you believe was written to break out: a fault in the kernel that the
  filter does not cover is a way out. [`risks.md`](risks.md) says which box is for which risk.
- **A box in namespaces does not start where user namespaces are forbidden,** such as inside most containers. A
  box held by Landlock needs none, see above, and holds less apart.
- **`/work` stands on your folder as it is.** Change the folder while a box stands on it and the box sees a mix.
  What a box writes never reaches the folder. `cardboard create --dir DIR --frozen` puts the box on a copy of the
  folder as it is at that moment instead.

`cardboard doctor` says what this machine has for boxes and what to do about what is missing.

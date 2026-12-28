# What holds a box

A box is held by three things at once. Each is put on before the command starts, covers everything the command
starts and a command that joins, and can't be taken off from inside.

1. **Namespaces.** The box has its own processes, its own mounts, its own network with nothing in it, its own host
   name and its own users. It sees the image's system at `/`, your folder at `/work` or at the path it has on
   this machine, a home folder and a `/tmp` of its own, and nothing else of this machine.
2. **No rights in the kernel.** A command in a box has no capabilities, and can make no namespace in which it would
   have some.
3. **A filter on calls.** The calls that ways out of a sandbox of this kind have begun with are answered with an
   error before the kernel does anything for them.

And a cgroup holds what the box may use: memory, processes and processor time, with a limit on disk beside it.

On Ubuntu there is a fourth, which is the system's and not cardboard's: the system's bubblewrap runs under an
AppArmor profile that it has by its path, and everything it starts runs under that profile's own for what a
sandbox holds (`bwrap//&unpriv_bwrap`). cardboard uses the system's bubblewrap there, since by Ubuntu's
settings no other program may make such a sandbox. It costs something where many files are opened:
[`measured.md`](measured.md#a-box-on-the-machines-own-programs-beside-sandlock-firejail-and-no-sandbox) has what.

## Root in a box

`--as-root` makes the command user 0 in the box's own users. To this machine it is still you: it can write what you
can write, which in a box is the box's own layer. It installs with apt, apk or dnf, and what it installs is there
for the next command.

- **Giving a file to another user** is answered as done and changes nothing: a box has one user to give files to.
  Package managers ask for it and go on.
- **To a command that is not root the system is closed:** it is mounted read-only for that command.
- **Set-user-ID bits are taken off** what a mark seals, of the system, the work and the home folder alike.

## A link in an image leads nowhere outside

An image is files from somewhere else. Before every command, each place where the box mounts something (`/proc`,
`/dev`, `/tmp`, the place your folder is shown at, the home folder, `/etc/hosts`, `/etc/resolv.conf` and the
rest) is made a real folder or file in the box's own top layer, whatever an image or the box's root left there.
So a link in an image does not decide where a mount lands.

An image's parts are unpacked in a sandbox that can write to that part's own folder and to nothing else, with no
network, and each part is held against the checksum the registry named it by.

## What it can not ask the kernel for

A box shares this machine's kernel, so the kernel is what stands between a box and the machine. A box's programs
have no rights in it: no capabilities, and no way to make a namespace in which they would have some. On top of that
there is a filter on the calls themselves. A call on its list is answered with an error before the kernel does
anything for it. The filter is put on before the command starts, covers everything the command starts and a command
that joins, and can't be taken off from inside.

| Refused | Why | Answer |
|---|---|---|
| `bpf`, `perf_event_open`, `userfaultfd` | Tools for looking into the kernel and for holding it still at a chosen moment | not permitted |
| `io_uring_setup`, `io_uring_enter`, `io_uring_register` | A large and young part of the kernel that no build needs | no such call, as on a kernel without it: programs go back to what they did before |
| `add_key`, `request_key`, `keyctl` | The kernel's store of keys | not permitted |
| `mount`, `umount2`, `pivot_root`, `open_tree`, `move_mount`, `fsopen`, `fsconfig`, `fsmount`, `fspick`, `mount_setattr`, `open_by_handle_at`, `fanotify_init`, `syslog`, `kexec_load`, `kexec_file_load`, `init_module`, `finit_module`, `delete_module` | A box has no right to any of them as it is. The filter is the second lock | not permitted |
| `socket` for any family but local sockets, IPv4, IPv6 and netlink | The other families are not kept apart by a network of the box's own. Among them are the sockets to a hypervisor, which a box with no network could open before, and those to the kernel's ciphers and to radio and bus hardware | family not supported |
| A netlink socket for anything but routing | Its other kinds set up firewalls, auditing and encryption in the kernel, which is where several of its faults were | protocol not supported |
| `socketpair` for any family but local sockets | Asking for a pair of another family makes the kernel load that family's code | family not supported |
| Sending or receiving out-of-band data | Nothing a build runs uses it, and a fault of 2025 in local sockets needed it | not supported |
| Any call numbered 512 or more | No kernel has one today. A call the kernel gains later is one nobody has looked at here | no such call |

- **What is not on the list:** `ptrace`, so `strace` and `gdb` work on the box's own processes, and `seccomp` and
  `landlock`, so a program can lock itself in further.
- **A 32-bit program on x86-64** numbers its calls differently, and is held against the same list by its own
  numbers. Through the older `socketcall` it gets no new socket and no pair of them, because the family is then
  written where a filter can't read; what it sends through that call is not looked at for out-of-band data. A program linked against a C library from before 2016 that opens a socket is the one case this
  stops. On ARM64 a 32-bit program does not run in a box.
- `strace -f` in a box shows a refused call with its error, which is how to tell that the filter was the reason.

## What a box is not

- **It shares this machine's kernel.** It limits the damage of mistakes and of an agent that was talked into
  something. It is not the place for code you believe was written to break out: a fault in the kernel that the
  filter does not cover is a way out. A boundary with a kernel of its own is stage 5 of [the design](design.md).
- **It does not start where user namespaces are forbidden,** such as inside most containers. A boundary that needs
  none is stage 3.
- **`/work` stands on your folder as it is.** Change the folder while a box stands on it and the box sees a mix.
  What a box writes never reaches the folder. `cardboard make --of DIR --frozen` puts the box on a copy of the
  folder as it is at that moment instead.

`cardboard machine` says what this machine has for boxes and what to do about what is missing.

//! What the programs in a sandbox cannot ask the kernel for. A sandbox here shares this machine's kernel, so the
//! kernel is what stands between a sandbox and the machine, and most ways out of a sandbox of this kind have begun
//! with a call that no build, test or agent needs. Those calls are answered with an error before the kernel does
//! anything for them. The filter is put on by the sandbox's first program, and everything it starts is under it for
//! good: a filter can be added to and never taken off.
//!
//! Refused, with "not permitted" unless said otherwise:
//!
//! - `bpf`, `perf_event_open`, `userfaultfd`: tools for looking into the kernel and holding it still.
//! - `io_uring_setup` and its two companions, answered as a kernel without them answers ("no such call"), which
//!   sends a program to the way it used before there was io_uring.
//! - `add_key`, `request_key`, `keyctl`: the kernel's store of keys.
//! - `mount`, `umount2`, `pivot_root` and the newer calls for the same, `open_by_handle_at`, `fanotify_init`,
//!   `syslog`, and the calls that load a kernel or a part of one. A sandbox has no right to these anyway. The
//!   filter is the second lock.
//! - `socket` for any family but local sockets, IPv4, IPv6 and netlink ("family not supported"). The rest, among
//!   them the sockets to a hypervisor, to the kernel's cryptography and to radio and bus hardware, are not kept
//!   apart by a network namespace: a sandbox with no network could still open them. A netlink socket is for
//!   routing alone ("protocol not supported"): its other kinds set up firewalls, auditing and encryption, which is
//!   where several of the kernel's faults were. `socketpair` is held to local sockets, since asking for a pair of
//!   another family makes the kernel load that family's code.
//! - Sending and receiving with the flag for out-of-band data ("not supported"), which nothing a build runs uses
//!   and which a fault of 2025 in local sockets needed.
//! - Every call with a number of 512 or more ("no such call"): none has one today, and a call the kernel gains
//!   later is one nobody has looked at here.
//!
//! A program can be started under another instruction set than the machine's own, where every call has another
//! number. On x86-64 the 32-bit calls are held against their own list. Every other way of calling is refused whole.

use std::io;

/// One instruction of the kernel's small filter language.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    code: u16,
    yes: u8,
    no: u8,
    k: u32,
}

/// Load a 32-bit word of what the kernel knows about the call.
const LOAD: u16 = 0x20;
/// Skip `yes` steps when the loaded word is `k`, else `no` steps.
const IF_IS: u16 = 0x15;
/// The same when it is `k` or more.
const IF_AT_LEAST: u16 = 0x35;
const ANSWER: u16 = 0x06;

/// Where in what the kernel knows: the call's number, the instruction set, and the low half of its first argument.
const NUMBER: u32 = 0;
const SET: u32 = 4;
const FIRST: u32 = 16;
const THIRD: u32 = 32;
const FOURTH: u32 = 40;
/// Skip `yes` steps when the loaded word has any of the bits of `k`, else `no` steps.
const IF_HAS: u16 = 0x45;
/// The flag for out-of-band data on a send or a receive.
const OUT_OF_BAND: u32 = 1;
/// No call has a number this high, on any of the instruction sets.
const CEILING: u32 = 512;

const ALLOW: u32 = 0x7fff_0000;
/// Answer the call with this error and do nothing.
const fn error(errno: i32) -> u32 {
    0x0005_0000 | errno as u32
}
/// Answer the call as done, and do nothing.
const DONE: u32 = error(0);
const NOT_PERMITTED: u32 = error(libc::EPERM);
const NO_SUCH_CALL: u32 = error(libc::ENOSYS);
const NO_SUCH_FAMILY: u32 = error(libc::EAFNOSUPPORT);
const NO_SUCH_PROTOCOL: u32 = error(libc::EPROTONOSUPPORT);
const NOT_SUPPORTED: u32 = error(libc::EOPNOTSUPP);

const X86_64: u32 = 0xc000_003e;
const I386: u32 = 0x4000_0003;
const AARCH64: u32 = 0xc000_00b7;

/// The calls that have one number under every instruction set, being newer than the split: the three of io_uring,
/// and the newer calls for mounting.
const IO_URING: [u32; 3] = [425, 426, 427];
const MOUNTING: [u32; 7] = [428, 429, 430, 431, 432, 433, 442];

/// The numbers of the refused calls under one instruction set, and of `socket`.
struct Numbers {
    set: u32,
    refused: &'static [u32],
    /// The calls by which root gives a file to another user or becomes one. For a command that is root in a
    /// namespace of one user they are answered as done: the kernel could only refuse them, and a package manager
    /// that is refused stops.
    of_root: &'static [u32],
    socket: u32,
    socketpair: u32,
    /// The calls that send and receive, each with where its flags are among what the kernel knows of the call.
    sending: &'static [(u32, u32)],
    /// The older call through which a 32-bit program asks for a socket, with which kind of request as its first
    /// argument.
    socketcall: Option<u32>,
}

/// bpf, perf_event_open, userfaultfd, add_key, request_key, keyctl, kexec_load, kexec_file_load, init_module,
/// finit_module, delete_module, open_by_handle_at, mount, umount2, pivot_root, syslog, fanotify_init.
const ON_X86_64: Numbers = Numbers {
    set: X86_64,
    refused: &[321, 298, 323, 248, 249, 250, 246, 320, 175, 313, 176, 304, 165, 166, 155, 103, 300],
    // chown, fchown, lchown, fchownat, setuid, setgid, setreuid, setregid, setgroups, setresuid, setresgid, setfsuid,
    // setfsgid.
    of_root: &[92, 93, 94, 260, 105, 106, 113, 114, 116, 117, 119, 122, 123],
    socket: 41,
    socketpair: 53,
    // sendto, recvfrom, sendmsg, recvmsg, sendmmsg, recvmmsg.
    sending: &[(44, FOURTH), (45, FOURTH), (46, THIRD), (47, THIRD), (307, FOURTH), (299, FOURTH)],
    socketcall: None,
};
const ON_AARCH64: Numbers = Numbers {
    set: AARCH64,
    refused: &[280, 241, 282, 217, 218, 219, 104, 294, 105, 273, 106, 265, 40, 39, 41, 116, 262],
    // The same without chown and lchown, which this instruction set never had.
    of_root: &[55, 54, 146, 144, 145, 143, 159, 147, 149, 151, 152],
    socket: 198,
    socketpair: 199,
    sending: &[(206, FOURTH), (207, FOURTH), (211, THIRD), (212, THIRD), (269, FOURTH), (243, FOURTH)],
    socketcall: None,
};
/// The same calls as a 32-bit program on x86-64 numbers them, without kexec_file_load, which it has not, and with the
/// older `umount`.
const ON_I386: Numbers = Numbers {
    set: I386,
    refused: &[357, 336, 374, 286, 287, 288, 283, 128, 350, 129, 342, 21, 22, 52, 217, 103, 338],
    // A 32-bit package manager in a box is not something that is served.
    of_root: &[],
    socket: 359,
    socketpair: 360,
    sending: &[(369, FOURTH), (371, FOURTH), (370, THIRD), (372, THIRD), (345, FOURTH), (337, FOURTH)],
    socketcall: Some(102),
};

/// The filter for this machine. On an instruction set whose numbers are not written out here there is none, and a
/// sandbox is held by what it is made of alone.
pub fn here(as_root: bool) -> Vec<Step> {
    match std::env::consts::ARCH {
        "x86_64" => steps(&ON_X86_64, as_root),
        "aarch64" => steps(&ON_AARCH64, as_root),
        _ => vec![],
    }
}

fn step(code: u16, yes: u8, no: u8, k: u32) -> Step {
    Step { code, yes, no, k }
}

/// The steps for one instruction set: every refused call answered with its error, a socket held against the four
/// families, and anything else allowed.
fn held(numbers: &Numbers, as_root: bool) -> Vec<Step> {
    let mut steps = vec![step(LOAD, 0, 0, NUMBER)];
    let refuse = |steps: &mut Vec<Step>, number: u32, with: u32| {
        steps.extend([step(IF_IS, 0, 1, number), step(ANSWER, 0, 0, with)]);
    };
    for number in numbers.of_root.iter().filter(|_| as_root) {
        refuse(&mut steps, *number, DONE);
    }
    for number in numbers.refused.iter().chain(&MOUNTING) {
        refuse(&mut steps, *number, NOT_PERMITTED);
    }
    for number in IO_URING {
        refuse(&mut steps, number, NO_SUCH_CALL);
    }
    // A call the kernel did not have when this was written. The loaded number stays loaded.
    steps.extend([step(IF_AT_LEAST, 0, 1, CEILING), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
    // Sending and receiving, but for out-of-band data. The call's number is loaded again for the steps that follow.
    for (number, flags) in numbers.sending {
        steps.extend([
            step(IF_IS, 0, 4, *number),
            step(LOAD, 0, 0, *flags),
            step(IF_HAS, 0, 1, OUT_OF_BAND),
            step(ANSWER, 0, 0, NOT_SUPPORTED),
            step(LOAD, 0, 0, NUMBER),
        ]);
    }
    if let Some(socketcall) = numbers.socketcall {
        // Its first argument says what is asked: 1 is a new socket and 8 a pair of them. Of what family is written in
        // the program's memory, where a filter can't look, so neither is had this way. What is sent this way is not
        // looked at for the same reason.
        steps.extend([
            step(IF_IS, 0, 5, socketcall),
            step(LOAD, 0, 0, FIRST),
            step(IF_IS, 1, 0, 1),
            step(IF_IS, 0, 1, 8),
            step(ANSWER, 0, 0, NO_SUCH_FAMILY),
            step(LOAD, 0, 0, NUMBER),
        ]);
    }
    steps.extend([
        // A pair of sockets: local ones alone.
        step(IF_IS, 0, 4, numbers.socketpair),
        step(LOAD, 0, 0, FIRST),
        step(IF_IS, 1, 0, libc::AF_UNIX as u32),
        step(ANSWER, 0, 0, NO_SUCH_FAMILY),
        step(ANSWER, 0, 0, ALLOW),
        // A socket: of the four families, and a netlink one for routing alone.
        step(IF_IS, 0, 10, numbers.socket),
        step(LOAD, 0, 0, FIRST),
        step(IF_IS, 7, 0, libc::AF_UNIX as u32),
        step(IF_IS, 6, 0, libc::AF_INET as u32),
        step(IF_IS, 5, 0, libc::AF_INET6 as u32),
        step(IF_IS, 1, 0, libc::AF_NETLINK as u32),
        step(ANSWER, 0, 0, NO_SUCH_FAMILY),
        step(LOAD, 0, 0, THIRD),
        step(IF_IS, 1, 0, libc::NETLINK_ROUTE as u32),
        step(ANSWER, 0, 0, NO_SUCH_PROTOCOL),
        step(ANSWER, 0, 0, ALLOW),
        step(ANSWER, 0, 0, ALLOW),
    ]);
    steps
}

/// The whole filter for a machine of this instruction set.
fn steps(here: &Numbers, as_root: bool) -> Vec<Step> {
    let mut steps = vec![step(LOAD, 0, 0, SET)];
    let own = held(here, as_root);
    if here.set == X86_64 {
        let other = held(&ON_I386, as_root);
        // Its own set: past the two steps about the other one, and past the other one's list.
        steps.extend([
            step(IF_IS, other.len() as u8 + 2, 0, X86_64),
            step(IF_IS, 1, 0, I386),
            step(ANSWER, 0, 0, NO_SUCH_CALL),
        ]);
        assert!(other.len() + 2 <= 255, "a step can skip no more than 255 others");
        steps.extend(other);
        // The first step of its own list loads the number. A third way of numbering the calls sets a high bit.
        steps.push(own[0]);
        steps.extend([step(IF_AT_LEAST, 0, 1, 0x4000_0000), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
        steps.extend(&own[1..]);
    } else {
        steps.extend([step(IF_IS, 1, 0, here.set), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
        steps.extend(own);
    }
    steps
}

/// Puts the filter on this process and on everything it starts from now on. Only calls that may be made between
/// starting a process and its becoming a program.
pub fn put_on(steps: &[Step]) -> io::Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    #[repr(C)]
    struct Program {
        length: u16,
        steps: *const Step,
    }
    let program = Program { length: steps.len() as u16, steps: steps.as_ptr() };
    // SAFETY: the program is read by the kernel during the call and is as long as it says. The first call is what
    // lets a process without rights put a filter on itself: nothing it starts can gain rights from a file any more.
    let done = unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::syscall(libc::SYS_seccomp, 1, 0, &raw const program) == 0
    };
    if done { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the filter answers to a call, worked out step by step as the kernel does.
    fn answer(steps: &[Step], set: u32, number: u32, first: u32) -> u32 {
        asked(steps, set, number, [first, 0, 0, 0])
    }

    /// The same with the first four arguments of the call.
    fn asked(steps: &[Step], set: u32, number: u32, with: [u32; 4]) -> u32 {
        let (mut at, mut loaded) = (0, 0);
        loop {
            let s = steps[at];
            at += 1;
            match s.code {
                LOAD => {
                    loaded = match s.k {
                        NUMBER => number,
                        SET => set,
                        place => with[((place - FIRST) / 8) as usize],
                    }
                }
                IF_IS => at += if loaded == s.k { s.yes } else { s.no } as usize,
                IF_HAS => at += if loaded & s.k != 0 { s.yes } else { s.no } as usize,
                IF_AT_LEAST => at += if loaded >= s.k { s.yes } else { s.no } as usize,
                ANSWER => return s.k,
                other => panic!("a step of kind {other:#x}"),
            }
        }
    }

    #[test]
    fn each_refused_call_is_answered_with_its_error_and_any_other_is_allowed() {
        for (here, others) in [(&ON_X86_64, &[&ON_I386][..]), (&ON_AARCH64, &[])] {
            // For root in a box, the calls of root are answered as done, and for anybody else they are the kernel's.
            let (for_root, for_a_user) = (steps(here, true), steps(here, false));
            for number in here.of_root {
                assert_eq!(answer(&for_root, here.set, *number, 0), DONE, "{number} under {:#x}", here.set);
                assert_eq!(answer(&for_a_user, here.set, *number, 0), ALLOW, "{number} under {:#x}", here.set);
            }
            assert_eq!(answer(&for_root, here.set, here.refused[0], 0), NOT_PERMITTED);
            let steps = steps(here, false);
            for numbers in [here].into_iter().chain(others.iter().copied()) {
                let asks = |number: u32, first: u32| answer(&steps, numbers.set, number, first);
                for number in numbers.refused.iter().chain(&MOUNTING) {
                    assert_eq!(asks(*number, 0), NOT_PERMITTED, "{number} under {:#x}", numbers.set);
                }
                for number in IO_URING {
                    assert_eq!(asks(number, 0), NO_SUCH_CALL);
                }
                // A socket of each of the four families, and of the one to a hypervisor and to the kernel's ciphers.
                for family in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK] {
                    assert_eq!(asks(numbers.socket, family as u32), ALLOW, "family {family}");
                }
                // A netlink socket for routing, and none for auditing, the firewall or encryption.
                let netlink = |protocol: i32| {
                    asked(&steps, numbers.set, numbers.socket, [libc::AF_NETLINK as u32, 3, protocol as u32, 0])
                };
                assert_eq!(netlink(libc::NETLINK_ROUTE), ALLOW);
                for protocol in [libc::NETLINK_AUDIT, libc::NETLINK_NETFILTER, libc::NETLINK_XFRM, libc::NETLINK_GENERIC] {
                    assert_eq!(netlink(protocol), NO_SUCH_PROTOCOL, "netlink protocol {protocol}");
                }
                // A pair of local sockets, and of no other family.
                assert_eq!(asks(numbers.socketpair, libc::AF_UNIX as u32), ALLOW);
                for family in [libc::AF_INET, libc::AF_TIPC, libc::AF_VSOCK, 0] {
                    assert_eq!(asks(numbers.socketpair, family as u32), NO_SUCH_FAMILY, "a pair of family {family}");
                }
                // Sending and receiving, with any flag but the one for out-of-band data.
                for (number, flags) in numbers.sending {
                    let mut with = [3, 0, 0, 0];
                    assert_eq!(asked(&steps, numbers.set, *number, with), ALLOW, "{number}");
                    with[((flags - FIRST) / 8) as usize] = libc::MSG_DONTWAIT as u32 | libc::MSG_NOSIGNAL as u32;
                    assert_eq!(asked(&steps, numbers.set, *number, with), ALLOW, "{number} with other flags");
                    with[((flags - FIRST) / 8) as usize] |= libc::MSG_OOB as u32;
                    assert_eq!(asked(&steps, numbers.set, *number, with), NOT_SUPPORTED, "{number} out of band");
                }
                for family in [libc::AF_VSOCK, libc::AF_ALG, libc::AF_PACKET, 0, 45] {
                    assert_eq!(asks(numbers.socket, family as u32), NO_SUCH_FAMILY, "family {family}");
                }
                // Every number that is on no list, with any first argument.
                let listed = |n: u32| {
                    numbers.refused.contains(&n) || MOUNTING.contains(&n) || IO_URING.contains(&n) || n == numbers.socket
                };
                for number in (0..CEILING).filter(|n| !listed(*n) && Some(*n) != numbers.socketcall) {
                    assert_eq!(asks(number, 1), ALLOW, "{number} under {:#x}", numbers.set);
                }
                // A call that no kernel has yet.
                for number in [CEILING, CEILING + 1, 600, 100_000] {
                    assert_eq!(asks(number, 1), NO_SUCH_CALL, "{number} under {:#x}", numbers.set);
                }
                if let Some(socketcall) = numbers.socketcall {
                    // Neither a new socket nor a pair is had through the older call, and everything else it does is.
                    assert_eq!((asks(socketcall, 1), asks(socketcall, 8)), (NO_SUCH_FAMILY, NO_SUCH_FAMILY));
                    assert_eq!((asks(socketcall, 2), asks(socketcall, 3), asks(socketcall, 9)), (ALLOW, ALLOW, ALLOW));
                }
            }
            // Another instruction set altogether, and on x86-64 the third way of numbering.
            assert_eq!(answer(&steps, 0x4000_0028, 0, 0), NO_SUCH_CALL);
            if here.set == X86_64 {
                assert_eq!(answer(&steps, X86_64, 0x4000_0000, 0), NO_SUCH_CALL);
                assert_eq!(answer(&steps, X86_64, 0x4000_0000 + 1, 0), NO_SUCH_CALL);
            }
            assert!(steps.len() < 4096, "the kernel takes no longer filter");
        }
    }

    /// The numbers written out above are the ones the C library has for this machine.
    #[test]
    fn the_numbers_are_this_machines() {
        let known = [
            libc::SYS_bpf,
            libc::SYS_perf_event_open,
            libc::SYS_userfaultfd,
            libc::SYS_add_key,
            libc::SYS_request_key,
            libc::SYS_keyctl,
            libc::SYS_kexec_load,
            libc::SYS_init_module,
            libc::SYS_finit_module,
            libc::SYS_delete_module,
            libc::SYS_open_by_handle_at,
            libc::SYS_mount,
            libc::SYS_umount2,
            libc::SYS_pivot_root,
            libc::SYS_syslog,
            libc::SYS_fanotify_init,
        ];
        let here = if cfg!(target_arch = "x86_64") { &ON_X86_64 } else { &ON_AARCH64 };
        // kexec_file_load is the eighth of the list, and the C library names it on some machines only.
        let mut written = here.refused.to_vec();
        written.remove(7);
        assert_eq!(written, known.map(|n| n as u32));
        assert_eq!(here.socket, libc::SYS_socket as u32);
        assert_eq!(here.socketpair, libc::SYS_socketpair as u32);
        let sending = [
            libc::SYS_sendto,
            libc::SYS_recvfrom,
            libc::SYS_sendmsg,
            libc::SYS_recvmsg,
            libc::SYS_sendmmsg,
            libc::SYS_recvmmsg,
        ];
        assert_eq!(here.sending.iter().map(|(number, _)| *number).collect::<Vec<_>>(), sending.map(|n| n as u32));
        #[cfg(target_arch = "x86_64")]
        let of_root = [
            libc::SYS_chown,
            libc::SYS_fchown,
            libc::SYS_lchown,
            libc::SYS_fchownat,
            libc::SYS_setuid,
            libc::SYS_setgid,
            libc::SYS_setreuid,
            libc::SYS_setregid,
            libc::SYS_setgroups,
            libc::SYS_setresuid,
            libc::SYS_setresgid,
            libc::SYS_setfsuid,
            libc::SYS_setfsgid,
        ];
        #[cfg(target_arch = "aarch64")]
        let of_root = [
            libc::SYS_fchown,
            libc::SYS_fchownat,
            libc::SYS_setuid,
            libc::SYS_setgid,
            libc::SYS_setreuid,
            libc::SYS_setregid,
            libc::SYS_setgroups,
            libc::SYS_setresuid,
            libc::SYS_setresgid,
            libc::SYS_setfsuid,
            libc::SYS_setfsgid,
        ];
        assert_eq!(here.of_root, of_root.map(|n| n as u32));
        let newer = [libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register];
        assert_eq!(IO_URING, newer.map(|n| n as u32));
        let mounting = [
            libc::SYS_open_tree,
            libc::SYS_move_mount,
            libc::SYS_fsopen,
            libc::SYS_fsconfig,
            libc::SYS_fsmount,
            libc::SYS_fspick,
            libc::SYS_mount_setattr,
        ];
        assert_eq!(MOUNTING, mounting.map(|n| n as u32));
    }
}

//! What the programs in a sandbox cannot ask the kernel for.

use std::io;
use std::os::fd::{FromRawFd, OwnedFd};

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
/// Keep of the loaded word the bits of `k`.
const AND: u16 = 0x54;

/// Where in what the kernel knows: the call's number, the instruction set, and the low half of its first argument.
const NUMBER: u32 = 0;
const SET: u32 = 4;
const FIRST: u32 = 16;
const SECOND: u32 = 24;
const THIRD: u32 = 32;
const FOURTH: u32 = 40;
/// Skip `yes` steps when the loaded word has any of the bits of `k`, else `no` steps.
const IF_HAS: u16 = 0x45;
/// The flag for out-of-band data on a send or a receive.
const OUT_OF_BAND: u32 = 1;
/// No call has a number this high, on any of the instruction sets.
const CEILING: u32 = 512;
/// The newer call that starts a process, which has the same number everywhere.
const CLONE3: u32 = 435;
/// The flags by which a new process is given a namespace of its own: for mounts, cgroups, the host's name, shared
/// memory, users, processes and the network.
const NEW_NAMESPACES: u32 = 0x0002_0000 | 0x0200_0000 | 0x0400_0000 | 0x0800_0000 | 0x1000_0000 | 0x2000_0000 | 0x4000_0000;
/// What a terminal is asked in order to have keys typed into it, or text pasted, as if its user had.
const TYPE_INTO: [u32; 2] = [0x5412, 0x541c];
/// Where in what is asked of an open file its kind is written, and the kind that terminals, pipes and sockets are
/// asked by: how wide a terminal is, how much is waiting to be read, whether a file is to stay open in a program.
const KIND_OF_ASKING: u32 = 0xff00;
const OF_A_TERMINAL: u32 = 0x5400;
/// What else may be asked of an open file in a sandbox that stands in no namespace: to share what two files hold
/// (three ways), a file's flags, where on the disk it lies, its attributes for a quota, its version, and its block
/// size, all of them read; and how much chance the kernel has gathered.
const ASKED_OF_A_FILE: [u32; 10] =
    [0x4004_9409, 0x4020_940d, 0xc018_9436, 0x8008_6601, 0x8004_6601, 0xc020_660b, 0x801c_581f, 0x8008_7601, 0x8004_5200, 2];
/// The kinds of socket that have one other end for good: a stream, and packets in order.
const WITH_ONE_END: [u32; 2] = [libc::SOCK_STREAM as u32, libc::SOCK_SEQPACKET as u32];
/// The bits of a socket's kind that are not flags.
const KIND_OF_SOCKET: u32 = 0xf;
/// Opening a file so that it is emptied, and the two bits that say what it is opened for: 0 to be read, 1 or 2 to
/// be written, and 3 for neither.
const EMPTIED: u32 = 0x200;
const OPENED_FOR: u32 = 3;
const OPENAT2: u32 = 437;
/// Asks for a file in memory that a program may be started from.
const TO_BE_RUN: u32 = 0x10;
/// file_getattr and file_setattr, which read and change a file's flags by its name.
const FLAGS_BY_NAME: [u32; 2] = [468, 469];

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
const NO_SUCH_PROCESS: u32 = error(libc::ESRCH);
const NO_SUCH_KIND: u32 = error(libc::ESOCKTNOSUPPORT);
const NOT_ASKED_OF_THIS: u32 = error(libc::ENOTTY);
const NOT_ALLOWED: u32 = error(libc::EACCES);
const NOT_A_WAY: u32 = error(libc::EINVAL);
/// Hand the call to whoever listens for this filter, and answer it as they say.
const ASK: u32 = 0x7fc0_0000;

const X86_64: u32 = 0xc000_003e;
const I386: u32 = 0x4000_0003;
const AARCH64: u32 = 0xc000_00b7;

/// The calls that have one number under every instruction set, being newer than the split: the three of io_uring,
/// and the newer calls for mounting.
const IO_URING: [u32; 3] = [425, 426, 427];
const MOUNTING: [u32; 8] = [428, 429, 430, 431, 432, 433, 442, 467];

/// The numbers of the refused calls under one instruction set, and of `socket`.
struct Numbers {
    set: u32,
    refused: &'static [u32],
    /// The calls by which root gives a file to another user or becomes one.
    of_root: &'static [u32],
    socket: u32,
    socketpair: u32,
    /// The calls that send and receive, each with where its flags are among what the kernel knows of the call.
    sending: &'static [(u32, u32)],
    /// The older call through which a 32-bit program asks for a socket, with which kind of request as its first
    /// argument.
    socketcall: Option<u32>,
    /// The call that makes a file in memory.
    memfd: u32,
}

/// What a sandbox that stands in no namespace of its own is refused besides, or has answered outside: the numbers
/// under one instruction set.
struct Alone {
    unshare: u32,
    setns: u32,
    clone: u32,
    ioctl: u32,
    /// Cutting a file short by its name, which Landlock holds from its third version on.
    truncate: u32,
    /// The calls that open a file, each with where its flags are.
    opens: &'static [(u32, u32)],
    /// Shared memory, queues and semaphores that are found by a number or a name, and are the whole machine's.
    shared: &'static [u32],
    /// Extended attributes by a file's name, and setting or removing them in any way.
    attributes: &'static [u32],
    /// Calls about a file that Landlock does not hold, each with where its arguments are.
    files: &'static [(u32, File)],
    /// Calls about another process, whose number is the first argument: its limits and how it is scheduled.
    others: &'static [u32],
    /// The same where the first argument says what kind of thing the second one numbers, with the kind that means
    /// one process.
    priorities: &'static [(u32, u32)],
}

/// A call about a file that is answered outside: which of its arguments are the folder it starts from, the path,
/// and the flags, and what it changes.
#[derive(Clone, Copy, Debug)]
pub struct File {
    pub folder: Option<usize>,
    pub path: Option<usize>,
    pub flags: Option<usize>,
    pub follows: bool,
    pub change: Change,
}

/// What such a call changes, with where the new values are among its arguments.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Mode(usize),
    Owner(usize, usize),
    /// Two times, where the argument points: as whole seconds, with microseconds, or with nanoseconds.
    Times(usize, Clock),
    /// A watch on the file, for the watcher and the events that the two arguments are.
    Watch(usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clock {
    Seconds,
    Micro,
    Nano,
}

/// A call that is answered outside, as the one who answers reads it.
#[derive(Clone, Copy, Debug)]
pub enum Asked {
    File(File),
    /// About the process that this argument numbers.
    Process(usize),
    /// The same, when the first argument is this kind.
    Priority(u32),
}

const fn by_path(path: usize, follows: bool, change: Change) -> File {
    File { folder: None, path: Some(path), flags: None, follows, change }
}
const fn by_file(change: Change) -> File {
    File { folder: Some(0), path: None, flags: None, follows: true, change }
}
const fn from_folder(flags: Option<usize>, change: Change) -> File {
    File { folder: Some(0), path: Some(1), flags, follows: true, change }
}

/// shmget, shmat, shmctl, shmdt, semget, semop, semctl, semtimedop, msgget, msgsnd, msgrcv, msgctl, and the six of
/// mq_open.
const ALONE_ON_X86_64: Alone = Alone {
    unshare: 272,
    setns: 308,
    clone: 56,
    ioctl: 16,
    truncate: 76,
    opens: &[(2, SECOND), (257, THIRD)],
    shared: &[29, 30, 31, 67, 64, 65, 66, 220, 68, 69, 70, 71, 240, 241, 242, 243, 244, 245],
    attributes: &[188, 189, 190, 191, 192, 194, 195, 197, 198, 199, 463, 464, 465, 466],
    files: &[
        (90, by_path(0, true, Change::Mode(1))),
        (91, by_file(Change::Mode(1))),
        (268, from_folder(None, Change::Mode(2))),
        (452, from_folder(Some(3), Change::Mode(2))),
        (92, by_path(0, true, Change::Owner(1, 2))),
        (93, by_file(Change::Owner(1, 2))),
        (94, by_path(0, false, Change::Owner(1, 2))),
        (260, from_folder(Some(4), Change::Owner(2, 3))),
        (132, by_path(0, true, Change::Times(1, Clock::Seconds))),
        (235, by_path(0, true, Change::Times(1, Clock::Micro))),
        (261, from_folder(None, Change::Times(2, Clock::Micro))),
        (280, from_folder(Some(3), Change::Times(2, Clock::Nano))),
        (254, by_path(1, true, Change::Watch(0, 2))),
    ],
    others: &[302, 203, 144, 142, 314],
    priorities: &[(141, 0), (251, 1)],
};
/// The same, without the calls that this instruction set never had.
const ALONE_ON_AARCH64: Alone = Alone {
    unshare: 97,
    setns: 268,
    clone: 220,
    ioctl: 29,
    truncate: 45,
    opens: &[(56, THIRD)],
    shared: &[194, 196, 195, 197, 190, 193, 191, 192, 186, 189, 188, 187, 180, 181, 182, 183, 184, 185],
    attributes: &[5, 6, 7, 8, 9, 11, 12, 14, 15, 16, 463, 464, 465, 466],
    files: &[
        (52, by_file(Change::Mode(1))),
        (53, from_folder(None, Change::Mode(2))),
        (452, from_folder(Some(3), Change::Mode(2))),
        (55, by_file(Change::Owner(1, 2))),
        (54, from_folder(Some(4), Change::Owner(2, 3))),
        (88, from_folder(Some(3), Change::Times(2, Clock::Nano))),
        (27, by_path(1, true, Change::Watch(0, 2))),
    ],
    others: &[261, 122, 119, 118, 274],
    priorities: &[(140, 0), (30, 1)],
};

/// bpf, perf_event_open, userfaultfd, add_key, request_key, keyctl, kexec_load, kexec_file_load, init_module,
/// finit_module, delete_module, open_by_handle_at, mount, umount2, pivot_root, syslog, fanotify_init.
const ON_X86_64: Numbers = Numbers {
    set: X86_64,
    refused: &[321, 298, 323, 248, 249, 250, 246, 320, 175, 313, 176, 304, 165, 166, 155, 103, 300],
    of_root: &[92, 93, 94, 260, 105, 106, 113, 114, 116, 117, 119, 122, 123],
    socket: 41,
    socketpair: 53,
    sending: &[(44, FOURTH), (45, FOURTH), (46, THIRD), (47, THIRD), (307, FOURTH), (299, FOURTH)],
    socketcall: None,
    memfd: 319,
};
const ON_AARCH64: Numbers = Numbers {
    set: AARCH64,
    refused: &[280, 241, 282, 217, 218, 219, 104, 294, 105, 273, 106, 265, 40, 39, 41, 116, 262],
    of_root: &[55, 54, 146, 144, 145, 143, 159, 147, 149, 151, 152],
    socket: 198,
    socketpair: 199,
    sending: &[(206, FOURTH), (207, FOURTH), (211, THIRD), (212, THIRD), (269, FOURTH), (243, FOURTH)],
    socketcall: None,
    memfd: 279,
};
/// The same calls as a 32-bit program on x86-64 numbers them, without kexec_file_load, which it has not, and with
/// the older `umount`.
const ON_I386: Numbers = Numbers {
    set: I386,
    refused: &[357, 336, 374, 286, 287, 288, 283, 128, 350, 129, 342, 21, 22, 52, 217, 103, 338],
    of_root: &[],
    socket: 359,
    socketpair: 360,
    sending: &[(369, FOURTH), (371, FOURTH), (370, THIRD), (372, THIRD), (345, FOURTH), (337, FOURTH)],
    socketcall: Some(102),
    memfd: 356,
};

/// Whether this process is under Ubuntu's AppArmor profile for what bubblewrap starts, which lets no program be started
/// from a file in memory: who asks for one is told so at once, and writes a real file instead.
fn runs_nothing_from_memory() -> bool {
    std::fs::read_to_string("/proc/self/attr/current").is_ok_and(|profile| profile.contains("unpriv_bwrap"))
}

/// The filter for this machine.
pub fn here(as_root: bool) -> Vec<Step> {
    match std::env::consts::ARCH {
        "x86_64" => steps(&ON_X86_64, as_root, None, runs_nothing_from_memory()),
        "aarch64" => steps(&ON_AARCH64, as_root, None, runs_nothing_from_memory()),
        _ => vec![],
    }
}

/// The filter for a sandbox that stands in no namespace of its own: the same, and what namespaces would have held.
pub fn alone(version: u32, answered: bool) -> Vec<Step> {
    match std::env::consts::ARCH {
        "x86_64" => steps(&ON_X86_64, false, Some((version, answered)), false),
        "aarch64" => steps(&ON_AARCH64, false, Some((version, answered)), false),
        _ => vec![],
    }
}

/// A filter that allows everything, to find out whether this process may have a listener.
pub fn nothing() -> Vec<Step> {
    vec![step(ANSWER, 0, 0, ALLOW)]
}

/// Whether this machine's calls are numbered here, so that there is a filter for it at all.
pub fn known() -> bool {
    matches!(std::env::consts::ARCH, "x86_64" | "aarch64")
}

/// What a call that the filter handed outside is, by its number on this machine.
pub fn asked(number: i32) -> Option<Asked> {
    let alone = match std::env::consts::ARCH {
        "x86_64" => &ALONE_ON_X86_64,
        "aarch64" => &ALONE_ON_AARCH64,
        _ => return None,
    };
    asked_in(alone, u32::try_from(number).ok()?)
}

fn asked_in(alone: &Alone, number: u32) -> Option<Asked> {
    let file = alone.files.iter().find(|(n, _)| *n == number).map(|(_, file)| Asked::File(*file));
    let other = || alone.others.contains(&number).then_some(Asked::Process(0));
    let priority = || alone.priorities.iter().find(|(n, _)| *n == number).map(|(_, kind)| Asked::Priority(*kind));
    file.or_else(other).or_else(priority)
}

fn step(code: u16, yes: u8, no: u8, k: u32) -> Step {
    Step { code, yes, no, k }
}

/// The steps for one instruction set: every refused call answered with its error, a socket held against the four
/// families, and anything else allowed.
fn held(numbers: &Numbers, as_root: bool, alone: Option<(&Alone, u32, bool)>, no_memory: bool) -> Vec<Step> {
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
    if no_memory {
        steps.extend([
            step(IF_IS, 0, 4, numbers.memfd),
            step(LOAD, 0, 0, SECOND),
            step(IF_HAS, 0, 1, TO_BE_RUN),
            step(ANSWER, 0, 0, NOT_ALLOWED),
            step(LOAD, 0, 0, NUMBER),
        ]);
    }
    if let Some((alone, version, answered)) = alone {
        let (of_a_file, of_a_process) = if answered { (ASK, ASK) } else { (NOT_PERMITTED, NO_SUCH_PROCESS) };
        for number in [alone.unshare, alone.setns] {
            refuse(&mut steps, number, NOT_PERMITTED);
        }
        if version < 3 {
            refuse(&mut steps, alone.truncate, NOT_PERMITTED);
        }
        for (number, flags) in alone.opens {
            steps.extend([
                step(IF_IS, 0, if version < 3 { 9 } else { 5 }, *number),
                step(LOAD, 0, 0, *flags),
                step(AND, 0, 0, OPENED_FOR),
                step(IF_IS, 0, 1, OPENED_FOR),
                step(ANSWER, 0, 0, NOT_A_WAY),
            ]);
            if version < 3 {
                steps.extend([
                    step(IF_IS, 0, 3, 0),
                    step(LOAD, 0, 0, *flags),
                    step(IF_HAS, 0, 1, EMPTIED),
                    step(ANSWER, 0, 0, NOT_ALLOWED),
                ]);
            }
            steps.push(step(LOAD, 0, 0, NUMBER));
        }
        refuse(&mut steps, OPENAT2, NO_SUCH_CALL);
        for number in FLAGS_BY_NAME {
            refuse(&mut steps, number, NO_SUCH_CALL);
        }
        refuse(&mut steps, CLONE3, NO_SUCH_CALL);
        for number in alone.shared {
            refuse(&mut steps, *number, NO_SUCH_CALL);
        }
        for number in alone.attributes {
            refuse(&mut steps, *number, NOT_SUPPORTED);
        }
        for (number, _) in alone.files {
            refuse(&mut steps, *number, of_a_file);
        }
        for number in alone.others {
            steps.extend([
                step(IF_IS, 0, 4, *number),
                step(LOAD, 0, 0, FIRST),
                step(IF_IS, 0, 1, 0),
                step(ANSWER, 0, 0, ALLOW),
                step(ANSWER, 0, 0, of_a_process),
            ]);
        }
        for (number, process) in alone.priorities {
            steps.extend([
                step(IF_IS, 0, 6, *number),
                step(LOAD, 0, 0, SECOND),
                step(IF_IS, 0, 3, 0),
                step(LOAD, 0, 0, FIRST),
                step(IF_IS, 0, 1, *process),
                step(ANSWER, 0, 0, ALLOW),
                step(ANSWER, 0, 0, of_a_process),
            ]);
        }
        steps.extend([
            step(IF_IS, 0, 4, alone.clone),
            step(LOAD, 0, 0, FIRST),
            step(IF_HAS, 0, 1, NEW_NAMESPACES),
            step(ANSWER, 0, 0, NOT_PERMITTED),
            step(LOAD, 0, 0, NUMBER),
        ]);
        let listed = ASKED_OF_A_FILE.len() as u8;
        steps.extend([
            step(IF_IS, 0, 8 + listed, alone.ioctl),
            step(LOAD, 0, 0, SECOND),
            step(IF_IS, 4 + listed, 0, TYPE_INTO[0]),
            step(IF_IS, 3 + listed, 0, TYPE_INTO[1]),
        ]);
        steps.extend(ASKED_OF_A_FILE.iter().zip(0u8..).map(|(asked, at)| step(IF_IS, 3 + listed - at, 0, *asked)));
        steps.extend([
            step(AND, 0, 0, KIND_OF_ASKING),
            step(IF_IS, 2, 0, OF_A_TERMINAL),
            step(ANSWER, 0, 0, NOT_ASKED_OF_THIS),
            step(ANSWER, 0, 0, NOT_PERMITTED),
            step(ANSWER, 0, 0, ALLOW),
        ]);
    }
    steps.extend([step(IF_AT_LEAST, 0, 1, CEILING), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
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
        steps.extend([
            step(IF_IS, 0, 5, socketcall),
            step(LOAD, 0, 0, FIRST),
            step(IF_IS, 1, 0, 1),
            step(IF_IS, 0, 1, 8),
            step(ANSWER, 0, 0, NO_SUCH_FAMILY),
            step(LOAD, 0, 0, NUMBER),
        ]);
    }
    if alone.is_some() {
        steps.extend([
            step(IF_IS, 0, 9, numbers.socketpair),
            step(LOAD, 0, 0, FIRST),
            step(IF_IS, 1, 0, libc::AF_UNIX as u32),
            step(ANSWER, 0, 0, NO_SUCH_FAMILY),
            step(LOAD, 0, 0, SECOND),
            step(AND, 0, 0, KIND_OF_SOCKET),
            step(IF_IS, 2, 0, WITH_ONE_END[0]),
            step(IF_IS, 1, 0, WITH_ONE_END[1]),
            step(ANSWER, 0, 0, NO_SUCH_KIND),
            step(ANSWER, 0, 0, ALLOW),
        ]);
    } else {
        steps.extend([
            step(IF_IS, 0, 4, numbers.socketpair),
            step(LOAD, 0, 0, FIRST),
            step(IF_IS, 1, 0, libc::AF_UNIX as u32),
            step(ANSWER, 0, 0, NO_SUCH_FAMILY),
            step(ANSWER, 0, 0, ALLOW),
        ]);
    }
    if alone.is_some() {
        steps.extend([
            step(IF_IS, 0, 7, numbers.socket),
            step(LOAD, 0, 0, FIRST),
            step(IF_IS, 1, 0, libc::AF_NETLINK as u32),
            step(ANSWER, 0, 0, NO_SUCH_FAMILY),
            step(LOAD, 0, 0, THIRD),
            step(IF_IS, 1, 0, libc::NETLINK_ROUTE as u32),
            step(ANSWER, 0, 0, NO_SUCH_PROTOCOL),
            step(ANSWER, 0, 0, ALLOW),
            step(ANSWER, 0, 0, ALLOW),
        ]);
        return steps;
    }
    steps.extend([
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
fn steps(here: &Numbers, as_root: bool, alone: Option<(u32, bool)>, no_memory: bool) -> Vec<Step> {
    let mut steps = vec![step(LOAD, 0, 0, SET)];
    let numbers = if here.set == X86_64 { &ALONE_ON_X86_64 } else { &ALONE_ON_AARCH64 };
    let own = held(here, as_root, alone.map(|(version, answered)| (numbers, version, answered)), no_memory);
    if here.set == X86_64 {
        let other = match alone {
            Some(_) => vec![step(ANSWER, 0, 0, NO_SUCH_CALL)],
            None => held(&ON_I386, as_root, None, no_memory),
        };
        steps.extend([
            step(IF_IS, other.len() as u8 + 2, 0, X86_64),
            step(IF_IS, 1, 0, I386),
            step(ANSWER, 0, 0, NO_SUCH_CALL),
        ]);
        assert!(other.len() + 2 <= 255, "a step can skip no more than 255 others");
        steps.extend(other);
        steps.push(own[0]);
        steps.extend([step(IF_AT_LEAST, 0, 1, 0x4000_0000), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
        steps.extend(&own[1..]);
    } else {
        steps.extend([step(IF_IS, 1, 0, here.set), step(ANSWER, 0, 0, NO_SUCH_CALL)]);
        steps.extend(own);
    }
    steps
}

/// Puts the filter on this process and on everything it starts from now on.
pub fn put_on(steps: &[Step]) -> io::Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    listened(steps, false).map(|_| ())
}

/// The same, for a filter that hands calls outside: gives the file through which they are read and answered.
pub fn put_on_and_listen(steps: &[Step]) -> io::Result<OwnedFd> {
    let listener = listened(steps, true)?;
    // SAFETY: a file the kernel has just opened for this process, owned by nobody yet.
    Ok(unsafe { OwnedFd::from_raw_fd(listener) })
}

fn listened(steps: &[Step], listen: bool) -> io::Result<i32> {
    #[repr(C)]
    struct Program {
        length: u16,
        steps: *const Step,
    }
    let program = Program { length: steps.len() as u16, steps: steps.as_ptr() };
    let flags: libc::c_ulong = if listen { 1 << 3 } else { 0 };
    // SAFETY: the program is read by the kernel during the call and is as long as it says.
    let done = unsafe {
        match libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) {
            0 => libc::syscall(libc::SYS_seccomp, 1, flags, &raw const program),
            failed => failed.into(),
        }
    };
    if done >= 0 { Ok(done as i32) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the filter answers to a call, worked out step by step as the kernel does.
    fn answer(steps: &[Step], set: u32, number: u32, first: u32) -> u32 {
        asked(steps, set, number, [first, 0, 0, 0])
    }

    fn asked_of(steps: &[Step], set: u32, number: u32, with: [u32; 4]) -> u32 {
        asked(steps, set, number, with)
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
                AND => loaded &= s.k,
                IF_IS => at += if loaded == s.k { s.yes } else { s.no } as usize,
                IF_HAS => at += if loaded & s.k != 0 { s.yes } else { s.no } as usize,
                IF_AT_LEAST => at += if loaded >= s.k { s.yes } else { s.no } as usize,
                ANSWER => return s.k,
                other => panic!("a step of kind {other:#x}"),
            }
        }
    }

    #[test]
    fn a_sandbox_in_no_namespace_of_its_own_is_refused_what_namespaces_would_have_held() {
        for (here, alone) in [(&ON_X86_64, &ALONE_ON_X86_64), (&ON_AARCH64, &ALONE_ON_AARCH64)] {
            let (steps, with) = (steps(here, false, Some((7, true)), false), steps(here, false, None, false));
            let (old, unanswered) = (steps_of(here, 2, true), steps_of(here, 7, false));
            let asks = |number: u32, with: [u32; 4]| asked(&steps, here.set, number, with);
            for number in here.refused.iter().chain(&MOUNTING) {
                assert_eq!(asks(*number, [0; 4]), NOT_PERMITTED, "{number} under {:#x}", here.set);
            }
            assert_eq!(asks(alone.unshare, [0x1000_0000, 0, 0, 0]), NOT_PERMITTED);
            assert_eq!(asks(alone.setns, [3, 0, 0, 0]), NOT_PERMITTED);
            assert_eq!(asks(CLONE3, [0; 4]), NO_SUCH_CALL);
            for flag in [0x0002_0000u32, 0x1000_0000, 0x2000_0000, 0x4000_0000] {
                assert_eq!(asks(alone.clone, [flag | 17, 0, 0, 0]), NOT_PERMITTED, "a process with {flag:#x}");
            }
            assert_eq!(asks(alone.clone, [17, 0, 0, 0]), ALLOW);
            assert_eq!(asks(alone.clone, [0x003d_0f00, 0, 0, 0]), ALLOW);
            for asked in [0x5413u32, 0x541b, 0x5421, 0x5451, 0x8004_5430, 0x540e] {
                assert_eq!(asks(alone.ioctl, [0, asked, 0, 0]), ALLOW, "{asked:#x}");
            }
            for typing in TYPE_INTO {
                assert_eq!(asks(alone.ioctl, [0, typing, 0, 0]), NOT_PERMITTED);
            }
            for asked in ASKED_OF_A_FILE {
                assert_eq!(asks(alone.ioctl, [3, asked, 0, 0]), ALLOW, "{asked:#x}");
            }
            for asked in [0x4008_6602u32, 0x401c_5820, 0x5000_9417, 0x5000_940e, 0x5000_940f, 0x800c_6613, 0x8905, 0, 1] {
                assert_eq!(asks(alone.ioctl, [3, asked, 0, 0]), NOT_ASKED_OF_THIS, "{asked:#x}");
                assert_eq!(asked_of(&with, here.set, alone.ioctl, [3, asked, 0, 0]), ALLOW, "{asked:#x} in namespaces");
            }
            for number in FLAGS_BY_NAME {
                assert_eq!(asks(number, [0; 4]), NO_SUCH_CALL);
            }
            for family in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_PACKET, libc::AF_VSOCK] {
                assert_eq!(asks(here.socket, [family as u32, 1, 0, 0]), NO_SUCH_FAMILY, "family {family}");
            }
            assert_eq!(asks(here.socket, [libc::AF_NETLINK as u32, 3, libc::NETLINK_ROUTE as u32, 0]), ALLOW);
            assert_eq!(asks(here.socket, [libc::AF_NETLINK as u32, 3, libc::NETLINK_AUDIT as u32, 0]), NO_SUCH_PROTOCOL);
            for kind in [1u32, 5, 1 | 0x800, 1 | 0x80000, 5 | 0x80800] {
                assert_eq!(asks(here.socketpair, [libc::AF_UNIX as u32, kind, 0, 0]), ALLOW, "kind {kind:#x}");
            }
            for kind in [2u32, 3, 4, 2 | 0x80000, 0] {
                assert_eq!(asks(here.socketpair, [libc::AF_UNIX as u32, kind, 0, 0]), NO_SUCH_KIND, "kind {kind:#x}");
                assert_eq!(asked_of(&with, here.set, here.socketpair, [1, kind, 0, 0]), ALLOW, "in namespaces");
            }
            assert_eq!(asks(here.socketpair, [libc::AF_INET as u32, 1, 0, 0]), NO_SUCH_FAMILY);
            for number in alone.shared {
                assert_eq!(asks(*number, [0; 4]), NO_SUCH_CALL, "{number}");
            }
            for number in alone.attributes {
                assert_eq!(asks(*number, [0; 4]), NOT_SUPPORTED, "{number}");
            }
            for (number, _) in alone.files {
                assert_eq!(asks(*number, [0; 4]), ASK, "{number}");
                assert_eq!(asked(&with, here.set, *number, [0; 4]), ALLOW, "{number} in namespaces");
            }
            for number in alone.others {
                assert_eq!(asks(*number, [0, 7, 0, 0]), ALLOW, "{number} of itself");
                assert_eq!(asks(*number, [4321, 7, 0, 0]), ASK, "{number} of another");
            }
            for (number, process) in alone.priorities {
                assert_eq!(asks(*number, [*process, 0, 5, 0]), ALLOW, "{number} of itself");
                assert_eq!(asks(*number, [*process, 4321, 5, 0]), ASK, "{number} of another");
                assert_eq!(asks(*number, [process + 1, 0, 5, 0]), ASK, "{number} of a group or a user");
            }
            for (number, _) in alone.files {
                assert_eq!(asked(&unanswered, here.set, *number, [0; 4]), NOT_PERMITTED, "{number}");
            }
            for number in alone.others {
                assert_eq!(asked(&unanswered, here.set, *number, [0, 7, 0, 0]), ALLOW, "{number} of itself");
                assert_eq!(asked(&unanswered, here.set, *number, [4321, 7, 0, 0]), NO_SUCH_PROCESS, "{number}");
            }
            for (number, process) in alone.priorities {
                assert_eq!(asked(&unanswered, here.set, *number, [*process, 0, 5, 0]), ALLOW, "{number} of itself");
                assert_eq!(asked(&unanswered, here.set, *number, [*process, 4321, 5, 0]), NO_SUCH_PROCESS, "{number}");
            }
            assert!(!unanswered.iter().any(|step| step.code == ANSWER && step.k == ASK));
            assert_eq!(asks(alone.truncate, [0; 4]), ALLOW);
            assert_eq!(asked(&old, here.set, alone.truncate, [0; 4]), NOT_PERMITTED);
            for (number, flags) in alone.opens {
                let opens = |steps: &[Step], how: u32| {
                    let mut with = [0u32; 4];
                    with[((flags - FIRST) / 8) as usize] = how;
                    asked(steps, here.set, *number, with)
                };
                for how in [EMPTIED, EMPTIED | 0x80000, EMPTIED | 0x40] {
                    assert_eq!(opens(&old, how), NOT_ALLOWED, "{number} with {how:#x}");
                    assert_eq!(opens(&steps, how), ALLOW, "{number} with {how:#x}, where Landlock holds it");
                }
                for how in [0, 0x80000, EMPTIED | 1, EMPTIED | 2, 1, 2 | 0x40] {
                    assert_eq!(opens(&old, how), ALLOW, "{number} with {how:#x}");
                    assert_eq!(opens(&steps, how), ALLOW, "{number} with {how:#x}");
                }
                for how in [3, 3 | EMPTIED, 3 | 0x80000, 3 | 0x40 | EMPTIED] {
                    assert_eq!(opens(&old, how), NOT_A_WAY, "{number} with {how:#x}");
                    assert_eq!(opens(&steps, how), NOT_A_WAY, "{number} with {how:#x}");
                    assert_eq!(opens(&unanswered, how), NOT_A_WAY, "{number} with {how:#x}");
                    assert_eq!(opens(&with, how), ALLOW, "{number} with {how:#x} in namespaces");
                }
            }
            assert_eq!(asked(&old, here.set, OPENAT2, [0; 4]), NO_SUCH_CALL);
            assert_eq!(asks(OPENAT2, [0; 4]), NO_SUCH_CALL);
            assert_eq!(asked(&with, here.set, OPENAT2, [0; 4]), ALLOW);
            let plain = (0..CEILING).find(|n| super::asked_in(alone, *n).is_none() && asks(*n, [0; 4]) == ALLOW);
            assert!(plain.is_some());
            assert_eq!(asked(&with, here.set, alone.unshare, [0x1000_0000, 0, 0, 0]), ALLOW);
            assert_eq!(asked(&with, here.set, CLONE3, [0; 4]), ALLOW);
            for number in alone.shared.iter().chain(alone.attributes).chain(alone.others) {
                assert_eq!(asked(&with, here.set, *number, [4321, 0, 0, 0]), ALLOW, "{number} in namespaces");
            }
            assert!(steps.len() < 4096, "the kernel takes no longer a filter");
        }
        let (steps, with) = (steps(&ON_X86_64, false, Some((7, true)), false), steps(&ON_X86_64, false, None, false));
        for number in [0, 1, 3, 15, 120, 359] {
            assert_eq!(asked(&steps, I386, number, [0; 4]), NO_SUCH_CALL, "{number}");
        }
        assert_eq!(asked(&with, I386, 3, [0; 4]), ALLOW);
    }

    fn steps_of(here: &Numbers, version: u32, answered: bool) -> Vec<Step> {
        steps(here, false, Some((version, answered)), false)
    }

    #[test]
    fn every_call_that_is_asked_outside_is_one_the_answerer_knows() {
        for alone in [&ALONE_ON_X86_64, &ALONE_ON_AARCH64] {
            let all = alone.files.iter().map(|(n, _)| n).chain(alone.others).chain(alone.priorities.iter().map(|(n, _)| n));
            for number in all {
                assert!(asked_in(alone, *number).is_some(), "{number}");
            }
            for (number, file) in alone.files {
                assert!(file.path.is_some() || file.folder.is_some(), "{number}");
            }
            let mut numbers: Vec<u32> = alone.shared.iter().chain(alone.attributes).chain(alone.others).copied().collect();
            numbers.extend(alone.files.iter().map(|(n, _)| *n).chain(alone.priorities.iter().map(|(n, _)| *n)));
            numbers.extend([alone.unshare, alone.setns, alone.clone, alone.ioctl, alone.truncate, CLONE3, OPENAT2]);
            numbers.extend(alone.opens.iter().map(|(n, _)| *n).chain(FLAGS_BY_NAME));
            let before = numbers.len();
            numbers.sort_unstable();
            numbers.dedup();
            assert_eq!(numbers.len(), before);
        }
    }

    #[test]
    fn a_file_in_memory_to_run_is_refused_only_where_nothing_runs_from_one() {
        for (here, sets) in [(&ON_X86_64, &[&ON_X86_64, &ON_I386][..]), (&ON_AARCH64, &[&ON_AARCH64])] {
            let (held, free) = (steps(here, true, None, true), steps(here, true, None, false));
            for numbers in sets {
                let asks = |steps: &[Step], flags: u32| asked(steps, numbers.set, numbers.memfd, [0, flags, 0, 0]);
                assert_eq!((asks(&held, TO_BE_RUN | 2), asks(&held, 3), asks(&held, 8)), (NOT_ALLOWED, ALLOW, ALLOW));
                assert_eq!(asks(&free, TO_BE_RUN | 2), ALLOW);
                assert_eq!(asked(&held, numbers.set, numbers.socket, [16, 3, 9, 0]), NO_SUCH_PROTOCOL);
            }
        }
    }

    #[test]
    fn each_refused_call_is_answered_with_its_error_and_any_other_is_allowed() {
        for (here, others) in [(&ON_X86_64, &[&ON_I386][..]), (&ON_AARCH64, &[])] {
            let (for_root, for_a_user) = (steps(here, true, None, false), steps(here, false, None, false));
            for number in here.of_root {
                assert_eq!(answer(&for_root, here.set, *number, 0), DONE, "{number} under {:#x}", here.set);
                assert_eq!(answer(&for_a_user, here.set, *number, 0), ALLOW, "{number} under {:#x}", here.set);
            }
            assert_eq!(answer(&for_root, here.set, here.refused[0], 0), NOT_PERMITTED);
            let steps = steps(here, false, None, false);
            for numbers in [here].into_iter().chain(others.iter().copied()) {
                let asks = |number: u32, first: u32| answer(&steps, numbers.set, number, first);
                for number in numbers.refused.iter().chain(&MOUNTING) {
                    assert_eq!(asks(*number, 0), NOT_PERMITTED, "{number} under {:#x}", numbers.set);
                }
                for number in IO_URING {
                    assert_eq!(asks(number, 0), NO_SUCH_CALL);
                }
                for family in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK] {
                    assert_eq!(asks(numbers.socket, family as u32), ALLOW, "family {family}");
                }
                let netlink = |protocol: i32| {
                    asked(&steps, numbers.set, numbers.socket, [libc::AF_NETLINK as u32, 3, protocol as u32, 0])
                };
                assert_eq!(netlink(libc::NETLINK_ROUTE), ALLOW);
                for protocol in [libc::NETLINK_AUDIT, libc::NETLINK_NETFILTER, libc::NETLINK_XFRM, libc::NETLINK_GENERIC] {
                    assert_eq!(netlink(protocol), NO_SUCH_PROTOCOL, "netlink protocol {protocol}");
                }
                assert_eq!(asks(numbers.socketpair, libc::AF_UNIX as u32), ALLOW);
                for family in [libc::AF_INET, libc::AF_TIPC, libc::AF_VSOCK, 0] {
                    assert_eq!(asks(numbers.socketpair, family as u32), NO_SUCH_FAMILY, "a pair of family {family}");
                }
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
                let listed = |n: u32| {
                    numbers.refused.contains(&n) || MOUNTING.contains(&n) || IO_URING.contains(&n) || n == numbers.socket
                };
                for number in (0..CEILING).filter(|n| !listed(*n) && Some(*n) != numbers.socketcall) {
                    assert_eq!(asks(number, 1), ALLOW, "{number} under {:#x}", numbers.set);
                }
                for number in [CEILING, CEILING + 1, 600, 100_000] {
                    assert_eq!(asks(number, 1), NO_SUCH_CALL, "{number} under {:#x}", numbers.set);
                }
                if let Some(socketcall) = numbers.socketcall {
                    assert_eq!((asks(socketcall, 1), asks(socketcall, 8)), (NO_SUCH_FAMILY, NO_SUCH_FAMILY));
                    assert_eq!((asks(socketcall, 2), asks(socketcall, 3), asks(socketcall, 9)), (ALLOW, ALLOW, ALLOW));
                }
            }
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
            467,
        ];
        assert_eq!(MOUNTING, mounting.map(|n| n as u32));
    }
}

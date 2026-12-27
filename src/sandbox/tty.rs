//! A terminal for a command in a sandbox. When this program was started on a terminal, the command gets a
//! pseudo-terminal of its own and this program passes bytes between the two. The command then leads a session with a
//! terminal, so a shell there has job control and Ctrl-C reaches what runs in it, where it used to end the sandbox.
//! The real terminal is never the sandbox's own, so nothing in the sandbox can type into it.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::process::Stdio;

/// The real terminal, set to pass every key on as it is, and this program's end of the pseudo-terminal.
pub struct Terminal {
    ours: OwnedFd,
    theirs: OwnedFd,
    was: libc::termios,
    /// The other end is held by a small process that puts the terminal back if this one is killed.
    watched: File,
}

/// Waits for word from the program that set the terminal to pass keys on. A byte means it has put the terminal back
/// itself. The end of the pipe without one means it was killed, and the terminal is put back here: a shell is of no
/// use on a terminal that was left like that.
///
/// # Safety
/// Called in a process that has just been forked: only calls that may be made there, and no return.
unsafe fn watch(word: libc::c_int, was: &libc::termios) -> ! {
    unsafe {
        // Nothing but the terminal and the pipe: a pipe or a socket held here would never be seen to close. By number,
        // because the libc that the released program is built with has no name for this call.
        let close = |first: libc::c_int, last: libc::c_uint| libc::syscall(libc::SYS_close_range, first, last, 0);
        if word > 3 {
            close(3, word as libc::c_uint - 1);
        }
        close(word + 1, libc::c_uint::MAX);
        // Neither a stop meant for the program nor being in the background by then may keep it from its one task.
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT, libc::SIGTTOU] {
            libc::signal(signal, libc::SIG_IGN);
        }
        let mut byte = 0u8;
        loop {
            match libc::read(word, (&raw mut byte).cast(), 1) {
                1 => libc::_exit(0),
                -1 if *libc::__errno_location() == libc::EINTR => {}
                _ => {
                    libc::tcsetattr(0, libc::TCSANOW, was);
                    libc::_exit(0);
                }
            }
        }
    }
}

impl Terminal {
    /// `None` unless standard input and output are both a terminal: a command whose output is piped or kept in a file
    /// gets these as they are.
    pub fn open() -> Option<Terminal> {
        // SAFETY: every call is given memory that lives through it, and what each returns is looked at.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::isatty(0) != 1 || libc::isatty(1) != 1 || libc::tcgetattr(0, &raw mut was) != 0 {
                return None;
            }
            // The one that watches is started first, before there is anything else for it to hold.
            let mut pipe = [0; 2];
            if libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return None;
            }
            match libc::fork() {
                -1 => {
                    libc::close(pipe[0]);
                    libc::close(pipe[1]);
                    return None;
                }
                0 => {
                    libc::close(pipe[1]);
                    watch(pipe[0], &was)
                }
                _ => libc::close(pipe[0]),
            };
            let watched = File::from_raw_fd(pipe[1]);
            let mut size: libc::winsize = std::mem::zeroed();
            libc::ioctl(0, libc::TIOCGWINSZ, &raw mut size);
            let (mut ours, mut theirs) = (0, 0);
            if libc::openpty(&raw mut ours, &raw mut theirs, std::ptr::null_mut(), &raw const was, &raw const size) != 0 {
                // Dropping `watched` would look like this program's death. Nothing was changed, so that is harmless.
                return None;
            }
            let (ours, theirs) = (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs));
            for fd in [&ours, &theirs] {
                libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
            }
            let mut raw = was;
            libc::cfmakeraw(&raw mut raw);
            if libc::tcsetattr(0, libc::TCSANOW, &raw const raw) != 0 {
                return None;
            }
            Some(Terminal { ours, theirs, was, watched })
        }
    }

    /// The command's standard input, output and error: its end of the pseudo-terminal, three times.
    pub fn stdio(&self) -> io::Result<[Stdio; 3]> {
        Ok([self.theirs.try_clone()?.into(), self.theirs.try_clone()?.into(), self.theirs.try_clone()?.into()])
    }

    /// Passes what is typed to the command and what the command writes to the terminal, and keeps the two terminals
    /// the same size. Returns once the process `child`, which the caller started and has not waited for yet, has
    /// ended and its last output has been passed on. All in the calling thread: a process that has entered another's
    /// namespaces can start none.
    pub fn pass(&self, child: u32) {
        let ours = self.ours.as_raw_fd();
        // Wakes the wait below the moment the child ends. Without it, on an old kernel, that is seen a little later.
        // SAFETY: a system call on a number. What it returns is an open file or -1.
        let gone = unsafe { libc::syscall(libc::SYS_pidfd_open, child as libc::pid_t, 0) } as libc::c_int;
        let gone = (gone >= 0).then(|| unsafe { OwnedFd::from_raw_fd(gone) });
        let ended = || {
            // SAFETY: asks whether the child has ended, and leaves it for the caller to wait for.
            unsafe {
                let mut how: libc::siginfo_t = std::mem::zeroed();
                let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
                libc::waitid(libc::P_PID, child as libc::id_t, &raw mut how, flags) != 0 || how.si_pid() != 0
            }
        };
        let all = |to: libc::c_int, mut bytes: &[u8]| {
            while !bytes.is_empty() {
                // SAFETY: writes from a slice that is alive.
                match unsafe { libc::write(to, bytes.as_ptr().cast(), bytes.len()) } {
                    n if n > 0 => bytes = &bytes[n as usize..],
                    _ if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {}
                    _ => return false,
                }
            }
            true
        };
        let read = |from: libc::c_int, buffer: &mut [u8]| {
            // SAFETY: reads into a buffer that is alive, and no more than it holds.
            let n = unsafe { libc::read(from, buffer.as_mut_ptr().cast(), buffer.len()) };
            (n > 0).then_some(n as usize)
        };
        let mut buffer = [0u8; 16 << 10];
        // SAFETY: zeroes are a valid size.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        let mut keys = 0;
        loop {
            let last = ended();
            let mut asked = [
                libc::pollfd { fd: ours, events: libc::POLLIN, revents: 0 },
                // A terminal that has gone, or input that has ended, is no longer asked.
                libc::pollfd { fd: keys, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: gone.as_ref().map_or(-1, |g| g.as_raw_fd()), events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: three entries, as said. Then a size the kernel fills in, and one it reads.
            unsafe {
                libc::poll(asked.as_mut_ptr(), 3, if last { 0 } else { 100 });
                let mut now: libc::winsize = std::mem::zeroed();
                if libc::ioctl(0, libc::TIOCGWINSZ, &raw mut now) == 0
                    && (now.ws_row, now.ws_col) != (size.ws_row, size.ws_col)
                {
                    libc::ioctl(ours, libc::TIOCSWINSZ, &raw const now);
                    size = now;
                }
            }
            let wrote = asked[0].revents & libc::POLLIN != 0;
            if wrote {
                match read(ours, &mut buffer) {
                    Some(n) => {
                        all(1, &buffer[..n]);
                    }
                    // Every program that held the other end has gone.
                    None => return,
                }
            } else if last || asked[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                return;
            }
            if asked[1].revents & libc::POLLIN != 0 {
                match read(keys, &mut buffer) {
                    Some(n) => {
                        all(ours, &buffer[..n]);
                    }
                    None => keys = -1,
                }
            } else if asked[1].revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                keys = -1;
            }
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        use std::io::Write;
        // SAFETY: the settings are the ones read from this terminal.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &raw const self.was) };
        // Told that the terminal is as it was, the one that watches leaves it alone.
        let _ = self.watched.write_all(&[1]);
    }
}

/// For the command, in the process that is about to become it: a terminal that was handed in becomes its own. It leads
/// a session by then, or is made to here.
///
/// # Safety
/// Only calls that may be made between fork and exec.
pub unsafe fn take() {
    unsafe {
        if libc::isatty(0) == 1 {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
        }
    }
}

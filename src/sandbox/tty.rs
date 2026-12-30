//! A terminal for a command in a sandbox.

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

/// Waits for word from the program that set the terminal to pass keys on.
///
/// # Safety
/// Called in a process that has just been forked: only calls that may be made there, and no return.
unsafe fn watch(word: libc::c_int, was: &libc::termios) -> ! {
    // SAFETY: calls that may be made between fork and exec, on numbers and on a struct of the caller's.
    unsafe {
        let close = |first: libc::c_int, last: libc::c_uint| libc::syscall(libc::SYS_close_range, first, last, 0);
        if word > 3 {
            close(3, word as libc::c_uint - 1);
        }
        close(word + 1, libc::c_uint::MAX);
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

/// The two ends of a new pseudo-terminal, as large as the real one and set as that was.
fn pair(was: &libc::termios) -> Option<(OwnedFd, OwnedFd)> {
    // SAFETY: every call is given memory that lives through it, and the two files are nobody's yet when they are taken.
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        libc::ioctl(0, libc::TIOCGWINSZ, &raw mut size);
        let (mut ours, mut theirs) = (0, 0);
        if libc::openpty(&raw mut ours, &raw mut theirs, std::ptr::null_mut(), &raw const *was, &raw const size) != 0 {
            return None;
        }
        let ends = (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs));
        for fd in [&ends.0, &ends.1] {
            libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
        }
        Some(ends)
    }
}

impl Terminal {
    /// `None` unless standard input and output are both a terminal: a command whose output is piped or kept in a
    /// file gets these as they are.
    pub fn open() -> Option<Terminal> {
        // SAFETY: every call is given memory that lives through it, and what each returns is looked at.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::isatty(0) != 1 || libc::isatty(1) != 1 || libc::tcgetattr(0, &raw mut was) != 0 {
                return None;
            }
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
            let (ours, theirs) = pair(&was)?;
            let mut raw = was;
            libc::cfmakeraw(&raw mut raw);
            if libc::tcsetattr(0, libc::TCSANOW, &raw const raw) != 0 {
                return None;
            }
            Some(Terminal { ours, theirs, was, watched })
        }
    }

    /// Takes another pseudo-terminal from where this process is by now, in the sandbox that it joined: a command there finds
    /// its terminal by a name. Where none is to be had, it stays the one from outside.
    pub fn from_here(&mut self) {
        if let Some((ours, theirs)) = pair(&self.was) {
            (self.ours, self.theirs) = (ours, theirs);
        }
    }

    /// The command's standard input, output and error: its end of the pseudo-terminal, three times.
    pub fn stdio(&self) -> io::Result<[Stdio; 3]> {
        self.ends().map(|ends| ends.map(Stdio::from))
    }

    /// The same as files.
    pub fn ends(&self) -> io::Result<[OwnedFd; 3]> {
        Ok([self.theirs.try_clone()?, self.theirs.try_clone()?, self.theirs.try_clone()?])
    }

    /// Passes what is typed to the command and what the command writes to the terminal, and keeps the two terminals
    /// the same size, until that is over: then what it ended with, where others go on in its sandbox.
    pub fn pass(&self, child: u32, sandbox: Option<&super::parting::Outside>) -> Option<i32> {
        let ours = self.ours.as_raw_fd();
        // SAFETY: a system call on a number. What it returns is an open file or -1.
        let gone = unsafe { libc::syscall(libc::SYS_pidfd_open, child as libc::pid_t, 0) } as libc::c_int;
        // SAFETY: a file the kernel has just opened for this process, owned by nobody yet.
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
        let (mut keys, mut code) = (0, None);
        loop {
            code = code.or_else(|| sandbox.and_then(|sandbox| sandbox.said()));
            let last = code.is_some() || ended();
            let mut asked = [
                libc::pollfd { fd: ours, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: keys, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: gone.as_ref().map_or(-1, |g| g.as_raw_fd()), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: sandbox.map_or(-1, |sandbox| sandbox.pipe()), events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: four entries, as said. Then a size the kernel fills in, and one it reads.
            unsafe {
                libc::poll(asked.as_mut_ptr(), 4, if last { 0 } else { 100 });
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
                    None => return code,
                }
            } else if last || asked[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                return code;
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
        let _ = self.watched.write_all(&[1]);
    }
}

/// For the command, in the process that is about to become it: a terminal that was handed in becomes its own.
///
/// # Safety
/// Only calls that may be made between fork and exec.
pub unsafe fn take() {
    // SAFETY: calls on this process's own standard input, which may be made between fork and exec.
    unsafe {
        if libc::isatty(0) == 1 {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
        }
    }
}

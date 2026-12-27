//! cardboard: a container system built for coding agents. A box is quick to put up and take apart, light, and of
//! whatever shape the task needs. The design is in `research/2026-12-27-cardboard/design.md`.
//!
//! What is here so far is what holds a box: the sandbox that shaketable's copies and checks run in, moved here as it
//! was. The layers a box is made of, and the other boundaries, are the stages that follow.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

/// A line to standard output, for a caller that may have closed it: a broken pipe is not a panic.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

pub mod count;
mod kept;
pub mod sandbox;

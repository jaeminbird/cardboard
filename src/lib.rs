//! cardboard: a container system built for coding agents. A box is quick to put up and take apart, light, and of
//! whatever shape the task needs. The design is in `research/2026-12-27-cardboard/design.md`.
//!
//! What is here so far: images, the boxes that stand on them, and what holds a box, which is the sandbox that
//! shaketable's copies and checks run in. Marks, forks and the other boundaries are the stages that follow.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

/// A line to standard output, for a caller that may have closed it: a broken pipe is not a panic.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

pub mod boxes;
pub mod count;
pub mod fetch;
pub mod image;
pub(crate) mod kept;
pub mod sandbox;
pub mod store;

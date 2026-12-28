//! cardboard: a container system built for coding agents. A box is quick to put up and take apart, light, and of
//! whatever shape the task needs. The design is in `docs/design.md`.
//!
//! What is here so far: images, the boxes that stand on them with their marks and forks, and what holds a box: a
//! sandbox of namespaces with a filter on calls, and a gate outside it for hosts, values and requests. The sandbox
//! is a library too (`cardboard::sandbox`), which shaketable's copies and checks run in. The other boundaries are
//! the stages that follow.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

/// A line to standard output, for a caller that may have closed it: a broken pipe is not a panic.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

pub mod agents;
pub mod asking;
pub mod boxes;
pub mod changed;
pub mod count;
pub mod fetch;
pub mod image;
pub(crate) mod kept;
pub mod mcp;
pub mod record;
pub mod sandbox;
pub mod store;
pub(crate) mod together;

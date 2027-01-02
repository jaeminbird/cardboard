//! cardboard: a container system built for coding agents.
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
pub mod near;
pub mod plainly;
pub mod record;
pub mod renamed;
pub mod sandbox;
pub mod signed;
pub mod store;
pub(crate) mod together;

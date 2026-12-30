//! `cardboard`: boxes for coding agents.
#![cfg_attr(not(test), deny(clippy::print_stdout))]

mod command;

use cardboard::{boxes, sandbox};

fn main() {
    let words = sandbox::words().unwrap_or_else(|why| {
        command::wrong(&why);
        std::process::exit(4);
    });
    if let Some((inside, rest)) = words.split_first()
        && inside == "inside"
    {
        std::process::exit(sandbox::inside::dispatch(rest));
    }
    sandbox::keep_files_back();
    std::process::exit(command::run(&words).unwrap_or_else(|e| {
        command::wrong(&e);
        if boxes::lacked() { 3 } else { 4 }
    }));
}

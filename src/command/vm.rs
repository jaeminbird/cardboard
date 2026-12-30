//! `cardboard vm`: the parts of the virtual machine in which a box has a kernel of its own.

use super::*;

/// `cardboard vm pull`: fetches them.
pub fn vm(words: &[String]) -> Result<i32, String> {
    match words {
        [verb] if verb == "pull" => {
            let folder = sandbox::vm::parts::pull(&|line| eprintln!("{line}"))?;
            say(&format!("the parts of a virtual machine are in {}", folder.display()));
            match sandbox::vm::there() {
                Ok(_) => Ok(0),
                Err(why) => Err(format!("they are here, and still no box with a kernel of its own can be held: {why}")),
            }
        }
        _ => Err(write_it_as("vm")),
    }
}

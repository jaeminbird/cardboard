//! What the two sides of a box with a kernel of its own say to each other: frames of a kind, a length and that many bytes.

use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// The guest's port at which a command is asked for, and the one out here at which the guest says that it is up.
pub const COMMANDS: u32 = 1;
pub const UP: u32 = 2;

/// The longest a frame may be. Whoever says a longer one is not listened to any more.
const LONGEST: usize = 4 << 20;

/// How much of a command's input may be on its way before some of it was taken.
pub const AHEAD: usize = 256 << 10;

/// What a frame is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// What to run: a `Plan`.
    Plan = 1,
    /// Bytes for the command's input, and none of them for its end.
    Input,
    /// How many of those were taken: four bytes.
    Took,
    Output,
    Errors,
    /// A signal for the command: four bytes.
    Signal,
    /// The rows and columns of the terminal, two bytes each.
    Size,
    /// How the command ended: an `End`. Said to the guest in place of a plan, it asks for the end of all that runs there, and is
    /// said back once that is so.
    End,
    /// What listens in the sandbox around the machine: four bytes of an address and two of a port for each.
    Listens,
    /// A question for a name and the answer to it, each after four bytes by which the guest knows it.
    Question,
    Answer,
    /// Asks to be told what listens by now, and says that this was done.
    Now,
    /// What the box may have from now on, which is more than it had: a `May`. It is said back once it has that.
    More,
}

impl Kind {
    fn of(byte: u8) -> Option<Kind> {
        use Kind::*;
        [Plan, Input, Took, Output, Errors, Signal, Size, End, Listens, Question, Answer, Now, More]
            .into_iter()
            .find(|kind| *kind as u8 == byte)
    }
}

/// What a box may have.
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct May {
    pub memory_mb: u64,
    pub processes: u64,
    /// Its programs may listen on the ports below 1024 though they are not root's.
    pub low_ports: bool,
}

/// A command for the guest to run.
#[derive(Serialize, Deserialize, Debug)]
pub struct Plan {
    pub command: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The folder it starts in.
    pub from: String,
    pub user: u32,
    pub group: u32,
    /// The rows and columns of its terminal, where it has one.
    pub terminal: Option<(u16, u16)>,
    /// Its output and its errors go to one place, in the order in which it writes them.
    pub one_output: bool,
    /// The box's own name.
    pub host: String,
    /// What it leaves running ends with it, as with a command that has a name; and so it does with one that was told to end.
    pub whole: bool,
    /// For the command the box began with, what the box may have. What this command leaves running ends with it.
    pub first: Option<May>,
}

/// How a command ended.
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct End {
    /// Its exit code, or 128 and the signal that ended it.
    pub code: i32,
    pub over_memory: bool,
    pub over_processes: bool,
}

pub fn say(to: &mut impl Write, kind: Kind, bytes: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(bytes.len() + 5);
    frame.push(kind as u8);
    frame.extend((bytes.len() as u32).to_le_bytes());
    frame.extend(bytes);
    to.write_all(&frame)
}

/// The next frame, or nothing when the other side is gone or says what is not a frame.
pub fn hear(from: &mut impl Read) -> Option<(Kind, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head).ok()?;
    let length = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    let kind = Kind::of(head[0]).filter(|_| length <= LONGEST)?;
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).ok()?;
    Some((kind, bytes))
}

/// The number a frame holds.
pub fn number(bytes: &[u8]) -> Option<u32> {
    bytes.try_into().ok().map(u32::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_heard_as_it_was_said_and_nothing_else_is_taken_for_one() {
        let mut line = vec![];
        say(&mut line, Kind::Output, b"one").unwrap();
        say(&mut line, Kind::Input, b"").unwrap();
        let mut heard = &line[..];
        assert_eq!(hear(&mut heard), Some((Kind::Output, b"one".to_vec())));
        assert_eq!(hear(&mut heard), Some((Kind::Input, vec![])));
        assert_eq!(hear(&mut heard), None);
        assert_eq!(hear(&mut &line[..6]), None, "one that was cut short");
        assert_eq!(hear(&mut &[99, 0, 0, 0, 0][..]), None, "a kind that is not known");
        assert_eq!(hear(&mut &[Kind::Output as u8, 255, 255, 255, 255][..]), None, "longer than a frame may be");
    }
}

//! What a box wrote, shown on a terminal: as text, with nothing in it that the terminal acts on, so that a file can't hide what
//! is in it from whoever reads it.

use std::io::{IsTerminal, Write};

/// The longest beginning of a colour that is waited for to be whole.
const COLOUR_MOST: usize = 32;

/// One of this program's two outputs, for what a box wrote: as it is, unless a terminal shows it.
pub struct Plainly {
    errors: bool,
    a_terminal: bool,
    /// What it prints may have colours, and a line that is written over again is a line of its own.
    printed: bool,
    /// The beginning of a character or of a colour, of which the rest has not come yet.
    begun: Vec<u8>,
}

impl Plainly {
    /// Standard output, for the text of files.
    pub fn of_files() -> Plainly {
        Plainly { errors: false, a_terminal: std::io::stdout().is_terminal(), printed: false, begun: vec![] }
    }

    /// The same for what a command printed.
    pub fn of_a_command() -> Plainly {
        Plainly { printed: true, ..Plainly::of_files() }
    }

    /// Standard error, for what a command printed.
    pub fn on_errors() -> Plainly {
        Plainly { errors: true, a_terminal: std::io::stderr().is_terminal(), printed: true, begun: vec![] }
    }

    /// Writes this, with `last` where nothing comes after it.
    pub fn write(&mut self, bytes: &[u8], last: bool) -> std::io::Result<()> {
        let shown = self.a_terminal.then(|| self.shown(bytes, last));
        let bytes = shown.as_ref().map_or(bytes, String::as_bytes);
        let mut out: Box<dyn Write> = if self.errors { Box::new(std::io::stderr()) } else { Box::new(std::io::stdout()) };
        out.write_all(bytes).and_then(|()| out.flush())
    }

    fn shown(&mut self, bytes: &[u8], all: bool) -> String {
        self.begun.extend(bytes);
        let have = std::mem::take(&mut self.begun);
        let whole = if all { have.len() } else { have.len() - unfinished(&have) };
        self.begun = have[whole..].to_vec();
        let mut shown = String::new();
        for chunk in have[..whole].utf8_chunks() {
            self.adds(chunk.valid(), &mut shown);
            chunk.invalid().iter().for_each(|byte| shown.push_str(&format!("\\x{byte:02x}")));
        }
        shown
    }

    fn adds(&self, mut rest: &str, shown: &mut String) {
        while let Some(c) = rest.chars().next() {
            let colour = if self.printed && c == '\x1b' { colour(rest) } else { None };
            let after = &rest[c.len_utf8()..];
            let took = match c {
                _ if let Some(colour) = colour => {
                    shown.push_str(colour);
                    colour.len()
                }
                '\n' | '\t' => {
                    shown.push(c);
                    1
                }
                '\r' if self.printed && after.starts_with('\n') => 1,
                '\r' if self.printed => {
                    shown.push('\n');
                    1
                }
                _ => {
                    shown.push_str(&crate::record::safe(&rest[..c.len_utf8()]));
                    c.len_utf8()
                }
            };
            rest = &rest[took..];
        }
    }
}

/// The colour that a text begins with, where that is all it is: not one that hides what follows.
fn colour(text: &str) -> Option<&str> {
    let within = text.strip_prefix("\x1b[")?;
    let end = within.find(|c: char| !c.is_ascii_digit() && c != ';').filter(|end| within[*end..].starts_with('m'))?;
    let mut numbers = within[..end].split(';').map(|number| number.parse::<u32>().unwrap_or(0));
    while let Some(number) = numbers.next() {
        match number {
            8 => return None,
            38 | 48 | 58 => match numbers.next() {
                Some(5) => _ = numbers.next(),
                Some(2) => _ = numbers.by_ref().take(3).count(),
                _ => return None,
            },
            _ => {}
        }
    }
    Some(&text[..end + 3])
}

/// How many bytes at the end are the beginning of something of which the rest is still to come.
fn unfinished(bytes: &[u8]) -> usize {
    if bytes.ends_with(b"\r") {
        return 1;
    }
    let from = bytes.len().saturating_sub(COLOUR_MOST);
    if let Some(at) = bytes[from..].iter().rposition(|byte| *byte == 0x1b) {
        let after = &bytes[from + at + 1..];
        let goes_on = after
            .iter()
            .enumerate()
            .all(|(n, byte)| if n == 0 { *byte == b'[' } else { byte.is_ascii_digit() || *byte == b';' });
        if goes_on {
            return bytes.len() - from - at;
        }
    }
    match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_none() => bytes.len() - e.valid_up_to(),
        _ => {
            let begins = |byte: &u8| *byte >= 0xc0;
            let at = bytes.iter().rev().take(3).position(begins).map(|back| bytes.len() - 1 - back);
            at.filter(|at| std::str::from_utf8(&bytes[*at..]).is_err_and(|e| e.error_len().is_none()))
                .map_or(0, |at| bytes.len() - at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(printed: bool, parts: &[&[u8]]) -> String {
        let mut plainly = Plainly { errors: false, a_terminal: true, printed, begun: vec![] };
        let all: String = parts.iter().map(|part| plainly.shown(part, false)).collect();
        all + &plainly.shown(&[], true)
    }

    #[test]
    fn a_terminal_is_told_nothing_but_colours_and_only_by_what_a_command_printed() {
        assert_eq!(shown(false, &[b"a\x1b[31mb\n\tc\x07"]), "a\\u{1b}[31mb\n\tc\\u{7}");
        assert_eq!(shown(true, &[b"a\x1b[1;31mb\x1b[0m"]), "a\x1b[1;31mb\x1b[0m");
        assert_eq!(shown(true, &[b"\x1b[8mx\x1b[2Jy\x1b[1;08m"]), "\\u{1b}[8mx\\u{1b}[2Jy\\u{1b}[1;08m");
        assert_eq!((shown(false, &[b"a\rb\r\n"]), shown(true, &[b"a\rb\r\n"])), ("a\\rb\\r\n".into(), "a\nb\n".into()));
        assert_eq!(shown(false, &["\u{9b}2J\u{202e}".as_bytes()]), "\\u{9b}2J\\u{202e}");
    }

    #[test]
    fn what_comes_in_pieces_is_shown_as_if_it_came_whole() {
        let whole = "\u{e9}\x1b[31m\u{20ac}\r\n\u{1f4e6}\x1b[0m".as_bytes();
        let expected = shown(true, &[whole]);
        for at in 0..whole.len() {
            assert_eq!(shown(true, &[&whole[..at], &whole[at..]]), expected, "cut at {at}");
        }
        assert_eq!(shown(true, &[b"\xff\xe2\x82"]), "\\xff\\xe2\\x82");
        assert_eq!(shown(true, &[b"\x1b[38;5;8mgrey\x1b[38;2;8;8;8;1mx"]), "\x1b[38;5;8mgrey\x1b[38;2;8;8;8;1mx");
    }
}

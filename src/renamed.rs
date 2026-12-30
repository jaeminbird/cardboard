//! What commands and options were called up to 0.1.1. The old names still work, and whoever types one is told the new one.

use serde::{Deserialize, Deserializer};

const COMMANDS: [(&str, &str); 11] = [
    ("make", "create"),
    ("said", "logs"),
    ("asked", "requests"),
    ("take", "unpack"),
    ("with", "config"),
    ("mark", "tape"),
    ("back", "restore"),
    ("forget", "prune"),
    ("drop", "rm"),
    ("changed", "status"),
    ("machine", "doctor"),
];

const OPTIONS: [(&str, &str); 5] = [
    ("--of", "--dir"),
    ("--called", "--name"),
    ("--seconds", "--timeout"),
    ("--answer", "--policy"),
    ("--take", "--unpack"),
];

/// What is said of a command that is two now, where which of them is meant can't be told.
pub fn two_now(verb: &str) -> Option<&'static str> {
    match verb {
        "log" => Some(
            "`log` could mean two things: `cardboard logs BOX` shows what a started command printed, and `cardboard audit \
             BOX` what the box did, from its record",
        ),
        "answer" => Some(
            "`answer` is two commands now: `cardboard approve BOX N [--always]` gives a box what it asks for, and `cardboard \
             deny BOX N` refuses it",
        ),
        _ => None,
    }
}

/// What a command is called now: the short form `in` is `exec`, and an old name is its new one.
pub fn command(verb: &str) -> &str {
    match verb {
        "in" => "exec",
        _ => COMMANDS.iter().find(|(old, _)| *old == verb).map_or(verb, |(_, new)| new),
    }
}

/// An option as it is called now, where it had another name: also one that is written with its value, `--of=DIR`.
fn option(word: &str) -> Option<String> {
    let (option, value) = word.split_once('=').map_or((word, None), |(option, value)| (option, Some(value)));
    let (_, new) = OPTIONS.iter().find(|(old, _)| *old == option)?;
    Some(value.map_or(new.to_string(), |value| format!("{new}={value}")))
}

/// Options that a box or a file keeps, as they are called now.
pub fn kept<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<String>, D::Error> {
    let words = Vec::<String>::deserialize(from)?;
    Ok(words.into_iter().map(|word| option(&word).unwrap_or(word)).collect())
}

/// The words of a command as they are written now, and what is said to whoever wrote old ones.
pub fn words(typed: &[String]) -> (Vec<String>, Option<String>) {
    let Some((verb, rest)) = typed.split_first() else { return (vec![], None) };
    let (mut rest, mut now, mut renamed) = (rest.to_vec(), command(verb).to_string(), vec![]);
    if let ("answer", [_, _, answer]) = (verb.as_str(), &rest[..]) {
        let (its, always) = match answer.as_str() {
            "yes" => ("approve", false),
            "always" => ("approve", true),
            "no" => ("deny", false),
            _ => ("answer", false),
        };
        if its != "answer" {
            now = its.into();
            rest.truncate(2);
            rest.extend(always.then(|| "--always".to_string()));
        }
    }
    if now != *verb && verb != "in" {
        renamed.push((format!("cardboard {verb}"), format!("cardboard {now}")));
    }
    match rest.first_mut() {
        Some(what) if verb == "image" && what == "push" => *what = "ship".into(),
        Some(what) if (verb == "image" || verb == "cache") && what == "drop" => {
            *what = "rm".into();
            renamed.push((format!("cardboard {verb} drop"), format!("cardboard {verb} rm")));
        }
        _ => {}
    }
    if !["tape", "ask"].contains(&now.as_str()) {
        for word in rest.iter_mut().take_while(|word| *word != "--") {
            if let Some(new) = option(word) {
                let name = |word: &str| word.split('=').next().unwrap_or(word).to_string();
                renamed.push((name(word), name(&new)));
                *word = new;
            }
        }
    }
    renamed.dedup();
    let said: Vec<String> = renamed.iter().map(|(old, new)| format!("`{old}` is now `{new}`")).collect();
    rest.insert(0, now);
    (rest, (!said.is_empty()).then(|| said.join(", and ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(typed: &str) -> (String, String) {
        let typed: Vec<String> = typed.split(' ').map(String::from).collect();
        let (words, said) = words(&typed);
        (words.join(" "), said.unwrap_or_default())
    }

    #[test]
    fn old_names_are_read_as_the_new_ones_and_said() {
        assert_eq!(
            now("make a --of=. --image x"),
            (
                "create a --dir=. --image x".into(),
                "`cardboard make` is now `cardboard create`, and `--of` is now `--dir`".into()
            )
        );
        assert_eq!(now("run --of . --take -- tar --of x").0, "run --dir . --unpack -- tar --of x");
        assert_eq!(now("answer a 1 yes").0, "approve a 1");
        assert_eq!(now("answer a 1 always").0, "approve a 1 --always");
        assert_eq!(now("answer a 1 no"), ("deny a 1".into(), "`cardboard answer` is now `cardboard deny`".into()));
        for unclear in
            ["answer a 1", "answer a 1 --always", "answer a 1 no --help", "answer a 1 no more", "answer a 1 maybe"]
        {
            assert_eq!(now(unclear), (unclear.into(), String::new()), "nobody said yes or no");
        }
        assert!(two_now("answer").is_some() && two_now("log").is_some() && two_now("in").is_none());
        assert_eq!(now("image drop x"), ("image rm x".into(), "`cardboard image drop` is now `cardboard image rm`".into()));
        assert_eq!(now("mark a --of old times").0, "tape a --of old times");
    }

    #[test]
    fn a_short_form_and_the_new_names_say_nothing() {
        for (typed, read) in [
            ("in a -- ls", "exec a -- ls"),
            ("image push a b", "image ship a b"),
            ("create a --dir .", "create a --dir ."),
            ("exec a -- make --take", "exec a -- make --take"),
        ] {
            assert_eq!(now(typed), (read.into(), String::new()));
        }
    }
}

//! The rules of this repository that a machine can hold: each one fails with what to do about it.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Every file below a folder of the repository, by its path from the root, with `/` between its parts.
fn files(folder: &str) -> Vec<String> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => walk(&path, found),
                false => found.push(path),
            }
        }
    }
    let mut found = vec![];
    walk(&root().join(folder), &mut found);
    let from_root = |path: &PathBuf| path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/");
    let mut found: Vec<String> = found.iter().map(from_root).collect();
    found.sort();
    found
}

fn sources() -> Vec<String> {
    let mut sources: Vec<String> = files("src").into_iter().filter(|file| file.ends_with(".rs")).collect();
    sources.push("build.rs".to_string());
    sources
}

/// The text of the README and of every document in `docs/`, whose pictures are passed over.
fn documents() -> String {
    let in_docs = files("docs").into_iter().filter(|file| file.ends_with(".md"));
    in_docs.chain(["README.md".to_string()]).map(|file| read(&file)).collect()
}

/// The line comments of a Rust source, each with its line, whether code stands before it on that line, and its text.
fn comments(source: &str) -> Vec<(usize, bool, String)> {
    let text: Vec<char> = source.chars().collect();
    let starts = |at: usize, word: &str| text[at..].iter().take(word.len()).copied().eq(word.chars());
    let named = |at: usize| at > 0 && (text[at - 1].is_alphanumeric() || text[at - 1] == '_');
    let (mut found, mut at, mut line, mut code_on_line) = (vec![], 0, 1, false);
    while at < text.len() {
        let c = text[at];
        if c == '\n' {
            (line, code_on_line, at) = (line + 1, false, at + 1);
        } else if starts(at, "//") {
            let end = text[at..].iter().position(|c| *c == '\n').map_or(text.len(), |n| at + n);
            found.push((line, code_on_line, text[at..end].iter().collect()));
            at = end;
        } else if starts(at, "/*") {
            let mut depth = 1;
            at += 2;
            while at < text.len() && depth > 0 {
                (depth, at) = match () {
                    () if starts(at, "/*") => (depth + 1, at + 2),
                    () if starts(at, "*/") => (depth - 1, at + 2),
                    () => (depth, at + 1),
                };
                line += usize::from(at <= text.len() && text[at - 1] == '\n');
            }
            found.push((line, true, "/* a block comment */".to_string()));
        } else if (starts(at, "r\"") || starts(at, "r#") || starts(at, "br\"") || starts(at, "br#")) && !named(at) {
            let open = at + text[at..].iter().position(|c| *c == '"').unwrap_or(0);
            let hashes = text[at..open].iter().filter(|c| **c == '#').count();
            let close: Vec<char> = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
            let mut end = open + 1;
            while end < text.len() && text[end..].iter().take(close.len()).ne(close.iter()) {
                end += 1;
            }
            line += text[at..end].iter().filter(|c| **c == '\n').count();
            (at, code_on_line) = (end + close.len(), true);
        } else if c == '"' {
            at += 1;
            while at < text.len() && text[at] != '"' {
                line += usize::from(text[at] == '\n');
                at += if text[at] == '\\' { 2 } else { 1 };
            }
            (at, code_on_line) = (at + 1, true);
        } else if c == '\'' && char_ends(&text, at).is_some() {
            (at, code_on_line) = (char_ends(&text, at).unwrap_or(at + 1), true);
        } else {
            code_on_line |= !c.is_whitespace();
            at += 1;
        }
    }
    found
}

/// Where a character between two `'` ends, when that is what begins here and not the name of a lifetime.
fn char_ends(text: &[char], at: usize) -> Option<usize> {
    match text.get(at + 1..at + 4)? {
        ['\\', ..] => text[at + 2..].iter().take(12).position(|c| *c == '\'').filter(|n| *n > 0).map(|n| at + 3 + n),
        [c, '\'', ..] if *c != '\'' && *c != '\n' => Some(at + 3),
        _ => None,
    }
}

fn is_doc(comment: &str) -> bool {
    (comment.starts_with("///") && !comment.starts_with("////")) || comment.starts_with("//!")
}

#[test]
fn the_only_comment_in_the_program_says_why_unsafe_code_is_sound() {
    let mut wrong = vec![];
    for file in sources() {
        let (mut last, mut sound) = (0, false);
        for (line, after_code, comment) in comments(&read(&file)) {
            if is_doc(&comment) {
                continue;
            }
            sound = !after_code && (comment.starts_with("// SAFETY:") || (sound && line == last + 1));
            last = line;
            if !sound {
                wrong.push(format!("{file}:{line}: {comment}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} in the program. A comment is checked by nothing and stays when the code changes: say it in the code, \
         by a name, a type, an assertion or a test, and put what a reader of the design needs into docs/. The one \
         comment that stays is `// SAFETY:` above unsafe code.\n{}",
        cardboard::count::of(wrong.len(), "comment"),
        wrong.join("\n")
    );
}

/// The doc comments of a source, each as where it begins and its lines.
fn doc_comments(source: &str) -> Vec<(usize, Vec<String>)> {
    let mut found: Vec<(usize, Vec<String>)> = vec![];
    let mut last = 0;
    for (line, _, comment) in comments(source).into_iter().filter(|(.., comment)| is_doc(comment)) {
        match found.last_mut() {
            Some((_, lines)) if line == last + 1 => lines.push(comment),
            _ => found.push((line, vec![comment])),
        }
        last = line;
    }
    found
}

#[test]
fn a_doc_comment_says_what_a_thing_is_in_three_lines_at_most() {
    let mut wrong = vec![];
    for file in sources() {
        for (began, lines) in doc_comments(&read(&file)) {
            // When unsafe code may be called is said under a heading of its own, which is no part of the sentence.
            let safety = lines.iter().position(|line| line.contains("# Safety")).unwrap_or(lines.len());
            let sentence = lines[..safety].iter().rev().skip_while(|line| line.trim().len() == 3).count();
            if sentence > 3 {
                wrong.push(format!("{file}:{began}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "A doc comment says what a thing is, in one sentence of three lines at most: not how it came about, and \
         not why something else was not done. These are longer:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn nothing_is_left_to_be_done_later_in_the_program() {
    let marks = [["TO", "DO"].concat(), ["FIX", "ME"].concat(), ["XX", "X"].concat(), ["HA", "CK"].concat()];
    let mut wrong = vec![];
    for file in sources().into_iter().chain(files("tests").into_iter().filter(|file| file.ends_with(".rs"))) {
        for (n, line) in read(&file).lines().enumerate() {
            if marks.iter().any(|mark| line.contains(mark.as_str())) {
                wrong.push(format!("{file}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "Do it, or leave it out and say so in the pull request:\n{}", wrong.join("\n"));
}

/// The text files of the repository that are its own: not what is built, and not what `.gitignore` names.
fn written() -> Vec<String> {
    let ignored: Vec<String> = read(".gitignore")
        .lines()
        .map(|line| line.trim().trim_matches('/').to_string())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let kinds = [".rs", ".md", ".toml", ".yml", ".yaml", ".sh", ".py", ".json", ".lock"];
    files("")
        .into_iter()
        .filter(|file| !file.starts_with(".git/") && !file.starts_with("target/"))
        .filter(|file| !ignored.iter().any(|name| file == name || file.starts_with(&format!("{name}/"))))
        .filter(|file| kinds.iter().any(|kind| file.ends_with(kind)))
        .collect()
}

#[test]
fn no_file_has_an_emoji_in_it() {
    let emoji = |c: char| matches!(u32::from(c), 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2300..=0x23FF | 0x2B00..=0x2BFF | 0xFE0F | 0x200D);
    let mut wrong = vec![];
    for file in written() {
        let Ok(text) = fs::read_to_string(root().join(&file)) else { continue };
        for (n, line) in text.lines().enumerate() {
            if line.chars().any(emoji) {
                wrong.push(format!("{file}:{}", n + 1));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "Plain words in place of an emoji (Done, Note:, Warning:), in code, documents and messages alike:\n{}",
        wrong.join("\n")
    );
}

/// The file that holds the usage text.
const USAGE: &str = "src/command/usage.rs";

/// What stands in the program between a line that begins with `start` and the first `end` after it.
fn between(text: &str, start: &str, end: &str) -> String {
    let from = text.find(start).unwrap_or_else(|| panic!("nothing begins with `{start}`"));
    let rest = &text[from + start.len()..];
    rest[..rest.find(end).unwrap_or(rest.len())].to_string()
}

/// The options in a text: `--` and a word, with no letter or dash before them.
fn options(text: &str) -> Vec<String> {
    let mut found = vec![];
    for (at, _) in text.match_indices("--") {
        let before = text[..at].chars().next_back();
        let word: String = text[at + 2..].chars().take_while(|c| c.is_ascii_lowercase() || *c == '-').collect();
        let begins = word.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        if begins && !before.is_some_and(|c| c.is_alphanumeric() || c == '-') {
            found.push(format!("--{}", word.trim_end_matches('-')));
        }
    }
    found.sort();
    found.dedup();
    found
}

#[test]
fn an_option_is_in_the_usage_text_in_a_document_and_in_the_changelog() {
    let program: String = files("src/command").iter().map(|file| read(file)).collect();
    let usage = between(&read(USAGE), "const USAGE: &str = \"", "\";");
    let documents = documents();
    let changelog = read("CHANGELOG.md");
    let mut wrong = vec![];
    for (at, _) in program.match_indices("\"--") {
        let option: String = program[at + 1..].chars().take_while(|c| *c != '"').collect();
        let read_as_one = program[at + 1 + option.len() + 1..].trim_start().starts_with(['=', '|']);
        let is_one = option.len() > 2 && option[2..].chars().all(|c| c.is_ascii_lowercase() || c == '-');
        if read_as_one && is_one && !options(&usage).contains(&option) {
            wrong.push(format!("{option} is read in src/command/ and is not in the usage text in {USAGE}"));
        }
    }
    for option in options(&usage) {
        for (place, text) in [("README.md or a file in docs/", &documents), ("CHANGELOG.md", &changelog)] {
            if !options(text).contains(&option) {
                wrong.push(format!("{option} is in the usage text and not in {place}"));
            }
        }
    }
    wrong.dedup();
    assert!(wrong.is_empty(), "An option changes three places together:\n{}", wrong.join("\n"));
}

#[test]
fn a_command_is_in_a_document_and_in_the_changelog() {
    let usage = between(&read(USAGE), "const USAGE: &str = \"", "\";");
    let documents = documents();
    let changelog = read("CHANGELOG.md");
    let mut commands: Vec<&str> =
        usage.lines().filter_map(|line| line.strip_prefix("  cardboard ")?.split_whitespace().next()).collect();
    commands.dedup();
    assert!(commands.len() > 10, "the usage text names its commands as `  cardboard NAME`: {commands:?}");
    let mut wrong = vec![];
    for command in commands {
        for (place, text) in [("README.md or a file in docs/", &documents), ("CHANGELOG.md", &changelog)] {
            if !text.contains(&format!("cardboard {command}")) && !text.contains(&format!("`{command}`")) {
                wrong.push(format!("`cardboard {command}` is in the usage text and not in {place}"));
            }
        }
    }
    assert!(wrong.is_empty(), "A command changes three places together:\n{}", wrong.join("\n"));
}

#[test]
fn there_are_six_dependencies() {
    let manifest = read("Cargo.toml");
    let section = between(&manifest, "[dependencies]\n", "\n[");
    let named: Vec<&str> = section
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
        .collect();
    assert_eq!(
        named.len(),
        6,
        "No new dependency unless it saves more than it costs. There were six: {named:?}. Where one more is worth it, \
         say why in the pull request and change the number here"
    );
}

#[test]
fn the_layout_in_agents_md_names_every_file_of_the_program() {
    let layout = read("AGENTS.md");
    let missing: Vec<String> = sources().into_iter().filter(|file| !layout.contains(file.as_str())).collect();
    assert!(
        missing.is_empty(),
        "AGENTS.md has a line for each file of the program, which says what the file is for. These have none:\n{}",
        missing.join("\n")
    );
}

/// The program without what comes after the first test of a file, and without its doc comments.
fn program() -> String {
    let of_the_program = |file: &String| {
        let text = read(file);
        let own = text
            .split("#[cfg(test)]\nmod tests")
            .next()
            .and_then(|own| own.split("#[test]").next())
            .unwrap_or_default()
            .to_string();
        own.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    };
    files("src").iter().filter(|file| file.ends_with(".rs")).map(of_the_program).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_function_has_a_caller() {
    let program = program();
    let words: Vec<&str> =
        program.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|word| !word.is_empty()).collect();
    let mut wrong = vec![];
    let defined: Vec<&str> = words.windows(2).filter(|two| two[0] == "fn").map(|two| two[1]).collect();
    for name in &defined {
        let written = words.iter().filter(|word| *word == name).count();
        let called_by_the_language = ["main", "eq", "drop", "fmt"].contains(name);
        if written <= defined.iter().filter(|other| *other == name).count() && !called_by_the_language {
            wrong.push(*name);
        }
    }
    assert!(
        wrong.is_empty(),
        "Nothing in the program calls these, which the compiler does not say of what is `pub`. Take them out, and what \
         only they used:\n{}",
        wrong.join("\n")
    );
}

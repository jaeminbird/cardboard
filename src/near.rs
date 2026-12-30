//! The name that somebody may have meant who wrote one that is not there.

/// How many letters have to be added, left out, changed or swapped with the next to make one word of another.
fn apart(one: &str, other: &str) -> usize {
    let (one, other): (Vec<char>, Vec<char>) = (one.chars().collect(), other.chars().collect());
    let mut rows = vec![(0..=other.len()).collect::<Vec<usize>>()];
    for i in 1..=one.len() {
        let mut row = vec![i];
        for j in 1..=other.len() {
            let changed = rows[i - 1][j - 1] + usize::from(one[i - 1] != other[j - 1]);
            let mut least = changed.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && one[i - 1] == other[j - 2] && one[i - 2] == other[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[one.len()][other.len()]
}

/// The one among these that is nearest to a word, where one is near enough to be what was meant: a letter or two away,
/// by the word's length, or what the word is the beginning of.
pub fn of<'a>(word: &str, among: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let bare = word.trim_start_matches('-');
    let most = (bare.chars().count() / 3).clamp(1, 2);
    let far = |other: &str| match bare.len() >= 3 && other.trim_start_matches('-').starts_with(bare) {
        true => 1,
        false => apart(word, other),
    };
    let near = among.into_iter().filter(|other| *other != word).map(|other| (far(other), other));
    near.filter(|(far, _)| bare.len() > 1 && *far <= most).min_by_key(|(far, _)| *far).map(|(_, other)| other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_was_written_wrong_finds_the_one_that_was_meant() {
        let options = ["--memory", "--processes", "--env", "--allow", "--answer", "--ask"];
        for (written, meant) in [
            ("--memroy", Some("--memory")),
            ("--mem", Some("--memory")),
            ("--proceses", Some("--processes")),
            ("--alow", Some("--allow")),
            ("--envs", Some("--env")),
            ("--colour", None),
            ("--ask", None),
            ("--", None),
            ("-", None),
            ("", None),
        ] {
            assert_eq!(of(written, options), meant, "{written}");
        }
        let commands = ["mark", "make", "list", "log", "back"];
        assert_eq!((of("lst", commands), of("mrak", commands), of("lock", commands)), (Some("list"), Some("mark"), None));
        assert_eq!(of("x", ["a", "b"]), None);
    }
}

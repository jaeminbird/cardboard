//! A number with its noun, which stands in the singular when there is one of it: `1 file`, `2 files`, `0 files`.

pub fn of(n: usize, one: &str) -> String {
    let noun = match (n, one.strip_suffix('y').filter(|stem| !stem.ends_with(['a', 'e', 'o', 'u']))) {
        (1, _) => one.to_string(),
        (_, Some(stem)) => format!("{stem}ies"),
        _ if one.ends_with(['s', 'x']) => format!("{one}es"),
        _ => format!("{one}s"),
    };
    format!("{n} {noun}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_of_a_thing_is_not_many() {
        let said = [
            super::of(1, "copy"),
            super::of(2, "copy"),
            super::of(0, "process"),
            super::of(1, "input"),
            super::of(3, "file"),
            super::of(2, "box"),
        ];
        assert_eq!(said, ["1 copy", "2 copies", "0 processes", "1 input", "3 files", "2 boxes"]);
    }
}

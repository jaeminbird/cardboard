//! `cardboard completions`: what a shell offers when Tab is pressed.

use super::*;

/// What a shell reads once, when it starts. Each asks this program for the words that may come next.
const BASH: &str = r#"_cardboard() {
    local IFS=$'\n' word="${COMP_WORDS[COMP_CWORD]}" said
    local line="${COMP_LINE:0:COMP_POINT}"
    local typed="${line##*[[:space:]]}"
    local -a before
    IFS=$' \t\n' read -r -a before <<< "${line%"$typed"}"
    said=$(cardboard completions words -- "${before[@]:1}" "$typed" 2> /dev/null)
    if [ "$said" = ":files" ]; then
        compopt -o filenames 2> /dev/null
        mapfile -t COMPREPLY < <(compgen -f -- "$word")
        return
    fi
    COMPREPLY=($(compgen -W "$said" -- "$typed"))
    if [[ $typed == *:* && $COMP_WORDBREAKS == *:* ]]; then
        COMPREPLY=("${COMPREPLY[@]#"${typed%"${typed##*:}"}"}")
    fi
}
complete -F _cardboard cardboard
"#;
const ZSH: &str = r#"#compdef cardboard
_cardboard() {
    local -a said
    said=("${(@f)$(cardboard completions words -- "${(@)words[2,CURRENT]}" 2> /dev/null)}")
    if [[ "$said[1]" == ":files" ]]; then
        _files
    else
        said=(${said:#})
        (( $#said )) && compadd -a said
    fi
}
compdef _cardboard cardboard
"#;
const FISH: &str = r#"function __cardboard_words
    set -l before (commandline -opc)
    set -l typed (commandline -ct)
    set -l said (cardboard completions words -- $before[2..-1] "$typed" 2> /dev/null)
    if test "$said" = ":files"
        __fish_complete_path "$typed"
    else
        printf '%s\n' $said
    end
end
complete -c cardboard -f -a '(__cardboard_words)'
"#;

/// What stands for the names of files, which the shell knows better.
const FILES: &str = ":files";

/// `cardboard completions SHELL`: what that shell is to read. With `words`, what may come next after what was typed.
pub fn completions(words: &[String]) -> Result<i32, String> {
    match words {
        [shell] if shell == "bash" => say(BASH.trim_end()),
        [shell] if shell == "zsh" => say(ZSH.trim_end()),
        [shell] if shell == "fish" => say(FISH.trim_end()),
        [what, dashes, typed @ ..] if what == "words" && dashes == "--" => {
            next(typed).iter().filter(|word| !word.is_empty()).for_each(|word| say(word));
        }
        _ => return Err(write_it_as("completions")),
    }
    Ok(0)
}

/// The names of boxes that somebody created to stay.
fn of_boxes() -> Vec<String> {
    let all = boxes::all().unwrap_or_default().into_iter().map(|found| found.name);
    all.filter(|name| boxes::passing(name).is_none()).collect()
}

fn of_images() -> Vec<String> {
    image::all().unwrap_or_default().into_iter().map(|image| image.name).collect()
}

fn these(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

/// The words that may stand where the last of these is being typed.
fn next(typed: &[String]) -> Vec<String> {
    let Some((now, before)) = typed.split_last() else { return vec![] };
    let before = &renamed::words(before).0[..];
    let Some((verb, rest)) = before.split_first() else {
        let mut all: Vec<String> = usage::commands().map(String::from).collect();
        all.dedup();
        return all;
    };
    if rest.iter().any(|word| word == "--") {
        return these(&[FILES]);
    }
    if let Some(option) = rest.last().filter(|word| word.starts_with("--") && usage::takes_a_value(word)) {
        return match option.as_str() {
            "--image" => of_images(),
            "--from-box" => of_boxes(),
            "--cache" => boxes::KNOWN_CACHES.iter().map(|(name, _)| name.to_string()).collect(),
            "--boundary" if rest.iter().any(|word| word == "config") => {
                these(&[boxes::STRONGEST, boxes::VM, boxes::NAMESPACES])
            }
            "--boundary" => these(&[boxes::STRONGEST, boxes::VM, boxes::NAMESPACES, boxes::LANDLOCK]),
            "--agent" if !now.contains(['/', '.']) => these(&agents::KNOWN.map(|(name, _)| name)),
            "--agent" | "--dir" | "--to" | "--tool" | "--hide" | "--from" | "--file" | "--records" | "--signed-by" => {
                these(&[FILES])
            }
            _ => vec![],
        };
    }
    if now.starts_with('-') {
        let mut all = usage::options(verb);
        all.sort();
        all.dedup();
        return all;
    }
    let mut is_a_value = false;
    let plain: Vec<&String> = rest
        .iter()
        .filter(|word| {
            let is = !is_a_value && !word.starts_with('-');
            is_a_value = !is_a_value && usage::takes_a_value(word);
            is
        })
        .collect();
    match (verb.as_str(), plain.as_slice()) {
        ("help", []) => next(&typed[..1]),
        ("completions", []) => these(&["bash", "zsh", "fish"]),
        ("image", []) => these(&["add", "list", "pull", "rm", "save", "ship"]),
        ("image", [what]) if ["push", "save", "ship"].contains(&what.as_str()) => of_images(),
        ("image", [what, named @ ..]) if ["drop", "rm"].contains(&what.as_str()) => {
            of_images().into_iter().filter(|name| !named.contains(&name)).collect()
        }
        ("cache", []) => these(&["add", "list", "rm"]),
        ("cache", [what]) if ["drop", "rm"].contains(&what.as_str()) => {
            boxes::caches().unwrap_or_default().into_iter().map(|cache| cache.name).collect()
        }
        ("cache", [what]) if what.as_str() == "add" => {
            boxes::KNOWN_CACHES.iter().map(|(name, _)| name.to_string()).collect()
        }
        ("rm" | "usage", named) => of_boxes().into_iter().filter(|name| !named.contains(&name)).collect(),
        ("logs" | "stop", [name]) => boxes::called(name),
        ("restore" | "prune", [name]) | ("status" | "diff" | "unpack", [name] | [name, _]) => {
            let marks = boxes::marks(name).unwrap_or_default();
            marks.iter().filter_map(|mark| mark["n"].as_u64()).map(|n| n.to_string()).collect()
        }
        ("approve" | "deny", [name]) => {
            let asked = boxes::requests(name).unwrap_or_default();
            asked.iter().filter_map(|asking| asking["n"].as_u64()).map(|n| n.to_string()).collect()
        }
        ("vm", []) => these(&["pull"]),
        ("create" | "run" | "list" | "disk" | "doctor" | "mcp" | "vm", _) => vec![],
        (_, []) if how(verb).contains(" BOX") => of_boxes(),
        _ => vec![],
    }
}

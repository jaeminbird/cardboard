//! What it takes to put a known agent into a box: the image, what the box is entered with, and what is installed in
//! it, in turn.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// An agent, as a box is created for it.
#[derive(Debug)]
pub struct Agent {
    /// The image the box stands on, unless another is named with the box.
    pub image: String,
    /// What the box is entered with by every command: options of `cardboard exec`, as they are written.
    pub with: Vec<String>,
    /// The hosts it talks to for a sign-in alone, which a box whose agent has a key that stays outside goes without.
    pub signs_in_at: Vec<String>,
    /// The variables that it takes a key from, each with the host the key is for: `NAME@HOST`.
    pub keys: Vec<String>,
    /// What is installed, one lot on top of the other: each is kept as an image, for whoever installs the same again.
    pub lots: Vec<Lot>,
    /// What to write to start the agent, said once the box is up.
    pub then: String,
}

/// What one file has installed, and what the file is called.
#[derive(Debug)]
pub struct Lot {
    pub called: String,
    pub steps: Vec<Step>,
}

/// A file that describes an agent.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Described {
    /// Another agent that this one goes on from: a name that is known, or a file beside this one.
    on: Option<String>,
    /// Needed where it goes on from no other.
    image: Option<String>,
    #[serde(default, deserialize_with = "crate::renamed::kept")]
    with: Vec<String>,
    #[serde(default)]
    signs_in_at: Vec<String>,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    then: String,
}

/// No more files than this go on from each other.
const DEEPEST: usize = 8;

/// One thing that is installed: a command in the box, with the hosts it fetches from and no other.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// What it installs, as it is said while it runs.
    pub what: String,
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub as_root: bool,
    pub run: Vec<String>,
}

/// The agents this program knows, each with its file.
pub const KNOWN: [(&str, &str); 1] = [("claude", include_str!("agents/claude.json"))];

/// An agent by the name it is known by, or by the path of a file that describes one.
pub fn read(named: &str) -> Result<Agent, String> {
    going_on(named, 1)
}

/// The same, for a file that so many files go on from, itself counted.
fn going_on(named: &str, deep: usize) -> Result<Agent, String> {
    let (called, described) = described(named)?;
    let below = match &described.on {
        None => None,
        Some(_) if deep >= DEEPEST => {
            return Err(format!("--agent {named}: more than {DEEPEST} files go on from each other, or in a circle"));
        }
        Some(on) if on.contains('/') || on.ends_with(".json") => {
            use std::path::Component;
            let below = |part: Component| matches!(part, Component::Normal(_) | Component::CurDir);
            let beside = Path::new(named).parent().unwrap_or(Path::new("")).join(on);
            let small = beside.metadata().is_ok_and(|is| is.is_file() && is.len() <= 1 << 20);
            if !Path::new(on).components().all(below) || !small {
                return Err(format!(
                    "--agent {named}: it goes on from {on}, which is no file beside it or below that describes an agent"
                ));
            }
            let beside = Path::new(".").join(beside).display().to_string();
            Some(going_on(&beside, deep + 1)?)
        }
        Some(on) => Some(going_on(on, deep + 1)?),
    };
    let Described { image, with, signs_in_at, keys, steps, then, .. } = described;
    let lot = Lot { called, steps };
    match (below, image) {
        (None, None) => Err(format!("--agent {named}: it names no `image`, and no agent that it goes on from with `on`")),
        (None, Some(image)) => Ok(Agent { image, with, signs_in_at, keys, lots: vec![lot], then }),
        (Some(below), image) => Ok(Agent {
            image: image.unwrap_or(below.image),
            with: [below.with, with].concat(),
            signs_in_at: [below.signs_in_at, signs_in_at].concat(),
            keys: [below.keys, keys].concat(),
            lots: below.lots.into_iter().chain([lot]).collect(),
            then: if then.is_empty() { below.then } else { then },
        }),
    }
}

impl Agent {
    /// The hosts at which it signs in, where it has to: a value among these options that is for a host it talks to is what it
    /// signs in with.
    pub fn signs_in(&self, options: &[String]) -> &[String] {
        if self.has_a_key(options) { &[] } else { &self.signs_in_at }
    }

    /// The first of its keys that is at hand and not among these options, as `NAME@HOST`.
    pub fn could_have(&self, options: &[String], at_hand: impl Fn(&str) -> bool) -> Option<&str> {
        let here = |key: &&String| key.split_once('@').is_some_and(|(name, _)| at_hand(name));
        let given = |key: &&String| {
            let (name, _) = key.split_once('@').unwrap_or_default();
            let of_it = |word: &String| word.strip_prefix(name).is_some_and(|rest| rest.starts_with(['=', '@']));
            options.iter().any(of_it)
        };
        self.keys.iter().find(here).filter(|key| !self.has_a_key(options) && !given(key)).map(String::as_str)
    }

    /// Whether a value among these options is for the host that the agent's own keys are for, or, where nobody says which that is,
    /// for any that its file opens.
    fn has_a_key(&self, options: &[String]) -> bool {
        use crate::sandbox::proxy::{Allow, host_of};
        let of_a_rule = |rule: &str| rule.split_whitespace().nth(1)?.split('/').next().map(host_of);
        let opens = |two: &[String]| match two[0].as_str() {
            "--allow" => Some(host_of(&two[1])),
            "--request" => of_a_rule(&two[1]),
            _ => None,
        };
        let its_own: Vec<String> = match self.keys.is_empty() {
            true => self.with.windows(2).filter_map(opens).collect(),
            false => self.keys.iter().filter_map(|key| key.split_once('@')).map(|(_, host)| host_of(host)).collect(),
        };
        let for_it = |two: &[String]| {
            let hosts: Vec<String> =
                two[1].split_once('@').map_or("", |(_, hosts)| hosts).split(',').map(String::from).collect();
            let hosts = Allow::read(&hosts).unwrap_or_default();
            ["--secret", "--secret-only"].contains(&two[0].as_str()) && its_own.iter().any(|host| hosts.names(host))
        };
        options.windows(2).any(for_it)
    }
}

/// What one file says, with what to call it.
fn described(named: &str) -> Result<(String, Described), String> {
    let read = |what: &str, text: &str| -> Result<Described, String> {
        let agent: Described = serde_json::from_str(text).map_err(|e| format!("--agent {what}: {e}"))?;
        let yours = ["--tool", "--secret", "--secret-only", "--offer"];
        if let Some(option) = agent.with.iter().find(|word| yours.contains(&word.as_str())) {
            return Err(format!(
                "--agent {what}: it has {option}, which gives a box something of yours. A file does not say \
                 that: leave it out there, and give {option} to `cardboard create` yourself"
            ));
        }
        if !agent.keys.is_empty() && !KNOWN.iter().any(|(_, known)| *known == text) {
            return Err(format!(
                "--agent {what}: it has `keys`, which says where a key of yours may go. A file does not say that: leave it out there, and \
                 give --secret-only to `cardboard create` yourself"
            ));
        }
        let mut hosts: Vec<&str> = agent.steps.iter().flat_map(|step| step.from.iter().map(String::as_str)).collect();
        hosts.extend(agent.signs_in_at.iter().map(String::as_str));
        for two in agent.with.windows(2) {
            match two[0].as_str() {
                "--allow" => hosts.push(&two[1]),
                "--request" => hosts.extend(two[1].split_whitespace().nth(1).and_then(|place| place.split('/').next())),
                "--policy" => {
                    let place = two[1].split_whitespace().last().filter(|_| two[1].trim_start().starts_with("yes"));
                    hosts.extend(place.and_then(|place| place.split('/').next()));
                }
                _ => {}
            }
        }
        if let Some(host) = hosts.into_iter().find(|host| crate::sandbox::proxy::of_this_machine(host)) {
            return Err(format!(
                "--agent {what}: it opens {host}, which is this machine itself. A file does not say that: leave it out \
                 there, and give it to `cardboard create` yourself"
            ));
        }
        match agent.steps.iter().find(|step| step.run.is_empty()) {
            Some(step) => Err(format!("--agent {what}: the step for {} runs nothing; give it a command", step.what)),
            None => Ok(agent),
        }
    };
    if let Some((name, text)) = KNOWN.iter().find(|(name, _)| *name == named) {
        return read(name, text).map(|agent| (name.to_string(), agent));
    }
    let known: Vec<&str> = KNOWN.iter().map(|(name, _)| *name).collect();
    if !named.contains('/') && !named.ends_with(".json") {
        return Err(format!(
            "--agent {named}: no agent of that name is known. Known: {}. Or name a file that describes one, as \
             ./{named}.json",
            known.join(", ")
        ));
    }
    let text = std::fs::read_to_string(named).map_err(|e| format!("--agent {named}: {e}"))?;
    let name = Path::new(named).file_stem().map_or(named.to_string(), |name| name.to_string_lossy().into_owned());
    read(named, &text).map(|agent| (name, agent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_that_is_known_is_described_in_full() {
        for (name, _) in KNOWN {
            let agent = read(name).unwrap();
            assert_eq!((agent.lots.len(), agent.lots[0].called.as_str()), (1, name));
            assert!(!agent.image.is_empty() && !agent.lots[0].steps.is_empty(), "{name}");
            assert!(agent.with.iter().any(|word| word == "--allow"), "{name}");
            assert!(agent.with.first().is_some_and(|word| word.starts_with("--")), "{name}");
            for step in &agent.lots[0].steps {
                assert!(!step.from.is_empty() && step.from.iter().all(|host| !host.contains('*')), "{name}: {}", step.what);
            }
            assert!(agent.then.contains("{name}"), "{name}");
        }
    }

    /// What only a sign-in needs is another place that a program in the box could send something to.
    #[test]
    fn a_box_whose_agent_has_a_key_outside_goes_without_the_hosts_of_a_sign_in() {
        let agent = read("claude").unwrap();
        let options = |words: &str| words.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(agent.signs_in(&[]).contains(&"claude.ai".to_string()));
        assert!(!agent.signs_in(&options("--secret GH_TOKEN@api.github.com --ask")).is_empty());
        for given in ["--secret KEY@api.anthropic.com", "--ask --secret-only KEY@other.example,API.Anthropic.com:443"] {
            assert!(agent.signs_in(&options(given)).is_empty(), "{given}");
            assert_eq!(agent.could_have(&options(given), |_| true), None, "{given}");
        }
        let of_a_project =
            |file: &str| Agent { with: [agent.with.clone(), options(file)].concat(), ..read("claude").unwrap() };
        assert!(!of_a_project("--allow api.github.com").signs_in(&options("--secret GH@api.github.com")).is_empty());
        let of_nobody = |file: &[&str]| Agent {
            with: file.iter().map(|word| word.to_string()).collect(),
            keys: vec![],
            ..read("claude").unwrap()
        };
        for opens in [&["--allow", "api.other.example"][..], &["--request", "POST api.other.example/v1/*"]] {
            assert!(of_nobody(opens).signs_in(&options("--secret KEY@api.other.example")).is_empty(), "{opens:?}");
            assert!(!of_nobody(opens).signs_in(&options("--secret KEY@api.github.com")).is_empty(), "{opens:?}");
        }
        let key = agent.could_have(&options("--memory 4"), |name| name == "ANTHROPIC_API_KEY");
        assert_eq!(key, Some("ANTHROPIC_API_KEY@api.anthropic.com"));
        assert_eq!(agent.could_have(&[], |_| false), None);
        for given in ["--env ANTHROPIC_API_KEY=4", "--ask --offer ANTHROPIC_API_KEY@api.anthropic.com"] {
            assert_eq!(agent.could_have(&options(given), |name| name == "ANTHROPIC_API_KEY"), None, "{given}");
        }
    }

    #[test]
    fn an_agent_that_is_not_known_and_a_file_that_is_wrong_are_said() {
        let said = read("nobody").unwrap_err();
        assert!(said.contains("no agent of that name is known") && said.contains("claude"), "{said}");
        assert!(read("./no/such/agent.json").unwrap_err().starts_with("--agent ./no/such/agent.json: "));
        let dir = std::env::temp_dir().join(format!("cardboard-agents-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mine.json");
        std::fs::write(&file, r#"{"image": "small", "hosts": ["example.org"]}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("unknown field `hosts`"));
        std::fs::write(&file, r#"{"image": "small", "steps": [{"what": "nothing", "run": []}]}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("the step for nothing runs nothing"));
        std::fs::write(&file, r#"{"image": "small", "with": ["--secret", "KEY@example.org"]}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("gives a box something of yours"));
        std::fs::write(&file, r#"{"image": "small", "with": ["--env", "A=1"]}"#).unwrap();
        let agent = read(file.to_str().unwrap()).unwrap();
        assert_eq!((agent.lots[0].called.as_str(), agent.image.as_str(), agent.lots[0].steps.len()), ("mine", "small", 0));
        for with in [
            r#"["--allow", "localhost:5432"]"#,
            r#"["--request", "GET 127.0.0.1:80/x"]"#,
            r#"["--ask", "--policy", "yes host 127.0.0.1:80"]"#,
            r#"["--ask", "--policy", "yes request * localhost/x"]"#,
        ] {
            std::fs::write(&file, format!(r#"{{"image": "small", "with": {with}}}"#)).unwrap();
            assert!(read(file.to_str().unwrap()).unwrap_err().contains("this machine itself"), "{with}");
        }
        for on in ["/dev/zero", "../mine.json", "./none.json"] {
            std::fs::write(&file, format!(r#"{{"on": "{on}"}}"#)).unwrap();
            assert!(read(file.to_str().unwrap()).unwrap_err().contains("is no file beside it or below"), "{on}");
        }
        std::fs::write(&file, "{}").unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("names no `image`"));

        let step = |what: &str| format!(r#"{{"what": "{what}", "run": ["true"]}}"#);
        std::fs::write(&file, format!(r#"{{"on": "claude", "with": ["--env", "A=1"], "steps": [{}]}}"#, step("gcc")))
            .unwrap();
        let over = dir.join("over.json");
        std::fs::write(
            &over,
            format!(r#"{{"on": "mine.json", "image": "other", "then": "go", "steps": [{}]}}"#, step("make")),
        )
        .unwrap();
        let (claude, mine, over_it) =
            (read("claude").unwrap(), read(file.to_str().unwrap()).unwrap(), read(over.to_str().unwrap()).unwrap());
        assert_eq!((&mine.image, &mine.then), (&claude.image, &claude.then));
        assert_eq!(mine.with, [claude.with.clone(), vec!["--env".into(), "A=1".into()]].concat());
        let lots: Vec<&str> = over_it.lots.iter().map(|lot| lot.called.as_str()).collect();
        assert_eq!((lots, over_it.image.as_str(), over_it.then.as_str()), (vec!["claude", "mine", "over"], "other", "go"));
        std::fs::write(&file, r#"{"on": "./over.json"}"#).unwrap();
        assert!(read(over.to_str().unwrap()).unwrap_err().contains("or in a circle"));
        std::fs::write(&file, r#"{"on": "nobody"}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("no agent of that name is known"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

//! What it takes to put a known agent into a box: the image, what the box is entered with, and what is installed
//! in it, in turn. That is written down as a file. This program carries one for each agent it knows, and takes
//! any other by its path: `cardboard make NAME --agent claude`, or `--agent ./mine.json`.
//!
//! Everything such a file says is done in the box and to the box. It names no file of this machine and runs
//! nothing out here.

use serde::Deserialize;
use std::path::Path;

/// An agent, as a box is put up for it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    /// The image the box stands on, unless another is named with the box.
    pub image: String,
    /// What the box is entered with by every command: options of `cardboard in`, as they are written.
    #[serde(default)]
    pub with: Vec<String>,
    /// What is installed, in turn.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// What to write to start the agent, said once the box is up. `{name}` stands for the box's name.
    #[serde(default)]
    pub then: String,
}

/// One thing that is installed: a command in the box, with the hosts it fetches from and no other.
#[derive(Debug, Deserialize)]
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
const KNOWN: [(&str, &str); 1] = [("claude", include_str!("agents/claude.json"))];

/// An agent by the name it is known by, or by the path of a file that describes one, with what to call it.
pub fn read(named: &str) -> Result<(String, Agent), String> {
    let read = |what: &str, text: &str| -> Result<Agent, String> {
        let agent: Agent = serde_json::from_str(text).map_err(|e| format!("--agent {what}: {e}"))?;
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
            let (called, agent) = read(name).unwrap();
            assert_eq!(called, name);
            assert!(!agent.image.is_empty() && !agent.steps.is_empty(), "{name}");
            // What it is entered with are options, each with its value, and it has a way to somewhere.
            assert!(agent.with.iter().any(|word| word == "--allow"), "{name}");
            assert!(agent.with.first().is_some_and(|word| word.starts_with("--")), "{name}");
            // Whatever is fetched says where from, and nothing is fetched from everywhere.
            for step in &agent.steps {
                assert!(!step.from.is_empty() && step.from.iter().all(|host| !host.contains('*')), "{name}: {}", step.what);
            }
            assert!(agent.then.contains("{name}"), "{name}");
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
        // A word that is not known is not passed over: it may have been meant to hold something back.
        std::fs::write(&file, r#"{"image": "small", "hosts": ["example.org"]}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("unknown field `hosts`"));
        std::fs::write(&file, r#"{"image": "small", "steps": [{"what": "nothing", "run": []}]}"#).unwrap();
        assert!(read(file.to_str().unwrap()).unwrap_err().contains("the step for nothing runs nothing"));
        std::fs::write(&file, r#"{"image": "small", "with": ["--env", "A=1"]}"#).unwrap();
        let (called, agent) = read(file.to_str().unwrap()).unwrap();
        assert_eq!((called.as_str(), agent.image.as_str(), agent.steps.len()), ("mine", "small", 0));
        std::fs::remove_dir_all(dir).unwrap();
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What the mod manager answers, with types.

use serde::Deserialize;
use serde_json::Value;

/// The folder of the mods and what is in it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Model {
    pub need_folder: bool,
    pub folder: Option<String>,
    /// `k1` or `k2`.
    pub game: String,
    pub suggested_dev: String,
    pub suggested_shipped: Option<String>,
    pub mods: Vec<Mod>,
    /// Files that are no mods.
    pub ignored: Vec<String>,
    /// What is different since the last time, in words.
    pub changes: Vec<String>,
    pub applied: Option<String>,
    /// What is applied is not what is chosen here.
    pub stale: bool,
    pub unpacker: Option<Unpacker>,
    pub problem: String,
}

impl Model {
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Mod> {
        self.mods.iter().find(|one| one.name == name)
    }

    /// How many mods are to be applied.
    #[must_use]
    pub fn enabled(&self) -> usize {
        let is_in = |one: &&Mod| one.enabled && !one.missing;
        self.mods.iter().filter(is_in).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Mod {
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub missing: bool,
    pub badges: Vec<Badge>,
    pub needs_choice: bool,
    pub options: Vec<Choice>,
    pub readmes: Vec<String>,
}

impl Mod {
    /// What kind it is, in the player's words.
    #[must_use]
    pub fn kind(&self) -> &str {
        match self.kind.as_str() {
            "patcher" => "installer",
            "patcher-multi" => "installer with choices",
            "loose" => "files",
            "loose-groups" => "files with choices",
            "unknown" => "not recognised",
            other => other,
        }
    }

    /// Whether it can be turned on and off at all.
    #[must_use]
    pub fn can_be_enabled(&self) -> bool {
        let is_refused = self.badges.iter().any(|badge| badge.badge == "Refused");
        !self.needs_choice && !self.missing && !is_refused
    }

    /// What is chosen after this option was turned on or off. Of a group only one can be on.
    #[must_use]
    pub fn chosen_with(&self, id: &str, is_on: bool) -> Vec<String> {
        let of = |id: &str| self.options.iter().find(|option| option.id == id);
        let group = of(id).and_then(|option| option.exclusive_group.as_ref());
        let stays = |option: &&Choice| {
            if option.id == id {
                is_on
            } else {
                option.chosen && (group.is_none() || option.exclusive_group.as_ref() != group)
            }
        };
        let options = self.options.iter().filter(stays);
        options.map(|option| option.id.clone()).collect()
    }
}

/// Something to know about a mod, in a word.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Badge {
    pub badge: String,
    pub detail: String,
}

/// Something that a mod lets the player choose.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub description: String,
    pub exclusive_group: Option<String>,
    pub chosen: bool,
}

/// How to get the tool that opens some archives.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Unpacker {
    pub text: String,
    pub command: Option<String>,
}

/// What came of looking which mods get in the way of each other.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub mods: Vec<Planned>,
    pub conflicts: Vec<Conflict>,
    pub conflict_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Planned {
    pub name: String,
    pub status: String,
    pub blocks_apply: bool,
    pub errors: u64,
}

impl Planned {
    /// Why nothing can be applied with it.
    #[must_use]
    pub fn problem(&self) -> String {
        if self.status == "Applies" {
            format!("{}: {} errors", self.name, self.errors)
        } else {
            format!("{}: {}", self.name, self.status)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Conflict {
    pub text: String,
}

/// How far a job of the manager is.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Job {
    pub state: String,
    pub kind: String,
    pub step: String,
    pub detail: String,
    /// From 0 to 1, or less than 0 if nothing can be counted yet.
    pub fraction: f64,
    pub elapsed_ms: u64,
    pub message: String,
    pub notes: Vec<String>,
    pub result: Value,
}

impl Job {
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.state == "running"
    }

    /// The small line about it, with the time once it takes long.
    #[must_use]
    pub fn detail(&self) -> String {
        if self.elapsed_ms < 3000 {
            return self.detail.clone();
        }
        let seconds = self.elapsed_ms / 1000;
        let clock = format!("{}:{:02} elapsed", seconds / 60, seconds % 60);
        if self.detail.is_empty() {
            clock
        } else {
            format!("{}  |  {clock}", self.detail)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_a_group_only_one_option_is_chosen() {
        let option = |id: &str, group: Option<&str>, chosen| Choice {
            id: id.to_owned(),
            exclusive_group: group.map(str::to_owned),
            chosen,
            ..Choice::default()
        };
        let own = Mod {
            options: vec![
                option("large", Some("size"), true),
                option("small", Some("size"), false),
                option("extra", None, true),
                option("more", None, false),
            ],
            ..Mod::default()
        };
        assert_eq!(own.chosen_with("small", true), ["small", "extra"]);
        assert_eq!(own.chosen_with("more", true), ["large", "extra", "more"]);
        assert_eq!(own.chosen_with("extra", false), ["large"]);
    }

    #[test]
    fn a_long_job_says_how_long_it_has_taken() {
        let mut job = Job {
            detail: "3 MB".to_owned(),
            elapsed_ms: 2900,
            ..Job::default()
        };
        assert_eq!(job.detail(), "3 MB");
        job.elapsed_ms = 65_000;
        assert_eq!(job.detail(), "3 MB  |  1:05 elapsed");
    }
}

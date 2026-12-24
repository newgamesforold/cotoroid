// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};

/// Effective scenario configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioConfig {
    /// Scenario preset name (e.g. "endar-spire").
    pub name: String,
    /// Content profile (e.g. "k1-patched").
    pub profile: String,
    /// Starting module resref.
    pub start_module: String,
    /// Modules allowed during normal gameplay before destination.
    pub allowed_modules: Vec<String>,
    /// Target destination module triggering scenario completion.
    pub destination_module: String,
    /// Hard tick limit for the scenario.
    pub max_ticks: u64,
    /// Unlocked inactivity tick budget before stall failure.
    pub ordinary_inactivity_ticks: u64,
    /// Locked-control inactivity tick budget before timeout failure.
    pub locked_inactivity_ticks: u64,
    /// Sparse checkpoint tick interval.
    pub checkpoint_interval: u64,
    /// How a minigame module is run: the word of the host option
    /// (`off`, `win`, `lose`; ADR-0049). Empty is `off`; recordings made
    /// before the field existed read as empty. A replay applies the same
    /// word, so the recording and the replay run the same world.
    #[serde(default)]
    pub minigame: String,
    /// Cycle fail-fast (`TerminalOutcome::Cycling`): a run stops after this
    /// many module changes in a row with no new module, no experience, no
    /// journal change and no party change. 0 turns it off. Recordings made
    /// before the field read as the default.
    #[serde(default = "default_cycle_module_changes")]
    pub cycle_module_changes: u32,
    /// The no-progress stretch of those module changes must also span at
    /// least this many ticks, so a quick, harmless back-and-forth is not
    /// called a cycle.
    #[serde(default = "default_cycle_window_ticks")]
    pub cycle_window_ticks: u64,
    /// No-progress fail-fast (`TerminalOutcome::NoProgress`): a run stops after
    /// this many ticks with no experience gained, no journal change, no module
    /// entered for the first time and no party change. 0 turns it off.
    /// Recordings made before the field read as the default.
    #[serde(default = "default_no_progress_ticks")]
    pub no_progress_ticks: u64,
    /// What the run starts from: a new game at `start_module` (the default,
    /// and what recordings made before the field read as), or a save.
    #[serde(default, skip_serializing_if = "StartKind::is_new_game")]
    pub start_kind: StartKind,
    /// The save a save start restores: a bare Cotoroid save name, or the
    /// folder or index id of an original save, as it was given. Empty for a
    /// new game.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub start_name: String,
    /// SHA-256 of the Cotoroid save file, or the content hash of the original
    /// save folder, at the time of the run. A replay refuses a save whose hash
    /// differs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub start_sha256: String,
    /// (ADR-0031 amendment 26) A Cotoroid-save start made with other content
    /// is brought forward onto the run's content (`--bring-forward`) instead
    /// of refused. A replay applies the same word. Left out while false, so
    /// a run without it writes the header it always wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bring_forward: bool,
    /// The seed a Cotoroid-save start gave the world's dice
    /// (`World::reseed_dice`): the save carries the dice key of the run that
    /// saved it, so without this every seed would play alike. An original
    /// save starts from the run's seed instead and has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reseed: Option<u64>,
    /// How the player's levels are spent. Left out while it is `auto`, so a run
    /// with the default writes the header it always wrote.
    #[serde(default, skip_serializing_if = "BuildPlan::is_auto")]
    pub build: BuildPlan,
    /// (policy route-v21) The goal plan of a whole-campaign run: its
    /// milestones are the run's goals and its measure, and its last main
    /// milestone reached completes the run. Carried as the plan's source
    /// text, so a replay needs no file. Left out when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<crate::goals::GoalPlan>,
}

/// The picks of `--build picks`, most wanted first, by `feat.2da` label: the
/// canonical chain's choices.
pub const DEFAULT_PICKS: [&str; 5] = [
    "TOUGHNESS",
    "WEAPON_FOCUS_BLASTER_RIFLE",
    "IMPROVED_TOUGHNESS",
    "WEAPON_FOCUS_LIGHTSABER",
    "WEAPON_SPEC_LIGHTSABER",
];
/// The level `hold-jedi` holds from: the chain found that holding from 4
/// loses a fight it wins from 6.
pub const DEFAULT_HOLD_FROM: u32 = 6;

/// How the bot spends the player's levels (followers keep the automatic rule).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildPlan {
    /// Pending levels that would reach this level or more are kept until the
    /// content has given the player a Force class, then spent there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_jedi_from: Option<u32>,
    /// Feats wanted, most wanted first, by `feat.2da` label: each feat pick of
    /// a level takes the first one the level offers; what is left goes the
    /// automatic way. (route-v41) A `spells.2da` label takes a Force power
    /// pick the same way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub picks: Vec<String>,
}

impl BuildPlan {
    /// Whether this is today's behaviour: every level at once, every pick
    /// automatic.
    #[must_use]
    pub fn is_auto(&self) -> bool {
        self.hold_jedi_from.is_none() && self.picks.is_empty()
    }

    /// Reads a `--build` word: `auto`, or parts joined by `+`: `hold-jedi`,
    /// `hold-jedi:N`, `picks`, `picks:LABEL,LABEL`.
    ///
    /// # Errors
    /// A message naming the part that is not understood.
    pub fn parse(word: &str) -> Result<Self, String> {
        let mut plan = Self::default();
        if word.eq_ignore_ascii_case("auto") {
            return Ok(plan);
        }
        for part in word.split('+') {
            let (name, value) = part
                .split_once(':')
                .map_or((part, None), |(n, v)| (n, Some(v)));
            match (name.to_ascii_lowercase().as_str(), value) {
                ("hold-jedi", None) => plan.hold_jedi_from = Some(DEFAULT_HOLD_FROM),
                ("hold-jedi", Some(n)) => {
                    let level = n
                        .parse()
                        .map_err(|_| format!("--build: `{n}` is not a level in `{part}`"))?;
                    plan.hold_jedi_from = Some(level);
                }
                ("picks", None) => {
                    plan.picks = DEFAULT_PICKS.iter().map(ToString::to_string).collect();
                }
                ("picks", Some(list)) => {
                    plan.picks = list
                        .split(',')
                        .filter(|l| !l.is_empty())
                        .map(str::to_ascii_uppercase)
                        .collect();
                }
                _ => {
                    return Err(format!(
                        "--build wants auto, hold-jedi[:N], picks[:LABELS] or parts joined by +, not `{part}`"
                    ));
                }
            }
        }
        Ok(plan)
    }
}

/// Default of [`ScenarioConfig::cycle_module_changes`].
pub const DEFAULT_CYCLE_MODULE_CHANGES: u32 = 12;
/// Default of [`ScenarioConfig::cycle_window_ticks`].
pub const DEFAULT_CYCLE_WINDOW_TICKS: u64 = 3_600;
/// Default of [`ScenarioConfig::no_progress_ticks`].
pub const DEFAULT_NO_PROGRESS_TICKS: u64 = 60_000;

fn default_cycle_module_changes() -> u32 {
    DEFAULT_CYCLE_MODULE_CHANGES
}

fn default_cycle_window_ticks() -> u64 {
    DEFAULT_CYCLE_WINDOW_TICKS
}

fn default_no_progress_ticks() -> u64 {
    DEFAULT_NO_PROGRESS_TICKS
}

/// Where a run's world comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartKind {
    /// The start module's content with a new player.
    #[default]
    NewGame,
    /// A Cotoroid save (`--from-cotoroid-save`).
    CotoroidSave,
    /// An original save (`--from-save`).
    OriginalSave,
}

impl StartKind {
    /// Whether this is the default (used to leave the field out of a header).
    #[must_use]
    pub fn is_new_game(&self) -> bool {
        *self == Self::NewGame
    }
}

impl ScenarioConfig {
    /// Preconfigured Endar Spire scenario.
    #[must_use]
    pub fn endar_spire(profile: &str) -> Self {
        Self {
            name: "endar-spire".to_string(),
            profile: profile.to_string(),
            start_module: "end_m01aa".to_string(),
            allowed_modules: vec!["end_m01aa".to_string(), "end_m01ab".to_string()],
            destination_module: "tar_m02aa".to_string(),
            max_ticks: 216_000,
            ordinary_inactivity_ticks: 3_600,
            locked_inactivity_ticks: 18_000,
            checkpoint_interval: 300,
            minigame: String::new(),
            cycle_module_changes: DEFAULT_CYCLE_MODULE_CHANGES,
            cycle_window_ticks: DEFAULT_CYCLE_WINDOW_TICKS,
            no_progress_ticks: DEFAULT_NO_PROGRESS_TICKS,
            start_kind: StartKind::NewGame,
            start_name: String::new(),
            start_sha256: String::new(),
            bring_forward: false,
            reseed: None,
            build: BuildPlan::default(),
            goals: None,
        }
    }

    /// Preconfigured KotOR II opening (ADR-0064, K2-3): the prologue aboard
    /// the Ebon Hawk, Peragus and the Harbinger, ending on arrival at Telos.
    #[must_use]
    pub fn peragus(profile: &str) -> Self {
        let mut allowed: Vec<String> = ["001ebo"].iter().map(|m| (*m).to_string()).collect();
        allowed.extend((101..=107).map(|n| format!("{n}per")));
        allowed.extend((151..=154).map(|n| format!("{n}har")));
        Self {
            name: "peragus".to_string(),
            start_module: "001ebo".to_string(),
            allowed_modules: allowed,
            destination_module: "201tel".to_string(),
            ..Self::endar_spire(profile)
        }
    }

    /// Synthetic test scenario.
    #[must_use]
    pub fn synthetic(max_ticks: u64) -> Self {
        Self {
            name: "synthetic".to_string(),
            profile: "synthetic".to_string(),
            start_module: "syn_m01".to_string(),
            allowed_modules: vec!["syn_m01".to_string()],
            destination_module: "syn_m02".to_string(),
            max_ticks,
            ordinary_inactivity_ticks: 600,
            locked_inactivity_ticks: 1200,
            checkpoint_interval: 300,
            minigame: String::new(),
            cycle_module_changes: DEFAULT_CYCLE_MODULE_CHANGES,
            cycle_window_ticks: DEFAULT_CYCLE_WINDOW_TICKS,
            no_progress_ticks: DEFAULT_NO_PROGRESS_TICKS,
            start_kind: StartKind::NewGame,
            start_name: String::new(),
            start_sha256: String::new(),
            bring_forward: false,
            reseed: None,
            build: BuildPlan::default(),
            goals: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scenario_recorded_before_the_minigame_word_reads_as_off() {
        let mut value =
            serde_json::to_value(ScenarioConfig::endar_spire("k1-patched")).expect("json");
        value
            .as_object_mut()
            .expect("object")
            .remove("minigame")
            .expect("the field is written");
        let old: ScenarioConfig = serde_json::from_value(value).expect("an old header reads");
        assert_eq!(old.minigame, "");
    }

    #[test]
    fn a_new_game_header_has_no_start_fields_and_an_old_one_reads_as_a_new_game() {
        let value = serde_json::to_value(ScenarioConfig::endar_spire("k1-patched")).expect("json");
        let object = value.as_object().expect("object");
        for key in ["start_kind", "start_name", "start_sha256", "reseed"] {
            assert!(!object.contains_key(key), "{key} is left out of a new game");
        }
        let back: ScenarioConfig = serde_json::from_value(value).expect("reads");
        assert_eq!(back.start_kind, StartKind::NewGame);
        assert_eq!(back.reseed, None);
    }

    #[test]
    fn a_scenario_recorded_before_the_no_progress_budget_reads_the_default() {
        let mut value =
            serde_json::to_value(ScenarioConfig::endar_spire("k1-patched")).expect("json");
        value
            .as_object_mut()
            .expect("object")
            .remove("no_progress_ticks")
            .expect("the field is written");
        let old: ScenarioConfig = serde_json::from_value(value).expect("an old header reads");
        assert_eq!(old.no_progress_ticks, DEFAULT_NO_PROGRESS_TICKS);
    }

    #[test]
    fn a_save_start_survives_a_round_trip() {
        let mut s = ScenarioConfig::endar_spire("k1-patched");
        s.start_kind = StartKind::CotoroidSave;
        s.start_name = "seam-x".to_string();
        s.start_sha256 = "ab".repeat(32);
        s.reseed = Some(7);
        let text = serde_json::to_string(&s).expect("json");
        assert!(text.contains("\"cotoroid-save\""), "{text}");
        let back: ScenarioConfig = serde_json::from_str(&text).expect("back");
        assert_eq!(back, s);
    }

    #[test]
    fn the_minigame_word_survives_a_round_trip() {
        let mut s = ScenarioConfig::endar_spire("k1-patched");
        s.minigame = "win".to_string();
        let text = serde_json::to_string(&s).expect("json");
        let back: ScenarioConfig = serde_json::from_str(&text).expect("back");
        assert_eq!(back, s);
    }
}

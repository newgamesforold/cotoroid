// SPDX-License-Identifier: GPL-3.0-or-later

//! What the content's combat AI needs from the core (ADR-0022 amendment 1,
//! `specs/combat.md` section 11): the talents a creature knows, the AI
//! styles, the listen patterns that carry shouts between creatures, and the
//! counters that report which AI routines the scripts reached.
//!
//! The AI itself is content (the generic creature scripts decide who attacks
//! whom); this module is the data behind the routines in
//! `script/ai_routines.rs`. Nothing here names a module, tag, resref or
//! feat of the game: the meaning of a talent comes from the profile's
//! `feat.2da` and `spells.2da` through the rules handle (AGENTS.md rule 7).
//!
//! # State
//!
//! * [`KnownTalents`]: the feats and Force powers of a creature, read from
//!   its UTC (`FeatList` and the `KnownList<n>` of each class). Content, set
//!   at load, not changed by play until the effects and level-up sessions.
//! * AI styles (`GetNPCAIStyle`, `GetPartyAIStyle`), the last combat feat a
//!   creature used, and each creature's listen patterns: mutable state, serde.
//! * [`AiStats`]: counters for the tooling, not hashed.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_formats::gff::{LocString, Struct};
use cotoroid_protocol::EntityId;
use cotoroid_rules::RulesTables;
use cotoroid_rules::cell::parse_int;
use serde::{Deserialize, Serialize};

use crate::world::World;

// The party tactician (ADR-0056): a companion's attack mode by expected value.
pub mod tactics;

// What a power does, asked of its impact script on a copy of the world
// (ADR-0056 phase 2).
pub mod probe;

// Triage, buffs, targeting and joining fights (ADR-0056 phase 3).
pub mod support;

// Found mines and retreat (ADR-0056 phase 4).
pub mod safety;

// Stances, intent and enemy tactics (ADR-0056 phase 5, decision 13).
pub mod enemy;
pub mod intent;
pub mod stance;

// Speech reach by volume, in millimetres. A talk carries further than a shout:
// seen in KotOR I (ADR-0022 amendment 46).

/// The reach of `TALKVOLUME_TALK` speech (1000 m).
pub const SPEECH_TALK_RANGE_MM: i64 = 1_000_000;
/// The reach of `TALKVOLUME_SHOUT` speech (250 m).
pub const SPEECH_SHOUT_RANGE_MM: i64 = 250_000;
/// The reach of `TALKVOLUME_WHISPER` speech (3 m).
pub const SPEECH_WHISPER_RANGE_MM: i64 = 3_000;
/// The reach of `TALKVOLUME_SILENT_TALK` speech (35 m).
pub const SPEECH_SILENT_TALK_RANGE_MM: i64 = 35_000;
/// The reach of `TALKVOLUME_SILENT_SHOUT` speech (1000 m).
pub const SPEECH_SILENT_SHOUT_RANGE_MM: i64 = 1_000_000;
/// Within this distance a creature notices a silent talk without having
/// seen the speaker (10 m).
pub const SPEECH_SILENT_TALK_NEAR_MM: i64 = 10_000;

/// The `KnownList<n>` labels of a UTC class entry that are read.
const KNOWN_LISTS: [&str; 10] = [
    "KnownList0",
    "KnownList1",
    "KnownList2",
    "KnownList3",
    "KnownList4",
    "KnownList5",
    "KnownList6",
    "KnownList7",
    "KnownList8",
    "KnownList9",
];

/// The kind of a talent, by the constructor that made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TalentKind {
    /// `TalentSpell`: a Force power (`spells.2da`).
    Spell,
    /// `TalentFeat` (`feat.2da`).
    Feat,
    /// `TalentSkill` (`skills.2da`).
    Skill,
}

impl TalentKind {
    /// The kind of the talent a constructor routine makes.
    #[must_use]
    pub fn from_constructor(name: &str) -> Option<Self> {
        match name {
            "TalentSpell" => Some(Self::Spell),
            "TalentFeat" => Some(Self::Feat),
            "TalentSkill" => Some(Self::Skill),
            _ => None,
        }
    }

    /// The constructor routine that makes this kind.
    #[must_use]
    pub const fn constructor(self) -> &'static str {
        match self {
            Self::Spell => "TalentSpell",
            Self::Feat => "TalentFeat",
            Self::Skill => "TalentSkill",
        }
    }

    /// The `TALENT_TYPE_*` value (`TALENT_TYPE_FORCE` is 0, `FEAT` 1,
    /// `SKILL` 2; both profiles carry these values).
    #[must_use]
    pub const fn type_number(self) -> i32 {
        match self {
            Self::Spell => 0,
            Self::Feat => 1,
            Self::Skill => 2,
        }
    }

    /// A short label for counters.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spell => "spell",
            Self::Feat => "feat",
            Self::Skill => "skill",
        }
    }
}

/// What the tables say about a talent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TalentMeta {
    /// The `category` column (four hexadecimal digits; 0 when blank or
    /// unreadable).
    pub category: i32,
    /// The `maxcr` column (the talent's challenge rating; 0 when blank).
    pub max_cr: i32,
    /// The `targetself` column of a feat: the feat is a mode the creature
    /// puts on itself (false for a spell or when blank).
    pub target_self: bool,
    /// The `exclusion` column of a power (0 for a feat or when blank): a
    /// nonzero value keeps a special ability or a worn item's power out of
    /// the talent searches.
    pub exclusion: i32,
}

/// One item talent of a creature (ADR-0022 amendment 21):
/// the power an item it wears or carries casts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemTalent {
    /// The `spells.2da` row.
    pub spell: i32,
    /// The item that carries it.
    pub item: crate::items::ItemId,
    /// The item is worn (else carried in a pack).
    pub worn: bool,
}

/// The feats and Force powers a creature knows, from its UTC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownTalents {
    /// `feat.2da` rows.
    pub feats: BTreeSet<i32>,
    /// `spells.2da` rows.
    pub spells: BTreeSet<i32>,
}

impl KnownTalents {
    /// Reads the lists of a creature template with the instance's lists in
    /// front: an instance list replaces the template's (as `ClassList`
    /// does in the sheet).
    #[must_use]
    pub fn from_utc(template: Option<&Struct>, instance: Option<&Struct>) -> Self {
        let list = |label: &str| {
            instance
                .and_then(|s| s.get_list(label))
                .or_else(|| template.and_then(|s| s.get_list(label)))
        };
        let mut known = Self::default();
        for entry in list("FeatList").unwrap_or_default() {
            if let Some(f) = entry
                .get_integer("Feat")
                .and_then(|v| i32::try_from(v).ok())
            {
                known.feats.insert(f);
            }
        }
        for class in list("ClassList").unwrap_or_default() {
            for label in KNOWN_LISTS {
                for entry in class.get_list(label).unwrap_or_default() {
                    if let Some(s) = entry
                        .get_integer("Spell")
                        .and_then(|v| i32::try_from(v).ok())
                    {
                        known.spells.insert(s);
                    }
                }
            }
        }
        known
    }

    /// Whether nothing is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.feats.is_empty() && self.spells.is_empty()
    }
}

/// One part of a creature's name: the talk-table reference and one embedded
/// substring (see [`NamePart::from_loc`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamePart {
    /// The talk-table reference.
    pub strref: Option<u32>,
    /// The embedded substring kept: the first non-empty masculine or neutral
    /// one (an even id), else the first one.
    pub text: Option<String>,
}

impl NamePart {
    /// Reads a `CExoLocString`. Of the embedded substrings it keeps the first
    /// non-empty one of gender 0 in file order, as an item's text prefers
    /// gender 0; only when there is none, the first substring. A
    /// feminine substring (an odd id) left over in a template no longer names
    /// the object: the Manaan taxi mod's speeders carry a feminine "Bed"
    /// before their English name.
    pub(crate) fn from_loc(loc: Option<&LocString>) -> Self {
        loc.map_or_else(Self::default, |l| {
            let text = l
                .substrings
                .iter()
                .find(|s| s.id % 2 == 0 && !s.text.is_empty())
                .or_else(|| l.substrings.first())
                .map(|s| s.text.clone());
            Self {
                strref: l.strref,
                text,
            }
        })
    }

    /// The embedded substring for display (see
    /// [`own_text`](crate::dialogue::text::own_text)).
    #[must_use]
    pub fn own_text(&self, talk: Option<&crate::dialogue::TalkTable>) -> Option<String> {
        let text = self.text.as_deref()?;
        Some(crate::dialogue::text::own_text(talk, text))
    }

    /// Whether it names anything: a talk-table reference that is not the
    /// blank one, or embedded text.
    #[must_use]
    pub fn says_something(&self) -> bool {
        self.strref.is_some_and(|r| r != u32::MAX)
            || self.text.as_ref().is_some_and(|t| !t.is_empty())
    }
}

/// A creature's first and last name, as the UTC stores them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatureName {
    /// `FirstName`.
    pub first: NamePart,
    /// `LastName`.
    pub last: NamePart,
}

impl CreatureName {
    /// Reads `FirstName` and `LastName`, the instance before the template.
    #[must_use]
    pub fn from_utc(template: Option<&Struct>, instance: Option<&Struct>) -> Self {
        let get = |label: &str| {
            NamePart::from_loc(
                instance
                    .and_then(|s| s.get_locstring(label))
                    .or_else(|| template.and_then(|s| s.get_locstring(label))),
            )
        };
        Self {
            first: get("FirstName"),
            last: get("LastName"),
        }
    }

    /// A placeable's name: `LocName` (the instance before the template) as
    /// the first part, no last name. `GetName` answers it for a container or
    /// a door, and the container panel titles itself with it.
    #[must_use]
    pub fn from_loc_name(template: Option<&Struct>, instance: Option<&Struct>) -> Self {
        let part =
            |s: Option<&Struct>| NamePart::from_loc(s.and_then(|s| s.get_locstring("LocName")));
        let has_text = |p: &NamePart| {
            p.strref.is_some_and(|r| r != u32::MAX)
                || p.text.as_ref().is_some_and(|t| !t.is_empty())
        };
        // An instance whose name says nothing (a blank reference) does not
        // hide the template's.
        let own = part(instance);
        Self {
            first: if has_text(&own) { own } else { part(template) },
            last: NamePart::default(),
        }
    }
}

/// What a creature listens for (`SetListening`, `SetListenPattern`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listener {
    /// `SetListening`.
    pub listening: bool,
    /// `(pattern, number)` in the order they were set; the first pattern
    /// that matches a spoken string wins.
    pub patterns: Vec<(String, i32)>,
}

fn stat_is_zero(v: &u64) -> bool {
    *v == 0
}

/// Counters of the AI routines (tooling; not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiStats {
    /// `GetCreatureTalentBest` and `GetCreatureTalentRandom` calls, by
    /// requested category.
    pub categories_requested: BTreeMap<i32, u64>,
    /// Talent searches (`best`, `random`) and how many found one.
    pub searches: u64,
    /// Searches that found a talent.
    pub searches_found: u64,
    /// Searches by creature that knows no talent at all.
    pub searches_without_talents: u64,
    /// Searches with an `nInclusion` other than 0 (ignored).
    pub inclusion_ignored: u64,
    /// Searches whose category cells the tables could not give (rules
    /// handle missing).
    pub rules_unavailable: u64,
    /// `GetCreatureHasTalent` calls and the ones that answered yes.
    pub has_talent_calls: u64,
    /// `GetCreatureHasTalent` calls that answered yes.
    pub has_talent_yes: u64,
    /// `GetHasSpell` calls and the ones that answered yes.
    pub has_spell_calls: u64,
    /// `GetHasSpell` calls that answered yes.
    pub has_spell_yes: u64,
    /// Talent uses started, by `kind:outcome` (`feat:attack`,
    /// `feat:on_friend`, `spell:refused`, `skill:refused`, `invalid`,
    /// `no_target`).
    pub talent_uses: BTreeMap<String, u64>,
    /// Feats used as attacks, by feat row (the mode's own effect is not
    /// modelled).
    pub feat_modes_unmodelled: BTreeMap<i32, u64>,
    /// Force powers whose cast was refused, by spell row (ADR-0028: a
    /// power talent is cast; this counts the casts the queue refused).
    pub spells_refused: BTreeMap<i32, u64>,
    /// `Get/SetNPCAIStyle` and `Get/SetPartyAIStyle` calls.
    pub style_calls: u64,
    /// `GetCurrentAction` answers, by `ACTION_*` value.
    pub current_action: BTreeMap<i32, u64>,
    /// `GetUserActionsPending` calls, and the ones that answered yes.
    pub user_actions_calls: u64,
    /// Answered yes.
    pub user_actions_yes: u64,
    /// `GetIsDebilitated` calls.
    pub debilitated_calls: u64,
    /// `GetName` calls, and the ones that found a name.
    pub name_calls: u64,
    /// Found a name.
    pub name_found: u64,
    /// `CancelCombat` calls.
    pub cancel_combat_calls: u64,
    /// `SetListening`, `SetListenPattern` and `GetIsListening` calls.
    pub listen_calls: u64,
    /// Strings spoken (`SpeakString`), by string.
    pub spoken: BTreeMap<String, u64>,
    /// Hooks queued on listeners, by listen pattern number.
    pub heard: BTreeMap<i32, u64>,
    /// Speeches nobody heard.
    pub unheard: u64,
    /// Speeches whose text the player would be shown (talk
    /// and whisper in reach, shout always, silent never). The core has no
    /// display event yet; this counts the decision. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub shown_to_player: u64,
    /// Strings spoken, by `TALKVOLUME_*` value.
    pub spoken_by_volume: BTreeMap<i32, u64>,
    /// Shouts queued on a listener that was in the conversation in progress
    /// (owner, listener or current speaker) when they were spoken. They are
    /// delivered all the same.
    pub heard_in_conversation: u64,
    /// Shouts queued for a conversation's owner or listener and dropped when
    /// the conversation started.
    pub dropped_at_conversation: u64,
    /// (ADR-0056) Script attacks of a companion whose mode the party
    /// tactician chose and kept as the script asked. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_kept: u64,
    /// (ADR-0056) Script attacks of a companion whose mode the party
    /// tactician changed. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_changed: u64,
    /// (ADR-0056 phase 2) Talent searches of a companion the tactician
    /// answered with a talent it valued. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_talents_chosen: u64,
    /// (ADR-0056 phase 2) Talent searches of a companion the tactician
    /// answered with the invalid talent, every candidate being wasted or
    /// refused. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_talents_refused: u64,
    /// (ADR-0056 phase 2) Script attacks of a companion the tactician
    /// replaced by a hostile talent. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_attacks_replaced: u64,
    /// (ADR-0056 phase 2) Talent values the tactician worked out. Left out
    /// while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_talent_values: u64,
    /// (ADR-0056 phase 2) Probe runs: copies of the world an impact script
    /// ran on to make a talent profile (at most
    /// `tactics::MAX_PROBE_RUNS_PER_TICK` a tick). Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_probe_runs: u64,
    /// (ADR-0056 phase 3) Heals the tactician had a companion cast or use
    /// (a Force heal or a pack, from triage). Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_heals: u64,
    /// (Phase 3) Buffs the tactician had a companion cast or use. Left out
    /// while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_buffs: u64,
    /// (Phase 3) Script attacks whose target the tactician changed. Left
    /// out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_retargets: u64,
    /// (Phase 3) Idle companions the tactician brought into a fight. Left
    /// out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_joins: u64,
    /// (Phase 3) Force heals cast out of a fight. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_rest_heals: u64,
    /// (Phase 4) Paths of a companion planned round a found mine. Left out
    /// while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_mine_detours: u64,
    /// (Phase 4) Paths of a companion that came into a found mine and kept
    /// their way (no route keeps out). Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_mine_kept: u64,
    /// (Phase 4) Retreat moves of badly hurt companions. Left out while
    /// zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_retreats: u64,
    /// (Phase 4) Retreats with nowhere to go (the companion fought on).
    /// Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_retreats_blocked: u64,
    /// (Phase 4) Badly hurt companions that used a heal of their own instead
    /// of retreating. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_self_heals: u64,
    /// (Phase 4) Retreats ended by a heal (the companion fights again).
    /// Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_resumes: u64,
    /// (Decision 11.8) Hostile talents of a companion refused at the moment
    /// of use because their blast may catch a friend. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_friendly_fire_refused: u64,
    /// (Decision 12) Hostile talents from a carried item (grenades) a
    /// Smart companion was stopped from using at the moment of use: they are
    /// the player's alone. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_grenades_withheld: u64,
    /// (Decision 15) Powers and item uses (stims, shields, packs, grenades)
    /// the content's AI chose for the creature the player controls, withheld
    /// under Smart: it takes the player's orders only. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_leader_talents_withheld: u64,
    /// (Decision 13) Combat choices the tactician made for a companion in
    /// the Aggressive stance. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_aggressive_decisions: u64,
    /// (Decision 13) ... in the Support stance. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_support_decisions: u64,
    /// (Decision 13) ... in the Conserve stance. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub tactics_conserve_decisions: u64,
    /// (Decision 13) Script attacks of a hostile creature the enemy
    /// tactician kept (its mode as the script asked). Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub enemy_tactics_kept: u64,
    /// (Decision 13) Script attacks of a hostile creature whose mode the
    /// enemy tactician changed. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub enemy_tactics_changed: u64,
    /// (Decision 13) Script attacks of a hostile creature the enemy
    /// tactician replaced by a hostile talent. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub enemy_tactics_attacks_replaced: u64,
    /// (Decision 13) Talent searches of a hostile creature the enemy
    /// tactician answered with a talent. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub enemy_tactics_talents_chosen: u64,
    /// (Decision 13) Talent searches of a hostile creature the enemy
    /// tactician answered with the invalid talent. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub enemy_tactics_talents_refused: u64,
    /// (Decision 16) Script attacks of a companion the engagement rule
    /// pointed at a foe the party is fighting instead. Left out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub engage_retargets: u64,
    /// (Decision 16) Script attacks and hostile casts of a companion the
    /// engagement rule refused (the target is not fighting the party). Left
    /// out while zero.
    #[serde(default, skip_serializing_if = "stat_is_zero")]
    pub engage_refused: u64,
}

/// The AI part of a world.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct AiState {
    /// Per creature: the talents it knows.
    pub known: BTreeMap<EntityId, KnownTalents>,
    /// Per creature: its name parts.
    pub names: BTreeMap<EntityId, CreatureName>,
    /// Per placeable: its `LocName`, read from content at load and again on a
    /// restore. Presentation (the container panel's title): not saved, so the
    /// bytes of a save do not change.
    #[serde(skip)]
    pub placeable_names: BTreeMap<EntityId, CreatureName>,
    /// Per creature: `NPC_AISTYLE_*` (absent: 0, the default attack style).
    pub npc_style: BTreeMap<EntityId, i32>,
    /// `PARTY_AISTYLE_*` (0, aggressive, until set).
    pub party_style: i32,
    /// Per creature: the feat of its last attack by `ActionUseTalentOnObject`.
    pub last_feat: BTreeMap<EntityId, i32>,
    /// Per object: listening and patterns.
    pub listeners: BTreeMap<EntityId, Listener>,
    /// Counters (not state).
    #[serde(skip)] // ADR-0059: in the debug section
    pub stats: AiStats,
    /// (ADR-0056 phase 2) What the party tactician learned of its
    /// companions' powers from their impact scripts (`tactics::TalentProfile`).
    /// Saved, so a restored world chooses as the one it was saved from; left
    /// out while empty (always, under Classic).
    #[serde(default, skip_serializing_if = "tactics::ProfileStore::is_empty")]
    pub(crate) profiles: tactics::ProfileStore,
    /// (ADR-0056 phase 2) The probe runs spent in the tick in progress
    /// (transient; a restore starts a tick afresh).
    #[serde(skip)]
    pub(crate) budget: tactics::ProbeBudget,
    /// (ADR-0056 phase 3) The heal or buff a Smart talent search of a
    /// companion answered, with its target and the tick: the script's use
    /// of that talent in the same tick goes to that target. Transient (a
    /// search and its use run in one tick, and a save is made between
    /// ticks); empty under Classic.
    #[serde(skip)]
    pub(crate) picks: BTreeMap<EntityId, support::SmartPick>,
    /// (ADR-0056 phase 4) Per companion: its last back-off and the retreat
    /// it is in. Saved, left out while empty (always, under Classic).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) safety: BTreeMap<EntityId, safety::MemberSafety>,
}

/// The mutable AI state of a world as data (serde): what a save carries.
/// The talents and names are content, read again at load.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSnapshot {
    /// `NPC_AISTYLE_*` per creature that has one set.
    pub npc_styles: Vec<(EntityId, i32)>,
    /// `PARTY_AISTYLE_*`.
    pub party_style: i32,
    /// The feat of each creature's last attack by a feat.
    pub last_feats: Vec<(EntityId, i32)>,
    /// Each object's listening flag and patterns.
    pub listeners: Vec<(EntityId, Listener)>,
}

impl World {
    /// The AI counters (tooling).
    #[must_use]
    pub fn ai_stats(&self) -> &AiStats {
        &self.ai.stats
    }

    /// The AI state (tests and the save writer).
    #[must_use]
    pub fn ai_state(&self) -> &AiState {
        &self.ai
    }

    /// The mutable AI state as data (what a save carries).
    #[must_use]
    pub fn ai_snapshot(&self) -> AiSnapshot {
        AiSnapshot {
            npc_styles: self.ai.npc_style.iter().map(|(k, v)| (*k, *v)).collect(),
            party_style: self.ai.party_style,
            last_feats: self.ai.last_feat.iter().map(|(k, v)| (*k, *v)).collect(),
            listeners: self
                .ai
                .listeners
                .iter()
                .map(|(k, v)| (*k, v.clone()))
                .collect(),
        }
    }

    /// Replaces the mutable AI state by a snapshot of it (the entities it
    /// names must exist in this world).
    pub fn restore_ai(&mut self, snapshot: &AiSnapshot) {
        self.ai.npc_style = snapshot.npc_styles.iter().copied().collect();
        self.ai.party_style = snapshot.party_style;
        self.ai.last_feat = snapshot.last_feats.iter().copied().collect();
        self.ai.listeners = snapshot.listeners.iter().cloned().collect();
    }

    /// Records the talents a creature knows (module loading, tests).
    pub fn set_known_talents(&mut self, id: EntityId, known: KnownTalents) {
        if known.is_empty() {
            self.ai.known.remove(&id);
        } else {
            self.ai.known.insert(id, known);
        }
    }

    /// The name of a placeable (`LocName`) as text, through the attached
    /// talk table else the embedded substring; `None` when it has none.
    /// Presentation only: never in an event or a hash.
    #[must_use]
    pub fn placeable_name(&self, id: EntityId) -> Option<String> {
        let part = &self.ai.placeable_names.get(&id)?.first;
        let text = part
            .strref
            .and_then(|s| self.talk.as_ref().and_then(|t| t.text(s)))
            .filter(|t| !t.trim().is_empty())
            .or_else(|| part.own_text(self.talk.as_deref()))?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// Records a placeable's name (module loading, a restore).
    pub fn set_placeable_name(&mut self, id: EntityId, name: CreatureName) {
        self.ai.placeable_names.insert(id, name);
    }

    /// Records a creature's name parts (module loading).
    pub fn set_creature_name(&mut self, id: EntityId, name: CreatureName) {
        self.ai.names.insert(id, name);
    }

    /// The talents a creature knows, if it knows any.
    #[must_use]
    pub fn known_talents(&self, id: EntityId) -> Option<&KnownTalents> {
        self.ai.known.get(&id)
    }

    /// Whether the creature knows the feat: the sheet's feat list
    /// (ADR-0026), the one `GetHasFeat` reads.
    #[must_use]
    pub fn knows_feat(&self, id: EntityId, feat: i32) -> bool {
        self.has_feat(id, feat)
    }

    /// Whether the creature knows the Force power: the sheet's powers
    /// (ADR-0028, [`World::knows_power`]), the one store `GetHasSpell` and
    /// the talent API read.
    #[must_use]
    pub fn knows_spell(&self, id: EntityId, spell: i32) -> bool {
        self.knows_power(id, spell)
    }

    /// Whether the creature has a class that is not a Jedi
    /// class (`CLASS_TYPE_JEDIGUARDIAN`, `_JEDICONSULAR`, `_JEDISENTINEL`;
    /// in KotOR II the six prestige classes too, `GameTraits::
    /// force_user_classes`), at any level. Only such a creature owns its special abilities and
    /// the powers of its worn items. A creature without a sheet counts as
    /// one (it has no Jedi class).
    #[must_use]
    pub fn has_non_jedi_class(&self, id: EntityId) -> bool {
        let Some(sheet) = self.sheet(id) else {
            return true;
        };
        sheet.classes.is_empty() || sheet.classes.iter().any(|c| !self.is_jedi_class(c.class))
    }

    /// Whether `id` has a level in a Jedi class. `false` for a creature without a sheet.
    #[must_use]
    pub fn has_jedi_class(&self, id: EntityId) -> bool {
        self.sheet(id)
            .is_some_and(|s| s.classes.iter().any(|c| self.is_jedi_class(c.class)))
    }

    fn is_jedi_class(&self, class: i32) -> bool {
        [
            ("CLASS_TYPE_JEDIGUARDIAN", 3),
            ("CLASS_TYPE_JEDICONSULAR", 4),
            ("CLASS_TYPE_JEDISENTINEL", 5),
        ]
        .iter()
        .any(|(name, row)| self.script_constant(name, *row) == class)
            || self.game.traits().force_user_classes.contains(&class)
    }

    /// The creature's special abilities, in list order.
    #[must_use]
    pub fn special_abilities(&self, id: EntityId) -> Vec<i32> {
        self.sheet(id)
            .map(|s| s.progression.special_abilities.clone())
            .unwrap_or_default()
    }

    /// Whether the creature owns the special ability `spell`.
    #[must_use]
    pub fn owns_special_ability(&self, id: EntityId, spell: i32) -> bool {
        self.has_non_jedi_class(id) && self.special_abilities(id).contains(&spell)
    }

    /// Whether `item`'s base item has no equipment slots (a medpac, a stim,
    /// a grenade): only such an item is a talent while carried.
    fn not_wearable(&self, item: crate::items::ItemId) -> bool {
        self.item(item).is_some_and(|it| {
            self.items
                .stat
                .table
                .get(it.base_item)
                .is_none_or(|r| r.equipable_slots == 0)
        })
    }

    /// The items a creature's carried-item rules read: its own
    /// pack, then, for a party member, the other members' packs (the shared
    /// party pack; member order, arrival order). Wearable items are left
    /// out.
    fn carried_talent_items(&self, id: EntityId) -> Vec<crate::items::ItemId> {
        let store = &self.items.store;
        let mut items: Vec<crate::items::ItemId> = store.inventory(id).to_vec();
        if self.control.in_party(id) {
            for member in self.party_pack_holders() {
                if member != id {
                    items.extend_from_slice(store.inventory(member));
                }
            }
        }
        items.retain(|it| self.not_wearable(*it));
        // (ADR-0056 decision 17) A companion uses only the kinds of pack item
        // the player lets it: the content's scripts and the tactician both
        // look for item talents here.
        if self.control.in_party(id) && self.control.leader() != Some(id) {
            let allowed = self.settings.companion_items;
            if !(allowed.healing && allowed.buffs) {
                items.retain(|it| match self.friendly_item_kind(*it) {
                    Some(FriendlyItem::Healing) => allowed.healing,
                    Some(FriendlyItem::Buff) => allowed.buffs,
                    None => true,
                });
            }
        }
        items
    }

    /// (ADR-0056 decision 17) Whether a carried item's powers are friendly
    /// and of which kind: healing when one is of a healing talent category
    /// (`spells.2da` `category`, [`is_healing_category`]), a buff when
    /// none is hostile otherwise; `None` for an item with a hostile power (a
    /// grenade) or none.
    #[must_use]
    pub fn friendly_item_kind(&self, item: crate::items::ItemId) -> Option<FriendlyItem> {
        let spells: Vec<i32> = self
            .item_activation_spells(item)
            .into_iter()
            .filter(|s| self.power(*s).is_some())
            .collect();
        if spells.is_empty()
            || spells
                .iter()
                .any(|s| self.power(*s).is_some_and(|p| p.hostile))
        {
            return None;
        }
        let healing = spells.iter().any(|s| {
            self.talent_meta(TalentKind::Spell, *s)
                .is_some_and(|m| is_healing_category(m.category))
        });
        Some(if healing {
            FriendlyItem::Healing
        } else {
            FriendlyItem::Buff
        })
    }

    /// (ADR-0022 amendment 21) The item talents of a
    /// creature, one per eligible activation property: the powers of
    /// its worn items (by slot), then
    /// of its carried items that cannot be worn (see
    /// [`Self::carried_talent_items`]). A row the profile lacks is skipped.
    /// Ownership is not applied here.
    #[must_use]
    pub fn item_talents(&self, id: EntityId) -> Vec<ItemTalent> {
        let worn = self
            .items
            .store
            .equipment(id)
            .into_iter()
            .map(|(_, it)| (it, true));
        let carried = self
            .carried_talent_items(id)
            .into_iter()
            .map(|it| (it, false));
        worn.chain(carried)
            .flat_map(|(item, worn)| {
                self.item_activation_spells(item)
                    .into_iter()
                    .filter(|spell| self.power(*spell).is_some())
                    .map(move |spell| ItemTalent { spell, item, worn })
            })
            .collect()
    }

    /// Whether the creature owns the item talent `spell`: it
    /// has a class that is not a Jedi class and wears, or carries
    /// unwearable, an item that casts it.
    #[must_use]
    pub fn owns_item_talent(&self, id: EntityId, spell: i32) -> bool {
        self.has_non_jedi_class(id) && self.item_talents(id).iter().any(|t| t.spell == spell)
    }

    /// The item a use of the power talent `spell` activates:
    /// a worn item that casts it, else the most recently added carried one.
    /// No ownership test.
    #[must_use]
    pub fn item_for_talent(&self, id: EntityId, spell: i32) -> Option<crate::items::ItemId> {
        let talents = self.item_talents(id);
        talents
            .iter()
            .find(|t| t.worn && t.spell == spell)
            .or_else(|| talents.iter().rev().find(|t| !t.worn && t.spell == spell))
            .map(|t| t.item)
    }

    /// Whether the creature still holds `item` for a talent use: worn, or
    /// among its carried talent items.
    #[must_use]
    pub fn holds_talent_item(&self, id: EntityId, item: crate::items::ItemId) -> bool {
        self.item_talents(id).iter().any(|t| t.item == item)
    }

    /// The category, challenge rating and hostility of a talent from the
    /// rules tables; `None` for an unknown row, a skill, or no tables.
    #[must_use]
    pub fn talent_meta(&self, kind: TalentKind, id: i32) -> Option<TalentMeta> {
        talent_meta(self.rules.as_deref()?, kind, id)
    }

    /// The `NPC_AISTYLE_*` of a creature.
    #[must_use]
    pub fn npc_ai_style(&self, id: EntityId) -> i32 {
        self.ai.npc_style.get(&id).copied().unwrap_or(0)
    }

    /// The feat a creature last used as an attack mode.
    #[must_use]
    pub fn last_combat_feat(&self, id: EntityId) -> Option<i32> {
        self.ai.last_feat.get(&id).copied()
    }
}

fn cell_int(extra: &BTreeMap<String, Option<String>>, column: &str) -> i32 {
    extra
        .get(column)
        .and_then(|c| c.as_deref())
        .and_then(parse_int)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0)
}

/// (ADR-0056 decision 17) The `spells.2da` `category` of a healing item's
/// power (the talent category the content's AI asks for when it heals with
/// an item).
pub const HEALING_TALENT_CATEGORY: i32 = 0x1408;

/// The same of a droid repair kit, which heals the droid that uses it.
pub const DROID_HEALING_TALENT_CATEGORY: i32 = 0x1404;

/// Whether an item power of this category heals its user (ADR-0056
/// amendment 1): a medpac's or a droid repair kit's.
#[must_use]
pub const fn is_healing_category(category: i32) -> bool {
    matches!(
        category,
        HEALING_TALENT_CATEGORY | DROID_HEALING_TALENT_CATEGORY
    )
}

/// (ADR-0056 decision 17) The kind of a friendly pack item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendlyItem {
    /// It heals (a medpac, a droid repair kit).
    Healing,
    /// It helps otherwise (a shield, a stim).
    Buff,
}

/// [`World::talent_meta`] over a table set.
#[must_use]
pub fn talent_meta(rules: &RulesTables, kind: TalentKind, id: i32) -> Option<TalentMeta> {
    let row = u32::try_from(id).ok()?;
    match kind {
        TalentKind::Feat => {
            let r = rules.feats.get(cotoroid_rules::FeatId(row))?;
            Some(TalentMeta {
                category: cell_int(&r.extra, "category"),
                max_cr: cell_int(&r.extra, "maxcr"),
                target_self: cell_int(&r.extra, "targetself") != 0,
                exclusion: 0,
            })
        }
        TalentKind::Spell => {
            let r = rules.spells.get(cotoroid_rules::SpellId(row))?;
            Some(TalentMeta {
                category: cell_int(&r.extra, "category"),
                max_cr: cell_int(&r.extra, "maxcr"),
                target_self: false,
                exclusion: cell_int(&r.extra, "exclusion"),
            })
        }
        TalentKind::Skill => None,
    }
}

/// Whether a talent of `category` is among those a request names:
/// the request compares digit by digit over its
/// four hexadecimal digits, and each request digit is F or equals the
/// talent's digit. So 0xFFFF names every talent, blank categories (0)
/// included, and 0x0000 names only blank categories.
#[must_use]
pub const fn category_matches(talent_category: i32, requested: i32) -> bool {
    let mut shift = 0;
    while shift < 16 {
        let want = (requested >> shift) & 0xF;
        if want != 0xF && want != (talent_category >> shift) & 0xF {
            return false;
        }
        shift += 4;
    }
    true
}

/// A character class a listen pattern names with a star and a letter
/// (case already folded): each stands for exactly one character.
#[derive(Clone, Copy)]
enum PatternClass {
    /// `*w`: a space, and nothing else.
    Space,
    /// `*n`: an ASCII digit.
    Digit,
    /// `*a`: an ASCII letter.
    Letter,
    /// `*p`: one of `.` `?` `!`.
    Punctuation,
}

impl PatternClass {
    const fn from_letter(c: char) -> Option<Self> {
        match c {
            'w' => Some(Self::Space),
            'n' => Some(Self::Digit),
            'a' => Some(Self::Letter),
            'p' => Some(Self::Punctuation),
            _ => None,
        }
    }

    const fn contains(self, c: char) -> bool {
        match self {
            Self::Space => c == ' ',
            Self::Digit => c.is_ascii_digit(),
            Self::Letter => c.is_ascii_alphabetic(),
            Self::Punctuation => matches!(c, '.' | '?' | '!'),
        }
    }
}

/// One element of a compiled listen pattern.
enum PatternNode {
    Literal(char),
    /// `**`: any run of characters, possibly none.
    Any,
    /// A star and a class letter: one character of the class.
    Class(PatternClass),
    /// Parentheses: alternatives separated by a bar.
    Group(Vec<Vec<PatternNode>>),
}

/// The deepest parenthesis nesting a pattern may have; deeper is invalid.
const PATTERN_MAX_DEPTH: usize = 64;

/// Parse alternatives up to a closing parenthesis (at depth > 0) or the
/// end of the pattern. `None` marks an invalid pattern.
fn parse_pattern(chars: &[char], at: &mut usize, depth: usize) -> Option<Vec<Vec<PatternNode>>> {
    if depth > PATTERN_MAX_DEPTH {
        return None;
    }
    let mut alternatives = vec![Vec::new()];
    // A bar needs an element between it and the bar or the start of the group
    // before it.
    let mut any_element = false;
    loop {
        let Some(&c) = chars.get(*at) else {
            return (depth == 0).then_some(alternatives);
        };
        *at += 1;
        let current = alternatives.last_mut()?;
        match c {
            '|' => {
                if !any_element {
                    return None;
                }
                alternatives.push(Vec::new());
                any_element = false;
            }
            '(' => {
                let group = parse_pattern(chars, at, depth + 1)?;
                current.push(PatternNode::Group(group));
                any_element = true;
            }
            ')' => return (depth > 0).then_some(alternatives),
            '*' => {
                let letter = *chars.get(*at)?;
                *at += 1;
                current.push(if letter == '*' {
                    PatternNode::Any
                } else {
                    PatternNode::Class(PatternClass::from_letter(letter)?)
                });
                any_element = true;
            }
            other => {
                current.push(PatternNode::Literal(other));
                any_element = true;
            }
        }
    }
}

/// The text positions reachable by matching `seq` from any of `from`
/// (`from[i]` means position `i`).
fn pattern_step(seq: &[PatternNode], text: &[char], from: &[bool]) -> Vec<bool> {
    let mut set = from.to_vec();
    for node in seq {
        let mut next = vec![false; set.len()];
        match node {
            PatternNode::Literal(c) => {
                for (p, _) in set.iter().enumerate().filter(|(_, on)| **on) {
                    if text.get(p) == Some(c) {
                        next[p + 1] = true;
                    }
                }
            }
            PatternNode::Any => {
                if let Some(first) = set.iter().position(|on| *on) {
                    next[first..].fill(true);
                }
            }
            PatternNode::Class(class) => {
                for (p, _) in set.iter().enumerate().filter(|(_, on)| **on) {
                    if text.get(p).is_some_and(|c| class.contains(*c)) {
                        next[p + 1] = true;
                    }
                }
            }
            PatternNode::Group(alternatives) => {
                for alt in alternatives {
                    let got = pattern_step(alt, text, &set);
                    for (n, g) in next.iter_mut().zip(got) {
                        *n |= g;
                    }
                }
            }
        }
        set = next;
    }
    set
}

/// Whether `pattern` matches `text` as a whole. Both are folded to lower
/// case (ASCII) first. The language: parentheses group, a bar separates
/// alternatives (a bar with no element before it in its group is invalid),
/// `**` stands for any run of characters (possibly none), a star and one of
/// the letters `a` `n` `p` `w` stands for one letter, one digit, one of
/// `.` `?` `!`, or one space, and a star and any other character, or at the
/// end, makes the pattern invalid, so it matches nothing. An unbalanced
/// parenthesis is invalid too, and so is an empty pattern (it matches
/// nothing, not even an empty text). Everything else is literal.
#[must_use]
pub fn pattern_matches(pattern: &str, text: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    let pattern = pattern.to_ascii_lowercase();
    let text = text.to_ascii_lowercase();
    let chars: Vec<char> = pattern.chars().collect();
    let mut at = 0;
    let Some(alternatives) = parse_pattern(&chars, &mut at, 0) else {
        return false;
    };
    let text: Vec<char> = text.chars().collect();
    let mut start = vec![false; text.len() + 1];
    start[0] = true;
    alternatives
        .iter()
        .any(|alt| pattern_step(alt, &text, &start)[text.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_keeps_a_gender_0_substring_before_a_feminine_one() {
        use cotoroid_formats::gff::LocSubstring;
        let sub = |id: u32, text: &str| LocSubstring {
            id,
            text: text.to_owned(),
        };
        let loc = |subs: Vec<LocSubstring>| LocString {
            strref: None,
            substrings: subs,
        };
        let pick = |l: LocString| NamePart::from_loc(Some(&l)).text;
        assert_eq!(
            pick(loc(vec![sub(1, "Bed"), sub(0, "Speeder")])).as_deref(),
            Some("Speeder")
        );
        assert_eq!(
            pick(loc(vec![sub(0, ""), sub(1, "Her"), sub(4, "Lui")])).as_deref(),
            Some("Lui")
        );
        assert_eq!(pick(loc(vec![sub(1, "Only")])).as_deref(), Some("Only"));
        assert_eq!(pick(loc(vec![sub(0, "")])).as_deref(), Some(""));
        assert_eq!(pick(loc(vec![])), None);
    }

    #[test]
    fn categories_compare_digit_by_digit_with_f_matching_any() {
        assert!(category_matches(0x1104, 0x1104));
        assert!(!category_matches(0x1100, 0x1104));
        assert!(!category_matches(0x1111, 0x1104));
        assert!(category_matches(0x1808, 0xF8FF));
        assert!(category_matches(0x2802, 0xF8FF));
        assert!(category_matches(0x4801, 0xF8FF));
        assert!(!category_matches(0x1104, 0xF8FF));
        assert!(category_matches(0, 0xFFFF));
        assert!(category_matches(0x1408, 0xFFFF));
        assert!(category_matches(0, 0));
        assert!(!category_matches(0x1408, 0));
        assert!(!category_matches(0, 0x1104));
    }

    #[test]
    fn patterns_match_exactly_or_with_double_star() {
        assert!(pattern_matches("ABC", "ABC"));
        assert!(!pattern_matches("ABC", "ABCD"));
        assert!(!pattern_matches("ABC", "AB"));
        assert!(pattern_matches("**", ""));
        assert!(pattern_matches("**", "anything"));
        assert!(pattern_matches("A**", "ABC"));
        assert!(pattern_matches("**C", "ABC"));
        assert!(pattern_matches("A**C", "ABBC"));
        assert!(pattern_matches("A**B**C", "AxBxC"));
        assert!(!pattern_matches("A**B**C", "AxCxB"));
        assert!(!pattern_matches("A**C", "A"));
        assert!(pattern_matches("A**C", "AC"));
    }

    #[test]
    fn patterns_take_alternatives_groups_and_classes() {
        assert!(pattern_matches("yes|no", "no"));
        assert!(pattern_matches("yes|no", "yes"));
        assert!(!pattern_matches("yes|no", "yesno"));
        assert!(pattern_matches("(hi|hello) there", "hello there"));
        assert!(pattern_matches("go (north|(south|east))!", "go east!"));
        assert!(pattern_matches("A()B", "AB"));
        assert!(pattern_matches("a*n*n", "a42"));
        assert!(!pattern_matches("a*n", "a"));
        assert!(!pattern_matches("a*n", "a42"));
        assert!(pattern_matches("a*w*n", "a 7"));
        assert!(!pattern_matches("a*w*n", "a\t7"));
        assert!(pattern_matches("*a*a*a*p*p", "abc!?"));
        assert!(!pattern_matches("*a", "abc"));
        assert!(!pattern_matches("*n*n*n*n", "a1b2"));
        assert!(pattern_matches("(*n|**)x", "1x"));
    }

    #[test]
    fn a_class_stands_for_one_character_of_its_kind() {
        assert!(pattern_matches("*a", "q"));
        assert!(!pattern_matches("*a", "7"));
        assert!(pattern_matches("*n", "7"));
        assert!(!pattern_matches("*n", "q"));
        for p in [".", "?", "!"] {
            assert!(pattern_matches("*p", p));
        }
        for p in [",", ";", ":", "-", "'"] {
            assert!(!pattern_matches("*p", p));
        }
        assert!(pattern_matches("*w", " "));
        for w in ["\t", "\n", "\r"] {
            assert!(!pattern_matches("*w", w));
        }
        assert!(!pattern_matches("*a", ""));
    }

    #[test]
    fn letter_case_is_folded_on_both_sides_and_capital_classes_fold_too() {
        assert!(pattern_matches("Hello", "hELLO"));
        assert!(pattern_matches("*A", "x"));
        assert!(!pattern_matches("*A", "5"));
        assert!(pattern_matches("*N", "5"));
        assert!(pattern_matches("*P", "?"));
        assert!(pattern_matches("*W", " "));
    }

    #[test]
    fn digits_and_other_class_letters_that_are_not_in_the_table_are_invalid() {
        for bad in ["*d", "*D", "*s", "*S", "a*d", "(*s)"] {
            assert!(!pattern_matches(bad, "5"), "{bad}");
            assert!(!pattern_matches(bad, " "), "{bad}");
        }
    }

    #[test]
    fn a_bar_with_nothing_before_it_in_its_group_is_invalid() {
        assert!(!pattern_matches("|a", "a"));
        assert!(!pattern_matches("(|a)", "a"));
        assert!(!pattern_matches("x(|a)", "xa"));
        assert!(!pattern_matches("a||b", "a"));
        assert!(!pattern_matches("a||b", "b"));
        assert!(pattern_matches("a|b", "b"));
        assert!(pattern_matches("x(a|b)", "xb"));
        assert!(pattern_matches("a|", ""));
    }

    #[test]
    fn an_empty_pattern_matches_nothing_even_an_empty_text() {
        assert!(!pattern_matches("", ""));
        assert!(!pattern_matches("", "a"));
    }

    #[test]
    fn the_whole_text_has_to_match() {
        assert!(!pattern_matches("hello", "hello there"));
        assert!(!pattern_matches("there", "hello there"));
        assert!(pattern_matches("**there", "hello there"));
    }

    #[test]
    fn a_malformed_pattern_matches_nothing() {
        for bad in ["*z", "a*", "(a", "a)", "((a)", "*", "(*q)", "a|*Z", "|"] {
            assert!(!pattern_matches(bad, ""), "{bad}");
            assert!(!pattern_matches(bad, "a"), "{bad}");
            assert!(!pattern_matches(bad, bad), "{bad}");
        }
        let deep = format!("{}a{}", "(".repeat(500), ")".repeat(500));
        assert!(!pattern_matches(&deep, "a"));
    }

    #[test]
    fn a_nested_group_pattern_stays_fast_on_a_long_text() {
        let text = "a".repeat(2000);
        assert!(pattern_matches("((a|a)**)**(a|aa)", &text));
        assert!(pattern_matches("**a**a**a**a**", &text));
    }

    #[test]
    fn a_talent_kind_round_trips_its_constructor() {
        for k in [TalentKind::Spell, TalentKind::Feat, TalentKind::Skill] {
            assert_eq!(TalentKind::from_constructor(k.constructor()), Some(k));
        }
        assert_eq!(TalentKind::from_constructor("Location"), None);
        assert_eq!(TalentKind::Feat.type_number(), 1);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The load report of a save start and the run-header start record
//! (ADR-0021 decisions 3 and 5). Counts, ids and stable category names only;
//! never a value, name or text from the save.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::creature::SheetReport;

/// How a run starts: from content or from an original save. It is part of
/// ADR-0017's replay header (ADR-0021 decision 5): a replay refuses to run
/// when it differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunStart {
    /// The module's content, with the player spec of ADR-0019.
    Content,
    /// An original save.
    Save {
        /// The save's content hash (SHA-256 over lower-cased file names,
        /// sizes and bytes; the same for a renamed or moved copy).
        content_hash: String,
        /// The save's `LASTMODULE` (lowercase).
        module: String,
    },
}

impl RunStart {
    /// The run-header line, without the newline. The CLI prints it next to
    /// the player-spec line; the future header type carries the same text.
    #[must_use]
    pub fn header_line(&self) -> String {
        match self {
            Self::Content => "run header: start content".to_owned(),
            Self::Save {
                content_hash,
                module,
            } => format!("run header: start save sha256:{content_hash} module {module}"),
        }
    }

    /// The start as a save's header records it (ADR-0031 amendment 48), with
    /// the default player for a start from content.
    #[must_use]
    pub fn origin(&self) -> cotoroid_save::native::RunOrigin {
        match self {
            Self::Content => cotoroid_save::native::RunOrigin::content(None),
            Self::Save {
                content_hash,
                module,
            } => cotoroid_save::native::RunOrigin::original_save(content_hash, module),
        }
    }
}

/// What happened to one overlay (globals, journal, party).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum OverlayStatus {
    /// Laid over the content load.
    Applied,
    /// The save's file is absent.
    #[default]
    Absent,
    /// The save's file is present but did not load (reader code).
    Failed(String),
    /// Scripts are off, so there is no script state to receive it.
    ScriptsOff,
}

impl OverlayStatus {
    /// A short name for reports (`applied`, `absent`, `failed:<code>`,
    /// `scripts-off`).
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Applied => "applied".into(),
            Self::Absent => "absent".into(),
            Self::Failed(code) => format!("failed:{code}"),
            Self::ScriptsOff => "scripts-off".into(),
        }
    }
}

/// Where the world's objects came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModuleStateSource {
    /// The save's `LASTMODULE` archive: its GIT replaced the content GIT.
    #[default]
    Saved,
    /// The save has no archive for `LASTMODULE` (an autosave written while
    /// entering the module): the content GIT and entry point are used.
    Absent,
}

/// The objects of the saved GIT against the content GIT (decision 2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectReport {
    /// Saved objects per kind (after dropping unreadable ones).
    pub saved: BTreeMap<&'static str, usize>,
    /// Content GIT objects per kind.
    pub content: BTreeMap<&'static str, usize>,
    /// Objects found in both, matched by kind and tag, per kind.
    pub matched: BTreeMap<&'static str, usize>,
    /// Saved objects without a content counterpart (spawned), per kind.
    pub save_only: BTreeMap<&'static str, usize>,
    /// Content objects without a saved counterpart (not spawned), per kind.
    pub content_only: BTreeMap<&'static str, usize>,
    /// Saved objects dropped because a field the GIT view needs is missing
    /// or mistyped, per kind.
    pub unreadable: BTreeMap<&'static str, usize>,
    /// Saved objects without a template reference (their blueprint is the
    /// saved struct itself).
    pub inline: usize,
    /// Root fields of the saved GIT dropped because they have the wrong type
    /// (a list label that is not a list, a non-struct `AreaProperties`).
    pub fields_dropped: usize,
    /// Matched objects whose saved position differs from the content one
    /// (whole millimetres), per kind.
    pub moved: BTreeMap<&'static str, usize>,
    /// Matched doors and placeables whose saved open state differs.
    pub open_changed: usize,
    /// Matched doors and placeables whose saved lock state differs.
    pub lock_changed: usize,
    /// The content GIT could not be read for the comparison.
    pub content_unreadable: bool,
}

/// The player (decision 2, "the player's sheet").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerReport {
    /// `module-ifo` (the saved module's `Mod_PlayerList[0]`) or `pifo`.
    pub source: &'static str,
    /// Members of the saved module's `Mod_PlayerList`.
    pub players_in_list: usize,
    /// The position came from the save (else the content entry point).
    pub position_from_save: bool,
    /// The facing came from the save.
    pub facing_from_save: bool,
    /// The class list, `(class row, level)`.
    pub classes: Vec<(i32, i16)>,
    /// The struct's `ClassList` and the reader's class summary disagree
    /// (the summary wins).
    pub class_list_differs: bool,
    /// Class entries the sheet skipped.
    pub class_entries_skipped: usize,
    /// For an autosave with both: `pifo.ifo`'s class list differs from the
    /// module IFO's (the module IFO wins).
    pub pifo_differs: Option<bool>,
    /// The player's appearance row came from the save.
    pub appearance_from_save: bool,
    /// Where the player's name came from (never the name itself).
    pub name: PlayerNameSource,
    /// What building the sheet from the struct found.
    pub sheet: SheetReport,
}

/// Where a save start took the name of the player from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlayerNameSource {
    /// The save names nobody.
    #[default]
    None,
    /// `FirstName` and `LastName` of the player's creature.
    Creature,
    /// `PT_PCNAME` of the party table (KotOR II), when the creature has none.
    PartyTable,
    /// A companion is in the player's place and keeps the name of their
    /// template.
    Companion,
}

impl PlayerNameSource {
    /// A stable name for reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Creature => "creature",
            Self::PartyTable => "party-table",
            Self::Companion => "companion",
        }
    }
}

/// Global variables (decision 2, "global variables").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalsReport {
    /// What happened to `GLOBALVARS.res`.
    pub status: OverlayStatus,
    /// Booleans set from the save.
    pub booleans: usize,
    /// Numbers set from the save.
    pub numbers: usize,
    /// Strings set from the save.
    pub strings: usize,
    /// Saved names the catalogue (`globalcat.2da`) does not declare for that
    /// type, per type (not applied).
    pub undeclared: BTreeMap<&'static str, usize>,
    /// Saved variables without a name (not applied).
    pub unnamed: usize,
    /// Catalogue names the save does not carry (they keep the default).
    pub defaults_kept: usize,
}

/// Journal states (decision 2, `PARTYTABLE.res`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalReport {
    /// What happened to the journal.
    pub status: OverlayStatus,
    /// Quest states set.
    pub applied: usize,
    /// Entries with an empty plot id (skipped).
    pub empty_ids: usize,
    /// Entries whose plot id repeats an earlier one (the later wins).
    pub repeated: usize,
}

/// Party facts (decision 2, `PARTYTABLE.res`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartyReport {
    /// What happened to `PARTYTABLE.res`.
    pub status: OverlayStatus,
    /// Members other than the player, as `PT_MEMBERS` lists them.
    pub members: usize,
    /// Companion slots marked available.
    pub available_npcs: usize,
    /// Members built from their `AVAILNPCn` creature and joined to the
    /// party (ADR-0027 decision 5).
    pub spawned: usize,
    /// Members that could not be built (no companion creature, or the
    /// loader dropped it).
    pub unbuilt: usize,
    /// Companions who wait at the table, kept as the save holds them
    /// (ADR-0027 amendment 42).
    pub waiting: usize,
    /// Companions at the table whose creature could not be built.
    pub waiting_unbuilt: usize,
    /// Available slots put in the party table.
    pub slots_applied: usize,
    /// `PT_CONTROLLED_NP` (or a flagged leader) was applied.
    pub leader_applied: bool,
    /// Solo mode as saved.
    pub solo: bool,
    /// `GlxyMapNumPnts` of the saved galaxy map, when the save has one
    /// (ADR-0040).
    pub galaxy_points: Option<u32>,
    /// Planets marked available in the saved `GlxyMapPlntMsk` (set bits,
    /// bits no planet row owns included).
    pub galaxy_available: u32,
    /// `GlxyMapSelPnt` as saved.
    pub galaxy_selected: Option<i32>,
}

/// Local variables of the module, the area and the player.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LocalsReport {
    /// The saved module IFO's `SWVarTable` was applied.
    pub module: bool,
    /// The saved GIT root's `SWVarTable` was applied to the area.
    pub area: bool,
    /// The saved player struct's `SWVarTable` was applied.
    pub player: bool,
}

/// Everything a save start did, and everything the save carries that is not
/// applied yet, counted by category (ADR-0021 decision 3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveLoadReport {
    /// `LASTMODULE` (lowercase).
    pub module: String,
    /// The loaded area (lowercase).
    pub area: String,
    /// The save's content hash.
    pub content_hash: String,
    /// Where the objects came from.
    pub module_state: ModuleStateSource,
    /// Objects.
    pub objects: ObjectReport,
    /// The player.
    pub player: PlayerReport,
    /// Globals.
    pub globals: GlobalsReport,
    /// Journal.
    pub journal: JournalReport,
    /// Party.
    pub party: PartyReport,
    /// Locals.
    pub locals: LocalsReport,
    /// KotOR II's additions; all zero for a KotOR I save.
    pub k2: K2Report,
    /// Current hit points read with the saved-struct rule.
    pub hit_points: HitPointReport,
    /// The saved maximum hit points and Force points beside the derived ones.
    pub vitality: Vec<super::VitalityCheck>,
    /// The player's saved items (ADR-0025 amendment 1).
    pub items: crate::items::saved::SavedItemsReport,
    /// `OnSpawn` hooks not queued because the saved creature has already run
    /// its creation script (`CreatnScrptFird`).
    pub spawn_hooks_skipped: usize,
    /// `OnSpawn` hooks still queued (the flag is clear or absent).
    pub spawn_hooks_kept: usize,
    /// Saved effects, feats and skills (ADR-0026 decision 7).
    pub rules: crate::effects::saved::SavedRulesReport,
    /// What the save's objects were doing.
    pub queues: super::SavedQueuesReport,
    /// Saved state not applied yet: stable category name to count.
    pub not_applied: BTreeMap<String, u64>,
    /// Observations (fixed text, no content).
    pub notes: Vec<String>,
}

impl SaveLoadReport {
    /// Adds `n` to a not-applied category (nothing when `n` is 0).
    pub(crate) fn skip(&mut self, category: &str, n: usize) {
        if n > 0 {
            *self.not_applied.entry(category.to_owned()).or_insert(0) += n as u64;
        }
    }

    /// The sum of every not-applied count.
    #[must_use]
    pub fn not_applied_total(&self) -> u64 {
        self.not_applied.values().sum()
    }
}

/// Party facts of a world started from a save: stored, not yet read by any
/// routine (no party, gold or experience system exists; Phase 3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyRecord {
    /// `PT_GOLD`.
    pub gold: u32,
    /// `PT_XP_POOL`.
    pub xp_pool: i32,
    /// The player's `Experience`.
    pub player_experience: Option<u32>,
    /// `PT_MEMBERS` (the player not included).
    pub members: usize,
    /// `PT_AVAIL_NPCS` entries marked available.
    pub available_npcs: usize,
}

/// Current hit points of saved creatures and the player (decision 2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HitPointReport {
    /// Sheets whose current hit points the saved-struct rule changed.
    pub adjusted: usize,
    /// Structs whose `PregameCurrent` differs from the rule's value.
    pub pregame_disagrees: usize,
}

/// What a save start did with KotOR II's additions
/// (`specs/saves.md` section 12.4). Counts only; every field is zero for a
/// KotOR I save and for a game whose traits do not read them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct K2Report {
    /// The party table carried KotOR II's additions and the game reads them.
    pub applied: bool,
    /// Companion influence values set (a slot saved as unset, `-1`, is not).
    pub influence_set: usize,
    /// Influence values outside 0 to 100, set clamped.
    pub influence_clamped: usize,
    /// Pools set (components, chemicals).
    pub pools_set: usize,
    /// Pools over [`crate::items::crafting::POOL_MAX`], set clamped.
    pub pools_clamped: usize,
    /// Swoop rows set.
    pub swoop_set: usize,
    /// Swoop rows that did not fit a row number (not set).
    pub swoop_refused: usize,
    /// `PT_DISABLEREGEN` was non-zero and the switch is on.
    pub regen_disabled: bool,
    /// Puppet slots made available.
    pub puppets_available: usize,
    /// Puppets on the active roster.
    pub puppets_active: usize,
    /// Puppet slots bound to an owner (`AssignedPup`).
    pub puppets_owned: usize,
    /// Puppets the save lists whose creature could not be built.
    pub puppets_unbuilt: usize,
    /// Two creatures claimed the same puppet slot; the first kept it.
    pub puppet_owner_conflicts: usize,
    /// Creatures whose `CurrentForm` was set.
    pub forms_set: usize,
    /// `CurrentForm` values that are no form (not set).
    pub forms_invalid: usize,
    /// Creatures that carry a non-zero `BonusForcePoints`.
    pub bonus_force_set: usize,
    /// Creatures whose base alignment was set from `BaseCNPCAlignmen`.
    pub base_alignment_set: usize,
    /// Base alignments outside 0 to 100, set clamped.
    pub base_alignment_clamped: usize,
}

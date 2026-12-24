// SPDX-License-Identifier: GPL-3.0-or-later

//! `cotoroid-rules`: the 2DA-driven D20 data layer.
//!
//! This crate turns the rules tables of a content profile into typed,
//! validated structures and provides the pure calculations that need no world:
//! ability modifiers, base attack bonus, saving throws, hit points, skill
//! points, feat grants, experience levels and base-item properties. It also
//! provides the seeded dice every random rule goes through.
//!
//! * [`RulesTables::load`] resolves each table through a [`TableSource`] (a
//!   [`cotoroid_resources::ResourceManager`] in production, so the winning
//!   provider is traceable) and parses it into typed rows. A missing or
//!   malformed table is a [`RulesError`] naming table, row and column.
//! * [`RulesTables::load_report`] is the lenient version used by
//!   `cotoroid-cli rules check`: it records per-table outcomes and runs the
//!   cross-reference checks.
//! * Row ids ([`ClassId`], [`FeatId`], ...) are row indices. The crate has no
//!   knowledge of what any row means (AGENTS.md rule 7).
//! * [`Dice`] and friends are the only source of randomness; a recorded mode
//!   replays rolls for tests and replays.
//!
//! Simulation-crate rules apply (AGENTS.md rule 6, ADR-0006): no hash
//! iteration, no clock, no unseeded RNG and no floating point. Decimal cells
//! are read as integer thousandths ([`cell::parse_milli`]).
//!
//! The formulas, table conventions and sources are specified in
//! `specs/rules-data.md`. Combat resolution and AI are not here; the derived view of a creature
//! (effective values from base values, effect bonuses and armour) is
//! [`RulesTables::derive`] (ADR-0026).

pub mod advice;
pub mod calc;
pub mod cell;
pub mod creation;
pub mod derive;
pub mod dice;
pub mod error;
pub mod ids;
pub mod levelup;
pub mod load;
pub mod recommended;
mod sheet;
pub mod tables;
pub mod testing;

pub use calc::{
    FeatSlots, ability_modifier, hit_points_from_dice, max_skill_rank, skill_rank_cost,
};
pub use creation::{
    POINT_BUY_MAX, POINT_BUY_MIN, POINT_BUY_POOL, POINT_BUY_START, ability_score_cost,
    ability_step_cost, point_buy_cost,
};
pub use derive::{
    BASE_DEFENCE, Bonus, DefenceKind, DefenceParts, DeriveInput, DerivedValues, MIN_ABILITY_SCORE,
    Save, SaveParts, SaveSelector, stacked_defence,
};
pub use dice::{
    Dice, DiceError, DiceSpec, MAX_DICE, MAX_SIDES, RecordedDice, RecordingDice, Roll, RolledDie,
    SeededDice,
};
pub use error::{CalcError, Issue, IssueCode, RulesError, Severity};
pub use ids::{
    AppearanceId, BaseItemId, ClassId, ClassLevel, CreatureSizeId, FeatId, RacialTypeId, SkillId,
    SpellId,
};
pub use levelup::{
    ABILITY_POINT_INTERVAL, FEAT_LIST_BONUS, FEAT_LIST_REGULAR, FORCE_POWER_USER_TYPE, FeatRefusal,
    Held, LevelGain, PickError, PickState,
};
pub use load::{LoadReport, RulesTables, TableMeta, TableStatus};
pub use recommended::auto_ability_picks_highest;
pub use sheet::{FetchedTable, MapSource, TableSource};
pub use tables::autobalance::{AutoBalance, Balance, BalanceSet, Factor};
pub use tables::baseitems::{BaseItemRow, BaseItems, WeaponSize, WeaponType, WeaponWield};
pub use tables::classes::{
    Ability, AbilityScores, AttackBonusTable, ClassRow, Classes, Saves, SavingThrowTable,
};
pub use tables::columns::ColumnTable;
pub use tables::creatures::{
    AppearanceRow, Appearances, CreatureSizeRow, CreatureSizes, RacialTypeRow, RacialTypes,
};
pub use tables::difficulty::{DifficultyOptions, NEUTRAL_PERMILLE, parse_permille};
pub use tables::exp::{ExpEntry, ExpTable, XpAwardTable};
pub use tables::feats::{ClassFeatEntry, FeatRow, Feats};
pub use tables::skills::{ClassSkillEntry, SkillRow, Skills};
pub use tables::spells::{SpellRow, Spells};

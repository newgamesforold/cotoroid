// SPDX-License-Identifier: GPL-3.0-or-later

//! Factions and reputation (ADR-0024, `specs/perception.md` section 1).
//!
//! # The model
//!
//! * A creature's **faction** is `CreatureSheet::faction` (the `FactionID`
//!   of its template, or the player's `0`), a row of the profile's
//!   `repute.2da`. `ChangeToStandardFaction` writes it. Doors, placeables
//!   and the other kinds have no faction: their attitude is
//!   [`Hostility::Neutral`].
//! * The **reputation matrix** is `repute.2da`: row `r` is faction `r`
//!   (row 0 is the player), the data column `c` (1-based after the `label`
//!   column) is faction `c`, and the cell is how faction `r` feels about
//!   faction `c`, 0 to 100. The player faction has no column; how a faction
//!   feels about the player is how the player faction feels about it
//!   (KotOR.js). A pair outside the table is 50.
//! * `AdjustReputation` changes one directed pair; the changes are the
//!   world's [`FactionState::adjustments`] (serde, saved), applied over the
//!   table. A pair with the player faction is the one exception: it has no
//!   direction, since the player has no column, so a change of either
//!   direction moves both (ADR-0024 amendment 20). Personal reputation does not exist in KotOR I's script
//!   interface, so there is none here.
//! * [`hostility`] is the one function the rest of the core asks: how `a`
//!   feels about `b`, from the reputation by the thresholds of the
//!   `GetReputation` declaration (0 to 10 hostile, 11 to 89 neutral, 90 to
//!   100 friendly).
//!
//! Nothing here names a faction, tag or resref of the game: the standard
//! faction numbers are rows of the table, found by the scripts that use
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityId;
use serde::{Deserialize, Serialize};

use crate::world::World;

/// The reputation of a pair the table does not cover (reone, KotOR.js).
pub const DEFAULT_REPUTATION: u8 = 50;
/// The largest reputation that is hostile (`GetReputation` declaration:
/// "0-10 means oSource is hostile to oTarget").
pub const HOSTILE_MAX: u8 = 10;
/// The smallest reputation that is friendly ("90-100").
pub const FRIENDLY_MIN: u8 = 90;
/// The largest reputation.
pub const MAX_REPUTATION: u8 = 100;
/// The player's faction: row 0 of `repute.2da`, which has no column.
pub const PLAYER_FACTION: i32 = 0;

/// The other faction of a pair with the player faction on exactly one side.
const fn player_pair(from: i32, to: i32) -> Option<i32> {
    if from == PLAYER_FACTION && to != PLAYER_FACTION {
        Some(to)
    } else if to == PLAYER_FACTION && from != PLAYER_FACTION {
        Some(from)
    } else {
        None
    }
}

/// How one object feels about another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Hostility {
    /// Reputation 0 to 10: `GetIsEnemy`.
    Hostile,
    /// Reputation 11 to 89: `GetIsNeutral`.
    Neutral,
    /// Reputation 90 to 100: `GetIsFriend`.
    Friendly,
}

impl Hostility {
    /// The class of a reputation value.
    #[must_use]
    pub const fn of_reputation(reputation: u8) -> Self {
        if reputation <= HOSTILE_MAX {
            Self::Hostile
        } else if reputation >= FRIENDLY_MIN {
            Self::Friendly
        } else {
            Self::Neutral
        }
    }
}

/// What reading `repute.2da` found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactionReport {
    /// `repute.2da` was in the resource stack and parsed.
    pub table_read: bool,
    /// Factions (rows).
    pub factions: usize,
    /// Data columns (factions that have a column).
    pub columns: usize,
    /// Reputation cells read.
    pub cells: usize,
    /// Cells that were empty or not a number (read as 50).
    pub cells_unreadable: usize,
    /// Cells above 100 (clamped).
    pub cells_clamped: usize,
    /// Data columns whose header differs from the label of the row of the
    /// same number (the columns are matched by position).
    pub header_mismatches: usize,
    /// Creatures whose faction is not a row of the table.
    pub creatures_outside_table: usize,
}

/// The reputation matrix of `repute.2da`: `[from][to]`, 0 to 100.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReputeTable {
    labels: Vec<String>,
    matrix: Vec<Vec<u8>>,
}

impl ReputeTable {
    /// Reads the table: rows are factions, data column `c` (after the row
    /// label column) is faction `c`. Row 0 has no column of its own; the
    /// reputation of faction `r` towards faction 0 is that of faction 0
    /// towards `r`, and faction 0 towards itself is 100. Unreadable cells
    /// are 50.
    #[must_use]
    pub fn from_twoda(table: &TwoDa, report: &mut FactionReport) -> Self {
        let n = table.row_count();
        report.table_read = true;
        report.factions = n;
        report.columns = table.column_count().saturating_sub(1);
        let labels: Vec<String> = table
            .rows
            .iter()
            .map(|r| {
                r.cells
                    .first()
                    .and_then(Option::as_deref)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            })
            .collect();
        for (c, header) in table.columns.iter().enumerate().skip(1) {
            if labels
                .get(c)
                .is_some_and(|l| !l.eq_ignore_ascii_case(header.trim()))
            {
                report.header_mismatches += 1;
            }
        }
        let mut matrix = vec![vec![DEFAULT_REPUTATION; n]; n];
        for (from, row) in matrix.iter_mut().enumerate() {
            for (to, cell) in row.iter_mut().enumerate().skip(1) {
                if to >= table.column_count() {
                    continue;
                }
                report.cells += 1;
                match table
                    .cell(from, to)
                    .and_then(|s| s.trim().parse::<i64>().ok())
                {
                    Some(v) => {
                        if v > i64::from(MAX_REPUTATION) {
                            report.cells_clamped += 1;
                        }
                        *cell = u8::try_from(v.clamp(0, i64::from(MAX_REPUTATION)))
                            .unwrap_or(DEFAULT_REPUTATION);
                    }
                    None => report.cells_unreadable += 1,
                }
            }
        }
        // The player faction's own column does not exist: how a faction
        // feels about the player is how the player feels about it.
        if n > 0 {
            let player_row = matrix[0].clone();
            for (row, towards) in matrix.iter_mut().zip(player_row).skip(1) {
                row[0] = towards;
            }
            matrix[0][0] = MAX_REPUTATION;
        }
        Self { labels, matrix }
    }

    /// A table from explicit rows (tests): `rows[from][to]`.
    #[must_use]
    pub fn from_matrix(matrix: Vec<Vec<u8>>) -> Self {
        let labels = (0..matrix.len()).map(|i| format!("f{i}")).collect();
        Self { labels, matrix }
    }

    /// Number of factions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.matrix.len()
    }

    /// No factions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.matrix.is_empty()
    }

    /// The lowercase label of a faction row.
    #[must_use]
    pub fn label(&self, faction: i32) -> Option<&str> {
        let i = usize::try_from(faction).ok()?;
        self.labels.get(i).map(String::as_str)
    }

    /// Whether `faction` is a row of the table.
    #[must_use]
    pub fn contains(&self, faction: i32) -> bool {
        usize::try_from(faction).is_ok_and(|i| i < self.matrix.len())
    }

    /// The table's reputation of `from` towards `to` (50 outside the
    /// table).
    #[must_use]
    pub fn reputation(&self, from: i32, to: i32) -> u8 {
        let (Ok(f), Ok(t)) = (usize::try_from(from), usize::try_from(to)) else {
            return DEFAULT_REPUTATION;
        };
        self.matrix
            .get(f)
            .and_then(|r| r.get(t))
            .copied()
            .unwrap_or(DEFAULT_REPUTATION)
    }
}

/// The faction state of a world: the table (static, shared) and the
/// adjustments scripts made (saved state).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FactionState {
    pub(crate) table: Arc<ReputeTable>,
    /// `AdjustReputation` results: `(from, to)` to the reputation now.
    pub(crate) adjustments: BTreeMap<(i32, i32), u8>,
    /// `AdjustReputation` calls that changed a pair, and calls ignored.
    pub(crate) adjusted: u64,
    pub(crate) adjust_ignored: u64,
    /// `SurrenderToEnemies` pairs: `(the caller, a creature that was hostile
    /// within 10 m)`. Neither feels hostile to the other while the pair stands;
    /// a faction change of the caller ends it (ADR-0012 amendment 14).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) surrendered: BTreeSet<(EntityId, EntityId)>,
}

impl FactionState {
    /// A state over `table` with no adjustments.
    #[must_use]
    pub fn new(table: ReputeTable) -> Self {
        Self {
            table: Arc::new(table),
            ..Self::default()
        }
    }

    /// The table.
    #[must_use]
    pub fn table(&self) -> &ReputeTable {
        &self.table
    }

    /// The reputation of faction `from` towards faction `to` now. A pair
    /// with the player faction reads the same both ways (ADR-0024
    /// amendment 20): the player's entry `(0, f)` when adjusted, else the
    /// faction's `(f, 0)` (an adjustment made before the amendment), else
    /// the table, whose missing player column mirrors the player's row.
    #[must_use]
    pub fn reputation(&self, from: i32, to: i32) -> u8 {
        if let Some(f) = player_pair(from, to) {
            return self
                .adjustments
                .get(&(PLAYER_FACTION, f))
                .or_else(|| self.adjustments.get(&(f, PLAYER_FACTION)))
                .copied()
                .unwrap_or_else(|| self.table.reputation(PLAYER_FACTION, f));
        }
        self.adjustments
            .get(&(from, to))
            .copied()
            .unwrap_or_else(|| self.table.reputation(from, to))
    }

    /// Adds `delta` (clamped to -100..=100) to a pair, clamping the result
    /// to 0..=100. The same faction on both sides is ignored (KotOR.js).
    /// A pair with the player faction is kept once, as `(0, f)`, so both
    /// directions move together (ADR-0024 amendment 20).
    /// Returns whether the pair changed.
    pub fn adjust(&mut self, from: i32, to: i32, delta: i32) -> bool {
        if from == to {
            self.adjust_ignored += 1;
            return false;
        }
        let now = self.reputation(from, to);
        let moved = (i32::from(now) + delta.clamp(-100, 100)).clamp(0, i32::from(MAX_REPUTATION));
        let next = u8::try_from(moved).unwrap_or(DEFAULT_REPUTATION);
        self.adjusted += 1;
        let key = match player_pair(from, to) {
            Some(f) => {
                self.adjustments.remove(&(f, PLAYER_FACTION));
                (PLAYER_FACTION, f)
            }
            None => (from, to),
        };
        if next == self.table.reputation(key.0, key.1) {
            self.adjustments.remove(&key);
        } else {
            self.adjustments.insert(key, next);
        }
        next != now
    }

    /// The adjustments, in `(from, to)` order (the saved part).
    #[must_use]
    pub fn adjustments(&self) -> Vec<((i32, i32), u8)> {
        self.adjustments.iter().map(|(k, v)| (*k, *v)).collect()
    }
}

impl World {
    /// The faction state (the table and the adjustments).
    #[must_use]
    pub fn factions(&self) -> &FactionState {
        &self.faction
    }

    /// Installs the faction table (module loading, tests).
    pub(crate) fn set_faction_table(&mut self, table: ReputeTable) {
        self.faction = FactionState::new(table);
    }

    /// Takes the adjustments of the world being left (a module transition,
    /// ADR-0024 amendment 10): they replace this world's own, which a kept
    /// world brings back from an earlier visit. Surrenders stay with their
    /// module, since they name its creatures.
    pub(crate) fn carry_faction_adjustments(&mut self, old: &World) {
        self.faction.adjustments.clear();
        let carried = old.faction.adjustments();
        self.restore_faction_adjustments(&carried);
    }

    /// Puts saved adjustments back over the table (a save load); pairs
    /// outside 0..=100 are clamped.
    pub fn restore_faction_adjustments(&mut self, adjustments: &[((i32, i32), u8)]) {
        for ((from, to), v) in adjustments {
            let v = (*v).min(MAX_REPUTATION);
            if v == self.faction.table.reputation(*from, *to) {
                self.faction.adjustments.remove(&(*from, *to));
            } else {
                self.faction.adjustments.insert((*from, *to), v);
            }
        }
    }

    /// The faction of an entity: its sheet's `faction`. `None` for
    /// entities without a sheet (doors, placeables, waypoints, ...).
    #[must_use]
    pub fn faction_of(&self, entity: EntityId) -> Option<i32> {
        self.entities
            .get(&entity)
            .and_then(|e| e.sheet.as_ref())
            .map(|s| s.faction)
            .or_else(|| self.traps.faction_of(entity))
    }

    /// The faction of an object a script names as a member of its faction:
    /// [`World::faction_of`], else a GIT-placed door's or placeable's
    /// `Faction`. Content uses a placeable as the stand-in member of a
    /// faction with no creature at hand (`AdjustReputation`'s source).
    #[must_use]
    pub fn member_faction_of(&self, entity: EntityId) -> Option<i32> {
        self.faction_of(entity)
            .or_else(|| self.interactable(entity).and_then(|i| i.faction))
    }

    /// [`World::reputation_of`] for a script that names a faction member as
    /// the source: a door or placeable source answers for its `Faction`
    /// ([`World::member_faction_of`]; ADR-0024 amendment 11). The target keeps
    /// [`World::faction_of`], so how a creature sees a door or placeable is
    /// still "no faction": the generic AI asks `GetIsEnemy` of the nearest
    /// object, and about 5,900 placed objects stand in faction 1. Only the
    /// script routines read this; perception and hostility keep
    /// [`World::reputation_of`].
    #[must_use]
    pub fn member_reputation_of(&self, source: EntityId, target: EntityId) -> Option<u8> {
        if let Some(r) = self.reputation_of(source, target) {
            return Some(r);
        }
        let (fs, ft) = (self.member_faction_of(source)?, self.faction_of(target)?);
        Some(self.faction.reputation(fs, ft))
    }

    /// How `a` feels about `b`, 0 to 100, from their factions. Members of the
    /// party are friends of each other and stand in the player's faction
    /// towards everybody else. `None` when either has no faction.
    #[must_use]
    pub fn reputation_of(&self, a: EntityId, b: EntityId) -> Option<u8> {
        let (fa, fb) = (self.faction_of(a)?, self.faction_of(b)?);
        // The party is one side whatever faction a script gave a member
        // (ADR-0027 amendment 51).
        let side = |e, faction| {
            if self.control.in_party(e) {
                PLAYER_FACTION
            } else {
                faction
            }
        };
        if self.control.in_party(a) && self.control.in_party(b) {
            return Some(MAX_REPUTATION);
        }
        let reputation = self.faction.reputation(side(a, fa), side(b, fb));
        // A surrender stands between the two creatures, over the table.
        let surrendered = |x, y| self.faction.surrendered.contains(&(x, y));
        // The party is one side of a surrender (ADR-0012 amendments 15, 20
        // and 21): a caller that surrendered to a member of the party as it
        // is now stands down towards every member, also one that joined
        // later, and towards every creature of the player's faction, such as
        // a companion a script took out of the party for a while.
        let on_side = |member: EntityId| {
            self.control.in_party(member)
                || self
                    .player()
                    .and_then(|p| self.faction_of(p))
                    .is_some_and(|f| self.faction_of(member) == Some(f))
        };
        let to_party = |caller, member| {
            self.control.party().iter().any(|p| surrendered(caller, *p)) && on_side(member)
        };
        Some(
            if reputation <= HOSTILE_MAX
                && !self.faction.surrendered.is_empty()
                && (surrendered(a, b) || surrendered(b, a) || to_party(a, b) || to_party(b, a))
            {
                DEFAULT_REPUTATION
            } else {
                reputation
            },
        )
    }

    /// Whether two entities have the same faction (`GetFactionEqual`).
    #[must_use]
    pub fn same_faction(&self, a: EntityId, b: EntityId) -> bool {
        matches!((self.faction_of(a), self.faction_of(b)), (Some(x), Some(y)) if x == y)
    }
}

/// How `a` feels about `b` (ADR-0024 decision 1): the reputation of `a`'s
/// faction towards `b`'s, classified by [`Hostility::of_reputation`]. The
/// relation is directed (`hostility(a, b)` and `hostility(b, a)` may differ)
/// and reads the world only. Two entities without a faction (or one of them
/// unknown, or not a creature) are [`Hostility::Neutral`]. An entity towards
/// itself is its faction towards itself.
#[must_use]
pub fn hostility(world: &World, a: EntityId, b: EntityId) -> Hostility {
    world
        .reputation_of(a, b)
        .map_or(Hostility::Neutral, Hostility::of_reputation)
}

/// The radius of `SurrenderToEnemies` (the declaration: "10-metre radius").
const SURRENDER_RADIUS_MM: i64 = 10_000;

impl World {
    /// `SurrenderToEnemies` for `me` (ADR-0024; the routine and the action form share it): if `me` is a
    /// creature (not the player), every creature within 10 metres that is
    /// hostile to it stops what it is doing, and the two stop being hostile to
    /// each other. The change stands between those two creatures only, not in
    /// the faction table (ADR-0012 amendment 14), and ends
    /// when `me` changes faction. Creatures are taken in handle order. Every
    /// ordinary effect of `me` and of every creature within the radius is
    /// stripped (what worn items give stays); with `retain_buffs` the effects
    /// `me` applied itself are spared (ADR-0012 amendment 41).
    pub(crate) fn surrender_to_enemies_of(&mut self, me: EntityId, retain_buffs: bool) {
        let Some(here) = self
            .entities
            .get(&me)
            .filter(|e| e.kind == cotoroid_protocol::EntityKind::Creature && e.sheet.is_some())
            .map(|e| e.position)
        else {
            return;
        };
        let near: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(id, e)| {
                **id != me
                    && matches!(
                        e.kind,
                        cotoroid_protocol::EntityKind::Creature
                            | cotoroid_protocol::EntityKind::Player
                    )
                    && {
                        let (dx, dy) = (
                            i128::from(e.position.x_mm - here.x_mm),
                            i128::from(e.position.y_mm - here.y_mm),
                        );
                        dx * dx + dy * dy <= i128::from(SURRENDER_RADIUS_MM).pow(2)
                    }
            })
            .map(|(id, _)| *id)
            .collect();
        let spare = retain_buffs.then_some(me);
        for id in std::iter::once(me).chain(near.iter().copied()) {
            self.clear_ordinary_effects(id, spare);
        }
        let before = self.hostile_seen_pairs();
        for other in near {
            if hostility(self, other, me) != Hostility::Hostile {
                continue;
            }
            self.clear_actions(cotoroid_protocol::ScriptObject::Entity(other));
            self.faction.surrendered.insert((me, other));
        }
        // The party is one side: whoever fights the caller from afar stops
        // being its enemy too, or its AI goes on at them (ADR-0012 amendment 15).
        let party: Vec<EntityId> = self.control.party().to_vec();
        for other in party {
            if other != me && hostility(self, other, me) == Hostility::Hostile {
                self.faction.surrendered.insert((me, other));
            }
        }
        self.renotice_new_hostiles(&before);
    }

    /// `ActionSurrenderToEnemies` reaching the front of `me`'s queue. Where
    /// the game has it (`GameTraits::queued_surrender_skips_controlled`), one
    /// who is the party member selected for direct control ends it without
    /// effect (ADR-0012 amendment 41).
    pub(crate) fn queued_surrender_of(&mut self, me: EntityId) {
        if self.game.traits().queued_surrender_skips_controlled && self.control.leader() == Some(me)
        {
            return;
        }
        self.surrender_to_enemies_of(me, false);
    }

    /// A creature that changes faction no longer stands by its surrender.
    pub(crate) fn forget_surrender_of(&mut self, me: EntityId) {
        self.faction.surrendered.retain(|(x, _)| *x != me);
    }

    /// `SurrenderByFaction` (`surrender`) and `ChangeFactionByFaction`: every
    /// creature (not the player) of faction `from` joins faction `to`. A
    /// surrender also clears their action queues (which ends their attacks
    /// and combat) and clears the attack of any creature whose target has
    /// just stopped being hostile to it, so the two groups stop fighting.
    /// Observers that already see a creature this makes hostile are told
    /// again. Returns how many creatures changed.
    pub(crate) fn change_faction_group(&mut self, from: i32, to: i32, surrender: bool) -> usize {
        if from == to {
            return 0;
        }
        let members: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                e.kind == cotoroid_protocol::EntityKind::Creature
                    && e.sheet.as_ref().is_some_and(|s| s.faction == from)
            })
            .map(|(id, _)| *id)
            .collect();
        if members.is_empty() {
            return 0;
        }
        let before = self.hostile_seen_pairs();
        for m in &members {
            if let Some(s) = self.sheet_mut(*m) {
                s.faction = to;
            }
            self.forget_surrender_of(*m);
            if surrender {
                self.clear_actions(cotoroid_protocol::ScriptObject::Entity(*m));
            }
        }
        if surrender {
            let attackers: Vec<EntityId> = self
                .entities
                .iter()
                .filter(|(_, e)| {
                    matches!(
                        e.kind,
                        cotoroid_protocol::EntityKind::Creature
                            | cotoroid_protocol::EntityKind::Player
                    )
                })
                .map(|(id, _)| *id)
                .filter(|id| {
                    self.attempted_attack_target(*id).is_some_and(|t| {
                        members.contains(&t) && hostility(self, *id, t) != Hostility::Hostile
                    })
                })
                .collect();
            for a in attackers {
                self.clear_actions(cotoroid_protocol::ScriptObject::Entity(a));
            }
        }
        self.renotice_new_hostiles(&before);
        members.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TwoDa {
        // Rows: Player, A, B. Data columns: a, b.
        let mut t = TwoDa::new(vec!["label".into(), "a".into(), "b".into()]);
        t.push_row(vec![
            Some("Player".into()),
            Some("0".into()),
            Some("100".into()),
        ]);
        t.push_row(vec![
            Some("A".into()),
            Some("100".into()),
            Some("50".into()),
        ]);
        t.push_row(vec![Some("B".into()), Some("5".into()), Some("100".into())]);
        t
    }

    #[test]
    fn thresholds_follow_the_declaration() {
        assert_eq!(Hostility::of_reputation(0), Hostility::Hostile);
        assert_eq!(Hostility::of_reputation(10), Hostility::Hostile);
        assert_eq!(Hostility::of_reputation(11), Hostility::Neutral);
        assert_eq!(Hostility::of_reputation(50), Hostility::Neutral);
        assert_eq!(Hostility::of_reputation(89), Hostility::Neutral);
        assert_eq!(Hostility::of_reputation(90), Hostility::Friendly);
        assert_eq!(Hostility::of_reputation(100), Hostility::Friendly);
    }

    #[test]
    fn the_player_row_is_mirrored_into_the_missing_column() {
        let mut report = FactionReport::default();
        let t = ReputeTable::from_twoda(&table(), &mut report);
        assert_eq!(t.len(), 3);
        // Player towards A is 0, so A towards the player is 0 too.
        assert_eq!(t.reputation(0, 1), 0);
        assert_eq!(t.reputation(1, 0), 0);
        assert_eq!(t.reputation(2, 0), 100);
        assert_eq!(t.reputation(0, 0), 100);
        // Ordinary cells are as written; the matrix is directed.
        assert_eq!(t.reputation(1, 2), 50);
        assert_eq!(t.reputation(2, 1), 5);
        assert_eq!(report.factions, 3);
        assert_eq!(report.columns, 2);
        assert_eq!(report.cells, 6);
        assert_eq!(report.cells_unreadable, 0);
    }

    #[test]
    fn pairs_outside_the_table_are_fifty() {
        let mut report = FactionReport::default();
        let t = ReputeTable::from_twoda(&table(), &mut report);
        assert_eq!(t.reputation(-1, 1), 50);
        assert_eq!(t.reputation(1, 99), 50);
        assert_eq!(t.reputation(99, 99), 50);
        assert!(t.contains(2));
        assert!(!t.contains(3));
        assert!(!t.contains(-1));
    }

    #[test]
    fn unreadable_and_oversized_cells_are_counted() {
        let mut t = TwoDa::new(vec!["label".into(), "x".into(), "y".into()]);
        t.push_row(vec![Some("P".into()), None, Some("250".into())]);
        t.push_row(vec![Some("X".into()), Some("abc".into()), Some("7".into())]);
        t.push_row(vec![Some("Q".into()), Some("7".into()), Some("7".into())]);
        let mut report = FactionReport::default();
        let m = ReputeTable::from_twoda(&t, &mut report);
        assert_eq!(report.cells_unreadable, 2);
        assert_eq!(report.cells_clamped, 1);
        assert_eq!(m.reputation(0, 1), 50);
        assert_eq!(m.reputation(0, 2), 100);
    }

    #[test]
    fn headers_are_matched_by_position_and_a_mismatch_is_counted() {
        let mut t = TwoDa::new(vec!["label".into(), "typo".into()]);
        t.push_row(vec![Some("Player".into()), Some("0".into())]);
        t.push_row(vec![Some("other".into()), Some("100".into())]);
        let mut report = FactionReport::default();
        let m = ReputeTable::from_twoda(&t, &mut report);
        assert_eq!(report.header_mismatches, 1);
        assert_eq!(m.reputation(1, 1), 100);
    }

    #[test]
    fn adjust_clamps_ignores_the_same_faction_and_reverts() {
        let mut report = FactionReport::default();
        let mut s = FactionState::new(ReputeTable::from_twoda(&table(), &mut report));
        assert_eq!(s.reputation(1, 2), 50);
        assert!(s.adjust(1, 2, -45));
        assert_eq!(s.reputation(1, 2), 5);
        assert_eq!(
            Hostility::of_reputation(s.reputation(1, 2)),
            Hostility::Hostile
        );
        // The other direction is untouched.
        assert_eq!(s.reputation(2, 1), 5);
        assert!(s.adjust(1, 2, -1000));
        assert_eq!(s.reputation(1, 2), 0);
        assert!(s.adjust(1, 2, 1000));
        assert_eq!(s.reputation(1, 2), 100);
        // Back to the table value removes the adjustment.
        assert!(s.adjust(1, 2, -50));
        assert_eq!(s.reputation(1, 2), 50);
        assert!(s.adjustments().is_empty());
        assert!(!s.adjust(1, 1, 10));
        assert_eq!(s.adjust_ignored, 1);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Traps and mines: the state, the passive search and the trigger
//! (ADR-0030 amendment 3, `specs/traps.md`). The actions that disarm,
//! recover and lay are in [`crate::use_actions::trap`].
//!
//! # What content says
//!
//! A door, placeable or trigger with `TrapFlag` set carries `TrapType` (a row
//! of `traps.2da`), `TrapDetectable`, `TrapDetectDC`, `TrapDisarmable`,
//! `DisarmDC` and `TrapOneShot` (instance first, then template). `traps.2da`
//! gives each type its script (`trapscript`), the difficulty to set it
//! (`setdc`), the modifiers for detecting and disarming a mine laid from it
//! (`detectdcmod`, `disarmdcmod`), the item that lays it (`resref`) and the
//! model of the laid mine (`model`).
//!
//! # The rules
//!
//! * **Detect** ([`World::trap_phase`]): every living
//!   party member searches each detectable trap on a fixed cadence of the
//!   world's tick (stateless, so a restore is exact). On the move (or in
//!   combat) it searches every [`DETECT_MOVING_PERIOD_TICKS`] (3 s) within [`DETECT_MOVING_RANGE_MM`] and
//!   rolls `d10 + Awareness`; standing idle it searches every
//!   [`DETECT_STILL_PERIOD_TICKS`] (0.1 s) within [`DETECT_STILL_RANGE_MM`]
//!   and rolls `d10 + Awareness + `[`DETECT_CONTEXT_BONUS`], against the
//!   trap's `TrapDetectDC` (distance does not count). Only
//!   a trap in the searcher's line of sight is searched: a wall or a closed
//!   door between them hides it. The
//!   d10 is keyed by the trap, the observer and the roll's ordinal (stream
//!   [`TRAP_STREAM`] of the world's seed), so it does not move any other
//!   roll. A find flags the trap for the whole party and records every party
//!   member as a finder (`TrapDetected`; the snapshot lists it).
//! * **Trigger** ([`World::trap_entered`]): content traps
//!   and laid mines alike fire when a creature that is not immune to traps
//!   (`IMMUNITY_TYPE_TRAP`) enters, whose reputation toward the trap's
//!   placer (a laid mine) or toward the trap's faction (content) is at most
//!   10 and whose faction differs from the trap's. Firing runs the object's
//!   `OnTrapTriggered` script, else the `trapscript` of its type, with the
//!   trap as `OBJECT_SELF` (the script picks its victims by shape and
//!   faction). A trap with `TrapOneShot`, and every mine, is spent. A spent
//!   or disarmed trap that is a trigger is removed from the world; a trapped door or placeable stays, without its trap.
//!
//! Every number but the content's is provisional.
//!
//! Nothing here names a tag, resref or module of the game.

use crate::combat::dice::{StreamDomain, stream_key};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{
    CoreEvent, EntityId, EntityKind, Facing, Position, ScriptHook, ScriptObject, ScriptSource,
    TrapView,
};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use serde::{Deserialize, Serialize};

use crate::geometry::Point2;
use crate::script::{EventData, Job, ObjState};
use crate::world::World;

/// Provisional: the stream of the world's generator the passive
/// search draws from (0 movement, 1 scripts, 2 combat, 3 variants, 4
/// initiative and walks).
pub const TRAP_STREAM: u64 = 7;
/// A creature on the move searches every 3.0 s (180 ticks at 60 Hz).
pub const DETECT_MOVING_PERIOD_TICKS: u64 = 180;
/// The reach of a moving creature's search (ground, mm).
pub const DETECT_MOVING_RANGE_MM: i64 = 3_000;
/// A creature standing still searches every 0.1 s
/// (6 ticks at 60 Hz).
pub const DETECT_STILL_PERIOD_TICKS: u64 = 6;
/// The reach of a standing creature's search (ground,
/// mm).
pub const DETECT_STILL_RANGE_MM: i64 = 20_000;
/// The ten points a standing creature's search adds (`1d10 + 10`); a creature on the move has none. Search mode 1 and 2 have no
/// way in (not yet confirmed), so only standing still earns it.
pub const DETECT_CONTEXT_BONUS: i32 = 10;
/// The highest reputation that sets a trap off.
const TRAP_HOSTILE_MAX: u8 = 10;
/// Mines do not fire under its holder (`GameTraits::mine_feats`).
const MINE_IMMUNITY_FEAT: (&str, i32) = ("FEAT_MINE_IMMUNITY", 238);
/// Mines do not fire under the party its holder leads.
const POINT_GUARD_FEAT: (&str, i32) = ("FEAT_POINT_GUARD", 239);
/// The sides of the die of the mine search.
pub const DETECT_DIE: u32 = 10;
/// The half width of a laid mine's square area
/// (mm).
pub const MINE_HALF_WIDTH_MM: i32 = 2_000;
/// The standard faction a trap of the content takes when its template names
/// none (`STANDARD_FACTION_HOSTILE_1`).
const DEFAULT_TRAP_FACTION: i32 = 1;

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

/// One row of `traps.2da` (content, saved with the world so a restore needs
/// no re-read).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrapRow {
    /// `trapscript` (lowercase), empty when the cell is blank.
    pub script: String,
    /// `setdc`: the difficulty of laying the mine.
    pub set_dc: i32,
    /// `detectdcmod`: the detection DC of a laid mine.
    pub detect_mod: i32,
    /// `disarmdcmod`: the disarm DC of a laid mine.
    pub disarm_mod: i32,
    /// `resref`: the item that lays it (lowercase), `None` for a trap with
    /// no kit.
    pub item: Option<String>,
    /// `model`: the model of a laid mine (lowercase).
    pub model: Option<String>,
}

impl TrapRow {
    /// The rows of a parsed `traps.2da`.
    #[must_use]
    pub fn rows_of(table: &cotoroid_formats::twoda::TwoDa) -> Vec<Self> {
        let text = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|c| !c.is_empty() && *c != "****")
                .map(str::to_ascii_lowercase)
        };
        let int = |row: usize, column: &str| {
            text(row, column)
                .and_then(|c| c.parse::<i32>().ok())
                .unwrap_or(0)
        };
        (0..table.row_count())
            .map(|row| Self {
                script: text(row, "trapscript").unwrap_or_default(),
                set_dc: int(row, "setdc"),
                detect_mod: int(row, "detectdcmod"),
                disarm_mod: int(row, "disarmdcmod"),
                item: text(row, "resref"),
                model: text(row, "model"),
            })
            .collect()
    }
}

/// One trap object: content and run-time state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrapInfo {
    /// `TrapType`: a row of `traps.2da`.
    pub trap_type: i32,
    /// `TrapDetectable`.
    pub detectable: bool,
    /// `TrapDetectDC`.
    pub detect_dc: i32,
    /// `TrapDisarmable`.
    pub disarmable: bool,
    /// `DisarmDC`.
    pub disarm_dc: i32,
    /// `TrapOneShot`: spent after it fires.
    pub one_shot: bool,
    /// The trap can still fire and be disarmed.
    pub armed: bool,
    /// Visible to the whole party (found, or laid by it).
    pub flagged: bool,
    /// Who found it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub detected_by: BTreeSet<EntityId>,
    /// Passive searches made, by observer.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attempts: BTreeMap<EntityId, u8>,
    /// Who laid it (`GetTrapCreator`); `None` for a trap of the content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<EntityId>,
    /// The standard faction the trap acts with.
    #[serde(default)]
    pub faction: Option<i32>,
    /// A mine the party laid.
    #[serde(default)]
    pub laid: bool,
    /// A mine a script placed with `SpawnMine` (KotOR II; saved only while
    /// true). Unlike a laid one it is found by the passive search unless
    /// its creator is a party member.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spawned: bool,
    /// The Demolitions skill of the creature that placed
    /// the mine, as `GetSkillRank` read it then. Left out while 0.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub owner_demolitions: i32,
    /// The model of a laid mine (its descriptor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Who last disarmed it (`GetLastDisarmed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disarmed_by: Option<EntityId>,
    /// Times it fired.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub fired: u32,
}

/// Counters (tooling; saved).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrapStats {
    /// Events by name (`searched`, `detected`, `fired`, `disarmed`,
    /// `recovered`, `laid`, `bad_failure`, `failed`, `script_missing`,
    /// `search_unseen` (a search a wall or closed door stopped),
    /// `kit_missing`).
    pub counts: BTreeMap<String, u64>,
}

/// The trap state of a world (ADR-0030 amendment 3). Left out of a
/// checkpoint while empty, so a world that never met a trap saves what it
/// saved before.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrapState {
    /// `traps.2da`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<TrapRow>,
    /// The trap objects.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub traps: BTreeMap<EntityId, TrapInfo>,
    /// The last trap each party member found (`GetLastTrapDetected`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_detected: BTreeMap<EntityId, EntityId>,
    /// Counters.
    #[serde(skip)] // ADR-0059: in the debug section
    pub stats: TrapStats,
    /// Faces tests forced for the next trap rolls (not content).
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub forced: VecDeque<u32>,
    /// Rolls drawn, forced ones included (the key of the next attempt).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub draws: u32,
}

impl TrapStats {
    fn is_empty(&self) -> bool {
        self.counts.is_empty()
    }
}

impl TrapState {
    /// Whether nothing was ever read or made (the checkpoint skips it).
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.rows.is_empty()
            && self.traps.is_empty()
            && self.last_detected.is_empty()
            && self.stats.is_empty()
            && self.forced.is_empty()
            && self.draws == 0
    }

    /// The faction of a trap object (see [`World::faction_of`]).
    #[must_use]
    pub fn faction_of(&self, entity: EntityId) -> Option<i32> {
        self.traps.get(&entity).and_then(|t| t.faction)
    }

    pub(crate) fn count(&mut self, key: &str) {
        *self.stats.counts.entry(key.to_owned()).or_insert(0) += 1;
    }
}

/// What the module load found about the trap objects (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrapLoadReport {
    /// Objects with `TrapFlag`.
    pub total: usize,
    /// Of those, `TrapDetectable`.
    pub detectable: usize,
    /// `TrapDisarmable`.
    pub disarmable: usize,
    /// `TrapOneShot`.
    pub one_shot: usize,
    /// Naming a `Faction`.
    pub with_faction: usize,
    /// Naming an `OnTrapTriggered` script.
    pub with_script: usize,
    /// By `TrapType`.
    pub by_type: BTreeMap<i32, usize>,
    /// Smallest and largest `TrapDetectDC`.
    pub detect_dc: Option<(i32, i32)>,
    /// Smallest and largest `DisarmDC`.
    pub disarm_dc: Option<(i32, i32)>,
}

/// What [`World::place_mine`] makes a mine from.
struct MineSpec {
    creator: Option<EntityId>,
    faction: Option<i32>,
    trap_type: i32,
    at: Position,
    detect_dc: i32,
    disarm_dc: i32,
    /// Known to the party from the start (laid by a party member).
    laid: bool,
}

fn int_of(instance: &Struct, template: Option<&Struct>, label: &str) -> Option<i32> {
    instance
        .get_integer(label)
        .or_else(|| template.and_then(|t| t.get_integer(label)))
        .and_then(|v| i32::try_from(v).ok())
}

fn script_named(instance: &Struct, template: Option<&Struct>, label: &str) -> bool {
    let read = |s: &Struct| {
        s.get_resref(label)
            .map(|r| r.as_str().trim().to_owned())
            .or_else(|| s.get_string(label).map(|v| v.trim().to_owned()))
            .is_some_and(|v| !v.is_empty())
    };
    read(instance) || template.is_some_and(read)
}

impl TrapLoadReport {
    /// Counts one GIT object of `kind` (does nothing without `TrapFlag`).
    pub(crate) fn record(
        &mut self,
        kind: EntityKind,
        template: Option<&Struct>,
        instance: &Struct,
    ) {
        if !matches!(
            kind,
            EntityKind::Door | EntityKind::Placeable | EntityKind::Trigger
        ) || int_of(instance, template, "TrapFlag").unwrap_or(0) == 0
        {
            return;
        }
        let flag = |l: &str| int_of(instance, template, l).unwrap_or(0) != 0;
        self.total += 1;
        self.detectable += usize::from(flag("TrapDetectable"));
        self.disarmable += usize::from(flag("TrapDisarmable"));
        self.one_shot += usize::from(flag("TrapOneShot"));
        self.with_faction += usize::from(int_of(instance, template, "Faction").is_some());
        self.with_script += usize::from(script_named(instance, template, "OnTrapTriggered"));
        *self
            .by_type
            .entry(int_of(instance, template, "TrapType").unwrap_or(0))
            .or_insert(0) += 1;
        let range = |slot: &mut Option<(i32, i32)>, v: i32| {
            *slot = Some(slot.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
        };
        range(
            &mut self.detect_dc,
            int_of(instance, template, "TrapDetectDC").unwrap_or(0),
        );
        range(
            &mut self.disarm_dc,
            int_of(instance, template, "DisarmDC").unwrap_or(0),
        );
    }
}

/// A key for a keyed draw: a mix of the parts (splitmix64 steps).
fn mix(parts: &[u64]) -> u64 {
    let mut h: u64 = 0x9E37_79B9_7F4A_7C15;
    for p in parts {
        h = h.wrapping_add(*p).wrapping_add(0x9E37_79B9_7F4A_7C15);
        h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 31;
    }
    h
}

fn ground_dist_mm(a: Position, b: Position) -> i64 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    i64::try_from(u128::try_from(dx * dx + dy * dy).unwrap_or(0).isqrt()).unwrap_or(i64::MAX)
}

impl World {
    /// The trap state (tooling, tests).
    #[must_use]
    pub fn traps(&self) -> &TrapState {
        &self.traps
    }

    /// The trap data of an object, armed or spent.
    #[must_use]
    pub fn trap_info(&self, id: EntityId) -> Option<&TrapInfo> {
        self.traps.traps.get(&id)
    }

    /// Whether `id` is a trap that can still fire (`GetIsTrapped`).
    #[must_use]
    pub fn is_trapped(&self, id: EntityId) -> bool {
        self.traps.traps.get(&id).is_some_and(|t| t.armed)
    }

    /// Whether the party can see the trap (found, or laid by the party).
    #[must_use]
    pub fn trap_seen(&self, id: EntityId) -> bool {
        self.traps
            .traps
            .get(&id)
            .is_some_and(|t| t.armed && (t.flagged || t.laid))
    }

    /// Reads the trap fields of a GIT object (module load).
    pub(crate) fn read_trap_object(
        &mut self,
        id: EntityId,
        kind: EntityKind,
        template: Option<&Struct>,
        instance: &Struct,
    ) {
        if !matches!(
            kind,
            EntityKind::Door | EntityKind::Placeable | EntityKind::Trigger
        ) || int_of(instance, template, "TrapFlag").unwrap_or(0) == 0
        {
            return;
        }
        let flag = |l: &str| int_of(instance, template, l).unwrap_or(0) != 0;
        let hostile = self.script_constant("STANDARD_FACTION_HOSTILE_1", DEFAULT_TRAP_FACTION);
        self.traps.traps.insert(
            id,
            TrapInfo {
                trap_type: int_of(instance, template, "TrapType").unwrap_or(0),
                detectable: flag("TrapDetectable"),
                detect_dc: int_of(instance, template, "TrapDetectDC").unwrap_or(0),
                disarmable: flag("TrapDisarmable"),
                disarm_dc: int_of(instance, template, "DisarmDC").unwrap_or(0),
                one_shot: flag("TrapOneShot"),
                armed: true,
                flagged: false,
                detected_by: BTreeSet::new(),
                attempts: BTreeMap::new(),
                creator: None,
                faction: Some(int_of(instance, template, "Faction").unwrap_or(hostile)),
                laid: false,
                spawned: false,
                owner_demolitions: 0,
                model: None,
                disarmed_by: None,
                fired: 0,
            },
        );
    }

    /// The row of a trap type.
    pub(crate) fn trap_row(&self, trap_type: i32) -> Option<&TrapRow> {
        usize::try_from(trap_type)
            .ok()
            .and_then(|i| self.traps.rows.get(i))
    }

    /// The middle of the trap's area: the polygon's mean point, else the
    /// object's position.
    #[must_use]
    pub fn trap_center(&self, id: EntityId) -> Option<Position> {
        let here = self.entities.get(&id)?.position;
        let poly = self.script.as_deref().and_then(|s| s.polygons.get(&id));
        let Some(poly) = poly.filter(|p| !p.is_empty()) else {
            return Some(here);
        };
        let n = i64::try_from(poly.len()).unwrap_or(1);
        let sx: i64 = poly.iter().map(|p| i64::from(p.x)).sum();
        let sy: i64 = poly.iter().map(|p| i64::from(p.y)).sum();
        Some(Position::new(sx / n, sy / n, here.z_mm))
    }

    /// The corners of the trap's area on the ground, in order, at the
    /// object's height (a read-only view for presentation); empty when the
    /// trap has no polygon (a door or placeable, or no script engine).
    #[must_use]
    pub fn trap_area(&self, id: EntityId) -> Vec<Position> {
        let Some(entity) = self.entities.get(&id) else {
            return Vec::new();
        };
        let z = entity.position.z_mm;
        self.script
            .as_deref()
            .and_then(|s| s.polygons.get(&id))
            .map(|poly| {
                poly.iter()
                    .map(|p| Position::new(i64::from(p.x), i64::from(p.y), z))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether disarming the trap can give a kit back (its type has a kit
    /// item), the condition under which `RecoverTrap` is not refused for the
    /// type; for presentation.
    #[must_use]
    pub fn trap_recoverable(&self, id: EntityId) -> bool {
        self.traps
            .traps
            .get(&id)
            .and_then(|i| self.trap_row(i.trap_type))
            .is_some_and(|r| r.item.is_some())
    }

    /// One d20 of the trap stream, keyed by the trap, the party member, what
    /// the roll is for and how many rolls came before (a forced face first).
    pub(crate) fn trap_roll(&mut self, trap: EntityId, who: EntityId, purpose: u64) -> u32 {
        self.trap_die(20, trap, who, purpose)
    }

    /// One die of `sides` faces from the trap stream, keyed as
    /// [`World::trap_roll`] is (a forced face is clamped to the die).
    pub(crate) fn trap_die(
        &mut self,
        sides: u32,
        trap: EntityId,
        who: EntityId,
        purpose: u64,
    ) -> u32 {
        self.traps.draws = self.traps.draws.saturating_add(1);
        if let Some(face) = self.traps.forced.pop_front() {
            return face.clamp(1, sides);
        }
        let mut rng = ChaCha8Rng::from_seed(self.combat.dice.seed());
        rng.set_stream(TRAP_STREAM);
        let scope = stream_key(
            StreamDomain::Trap,
            &[
                self.stream_identity(trap),
                self.stream_identity(who),
                purpose,
            ],
        );
        let key = mix(&[scope, self.combat.dice.next_ordinal(scope)]);
        rng.set_word_pos(u128::from(key >> 4) * 16);
        use cotoroid_rules::Dice;
        cotoroid_rules::SeededDice::from_generator(rng)
            .roll_die(sides)
            .unwrap_or(1)
    }

    /// **Test-only.** Faces for the next trap rolls.
    #[doc(hidden)]
    pub fn force_trap_rolls(&mut self, faces: impl IntoIterator<Item = u32>) {
        self.traps.forced.extend(faces);
    }

    /// **Test-only.** The party has found this trap.
    #[doc(hidden)]
    pub fn test_find_trap(&mut self, trap: EntityId) {
        if let Some(t) = self.traps.traps.get_mut(&trap) {
            t.flagged = true;
        }
    }

    /// The Awareness value of a party member.
    pub(crate) fn awareness_value(&self, who: EntityId) -> i32 {
        let row = self.script_constant("SKILL_AWARENESS", 3);
        self.skill_value(who, row).unwrap_or(0)
    }

    /// Step 4b of the tick: the passive search (see the module docs).
    pub(crate) fn trap_phase(&mut self) {
        if self.traps.traps.is_empty() {
            return;
        }
        let gone: Vec<EntityId> = self
            .traps
            .traps
            .keys()
            .copied()
            .filter(|id| !self.entities.contains_key(id))
            .collect();
        for id in gone {
            self.traps.traps.remove(&id);
        }
        let observers: Vec<(EntityId, Position)> = self
            .control
            .party()
            .iter()
            .filter(|m| !self.is_dead(**m))
            .filter_map(|m| self.entities.get(m).map(|e| (*m, e.position)))
            .collect();
        if observers.is_empty() {
            return;
        }
        let candidates: Vec<EntityId> = self
            .traps
            .traps
            .iter()
            .filter(|(_, t)| t.armed && t.detectable && !t.flagged && !t.laid)
            .map(|(id, _)| *id)
            .collect();
        let now = self.tick().0;
        let party: Vec<EntityId> = self.control.party().to_vec();
        for trap in candidates {
            let Some(center) = self.trap_center(trap) else {
                continue;
            };
            for (who, at) in &observers {
                // Standing idle (not walking, steering or fighting) is the
                // long-reach, ten-point tier; anything else the short one.
                let still = self.entities.get(who).is_some_and(|e| {
                    e.locomotion.gait().is_none() && e.locomotion.goal().is_none()
                }) && !self.in_combat(*who);
                let (period, range, context) = if still {
                    (
                        DETECT_STILL_PERIOD_TICKS,
                        DETECT_STILL_RANGE_MM,
                        DETECT_CONTEXT_BONUS,
                    )
                } else {
                    (DETECT_MOVING_PERIOD_TICKS, DETECT_MOVING_RANGE_MM, 0)
                };
                if !now.is_multiple_of(period) || ground_dist_mm(*at, center) > range {
                    continue;
                }
                // Design decision: a trap behind
                // a wall or a closed door is not searched (a trapped door
                // does not hide its own trap). A world without a sight index
                // has no walls, so its line is clear.
                if self.line_of_sight_ignoring(*at, center, &[trap]) == Some(false) {
                    self.traps.count("search_unseen");
                    continue;
                }
                let dc = self.traps.traps.get(&trap).map_or(0, |t| t.detect_dc);
                let roll = self.trap_die(DETECT_DIE, trap, *who, 1);
                let bonus = self.awareness_value(*who).saturating_add(context);
                self.traps.count("searched");
                if let Some(t) = self.traps.traps.get_mut(&trap) {
                    let n = t.attempts.entry(*who).or_insert(0);
                    *n = n.saturating_add(1);
                }
                if i64::from(roll) + i64::from(bonus) >= i64::from(dc) {
                    self.traps.count("detected");
                    if let Some(t) = self.traps.traps.get_mut(&trap) {
                        t.flagged = true;
                        t.detected_by.insert(*who);
                        // Shared with every party member.
                        t.detected_by.extend(party.iter().copied());
                    }
                    self.traps.last_detected.insert(*who, trap);
                    let tick = self.tick();
                    self.out.push(CoreEvent::TrapDetected {
                        tick,
                        trap,
                        detector: *who,
                        roll,
                        bonus,
                        dc,
                    });
                    break;
                }
            }
        }
    }

    /// A creature entered a trigger's area (called from the trigger phase):
    /// fires the trap there if the rules say so.
    pub(crate) fn trap_entered(&mut self, trap: EntityId, mover: EntityId) {
        let Some(info) = self.traps.traps.get(&trap) else {
            return;
        };
        if !info.armed || self.is_dead(mover) {
            return;
        }
        if self.trap_would_fire_on(trap, mover) {
            self.fire_trap(trap, Some(mover));
        }
    }

    /// **Test-only.** `mover` enters `trap`'s area now (the load puts the
    /// creatures already inside as occupants, and only the party can be sent
    /// walking).
    #[doc(hidden)]
    pub fn test_enter_trap(&mut self, trap: EntityId, mover: EntityId) {
        self.trap_entered(trap, mover);
    }

    /// Whether `creature` is immune to traps (`IMMUNITY_TYPE_TRAP`, channel 5).
    pub(crate) fn trap_immune(&self, creature: EntityId) -> bool {
        self.is_immune_to(creature, self.script_constant("IMMUNITY_TYPE_TRAP", 5))
    }

    /// Whether a feat keeps mines from firing under `mover`
    /// (`GameTraits::mine_feats`): its own Mine Immunity, or Point Guard of
    /// the one who leads the party `mover` belongs to. Neither stops a mine
    /// that is set off by force.
    fn mine_feat_spares(&self, mover: EntityId) -> bool {
        if !self.game.traits().mine_feats {
            return false;
        }
        let has = |id, (name, row): (&str, i32)| self.has_feat(id, self.script_constant(name, row));
        has(mover, MINE_IMMUNITY_FEAT)
            || (self.control.in_party(mover)
                && self
                    .control
                    .leader()
                    .is_some_and(|leader| has(leader, POINT_GUARD_FEAT)))
    }

    /// The step-on gate. All three: the entering creature's
    /// reputation toward the trap's placer (a laid mine) or toward the trap
    /// (content) is at most 10, its faction differs from the trap's and it is
    /// not immune to traps. A creature without a faction falls back to the
    /// party rule (provisional).
    pub(crate) fn trap_would_fire_on(&self, trap: EntityId, mover: EntityId) -> bool {
        let Some(info) = self.traps.traps.get(&trap) else {
            return false;
        };
        if self.trap_immune(mover) || self.mine_feat_spares(mover) {
            return false;
        }
        let (Some(theirs), Some(ours)) = (self.faction_of(mover), info.faction) else {
            return !info.laid && self.control.in_party(mover);
        };
        if theirs == ours {
            return false;
        }
        let reputation = match info.creator.filter(|c| self.entities.contains_key(c)) {
            Some(creator) => self.reputation_of(mover, creator),
            None => Some(self.faction.reputation(theirs, ours)),
        };
        reputation.is_some_and(|r| r <= TRAP_HOSTILE_MAX)
    }

    /// A severe disarm or set failure forces the trap off at `actor`: it
    /// bypasses reputation and faction, but not trap immunity.
    /// Whether it fired.
    pub(crate) fn fire_trap_forced(&mut self, trap: EntityId, actor: EntityId) -> bool {
        if self.trap_immune(actor) {
            self.traps.count("forced_immune");
            return false;
        }
        self.fire_trap(trap, Some(actor));
        true
    }

    /// Sets the trap off (see the module docs). The trap's script runs now
    /// with the trap as `OBJECT_SELF` and `victim` as the entering object.
    pub(crate) fn fire_trap(&mut self, trap: EntityId, victim: Option<EntityId>) {
        let Some(info) = self.traps.traps.get(&trap) else {
            return;
        };
        let base_type = info.trap_type;
        let spent = info.one_shot || info.laid;
        let tick = self.tick();
        self.out.push(CoreEvent::TrapTriggered {
            tick,
            trap,
            victim,
            base_type,
        });
        self.traps.count("fired");
        if let Some(t) = self.traps.traps.get_mut(&trap) {
            t.fired = t.fired.saturating_add(1);
        }
        let owner = ScriptObject::Entity(trap);
        let hook_name = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .and_then(|o| o.hooks.get(&ScriptHook::TrapTriggered).cloned());
        let name = hook_name.or_else(|| {
            self.trap_row(base_type)
                .map(|r| r.script.clone())
                .filter(|s| !s.is_empty())
        });
        let program = name.and_then(|n| {
            self.script
                .as_deref()
                .and_then(|s| s.engine.program(&n).cloned())
        });
        match program {
            Some(program) => {
                let data = EventData {
                    entering: victim.map(ScriptObject::Entity),
                    ..EventData::default()
                };
                let _ = self.run_program(
                    &program,
                    None,
                    owner,
                    ScriptSource::Hook(ScriptHook::TrapTriggered),
                    data,
                );
            }
            None => self.traps.count("script_missing"),
        }
        // Spent once its script has run (the script still sees it armed).
        if spent && let Some(t) = self.traps.traps.get_mut(&trap) {
            t.armed = false;
        }
        if spent {
            self.remove_trap_trigger(trap);
        }
    }

    /// Removes a spent or disarmed trap that is a trigger: a floor mine,
    /// whoever laid it. Content looks for such a mine by its
    /// tag to learn whether the floor is clear.
    fn remove_trap_trigger(&mut self, trap: EntityId) {
        if self
            .entities
            .get(&trap)
            .is_some_and(|e| e.kind == EntityKind::Trigger)
        {
            let now = self.now();
            self.queue_job(now, Job::destroy(trap));
        }
    }

    /// Disarms `trap`: it no longer fires, `OnDisarm` is queued and
    /// `GetLastDisarmed` answers `by`. A trigger is removed.
    pub(crate) fn disarm_trap_object(&mut self, trap: EntityId, by: EntityId) {
        if let Some(t) = self.traps.traps.get_mut(&trap) {
            t.armed = false;
            t.disarmed_by = Some(by);
        }
        self.traps.count("disarmed");
        let now = self.now();
        let owner = ScriptObject::Entity(trap);
        let has_hook = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Disarm));
        if has_hook {
            self.queue_job(
                now,
                Job::Hook {
                    owner,
                    hook: ScriptHook::Disarm,
                    data: EventData::default(),
                },
            );
        }
        self.remove_trap_trigger(trap);
    }

    /// Lays a mine of `trap_type` at `at` for `creator`: a trigger object
    /// with a square area, flagged for the party. Returns it, or `None` when
    /// the world cannot hold another made object.
    pub(crate) fn make_mine(
        &mut self,
        creator: EntityId,
        trap_type: i32,
        at: Position,
    ) -> Option<EntityId> {
        let row = self.trap_row(trap_type)?;
        let (detect_dc, disarm_dc) = (row.detect_mod, row.disarm_mod);
        let faction = self.faction_of(creator);
        self.place_mine(MineSpec {
            creator: Some(creator),
            faction,
            trap_type,
            at,
            detect_dc,
            disarm_dc,
            laid: true,
        })
    }

    /// `SpawnMine` (KotOR II): an active mine of
    /// `traps.2da` row `trap_type` at `at`, its DCs the bases plus the
    /// row's modifiers. Without a creator it acts with the hostile
    /// faction (the party is vulnerable to it) and is for the party to find;
    /// with one it takes the creator's faction, and is known to the party
    /// when the creator is a party member. Returns it, or `None` when the
    /// row is missing or the world cannot hold another made object.
    pub(crate) fn spawn_mine(
        &mut self,
        creator: Option<EntityId>,
        trap_type: i32,
        at: Position,
        detect_base: i32,
        disarm_base: i32,
    ) -> Option<EntityId> {
        let row = self.trap_row(trap_type)?;
        let detect_dc = detect_base.saturating_add(row.detect_mod);
        let disarm_dc = disarm_base.saturating_add(row.disarm_mod);
        let faction = match creator {
            Some(c) => self.faction_of(c),
            None => Some(self.script_constant("STANDARD_FACTION_HOSTILE_1", DEFAULT_TRAP_FACTION)),
        };
        let party_made = creator.is_some_and(|c| self.control.in_party(c));
        self.place_mine(MineSpec {
            creator,
            faction,
            trap_type,
            at,
            detect_dc,
            disarm_dc,
            laid: party_made,
        })
    }

    fn place_mine(&mut self, spec: MineSpec) -> Option<EntityId> {
        let MineSpec {
            creator,
            faction,
            trap_type,
            at,
            detect_dc,
            disarm_dc,
            laid,
        } = spec;
        if self.script.is_none() || self.objects.created.len() >= crate::spawn::MAX_CREATED {
            return None;
        }
        let row = self.trap_row(trap_type).cloned()?;
        let skill = self.demolitions_row();
        let owner_demolitions = creator
            .filter(|c| !self.skill_untrained_blocked(*c, skill))
            .and_then(|c| self.skill_value(c, skill))
            .map_or(0, |v| v.max(0));
        let id = self.spawn(EntityKind::Trigger, at, Facing::default(), 0, None);
        let half = MINE_HALF_WIDTH_MM;
        let (cx, cy) = (
            i32::try_from(at.x_mm).unwrap_or(0),
            i32::try_from(at.y_mm).unwrap_or(0),
        );
        if let Some(state) = self.script.as_deref_mut() {
            state.objects.insert(id, ObjState::new(String::new()));
            state.polygons.insert(
                id,
                vec![
                    Point2::new(cx.saturating_sub(half), cy.saturating_sub(half)),
                    Point2::new(cx.saturating_add(half), cy.saturating_sub(half)),
                    Point2::new(cx.saturating_add(half), cy.saturating_add(half)),
                    Point2::new(cx.saturating_sub(half), cy.saturating_add(half)),
                ],
            );
        }
        self.traps.traps.insert(
            id,
            TrapInfo {
                trap_type,
                detectable: true,
                detect_dc,
                disarmable: true,
                disarm_dc,
                one_shot: true,
                armed: true,
                flagged: laid,
                detected_by: BTreeSet::new(),
                attempts: BTreeMap::new(),
                creator,
                faction,
                laid,
                spawned: !laid,
                owner_demolitions,
                model: row.model.clone(),
                disarmed_by: None,
                fired: 0,
            },
        );
        let tick = self.tick();
        self.objects.created.push(crate::spawn::CreatedRecord {
            id,
            kind: EntityKind::Trigger,
            template: String::new(),
            position: at,
            facing: Facing::default(),
            tick: tick.0,
        });
        *self
            .objects
            .stats
            .created
            .entry("trigger".to_owned())
            .or_insert(0) += 1;
        let descriptor = cotoroid_protocol::EntityDescriptor {
            id,
            kind: EntityKind::Trigger,
            tag: None,
            template: None,
            model: row.model,
            head: None,
            git_index: None,
            sound_audio: None,
        };
        self.objects.descriptors.push(descriptor.clone());
        self.out.push(CoreEvent::ObjectCreated {
            tick,
            descriptor,
            creator,
        });
        self.traps.count(if laid { "laid" } else { "spawned" });
        Some(id)
    }

    /// `SetTrapDetectedBy`: `who` has found `trap` (the whole party sees it
    /// from now on). `false` when `trap` is not a trap.
    pub(crate) fn set_trap_detected(&mut self, trap: EntityId, who: EntityId) -> bool {
        let Some(t) = self.traps.traps.get_mut(&trap) else {
            return false;
        };
        t.flagged = true;
        t.detected_by.insert(who);
        self.traps.last_detected.insert(who, trap);
        true
    }

    /// `SetTrapDisabled`: the trap no longer fires.
    pub(crate) fn disable_trap(&mut self, trap: EntityId) {
        if let Some(t) = self.traps.traps.get_mut(&trap) {
            t.armed = false;
        }
    }

    /// The model of a laid mine, for the descriptor of an object made at run
    /// time that a restore rebuilds.
    pub(crate) fn mine_model(&self, id: EntityId) -> Option<Option<String>> {
        self.traps
            .traps
            .get(&id)
            .filter(|t| t.laid || t.spawned)
            .map(|t| t.model.clone())
    }

    /// The traps the party can see, for the snapshot.
    pub(crate) fn trap_views(&self) -> Vec<TrapView> {
        self.traps
            .traps
            .iter()
            .filter(|(id, t)| t.armed && (t.flagged || t.laid) && self.entities.contains_key(id))
            .map(|(id, t)| TrapView {
                entity: *id,
                base_type: t.trap_type,
                disarmable: t.disarmable,
                laid: t.laid,
            })
            .collect()
    }

    /// Adds the trap kits the table names to the world's item templates, so
    /// a recovered trap can give its kit back (module load).
    pub(crate) fn add_trap_kit_templates(&mut self, read: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        let names: BTreeSet<String> = self
            .traps
            .rows
            .iter()
            .filter_map(|r| r.item.clone())
            .collect();
        let Some(stat) = std::sync::Arc::get_mut(&mut self.items.stat) else {
            return;
        };
        for name in names {
            if stat.templates.contains_key(&name) {
                continue;
            }
            let parsed = read(&name)
                .and_then(|b| cotoroid_formats::gff::Gff::parse(&b).ok())
                .and_then(|g| cotoroid_formats::uti::Uti::from_gff(&g).ok());
            if let Some(u) = parsed {
                stat.templates.insert(name, u);
            }
        }
    }
}

impl World {
    /// **Test-only.** Sets `trap` off with `victim` as the creature that
    /// entered, as the trigger phase does (the T1 tests fire the content's
    /// own trap scripts this way).
    #[doc(hidden)]
    pub fn force_fire_trap(&mut self, trap: EntityId, victim: Option<EntityId>) {
        self.fire_trap(trap, victim);
    }
}

impl World {
    /// `DetonateMine` (KotOR II): the mine goes at once, with
    /// no damage of its own and no trap script; it can no longer fire. A
    /// mine that is a trigger or a placeable is removed; a door stays,
    /// without its trap. `false` when `trap` is not a trap.
    pub(crate) fn detonate_mine(&mut self, trap: EntityId) -> bool {
        let Some(info) = self.traps.traps.get_mut(&trap) else {
            return false;
        };
        info.armed = false;
        self.traps.count("detonated");
        if self
            .entities
            .get(&trap)
            .is_some_and(|e| matches!(e.kind, EntityKind::Trigger | EntityKind::Placeable))
        {
            let now = self.now();
            self.queue_job(now, Job::destroy(trap));
        }
        true
    }
}

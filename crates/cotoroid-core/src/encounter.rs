// SPDX-License-Identifier: GPL-3.0-or-later

//! Encounters spawn creatures (ADR-0053 and its amendment 1).
//!
//! * **Admission.** An encounter evaluates admission only while
//!   it is active and not started. A crossing into its polygon (the trigger
//!   phase) records `LastEntered` and scans everything inside the polygon: a
//!   candidate qualifies when it is not dead (a party member always counts
//!   as alive) and the encounter's `Faction` holds it hostile (reputation
//!   at most 10). With `PlayerOnly`, the candidate must also be the player
//!   character or a party member. Stealth does not gate. Fights do not block.
//!   Activation (`SetEncounterActive(TRUE)`), the respawn timer and the
//!   module load (construction) scan the occupants the same way. Creatures
//!   that stay inside do not re-fire.
//! * **The budget.** `AreaPoints` is the sum of
//!   [`challenge_micro`] over every living hostile creature in a 30 m box
//!   around `LastEntered` (the player character's full level, any other
//!   creature's level halved, rounded down). When it is not 0,
//!   `DifficultyIndex = trunc(log1.5(AreaPoints / 4) + 0.5) + DifficultyMod`
//!   (`encdifficulty.2da` column `value` at the encounter's difficulty row,
//!   which `SetEncounterDifficulty` replaces), and `SpawnPool` grows by the
//!   challenge value of `DifficultyIndex - 1`.
//! * **The list.** [`plan_spawn_list`]: `CreatureList` sorted
//!   by `CR`, highest first; unspent `SingleSpawn` rows first; 10 % slack;
//!   equal-`CR` rows drawn uniformly; a split fallback and a minimum-count
//!   fallback up to `RecCreatures`; at most `MaxCreatures` alive plus
//!   queued; `SpawnPool` below the cheapest row's cost is cleared.
//! * **Spawning.** One creature per encounter update (one core
//!   tick), at the spawn point farthest from `LastEntered`, on the walkmesh
//!   within 20 m of it, facing its `Orientation` (a compass bearing); with
//!   no spawn point, or none placeable, within 40 m of the encounter's own
//!   position facing `Orientation` 0; else the entry is dropped (counted).
//!   No appear animation.
//! * **Exhaustion and respawn.** A spawned creature leaves the
//!   count when it dies or is destroyed. When the count and the queue are
//!   empty, `OnExhausted` runs, the `SingleSpawn` rows are unspent, the
//!   encounter becomes inactive and not started, and with `Reset` the world
//!   tick is stamped. Once `ResetTime` seconds of the world clock have run
//!   (the clock is the world's, carried across
//!   modules, so it runs while the player is away) and the respawns allow
//!   (`-1`: no limit), the encounter is active again, counts a respawn,
//!   scans its occupants at once and clears its pools.
//! * **Scripts.** `OnEntered` and `OnExit` run for every crossing (the
//!   earlier hostility filter is gone); `OnHeartbeat` only while active.
//!
//! **Kept from the provisional build** (research unverified): a crossing or
//! scan during a conversation or a modal screen waits (saved) for free play,
//! and the queue does not drain during one.
//!
//! All draws are pure: the stream comes from the encounter's stable identity
//! and how many waves it has started (ADR-0051), so no generator position is
//! saved and nothing else's dice move. Budget arithmetic is in integer
//! millionths of a challenge point; the only floating-point step is the
//! logarithm of the budget, done with IEEE multiplications and one `sqrt`.
//!
//! The data read from content ([`EncounterStatic`]) is built at module load
//! and again on a restore, is not saved, and is not part of the spawn catalog,
//! the item templates or the kits. Only what an encounter has done is saved
//! ([`EncounterRuntime`]), and an encounter that has done nothing has no
//! entry.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::{
    EntityId, EntityKind, Facing, PlayContext, Position, ScriptObject, ScriptSource,
};
use cotoroid_rules::{Dice, SeededDice};
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;
use serde::{Deserialize, Serialize};

use crate::combat::dice::{StreamDomain, stream_key};
use crate::faction::HOSTILE_MAX;
use crate::geometry::{Point2, polygon_contains, round_half_even_saturating};
use crate::items::ItemStatic;
use crate::script::{EventData, SpawnTemplate};
use crate::spawn::SpawnCatalog;
use crate::world::{TICK_RATE_HZ, World, from_mm3, to_mm3};

/// The most creatures one encounter keeps alive and queued, whatever its
/// `MaxCreatures` says (a guard against absurd content, not a game rule).
pub const MAX_CREATURES_CAP: i32 = 64;

/// One challenge point in the integer unit of the budget (millionths).
pub const POINT: i64 = 1_000_000;

/// The half-width of the box scanned around `LastEntered`, mm.
const SCAN_HALF_MM: i64 = 30_000;
/// How far from a spawn point a walkable position may be, mm.
const SPAWN_POINT_REACH_MM: i64 = 20_000;
/// How far from the encounter's position the fallback may be, mm.
const FALLBACK_REACH_MM: i64 = 40_000;
/// The split fallback's margin (0.001 point).
const SPLIT_MARGIN: i64 = 1_000;

/// One entry of a UTE's `CreatureList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatureRow {
    /// The creature template (lowercase).
    pub resref: String,
    /// `CR`, in thousandths (negative and not-a-number read as 0).
    pub cr_milli: i64,
    /// `SingleSpawn`: at most once a wave cycle.
    pub single: bool,
}

/// What a placed encounter is, from its UTE and GIT entry.
///
/// Its serialised form is part of the encounter content digest a save
/// carries, so fields added after ADR-0053 are not serialised (they are
/// read from the same UTE and GIT entry the digested fields come from).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EncounterDef {
    /// `DifficultyIndex`: the row of `encdifficulty.2da` whose `value` is the
    /// `DifficultyMod` of the budget.
    pub difficulty_index: i32,
    /// `Faction`, when the template has one.
    pub faction: Option<i32>,
    /// `MaxCreatures` (default 8).
    pub max_creatures: i32,
    /// `RecCreatures` (default 2).
    pub rec_creatures: i32,
    /// `PlayerOnly`.
    pub player_only: bool,
    /// `Reset`.
    pub reset: bool,
    /// `ResetTime`, in ticks.
    pub reset_ticks: u64,
    /// `Respawns` (-1: no limit).
    pub respawns: i32,
    /// `SpawnOption` (1 is the only value that respawns).
    pub spawn_option: i32,
    /// The template names an `OnExhausted` script.
    pub on_exhausted: bool,
    /// `CreatureList`, in file order.
    pub rows: Vec<CreatureRow>,
    /// `SpawnPointList` of the GIT entry: the position, and the stored
    /// `Orientation` read as a counter-clockwise bearing (as ADR-0053 read
    /// it). In the original, `Orientation` is a compass bearing, so a spawned
    /// creature faces the negation of this facing ([`spawn_facing`]).
    pub spawn_points: Vec<(Position, Facing)>,
    /// The encounter's own position (the fallback). Not digested.
    #[serde(skip)]
    pub position: Position,
    /// The `OnExhausted` script, lowercase. Not digested.
    #[serde(skip)]
    pub on_exhausted_script: Option<String>,
}

/// The facing of a creature spawned at a point of
/// [`EncounterDef::spawn_points`]: direction `(sin O, cos O)`, which
/// is the stored counter-clockwise facing negated.
#[must_use]
pub fn spawn_facing(stored: Facing) -> Facing {
    Facing(stored.0.wrapping_neg())
}

/// A float field of a template as thousandths.
fn milli(value: f64) -> i64 {
    if value.is_finite() && value > 0.0 {
        round_half_even_saturating(value * 1000.0)
    } else {
        0
    }
}

fn int_field(s: &Struct, label: &str, default: i32) -> i32 {
    s.get_integer(label)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(default)
}

fn float_field(s: &Struct, label: &str) -> f64 {
    match s.get(label) {
        Some(cotoroid_formats::gff::Value::Float(v)) => f64::from(*v),
        Some(cotoroid_formats::gff::Value::Double(v)) => *v,
        _ => 0.0,
    }
}

impl EncounterDef {
    /// The definition of a UTE struct and its placement. Absent fields take
    /// the defaults of the original game (`MaxCreatures` 8, `RecCreatures` 2) or
    /// KotOR.js (`ModuleEncounter.ts`); a row with no template is left out.
    /// [`Self::position`] is `centre` until the caller sets it.
    #[must_use]
    pub fn from_ute(
        fields: &Struct,
        spawn_points: Vec<(Position, Facing)>,
        centre: Position,
    ) -> Self {
        let rows = fields
            .get_list("CreatureList")
            .unwrap_or(&[])
            .iter()
            .filter_map(|c| {
                let resref = c.get_resref("ResRef")?.as_str().trim().to_ascii_lowercase();
                (!resref.is_empty()).then(|| CreatureRow {
                    resref,
                    cr_milli: milli(float_field(c, "CR")),
                    single: int_field(c, "SingleSpawn", 0) != 0,
                })
            })
            .collect();
        let reset_time = int_field(fields, "ResetTime", 32_000).max(0);
        let on_exhausted_script = fields
            .get_resref("OnExhausted")
            .map(|r| r.as_str().trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty());
        Self {
            difficulty_index: int_field(fields, "DifficultyIndex", 1),
            faction: fields
                .get_integer("Faction")
                .and_then(|v| i32::try_from(v).ok()),
            max_creatures: int_field(fields, "MaxCreatures", 8),
            rec_creatures: int_field(fields, "RecCreatures", 2),
            player_only: int_field(fields, "PlayerOnly", 0) != 0,
            reset: int_field(fields, "Reset", 0) != 0,
            reset_ticks: u64::try_from(reset_time).unwrap_or(0) * u64::from(TICK_RATE_HZ),
            respawns: int_field(fields, "Respawns", 0),
            spawn_option: int_field(fields, "SpawnOption", 0),
            on_exhausted: on_exhausted_script.is_some(),
            rows,
            spawn_points,
            position: centre,
            on_exhausted_script,
        }
    }
}

// ---- challenge arithmetic -------------------------------------------

/// `1.5^n` in millionths, rounded half up; exact rational arithmetic for
/// `|n| <= 60`, saturating beyond.
#[must_use]
pub fn pow15_micro(n: i64) -> i64 {
    let k = n.unsigned_abs();
    if k > 60 {
        return if n > 0 { i64::MAX } else { 0 };
    }
    let k = u32::try_from(k).unwrap_or(60);
    let (num, den) = if n >= 0 {
        (3_i128.pow(k), 2_i128.pow(k))
    } else {
        (2_i128.pow(k), 3_i128.pow(k))
    };
    let v = (num * i128::from(POINT) + den / 2) / den;
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// `challenge_value(x)` of the original game for `x` in thousandths, in
/// millionths of a point: `fractionalcr.2da` steps below 1 (`0.40`, `0.30`,
/// `0.20`, `0.15`: `1.5^0` to `1.5^-3`, else `1.5^-4`), `1.5^floor(x)` from 0
/// up to 50. Above 50 (no content does) the fraction is dropped too.
#[must_use]
pub fn challenge_micro(x_milli: i64) -> i64 {
    if x_milli > 0 && x_milli < 1000 {
        let step = match x_milli {
            400.. => 0,
            300.. => 1,
            200.. => 2,
            150.. => 3,
            _ => 4,
        };
        return pow15_micro(-step);
    }
    pow15_micro(x_milli.div_euclid(1000))
}

/// `trunc(log1.5(points / 4) + 0.5)`, or `None` for no points. The
/// logarithm is found by comparing `points / 4 * sqrt(1.5)` with powers of
/// 1.5, so no platform logarithm is called.
#[must_use]
pub fn difficulty_base(area_micro: i64) -> Option<i64> {
    if area_micro <= 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let t = (area_micro as f64 / POINT as f64) * 0.25 * 1.5_f64.sqrt();
    let mut k = 0_i64;
    let mut p = 1.5_f64;
    if t >= 1.0 {
        while k < 200 && p <= t {
            k += 1;
            p *= 1.5;
        }
        Some(k)
    } else {
        while k < 200 && p * t <= 1.0 {
            k += 1;
            p *= 1.5;
        }
        Some(-k)
    }
}

// ---- the spawn list -------------------------------------------

/// What [`plan_spawn_list`] chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnPlan {
    /// Indices into the rows, in spawn order.
    pub picks: Vec<usize>,
    /// The `SingleSpawn` rows spent after the choice (indices into the rows).
    pub spent: BTreeSet<usize>,
    /// The split fallback replaced a pick.
    pub split: bool,
    /// The minimum-count fallback added picks.
    pub minimum: bool,
    /// `SpawnPool` is below the cheapest row's cost and is cleared.
    pub clamp: bool,
}

/// Builds the spawn list. `usable[i]` leaves out rows that cannot be
/// made; `spent` are the `SingleSpawn` rows already used this cycle;
/// `slots` is `MaxCreatures` less those alive and queued; `rec_target` is
/// `RecCreatures` less those alive (at most `slots`); `pool` is `SpawnPool`
/// in millionths. `draw(n)` is a uniform number in `0..n`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn plan_spawn_list(
    rows: &[CreatureRow],
    usable: &[bool],
    spent: &BTreeSet<usize>,
    slots: usize,
    rec_target: usize,
    pool: i64,
    draw: &mut dyn FnMut(u32) -> u32,
) -> SpawnPlan {
    let mut plan = SpawnPlan {
        spent: spent.clone(),
        ..SpawnPlan::default()
    };
    let mut order: Vec<usize> = (0..rows.len())
        .filter(|&i| usable.get(i).copied().unwrap_or(false))
        .collect();
    // Highest CR first; equal CRs keep file order.
    order.sort_by(|a, b| rows[*b].cr_milli.cmp(&rows[*a].cr_milli));
    let Some(&lowest) = order.last() else {
        return plan;
    };
    let cost = |i: usize| challenge_micro(rows[i].cr_milli);
    let min_cost = cost(lowest);
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in &order {
        match groups.last_mut() {
            Some(g) if rows[g[0]].cr_milli == rows[i].cr_milli => g.push(i),
            _ => groups.push(vec![i]),
        }
    }
    let pick_of = |members: &[usize], draw: &mut dyn FnMut(u32) -> u32| -> usize {
        if members.len() == 1 {
            members[0]
        } else {
            let at = draw(u32::try_from(members.len()).unwrap_or(1)) as usize;
            members[at.min(members.len() - 1)]
        }
    };
    let effective = |r: i64| r.saturating_add(r / 10);
    let open = |i: usize, spent: &BTreeSet<usize>| !rows[i].single || !spent.contains(&i);

    // 1. The descending pass.
    let mut remaining = pool;
    for g in &groups {
        if plan.picks.len() >= slots || remaining <= 0 {
            break;
        }
        for &i in g {
            if plan.picks.len() >= slots || remaining <= 0 {
                break;
            }
            if rows[i].single && !plan.spent.contains(&i) {
                plan.spent.insert(i);
                plan.picks.push(i);
                remaining = remaining.saturating_sub(cost(i));
            }
        }
        if rows[g[0]].cr_milli == 0 {
            continue;
        }
        let c = cost(g[0]);
        let members: Vec<usize> = g.iter().copied().filter(|&i| !rows[i].single).collect();
        if members.is_empty() || (g.len() > 1 && min_cost > effective(remaining)) {
            continue;
        }
        while plan.picks.len() < slots && remaining > 0 && c <= effective(remaining) {
            plan.picks.push(pick_of(&members, draw));
            remaining -= c;
        }
    }

    // 2. The split fallback.
    if plan.picks.len() < rec_target && pool > min_cost {
        let mut idx = plan.picks.len();
        while idx > 0 && plan.picks.len() < rec_target {
            idx -= 1;
            let old = plan.picks[idx];
            let old_cost = cost(old);
            if old_cost == min_cost {
                continue;
            }
            let want = rec_target - (plan.picks.len() - 1);
            let mut spent_after = plan.spent.clone();
            if rows[old].single {
                spent_after.remove(&old);
            }
            let mut repl = Vec::new();
            let mut sum = 0_i64;
            for g in &groups {
                let c = cost(g[0]);
                if c >= old_cost || rows[g[0]].cr_milli == 0 {
                    continue;
                }
                while repl.len() < want && sum.saturating_add(c) < old_cost - SPLIT_MARGIN {
                    let members: Vec<usize> = g
                        .iter()
                        .copied()
                        .filter(|&i| open(i, &spent_after))
                        .collect();
                    if members.is_empty() {
                        break;
                    }
                    let p = pick_of(&members, draw);
                    if rows[p].single {
                        spent_after.insert(p);
                    }
                    repl.push(p);
                    sum += c;
                }
            }
            if repl.len() >= 2 {
                plan.picks.splice(idx..=idx, repl);
                plan.spent = spent_after;
                plan.split = true;
            }
        }
    }

    // 3. The minimum-count fallback, cheapest CR first.
    while plan.picks.len() < rec_target.min(slots) {
        let Some(members) = groups.iter().rev().find_map(|g| {
            let m: Vec<usize> = g
                .iter()
                .copied()
                .filter(|&i| open(i, &plan.spent))
                .collect();
            (!m.is_empty()).then_some(m)
        }) else {
            break;
        };
        let p = pick_of(&members, draw);
        if rows[p].single {
            plan.spent.insert(p);
        }
        plan.picks.push(p);
        plan.minimum = true;
    }

    // 4. A pool too small for the cheapest row is cleared.
    plan.clamp = pool < min_cost;
    plan
}

// ---- saved state ----------------------------------------------------

/// A creature waiting in the spawn list (`SpawnResRef`, `SpawnCR`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedSpawn {
    /// The creature template.
    pub resref: String,
    /// Its challenge cost, in millionths of a point.
    pub cost: i64,
}

/// What an encounter has done (saved; ADR-0053, amendment 1). An encounter
/// with no entry has done nothing. Every field is left out of the payload
/// at its default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncounterRuntime {
    /// Waves started (the key of the wave's dice).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub groups_made: u32,
    /// The creatures spawned and not yet dead or gone (`NumberSpawned` is
    /// its length).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live: Vec<EntityId>,
    /// The latest wave ended and the encounter made itself inactive
    /// (cleared when it becomes active again).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exhausted: bool,
    /// The tick of the latest spawned creature.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub last_spawn_tick: u64,
    /// A creature whose crossing waits for the end of a scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<EntityId>,
    /// `SetEncounterDifficulty`: replaces `DifficultyIndex`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<i32>,
    /// `SetEncounterSpawnsMax`: replaces `Respawns` (-1: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawns_max: Option<i32>,
    /// `Started`: a wave is queued or alive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub started: bool,
    /// `CurrentSpawns`: respawns used (`GetEncounterSpawnsCurrent`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub current_spawns: u32,
    /// The world tick the respawn timer was armed at
    /// (`LastSpawnDay`/`LastSpawnTime`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<u64>,
    /// `SpawnPool`, millionths of a point.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub spawn_pool: i64,
    /// `SpawnPoolActive`, millionths of a point.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub spawn_pool_active: i64,
    /// `AreaPoints` of the latest admission, millionths of a point.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub area_points: i64,
    /// `SpawnList`: the creatures still to spawn, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedSpawn>,
    /// `LastEntered`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_entered: Option<EntityId>,
    /// `LastLeft`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_left: Option<EntityId>,
    /// The `SingleSpawn` rows used this cycle (indices into `CreatureList`).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub spent: BTreeSet<u32>,
    /// The occupants are to be scanned (activation, respawn, construction).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rescan: bool,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// What the encounters did (tooling; saved, left out while untouched). No
/// case that drops or changes something goes uncounted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncounterStats {
    /// Waves started (a non-empty spawn list).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub groups: u64,
    /// Creatures made.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub creatures: u64,
    /// A crossing or scan with no qualifying occupant.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub not_a_trigger: u64,
    /// A crossing while a wave is queued or alive (`Started`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub not_ready: u64,
    /// Crossings and scans that waited for the end of a scene.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub waited: u64,
    /// Waits that ended with nothing qualifying or the encounter inactive.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub wait_dropped: u64,
    /// An admission whose spawn list came out empty.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub empty_groups: u64,
    /// A spawn list shorter than `RecCreatures`.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub short_groups: u64,
    /// A creature placed by the fallback because the encounter has no spawn
    /// point.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub no_spawn_point: u64,
    /// An exhausted wave with `Reset` but a `SpawnOption` other than 1: no
    /// respawn.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub continuous_as_single: u64,
    /// An `OnExhausted` script that is not among the loaded programs.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub on_exhausted_unrun: u64,
    /// `encdifficulty.2da` had no such row, or no such table (0 was used).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub difficulty_unknown: u64,
    /// Creatures that could not be made, by reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refused: BTreeMap<String, u64>,
    /// An admission with no hostile points around `LastEntered`: the pool
    /// did not grow.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub no_points: u64,
    /// The split fallback replaced a pick.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub split_fallbacks: u64,
    /// The minimum-count fallback added picks.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub minimum_fallbacks: u64,
    /// `SpawnPool` cleared for being below the cheapest row.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub pool_cleared: u64,
    /// A spawn point with no walkable position within 20 m: the fallback was
    /// tried.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub spawn_point_off_mesh: u64,
    /// A queued creature dropped: no walkable position at all.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub spawns_discarded: u64,
    /// Waves exhausted.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub waves_exhausted: u64,
    /// `OnExhausted` scripts run.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub on_exhausted_ran: u64,
    /// Respawn timers that fired.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub respawns: u64,
    /// Occupant scans (activation, respawn, construction) that found a
    /// qualifying occupant.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub rescans: u64,
    /// A crossing of an encounter with no `Faction`: nothing qualifies.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub no_faction: u64,
}

/// What the content says about the encounters of a world (static; built at
/// module load and again on a restore; never saved).
#[derive(Debug, Clone, Default)]
pub struct EncounterStatic {
    /// By encounter entity.
    pub defs: BTreeMap<EntityId, EncounterDef>,
    /// `value` of `encdifficulty.2da` by row.
    pub difficulty: Vec<i64>,
    /// The creature templates only encounters name, prepared. Separate from
    /// the `CreateObject` catalog, whose contents a save names and digests.
    pub(crate) catalog: Arc<SpawnCatalog>,
    /// The script state of those templates.
    pub(crate) templates: BTreeMap<(EntityKind, String), SpawnTemplate>,
    /// The item templates of those creatures.
    pub(crate) items: Arc<ItemStatic>,
    /// Encounters whose UTE could not be read.
    pub unreadable: u64,
    /// `CreatureList` rows whose template the stack lacks, by template.
    pub rows_missing: BTreeMap<String, u64>,
    /// A module load (not a restore) built this: the first encounter update
    /// scans every active encounter's occupants (on construction).
    pub construct: bool,
}

impl EncounterStatic {
    /// How many creature templates only encounters name were prepared.
    #[must_use]
    pub fn prepared(&self) -> usize {
        self.catalog.len()
    }

    /// The `value` of a difficulty row, if the table has one.
    #[must_use]
    pub fn difficulty_value(&self, row: i32) -> Option<i64> {
        usize::try_from(row)
            .ok()
            .and_then(|r| self.difficulty.get(r))
            .copied()
    }
}

impl World {
    /// Installs the encounters' content (module load and restore).
    pub(crate) fn set_encounter_static(&mut self, data: EncounterStatic) {
        self.objects.encounter_static = Arc::new(data);
    }

    /// What the encounters did (tooling).
    #[must_use]
    pub fn encounter_stats(&self) -> &EncounterStats {
        &self.objects.encounter_stats
    }

    /// The saved state of an encounter, if it has done anything.
    #[must_use]
    pub fn encounter_runtime(&self, encounter: EntityId) -> Option<&EncounterRuntime> {
        self.objects.encounters.get(&encounter)
    }

    /// The content of the world's encounters (tooling and tests).
    #[must_use]
    pub fn encounter_data(&self) -> &EncounterStatic {
        &self.objects.encounter_static
    }

    /// Whether the encounter is active (its script-state flag).
    fn encounter_is_active(&self, e: EntityId) -> bool {
        self.script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Entity(e)))
            .is_some_and(|o| !o.encounter_inactive)
    }

    fn set_encounter_flag(&mut self, e: EntityId, active: bool) {
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.obj_mut(ScriptObject::Entity(e)))
        {
            o.encounter_inactive = !active;
        }
    }

    /// `SetEncounterActive(TRUE)`: the occupants are scanned at the
    /// next encounter update.
    pub(crate) fn encounter_activated(&mut self, e: EntityId) {
        if !self.objects.encounter_static.defs.contains_key(&e) {
            return;
        }
        let rt = self.objects.encounters.entry(e).or_default();
        rt.exhausted = false;
        rt.rescan = true;
    }

    /// A creature or the player crossed encounter `trigger`'s polygon (the
    /// trigger phase, after the hook was queued).
    pub(crate) fn encounter_crossed(&mut self, trigger: EntityId, mover: EntityId, entered: bool) {
        let Some(def) = self.objects.encounter_static.defs.get(&trigger).cloned() else {
            return;
        };
        let rt = self.objects.encounters.entry(trigger).or_default();
        if !entered {
            rt.last_left = Some(mover);
            return;
        }
        rt.last_entered = Some(mover);
        if rt.started {
            self.objects.encounter_stats.not_ready += 1;
            return;
        }
        if !self.encounter_is_active(trigger) {
            return;
        }
        if def.faction.is_none() {
            self.objects.encounter_stats.no_faction += 1;
            return;
        }
        if self.encounter_qualifying(trigger, &def).is_none() {
            self.objects.encounter_stats.not_a_trigger += 1;
            return;
        }
        if self.control.context() != PlayContext::World {
            // A scene is in progress: wait for free play (kept from
            // ADR-0053; research unverified).
            if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
                rt.waiting = Some(mover);
            }
            self.objects.encounter_stats.waited += 1;
            return;
        }
        self.encounter_admit(trigger, &def, mover);
    }

    /// Whether `c` qualifies for encounter `def`.
    fn encounter_candidate(&self, def: &EncounterDef, c: EntityId) -> bool {
        let Some(ours) = def.faction else {
            return false;
        };
        let in_party = self.control.party().contains(&c);
        let is_pc = self
            .entities
            .get(&c)
            .is_some_and(|e| e.kind == EntityKind::Player);
        if !in_party && self.is_dead(c) {
            return false;
        }
        if def.player_only && !is_pc && !in_party {
            return false;
        }
        self.faction_of(c)
            .is_some_and(|theirs| self.faction.reputation(ours, theirs) <= HOSTILE_MAX)
    }

    /// The first occupant of the polygon, in handle order, that qualifies.
    fn encounter_qualifying(&self, trigger: EntityId, def: &EncounterDef) -> Option<EntityId> {
        let poly = self.script.as_deref()?.polygons.get(&trigger)?;
        self.entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, EntityKind::Player | EntityKind::Creature))
            .filter(|(_, e)| {
                let c = |v: i64| i32::try_from(v).unwrap_or(0);
                polygon_contains(poly, Point2::new(c(e.position.x_mm), c(e.position.y_mm)))
            })
            .map(|(id, _)| *id)
            .find(|id| self.encounter_candidate(def, *id))
    }

    /// The challenge points of living hostile creatures in the box
    /// around `centre`.
    fn encounter_area_points(&self, def: &EncounterDef, centre: Position) -> i64 {
        self.entities
            .iter()
            .filter(|(_, e)| matches!(e.kind, EntityKind::Player | EntityKind::Creature))
            .filter(|(_, e)| {
                (e.position.x_mm - centre.x_mm).abs() <= SCAN_HALF_MM
                    && (e.position.y_mm - centre.y_mm).abs() <= SCAN_HALF_MM
            })
            .filter(|(id, _)| {
                let Some(ours) = def.faction else {
                    return false;
                };
                (self.control.party().contains(id) || !self.is_dead(**id))
                    && self
                        .faction_of(**id)
                        .is_some_and(|t| self.faction.reputation(ours, t) <= HOSTILE_MAX)
            })
            .map(|(_, e)| {
                let level = e
                    .sheet
                    .as_ref()
                    .map_or(0, |s| i64::from(s.hit_dice().max(0)));
                let effective = if e.kind == EntityKind::Player {
                    level
                } else {
                    level / 2
                };
                challenge_micro(effective * 1000)
            })
            .fold(0_i64, i64::saturating_add)
    }

    /// The dice of the encounter's next wave: a pure function of the
    /// world's key, the encounter and how many waves it has started.
    fn encounter_dice(&self, trigger: EntityId, groups: u32) -> SeededDice {
        let mut rng = ChaCha8Rng::from_seed(self.combat.dice.seed());
        rng.set_stream(stream_key(
            StreamDomain::Encounter,
            &[self.stream_identity(trigger), u64::from(groups)],
        ));
        SeededDice::from_generator(rng)
    }

    /// Admission of a wave with `entering` as `LastEntered`.
    fn encounter_admit(&mut self, trigger: EntityId, def: &EncounterDef, entering: EntityId) {
        let rt = self.objects.encounters.entry(trigger).or_default().clone();
        if rt.started {
            return;
        }
        let row = rt.difficulty.unwrap_or(def.difficulty_index);
        let modifier = self.objects.encounter_static.difficulty_value(row);
        if modifier.is_none() {
            self.objects.encounter_stats.difficulty_unknown += 1;
        }
        let points = self
            .entities
            .get(&entering)
            .map_or(0, |e| self.encounter_area_points(def, e.position));
        let mut pool = rt.spawn_pool;
        match difficulty_base(points) {
            Some(base) => {
                let index = base.saturating_add(modifier.unwrap_or(0));
                pool = pool.saturating_add(pow15_micro(index - 1));
            }
            None => self.objects.encounter_stats.no_points += 1,
        }
        let usable: Vec<bool> = def
            .rows
            .iter()
            .map(|r| self.encounter_template_known(&r.resref))
            .collect();
        let alive = rt.live.len() + rt.queue.len();
        let cap = usize::try_from(def.max_creatures.clamp(0, MAX_CREATURES_CAP)).unwrap_or(0);
        let slots = cap.saturating_sub(alive);
        let rec = usize::try_from(def.rec_creatures.max(0)).unwrap_or(0);
        let rec_target = rec.saturating_sub(rt.live.len()).min(slots);
        let spent: BTreeSet<usize> = rt.spent.iter().map(|&s| s as usize).collect();
        let mut dice = self.encounter_dice(trigger, rt.groups_made);
        let mut draw = |n: u32| dice.roll_die(n).map_or(0, |v| v.saturating_sub(1));
        let plan = plan_spawn_list(
            &def.rows, &usable, &spent, slots, rec_target, pool, &mut draw,
        );
        let stats = &mut self.objects.encounter_stats;
        stats.split_fallbacks += u64::from(plan.split);
        stats.minimum_fallbacks += u64::from(plan.minimum);
        if plan.clamp {
            pool = 0;
            stats.pool_cleared += 1;
        }
        if plan.picks.is_empty() {
            stats.empty_groups += 1;
        } else {
            stats.groups += 1;
        }
        if plan.picks.len() < rec {
            stats.short_groups += 1;
        }
        let Some(rt) = self.objects.encounters.get_mut(&trigger) else {
            return;
        };
        rt.area_points = points;
        rt.spawn_pool = pool;
        rt.last_entered = Some(entering);
        rt.spent = plan
            .spent
            .iter()
            .filter_map(|&i| u32::try_from(i).ok())
            .collect();
        if !plan.picks.is_empty() {
            rt.queue.extend(plan.picks.iter().map(|&i| QueuedSpawn {
                resref: def.rows[i].resref.clone(),
                cost: challenge_micro(def.rows[i].cr_milli),
            }));
            rt.started = true;
            rt.groups_made = rt.groups_made.saturating_add(1);
        }
    }

    /// The encounter update, once a tick at the start of the
    /// trigger phase: exhaustion, respawn, one spawn, waiting scans.
    pub(crate) fn encounter_phase(&mut self) {
        if self.script.is_none() {
            return;
        }
        if self.objects.encounter_static.construct {
            Arc::make_mut(&mut self.objects.encounter_static).construct = false;
            let active: Vec<EntityId> = self
                .objects
                .encounter_static
                .defs
                .keys()
                .copied()
                .filter(|e| self.encounter_is_active(*e))
                .collect();
            for e in active {
                self.objects.encounters.entry(e).or_default().rescan = true;
            }
        }
        if self.objects.encounters.is_empty() {
            return;
        }
        let keys: Vec<EntityId> = self.objects.encounters.keys().copied().collect();
        for trigger in keys {
            let Some(def) = self.objects.encounter_static.defs.get(&trigger).cloned() else {
                continue;
            };
            self.encounter_update(trigger, &def);
            if self
                .objects
                .encounters
                .get(&trigger)
                .is_some_and(|rt| *rt == EncounterRuntime::default())
            {
                self.objects.encounters.remove(&trigger);
            }
        }
    }

    fn encounter_update(&mut self, trigger: EntityId, def: &EncounterDef) {
        let now = self.tick().0;
        let free = self.control.context() == PlayContext::World;
        // The dead and the destroyed leave the count.
        let live: Vec<EntityId> = self
            .objects
            .encounters
            .get(&trigger)
            .map(|rt| rt.live.clone())
            .unwrap_or_default();
        let live: Vec<EntityId> = live
            .into_iter()
            .filter(|c| self.entities.contains_key(c) && !self.is_dead(*c))
            .collect();
        let Some(rt) = self.objects.encounters.get_mut(&trigger) else {
            return;
        };
        rt.live = live;
        if self
            .objects
            .encounters
            .get(&trigger)
            .is_some_and(|rt| rt.started && rt.live.is_empty() && rt.queue.is_empty())
        {
            self.encounter_exhaust(trigger, def, now);
        }
        self.encounter_respawn(trigger, def, now, free);
        if free {
            self.encounter_spawn_next(trigger, def, now);
        }
        self.encounter_pending_scan(trigger, def, free);
    }

    /// The wave is over.
    fn encounter_exhaust(&mut self, trigger: EntityId, def: &EncounterDef, now: u64) {
        if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
            rt.started = false;
            rt.spent.clear();
            rt.exhausted = true;
            if def.reset {
                rt.reset_at = Some(now);
            }
        }
        self.set_encounter_flag(trigger, false);
        let stats = &mut self.objects.encounter_stats;
        stats.waves_exhausted += 1;
        if def.reset && def.spawn_option != 1 {
            stats.continuous_as_single += 1;
        }
        let Some(name) = def.on_exhausted_script.as_deref() else {
            return;
        };
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(name).cloned());
        match program {
            Some(p) => {
                self.objects.encounter_stats.on_exhausted_ran += 1;
                let _ = self.run_program(
                    &p,
                    None,
                    ScriptObject::Entity(trigger),
                    ScriptSource::Assign,
                    EventData::default(),
                );
            }
            None => self.objects.encounter_stats.on_exhausted_unrun += 1,
        }
    }

    /// The respawn timer, on the world clock.
    fn encounter_respawn(&mut self, trigger: EntityId, def: &EncounterDef, now: u64, free: bool) {
        let Some(rt) = self.objects.encounters.get(&trigger) else {
            return;
        };
        let Some(at) = rt.reset_at else {
            return;
        };
        let limit = rt.spawns_max.unwrap_or(def.respawns);
        let allowed = limit == -1 || i64::from(rt.current_spawns) < i64::from(limit);
        if !def.reset
            || def.spawn_option != 1
            || now.saturating_sub(at) < def.reset_ticks
            || !allowed
        {
            return;
        }
        if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
            rt.current_spawns = rt.current_spawns.saturating_add(1);
            rt.reset_at = None;
            rt.exhausted = false;
            rt.rescan = true;
        }
        self.set_encounter_flag(trigger, true);
        self.objects.encounter_stats.respawns += 1;
        // Admission at once, then the pools are cleared.
        self.encounter_pending_scan(trigger, def, free);
        if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
            rt.spawn_pool = 0;
            rt.spawn_pool_active = 0;
        }
    }

    /// A waiting crossing or a requested scan (activation, respawn,
    /// construction), in free play.
    fn encounter_pending_scan(&mut self, trigger: EntityId, def: &EncounterDef, free: bool) {
        let Some(rt) = self.objects.encounters.get(&trigger) else {
            return;
        };
        if !rt.rescan && rt.waiting.is_none() {
            return;
        }
        let was_waiting = rt.waiting;
        let started = rt.started;
        let active = self.encounter_is_active(trigger);
        if active && !started && !free {
            return;
        }
        if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
            rt.rescan = false;
            rt.waiting = None;
        }
        if !active || started {
            if was_waiting.is_some() {
                self.objects.encounter_stats.wait_dropped += 1;
            }
            return;
        }
        let Some(first) = self.encounter_qualifying(trigger, def) else {
            if was_waiting.is_some() {
                self.objects.encounter_stats.wait_dropped += 1;
            }
            return;
        };
        // Counted only when it found someone, so an idle world saves nothing.
        self.objects.encounter_stats.rescans += u64::from(was_waiting.is_none());
        let entering = was_waiting
            .filter(|m| self.entities.contains_key(m))
            .unwrap_or(first);
        self.encounter_admit(trigger, def, entering);
    }

    /// The next queued creature appears.
    fn encounter_spawn_next(&mut self, trigger: EntityId, def: &EncounterDef, now: u64) {
        let Some(next) = self
            .objects
            .encounters
            .get_mut(&trigger)
            .and_then(|rt| (!rt.queue.is_empty()).then(|| rt.queue.remove(0)))
        else {
            return;
        };
        let Some((at, facing)) = self.encounter_place(trigger, def) else {
            self.objects.encounter_stats.spawns_discarded += 1;
            return;
        };
        let id = match self.create_encounter_creature(&next.resref, at, facing, trigger) {
            Ok(id) => id,
            Err(why) => {
                *self
                    .objects
                    .encounter_stats
                    .refused
                    .entry(why.name().to_owned())
                    .or_insert(0) += 1;
                return;
            }
        };
        // Marks it, and keeps it from "entering" if it stands inside.
        let inside = self.entities.get(&id).map(|e| e.position);
        if let Some(state) = self.script.as_deref_mut() {
            if let Some(o) = state.obj_mut(ScriptObject::Entity(id)) {
                o.encounter_creature = true;
            }
            let c = |v: i64| i32::try_from(v).unwrap_or(0);
            let inside = inside.is_some_and(|p| {
                state
                    .polygons
                    .get(&trigger)
                    .is_some_and(|poly| polygon_contains(poly, Point2::new(c(p.x_mm), c(p.y_mm))))
            });
            if inside {
                state.occupants.entry(trigger).or_default().insert(id);
            }
        }
        self.objects.encounter_stats.creatures += 1;
        if let Some(rt) = self.objects.encounters.get_mut(&trigger) {
            rt.live.push(id);
            rt.spawn_pool_active = rt.spawn_pool_active.saturating_add(next.cost);
            rt.spawn_pool = rt.spawn_pool.saturating_sub(next.cost).max(0);
            rt.last_spawn_tick = now;
        }
    }

    /// Where the next creature stands and faces, or `None`.
    fn encounter_place(
        &mut self,
        trigger: EntityId,
        def: &EncounterDef,
    ) -> Option<(Position, Facing)> {
        let reference = self
            .objects
            .encounters
            .get(&trigger)
            .and_then(|rt| rt.last_entered)
            .and_then(|e| self.entities.get(&e))
            .map_or(def.position, |e| e.position);
        if def.spawn_points.is_empty() {
            self.objects.encounter_stats.no_spawn_point += 1;
        } else {
            let d2 = |p: Position| {
                let d = |a: i64, b: i64| i128::from(a - b) * i128::from(a - b);
                d(p.x_mm, reference.x_mm) + d(p.y_mm, reference.y_mm) + d(p.z_mm, reference.z_mm)
            };
            let mut best = 0;
            for (i, (p, _)) in def.spawn_points.iter().enumerate() {
                if d2(*p) > d2(def.spawn_points[best].0) {
                    best = i;
                }
            }
            let (point, stored) = def.spawn_points[best];
            if let Some(at) = self.encounter_walkable_near(point, SPAWN_POINT_REACH_MM) {
                return Some((at, spawn_facing(stored)));
            }
            self.objects.encounter_stats.spawn_point_off_mesh += 1;
        }
        self.encounter_walkable_near(def.position, FALLBACK_REACH_MM)
            .map(|at| (at, Facing::default()))
    }

    /// The walkable position nearest to `p` within `reach` on the ground, Z
    /// snapped; `p` itself in a world with no walkmesh.
    fn encounter_walkable_near(&self, p: Position, reach: i64) -> Option<Position> {
        let Some(mesh) = self.walkmesh() else {
            return Some(p);
        };
        let at = crate::interact::approach::approach_point(mesh, to_mm3(p))?;
        let dx = i128::from(at[0]) - i128::from(p.x_mm);
        let dy = i128::from(at[1]) - i128::from(p.y_mm);
        (dx * dx + dy * dy <= i128::from(reach) * i128::from(reach)).then(|| from_mm3(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, cr: i64, single: bool) -> CreatureRow {
        CreatureRow {
            resref: name.to_owned(),
            cr_milli: cr,
            single,
        }
    }

    fn first(_: u32) -> u32 {
        0
    }

    fn plan(rows: &[CreatureRow], slots: usize, rec: usize, pool: i64) -> SpawnPlan {
        plan_spawn_list(
            rows,
            &vec![true; rows.len()],
            &BTreeSet::new(),
            slots,
            rec,
            pool,
            &mut first,
        )
    }

    #[test]
    fn challenge_values_follow_the_table() {
        assert_eq!(pow15_micro(0), POINT);
        assert_eq!(pow15_micro(1), 1_500_000);
        assert_eq!(pow15_micro(3), 3_375_000);
        assert_eq!(pow15_micro(-1), 666_667);
        assert_eq!(challenge_micro(0), POINT, "CR 0 is 1.5^0");
        assert_eq!(challenge_micro(450), POINT);
        assert_eq!(challenge_micro(300), 666_667);
        assert_eq!(challenge_micro(250), 444_444);
        assert_eq!(challenge_micro(150), 296_296);
        assert_eq!(challenge_micro(100), 197_531);
        assert_eq!(challenge_micro(2_900), 2_250_000, "floor above 1");
        assert_eq!(pow15_micro(61), i64::MAX);
        assert_eq!(pow15_micro(-61), 0);
    }

    #[test]
    fn difficulty_base_is_the_rounded_logarithm() {
        assert_eq!(difficulty_base(0), None);
        // points / 4 = 1: log 0, + 0.5 -> 0.
        assert_eq!(difficulty_base(4 * POINT), Some(0));
        // points / 4 = 1.5^2 = 2.25: 2.5 -> 2.
        assert_eq!(difficulty_base(9 * POINT), Some(2));
        // points / 4 = 0.5: log -1.71, + 0.5 = -1.21 -> -1 (toward zero).
        assert_eq!(difficulty_base(2 * POINT), Some(-1));
        // points / 4 = 0.9: -0.26 + 0.5 -> 0.
        assert_eq!(difficulty_base(3_600_000), Some(0));
        // A level-1 player character alone: 1.5 / 4 -> log -2.42 + 0.5 -> -1.
        assert_eq!(difficulty_base(1_500_000), Some(-1));
    }

    #[test]
    fn the_descending_pass_takes_the_dearest_rows_that_fit_with_slack() {
        // CR 3 costs 3.375, CR 1 costs 1.5. Pool 4.0: one CR 3 (slack 0.4),
        // then 0.625 left, slack 0.0625: CR 1 does not fit.
        let rows = vec![row("small", 1000, false), row("big", 3000, false)];
        let p = plan(&rows, 8, 0, 4 * POINT);
        assert_eq!(p.picks, vec![1]);
        // Pool 3.1: 3.375 <= 3.41 with the slack.
        assert_eq!(plan(&rows, 8, 0, 3_100_000).picks, vec![1]);
        // Pool 3.0: 3.375 > 3.3; two CR 1 (3.0 -> 1.5 -> 0).
        assert_eq!(plan(&rows, 8, 0, 3 * POINT).picks, vec![0, 0]);
    }

    #[test]
    fn single_spawn_rows_come_first_and_once() {
        let rows = vec![row("minion", 1000, false), row("boss", 1000, true)];
        let p = plan(&rows, 8, 0, 5 * POINT);
        assert_eq!(p.picks[0], 1, "the unspent single row first");
        assert_eq!(p.picks.iter().filter(|&&i| i == 1).count(), 1);
        assert!(p.spent.contains(&1));
        // Spent already this cycle: not again.
        let spent: BTreeSet<usize> = [1].into();
        let again = plan_spawn_list(&rows, &[true, true], &spent, 8, 0, 5 * POINT, &mut first);
        assert!(!again.picks.contains(&1));
    }

    #[test]
    fn the_slots_cap_the_list() {
        let rows = vec![row("a", 1000, false)];
        assert_eq!(plan(&rows, 3, 0, 100 * POINT).picks.len(), 3);
        assert!(plan(&rows, 0, 2, 100 * POINT).picks.is_empty());
    }

    #[test]
    fn the_minimum_count_fallback_takes_the_cheapest_group() {
        let rows = vec![row("big", 8000, false), row("small", 2000, false)];
        // Nothing fits a pool of 1.0; RecCreatures 3.
        let p = plan(&rows, 8, 3, POINT);
        assert_eq!(p.picks, vec![1, 1, 1]);
        assert!(p.minimum);
        assert!(p.clamp, "the pool is below the cheapest row (2.25)");
    }

    #[test]
    fn the_minimum_fallback_moves_up_past_spent_single_rows() {
        let rows = vec![row("mid", 2000, false), row("low", 1000, true)];
        let spent: BTreeSet<usize> = [1].into();
        let p = plan_spawn_list(&rows, &[true, true], &spent, 8, 2, 0, &mut first);
        assert_eq!(p.picks, vec![0, 0]);
    }

    #[test]
    fn the_split_fallback_replaces_a_dear_pick_with_cheaper_ones() {
        // CR 4 costs 5.0625; CR 1 costs 1.5. Pool 5.1: the CR 4 is taken
        // (and the 1.5 does not fit what is left). RecCreatures 3: the CR 4
        // is split into three CR 1 (4.5 < 5.0615).
        let rows = vec![row("big", 4000, false), row("small", 1000, false)];
        let p = plan(&rows, 8, 3, 5_100_000);
        assert_eq!(p.picks, vec![1, 1, 1]);
        assert!(p.split);
        assert!(!p.minimum);
    }

    #[test]
    fn equal_cr_rows_are_drawn_uniformly() {
        let rows = vec![row("a", 1000, false), row("b", 1000, false)];
        let mut alternate = {
            let mut n = 0;
            move |_: u32| {
                n += 1;
                n % 2
            }
        };
        let p = plan_spawn_list(
            &rows,
            &[true, true],
            &BTreeSet::new(),
            8,
            0,
            3 * POINT,
            &mut alternate,
        );
        assert_eq!(p.picks, vec![1, 0]);
    }

    #[test]
    fn unusable_rows_are_left_out() {
        let rows = vec![row("gone", 1000, false), row("here", 1000, false)];
        let p = plan_spawn_list(&rows, &[false, true], &BTreeSet::new(), 8, 2, 0, &mut first);
        assert_eq!(p.picks, vec![1, 1]);
        let none = plan_spawn_list(
            &rows,
            &[false, false],
            &BTreeSet::new(),
            8,
            2,
            0,
            &mut first,
        );
        assert_eq!(none, SpawnPlan::default());
    }

    #[test]
    fn a_bad_cr_counts_as_zero() {
        assert_eq!(milli(f64::NAN), 0);
        assert_eq!(milli(-3.0), 0);
        assert_eq!(milli(0.5), 500);
    }

    #[test]
    fn the_spawn_facing_is_the_compass_bearing() {
        // Orientation pi/2: direction (sin, cos) = +X, a quarter turn
        // clockwise from +Y.
        let stored = crate::angle::bearing_to_facing(std::f32::consts::FRAC_PI_2).expect("f");
        assert_eq!(
            spawn_facing(stored),
            Facing(0u16.wrapping_sub(Facing::QUARTER_TURN))
        );
        assert_eq!(spawn_facing(Facing(0)), Facing(0));
    }

    #[test]
    fn the_runtime_omits_its_defaults() {
        let rt = EncounterRuntime::default();
        let bytes = serde_json::to_string(&rt).expect("json");
        assert_eq!(bytes, "{}");
    }
}

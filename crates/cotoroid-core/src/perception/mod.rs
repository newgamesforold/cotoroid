// SPDX-License-Identifier: GPL-3.0-or-later

//! Perception and line of sight (ADR-0024, `specs/perception.md`).
//!
//! # What a creature perceives
//!
//! Every creature (and the player) has a **sight** range and a **hearing**
//! range, read at module load from `ranges.2da` ([`ranges`]). Every
//! [`PERCEPTION_PERIOD_TICKS`] ticks (200 ms) the **perception phase** of the
//! tick compares each living observer with every other creature, in
//! handle order:
//!
//! * the other is **heard** when its 3D distance is within the hearing
//!   range (no line of sight is needed);
//! * the other is **seen** when its 3D distance is within the sight range
//!   and the line of sight between the two eye points is clear ([`sight`]).
//!
//! A change from the previous pass is a [`PerceptionKind`] event, in the
//! order *heard or inaudible*, then *seen or vanished*, for one pair after
//! the other. Each event updates the observer's sets and "last perceived"
//! record and, when the observer has an `OnPerception` script
//! (`ScriptOnNotice`), queues that hook for this tick with the event in its
//! [`EventData`](crate::script::EventData) (`GetLastPerceived`,
//! `GetLastPerceptionSeen` and the others read it). The phase runs after
//! movement and before the trigger tests and the script phase, so the hook
//! runs in the same tick.
//!
//! The phase changes no entity and emits no protocol event of its own;
//! its effects are the hooks it queues. It runs without scripts too (the
//! sets are what `GetObjectSeen` and the Classic cycle read).
//! Stealth ([`crate::stealth`]): a hostile observer rolls to
//! detect a stealthed creature it does not yet perceive; a failed roll hides
//! it for that pass, and the roll emits `StealthDetected` on success. Not
//! modelled: invisibility effects, a field of view, lighting, perception of
//! doors and placeables.

pub mod ranges;
pub mod sight;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_formats::walkmesh::Walkmesh;
use cotoroid_protocol::{EntityId, PlayContext, Position, ScriptHook, ScriptObject};
use serde::{Deserialize, Serialize};

use crate::angle::unit_vector;
use crate::geometry::quantise_mm;
use crate::script::{EventData, Job};
use crate::world::{World, to_mm3};
pub use ranges::{
    DEFAULT_RANGE_LABEL, PLAYER_RANGE_LABEL, PartyRanges, RangeRow, RangeSource, RangeTable,
    parse_metres_mm,
};
pub use sight::{
    SightIndex, SightReport, SightTable, face_blocks, point_on_triangle, segment_hits_triangle,
};

/// Ticks between two perception passes: 12, 200 ms at 60 Hz
/// (An active creature's general perception scan runs every
/// 200 ms or more). Was 60 (reone's
/// `kUpdatePerceptionInterval`). The original's jitter for
/// non-player creatures after 149 updates (0..49 ms) is not modelled.
pub const PERCEPTION_PERIOD_TICKS: u64 = 12;

/// How long a creature stays alert to a hostile it has lost: 30 s
/// (the danger window). The original checks it on the
/// creature's heartbeat (every 3.0 to 4.2 s); Cotoroid checks it on every
/// perception pass, so the loss can come up to about 4 s sooner.
pub const DANGER_TICKS: u64 = 30 * 60;

/// Height of the eye above an object's position (mm) for the line-of-sight
/// test: 1.5 m above both objects. The
/// 1.0 m is the offset of the sight range check, added to
/// both objects, so it leaves their distance unchanged and is not modelled;
/// hearing needs no line of sight. The same for every creature size.
pub const SIGHT_EYE_HEIGHT_MM: i64 = 1_500;

/// Events kept in [`PerceptionStats::trace`].
pub const TRACE_CAPACITY: usize = 100_000;

/// What changed in one observer's perception of one other creature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PerceptionKind {
    /// Came into sight (`GetLastPerceptionSeen`).
    Seen,
    /// Left sight (`GetLastPerceptionVanished`).
    Vanished,
    /// Came into hearing range (`GetLastPerceptionHeard`).
    Heard,
    /// Left hearing range (`GetLastPerceptionInaudible`).
    Inaudible,
}

impl PerceptionKind {
    /// A stable name for traces and counters.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Seen => "seen",
            Self::Vanished => "vanished",
            Self::Heard => "heard",
            Self::Inaudible => "inaudible",
        }
    }
}

/// One perception event as an `OnPerception` run sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Perceived {
    /// The creature that came into or left perception.
    pub object: ScriptObject,
    /// What happened.
    pub kind: PerceptionKind,
}

/// The perception state of one creature (saved state).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Perceiver {
    /// Sight range in millimetres.
    pub sight_mm: i64,
    /// Hearing range in millimetres.
    pub hearing_mm: i64,
    /// Creatures seen as of the last pass.
    pub seen: BTreeSet<EntityId>,
    /// Creatures heard as of the last pass.
    pub heard: BTreeSet<EntityId>,
    /// The last event (what `GetLastPerceived` answers outside an
    /// `OnPerception` run).
    pub last: Option<Perceived>,
    /// The danger list: each hostile this creature has
    /// perceived, with the tick it was last perceived. While an entry is
    /// younger than [`DANGER_TICKS`] the target stays perceived though out of
    /// sight and hearing; when it runs out unrefreshed, the target is lost.
    /// Creatures outside the party only. Omitted from a save when empty.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "danger_pairs"
    )]
    pub danger: BTreeMap<EntityId, u64>,
}

/// The danger list as a list of `[target, tick]` pairs: a map keyed by an
/// entity cannot be a JSON object.
mod danger_pairs {
    use std::collections::BTreeMap;

    use cotoroid_protocol::EntityId;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(
        map: &BTreeMap<EntityId, u64>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        map.iter().collect::<Vec<_>>().serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<BTreeMap<EntityId, u64>, D::Error> {
        Ok(Vec::<(EntityId, u64)>::deserialize(d)?
            .into_iter()
            .collect())
    }
}

/// Event counts of one observer (counters, not hashed).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EventCounts {
    /// `Seen` events.
    pub seen: u64,
    /// `Vanished` events.
    pub vanished: u64,
    /// `Heard` events.
    pub heard: u64,
    /// `Inaudible` events.
    pub inaudible: u64,
}

impl EventCounts {
    /// The count of one kind.
    #[must_use]
    pub const fn of(&self, kind: PerceptionKind) -> u64 {
        match kind {
            PerceptionKind::Seen => self.seen,
            PerceptionKind::Vanished => self.vanished,
            PerceptionKind::Heard => self.heard,
            PerceptionKind::Inaudible => self.inaudible,
        }
    }

    fn bump(&mut self, kind: PerceptionKind) {
        match kind {
            PerceptionKind::Seen => self.seen += 1,
            PerceptionKind::Vanished => self.vanished += 1,
            PerceptionKind::Heard => self.heard += 1,
            PerceptionKind::Inaudible => self.inaudible += 1,
        }
    }

    /// All events.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.seen + self.vanished + self.heard + self.inaudible
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's skip_serializing_if passes a reference
fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// Perception counters (not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PerceptionStats {
    /// Passes run.
    pub passes: u64,
    /// Observer-other pairs examined.
    pub pairs: u64,
    /// Pairs within sight range (line of sight tested).
    pub los_tests: u64,
    /// Of those, pairs with the line blocked.
    pub los_blocked: u64,
    /// Pair-passes in which a lost hostile stayed perceived by the danger
    /// window. Omitted when zero, so older saves restore
    /// byte for byte.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub danger_held: u64,
    /// Events per observer.
    pub events: BTreeMap<EntityId, EventCounts>,
    /// `OnPerception` hooks queued.
    pub hooks_queued: u64,
    /// (ADR-0027 amendment 6) Members told again of a foe they already see
    /// because a party member newly entered a fight with it
    /// (`World::renotice_engagement`); each is also counted in `events`
    /// and, with a hook, in `hooks_queued`.
    #[serde(default)]
    pub engagement_renotices: u64,
    /// Observers dropped because the entity was destroyed.
    pub dropped: u64,
    /// `GetNearestCreature` calls, and those that found a creature.
    pub nearest_calls: u64,
    /// `GetNearestCreature` calls that found one.
    pub nearest_found: u64,
    /// Criterion types `GetNearestCreature` ignored, with their counts.
    pub nearest_unknown: BTreeMap<i32, u64>,
    /// The first [`TRACE_CAPACITY`] events: `(tick, observer, other, kind)`.
    pub trace: Vec<(u64, EntityId, EntityId, PerceptionKind)>,
}

/// What building the perception state found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerceptionReport {
    /// `ranges.2da` was read.
    pub ranges_read: bool,
    /// Its rows.
    pub range_rows: usize,
    /// Creatures (player included) with a perceiver.
    pub perceivers: usize,
    /// Perceivers by where their range row came from.
    pub by_source: BTreeMap<&'static str, usize>,
    /// The line-of-sight index.
    pub sight: SightReport,
}

/// The perception state of a world.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PerceptionState {
    /// Built from the module's geometry at load and again on restore
    /// (ADR-0031 amendment 29), so not saved.
    #[serde(skip)]
    pub(crate) sight: Option<Arc<SightIndex>>,
    pub(crate) perceivers: BTreeMap<EntityId, Perceiver>,
    #[serde(default)]
    pub(crate) discovered: BTreeSet<EntityId>,
    /// (ADR-0047) The living hostiles a party member saw at the last pass.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) sighted: BTreeSet<EntityId>,
    /// `ranges.2da` rows 12, 11 and 18; content, kept so a restore has
    /// them. Left out while the table has none of them.
    #[serde(default, skip_serializing_if = "PartyRanges::is_empty")]
    pub(crate) party_ranges: PartyRanges,
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: PerceptionStats,
}

fn dist2(a: Position, b: Position) -> i128 {
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    let (dx, dy, dz) = (d(a.x_mm, b.x_mm), d(a.y_mm, b.y_mm), d(a.z_mm, b.z_mm));
    dx * dx + dy * dy + dz * dz
}

/// The placement of an object's walkmesh vertex in the world: quantised to
/// millimetres, rotated by the object's facing (a counter-clockwise turn
/// about +Z; facing 0 leaves it as is) and moved to its position. Shared by
/// the door sight triangles and the blocking footprints of doors and
/// placeables (ADR-0015 amendment 4), so both read the walkmesh once, the
/// same way.
fn placer(at: Position, facing: cotoroid_protocol::Facing) -> impl Fn([f32; 3]) -> sight::P3 {
    // facing f turns the model's +Y to (-sin f, cos f): R = [[c, -s], [s, c]].
    let (neg_s, c) = unit_vector(facing);
    let s = -neg_s;
    move |v: [f32; 3]| -> sight::P3 {
        let (lx, ly, lz) = (
            i64::from(quantise_mm(v[0])),
            i64::from(quantise_mm(v[1])),
            i64::from(quantise_mm(v[2])),
        );
        let turn = |v: i128| i64::try_from((v + (1_i128 << 29)) >> 30).unwrap_or(0);
        let x = turn(i128::from(lx) * i128::from(c) - i128::from(ly) * i128::from(s));
        let y = turn(i128::from(lx) * i128::from(s) + i128::from(ly) * i128::from(c));
        let clamp = |v: i64| i32::try_from(v.clamp(-1_000_000_000, 1_000_000_000)).unwrap_or(0);
        [
            clamp(at.x_mm.saturating_add(x)),
            clamp(at.y_mm.saturating_add(y)),
            clamp(at.z_mm.saturating_add(lz)),
        ]
    }
}

/// Every face of an object's walkmesh with all three vertices present, as
/// `(material, triangle)` in world space (see [`placer`]).
pub fn placed_faces<'a>(
    mesh: &'a Walkmesh,
    at: Position,
    facing: cotoroid_protocol::Facing,
) -> impl Iterator<Item = (u32, [sight::P3; 3])> + 'a {
    let place = placer(at, facing);
    mesh.faces
        .iter()
        .zip(&mesh.materials)
        .filter_map(move |(face, material)| {
            let corner = |i: u32| mesh.vertices.get(usize::try_from(i).ok()?).copied();
            let (a, b, c) = (corner(face[0])?, corner(face[1])?, corner(face[2])?);
            Some((*material, [place(a), place(b), place(c)]))
        })
}

/// The world-space triangles of a door's closed walkmesh that block sight:
/// each vertex is placed as [`placer`] does. `report` counts the faces.
#[must_use]
pub fn door_triangles(
    mesh: &Walkmesh,
    table: &SightTable,
    at: Position,
    facing: cotoroid_protocol::Facing,
    report: &mut SightReport,
) -> Vec<[sight::P3; 3]> {
    let place = placer(at, facing);
    let mut out = Vec::new();
    for (face, material) in mesh.faces.iter().zip(&mesh.materials) {
        report.door_faces += 1;
        if table.blocks(*material) != Some(true) {
            continue;
        }
        let corner = |i: u32| mesh.vertices.get(usize::try_from(i).ok()?).copied();
        let (Some(a), Some(b), Some(cc)) = (corner(face[0]), corner(face[1]), corner(face[2]))
        else {
            continue;
        };
        report.door_faces_blocking += 1;
        out.push([place(a), place(b), place(cc)]);
    }
    out
}

impl World {
    /// Installs the sight index (module loading).
    pub(crate) fn set_sight_index(&mut self, index: SightIndex) {
        self.perception.sight = Some(Arc::new(index));
    }

    /// Installs the party rows of `ranges.2da` (module loading).
    pub(crate) fn set_party_ranges(&mut self, table: &RangeTable) {
        self.perception.party_ranges = table.party_ranges();
    }

    /// The `(sight, hearing)` ranges an observer uses now: the party
    /// leader row 12 and a follower row 11, and a non-leader in combat row 18 over either;
    /// otherwise the creature's own. A row the table lacks leaves the own ranges.
    pub(crate) fn perception_ranges(&self, observer: EntityId, own: &Perceiver) -> (i64, i64) {
        let rows = &self.perception.party_ranges;
        let leader = self.control.leader() == Some(observer);
        let mut ranges = (own.sight_mm, own.hearing_mm);
        if self.control.in_party(observer)
            && let Some(r) = if leader { rows.leader } else { rows.follower }
        {
            ranges = r;
        }
        if !leader
            && let Some(r) = rows.combat
            && self.in_combat(observer)
        {
            ranges = r;
        }
        ranges
    }

    /// The `(sight, hearing)` ranges `id` uses now. For tests and tools.
    #[doc(hidden)]
    #[must_use]
    pub fn test_perception_ranges(&self, id: EntityId) -> Option<(i64, i64)> {
        let own = self.perception.perceivers.get(&id)?;
        Some(self.perception_ranges(id, own))
    }

    /// Gives an entity a perceiver with these ranges (module loading).
    pub(crate) fn set_perceiver(&mut self, entity: EntityId, sight_mm: i64, hearing_mm: i64) {
        self.perception.perceivers.insert(
            entity,
            Perceiver {
                sight_mm,
                hearing_mm,
                ..Perceiver::default()
            },
        );
    }

    /// An entity's perception state.
    #[must_use]
    pub fn perceiver(&self, entity: EntityId) -> Option<&Perceiver> {
        self.perception.perceivers.get(&entity)
    }

    /// Every perceiver in handle order (the saved part).
    #[must_use]
    pub fn perceivers(&self) -> Vec<(EntityId, Perceiver)> {
        self.perception
            .perceivers
            .iter()
            .map(|(id, p)| (*id, p.clone()))
            .collect()
    }

    /// Puts saved perceivers back for entities that exist and have a
    /// perceiver already (their ranges come from content); sets naming
    /// entities that do not exist are dropped. Returns the number applied.
    pub fn restore_perceivers(&mut self, saved: &[(EntityId, Perceiver)]) -> usize {
        self.perception
            .discovered
            .retain(|id| self.entities.contains_key(id));
        let mut applied = 0;
        for (id, p) in saved {
            if !self.entities.contains_key(id) {
                continue;
            }
            let live = |set: &BTreeSet<EntityId>| -> BTreeSet<EntityId> {
                set.iter()
                    .filter(|e| self.entities.contains_key(e))
                    .copied()
                    .collect()
            };
            let (seen, heard) = (live(&p.seen), live(&p.heard));
            if let Some(slot) = self.perception.perceivers.get_mut(id) {
                slot.seen = seen;
                slot.heard = heard;
                slot.last = p.last;
                slot.danger = p
                    .danger
                    .iter()
                    .filter(|(e, _)| self.entities.contains_key(e))
                    .map(|(e, t)| (*e, *t))
                    .collect();
                applied += 1;
            }
        }
        applied
    }

    /// Whether an entity is currently discovered by the party (ADR-0024).
    /// If there is no party in the world, all entities are considered discovered.
    #[must_use]
    pub fn is_discovered(&self, entity: EntityId) -> bool {
        self.control.party().is_empty()
            || self.control.in_party(entity)
            || self.perception.discovered.contains(&entity)
    }

    /// Marks an entity as discovered by the player party.
    pub fn mark_discovered(&mut self, entity: EntityId) {
        self.perception.discovered.insert(entity);
    }

    /// Discovered entities (ADR-0024).
    #[must_use]
    pub fn discovered_entities(&self) -> &BTreeSet<EntityId> {
        &self.perception.discovered
    }

    /// Perception counters (not hashed).
    #[must_use]
    pub fn perception_stats(&self) -> &PerceptionStats {
        &self.perception.stats
    }

    /// Whether `observer` has `target` in sight as of the last pass
    /// (`GetObjectSeen`).
    #[must_use]
    pub fn object_seen(&self, observer: EntityId, target: EntityId) -> bool {
        self.perceiver(observer)
            .is_some_and(|p| p.seen.contains(&target))
    }

    /// Whether `observer` has `target` in hearing as of the last pass
    /// (`GetObjectHeard`).
    #[must_use]
    pub fn object_heard(&self, observer: EntityId, target: EntityId) -> bool {
        self.perceiver(observer)
            .is_some_and(|p| p.heard.contains(&target))
    }

    /// Whether sight between two entities is clear: the segment between
    /// their eye points ([`SIGHT_EYE_HEIGHT_MM`] above their positions) is
    /// blocked by no wall or closed door. Sight has no range here; the
    /// ranges belong to perception. A door at either end does not block
    /// its own sight. `None` when the world has no sight index or either
    /// entity does not exist. Pure and symmetric.
    #[must_use]
    pub fn line_of_sight(&self, a: EntityId, b: EntityId) -> Option<bool> {
        let index = self.perception.sight.as_deref()?;
        let pa = self.entities.get(&a)?.position;
        let pb = self.entities.get(&b)?.position;
        Some(!self.sight_blocked(index, pa, pb, &[a, b]))
    }

    /// [`Self::line_of_sight`] between two points on the ground (eye
    /// heights added); `None` without a sight index.
    #[must_use]
    pub fn line_of_sight_between(&self, a: Position, b: Position) -> Option<bool> {
        let index = self.perception.sight.as_deref()?;
        Some(!self.sight_blocked(index, a, b, &[]))
    }

    /// [`Self::line_of_sight_between`] with `ignore` not blocking (a
    /// trapped door does not hide its own trap); `None` without a sight
    /// index.
    pub(crate) fn line_of_sight_ignoring(
        &self,
        a: Position,
        b: Position,
        ignore: &[EntityId],
    ) -> Option<bool> {
        let index = self.perception.sight.as_deref()?;
        Some(!self.sight_blocked(index, a, b, ignore))
    }

    /// Whether the straight segment between two points is blocked by a wall or
    /// a closed door (the sight rule, [`Self::line_of_sight`]), the points taken
    /// as given: no eye height is added. A presentation question (it keeps a
    /// conversation camera inside the room), never an input to an outcome.
    /// `None` without a sight index.
    #[must_use]
    pub fn segment_blocked(&self, a: Position, b: Position) -> Option<bool> {
        let index = self.perception.sight.as_deref()?;
        let open = |d: EntityId| self.door_clear_to_sight(d);
        Some(index.blocked(to_mm3(a), to_mm3(b), &open, &[]))
    }

    /// Whether a door of the sight index lets sight through now (ADR-0024
    /// amendment 18): it is open, it was destroyed by damage,
    /// or its entity is gone (`DestroyObject`). The index keeps every door's
    /// mesh from load; this query decides, the same way blocking drops a
    /// door whose entity is gone.
    pub(crate) fn door_clear_to_sight(&self, door: EntityId) -> bool {
        match self.interactable(door) {
            None => true,
            Some(i) => i.open || i.durability.as_ref().is_some_and(|d| d.destroyed),
        }
    }

    fn sight_blocked(
        &self,
        index: &SightIndex,
        a: Position,
        b: Position,
        ignore: &[EntityId],
    ) -> bool {
        let eye = |p: Position| {
            let mut q = to_mm3(p);
            q[2] = q[2].saturating_add(i32::try_from(SIGHT_EYE_HEIGHT_MM).unwrap_or(0));
            q
        };
        let open = |d: EntityId| self.door_clear_to_sight(d);
        index.blocked(eye(a), eye(b), &open, ignore)
    }

    /// The perception phase of the tick (see the module docs).
    pub(crate) fn perception_phase(&mut self) {
        // Active observers evaluate the stealthed on their own timers.
        self.stealth_scan_phase();
        let now = self.tick().0;
        if now == 0
            || !now.is_multiple_of(PERCEPTION_PERIOD_TICKS)
            || self.perception.perceivers.is_empty()
        {
            return;
        }
        // Drop the destroyed.
        let gone: Vec<EntityId> = self
            .perception
            .perceivers
            .keys()
            .filter(|id| !self.entities.contains_key(id))
            .copied()
            .collect();
        for id in &gone {
            self.perception.perceivers.remove(id);
            self.perception.stats.dropped += 1;
        }
        if !gone.is_empty() {
            for id in &gone {
                self.perception.discovered.remove(id);
            }
            for p in self.perception.perceivers.values_mut() {
                for id in &gone {
                    p.seen.remove(id);
                    p.heard.remove(id);
                }
            }
        }
        self.perception.stats.passes += 1;
        // Already reported and still a living hostile in view: a creature that
        // turned hostile since the last pass has not been sighted yet.
        let hostile_in_view = self
            .party_hostiles_in_view()
            .keys()
            .any(|h| self.perception.sighted.contains(h));
        for &member in self.control.party() {
            self.perception.discovered.insert(member);
        }
        for &combatant in self.combat.combatants.keys() {
            self.perception.discovered.insert(combatant);
        }
        let ids: Vec<EntityId> = self.perception.perceivers.keys().copied().collect();
        let sight = self.perception.sight.clone();
        let mut events: Vec<(EntityId, EntityId, PerceptionKind)> = Vec::new();
        let mut newly_discovered: BTreeSet<EntityId> = BTreeSet::new();
        let mut detections: Vec<(EntityId, EntityId, crate::stealth::DetectRoll)> = Vec::new();
        let (mut pairs, mut los_tests, mut los_blocked) = (0_u64, 0_u64, 0_u64);
        // Sight between two creatures is the same both ways (one eye height, one segment): a
        // pair is tested once per pass, from the lower handle to the higher, and the other
        // direction reads the answer. This only saves work.
        let mut los_clear: BTreeMap<(EntityId, EntityId), bool> = BTreeMap::new();
        let mut dangers: Vec<(EntityId, EntityId)> = Vec::new();
        let mut held = 0_u64;
        for &obs in &ids {
            let (Some(p), Some(oe)) = (
                self.perception.perceivers.get(&obs),
                self.entities.get(&obs),
            ) else {
                continue;
            };
            if oe
                .sheet
                .as_ref()
                .is_some_and(crate::creature::CreatureSheet::is_dead)
            {
                continue;
            }
            let (sight_mm, hearing_mm) = self.perception_ranges(obs, p);
            let hear2 = i128::from(hearing_mm) * i128::from(hearing_mm);
            let see2 = i128::from(sight_mm) * i128::from(sight_mm);
            let obs_in_party = self.control.in_party(obs);
            for &other in &ids {
                if other == obs {
                    continue;
                }
                let Some(te) = self.entities.get(&other) else {
                    continue;
                };
                let other_in_party = self.control.in_party(other);
                // Every creature in the area perceives every other, near the party
                // or not; the party-discovery gate of ADR-0024
                // amendment 1 is gone. The discovered set is still
                // kept, for what reads it.
                pairs += 1;
                let d2 = dist2(oe.position, te.position);
                let mut heard = hearing_mm > 0 && d2 <= hear2;
                let mut seen = sight_mm > 0
                    && d2 <= see2
                    && match sight.as_deref() {
                        Some(index) => {
                            let key = if obs < other {
                                (obs, other)
                            } else {
                                (other, obs)
                            };
                            match los_clear.get(&key) {
                                Some(clear) => *clear,
                                None => {
                                    let (from, to) = if obs < other {
                                        (oe.position, te.position)
                                    } else {
                                        (te.position, oe.position)
                                    };
                                    los_tests += 1;
                                    let clear = !self.sight_blocked(index, from, to, &[]);
                                    if !clear {
                                        los_blocked += 1;
                                    }
                                    los_clear.insert(key, clear);
                                    clear
                                }
                            }
                        }
                        None => true,
                    };
                // Stealth (ADR-0024 amendments 7 and 13): a hostile observer's last
                // evaluation decides, sense by sense, whether it perceives a stealthed
                // creature it does not perceive yet; one already
                // perceived stays perceived.
                if (heard || seen)
                    && let Some(r) = self.stealth_scan_result(obs, other)
                {
                    let (was_seen, was_heard) = (p.seen.contains(&other), p.heard.contains(&other));
                    seen = seen && (was_seen || r.see);
                    heard = heard && (was_heard || r.hear);
                    if (seen || heard) && !was_seen && !was_heard {
                        detections.push((
                            obs,
                            other,
                            crate::stealth::DetectRoll {
                                roll: r.roll,
                                bonus: r.bonus,
                                dc: 1,
                            },
                        ));
                    }
                }
                if obs_in_party && (seen || heard) {
                    newly_discovered.insert(other);
                }
                if other_in_party && (seen || heard) {
                    newly_discovered.insert(obs);
                }
                // The danger window: a creature outside the party that
                // perceives a living hostile refreshes its entry; one that loses it keeps it
                // perceived, with no exit event, until the entry is 30 s old.
                let hostile = !obs_in_party
                    && !self.is_dead(other)
                    && crate::faction::hostility(self, obs, other)
                        == crate::faction::Hostility::Hostile;
                if hostile && (seen || heard) {
                    dangers.push((obs, other));
                }
                // While the entry is live (refreshed now, or within 30 s), neither sense
                // drops the target: the creature stays alert to it.
                let alert = hostile
                    && ((seen || heard)
                        || p.danger
                            .get(&other)
                            .is_some_and(|t| now.saturating_sub(*t) < DANGER_TICKS));
                let (was_seen, was_heard) = (p.seen.contains(&other), p.heard.contains(&other));
                if alert && ((was_seen && !seen) || (was_heard && !heard)) {
                    held += 1;
                }
                let (seen, heard) = if alert {
                    (seen || was_seen, heard || was_heard)
                } else {
                    (seen, heard)
                };
                match (p.heard.contains(&other), heard) {
                    (false, true) => events.push((obs, other, PerceptionKind::Heard)),
                    (true, false) => events.push((obs, other, PerceptionKind::Inaudible)),
                    _ => {}
                }
                match (p.seen.contains(&other), seen) {
                    (false, true) => events.push((obs, other, PerceptionKind::Seen)),
                    (true, false) => events.push((obs, other, PerceptionKind::Vanished)),
                    _ => {}
                }
            }
        }
        self.perception.discovered.extend(newly_discovered);
        // Refresh the danger entries, then drop the ones that ran out (their targets
        // were let go above, at the pass after the window ended) or whose target is gone,
        // dead or no longer hostile.
        for (obs, other) in dangers {
            if let Some(p) = self.perception.perceivers.get_mut(&obs) {
                p.danger.insert(other, now);
            }
        }
        let stale: Vec<(EntityId, EntityId)> = self
            .perception
            .perceivers
            .iter()
            .flat_map(|(obs, p)| p.danger.iter().map(move |(t, at)| (*obs, *t, *at)))
            .filter(|(obs, t, at)| {
                now.saturating_sub(*at) >= DANGER_TICKS
                    || !self.entities.contains_key(t)
                    || self.is_dead(*t)
                    || crate::faction::hostility(self, *obs, *t)
                        != crate::faction::Hostility::Hostile
            })
            .map(|(obs, t, _)| (obs, t))
            .collect();
        for (obs, t) in stale {
            if let Some(p) = self.perception.perceivers.get_mut(&obs) {
                p.danger.remove(&t);
            }
        }
        self.perception.stats.danger_held += held;
        for (obs, other, r) in detections {
            self.stealth_detected(obs, other, r);
        }
        let stats = &mut self.perception.stats;
        stats.pairs += pairs;
        stats.los_tests += los_tests;
        stats.los_blocked += los_blocked;
        let mut arms: Vec<(EntityId, EntityId)> = Vec::new();
        for (obs, other, kind) in events {
            let Some(p) = self.perception.perceivers.get_mut(&obs) else {
                continue;
            };
            match kind {
                PerceptionKind::Seen => {
                    p.seen.insert(other);
                    if self.control.in_party(other) && !self.control.in_party(obs) {
                        arms.push((obs, other));
                    }
                }
                PerceptionKind::Vanished => {
                    p.seen.remove(&other);
                }
                PerceptionKind::Heard => {
                    p.heard.insert(other);
                }
                PerceptionKind::Inaudible => {
                    p.heard.remove(&other);
                }
            }
            let perceived = Perceived {
                object: ScriptObject::Entity(other),
                kind,
            };
            p.last = Some(perceived);
            if self.perception.stats.trace.len() < TRACE_CAPACITY {
                self.perception.stats.trace.push((now, obs, other, kind));
            }
            self.perception
                .stats
                .events
                .entry(obs)
                .or_default()
                .bump(kind);
            if let Some(state) = self.script.as_deref_mut()
                && state
                    .objects
                    .get(&obs)
                    .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Perception))
            {
                state.push(
                    now,
                    Job::Hook {
                        owner: ScriptObject::Entity(obs),
                        hook: ScriptHook::Perception,
                        data: EventData {
                            perceived: Some(perceived),
                            ..EventData::default()
                        },
                    },
                );
                self.perception.stats.hooks_queued += 1;
            }
        }
        // A hostile observer's new sighting of a party creature, in an area whose stealth
        // experience is enabled, arms its countdown.
        for (obs, other) in arms {
            if self.stealth.xp_enabled
                && crate::faction::hostility(self, obs, other) == crate::faction::Hostility::Hostile
            {
                self.stealth_arm_countdown(obs);
            }
        }
        self.report_enemies_sighted(hostile_in_view);
    }

    /// Each living hostile a living party member sees now, with the first
    /// member in party order that sees it.
    fn party_hostiles_in_view(&self) -> BTreeMap<EntityId, EntityId> {
        let alive = |id: EntityId| self.entities.contains_key(&id) && !self.is_dead(id);
        let mut out = BTreeMap::new();
        for &member in self.control.party() {
            if !alive(member) {
                continue;
            }
            let Some(p) = self.perception.perceivers.get(&member) else {
                continue;
            };
            for &other in &p.seen {
                if alive(other)
                    && crate::faction::hostility(self, member, other)
                        == crate::faction::Hostility::Hostile
                {
                    out.entry(other).or_insert(member);
                }
            }
        }
        out
    }

    /// (ADR-0047 section 4) After a pass: each hostile in view that was not
    /// at the last pass is reported, in handle order. `before` says whether
    /// any living hostile was in view ahead of this pass.
    fn report_enemies_sighted(&mut self, before: bool) {
        let tick = self.tick();
        let now_seen = self.party_hostiles_in_view();
        for (&hostile, &observer) in &now_seen {
            if !self.perception.sighted.contains(&hostile) {
                self.out.push(cotoroid_protocol::CoreEvent::EnemySighted {
                    tick,
                    hostile,
                    observer,
                    encounter_start: !before,
                });
            }
        }
        self.perception.sighted = now_seen.into_keys().collect();
    }
}

impl World {
    /// The living creatures some party member sees and holds hostile, each with
    /// its position, in handle order: what a player sees to fight. Reads only.
    #[must_use]
    pub fn hostiles_seen_by_party(&self) -> Vec<(EntityId, cotoroid_protocol::Position)> {
        let party = self.control().party();
        let mut out: Vec<EntityId> = self
            .hostile_seen_pairs()
            .into_iter()
            .filter(|(obs, _)| party.contains(obs))
            .map(|(_, other)| other)
            .collect();
        out.sort();
        out.dedup();
        out.into_iter()
            .filter_map(|e| self.entities.get(&e).map(|x| (e, x.position)))
            .collect()
    }

    /// The `(observer, other)` pairs in which a living observer currently
    /// sees a living other that it holds **hostile** (`hostility(observer,
    /// other)`), in handle order. The state a faction change is compared
    /// against ([`Self::renotice_new_hostiles`]).
    #[must_use]
    pub(crate) fn hostile_seen_pairs(&self) -> BTreeSet<(EntityId, EntityId)> {
        let alive = |id: EntityId| {
            self.entities.get(&id).is_some_and(|e| {
                !e.sheet
                    .as_ref()
                    .is_some_and(crate::creature::CreatureSheet::is_dead)
            })
        };
        let mut out = BTreeSet::new();
        for (&obs, p) in &self.perception.perceivers {
            if !alive(obs) {
                continue;
            }
            for &other in &p.seen {
                if alive(other)
                    && crate::faction::hostility(self, obs, other)
                        == crate::faction::Hostility::Hostile
                {
                    out.insert((obs, other));
                }
            }
        }
        out
    }

    /// After a faction or reputation change: an observer that already sees
    /// a creature it now holds hostile, and did not before (`before` is
    /// [`Self::hostile_seen_pairs`] taken ahead of the change), is told
    /// again: a `Seen` event for that pair is queued as an `OnPerception`
    /// run due at [`renotice_due`] (two seconds after the
    /// change, ADR-0024 amendment 5), as if the creature had just come into
    /// sight.
    ///
    /// The perception phase only reports **changes of what is seen**, so
    /// without this a creature that turns hostile while its target is
    /// already in view (a scripted "the reinforcements were Sith all along")
    /// would never be offered the target as an enemy: the generic AI starts
    /// combat only from the perception, attacked and damaged hooks. The
    /// original's behaviour is unknown; no saved
    /// state is added (the hook is a job, the sets already existed).
    ///
    /// Pairs are visited in handle order, every pair as in the phase;
    /// the observer's `last` record
    /// and the event counters are updated as the phase does.
    pub(crate) fn renotice_new_hostiles(&mut self, before: &BTreeSet<(EntityId, EntityId)>) {
        let now = self.tick().0;
        let due = renotice_due(now);
        let fresh: Vec<(EntityId, EntityId)> = self
            .hostile_seen_pairs()
            .into_iter()
            .filter(|pair| !before.contains(pair))
            .collect();
        if fresh.is_empty() {
            return;
        }
        for (obs, other) in fresh {
            self.announce_seen(obs, other, due);
        }
    }

    /// Tells `obs` again that it sees `other`: its `last` record becomes a
    /// `Seen` of `other`, the trace and the event counters are updated as
    /// the perception phase does, and, when it has an `OnPerception` hook,
    /// a run of it with that event is queued due at `due`. The shared tail of [`Self::renotice_new_hostiles`]
    /// and [`Self::renotice_engagement`].
    fn announce_seen(&mut self, obs: EntityId, other: EntityId, due: u64) {
        let perceived = Perceived {
            object: ScriptObject::Entity(other),
            kind: PerceptionKind::Seen,
        };
        if let Some(p) = self.perception.perceivers.get_mut(&obs) {
            p.last = Some(perceived);
        }
        if self.perception.stats.trace.len() < TRACE_CAPACITY {
            self.perception
                .stats
                .trace
                .push((due, obs, other, PerceptionKind::Seen));
        }
        self.perception
            .stats
            .events
            .entry(obs)
            .or_default()
            .bump(PerceptionKind::Seen);
        if let Some(state) = self.script.as_deref_mut()
            && state
                .objects
                .get(&obs)
                .is_some_and(|o| o.hooks.contains_key(&ScriptHook::Perception))
        {
            state.push(
                due,
                Job::Hook {
                    owner: ScriptObject::Entity(obs),
                    hook: ScriptHook::Perception,
                    data: EventData {
                        perceived: Some(perceived),
                        ..EventData::default()
                    },
                },
            );
            self.perception.stats.hooks_queued += 1;
        }
    }

    /// The **engagement re-notice** (ADR-0027 amendment 6, provisional): party
    /// member `engaged` has just entered a fight with `foe` (combat calls
    /// this at the start of a round, and the test of what is new is
    /// there, `combat/mod.rs`, `start_round`). Every **other** party member
    /// that is not the leader, in roster order, that
    ///
    /// * is alive and commandable and is not already attacking (no attack
    ///   action at the front of its queue),
    /// * already sees `foe` (it is in the member's `seen` set), and
    /// * holds `foe` hostile,
    ///
    /// is told again that it sees `foe` ([`Self::announce_seen`], due now,
    /// so the hook runs in this tick's script phase). Nothing happens while
    /// a conversation, cutscene or modal screen holds the play context
    /// (the party phase's follow rule), or when either fighter is dead. A
    /// fight that began during such a hold is announced when it ends
    /// ([`Self::renotice_after_scene`]).
    ///
    /// Why: the content's companion AI engages from its perception hook
    /// only when the **leader** has an attack target, from its `OnAttacked`
    /// hook, or on a party member's shout. The player-leader has no hooks, so an attack on him
    /// shouts nothing, and a companion that saw the attacker earlier gets
    /// no new perception event either: it stood by. The core adds only the
    /// event; the content still decides whether, whom and how to fight.
    ///
    /// One call per new engagement, so at most one re-notice per (member,
    /// foe) for it: repeated rounds of the same pair add none. No state is
    /// added (the hook is a job; the sets already existed).
    pub(crate) fn renotice_engagement(&mut self, engaged: EntityId, foe: EntityId) {
        if self.control.party().len() < 2
            || self.control.context() != PlayContext::World
            || self.is_dead(engaged)
            || self.is_dead(foe)
            || !self.entities.contains_key(&foe)
        {
            return;
        }
        let leader = self.control.leader();
        let now = self.tick().0;
        let members: Vec<EntityId> = self
            .control
            .party()
            .iter()
            .copied()
            .filter(|m| *m != engaged && Some(*m) != leader)
            .collect();
        for m in members {
            if self.is_dead(m)
                || !self.commandable(m)
                || self.attempted_attack_target(m).is_some()
                || !self
                    .perception
                    .perceivers
                    .get(&m)
                    .is_some_and(|p| p.seen.contains(&foe))
                || crate::faction::hostility(self, m, foe) != crate::faction::Hostility::Hostile
            {
                continue;
            }
            self.announce_seen(m, foe, now);
            self.perception.stats.engagement_renotices += 1;
        }
    }

    /// (ADR-0027 amendment 7) The play context has just returned to `World`
    /// (a conversation or cutscene ended, a modal screen closed): the
    /// engagements that began while it was held were not re-noticed
    /// ([`Self::renotice_engagement`] does nothing outside `World`), and
    /// rounds that go on are not new, so they are re-noticed now, once:
    /// for every creature, in handle order, whose front action is an attack
    /// on a living party member (engaged: that member, foe: the creature),
    /// then for the leader's current attack target (engaged: the leader).
    /// A foe is taken once, at its first occurrence. The rules of who is
    /// told are those of [`Self::renotice_engagement`], unchanged.
    pub(crate) fn renotice_after_scene(&mut self) {
        if self.control.party().len() < 2 || self.control.context() != PlayContext::World {
            return;
        }
        let mut pairs: Vec<(EntityId, EntityId)> = Vec::new();
        let mut foes: BTreeSet<EntityId> = BTreeSet::new();
        let ids: Vec<EntityId> = self.entities.keys().copied().collect();
        for attacker in ids {
            if self.is_dead(attacker) {
                continue;
            }
            if let Some(victim) = self.attempted_attack_target(attacker)
                && self.control.in_party(victim)
                && !self.control.in_party(attacker)
                && foes.insert(attacker)
            {
                pairs.push((victim, attacker));
            }
        }
        if let Some(leader) = self.control.leader()
            && let Some(target) = self.attempted_attack_target(leader)
            && foes.insert(target)
        {
            pairs.push((leader, target));
        }
        for (engaged, foe) in pairs {
            self.renotice_engagement(engaged, foe);
        }
    }
}

/// Ticks between a faction or reputation change and its announcement
/// (ADR-0024 amendment 5): two seconds (it was two
/// perception periods while a period was one second; it keeps its length). A creature that a script turns hostile takes this long to react
/// to the new sides; a staging script that orders the same creature about
/// within a second of the change (`DelayCommand(1.0, ...)`) is therefore
/// heard first, which is why the content writes it that way.
pub const RENOTICE_DELAY_TICKS: u64 = 120;

/// The tick at which a faction or reputation change made at `now` is
/// announced again: `now` plus [`RENOTICE_DELAY_TICKS`].
#[must_use]
pub fn renotice_due(now: u64) -> u64 {
    now + RENOTICE_DELAY_TICKS
}

impl World {
    /// Where an entity stands now. Reads only.
    #[must_use]
    pub fn entity_position(&self, id: EntityId) -> Option<cotoroid_protocol::Position> {
        self.entities.get(&id).map(|x| x.position)
    }
}

impl World {
    /// Whether an entity has no action queued and no walk under way. Reads only.
    #[must_use]
    pub fn is_idle(&self, id: EntityId) -> bool {
        let queued = self
            .script
            .as_deref()
            .and_then(|s| s.objects.get(&id))
            .is_some_and(|o| !o.actions.is_empty());
        let walking = self
            .entities
            .get(&id)
            .is_some_and(|e| e.locomotion.goal().is_some());
        !queued && !walking
    }
}

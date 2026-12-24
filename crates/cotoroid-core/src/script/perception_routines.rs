// SPDX-License-Identifier: GPL-3.0-or-later

//! The faction, perception and nearest-object routines (ADR-0024,
//! `specs/perception.md` section 5), bound by name and signature with the
//! core's other world routines (registered from `routines.rs`).
//!
//! * Factions: `GetIsEnemy`, `GetIsFriend`, `GetIsNeutral`,
//!   `GetFactionEqual`, `GetReputation`, `AdjustReputation`,
//!   `GetFactionAverageReputation`. (`GetStandardFaction` and
//!   `ChangeToStandardFaction` live with the creature sheet.)
//! * Perception: `GetLastPerceived`, `GetLastPerceptionSeen`,
//!   `GetLastPerceptionHeard`, `GetLastPerceptionVanished`,
//!   `GetLastPerceptionInaudible` (the event of the running `OnPerception`
//!   script, else the object's last), `GetObjectSeen`, `GetObjectHeard`.
//! * Search: `GetNearestCreature` with its three criteria and
//!   `GetNearestObject`.
//!
//! The interface constants the criteria use are read from the profile's
//! registry by name (the numbers are the fallbacks both profiles carry).
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::nss::ConstValue;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::objects;
use crate::faction::{DEFAULT_REPUTATION, Hostility, hostility};
use crate::perception::{Perceived, PerceptionKind};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetIsEnemy", I, &[O, O], get_is_enemy),
    ("GetIsFriend", I, &[O, O], get_is_friend),
    ("GetIsNeutral", I, &[O, O], get_is_neutral),
    ("GetFactionEqual", I, &[O, O], get_faction_equal),
    ("GetReputation", I, &[O, O], get_reputation),
    ("AdjustReputation", Void, &[O, O, I], adjust_reputation),
    ("SurrenderToEnemies", Void, &[], surrender_to_enemies),
    (
        "GetFactionAverageReputation",
        I,
        &[O, O],
        get_faction_average_reputation,
    ),
    ("GetLastPerceived", O, &[], get_last_perceived),
    ("GetLastPerceptionSeen", I, &[], get_last_perception_seen),
    ("GetLastPerceptionHeard", I, &[], get_last_perception_heard),
    (
        "GetLastPerceptionVanished",
        I,
        &[],
        get_last_perception_vanished,
    ),
    (
        "GetLastPerceptionInaudible",
        I,
        &[],
        get_last_perception_inaudible,
    ),
    ("GetObjectSeen", I, &[O, O], get_object_seen),
    ("GetObjectHeard", I, &[O, O], get_object_heard),
    (
        "GetNearestCreature",
        O,
        &[I, I, O, I, I, I, I, I],
        get_nearest_creature,
    ),
    ("GetNearestObject", O, &[I, O, I], get_nearest_object),
];

// ---- helpers --------------------------------------------------------------------

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

/// The live entity behind object argument `i`.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// The running script's `OBJECT_SELF`, when it is a live entity.
fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn flag(v: bool) -> R {
    Ok(HostValue::Int(i32::from(v)))
}

fn object_value(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// An integer constant of the profile's registry, or `fallback`.
fn constant(w: &World, name: &str, fallback: i32) -> i32 {
    w.script
        .as_ref()
        .and_then(|s| match s.engine.registry().resolve_const(name) {
            Some(ConstValue::Int(v)) => Some(*v),
            _ => None,
        })
        .unwrap_or(fallback)
}

// ---- factions -----------------------------------------------------------------------

/// `Get{IsEnemy,IsFriend,IsNeutral}(oTarget, oSource)`: how `oSource`
/// feels about `oTarget` (the declaration: "TRUE if oSource considers
/// oTarget as ..."). FALSE when either object is invalid.
/// `GetIsEnemy`, `GetIsFriend`, `GetIsNeutral`: the source's faction towards
/// the target's. A door or placeable answers for its `Faction` here
/// (ADR-0024 amendment 11): content asks whether a faction marker is hostile
/// to the player (the Sand People ambushes and conversations). Perception
/// and targeting keep `hostility`, where such objects have no faction.
fn attitude(w: &World, c: &ActionCall<'_>, wanted: Hostility) -> R {
    let (target, source) = (entity(w, c, 0), entity(w, c, 1));
    flag(matches!((source, target), (Some(s), Some(t))
        if w.member_reputation_of(s, t)
            .map_or(Hostility::Neutral, Hostility::of_reputation) == wanted))
}

fn get_is_enemy(w: &mut World, c: ActionCall<'_>) -> R {
    attitude(w, &c, Hostility::Hostile)
}

fn get_is_friend(w: &mut World, c: ActionCall<'_>) -> R {
    attitude(w, &c, Hostility::Friendly)
}

fn get_is_neutral(w: &mut World, c: ActionCall<'_>) -> R {
    attitude(w, &c, Hostility::Neutral)
}

/// `GetFactionEqual(oFirstObject, oSecondObject)`: the two have the same
/// faction id. FALSE when either has no faction. A door or placeable answers
/// for its `Faction` (ADR-0024 amendment 11).
fn get_faction_equal(w: &mut World, c: ActionCall<'_>) -> R {
    flag(matches!(
        (entity(w, &c, 0).and_then(|a| w.member_faction_of(a)),
         entity(w, &c, 1).and_then(|b| w.member_faction_of(b))),
        (Some(a), Some(b)) if a == b
    ))
}

/// `GetReputation(oSource, oTarget)`: 0 to 100; -1 when either object is
/// invalid; 50 for a valid object that has no faction. A door or placeable
/// answers for its `Faction` (ADR-0024 amendment 9): content reads a faction
/// marker's reputation and adjusts by the difference, so the two must agree.
fn get_reputation(w: &mut World, c: ActionCall<'_>) -> R {
    let (Some(s), Some(t)) = (entity(w, &c, 0), entity(w, &c, 1)) else {
        return Ok(HostValue::Int(-1));
    };
    Ok(HostValue::Int(i32::from(
        w.member_reputation_of(s, t).unwrap_or(DEFAULT_REPUTATION),
    )))
}

/// `GetFactionAverageReputation(oSourceFactionMember, oTarget)`: how the
/// faction feels about the target. Every member of a faction has the same
/// reputation, so the average is `GetReputation`.
fn get_faction_average_reputation(w: &mut World, c: ActionCall<'_>) -> R {
    get_reputation(w, c)
}

/// `AdjustReputation(oTarget, oSourceFactionMember, nAdjustment)`: how the
/// source member's faction feels about the target's changes by the
/// amount, kept within 0 and 100. Objects without a faction, and two
/// objects of one faction, are ignored.
fn adjust_reputation(w: &mut World, c: ActionCall<'_>) -> R {
    let (target, source, delta) = (entity(w, &c, 0), entity(w, &c, 1), arg_int(&c, 2));
    if let (Some(t), Some(s)) = (target, source)
        && let (Some(ft), Some(fs)) = (w.faction_of(t), w.member_faction_of(s))
    {
        let before = w.hostile_seen_pairs();
        w.faction.adjust(fs, ft, delta);
        w.renotice_new_hostiles(&before);
    }
    Ok(HostValue::Void)
}

/// `SurrenderToEnemies()` (the declaration, KotOR.js `SurrenderToEnemies`): the
/// caller, if it is a creature and not the player, makes every creature within
/// 10 metres that is hostile to it stop what it is doing and feel neutral
/// (reputation 50) towards the caller's faction (`World::surrender_to_enemies_of`).
fn surrender_to_enemies(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(me) = caller_entity(w, &c) {
        w.surrender_to_enemies_of(me, false);
    }
    Ok(HostValue::Void)
}

// ---- perception ---------------------------------------------------------------------

/// The perception event the running script is about: its hook's event, else
/// the caller's last one.
fn last_event(w: &World, c: &ActionCall<'_>) -> Option<Perceived> {
    w.script
        .as_ref()
        .and_then(|s| s.current_data().perceived)
        .or_else(|| {
            let me = caller_entity(w, c)?;
            w.perceiver(me)?.last
        })
}

fn get_last_perceived(w: &mut World, c: ActionCall<'_>) -> R {
    let object = last_event(w, &c).and_then(|p| match p.object {
        ScriptObject::Entity(e) => Some(e),
        _ => None,
    });
    Ok(object_value(w, object))
}

fn last_kind_is(w: &World, c: &ActionCall<'_>, kind: PerceptionKind) -> R {
    flag(last_event(w, c).is_some_and(|p| p.kind == kind))
}

fn get_last_perception_seen(w: &mut World, c: ActionCall<'_>) -> R {
    last_kind_is(w, &c, PerceptionKind::Seen)
}

fn get_last_perception_heard(w: &mut World, c: ActionCall<'_>) -> R {
    last_kind_is(w, &c, PerceptionKind::Heard)
}

fn get_last_perception_vanished(w: &mut World, c: ActionCall<'_>) -> R {
    last_kind_is(w, &c, PerceptionKind::Vanished)
}

fn get_last_perception_inaudible(w: &mut World, c: ActionCall<'_>) -> R {
    last_kind_is(w, &c, PerceptionKind::Inaudible)
}

/// `GetObjectSeen(oTarget, oSource)`: `oSource` has `oTarget` in sight as
/// of the last perception pass.
fn get_object_seen(w: &mut World, c: ActionCall<'_>) -> R {
    flag(matches!(
        (entity(w, &c, 0), entity(w, &c, 1)),
        (Some(t), Some(s)) if w.object_seen(s, t)
    ))
}

/// `GetObjectHeard(oTarget, oSource)`.
fn get_object_heard(w: &mut World, c: ActionCall<'_>) -> R {
    flag(matches!(
        (entity(w, &c, 0), entity(w, &c, 1)),
        (Some(t), Some(s)) if w.object_heard(s, t)
    ))
}

// ---- search ---------------------------------------------------------------------------

/// The `CREATURE_TYPE_*`, `REPUTATION_TYPE_*`, `PERCEPTION_*` and
/// `PLAYER_CHAR_*` constants of the profile.
struct Constants {
    racial_type: i32,
    player_char: i32,
    class: i32,
    reputation: i32,
    is_alive: i32,
    has_spell_effect: i32,
    not_spell_effect: i32,
    perception: i32,
    racial_all: i32,
    rep_friend: i32,
    rep_enemy: i32,
    rep_neutral: i32,
}

impl Constants {
    fn read(w: &World) -> Self {
        Self {
            racial_type: constant(w, "CREATURE_TYPE_RACIAL_TYPE", 0),
            player_char: constant(w, "CREATURE_TYPE_PLAYER_CHAR", 1),
            class: constant(w, "CREATURE_TYPE_CLASS", 2),
            reputation: constant(w, "CREATURE_TYPE_REPUTATION", 3),
            is_alive: constant(w, "CREATURE_TYPE_IS_ALIVE", 4),
            has_spell_effect: constant(w, "CREATURE_TYPE_HAS_SPELL_EFFECT", 5),
            not_spell_effect: constant(w, "CREATURE_TYPE_DOES_NOT_HAVE_SPELL_EFFECT", 6),
            perception: constant(w, "CREATURE_TYPE_PERCEPTION", 7),
            racial_all: constant(w, "RACIAL_TYPE_ALL", 7),
            rep_friend: constant(w, "REPUTATION_TYPE_FRIEND", 0),
            rep_enemy: constant(w, "REPUTATION_TYPE_ENEMY", 1),
            rep_neutral: constant(w, "REPUTATION_TYPE_NEUTRAL", 2),
        }
    }
}

/// Whether `candidate` satisfies one criterion relative to `target`.
/// `None` for a criterion type this core does not know (it is ignored and
/// counted).
fn criterion(
    w: &World,
    k: &Constants,
    (kind, value): (i32, i32),
    candidate: EntityId,
    target: EntityId,
) -> Option<bool> {
    let sheet = w.sheet(candidate);
    Some(if kind == k.racial_type {
        value == k.racial_all || sheet.is_some_and(|s| s.race == value)
    } else if kind == k.player_char {
        let is_pc = w
            .entities
            .get(&candidate)
            .is_some_and(|e| e.kind == EntityKind::Player);
        is_pc == (value != 0)
    } else if kind == k.class {
        sheet.is_some_and(|s| s.level_by_class(value) > 0)
    } else if kind == k.reputation {
        // How the candidate feels about the target (reone, KotOR.js).
        let h = hostility(w, candidate, target);
        (value == k.rep_friend && h == Hostility::Friendly)
            || (value == k.rep_enemy && h == Hostility::Hostile)
            || (value == k.rep_neutral && h == Hostility::Neutral)
    } else if kind == k.is_alive {
        sheet.is_none_or(|s| !s.is_dead()) == (value != 0)
    } else if kind == k.has_spell_effect {
        // The criterion is not modelled: nothing counts as having a spell effect.
        false
    } else if kind == k.not_spell_effect {
        true
    } else if kind == k.perception {
        // What the target perceives of the candidate (KotOR.js; the
        // declaration's use is "the nearest enemy I can see").
        let seen = w.object_seen(target, candidate);
        let heard = w.object_heard(target, candidate);
        match value {
            0 => seen && heard,
            1 => !seen && !heard,
            2 => heard && !seen,
            3 => seen && !heard,
            4 => !heard,
            5 => heard,
            6 => !seen,
            7 => seen,
            _ => return None,
        }
    } else {
        return None;
    })
}

/// Squared 3D distance between two entities, in mm squared.
fn dist2(w: &World, a: EntityId, b: EntityId) -> Option<i128> {
    let (pa, pb) = (w.entities.get(&a)?.position, w.entities.get(&b)?.position);
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    let (dx, dy, dz) = (
        d(pa.x_mm, pb.x_mm),
        d(pa.y_mm, pb.y_mm),
        d(pa.z_mm, pb.z_mm),
    );
    Some(dx * dx + dy * dy + dz * dz)
}

/// `GetNearestCreature(nFirstCriteriaType, nFirstCriteriaValue, oTarget,
/// nNth, ...)`: the `nNth` (1-based) nearest creature to `oTarget` that
/// meets every given criterion, by 3D distance then handle. The player is a
/// creature; `oTarget` itself is not a candidate. `OBJECT_INVALID` when
/// there are fewer than `nNth` or the target is invalid. Criteria: racial
/// type, player character, class, reputation, alive, spell effect (none
/// exist), perception; a criterion type the core does not know is ignored
/// and counted.
fn get_nearest_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let k = Constants::read(w);
    let target = entity(w, &c, 2);
    let nth = arg_int(&c, 3);
    let criteria: Vec<(i32, i32)> = [(0, 1), (4, 5), (6, 7)]
        .iter()
        .map(|&(t, v)| (arg_int(&c, t), arg_int(&c, v)))
        .filter(|(t, _)| *t != -1)
        .collect();
    w.perception.stats.nearest_calls += 1;
    let Some(target) = target.filter(|_| nth >= 1) else {
        return Ok(object_value(w, None));
    };
    let mut unknown: Vec<i32> = Vec::new();
    let mut ranked: Vec<(i128, EntityId)> = Vec::new();
    // A search for who is an enemy, a friend or neutral (`REPUTATION`) leaves
    // the dead out unless the call says what it wants of them with an
    // `IS_ALIVE` criterion (KotOR.js skips them; the content's combat AI
    // never filters them, and corpses are not attacked).
    // A search by `PERCEPTION` alone keeps them.
    let skip_dead = criteria.iter().any(|(t, _)| *t == k.reputation)
        && !criteria.iter().any(|(t, _)| *t == k.is_alive);
    for (id, e) in &w.entities {
        if *id == target || !matches!(e.kind, EntityKind::Creature | EntityKind::Player) {
            continue;
        }
        if skip_dead && w.sheet(*id).is_some_and(|s| s.is_dead()) {
            continue;
        }
        // A body the original would have removed is not there to find
        // (ADR-0025 amendment 32).
        if w.body_is_gone_to_scripts(*id) {
            continue;
        }
        let mut ok = true;
        for crit in &criteria {
            match criterion(w, &k, *crit, *id, target) {
                Some(true) => {}
                Some(false) => {
                    ok = false;
                    break;
                }
                None => unknown.push(crit.0),
            }
        }
        if ok && let Some(d) = dist2(w, *id, target) {
            ranked.push((d, *id));
        }
    }
    ranked.sort_unstable();
    let found = usize::try_from(nth - 1)
        .ok()
        .and_then(|n| ranked.get(n))
        .map(|r| r.1);
    unknown.sort_unstable();
    unknown.dedup();
    for kind in unknown {
        *w.perception.stats.nearest_unknown.entry(kind).or_default() += 1;
    }
    if found.is_some() {
        w.perception.stats.nearest_found += 1;
    }
    Ok(object_value(w, found))
}

/// The `OBJECT_TYPE_*` bit of an entity kind (`None`: not an object type).
fn type_bit(kind: EntityKind, bits: &[i32; 8]) -> Option<i32> {
    Some(match kind {
        EntityKind::Creature | EntityKind::Player => bits[0],
        EntityKind::Door => bits[1],
        EntityKind::Placeable => bits[2],
        EntityKind::Waypoint => bits[3],
        EntityKind::Trigger => bits[4],
        EntityKind::Encounter => bits[5],
        EntityKind::Sound => bits[6],
        EntityKind::Store => bits[7],
        _ => return None,
    })
}

/// A candidate of `GetNearestObject`: entities rank before items at equal
/// distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Nearest {
    Entity(EntityId),
    Item(cotoroid_protocol::ItemId),
}

/// `GetNearestObject(nObjectType, oTarget, nNth)`: the `nNth` nearest object
/// of the given type mask, by 3D distance then handle; `oTarget` itself is
/// not a candidate. With `OBJECT_TYPE_ITEM` in
/// the mask the items lying on the floor compete by distance with the
/// entities (entities first at equal distance; `nNth` counts across both);
/// items in a pack or container never do. Area-of-effect objects are never
/// matched: the core has none.
fn get_nearest_object(w: &mut World, c: ActionCall<'_>) -> R {
    let item_bit = constant(w, "OBJECT_TYPE_ITEM", 2);
    let bits = [
        constant(w, "OBJECT_TYPE_CREATURE", 1),
        constant(w, "OBJECT_TYPE_DOOR", 8),
        constant(w, "OBJECT_TYPE_PLACEABLE", 64),
        constant(w, "OBJECT_TYPE_WAYPOINT", 32),
        constant(w, "OBJECT_TYPE_TRIGGER", 4),
        constant(w, "OBJECT_TYPE_ENCOUNTER", 256),
        constant(w, "OBJECT_TYPE_SOUND", 512),
        constant(w, "OBJECT_TYPE_STORE", 128),
    ];
    let (mask, nth) = (arg_int(&c, 0), arg_int(&c, 2));
    let Some(target) = entity(w, &c, 1).filter(|_| nth >= 1) else {
        return Ok(object_value(w, None));
    };
    let mut ranked: Vec<(i128, Nearest)> = w
        .entities
        .iter()
        .filter(|(id, e)| **id != target && type_bit(e.kind, &bits).is_some_and(|b| mask & b != 0))
        .filter(|(id, _)| !w.body_is_gone_to_scripts(**id))
        .filter_map(|(id, _)| Some((dist2(w, *id, target)?, Nearest::Entity(*id))))
        .collect();
    if mask & item_bit != 0
        && let Some(from) = w.entities.get(&target).map(|e| e.position)
    {
        for (item, at) in w.floor_item_positions() {
            let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
            let (dx, dy, dz) = (
                d(at.x_mm, from.x_mm),
                d(at.y_mm, from.y_mm),
                d(at.z_mm, from.z_mm),
            );
            ranked.push((dx * dx + dy * dy + dz * dz, Nearest::Item(item)));
        }
    }
    ranked.sort_unstable();
    let found = usize::try_from(nth - 1)
        .ok()
        .and_then(|n| ranked.get(n))
        .map(|r| r.1);
    Ok(match found {
        Some(Nearest::Item(item)) => HostValue::Object(objects::encode_item(item)),
        Some(Nearest::Entity(e)) => object_value(w, Some(e)),
        None => object_value(w, None),
    })
}

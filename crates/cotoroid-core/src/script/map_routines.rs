// SPDX-License-Identifier: GPL-3.0-or-later

//! Map pins and encounters (`specs/party.md` section 14).
//! * `SetMapPinEnabled(oMapPin, nEnabled)` keeps the flag on the waypoint's
//!   script state and saves it. The world reads it for the map view (`World::map_pin_overrides`).
//! * `SetEncounterActive(nNewValue, oEncounter)` and
//!   `GetEncounterActive(oEncounter)` keep the encounter's flag in its script
//!   state (saved). An inactive encounter's polygon is silent (no enter or
//!   exit event, no `OnEntered` or `OnExit`, no heartbeat, no admission), as
//!   `trigger_phase` reads it. An encounter whose GIT says `Active` 0 starts
//!   silent (`seed_state`). An exhausted wave makes the encounter inactive;
//!   activation scans its occupants.
//! * The six counters of an encounter (ADR-0053 amendment 1):
//!   `GetEncounterSpawnsMax` and `Set...` (`Respawns`, the
//!   respawns allowed, -1 no limit; the template's until a script sets one),
//!   `GetEncounterSpawnsCurrent` and `Set...` (`CurrentSpawns`, respawns
//!   used), `SetEncounterDifficulty` and `Get...` (a row of
//!   `encdifficulty.2da`). Saved in the encounter's runtime state.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::objects;
use crate::encounter::EncounterRuntime;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("SetMapPinEnabled", Void, &[O, I], set_map_pin_enabled),
    ("SetEncounterActive", Void, &[I, O], set_encounter_active),
    ("GetEncounterActive", I, &[O], get_encounter_active),
    ("GetEncounterSpawnsMax", I, &[O], get_encounter_spawns_max),
    (
        "SetEncounterSpawnsMax",
        Void,
        &[I, O],
        set_encounter_spawns_max,
    ),
    (
        "GetEncounterSpawnsCurrent",
        I,
        &[O],
        get_encounter_spawns_current,
    ),
    (
        "SetEncounterSpawnsCurrent",
        Void,
        &[I, O],
        set_encounter_spawns_current,
    ),
    (
        "SetEncounterDifficulty",
        Void,
        &[I, O],
        set_encounter_difficulty,
    ),
    ("GetEncounterDifficulty", I, &[O], get_encounter_difficulty),
];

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

/// The live entity of kind `kind` behind object argument `i`.
fn entity_of_kind(w: &World, c: &ActionCall<'_>, i: usize, kind: EntityKind) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.entities.get(&e).is_some_and(|x| x.kind == kind) => {
            Some(e)
        }
        _ => None,
    }
}

fn count(w: &mut World, what: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(what.to_owned())
        .or_insert(0) += 1;
}

/// `SetMapPinEnabled(oMapPin, nEnabled)`: a waypoint; any other object is
/// ignored (counted).
fn set_map_pin_enabled(w: &mut World, c: ActionCall<'_>) -> R {
    let enabled = arg_int(&c, 1) != 0;
    match entity_of_kind(w, &c, 0, EntityKind::Waypoint) {
        Some(e) => {
            if let Some(o) = w
                .script
                .as_deref_mut()
                .and_then(|s| s.obj_mut(ScriptObject::Entity(e)))
            {
                o.map_pin_enabled = Some(enabled);
            }
        }
        None => count(w, "SetMapPinEnabled"),
    }
    Ok(HostValue::Void)
}

/// `SetEncounterActive(nNewValue, oEncounter)`.
fn set_encounter_active(w: &mut World, c: ActionCall<'_>) -> R {
    let active = arg_int(&c, 0) != 0;
    match entity_of_kind(w, &c, 1, EntityKind::Encounter) {
        Some(e) => {
            if let Some(o) = w
                .script
                .as_deref_mut()
                .and_then(|s| s.obj_mut(ScriptObject::Entity(e)))
            {
                o.encounter_inactive = !active;
            }
            if active {
                w.encounter_activated(e);
            }
        }
        None => count(w, "SetEncounterActive"),
    }
    Ok(HostValue::Void)
}

/// `GetEncounterActive(oEncounter)`: 0 for an object that is no encounter.
fn get_encounter_active(w: &mut World, c: ActionCall<'_>) -> R {
    let active = entity_of_kind(w, &c, 0, EntityKind::Encounter)
        .and_then(|e| {
            w.script
                .as_deref()
                .and_then(|s| s.obj(ScriptObject::Entity(e)))
        })
        .is_some_and(|o| !o.encounter_inactive);
    Ok(HostValue::Int(i32::from(active)))
}

/// The encounter behind object argument `i`, or counts `what` and gives
/// `None`.
fn encounter_arg(w: &mut World, c: &ActionCall<'_>, i: usize, what: &str) -> Option<EntityId> {
    let e = entity_of_kind(w, c, i, EntityKind::Encounter);
    if e.is_none() {
        count(w, what);
    }
    e
}

/// `GetEncounterSpawnsMax(oEncounter)`: 0 for an object that is no encounter.
fn get_encounter_spawns_max(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(e) = encounter_arg(w, &c, 0, "GetEncounterSpawnsMax") else {
        return Ok(HostValue::Int(0));
    };
    let set = w.encounter_runtime(e).and_then(|r| r.spawns_max);
    let template = w.encounter_data().defs.get(&e).map_or(0, |d| d.respawns);
    Ok(HostValue::Int(set.unwrap_or(template)))
}

/// `SetEncounterSpawnsMax(nNewValue, oEncounter)`.
fn set_encounter_spawns_max(w: &mut World, c: ActionCall<'_>) -> R {
    let value = arg_int(&c, 0);
    if let Some(e) = encounter_arg(w, &c, 1, "SetEncounterSpawnsMax") {
        edit_encounter(w, e, |r| r.spawns_max = Some(value));
    }
    Ok(HostValue::Void)
}

/// `GetEncounterSpawnsCurrent(oEncounter)`: respawns used (`CurrentSpawns`).
fn get_encounter_spawns_current(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(e) = encounter_arg(w, &c, 0, "GetEncounterSpawnsCurrent") else {
        return Ok(HostValue::Int(0));
    };
    let made = w.encounter_runtime(e).map_or(0, |r| r.current_spawns);
    Ok(HostValue::Int(i32::try_from(made).unwrap_or(i32::MAX)))
}

/// `SetEncounterSpawnsCurrent(nNewValue, oEncounter)`: a negative value is 0.
fn set_encounter_spawns_current(w: &mut World, c: ActionCall<'_>) -> R {
    let value = u32::try_from(arg_int(&c, 0).max(0)).unwrap_or(0);
    if let Some(e) = encounter_arg(w, &c, 1, "SetEncounterSpawnsCurrent") {
        edit_encounter(w, e, |r| r.current_spawns = value);
    }
    Ok(HostValue::Void)
}

/// `SetEncounterDifficulty(nEncounterDifficulty, oEncounter)`: a row of
/// `encdifficulty.2da` (`ENCOUNTER_DIFFICULTY_*`).
fn set_encounter_difficulty(w: &mut World, c: ActionCall<'_>) -> R {
    let value = arg_int(&c, 0);
    if let Some(e) = encounter_arg(w, &c, 1, "SetEncounterDifficulty") {
        edit_encounter(w, e, |r| r.difficulty = Some(value));
    }
    Ok(HostValue::Void)
}

/// `GetEncounterDifficulty(oEncounter)`: 0 for an object that is no
/// encounter.
fn get_encounter_difficulty(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(e) = encounter_arg(w, &c, 0, "GetEncounterDifficulty") else {
        return Ok(HostValue::Int(0));
    };
    let set = w.encounter_runtime(e).and_then(|r| r.difficulty);
    let template = w
        .encounter_data()
        .defs
        .get(&e)
        .map_or(0, |d| d.difficulty_index);
    Ok(HostValue::Int(set.unwrap_or(template)))
}

/// Changes an encounter's saved state.
fn edit_encounter(w: &mut World, e: EntityId, f: impl FnOnce(&mut EncounterRuntime)) {
    f(w.objects.encounters.entry(e).or_default());
}

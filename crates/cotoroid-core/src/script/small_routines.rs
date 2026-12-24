// SPDX-License-Identifier: GPL-3.0-or-later

//! Small routines (`specs/party.md` section 14):
//!
//! * object queries: `GetObjectType`, `GetAppearanceType`,
//!   `GetCreatureSize`;
//! * actions: `ActionLockObject`, `DoDoorAction`, `ActionBarkString`;
//! * blocking: `GetBlockingDoor`, `GetBlockingCreature` (what last stopped
//!   the mover, `BlockingState::note`);
//! * defaults: `GetIsPoisoned` and `GetIsImmune` answer `FALSE` (no poison
//!   and no immunity is modelled yet: poison arrives with 67a), counted;
//!   `ResetDialogState` is counted (the core has no global dialog state apart
//!   from the conversation, which ends through its own paths).
//!
//! Not implemented, on purpose: the credits, the movies and the `YavinHack*`
//! routines. Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::objects;
use super::routines::queue_action;
use super::state::{Action, QuickAct};
use crate::interact::Act;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetObjectType", I, &[O], get_object_type),
    ("GetAppearanceType", I, &[O], get_appearance_type),
    ("GetCreatureSize", I, &[O], get_creature_size),
    ("ActionLockObject", Void, &[O], action_lock_object),
    ("DoDoorAction", Void, &[O, I], do_door_action),
    ("GetBlockingDoor", O, &[], get_blocking_door),
    ("GetBlockingCreature", O, &[O], get_blocking_creature),
    ("GetIsPoisoned", I, &[O], get_is_poisoned),
    ("GetIsImmune", I, &[O, I, O], get_is_immune),
    ("ResetDialogState", Void, &[], reset_dialog_state),
    ("ActionBarkString", Void, &[I], action_bark_string),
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

fn live_entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.entities.contains_key(&e) => Some(e),
        _ => None,
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

fn object_value(w: &World, e: Option<EntityId>) -> HostValue {
    HostValue::Object(
        e.filter(|e| w.entities.contains_key(e))
            .map_or(ObjectId::INVALID, |e| {
                objects::encode(ScriptObject::Entity(e))
            }),
    )
}

fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

/// `GetObjectType(oTarget)`: the `OBJECT_TYPE_*` of an entity or an item;
/// -1 for an invalid object (the declaration), and for the module and the
/// area, which have no such type.
fn get_object_type(w: &mut World, c: ActionCall<'_>) -> R {
    let raw = arg_object(&c, 0);
    let k = |w: &World, name: &str, fallback: i32| w.script_constant(name, fallback);
    let value = if let Some(item) = objects::decode_item(raw) {
        if w.item(item).is_some() {
            k(w, "OBJECT_TYPE_ITEM", 2)
        } else {
            -1
        }
    } else {
        match live_entity(w, &c, 0).and_then(|e| w.entities.get(&e).map(|x| x.kind)) {
            Some(EntityKind::Creature | EntityKind::Player) => k(w, "OBJECT_TYPE_CREATURE", 1),
            Some(EntityKind::Door) => k(w, "OBJECT_TYPE_DOOR", 8),
            Some(EntityKind::Placeable) => k(w, "OBJECT_TYPE_PLACEABLE", 64),
            Some(EntityKind::Waypoint) => k(w, "OBJECT_TYPE_WAYPOINT", 32),
            Some(EntityKind::Trigger) => k(w, "OBJECT_TYPE_TRIGGER", 4),
            Some(EntityKind::Store) => k(w, "OBJECT_TYPE_STORE", 128),
            Some(EntityKind::Encounter) => k(w, "OBJECT_TYPE_ENCOUNTER", 256),
            Some(EntityKind::Sound) => k(w, "OBJECT_TYPE_SOUND", 512),
            _ => -1,
        }
    };
    Ok(HostValue::Int(value))
}

/// `GetAppearanceType(oCreature)`: the `appearance.2da` row of the sheet;
/// 0 for an object without one (the declaration).
fn get_appearance_type(w: &mut World, c: ActionCall<'_>) -> R {
    let v = live_entity(w, &c, 0)
        .and_then(|e| w.sheet(e))
        .map_or(0, |s| s.appearance);
    Ok(HostValue::Int(v))
}

/// `GetCreatureSize(oCreature)`: the `sizecategory` of the appearance row
/// (a row of `creaturesize.2da`, `CREATURE_SIZE_*`); 0 (`INVALID`) without
/// a sheet, a row or a size.
fn get_creature_size(w: &mut World, c: ActionCall<'_>) -> R {
    let size = live_entity(w, &c, 0)
        .and_then(|e| w.sheet(e))
        .and_then(|s| cotoroid_rules::AppearanceId::from_cell(s.appearance))
        .and_then(|id| w.rules().and_then(|r| r.appearances.get(id)))
        .and_then(|row| row.size_category)
        .and_then(|s| i32::try_from(s.index()).ok())
        .unwrap_or(0);
    Ok(HostValue::Int(size))
}

/// `ActionLockObject(oTarget)`: queued on the caller; a door or a placeable
/// is locked when the action reaches the front. There is no approach: the
/// lock is set where the caller stands (provisional). In KotOR II
/// a door that runs it on itself is not locked (measured in original saves).
fn action_lock_object(w: &mut World, c: ActionCall<'_>) -> R {
    let target = live_entity(w, &c, 0).filter(|e| {
        w.entities
            .get(e)
            .is_some_and(|x| matches!(x.kind, EntityKind::Door | EntityKind::Placeable))
    });
    if let Some(t) = target {
        let owner = caller(w, &c);
        queue_action(w, owner, Action::Quick(QuickAct::Lock(t)));
    } else {
        defaulted(w, "ActionLockObject");
    }
    Ok(HostValue::Void)
}

/// `DoDoorAction(oTargetDoor, nDoorAction)`: open and unlock are the
/// interactions `ActionOpenDoor` and `ActionUnlockObject` queue; bash, ignore
/// and knock are not modelled (counted, as `GetIsDoorActionPossible` does).
fn do_door_action(w: &mut World, c: ActionCall<'_>) -> R {
    let door = live_entity(w, &c, 0).filter(|e| {
        w.entities
            .get(e)
            .is_some_and(|x| x.kind == EntityKind::Door)
    });
    let act = match arg_int(&c, 1) {
        0 => Some(Act::OpenDoor),
        1 => Some(Act::Security),
        _ => None,
    };
    match (caller(w, &c), door, act) {
        (Some(owner), Some(d), Some(a)) => w.queue_script_interaction(owner, d, a),
        _ => {
            w.interact_stats.door_actions_unmodelled += 1;
            defaulted(w, "DoDoorAction");
        }
    }
    Ok(HostValue::Void)
}

/// `GetBlockingDoor()`: the last closed door that stopped the caller's walk
/// or steer; `OBJECT_INVALID` for a caller that is no creature or was never
/// stopped by one.
fn get_blocking_door(w: &mut World, c: ActionCall<'_>) -> R {
    let me = match caller(w, &c) {
        Some(ScriptObject::Entity(e)) => Some(e),
        _ => None,
    };
    let door = me.and_then(|m| w.blocking.last_door.get(&m).copied());
    Ok(object_value(w, door))
}

/// `GetBlockingCreature(oTarget)`: the last creature that stopped `oTarget`.
fn get_blocking_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let by = live_entity(w, &c, 0).and_then(|m| w.blocking.last_creature.get(&m).copied());
    Ok(object_value(w, by))
}

/// `GetIsPoisoned(oObject)`: whether a poison effect is on it (67a).
fn get_is_poisoned(w: &mut World, c: ActionCall<'_>) -> R {
    let poisoned = live_entity(w, &c, 0).is_some_and(|e| w.is_poisoned(e));
    Ok(HostValue::Int(i32::from(poisoned)))
}

/// `GetIsImmune(oCreature, nImmunityType, oVersus)`: an immunity effect or a
/// Force immunity feat of that type (67a); `oVersus` is not read.
fn get_is_immune(w: &mut World, c: ActionCall<'_>) -> R {
    let kind = match c.args.get(1) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    };
    let immune = live_entity(w, &c, 0).is_some_and(|e| w.is_immune_to(e, kind));
    Ok(HostValue::Int(i32::from(immune)))
}

/// `ResetDialogState()`: counted; the core keeps no dialog state a failing
/// `OnDialog` script could leave behind.
fn reset_dialog_state(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "ResetDialogState");
    Ok(HostValue::Void)
}

/// `ActionBarkString(strRef)`: queued on the caller; the bark is the
/// `BarkString` presentation event when the action runs.
fn action_bark_string(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    queue_action(w, owner, Action::Quick(QuickAct::Bark(arg_int(&c, 0))));
    Ok(HostValue::Void)
}

impl World {
    /// Runs a [`QuickAct`] that reached the front of `owner`'s queue.
    pub(super) fn run_quick_action(&mut self, owner: ScriptObject, q: QuickAct) {
        match (q, owner) {
            (QuickAct::Surrender, ScriptObject::Entity(me)) => self.queued_surrender_of(me),
            // A door that locks itself: KotOR II leaves the lock as it was
            // (`GameTraits::door_locks_itself`).
            (QuickAct::Lock(t), ScriptObject::Entity(me))
                if me == t && !self.game.traits().door_locks_itself => {}
            // A door destroyed by damage cannot be locked again (ADR-0030
            // amendment 28).
            (QuickAct::Lock(t), _) if self.is_destroyed_door(t) => {}
            (QuickAct::Lock(t), _) => {
                if let Some(o) = self
                    .script
                    .as_deref_mut()
                    .and_then(|s| s.obj_mut(ScriptObject::Entity(t)))
                {
                    o.locked = true;
                }
            }
            (QuickAct::Bark(strref), ScriptObject::Entity(e)) => self.bark_string(e, strref),
            _ => {}
        }
    }
}

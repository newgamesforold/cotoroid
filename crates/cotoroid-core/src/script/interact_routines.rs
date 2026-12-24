// SPDX-License-Identifier: GPL-3.0-or-later

//! The interaction routines (ADR-0020, `specs/interaction.md` section 6),
//! bound by name and signature with the core's other world routines
//! (registered from `routines.rs`).
//!
//! The "last" accessors read what the act stored on `OBJECT_SELF` (the door
//! or placeable whose hook is running), as xoreos and KotOR.js do. Nothing
//! here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptObject};

use super::objects;
use crate::interact::{Act, Interactable};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every interaction
/// routine (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetLastUsedBy", O, &[], get_last_used_by),
    ("GetLastOpenedBy", O, &[], get_last_opened_by),
    ("GetLastClosedBy", O, &[], get_last_closed_by),
    ("GetClickingObject", O, &[], get_clicking_object),
    ("GetIsOpen", I, &[O], get_is_open),
    ("ActionOpenDoor", Void, &[O], action_open_door),
    ("ActionCloseDoor", Void, &[O], action_close_door),
    ("ActionInteractObject", Void, &[O], action_interact_object),
    (
        "GetIsDoorActionPossible",
        I,
        &[O, I],
        get_is_door_action_possible,
    ),
];

/// `DOOR_ACTION_OPEN` of `nwscript.nss`.
const DOOR_ACTION_OPEN: i32 = 0;
/// `DOOR_ACTION_UNLOCK`.
const DOOR_ACTION_UNLOCK: i32 = 1;
/// `DOOR_ACTION_BASH`.
const DOOR_ACTION_BASH: i32 = 2;

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn live_entity(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

fn self_data<'w>(w: &'w World, c: &ActionCall<'_>) -> Option<&'w Interactable> {
    match caller(w, c) {
        Some(ScriptObject::Entity(e)) => w.interactable(e),
        _ => None,
    }
}

fn object_of(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn kind_of(w: &World, e: EntityId) -> Option<EntityKind> {
    w.entities.get(&e).map(|x| x.kind)
}

fn get_last_used_by(w: &mut World, c: ActionCall<'_>) -> R {
    let e = self_data(w, &c).and_then(|i| i.last_used_by);
    Ok(object_of(w, e))
}

fn get_last_opened_by(w: &mut World, c: ActionCall<'_>) -> R {
    let e = self_data(w, &c).and_then(|i| i.last_opened_by);
    Ok(object_of(w, e))
}

fn get_last_closed_by(w: &mut World, c: ActionCall<'_>) -> R {
    let e = self_data(w, &c).and_then(|i| i.last_closed_by);
    Ok(object_of(w, e))
}

/// `GetClickingObject`: the object that last acted on `OBJECT_SELF`
/// (KotOR.js; reone does not implement it).
fn get_clicking_object(w: &mut World, c: ActionCall<'_>) -> R {
    let e = self_data(w, &c).and_then(|i| i.last_used_by);
    Ok(object_of(w, e))
}

fn get_is_open(w: &mut World, c: ActionCall<'_>) -> R {
    let open = live_entity(w, arg_object(&c, 0))
        .filter(|e| {
            matches!(
                kind_of(w, *e),
                Some(EntityKind::Door | EntityKind::Placeable)
            )
        })
        .and_then(|e| w.interactable(e))
        .is_some_and(|i| i.open);
    Ok(HostValue::Int(i32::from(open)))
}

fn queue(w: &mut World, c: &ActionCall<'_>, act: Act, wanted: EntityKind) -> R {
    let target = live_entity(w, arg_object(c, 0)).filter(|e| kind_of(w, *e) == Some(wanted));
    if let (Some(owner), Some(target)) = (caller(w, c), target) {
        w.queue_script_interaction(owner, target, act);
    }
    Ok(HostValue::Void)
}

fn action_open_door(w: &mut World, c: ActionCall<'_>) -> R {
    queue(w, &c, Act::OpenDoor, EntityKind::Door)
}

fn action_close_door(w: &mut World, c: ActionCall<'_>) -> R {
    queue(w, &c, Act::CloseDoor, EntityKind::Door)
}

fn action_interact_object(w: &mut World, c: ActionCall<'_>) -> R {
    queue(w, &c, Act::UsePlaceable, EntityKind::Placeable)
}

/// `GetIsDoorActionPossible(oTargetDoor, nDoorAction)`: open is possible
/// for a closed, unlocked door; unlock for a locked one (KotOR.js); bash for
/// a locked, breakable one (ADR-0030); the other actions (ignore, knock) are
/// not modelled: `FALSE`, counted.
fn get_is_door_action_possible(w: &mut World, c: ActionCall<'_>) -> R {
    let door =
        live_entity(w, arg_object(&c, 0)).filter(|e| kind_of(w, *e) == Some(EntityKind::Door));
    let action = arg_int(&c, 1);
    let possible = match (door, action) {
        (None, _) => false,
        (Some(d), DOOR_ACTION_OPEN) => {
            !w.is_locked(d) && w.interactable(d).is_some_and(|i| !i.open)
        }
        (Some(d), DOOR_ACTION_UNLOCK) => w.is_locked(d),
        // Bash is possible when the `Bash` command would be accepted for
        // the door itself (ADR-0030).
        (Some(d), DOOR_ACTION_BASH) => w.bash_refusal(d).is_none(),
        (Some(_), _) => {
            w.interact_stats.door_actions_unmodelled += 1;
            false
        }
    };
    Ok(HostValue::Int(i32::from(possible)))
}

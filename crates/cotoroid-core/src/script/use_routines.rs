// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines of the player actions (ADR-0030, `specs/items.md` section
//! 10), bound by name and signature with the core's other world routines
//! (registered from `routines.rs`).
//!
//! * **The item-activation hook's context** (read in the module's
//!   `Mod_OnActvtItem` script): `GetItemActivated`, `GetItemActivator`,
//!   `GetItemActivatedTarget`, `GetItemActivatedTargetLocation`. Outside such
//!   a run they answer `OBJECT_INVALID` and the empty location. The item is
//!   valid in the hook even when its last unit was spent: it is destroyed
//!   right after the hook.
//! * **`ActionUnlockObject(oTarget)`**: queues the `Security` act on
//!   `OBJECT_SELF` (KotOR.js `ActionUnlockObject` is a skill check): the
//!   caller walks up, tries once and, on success, opens it. A script's
//!   unlock is the same act as the player's.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
};
use cotoroid_protocol::{EntityKind, ScriptObject};

use super::objects;
use super::state::LocationValue;
use crate::interact::Act;
use crate::use_actions::ActivationEvent;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Location as L, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetItemActivated", O, &[], get_item_activated),
    ("GetItemActivator", O, &[], get_item_activator),
    ("GetItemActivatedTarget", O, &[], get_item_activated_target),
    (
        "GetItemActivatedTargetLocation",
        L,
        &[],
        get_item_activated_target_location,
    ),
    ("ActionUnlockObject", Void, &[O], action_unlock_object),
];

fn event(w: &World) -> Option<ActivationEvent> {
    w.script.as_ref().and_then(|s| s.current_data().activation)
}

fn entity_value(w: &World, e: Option<cotoroid_protocol::EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// `GetItemActivated()`: the item the running activation hook is about.
fn get_item_activated(w: &mut World, _c: ActionCall<'_>) -> R {
    let item = event(w)
        .map(|e| e.item)
        .filter(|i| w.item(*i).is_some())
        .map_or(ObjectId::INVALID, objects::encode_item);
    Ok(HostValue::Object(item))
}

/// `GetItemActivator()`: who used it.
fn get_item_activator(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(w, event(w).map(|e| e.activator)))
}

/// `GetItemActivatedTarget()`: the object the power was cast at.
fn get_item_activated_target(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(w, event(w).and_then(|e| e.target)))
}

/// `GetItemActivatedTargetLocation()`: the place of the object the power was
/// cast at, as it is when the routine is called (the empty location when it
/// is gone or outside the hook).
fn get_item_activated_target_location(w: &mut World, _c: ActionCall<'_>) -> R {
    let value = event(w)
        .and_then(|e| e.target)
        .and_then(|t| w.entities.get(&t))
        .map(|e| LocationValue {
            x_mm: e.position.x_mm,
            y_mm: e.position.y_mm,
            z_mm: e.position.z_mm,
            facing: e.facing.0,
        });
    let h = match (value, w.script.as_deref_mut()) {
        (Some(v), Some(s)) => EngineHandle(s.locations.intern(v)),
        _ => EngineHandle::EMPTY,
    };
    Ok(HostValue::Engine(EngineType::Location, h))
}

/// `ActionUnlockObject(oTarget)`: queues the `Security` act on the caller
/// for a door or placeable.
fn action_unlock_object(w: &mut World, c: ActionCall<'_>) -> R {
    let target = match c.args.first() {
        Some(HostValue::Object(o)) => match objects::decode(*o) {
            Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
            _ => None,
        },
        _ => None,
    }
    .filter(|e| {
        w.entities
            .get(e)
            .is_some_and(|x| matches!(x.kind, EntityKind::Door | EntityKind::Placeable))
    });
    let owner = objects::decode(c.context.caller).filter(|o| w.object_exists(*o));
    if let (Some(owner), Some(target)) = (owner, target) {
        w.queue_script_interaction(owner, target, Act::Security);
    }
    Ok(HostValue::Void)
}

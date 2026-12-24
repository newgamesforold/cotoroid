// SPDX-License-Identifier: GPL-3.0-or-later

//! The routines of the item hooks (ADR-0025 amendment 1,
//! `items/hooks.rs`): `GetModuleItemAcquired`, `GetModuleItemAcquiredFrom`,
//! `GetModuleItemLost`, `GetModuleItemLostBy` (read in a module's
//! `OnAcquireItem` and `OnUnAcquireItem` scripts), and `GetLastDisturbed`,
//! `GetInventoryDisturbType`, `GetInventoryDisturbItem` (read in a
//! container's `OnInvDisturbed` script). All read the item event of the
//! running hook; outside such a run they answer `OBJECT_INVALID` (or the
//! type for an added item, `INVENTORY_DISTURB_TYPE_ADDED`).
//!
//! The disturb types are read from the profile's registry by name; the
//! fallbacks are the K1 values (added 0, removed 1).

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::items::{ItemEvent, ItemId};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetModuleItemAcquired", O, &[], get_module_item_acquired),
    (
        "GetModuleItemAcquiredFrom",
        O,
        &[],
        get_module_item_acquired_from,
    ),
    ("GetModuleItemLost", O, &[], get_module_item_lost),
    ("GetModuleItemLostBy", O, &[], get_module_item_lost_by),
    ("GetLastDisturbed", O, &[], get_last_disturbed),
    (
        "GetInventoryDisturbType",
        I,
        &[],
        get_inventory_disturb_type,
    ),
    (
        "GetInventoryDisturbItem",
        O,
        &[],
        get_inventory_disturb_item,
    ),
];

fn event(w: &World) -> Option<ItemEvent> {
    w.script.as_ref().and_then(|s| s.current_data().item)
}

fn item_value(w: &World, id: Option<ItemId>) -> HostValue {
    HostValue::Object(
        id.filter(|i| w.item(*i).is_some())
            .map_or(ObjectId::INVALID, objects::encode_item),
    )
}

fn entity_value(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// `GetModuleItemAcquired()`: the item an `OnAcquireItem` run is about.
fn get_module_item_acquired(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(item_value(w, event(w).map(|e| e.item)))
}

/// `GetModuleItemAcquiredFrom()`: the holder it came from (none for a
/// created item).
fn get_module_item_acquired_from(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(w, event(w).and_then(|e| e.other)))
}

/// `GetModuleItemLost()`: the item an `OnUnAcquireItem` run is about.
fn get_module_item_lost(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(item_value(w, event(w).map(|e| e.item)))
}

/// `GetModuleItemLostBy()`: the party member that lost it.
fn get_module_item_lost_by(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(w, event(w).and_then(|e| e.other)))
}

/// `GetLastDisturbed()`: the creature that disturbed the inventory, when
/// the core knows it (a take or a creature's give; not a script's
/// `GiveItem`).
fn get_last_disturbed(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(entity_value(w, event(w).and_then(|e| e.other)))
}

/// `GetInventoryDisturbType()`: `INVENTORY_DISTURB_TYPE_ADDED` or
/// `_REMOVED`. (`_STOLEN` needs a notion of ownership the core does not
/// have.)
fn get_inventory_disturb_type(w: &mut World, _c: ActionCall<'_>) -> R {
    let added = event(w).is_none_or(|e| e.added);
    let v = if added {
        w.script_constant("INVENTORY_DISTURB_TYPE_ADDED", 0)
    } else {
        w.script_constant("INVENTORY_DISTURB_TYPE_REMOVED", 1)
    };
    Ok(HostValue::Int(v))
}

/// `GetInventoryDisturbItem()`.
fn get_inventory_disturb_item(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(item_value(w, event(w).map(|e| e.item)))
}

/// The names of these routines, in table order.
pub fn names() -> Vec<&'static str> {
    TABLE.iter().map(|t| t.0).collect()
}

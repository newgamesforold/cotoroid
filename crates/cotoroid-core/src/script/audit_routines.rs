// SPDX-License-Identifier: GPL-3.0-or-later

//! Routines an audit found unhandled:
//! plain reads of state the core already holds, and one flag write.
//!
//! * `GetChallengeRating`: the creature sheet's rating (`ChallengeRating`
//!   of the template, hundredths in the sheet), 0.0 for an invalid object, a
//!   non-creature and a creature with no rating.
//! * `GetIdentified`, `SetIdentified`: the item's identified flag; FALSE and
//!   no change for an invalid object or one that is not an item.
//! * `GetWeaponRanged`: the `rangedweapon` column of the item's base item
//!   row; FALSE for anything else.
//! * `GetLockKeyRequired`, `GetLockLockable`, `GetLockUnlockDC`,
//!   `GetLockLockDC`: the `KeyRequired`, `Lockable`, `OpenLockDC` and
//!   `CloseLockDC` the content gives a door or placeable
//!   ([`crate::use_actions::LockInfo`]); 0 for anything else.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::items::ItemId;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetChallengeRating", F, &[O], get_challenge_rating),
    ("GetIdentified", I, &[O], get_identified),
    ("SetIdentified", Void, &[O, I], set_identified),
    ("GetWeaponRanged", I, &[O], get_weapon_ranged),
    ("GetLockKeyRequired", I, &[O], get_lock_key_required),
    ("GetLockLockable", I, &[O], get_lock_lockable),
    ("GetLockUnlockDC", I, &[O], get_lock_unlock_dc),
    ("GetLockLockDC", I, &[O], get_lock_lock_dc),
];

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

fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn live_item(w: &World, c: &ActionCall<'_>, i: usize) -> Option<ItemId> {
    objects::decode_item(arg_object(c, i)).filter(|id| w.item(*id).is_some())
}

/// `GetChallengeRating(oCreature)`: the sheet's rating (hundredths) as a
/// float.
fn get_challenge_rating(w: &mut World, c: ActionCall<'_>) -> R {
    let centi = entity(w, &c, 0)
        .and_then(|e| w.sheet(e))
        .map_or(0, |s| s.progression.challenge_rating);
    #[allow(clippy::cast_precision_loss)]
    Ok(HostValue::Float(centi as f32 / 100.0))
}

/// `GetIdentified(oItem)`.
fn get_identified(w: &mut World, c: ActionCall<'_>) -> R {
    let on = live_item(w, &c, 0)
        .and_then(|id| w.item(id))
        .is_some_and(|i| i.identified);
    Ok(HostValue::Int(i32::from(on)))
}

/// `SetIdentified(oItem, bIdentified)`: any non-zero value sets the flag.
fn set_identified(w: &mut World, c: ActionCall<'_>) -> R {
    let on = arg_int(&c, 1) != 0;
    if let Some(item) = live_item(w, &c, 0).and_then(|id| w.items.store.get_mut(id)) {
        item.identified = on;
    }
    Ok(HostValue::Void)
}

/// `GetWeaponRanged(oItem)`: the base item row's `rangedweapon`.
fn get_weapon_ranged(w: &mut World, c: ActionCall<'_>) -> R {
    let ranged = live_item(w, &c, 0)
        .and_then(|id| w.base_item_of(id))
        .is_some_and(|row| row.ranged);
    Ok(HostValue::Int(i32::from(ranged)))
}

fn lock_int(w: &World, c: &ActionCall<'_>, read: fn(&crate::use_actions::LockInfo) -> i32) -> R {
    let v = entity(w, c, 0).and_then(|e| w.lock_info(e)).map_or(0, read);
    Ok(HostValue::Int(v))
}

/// `GetLockKeyRequired(oObject)`.
fn get_lock_key_required(w: &mut World, c: ActionCall<'_>) -> R {
    lock_int(w, &c, |l| i32::from(l.key_required))
}

/// `GetLockLockable(oObject)`.
fn get_lock_lockable(w: &mut World, c: ActionCall<'_>) -> R {
    lock_int(w, &c, |l| i32::from(l.lockable))
}

/// `GetLockUnlockDC(oObject)`: what Security must reach ([`World::unlock_dc`];
/// KotOR II answers by the lock's grade).
fn get_lock_unlock_dc(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(
        entity(w, &c, 0).map_or(0, |e| w.unlock_dc(e)),
    ))
}

/// `GetLockLockDC(oObject)`: the lock's `CloseLockDC`.
fn get_lock_lock_dc(w: &mut World, c: ActionCall<'_>) -> R {
    lock_int(w, &c, |l| l.close_dc)
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The trap routines (ADR-0030 amendment 3, `specs/traps.md`): the
//! accessors of a trapped door, placeable or trigger, bound by name and
//! signature with the core's other world routines (registered from
//! `routines.rs`). Content calls `GetTrapBaseType` from the trap script; the
//! rest are the declared surface (no script of the profiles calls them).
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId, ScriptString};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every trap routine
/// (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetLastDisarmed", O, &[], get_last_disarmed),
    ("GetLastTrapDetected", O, &[O], get_last_trap_detected),
    ("GetNearestTrapToObject", O, &[O, I], get_nearest_trap),
    ("GetTrapDisarmable", I, &[O], get_trap_disarmable),
    ("GetTrapDetectable", I, &[O], get_trap_detectable),
    ("GetTrapDetectedBy", I, &[O, O], get_trap_detected_by),
    ("GetTrapFlagged", I, &[O], get_trap_flagged),
    ("GetTrapBaseType", I, &[O], get_trap_base_type),
    ("GetTrapOneShot", I, &[O], get_trap_one_shot),
    ("GetTrapCreator", O, &[O], get_trap_creator),
    ("GetTrapKeyTag", S, &[O], get_trap_key_tag),
    ("GetTrapDisarmDC", I, &[O], get_trap_disarm_dc),
    ("GetTrapDetectDC", I, &[O], get_trap_detect_dc),
    ("SetTrapDetectedBy", I, &[O, O], set_trap_detected_by),
    ("GetIsTrapped", I, &[O], get_is_trapped),
    ("SetTrapDisabled", Void, &[O], set_trap_disabled),
];

fn arg_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn live(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn object_value(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn flag(v: bool) -> R {
    Ok(HostValue::Int(i32::from(v)))
}

/// The trap data of argument `i`, whether the trap is armed or spent.
fn info<'w>(w: &'w World, c: &ActionCall<'_>, i: usize) -> Option<&'w crate::traps::TrapInfo> {
    live(w, arg_object(c, i)).and_then(|e| w.trap_info(e))
}

/// `GetLastDisarmed()`: who disarmed the trap on `OBJECT_SELF`.
fn get_last_disarmed(w: &mut World, c: ActionCall<'_>) -> R {
    let by = caller_entity(w, &c)
        .and_then(|e| w.trap_info(e))
        .and_then(|t| t.disarmed_by);
    Ok(object_value(w, by))
}

/// `GetLastTrapDetected(oTarget)`.
fn get_last_trap_detected(w: &mut World, c: ActionCall<'_>) -> R {
    let trap = live(w, arg_object(&c, 0)).and_then(|e| w.traps().last_detected.get(&e).copied());
    Ok(object_value(w, trap))
}

/// `GetNearestTrapToObject(oTarget, nTrapDetected)`: the nearest armed trap
/// (ties by handle); with `nTrapDetected` only one `oTarget` has detected
/// (or the party flagged).
fn get_nearest_trap(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(from) = live(w, arg_object(&c, 0)) else {
        return Ok(object_value(w, None));
    };
    let detected_only = matches!(c.args.get(1), Some(HostValue::Int(v)) if *v != 0);
    let Some(here) = w.entities.get(&from).map(|e| e.position) else {
        return Ok(object_value(w, None));
    };
    let mut best: Option<(i128, EntityId)> = None;
    for (id, t) in &w.traps().traps {
        if !t.armed || *id == from {
            continue;
        }
        if detected_only && !(t.detected_by.contains(&from) || t.flagged || t.laid) {
            continue;
        }
        let Some(at) = w.trap_center(*id) else {
            continue;
        };
        let (dx, dy) = (
            i128::from(at.x_mm - here.x_mm),
            i128::from(at.y_mm - here.y_mm),
        );
        let d = dx * dx + dy * dy;
        if best.is_none_or(|(b, _)| d < b) {
            best = Some((d, *id));
        }
    }
    Ok(object_value(w, best.map(|(_, id)| id)))
}

fn get_trap_disarmable(w: &mut World, c: ActionCall<'_>) -> R {
    flag(info(w, &c, 0).is_some_and(|t| t.disarmable))
}

fn get_trap_detectable(w: &mut World, c: ActionCall<'_>) -> R {
    flag(info(w, &c, 0).is_some_and(|t| t.detectable))
}

/// `GetTrapDetectedBy(oTrap, oCreature)`.
fn get_trap_detected_by(w: &mut World, c: ActionCall<'_>) -> R {
    let who = live(w, arg_object(&c, 1));
    flag(info(w, &c, 0).is_some_and(|t| who.is_some_and(|e| t.detected_by.contains(&e))))
}

/// `GetTrapFlagged(oTrap)`: visible to all.
fn get_trap_flagged(w: &mut World, c: ActionCall<'_>) -> R {
    flag(info(w, &c, 0).is_some_and(|t| t.flagged || t.laid))
}

/// `GetTrapBaseType(oTrap)` (`TRAP_BASE_TYPE_*`, a row of `traps.2da`); -1
/// for an object that is not trapped.
fn get_trap_base_type(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(info(w, &c, 0).map_or(-1, |t| t.trap_type)))
}

fn get_trap_one_shot(w: &mut World, c: ActionCall<'_>) -> R {
    flag(info(w, &c, 0).is_some_and(|t| t.one_shot))
}

/// `GetTrapCreator(oTrap)`: `OBJECT_INVALID` for a trap of the content.
fn get_trap_creator(w: &mut World, c: ActionCall<'_>) -> R {
    let by = info(w, &c, 0).and_then(|t| t.creator);
    Ok(object_value(w, by))
}

/// `GetTrapKeyTag(oTrap)`: the content names no key for a trap (empty).
fn get_trap_key_tag(_w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::String(ScriptString::new(b"")))
}

fn get_trap_disarm_dc(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(info(w, &c, 0).map_or(0, |t| t.disarm_dc)))
}

fn get_trap_detect_dc(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(info(w, &c, 0).map_or(0, |t| t.detect_dc)))
}

/// `SetTrapDetectedBy(oTrap, oDetector)`: TRUE when the trap exists.
fn set_trap_detected_by(w: &mut World, c: ActionCall<'_>) -> R {
    let (Some(trap), Some(who)) = (live(w, arg_object(&c, 0)), live(w, arg_object(&c, 1))) else {
        return flag(false);
    };
    flag(w.set_trap_detected(trap, who))
}

fn get_is_trapped(w: &mut World, c: ActionCall<'_>) -> R {
    flag(live(w, arg_object(&c, 0)).is_some_and(|e| w.is_trapped(e)))
}

/// `SetTrapDisabled(oTrap)`.
fn set_trap_disabled(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(e) = live(w, arg_object(&c, 0)) {
        w.disable_trap(e);
    }
    Ok(HostValue::Void)
}

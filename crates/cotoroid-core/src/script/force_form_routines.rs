// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II routines of the Force-point and form state (`specs/powers.md` section 15):
//! `SetBonusForcePoints` 801, `AddBonusForcePoints` 802,
//! `GetBonusForcePoints` 803, `IsFormActive` 816, `GetSpellFormMask` 817,
//! `GetSpellBaseForcePointCost` 818 and `SetCurrentForm` 859. The state and
//! its rules are [`crate::powers::forms`]'s; these are the bindings.
//!
//! All are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)). Nothing here
//! names a feat, power, module or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes; `GetBonusForcePoints` is
/// declared `void` there, and an `int` prototype is bound as a variant.
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetSpellForcePointCost", I, &[], get_spell_force_point_cost),
    ("SetBonusForcePoints", Void, &[O, I], set_bonus_force_points),
    ("AddBonusForcePoints", Void, &[O, I], add_bonus_force_points),
    ("GetBonusForcePoints", Void, &[O], get_bonus_force_points),
    ("IsFormActive", I, &[O, I], is_form_active),
    ("GetSpellFormMask", I, &[I], get_spell_form_mask),
    (
        "GetSpellBaseForcePointCost",
        I,
        &[I],
        get_spell_base_force_point_cost,
    ),
    ("SetCurrentForm", Void, &[O, I], set_current_form),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

/// A live creature an argument names: any entity with a sheet (the player
/// included).
fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    let raw = match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => cotoroid_ncs::vm::ObjectId::INVALID,
    };
    match objects::decode(raw) {
        Some(ScriptObject::Entity(e)) if w.sheet(e).is_some() => Some(e),
        _ => None,
    }
}

/// Counts a call the core refused or answered with a default.
fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

fn counted(w: &mut World, routine: &str, ok: bool) {
    if !ok {
        defaulted(w, routine);
    }
}

/// `GetSpellForcePointCost()`: what the running cast costs its caster.
fn get_spell_force_point_cost(w: &mut World, c: ActionCall<'_>) -> R {
    let caller = match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    };
    Ok(HostValue::Int(w.spell_force_cost_now(caller)))
}

/// `SetBonusForcePoints(oCreature, nBonusFP)`.
fn set_bonus_force_points(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature(w, &c, 0).is_some_and(|e| w.set_bonus_force_points(e, arg_int(&c, 1)));
    counted(w, "SetBonusForcePoints", ok);
    Ok(HostValue::Void)
}

/// `AddBonusForcePoints(oCreature, nBonusFP)`.
fn add_bonus_force_points(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature(w, &c, 0).is_some_and(|e| w.add_bonus_force_points(e, arg_int(&c, 1)));
    counted(w, "AddBonusForcePoints", ok);
    Ok(HostValue::Void)
}

/// `GetBonusForcePoints(oCreature)`: the original pushes
/// the integer pool although the game's file declares the routine `void`.
/// The VM pops exactly what the registry declares, so under the `void`
/// prototype the value cannot reach a script and nothing is answered; under
/// an `int` prototype (a corrected `nwscript.nss`, bound as a variant) the
/// pool is answered, 0 for a target that is not a creature.
fn get_bonus_force_points(w: &mut World, c: ActionCall<'_>) -> R {
    if c.routine.ret != NssType::Int {
        return Ok(HostValue::Void);
    }
    let points = creature(w, &c, 0).map_or(0, |e| w.bonus_force_points(e));
    Ok(HostValue::Int(points))
}

/// `IsFormActive(oCreature, nFormID)`.
fn is_form_active(w: &mut World, c: ActionCall<'_>) -> R {
    let active = creature(w, &c, 0).is_some_and(|e| w.is_form_active(e, arg_int(&c, 1)));
    Ok(HostValue::Int(i32::from(active)))
}

/// `GetSpellFormMask(nSpellID)`.
fn get_spell_form_mask(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.spell_form_mask(arg_int(&c, 0))))
}

/// `GetSpellBaseForcePointCost(nSpellID)`.
fn get_spell_base_force_point_cost(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.spell_base_force_cost(arg_int(&c, 0))))
}

/// `SetCurrentForm(oCreature, nFormID)`: nothing (counted) unless the
/// creature knows the form as a power.
fn set_current_form(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature(w, &c, 0).is_some_and(|e| w.set_current_form(e, arg_int(&c, 1)));
    counted(w, "SetCurrentForm", ok);
    Ok(HostValue::Void)
}

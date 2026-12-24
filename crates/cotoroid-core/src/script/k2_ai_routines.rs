// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II routines of the creature AI and heartbeat:
//!
//! * `ForceHeartbeat` (medium confidence): the
//!   creature's ordinary heartbeat runs at once, nested in the calling
//!   script, and the heartbeat timer restarts from now.
//! * `SetHealTarget` / `GetHealTarget`: stored per creature
//!   and read back. The original does not save it; ours is saved, because a
//!   restored world continues exactly (`ObjState::heal_target`).
//! * `SetFakeCombatState`: [`World::in_fake_combat`].
//! * `ActionSwitchWeapons`: the core has no weapon sets, so the action is
//!   queued and completes at once with no effect (counted).
//! * `CreatureFlourishWeapon` (low confidence): no flourish
//!   is drawn (counted); the creature goes into the fake combat state.
//! * `SetCreatureAILevel`, `ResetCreatureAILevel`, `SetForceAlwaysUpdate`,
//!   `SetOrientOnClick`, `SetKeepStealthInDialog`: no-ops, counted in the
//!   party's `routine_defaults` under the routine's name. The original stores
//!   a number that no routine reads back;
//!   what the engine does with it is not known, or (AI level, updates far
//!   from the player) has no counterpart here, as every object is simulated.
//!
//! All are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)). Nothing here
//! names a module, tag, resref or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, ScriptHook, ScriptObject};

use super::objects;
use super::routines::queue_action;
use super::state::{Action, EventData, Job};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("ForceHeartbeat", Void, &[O], force_heartbeat),
    ("SetHealTarget", Void, &[O, O], set_heal_target),
    ("GetHealTarget", O, &[O], get_heal_target),
    ("ActionSwitchWeapons", Void, &[], action_switch_weapons),
    ("SetCreatureAILevel", Void, &[O, I], set_creature_ai_level),
    ("ResetCreatureAILevel", Void, &[O], reset_creature_ai_level),
    (
        "SetForceAlwaysUpdate",
        Void,
        &[O, I],
        set_force_always_update,
    ),
    (
        "CreatureFlourishWeapon",
        Void,
        &[O],
        creature_flourish_weapon,
    ),
    ("SetOrientOnClick", Void, &[O, I], set_orient_on_click),
    (
        "SetKeepStealthInDialog",
        Void,
        &[I],
        set_keep_stealth_in_dialog,
    ),
    ("SetFakeCombatState", Void, &[O, I], set_fake_combat_state),
];

fn raw_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

/// The live entity an argument names.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(raw_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// A live creature (the player included), dead or not.
fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    entity(w, c, i).filter(|e| {
        w.entities
            .get(e)
            .is_some_and(|x| matches!(x.kind, EntityKind::Player | EntityKind::Creature))
    })
}

/// Counts a call the core answered with a default.
fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

/// `ForceHeartbeat(oCreature)`: a creature's
/// heartbeat script, if it has one, runs now with the creature as
/// `OBJECT_SELF` before the caller continues; then the creature's heartbeat
/// timer restarts from the current tick (its next ordinary beat is one
/// period later, drawn as usual), even with no script assigned. An invalid
/// target or a non-creature does nothing. A dead creature still counts.
fn force_heartbeat(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(id) = creature(w, &c, 0) else {
        return Ok(HostValue::Void);
    };
    let owner = ScriptObject::Entity(id);
    w.fire_hook(owner, ScriptHook::Heartbeat, EventData::default());
    // The hook may have destroyed the creature.
    if !w.contains(id) {
        return Ok(HostValue::Void);
    }
    let now = w.now();
    let due = now.saturating_add(w.heartbeat_period(owner, now));
    if let Some(s) = w.script.as_deref_mut() {
        let key = s
            .queue
            .iter()
            .find(|(_, j)| matches!(j, Job::Heartbeat { owner: o } if *o == owner))
            .map(|(k, _)| *k);
        if let Some(k) = key {
            s.queue.remove(&k);
        }
        // A creature with no heartbeat job gets one, so the timer exists
        // (it fires nothing until a script is assigned).
        s.push(due, Job::Heartbeat { owner });
    }
    Ok(HostValue::Void)
}

/// `SetHealTarget(oidHealer, oidTarget)`: PROVISIONAL. An
/// invalid target clears it.
fn set_heal_target(w: &mut World, c: ActionCall<'_>) -> R {
    let Some(healer) = entity(w, &c, 0) else {
        return Ok(HostValue::Void);
    };
    let target = entity(w, &c, 1);
    if let Some(o) = w
        .script
        .as_deref_mut()
        .and_then(|s| s.obj_mut(ScriptObject::Entity(healer)))
    {
        o.heal_target = target;
    }
    Ok(HostValue::Void)
}

/// `GetHealTarget(oidHealer)`: the stored target while it still exists,
/// else `OBJECT_INVALID`.
fn get_heal_target(w: &mut World, c: ActionCall<'_>) -> R {
    let target = entity(w, &c, 0)
        .and_then(|h| {
            w.script
                .as_deref()
                .and_then(|s| s.obj(ScriptObject::Entity(h)))
        })
        .and_then(|o| o.heal_target)
        .filter(|t| w.contains(*t));
    Ok(HostValue::Object(target.map_or(ObjectId::INVALID, |t| {
        objects::encode(ScriptObject::Entity(t))
    })))
}

/// `ActionSwitchWeapons()`: the core has no weapon sets. The action is
/// queued and completes at once with no effect (counted, so a queue behind
/// it still advances).
fn action_switch_weapons(w: &mut World, c: ActionCall<'_>) -> R {
    defaulted(w, "ActionSwitchWeapons");
    let owner = objects::decode(c.context.caller).filter(|o| w.object_exists(*o));
    queue_action(w, owner, Action::Wait { ticks_left: 0 });
    Ok(HostValue::Void)
}

fn set_creature_ai_level(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "SetCreatureAILevel");
    Ok(HostValue::Void)
}

fn reset_creature_ai_level(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "ResetCreatureAILevel");
    Ok(HostValue::Void)
}

fn set_force_always_update(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "SetForceAlwaysUpdate");
    Ok(HostValue::Void)
}

/// `CreatureFlourishWeapon(oCreature)`: no flourish animation is wired
/// (counted). A living, armed creature goes into the fake combat state for as
/// long as a round of real combat would keep it there: provisional, because
/// nothing turns this one off again and the comment of `SetFakeCombatState`
/// says the state is cleared shortly after.
fn creature_flourish_weapon(w: &mut World, c: ActionCall<'_>) -> R {
    defaulted(w, "CreatureFlourishWeapon");
    if let Some(e) = creature(w, &c, 0)
        && !w.is_dead(e)
        && crate::items::equipped_weapon(w, e).is_some()
        && !w
            .combatant(e)
            .is_some_and(|c| c.fake_until == Some(u64::MAX))
    {
        let until = w.now().saturating_add(crate::combat::IN_COMBAT_TICKS);
        w.set_fake_combat(e, Some(until));
    }
    Ok(HostValue::Void)
}

fn set_orient_on_click(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "SetOrientOnClick");
    Ok(HostValue::Void)
}

fn set_keep_stealth_in_dialog(w: &mut World, _c: ActionCall<'_>) -> R {
    defaulted(w, "SetKeepStealthInDialog");
    Ok(HostValue::Void)
}

/// `SetFakeCombatState(oObject, nEnable)`.
fn set_fake_combat_state(w: &mut World, c: ActionCall<'_>) -> R {
    let on = matches!(c.args.get(1), Some(HostValue::Int(v)) if *v != 0);
    if let Some(e) = creature(w, &c, 0) {
        w.set_fake_combat(e, on.then_some(u64::MAX));
    }
    Ok(HostValue::Void)
}

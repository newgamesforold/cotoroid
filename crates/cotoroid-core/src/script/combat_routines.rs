// SPDX-License-Identifier: GPL-3.0-or-later

//! The combat routines (ADR-0022, `specs/combat.md` section 8), bound by
//! name and signature with the core's other world routines (registered
//! from `routines.rs`).
//!
//! The "last ..." accessors read what combat recorded on the creature
//! (`crate::combat::Combatant`); those without an object argument read
//! `OBJECT_SELF`, the creature whose hook is running (KotOR.js
//! `combatData`, reone `Creature`). Constants (`ATTACK_RESULT_*`,
//! `ACTION_ATTACKOBJECT`, `DURATION_TYPE_*`) are read from the profile's
//! registry by name. `ApplyEffectToObject` hands the effect to the effect
//! system of ADR-0026 (`crate::effects`). Nothing here names a module, tag or resref of the
//! game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, EngineType, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::combat::{AttackResultKind, Combatant};
use crate::faction::{Hostility, hostility};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Effect as Eff, Float as F, Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every combat
/// routine (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("ActionAttack", Void, &[O, I], action_attack),
    ("GetAttackTarget", O, &[O], get_attack_target),
    (
        "GetAttemptedAttackTarget",
        O,
        &[],
        get_attempted_attack_target,
    ),
    ("GetIsInCombat", I, &[O], get_is_in_combat),
    ("GetLastAttacker", O, &[O], get_last_attacker),
    ("GetLastDamager", O, &[], get_last_damager),
    ("GetLastHostileActor", O, &[O], get_last_hostile_actor),
    ("GetLastHostileTarget", O, &[O], get_last_hostile_target),
    ("GetLastAttackResult", I, &[O], get_last_attack_result),
    ("GetLastAttackAction", I, &[O], get_last_attack_action),
    ("GetLastCombatFeatUsed", I, &[O], get_last_combat_feat_used),
    ("GetLastForcePowerUsed", I, &[O], get_last_force_power_used),
    ("GetTotalDamageDealt", I, &[], get_total_damage_dealt),
    ("GetDamageDealtByType", I, &[I], get_damage_dealt_by_type),
    ("GetLastKiller", O, &[], get_last_killer),
    (
        "ApplyEffectToObject",
        Void,
        &[I, Eff, O, F],
        apply_effect_to_object,
    ),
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

fn live_entity(w: &World, id: ObjectId) -> Option<EntityId> {
    match objects::decode(id) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn caller(w: &World, c: &ActionCall<'_>) -> Option<ScriptObject> {
    objects::decode(c.context.caller).filter(|o| w.object_exists(*o))
}

fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match caller(w, c) {
        Some(ScriptObject::Entity(e)) => Some(e),
        _ => None,
    }
}

fn object_of(w: &World, e: Option<EntityId>) -> HostValue {
    let live = e.filter(|e| w.contains(*e));
    HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn record<T>(w: &World, e: Option<EntityId>, f: impl Fn(&Combatant) -> Option<T>) -> Option<T> {
    w.combatant(e?).and_then(f)
}

/// Who struck `e`, for the innermost run when it is `e`'s own `OnAttacked`
/// or `OnDamaged` (or was started by it); `None` in every other run, which
/// reads the record. Two attackers on one tick queue two runs, and the record
/// holds only the second by then (ADR-0022 amendment 34).
fn assault_source(w: &World, e: Option<EntityId>) -> Option<EntityId> {
    let a = w.script.as_deref()?.current_data().assault?;
    (Some(a.victim) == e).then_some(a.source)
}

/// `ActionAttack(oAttackee, bPassive)`: queues an attack on `OBJECT_SELF`
/// (`bPassive` is stored and counted, not used).
fn action_attack(w: &mut World, c: ActionCall<'_>) -> R {
    let target = live_entity(w, arg_object(&c, 0));
    let owner = caller(w, &c);
    w.queue_script_attack(owner, target, arg_int(&c, 1) != 0);
    Ok(HostValue::Void)
}

/// `GetAttackTarget(oCreature)`: in combat, the target of its own attack
/// action, else the target of its last attack; not in combat, or before it
/// has attacked anyone, `OBJECT_INVALID`. For a member of the party, being
/// attacked is not attacking (ADR-0022 amendment 7): the content's party AI
/// reads a valid answer as "already engaged" and then does not answer an
/// attack on it. That last target counts only while it is alive and in the
/// member's sight (ADR-0022 amendment 10): a target that died or was lost
/// from view long ago no longer keeps the member "engaged" while others
/// hit it. The same holds for a creature on the player's side that is not
/// in the party: one the leader is not hostile to answers a hit like a
/// companion, because the content gives such a creature (a would-be
/// companion in a staged fight) the companion's AI, which reads a valid
/// answer as "already engaged" and then never fights back (ADR-0022
/// amendment 25). Any other creature that is in combat and has no target
/// of its own (one the leader is hostile to, the leader) still answers with
/// its last attacker (KotOR.js), as before.
fn get_attack_target(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0)).filter(|e| w.in_combat(*e));
    let member = e.is_some_and(|e| {
        let leader = w.control().leader();
        leader != Some(e)
            && (w.control().in_party(e)
                || leader.is_some_and(|l| hostility(w, l, e) != Hostility::Hostile))
    });
    let target = e.and_then(|e| {
        w.attempted_attack_target(e).or_else(|| {
            if member {
                record(w, Some(e), |c| c.last_target)
                    .filter(|t| w.contains(*t) && !w.is_dead(*t) && w.object_seen(e, *t))
            } else {
                record(w, Some(e), |c| c.last_attacker)
            }
        })
    });
    Ok(object_of(w, target))
}

/// `GetAttemptedAttackTarget()`: the target of `OBJECT_SELF`'s attack
/// action.
fn get_attempted_attack_target(w: &mut World, c: ActionCall<'_>) -> R {
    let target = caller_entity(w, &c).and_then(|e| w.attempted_attack_target(e));
    Ok(object_of(w, target))
}

/// `GetIsInCombat(oCreature, bOnlyCountReal)`: KotOR II's second argument
/// leaves out the fake state of `SetFakeCombatState`.
fn get_is_in_combat(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    let only_real = matches!(c.args.get(1), Some(HostValue::Int(v)) if *v != 0);
    let fights = e.is_some_and(|e| w.in_combat(e) || (!only_real && w.in_fake_combat(e)));
    Ok(HostValue::Int(i32::from(fights)))
}

fn get_last_attacker(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    let by = assault_source(w, e).or_else(|| record(w, e, |c| c.last_attacker));
    Ok(object_of(w, by))
}

fn get_last_damager(w: &mut World, c: ActionCall<'_>) -> R {
    // (ADR-0022 amendment 36) The record, also in a damaged run: a second
    // blow delivered before the run is already in it.
    let e = caller_entity(w, &c);
    let by = record(w, e, |c| c.last_damager);
    Ok(object_of(w, by))
}

/// `GetLastHostileActor(oVictim)`: its last attacker or damager, unless that
/// creature is dead or gone: `nwscript.nss` says the value "will never be a
/// dead/destroyed creature", and unless the fight is over between
/// two that are at peace: an actor that neither holds the other hostile
/// (after a surrender, a faction change, a duel's end; or a neutral's stray
/// hit) is answered only while the victim is still in combat
/// (provisional). Without that, an attacker that survives and makes peace
/// stays "hostile" for good, and content that asks whether the player is in
/// a fight (`k_pkas_mandenc2`) never fires. The record is kept as it was (it
/// is saved state); only the read is filtered, so the answer becomes valid
/// again when somebody else hits the victim or the two turn hostile again.
fn get_last_hostile_actor(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    // ADR-0047 amendment 2: a player's talk works during a fight.
    if e.is_some_and(|e| w.is_player_talk_speaker(e)) {
        return Ok(object_of(w, None));
    }
    let by = assault_source(w, e).or_else(|| record(w, e, |c| c.last_hostile_actor));
    let actor = by.filter(|a| {
        w.contains(*a)
            && !w.is_dead(*a)
            && e.is_some_and(|v| {
                w.in_combat(v)
                    || hostility(w, *a, v) == Hostility::Hostile
                    || hostility(w, v, *a) == Hostility::Hostile
            })
    });
    Ok(object_of(w, actor))
}

/// `GetLastHostileTarget(oAttacker)`: whom it attacked last.
fn get_last_hostile_target(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    Ok(object_of(w, record(w, e, |c| c.last_target)))
}

/// `GetLastAttackResult(oAttacker)`: `ATTACK_RESULT_*` of its last attack;
/// `ATTACK_RESULT_INVALID` before one.
fn get_last_attack_result(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    let v = match record(w, e, |c| c.last_result) {
        None => w.script_constant("ATTACK_RESULT_INVALID", 0),
        Some(AttackResultKind::Hit) => w.script_constant("ATTACK_RESULT_HIT_SUCCESSFUL", 1),
        Some(AttackResultKind::Critical) => w.script_constant("ATTACK_RESULT_CRITICAL_HIT", 2),
        Some(AttackResultKind::Automatic) => w.script_constant("ATTACK_RESULT_AUTOMATIC_HIT", 3),
        Some(AttackResultKind::Miss) => w.script_constant("ATTACK_RESULT_MISS", 4),
        Some(AttackResultKind::Parried) => w.script_constant("ATTACK_RESULT_PARRIED", 8),
        Some(AttackResultKind::Deflected) => w.script_constant("ATTACK_RESULT_DEFLECTED", 9),
    };
    Ok(HostValue::Int(v))
}

/// `GetLastAttackAction(oAttacker)`: `ACTION_CASTSPELL` when its latest
/// attack action was a cast (a Force power, or an item's power such as a
/// grenade), `ACTION_ATTACKOBJECT` after a physical attack, else -1
/// (KotOR.js `CombatRound.endCombatRound`; here the action counts when the
/// cast starts or the attack resolves, provisional).
fn get_last_attack_action(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    let cast = e.is_some_and(|e| w.caster_record(e).is_some_and(|r| r.last_action_cast));
    let attacked = record(w, e, |c| c.last_result).is_some();
    Ok(HostValue::Int(if cast {
        w.script_constant("ACTION_CASTSPELL", 4)
    } else if attacked {
        w.script_constant("ACTION_ATTACKOBJECT", 3)
    } else {
        -1
    }))
}

/// `GetLastCombatFeatUsed(oAttacker)`: the feat of its last attack started
/// by `ActionUseTalentOnObject`; -1 before one
/// (KotOR.js returns -1 without one).
fn get_last_combat_feat_used(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    Ok(HostValue::Int(
        e.and_then(|e| w.last_combat_feat(e)).unwrap_or(-1),
    ))
}

/// `GetLastForcePowerUsed(oAttacker)`: the power of its last cast that
/// started (ADR-0028); -1 before one (KotOR.js).
fn get_last_force_power_used(w: &mut World, c: ActionCall<'_>) -> R {
    let e = live_entity(w, arg_object(&c, 0));
    Ok(HostValue::Int(
        e.and_then(|e| w.caster_record(e).and_then(|r| r.last_power))
            .unwrap_or(-1),
    ))
}

/// `GetTotalDamageDealt()`: the damage of `OBJECT_SELF`'s last damage.
fn get_total_damage_dealt(w: &mut World, c: ActionCall<'_>) -> R {
    let e = caller_entity(w, &c);
    Ok(HostValue::Int(
        record(w, e, |c| Some(c.total_damage)).unwrap_or(0),
    ))
}

/// `GetDamageDealtByType(nDamageType)`: the part of that damage whose
/// type bits include `nDamageType`; 0 when none (KotOR.js returns 0).
fn get_damage_dealt_by_type(w: &mut World, c: ActionCall<'_>) -> R {
    let ty = arg_int(&c, 0);
    let e = caller_entity(w, &c);
    let v = record(w, e, |c| {
        Some(
            c.damage_by_type
                .iter()
                .filter(|(t, _)| ty != 0 && **t & ty == ty)
                .fold(0i32, |s, (_, v)| s.saturating_add(*v)),
        )
    })
    .unwrap_or(0);
    Ok(HostValue::Int(v))
}

fn get_last_killer(w: &mut World, c: ActionCall<'_>) -> R {
    let e = caller_entity(w, &c);
    Ok(object_of(w, record(w, e, |c| c.killer)))
}

/// `ApplyEffectToObject(nDurationType, eEffect, oTarget, fDuration)`: the
/// effect system of ADR-0026 (`crate::effects`) applies the record to the
/// target, from `OBJECT_SELF`.
fn apply_effect_to_object(w: &mut World, c: ActionCall<'_>) -> R {
    let record = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Effect, h)) => Some(*h),
        _ => None,
    };
    let seconds = match c.args.get(3) {
        Some(HostValue::Float(f)) => *f,
        _ => 0.0,
    };
    let target = live_entity(w, arg_object(&c, 2));
    let source = caller_entity(w, &c);
    // A visual effect on an object is shown (v27): one presentation event per
    // `EffectVisualEffect` leaf. A temporary or permanent one on a creature,
    // a placeable or a door is also kept: the effect system shows it right after its
    // `EffectApplied`, naming the effect; the others are shown here, first.
    if let (Some(h), Some(t)) = (record, target) {
        let mut walk = super::object_routines::EffectWalk::default();
        super::object_routines::walk_effect(w, h, 0, &mut walk);
        let duration_type = arg_int(&c, 0);
        let permanent = duration_type == w.script_constant("DURATION_TYPE_PERMANENT", 2);
        let temporary = duration_type == w.script_constant("DURATION_TYPE_TEMPORARY", 1);
        let ticks = if temporary {
            super::scheduler::delay_ticks(seconds)
        } else {
            0
        };
        if !w.keeps_visual_for(t, duration_type) {
            for effect in walk.visual {
                let cause = w.visual_cause(source);
                w.visual_effect_on(effect, t, permanent, ticks, None, cause);
            }
        }
        // A lasting beam is a kept effect too (C4): the effect system shows it,
        // naming the effect, so that `RemoveEffect` ends it.
        let kept_beams = w.keeps_visual_for(t, duration_type);
        for (effect, effector, body_part, miss) in walk.beams {
            match live_entity(w, effector) {
                Some(_) if kept_beams => {}
                Some(s) => {
                    let cause = w.visual_cause(source);
                    w.beam_on(effect, s, t, body_part, miss, permanent, ticks, None, cause);
                }
                None => w.presentation.stats.bump("beam_no_effector"),
            }
        }
    }
    w.apply_effect_record(arg_int(&c, 0), record, target, seconds, source);
    Ok(HostValue::Void)
}

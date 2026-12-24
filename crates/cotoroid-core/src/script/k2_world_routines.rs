// SPDX-License-Identifier: GPL-3.0-or-later

//! Routines of KotOR II that change the world's rules or its objects
//! All nine are declared by
//! KotOR II's `nwscript.nss` only, so they are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)).
//!
//! * `AdjustCreatureAttributes` 833: a creature's base ability score moves
//!   for good, as a level-up ability point moves it (the stored maximum hit
//!   and Force points follow the new modifiers).
//! * `SetForfeitConditions` 826, `GetLastForfeitViolation` 827: the duel
//!   conditions of [`super::duel`].
//! * `SpawnMine` 788, `GetOwnerDemolitionsSkill` 793, `DetonateMine` 857:
//!   mines placed by a script ([`World::spawn_mine`]).
//! * `RemoveEffectByID` 867, `RemoveEffectByExactMatch` 868.
//! * `SetDisableTransit` 860: [`super::duel::AreaRules::transit_disabled`].
//!
//! What the routines' comments leave open is marked `PROVISIONAL
//! `. Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
};
use cotoroid_protocol::{EffectDuration, EffectEnd, EntityId, ScriptObject};

use super::objects;
use crate::effects::kind;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Effect as Eff, Int as I, Location as L, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "AdjustCreatureAttributes",
        Void,
        &[O, I, I],
        adjust_creature_attributes,
    ),
    ("SetForfeitConditions", Void, &[I], set_forfeit_conditions),
    (
        "GetLastForfeitViolation",
        I,
        &[],
        get_last_forfeit_violation,
    ),
    ("SpawnMine", Void, &[I, L, I, I, O], spawn_mine),
    (
        "GetOwnerDemolitionsSkill",
        I,
        &[O],
        get_owner_demolitions_skill,
    ),
    ("DetonateMine", Void, &[O], detonate_mine),
    ("RemoveEffectByID", Void, &[O, I], remove_effect_by_id),
    (
        "RemoveEffectByExactMatch",
        Void,
        &[O, Eff],
        remove_effect_by_exact_match,
    ),
    ("SetDisableTransit", Void, &[I], set_disable_transit),
];

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn raw_object(c: &ActionCall<'_>, i: usize) -> ObjectId {
    match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    }
}

fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(raw_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    entity(w, c, i).filter(|e| w.sheet(*e).is_some())
}

fn arg_effect(c: &ActionCall<'_>, i: usize) -> EngineHandle {
    match c.args.get(i) {
        Some(HostValue::Engine(EngineType::Effect, h)) => *h,
        _ => EngineHandle::EMPTY,
    }
}

// ---- abilities ----------------------------------------------------------------

/// `AdjustCreatureAttributes(oObject, nAttribute, nAmount)`: the base score
/// moves by `nAmount` ("negative values will work") and is kept as a byte: it
/// wraps, there is no floor. Any creature with a sheet takes it, a party member or
/// not. The stored maximum hit and Force points follow the new modifiers for
/// every level held, as a level-up ability point does
/// ([`World::follow_base_abilities`]). The current hit points move by the
/// same amount; the current Force points fall with their maximum but do not
/// rise with it. An unknown ability or a creature without
/// a sheet changes nothing (counted).
fn adjust_creature_attributes(w: &mut World, c: ActionCall<'_>) -> R {
    let (ability, amount) = (int(&c, 1), int(&c, 2));
    let target = creature(w, &c, 0);
    let (Some(e), Ok(index)) = (target, usize::try_from(ability)) else {
        w.presentation.stats.bump("adjust_attribute_refused");
        return Ok(HostValue::Void);
    };
    let Some(sheet) = w.sheet_mut(e) else {
        return Ok(HostValue::Void);
    };
    let old = sheet.abilities;
    let mut scores = old.to_array();
    let Some(slot) = scores.get_mut(index) else {
        w.presentation.stats.bump("adjust_attribute_refused");
        return Ok(HostValue::Void);
    };
    *slot = super::plain_routines::byte(slot.wrapping_add(amount));
    sheet.abilities = crate::creature::AbilityScores::from_array(scores);
    let force = sheet.force_points;
    w.follow_base_abilities(e, &old);
    if let Some(sheet) = w.sheet_mut(e) {
        sheet.force_points = sheet.force_points.min(force);
    }
    Ok(HostValue::Void)
}

// ---- duel rules and transit ------------------------------------------------------

/// `SetForfeitConditions(nForfeitFlags)`: see [`super::duel`]; 0 clears.
fn set_forfeit_conditions(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_forfeit_conditions(int(&c, 0));
    Ok(HostValue::Void)
}

/// `GetLastForfeitViolation()`: the flag last broken, 0 for none.
fn get_last_forfeit_violation(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(w.last_forfeit_violation()))
}

/// `SetDisableTransit(nFlag)`: TRUE refuses the map's return button until
/// FALSE. Doors, transition triggers and `StartNewModule` work as ever.
/// The area's own setting is where it starts.
fn set_disable_transit(w: &mut World, c: ActionCall<'_>) -> R {
    w.set_transit_disabled(int(&c, 0) != 0);
    Ok(HostValue::Void)
}

// ---- mines ---------------------------------------------------------------------

/// `SpawnMine(nMineType, lPoint, nDetectDCBase, nDisarmDCBase, oCreator)`:
/// see [`World::spawn_mine`]. A type with no row of `traps.2da`, or a place
/// that is no location, places nothing (counted).
fn spawn_mine(w: &mut World, c: ActionCall<'_>) -> R {
    let at = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Location, h)) => w
            .script
            .as_ref()
            .and_then(|s| s.locations.get(h.0))
            .map(|l| l.position()),
        _ => None,
    };
    let creator = entity(w, &c, 4);
    let made = at.and_then(|at| w.spawn_mine(creator, int(&c, 0), at, int(&c, 2), int(&c, 3)));
    if made.is_none() {
        w.traps.count("spawn_refused");
    }
    Ok(HostValue::Void)
}

/// `GetOwnerDemolitionsSkill(oObject)`: the Demolitions skill the creature
/// that placed the mine had when it did; 0 for a mine
/// without a creature, or an object that is no mine.
fn get_owner_demolitions_skill(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = entity(w, &c, 0)
        .and_then(|e| w.trap_info(e))
        .map_or(0, |t| t.owner_demolitions);
    Ok(HostValue::Int(skill))
}

/// `DetonateMine(oMine)`: see [`World::detonate_mine`].
fn detonate_mine(w: &mut World, c: ActionCall<'_>) -> R {
    let done = entity(w, &c, 0).is_some_and(|e| w.detonate_mine(e));
    if !done {
        w.traps.count("detonate_refused");
    }
    Ok(HostValue::Void)
}

// ---- effects -------------------------------------------------------------------

/// `RemoveEffectByID(oCreature, nEffectID)`: every effect of the creature
/// whose first number is `nEffectID` is removed, whatever its type.
/// A visual effect's first number is its row, so content
/// takes off `EffectVisualEffect(n)` with the same `n`. An effect without
/// numbers never matches. An effect a worn item gives stays.
fn remove_effect_by_id(w: &mut World, c: ActionCall<'_>) -> R {
    let id = int(&c, 1);
    let Some(who) = creature(w, &c, 0) else {
        w.effects.stats.remove_unmatched += 1;
        return Ok(HostValue::Void);
    };
    let ids: Vec<u64> = w
        .effects
        .of(who)
        .iter()
        .filter(|e| e.duration != EffectDuration::Instant)
        .filter(|e| e.kind.values().first() == Some(&id))
        .map(|e| e.id)
        .collect();
    if ids.is_empty() {
        w.effects.stats.remove_unmatched += 1;
    }
    for effect in ids {
        remove_unless_worn(w, who, effect);
    }
    Ok(HostValue::Void)
}

fn remove_unless_worn(w: &mut World, who: EntityId, effect: u64) {
    if w.worn_item_effects(who).contains(&effect) {
        w.count_worn_kept(1);
    } else {
        w.remove_effect_group(who, effect, EffectEnd::Removed);
    }
}

/// `RemoveEffectByExactMatch(oCreature, eEffect)`: removes one effect of
/// the creature of the same type as `eEffect` whose first two numbers equal
/// its first two (a missing number counts as 0); the first such effect in
/// the creature's list, whoever made it.
fn remove_effect_by_exact_match(w: &mut World, c: ActionCall<'_>) -> R {
    let handle = arg_effect(&c, 1);
    let Some(who) = creature(w, &c, 0) else {
        w.effects.stats.remove_unmatched += 1;
        return Ok(HostValue::Void);
    };
    let wanted: Option<kind::EffectKind> = match w.applied_effect(handle) {
        Some((_, e)) => Some(e.kind),
        None if handle != EngineHandle::EMPTY => kind::parse(w, handle)
            .leaves
            .into_iter()
            .next()
            .map(|l| l.kind),
        None => None,
    };
    let key = |k: &kind::EffectKind| {
        let v = k.values();
        (
            k.tag(),
            v.first().copied().unwrap_or(0),
            v.get(1).copied().unwrap_or(0),
        )
    };
    let found = wanted.as_ref().map(key).and_then(|want| {
        w.effects
            .of(who)
            .iter()
            .filter(|e| e.duration != EffectDuration::Instant)
            .find(|e| key(&e.kind) == want)
            .map(|e| e.id)
    });
    match found {
        Some(effect) => remove_unless_worn(w, who, effect),
        None => w.effects.stats.remove_unmatched += 1,
    }
    Ok(HostValue::Void)
}

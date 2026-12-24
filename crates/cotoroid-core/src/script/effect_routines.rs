// SPDX-License-Identifier: GPL-3.0-or-later

//! The effect, derived-value, feat, skill, saving-throw and experience
//! routines (ADR-0026, `specs/effects.md` section 6), bound by name and
//! signature with the core's other world routines (registered from
//! `routines.rs`). `ApplyEffectToObject` stays in `combat_routines.rs` and
//! calls [`World::apply_effect_record`].
//!
//! Every handler reads its object argument (the effect list ones also take a
//! placeable or a door); an object that is not a living entity with a sheet gets the routine's "not a creature" answer (0,
//! `OBJECT_INVALID`, an invalid effect, `-1` for `GetSkillRank`). Constants
//! (`EFFECT_TYPE_*`, `DURATION_TYPE_*`, `SUBTYPE_*`) are read from the
//! profile's registry by name. Nothing here names a module, tag or resref of
//! the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::actions::StructStore as _;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
};
use cotoroid_protocol::{EffectDuration, EntityId, SaveKind, SaveResult, ScriptObject};

use super::objects;
use crate::effects::kind;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Effect as Eff, Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the routines (K1
/// `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetFirstEffect", Eff, &[O], get_first_effect),
    ("GetNextEffect", Eff, &[O], get_next_effect),
    ("RemoveEffect", Void, &[O, Eff], remove_effect),
    ("ClearAllEffects", Void, &[], clear_all_effects),
    ("GetEffectType", I, &[Eff], get_effect_type),
    ("GetEffectCreator", O, &[Eff], get_effect_creator),
    ("GetEffectSpellId", I, &[Eff], get_effect_spell_id),
    ("GetEffectDurationType", I, &[Eff], get_effect_duration_type),
    ("GetEffectSubType", I, &[Eff], get_effect_sub_type),
    ("GetHasSpellEffect", I, &[I, O], get_has_spell_effect),
    ("GetHasFeat", I, &[I, O], get_has_feat),
    ("GetSkillRank", I, &[I, O], get_skill_rank),
    ("GetHasSkill", I, &[I, O], get_has_skill),
    ("GetAbilityModifier", I, &[I, O], get_ability_modifier),
    ("GetAC", I, &[O, I], get_ac),
    (
        "GetFortitudeSavingThrow",
        I,
        &[O],
        get_fortitude_saving_throw,
    ),
    ("GetReflexSavingThrow", I, &[O], get_reflex_saving_throw),
    ("GetWillSavingThrow", I, &[O], get_will_saving_throw),
    ("FortitudeSave", I, &[O, I, I, O], fortitude_save),
    ("ReflexSave", I, &[O, I, I, O], reflex_save),
    ("WillSave", I, &[O, I, I, O], will_save),
    (
        "GetReflexAdjustedDamage",
        I,
        &[I, O, I, I, O],
        get_reflex_adjusted_damage,
    ),
    ("GiveXPToCreature", Void, &[O, I], give_xp_to_creature),
    ("SetXP", Void, &[O, I], set_xp),
    ("GetXP", I, &[O], get_xp),
];

// ---- helpers --------------------------------------------------------------------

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

fn arg_effect(c: &ActionCall<'_>, i: usize) -> EngineHandle {
    match c.args.get(i) {
        Some(HostValue::Engine(EngineType::Effect, h)) => *h,
        _ => EngineHandle::EMPTY,
    }
}

/// The entity behind object argument `i` when it has a sheet.
fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) && w.sheet(e).is_some() => Some(e),
        _ => None,
    }
}

/// The entity behind object argument `i` when it can hold effects: a
/// creature, a placeable or a door (ADR-0026 amendment 59).
fn effect_holder(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) && w.holds_effects(e) => Some(e),
        _ => None,
    }
}

fn caller_creature(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn int(v: i32) -> R {
    Ok(HostValue::Int(v))
}

fn effect(h: EngineHandle) -> R {
    Ok(HostValue::Engine(EngineType::Effect, h))
}

fn object(w: &World, e: Option<EntityId>) -> R {
    let live = e.filter(|e| w.contains(*e));
    Ok(HostValue::Object(live.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    })))
}

// ---- the effect list ------------------------------------------------------------

/// `GetFirstEffect(oCreature)`: the first effect on the creature, placeable
/// or door (an invalid effect when it has none or can hold none).
fn get_first_effect(w: &mut World, c: ActionCall<'_>) -> R {
    match effect_holder(w, &c, 0) {
        Some(e) => effect(w.step_effect_cursor(e, true)),
        None => effect(EngineHandle::EMPTY),
    }
}

/// `GetNextEffect(oCreature)`: the effect after the one last returned for
/// this creature.
fn get_next_effect(w: &mut World, c: ActionCall<'_>) -> R {
    match effect_holder(w, &c, 0) {
        Some(e) => effect(w.step_effect_cursor(e, false)),
        None => effect(EngineHandle::EMPTY),
    }
}

/// `RemoveEffect(oCreature, eEffect)`: the effect (with its link group), or
/// every effect on the creature applied from that handle.
fn remove_effect(w: &mut World, c: ActionCall<'_>) -> R {
    let h = arg_effect(&c, 1);
    if let Some(e) = effect_holder(w, &c, 0)
        && h != EngineHandle::EMPTY
    {
        w.remove_effect_by_handle(e, h);
    } else {
        w.effects.stats.remove_unmatched += 1;
    }
    Ok(HostValue::Void)
}

/// `ClearAllEffects()`: every effect on `OBJECT_SELF`.
fn clear_all_effects(w: &mut World, c: ActionCall<'_>) -> R {
    if let Some(e) = caller_creature(w, &c) {
        w.clear_effects(e);
    }
    Ok(HostValue::Void)
}

/// `GetEffectType(eEffect)`: `EFFECT_TYPE_*` by name.
fn get_effect_type(w: &mut World, c: ActionCall<'_>) -> R {
    let h = arg_effect(&c, 0);
    let name = match w.applied_effect(h) {
        Some((_, e)) => e.kind.type_constant(),
        None => kind::record_type_constant(w, h),
    };
    let fallback = if name == "EFFECT_TYPE_INVALIDEFFECT" {
        0
    } else {
        -1
    };
    int(w.script_constant(name, fallback))
}

/// `GetEffectCreator(eEffect)`: who applied it; `OBJECT_INVALID` for an
/// effect not on a creature (a constructed effect has no creator here).
fn get_effect_creator(w: &mut World, c: ActionCall<'_>) -> R {
    let creator = w
        .applied_effect(arg_effect(&c, 0))
        .and_then(|(_, e)| e.creator);
    object(w, creator)
}

/// `GetEffectSpellId(eSpellEffect)`: its spell id, `-1` without one.
fn get_effect_spell_id(w: &mut World, c: ActionCall<'_>) -> R {
    int(w
        .applied_effect(arg_effect(&c, 0))
        .map_or(-1, |(_, e)| e.spell_id))
}

/// `GetEffectDurationType(eEffect)`: `DURATION_TYPE_*` of an applied
/// effect, `-1` otherwise.
fn get_effect_duration_type(w: &mut World, c: ActionCall<'_>) -> R {
    let duration = w.applied_effect(arg_effect(&c, 0)).map(|(_, e)| e.duration);
    int(match duration {
        Some(EffectDuration::Temporary) => w.script_constant("DURATION_TYPE_TEMPORARY", 1),
        Some(EffectDuration::Permanent) => w.script_constant("DURATION_TYPE_PERMANENT", 2),
        Some(EffectDuration::Instant) => w.script_constant("DURATION_TYPE_INSTANT", 0),
        None => -1,
    })
}

/// `GetEffectSubType(eEffect)`: `SUBTYPE_*` (an effect without a wrapper is
/// magical, the interface's default).
fn get_effect_sub_type(w: &mut World, c: ActionCall<'_>) -> R {
    let h = arg_effect(&c, 0);
    if let Some((_, e)) = w.applied_effect(h) {
        return int(e.sub_type);
    }
    let wrapped = w
        .env
        .structs
        .get(EngineType::Effect, h)
        .map(|r| r.constructor.clone());
    int(match wrapped.as_deref() {
        None => 0,
        Some("SupernaturalEffect") => w.script_constant("SUBTYPE_SUPERNATURAL", 16),
        Some("ExtraordinaryEffect") => w.script_constant("SUBTYPE_EXTRAORDINARY", 24),
        Some(_) => w.script_constant("SUBTYPE_MAGICAL", 8),
    })
}

/// `GetHasSpellEffect(nSpell, oObject)`: an effect of that spell id is on
/// the object (a negative id never matches).
fn get_has_spell_effect(w: &mut World, c: ActionCall<'_>) -> R {
    let spell = arg_int(&c, 0);
    let has = spell >= 0
        && creature(w, &c, 1).is_some_and(|e| w.effects_of(e).iter().any(|x| x.spell_id == spell));
    int(i32::from(has))
}

// ---- feats and skills -----------------------------------------------------------

/// `GetHasFeat(nFeat, oCreature)`: the feat is on the sheet.
fn get_has_feat(w: &mut World, c: ActionCall<'_>) -> R {
    let feat = arg_int(&c, 0);
    let has = creature(w, &c, 1).is_some_and(|e| w.has_feat(e, feat));
    int(i32::from(has))
}

/// `GetSkillRank(nSkill, oTarget)`: the derived skill value (ranks, key
/// ability modifier, skill effects); `-1` for a skill outside the
/// table or an object that is not a creature.
fn get_skill_rank(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = arg_int(&c, 0);
    let who = creature(w, &c, 1);
    let value = who.and_then(|e| w.derived(e)).and_then(|d| {
        usize::try_from(skill)
            .ok()
            .and_then(|i| d.values.skills.get(i).copied())
    });
    // A skill that needs training reads 0 without it.
    let untrained = who.is_some_and(|e| w.skill_untrained_blocked(e, skill));
    int(value.map_or(-1, |v| if untrained { 0 } else { v }))
}

/// `GetHasSkill(nSkill, oCreature)`: "has nSkill, and nSkill is useable"
/// (nwscript.nss): at least one rank, or a skill of the table that needs no
/// training, or KotOR II's Stealth through Force Camouflage or the Personal
/// Cloaking Shield. Ranks from items or effects do not count
/// (ADR-0026 amendments 36 and 45).
fn get_has_skill(w: &mut World, c: ActionCall<'_>) -> R {
    let skill = arg_int(&c, 0);
    let has = creature(w, &c, 1).is_some_and(|e| w.can_use_skill(e, skill));
    int(i32::from(has))
}

// ---- derived values -------------------------------------------------------------

/// `GetAbilityModifier(nAbility, oCreature)`: the effective modifier; 0 for
/// an unknown ability or a non-creature.
fn get_ability_modifier(w: &mut World, c: ActionCall<'_>) -> R {
    let ability = arg_int(&c, 0);
    let m = creature(w, &c, 1).and_then(|e| w.derived(e)).map(|d| {
        let m = d.values.modifiers;
        match ability {
            0 => m.str,
            1 => m.dex,
            2 => m.con,
            3 => m.int,
            4 => m.wis,
            5 => m.cha,
            _ => 0,
        }
    });
    int(m.unwrap_or(0))
}

/// `GetAC(oObject, nForFutureUse)`: the derived defence.
fn get_ac(w: &mut World, c: ActionCall<'_>) -> R {
    int(creature(w, &c, 0)
        .and_then(|e| w.derived(e))
        .map_or(0, |d| d.values.defence.total()))
}

fn save_total(w: &World, c: &ActionCall<'_>, save: SaveKind) -> R {
    int(creature(w, c, 0)
        .and_then(|e| w.derived(e))
        .map_or(0, |d| match save {
            SaveKind::Fortitude => d.values.fortitude.total(),
            SaveKind::Reflex => d.values.reflex.total(),
            SaveKind::Will => d.values.will.total(),
        }))
}

fn get_fortitude_saving_throw(w: &mut World, c: ActionCall<'_>) -> R {
    save_total(w, &c, SaveKind::Fortitude)
}

fn get_reflex_saving_throw(w: &mut World, c: ActionCall<'_>) -> R {
    save_total(w, &c, SaveKind::Reflex)
}

fn get_will_saving_throw(w: &mut World, c: ActionCall<'_>) -> R {
    save_total(w, &c, SaveKind::Will)
}

// ---- saving throws --------------------------------------------------------------

/// `*Save(oCreature, nDC, nSaveType, oSaveVersus)`: 0 failed, 1 succeeded,
/// 2 immune (a mind-affecting save of a creature immune to mind spells, a
/// disease save of one immune to disease: `World::saving_throw`). A non-creature fails without
/// a roll. `oSaveVersus` is not used.
fn roll_save(w: &mut World, c: &ActionCall<'_>, save: SaveKind) -> R {
    let (dc, save_type) = (arg_int(c, 1), arg_int(c, 2));
    let result = creature(w, c, 0).and_then(|e| w.saving_throw(e, save, dc, save_type));
    int(match result {
        Some(SaveResult::Succeeded) => 1,
        Some(SaveResult::Immune) => 2,
        Some(SaveResult::Failed) | None => 0,
    })
}

fn fortitude_save(w: &mut World, c: ActionCall<'_>) -> R {
    roll_save(w, &c, SaveKind::Fortitude)
}

fn reflex_save(w: &mut World, c: ActionCall<'_>) -> R {
    roll_save(w, &c, SaveKind::Reflex)
}

fn will_save(w: &mut World, c: ActionCall<'_>) -> R {
    roll_save(w, &c, SaveKind::Will)
}

/// `GetReflexAdjustedDamage(nDamage, oTarget, nDC, nSaveType, oSaveVersus)`:
/// a Reflex save halves the damage; a non-creature takes it whole.
fn get_reflex_adjusted_damage(w: &mut World, c: ActionCall<'_>) -> R {
    let (damage, dc, save_type) = (arg_int(&c, 0), arg_int(&c, 2), arg_int(&c, 3));
    match creature(w, &c, 1) {
        Some(e) => int(w.reflex_adjusted_damage(damage, e, dc, save_type)),
        None => int(damage),
    }
}

// ---- experience -----------------------------------------------------------------

fn give_xp_to_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let amount = arg_int(&c, 1);
    match creature(w, &c, 0) {
        Some(e) => {
            w.earn_experience(e, amount);
        }
        None => w.effects.stats.xp_no_creature += 1,
    }
    Ok(HostValue::Void)
}

fn set_xp(w: &mut World, c: ActionCall<'_>) -> R {
    let amount = arg_int(&c, 1);
    match creature(w, &c, 0) {
        Some(e) => {
            w.change_experience(e, amount, true);
        }
        None => w.effects.stats.xp_no_creature += 1,
    }
    Ok(HostValue::Void)
}

fn get_xp(w: &mut World, c: ActionCall<'_>) -> R {
    int(creature(w, &c, 0)
        .and_then(|e| w.sheet(e))
        .map_or(0, |s| s.progression.experience))
}

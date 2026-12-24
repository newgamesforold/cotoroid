// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine actions that read and write the creature sheet (ADR-0019
//! decision 3, `specs/creature.md` section 4).
//!
//! Every handler reads the sheet of its object argument. An object that has
//! no sheet (a door, a placeable, the module, a stale or invalid handle)
//! gets the routine's documented "not a creature" answer. `GetAbilityScore`
//! and `GetMaxHitPoints` read the derived view (ADR-0026 decision 3: base
//! values plus effects and equipment); the other routines return the stored
//! numbers (current hit points include temporary ones, ADR-0026).
//!
//! The interface constants the "not a creature" answers use
//! (`CLASS_TYPE_INVALID`, `RACIAL_TYPE_INVALID`, `GENDER_NONE`,
//! `INVALID_STANDARD_FACTION`) are read from the profile's registry by name;
//! the fallbacks are the values both profiles carry.
//!
//! Nothing here names a module, area, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::nss::ConstValue;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue};
use cotoroid_protocol::{EntityId, ScriptObject};

use super::objects;
use crate::alignment::{AlignmentBand, Shift, shifted};
use crate::creature::{CreatureSheet, MAX_GOOD_EVIL, SheetOrigin};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the sheet routines,
/// bound next to the routines of `routines.rs`.
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetLevelByClass", I, &[I, O], get_level_by_class),
    ("GetClassByPosition", I, &[I, O], get_class_by_position),
    ("GetLevelByPosition", I, &[I, O], get_level_by_position),
    ("GetHitDice", I, &[O], get_hit_dice),
    ("GetAbilityScore", I, &[O, I], get_ability_score),
    ("GetCurrentHitPoints", I, &[O], get_current_hit_points),
    ("GetMaxHitPoints", I, &[O], get_max_hit_points),
    ("GetCurrentForcePoints", I, &[O], get_current_force_points),
    ("GetMaxForcePoints", I, &[O], get_max_force_points),
    ("GetIsDead", I, &[O], get_is_dead),
    ("GetGender", I, &[O], get_gender),
    ("GetRacialType", I, &[O], get_racial_type),
    ("GetSubRace", I, &[O], get_sub_race),
    ("GetStandardFaction", I, &[O], get_standard_faction),
    (
        "ChangeToStandardFaction",
        Void,
        &[O, I],
        change_to_standard_faction,
    ),
    ("SetPlotFlag", Void, &[O, I], set_plot_flag),
    ("GetPlotFlag", I, &[O], get_plot_flag),
    ("SetMinOneHP", Void, &[O, I], set_min_one_hp),
    ("GetMinOneHP", I, &[O], get_min_one_hp),
    ("GetGoodEvilValue", I, &[O], get_good_evil_value),
    ("SetGoodEvilValue", Void, &[O, I], set_good_evil_value),
    ("AdjustAlignment", Void, &[O, I, I], adjust_alignment),
    ("GetAlignmentGoodEvil", I, &[O], get_alignment_good_evil),
];

// ---- helpers --------------------------------------------------------------------

fn int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

/// The live script object argument `i`, `None` for `OBJECT_INVALID` and
/// stale handles.
fn live(w: &World, c: &ActionCall<'_>, i: usize) -> Option<ScriptObject> {
    let id = match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => return None,
    };
    objects::decode(id).filter(|o| w.object_exists(*o))
}

/// The entity behind object argument `i` and its sheet.
fn sheet_of<'w>(
    w: &'w World,
    c: &ActionCall<'_>,
    i: usize,
) -> Option<(EntityId, &'w CreatureSheet)> {
    match live(w, c, i)? {
        ScriptObject::Entity(id) => Some((id, w.sheet(id)?)),
        _ => None,
    }
}

/// An integer constant of the profile's registry, or `fallback` (the
/// value both profiles carry) when scripts are off or the registry lacks it.
fn constant(w: &World, name: &str, fallback: i32) -> i32 {
    w.script
        .as_ref()
        .and_then(|s| match s.engine.registry().resolve_const(name) {
            Some(ConstValue::Int(v)) => Some(*v),
            _ => None,
        })
        .unwrap_or(fallback)
}

fn value(v: i32) -> R {
    Ok(HostValue::Int(v))
}

fn read(w: &World, c: &ActionCall<'_>, i: usize, f: impl Fn(&CreatureSheet) -> i32) -> R {
    value(sheet_of(w, c, i).map_or(0, |(_, s)| f(s)))
}

// ---- classes ---------------------------------------------------------------------

/// `GetLevelByClass(nClassType, oCreature)`: the levels held in the class,
/// 0 if none or if the object is not a creature.
fn get_level_by_class(w: &mut World, c: ActionCall<'_>) -> R {
    let class = int(&c, 0);
    read(w, &c, 1, |s| s.level_by_class(class))
}

/// `GetClassByPosition(nClassPosition, oCreature)`: the class at position 1,
/// 2 or 3; `CLASS_TYPE_INVALID` outside the class list or for a
/// non-creature.
fn get_class_by_position(w: &mut World, c: ActionCall<'_>) -> R {
    let position = int(&c, 0);
    let class = sheet_of(w, &c, 1).and_then(|(_, s)| s.class_at(position));
    value(class.unwrap_or_else(|| constant(w, "CLASS_TYPE_INVALID", 255)))
}

/// `GetLevelByPosition(nClassPosition, oCreature)`: the levels at the
/// position, 0 outside the class list or for a non-creature.
fn get_level_by_position(w: &mut World, c: ActionCall<'_>) -> R {
    let position = int(&c, 0);
    read(w, &c, 1, |s| s.level_at(position))
}

/// `GetHitDice(oCreature)`: the effective level, the sum of the class levels
/// and what a multiplier set adds, then at least 1;
/// 0 for a non-creature.
fn get_hit_dice(w: &mut World, c: ActionCall<'_>) -> R {
    read(w, &c, 0, |s| {
        let least = i32::from(s.active_balance().is_some());
        s.effective_level().max(least)
    })
}

// ---- abilities and points --------------------------------------------------------

/// `GetAbilityScore(oCreature, nAbilityType)`: the **effective** score of the
/// derived view (ADR-0026 decision 3): the base score and
/// the ability effects (`ABILITY_STRENGTH` 0 to `ABILITY_CHARISMA` 5); 0 for
/// an unknown ability or a non-creature.
fn get_ability_score(w: &mut World, c: ActionCall<'_>) -> R {
    let ability = int(&c, 1);
    if !(0..6).contains(&ability) {
        return value(0);
    }
    let score = sheet_of(w, &c, 0)
        .and_then(|(id, _)| w.derived(id))
        .map_or(0, |d| {
            let a = d.values.abilities;
            [a.str, a.dex, a.con, a.int, a.wis, a.cha]
                .get(usize::try_from(ability).unwrap_or(0))
                .copied()
                .unwrap_or(0)
        });
    value(score)
}

fn get_current_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    read(w, &c, 0, |s| s.hit_points)
}

/// `GetMaxHitPoints(oObject)`: the derived maximum (ADR-0026: the sheet's,
/// changed by the Constitution effects).
fn get_max_hit_points(w: &mut World, c: ActionCall<'_>) -> R {
    value(
        sheet_of(w, &c, 0)
            .and_then(|(id, _)| w.derived(id))
            .map_or(0, |d| d.max_hit_points),
    )
}

fn get_current_force_points(w: &mut World, c: ActionCall<'_>) -> R {
    read(w, &c, 0, |s| s.force_points)
}

fn get_max_force_points(w: &mut World, c: ActionCall<'_>) -> R {
    value(
        sheet_of(w, &c, 0)
            .and_then(|(id, _)| w.derived(id))
            .map_or(0, |d| d.max_force_points),
    )
}

/// `GetIsDead(oCreature)`: a creature with hit-point data and none left; an
/// object that is not a creature counts as dead (KotOR.js).
fn get_is_dead(w: &mut World, c: ActionCall<'_>) -> R {
    value(i32::from(
        sheet_of(w, &c, 0).is_none_or(|(_, s)| s.is_dead()),
    ))
}

// ---- identity --------------------------------------------------------------------

/// `GetGender(oCreature)`; `GENDER_NONE` for a non-creature.
fn get_gender(w: &mut World, c: ActionCall<'_>) -> R {
    let none = constant(w, "GENDER_NONE", 4);
    value(sheet_of(w, &c, 0).map_or(none, |(_, s)| s.gender))
}

/// `GetRacialType(oCreature)`; `RACIAL_TYPE_INVALID` for a non-creature.
fn get_racial_type(w: &mut World, c: ActionCall<'_>) -> R {
    let invalid = constant(w, "RACIAL_TYPE_INVALID", 8);
    value(sheet_of(w, &c, 0).map_or(invalid, |(_, s)| s.race))
}

/// `GetSubRace(oCreature)`; 0 (`SUBRACE_NONE`) for a non-creature.
fn get_sub_race(w: &mut World, c: ActionCall<'_>) -> R {
    read(w, &c, 0, |s| s.subrace)
}

/// `GetStandardFaction(oObject)`: the creature's faction id;
/// `INVALID_STANDARD_FACTION` for a non-creature.
fn get_standard_faction(w: &mut World, c: ActionCall<'_>) -> R {
    let invalid = constant(w, "INVALID_STANDARD_FACTION", -1);
    value(sheet_of(w, &c, 0).map_or(invalid, |(_, s)| s.faction))
}

/// `ChangeToStandardFaction(oCreatureToChange, nStandardFaction)`: the
/// declaration says it works on an NPC only, so the player is left alone.
/// A negative faction (`INVALID_STANDARD_FACTION`) is ignored. A door or
/// placeable takes the faction as its `Faction` (ADR-0024 amendment 14,
/// provisional): content compares objects' factions with
/// `GetFactionEqual` after moving them; perception and hostility still
/// ignore an object's faction.
fn change_to_standard_faction(w: &mut World, c: ActionCall<'_>) -> R {
    let faction = int(&c, 1);
    if faction >= 0
        && let Some(ScriptObject::Entity(id)) = live(w, &c, 0)
        && w.set_object_faction(id, faction)
    {
        return Ok(HostValue::Void);
    }
    let target = sheet_of(w, &c, 0)
        .filter(|(_, s)| !matches!(s.origin, SheetOrigin::Player(_)))
        .map(|(id, _)| id);
    if let (Some(id), true) = (target, faction >= 0) {
        let before = w.hostile_seen_pairs();
        if let Some(s) = w.sheet_mut(id) {
            s.faction = faction;
        }
        w.forget_surrender_of(id);
        // Observers that already see a creature this makes hostile are told
        // again; the perception phase reports only changes of sight.
        w.renotice_new_hostiles(&before);
    }
    Ok(HostValue::Void)
}

// ---- flags -----------------------------------------------------------------------

/// Which flag of the sheet (or, for objects without one, of the script
/// object state) a routine reads or writes.
#[derive(Clone, Copy)]
enum Flag {
    Plot,
    MinOneHp,
}

fn get_flag(w: &World, c: &ActionCall<'_>, flag: Flag) -> R {
    let Some(object) = live(w, c, 0) else {
        return value(0);
    };
    if let Some(s) = entity_sheet(w, object) {
        return value(i32::from(match flag {
            Flag::Plot => s.plot,
            Flag::MinOneHp => s.min_one_hp,
        }));
    }
    value(i32::from(
        w.script
            .as_ref()
            .and_then(|s| s.obj(object))
            .is_some_and(|o| match flag {
                Flag::Plot => o.plot,
                Flag::MinOneHp => o.min_one_hp,
            }),
    ))
}

fn set_flag(w: &mut World, c: &ActionCall<'_>, flag: Flag) -> R {
    let (object, on) = (live(w, c, 0), int(c, 1) != 0);
    let Some(object) = object else {
        return Ok(HostValue::Void);
    };
    if let ScriptObject::Entity(id) = object
        && let Some(s) = w.sheet_mut(id)
    {
        match flag {
            Flag::Plot => s.plot = on,
            Flag::MinOneHp => s.min_one_hp = on,
        }
        return Ok(HostValue::Void);
    }
    if let Some(o) = w.script.as_deref_mut().and_then(|s| s.obj_mut(object)) {
        match flag {
            Flag::Plot => o.plot = on,
            Flag::MinOneHp => o.min_one_hp = on,
        }
    }
    Ok(HostValue::Void)
}

fn entity_sheet(w: &World, object: ScriptObject) -> Option<&CreatureSheet> {
    match object {
        ScriptObject::Entity(id) => w.sheet(id),
        _ => None,
    }
}

/// `SetPlotFlag(oTarget, nPlotFlag)`; the sheet's flag for a creature, the
/// script object's for every other object.
fn set_plot_flag(w: &mut World, c: ActionCall<'_>) -> R {
    let raw = match c.args.first() {
        Some(HostValue::Object(o)) => *o,
        _ => cotoroid_ncs::vm::ObjectId::INVALID,
    };
    if super::item_routines::set_plot_of(w, raw, int(&c, 1) != 0) {
        return Ok(HostValue::Void);
    }
    set_flag(w, &c, Flag::Plot)
}

fn get_plot_flag(w: &mut World, c: ActionCall<'_>) -> R {
    let raw = match c.args.first() {
        Some(HostValue::Object(o)) => *o,
        _ => cotoroid_ncs::vm::ObjectId::INVALID,
    };
    if let Some(plot) = super::item_routines::plot_of(w, raw) {
        return value(i32::from(plot));
    }
    get_flag(w, &c, Flag::Plot)
}

fn set_min_one_hp(w: &mut World, c: ActionCall<'_>) -> R {
    set_flag(w, &c, Flag::MinOneHp)
}

fn get_min_one_hp(w: &mut World, c: ActionCall<'_>) -> R {
    get_flag(w, &c, Flag::MinOneHp)
}

// ---- alignment (ADR-0019 amendment 2) -----------------------------------------------

/// `GetGoodEvilValue(oCreature)`: 0 (evil, the dark side) to 100 (good, the
/// light side); -1 for an object that is not a creature (the declaration's
/// answer).
fn get_good_evil_value(w: &mut World, c: ActionCall<'_>) -> R {
    value(sheet_of(w, &c, 0).map_or(-1, |(_, s)| s.good_evil))
}

/// `GetAlignmentGoodEvil(oCreature)`: the band of the value as an
/// `ALIGNMENT_*` constant (`ALIGNMENT_LIGHT_SIDE`, `ALIGNMENT_DARK_SIDE` or
/// `ALIGNMENT_NEUTRAL`; the thresholds are those of `AlignmentBand`,
/// provisional); -1 for an object that is not a creature (the declaration's
/// answer). No K1CP script calls it.
fn get_alignment_good_evil(w: &mut World, c: ActionCall<'_>) -> R {
    let neutral = constant(w, "ALIGNMENT_NEUTRAL", 1);
    let light = constant(w, "ALIGNMENT_LIGHT_SIDE", 2);
    let dark = constant(w, "ALIGNMENT_DARK_SIDE", 3);
    value(
        sheet_of(w, &c, 0).map_or(-1, |(_, s)| match AlignmentBand::of(s.good_evil) {
            AlignmentBand::Light => light,
            AlignmentBand::Dark => dark,
            AlignmentBand::Neutral => neutral,
        }),
    )
}

/// `SetGoodEvilValue(oCreature, nAlignment)`: the value, kept between 0 and
/// 100. A non-creature is left alone.
fn set_good_evil_value(w: &mut World, c: ActionCall<'_>) -> R {
    let to = int(&c, 1).clamp(0, MAX_GOOD_EVIL);
    if let Some((id, _)) = sheet_of(w, &c, 0) {
        w.set_alignment(id, to);
        // A companion's base alignment changed.
        w.influence_alignment_written(id, to, false);
    }
    Ok(HostValue::Void)
}

/// `AdjustAlignment(oSubject, nAlignment, nShift)` (the declaration in
/// `nwscript.nss` gives the rule): `ALIGNMENT_LIGHT_SIDE` adds the shift,
/// `ALIGNMENT_DARK_SIDE` subtracts it, `ALIGNMENT_NEUTRAL` moves the value
/// towards 50 by at most the shift and never past it; the result stays between
/// 0 and 100. The shift is taken as its magnitude (KotOR.js does the same).
/// Any other `nAlignment` (`ALIGNMENT_ALL`) changes nothing; a non-creature is
/// left alone.
// KotOR II appends `bDontModifyNPCs` (argument 3). Where the game drifts
// companion alignment (`GameTraits::influence_alignment_drift`), a shift of
// the player's alignment recalculates every companion unless it is nonzero
// a shift of a companion's own alignment is its base
// alignment changing. KotOR I never reaches the hook.
fn adjust_alignment(w: &mut World, c: ActionCall<'_>) -> R {
    let kind = int(&c, 1);
    let shift = int(&c, 2);
    let neutral = constant(w, "ALIGNMENT_NEUTRAL", 1);
    let light = constant(w, "ALIGNMENT_LIGHT_SIDE", 2);
    let dark = constant(w, "ALIGNMENT_DARK_SIDE", 3);
    let Some((id, sheet)) = sheet_of(w, &c, 0) else {
        return Ok(HostValue::Void);
    };
    let now = sheet.good_evil;
    let direction = if kind == light {
        Shift::Light
    } else if kind == dark {
        Shift::Dark
    } else if kind == neutral {
        Shift::Neutral
    } else {
        Shift::None
    };
    let to = shifted(now, direction, shift);
    w.set_alignment(id, to);
    if int(&c, 3) == 0 {
        w.alignment_story_shifted(id, direction, shift, to);
    }
    w.influence_alignment_written(id, to, int(&c, 3) == 0);
    Ok(HostValue::Void)
}

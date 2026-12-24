// SPDX-License-Identifier: GPL-3.0-or-later

//! `CreateObject`, `ApplyEffectAtLocation`, `GivePlotXP`, `RevealMap` and
//! `GetSubScreenID` (ADR-0012 amendment 5, `specs/engine-actions.md`
//! section "Objects, shapes and plot experience"), bound by name and
//! signature with the core's other world routines (registered from
//! `routines.rs`).
//!
//! * `CreateObject` makes a creature, placeable or waypoint at run time
//!   (`crate::spawn`). `CreateObject` of an item makes a floor item, as
//!   `CreateItemOnFloor` does (`items/floor.rs`, ADR-0025 amendments 5 and
//!   16), and answers the item. A store is not built, and a call whose
//!   location is not a valid one makes nothing: both answer
//!   `OBJECT_INVALID`, counted.
//! * `ApplyEffectAtLocation` reports visual effects as presentation events
//!   (ADR-0029); any other effect has nothing to act on at a place and is
//!   counted by constructor.
//! * `GivePlotXP` reads `plot.2da` and gives the player the share through the
//!   ADR-0026 experience award, which hands the party members theirs
//!   (ADR-0027 amendment 4).
//! * `RevealMap` is state (`PresentationView::map`); `GetSubScreenID`
//!   answers `SUBSCREEN_ID_NONE`: the core has no screens.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::actions::StructStore as _;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId, Vector,
};
use cotoroid_protocol::{EntityId, Facing, Position, ScriptObject};

use super::objects;
use super::spawn_scan::ObjectTypes;
use crate::geometry::quantise_mm;
use crate::items::ItemRefusal;
use crate::spawn::{CreateRefusal, MAX_CREATED};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{
    Effect as Eff, Float as F, Int as I, Location as L, Object as O, String as S, Vector as V, Void,
};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("CreateObject", O, &[I, S, L, I], create_object),
    ("CreateItemOnFloor", O, &[S, L, I], create_item_on_floor),
    (
        "ApplyEffectAtLocation",
        Void,
        &[I, Eff, L, F],
        apply_effect_at_location,
    ),
    ("GivePlotXP", Void, &[S, I], give_plot_xp),
    ("RevealMap", Void, &[V, I], reveal_map),
    ("GetSubScreenID", I, &[], get_sub_screen_id),
    ("SetIsDestroyable", Void, &[I, I, I], set_is_destroyable),
    (
        "GetAttemptedMovementTarget",
        O,
        &[],
        get_attempted_movement_target,
    ),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

fn arg_float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn arg_text(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).trim().to_owned(),
        _ => String::new(),
    }
}

fn arg_vector(c: &ActionCall<'_>, i: usize) -> Vector {
    match c.args.get(i) {
        Some(HostValue::Vector(v)) => *v,
        _ => Vector::default(),
    }
}

/// The place a `location` argument names: position and facing.
fn arg_location(w: &World, c: &ActionCall<'_>, i: usize) -> Option<(Position, Facing)> {
    let Some(HostValue::Engine(EngineType::Location, h)) = c.args.get(i) else {
        return None;
    };
    let l = w.script.as_ref()?.locations.get(h.0)?;
    Some((l.position(), Facing(l.facing)))
}

fn caller_entity(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

fn entity_value(e: Option<EntityId>) -> HostValue {
    HostValue::Object(e.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// `CreateObject(nObjectType, sTemplate, lLocation, bUseAppearAnimation)`:
/// see the module docs. The new object is a handle the script can use at
/// once; a creature's `OnSpawn` runs after the calling script returns.
fn create_object(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.create_calls += 1;
    let ty = arg_int(&c, 0);
    let template = arg_text(&c, 1);
    if arg_int(&c, 3) != 0 {
        w.objects.stats.appear_animation_ignored += 1;
    }
    let Some((at, facing)) = arg_location(w, &c, 2) else {
        w.objects.stats.refuse(CreateRefusal::InvalidLocation, "");
        return Ok(entity_value(None));
    };
    let types = w
        .script
        .as_ref()
        .map(|s| ObjectTypes::from_registry(s.engine.registry()));
    let kind = types.as_ref().and_then(|t| t.kind(ty));
    let refused = |w: &mut World, why: CreateRefusal, name: &str| {
        w.objects.stats.refuse(why, name);
        Ok(entity_value(None))
    };
    if types.is_some_and(|t| ty == t.item) {
        let creator = caller_entity(w, &c);
        return match w.create_item_on_floor(&template, at, facing, creator) {
            Ok(item) => {
                *w.objects
                    .stats
                    .created
                    .entry("item".to_owned())
                    .or_insert(0) += 1;
                *w.objects
                    .stats
                    .created_by_template
                    .entry(template.to_ascii_lowercase())
                    .or_insert(0) += 1;
                Ok(HostValue::Object(objects::encode_item(item)))
            }
            Err(ItemRefusal::TemplateUnavailable) => refused(
                w,
                CreateRefusal::NotInCatalog,
                &template.to_ascii_lowercase(),
            ),
            Err(_) if w.objects.created.len() >= MAX_CREATED => {
                refused(w, CreateRefusal::LimitReached, "")
            }
            Err(_) => refused(w, CreateRefusal::NoModule, ""),
        };
    }
    let Some(kind) = kind else {
        let why = match types {
            Some(t) if ty == t.store => CreateRefusal::Store,
            _ => CreateRefusal::UnsupportedType,
        };
        return refused(w, why, &template);
    };
    let creator = caller_entity(w, &c);
    match w.create_object(kind, &template, at, facing, creator) {
        Ok(id) => Ok(entity_value(Some(id))),
        Err(why) => refused(w, why, &template.to_ascii_lowercase()),
    }
}

/// `CreateItemOnFloor(sTemplate, lLocation, bUseAppearAnimation)`: see
/// `items/floor.rs`. Answers the item, or `OBJECT_INVALID` when the world
/// does not have the template. The appear animation is ignored (counted).
fn create_item_on_floor(w: &mut World, c: ActionCall<'_>) -> R {
    let template = arg_text(&c, 0);
    if arg_int(&c, 2) != 0 {
        w.objects.stats.appear_animation_ignored += 1;
    }
    let Some((at, facing)) = arg_location(w, &c, 1) else {
        w.items.stats.floor_refused += 1;
        return Ok(HostValue::Object(ObjectId::INVALID));
    };
    let creator = caller_entity(w, &c);
    let made = w.create_item_on_floor(&template, at, facing, creator).ok();
    Ok(HostValue::Object(
        made.map_or(ObjectId::INVALID, objects::encode_item),
    ))
}

/// What a walk over an effect record found.
#[derive(Default)]
pub(super) struct EffectWalk {
    pub(super) visual: Vec<i32>,
    /// `EffectBeam` leaves: `(effect, effector, body part, miss)`.
    pub(super) beams: Vec<(i32, ObjectId, i32, bool)>,
    pub(super) other: Vec<String>,
}

/// Walks an effect record: the `EffectVisualEffect` leaves (their number is
/// the first argument), through `EffectLinkEffects` and the wrappers that
/// only tag an effect; every other constructor is listed by name.
pub(super) fn walk_effect(w: &World, h: EngineHandle, depth: usize, out: &mut EffectWalk) {
    const MAX_DEPTH: usize = 8;
    let Some(record) = w.env.structs.get(EngineType::Effect, h) else {
        out.other.push("invalid".to_owned());
        return;
    };
    let child = |i: usize| match record.args.get(i) {
        Some(HostValue::Engine(EngineType::Effect, x)) => Some(*x),
        _ => None,
    };
    if depth >= MAX_DEPTH {
        out.other.push("too_deep".to_owned());
        return;
    }
    match record.constructor.as_str() {
        "EffectVisualEffect" => match record.args.first() {
            Some(HostValue::Int(v)) => out.visual.push(*v),
            _ => out.other.push("EffectVisualEffect".to_owned()),
        },
        "EffectBeam" => match (record.args.first(), record.args.get(1), record.args.get(2)) {
            (Some(HostValue::Int(v)), Some(HostValue::Object(o)), Some(HostValue::Int(part))) => {
                let miss = matches!(record.args.get(3), Some(HostValue::Int(m)) if *m != 0);
                out.beams.push((*v, *o, *part, miss));
            }
            _ => out.other.push("EffectBeam".to_owned()),
        },
        "EffectLinkEffects" => {
            for i in [0, 1] {
                if let Some(x) = child(i) {
                    walk_effect(w, x, depth + 1, out);
                }
            }
        }
        "MagicalEffect" | "SupernaturalEffect" | "ExtraordinaryEffect" | "SetEffectIcon" => {
            if let Some(x) = child(0) {
                walk_effect(w, x, depth + 1, out);
            }
        }
        other => out.other.push(other.to_owned()),
    }
}

/// `ApplyEffectAtLocation(nDurationType, eEffect, lLocation, fDuration)`:
/// a visual effect plays at the place as a presentation event; no other
/// effect has anything to act on at a place, so it is counted by name.
fn apply_effect_at_location(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.effect_at_location_calls += 1;
    let duration_type = arg_int(&c, 0);
    let handle = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Effect, h)) => *h,
        _ => EngineHandle::EMPTY,
    };
    let Some((at, _)) = arg_location(w, &c, 2) else {
        w.objects.stats.effect_at_location_invalid += 1;
        return Ok(HostValue::Void);
    };
    let mut walk = EffectWalk::default();
    walk_effect(w, handle, 0, &mut walk);
    let permanent = duration_type == w.script_constant("DURATION_TYPE_PERMANENT", 2);
    let temporary = duration_type == w.script_constant("DURATION_TYPE_TEMPORARY", 1);
    let ticks = if temporary {
        super::scheduler::delay_ticks(arg_float(&c, 3))
    } else {
        0
    };
    for effect in walk.visual {
        w.objects.stats.visual_effects += 1;
        let cause = w.visual_cause(caller_entity(w, &c));
        w.visual_effect_at(effect, at, permanent, ticks, cause);
    }
    // A beam needs a target object: at a place it is counted, not drawn.
    for _ in walk.beams {
        *w.objects
            .stats
            .effect_at_location_other
            .entry("EffectBeam".to_owned())
            .or_insert(0) += 1;
    }
    for name in walk.other {
        if name == "invalid" {
            w.objects.stats.effect_at_location_invalid += 1;
        } else {
            *w.objects
                .stats
                .effect_at_location_other
                .entry(name)
                .or_insert(0) += 1;
        }
    }
    Ok(HostValue::Void)
}

/// `GivePlotXP(sPlotName, nPercentage)`: floor(`xp * percentage / 100`) of the
/// named plot row of `plot.2da`, to the
/// player through `GiveXPToCreature`'s award (the party members get their
/// share of it, 80 per cent). An unknown plot
/// name, or a percentage that gives nothing, awards nothing (counted).
fn give_plot_xp(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.plot_calls += 1;
    let name = arg_text(&c, 0);
    let percent = i64::from(arg_int(&c, 1));
    let Some(xp) = w.objects.plot.xp(&name) else {
        *w.objects
            .stats
            .plot_unknown
            .entry(name.to_ascii_lowercase())
            .or_insert(0) += 1;
        return Ok(HostValue::Void);
    };
    let amount = crate::spawn::PlotTable::award(xp, percent);
    if amount == 0 {
        return Ok(HostValue::Void);
    }
    // The player gets the experience and every companion of the party table
    // its share of it (`World::award_plot_experience`).
    if w.award_plot_experience(amount) {
        w.objects.stats.plot_xp_given += i64::from(amount);
    }
    Ok(HostValue::Void)
}

/// `RevealMap(vPoint, nRadius)`: with the default radius (-1) the whole map
/// is revealed, else the disc of `nRadius` map cells around the point. The
/// state is `PresentationView::map` (the core has no fog of war).
fn reveal_map(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.reveal_map_calls += 1;
    let radius = arg_int(&c, 1);
    let v = arg_vector(&c, 0);
    if radius < 0 {
        w.reveal_map(None, radius);
    } else {
        let position = Position::new(
            i64::from(quantise_mm(v.x)),
            i64::from(quantise_mm(v.y)),
            i64::from(quantise_mm(v.z)),
        );
        w.reveal_map(Some(position), radius);
    }
    Ok(HostValue::Void)
}

/// `GetSubScreenID()`: `SUBSCREEN_ID_NONE`. A screen is frontend state; the
/// core knows no open screen (ADR-0016 keeps UI state out of the world).
fn get_sub_screen_id(w: &mut World, _c: ActionCall<'_>) -> R {
    w.objects.stats.sub_screen_reads += 1;
    Ok(HostValue::Int(w.script_constant("SUBSCREEN_ID_NONE", 0)))
}

/// `SetIsDestroyable(bDestroyable, bRaiseable, bSelectableWhenDead)`: kept
/// on the calling creature (KotOR.js stores the three flags on a creature
/// and ignores any other caller). The body fade reads `bDestroyable`
/// (ADR-0025 amendment 6); the other two flags are kept and read by nothing.
fn set_is_destroyable(w: &mut World, c: ActionCall<'_>) -> R {
    use super::state::CorpseFlags;
    let flags = CorpseFlags {
        destroyable: arg_int(&c, 0) != 0,
        raiseable: arg_int(&c, 1) != 0,
        selectable_when_dead: arg_int(&c, 2) != 0,
    };
    let creature = caller_entity(w, &c).filter(|e| w.sheet(*e).is_some());
    match (creature, w.script.as_deref_mut()) {
        (Some(e), Some(s)) => {
            if let Some(o) = s.objects.get_mut(&e) {
                o.corpse = Some(flags);
            }
            w.objects.stats.destroyable_set += 1;
        }
        _ => w.objects.stats.destroyable_ignored += 1,
    }
    Ok(HostValue::Void)
}

/// `GetAttemptedMovementTarget()`: the object the caller's front `MoveTo`
/// aims at, else the last object a `MoveTo` of the caller aimed at, else
/// `OBJECT_INVALID` (KotOR.js answers invalid always, reone throws; the
/// declaration says "the last attempted movement target").
fn get_attempted_movement_target(w: &mut World, c: ActionCall<'_>) -> R {
    w.objects.stats.attempted_movement_reads += 1;
    let target = caller_entity(w, &c)
        .and_then(|e| w.script.as_deref().and_then(|s| s.objects.get(&e)))
        .and_then(|o| {
            o.actions
                .front()
                .and_then(|q| match &q.action {
                    super::state::Action::MoveTo {
                        goal: super::state::MoveGoal::Object(t),
                        ..
                    } => Some(*t),
                    _ => None,
                })
                .or(o.last_move_target)
        })
        .filter(|t| w.object_exists(*t));
    Ok(HostValue::Object(
        target.map_or(ObjectId::INVALID, objects::encode),
    ))
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The Force power routines (ADR-0028, `specs/powers.md` section 5), bound
//! by name and signature with the core's other world routines (registered
//! from `routines.rs`).
//!
//! * **Casting**: `ActionCastSpellAtObject`, `ActionCastSpellAtLocation`,
//!   `ActionCastFakeSpellAtObject`, `ActionCastFakeSpellAtLocation` queue a
//!   cast ([`crate::powers`]); the talent routines of `ai_routines.rs` queue
//!   one for a power talent.
//! * **The impact script's context**: `GetSpellId`, `GetSpellTargetObject`,
//!   `GetSpellTargetLocation`, `GetSpellSaveDC`, `GetCasterLevel`.
//! * **An `OnSpellCastAt` hook's context**: `GetLastSpellCaster`,
//!   `GetLastSpell`, `GetLastSpellHarmful` (the hook fires when a script
//!   signals `EventSpellCastAt`, [`signal_spell_event`]).
//! * **What the impact scripts check**: `ResistForce` (a roll only against a
//!   Force resistance, 67a), `GetIsLinkImmune` (an immunity stops
//!   the effect) and `DisplayFeedBackText` (presentation, counted).
//! * **What a caster remembers**: `GetWasForcePowerSuccessful`,
//!   `SetForcePowerUnsuccessful`, `GetSpellTarget` (and
//!   `GetLastForcePowerUsed` in `combat_routines.rs`).
//!
//! Nothing here names a module, tag, resref, script or power of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::actions::StructStore as _;
use cotoroid_ncs::vm::{
    ActionCall, ActionHandler, EngineHandle, EngineType, HostError, HostValue, ObjectId,
};
use cotoroid_protocol::{CoreEvent, EntityId, ScriptObject};

use super::objects;
use super::state::LocationValue;
use crate::powers::{CastFlags, CastTarget};
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Effect as Eff, Int as I, Location as L, Object as O, Void};

/// `(name, return type, parameter types, handler)` of the routines (K1
/// `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    (
        "ActionCastSpellAtObject",
        Void,
        &[I, O, I, I, I, I, I],
        action_cast_spell_at_object,
    ),
    (
        "ActionCastSpellAtLocation",
        Void,
        &[I, L, I, I, I, I],
        action_cast_spell_at_location,
    ),
    (
        "ActionCastFakeSpellAtObject",
        Void,
        &[I, O, I],
        action_cast_fake_spell_at_object,
    ),
    (
        "ActionCastFakeSpellAtLocation",
        Void,
        &[I, L, I],
        action_cast_fake_spell_at_location,
    ),
    ("GetSpellId", I, &[], get_spell_id),
    ("GetSpellTargetObject", O, &[], get_spell_target_object),
    ("GetSpellTargetLocation", L, &[], get_spell_target_location),
    ("GetSpellSaveDC", I, &[], get_spell_save_dc),
    ("GetCasterLevel", I, &[O], get_caster_level),
    ("GetLastSpellCaster", O, &[], get_last_spell_caster),
    ("GetLastSpell", I, &[], get_last_spell),
    ("GetLastSpellHarmful", I, &[], get_last_spell_harmful),
    (
        "GetWasForcePowerSuccessful",
        I,
        &[O],
        get_was_force_power_successful,
    ),
    (
        "SetForcePowerUnsuccessful",
        Void,
        &[I, O],
        set_force_power_unsuccessful,
    ),
    ("GetSpellTarget", O, &[O], get_spell_target),
    ("ResistForce", I, &[O, O], resist_force),
    ("GetIsLinkImmune", I, &[O, Eff], get_is_link_immune),
    ("DisplayFeedBackText", Void, &[O, I], display_feedback_text),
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
    HostValue::Object(e.filter(|e| w.contains(*e)).map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

fn arg_location(w: &World, c: &ActionCall<'_>, i: usize) -> Option<LocationValue> {
    match c.args.get(i) {
        Some(HostValue::Engine(EngineType::Location, h)) => w
            .script
            .as_deref()
            .and_then(|s| s.locations.get(h.0).copied()),
        _ => None,
    }
}

fn location_handle(w: &mut World, value: Option<LocationValue>) -> R {
    let h = match (value, w.script.as_deref_mut()) {
        (Some(v), Some(s)) => EngineHandle(s.locations.intern(v)),
        _ => EngineHandle::EMPTY,
    };
    Ok(HostValue::Engine(EngineType::Location, h))
}

fn entity_location(w: &World, e: EntityId) -> Option<LocationValue> {
    w.entities.get(&e).map(|x| LocationValue {
        x_mm: x.position.x_mm,
        y_mm: x.position.y_mm,
        z_mm: x.position.z_mm,
        facing: x.facing.0,
    })
}

// ---- casting --------------------------------------------------------------------

/// `ActionCastSpellAtObject(nSpell, oTarget, nMetaMagic, bCheat,
/// nDomainLevel, nProjectilePathType, bInstantSpell)`: queues a cast at the
/// object. `nMetaMagic`, `nDomainLevel` and `nProjectilePathType` are not
/// read, on purpose: nothing states any behaviour
/// for them, `nwscript.nss` marks `nDomainLevel` "TBD" and names
/// `METAMAGIC_*` without a K1 rule to apply (K1 has no metamagic feats or
/// domains), and the projectile path is presentation only, which the core
/// does not decide. If research later states an effect, it goes here.
fn action_cast_spell_at_object(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let target = live_entity(w, arg_object(&c, 1)).map(CastTarget::Object);
    let flags = CastFlags {
        cheat: arg_int(&c, 3) != 0,
        instant: arg_int(&c, 6) != 0,
        fake: false,
        ..CastFlags::default()
    };
    w.queue_cast(owner, arg_int(&c, 0), target, flags, "at_object");
    Ok(HostValue::Void)
}

/// `ActionCastSpellAtLocation(nSpell, lTargetLocation, nMetaMagic, bCheat,
/// nProjectilePathType, bInstantSpell)`.
///
/// `nMetaMagic` and `nProjectilePathType` are not read, for the reasons given
/// at `action_cast_spell_at_object`.
fn action_cast_spell_at_location(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let target = arg_location(w, &c, 1).map(CastTarget::Location);
    let flags = CastFlags {
        cheat: arg_int(&c, 3) != 0,
        instant: arg_int(&c, 5) != 0,
        fake: false,
        ..CastFlags::default()
    };
    w.queue_cast(owner, arg_int(&c, 0), target, flags, "at_location");
    Ok(HostValue::Void)
}

/// `ActionCastFakeSpellAtObject(nSpell, oTarget, nProjectilePathType)`: the
/// cast is shown and nothing else happens.
fn action_cast_fake_spell_at_object(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let target = live_entity(w, arg_object(&c, 1)).map(CastTarget::Object);
    let flags = CastFlags {
        fake: true,
        ..CastFlags::default()
    };
    w.queue_cast(owner, arg_int(&c, 0), target, flags, "fake_at_object");
    Ok(HostValue::Void)
}

/// `ActionCastFakeSpellAtLocation(nSpell, lTarget, nProjectilePathType)`.
fn action_cast_fake_spell_at_location(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = caller(w, &c);
    let target = arg_location(w, &c, 1).map(CastTarget::Location);
    let flags = CastFlags {
        fake: true,
        ..CastFlags::default()
    };
    w.queue_cast(owner, arg_int(&c, 0), target, flags, "fake_at_location");
    Ok(HostValue::Void)
}

// ---- the impact script's context --------------------------------------------------

/// `GetSpellId()`: the power whose impact script is running, else the
/// calling creature's current spell, which can be stale; -1 for a creature
/// that never cast nor received a spell event and for any other caller
/// (replacing 's -1 outside an impact script).
fn get_spell_id(w: &mut World, c: ActionCall<'_>) -> R {
    let spell =
        w.running_spell()
            .map(|s| s.spell)
            .or_else(|| match objects::decode(c.context.caller) {
                Some(ScriptObject::Entity(e)) => w.caster_record(e)?.current_spell,
                _ => None,
            });
    Ok(HostValue::Int(spell.unwrap_or(-1)))
}

/// `GetSpellTargetObject()`: the object of the running impact script's cast
/// (`OBJECT_INVALID` for a cast at a location); in any other run, the
/// object of `OBJECT_SELF`'s last cast (KotOR.js reads the caster's last
/// spell target).
fn get_spell_target_object(w: &mut World, c: ActionCall<'_>) -> R {
    let target = match w.running_spell() {
        Some(s) => s.target,
        None => caller_entity(w, &c)
            .and_then(|e| w.caster_record(e))
            .and_then(|r| r.last_target),
    };
    Ok(object_of(w, target))
}

/// `GetSpellTargetLocation()`: the place of the running impact script's
/// cast, or its target object's location; in any other run, the place or
/// object of `OBJECT_SELF`'s last cast; else the empty location.
fn get_spell_target_location(w: &mut World, c: ActionCall<'_>) -> R {
    let (location, object) = match w.running_spell() {
        Some(s) => (s.location, s.target),
        None => caller_entity(w, &c)
            .and_then(|e| w.caster_record(e))
            .map_or((None, None), |r| (r.last_location, r.last_target)),
    };
    let value = location.or_else(|| object.and_then(|o| entity_location(w, o)));
    location_handle(w, value)
}

/// `GetSpellSaveDC()`: the save DC of `OBJECT_SELF`'s powers
/// ([`World::spell_save_dc`]).
fn get_spell_save_dc(w: &mut World, c: ActionCall<'_>) -> R {
    let none = w.game.traits().save_dc_without_creature;
    let dc = caller_entity(w, &c).map_or(none, |e| w.spell_save_dc(e));
    Ok(HostValue::Int(dc))
}

/// `GetCasterLevel(oCreature)`: its total class levels (KotOR.js
/// `getTotalClassLevel`); 0 for anything without a sheet.
fn get_caster_level(w: &mut World, c: ActionCall<'_>) -> R {
    let level = live_entity(w, arg_object(&c, 0))
        .and_then(|e| w.sheet(e))
        .map_or(0, crate::creature::CreatureSheet::hit_dice);
    Ok(HostValue::Int(level))
}

// ---- an OnSpellCastAt hook's context ------------------------------------------------

/// The `EventSpellCastAt` data of the running hook (`None` outside one).
fn cast_at(w: &World) -> Option<crate::powers::SpellEvent> {
    w.script
        .as_deref()?
        .current_data()
        .spell
        .filter(|s| !s.impact)
}

/// `GetLastSpellCaster()`: in an `OnSpellCastAt` run, the caster the event
/// names; else `OBJECT_INVALID`.
fn get_last_spell_caster(w: &mut World, _c: ActionCall<'_>) -> R {
    let caster = cast_at(w).and_then(|s| s.caster);
    Ok(object_of(w, caster))
}

/// `GetLastSpell()`: in an `OnSpellCastAt` run, the power; else -1.
fn get_last_spell(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(cast_at(w).map_or(-1, |s| s.spell)))
}

/// `GetLastSpellHarmful()`: in an `OnSpellCastAt` run, `bHarmful`; else 0.
fn get_last_spell_harmful(w: &mut World, _c: ActionCall<'_>) -> R {
    Ok(HostValue::Int(i32::from(
        cast_at(w).is_some_and(|s| s.harmful),
    )))
}

/// `SignalEvent(oObject, EventSpellCastAt(...))`, called by `SignalEvent`
/// for an event the core's own event table does not hold: a world-free
/// `EventSpellCastAt(oCaster, nSpell, bHarmful)` record fires the object's
/// `OnSpellCastAt` hook (ADR-0028). Any other record does nothing.
pub(super) fn signal_spell_event(w: &mut World, target: ScriptObject, h: EngineHandle) {
    let Some(record) = w.env.structs.get(EngineType::Event, h) else {
        return;
    };
    if record.constructor != "EventSpellCastAt" {
        return;
    }
    let caster = match record.args.first() {
        Some(HostValue::Object(o)) => live_entity(w, *o),
        _ => None,
    };
    let spell = match record.args.get(1) {
        Some(HostValue::Int(v)) => *v,
        _ => -1,
    };
    let harmful = match record.args.get(2) {
        Some(HostValue::Int(v)) => *v != 0,
        _ => true,
    };
    w.signal_spell_cast_at(target, caster, spell, harmful);
}

// ---- what the impact scripts check ---------------------------------------------------

/// `ResistForce(oSource, oTarget)` (ADR-0028 amendment): the
/// target resists when it is spell-immune, or when `d20 + the caster level`
/// ([`World::force_caster_level`]) is below its Force
/// resistance; a target with no resistance is never rolled against
/// (the NWN rule).
fn resist_force(w: &mut World, c: ActionCall<'_>) -> R {
    w.power_stats_mut().resist_checks += 1;
    let source = live_entity(w, arg_object(&c, 0));
    let resisted = match live_entity(w, arg_object(&c, 1)) {
        Some(target) => w.resist_force(source, target),
        None => false,
    };
    Ok(HostValue::Int(i32::from(resisted)))
}

/// `GetIsLinkImmune(oTarget, eEffect)`: 1 when an immunity of the target
/// stops one of the effect's parts (67a).
fn get_is_link_immune(w: &mut World, c: ActionCall<'_>) -> R {
    w.power_stats_mut().immunity_checks += 1;
    let immune = match (live_entity(w, arg_object(&c, 0)), c.args.get(1)) {
        (Some(target), Some(HostValue::Engine(EngineType::Effect, h))) => {
            w.is_link_immune(target, *h)
        }
        _ => false,
    };
    Ok(HostValue::Int(i32::from(immune)))
}

/// How long floating feedback text stays up (5 s).
const FEEDBACK_SECONDS: u32 = 5;

/// The talk-table references of the `feedbacktext` rows 0..=2
/// ("Resisted", "Immune", "Saved"). The text is the frontend's to resolve.
const FEEDBACK_STRREFS: [u32; 3] = [36847, 36848, 36849];

/// `DisplayFeedBackText(oCreature, nTextConstant)`: counted, and
/// announced as a [`CoreEvent::FeedbackText`] over the creature for 5 s; the
/// constant is the `feedbacktext` row. A constant outside the known rows is
/// announced with no string reference (a frontend shows nothing).
fn display_feedback_text(w: &mut World, c: ActionCall<'_>) -> R {
    w.power_stats_mut().feedback_texts += 1;
    if let Some(target) = live_entity(w, arg_object(&c, 0)) {
        let row = match c.args.get(1) {
            Some(HostValue::Int(v)) => *v,
            _ => -1,
        };
        let strref = usize::try_from(row)
            .ok()
            .and_then(|r| FEEDBACK_STRREFS.get(r).copied())
            .unwrap_or(0);
        let tick = w.tick();
        let duration_ticks = FEEDBACK_SECONDS * crate::TICK_RATE_HZ;
        w.out.push(CoreEvent::FeedbackText {
            tick,
            target,
            row,
            strref,
            duration_ticks,
        });
    }
    Ok(HostValue::Void)
}

// ---- what a caster remembers ---------------------------------------------------------

/// `GetWasForcePowerSuccessful(oCreature)`: its last cast took effect and
/// no script marked it unsuccessful since; 0 before any cast.
fn get_was_force_power_successful(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = live_entity(w, arg_object(&c, 0))
        .and_then(|e| w.caster_record(e))
        .and_then(|r| r.successful)
        .unwrap_or(false);
    Ok(HostValue::Int(i32::from(ok)))
}

/// `SetForcePowerUnsuccessful(nResult, oCreature)`: its last cast counts as
/// unsuccessful. `nResult` is counted, not stored.
fn set_force_power_unsuccessful(w: &mut World, c: ActionCall<'_>) -> R {
    w.power_stats_mut().marked_unsuccessful += 1;
    if let Some(e) = live_entity(w, arg_object(&c, 1)) {
        w.caster_record_mut(e).successful = Some(false);
    }
    Ok(HostValue::Void)
}

/// `GetSpellTarget(oCreature)`: the object of its last cast;
/// `OBJECT_INVALID` before one or for a cast at a location.
fn get_spell_target(w: &mut World, c: ActionCall<'_>) -> R {
    let target = live_entity(w, arg_object(&c, 0))
        .and_then(|e| w.caster_record(e))
        .and_then(|r| r.last_target);
    Ok(object_of(w, target))
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II routines of the party puppets (`specs/party.md` section 18):
//! `AddAvailablePUPByTemplate` 836, `AddAvailablePUPByObject` 837,
//! `AssignPUP` 838, `SpawnAvailablePUP` 839, `AddPartyPuppet` 840,
//! `GetPUPOwner` 841, `GetIsPuppet` 842, `ActionFollowOwner` 843 and
//! `SavePUPByObject` 874. The table and its rules are
//! [`crate::party`]'s (`party/puppets.rs`); these are the bindings.
//!
//! All are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)). Nothing here
//! names a module, tag, resref or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, EngineType, HostError, HostValue, ObjectId};
use cotoroid_protocol::{EntityId, EntityKind, Facing, ScriptObject};

use super::follow_owner::FollowOwner;
use super::move_routines::queue;
use super::objects;
use super::state::Action;
use crate::geometry::quantise_mm;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Location as L, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("AddAvailablePUPByTemplate", I, &[I, S], add_by_template),
    ("AddAvailablePUPByObject", I, &[I, O], add_by_object),
    ("AssignPUP", I, &[I, I], assign_pup),
    ("SpawnAvailablePUP", O, &[I, L], spawn_available_pup),
    ("AddPartyPuppet", I, &[I, O], add_party_puppet),
    ("GetPUPOwner", O, &[O], get_pup_owner),
    ("GetIsPuppet", I, &[O], get_is_puppet),
    ("ActionFollowOwner", Void, &[F], action_follow_owner),
    ("SavePUPByObject", Void, &[I, O], save_pup_by_object),
];

fn arg_int(c: &ActionCall<'_>, i: usize) -> i32 {
    match c.args.get(i) {
        Some(HostValue::Int(v)) => *v,
        _ => 0,
    }
}

/// A live creature an argument names.
fn creature(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    let raw = match c.args.get(i) {
        Some(HostValue::Object(o)) => *o,
        _ => ObjectId::INVALID,
    };
    match objects::decode(raw) {
        Some(ScriptObject::Entity(e))
            if w.entities
                .get(&e)
                .is_some_and(|x| x.kind == EntityKind::Creature) =>
        {
            Some(e)
        }
        _ => None,
    }
}

fn flag(v: bool) -> HostValue {
    HostValue::Int(i32::from(v))
}

fn entity_value(e: Option<EntityId>) -> HostValue {
    HostValue::Object(e.map_or(ObjectId::INVALID, |e| {
        objects::encode(ScriptObject::Entity(e))
    }))
}

/// Counts a call the core refused or answered with a default.
fn defaulted(w: &mut World, routine: &str) {
    *w.party
        .stats
        .routine_defaults
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

fn counted(w: &mut World, routine: &str, ok: bool) -> bool {
    if !ok {
        defaulted(w, routine);
    }
    ok
}

/// `AddAvailablePUPByTemplate(nPUP, sTemplate)`: `TRUE` when slot `nPUP` was
/// made available.
fn add_by_template(w: &mut World, c: ActionCall<'_>) -> R {
    let template = match c.args.get(1) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes())
            .trim()
            .to_ascii_lowercase(),
        _ => String::new(),
    };
    let ok = !template.is_empty() && w.puppet_add_available(arg_int(&c, 0), Some(template), None);
    Ok(flag(counted(w, "AddAvailablePUPByTemplate", ok)))
}

/// `AddAvailablePUPByObject(nPUP, oPuppet)`: slot `nPUP` is made available
/// with a snapshot of the creature.
fn add_by_object(w: &mut World, c: ActionCall<'_>) -> R {
    let ok =
        creature(w, &c, 1).is_some_and(|e| w.puppet_add_available(arg_int(&c, 0), None, Some(e)));
    Ok(flag(counted(w, "AddAvailablePUPByObject", ok)))
}

/// `AssignPUP(nPUP, nNPC)`: binds the slot to a companion slot.
fn assign_pup(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = w.puppet_assign(arg_int(&c, 0), arg_int(&c, 1));
    Ok(flag(counted(w, "AssignPUP", ok)))
}

/// `SpawnAvailablePUP(nPUP, lLocation)`: the creature, or `OBJECT_INVALID`
/// (counted) when the entry cannot be spawned.
fn spawn_available_pup(w: &mut World, c: ActionCall<'_>) -> R {
    let at = match c.args.get(1) {
        Some(HostValue::Engine(EngineType::Location, h)) => w
            .script
            .as_deref()
            .and_then(|s| s.locations.get(h.0).copied()),
        _ => None,
    };
    let made = at.and_then(|l| w.puppet_spawn(arg_int(&c, 0), l.position(), Facing(l.facing)));
    if made.is_none() {
        defaulted(w, "SpawnAvailablePUP");
    }
    Ok(entity_value(made))
}

/// `AddPartyPuppet(nPUP, oidCreature)`: the creature becomes the active
/// puppet of the slot.
fn add_party_puppet(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature(w, &c, 1).is_some_and(|e| w.puppet_add_party(arg_int(&c, 0), e));
    Ok(flag(counted(w, "AddPartyPuppet", ok)))
}

/// `GetPUPOwner(oPUP)`: the owner's creature or `OBJECT_INVALID`.
fn get_pup_owner(w: &mut World, c: ActionCall<'_>) -> R {
    let owner = creature(w, &c, 0).and_then(|e| w.puppet_owner(e));
    Ok(entity_value(owner))
}

/// `GetIsPuppet(oPUP)`: the creature is an active puppet.
fn get_is_puppet(w: &mut World, c: ActionCall<'_>) -> R {
    Ok(flag(creature(w, &c, 0).is_some_and(|e| w.is_puppet(e))))
}

/// `ActionFollowOwner(fRange)`: queues the follow action on a puppet that is
/// active (`script/follow_owner.rs`). A caller that is no
/// active puppet queues nothing and is counted.
fn action_follow_owner(w: &mut World, c: ActionCall<'_>) -> R {
    let range_mm = match c.args.first() {
        Some(HostValue::Float(f)) => i64::from(quantise_mm(*f)),
        _ => crate::party::DEFAULT_PUPPET_RANGE_MM,
    };
    let active = match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) => w.is_puppet(e),
        _ => false,
    };
    if counted(w, "ActionFollowOwner", active) {
        queue(w, &c, Action::FollowOwner(FollowOwner::new(range_mm)));
    }
    Ok(HostValue::Void)
}

/// `SavePUPByObject(nPUP, oPuppet)`: the slot's snapshot becomes what the
/// creature is now.
fn save_pup_by_object(w: &mut World, c: ActionCall<'_>) -> R {
    let ok = creature(w, &c, 1).is_some_and(|e| w.puppet_save(arg_int(&c, 0), e));
    counted(w, "SavePUPByObject", ok);
    Ok(HostValue::Void)
}

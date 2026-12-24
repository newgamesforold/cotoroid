// SPDX-License-Identifier: GPL-3.0-or-later

//! The store and credit routines (ADR-0037 decision 2, `specs/stores.md`
//! section 2), bound by name and signature with the core's other world
//! routines (registered from `routines.rs`).
//!
//! * `OpenStore(oStore, oPC, nBonusMarkUp, nBonusMarkDown)` opens a store of
//!   the module for the party ([`World::open_store`]).
//! * `GetGold`, `GiveGoldToCreature` and `TakeGoldFromCreature` read and change
//!   the **party's** credits when the creature is a party member (the player
//!   or a companion); for anything else they answer 0 and change nothing,
//!   counted.
//! * `ChangeItemCost(sItem, fCostMultiplier)` sets a per-mille factor on the
//!   value of every item made from the template `sItem`.
//!
//! `GetGoldPieceValue` (0 call sites in the K1CP scripts) and
//! `GetFactionGold` (0) are not bound. Nothing here names a module, tag or
//! resref of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, ObjectId};
use cotoroid_protocol::{CoreEvent, EntityId, ScriptObject};

use super::objects;
use crate::items::ops::template_key;
use crate::stores::pricing::per_mille;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Float as F, Int as I, Object as O, String as S, Void};

/// `(name, return type, parameter types, handler)` of the routines of this
/// file (K1 `nwscript.nss` signatures).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("OpenStore", Void, &[O, O, I, I], open_store),
    ("GetGold", I, &[O], get_gold),
    ("GiveGoldToCreature", Void, &[O, I], give_gold_to_creature),
    (
        "TakeGoldFromCreature",
        Void,
        &[I, O, I],
        take_gold_from_creature,
    ),
    ("ChangeItemCost", Void, &[S, F], change_item_cost),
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

fn arg_float(c: &ActionCall<'_>, i: usize) -> f32 {
    match c.args.get(i) {
        Some(HostValue::Float(v)) => *v,
        _ => 0.0,
    }
}

fn arg_string(c: &ActionCall<'_>, i: usize) -> String {
    match c.args.get(i) {
        Some(HostValue::String(s)) => String::from_utf8_lossy(s.as_bytes()).into_owned(),
        _ => String::new(),
    }
}

/// The live entity behind object argument `i`.
fn entity(w: &World, c: &ActionCall<'_>, i: usize) -> Option<EntityId> {
    match objects::decode(arg_object(c, i)) {
        Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
        _ => None,
    }
}

/// The caller, when it is a live party creature.
fn party_caller(w: &World, c: &ActionCall<'_>) -> bool {
    match objects::decode(c.context.caller) {
        Some(ScriptObject::Entity(e)) => w.is_party_creature(e),
        _ => false,
    }
}

fn not_party(w: &mut World, routine: &str) {
    *w.commerce
        .stats
        .gold_not_party
        .entry(routine.to_owned())
        .or_insert(0) += 1;
}

/// `OpenStore(oStore, oPC, nBonusMarkUp, nBonusMarkDown)`.
fn open_store(w: &mut World, c: ActionCall<'_>) -> R {
    match entity(w, &c, 0) {
        Some(store) => {
            let customer = entity(w, &c, 1);
            w.open_store(store, customer, arg_int(&c, 2), arg_int(&c, 3));
        }
        None => {
            *w.commerce
                .stats
                .open_refused
                .entry("invalid_object".to_owned())
                .or_insert(0) += 1;
        }
    }
    Ok(HostValue::Void)
}

/// `GetGold(oTarget)`: the party's credits for a party creature, else 0.
fn get_gold(w: &mut World, c: ActionCall<'_>) -> R {
    let credits = match entity(w, &c, 0) {
        Some(e) if w.is_party_creature(e) => w.credits(),
        _ => {
            not_party(w, "GetGold");
            0
        }
    };
    Ok(HostValue::Int(i32::try_from(credits).unwrap_or(i32::MAX)))
}

/// `GiveGoldToCreature(oCreature, nGP)`: adds to the party's credits; a
/// non-positive amount does nothing.
fn give_gold_to_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let amount = arg_int(&c, 1);
    match entity(w, &c, 0) {
        Some(e) if w.is_party_creature(e) => {
            if amount > 0 {
                let before = w.credits();
                let after = before.saturating_add(amount.unsigned_abs());
                w.set_credits(after);
                w.commerce.stats.gold_given += u64::from(after - before);
                let tick = w.tick();
                w.out.push(CoreEvent::CreditsChanged {
                    tick,
                    credits: after,
                    delta: i64::from(after - before),
                });
            }
        }
        _ => not_party(w, "GiveGoldToCreature"),
    }
    Ok(HostValue::Void)
}

/// `TakeGoldFromCreature(nAmount, oCreatureToTakeFrom, bDestroy)`: takes up
/// to `nAmount` credits from the party (never below 0). With `bDestroy`
/// false the gold goes to the caller; when the caller is a party creature the
/// credits do not change at all.
fn take_gold_from_creature(w: &mut World, c: ActionCall<'_>) -> R {
    let amount = arg_int(&c, 0);
    let destroy = arg_int(&c, 2) != 0;
    match entity(w, &c, 1) {
        Some(e) if w.is_party_creature(e) => {
            if amount > 0 {
                if !destroy && party_caller(w, &c) {
                    w.commerce.stats.gold_returned += 1;
                    return Ok(HostValue::Void);
                }
                let before = w.credits();
                let wanted = amount.unsigned_abs();
                if wanted > before {
                    w.commerce.stats.gold_take_clamped += 1;
                }
                let after = before - wanted.min(before);
                w.set_credits(after);
                w.commerce.stats.gold_taken += u64::from(before - after);
                if before != after {
                    let tick = w.tick();
                    w.out.push(CoreEvent::CreditsChanged {
                        tick,
                        credits: after,
                        delta: -i64::from(before - after),
                    });
                }
            }
        }
        _ => not_party(w, "TakeGoldFromCreature"),
    }
    Ok(HostValue::Void)
}

/// `ChangeItemCost(sItem, fCostMultiplier)`.
fn change_item_cost(w: &mut World, c: ActionCall<'_>) -> R {
    let template = template_key(&arg_string(&c, 0));
    match per_mille(arg_float(&c, 1)) {
        Some(pm) if !template.is_empty() => {
            w.commerce.cost_per_mille.insert(template, pm);
            w.commerce.stats.cost_changes += 1;
        }
        _ => w.commerce.stats.cost_changes_refused += 1,
    }
    Ok(HostValue::Void)
}

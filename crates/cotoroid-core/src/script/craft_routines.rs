// SPDX-License-Identifier: GPL-3.0-or-later

//! KotOR II crafting routines (ADR-0065 and amendment 1,
//! `specs/items.md` section 18): `GetItemComponent` 771,
//! `GetItemComponentPieceValue` 772, `ShowChemicalUpgradeScreen` 773,
//! `GetChemicals` 774 and `GetChemicalPieceValue` 775. The rules are
//! [`crate::items::crafting`]'s; these are the bindings.
//!
//! **Arity.** `nwscript.nss` declares the four getters with
//! no parameter, yet the runtime handlers each pop one object. The table
//! keeps the declaration (the VM checks arguments against the prototype);
//! the operand a script that was compiled with one carries arrives in
//! `ActionCall::extra`, and [`operand`] reads it from there. A call without
//! one (every call the content makes) falls back to the calling object.
//!
//! * `GetItemComponent(oTarget)` aliases `GetGold` exactly: the party's
//!   **credits** for a party creature, else 0. (The research says so; the
//!   component pool is read through [`World::craft_piece_count`], which the
//!   screens use.)
//! * `GetItemComponentPieceValue(oItem)` aliases `GetGoldPieceValue`: the
//!   item's piece value ([`World::item_piece_value`]).
//! * `GetChemicals(oTarget)`: the party's chemicals pool for a party
//!   creature, else 0.
//! * `GetChemicalPieceValue(oItem)`: the item's piece value divided by 20.
//!
//! Containers answering their `Credits` stack size, and per-creature
//! counters for non-party creatures, are not built: a non-party
//! creature answers 0.
//!
//! All are optional against a registry
//! ([`ONE_GAME_ROUTINES`](super::routines::ONE_GAME_ROUTINES)). Nothing here
//! names an item, template, module or script of the game.

use cotoroid_ncs::NssType;
use cotoroid_ncs::vm::{ActionCall, ActionHandler, HostError, HostValue, Value};
use cotoroid_protocol::{CraftPiece, CraftStation, EntityId, ScriptObject};

use super::objects;
use crate::items::upgrades::ScreenMode;
use crate::world::World;

type R = Result<HostValue, HostError>;

use NssType::{Int as I, Object as O, Void};

/// `(name, return type, parameter types, handler)` of every routine of this
/// file (KotOR II `nwscript.nss` prototypes).
pub(super) const TABLE: &[(&str, NssType, &[NssType], ActionHandler<World>)] = &[
    ("GetItemComponent", I, &[], get_item_component),
    (
        "GetItemComponentPieceValue",
        I,
        &[],
        get_item_component_piece_value,
    ),
    (
        "ShowChemicalUpgradeScreen",
        Void,
        &[O],
        show_chemical_upgrade_screen,
    ),
    ("GetChemicals", I, &[], get_chemicals),
    ("GetChemicalPieceValue", I, &[], get_chemical_piece_value),
];

fn int(v: u32) -> R {
    Ok(HostValue::Int(i32::try_from(v).unwrap_or(i32::MAX)))
}

/// The object operand of a getter the original pops although the prototype
/// declares none: the first argument, else the first
/// cell beyond the prototype, else the caller.
fn operand(c: &ActionCall<'_>) -> Option<ScriptObject> {
    let id = match (c.args.first(), c.extra.first()) {
        (Some(HostValue::Object(o)), _) | (None, Some(Value::Object(o))) => *o,
        _ => c.context.caller,
    };
    objects::decode(id)
}

/// The live party creature the operand names.
fn party_operand(w: &World, c: &ActionCall<'_>) -> Option<EntityId> {
    match operand(c) {
        Some(ScriptObject::Entity(e)) if w.is_party_creature(e) => Some(e),
        _ => None,
    }
}

/// The live item the operand names.
fn item_operand(w: &World, c: &ActionCall<'_>) -> Option<crate::items::ItemId> {
    match (c.args.first(), c.extra.first()) {
        (Some(HostValue::Object(o)), _) | (None, Some(Value::Object(o))) => {
            objects::decode_item(*o).filter(|i| w.items().get(*i).is_some())
        }
        _ => None,
    }
}

/// `GetItemComponent(oTarget)`: aliases `GetGold`.
fn get_item_component(w: &mut World, c: ActionCall<'_>) -> R {
    match party_operand(w, &c) {
        Some(_) => int(w.credits()),
        None => int(0),
    }
}

/// `GetItemComponentPieceValue(oItem)`: aliases `GetGoldPieceValue`: the
/// item's piece value, 0 for a plot item.
fn get_item_component_piece_value(w: &mut World, c: ActionCall<'_>) -> R {
    int(item_operand(w, &c).map_or(0, |i| w.item_piece_value(i)))
}

/// `GetChemicals(oTarget)`: the party's chemicals.
fn get_chemicals(w: &mut World, c: ActionCall<'_>) -> R {
    match party_operand(w, &c) {
        Some(_) => int(w.craft_piece_count(CraftPiece::Chemicals)),
        None => int(0),
    }
}

/// `GetChemicalPieceValue(oItem)`: the item's piece value divided by 20.
fn get_chemical_piece_value(w: &mut World, c: ActionCall<'_>) -> R {
    int(item_operand(w, &c).map_or(0, |i| w.item_piece_value(i) / 20))
}

/// `ShowChemicalUpgradeScreen(oCharacter)`: asks for the lab station: the
/// upgrade screen at [`CraftStation::LabStation`], upgrading off, no override
/// table. `oCharacter` is stored with the screen; skills use the best
/// party value. A call while a screen is open changes nothing (counted).
fn show_chemical_upgrade_screen(w: &mut World, c: ActionCall<'_>) -> R {
    let character = match c.args.first() {
        Some(HostValue::Object(o)) => match objects::decode(*o) {
            Some(ScriptObject::Entity(e)) if w.contains(e) => Some(e),
            _ => None,
        },
        _ => None,
    };
    let _ = w.upgrade_request_screen_mode(
        None,
        ScreenMode {
            station: CraftStation::LabStation,
            creation_disabled: false,
            upgrade_disabled: true,
            override_table: None,
            character,
        },
    );
    Ok(HostValue::Void)
}

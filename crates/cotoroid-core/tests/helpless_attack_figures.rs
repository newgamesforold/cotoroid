// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A helpless creature's positive Dexterity does not reach
//! its attack rolls. The ranged figure on the character sheet and the item
//! comparison of the playtest queries use the rule combat uses
//! (`DerivedValues::attack_dexterity`). Synthetic module only.

use crate::interact_common;
use crate::items_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::items::slots;
use cotoroid_formats::twoda::TwoDa;

use interact_common::{idle, load, player};
use items_common::*;
use scripts_common::{E, call, d};

/// A world with the blaster in the player's pack; Dexterity `dex`; stunned
/// (helpless) when `stunned`.
fn world(dex: i32, stunned: bool) -> World {
    let mut m = items_module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("n0".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    if stunned {
        m.script(
            "syn_load",
            vec![d(
                "ApplyEffectToObject",
                vec![
                    E::I(2),
                    call("EffectStunned", vec![]),
                    call("GetFirstPC", vec![]),
                    E::F(0.0),
                ],
            )],
        );
        m.on_module_load("syn_load");
    }
    let mut w = load(&m);
    idle(&mut w, 2);
    w.create_item_on("syn_blaster", player(), 1).expect("item");
    assert!(w.test_edit_sheet(player(), |s| s.abilities.dexterity = dex));
    w
}

fn ranged_figure(w: &World) -> i32 {
    w.character_sheet_view(player())
        .expect("sheet")
        .ranged_attack_bonus
}

fn blaster_comparison(w: &World) -> i32 {
    let item = w
        .inventory_of(player())
        .iter()
        .copied()
        .find(|id| w.item(*id).is_some_and(|i| i.base_item == BLASTER))
        .expect("blaster");
    let options = w.item_options_view(player(), item).expect("options");
    options
        .equipment
        .iter()
        .find(|o| o.slot == slots::RIGHT_WEAPON)
        .and_then(|o| o.comparison)
        .expect("comparison")
}

#[test]
fn the_ranged_figure_of_a_helpless_creature_drops_a_positive_dexterity() {
    // Dexterity 18 is +4; helpless keeps at most 0 of it.
    let free = ranged_figure(&world(18, false));
    let held = ranged_figure(&world(18, true));
    assert_eq!(free - held, 4, "free {free}, helpless {held}");
    // A negative Dexterity (8 is -1) is kept.
    assert_eq!(
        ranged_figure(&world(8, false)),
        ranged_figure(&world(8, true))
    );
}

#[test]
fn the_item_comparison_of_a_helpless_creature_drops_a_positive_dexterity() {
    // The blaster's attack figure uses Dexterity, the empty hand's Strength.
    // Helpless at Dexterity 18 equals an unhelpless creature with Dexterity
    // 10 (a modifier of 0).
    assert_eq!(
        blaster_comparison(&world(18, true)),
        blaster_comparison(&world(10, false))
    );
    assert_ne!(
        blaster_comparison(&world(18, false)),
        blaster_comparison(&world(10, false))
    );
}

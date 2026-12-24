// SPDX-License-Identifier: GPL-3.0-or-later

//! What using an item does to the user (`World::item_use_preview`): a stim
//! with two ability boosts and a speed boost for a time, a heal, an item
//! that is not usable, a hostile one, an unknown id, and a world that is
//! byte for byte the same after the query. Synthetic content only.

use crate::combat_common;
use crate::scripts_common;
use crate::use_common;

use cotoroid_core::World;
use cotoroid_core::world_save::state_hash;
use cotoroid_protocol::ItemId;

use combat_common::player;
use scripts_common::{E, TestModule, call, d};
use use_common::*;

/// Spell 3: an item power like the medpac whose impact script is the stim.
const STIM: i32 = 3;

fn spells_with_stim() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "label",
            "name",
            "forcepoints",
            "masterspell",
            "usertype",
            "iconresref",
            "category",
            "maxcr",
            "range",
            "impactscript",
            "conjtime",
            "casttime",
            "catchtime",
            "conjanim",
            "hostilesetting",
        ],
        &[
            &[
                "Zap", "50", "5", "****", "1", "ip0", "0x1101", "3", "M", "syn_zap", "170", "1330",
                "0", "hand", "1",
            ],
            &[
                "ItemMed", "51", "0", "****", "4", "ip1", "0x1408", "3", "T", "syn_heal", "170",
                "1330", "0", "hand", "0",
            ],
            &[
                "ItemNade", "52", "0", "****", "4", "ip2", "0x1101", "3", "L", "syn_nade", "170",
                "1330", "0", "throw", "1",
            ],
            &[
                "ItemStim", "53", "0", "****", "4", "ip3", "0x1408", "3", "T", "syn_stim", "170",
                "1330", "0", "hand", "0",
            ],
        ],
    )
    .to_binary()
    .expect("2da")
}

fn timed(effect: E, seconds: f32) -> scripts_common::St {
    d(
        "ApplyEffectToObject",
        vec![E::I(1), effect, target(), E::F(seconds)],
    )
}

fn stim_module() -> TestModule {
    let mut m = module();
    m.file("spells.2da", spells_with_stim());
    m.script(
        "syn_stim",
        vec![
            timed(call("EffectAbilityIncrease", vec![E::I(0), E::I(4)]), 120.0),
            timed(call("EffectAbilityIncrease", vec![E::I(1), E::I(4)]), 120.0),
            timed(call("EffectMovementSpeedIncrease", vec![E::I(20)]), 120.0),
        ],
    );
    m
}

fn hash(world: &World) -> String {
    state_hash(world, None).expect("hash")
}

#[test]
fn a_stim_lists_its_boosts_with_their_duration() {
    let m = stim_module();
    let mut world = load(&m);
    let item = give(&mut world, STIM, 1, 0);
    let lines = world.item_use_preview(item);
    assert_eq!(
        lines,
        vec![
            "Strength +4 for 120 s".to_owned(),
            "Dexterity +4 for 120 s".to_owned(),
            "Movement speed +20% for 120 s".to_owned(),
        ]
    );
}

#[test]
fn a_medpac_lists_its_heal() {
    let m = stim_module();
    let mut world = load(&m);
    let item = give(&mut world, MEDPAC, 3, 0);
    assert_eq!(world.item_use_preview(item), vec!["Heals 7 hit points"]);
}

#[test]
fn the_query_leaves_the_world_exactly_as_it_was() {
    let m = stim_module();
    let mut world = load(&m);
    let item = give(&mut world, STIM, 2, 0);
    let before = hash(&world);
    let first = world.item_use_preview(item);
    assert!(!first.is_empty());
    assert_eq!(hash(&world), before);
    assert_eq!(world.item(item).map(|i| i.stack_size), Some(2));
    assert!(world.effects_of(player()).is_empty());
    // The same again: deterministic.
    assert_eq!(world.item_use_preview(item), first);
}

#[test]
fn items_that_do_nothing_to_the_user_give_no_lines() {
    let m = stim_module();
    let mut world = load(&m);
    let before = hash(&world);
    // No activation power in the table.
    let unusable = give(&mut world, 99, 1, 0);
    assert!(world.item_use_preview(unusable).is_empty());
    // A hostile item power is thrown at others, not used on oneself.
    let nade = give(&mut world, GRENADE, 1, 0);
    assert!(world.item_use_preview(nade).is_empty());
    // An unknown id.
    assert!(world.item_use_preview(ItemId(987_654)).is_empty());
    assert_ne!(hash(&world), before, "the two gifts changed the world");
}

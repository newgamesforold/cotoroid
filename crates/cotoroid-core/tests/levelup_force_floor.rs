// SPDX-License-Identifier: GPL-3.0-or-later

//! The maximum Force points of a creature that holds
//! a Force-using class do not fall below its total character levels, for the
//! player and companions as for templates; a creature with no such class
//! keeps what it has. Synthetic tables (`alpha`: no Force die; `beta`: Force
//! die 6). No game content.

use crate::combat_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{AbilityScores, LoadOptions, PlayerSpec, World, load_module_with_player};

use combat_common::{module, player};

/// A player of `class` at `levels` levels with `stored` maximum Force points.
fn world(class: &str, levels: i16, stored: i32) -> World {
    let m = module();
    let mut world = load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        0,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            classes: vec![class.parse().expect("class")],
            appearance: Some(0),
            abilities: Some(AbilityScores::from_array([10, 10, 12, 10, 10, 10])),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world;
    for _ in 0..2 {
        world.step(&[]);
    }
    assert!(world.test_edit_sheet(player(), |s| {
        s.classes[0].level = levels;
        s.max_force_points = stored;
    }));
    world
}

fn max_fp(world: &World) -> i32 {
    world.derived(player()).expect("derived").max_force_points
}

#[test]
fn a_force_user_is_floored_at_its_total_levels() {
    // Stored 2 over 5 levels of a Force class: at least 5.
    assert_eq!(max_fp(&world("beta:1", 5, 2)), 5);
    // A stored 0 is no recorded pool (a fixture, a droid) and stays 0.
    assert_eq!(max_fp(&world("beta:1", 4, 0)), 0);
}

#[test]
fn a_force_user_above_its_levels_keeps_its_maximum() {
    assert_eq!(max_fp(&world("beta:1", 3, 20)), 20);
}

#[test]
fn a_creature_with_no_force_class_keeps_what_it_has() {
    assert_eq!(max_fp(&world("alpha:1", 5, 2)), 2);
    assert_eq!(max_fp(&world("alpha:1", 5, 0)), 0);
}

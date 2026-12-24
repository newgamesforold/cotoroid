// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II's engine keeps the main character's level in a global number for
//! the scripts (ADR-0027 amendment 49). No game content.

use cotoroid_core::{LevelUpPolicy, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::GameId;

use crate::combat_common::{self, idle, num};
use crate::k2_balance::enter;
use crate::scripts_common::{E, TestModule, d, s};

const LEVEL: &str = "g_pc_level";

/// The combat module with the global number, whose load script puts the
/// creature's template on the party table as companion 2.
fn module() -> TestModule {
    let mut m = combat_common::module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("G_PC_LEVEL".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().unwrap());
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    m.set("syn_c.utc", "ClassList", Value::List(vec![class]));
    m.set("syn_c.utc", "Experience", Value::Int(0));
    m.script(
        "lv_load",
        vec![d("AddAvailableNPCByTemplate", vec![E::I(2), s("syn_c")])],
    );
    m.on_module_load("lv_load");
    m
}

fn level(w: &World) -> i32 {
    w.sheet(w.player().unwrap()).unwrap().hit_dice()
}

/// Experience for the creature who plays, given on the next tick.
fn give(w: &mut World, amount: i32) {
    w.force_experience(w.tick().0 + 1, w.player().unwrap(), amount);
    idle(w, 2);
}

#[test]
fn a_new_game_starts_with_the_players_level() {
    for start in [1, 3] {
        let w = enter(&module(), GameId::K2, start);
        assert_eq!(num(&w, LEVEL), Some(i8::try_from(start).unwrap()));
    }
}

#[test]
fn the_number_follows_the_levels_that_are_taken() {
    let mut w = enter(&module(), GameId::K2, 1);
    w.set_level_up_policy(LevelUpPolicy::Manual);
    give(&mut w, 3000);
    assert!(w.pending_level(w.player().unwrap()).is_some());
    assert_eq!(num(&w, LEVEL), Some(1), "a level that waits does not count");
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    idle(&mut w, 2);
    assert_eq!(level(&w), 3);
    assert_eq!(num(&w, LEVEL), Some(3));
}

#[test]
fn a_companion_who_plays_in_the_main_characters_place_does_not_change_it() {
    let mut w = enter(&module(), GameId::K2, 1);
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    idle(&mut w, 2);
    let pc = w.player().unwrap();
    assert!(w.party_switch_character(2));
    idle(&mut w, 2);
    assert_ne!(w.player(), Some(pc), "the companion plays");
    let before = level(&w);
    give(&mut w, 10_000);
    assert!(level(&w) > before, "the companion took a level");
    assert_eq!(num(&w, LEVEL), Some(1));
}

#[test]
fn kotor_i_keeps_no_level() {
    let mut w = enter(&module(), GameId::K1, 1);
    w.set_level_up_policy(LevelUpPolicy::Automatic);
    give(&mut w, 3000);
    assert_eq!(level(&w), 3);
    assert_eq!(num(&w, LEVEL), Some(0));
}

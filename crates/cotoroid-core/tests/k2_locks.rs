// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II's locks have a grade that sets their difficulty (ADR-0030
//! amendments 24 and 26). No game content.

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreCommand, Difficulty};
use cotoroid_resources::GameId;

use crate::combat_common::{cmd, player};
use crate::interact_common::door;
use crate::k2_balance::enter;
use crate::use_common::{locked_door, module};

/// A world whose door has `OpenLockDC` `own` and the grade.
fn graded(game: GameId, level: u32, own: u8, grade: u8, modifier: i8) -> World {
    let mut m = module();
    locked_door(&mut m);
    m.set("syn_d.utd", "OpenLockDC", Value::Byte(own));
    m.set("syn_d.utd", "OpenLockDiff", Value::Byte(grade));
    m.set("syn_d.utd", "OpenLockDiffMod", Value::Char(modifier));
    enter(&m, game, level)
}

fn dc(game: GameId, level: u32, grade: u8, modifier: i8) -> i32 {
    graded(game, level, 28, grade, modifier).unlock_dc(door())
}

fn set(w: &mut World, difficulty: Difficulty) {
    w.step(&[cmd(900, CoreCommand::SetDifficulty { difficulty })]);
    assert_eq!(w.difficulty(), difficulty);
}

#[test]
fn a_lock_is_as_hard_as_its_grade_says() {
    for level in [1, 6] {
        let l = i32::try_from(level).unwrap();
        for grade in 0..=2 {
            assert_eq!(dc(GameId::K2, level, grade, 0), 21, "grade {grade}");
            assert_eq!(dc(GameId::K2, level, grade, 3), 24, "the modifier, once");
        }
        assert_eq!(dc(GameId::K2, level, 3, 0), 28 + l);
        assert_eq!(dc(GameId::K2, level, 4, 3), 28, "grade 4 keeps its own");
    }
    assert_eq!(dc(GameId::K1, 6, 1, 3), 28, "KotOR I has no grades");
}

#[test]
fn the_difficulty_setting_moves_a_graded_lock_by_five() {
    for (own, grade, easy, difficult) in [(28, 1, 16, 26), (28, 3, 29, 39), (36, 4, 31, 41)] {
        let mut w = graded(GameId::K2, 6, own, grade, 0);
        set(&mut w, Difficulty::Easy);
        assert_eq!(w.unlock_dc(door()), easy);
        set(&mut w, Difficulty::Difficult);
        assert_eq!(w.unlock_dc(door()), difficult);
    }
    let mut w = graded(GameId::K2, 6, 1, 4, 0);
    set(&mut w, Difficulty::Easy);
    assert_eq!(w.unlock_dc(door()), 0, "never below zero");
    let mut w = graded(GameId::K1, 6, 28, 1, 0);
    set(&mut w, Difficulty::Easy);
    assert_eq!(w.unlock_dc(door()), 28, "KotOR I's do not move");
}

#[test]
fn a_lock_keeps_the_level_it_was_met_at() {
    let mut w = graded(GameId::K2, 6, 28, 3, 0);
    assert_eq!(w.lock_info(door()).unwrap().met_at, Some(6));
    w.test_edit_sheet(player(), |s| s.classes[0].level = 9);
    assert_eq!(w.unlock_dc(door()), 34);
    let w = graded(GameId::K2, 6, 28, 2, 0);
    assert_eq!(w.lock_info(door()).unwrap().met_at, None, "grade 3 alone");
}

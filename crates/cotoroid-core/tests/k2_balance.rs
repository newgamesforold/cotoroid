// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! KotOR II's creature balance (`autobalance.2da`, `specs/creature.md`
//! section 12): a creature of a multiplier set grows with the
//! main character's level when it is met, and stays as it was met. Synthetic
//! module and tables only; the numbers of the table are invented.

use crate::combat_common;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_resources::{GameId, ResourceManager};
use cotoroid_save::native::NativeSave;

use crate::scripts_common::TestModule;
use combat_common::{attack, cmd, creature, module, player, queued, until_end};
use cotoroid_protocol::QueueMode;

fn table() -> Vec<u8> {
    cotoroid_rules::testing::table(
        &[
            "name",
            "vpmult",
            "tohitmult",
            "armormult",
            "damagemult",
            "savemult",
            "crmod",
            "levelmult",
        ],
        &[
            &["None", "0.0", "0.0", "0.0", "0.0", "0.0", "0", "0.0"],
            &["One", "0.65", "0.9", "0.6", "0.5", "0.8", "-1", "0.75"],
            &["Two", "0.0", "0.0", "0.0", "0.0", "0.0", "0", "0.0"],
            &["Three", "1.0", "1.0", "0.5", "0.5", "0.5", "0", "1.0"],
        ],
    )
    .to_binary()
    .expect("2da")
}

/// The combat module whose creature (20 hit points, Constitution 14) is of
/// multiplier set `set`.
fn balanced(set: u8) -> TestModule {
    let mut m = module();
    m.file("autobalance.2da", table());
    m.set("syn_c.utc", "MultiplierSet", Value::Byte(set));
    m.set("syn_c.utc", "Con", Value::Byte(14));
    m
}

/// The same module, whose creature's template has no `MultiplierSet` field.
fn without_a_set() -> TestModule {
    let mut m = module();
    m.file("autobalance.2da", table());
    m.set("syn_c.utc", "Con", Value::Byte(14));
    m
}

fn manager(m: &TestModule, game: GameId) -> ResourceManager {
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    manager
}

/// The module entered by a player of level `level`.
pub fn enter(m: &TestModule, game: GameId, level: u32) -> World {
    load_module_with_player(
        &manager(m, game),
        SYNTHETIC_MODULE,
        3,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &PlayerSpec {
            classes: vec![format!("Alpha:{level}").parse().expect("a class")],
            appearance: Some(0),
            ..PlayerSpec::default()
        },
    )
    .expect("loads")
    .world
}

#[test]
fn a_creature_of_a_set_grows_with_the_players_level() {
    let plain = enter(&balanced(0), GameId::K2, 6);
    let grown = enter(&balanced(1), GameId::K2, 6);
    let id = creature();
    let (p, g) = (plain.derived(id).unwrap(), grown.derived(id).unwrap());
    let dice = plain.sheet(id).unwrap().hit_dice();

    // Level 6: hit points x trunc(1 + 0.65 * 4) = 3, levels + trunc(4.5) - 1.
    assert_eq!(plain.sheet(id).unwrap().balance, None);
    assert_eq!(p.max_hit_points, 20 + 2 * dice);
    assert_eq!(grown.sheet(id).unwrap().effective_level(), dice + 3);
    assert_eq!(g.max_hit_points, 3 * 20 + 2 * (dice + 3));
    assert_eq!(
        grown.sheet(id).unwrap().hit_points,
        g.max_hit_points,
        "it starts unhurt"
    );
    assert_eq!(grown.sheet(id).unwrap().hit_dice(), dice, "no class level");

    // Attack + trunc(5.4), defence + trunc(3.6), saves + trunc(4.8).
    let (pv, gv) = (&p.values, &g.values);
    assert_eq!(gv.base_attack_bonus - pv.base_attack_bonus, 5);
    assert_eq!(gv.defence.total() - pv.defence.total(), 3);
    for (a, b) in [
        (&gv.fortitude, &pv.fortitude),
        (&gv.reflex, &pv.reflex),
        (&gv.will, &pv.will),
    ] {
        assert_eq!(a.total() - b.total(), 4);
    }
}

#[test]
fn a_template_without_the_field_is_of_set_three_in_kotor_two_alone() {
    let id = creature();
    let bare = enter(&without_a_set(), GameId::K2, 6);
    let three = enter(&balanced(3), GameId::K2, 6);
    let zero = enter(&balanced(0), GameId::K2, 6);

    let balance = bare.sheet(id).unwrap().balance.expect("balanced");
    assert_eq!((balance.set, balance.level), (3, 6));
    assert_eq!(
        bare.sheet(id).unwrap().balance,
        three.sheet(id).unwrap().balance
    );
    assert_eq!(bare.derived(id), three.derived(id));
    assert_eq!(
        bare.sheet(id).unwrap().hit_points,
        three.sheet(id).unwrap().hit_points
    );

    assert_eq!(zero.sheet(id).unwrap().balance, None, "a set of 0 is said");
    assert!(bare.derived(id).unwrap().max_hit_points > zero.derived(id).unwrap().max_hit_points);

    // The player's own sheet names no set either.
    assert_eq!(bare.sheet(player()).unwrap().balance, None);
    // KotOR I has no sets.
    let k1 = enter(&without_a_set(), GameId::K1, 6);
    assert_eq!(k1.sheet(id).unwrap().balance, None);
    assert_eq!(
        k1.derived(id),
        enter(&balanced(0), GameId::K1, 6).derived(id)
    );
}

#[test]
fn a_creature_without_the_field_pays_by_the_level_it_was_met_at() {
    // Row 1 of `xptable` is 20, 40, 80 for ratings 0 to 2. Set 3 pays by the
    // level 1 the creature is met at; the template's own rating is 2.
    assert_eq!(gained_in(&without_a_set(), GameId::K2, 1, false), 40);
    assert_eq!(gained_in(&without_a_set(), GameId::K1, 1, false), 80);
}

#[test]
fn the_level_is_the_players_when_the_creature_is_met() {
    let hp = |level| {
        let w = enter(&balanced(1), GameId::K2, level);
        w.derived(creature()).unwrap().max_hit_points
    };
    // Factor 1 at levels 1 to 3, 2 at 4 and 5; Constitution follows the
    // effective level, a level lower at level 1.
    let dice = enter(&balanced(1), GameId::K2, 1)
        .sheet(creature())
        .unwrap()
        .hit_dice();
    assert_eq!(hp(1), 20 + 2 * (dice - 1).max(0));
    assert_eq!(hp(2), 20 + 2 * dice);
    assert_eq!(hp(4), 2 * 20 + 2 * (dice + 2));
    // Met once: the player's later levels change nothing.
    let mut w = enter(&balanced(1), GameId::K2, 2);
    let before = w.derived(creature()).unwrap().max_hit_points;
    w.test_edit_sheet(player(), |s| s.progression.experience = 15_000);
    w.apply(&[]);
    assert_eq!(w.derived(creature()).unwrap().max_hit_points, before);
}

#[test]
fn neither_kotor_i_nor_the_player_is_balanced() {
    let k1 = enter(&balanced(1), GameId::K1, 6);
    let id = creature();
    assert_eq!(k1.sheet(id).unwrap().balance, None);
    assert_eq!(
        k1.derived(id).unwrap(),
        enter(&balanced(0), GameId::K1, 6).derived(id).unwrap()
    );
    let k2 = enter(&balanced(1), GameId::K2, 6);
    assert_eq!(k2.sheet(player()).unwrap().balance, None);
}

#[test]
fn the_base_damage_is_multiplied_and_the_balance_survives_a_save() {
    let m = balanced(1);
    let w = enter(&m, GameId::K2, 6);
    let balance = w.sheet(creature()).unwrap().balance.expect("balanced");
    // trunc(1 + 0.5 * 5) = 3.
    assert_eq!((balance.level, balance.gives.damage_factor), (6, 3));
    // The preview of an attack shows it: unarmed 1d4 becomes 3 to 12.
    let range = |w: &World| {
        let p = w.attack_preview(creature(), player(), None);
        let d = p.expect("a preview").damage;
        (d.min, d.max)
    };
    let plain = range(&enter(&balanced(0), GameId::K2, 6));
    assert_eq!(plain, (1, 4));
    assert_eq!(range(&w), (3, 12));

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info).unwrap().to_bytes().unwrap();
    let save = NativeSave::parse(&bytes).unwrap();
    let mut manager = manager(&m, GameId::K2);
    let back = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    assert_eq!(back.sheet(creature()).unwrap().balance, Some(balance));
    assert_eq!(back.derived(creature()), w.derived(creature()));
}

/// What the player gains when the creature of rating 2 falls.
fn gained(game: GameId, set: u8, level: u32, mentor: bool) -> i32 {
    gained_in(&balanced(set), game, level, mentor)
}

/// [`gained`] in the module `m`.
fn gained_in(m: &TestModule, game: GameId, level: u32, mentor: bool) -> i32 {
    let mut w = enter(m, game, level);
    let of = |w: &World| w.sheet(player()).unwrap().progression.experience;
    w.test_edit_sheet(creature(), |s| {
        s.progression.challenge_rating = 200;
        s.hit_points = 1;
    });
    if mentor {
        // The player stands in for the companion who holds the feat.
        w.test_edit_sheet(player(), |s| s.progression.feats.push(202));
    }
    let before = of(&w);
    // One blow that hits for what is left of it.
    w.force_combat_rolls(&[19, 4]);
    let (events, _) = w.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).expect("accepted");
    until_end(&mut w, action, 400);
    assert_eq!(w.sheet(creature()).unwrap().hit_points, 0, "it fell");
    of(&w) - before
}

#[test]
fn a_balanced_creature_pays_by_the_level_it_was_met_at() {
    // `xptable` row 1 is 20, 40, 80 for ratings 0 to 2. Set 1 takes 1 off the
    // level: rating 0 at level 1, whatever the template says.
    assert_eq!(gained(GameId::K2, 1, 1, false), 20);
    assert_eq!(gained(GameId::K2, 0, 1, false), 80, "no set: the template");
    assert_eq!(gained(GameId::K1, 1, 1, false), 80, "KotOR I: the template");
}

#[test]
fn a_mentor_in_the_party_raises_what_the_player_earns() {
    // 80 and 3 per cent is 82.4: a fraction counts as a whole point.
    assert_eq!(gained(GameId::K2, 0, 1, true), 83);
    // Row 2 column 1 is 30: 30.9.
    assert_eq!(gained(GameId::K2, 1, 2, true), 31);
    assert_eq!(gained(GameId::K1, 0, 1, true), 80, "not a feat of KotOR I");
}

#[test]
fn a_member_of_the_party_has_its_templates_values() {
    let mut w = enter(&balanced(1), GameId::K2, 6);
    let plain = enter(&balanced(0), GameId::K2, 6);
    let id = creature();
    let grown = w.derived(id).unwrap();
    assert!(grown.max_hit_points > plain.derived(id).unwrap().max_hit_points);

    w.party_add_member(0, id).expect("joins");
    assert_eq!(w.derived(id), plain.derived(id), "joining takes it off");
    assert_eq!(
        w.sheet(id).unwrap().hit_points,
        plain.sheet(id).unwrap().hit_points
    );
    let kept = w.sheet(id).unwrap().balance.expect("kept for later");
    assert_eq!((kept.level, kept.suspended), (6, true));

    w.party_remove_member(0).expect("leaves");
    assert_eq!(w.derived(id), Some(grown), "leaving gives it back");
}

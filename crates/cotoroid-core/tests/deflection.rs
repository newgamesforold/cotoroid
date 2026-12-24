// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Who may deflect a blaster bolt and what is
//! added to the roll. The roll is tested in `combat::resolve`, the facing in
//! `effects::deflect`. Synthetic tables and module; no game content.

use crate::combat_common;
use crate::items_common;

use cotoroid_core::combat::WeaponProfile;
use cotoroid_core::effects::StateKind;
use cotoroid_core::items::slots;
use cotoroid_core::{ClassEntry, EffectKind, World};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EffectDuration, Facing, PreviewTermKind, WeaponSource};
use cotoroid_resources::GameId;

use combat_common::{creature, load, player};
use items_common::{baseitems_table, equip_entry, items_module, tag_of, uti};

const JEDI_DEFENSE: u16 = 55;
const ADVANCED: u16 = 1;
const MASTER: u16 = 24;
const LIGHTSABER: i32 = 8;

fn feat_entry(n: u16) -> Struct {
    let mut s = Struct::new(0);
    s.push("Feat", Value::Word(n));
    s
}

/// A world where the creature holds `base_item` and `feats`, and it and the
/// player face each other.
fn world(base_item: i32, feats: &[u16]) -> World {
    let mut m = items_module();
    // Rows 6 to 8, so that the lightsaber's row exists.
    let mut table = baseitems_table();
    for label in ["syn_a", "syn_b", "syn_saber"] {
        let cells = [label, "0x10", "1", "0", "1", "8", "2", "2", "1"];
        table.push_row(cells.iter().map(|c| Some((*c).to_owned())).collect());
    }
    m.file("baseitems.2da", table.to_binary().unwrap());
    m.file(
        "syn_held.uti",
        uti(
            "syn_held",
            vec![
                ("BaseItem", Value::Int(base_item)),
                ("Tag", tag_of("syn_held")),
            ],
        ),
    );
    m.set(
        "syn_c.utc",
        "Equip_ItemList",
        Value::List(vec![equip_entry(
            slots::flag(slots::RIGHT_WEAPON),
            "syn_held",
        )]),
    );
    m.set(
        "syn_c.utc",
        "FeatList",
        Value::List(feats.iter().map(|f| feat_entry(*f)).collect()),
    );
    for field in ["MaxHitPoints", "CurrentHitPoints", "HitPoints"] {
        m.set("syn_c.utc", field, Value::Short(20));
    }
    // Hostile, so that the player can attack it.
    m.file("repute.2da", combat_common::repute());
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    let mut w = load(&m, 0);
    w.test_set_facing(creature(), Facing(0));
    w.test_set_facing(player(), Facing(32_768));
    w
}

fn may(w: &World) -> bool {
    w.attack_effects(player(), creature(), true)
        .deflection
        .is_some()
}

#[test]
fn a_saber_a_feat_and_a_facing_allow_an_attempt_on_a_ranged_attack_only() {
    let w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    assert!(may(&w));
    assert!(
        w.attack_effects(player(), creature(), false)
            .deflection
            .is_none(),
        "melee is never deflected"
    );
}

/// The Deflection terms of the player's preview against the creature.
fn preview_deflection_terms(w: &World) -> usize {
    w.attack_preview(player(), creature(), None)
        .expect("a preview")
        .terms
        .iter()
        .filter(|t| t.kind == PreviewTermKind::Deflection && t.source.is_none())
        .count()
}

fn blaster() -> WeaponProfile {
    WeaponProfile {
        source: WeaponSource::Test,
        dice: 1,
        sides: 8,
        damage_type: 4,
        threat: 3,
        multiplier: 3,
        ranged: true,
        range_mm: 15_000,
        gap_mm: None,
        base_factor: 1,
    }
}

#[test]
fn the_preview_names_the_deflection_roll_it_counts() {
    let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    w.set_test_weapon(player(), blaster());
    assert_eq!(
        preview_deflection_terms(&w),
        1,
        "a bolt the Jedi may deflect"
    );
    // No roll, no term: the preview only names what it counts.
    let mut w = world(LIGHTSABER, &[]);
    w.set_test_weapon(player(), blaster());
    assert_eq!(preview_deflection_terms(&w), 0, "no feat");
}

#[test]
fn each_missing_condition_denies_the_attempt() {
    assert!(!may(&world(LIGHTSABER, &[])), "no feat");
    assert!(!may(&world(1, &[JEDI_DEFENSE])), "not a lightsaber");

    let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    w.test_set_facing(player(), Facing(0));
    assert!(!may(&w), "shot from behind");

    let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    w.test_apply_effect(
        creature(),
        EffectKind::State(StateKind::Stunned),
        EffectDuration::Permanent,
        0,
        None,
    );
    assert!(!may(&w), "stunned");
}

#[test]
fn the_chain_adds_zero_three_or_six_and_the_highest_counts() {
    let base = world(LIGHTSABER, &[JEDI_DEFENSE]).deflection_bonus(creature());
    let of = |feats: &[u16]| world(LIGHTSABER, feats).deflection_bonus(creature()) - base;
    assert_eq!(of(&[ADVANCED]), 3);
    assert_eq!(of(&[MASTER]), 6);
    assert_eq!(of(&[JEDI_DEFENSE, ADVANCED, MASTER]), 6, "not added up");
}

#[test]
fn a_scripts_blaster_deflection_counts_in_kotor_two_only() {
    let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    let before = w.deflection_bonus(creature());
    w.test_apply_effect(
        creature(),
        EffectKind::BlasterDeflectionIncrease { percent: 40 },
        EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(w.deflection_bonus(creature()), before);
    assert_eq!(
        w.attack_effects(player(), creature(), true).miss_percent,
        0,
        "and is no percent chance"
    );
    w.set_game_for_test(cotoroid_resources::GameId::K2);
    assert_eq!(w.deflection_bonus(creature()), before + 40);
}

#[test]
fn assured_deflection_needs_what_the_roll_needs() {
    let give = |w: &mut World| {
        w.test_apply_effect(
            creature(),
            EffectKind::AssuredDeflection { returns: 0 },
            EffectDuration::Permanent,
            0,
            None,
        );
    };
    let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
    give(&mut w);
    let fx = w.attack_effects(player(), creature(), true);
    assert!(fx.deflected && fx.deflection.is_none(), "no roll is made");

    let mut w = world(1, &[JEDI_DEFENSE]);
    give(&mut w);
    assert!(!w.attack_effects(player(), creature(), true).deflected);
}

#[test]
fn assured_deflection_is_parried_for_a_zero_parameter_and_deflected_otherwise() {
    for (returns, hard) in [(0, false), (1, true)] {
        let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
        w.test_apply_effect(
            creature(),
            EffectKind::AssuredDeflection { returns },
            EffectDuration::Permanent,
            0,
            None,
        );
        let fx = w.attack_effects(player(), creature(), true);
        assert!(fx.deflected);
        assert_eq!(fx.deflected_hard, hard, "parameter {returns}");
    }
}

// ---- KotOR II ---------------------------------------------------------------

fn second_game(feats: &[u16]) -> World {
    let mut w = world(LIGHTSABER, feats);
    w.set_game_for_test(GameId::K2);
    w
}

#[test]
fn kotor_two_deflects_only_the_bolt_of_an_energy_weapon() {
    let terms = |game, damage_type| {
        let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
        w.set_game_for_test(game);
        w.set_test_weapon(
            player(),
            WeaponProfile {
                damage_type,
                ..blaster()
            },
        );
        preview_deflection_terms(&w)
    };
    const ENERGY: i32 = 4096;
    const ION: i32 = 2048;
    assert_eq!((terms(GameId::K2, ENERGY), terms(GameId::K2, ION)), (1, 0));
    assert_eq!((terms(GameId::K1, ENERGY), terms(GameId::K1, ION)), (1, 1));
}

#[test]
fn kotor_two_adds_the_weapon_masters_feat_by_the_levels_of_the_class() {
    const DEFLECT: u16 = 168;
    const WEAPON_MASTER: i32 = 11;
    let added = |game, levels: i16| {
        let of = |feats: &[u16]| {
            let mut w = world(LIGHTSABER, feats);
            w.set_game_for_test(game);
            assert!(w.test_edit_sheet(creature(), |s| {
                s.classes = vec![ClassEntry {
                    class: WEAPON_MASTER,
                    level: levels,
                }];
            }));
            w.deflection_bonus(creature())
        };
        of(&[JEDI_DEFENSE, DEFLECT]) - of(&[JEDI_DEFENSE])
    };
    assert_eq!([1, 2, 3, 5].map(|n| added(GameId::K2, n)), [1, 1, 2, 3]);
    assert_eq!(added(GameId::K1, 5), 0);
    // Without a level of the class the feat adds nothing.
    let with = second_game(&[JEDI_DEFENSE, DEFLECT]).deflection_bonus(creature());
    let without = second_game(&[JEDI_DEFENSE]).deflection_bonus(creature());
    assert_eq!(with, without);
}

#[test]
fn kotor_two_the_shooters_highest_precise_shot_comes_off_the_deflection() {
    let roll = |game, feats: &[i32]| {
        let mut w = world(LIGHTSABER, &[JEDI_DEFENSE]);
        w.set_game_for_test(game);
        assert!(w.test_edit_sheet(player(), |s| {
            s.progression.feats.extend_from_slice(feats);
        }));
        w.attack_effects(player(), creature(), true)
            .deflection
            .expect("a roll")
    };
    let open = roll(GameId::K2, &[]);
    assert_eq!(open - roll(GameId::K2, &[240]), 2);
    assert_eq!(open - roll(GameId::K2, &[240, 241, 242]), 6, "not added up");
    assert_eq!(open - roll(GameId::K2, &[240, 241, 242, 243, 244]), 10);
    assert_eq!(roll(GameId::K1, &[244]), roll(GameId::K1, &[]));
}

#[test]
fn a_lightsaber_in_the_world_gives_its_blade_model_and_no_other_weapon_does() {
    let with_classes = |held: i32| {
        let mut m = items_module();
        let cols = ["label", "equipableslots", "itemclass"];
        let mut table = TwoDa::new(cols.iter().map(|c| (*c).to_owned()).collect());
        for row in 0..=LIGHTSABER {
            let class = if row == LIGHTSABER {
                "SYN_Blade"
            } else {
                "syn_club"
            };
            let cells = [format!("syn_{row}"), "0x10".to_owned(), class.to_owned()];
            table.push_row(cells.into_iter().map(Some).collect());
        }
        m.file("baseitems.2da", table.to_binary().unwrap());
        m.file(
            "syn_held.uti",
            uti(
                "syn_held",
                vec![
                    ("BaseItem", Value::Int(held)),
                    ("ModelVariation", Value::Byte(4)),
                ],
            ),
        );
        m.set(
            "syn_c.utc",
            "Equip_ItemList",
            Value::List(vec![equip_entry(
                slots::flag(slots::RIGHT_WEAPON),
                "syn_held",
            )]),
        );
        load(&m, 0).lightsaber_model_present()
    };
    assert_eq!(with_classes(LIGHTSABER).as_deref(), Some("syn_blade_004"));
    assert_eq!(with_classes(2), None);
}

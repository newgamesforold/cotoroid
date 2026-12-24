// SPDX-License-Identifier: GPL-3.0-or-later

//! Through the core's derived view:
//! the helpless states, the defence stack and the clamps, on the synthetic
//! module. No game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::twoda::TwoDa;

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d};

const PERMANENT: i32 = 2;

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..10 {
        cat.push_row(vec![Some(format!("n{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m
}

fn with_load(mut m: TestModule, body: Vec<St>) -> TestModule {
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn eff(name: &'static str, args: Vec<i32>) -> E {
    call(name, args.into_iter().map(E::I).collect())
}

fn on_player(effect: E) -> St {
    d(
        "ApplyEffectToObject",
        vec![
            E::I(PERMANENT),
            effect,
            call("GetFirstPC", vec![]),
            E::F(0.0),
        ],
    )
}

fn world_with(effects: Vec<E>) -> World {
    let body = effects.into_iter().map(on_player).collect();
    let mut world = load(&with_load(base(), body), 0);
    idle(&mut world, 1);
    world
}

fn view(world: &World) -> cotoroid_core::Derived {
    world.derived(player()).expect("sheet")
}

#[test]
fn a_debilitating_state_costs_four_defence_and_positive_dexterity() {
    let plain = view(&world_with(vec![]));
    assert!(!plain.helpless);
    for state in [
        "EffectParalyze",
        "EffectStunned",
        "EffectDroidStun",
        "EffectSleep",
        "EffectHorrified",
        "EffectCutSceneParalyze",
        "EffectCutSceneStunned",
        "EffectCutSceneHorrified",
    ] {
        let held = view(&world_with(vec![eff(state, vec![])]));
        assert!(held.helpless, "{state}");
        let (p, h) = (&plain.values, &held.values);
        assert_eq!(h.defence.dexterity, p.defence.dexterity.min(0), "{state}");
        assert_eq!(h.defence.effects, p.defence.effects - 4, "{state}");
        assert_eq!(h.attack_dexterity, p.modifiers.dex.min(0), "{state}");
        assert_eq!(h.reflex.ability, p.reflex.ability.min(0), "{state}");
        assert_eq!(h.fortitude.ability, p.fortitude.ability, "{state}");
        assert_eq!(h.will.ability, p.will.ability, "{state}");
    }
}

#[test]
fn defence_stack_follows_the_five_categories() {
    let plain = view(&world_with(vec![])).values.defence;
    // Constructor argument 0: AC_DODGE_BONUS; 4: AC_DEFLECTION_BONUS. Dodge
    // sums with no cap; deflection takes its highest bonus.
    let world = world_with(vec![
        eff("EffectACIncrease", vec![7, 0]),
        eff("EffectACIncrease", vec![8, 0]),
        eff("EffectACIncrease", vec![2, 4]),
        eff("EffectACIncrease", vec![3, 4]),
    ]);
    let d = view(&world).values.defence;
    assert_eq!(d.effects, plain.effects + 15 + 3);
}

#[test]
fn ability_and_attack_nets_are_clamped() {
    let plain = view(&world_with(vec![])).values;
    let world = world_with(vec![
        eff("EffectAbilityIncrease", vec![0, 8]),
        eff("EffectAbilityIncrease", vec![0, 8]),
        eff("EffectAttackIncrease", vec![15]),
        eff("EffectAttackIncrease", vec![15]),
    ]);
    let v = view(&world).values;
    assert_eq!(v.abilities.str, plain.abilities.str + 10);
    assert_eq!(v.attack_effects, 20);
}

#[test]
fn ability_floor_is_three() {
    let world = world_with(vec![eff("EffectAbilityDecrease", vec![0, 30])]);
    let v = view(&world).values;
    assert!(v.abilities.str >= 3);
}

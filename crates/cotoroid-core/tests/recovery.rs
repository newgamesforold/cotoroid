// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery between fights.
//!
//! The evidence does not support an innate recovery rule yet, so these tests
//! pin the absence: a wounded creature that nobody touches keeps its hit
//! points and Force points, and `EffectRegenerate` is accepted by a script
//! and counted, not applied. A change to either shows up as a changed test
//! that names the id. No game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_formats::gff::{Struct, Value};
use cotoroid_formats::twoda::TwoDa;

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d, tag};

const INSTANT: i32 = 0;
const TEMPORARY: i32 = 1;

/// One minute of game time in ticks (60 ticks a second).
const MINUTE: u64 = 3_600;

/// The combat module with a script global `n0` and the creature's load
/// script `body`.
fn with_load(body: Vec<St>) -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("n0".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    force_class(&mut m, "syn_c.utc");
    m.set("syn_c.utc", "ForcePoints", Value::Short(10));
    m.set("syn_c.utc", "CurrentForce", Value::Short(4));
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn apply(duration: i32, effect: E, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(seconds)],
    )
}

fn creature_obj() -> E {
    tag("SYN_CREATURE")
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn damage(amount: i32, target: E) -> St {
    apply(
        INSTANT,
        call("EffectDamage", vec![E::I(amount)]),
        target,
        0.0,
    )
}

fn force(world: &cotoroid_core::World, id: cotoroid_protocol::EntityId) -> i32 {
    world.sheet(id).expect("sheet").force_points
}

#[test]
fn a_wounded_creature_outside_the_party_recovers_nothing_by_itself() {
    // Content: `regeneration.2da` has 0.0 hit points a step in and out of
    // combat. Since 69a the Force-point step (1.0 out of combat) is modelled
    // from that table (`tests/survival.rs`); this synthetic module has no
    // table, so nothing returns in ten minutes. A party member
    // recovers Force points by the base rule (`tests/survival.rs`).
    let mut world = load(
        &with_load(vec![damage(7, creature_obj()), damage(3, pc())]),
        0,
    );
    idle(&mut world, 2);
    let (c_hp, c_fp) = (hp(&world, creature()), force(&world, creature()));
    let p_hp = hp(&world, player());
    assert_eq!(c_hp, 13, "20 less 7");
    assert_eq!(c_fp, 4);
    idle(&mut world, 10 * MINUTE);
    assert_eq!(hp(&world, creature()), c_hp, "no hit-point recovery");
    assert_eq!(force(&world, creature()), c_fp, "no Force-point recovery");
    assert_eq!(hp(&world, player()), p_hp, "the player neither");
}

#[test]
fn effect_regenerate_heals_every_interval_for_its_duration() {
    // `EffectRegenerate(nAmount, fIntervalSeconds)` the
    // declaration's doc comment is the only rule. It heals its amount every
    // interval from the tick it arrives, never past the maximum, and ends with
    // its duration: 20 s at a 6 s interval is three heals of 2.
    let body = vec![
        damage(10, creature_obj()),
        apply(
            TEMPORARY,
            call("EffectRegenerate", vec![E::I(2), E::F(6.0)]),
            creature_obj(),
            20.0,
        ),
    ];
    let mut world = load(&with_load(body), 0);
    idle(&mut world, 2);
    assert_eq!(hp(&world, creature()), 10);
    assert_eq!(world.effects_of(creature()).len(), 1);
    idle(&mut world, 2 * MINUTE);
    assert_eq!(hp(&world, creature()), 16, "three heals of 2");
    assert!(world.effects_of(creature()).is_empty(), "it expired");
}

/// Gives the template one level of the synthetic Force class (row 1, Force
/// die 6), so the creature is a Force user and its Force points are kept
/// when the module settles them.
fn force_class(m: &mut TestModule, file: &str) {
    let mut class = Struct::new(0);
    class.push("Class", Value::Int(1));
    class.push("ClassLevel", Value::Short(1));
    m.set(file, "ClassList", Value::List(vec![class]));
}

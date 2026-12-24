// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Through the world: what a plot flag
//! refuses, the Defence of the hidden Haste and Slow states, entangle, and the
//! factor across a save. The arithmetic is tested in `effects::speed`.
//! Synthetic tables and module; no game content.

use crate::combat_common;

use cotoroid_core::{EffectKind, SavedEffects, World};
use cotoroid_protocol::{EffectDuration, EntityId};

use combat_common::{creature, load, module};

fn world() -> World {
    load(&module(), 0)
}

fn give(world: &mut World, id: EntityId, kind: EffectKind) -> Option<u64> {
    world.test_apply_effect(id, kind, EffectDuration::Permanent, 0, None)
}

fn dodge(world: &World, id: EntityId) -> i32 {
    world.derived(id).expect("derived").values.defence.effects
}

fn speed(world: &World, id: EntityId) -> i64 {
    world.derived(id).expect("derived").speed_percent
}

#[test]
fn a_plot_flag_refuses_a_speed_decrease() {
    let mut w = world();
    assert!(w.test_edit_sheet(creature(), |s| s.plot = true));
    assert_eq!(
        give(
            &mut w,
            creature(),
            EffectKind::SpeedDecrease { percent: 50 }
        ),
        None
    );
    assert_eq!(speed(&w, creature()), 100);
}

#[test]
fn haste_gives_four_dodge_and_slow_takes_two_by_the_sign_of_the_count() {
    let mut w = world();
    let plain = dodge(&w, creature());
    give(&mut w, creature(), EffectKind::Haste);
    assert_eq!(dodge(&w, creature()), plain + 4);
    give(&mut w, creature(), EffectKind::Haste);
    assert_eq!(dodge(&w, creature()), plain + 4, "one hidden state");
    assert_eq!(w.effect_extra_attacks(creature()), 1);
    give(&mut w, creature(), EffectKind::Slow);
    give(&mut w, creature(), EffectKind::Slow);
    assert_eq!(dodge(&w, creature()), plain, "they cancel");
    assert_eq!(speed(&w, creature()), 100);
    assert_eq!(w.effect_extra_attacks(creature()), 0);
    give(&mut w, creature(), EffectKind::Slow);
    assert_eq!(dodge(&w, creature()), plain - 2);
    assert_eq!(speed(&w, creature()), 50);
}

#[test]
fn neither_haste_nor_slow_takes_the_other_off_the_list() {
    let mut w = world();
    give(&mut w, creature(), EffectKind::Haste);
    give(&mut w, creature(), EffectKind::Slow);
    assert_eq!(w.effects_of(creature()).len(), 2);
}

#[test]
fn an_entangle_takes_four_dexterity_and_keeps_the_factor() {
    let mut w = world();
    let before = w.derived(creature()).expect("derived").values.modifiers.dex;
    give(&mut w, creature(), EffectKind::Entangle);
    let v = w.derived(creature()).expect("derived");
    assert_eq!(v.values.modifiers.dex, before - 2);
    assert_eq!(v.speed_percent, 100);
    assert_eq!(v.speed_percent, 100, "the factor is untouched");
}

#[test]
fn the_factor_survives_a_save_and_an_empty_one_writes_nothing() {
    let mut w = world();
    give(
        &mut w,
        creature(),
        EffectKind::SpeedDecrease { percent: 20 },
    );
    give(
        &mut w,
        creature(),
        EffectKind::SpeedDecrease { percent: 30 },
    );
    assert_eq!(speed(&w, creature()), 56);
    let saved = w.saved_effects();
    assert_eq!(saved.speed_factors, vec![(creature(), 560)]);
    assert_eq!(w.restore_effects(saved), 0);
    assert_eq!(speed(&w, creature()), 56, "not recomputed to 50");
    let text = serde_json::to_string(&SavedEffects::default()).unwrap();
    assert!(!text.contains("speed_factors"), "{text}");
}

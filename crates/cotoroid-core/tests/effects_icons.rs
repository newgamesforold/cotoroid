// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Effect icons (C8 of the effects-gaps audit, ADR-0026 amendment 20): `SetEffectIcon(eEffect,
//! nIcon)` keeps its number on the effect it wraps, so the HUD can show it; no rule reads it. The
//! snapshot's presentation view lists the icons (holder then id order); an effect with no icon
//! is not listed, and a list of such effects saves exactly as it did before the field existed.
//! Synthetic module and hand-assembled scripts; no game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::SavedEffects;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EffectDuration;

use combat_common::*;
use scripts_common::{E, St, TestModule, call, d, tag};

const TEMPORARY: i32 = 1;
const PERMANENT: i32 = 2;

fn base() -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for i in 0..4 {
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

fn apply(duration: i32, effect: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, tag("SYN_CREATURE"), E::F(seconds)],
    )
}

fn iconed(effect: E, icon: i32) -> E {
    call("SetEffectIcon", vec![effect, E::I(icon)])
}

fn haste() -> E {
    call("EffectHaste", vec![])
}

fn slow() -> E {
    call("EffectSlow", vec![])
}

#[test]
fn a_wrapped_effect_keeps_its_icon_and_the_snapshot_lists_it() {
    let body = vec![
        apply(TEMPORARY, iconed(haste(), 7), 2.0),
        apply(PERMANENT, iconed(slow(), 28), 0.0),
        apply(PERMANENT, haste(), 0.0),
    ];
    let mut world = load(&with_load(base(), body), 0);
    world.step(&[]);
    let c = creature();
    let list = world.effects_of(c);
    assert_eq!(
        list.iter().map(|e| e.icon).collect::<Vec<_>>(),
        vec![Some(7), Some(28), None]
    );
    let view = &world.snapshot().presentation.effect_icons;
    assert_eq!(view.len(), 2, "an effect with no icon is not listed");
    assert_eq!(
        (view[0].entity, view[0].icon, view[0].effect),
        (c, 7, list[0].id)
    );
    assert!(!view[0].permanent && view[0].expires.is_some());
    assert_eq!((view[1].icon, view[1].effect), (28, list[1].id));
    assert!(view[1].permanent && view[1].expires.is_none());
}

#[test]
fn the_innermost_icon_wins_and_a_link_gives_every_leaf_the_icon() {
    let body = vec![
        // An icon around an icon: the one nearer the effect.
        apply(PERMANENT, iconed(iconed(haste(), 3), 9), 0.0),
        // A link of two effects under one icon.
        apply(
            PERMANENT,
            iconed(call("EffectLinkEffects", vec![slow(), haste()]), 12),
            0.0,
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    world.step(&[]);
    let icons: Vec<_> = world
        .effects_of(creature())
        .iter()
        .map(|e| e.icon)
        .collect();
    assert_eq!(icons, vec![Some(3), Some(12), Some(12)]);
}

#[test]
fn an_icon_changes_nothing_in_play_and_an_iconless_list_saves_as_before() {
    let mut plain = load(&with_load(base(), vec![apply(PERMANENT, haste(), 0.0)]), 0);
    let mut with = load(
        &with_load(base(), vec![apply(PERMANENT, iconed(haste(), 5), 0.0)]),
        0,
    );
    plain.step(&[]);
    with.step(&[]);
    let c = creature();
    assert_eq!(with.derived(c), plain.derived(c));
    assert_eq!(with.sheet(c), plain.sheet(c));
    assert_eq!(with.effects_of(c)[0].duration, EffectDuration::Permanent);
    // The saved form has no `icon` key unless an icon was given, and reads back.
    let plain_json = serde_json::to_string(&plain.saved_effects()).unwrap();
    assert!(!plain_json.contains("icon"), "{plain_json}");
    assert!(plain.snapshot().presentation.effect_icons.is_empty());
    let with_saved = with.saved_effects();
    let with_json = serde_json::to_string(&with_saved).unwrap();
    assert!(with_json.contains("\"icon\":5"), "{with_json}");
    let back: SavedEffects = serde_json::from_str(&with_json).unwrap();
    assert_eq!(back, with_saved);
    // A save from before the field (no key) still reads, as no icon.
    let old: SavedEffects = serde_json::from_str(&plain_json).unwrap();
    assert_eq!(old, plain.saved_effects());
}

// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The look of a force shield (C7 of the effects-gaps audit): an `EffectForceShield` shows the
//! `visualeffects.2da` row its `forceshields.2da` row names (`visualeffectdef`), for as long as
//! the shield lasts. The look is the existing `VisualEffectOnObject` event naming the shield as
//! `kept`, sent right after its `EffectApplied`, and the snapshot lists it for a restore. A row
//! that names no look, and an effect that is not a shield, show nothing. Synthetic module and
//! hand-assembled scripts; no game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::effects::remaining::{ShieldRow, ShieldTable};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange};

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

fn shield(duration: i32, row: i32, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![
            E::I(duration),
            call("EffectForceShield", vec![E::I(row)]),
            tag("SYN_CREATURE"),
            E::F(seconds),
        ],
    )
}

fn table() -> ShieldTable {
    let row = |visual| ShieldRow {
        damage_flags: 6272,
        amount: 20,
        permanent: false,
        visual,
    };
    // Row 0 shows look 2040, row 1 none.
    ShieldTable::from_rows(vec![row(Some(2040)), row(None)])
}

/// The visual events: `(effect, target, permanent, ticks, kept)`.
type Look = (i32, EntityId, bool, u64, Option<u64>);

fn looks(events: &[CoreEvent]) -> Vec<Look> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change:
                    PresentationChange::VisualEffectOnObject {
                        effect,
                        entity,
                        permanent,
                        ticks,
                        kept,
                        ..
                    },
                ..
            } => Some((*effect, *entity, *permanent, *ticks, *kept)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_temporary_shield_shows_the_look_of_its_row_for_its_length() {
    let mut world = load(&with_load(base(), vec![shield(TEMPORARY, 0, 2.0)]), 0);
    world.set_shield_table(table());
    let first = world.step(&[]).0;
    let c = creature();
    let id = world.effects_of(c)[0].id;
    assert_eq!(looks(&first), vec![(2040, c, false, 120, Some(id))]);
    // The look follows the shield's own `EffectApplied`.
    let at = first
        .iter()
        .position(|e| matches!(e, CoreEvent::EffectApplied { effect, .. } if *effect == id))
        .expect("applied");
    assert!(matches!(
        first.get(at + 1),
        Some(CoreEvent::Presentation {
            change: PresentationChange::VisualEffectOnObject { kept: Some(k), .. },
            ..
        }) if *k == id
    ));
    // The snapshot lists it for a restore, with the time it has left.
    let kept = &world.snapshot().presentation.kept_visuals;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].entity, kept[0].effect, kept[0].kept),
        (c, 2040, id)
    );
    assert!(!kept[0].permanent && kept[0].beam.is_none());
    assert!(kept[0].expires.is_some());
}

#[test]
fn a_permanent_shield_is_permanent_and_its_end_is_the_effects_removal() {
    let mut world = load(&with_load(base(), vec![shield(PERMANENT, 0, 0.0)]), 0);
    world.set_shield_table(table());
    let first = world.step(&[]).0;
    let c = creature();
    let id = world.effects_of(c)[0].id;
    assert_eq!(looks(&first), vec![(2040, c, true, 0, Some(id))]);
    assert!(world.snapshot().presentation.kept_visuals[0].permanent);
    // A spent or removed shield leaves the list, and with it the look the snapshot names.
    assert_eq!(world.test_remove_effect(c, id), 1);
    assert!(world.snapshot().presentation.kept_visuals.is_empty());
}

#[test]
fn a_row_without_a_look_and_a_missing_table_show_nothing() {
    let mut blank = load(&with_load(base(), vec![shield(TEMPORARY, 1, 2.0)]), 0);
    blank.set_shield_table(table());
    let first = blank.step(&[]).0;
    assert!(looks(&first).is_empty());
    assert_eq!(
        blank.effects_of(creature()).len(),
        1,
        "the shield still applies"
    );
    assert!(blank.snapshot().presentation.kept_visuals.is_empty());
    // No table: the shield is refused and counted as before; no look either.
    let mut none = load(&with_load(base(), vec![shield(TEMPORARY, 0, 2.0)]), 0);
    let first = none.step(&[]).0;
    assert!(looks(&first).is_empty());
    assert!(none.effects_of(creature()).is_empty());
}

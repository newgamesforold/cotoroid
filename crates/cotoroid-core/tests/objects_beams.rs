// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `EffectBeam` through `ApplyEffectToObject` and `ApplyEffectAtLocation`
//! (ADR-0012 amendment 17) on the synthetic module with hand-assembled
//! scripts. Nothing here comes from game content.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_protocol::{CoreEvent, PresentationChange};
use perception_common::{PLAYER, SYN_CREATURE, load, module};
use scripts_common::{E, call, d, s};

fn presentation(events: &[CoreEvent]) -> Vec<PresentationChange> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation { change, .. } => Some(change.clone()),
            _ => None,
        })
        .collect()
}

fn beam(effect: i32, effector: E, part: i32, miss: i32) -> E {
    call(
        "EffectBeam",
        vec![E::I(effect), effector, E::I(part), E::I(miss)],
    )
}

/// The ids of the kept effects the temporary and the permanent beam below become
/// (the effect counter starts at 1 in this module).
const KEPT_TEMP: u64 = 1;
const KEPT_PERM: u64 = 2;

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn target() -> E {
    call("GetObjectByTag", vec![s("SYN_CREATURE")])
}

fn run_once(
    body: Vec<scripts_common::St>,
) -> (Vec<PresentationChange>, cotoroid_core::LoadedModule) {
    let mut m = module();
    m.script("t_make", body);
    m.on_module_load("t_make");
    let mut loaded = load(&m);
    let (events, _) = loaded.world.step(&[]);
    (presentation(&events), loaded)
}

#[test]
fn a_beam_on_a_target_is_a_presentation_event() {
    let (seen, _) = run_once(vec![
        // instant
        d(
            "ApplyEffectToObject",
            vec![E::I(0), beam(609, pc(), 1, 0), target()],
        ),
        // temporary 2 s, a miss
        d(
            "ApplyEffectToObject",
            vec![E::I(1), beam(613, pc(), 2, 1), target(), E::F(2.0)],
        ),
        // permanent
        d(
            "ApplyEffectToObject",
            vec![E::I(2), beam(614, pc(), 0, 0), target()],
        ),
    ]);
    let make = |effect, body_part, miss, permanent, ticks, kept| PresentationChange::Beam {
        effect,
        source: PLAYER,
        target: SYN_CREATURE,
        body_part,
        miss,
        permanent,
        ticks,
        kept,
        spell: None,
        creator: None,
    };
    assert_eq!(
        seen,
        vec![
            make(609, 1, false, false, 0, None),
            make(613, 2, true, false, 120, Some(KEPT_TEMP)),
            make(614, 0, false, true, 0, Some(KEPT_PERM)),
        ]
    );
}

#[test]
fn a_beam_linked_with_a_visual_effect_emits_both() {
    let (seen, _) = run_once(vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(0),
            call(
                "EffectLinkEffects",
                vec![
                    call("EffectVisualEffect", vec![E::I(1019)]),
                    beam(609, pc(), 1, 0),
                ],
            ),
            target(),
        ],
    )]);
    assert_eq!(seen.len(), 2);
    assert!(matches!(
        seen[0],
        PresentationChange::VisualEffectOnObject { effect: 1019, .. }
    ));
    assert!(matches!(
        seen[1],
        PresentationChange::Beam { effect: 609, .. }
    ));
}

#[test]
fn a_beam_with_no_live_effector_is_counted_and_not_shown() {
    let (seen, loaded) = run_once(vec![d(
        "ApplyEffectToObject",
        vec![E::I(0), beam(609, E::Invalid, 1, 0), target()],
    )]);
    assert!(seen.is_empty());
    assert_eq!(
        loaded.world.presentation_stats().count("beam_no_effector"),
        1
    );
    assert_eq!(loaded.world.presentation_stats().count("beam"), 0);
}

#[test]
fn a_beam_at_a_location_shows_nothing() {
    let (seen, loaded) = run_once(vec![d(
        "ApplyEffectAtLocation",
        vec![
            E::I(0),
            beam(609, pc(), 1, 0),
            call("Location", vec![E::V(1.0, 1.0, 0.0), E::F(0.0)]),
        ],
    )]);
    assert!(seen.is_empty());
    assert_eq!(loaded.world.presentation_stats().count("beam"), 0);
    assert_eq!(
        loaded.world.objects_stats().effect_at_location_other["EffectBeam"],
        1
    );
}

#[test]
fn a_beam_on_a_waypoint_is_counted_and_not_shown() {
    let (seen, loaded) = run_once(vec![d(
        "ApplyEffectToObject",
        vec![
            E::I(0),
            beam(609, pc(), 1, 0),
            call("GetObjectByTag", vec![s("SYN_WP")]),
        ],
    )]);
    assert!(seen.is_empty(), "{seen:?}");
    assert_eq!(
        loaded
            .world
            .presentation_stats()
            .count("beam_target_refused"),
        1
    );
    assert_eq!(loaded.world.presentation_stats().count("beam"), 0);
}

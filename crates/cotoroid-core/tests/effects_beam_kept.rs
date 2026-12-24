// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Kept beams (C4 of the effects-gaps audit, ADR-0026 amendment 19): an
//! `EffectBeam` applied as a temporary or permanent effect to a creature, a
//! placeable or a door (amendment 59) is an effect of kind `Beam` in its list (found, removed, expired, saved like any
//! other) with no effect on play; its look is the `Beam` event that names it as
//! `kept`, sent right after its `EffectApplied`. Instant beams stay
//! presentation only (ADR-0012 amendment 17). Synthetic
//! module and hand-assembled scripts; no game content.

use crate::combat_common;

use crate::scripts_common;

use cotoroid_core::world_save::{RestoreContext, RunOrigin, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, SavedEffects};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag, EntityId, PresentationChange,
};

use cotoroid_save::native::NativeSave;

use combat_common::*;
use scripts_common::{E, St, TestModule, act, call, d, tag};

const INSTANT: i32 = 0;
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

fn apply(duration: i32, effect: E, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(seconds)],
    )
}

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn beam(effect: i32, effector: E, part: i32, miss: i32) -> E {
    call(
        "EffectBeam",
        vec![E::I(effect), effector, E::I(part), E::I(miss)],
    )
}

/// The beams: `(effect, source, target, body_part, miss, permanent, ticks, kept)`.
type Look = (i32, EntityId, EntityId, i32, bool, bool, u64, Option<u64>);

fn beams(events: &[CoreEvent]) -> Vec<Look> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Presentation {
                change:
                    PresentationChange::Beam {
                        effect,
                        source,
                        target,
                        body_part,
                        miss,
                        permanent,
                        ticks,
                        kept,
                        ..
                    },
                ..
            } => Some((
                *effect, *source, *target, *body_part, *miss, *permanent, *ticks, *kept,
            )),
            _ => None,
        })
        .collect()
}

fn removed(events: &[CoreEvent]) -> Vec<(u64, u64, Tag, EffectEnd)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick,
                effect,
                kind,
                reason,
                ..
            } => Some((tick.0, *effect, *kind, *reason)),
            _ => None,
        })
        .collect()
}

fn not_applied(world: &cotoroid_core::World, key: &str) -> u64 {
    world
        .effect_stats()
        .not_applied
        .get(key)
        .copied()
        .unwrap_or(0)
}

#[test]
fn a_permanent_beam_on_a_creature_is_kept_named_by_its_look_and_removed_by_remove_effect() {
    let body = vec![
        apply(PERMANENT, beam(613, pc(), 2, 1), tag("SYN_CREATURE"), 0.0),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "RemoveEffect",
                    vec![
                        tag("SYN_CREATURE"),
                        call("GetFirstEffect", vec![tag("SYN_CREATURE")]),
                    ],
                )]),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let c = creature();
    let list = world.effects_of(c);
    assert_eq!(list.len(), 1);
    let id = list[0].id;
    assert_eq!(
        list[0].kind,
        EffectKind::Beam {
            vfx: 613,
            effector: player(),
            body_part: 2,
            miss: true
        }
    );
    assert_eq!(list[0].duration, EffectDuration::Permanent);
    // The look names the effect and follows its EffectApplied directly; it is
    // the only beam event (the script-side path stays quiet for a kept beam).
    assert_eq!(
        beams(&first),
        vec![(613, player(), c, 2, true, true, 0, Some(id))]
    );
    let at = first
        .iter()
        .position(|e| matches!(e, CoreEvent::EffectApplied { effect, kind: Tag::Beam, .. } if *effect == id))
        .expect("applied");
    assert!(matches!(
        first.get(at + 1),
        Some(CoreEvent::Presentation {
            change: PresentationChange::Beam { kept: Some(k), .. },
            ..
        }) if *k == id
    ));
    // The values: number, effector slot, body part, miss.
    let applied_values = first.iter().find_map(|e| match e {
        CoreEvent::EffectApplied {
            values,
            kind: Tag::Beam,
            ..
        } => Some(values.clone()),
        _ => None,
    });
    assert_eq!(
        applied_values,
        Some(vec![613, i32::try_from(player().index).unwrap(), 2, 1])
    );
    assert_eq!(world.effect_stats().applied.get("EffectBeam"), Some(&1));
    assert_eq!(not_applied(&world, "EffectBeam:presentation"), 0);

    // RemoveEffect at 0.5 s (tick 31) ends it.
    let later = idle(&mut world, 40);
    assert_eq!(
        removed(&later),
        vec![(31, id, Tag::Beam, EffectEnd::Removed)]
    );
    assert!(world.effects_of(c).is_empty());
}

#[test]
fn a_temporary_beam_expires_on_time_and_its_look_carries_its_length() {
    let body = vec![apply(
        TEMPORARY,
        beam(609, pc(), 1, 0),
        tag("SYN_CREATURE"),
        1.0,
    )];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let c = creature();
    let id = world.effects_of(c)[0].id;
    assert_eq!(world.effects_of(c)[0].expires, Some(61));
    assert_eq!(
        beams(&first),
        vec![(609, player(), c, 1, false, false, 60, Some(id))]
    );
    idle(&mut world, 59);
    let (events, _) = world.step(&[]);
    assert_eq!(
        removed(&events),
        vec![(61, id, Tag::Beam, EffectEnd::Expired)]
    );
}

#[test]
fn an_instant_beam_is_only_shown() {
    let body = vec![
        apply(INSTANT, beam(609, pc(), 1, 0), tag("SYN_CREATURE"), 0.0),
        apply(INSTANT, beam(614, pc(), 0, 0), tag("SYN_PLC"), 0.0),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let plc = world
        .scripts()
        .and_then(|s| s.tags.get("syn_plc"))
        .and_then(|v| v.first().copied())
        .unwrap();
    assert_eq!(
        beams(&first),
        vec![
            (609, player(), creature(), 1, false, false, 0, None),
            (614, player(), plc, 0, false, false, 0, None),
        ]
    );
    assert!(world.effects_of(creature()).is_empty());
    assert!(world.effects_of(plc).is_empty());
    assert!(world.snapshot().presentation.kept_visuals.is_empty());
}

#[test]
fn a_permanent_beam_between_two_objects_is_listed_again_after_a_save() {
    let m = with_load(
        base(),
        vec![apply(
            PERMANENT,
            beam(609, tag("SYN_DOOR"), 2, 0),
            tag("SYN_PLC"),
            0.0,
        )],
    );
    let mut world = load(&m, 0);
    let first = world.step(&[]).0;
    let by_tag = |t: &str| {
        world
            .scripts()
            .and_then(|s| s.tags.get(t))
            .and_then(|v| v.first().copied())
            .unwrap()
    };
    let (plc, door) = (by_tag("syn_plc"), by_tag("syn_door"));
    assert_eq!(world.effects_of(plc).len(), 1);
    let id = world.effects_of(plc)[0].id;
    assert_eq!(
        beams(&first),
        vec![(609, door, plc, 2, false, true, 0, Some(id))]
    );
    let shown = world.snapshot().presentation.kept_visuals.clone();
    assert_eq!(shown.len(), 1);
    assert_eq!((shown[0].entity, shown[0].kept), (plc, id));
    assert_eq!(shown[0].beam.expect("a beam").source, door);

    let bytes = save_world(
        &world,
        &SaveInfo {
            profile: "synthetic".into(),
            origin: RunOrigin::tool("start content"),
            driver: None,
            mod_set: None,
        },
    )
    .expect("saves")
    .to_bytes()
    .expect("writes");
    let mut manager = m.manager();
    let mut restored = restore_world(
        &NativeSave::parse(&bytes).expect("parses"),
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world;
    idle(&mut restored, 5);
    assert_eq!(restored.snapshot().presentation.kept_visuals, shown);
}

#[test]
fn a_kept_beam_with_no_live_effector_is_refused_and_counted() {
    let body = vec![apply(
        PERMANENT,
        beam(609, E::Invalid, 1, 0),
        tag("SYN_CREATURE"),
        0.0,
    )];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    assert!(beams(&first).is_empty());
    assert!(world.effects_of(creature()).is_empty());
    assert_eq!(
        not_applied(&world, "EffectBeam:presentation")
            + not_applied(&world, "EffectBeam:no_effector"),
        1
    );
}

#[test]
fn a_kept_beam_changes_nothing_in_play_and_is_listed_for_a_restore() {
    let plain = load(&with_load(base(), vec![]), 0);
    let body = vec![apply(
        TEMPORARY,
        beam(613, pc(), 2, 0),
        tag("SYN_CREATURE"),
        10.0,
    )];
    let mut with = load(&with_load(base(), body), 0);
    let mut plain = plain;
    idle(&mut plain, 2);
    idle(&mut with, 2);
    let c = creature();
    assert_eq!(with.effects_of(c).len(), 1);
    assert_eq!(with.derived(c), plain.derived(c));
    assert!(!with.is_debilitated(c));
    assert_eq!(with.sheet(c), plain.sheet(c));
    // The snapshot lists it with where it starts, so a restored world can draw it again.
    let kept = &with.snapshot().presentation.kept_visuals;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].entity, c);
    assert_eq!(kept[0].effect, 613);
    let b = kept[0].beam.expect("a beam");
    assert_eq!((b.source, b.body_part, b.miss), (player(), 2, false));
    // The effect state round trips through JSON like the others.
    let saved = with.saved_effects();
    let back: SavedEffects = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    assert_eq!(back, saved);
}

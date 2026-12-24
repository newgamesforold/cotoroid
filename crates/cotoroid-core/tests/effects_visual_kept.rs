// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Kept visual effects (ADR-0026 amendment 14): an
//! `EffectVisualEffect` applied as a temporary or permanent effect to a
//! creature, a placeable or a door (amendment 59) is an effect of kind `Visual` in its list (found, typed, removed,
//! expired, linked, saved like any other) with no effect on play; its look is
//! the `VisualEffectOnObject` event that names it as `kept`, sent right after
//! its `EffectApplied`. Instant visuals stay presentation only. Synthetic module and hand-assembled scripts; no game
//! content.

use crate::combat_common;

use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{EffectKind, SavedEffects, World, determinism_hash};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreEvent, EffectDuration, EffectEnd, EffectKind as Tag, EntityId, PresentationChange,
};
use cotoroid_save::native::NativeSave;

use combat_common::*;
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

const INSTANT: i32 = 0;
const TEMPORARY: i32 = 1;
const PERMANENT: i32 = 2;
/// `EFFECT_TYPE_VISUAL` of the synthetic declarations.
const EFFECT_TYPE_VISUAL: i8 = 75;

/// The combat module with ten script globals `n0`..`n9` (numbers).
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

fn creature_obj() -> E {
    tag("SYN_CREATURE")
}

fn apply(duration: i32, effect: E, target: E, seconds: f32) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(seconds)],
    )
}

fn vfx(n: i32) -> E {
    call("EffectVisualEffect", vec![E::I(n)])
}

fn set(n: usize, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("n{n}")), value])
}

/// The looks on objects: `(effect, entity, permanent, ticks, kept)`.
fn looks(events: &[CoreEvent]) -> Vec<(i32, EntityId, bool, u64, Option<u64>)> {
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

/// An applied effect: `(id, kind, values, duration, expires)`.
type Applied = (u64, Tag, Vec<i32>, EffectDuration, Option<u64>);

/// The applied effects.
fn applied(events: &[CoreEvent]) -> Vec<Applied> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectApplied {
                effect,
                kind,
                values,
                duration,
                expires,
                ..
            } => Some((
                *effect,
                *kind,
                values.clone(),
                *duration,
                expires.map(|t| t.0),
            )),
            _ => None,
        })
        .collect()
}

/// The removed effects: `(tick, id, kind, reason)`.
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

fn by_tag(world: &World, tag: &str) -> EntityId {
    world
        .scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .and_then(|v| v.first().copied())
        .unwrap_or_else(|| panic!("no entity tagged {tag}"))
}

fn not_applied(world: &World, key: &str) -> u64 {
    world
        .effect_stats()
        .not_applied
        .get(key)
        .copied()
        .unwrap_or(0)
}

#[test]
fn a_permanent_visual_on_a_creature_is_kept_found_typed_and_removed() {
    let body = vec![
        apply(PERMANENT, vfx(1001), creature_obj(), 0.0),
        set(
            0,
            call(
                "GetEffectType",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            1,
            call(
                "GetEffectDurationType",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            2,
            call(
                "GetEffectSpellId",
                vec![call("GetFirstEffect", vec![creature_obj()])],
            ),
        ),
        set(
            3,
            call(
                "GetIsEffectValid",
                vec![call("GetNextEffect", vec![creature_obj()])],
            ),
        ),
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

    // Kept: one effect of kind Visual with the VFX number, permanent, no creator
    // (the module's script applied it), no spell.
    let list = world.effects_of(c);
    assert_eq!(list.len(), 1);
    let id = list[0].id;
    assert_eq!(list[0].kind, EffectKind::Visual { vfx: 1001 });
    assert_eq!(list[0].duration, EffectDuration::Permanent);
    assert_eq!(list[0].creator, None);
    assert_eq!(list[0].spell_id, -1);
    assert_eq!(
        applied(&first),
        vec![(id, Tag::Visual, vec![1001], EffectDuration::Permanent, None)]
    );
    // Its look names it and follows its EffectApplied directly.
    assert_eq!(looks(&first), vec![(1001, c, true, 0, Some(id))]);
    let at = first
        .iter()
        .position(|e| matches!(e, CoreEvent::EffectApplied { effect, .. } if *effect == id))
        .unwrap();
    assert!(matches!(
        first.get(at + 1),
        Some(CoreEvent::Presentation {
            change: PresentationChange::VisualEffectOnObject { kept: Some(k), .. },
            ..
        }) if *k == id
    ));
    // The scripts see it.
    assert_eq!(num(&world, "n0"), Some(EFFECT_TYPE_VISUAL));
    assert_eq!(num(&world, "n1"), Some(PERMANENT as i8));
    assert_eq!(num(&world, "n2"), Some(-1));
    assert_eq!(num(&world, "n3"), Some(0), "the only effect");
    // Counted as applied, not refused.
    assert_eq!(
        world.effect_stats().applied.get("EffectVisualEffect"),
        Some(&1)
    );
    assert_eq!(not_applied(&world, "EffectVisualEffect:presentation"), 0);

    // RemoveEffect at 0.5 s (tick 31) ends it.
    let later = idle(&mut world, 40);
    assert_eq!(
        removed(&later),
        vec![(31, id, Tag::Visual, EffectEnd::Removed)]
    );
    assert!(world.effects_of(c).is_empty());
}

#[test]
fn a_temporary_visual_expires_on_time_and_its_look_carries_its_length() {
    // Applied at tick 1 for 1.0 s = 60 ticks: removed first thing in tick 61.
    let body = vec![apply(TEMPORARY, vfx(1002), creature_obj(), 1.0)];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let c = creature();
    let id = world.effects_of(c)[0].id;
    assert_eq!(world.effects_of(c)[0].expires, Some(61));
    assert_eq!(
        applied(&first),
        vec![(
            id,
            Tag::Visual,
            vec![1002],
            EffectDuration::Temporary,
            Some(61)
        )]
    );
    assert_eq!(looks(&first), vec![(1002, c, false, 60, Some(id))]);
    let events = idle(&mut world, 59);
    assert!(removed(&events).is_empty());
    assert_eq!(world.effects_of(c).len(), 1);
    let (events, _) = world.step(&[]);
    assert_eq!(
        removed(&events),
        vec![(61, id, Tag::Visual, EffectEnd::Expired)]
    );
    assert!(world.effects_of(c).is_empty());
}

#[test]
fn instant_visuals_are_only_shown() {
    let body = vec![
        apply(INSTANT, vfx(1003), creature_obj(), 0.0),
        apply(INSTANT, vfx(1004), tag("SYN_PLC"), 0.0),
        apply(INSTANT, vfx(1005), tag("SYN_DOOR"), 0.0),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let plc = by_tag(&world, "SYN_PLC");
    let door = by_tag(&world, "SYN_DOOR");
    assert_eq!(
        looks(&first),
        vec![
            (1003, creature(), false, 0, None),
            (1004, plc, false, 0, None),
            (1005, door, false, 0, None),
        ]
    );
    assert!(applied(&first).is_empty());
    assert!(world.effects_of(creature()).is_empty());
    assert!(world.effects_of(plc).is_empty());
    assert!(world.effects_of(door).is_empty());
    // Counted as presentation, as before.
    assert_eq!(not_applied(&world, "EffectVisualEffect:presentation"), 3);
    assert!(
        !world
            .effect_stats()
            .applied
            .contains_key("EffectVisualEffect")
    );
}

#[test]
fn a_lasting_visual_on_a_placeable_or_a_door_is_kept_and_ends_like_any_other() {
    let body = vec![
        apply(PERMANENT, vfx(1004), tag("SYN_PLC"), 0.0),
        apply(TEMPORARY, vfx(1005), tag("SYN_DOOR"), 1.0),
        // Any other lasting effect still needs a creature.
        apply(
            PERMANENT,
            call("EffectAttackIncrease", vec![E::I(1)]),
            tag("SYN_PLC"),
            0.0,
        ),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "RemoveEffect",
                    vec![tag("SYN_PLC"), call("GetFirstEffect", vec![tag("SYN_PLC")])],
                )]),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let plc = by_tag(&world, "SYN_PLC");
    let door = by_tag(&world, "SYN_DOOR");
    assert_eq!(world.effects_of(plc).len(), 1);
    assert_eq!(world.effects_of(door).len(), 1);
    let (on_plc, on_door) = (world.effects_of(plc)[0].id, world.effects_of(door)[0].id);
    assert_eq!(
        looks(&first),
        vec![
            (1004, plc, true, 0, Some(on_plc)),
            (1005, door, false, 60, Some(on_door)),
        ],
        "each look is shown once and names its effect"
    );
    assert_eq!(not_applied(&world, "EffectAttackIncrease:no_sheet"), 1);
    assert_eq!(world.presentation_view().kept_visuals.len(), 2);

    let later = idle(&mut world, 70);
    assert_eq!(
        removed(&later),
        vec![
            (31, on_plc, Tag::Visual, EffectEnd::Removed),
            (61, on_door, Tag::Visual, EffectEnd::Expired),
        ]
    );
    assert!(world.presentation_view().kept_visuals.is_empty());
}

#[test]
fn a_visual_linked_with_another_effect_leaves_with_its_link() {
    // The visual (child, first) and an attack bonus as one link group; the
    // handle the script applied removes the whole group.
    let body = vec![
        St::Local(call(
            "EffectLinkEffects",
            vec![vfx(1006), call("EffectAttackIncrease", vec![E::I(2)])],
        )),
        apply(PERMANENT, E::Var(0), creature_obj(), 0.0),
        d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "RemoveEffect",
                    vec![tag("SYN_CREATURE"), E::Var(0)],
                )]),
            ],
        ),
    ];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let c = creature();
    let list = world.effects_of(c).to_vec();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, EffectKind::Visual { vfx: 1006 });
    assert_eq!(list[0].link, Some(list[0].id));
    assert_eq!(list[1].link, Some(list[0].id));
    assert_eq!(looks(&first), vec![(1006, c, true, 0, Some(list[0].id))]);
    let later = idle(&mut world, 40);
    assert_eq!(
        removed(&later),
        vec![
            (31, list[0].id, Tag::Visual, EffectEnd::Removed),
            (31, list[1].id, Tag::AttackIncrease, EffectEnd::Removed),
        ]
    );
    assert!(world.effects_of(c).is_empty());

    // Linked with a death: kept, then cleared by the death in the same tick.
    let body = vec![apply(
        TEMPORARY,
        call(
            "EffectLinkEffects",
            vec![vfx(1007), call("EffectDeath", vec![])],
        ),
        creature_obj(),
        5.0,
    )];
    let mut world = load(&with_load(base(), body), 0);
    let first = world.step(&[]).0;
    let kept = looks(&first)[0].4.expect("kept");
    assert!(
        removed(&first)
            .iter()
            .any(|(_, id, kind, reason)| *id == kept
                && *kind == Tag::Visual
                && *reason == EffectEnd::Cleared)
    );
    assert!(world.effects_of(creature()).is_empty());
}

#[test]
fn a_kept_visual_changes_nothing_in_play() {
    let plain = load(&with_load(base(), vec![]), 0);
    let body = vec![
        apply(PERMANENT, vfx(1008), creature_obj(), 0.0),
        apply(TEMPORARY, vfx(1009), call("GetFirstPC", vec![]), 10.0),
    ];
    let mut with = load(&with_load(base(), body), 0);
    let mut plain = plain;
    idle(&mut plain, 2);
    idle(&mut with, 2);
    for id in [creature(), player()] {
        assert_eq!(with.effects_of(id).len(), 1);
        assert_eq!(
            with.derived(id),
            plain.derived(id),
            "derived view of {id:?}"
        );
        assert!(!with.is_debilitated(id));
        assert_eq!(with.sheet(id), plain.sheet(id));
    }
    assert_eq!(
        with.snapshot().entities,
        plain.snapshot().entities,
        "positions, facings and states"
    );
}

#[test]
fn kept_visuals_round_trip_through_a_save_and_resume_the_same() {
    let m = with_load(
        base(),
        vec![
            apply(PERMANENT, vfx(1010), creature_obj(), 0.0),
            apply(TEMPORARY, vfx(1011), call("GetFirstPC", vec![]), 2.0),
            apply(
                TEMPORARY,
                call(
                    "EffectLinkEffects",
                    vec![vfx(1012), call("EffectAttackIncrease", vec![E::I(1)])],
                ),
                creature_obj(),
                1.5,
            ),
        ],
    );
    let mut world = load(&m, 5);
    idle(&mut world, 30);
    assert_eq!(world.effects_of(creature()).len(), 3);
    assert_eq!(world.effects_of(player()).len(), 1);

    // The effect state alone.
    let saved = world.saved_effects();
    let json = serde_json::to_string(&saved).expect("json");
    let back: SavedEffects = serde_json::from_str(&json).expect("parses");
    assert_eq!(back, saved);

    // The whole world: the bytes are stable and the run resumes identically,
    // through the visuals' expiry.
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&world, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let mut manager = m.manager();
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut restored = restore_world(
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
    assert_eq!(restored.saved_effects(), saved);
    let again = save_world(&restored, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    assert_eq!(
        without_debug(&again),
        without_debug(&bytes),
        "a restored world saves byte for byte"
    );
    let mut ends: BTreeMap<u64, Vec<(u64, u64, Tag, EffectEnd)>> = BTreeMap::new();
    for _ in 0..150 {
        let (a, sa) = world.step(&[]);
        let (b, sb) = restored.step(&[]);
        assert_eq!(
            determinism_hash(&a, &sa).expect("hash"),
            determinism_hash(&b, &sb).expect("hash")
        );
        for r in removed(&a) {
            ends.entry(r.0).or_default().push(r);
        }
    }
    // Both timed visuals (and the visual's link partner) expired on time.
    let expired: Vec<Tag> = ends
        .values()
        .flatten()
        .filter(|r| r.3 == EffectEnd::Expired)
        .map(|r| r.2)
        .collect();
    assert_eq!(expired, vec![Tag::Visual, Tag::AttackIncrease, Tag::Visual]);
    assert_eq!(world.effects_of(creature()).len(), 1, "the permanent one");
}

#[test]
fn the_snapshot_lists_the_visuals_still_on_and_a_restore_keeps_them() {
    let m = with_load(
        base(),
        vec![
            apply(PERMANENT, vfx(1010), creature_obj(), 0.0),
            apply(TEMPORARY, vfx(1011), call("GetFirstPC", vec![]), 2.0),
            // Linked with its cause: they end together.
            apply(
                TEMPORARY,
                call(
                    "EffectLinkEffects",
                    vec![vfx(1012), call("EffectAttackIncrease", vec![E::I(1)])],
                ),
                creature_obj(),
                1.0,
            ),
        ],
    );
    let mut world = load(&m, 5);
    idle(&mut world, 30);
    let views = world.presentation_view().kept_visuals;
    let mut shown: Vec<(i32, bool)> = views.iter().map(|v| (v.effect, v.permanent)).collect();
    shown.sort_unstable();
    assert_eq!(shown, vec![(1010, true), (1011, false), (1012, false)]);
    for v in &views {
        let listed = world.effects_of(v.entity).iter().any(|e| e.id == v.kept);
        assert!(listed, "each view is a kept effect of its holder");
        assert_eq!(v.permanent, v.expires.is_none());
    }

    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&world, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let mut manager = m.manager();
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut restored = restore_world(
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
    assert_eq!(
        restored.presentation_view().kept_visuals,
        views,
        "a restored world lists the same looks with the same time left"
    );

    // Once the linked cause has ended, its look is no longer listed.
    idle(&mut restored, 60);
    let after: Vec<i32> = restored
        .presentation_view()
        .kept_visuals
        .iter()
        .map(|v| v.effect)
        .collect();
    assert!(
        !after.contains(&1012),
        "the linked look ended with its cause"
    );
    assert!(after.contains(&1010) && after.contains(&1011));
}

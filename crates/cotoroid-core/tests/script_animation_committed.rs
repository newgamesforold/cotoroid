// SPDX-License-Identifier: GPL-3.0-or-later

//! `PlayAnimation` and a combat round in progress (ADR-0012 amendment 10,
//! the clearing that comes first does not cancel a committed
//! action. Synthetic module, hand-assembled scripts.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_protocol::{AttackEndReason, CancelCause, CoreEvent, QueueMode};

use combat_common::*;
use scripts_common::{E, act, call, d};

fn animations_of(events: &[CoreEvent], who: cotoroid_protocol::EntityId) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity, animation, ..
            } if *entity == who => Some(animation.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn play_animation_leaves_a_committed_round_in_place_and_waits_behind_it() {
    let mut m = module();
    // At tick 30, in the middle of the player's first round, a delayed
    // command has the player call PlayAnimation (bow, 105).
    m.script(
        "syn_load",
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d(
                    "AssignCommand",
                    vec![
                        call("GetFirstPC", vec![]),
                        act(vec![d("PlayAnimation", vec![E::I(105)])]),
                    ],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    let mut world = load(&m, 0);
    world.force_combat_rolls(&[15, 4]);
    let (events, _) = world.step(&[cmd(1, attack(creature(), QueueMode::Replace))]);
    let action = queued(&events, 1).expect("accepted");
    let mut events = events;
    events.extend(idle(&mut world, HIT_TICKS + 10));

    // The round was not cancelled: the hit landed and no ClearAllActions end.
    assert!(!damaged(&events).is_empty(), "the hit landed");
    if let Some((_, reason, _)) = ended(&events, action) {
        assert_ne!(
            reason,
            AttackEndReason::Cancelled(CancelCause::ClearAllActions)
        );
    }
    // The animation action waited behind the committed round, so it has not
    // started yet; the counters say the call kept a committed action.
    assert!(animations_of(&events, player()).iter().all(|a| a != "bow"));
    let c = world.scripts().unwrap().animation_counters;
    assert_eq!(c.immediate_plays, 1);
    assert_eq!(c.immediate_kept_committed, 1);
}

/// ADR-0031 amendment 43: KotOR II's animation
/// numbers above 10000 are rows of `animations.2da`.
#[test]
fn kotor_two_scripts_play_rows_of_the_animation_table() {
    let played = |game: cotoroid_resources::GameId| {
        let mut m = module();
        let play = |at: f32, routine: &'static str, args: Vec<E>| {
            d(
                "DelayCommand",
                vec![
                    E::F(at),
                    act(vec![d(
                        "AssignCommand",
                        vec![call("GetFirstPC", vec![]), act(vec![d(routine, args)])],
                    )]),
                ],
            )
        };
        m.script(
            "syn_load",
            vec![
                play(0.5, "PlayAnimation", vec![E::I(10_002)]),
                play(
                    3.0,
                    "ActionPlayAnimation",
                    vec![E::I(10_001), E::F(1.0), E::F(2.0)],
                ),
                // A row without a name plays nothing.
                play(6.0, "PlayAnimation", vec![E::I(10_000)]),
                play(6.5, "PlayAnimation", vec![E::I(10_003)]),
            ],
        );
        m.on_module_load("syn_load");
        let mut world = load(&m, 0);
        world.set_game_for_test(game);
        let mut catalog = cotoroid_core::combat::animation::CombatAnimationCatalog::default();
        catalog.set_row_names([
            None,
            Some("horror".to_owned()),
            Some("m0a1".to_owned()),
            None,
        ]);
        catalog.set_looping_rows([1]);
        world.set_combat_animation_catalog(catalog);
        idle(&mut world, 480)
            .iter()
            .filter_map(|e| match e {
                CoreEvent::AnimationStarted {
                    animation,
                    looping,
                    ticks,
                    ..
                } if ["horror", "m0a1"].contains(&animation.as_str()) => {
                    Some((animation.clone(), *looping, *ticks))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let k2 = played(cotoroid_resources::GameId::K2);
    assert_eq!(k2.len(), 2, "{k2:?}");
    assert_eq!((k2[0].0.as_str(), k2[0].1), ("m0a1", false));
    assert_eq!(k2[1], ("horror".to_owned(), true, Some(120)));
    assert!(played(cotoroid_resources::GameId::K1).is_empty());
}

/// `ANIMATION_LOOPING_WORSHIP` (4) is the meditate clip in
/// KotOR II and unknown in KotOR I.
#[test]
fn worship_meditates_in_kotor_two_only() {
    let played = |game: cotoroid_resources::GameId| {
        let mut m = module();
        m.script(
            "syn_load",
            vec![d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            call("GetFirstPC", vec![]),
                            act(vec![d(
                                "ActionPlayAnimation",
                                vec![E::I(4), E::F(1.0), E::F(2.0)],
                            )]),
                        ],
                    )]),
                ],
            )],
        );
        m.on_module_load("syn_load");
        let mut world = load(&m, 0);
        world.set_game_for_test(game);
        idle(&mut world, 240).iter().any(|e| {
            matches!(e, CoreEvent::AnimationStarted { animation, looping: true, .. }
                if animation == "meditate")
        })
    };
    assert!(played(cotoroid_resources::GameId::K2));
    assert!(!played(cotoroid_resources::GameId::K1));
}

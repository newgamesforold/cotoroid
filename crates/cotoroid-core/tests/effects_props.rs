// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of the effect list (ADR-0026): random sequences of
//! applications, removals, damage and ticks never panic, are deterministic,
//! and never leave an expired effect behind. No game content.

use crate::combat_common;

use cotoroid_core::effects::StateKind;
use cotoroid_core::{EffectKind, World};
use cotoroid_protocol::{CoreEvent, EffectDuration, EntityId};
use proptest::prelude::*;

use combat_common::{creature, load, module, player};

#[derive(Debug, Clone)]
enum Op {
    Apply {
        kind: usize,
        amount: i32,
        on_player: bool,
        duration: u8,
        ticks: u64,
    },
    Remove {
        on_player: bool,
        nth: usize,
    },
    Step(u64),
}

fn kind(index: usize, amount: i32) -> EffectKind {
    let a = amount;
    match index % 16 {
        0 => EffectKind::AbilityIncrease {
            ability: a.rem_euclid(7) - 1,
            amount: a,
        },
        1 => EffectKind::AbilityDecrease {
            ability: a.rem_euclid(6),
            amount: a,
        },
        2 => EffectKind::DefenceIncrease {
            amount: a,
            modify_type: a.rem_euclid(5),
            damage_type: 8199,
        },
        3 => EffectKind::AttackDecrease {
            amount: a,
            modifier_type: 0,
        },
        4 => EffectKind::SaveIncrease {
            save: a.rem_euclid(5),
            amount: a,
            save_type: a.rem_euclid(3),
        },
        5 => EffectKind::SkillIncrease {
            skill: a.rem_euclid(5) - 1,
            amount: a,
        },
        6 => EffectKind::SpeedIncrease { percent: a },
        7 => EffectKind::SpeedDecrease { percent: a },
        8 => EffectKind::TemporaryHitPoints {
            amount: a,
            remaining: a,
        },
        9 => EffectKind::TemporaryForcePoints {
            amount: a,
            remaining: a,
        },
        10 => EffectKind::State(StateKind::Paralyze),
        11 => EffectKind::Damage {
            amount: a,
            damage_type: 8,
            power: 0,
        },
        12 => EffectKind::Heal { amount: a },
        13 => EffectKind::Resurrection,
        14 => EffectKind::DamageIncrease {
            bonus: a.rem_euclid(8),
            damage_type: 8,
        },
        _ => EffectKind::Death,
    }
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0usize..16, -40i32..60, any::<bool>(), 0u8..3, 0u64..240).prop_map(
            |(kind, amount, on_player, duration, ticks)| Op::Apply {
                kind,
                amount,
                on_player,
                duration,
                ticks
            }
        ),
        1 => (any::<bool>(), 0usize..6).prop_map(|(on_player, nth)| Op::Remove { on_player, nth }),
        3 => (1u64..90).prop_map(Op::Step),
    ]
}

fn target(on_player: bool) -> EntityId {
    if on_player { player() } else { creature() }
}

/// Runs `ops`; checks the invariant after every tick. Returns every event.
fn run(ops: &[Op]) -> (Vec<CoreEvent>, cotoroid_core::SavedEffects) {
    let mut world: World = load(&module(), 11);
    let mut events = Vec::new();
    for op in ops {
        match op {
            Op::Apply {
                kind: k,
                amount,
                on_player,
                duration,
                ticks,
            } => {
                let duration = match duration {
                    0 => EffectDuration::Instant,
                    1 => EffectDuration::Temporary,
                    _ => EffectDuration::Permanent,
                };
                world.test_apply_effect(
                    target(*on_player),
                    kind(*k, *amount),
                    duration,
                    *ticks,
                    None,
                );
            }
            Op::Remove { on_player, nth } => {
                let t = target(*on_player);
                if let Some(id) = world.effects_of(t).get(*nth).map(|e| e.id) {
                    world.test_remove_effect(t, id);
                }
            }
            Op::Step(n) => {
                for _ in 0..*n {
                    let (e, _) = world.step(&[]);
                    events.extend(e);
                    let now = world.tick().0;
                    for id in [player(), creature()] {
                        // A creature killed by a sequence fades (ADR-0025
                        // amendment 6) and is gone.
                        if !world.contains(id) {
                            continue;
                        }
                        for fx in world.effects_of(id) {
                            assert!(
                                fx.expires.is_none_or(|t| t > now),
                                "expired effect left at tick {now}: {fx:?}"
                            );
                            assert!(!fx.kind.is_instant(), "an instant kind was kept");
                        }
                        // The derived view is always computable.
                        let d = world.derived(id).expect("sheet");
                        assert!((12..=150).contains(&d.speed_percent));
                        assert!(d.temporary_hit_points >= 0);
                    }
                }
            }
        }
        if let Some(sheet) = world.sheet(creature()) {
            assert!(sheet.hit_points >= 0, "hit points below 0");
        }
    }
    (events, world.saved_effects())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_effect_sequences_never_panic_are_deterministic_and_leave_no_expired_effect(
        ops in proptest::collection::vec(op(), 1..40)
    ) {
        let a = run(&ops);
        let b = run(&ops);
        prop_assert_eq!(a, b);
    }
}

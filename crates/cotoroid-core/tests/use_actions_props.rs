// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Random sequences of player actions (ADR-0030) on the synthetic module:
//! `UseItem`, `CastPower`, `Security` and `Bash` at random targets and ticks
//! never panic or abort a script, keep the invariants of the new state (an
//! item's stack and charges never go below what the items hold, the hit
//! points of an object stay in `0..=max`, a destroyed object has none and is
//! unlocked, Force points never go negative), and give the same events twice.

use crate::combat_common;
use crate::interact_common;
use crate::use_common;

use cotoroid_core::World;
use cotoroid_protocol::{CoreCommand, EntityId, ItemId, QueueMode};
use proptest::collection::vec;
use proptest::prelude::*;

use combat_common::{cmd, creature, door, player};
use interact_common::plc;
use use_common::{give, load_with, locked_container, locked_door, module, spec};

#[derive(Debug, Clone)]
enum Step {
    Use {
        item: u32,
        target: usize,
        append: bool,
    },
    Cast {
        power: i32,
        target: usize,
        append: bool,
    },
    Security {
        target: usize,
        append: bool,
    },
    Bash {
        target: usize,
        append: bool,
    },
    Wait(u64),
}

fn targets() -> [EntityId; 5] {
    [player(), creature(), door(), plc(), EntityId::new(500, 0)]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0u32..6, 0usize..5, any::<bool>()).prop_map(|(item, target, append)| Step::Use {
            item,
            target,
            append
        }),
        (-1i32..4, 0usize..5, any::<bool>()).prop_map(|(power, target, append)| Step::Cast {
            power,
            target,
            append
        }),
        (0usize..5, any::<bool>()).prop_map(|(target, append)| Step::Security { target, append }),
        (0usize..5, any::<bool>()).prop_map(|(target, append)| Step::Bash { target, append }),
        (1u64..260).prop_map(Step::Wait),
    ]
}

fn queue(append: bool) -> QueueMode {
    if append {
        QueueMode::Append
    } else {
        QueueMode::Replace
    }
}

fn setup(seed: u64) -> World {
    let mut m = module();
    locked_door(&mut m);
    locked_container(&mut m);
    let mut world = load_with(&m, &spec(40, 6), seed);
    give(&mut world, 1, 3, 0);
    give(&mut world, 2, 2, 2);
    give(&mut world, 1, 1, 0);
    world
}

fn run(steps: &[Step], seed: u64) -> (World, String) {
    let mut world = setup(seed);
    let mut events = Vec::new();
    let mut id = 0u64;
    for s in steps {
        let body = match s {
            Step::Use {
                item,
                target,
                append,
            } => Some(CoreCommand::UseItem {
                actor: player(),
                item: ItemId(*item),
                target: targets()[*target],
                queue: queue(*append),
            }),
            Step::Cast {
                power,
                target,
                append,
            } => Some(CoreCommand::CastPower {
                actor: player(),
                power: *power,
                target: targets()[*target],
                queue: queue(*append),
            }),
            Step::Security { target, append } => Some(CoreCommand::Security {
                actor: player(),
                target: targets()[*target],
                queue: queue(*append),
            }),
            Step::Bash { target, append } => Some(CoreCommand::Bash {
                actor: player(),
                target: targets()[*target],
                queue: queue(*append),
            }),
            Step::Wait(_) => None,
        };
        match (s, body) {
            (_, Some(body)) => {
                id += 1;
                events.extend(world.step(&[cmd(id, body)]).0);
            }
            (Step::Wait(n), None) => {
                for _ in 0..*n {
                    events.extend(world.step(&[]).0);
                }
            }
            _ => {}
        }
    }
    let json = serde_json::to_string(&events).unwrap();
    (world, json)
}

fn invariants(world: &World) {
    for (id, item) in world.items().iter() {
        assert!(item.stack_size >= 1, "item {id:?} has stack 0");
        assert!(item.charges >= 0, "item {id:?} has negative charges");
    }
    for who in [door(), plc()] {
        if let Some(d) = world.durability(who) {
            assert!((0..=d.max_hp).contains(&d.hp), "{who:?}: {d:?}");
            if d.destroyed {
                assert_eq!(d.hp, 0);
                assert!(!world.is_locked(who), "a destroyed object is unlocked");
            }
        }
    }
    let sheet = world.sheet(player()).unwrap();
    assert!(sheet.force_points >= 0 && sheet.force_points <= sheet.max_force_points.max(0));
    let stats = world.script_stats().unwrap();
    assert!(stats.aborted.is_empty(), "aborted: {:?}", stats.aborted);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn random_player_actions_keep_the_invariants_and_are_deterministic(
        steps in vec(step(), 1..9),
        seed in 0u64..4,
    ) {
        let (world, a) = run(&steps, seed);
        invariants(&world);
        let (_, b) = run(&steps, seed);
        prop_assert_eq!(a, b);
    }
}

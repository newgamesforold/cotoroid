// SPDX-License-Identifier: GPL-3.0-or-later

//! Property: random duels on random synthetic layouts never panic, are
//! deterministic, and the same seed gives the same rolls (ADR-0022).

use crate::combat_common;
use crate::interact_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    Command, CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait, QueueMode,
};
use proptest::prelude::*;

use combat_common::*;
use interact_common::move_object;
use scripts_common::{E, call, d};

#[derive(Debug, Clone)]
enum Input {
    Attack { target: u32, append: bool },
    Steer { heading: u16 },
    Stop,
    Interact { target: u32 },
}

fn input() -> impl Strategy<Value = Input> {
    prop_oneof![
        5 => (prop_oneof![Just(1_u32), 0_u32..10], any::<bool>())
            .prop_map(|(target, append)| Input::Attack { target, append }),
        2 => any::<u16>().prop_map(|heading| Input::Steer { heading }),
        1 => Just(Input::Stop),
        1 => (0_u32..10).prop_map(|target| Input::Interact { target }),
    ]
}

#[derive(Debug, Clone)]
struct Duel {
    creature: (f32, f32),
    hp: i16,
    hostile: bool,
    fights_back: bool,
    min_one: bool,
    seed: u64,
    inputs: Vec<(u64, Input)>,
    ticks: u64,
}

fn duel() -> impl Strategy<Value = Duel> {
    (
        (-2_i32..30, -2_i32..12).prop_map(|(x, y)| (x as f32 * 0.5, y as f32 * 0.5)),
        1_i16..40,
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<u64>(),
        prop::collection::vec((1_u64..700, input()), 0..8),
        200_u64..900,
    )
        .prop_map(
            |(creature, hp, hostile, fights_back, min_one, seed, inputs, ticks)| Duel {
                creature,
                hp,
                hostile,
                fights_back,
                min_one,
                seed,
                inputs,
                ticks,
            },
        )
}

fn world_of(duel: &Duel) -> World {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, duel.creature.0, duel.creature.1);
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(duel.hp));
    m.set("syn_c.utc", "HitPoints", Value::Short(duel.hp));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(duel.hp));
    m.set(
        "syn_c.utc",
        "FactionID",
        Value::Word(if duel.hostile { 1 } else { 5 }),
    );
    m.set("syn_c.utc", "Min1HP", Value::Byte(u8::from(duel.min_one)));
    if duel.fights_back {
        m.script(
            "syn_att",
            vec![d(
                "ActionAttack",
                vec![call("GetLastAttacker", vec![E::SelfObj]), E::I(0)],
            )],
        );
        m.hook("syn_c.utc", "ScriptAttacked", "syn_att");
    }
    load(&m, duel.seed)
}

fn command(input: &Input) -> CoreCommand {
    match input {
        Input::Attack { target, append } => CoreCommand::Attack {
            actor: player(),
            target: EntityId::new(*target, 0),
            queue: if *append {
                QueueMode::Append
            } else {
                QueueMode::Replace
            },
        },
        Input::Steer { heading } => CoreCommand::Steer {
            actor: player(),
            heading: Facing(*heading),
            gait: Gait::Run,
        },
        Input::Stop => CoreCommand::Steer {
            actor: player(),
            heading: Facing(0),
            gait: Gait::Stop,
        },
        Input::Interact { target } => CoreCommand::Interact {
            actor: player(),
            target: EntityId::new(*target, 0),
            queue: QueueMode::Replace,
        },
    }
}

fn run(duel: &Duel) -> Vec<CoreEvent> {
    let mut world = world_of(duel);
    let mut events = Vec::new();
    for tick in 1..=duel.ticks {
        let batch: Vec<Command> = duel
            .inputs
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| *t == tick)
            .map(|(i, (_, input))| cmd(i as u64 + 1, command(input)))
            .collect();
        let (e, _) = world.step(&batch);
        events.extend(e);
    }
    events.push(CoreEvent::TargetReached {
        tick: world.tick(),
        entity: player(),
    });
    // Hit points never go below 0, nor below 1 with the flag.
    for id in [player(), creature()] {
        if let Some(s) = world.sheet(id) {
            assert!(s.hit_points >= 0, "{id:?} {s:?}");
            if s.min_one_hp && s.max_hit_points > 0 {
                assert!(s.hit_points >= 1, "{id:?}");
            }
        }
    }
    events
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_duels_never_panic_and_are_deterministic(duel in duel()) {
        let a = run(&duel);
        let b = run(&duel);
        prop_assert_eq!(&a, &b);
        // Every accepted attack ends at most once; rolls are faces of a d20.
        let mut ends = std::collections::BTreeMap::new();
        for e in &a {
            match e {
                CoreEvent::AttackEnded { action, .. } => {
                    *ends.entry(*action).or_insert(0) += 1;
                }
                CoreEvent::AttackResolved { roll, confirm_roll, .. } => {
                    prop_assert!((1..=20).contains(roll));
                    prop_assert!(confirm_roll.is_none_or(|c| (1..=20).contains(&c)));
                }
                CoreEvent::CommandResult { outcome: CommandOutcome::Rejected(_), .. } => {}
                _ => {}
            }
        }
        prop_assert!(ends.values().all(|n| *n == 1), "{ends:?}");
    }

    #[test]
    fn the_same_seed_gives_the_same_rolls(duel in duel()) {
        let rolls = |d: &Duel| -> Vec<(u32, Option<u32>)> {
            run(d).iter().filter_map(|e| match e {
                CoreEvent::AttackResolved { roll, confirm_roll, .. } => Some((*roll, *confirm_roll)),
                _ => None,
            }).collect()
        };
        prop_assert_eq!(rolls(&duel), rolls(&duel));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Property: random interactions on random synthetic layouts never panic,
//! give every accepted interaction at most one outcome, and are
//! deterministic (ADR-0020).

use crate::interact_common;

use std::collections::BTreeMap;

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    ActionId, CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait, Position, QueueMode,
    WorldSnapshot,
};
use proptest::prelude::*;

use interact_common::*;

#[derive(Debug, Clone)]
enum Input {
    Interact { target: u32, append: bool },
    Steer { heading: u16 },
    Stop,
    Move { x: i64, y: i64 },
}

fn input() -> impl Strategy<Value = Input> {
    prop_oneof![
        6 => (0_u32..12, any::<bool>()).prop_map(|(target, append)| Input::Interact { target, append }),
        1 => any::<u16>().prop_map(|heading| Input::Steer { heading }),
        1 => Just(Input::Stop),
        1 => (-1_000_i64..13_000, -1_000_i64..5_000).prop_map(|(x, y)| Input::Move { x, y }),
    ]
}

#[derive(Debug, Clone)]
struct Layout {
    creature: (f32, f32),
    door: (f32, f32),
    placeable: (f32, f32),
    locked: bool,
    useable: bool,
    inventory: bool,
}

fn coord() -> impl Strategy<Value = (f32, f32)> {
    (-2_i32..30, -2_i32..12).prop_map(|(x, y)| (x as f32 * 0.5, y as f32 * 0.5))
}

fn layout() -> impl Strategy<Value = Layout> {
    (
        coord(),
        coord(),
        coord(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(creature, door, placeable, locked, useable, inventory)| Layout {
                creature,
                door,
                placeable,
                locked,
                useable,
                inventory,
            },
        )
}

fn world_for(l: &Layout) -> World {
    let mut m = module();
    move_object(&mut m, "Creature List", 0, l.creature.0, l.creature.1);
    move_object(&mut m, "Door List", 0, l.door.0, l.door.1);
    move_object(&mut m, "Placeable List", 0, l.placeable.0, l.placeable.1);
    m.set("syn_d.utd", "Locked", Value::Byte(u8::from(l.locked)));
    m.set("syn_p.utp", "Useable", Value::Byte(u8::from(l.useable)));
    m.set(
        "syn_p.utp",
        "HasInventory",
        Value::Byte(u8::from(l.inventory)),
    );
    load(&m)
}

fn body(i: &Input) -> CoreCommand {
    match i {
        Input::Interact { target, append } => CoreCommand::Interact {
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
        Input::Move { x, y } => CoreCommand::MoveIntent {
            entity: player(),
            target: Position::new(*x, *y, 0),
        },
    }
}

fn run(l: &Layout, inputs: &[(u64, Input)]) -> (Vec<CoreEvent>, WorldSnapshot) {
    let mut world = world_for(l);
    let mut events = Vec::new();
    let mut snap = world.snapshot();
    for tick in 1..=360_u64 {
        let commands: Vec<_> = inputs
            .iter()
            .enumerate()
            .filter(|(_, (t, _))| *t == tick)
            .map(|(i, (_, input))| cmd(u64::try_from(i).unwrap_or(0) + 1, body(input)))
            .collect();
        let (e, s) = world.step(&commands);
        events.extend(e);
        snap = s;
        // The affordances are always answerable.
        let _ = world.affordances(player());
    }
    (events, snap)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn random_interactions_never_panic_and_are_deterministic(
        l in layout(),
        inputs in proptest::collection::vec((1_u64..300, input()), 0..10),
    ) {
        let (events, snap) = run(&l, &inputs);
        let mut outcomes: BTreeMap<ActionId, u32> = BTreeMap::new();
        let mut accepted = Vec::new();
        for e in &events {
            match e {
                CoreEvent::CommandResult { outcome: CommandOutcome::Accepted { action: Some(a) }, .. } => accepted.push(*a),
                CoreEvent::InteractionCompleted { action, .. }
                | CoreEvent::InteractionFailed { action, .. } => {
                    *outcomes.entry(*action).or_insert(0) += 1;
                }
                _ => {}
            }
        }
        for (action, n) in &outcomes {
            prop_assert_eq!(*n, 1, "{:?} had {} outcomes", action, n);
            prop_assert!(accepted.contains(action));
        }
        prop_assert_eq!(run(&l, &inputs), (events, snap));
    }
}

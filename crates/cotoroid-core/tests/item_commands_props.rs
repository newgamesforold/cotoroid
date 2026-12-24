// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Random sequences of item commands (protocol v9, ADR-0025 amendment 1)
//! on the synthetic module: they never panic, a rejected command changes
//! nothing, the units of every template are conserved (nothing is created or
//! destroyed by the commands), and the same sequence gives the same hash
//! twice.

use crate::interact_common;
use crate::items_common;

use cotoroid_core::{World, determinism_hash};
use cotoroid_protocol::{
    Command, CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, QueueMode,
};
use proptest::collection::vec;
use proptest::prelude::*;

use interact_common::{cmd, creature, door, interact, load, outcome, player, plc};
use items_common::items_module;

#[derive(Debug, Clone)]
enum Input {
    Open,
    Take { item: u32 },
    TakeAll,
    Equip { actor: usize, item: u32, slot: u8 },
    Unequip { actor: usize, item: u32 },
    Idle,
}

fn actors() -> [EntityId; 4] {
    [player(), creature(), plc(), door()]
}

fn input() -> impl Strategy<Value = Input> {
    prop_oneof![
        Just(Input::Open),
        (0u32..16).prop_map(|item| Input::Take { item }),
        Just(Input::TakeAll),
        (0usize..4, 0u32..16, 0u8..40).prop_map(|(actor, item, slot)| Input::Equip {
            actor,
            item,
            slot
        }),
        (0usize..4, 0u32..16).prop_map(|(actor, item)| Input::Unequip { actor, item }),
        Just(Input::Idle),
    ]
}

fn command(i: &Input, id: u64) -> Vec<Command> {
    let body = match *i {
        Input::Open => interact(plc(), QueueMode::Replace),
        Input::Take { item } => CoreCommand::TakeItem {
            actor: player(),
            container: plc(),
            item: ItemId(item),
        },
        Input::TakeAll => CoreCommand::TakeAll {
            actor: player(),
            container: plc(),
        },
        Input::Equip { actor, item, slot } => CoreCommand::Equip {
            actor: actors()[actor],
            item: ItemId(item),
            slot,
        },
        Input::Unequip { actor, item } => CoreCommand::Unequip {
            actor: actors()[actor],
            item: ItemId(item),
        },
        Input::Idle => return Vec::new(),
    };
    vec![cmd(id, body)]
}

/// Units per template (tag) over every item in the store.
fn units(w: &World) -> Vec<(String, u64)> {
    let mut by_tag: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for (_, item) in w.items().iter() {
        *by_tag.entry(item.tag.clone()).or_insert(0) += u64::from(item.stack_size);
    }
    by_tag.into_iter().collect()
}

fn run(inputs: &[Input]) -> (String, Vec<(String, u64)>) {
    let mut w = load(&items_module());
    let before = units(&w);
    let mut events: Vec<CoreEvent> = Vec::new();
    let mut snapshot = w.snapshot();
    for (n, i) in inputs.iter().enumerate() {
        let id = 100 + n as u64;
        let commands = command(i, id);
        let saved = w.saved_items();
        let (e, s) = w.step(&commands);
        if let Some(CommandOutcome::Rejected(_)) = outcome(&e, id) {
            // A rejected command changed no item (the Interact of `Open`
            // is not an item command and may move the player only).
            if !matches!(i, Input::Open) {
                assert_eq!(w.saved_items(), saved, "{i:?} was rejected");
            }
        }
        events.extend(e);
        snapshot = s;
    }
    let after = units(&w);
    assert_eq!(before, after, "commands create and destroy nothing");
    (determinism_hash(&events, &snapshot).unwrap(), after)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_item_commands_never_panic_and_are_deterministic(
        inputs in vec(input(), 1..40)
    ) {
        let first = run(&inputs);
        let second = run(&inputs);
        prop_assert_eq!(first, second);
    }
}

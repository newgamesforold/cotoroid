// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Random sequences of item operations (ADR-0025) on the synthetic module:
//! they never panic, keep the store's invariants (every item has exactly one
//! place and the indexes agree with the items), conserve the units of every
//! stackable template across transfers, and give the same store twice.

use crate::interact_common;
use crate::items_common;

use std::collections::BTreeMap;

use cotoroid_core::World;
use cotoroid_core::items::{ItemId, ItemLocation, ItemStore, slots};
use cotoroid_protocol::EntityId;
use proptest::collection::vec;
use proptest::prelude::*;

use interact_common::{creature, door, load, player, plc, plc2};
use items_common::items_module;

#[derive(Debug, Clone)]
enum Op {
    Create {
        template: usize,
        target: usize,
        stack: i32,
    },
    Destroy {
        item: usize,
    },
    Equip {
        item: usize,
        owner: usize,
        slot: u8,
    },
    Unequip {
        item: usize,
        owner: usize,
    },
    Transfer {
        item: usize,
        to: usize,
    },
    SetStack {
        item: usize,
        size: i32,
    },
}

const TEMPLATES: [&str; 6] = [
    "syn_sword",
    "syn_blaster",
    "syn_armour",
    "syn_medpac",
    "syn_none",
    "SYN_MEDPAC",
];

fn holders() -> [EntityId; 5] {
    [creature(), player(), plc(), plc2(), door()]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0usize..6, 0usize..5, -3i32..60).prop_map(|(template, target, stack)| Op::Create {
            template,
            target,
            stack
        }),
        (0usize..40).prop_map(|item| Op::Destroy { item }),
        (0usize..40, 0usize..5, 0u8..40).prop_map(|(item, owner, slot)| Op::Equip {
            item,
            owner,
            slot
        }),
        (0usize..40, 0usize..5).prop_map(|(item, owner)| Op::Unequip { item, owner }),
        (0usize..40, 0usize..5).prop_map(|(item, to)| Op::Transfer { item, to }),
        (0usize..40, -5i32..40).prop_map(|(item, size)| Op::SetStack { item, size }),
    ]
}

fn nth_item(w: &World, n: usize) -> ItemId {
    // A handle that may or may not exist: the n-th existing item, or a
    // number past the end.
    let ids: Vec<ItemId> = w.items().iter().map(|(id, _)| id).collect();
    ids.get(n % (ids.len() + 3))
        .copied()
        .unwrap_or(ItemId(10_000))
}

fn apply(w: &mut World, op: &Op) {
    let who = holders();
    match *op {
        Op::Create {
            template,
            target,
            stack,
        } => {
            let _ = w.create_item_on(TEMPLATES[template], who[target], stack);
        }
        Op::Destroy { item } => {
            let id = nth_item(w, item);
            w.destroy_item(id);
        }
        Op::Equip { item, owner, slot } => {
            let id = nth_item(w, item);
            let _ = w.equip_item(who[owner], id, slot);
        }
        Op::Unequip { item, owner } => {
            let id = nth_item(w, item);
            let _ = w.unequip_item(who[owner], id);
        }
        Op::Transfer { item, to } => {
            let id = nth_item(w, item);
            let _ = w.transfer_item(id, who[to]);
        }
        Op::SetStack { item, size } => {
            let id = nth_item(w, item);
            w.set_stack_size(id, size);
        }
    }
}

/// Every item has exactly one place, and the indexes agree.
fn check(w: &World) -> Result<(), TestCaseError> {
    let store = w.items();
    let mut seen = 0usize;
    for owner in store.owners() {
        let pack = store.inventory(owner);
        let mut sorted: Vec<ItemId> = pack.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        prop_assert_eq!(sorted.len(), pack.len(), "an item listed twice");
        for id in pack {
            let item = store.get(*id);
            prop_assert!(item.is_some(), "a listed item exists");
            prop_assert_eq!(item.unwrap().location, ItemLocation::Inventory(owner));
        }
        seen += pack.len();
        for (slot, id) in store.equipment(owner) {
            prop_assert!(slot <= slots::MAX_SLOT);
            let item = store.get(id).unwrap();
            prop_assert_eq!(item.location, ItemLocation::Equipped { owner, slot });
            seen += 1;
        }
    }
    prop_assert_eq!(seen, store.len());
    for (_, item) in store.iter() {
        prop_assert!(item.stack_size >= 1);
        let max = w
            .base_item_table()
            .get(item.base_item)
            .map_or(1, |r| r.max_stack);
        prop_assert!(item.stack_size <= max.max(1) || item.stack_size == 1);
    }
    // Only creatures, the player and containers hold anything.
    for owner in store.owners() {
        prop_assert!(owner != door());
    }
    Ok(())
}

/// Units per template over the whole world.
fn units(store: &ItemStore) -> BTreeMap<String, u64> {
    let mut m = BTreeMap::new();
    for (_, i) in store.iter() {
        *m.entry(i.template.clone().unwrap_or_default()).or_insert(0) += u64::from(i.stack_size);
    }
    m
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_operations_keep_the_invariants_and_are_deterministic(
        ops in vec(op(), 0..60),
    ) {
        let module = items_module();
        let mut a = load(&module);
        let mut b = load(&module);
        for o in &ops {
            apply(&mut a, o);
            apply(&mut b, o);
            check(&a)?;
        }
        prop_assert_eq!(a.saved_items(), b.saved_items());
        // The saved store reads back the same.
        let json = serde_json::to_string(&a.saved_items()).unwrap();
        let back: ItemStore = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(back, a.saved_items());
    }

    #[test]
    fn transfers_and_equipment_moves_conserve_units(
        ops in vec((0usize..40, 0usize..5, 0u8..20, any::<bool>()), 0..40),
    ) {
        let mut w = load(&items_module());
        let before = units(w.items());
        for (item, to, slot, equip) in ops {
            let id = nth_item(&w, item);
            let who = holders();
            if equip {
                let _ = w.equip_item(who[to], id, slot);
            } else {
                let _ = w.transfer_item(id, who[to]);
            }
            check(&w)?;
        }
        prop_assert_eq!(units(w.items()), before);
    }
}

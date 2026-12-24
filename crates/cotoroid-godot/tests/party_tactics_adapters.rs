// SPDX-License-Identifier: GPL-3.0-or-later

//! The party tactics calls of the stepper (ADR-0056 decision 13): a party
//! member's stance, the enemy tactics setting and a companion's intent, on
//! the synthetic module (the player is its party). The `CotoroidWorld` calls
//! are glue over these (a Godot object cannot be built without Godot), so the
//! tests drive the stepper. No Godot process.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_godot::stepper::{Stepper, StepperConfig, intent_line};
use cotoroid_protocol::{CompanionItems, EnemyTactics, EntityId, PartyStance, PartyTactics};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
const PLAYER: EntityId = EntityId::new(0, 0);
const CREATURE: EntityId = EntityId::new(1, 0);

fn world() -> World {
    let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
    files.insert("nwscript.nss".into(), NSS.to_vec());
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(&name).expect("key"), bytes);
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("synthetic module")
        .world
}

fn run(s: &mut Stepper, ticks: u32) {
    for _ in 0..ticks {
        s.advance(DT);
    }
}

#[test]
fn a_stance_round_trips_through_the_stepper_adr0056() {
    let mut s = Stepper::with_world(world(), StepperConfig::new(0));
    run(&mut s, 2);
    assert_eq!(s.party_stance(PLAYER), PartyStance::Balanced);
    s.set_party_tactics(PartyTactics::Smart);
    s.set_party_stance(PLAYER, PartyStance::Support);
    run(&mut s, 2);
    assert_eq!(s.party_tactics(), PartyTactics::Smart);
    assert_eq!(s.party_stance(PLAYER), PartyStance::Support);
    // A creature outside the party keeps none (the core refuses it).
    s.set_party_stance(CREATURE, PartyStance::Aggressive);
    run(&mut s, 2);
    assert_eq!(s.party_stance(CREATURE), PartyStance::Balanced);
    s.set_party_stance(PLAYER, PartyStance::Balanced);
    run(&mut s, 2);
    assert_eq!(s.party_stance(PLAYER), PartyStance::Balanced);
}

#[test]
fn the_enemy_setting_round_trips_and_the_leader_has_no_intent_adr0056() {
    let mut s = Stepper::with_world(world(), StepperConfig::new(0));
    run(&mut s, 2);
    assert_eq!(s.enemy_tactics(), EnemyTactics::Classic);
    s.set_enemy_tactics(EnemyTactics::Smart);
    s.set_party_tactics(PartyTactics::Smart);
    run(&mut s, 2);
    assert_eq!(s.enemy_tactics(), EnemyTactics::Smart);
    // The leader is the player's: the tactician never decides for it.
    assert_eq!(s.party_intent(PLAYER), None);
    assert_eq!(s.party_intent_row(PLAYER), None);
    assert_eq!(intent_line("retreat", "", ""), "Falling back");
}

#[test]
fn a_slot_stance_for_a_slot_the_table_lacks_is_refused_adr0056() {
    let mut s = Stepper::with_world(world(), StepperConfig::new(0));
    run(&mut s, 2);
    // The synthetic module's party table is empty: the core refuses the slot
    // and nothing is kept (the accepted path is `party_screen.rs` in core).
    s.set_slot_stance(0, PartyStance::Support);
    run(&mut s, 2);
    assert!(s.snapshot().party_stances.is_empty());
    assert_eq!(s.party_stance(PLAYER), PartyStance::Balanced);
}

#[test]
fn the_companion_items_setting_round_trips() {
    let mut s = Stepper::with_world(world(), StepperConfig::new(0));
    run(&mut s, 2);
    assert_eq!(s.companion_items(), CompanionItems::default());
    assert!(s.companion_items().healing && s.companion_items().buffs);
    s.set_companion_items(CompanionItems {
        healing: false,
        buffs: true,
    });
    run(&mut s, 2);
    assert_eq!(
        s.companion_items(),
        CompanionItems {
            healing: false,
            buffs: true
        }
    );
    s.set_companion_items(CompanionItems {
        healing: true,
        buffs: false,
    });
    run(&mut s, 2);
    assert!(!s.companion_items().buffs && s.companion_items().healing);
}

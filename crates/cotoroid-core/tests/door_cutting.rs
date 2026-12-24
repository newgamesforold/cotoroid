// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Door cutting: a door with a high hardness takes
//! nothing from an ordinary weapon, and a hit with a weapon carrying
//! `ITEM_PROPERTY_DOORCUTTING` takes every hit point of a door or placeable,
//! when the profile's `nwscript.nss` declares the property. A profile that
//! does not behaves as before. In KotOR II any lightsaber ignores a door's
//! hardness (`GameTraits::lightsabers_cut_doors`). No game content.

use crate::combat_common;
use crate::dialogue_common::{DLG, bytes, start_from_creature, two_step};
use crate::scripts_common;
use crate::use_common::{bash, load, locked_door, module, run, send};

use cotoroid_core::items::slots::RIGHT_WEAPON;
use cotoroid_core::items::{Item, ItemLocation};
use cotoroid_core::{ItemProp, ROUND_TICKS, World};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CommandOutcome, PlayContext};
use cotoroid_resources::GameId;

use scripts_common::TestModule;

use crate::interact_common::door;
use combat_common::player;

const DOORCUTTING: i32 = 64;
const DOORSABERING: i32 = 65;
const HARDNESS: u8 = 50;
const HP: i16 = 30;

fn nss_with_constants() -> Vec<u8> {
    let mut nss = scripts_common::NSS.to_vec();
    nss.extend_from_slice(
        b"
int ITEM_PROPERTY_DOORCUTTING = 64;
int ITEM_PROPERTY_DOORSABERING = 65;
",
    );
    nss
}

fn door_world(declared: bool, prop: Option<i32>) -> World {
    door_world_with(declared.then(nss_with_constants), prop)
}

fn door_world_with(nss: Option<Vec<u8>>, prop: Option<i32>) -> World {
    armed(&cutting_module(nss), prop)
}

fn cutting_module(nss: Option<Vec<u8>>) -> TestModule {
    let mut m = module();
    locked_door(&mut m);
    m.set("syn_d.utd", "HP", Value::Short(HP));
    m.set("syn_d.utd", "CurrentHP", Value::Short(HP));
    m.set("syn_d.utd", "Hardness", Value::Byte(HARDNESS));
    if let Some(nss) = nss {
        m.file("nwscript.nss", nss);
    }
    m
}

/// The module's world with the blade, with `prop`, in the player's hand.
fn armed(m: &TestModule, prop: Option<i32>) -> World {
    let mut world = load(m);
    world
        .add_item(Item {
            template: None,
            tag: "syn_blade".into(),
            // The synthetic `baseitems` row 0: 1d8, melee.
            base_item: 0,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: u32::from(prop.is_some()),
            props: prop
                .map(|name| {
                    vec![ItemProp {
                        name,
                        ..Default::default()
                    }]
                })
                .unwrap_or_default(),
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location: ItemLocation::Equipped {
                owner: player(),
                slot: RIGHT_WEAPON,
            },
        })
        .expect("equips");
    let rolls: Vec<u32> = (0..8).flat_map(|_| [12, 8]).collect();
    world.force_combat_rolls(&rolls);
    world
}

/// Bashes the door for a few rounds; (hit points left, destroyed, hits with
/// a door-cutting weapon).
fn bash_it(mut world: World) -> (i32, bool, u64) {
    let (outcome, _) = send(&mut world, 1, bash(door()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    run(&mut world, 6 * ROUND_TICKS);
    // A destroyed door with no link is removed (ADR-0030 amendment 28).
    let removed = world.interactable(door()).is_none();
    (
        world.durability(door()).map_or(0, |d| d.hp),
        removed || world.object_destroyed(door()),
        world.use_stats().door_cutting_hits,
    )
}

#[test]
fn an_ordinary_weapon_does_not_hurt_a_hard_door() {
    let (hp, destroyed, cuts) = bash_it(door_world(true, None));
    assert_eq!((i32::from(HP), false, 0), (hp, destroyed, cuts));
}

/// The door has more hit points than any blow takes.
fn one_blow(min_one_hp: bool) -> (i32, bool, u64) {
    let mut m = cutting_module(Some(nss_with_constants()));
    m.set("syn_d.utd", "HP", Value::Short(500));
    m.set("syn_d.utd", "CurrentHP", Value::Short(500));
    m.set("syn_d.utd", "Min1HP", Value::Byte(u8::from(min_one_hp)));
    bash_it(armed(&m, Some(DOORCUTTING)))
}

#[test]
fn one_hit_of_a_door_cutting_weapon_breaks_the_door() {
    assert_eq!((0, true, 1), one_blow(false));
}

/// A door marked to keep one hit point stands.
#[test]
fn a_door_marked_min1hp_is_never_destroyed() {
    let (hp, destroyed, cuts) = one_blow(true);
    assert_eq!((1, false), (hp, destroyed));
    assert!(cuts > 1, "and takes every further blow: {cuts}");
}

/// The door-sabering property does nothing.
#[test]
fn a_door_sabering_weapon_meets_the_hardness() {
    let (hp, destroyed, cuts) = bash_it(door_world(true, Some(DOORSABERING)));
    assert_eq!((i32::from(HP), false, 0), (hp, destroyed, cuts));
}

#[test]
fn another_property_does_not_cut() {
    let (hp, _, cuts) = bash_it(door_world(true, Some(5)));
    assert_eq!((hp, cuts), (i32::from(HP), 0));
}

#[test]
fn a_profile_without_the_constants_has_no_door_cutting_weapon() {
    let (hp, destroyed, cuts) = bash_it(door_world(false, Some(DOORCUTTING)));
    assert_eq!((i32::from(HP), false, 0), (hp, destroyed, cuts));
}

/// A world whose blade is a lightsaber: the synthetic script header names its
/// base item as one. It carries no door property.
fn lightsaber_world(game: GameId) -> World {
    let mut nss = nss_with_constants();
    nss.extend_from_slice(b"int BASE_ITEM_LIGHTSABER = 0;\n");
    let mut w = door_world_with(Some(nss), None);
    w.set_game_for_test(game);
    w
}

#[test]
fn any_lightsaber_cuts_a_door_in_kotor_ii() {
    let (hp, destroyed, cuts) = bash_it(lightsaber_world(GameId::K2));
    assert!(cuts >= 1);
    assert_eq!((0, true), (hp, destroyed));
}

#[test]
fn a_lightsaber_meets_the_hardness_in_kotor_i() {
    let (hp, destroyed, cuts) = bash_it(lightsaber_world(GameId::K1));
    assert_eq!((i32::from(HP), false, 0), (hp, destroyed, cuts));
}

/// (ADR-0012 amendment 36) A door whose script talks at every attack, before
/// the blow lands: the blow still counts.
#[test]
fn a_blow_at_a_door_that_talks_when_hit_lands_adr0012_a36() {
    let mut m = module();
    locked_door(&mut m);
    m.set("syn_d.utd", "HP", Value::Short(HP));
    m.set("syn_d.utd", "CurrentHP", Value::Short(HP));
    m.set("syn_d.utd", "Hardness", Value::Byte(0));
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script("syn_talks", start_from_creature(DLG));
    m.hook("syn_d.utd", "OnMeleeAttacked", "syn_talks");
    let mut world = load(&m);
    world.force_combat_rolls(&[12, 8, 12, 8, 12, 8]);
    let (outcome, _) = send(&mut world, 1, bash(door()));
    assert!(
        matches!(outcome, CommandOutcome::Accepted { .. }),
        "{outcome:?}"
    );
    run(&mut world, ROUND_TICKS);
    assert!(
        matches!(world.control().context(), PlayContext::Conversation { .. }),
        "the door's script talks"
    );
    let hp = world.durability(door()).expect("durability").hp;
    assert!(hp < i32::from(HP), "the blow landed: {hp}");
}

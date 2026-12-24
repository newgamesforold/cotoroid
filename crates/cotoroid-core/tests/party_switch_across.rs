// SPDX-License-Identifier: GPL-3.0-or-later

//! A character the player was switched to (`SwitchPlayerCharacter`) crosses
//! a module change on its own and is switched back in another module
//! (ADR-0027 amendment 22). KotOR II sends a droid alone through two modules
//! and gives the main character back in a third; before, the switch named
//! the droid's id of the first module, so the module entered had no player
//! and the items of the pack went to nobody.

use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{SaveInfo, save_world};
use cotoroid_formats::gff::{LocString, LocSubstring, Value};
use cotoroid_save::native::NativeSave;

use cotoroid_protocol::{CoreEvent, EntityKind};
use party_common::*;
use scripts_common::{E, d, s};
use transition_common::{MOD_A, MOD_B, WP_A_IN_TRIGGER, WP_B_IN, module_b, source};

const TMPL: &str = "sw_t";
const TMPL_TAG: &str = "SW_T";

/// Module A with a companion template made available in slot 2 at load.
fn world() -> World {
    let mut a = module();
    let utc = a.current("syn_c.utc").expect("template");
    a.file(&format!("{TMPL}.utc"), utc);
    a.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    a.set(
        &format!("{TMPL}.utc"),
        "FirstName",
        Value::LocString(LocString {
            strref: None,
            substrings: vec![LocSubstring {
                id: 0,
                text: "Ubi".to_owned(),
            }],
        }),
    );
    a.script(
        "sw_load",
        vec![d("AddAvailableNPCByTemplate", vec![E::I(2), s(TMPL)])],
    )
    .on_module_load("sw_load");
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    w
}

fn saved_holds(w: &World, name: &str) -> bool {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let payload = NativeSave::parse(&bytes).expect("parses").payload;
    payload.windows(name.len()).any(|x| x == name.as_bytes())
}

#[test]
fn a_switched_character_crosses_a_module_change_as_the_player() {
    let mut w = world();
    let pc = w.player().expect("a player");
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    let t = w.player().expect("switched");
    assert_ne!(t, pc);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert_eq!(w.module_name(), Some(MOD_B));
    // The switched character is the player of the module entered, alone.
    let here = by_tag(&w, TMPL_TAG);
    assert_eq!(w.player(), Some(here), "GetFirstPC is the droid here");
    assert_eq!(w.control().party(), [here]);
    assert_eq!(w.control().leader(), Some(here));
    // The main character waits, carried, for the switch back.
    assert!(saved_holds(&w, "left_player"));
    assert!(saved_holds(&w, "switched"));
}

#[test]
fn the_switch_back_in_another_module_places_the_main_character_there() {
    let mut w = world();
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    let droid = by_tag(&w, TMPL_TAG);
    let spot = at(&w, droid);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let pc = w.player().expect("the main character");
    assert_ne!(pc, droid);
    assert_eq!(w.control().party(), [pc], "the main character leads alone");
    assert_eq!(w.control().leader(), Some(pc));
    assert!(ground(at(&w, pc), spot) < 100, "where the droid stood");
    // The droid stands beside it as an NPC again.
    let beside = by_tag(&w, TMPL_TAG);
    assert_ne!(beside, droid, "made again from its slot");
    assert!(!w.control().party().contains(&beside));
    assert!(!saved_holds(&w, "left_player"));
    assert_eq!(w.party().stats().switched_back_across, 1);
}

/// A module entered again holds the main character under the handle the
/// switch back gave it there, not the one of the module left: the change
/// reports where they really stand.
#[test]
fn a_module_kept_after_a_switch_back_reports_where_the_player_arrives() {
    let mut w = world();
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    w.force_transition(MOD_A, WP_A_IN_TRIGGER);
    run(&mut w, 3);
    let in_a = w.player().expect("a player");
    w.force_transition(MOD_B, WP_B_IN);
    let arrival = (0..3)
        .flat_map(|_| run(&mut w, 1))
        .find_map(|e| match e {
            CoreEvent::ModuleChanged { arrival, .. } => Some(arrival),
            _ => None,
        })
        .expect("the module changed");
    let pc = w.player().expect("a player");
    assert_ne!(pc, in_a, "another handle in this module");
    assert!(
        ground(arrival, at(&w, pc)) < 100,
        "{arrival:?} is where the player stands"
    );
}

/// A module the switched character visited keeps its player creature; when
/// the main character comes there later, under no name of their own, the
/// other's name does not stay on them (ADR-0027 amendment 30).
#[test]
fn the_main_character_does_not_take_the_name_the_switched_one_left() {
    let mut w = world();
    let own = w.creature_display_name(w.player().expect("a player"));
    assert_ne!(own.as_deref(), Some("Ubi"));
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    for (module, waypoint) in [(MOD_B, WP_B_IN), (MOD_A, WP_A_IN_TRIGGER)] {
        w.force_transition(module, waypoint);
        run(&mut w, 3);
        let here = w.player().expect("switched");
        assert_eq!(w.creature_display_name(here).as_deref(), Some("Ubi"));
    }
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    for (module, waypoint) in [(MOD_B, WP_B_IN), (MOD_A, WP_A_IN_TRIGGER)] {
        w.force_transition(module, waypoint);
        run(&mut w, 3);
        let pc = w.player().expect("the main character");
        assert_eq!(w.creature_display_name(pc), own, "{module}");
    }
}

/// A module a switched character left keeps its player creature under that
/// character's tag. Once the main character has been there since, the tag
/// finds nobody (ADR-0027 amendment 38): KotOR II adds a companion to the
/// party by her tag, and found the leader.
#[test]
fn the_tag_a_switched_character_left_does_not_stay_on_the_player_creature() {
    let tagged = |w: &World| {
        w.scripts()
            .and_then(|s| s.tags.get(&TMPL_TAG.to_ascii_lowercase()))
            .cloned()
            .unwrap_or_default()
    };
    let mut w = world();
    let no_tag = tagged(&w);
    assert!(no_tag.is_empty());
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    for (module, waypoint) in [(MOD_B, WP_B_IN), (MOD_A, WP_A_IN_TRIGGER)] {
        w.force_transition(module, waypoint);
        run(&mut w, 3);
        assert_eq!(tagged(&w), [w.player().expect("switched")]);
    }
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    // B was left by the switched character; nobody there has the tag now.
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    let pc = w.player().expect("the main character");
    assert!(
        !tagged(&w).contains(&pc),
        "the main character answers to the companion's tag"
    );
    assert!(
        !w.scripts()
            .is_some_and(|s| s.tags.get("").is_some_and(|l| l.contains(&pc))),
        "and to no empty one"
    );
}

/// A companion who crossed a module as the player creature and was set beside
/// the main character again is a creature like any other: a script can add
/// them to the party (ADR-0027 amendment 39).
#[test]
fn a_companion_who_crossed_a_module_as_the_player_can_join_the_party() {
    let mut w = world();
    assert!(w.party_switch_character(2));
    run(&mut w, 1);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert!(w.party_switch_character(-1));
    run(&mut w, 2);
    let beside = by_tag(&w, TMPL_TAG);
    let kind = |w: &World, id| w.descriptor_of(id).expect("stands").kind;
    assert_eq!(kind(&w, beside), EntityKind::Creature);
    assert_eq!(kind(&w, w.player().expect("a player")), EntityKind::Player);
    assert_eq!(w.party_add_member(2, beside), Ok(()));
    assert!(w.control().party().contains(&beside));
}

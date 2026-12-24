// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! `RemoveNPCFromPartyToBase` (KotOR II, ADR-0027 amendment 25): the member
//! leaves the party and the area at once and stays available. Synthetic
//! module only; no game content.

use crate::k2_common::K2Module;
use crate::party_common::*;
use crate::scripts_common::{E, St, TestModule, call, d, s};

use cotoroid_core::World;
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{CoreEvent, PartyLeaveReason};

const TMPL: &str = "pa_t";
const TMPL_TAG: &str = "PA_T";

fn here() -> E {
    call("GetLocation", vec![call("GetFirstPC", vec![])])
}

fn print(e: E) -> St {
    d("PrintInteger", vec![e])
}

/// The ints the load script printed.
fn printed(w: &World) -> Vec<String> {
    w.scripts()
        .expect("scripts on")
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

/// NPC 0 made from the template, placed where the player stands and taken
/// into the party; then `body`.
fn on_load(body: Vec<St>) -> (World, Vec<CoreEvent>) {
    let mut m: TestModule = module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    m.with_k2_nss();
    m.file("repute.2da", crate::combat_common::repute());
    let mut all = vec![
        d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]),
        d("SpawnAvailableNPC", vec![E::I(0), here()]),
        d("AddPartyMember", vec![E::I(0), obj(TMPL_TAG)]),
    ];
    all.extend(body);
    m.k2_script("pa_load", all);
    m.on_module_load("pa_load");
    let mut w = load(&m);
    let events = run(&mut w, 3);
    (w, events)
}

fn send() -> E {
    call("RemoveNPCFromPartyToBase", vec![E::I(0)])
}

#[test]
fn a_member_sent_to_the_base_leaves_the_party_and_the_area_and_stays_available() {
    let (w, events) = on_load(vec![
        print(call("IsNPCPartyMember", vec![E::I(0)])),
        print(send()),
        print(call("IsNPCPartyMember", vec![E::I(0)])),
        print(call("IsAvailableCreature", vec![E::I(0)])),
        print(call("GetIsObjectValid", vec![obj(TMPL_TAG)])),
        // No member any more: nothing to send.
        print(send()),
        print(call("RemoveNPCFromPartyToBase", vec![E::I(7)])),
    ]);
    assert_eq!(printed(&w), ["1", "1", "0", "1", "0", "0", "0"]);
    assert_eq!(w.control().party(), [player()]);
    assert_eq!(w.party().slot(0).map(|s| s.entity), Some(None));
    let left: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PartyMemberLeft { npc, reason, .. } => Some((*npc, *reason)),
            _ => None,
        })
        .collect();
    assert_eq!(left, [(0, PartyLeaveReason::Removed)], "reported once");
}

/// (ADR-0027 amendment 50) A scene makes a companion, turns them hostile and
/// takes them away: the next one made from the table is no enemy.
#[test]
fn no_companion_waits_at_the_table_as_an_enemy() {
    let friend = || {
        call(
            "GetFactionEqual",
            vec![obj(TMPL_TAG), call("GetFirstPC", vec![])],
        )
    };
    let (w, _) = on_load(vec![
        d("RemovePartyMember", vec![E::I(0)]),
        d("ChangeToStandardFaction", vec![obj(TMPL_TAG), E::I(1)]),
        print(call(
            "GetIsEnemy",
            vec![obj(TMPL_TAG), call("GetFirstPC", vec![])],
        )),
        print(send()),
        d("SpawnAvailableNPC", vec![E::I(0), here()]),
        print(call(
            "GetIsEnemy",
            vec![obj(TMPL_TAG), call("GetFirstPC", vec![])],
        )),
        print(friend()),
    ]);
    assert_eq!(printed(&w), ["1", "1", "0", "1"]);
}

#[test]
fn one_who_is_no_member_is_sent_to_the_base_too() {
    let (w, events) = on_load(vec![
        d("RemovePartyMember", vec![E::I(0)]),
        print(send()),
        print(call("IsAvailableCreature", vec![E::I(0)])),
        print(call("GetIsObjectValid", vec![obj(TMPL_TAG)])),
    ]);
    assert_eq!(printed(&w), ["1", "1", "0"]);
    assert_eq!(w.party().slot(0).map(|s| s.entity), Some(None));
    let left = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::PartyMemberLeft { .. }))
        .count();
    assert_eq!(left, 1, "by RemovePartyMember alone");
}

#[test]
fn one_sent_to_the_base_is_placed_again_by_the_same_script() {
    let (w, _) = on_load(vec![
        print(send()),
        d("SpawnAvailableNPC", vec![E::I(0), here()]),
    ]);
    assert_eq!(printed(&w), ["1"]);
    let standing = w
        .party()
        .slot(0)
        .and_then(|s| s.entity)
        .expect("placed aboard");
    assert!(w.contains(standing));
    assert!(!w.control().in_party(standing), "aboard, not in the party");
}

/// A script that clears the crew and places it again in one go (ADR-0027
/// amendment 28): the body destroyed a moment before is not the one standing
/// there, so the companion is made again, as they were.
#[test]
fn one_destroyed_by_the_script_is_placed_again_by_the_same_script() {
    let (mut w, events) = on_load(vec![
        d("RemovePartyMember", vec![E::I(0)]),
        d(
            "AdjustCreatureAttributes",
            vec![obj(TMPL_TAG), E::I(0), E::I(3)],
        ),
        d(
            "DestroyObject",
            vec![obj(TMPL_TAG), E::F(0.0), E::I(0), E::F(0.0)],
        ),
        print(call("GetIsObjectValid", vec![obj(TMPL_TAG)])),
        d("SpawnAvailableNPC", vec![E::I(0), here()]),
        print(call("GetIsObjectValid", vec![obj(TMPL_TAG)])),
    ]);
    run(&mut w, 30);
    assert_eq!(printed(&w), ["1", "1"], "valid until the script ends");
    let standing = w
        .party()
        .slot(0)
        .and_then(|s| s.entity)
        .expect("placed again");
    assert!(w.contains(standing));
    let made = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::NpcSpawned { .. }))
        .count();
    let gone = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::EntityDestroyed { .. }))
        .count();
    assert_eq!((made, gone), (2, 1), "one body at a time");
}

/// One whose destruction is still to come stands where they are until then.
#[test]
fn one_to_be_destroyed_later_is_answered_as_standing() {
    let (w, events) = on_load(vec![
        d("RemovePartyMember", vec![E::I(0)]),
        d(
            "DestroyObject",
            vec![obj(TMPL_TAG), E::F(5.0), E::I(0), E::F(0.0)],
        ),
        d("SpawnAvailableNPC", vec![E::I(0), here()]),
    ]);
    let made = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::NpcSpawned { .. }))
        .count();
    assert_eq!(made, 1);
    assert!(w.party().slot(0).and_then(|s| s.entity).is_some());
}

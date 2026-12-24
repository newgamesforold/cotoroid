// SPDX-License-Identifier: GPL-3.0-or-later

//! The party's protection during a conversation
//! (ADR-0012 amendment 23), on the synthetic combat module with a conversation
//! the creature starts at load. World time runs on: the creature's heartbeat
//! fires, and non-party creatures take damage. The party takes none, a party
//! member's attack waits, and poison does not act, until the conversation
//! ends.

use crate::combat_common;
use crate::dialogue_common;
use crate::scripts_common;

use combat_common::{creature, hp, idle, player};
use cotoroid_core::World;
use cotoroid_protocol::{CoreEvent, PlayContext};
use cotoroid_resources::GameId;
use dialogue_common::{DLG, bytes, cmd, select, start_from_creature, two_step, until_awaiting};
use scripts_common::{E, St, TestModule, act, call, d, tag};

const INSTANT: i32 = 0;
const PERMANENT: i32 = 2;

fn pc() -> E {
    call("GetFirstPC", vec![])
}

fn apply(duration: i32, effect: E, target: E) -> St {
    d(
        "ApplyEffectToObject",
        vec![E::I(duration), effect, target, E::F(0.0)],
    )
}

fn damage(n: i32) -> E {
    call("EffectDamage", vec![E::I(n)])
}

/// The combat module with the two-step conversation started at load, after
/// `before` has run, and `beat` as the creature's heartbeat.
fn module(before: Vec<St>, beat: Vec<St>) -> TestModule {
    let mut m = combat_common::module();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    let mut load = before;
    load.extend(start_from_creature(DLG));
    m.script("syn_start", load);
    m.on_module_load("syn_start");
    m.script("syn_beat", beat);
    m.hook("syn_c.utc", "ScriptHeartbeat", "syn_beat");
    m
}

fn in_conversation(w: &World) -> bool {
    matches!(w.control().context(), PlayContext::Conversation { .. })
}

/// Steps until the conversation waits for a reply and returns its node.
fn talk(w: &mut World) -> cotoroid_protocol::DialogueNodeId {
    let (_, snap) = until_awaiting(w, 600);
    snap.dialogue.as_ref().expect("a dialogue").node
}

fn end(w: &mut World, node: cotoroid_protocol::DialogueNodeId) {
    let (events, _) = w.step(&[cmd(1, select(node, 1))]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueEnded { .. }))
    );
    assert!(!in_conversation(w));
}

fn shielded(w: &World, what: &str) -> u64 {
    w.combat_stats()
        .conversation_party
        .get(what)
        .copied()
        .unwrap_or(0)
}

#[test]
fn the_party_takes_no_damage_in_a_conversation_and_others_do() {
    // Each beat hurts the player and the creature by 1.
    let beat = vec![
        apply(INSTANT, damage(1), pc()),
        apply(INSTANT, damage(1), tag("SYN_CREATURE")),
    ];
    let mut w = combat_common::load(&module(vec![], beat), 0);
    let node = talk(&mut w);
    let (pc0, c0) = (hp(&w, player()), hp(&w, creature()));
    idle(&mut w, 600);
    assert!(in_conversation(&w));
    assert_eq!(hp(&w, player()), pc0, "the party is shielded");
    let lost = c0 - hp(&w, creature());
    assert!((2..=4).contains(&lost), "the creature lost {lost}");
    assert_eq!(
        shielded(&w, "damage_shielded"),
        u64::try_from(lost).unwrap()
    );
    end(&mut w, node);
    idle(&mut w, 300);
    assert!(
        hp(&w, player()) < pc0,
        "hurt again once the conversation ends"
    );
}

#[test]
fn a_party_members_attack_waits_out_a_conversation() {
    // The creature's first beat, in the conversation, orders the player to
    // attack it (once).
    let once = call("GetLocalBoolean", vec![tag("SYN_CREATURE"), E::I(0)]);
    let beat = vec![St::If(
        once,
        vec![],
        vec![
            d(
                "SetLocalBoolean",
                vec![tag("SYN_CREATURE"), E::I(0), E::I(1)],
            ),
            d(
                "AssignCommand",
                vec![
                    pc(),
                    act(vec![d("ActionAttack", vec![tag("SYN_CREATURE"), E::I(0)])]),
                ],
            ),
        ],
    )];
    let mut w = combat_common::load(&module(vec![], beat), 0);
    let node = talk(&mut w);
    let events = idle(&mut w, 600);
    assert!(in_conversation(&w));
    assert!(shielded(&w, "attack_held") > 0);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { .. })),
        "no round while the conversation is open"
    );
    end(&mut w, node);
    let events = idle(&mut w, 600);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackResolved { .. })),
        "the attack goes on once it ends"
    );
}

#[test]
fn poison_does_not_act_in_a_conversation() {
    // A table-less poison: 1 point at each 180-tick round of its age.
    let before = vec![apply(
        PERMANENT,
        call("EffectPoison", vec![E::I(3)]),
        tag("SYN_CREATURE"),
    )];
    let mut w = combat_common::load(&module(before, vec![]), 0);
    let node = talk(&mut w);
    let c0 = hp(&w, creature());
    idle(&mut w, 600);
    assert!(in_conversation(&w));
    assert_eq!(hp(&w, creature()), c0, "no poison beat in a conversation");
    assert!(
        w.effect_stats()
            .over_time
            .get("poison_held_in_conversation")
            .is_some_and(|n| *n >= 3)
    );
    end(&mut w, node);
    idle(&mut w, 400);
    assert!(hp(&w, creature()) < c0, "poison acts again once it ends");
}

/// With a companion in the lead a conversation's scripts speak to the main
/// character in KotOR I and to the companion
/// in KotOR II. `GetFirstPC` is the main character in both.
#[test]
fn the_pc_speaker_is_the_leader_in_kotor_two_only() {
    let set = |who: &'static str, slot: i32| {
        d(
            "SetLocalNumber",
            vec![call(who, vec![]), E::I(slot), E::I(7)],
        )
    };
    for (game, companion) in [
        (GameId::K1, false),
        (GameId::K1, true),
        (GameId::K2, false),
        (GameId::K2, true),
    ] {
        let mut m = combat_common::module();
        m.script(
            "syn_beat",
            vec![set("GetPCSpeaker", 3), set("GetFirstPC", 4)],
        );
        m.hook("syn_c.utc", "ScriptHeartbeat", "syn_beat");
        let mut w = m.load(cotoroid_core::script::ScriptMode::Strict).world;
        w.set_game_for_test(game);
        let speaker = if companion && game == GameId::K2 {
            creature()
        } else {
            player()
        };
        if companion {
            w.party_add_member(0, creature()).expect("joins");
            w.party_set_leader(creature(), cotoroid_protocol::LeaderCause::Script)
                .expect("leads");
        }
        idle(&mut w, 400);
        let number = |id, slot: u8| {
            let o = &w.scripts().expect("scripts").objects[&id];
            o.locals.numbers.get(&slot).copied().unwrap_or(0)
        };
        for id in [player(), creature()] {
            assert_eq!(number(id, 3), if id == speaker { 7 } else { 0 });
            assert_eq!(number(id, 4), if id == player() { 7 } else { 0 });
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! What a conversation does to action queues, and the gates of a scripted
//! start that differ between the games (ADR-0018 amendments 44 and 46): every
//! tick of a conversation empties the queues of the creatures hostile to the
//! party; a KotOR II start clears the queue it joins unless told not to, and
//! adds nothing while the party has no health left; a delayed script's start
//! is judged when it runs.
//! All on the synthetic module; nothing comes from game content.

use crate::combat_common;
use crate::dialogue_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::Value;
use cotoroid_ncs::ActionRegistry;
use cotoroid_protocol::{CoreEvent, EntityId};
use cotoroid_resources::GameId;

use dialogue_common::{
    DLG, bytes, cmd, conversation, creature, entries_entered, entry, link, player, reply, run,
    select, two_step, until_awaiting,
};
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

/// The kinds of what waits in `id`'s queue, front first.
fn queue(w: &World, id: EntityId) -> Vec<&'static str> {
    w.scripts()
        .and_then(|s| s.objects.get(&id))
        .map(|o| o.actions.iter().map(|q| q.action.kind_name()).collect())
        .unwrap_or_default()
}

fn started(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStarted { dialogue, .. } => Some(dialogue.clone()),
            _ => None,
        })
        .collect()
}

fn wait(seconds: f32) -> St {
    d("ActionWait", vec![E::F(seconds)])
}

/// `ActionStartConversation(GetFirstPC(), dialogue)` with no walk.
fn start(dialogue: &str) -> St {
    d(
        "ActionStartConversation",
        vec![
            call("GetFirstPC", vec![]),
            s(dialogue),
            E::I(0),
            E::I(0),
            E::I(1),
        ],
    )
}

/// A module whose load has the creature run `body`.
fn module(body: Vec<St>) -> TestModule {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script(
        "syn_load",
        vec![d("AssignCommand", vec![tag("SYN_CREATURE"), act(body)])],
    );
    m.on_module_load("syn_load");
    m
}

/// The module loaded for `game`, the main character and the creature with
/// hit points (the synthetic sheets have none, and KotOR II refuses a start
/// from a party with no health left).
fn world(m: &TestModule, game: GameId) -> World {
    let mut w = m.load(ScriptMode::Strict).world;
    w.set_game_for_test(game);
    assert!(w.set_test_hit_points(player(), 10));
    assert!(w.set_test_hit_points(creature(), 10));
    w
}

fn gate(w: &World, key: &str) -> u64 {
    w.dialogue_stats()
        .and_then(|s| s.start_gates.get(key).copied())
        .unwrap_or(0)
}

// ---- a running conversation and the queues of hostile creatures -------------

/// `m` with the creature hostile to the party.
fn hostile(mut m: TestModule) -> TestModule {
    m.file("repute.2da", combat_common::repute());
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    m
}

/// The conversation's owner, hostile and outside the party: what it had
/// queued behind its start goes, and a conversation start behind it stays, in
/// its order.
#[test]
fn a_hostile_owner_loses_its_queue() {
    for (game, stripped) in [(GameId::K2, 1), (GameId::K1, 2)] {
        let m = hostile(module(vec![
            start(DLG),
            wait(30.0),
            start("syn_other"),
            wait(30.0),
        ]));
        let mut w = world(&m, game);
        let (events, _) = run(&mut w, 10);
        assert_eq!(started(&events), [DLG], "{game:?}");
        assert_eq!(queue(&w, creature()), ["start_conversation"], "{game:?}");
        assert_eq!(gate(&w, "stripped"), stripped, "{game:?}");
    }
}

/// An owner that is not hostile keeps its queue.
#[test]
fn an_owner_that_is_not_hostile_keeps_its_queue() {
    for game in [GameId::K1, GameId::K2] {
        let mut w = world(&module(vec![start(DLG), wait(30.0)]), game);
        let (events, _) = run(&mut w, 10);
        assert_eq!(started(&events), [DLG], "{game:?}");
        assert_eq!(queue(&w, creature()), ["wait"], "{game:?}");
        assert_eq!(gate(&w, "stripped"), 0, "{game:?}");
    }
}

/// A module whose placeable talks with the player while the creature, outside
/// the conversation, waits.
fn bystander_module(body: Vec<St>, dlg: &cotoroid_formats::dlg::Dlg) -> TestModule {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(dlg));
    m.script(
        "syn_load",
        vec![
            d("AssignCommand", vec![tag("SYN_PLC"), act(vec![start(DLG)])]),
            d("AssignCommand", vec![tag("SYN_CREATURE"), act(body)]),
        ],
    );
    m.on_module_load("syn_load");
    m
}

/// A hostile creature that takes no part in the conversation loses its queue
/// too, wherever it stands, and what is queued on it later goes as well, also
/// while the conversation is paused. One that is not hostile keeps its queue.
#[test]
fn a_hostile_bystander_loses_its_queue_at_every_tick() {
    for game in [GameId::K1, GameId::K2] {
        let mut w = world(
            &hostile(bystander_module(vec![wait(30.0)], &two_step())),
            game,
        );
        assert!(w.test_set_position(
            creature(),
            cotoroid_protocol::Position {
                x_mm: 60_000,
                y_mm: 60_000,
                z_mm: 0,
            }
        ));
        until_awaiting(&mut w, 200);
        assert!(queue(&w, creature()).is_empty(), "{game:?}");
        w.pause_conversation(true);
        w.queue_animate_for_test(creature());
        assert_eq!(queue(&w, creature()).len(), 1, "{game:?}");
        run(&mut w, 1);
        assert!(queue(&w, creature()).is_empty(), "{game:?}: while paused");

        let mut w = world(&bystander_module(vec![wait(30.0)], &two_step()), game);
        until_awaiting(&mut w, 200);
        assert_eq!(queue(&w, creature()), ["wait"], "{game:?}: not hostile");
    }
}

/// A bark leaves every queue alone.
#[test]
fn a_bark_strips_no_queue() {
    let line = two_step().entries[0].text.clone();
    let dlg = conversation(
        vec![entry(line, vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    let mut w = world(
        &hostile(bystander_module(vec![wait(30.0)], &dlg)),
        GameId::K1,
    );
    let (events, snap) = run(&mut w, 5);
    assert_eq!(started(&events), [DLG]);
    assert_eq!(
        snap.dialogue.expect("showing").kind,
        cotoroid_protocol::DialogueKind::Bark
    );
    assert_eq!(queue(&w, creature()), ["wait"]);
}

/// What a reply's script queues on an owner that is not hostile stays.
#[test]
fn what_a_reply_queues_on_its_owner_stays() {
    for game in [GameId::K1, GameId::K2] {
        let mut dlg = two_step();
        dlg.replies[0].script = Some(cotoroid_formats::gff::ResRef::new("syn_rwait"));
        let mut m = module(vec![start(DLG)]);
        m.file(&format!("{DLG}.dlg"), bytes(&dlg));
        m.script("syn_rwait", vec![wait(30.0)]);
        let mut w = world(&m, game);
        let (_, snap) = until_awaiting(&mut w, 200);
        let node = snap.dialogue.as_ref().expect("talking").node;
        let (events, _) = w.step(&[cmd(1, select(node, 0))]);
        assert!(entries_entered(&events).contains(&1), "{game:?}");
        run(&mut w, 3);
        assert_eq!(queue(&w, creature()), ["wait"], "{game:?}");
    }
}

/// A party member keeps what it had queued, whatever its faction.
#[test]
fn a_party_member_keeps_its_queue() {
    let m = module(vec![start(DLG), wait(30.0)]);
    let mut w = world(&m, GameId::K2);
    w.party_add_member(0, creature()).expect("joins");
    let (events, _) = run(&mut w, 10);
    assert_eq!(started(&events), [DLG]);
    assert_eq!(queue(&w, creature()), ["wait"]);
    assert_eq!(gate(&w, "stripped"), 0);
}

// ---- KotOR II: a start clears the queue it joins ----------------------------

/// The synthetic `nwscript.nss` with KotOR II's `ActionStartConversation`
/// (three more arguments, the same routine number).
fn k2_nss() -> Vec<u8> {
    let nss = String::from_utf8(scripts_common::NSS.to_vec()).expect("text");
    let k1 = "int bUseLeader = FALSE);";
    assert_eq!(nss.matches(k1).count(), 1, "one declaration to widen");
    nss.replace(
        k1,
        "int bUseLeader = FALSE, int nBarkX = -1, int nBarkY = -1, int bDontClearAllActions = 0);",
    )
    .into_bytes()
}

/// A module whose load has the creature wait, then start the conversation,
/// compiled against KotOR II's declaration, with `bDontClearAllActions`.
fn k2_module(dont_clear: i32) -> TestModule {
    let nss = k2_nss();
    let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
    let mut m = TestModule::new();
    m.file("nwscript.nss", nss);
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    let mut args = vec![
        call("GetFirstPC", vec![]),
        s(DLG),
        E::I(0),
        E::I(0),
        E::I(1),
    ];
    args.extend((0..6).map(|_| s("")));
    args.extend([E::I(0), E::I(-1), E::I(-1), E::I(dont_clear)]);
    m.script_for(
        &reg,
        "syn_load",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![wait(30.0), d("ActionStartConversation", args)]),
            ],
        )],
    );
    m.on_module_load("syn_load");
    m
}

/// In KotOR II the start clears the wait queued before it and the
/// conversation opens at once; with `bDontClearAllActions` the wait stays and
/// holds the start. KotOR I never clears.
#[test]
fn a_kotor_two_start_clears_the_queue_it_joins_unless_told_not_to() {
    for (game, dont_clear, opens) in [
        (GameId::K2, 0, true),
        (GameId::K2, 1, false),
        (GameId::K1, 0, false),
    ] {
        let mut w = world(&k2_module(dont_clear), game);
        let (events, _) = run(&mut w, 20);
        let what = format!("{game:?} bDontClearAllActions {dont_clear}");
        assert_eq!(!started(&events).is_empty(), opens, "{what}");
        assert_eq!(gate(&w, "cleared_queue") > 0, opens, "{what}");
        if !opens {
            assert_eq!(
                queue(&w, creature()),
                ["wait", "start_conversation"],
                "{what}"
            );
        }
    }
}

// ---- KotOR II: no start while the party has no health -----------------------

/// With the main character (the first party slot, alone) at no hit points a
/// KotOR II start adds nothing; KotOR I queues it.
#[test]
fn a_kotor_two_start_adds_nothing_while_the_party_has_no_health() {
    for (game, queued) in [(GameId::K2, false), (GameId::K1, true)] {
        let m = module(vec![start(DLG)]);
        let mut w = world(&m, game);
        assert!(w.set_test_hit_points(player(), 0));
        w.step(&[]);
        assert_eq!(
            queue(&w, creature()) == ["start_conversation"],
            queued,
            "{game:?}"
        );
        assert_eq!(gate(&w, "party_down"), u64::from(!queued), "{game:?}");
    }
}

/// One member of the first three slots with hit points left is enough.
#[test]
fn a_kotor_two_start_is_queued_while_one_member_has_health() {
    let m = module(vec![start(DLG)]);
    let mut w = world(&m, GameId::K2);
    w.party_add_member(0, creature()).expect("joins");
    assert!(w.set_test_hit_points(player(), 0));
    assert!(w.set_test_hit_points(creature(), 1));
    w.step(&[]);
    assert_eq!(queue(&w, creature()), ["start_conversation"]);
    assert_eq!(gate(&w, "party_down"), 0);
}

// ---- a delayed script's start is judged when it runs -------------------------

/// A start made by a delayed script while a conversation runs waits, as any
/// scripted start does, in both games (`delayed_start_dropped_while_talking`
/// is off: a scene would be lost), and opens once the first one ends.
#[test]
fn a_delayed_start_made_while_talking_waits_for_the_conversation_to_end() {
    for game in [GameId::K1, GameId::K2] {
        let delayed = d(
            "DelayCommand",
            vec![E::F(1.0), act(vec![start("syn_other")])],
        );
        let m = module(vec![start(DLG), delayed]);
        let mut w = world(&m, game);
        let (events, _) = run(&mut w, 120);
        assert_eq!(started(&events), [DLG], "{game:?}");
        assert_eq!(queue(&w, creature()), ["start_conversation"], "{game:?}");
        assert_eq!(gate(&w, "delayed_while_talking"), 0, "{game:?}");
    }
}

/// A delayed start whose conversation has not begun when it was delayed, and
/// none runs when it fires, opens it then.
#[test]
fn a_delayed_start_with_no_conversation_running_opens_when_it_fires() {
    for game in [GameId::K1, GameId::K2] {
        let delayed = d("DelayCommand", vec![E::F(1.0), act(vec![start(DLG)])]);
        let m = module(vec![delayed]);
        let mut w = world(&m, game);
        let (early, _) = run(&mut w, 50);
        assert!(started(&early).is_empty(), "{game:?}");
        let (late, _) = run(&mut w, 30);
        assert_eq!(started(&late), [DLG], "{game:?}");
    }
}

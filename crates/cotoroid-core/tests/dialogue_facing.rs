// SPDX-License-Identifier: GPL-3.0-or-later

//! Who faces whom in a conversation and what the end puts back (ADR-0018
//! amendment 6). Two rules:
//!
//! - **Listener roles.** A line that names no
//!   listener is addressed to the initial participant on the first line, to
//!   the same listener when the speaker did not change, and to the preceding
//!   speaker when it did.
//! - **Facing restore (amendment 7).** The player and the
//!   party are turned back, when a conversation ends, to the facing they had
//!   when it started, if they still stand where they stood: a turn inside the
//!   conversation (by the conversation or a cutscene script) is undone, a
//!   move keeps the new place and facing, and a turn after the end wins.
//!
//! Synthetic module, hand-built DLGs and hand-assembled scripts only.

use crate::dialogue_common;
use crate::party_common;
use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::World;
use cotoroid_core::angle::facing_from_direction;
use cotoroid_core::dialogue::{FACING_HANDOVER_TICKS, FACING_RESTORE_RADIUS_MM};
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_formats::dlg::Dlg;
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_protocol::{CoreCommand, CoreEvent, DialogueEndReason, EntityId, Facing, Position};
use cotoroid_save::native::NativeSave;

use dialogue_common::*;
use scripts_common::{E, St, TestModule, act, call, d, s, tag};

/// The facing of an entity at `from` looking at `to`.
fn toward(from: Position, to: Position) -> Facing {
    facing_from_direction(to.x_mm - from.x_mm, to.y_mm - from.y_mm).expect("apart")
}

fn at(world: &World, who: EntityId) -> (Position, Facing) {
    world.placement(who).expect("the entity exists")
}

fn id_of(world: &World, t: &str) -> EntityId {
    party_common::by_tag(world, t)
}

/// A conversation of one line without replies: it lasts the default line
/// time and ends `Finished`.
fn one_line() -> Dlg {
    conversation(vec![entry(strref(10), vec![])], vec![], vec![link(0)])
}

/// The synthetic module (with the party tests' extra creatures) whose
/// creature starts `dlg` with the player at load.
fn module_on(dlg: &Dlg) -> TestModule {
    let mut m = party_common::module();
    m.file(&format!("{DLG}.dlg"), bytes(dlg));
    m.script("syn_start", start_from_creature(DLG));
    m.on_module_load("syn_start");
    m
}

/// Where an entity was just before the step that ended the conversation,
/// right after that step, and `FACING_HANDOVER_TICKS` and a little more
/// later; and the events.
struct Ending {
    before: (Position, Facing),
    at_end: (Position, Facing),
    after: (Position, Facing),
    events: Vec<CoreEvent>,
}

/// Ticks to let a conversation's facings settle after it ended.
const SETTLE: u64 = FACING_HANDOVER_TICKS + 2;

fn ended(events: &[CoreEvent]) -> Vec<DialogueEndReason> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueEnded { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}

/// Steps (answering any reply menu with its first reply) until a
/// conversation has ended, and reports `who` around that step.
fn run_to_end(world: &mut World, who: EntityId) -> Ending {
    let mut events = Vec::new();
    let mut command = 1;
    for _ in 0..3_000 {
        let before = at(world, who);
        let waiting = world
            .dialogue_view()
            .filter(|v| v.phase == cotoroid_protocol::DialoguePhase::AwaitingReply)
            .map(|v| v.node);
        let commands: Vec<_> = waiting
            .map(|node| {
                command += 1;
                vec![cmd(command, select(node, 0))]
            })
            .unwrap_or_default();
        let (e, _) = world.step(&commands);
        let done = !ended(&e).is_empty();
        events.extend(e);
        if done {
            let at_end = at(world, who);
            let (more, _) = run(world, SETTLE);
            events.extend(more);
            return Ending {
                before,
                at_end,
                after: at(world, who),
                events,
            };
        }
    }
    panic!("the conversation never ended");
}

/// The player is turned toward the speaker by a cinematic conversation, and
/// turned back when it ends; the creature that spoke stays as the
/// conversation left it (creatures that are not in the party are not
/// restored).
#[test]
fn the_player_is_turned_back_when_a_cinematic_conversation_ends() {
    let mut world = load(&module_on(&one_line())).world;
    let original = at(&world, player());
    let creature_before = at(&world, creature());
    let end = run_to_end(&mut world, player());
    assert_eq!(ended(&end.events), [DialogueEndReason::Finished]);
    assert_eq!(
        end.before.1,
        toward(original.0, creature_before.0),
        "turned toward the speaker while it lasted"
    );
    assert_ne!(end.before.1, original.1, "the premise: it did turn");
    assert_eq!(
        end.at_end.1, end.before.1,
        "not at once: a conversation the end starts takes the facing over"
    );
    assert_eq!(end.after, original, "put back where it stood, as it faced");
    let (cp, cf) = at(&world, creature());
    assert_eq!(cf, toward(cp, original.0), "the creature keeps its turn");
}

/// An abort ends the conversation too, and puts the player back.
#[test]
fn aborting_a_conversation_also_turns_the_player_back() {
    let mut world = load(&module_on(&two_step())).world;
    let original = at(&world, player());
    let (_, snap) = until_awaiting(&mut world, 400);
    assert_ne!(at(&world, player()).1, original.1, "the premise: it turned");
    let _ = snap;
    let (events, _) = world.step(&[cmd(1, CoreCommand::AbortConversation { actor: player() })]);
    assert_eq!(ended(&events), [DialogueEndReason::PlayerAbort]);
    run(&mut world, SETTLE);
    assert_eq!(at(&world, player()), original);
}

/// A party member is put back, a creature outside the party is not.
#[test]
fn a_party_member_is_turned_back_and_another_creature_is_not() {
    let mut dlg = one_line();
    dlg.entries[0].speaker = Some(party_common::C.0.into());
    dlg.entries[0].listener = Some(party_common::B.0.into());
    let m = module_on(&dlg);
    let mut world = load(&m).world;
    let member = id_of(&world, party_common::B.0);
    let outsider = id_of(&world, party_common::C.0);
    world.party_add_member(2, member).expect("joins");
    let member_before = at(&world, member);
    let outsider_before = at(&world, outsider);
    let end = run_to_end(&mut world, member);
    assert_eq!(ended(&end.events), [DialogueEndReason::Finished]);
    assert_eq!(
        end.before.1,
        toward(member_before.0, outsider_before.0),
        "the member turned toward the speaker"
    );
    assert_ne!(end.before.1, member_before.1, "the premise: it did turn");
    assert_eq!(end.after.1, member_before.1, "the member is put back");
    let (op, of) = at(&world, outsider);
    assert_eq!(of, toward(op, member_before.0), "the outsider is not");
}

/// What else can have happened to the player in the middle of the line: the
/// restore must leave it alone. Returns where the player stood and
/// faced at the start, where the creature stands and the ending.
fn mid_line(script: Vec<St>) -> ((Position, Facing), Position, Ending) {
    let mut dlg = one_line();
    dlg.entries[0].script = Some(ResRef::new("syn_node"));
    let mut m = module_on(&dlg);
    m.script("syn_node", script);
    let mut world = load(&m).world;
    let original = at(&world, player());
    let creature_at = at(&world, creature()).0;
    let end = run_to_end(&mut world, player());
    assert_ne!(
        end.before.1, original.1,
        "the premise: the player faces another way than it was found"
    );
    (original, creature_at, end)
}

fn as_player(body: Vec<St>) -> St {
    d("AssignCommand", vec![call("GetFirstPC", vec![]), act(body)])
}

/// A turn inside the conversation is undone with the conversation's own
/// turn: a cutscene script's `SetFacing`, a jump in place with a facing, a
/// body-orientation lock (amendment 7).
#[test]
fn a_turn_inside_the_conversation_is_undone() {
    let (original, _, end) = mid_line(vec![as_player(vec![d("SetFacing", vec![E::F(200.0)])])]);
    assert_eq!(end.after, original, "SetFacing");

    let (original, _, end) = mid_line(vec![as_player(vec![d(
        "JumpToLocation",
        vec![call(
            "Location",
            vec![call("GetPosition", vec![E::SelfObj]), E::F(200.0)],
        )],
    )])]);
    assert_eq!(end.after, original, "a jump in place with a new facing");

    let (original, _, end) = mid_line(vec![d(
        "SetLockOrientationInDialog",
        vec![call("GetFirstPC", vec![]), E::I(1)],
    )]);
    assert_eq!(end.after, original, "locked after the turn");
}

/// A cutscene that moves the player leaves it where it was put, facing the
/// way it was left.
#[test]
fn a_move_inside_the_conversation_keeps_the_new_place_and_facing() {
    let (original, creature_at, end) = mid_line(vec![as_player(vec![d(
        "JumpToLocation",
        vec![call(
            "Location",
            vec![E::V(0.5, 4.5, 0.0), call("GetFacing", vec![E::SelfObj])],
        )],
    )])]);
    assert_eq!(
        end.before.1,
        toward(original.0, creature_at),
        "the premise: the facing is the one the conversation set"
    );
    assert!(
        (end.before.0.y_mm - original.0.y_mm).abs() > FACING_RESTORE_RADIUS_MM,
        "the premise: it moved"
    );
    assert_eq!(end.after, end.before, "moved");
}

/// A player the conversation never turned (the lines are between two other
/// creatures) but a cutscene script did is put back too (amendment 7).
#[test]
fn a_player_turned_only_by_a_cutscene_script_is_put_back() {
    let mut dlg = one_line();
    dlg.entries[0].speaker = Some(party_common::C.0.into());
    dlg.entries[0].listener = Some(party_common::B.0.into());
    dlg.entries[0].script = Some(ResRef::new("syn_node"));
    let mut m = module_on(&dlg);
    m.script(
        "syn_node",
        vec![as_player(vec![d("SetFacing", vec![E::F(200.0)])])],
    );
    let mut world = load(&m).world;
    let original = at(&world, player());
    let end = run_to_end(&mut world, player());
    assert_eq!(ended(&end.events), [DialogueEndReason::Finished]);
    assert_ne!(
        end.before.1, original.1,
        "the premise: the script turned it"
    );
    assert_eq!(end.after, original, "put back");
}

/// A turn after the conversation ended (here by its end script) wins over
/// the restore (amendment 7).
#[test]
fn a_turn_after_the_conversation_ended_wins() {
    let mut dlg = one_line();
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    let mut m = module_on(&dlg);
    m.script(
        "syn_end",
        vec![as_player(vec![d("SetFacing", vec![E::F(200.0)])])],
    );
    let mut world = load(&m).world;
    let original = at(&world, player());
    let end = run_to_end(&mut world, player());
    assert_eq!(ended(&end.events), [DialogueEndReason::Finished]);
    assert_ne!(end.after.1, original.1, "not put back");
    assert_ne!(end.after.1, end.at_end.1, "the end script's turn stands");
    assert_eq!(end.after.0, original.0, "the premise: it did not move");
}

/// A member that died in the conversation is not turned ("alive").
#[test]
fn a_dead_party_member_is_not_turned_back() {
    let mut dlg = one_line();
    dlg.entries[0].speaker = Some(party_common::C.0.into());
    dlg.entries[0].listener = Some(party_common::B.0.into());
    dlg.entries[0].script = Some(ResRef::new("syn_node"));
    let mut m = module_on(&dlg);
    for (label, v) in [
        ("MaxHitPoints", Value::Short(20)),
        ("CurrentHitPoints", Value::Short(20)),
        ("HitPoints", Value::Short(20)),
    ] {
        m.set("syn_c.utc", label, v);
    }
    m.script(
        "syn_node",
        vec![d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDeath", vec![]),
                party_common::obj(party_common::B.0),
            ],
        )],
    );
    let mut world = load(&m).world;
    let member = id_of(&world, party_common::B.0);
    world.party_add_member(2, member).expect("joins");
    let found = at(&world, member);
    let end = run_to_end(&mut world, member);
    assert!(
        end.events.iter().any(
            |e| matches!(e, cotoroid_protocol::CoreEvent::Died { entity, .. } if *entity == member)
        ),
        "the premise: it died (and, the party being out of combat, got up once the conversation ended, 69a)"
    );
    assert_ne!(end.before.1, found.1, "the premise: it had been turned");
    assert_eq!(
        end.at_end.1, end.before.1,
        "a dead member is left as it is (once it has got up it follows the leader again)"
    );
}

/// A conversation that ends because its owner is gone (the same ending a
/// module change gives) restores nothing, and runs no script.
#[test]
fn an_owner_gone_ending_restores_nothing() {
    let mut dlg = one_line();
    dlg.entries[0].script = Some(ResRef::new("syn_node"));
    let mut m = module_on(&dlg);
    // After the turn, the owner is destroyed.
    m.script(
        "syn_node",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(vec![d("DestroyObject", vec![tag("SYN_CREATURE")])]),
            ],
        )],
    );
    let mut world = load(&m).world;
    let original = at(&world, player());
    let end = run_to_end(&mut world, player());
    assert_eq!(ended(&end.events), [DialogueEndReason::OwnerGone]);
    assert_ne!(end.before.1, original.1, "the premise: it was turned");
    assert_eq!(end.after, end.before, "no restore");
}

/// Two conversations in a row, the second started by the first one's end
/// script (after `delay` seconds, if any): returns where the player stood
/// and faced at the start, and every facing it had from the end of the first
/// until the start of the second, and where it stood after the second.
fn chained(delay: Option<f32>) -> ((Position, Facing), Vec<Facing>, (Position, Facing)) {
    let mut dlg = one_line();
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    let mut m = module_on(&dlg);
    m.file("syn_dlg2.dlg", bytes(&one_line()));
    let start = act(vec![d(
        "ActionStartConversation",
        vec![
            call("GetFirstPC", vec![]),
            s("syn_dlg2"),
            E::I(0),
            E::I(0),
            // Where it stands: the start range is not this test's rule.
            E::I(1),
        ],
    )]);
    let body = match delay {
        None => d("AssignCommand", vec![tag("SYN_CREATURE"), start]),
        Some(seconds) => d("DelayCommand", vec![E::F(seconds), start]),
    };
    m.script("syn_end", vec![body]);
    let mut world = load(&m).world;
    let original = at(&world, player());
    let (mut ends, mut starts) = (0, 0);
    let mut between = Vec::new();
    for _ in 0..2_000 {
        let (e, _) = world.step(&[]);
        starts += e
            .iter()
            .filter(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
            .count();
        ends += ended(&e).len();
        if ends == 1 && starts < 2 {
            between.push(at(&world, player()).1);
        }
        if ends == 2 {
            break;
        }
    }
    assert_eq!((starts, ends), (2, 2), "both conversations ran");
    run(&mut world, SETTLE);
    (original, between, at(&world, player()))
}

/// A conversation whose end starts another hands the facings on: the player
/// stays as the first one turned it until the second starts (a start made
/// through `AssignCommand` and an action takes a few ticks), and is put back
/// as it was found, not as the first one left it, when the second ends.
#[test]
fn a_chained_conversation_hands_the_facing_forward() {
    let (original, between, after) = chained(None);
    assert!(!between.is_empty(), "there were ticks between");
    let turned = between[0];
    assert_ne!(turned, original.1, "the premise: the player was turned");
    assert!(
        between.iter().all(|f| *f == turned),
        "never put back in between: {between:?}"
    );
    assert_eq!(after, original, "put back as found after the last");
}

/// A conversation started long after the first ended finds the player put
/// back, turns it again, and puts it back again: same end state.
#[test]
fn a_conversation_started_after_the_handover_time_starts_afresh() {
    let (original, between, after) = chained(Some(2.0));
    assert!(
        between.contains(&original.1),
        "put back in between (after {FACING_HANDOVER_TICKS} ticks)"
    );
    assert_eq!(after, original);
}

fn save_info() -> SaveInfo {
    SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

/// The bytes of a save of `world`, and the world restored from them.
fn save_and_restore(world: &World, m: &TestModule) -> (Vec<u8>, World) {
    let bytes = save_world(world, &save_info())
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    let restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores (the re-encoding is byte for byte)")
    .world;
    (bytes, restored)
}

fn contains(bytes: &[u8], name: &str) -> bool {
    // ADR-0060: the file stores a zstd frame; search the payload.
    let payload = NativeSave::parse(bytes).map_or_else(|_| bytes.to_vec(), |s| s.payload);
    payload
        .windows(name.len())
        .any(|window| window == name.as_bytes())
}

/// A save made in the middle of a conversation holds the facings; the
/// restored world, left to end, turns the player back, as the world that was
/// never saved does.
#[test]
fn a_save_made_mid_conversation_restores_when_it_ends() {
    let m = module_on(&one_line());
    let mut live = load(&m).world;
    let original = at(&live, player());
    run(&mut live, 20);
    assert!(live.dialogue_view().is_some(), "the premise: mid-line");
    assert_ne!(at(&live, player()).1, original.1, "the premise: turned");
    let (bytes, mut restored) = save_and_restore(&live, &m);
    assert!(contains(&bytes, "facing_restore"), "the save has the map");
    let a = run_to_end(&mut live, player());
    let b = run_to_end(&mut restored, player());
    assert_eq!(a.after, original, "the world never saved");
    assert_eq!(b.after, original, "the restored world");
    assert_eq!(a.events, b.events, "the same events");
}

/// The same for a save made after the conversation ended, while its facings
/// wait for a conversation that might follow.
#[test]
fn a_save_made_while_the_facings_wait_restores_them() {
    let m = module_on(&one_line());
    let mut live = load(&m).world;
    let original = at(&live, player());
    let mut ended_at = None;
    for n in 0..1_000 {
        let (e, _) = live.step(&[]);
        if !ended(&e).is_empty() {
            ended_at = Some(n);
            break;
        }
    }
    assert!(ended_at.is_some(), "the conversation ended");
    run(&mut live, 2);
    assert_ne!(at(&live, player()).1, original.1, "the premise: waiting");
    let (bytes, mut restored) = save_and_restore(&live, &m);
    assert!(contains(&bytes, "carried_facing"), "the save has the wait");
    assert!(!contains(&bytes, "facing_restore"), "no conversation is on");
    run(&mut live, SETTLE);
    run(&mut restored, SETTLE);
    assert_eq!(at(&live, player()), original);
    assert_eq!(at(&restored, player()), original);
}

/// A world that never met a conversation, and one that has gone through
/// one, encode no facing state: the bytes of a save outside a conversation
/// are those they were (ADR-0031 decision 5).
#[test]
fn a_world_outside_a_conversation_saves_no_facing_state() {
    let m = module_on(&one_line());
    let mut world = load(&m).world;
    let encode = |w: &World| {
        save_world(w, &save_info())
            .expect("saves")
            .to_bytes()
            .expect("writes")
    };
    let names = [
        "facing_restore",
        "carried_facing",
        "carried_until",
        "last_line",
    ];
    let before = encode(&world);
    for n in names {
        assert!(!contains(&before, n), "{n} before the conversation");
    }
    run_to_end(&mut world, player());
    let after = encode(&world);
    for n in names {
        assert!(!contains(&after, n), "{n} after the conversation");
    }
}
/// The listener of each line when the DLG names none, and an
/// explicit listener that wins; the player is not turned for lines between
/// two other creatures.
#[test]
fn the_listener_of_each_line_follows_the_roles() {
    let (b, c) = (party_common::B.0, party_common::C.0);
    let line = |speaker: Option<&str>, listener: Option<&str>, replies: Vec<_>| {
        let mut e = entry(strref(10), replies);
        e.speaker = speaker.map(Into::into);
        e.listener = listener.map(Into::into);
        e
    };
    let silent = |to: u32| reply(None, vec![link(to)]);
    let dlg = conversation(
        vec![
            // 0: the owner, to the initial participant.
            line(None, None, vec![link(0)]),
            // 1: a changed speaker: addressed to the preceding speaker.
            line(Some(b), None, vec![link(1)]),
            // 2: the same speaker again keeps its listener.
            line(Some(b), None, vec![link(2)]),
            // 3: another speaker: addressed to the one before.
            line(Some(c), None, vec![link(3)]),
            // 4: an explicit listener wins over the roles.
            line(Some(c), Some("PLAYER"), vec![link(4)]),
            // 5: the owner, after a reply with text: the reply is the
            // preceding line, spoken by the initial participant.
            line(None, None, vec![]),
        ],
        vec![silent(1), silent(2), silent(3), silent(4), {
            reply(strref(20), vec![link(5)])
        }],
        vec![link(0)],
    );
    let m = module_on(&dlg);
    let mut world = load(&m).world;
    let (pb, pc) = (id_of(&world, b), id_of(&world, c));
    let facing_of_player_after_first = {
        let mut seen: Option<Facing> = None;
        let mut lines: Vec<(Option<EntityId>, Option<EntityId>)> = Vec::new();
        let mut positions = BTreeMap::new();
        for who in [player(), creature(), pb, pc] {
            positions.insert(who, at(&world, who).0);
        }
        let mut command = 1;
        for _ in 0..3_000 {
            let waiting = world
                .dialogue_view()
                .filter(|v| v.phase == cotoroid_protocol::DialoguePhase::AwaitingReply)
                .map(|v| v.node);
            let commands: Vec<_> = waiting
                .map(|node| {
                    command += 1;
                    vec![cmd(command, select(node, 0))]
                })
                .unwrap_or_default();
            let (events, _) = world.step(&commands);
            for e in &events {
                if let CoreEvent::DialogueNodeEntered {
                    speaker, listener, ..
                } = e
                {
                    lines.push((*speaker, *listener));
                    let n = lines.len();
                    if n == 1 {
                        seen = Some(at(&world, player()).1);
                    }
                    // The pair faces each other (the speaker and the
                    // listener it was given), the player only when it is one
                    // of the two.
                    if let (Some(sp), Some(li)) = (speaker, listener) {
                        assert_eq!(
                            at(&world, *sp).1,
                            toward(positions[sp], positions[li]),
                            "line {n}: the speaker faces its listener"
                        );
                    }
                    if (2..=4).contains(&n) {
                        assert_eq!(
                            Some(at(&world, player()).1),
                            seen,
                            "line {n}: the player is not turned for a line between others"
                        );
                    }
                }
            }
            if !ended(&events).is_empty() {
                break;
            }
        }
        assert_eq!(
            lines,
            [
                (Some(creature()), Some(player())),
                (Some(pb), Some(creature())),
                (Some(pb), Some(creature())),
                (Some(pc), Some(pb)),
                (Some(pc), Some(player())),
                (Some(creature()), Some(player())),
            ]
        );
        seen
    };
    assert!(facing_of_player_after_first.is_some());
}

/// A cutscene that stages the player a few tens of centimetres away (a
/// `JumpToLocation` to a mark) still counts as "not moved": inside
/// `FACING_RESTORE_RADIUS_MM` (1000) the facing is
/// put back.
#[test]
fn a_small_stage_move_inside_the_conversation_still_turns_back() {
    let (original, _, end) = mid_line(vec![as_player(vec![d(
        "JumpToLocation",
        vec![call(
            "Location",
            vec![E::V(0.9, 0.9, 0.0), call("GetFacing", vec![E::SelfObj])],
        )],
    )])]);
    let moved = (end.before.0.x_mm - original.0.x_mm)
        .abs()
        .max((end.before.0.y_mm - original.0.y_mm).abs());
    assert!(
        (1..FACING_RESTORE_RADIUS_MM).contains(&moved),
        "the premise: it moved less than the radius ({moved})"
    );
    assert_eq!(end.after.1, original.1, "turned back");
    assert_eq!(end.after.0, end.before.0, "the place is kept");
}

/// The constants the frontend relies on (the camera is held for the same
/// time and distance): the radius is a metre, the handover 1.5 s.
#[test]
fn the_restore_constants_are_the_owner_widened_values() {
    assert_eq!(FACING_RESTORE_RADIUS_MM, 1_000);
    assert_eq!(FACING_HANDOVER_TICKS, 90);
}

/// The opening's chain starts the next conversation 7 ticks after the end,
/// the Trask chain 57: a second's gap still hands the facing forward, so the
/// player never swings back and forth between the two (without it,
/// the handover was 6 ticks and missed the opening by one).
#[test]
fn a_chain_a_second_apart_hands_the_facing_forward() {
    let (original, between, after) = chained(Some(1.0));
    let turned = between[0];
    assert_ne!(turned, original.1, "the premise: the player was turned");
    assert!(
        between.iter().all(|f| *f == turned),
        "never put back in between"
    );
    assert_eq!(after, original, "put back as found after the last");
}

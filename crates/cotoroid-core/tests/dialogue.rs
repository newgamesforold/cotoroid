// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialogue runtime (ADR-0018, `specs/dialogue.md`): one test per rule.
//! A test that pins a provisional rule says so in its doc comment.
//! Synthetic module, hand-built DLGs and hand-assembled scripts only.

use crate::dialogue_common;
use crate::scripts_common;

use std::sync::Arc;

use cotoroid_core::{DialoguePlan, TalkTable, World, run_with_dialogue};
use cotoroid_formats::dlg::Dlg;
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::{
    CameraOwner, ConditionFailure, CoreCommand, CoreEvent, DialogueEndReason, DialogueKind,
    DialogueNodeId, DialoguePhase, DialogueRefusal, DialogueStartSource, EntityId, EntityKind,
    Facing, Gait, JournalSource, NodeTiming, PlayContext, Query, QueryResult, RejectReason,
    ScriptObject, SteerStopReason,
};

use cotoroid_resources::GameId;
use dialogue_common::*;
use scripts_common::{E, St, TestModule, act, call, d, h, s, tag};

fn started(events: &[CoreEvent]) -> Vec<(DialogueStartSource, ScriptObject)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStarted { source, owner, .. } => Some((*source, *owner)),
            _ => None,
        })
        .collect()
}

fn ended(events: &[CoreEvent]) -> Vec<DialogueEndReason> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueEnded { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}

fn node_timing(events: &[CoreEvent]) -> Vec<(u64, NodeTiming)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { ticks, timing, .. } => Some((*ticks, *timing)),
            _ => None,
        })
        .collect()
}

fn offered(events: &[CoreEvent]) -> Vec<Vec<u32>> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { replies, .. } => {
                Some(replies.iter().map(|r| r.reply).collect())
            }
            _ => None,
        })
        .collect()
}

fn global_number(world: &cotoroid_core::World, name: &str) -> i8 {
    world.scripts().expect("scripts").globals.numbers[name]
}

fn global_flag(world: &cotoroid_core::World, name: &str) -> bool {
    world.scripts().expect("scripts").globals.booleans[name]
}

/// `ActionStartConversation` inside a script starts the owner's
/// conversation with the player: the owner is the non-player participant,
/// the context becomes `Conversation`, the camera `Content`, and the view
/// is in the snapshot.
#[test]
fn action_start_conversation_in_a_script_starts_it() {
    let m = module_with(&two_step());
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(creature())
            },
            ScriptObject::Entity(creature())
        )]
    );
    assert_eq!(
        tick_of(&events, |e| matches!(e, CoreEvent::DialogueStarted { .. })),
        Some(2),
        "load script at tick 1, the action at tick 2, started in tick 2's dialogue phase"
    );
    let view = snap.dialogue.expect("a dialogue view");
    assert_eq!(view.kind, DialogueKind::Cinematic);
    assert_eq!(view.owner, ScriptObject::Entity(creature()));
    assert_eq!(view.speaker, Some(creature()));
    assert_eq!(view.listener, Some(player()));
    assert_eq!(view.entry, 0);
    assert_eq!(view.text.strref, Some(10));
    assert_eq!(view.replies.len(), 2);
    assert!(matches!(view.phase, DialoguePhase::Speaking { .. }));
    assert_eq!(
        snap.control.context,
        PlayContext::Conversation {
            owner: ScriptObject::Entity(creature()),
            speaker: Some(creature())
        }
    );
    assert_eq!(snap.control.camera, CameraOwner::Content);
    let lib = world.dialogue_library().unwrap();
    assert!(lib.get(DLG).is_some(), "found as a script constant");
}

/// A creature addressed by `ActionStartConversation` with a dialogue hook
/// fires it; its `BeginConversation()` starts the conversation the action
/// named, with the addressing object as the listener (KotOR.js
/// `ActionDialogObject`).
#[test]
fn an_on_dialog_hook_starts_it_with_begin_conversation() {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script(
        "syn_start",
        vec![d(
            "AssignCommand",
            vec![
                call("GetFirstPC", vec![]),
                act(vec![d(
                    "ActionStartConversation",
                    vec![tag("SYN_CREATURE"), s(DLG)],
                )]),
            ],
        )],
    );
    m.on_module_load("syn_start");
    m.script("syn_ondlg", vec![d("BeginConversation", vec![])]);
    m.hook("syn_c.utc", "ScriptDialogue", "syn_ondlg");
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Begin {
                caller: ScriptObject::Entity(creature()),
                in_dialog_hook: true
            },
            ScriptObject::Entity(creature())
        )]
    );
    assert!(scripts_run(&events).contains(&"syn_ondlg".to_owned()));
    let view = snap.dialogue.expect("started");
    assert_eq!(view.listener, Some(player()));
}

/// A module for the hook-ownership tests (ADR-0018 amendment 32):
/// `SYN_CREATURE` (conversation `DLG`) and `SYN_C2` (conversation
/// `syn_other`, a dialogue hook that calls `BeginConversation()`), both
/// outside the party unless `c2_in_party`. `start` is the body that runs at
/// load after the party step.
fn hook_module(c2_in_party: bool, start: Vec<St>) -> TestModule {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.file("syn_other.dlg", bytes(&two_step()));
    m.file("syn_named.dlg", bytes(&two_step()));
    m.set("syn_c.utc", "Conversation", Value::ResRef(ResRef::new(DLG)));
    crate::perception_common::add_creature(&mut m, "syn_c2", "SYN_C2", (1.0, 0.0, 0.0), 0, None);
    m.set(
        "syn_c2.utc",
        "Conversation",
        Value::ResRef(ResRef::new("syn_other")),
    );
    m.script("syn_ondlg", vec![d("BeginConversation", vec![])]);
    m.hook("syn_c2.utc", "ScriptDialogue", "syn_ondlg");
    let mut body = Vec::new();
    if c2_in_party {
        body.push(d("AddPartyMember", vec![E::I(2), tag("SYN_C2")]));
    }
    body.extend(start);
    m.script("syn_start", body);
    m.on_module_load("syn_start");
    m
}

/// `AssignCommand(who, ActionStartConversation(target, dialogue))`.
fn addresses(who: E, target: E, dialogue: &str) -> Vec<St> {
    vec![d(
        "AssignCommand",
        vec![
            who,
            act(vec![d(
                "ActionStartConversation",
                vec![target, s(dialogue), E::I(0), E::I(0), E::I(1)],
            )]),
        ],
    )]
}

/// A started conversation: resref, owner, listener.
type StartedConversation = (String, ScriptObject, Option<EntityId>);

/// The first conversation a module starts: resref, owner, listener, and
/// whether the target's hook script ran.
fn first_started(m: &TestModule) -> (Option<StartedConversation>, EntityId, bool) {
    let mut world = load(m).world;
    let other = world
        .scripts()
        .and_then(|s| s.tags.get("syn_c2"))
        .and_then(|l| l.first().copied())
        .expect("the second creature");
    let (events, _) = run(&mut world, 30);
    let first = events.iter().find_map(|e| match e {
        CoreEvent::DialogueStarted {
            dialogue,
            owner,
            listener,
            ..
        } => Some((dialogue.clone(), *owner, *listener)),
        _ => None,
    });
    (
        first,
        other,
        scripts_run(&events).contains(&"syn_ondlg".to_owned()),
    )
}

/// Now through the hook: a non-party
/// creature that starts a conversation with a party member without naming one
/// holds its own conversation, with the party member as the listener. On
/// Manaan `k_pman_init02` has Elora start hers with Jolee; his hook's
/// `BeginConversation()` hands ownership back to the addressing creature.
#[test]
fn a_non_party_creature_addressing_a_party_member_keeps_its_own_conversation() {
    let m = hook_module(true, addresses(tag("SYN_CREATURE"), tag("SYN_C2"), ""));
    let (first, other, hook_ran) = first_started(&m);
    assert!(hook_ran, "the party member's hook fires");
    assert_eq!(
        first,
        Some((
            DLG.to_owned(),
            ScriptObject::Entity(creature()),
            Some(other)
        ))
    );
}

/// A named conversation through a party member's
/// hook is owned by the non-party caller.
#[test]
fn a_named_conversation_through_a_party_members_hook_is_the_callers() {
    let m = hook_module(
        true,
        addresses(tag("SYN_CREATURE"), tag("SYN_C2"), "syn_named"),
    );
    let (first, other, hook_ran) = first_started(&m);
    assert!(hook_ran);
    assert_eq!(
        first,
        Some((
            "syn_named".to_owned(),
            ScriptObject::Entity(creature()),
            Some(other)
        ))
    );
}

/// (supersedes ADR-0018 amendment 31): a non-party creature
/// that addresses another non-party creature's hook with an empty resref
/// fires it, and the target opens and owns its own conversation.
#[test]
fn a_non_party_creature_addressing_a_non_party_creature_runs_its_hook() {
    let m = hook_module(false, addresses(tag("SYN_CREATURE"), tag("SYN_C2"), ""));
    let (first, other, hook_ran) = first_started(&m);
    assert!(hook_ran, "the target's hook fires");
    assert_eq!(
        first,
        Some((
            "syn_other".to_owned(),
            ScriptObject::Entity(other),
            Some(creature())
        ))
    );
    let m = hook_module(
        false,
        addresses(tag("SYN_CREATURE"), tag("SYN_C2"), "syn_named"),
    );
    let (first, other, hook_ran) = first_started(&m);
    assert!(hook_ran);
    assert_eq!(
        first,
        Some((
            "syn_named".to_owned(),
            ScriptObject::Entity(other),
            Some(creature())
        ))
    );
}

/// The player addressing a party member (a click) leaves
/// the party member owning its own conversation, with the player listening.
#[test]
fn the_player_addressing_a_party_member_gets_its_own_conversation() {
    let m = hook_module(
        true,
        addresses(call("GetFirstPC", vec![]), tag("SYN_C2"), ""),
    );
    let (first, other, hook_ran) = first_started(&m);
    assert!(hook_ran);
    assert_eq!(
        first,
        Some((
            "syn_other".to_owned(),
            ScriptObject::Entity(other),
            Some(player())
        ))
    );
}

/// `BeginConversation("x", oNonPC)` run by a party
/// member outside any hook is owned by `oNonPC`, with the party member
/// listening.
#[test]
fn a_party_member_beginning_a_conversation_with_a_non_party_object_hands_it_over() {
    let m = hook_module(
        true,
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_C2"),
                act(vec![d(
                    "BeginConversation",
                    vec![s("syn_named"), tag("SYN_CREATURE")],
                )]),
            ],
        )],
    );
    let (first, other, _) = first_started(&m);
    assert_eq!(
        first,
        Some((
            "syn_named".to_owned(),
            ScriptObject::Entity(creature()),
            Some(other)
        ))
    );
}

/// The starting entry is the first starting link, in list order, whose
/// condition passes.
#[test]
fn the_first_passing_starting_link_is_entered() {
    let mut dlg = two_step();
    dlg.starting = vec![cond_link(0, "syn_cflag"), link(1)];
    let mut m = module_with(&dlg);
    m.script("syn_cflag", flag_condition());
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(entries_entered(&events), [1], "syn_flag is false");

    m.script("syn_start", {
        let mut b = set_flag(1);
        b.extend(start_from_creature(DLG));
        b
    });
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(entries_entered(&events), [0], "syn_flag is true");
}

/// Only replies whose conditions pass are offered, in list order; a
/// condition that fails (missing, aborted, no value) counts as false, is
/// counted and emits `DialogueConditionFailed`.
#[test]
fn replies_are_filtered_and_failing_conditions_are_false() {
    let dlg = conversation(
        vec![entry(
            strref(1),
            vec![
                cond_link(0, "syn_cfalse"),
                link(1),
                cond_link(2, "syn_ctrue"),
                cond_link(3, "syn_cmissing"),
                cond_link(4, "syn_cabort"),
                cond_link(5, "syn_cvoid"),
            ],
        )],
        (0..6).map(|i| reply(strref(30 + i), vec![])).collect(),
        vec![link(0)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_cfalse", const_condition(0));
    m.script("syn_ctrue", const_condition(5));
    m.script(
        "syn_cabort",
        vec![St::Local(call("TestNotImplemented", vec![E::I(1)]))],
    );
    m.script("syn_cvoid", vec![scripts_common::print("x")]);
    let loaded = load(&m);
    assert_eq!(
        loaded.report.scripts.dialogues.scripts_missing,
        ["syn_cmissing"]
    );
    let mut world = loaded.world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(offered(&events), [vec![1, 2]]);
    assert_eq!(
        snap.dialogue
            .unwrap()
            .replies
            .iter()
            .map(|r| r.index)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    let failures: Vec<(String, ConditionFailure)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueConditionFailed {
                script, failure, ..
            } => Some((script.clone(), *failure)),
            _ => None,
        })
        .collect();
    assert_eq!(
        failures,
        [
            ("syn_cmissing".to_owned(), ConditionFailure::ProgramMissing),
            ("syn_cabort".to_owned(), ConditionFailure::Aborted),
            ("syn_cvoid".to_owned(), ConditionFailure::NoValue),
        ]
    );
    let stats = world.dialogue_stats().unwrap();
    assert_eq!(stats.conditions_failed.values().sum::<u64>(), 3);
}

/// Node scripts run with the owner as `OBJECT_SELF` (KotOR.js uses
/// the speaker): an entry spoken by another object still sets the owner's
/// local; a reply's script sets a global.
#[test]
fn node_scripts_set_a_global_and_the_owners_local() {
    let mut dlg = two_step();
    dlg.entries[0].speaker = Some("SYN_DOOR".into());
    dlg.entries[0].script = Some(ResRef::new("syn_enode"));
    dlg.replies[0].script = Some(ResRef::new("syn_rnode"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_enode",
        vec![d("SetLocalBoolean", vec![E::SelfObj, E::I(5), E::I(1)])],
    );
    m.script(
        "syn_rnode",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(7)])],
    );
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let view = snap.dialogue.unwrap();
    let door = cotoroid_protocol::EntityId::new(scripts_common::h::DOOR, 0);
    assert_eq!(view.speaker, Some(door));
    let s = world.scripts().unwrap();
    assert_eq!(s.objects[&creature()].locals.booleans >> 5 & 1, 1, "owner");
    assert_eq!(s.objects[&door].locals.booleans, 0, "not the speaker");
    let (events, _) = {
        let (e, sn) = world.step(&[cmd(1, select(view.node, 0))]);
        (e, sn)
    };
    assert!(outcome(&events, 1).is_some());
    assert_eq!(global_number(&world, "syn_num"), 7);
}

/// A node's quest fields apply as `AddJournalQuestEntry(q, e, FALSE)`:
/// they raise the state and never lower it (KotOR.js always sets).
#[test]
fn quest_fields_raise_the_journal_state() {
    let mut dlg = two_step();
    dlg.entries[0].quest = Some("SYN_Quest".into());
    dlg.entries[0].quest_entry = Some(10);
    dlg.replies[0].quest = Some("syn_quest".into());
    dlg.replies[0].quest_entry = Some(5);
    dlg.entries[1].quest = Some("syn_quest".into());
    dlg.entries[1].quest_entry = Some(20);
    let m = module_with(&dlg);
    let mut world = load(&m).world;
    let (mut events, snap) = until_awaiting(&mut world, 400);
    let node = snap.dialogue.unwrap().node;
    let (e, _) = world.step(&[cmd(1, select(node, 0))]);
    events.extend(e);
    let updates: Vec<(String, i32, Option<i32>, JournalSource)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::JournalUpdated {
                quest,
                state,
                previous,
                source,
                ..
            } => Some((quest.clone(), *state, *previous, *source)),
            _ => None,
        })
        .collect();
    assert_eq!(
        updates,
        [
            ("syn_quest".into(), 10, None, JournalSource::Dialogue),
            ("syn_quest".into(), 20, Some(10), JournalSource::Dialogue),
        ],
        "the reply's 5 does not lower 10"
    );
    assert_eq!(world.journal().unwrap()["syn_quest"], 20);
}

/// A normal end runs `EndConversation`; an abort runs only `EndConverAbort`
/// (the player may abort at any time).
#[test]
fn end_and_abort_scripts() {
    let mut dlg = two_step();
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    dlg.header.end_conver_abort = Some(ResRef::new("syn_abort"));
    let mut m = module_with(&dlg);
    m.script("syn_end", set_flag(1));
    m.script(
        "syn_abort",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(9)])],
    );

    // Normal end: reply 1 has no next entry.
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let (events, snap) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 1))]);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(snap.dialogue.is_none());
    assert_eq!(snap.control.context, PlayContext::World);
    assert_eq!(snap.control.camera, CameraOwner::Player);
    assert!(global_flag(&world, "syn_flag"));
    assert_eq!(global_number(&world, "syn_num"), 0);
    let ended_at = events
        .iter()
        .position(|e| matches!(e, CoreEvent::DialogueEnded { .. }))
        .unwrap();
    let script_at = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ScriptRan { script, .. } if script == "syn_end"))
        .unwrap();
    assert!(ended_at < script_at, "the end script runs after the event");

    // Abort while the first line is spoken.
    let mut world = load(&m).world;
    run(&mut world, 3);
    let (events, _) = world.step(&[cmd(1, CoreCommand::AbortConversation { actor: player() })]);
    assert_eq!(ended(&events), [DialogueEndReason::PlayerAbort]);
    assert_eq!(global_number(&world, "syn_num"), 9);
    assert!(!global_flag(&world, "syn_flag"), "no end script on abort");
}

/// The owner's end-of-dialogue hook (`ScriptEndDialogu`) fires after the
/// root end script (no reference fires it).
#[test]
fn the_owners_end_dialogue_hook_fires_after_the_end_script() {
    let mut dlg = two_step();
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_end",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(2)])],
    );
    m.script(
        "syn_endhook",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(3)])],
    );
    m.hook("syn_c.utc", "ScriptEndDialogu", "syn_endhook");
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let (events, _) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 1))]);
    let order: Vec<String> = scripts_run(&events);
    assert_eq!(order, ["syn_end", "syn_endhook"]);
    assert_eq!(global_number(&world, "syn_num"), 3);
}

/// The script that opens a creature's conversation stands on its
/// end-of-dialogue hook too: the conversation ends and stays ended (ADR-0018
/// amendment 40).
#[test]
fn begin_conversation_in_the_end_hook_opens_nothing() {
    let mut m = module_with(&two_step());
    m.script("syn_both", vec![d("BeginConversation", vec![])]);
    m.hook("syn_c.utc", "ScriptDialogue", "syn_both");
    m.hook("syn_c.utc", "ScriptEndDialogu", "syn_both");
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let (mut events, _) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 1))]);
    events.extend(run(&mut world, 60).0);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(scripts_run(&events).iter().any(|s| s == "syn_both"));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueStarted { .. })),
        "opened again"
    );
}

/// The first line of `two_step` with a node script that pauses the
/// conversation, waits `seconds` and resumes it.
fn paused_line_module(seconds: f32) -> TestModule {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_pause"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_pause",
        vec![
            d("ActionPauseConversation", vec![]),
            d("ActionWait", vec![E::F(seconds)]),
            d("ActionResumeConversation", vec![]),
        ],
    );
    m
}

/// The pause and resume ticks of a run.
fn pause_ticks(events: &[CoreEvent]) -> Vec<(u64, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialoguePauseChanged { tick, paused, .. } => Some((tick.0, *paused)),
            _ => None,
        })
        .collect()
}

fn awaiting_tick(ev: &[CoreEvent]) -> u64 {
    tick_of(ev, |e| matches!(e, CoreEvent::DialogueAwaitingReply { .. })).expect("the line ended")
}

/// `ActionPauseConversation` holds the line until
/// `ActionResumeConversation` without stopping its count (ADR-0018
/// amendment 16): a pause shorter than the line changes
/// nothing, and skips are refused while paused.
#[test]
fn a_short_pause_leaves_the_line_its_length() {
    let base = load(&module_with(&two_step())).world;
    let mut plain = base.clone();
    let (events, _) = until_awaiting(&mut plain, 400);
    let plain_at = awaiting_tick(&events);
    assert_eq!(plain_at, 2 + 180, "a default line of 180 ticks");

    let mut world = load(&paused_line_module(1.0)).world;
    let (mut events, snap) = run(&mut world, 5);
    let view = snap.dialogue.unwrap();
    assert!(view.paused);
    assert!(!view.skippable);
    let (e, _) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node: view.node,
        },
    )]);
    assert_eq!(rejected(&e, 1), Some(RejectReason::DialoguePaused));
    events.extend(e);
    let (e, _) = until_awaiting(&mut world, 600);
    events.extend(e);
    let ticks = pause_ticks(&events);
    let [(p, true), (r, false)] = ticks[..] else {
        panic!("{ticks:?}");
    };
    assert!(r - p < 180, "paused {p}, resumed {r}");
    assert_eq!(
        awaiting_tick(&events),
        plain_at,
        "the line counted through the pause"
    );
}

/// The cantina's announcer introduces a duellist in a line whose
/// node script pauses for a little longer than the voice, cheers the
/// duellist half-way and resumes. The voice plays through the pause and the
/// line ends when the scene resumes; before ADR-0018 amendment 16 the count
/// stood still, so the speech started only after the cheer.
#[test]
fn a_line_that_runs_out_while_paused_ends_at_the_resume_pt8_3a() {
    let mut world = load(&paused_line_module(5.0)).world;
    let (events, snap) = until_awaiting(&mut world, 800);
    assert!(snap.dialogue.is_some_and(|v| !v.paused));
    let ticks = pause_ticks(&events);
    let [(p, true), (r, false)] = ticks[..] else {
        panic!("{ticks:?}");
    };
    assert!(r - p > 180, "the pause outlasts the line: {p}..{r}");
    assert_eq!(
        awaiting_tick(&events),
        r,
        "the line ends in the tick of the resume"
    );
}

/// While paused, a line keeps counting but stays on: the view shows the line
/// being spoken with nothing left of it until the resume.
#[test]
fn a_paused_line_with_its_time_out_is_still_spoken() {
    let mut world = load(&paused_line_module(5.0)).world;
    let (_, snap) = run(&mut world, 2 + 200);
    let view = snap.dialogue.expect("in a conversation");
    assert!(view.paused);
    assert!(
        matches!(view.phase, DialoguePhase::Speaking { ticks_left: 0 }),
        "{:?}",
        view.phase
    );
}

/// A node script that clears its owner's queue must not strand the pause: the
/// resume waiting there survives, and only what stood in front of it goes
#[test]
fn clearing_the_owners_queue_keeps_the_resume_of_a_paused_conversation() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_pause"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_pause",
        vec![
            d("ActionPauseConversation", vec![]),
            d(
                "DelayCommand",
                vec![E::F(1.0), act(vec![d("ClearAllActions", vec![])])],
            ),
            d("ActionWait", vec![E::F(4.0)]),
            d("ActionResumeConversation", vec![]),
        ],
    );
    let mut world = load(&m).world;
    let (events, snap) = until_awaiting(&mut world, 600);
    assert!(snap.dialogue.is_some_and(|v| !v.paused));
    let pause_ticks: Vec<(u64, bool)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialoguePauseChanged { tick, paused, .. } => Some((tick.0, *paused)),
            _ => None,
        })
        .collect();
    let [(p, true), (r, false)] = pause_ticks[..] else {
        panic!("{pause_ticks:?}");
    };
    assert!(
        r - p < 240,
        "the wait of 4 s went with the clear: paused {p}, resumed {r}"
    );
}

/// A script's `ClearAllActions` keeps a queued `ActionStartConversation`
/// (ADR-0018 amendment 19; KotOR.js `ClearAllActions` keeps
/// `ActionDialogObject`). A creature's user-defined script queues its
/// surrender conversation behind the combat round it is in; the end-of-round
/// AI clears the queue before it picks the next action. The start must
/// survive and run before what the AI queues after the clear.
#[test]
fn clear_all_actions_keeps_a_queued_conversation_start() {
    let dlg = two_step();
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&dlg));
    m.script(
        "syn_start",
        vec![
            d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![
                        d("ActionWait", vec![E::F(5.0)]),
                        d(
                            "ActionStartConversation",
                            vec![call("GetFirstPC", vec![]), s(DLG)],
                        ),
                    ]),
                ],
            ),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![d(
                        "AssignCommand",
                        vec![
                            tag("SYN_CREATURE"),
                            act(vec![
                                d("ClearAllActions", vec![]),
                                d("ActionWait", vec![E::F(10.0)]),
                            ]),
                        ],
                    )]),
                ],
            ),
        ],
    );
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 120);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(creature())
            },
            ScriptObject::Entity(creature())
        )],
        "the start outlived the clear"
    );
    let at = tick_of(&events, |e| matches!(e, CoreEvent::DialogueStarted { .. })).expect("started");
    assert!(
        at < 60,
        "the start ran right after the clear (tick {at}), not after the wait the clear removed"
    );
    assert!(snap.dialogue.is_some());
}

/// A script that queues a start and then plays a looping animation on the
/// same creature in the same run keeps the start (ADR-0018 amendment 29):
/// `PlayAnimation` clears what a steer would, but not a
/// queued `ActionStartConversation`. Grrrwahrr's `k_pkas_grrruser` fades the
/// screen out, queues his conversation, and then, as he is below half his
/// hit points, plays his wounded loop; the start was lost every heartbeat and
/// the screen stayed black.
#[test]
fn play_animation_keeps_a_queued_conversation_start() {
    let dlg = two_step();
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&dlg));
    m.script(
        "syn_start",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_CREATURE"),
                act(vec![
                    d(
                        "ActionStartConversation",
                        vec![call("GetFirstPC", vec![]), s(DLG)],
                    ),
                    d("PlayAnimation", vec![E::I(12), E::F(1.0), E::F(6.0)]),
                ]),
            ],
        )],
    );
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 120);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(creature())
            },
            ScriptObject::Entity(creature())
        )],
        "the start outlived the animation's clear"
    );
    let at = tick_of(&events, |e| matches!(e, CoreEvent::DialogueStarted { .. })).expect("started");
    assert!(
        at < 30,
        "the start ran at once (tick {at}), not after the loop"
    );
    assert!(snap.dialogue.is_some());
}

/// The owner of a paused conversation that is given a start (a trigger's
/// `ClearAllActions` and `ActionStartConversation` while a node script holds
/// the pause) does not wait behind it: the start is refused as busy and the
/// resume queued after it runs (ADR-0018 amendment 15; the Dantooine
/// council of the canon chain soft-locked here when the start was refused outright).
#[test]
fn a_start_on_the_owner_of_a_paused_conversation_does_not_strand_its_resume() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_pause"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_pause",
        vec![
            d("ActionPauseConversation", vec![]),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![
                        d("ClearAllActions", vec![]),
                        d(
                            "ActionStartConversation",
                            vec![call("GetFirstPC", vec![]), s(DLG)],
                        ),
                    ]),
                ],
            ),
            d(
                "DelayCommand",
                vec![E::F(1.0), act(vec![d("ActionResumeConversation", vec![])])],
            ),
        ],
    );
    let mut world = load(&m).world;
    let (events, snap) = until_awaiting(&mut world, 600);
    assert!(
        snap.dialogue.as_ref().is_some_and(|v| !v.paused),
        "the conversation resumed and reached its reply"
    );
    let refused: Vec<DialogueRefusal> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStartRefused { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    assert_eq!(refused, [DialogueRefusal::Busy]);
    assert_eq!(started(&events).len(), 1, "no second conversation");
}

/// A skip or a reply accepted in phase 1 of the very tick in which a script's
/// `ActionPauseConversation` takes effect (phase 2) must not act in phase 6:
/// the pause wins, the line stays, the conversation does not end
/// (ADR-0018 amendment 2). The late drop is counted.
#[test]
fn a_skip_accepted_in_the_tick_a_script_pauses_does_not_end_the_conversation() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_pause"));
    let mut m = module_with(&dlg);
    m.script("syn_pause", vec![d("ActionPauseConversation", vec![])]);
    let base = load(&m).world;

    // Find the tick in which the pause takes effect.
    let mut probe = base.clone();
    let (events, _) = run(&mut probe, 10);
    let pause_tick = tick_of(&events, |e| {
        matches!(e, CoreEvent::DialoguePauseChanged { paused: true, .. })
    })
    .expect("the script pauses the conversation");

    // Replay to the tick before and send the skip in the pause's own tick.
    let mut world = base.clone();
    let mut node = None;
    while world.tick().0 + 1 < pause_tick {
        let (_, snap) = world.step(&[]);
        node = snap.dialogue.map(|v| v.node);
    }
    let node = node.expect("the line is being spoken");
    let (events, snap) = world.step(&[cmd(
        1,
        CoreCommand::SkipNode {
            actor: player(),
            node,
        },
    )]);
    assert_eq!(world.tick().0, pause_tick);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialoguePauseChanged { paused: true, .. }))
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueNodeSkipped { .. })),
        "a paused line is not skipped"
    );
    assert!(ended(&events).is_empty(), "the conversation goes on");
    let view = snap.dialogue.expect("still in conversation");
    assert!(view.paused);
    assert_eq!(view.node, node);
    assert_eq!(
        world
            .scripts()
            .unwrap()
            .dialogue_stats
            .inputs_dropped_paused,
        1
    );
    assert_eq!(world.scripts().unwrap().dialogue_stats.skips, 0);

    // A later skip is refused the ordinary way.
    let (e, _) = world.step(&[cmd(
        2,
        CoreCommand::SkipNode {
            actor: player(),
            node,
        },
    )]);
    assert_eq!(rejected(&e, 2), Some(RejectReason::DialoguePaused));
}

/// Reply commands are refused when no conversation is in progress, for a
/// non-leader, for a stale node, while the line is still spoken (the wrong
/// phase for a reply), for an index beyond the offered replies, and for a
/// second dialogue command in one batch; a refused command changes nothing.
#[test]
fn reply_commands_are_validated_and_refusals_change_nothing() {
    let m = module_with(&two_step());
    let mut world = load(&m).world;
    let (events, _) = world.step(&[cmd(1, select(DialogueNodeId(1), 0))]);
    assert_eq!(rejected(&events, 1), Some(RejectReason::NoConversation));
    let (_, snap) = world.step(&[]);
    let node = snap.dialogue.as_ref().unwrap().node;

    let mut reference = world.clone();
    let (ref_events, ref_snap) = reference.step(&[]);
    let bad = [
        cmd(2, select(node, 0)),
        cmd(
            3,
            CoreCommand::SelectReply {
                actor: creature(),
                node,
                reply: 0,
            },
        ),
        cmd(4, select(DialogueNodeId(node.0 + 1), 0)),
    ];
    let (events, snap) = world.step(&bad);
    assert_eq!(rejected(&events, 2), Some(RejectReason::NotAwaitingReply));
    assert_eq!(rejected(&events, 3), Some(RejectReason::NotInParty));
    assert_eq!(rejected(&events, 4), Some(RejectReason::StaleNode));
    let non_results: Vec<&CoreEvent> = events
        .iter()
        .filter(|e| !matches!(e, CoreEvent::CommandResult { .. }))
        .collect();
    assert_eq!(non_results, ref_events.iter().collect::<Vec<_>>());
    assert_eq!(snap, ref_snap);
    assert_eq!(world.dialogue(), reference.dialogue());

    let (_, snap) = until_awaiting(&mut world, 400);
    let node = snap.dialogue.unwrap().node;
    let (events, _) = world.step(&[
        cmd(5, select(node, 2)),
        cmd(6, select(node, 1)),
        cmd(7, select(node, 0)),
    ]);
    assert_eq!(rejected(&events, 5), Some(RejectReason::NoSuchReply));
    assert!(matches!(
        outcome(&events, 6),
        Some(cotoroid_protocol::CommandOutcome::Accepted { .. })
    ));
    assert_eq!(rejected(&events, 7), Some(RejectReason::StaleNode));
    assert_eq!(
        ended(&events),
        [DialogueEndReason::Finished],
        "reply 1 ends it"
    );
}

/// The conversation context refuses movement (`WrongContext`): the context
/// row is the conversation lock of ADR-0014 decision 5. Starting it stops
/// the leader's steer; a `Stop` is still accepted.
#[test]
fn the_conversation_context_refuses_a_steer() {
    let m = module_with(&two_step());
    let mut world = load(&m).world;
    let steer = |gait| CoreCommand::Steer {
        actor: player(),
        heading: Facing(0),
        gait,
    };
    let (e1, _) = world.step(&[cmd(1, steer(Gait::Run))]);
    assert!(rejected(&e1, 1).is_none());
    let (e2, snap) = world.step(&[]);
    assert!(e2.iter().any(|e| matches!(
        e,
        CoreEvent::SteerStopped {
            reason: SteerStopReason::Conversation,
            ..
        }
    )));
    assert_eq!(snap.entities[0].gait, None);
    let (e3, _) = world.step(&[cmd(2, steer(Gait::Walk)), cmd(3, steer(Gait::Stop))]);
    assert_eq!(rejected(&e3, 2), Some(RejectReason::WrongContext));
    assert!(
        rejected(&e3, 3).is_none(),
        "a Stop is never refused by the context"
    );
    let mv = CoreCommand::MoveIntent {
        entity: player(),
        target: cotoroid_protocol::Position::new(600, 600, 0),
    };
    let (e4, _) = world.step(&[cmd(4, mv)]);
    assert_eq!(rejected(&e4, 4), Some(RejectReason::WrongContext));
}

/// Line timing: the voice-over's WAV length, `Sound` before `VO_ResRef`
#[test]
fn voice_over_length_times_the_line() {
    let mut dlg = two_step();
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    dlg.entries[0].sound = Some(ResRef::new("syn_snd"));
    dlg.entries[1].vo_resref = Some(ResRef::new("syn_vo"));
    let mut m = module_with(&dlg);
    m.file("syn_vo.wav", wav(1500));
    m.file("syn_snd.wav", wav(500));
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let (events, _) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 0))]);
    let mut world2 = load(&m).world;
    let (first, first_snap) = run(&mut world2, 2);
    assert_eq!(
        node_timing(&first),
        [(30, NodeTiming::VoiceOver)],
        "Sound wins"
    );
    assert!(first.iter().any(|event| matches!(
        event,
        CoreEvent::DialogueNodeEntered {
            voice_resref: Some(resref),
            ..
        } if resref == "syn_snd"
    )));
    assert_eq!(
        first_snap.dialogue.unwrap().voice_resref.as_deref(),
        Some("syn_snd")
    );
    assert_eq!(node_timing(&events), [(90, NodeTiming::VoiceOver)]);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::DialogueNodeEntered {
            voice_resref: Some(resref),
            ..
        } if resref == "syn_vo"
    )));
}

/// A voice that is there only as an MP3 is a voice (ADR-0007 amendment 7); a
/// WAV of the name goes before it.
#[test]
fn a_voice_that_is_only_an_mp3_times_the_line() {
    // MPEG-1 Layer III at 48 kbit/s: 6,000 bytes are a second.
    let mp3 = |bytes: usize| {
        let mut b = vec![0xff, 0xfb, 0x38, 0xc4];
        b.resize(bytes, 0);
        b
    };
    let mut dlg = two_step();
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    let mut m = module_with(&dlg);
    m.file("syn_vo.mp3", mp3(6_000));
    let first = |m: &TestModule| {
        let mut world = load(m).world;
        let (events, snap) = run(&mut world, 2);
        assert_eq!(
            snap.dialogue.unwrap().voice_resref.as_deref(),
            Some("syn_vo")
        );
        (node_timing(&events), world)
    };
    let (timing, world) = first(&m);
    assert_eq!(timing, [(60, NodeTiming::VoiceOver)]);
    // The read trace names the types tried only as far as files are there.
    let voices = |m: &TestModule| -> Vec<String> {
        let reads = load(m).report.reads;
        let names = reads.into_iter().map(|r| r.key);
        names.filter(|k| k.starts_with("syn_vo.")).collect()
    };
    assert_eq!(voices(&m), ["syn_vo.wav", "syn_vo.mp3"]);
    assert_eq!(voices(&module_with(&dlg)), ["syn_vo.wav"]);
    // A save reads the conversation back the same.
    crate::dialogue_reply_record::save_and_restore(&m, &world);

    m.file("syn_vo.wav", wav(500));
    assert_eq!(first(&m).0, [(30, NodeTiming::VoiceOver)]);
}

/// (ADR-0034) The lip sync candidate is the line's one name (`Sound` when
/// populated, else `VO_ResRef`), normalized, and exposed in `DialogueNodeEntered` and `DialogueView`,
/// even when WAV resources do not exist.
#[test]
fn lip_candidates_derived_for_node_and_view_adr_0034() {
    let mut dlg = two_step();
    // Entry 0 has both Sound and VO_ResRef (different): the one name is Sound
    dlg.entries[0].sound = Some(ResRef::new("SND_Line_0"));
    dlg.entries[0].vo_resref = Some(ResRef::new("VO_Line_0"));
    // Entry 1 has identical Sound and VO_ResRef: the same one name
    dlg.entries[1].sound = Some(ResRef::new("dup_line"));
    dlg.entries[1].vo_resref = Some(ResRef::new("DUP_LINE"));

    // Note: No WAV files added to the module. Candidates are derived independently of WAV lookup.
    let m = module_with(&dlg);
    let mut world = load(&m).world;
    let (first, first_snap) = run(&mut world, 2);

    let entered_0 = first
        .iter()
        .find_map(|e| match e {
            CoreEvent::DialogueNodeEntered {
                lip_resrefs, entry, ..
            } if *entry == 0 => Some(lip_resrefs.clone()),
            _ => None,
        })
        .expect("entry 0 entered");
    assert_eq!(entered_0, vec!["snd_line_0".to_owned()]);
    assert_eq!(
        first_snap.dialogue.as_ref().unwrap().lip_resrefs,
        vec!["snd_line_0".to_owned()]
    );

    // Advance to entry 1
    let (_, snap) = until_awaiting(&mut world, 400);
    let (second, second_snap) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 0))]);
    let entered_1 = second
        .iter()
        .find_map(|e| match e {
            CoreEvent::DialogueNodeEntered {
                lip_resrefs, entry, ..
            } if *entry == 1 => Some(lip_resrefs.clone()),
            _ => None,
        })
        .expect("entry 1 entered");
    assert_eq!(entered_1, vec!["dup_line".to_owned()]);
    assert_eq!(
        second_snap.dialogue.as_ref().unwrap().lip_resrefs,
        vec!["dup_line".to_owned()]
    );
}

/// (ADR-0034) DialogueView lip candidates are derived from loaded dialogue content
/// after native save restoration without adding lip playback state to the save schema.
#[test]
fn lip_candidates_restored_from_dialogue_content_after_save_adr_0034() {
    let mut dlg = two_step();
    dlg.entries[0].sound = Some(ResRef::new("snd_0"));
    dlg.entries[0].vo_resref = Some(ResRef::new("vo_0"));

    let m = module_with(&dlg);
    let loaded = load(&m);
    let mut world = loaded.world;
    let (_, snap) = run(&mut world, 2);
    assert_eq!(
        snap.dialogue.as_ref().unwrap().lip_resrefs,
        vec!["snd_0".to_owned()]
    );

    let info = cotoroid_core::world_save::SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start"),
        driver: None,
        mod_set: None,
    };
    let mut save = cotoroid_core::world_save::save_world(&world, &info).expect("saves");
    let bytes = save.to_bytes().expect("writes");

    let mut manager = m.manager();
    let native = cotoroid_save::native::NativeSave::parse(&bytes).expect("parses");
    let restored = cotoroid_core::world_save::restore_world(
        &native,
        cotoroid_core::world_save::RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores");

    let restored_view = restored
        .world
        .dialogue_view()
        .expect("dialogue active in restored world");
    assert_eq!(restored_view.lip_resrefs, vec!["snd_0".to_owned()]);
}

/// `Delay` is whole seconds when it is neither 0 nor `0xFFFFFFFF`.
#[test]
fn delay_is_seconds() {
    for (delay, expect) in [
        (Some(2), (120, NodeTiming::Delay)),
        (Some(0xFFFF_FFFF), (180, NodeTiming::Default)),
        (Some(0), (180, NodeTiming::Default)),
        (None, (180, NodeTiming::Default)),
    ] {
        let mut dlg = two_step();
        dlg.entries[0].delay = delay;
        let mut world = load(&module_with(&dlg)).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(node_timing(&events), [expect], "{delay:?}");
    }
}

/// A text-less line is blank only with no voice-over or sound named and no
/// `WaitFlags`; otherwise it keeps the default length.
#[test]
fn a_textless_line_that_names_a_voice_or_waits_is_not_blank() {
    for case in 0..3 {
        let mut dlg = two_step();
        dlg.entries[0].text = None;
        match case {
            0 => dlg.entries[0].vo_resref = Some(ResRef::new("missing_vo")),
            1 => dlg.entries[0].sound = Some(ResRef::new("missing_snd")),
            _ => dlg.entries[0].wait_flags = Some(1),
        }
        let mut world = load(&module_with(&dlg)).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(
            node_timing(&events),
            [(180, NodeTiming::Default)],
            "case {case}"
        );
    }
}

/// The text-length rule: 4 ticks a character, 180 to 1,800 ticks,
/// from the attached talk table or the embedded text; 180 ticks without a
/// known length. A line known to be blank ends on the next tick
#[test]
fn text_length_and_default_timing() {
    for (text, expect) in [
        (embedded(&"a".repeat(100)), (400, NodeTiming::Text)),
        (embedded("abc"), (180, NodeTiming::Text)),
        (embedded(&"a".repeat(1000)), (1800, NodeTiming::Text)),
        (strref(0), (180, NodeTiming::Default)),
        (None, (1, NodeTiming::Text)),
        (embedded(""), (1, NodeTiming::Text)),
    ] {
        let mut dlg = two_step();
        dlg.entries[0].text = text.clone();
        let mut world = load(&module_with(&dlg)).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(node_timing(&events), [expect], "{text:?}");
    }
    // With a talk table, the entry's length counts.
    let mut tlk = Tlk::new(0);
    tlk.push(TlkRecord::with_text(&"b".repeat(50)).unwrap());
    let talk = Arc::new(TalkTable::parse(tlk.to_bytes().unwrap()).unwrap());
    let mut dlg = two_step();
    dlg.entries[0].text = strref(0);
    let mut world = load(&module_with(&dlg)).world;
    world.attach_talk_table(talk);
    let (events, _) = run(&mut world, 2);
    assert_eq!(node_timing(&events), [(200, NodeTiming::Text)]);
}

/// A single offered reply without text is taken when the line ends;
/// an entry without offered replies ends the conversation.
#[test]
fn a_single_empty_reply_is_taken_automatically() {
    let dlg = conversation(
        vec![entry(strref(1), vec![link(0)]), entry(strref(2), vec![])],
        vec![reply(None, vec![link(1)])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2 + 180 + 180);
    let chosen: Vec<(u64, bool)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueReplyChosen {
                tick, automatic, ..
            } => Some((tick.0, *automatic)),
            _ => None,
        })
        .collect();
    assert_eq!(chosen, [(182, true)]);
    assert_eq!(entries_entered(&events), [0, 1]);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(snap.dialogue.is_none());
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueAwaitingReply { .. }))
    );
}

/// A single reply whose only text is a blank embedded string is no text either: K1CP's editor
/// stores an empty substring where the original files store none, and the bridge scene of the
/// Endar Spire (`cp_end_traskbrdg`) stood waiting on one with its
/// panel hidden.
#[test]
fn a_single_blank_embedded_reply_is_taken_automatically() {
    for blank in ["", "  \n"] {
        let dlg = conversation(
            vec![entry(strref(1), vec![link(0)]), entry(strref(2), vec![])],
            vec![reply(embedded(blank), vec![link(1)])],
            vec![link(0)],
        );
        let mut world = load(&module_with(&dlg)).world;
        let (events, snap) = run(&mut world, 2 + 180 + 180);
        assert_eq!(entries_entered(&events), [0, 1], "reply text {blank:?}");
        assert_eq!(ended(&events), [DialogueEndReason::Finished]);
        assert!(snap.dialogue.is_none());
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, CoreEvent::DialogueAwaitingReply { .. }))
        );
    }
}

/// A single reply with embedded words still waits for the player.
#[test]
fn a_single_embedded_reply_with_words_waits() {
    let dlg = conversation(
        vec![entry(strref(1), vec![link(0)]), entry(strref(2), vec![])],
        vec![reply(embedded("Go on."), vec![link(1)])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2 + 180 + 180);
    assert_eq!(entries_entered(&events), [0]);
    assert!(snap.dialogue.is_some());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueAwaitingReply { .. }))
    );
}

/// A terminal's screen is read, so a blank embedded reply there waits for the player as a
/// `[Continue]` (ADR-0018 amendment 17).
#[test]
fn a_blank_embedded_reply_on_a_terminal_waits() {
    let mut dlg = conversation(
        vec![entry(strref(1), vec![link(0)]), entry(strref(2), vec![])],
        vec![reply(embedded(""), vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.conversation_type = Some(1);
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2 + 180 + 180);
    assert_eq!(entries_entered(&events), [0]);
    assert!(snap.dialogue.is_some());
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueAwaitingReply { .. }))
    );
}

/// (ADR-0018 amendment 51) A terminal page with no words and a blank reply
/// alone has nothing to read: KotOR II's workbench ends every choice on one.
#[test]
fn a_terminal_page_with_nothing_on_it_passes() {
    let mut dlg = conversation(
        vec![
            entry(strref(1), vec![link(0)]),
            entry(embedded(""), vec![link(1)]),
        ],
        vec![reply(strref(3), vec![link(1)]), reply(embedded(""), vec![])],
        vec![link(0)],
    );
    dlg.header.conversation_type = Some(1);
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2 + 180);
    assert_eq!(entries_entered(&events), [0]);
    world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 0))]);
    let (_, snap) = run(&mut world, 60);
    assert!(snap.dialogue.is_none(), "the blank page ended the talk");
}

/// The entry's script runs before its replies' conditions (xoreos
/// and reone evaluate the conditions first).
#[test]
fn the_entry_script_runs_before_the_reply_conditions() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_setflag"));
    dlg.entries[0].reply_links = Some(vec![cond_link(0, "syn_cflag"), link(1)]);
    let mut m = module_with(&dlg);
    m.script("syn_setflag", set_flag(1));
    m.script("syn_cflag", flag_condition());
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(offered(&events), [vec![0, 1]]);
}

/// A start while another's conversation is in progress is not dropped or
/// refused: it stays at the front of the caller's queue and is retried
/// (replacing the refusal).
#[test]
fn a_start_while_busy_is_retried() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_again"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_again",
        vec![d(
            "AssignCommand",
            vec![
                tag("SYN_PLC"),
                act(vec![d(
                    "ActionStartConversation",
                    vec![call("GetFirstPC", vec![]), s(DLG)],
                )]),
            ],
        )],
    );
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 4);
    let refused: Vec<DialogueRefusal> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStartRefused { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect();
    assert!(refused.is_empty(), "nothing is refused: {refused:?}");
    assert_eq!(started(&events).len(), 1);
    assert_eq!(snap.dialogue.unwrap().conversation.0, 1);
}

/// The starts and the `Busy` refusals of a two-entry conversation in which
/// `entry` runs a script that has the owner start the same conversation
/// again (named, or its own by an empty name), played to its end at most
/// `ticks` long.
fn asked_again_from(entry: usize, name: &str) -> (usize, usize) {
    let mut dlg = two_step();
    dlg.entries[entry].script = Some(ResRef::new("syn_again"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_again",
        vec![d(
            "ActionStartConversation",
            vec![call("GetFirstPC", vec![]), s(name)],
        )],
    );
    let mut world = load(&m).world;
    let mut all = Vec::new();
    for _ in 0..900 {
        let (events, snap) = run(&mut world, 1);
        all.extend(events);
        // Answer with the first reply whenever one is asked for.
        if let Some(v) = snap.dialogue.filter(|v| !v.replies.is_empty()) {
            all.extend(world.step(&[cmd(1, select(v.node, 0))]).0);
        }
        if started(&all).len() > 1 {
            break;
        }
    }
    let busy = all
        .iter()
        .filter(|e| {
            matches!(
                e,
                CoreEvent::DialogueStartRefused {
                    reason: DialogueRefusal::Busy,
                    ..
                }
            )
        })
        .count();
    (started(&all).len(), busy)
}

/// The owner's own start request for the conversation it is in the middle of is
/// dropped, or a scene whose first line asks for it would never end
/// (ADR-0018 amendment 36). From the last line it waits and
/// the conversation opens again: that is how a menu goes back to its top.
#[test]
fn a_start_of_the_conversation_its_owner_is_in_is_dropped_until_the_last_line() {
    assert_eq!(asked_again_from(0, DLG), (1, 1), "in the middle");
    assert_eq!(asked_again_from(1, DLG), (2, 0), "on the last line");
}

/// Two starts queued on `caller` by one script, for a conversation of one
/// entry that ends on its own: returns how many started and how many were
/// refused `Busy`.
fn two_queued_starts(caller: &str) -> (usize, usize) {
    let dlg = conversation(vec![entry(strref(1), vec![])], vec![], vec![link(0)]);
    two_queued_starts_of(&dlg, tag(caller), || call("GetFirstPC", vec![]))
}

/// As [`two_queued_starts`], for `dlg` started with the target `target`.
fn two_queued_starts_of(dlg: &Dlg, caller: E, target: impl Fn() -> E) -> (usize, usize) {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(dlg));
    let start = || d("ActionStartConversation", vec![target(), s(DLG)]);
    m.script(
        "syn_start",
        vec![d(
            "AssignCommand",
            vec![caller, act(vec![start(), start()])],
        )],
    );
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2_000);
    assert!(snap.dialogue.is_none(), "everything has ended");
    let busy = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                CoreEvent::DialogueStartRefused {
                    reason: DialogueRefusal::Busy,
                    ..
                }
            )
        })
        .count();
    (started(&events).len(), busy)
}

/// A trigger's start made while a conversation runs is dropped, not retried
/// (ADR-0018 amendment 18): the banter trigger queues a start for
/// every banter that qualifies, and only the first plays. A creature's
/// second start still waits and plays afterwards.
#[test]
fn a_trigger_start_while_busy_is_dropped() {
    assert_eq!(two_queued_starts("SYN_TRIG"), (1, 1));
    assert_eq!(two_queued_starts("SYN_CREATURE"), (2, 0));
}

/// The owner of the bark showing now does not queue it again: the start is
/// dropped (ADR-0018 amendment 38). Somebody else's start
/// of it waits and plays again (amendment 30).
#[test]
fn a_bark_is_not_queued_again_by_its_owner() {
    let bark = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    assert_eq!(
        two_queued_starts_of(&bark, call("GetFirstPC", vec![]), || tag("SYN_PLC")),
        (2, 0)
    );
    assert_eq!(
        two_queued_starts_of(&bark, tag("SYN_CREATURE"), || call("GetFirstPC", vec![])),
        (1, 1)
    );
}

/// An opening whose entry names a speaker that is not there is passed over
/// (ADR-0018 amendment 22, provisional): the next opening plays, and
/// with none left the conversation ends `NoStartingEntry`. A speaker that is
/// there, or no speaker at all, opens as before.
#[test]
fn an_opening_whose_speaker_is_absent_is_passed_over() {
    let opening = |speakers: [Option<&str>; 2]| {
        let mut dlg = two_step();
        dlg.entries.push(entry(strref(9), vec![]));
        dlg.entries[0].speaker = speakers[0].map(Into::into);
        dlg.entries[2].speaker = speakers[1].map(Into::into);
        dlg.starting = vec![link(0), link(2)];
        let mut world = load(&module_with(&dlg)).world;
        let (events, _) = run(&mut world, 2);
        (entries_entered(&events).first().copied(), ended(&events))
    };
    // Absent first speaker: the second opening plays.
    assert_eq!(opening([Some("syn_absent"), None]).0, Some(2));
    // Both absent: nothing opens.
    assert_eq!(
        opening([Some("syn_absent"), Some("SYN_ABSENT2")]),
        (None, vec![DialogueEndReason::NoStartingEntry])
    );
    // A present speaker (case ignored) and an empty one open as before.
    assert_eq!(opening([Some("syn_creature"), None]).0, Some(0));
    assert_eq!(opening([Some(""), None]).0, Some(0));
}

/// KotOR II (`GameTraits::absent_speaker_passes_over` false, provisional):
/// an opening whose speaker is not there plays, spoken by the owner, as a
/// telepathy conversation needs; KotOR I passes over it (test above).
#[test]
fn kotor_two_speaks_an_absent_speakers_opening_from_the_owner() {
    let mut dlg = two_step();
    dlg.entries[0].speaker = Some("syn_absent".into());
    dlg.starting = vec![link(0)];
    let mut world = load(&module_with(&dlg)).world;
    world.set_game_for_test(cotoroid_resources::GameId::K2);
    // The synthetic sheets have no hit points, and KotOR II makes no start
    // for a party with none left (ADR-0018 amendment 44).
    assert!(world.set_test_hit_points(player(), 10));
    let (events, snap) = run(&mut world, 2);
    assert_eq!(entries_entered(&events).first().copied(), Some(0));
    assert!(ended(&events).is_empty());
    let view = snap.dialogue.expect("a dialogue view");
    assert_eq!(view.speaker, Some(creature()), "the owner speaks");

    let mut world = load(&module_with(&dlg)).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(ended(&events), [DialogueEndReason::NoStartingEntry]);
}

#[test]
fn a_reply_passes_over_an_entry_whose_speaker_is_absent() {
    for (speaker, expected) in [("syn_absent", 2), ("SYN_DOOR", 1)] {
        let mut first = entry(strref(2), vec![]);
        first.speaker = Some(speaker.into());
        let mut fallback = entry(strref(3), vec![]);
        fallback.script = Some(ResRef::new("syn_fallback"));
        let dlg = conversation(
            vec![entry(strref(1), vec![link(0)]), first, fallback],
            vec![reply(None, vec![link(1), link(2)])],
            vec![link(0)],
        );
        let mut m = module_with(&dlg);
        m.script("syn_fallback", set_flag(1));
        let mut world = load(&m).world;

        let (events, _) = run(&mut world, 400);
        assert_eq!(entries_entered(&events), [0, expected]);
        assert_eq!(global_flag(&world, "syn_flag"), expected == 2);
    }
}

/// No passing starting entry ends the conversation `NoStartingEntry` and
/// runs the end script.
#[test]
fn no_starting_entry_runs_the_end_script() {
    let mut dlg = two_step();
    dlg.starting = vec![cond_link(0, "syn_cfalse")];
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    let mut m = module_with(&dlg);
    m.script("syn_cfalse", const_condition(0));
    m.script("syn_end", set_flag(1));
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(ended(&events), [DialogueEndReason::NoStartingEntry]);
    assert!(entries_entered(&events).is_empty());
    assert!(global_flag(&world, "syn_flag"));
    assert_eq!(snap.control.context, PlayContext::World);
}

/// With `bIgnoreStartRange` set, `ActionStartConversation` starts where the
/// creature stands.
#[test]
fn ignoring_the_start_range_starts_where_the_creature_stands() {
    let mut world = load(&module_with(&two_step())).world;
    let before = world.placement(creature()).unwrap().0;
    let (events, _) = run(&mut world, 2);
    assert!(!events.iter().any(|e| matches!(
        e,
        CoreEvent::EntityMoved { entity, .. } | CoreEvent::PathPlanned { entity, .. }
            if *entity == creature()
    )));
    assert_eq!(world.placement(creature()).unwrap().0, before);
    assert!(world.dialogue_view().is_some());
}

fn ground_mm(a: cotoroid_protocol::Position, b: cotoroid_protocol::Position) -> i64 {
    let (dx, dy) = (a.x_mm - b.x_mm, a.y_mm - b.y_mm);
    ((dx * dx + dy * dy) as f64).sqrt() as i64
}

/// A scripted `ActionStartConversation` never walks the caller toward the
/// target, whatever `bIgnoreStartRange` says and however far it stands:
/// the conversation starts at once, positions unchanged.
#[test]
fn a_scripted_start_never_closes_distance() {
    for ignore in [0, 1] {
        let mut m = TestModule::new();
        m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
        m.script(
            "syn_start",
            vec![d(
                "AssignCommand",
                vec![
                    tag("SYN_CREATURE"),
                    act(vec![d(
                        "ActionStartConversation",
                        vec![
                            call("GetFirstPC", vec![]),
                            s(DLG),
                            scripts_common::E::I(0),
                            scripts_common::E::I(0),
                            scripts_common::E::I(ignore),
                        ],
                    )]),
                ],
            )],
        );
        m.on_module_load("syn_start");
        let mut world = load(&m).world;
        let (c0, p0) = (
            world.placement(creature()).unwrap().0,
            world.placement(player()).unwrap().0,
        );
        let start = ground_mm(c0, p0);
        assert!(
            start > 4_000,
            "the fixture starts well out of any range: {start}"
        );
        let (events, _) = run(&mut world, 2);
        assert!(
            !events.iter().any(|e| matches!(
                e,
                CoreEvent::EntityMoved { entity, .. } | CoreEvent::PathPlanned { entity, .. }
                    if *entity == creature()
            )),
            "ignore={ignore}: the caller does not move"
        );
        assert_eq!(world.placement(creature()).unwrap().0, c0);
        assert_eq!(world.placement(player()).unwrap().0, p0);
        assert!(
            world.dialogue_view().is_some(),
            "ignore={ignore}: starts at once"
        );
    }
}

/// Speaker and listener turn to face each other in a cinematic
/// conversation, unless `SetLockOrientationInDialog` locks one.
#[test]
fn speaker_and_listener_face_each_other_unless_locked() {
    let m = module_with(&two_step());
    let mut world = load(&m).world;
    let player_before = world.placement(player()).unwrap().1;
    run(&mut world, 2);
    let (pp, pf) = world.placement(player()).unwrap();
    let (cp, cf) = world.placement(creature()).unwrap();
    let toward = |a: cotoroid_protocol::Position, b: cotoroid_protocol::Position| {
        cotoroid_core::angle::facing_from_direction(b.x_mm - a.x_mm, b.y_mm - a.y_mm).unwrap()
    };
    assert_eq!(pf, toward(pp, cp));
    assert_eq!(cf, toward(cp, pp));
    assert_ne!(pf, player_before);

    let mut m = module_with(&two_step());
    m.script("syn_start", {
        let mut b = vec![d(
            "SetLockOrientationInDialog",
            vec![call("GetFirstPC", vec![]), E::I(1)],
        )];
        b.extend(start_from_creature(DLG));
        b
    });
    let mut world = load(&m).world;
    run(&mut world, 2);
    assert_eq!(world.placement(player()).unwrap().1, player_before);
    let (cp, cf) = world.placement(creature()).unwrap();
    assert_eq!(cf, toward(cp, pp));
}

/// A conversation whose every starting entry is bark-shaped is a bark: it
/// runs, but the context stays `World` and the camera the player's
#[test]
fn a_bark_keeps_the_world_context() {
    let dlg = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2);
    let view = snap.dialogue.unwrap();
    assert_eq!(view.kind, DialogueKind::Bark);
    assert_eq!(snap.control.context, PlayContext::World);
    assert_eq!(snap.control.camera, CameraOwner::Player);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueCamera { .. }))
    );
    let steer = CoreCommand::Steer {
        actor: player(),
        heading: Facing(0),
        gait: Gait::Walk,
    };
    let (e, _) = world.step(&[cmd(1, steer)]);
    assert!(rejected(&e, 1).is_none(), "a bark does not refuse movement");
    let (events, snap) = run(&mut world, 200);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(snap.dialogue.is_none());
}

/// The kind follows the starting entry actually chosen (ADR-0018 amendment
/// 20; KotOR.js `startingEntry.isBarkDialog()`): a conditioned one-liner
/// opening, such as a line for when the speaker is fighting, plays as a bark
/// without the conversation screen, while the same dialogue's other opening
/// stays a full conversation.
#[test]
fn a_conditioned_one_liner_opening_plays_as_a_bark() {
    // Entry 0: the one-liner behind a condition. Entries 1-2 / reply 1: the
    // ordinary opening with a real answer.
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0)]),
            entry(strref(2), vec![link(1)]),
            entry(strref(3), vec![]),
        ],
        vec![reply(None, vec![]), reply(strref(4), vec![link(2)])],
        vec![cond_link(0, "syn_ctrue"), link(1)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_ctrue", const_condition(1));
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(entries_entered(&events), [0]);
    let started = events
        .iter()
        .position(|e| matches!(e, CoreEvent::DialogueStarted { .. }))
        .expect("started");
    assert!(
        matches!(
            events[started],
            CoreEvent::DialogueStarted {
                kind: DialogueKind::Bark,
                ..
            }
        ),
        "the started event names the chosen entry's kind"
    );
    let view = snap.dialogue.unwrap();
    assert_eq!(view.kind, DialogueKind::Bark);
    assert_eq!(snap.control.context, PlayContext::World);
    assert_eq!(snap.control.camera, CameraOwner::Player);
    let (events, snap) = run(&mut world, 200);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(snap.dialogue.is_none());

    // The condition fails: the ordinary opening is a full conversation.
    m.script("syn_ctrue", const_condition(0));
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(entries_entered(&events), [1]);
    assert_ne!(snap.dialogue.unwrap().kind, DialogueKind::Bark);
    assert!(matches!(
        snap.control.context,
        PlayContext::Conversation { .. }
    ));
}

/// A padded chain with no line at all (empty entry, empty reply, empty
/// entry, empty reply) is a scripted cutscene, not a one-liner (ADR-0018
/// amendment 24): it plays as a conversation and refuses movement,
/// so the player cannot clear the actions its node scripts queue (a
/// pause, a wait and a resume on the player) and leave it paused for good.
/// A voiced opening with no text is still a line, and the strict
/// KotOR.js shape (one empty terminal reply) stays a bark even untexted.
#[test]
fn a_padded_chain_without_a_line_is_a_cutscene() {
    let textless = conversation(
        vec![entry(None, vec![link(0)]), entry(None, vec![link(1)])],
        vec![reply(None, vec![link(1)]), reply(None, vec![])],
        vec![link(0)],
    );
    let mut world = load(&module_with(&textless)).world;
    let (_, snap) = run(&mut world, 2);
    assert_eq!(snap.dialogue.unwrap().kind, DialogueKind::Cinematic);
    assert!(matches!(
        snap.control.context,
        PlayContext::Conversation { .. }
    ));
    let steer = CoreCommand::Steer {
        actor: player(),
        heading: Facing(0),
        gait: Gait::Walk,
    };
    let (e, _) = world.step(&[cmd(1, steer)]);
    assert_eq!(rejected(&e, 1), Some(RejectReason::WrongContext));

    let mut voiced = textless.clone();
    voiced.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    let strict = conversation(
        vec![entry(None, vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    for d in [voiced, strict] {
        let mut world = load(&module_with(&d)).world;
        let (_, snap) = run(&mut world, 2);
        assert_eq!(snap.dialogue.unwrap().kind, DialogueKind::Bark);
    }
}

/// A one-liner padded with empty nodes (line, empty reply, empty entry,
/// empty reply) is a bark too (ADR-0018 amendment 20): a companion's
/// "enemies are near" line shows over the head and the fight carries on,
/// and the conversation plays through its padding to the end on its own.
#[test]
fn a_padded_one_liner_is_a_bark_and_ends_on_its_own() {
    let dlg = conversation(
        vec![
            entry(strref(1), vec![link(0)]),
            entry(None, vec![link(1)]),
            entry(strref(2), vec![link(2)]),
        ],
        vec![
            reply(None, vec![link(1)]),
            reply(None, vec![]),
            reply(strref(3), vec![]),
        ],
        vec![cond_link(0, "syn_ctrue"), link(2)],
    );
    let mut m = module_with(&dlg);
    m.script("syn_ctrue", const_condition(1));
    let mut world = load(&m).world;
    let (_, snap) = run(&mut world, 2);
    assert_eq!(snap.dialogue.unwrap().kind, DialogueKind::Bark);
    assert_eq!(snap.control.context, PlayContext::World);
    assert_eq!(snap.control.camera, CameraOwner::Player);
    let (events, snap) = run(&mut world, 600);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(snap.dialogue.is_none(), "no [Continue] waits on the player");

    // Padding that branches (a conditioned link past the first hop) or that
    // carries text is no bark.
    let mut branching = dlg.clone();
    branching.replies[0].entry_links = Some(vec![cond_link(1, "syn_ctrue")]);
    let mut texted = dlg.clone();
    texted.entries[1] = entry(strref(4), vec![link(1)]);
    for d in [branching, texted] {
        let mut m = module_with(&d);
        m.script("syn_ctrue", const_condition(1));
        let mut world = load(&m).world;
        let (_, snap) = run(&mut world, 2);
        assert_ne!(snap.dialogue.unwrap().kind, DialogueKind::Bark);
    }
}

/// A padded one-liner that frames a shot (a placed camera, a camera
/// animation or a screen fade on its line or its padding) is a scene, not a
/// bark (ADR-0018 amendment 28): the Tatooine gate line that sends the
/// party back must stop the player before the transition beyond it. The
/// KotOR.js shape (one empty terminal reply) stays a bark whatever its
/// camera.
#[test]
fn a_padded_one_liner_that_frames_a_shot_is_no_bark() {
    let padded = || {
        conversation(
            vec![entry(strref(1), vec![link(0)]), entry(None, vec![link(1)])],
            vec![reply(None, vec![link(1)]), reply(None, vec![])],
            vec![link(0)],
        )
    };
    let kind_of = |dlg: &Dlg| {
        let mut world = load(&module_with(dlg)).world;
        let (_, snap) = run(&mut world, 2);
        snap.dialogue.unwrap().kind
    };
    assert_eq!(kind_of(&padded()), DialogueKind::Bark);

    let mut placed = padded();
    placed.entries[0].camera_angle = Some(6);
    let mut faded = padded();
    faded.entries[1].fade_type = Some(4);
    let mut animated = padded();
    animated.replies[0].camera_animation = Some(1200);
    for (name, dlg) in [("placed", placed), ("faded", faded), ("animated", animated)] {
        assert_ne!(kind_of(&dlg), DialogueKind::Bark, "{name}");
        let mut world = load(&module_with(&dlg)).world;
        let (_, snap) = run(&mut world, 2);
        assert_ne!(
            snap.control.context,
            PlayContext::World,
            "{name}: control held"
        );
    }

    let mut strict = conversation(
        vec![entry(strref(1), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    strict.entries[0].camera_angle = Some(6);
    assert_eq!(kind_of(&strict), DialogueKind::Bark);
}

/// `SkipNode` follows the root `Skippable` flag (KotOR.js reads a
/// per-node K2 field): skippable ends the line at once.
#[test]
fn skippable_comes_from_the_root_flag() {
    for (flag, expect) in [
        (None, None),
        (Some(1), None),
        (Some(0), Some(RejectReason::NotSkippable)),
    ] {
        let mut dlg = two_step();
        dlg.header.skippable = flag;
        let mut world = load(&module_with(&dlg)).world;
        let (_, snap) = run(&mut world, 3);
        let view = snap.dialogue.unwrap();
        assert_eq!(view.skippable, expect.is_none());
        let (events, snap) = world.step(&[cmd(
            1,
            CoreCommand::SkipNode {
                actor: player(),
                node: view.node,
            },
        )]);
        assert_eq!(rejected(&events, 1), expect, "{flag:?}");
        assert_eq!(
            events
                .iter()
                .any(|event| matches!(event, CoreEvent::DialogueNodeSkipped { node: skipped, .. } if *skipped == view.node)),
            expect.is_none(),
            "skip notification for {flag:?}"
        );
        let awaiting = snap.dialogue.unwrap().phase == DialoguePhase::AwaitingReply;
        assert_eq!(awaiting, expect.is_none(), "{flag:?}");
    }
}

/// Custom tokens are frozen with the line (after the entry's script) and
/// resolved by the text query; the query changes nothing (ADR-0016
/// decision 2).
#[test]
fn custom_tokens_and_the_pure_text_query() {
    let mut dlg = two_step();
    dlg.entries[0].text = embedded("a<CUSTOM3>b");
    dlg.entries[0].script = Some(ResRef::new("syn_tok"));
    dlg.replies[0].text = embedded("<CUSTOM3>!");
    let mut m = module_with(&dlg);
    m.script("syn_start", {
        let mut b = vec![d("SetCustomToken", vec![E::I(3), s("x")])];
        b.extend(start_from_creature(DLG));
        b
    });
    m.script("syn_tok", vec![d("SetCustomToken", vec![E::I(3), s("y")])]);
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    let tokens: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueNodeEntered { tokens, .. } => Some(tokens.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0][0].number, 3);
    assert_eq!(tokens[0][0].value, "y");
    let clone = world.clone();
    let answer = world.query(&[Query::DialogueText]);
    let [QueryResult::DialogueText(Some(view))] = answer.as_slice() else {
        panic!("{answer:?}");
    };
    assert_eq!(view.entry.as_deref(), Some("ayb"));
    assert_eq!(view.replies[0].as_deref(), Some("y!"));
    assert_eq!(view.replies[1], None, "a strref without a talk table");
    assert_eq!(world.snapshot(), clone.snapshot());
    assert_eq!(world.dialogue(), clone.dialogue());
    assert_eq!(world.script_rng_probe(), clone.script_rng_probe());
    assert_eq!(world.script_stats(), clone.script_stats());
}

/// (ADR-0044) The player's name tokens: substituted in the text query when
/// the spec names the player, left as written without a name; the events
/// and the hash carry no text either way.
#[test]
fn name_tokens_take_the_players_name_and_stay_without_one() {
    let mut dlg = two_step();
    dlg.entries[0].text = embedded("Hi <FullName>.");
    dlg.replies[0].text = embedded("<FirstName> <LastName>! <CUSTOM9>");
    let m = module_with(&dlg);
    let load_as = |name: Option<cotoroid_core::PlayerName>| {
        let spec = cotoroid_core::PlayerSpec {
            name,
            ..cotoroid_core::PlayerSpec::default()
        };
        cotoroid_core::load_module_with_player(
            &m.manager(),
            cotoroid_core::synthetic::SYNTHETIC_MODULE,
            0,
            &cotoroid_core::LoadOptions {
                scripts: cotoroid_core::script::ScriptConfig {
                    mode: cotoroid_core::script::ScriptMode::Strict,
                    ..cotoroid_core::script::ScriptConfig::default()
                },
            },
            &spec,
        )
        .expect("loads")
        .world
    };
    let text = |world: &mut cotoroid_core::World| {
        run(world, 2);
        let answer = world.query(&[Query::DialogueText]);
        let [QueryResult::DialogueText(Some(view))] = answer.as_slice() else {
            panic!("{answer:?}");
        };
        (view.entry.clone(), view.replies[0].clone())
    };
    let mut named = load_as(Some(cotoroid_core::PlayerName {
        first: "Ana".into(),
        last: "Vel".into(),
    }));
    assert_eq!(
        text(&mut named),
        (
            Some("Hi Ana Vel.".to_owned()),
            Some("Ana Vel! <CUSTOM9>".to_owned())
        )
    );
    let mut nameless = load_as(None);
    assert_eq!(
        text(&mut nameless),
        (
            Some("Hi <FullName>.".to_owned()),
            Some("<FirstName> <LastName>! <CUSTOM9>".to_owned())
        )
    );
}

/// Camera directives: an entry's `CameraID` names the area's static camera
/// with that id; `SetDialogPlaceableCamera` emits one too.
#[test]
fn camera_directives_name_the_static_camera() {
    let mut dlg = two_step();
    dlg.entries[0].camera_id = Some(1);
    dlg.entries[0].camera_angle = Some(6);
    dlg.entries[0].script = Some(ResRef::new("syn_cam"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_cam",
        vec![d("SetDialogPlaceableCamera", vec![E::I(1)])],
    );
    let loaded = load(&m);
    let camera = loaded
        .world
        .module_view()
        .unwrap()
        .entities
        .iter()
        .find(|d| d.kind == EntityKind::Camera)
        .unwrap()
        .id;
    let mut world = loaded.world;
    let (events, _) = run(&mut world, 2);
    let shots: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueCamera { shot, .. } => Some(shot.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(shots.len(), 2, "the script's shot, then the entry's");
    assert!(shots.iter().all(|s| s.static_camera == Some(camera)));
    assert_eq!(shots[1].angle, 6);
    assert_eq!(shots[1].camera_id, Some(1));
}

/// ADR-0018 amendment 42: a camera the entry's own script places at once is
/// the entry's shot, whatever angle the entry has; the next entry cuts to its
/// own again.
#[test]
fn a_camera_the_entry_script_places_stands() {
    for authored in [None, Some(2), Some(6)] {
        let mut dlg = two_step();
        dlg.entries[0].camera_angle = authored;
        dlg.entries[0].script = Some(ResRef::new("syn_cam"));
        let mut m = module_with(&dlg);
        m.script(
            "syn_cam",
            vec![d("SetDialogPlaceableCamera", vec![E::I(1)])],
        );
        let mut world = load(&m).world;
        let (events, _) = run(&mut world, 2);
        let shot = events
            .iter()
            .rev()
            .find_map(|e| match e {
                CoreEvent::DialogueCamera { shot, .. } => Some(shot.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!((shot.angle, shot.camera_id), (6, Some(1)), "{authored:?}");
        assert!(shot.static_camera.is_some());
        assert_eq!(shot.cycled_angle, None);
        let active = world.dialogue_view().unwrap().active_camera.unwrap();
        assert_eq!(active.shot, shot, "the snapshot holds the same shot");

        let plan = DialoguePlan { choices: vec![0] };
        let (report, _, _, _) = run_with_dialogue(load(&m).world, &[], 600, &plan, 1).unwrap();
        let after: Vec<_> = report
            .events
            .iter()
            .skip_while(|e| !matches!(e, CoreEvent::DialogueReplyChosen { .. }))
            .filter_map(|e| match e {
                CoreEvent::DialogueCamera { shot, .. } => Some(shot.angle),
                _ => None,
            })
            .collect();
        assert_eq!(after.first(), Some(&0), "the next entry's own angle");
    }
}

/// The dialogue state round-trips through serde mid-conversation, and a
/// restore continues identically; a restore against other DLG bytes ends
/// the conversation `ContentChanged`.
#[test]
fn dialogue_state_round_trips_and_restores() {
    let m = module_with(&two_step());
    let mut world = load(&m).world;
    run(&mut world, 50);
    let state = world.dialogue().unwrap().clone();
    assert!(state.is_settled());
    let json = serde_json::to_string(&state).unwrap();
    let back: cotoroid_core::DialogueState = serde_json::from_str(&json).unwrap();
    assert_eq!(back, state);

    let mut restored = world.clone();
    assert!(restored.restore_dialogue(back.clone()).is_empty());
    let (a, sa) = run(&mut world, 300);
    let (b, sb) = run(&mut restored, 300);
    assert_eq!(a, b);
    assert_eq!(sa, sb);

    let mut tampered = back;
    tampered.active.as_mut().unwrap().digest = "0".repeat(64);
    let mut other = load(&m).world;
    run(&mut other, 50);
    let events = other.restore_dialogue(tampered);
    assert!(matches!(
        events.as_slice(),
        [CoreEvent::DialogueEnded {
            reason: DialogueEndReason::ContentChanged,
            ..
        }]
    ));
    assert!(other.dialogue_view().is_none());
    assert_eq!(other.snapshot().control.context, PlayContext::World);
}

/// Two loads of the same content with the same choices give the same events
/// and hash, and the driver's reply commands replay to the same hash.
#[test]
fn deterministic_across_reloads() {
    let m = module_with(&two_step());
    let plan = DialoguePlan { choices: vec![1] };
    let (a, _, gen_a, prompts) = run_with_dialogue(load(&m).world, &[], 600, &plan, 1).unwrap();
    let (b, _, gen_b, _) = run_with_dialogue(load(&m).world, &[], 600, &plan, 1).unwrap();
    assert_eq!(a.hash, b.hash);
    assert_eq!(gen_a, gen_b);
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].chosen, 1);
    let replay = cotoroid_core::run_scheduled(load(&m).world, &gen_a, 600).unwrap();
    assert_eq!(replay.hash, a.hash);
    let first = run_with_dialogue(
        load(&m).world,
        &[],
        600,
        &DialoguePlan { choices: vec![0] },
        1,
    )
    .unwrap()
    .0;
    assert_ne!(first.hash, a.hash, "another choice, another run");
}

/// The reply driver answers every conversation it meets, one
/// after the other (the unit tests of `AnsweredHere` in `replay.rs` pin the
/// case where a later conversation reuses a node id, which a module change
/// causes: the counter of a module starts again).
#[test]
fn the_reply_driver_answers_two_conversations_in_a_row() {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    let mut start = start_from_creature(DLG);
    start.push(d(
        "DelayCommand",
        vec![E::F(30.0), act(start_from_creature(DLG))],
    ));
    m.script("syn_start", start);
    m.on_module_load("syn_start");
    // Reply 1 ends the conversation at once; the second start comes at 30 s.
    let plan = DialoguePlan {
        choices: vec![1, 1],
    };
    let (report, world, replies, prompts) =
        run_with_dialogue(load(&m).world, &[], 3000, &plan, 1).unwrap();
    assert_eq!(
        started(&report.events).len(),
        2,
        "both conversations started"
    );
    assert_eq!(
        prompts.len(),
        2,
        "one prompt answered in each conversation: {prompts:?}"
    );
    assert_eq!(replies.len(), 2);
    assert_eq!(ended(&report.events).len(), 2, "both conversations ended");
    assert!(world.dialogue_view().is_none());
}

/// A queued `ActionStartConversation` is plain save data (ADR-0012 section
/// 10): the action queue round-trips through serde.
#[test]
fn queued_conversation_actions_round_trip() {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.script("syn_start", start_from_creature(DLG));
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    world.step(&[]);
    let queue = &world.scripts().unwrap().objects[&creature()].actions;
    assert_eq!(queue.len(), 1);
    let json = serde_json::to_string(queue).unwrap();
    let back: std::collections::VecDeque<cotoroid_core::script::QueuedAction> =
        serde_json::from_str(&json).unwrap();
    assert_eq!(&back, queue);
}

/// Owner gone: destroying the owner ends the conversation `OwnerGone` with
/// no script.
#[test]
fn destroying_the_owner_ends_it() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_kill"));
    dlg.header.end_conversation = Some(ResRef::new("syn_end"));
    let mut m = module_with(&dlg);
    m.script("syn_kill", vec![d("DestroyObject", vec![E::SelfObj])]);
    m.script("syn_end", set_flag(1));
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 4);
    assert_eq!(ended(&events), [DialogueEndReason::OwnerGone]);
    assert!(!global_flag(&world, "syn_flag"));
    assert!(snap.dialogue.is_none());
}

/// The routines read the conversation: `GetIsConversationActive`,
/// `GetIsInConversation`, `GetLastConversation`, `GetJournalEntry`.
#[test]
fn conversation_routines_read_the_state() {
    let mut dlg = two_step();
    dlg.entries[0].script = Some(ResRef::new("syn_read"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_read",
        vec![
            d("AddJournalQuestEntry", vec![s("syn_q"), E::I(4)]),
            St::If(
                E::EqI(
                    Box::new(call("GetIsConversationActive", vec![])),
                    Box::new(E::I(1)),
                ),
                vec![St::If(
                    E::EqI(
                        Box::new(call("GetIsInConversation", vec![E::SelfObj])),
                        Box::new(E::I(1)),
                    ),
                    vec![St::If(
                        E::EqI(
                            Box::new(call("GetJournalEntry", vec![s("SYN_Q")])),
                            Box::new(E::I(4)),
                        ),
                        set_flag(1),
                        vec![],
                    )],
                    vec![],
                )],
                vec![],
            ),
        ],
    );
    let mut world = load(&m).world;
    run(&mut world, 2);
    assert!(global_flag(&world, "syn_flag"));
    assert_eq!(world.dialogue().unwrap().last_dialogue, DLG);
}

/// The object field `Conversation` names a conversation started with an
/// empty resref.
#[test]
fn an_empty_resref_uses_the_owners_conversation_field() {
    let mut m = TestModule::new();
    m.file("syn_own.dlg", bytes(&two_step()));
    m.set(
        "syn_c.utc",
        "Conversation",
        Value::ResRef(ResRef::new("syn_own")),
    );
    m.script("syn_start", start_from_creature(""));
    m.on_module_load("syn_start");
    let loaded = load(&m);
    assert_eq!(
        loaded.report.scripts.dialogues.named_by_objects,
        ["syn_own"]
    );
    let mut world = loaded.world;
    let (events, _) = run(&mut world, 2);
    let names: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::DialogueStarted { dialogue, .. } => Some(dialogue.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["syn_own"]);
}

#[test]
fn dialogue_entry_anims_dispatches_animation_started_events() {
    use cotoroid_formats::dlg::DlgAnim;
    use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
    use cotoroid_protocol::EntityId;

    let mut syn_model = SyntheticModel::new("syn_mc");
    for (name, length) in [("bow", 2.0), ("tlkforce", 1.5), ("cut001w", 1.0)] {
        syn_model.animations.push(SynAnimation {
            name: name.to_string(),
            length,
            transition: 0.0,
            root: "syn_mc".to_string(),
            events: Vec::new(),
            nodes: vec![("syn_mc".to_string(), None, Vec::new())],
        });
    }

    let mut entry_node = entry(embedded("Hello with animations!"), vec![]);
    entry_node.anims = vec![
        DlgAnim {
            struct_id: 0,
            participant: Some("owner".into()),
            animation: Some(10035),
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 1,
            participant: Some("PLAYER".into()),
            animation: Some(10040),
            extra: Default::default(),
        },
        DlgAnim {
            struct_id: 2,
            participant: Some("SYN_CREATURE".into()),
            animation: Some(1200),
            extra: Default::default(),
        },
    ];

    let dlg = conversation(vec![entry_node], vec![], vec![link(0)]);
    let mut m = module_with(&dlg);
    m.file("syn_mc.mdl", syn_model.build().0);

    let loaded = load(&m);
    let mut world = loaded.world;
    let (events, _) = run(&mut world, 3);

    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueNodeEntered { .. })),
        "dialogue entered"
    );

    let anim_events: Vec<(&str, bool, Option<u64>, EntityId)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AnimationStarted {
                entity,
                animation,
                looping,
                ticks,
                ..
            } => Some((animation.as_str(), *looping, *ticks, *entity)),
            _ => None,
        })
        .collect();

    // 10035: bow, once, 2.0s = 120 ticks, owner (creature)
    assert!(anim_events.contains(&("bow", false, Some(120), creature())));

    // 10040: tlkforce, looping, PLAYER (player): no length, it plays until
    // the line ends, however long a pause holds it (ADR-0018 amendment 1)
    assert!(anim_events.contains(&("tlkforce", true, None, player())));

    // 1200: cut001w, once, 1.0s = 60 ticks, SYN_CREATURE (creature)
    assert!(anim_events.contains(&("cut001w", false, Some(60), creature())));

    assert_eq!(world.scripts().unwrap().dialogue_stats.node_animations, 3);
}

/// A module-load script in which `holder_tag`'s conversation is started by
/// the object tagged `caller_tag`, with an empty resref
/// (`AssignCommand(caller, ActionStartConversation(holder, ""))`).
fn start_by(caller_tag: &str, holder_tag: &str) -> Vec<St> {
    vec![d(
        "AssignCommand",
        vec![
            tag(caller_tag),
            act(vec![d(
                "ActionStartConversation",
                vec![tag(holder_tag), s("")],
            )]),
        ],
    )]
}

/// ADR-0018 amendment 3: a trigger cannot converse, so when its script runs
/// `ActionStartConversation(holder)` the player does: the holder owns the
/// conversation (its own `Conversation` field supplies the resref) and the
/// player listens. Taris's first scene starts this way.
#[test]
fn a_trigger_that_starts_a_conversation_has_the_player_do_it() {
    let mut m = TestModule::new();
    m.file("syn_own.dlg", bytes(&two_step()));
    m.set(
        "syn_p.utp",
        "Conversation",
        Value::ResRef(ResRef::new("syn_own")),
    );
    m.script("syn_start", start_by("SYN_TRIG", "SYN_PLC"));
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    let holder = EntityId::new(h::PLC, 0);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(player())
            },
            ScriptObject::Entity(holder)
        )]
    );
    let view = snap.dialogue.expect("a dialogue view");
    assert_eq!(view.owner, ScriptObject::Entity(holder));
    assert_eq!(view.listener, Some(player()));
}

/// The rule is about who cannot converse: a placeable that runs the same
/// action converses itself (the caller stays the caller).
#[test]
fn a_placeable_that_starts_a_conversation_still_does_it_itself() {
    let mut m = TestModule::new();
    m.file("syn_own.dlg", bytes(&two_step()));
    m.set(
        "syn_p.utp",
        "Conversation",
        Value::ResRef(ResRef::new("syn_own")),
    );
    m.script("syn_start", start_by("SYN_PLC", "SYN_CREATURE"));
    m.on_module_load("syn_start");
    let mut world = load(&m).world;
    let (events, _) = run(&mut world, 2);
    assert_eq!(
        started(&events),
        [(
            DialogueStartSource::Action {
                caller: ScriptObject::Entity(EntityId::new(h::PLC, 0))
            },
            ScriptObject::Entity(EntityId::new(h::PLC, 0))
        )],
        "the placeable is the caller and owns its own conversation"
    );
}

// ---- Plot experience of nodes (ADR-0018 amendment 8) ---------------

fn plot_twoda() -> Vec<u8> {
    use cotoroid_formats::twoda::TwoDa;
    let mut t = TwoDa::new(vec!["label".into(), "xp".into()]);
    for (label, xp) in [
        ("p_zero", Some("0")),
        ("p_big", Some("1000")),
        ("p_nonum", None),
        ("p_small", Some("250")),
    ] {
        t.push_row(vec![Some(label.to_owned()), xp.map(str::to_owned)]);
    }
    t.to_binary().unwrap_or_default()
}

fn plot_world(dlg: &cotoroid_formats::dlg::Dlg) -> cotoroid_core::World {
    let mut m = module_with(dlg);
    m.file("plot.2da", plot_twoda());
    load(&m).world
}

fn player_xp(world: &cotoroid_core::World) -> i32 {
    world
        .sheet(player())
        .expect("player sheet")
        .progression
        .experience
}

fn xp_changes(events: &[CoreEvent]) -> Vec<i32> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ExperienceChanged { change, .. } => Some(*change),
            _ => None,
        })
        .collect()
}

/// An entry pays the fraction of its plot row; a reply pays when chosen;
/// the event is the usual one; PlotIndex -1 and unknown rows pay nothing.
#[test]
fn a_node_pays_the_fraction_of_its_plot_row() {
    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(1);
    dlg.entries[0].plot_xp_percentage = Some(0.35);
    dlg.replies[0].plot_index = Some(3);
    dlg.replies[0].plot_xp_percentage = Some(0.5);
    dlg.entries[1].plot_index = Some(-1);
    dlg.entries[1].plot_xp_percentage = Some(5.0);
    let mut world = plot_world(&dlg);
    let (mut events, snap) = until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 350, "entry 0: 1000 x 0.35");
    let node = snap.dialogue.unwrap().node;
    let (e, _) = world.step(&[cmd(1, select(node, 0))]);
    events.extend(e);
    events.extend(run(&mut world, 5).0);
    assert_eq!(player_xp(&world), 350 + 125, "reply 0: 250 x 0.5");
    assert_eq!(
        xp_changes(&events),
        vec![350, 125],
        "PlotIndex -1 pays nothing"
    );
    let stats = world.dialogue_stats().unwrap();
    assert_eq!((stats.plot_xp_nodes, stats.plot_xp_paid), (2, 475));
}

/// The product is floored to the whole point: an f32 share
/// such as 1.4 times 250 is 349.99999.. and still pays 350, and a half point
/// is not rounded up.
#[test]
fn plot_experience_floors_to_the_whole_point() {
    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(3);
    dlg.entries[0].plot_xp_percentage = Some(1.4);
    let mut world = plot_world(&dlg);
    until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 350);

    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(3);
    dlg.entries[0].plot_xp_percentage = Some(0.002); // 0.5 floors to 0
    let mut world = plot_world(&dlg);
    until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 0);

    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(3);
    dlg.entries[0].plot_xp_percentage = Some(0.007); // 1.75 floors to 1
    let mut world = plot_world(&dlg);
    until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 1);

    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(1);
    dlg.entries[0].plot_xp_percentage = Some(0.7); // f32 0.6999999, 1000 x 0.7
    let mut world = plot_world(&dlg);
    until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 700);

    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(2); // row without a number
    dlg.entries[0].plot_xp_percentage = Some(1.0);
    dlg.replies[0].plot_index = Some(40); // beyond the table
    dlg.replies[0].plot_xp_percentage = Some(1.0);
    let mut world = plot_world(&dlg);
    let (_, snap) = until_awaiting(&mut world, 400);
    let node = snap.dialogue.unwrap().node;
    world.step(&[cmd(1, select(node, 0))]);
    run(&mut world, 5);
    assert_eq!(player_xp(&world), 0);
    assert_eq!(world.dialogue_stats().unwrap().plot_xp_unknown, 2);
}

/// A conversation restored mid-way does not pay its node again, and the
/// restored world continues identically.
#[test]
fn plot_experience_is_not_paid_again_by_a_restore() {
    let mut dlg = two_step();
    dlg.entries[0].plot_index = Some(1);
    dlg.entries[0].plot_xp_percentage = Some(0.1);
    dlg.entries[1].plot_index = Some(1);
    dlg.entries[1].plot_xp_percentage = Some(0.2);
    let mut world = plot_world(&dlg);
    run(&mut world, 50);
    assert_eq!(player_xp(&world), 100);
    let state = world.dialogue().unwrap().clone();
    let mut restored = world.clone();
    assert!(restored.restore_dialogue(state).is_empty());
    assert_eq!(player_xp(&restored), 100);
    let (_, snap) = until_awaiting(&mut world, 400);
    let node = snap.dialogue.unwrap().node;
    world.step(&[cmd(1, select(node, 0))]);
    let (_, snap) = until_awaiting(&mut restored, 400);
    let node = snap.dialogue.unwrap().node;
    restored.step(&[cmd(1, select(node, 0))]);
    let (a, sa) = run(&mut world, 300);
    let (b, sb) = run(&mut restored, 300);
    assert_eq!(a, b);
    assert_eq!(sa, sb);
    assert_eq!(player_xp(&world), 300, "100 + 200 once each");
    assert_eq!(player_xp(&restored), 300);
}

/// A synthetic journal: the quest `q_xp` reads its experience from `plot.2da`
/// row 1 (1000), and two of its entries have a share.
fn journal_with_shares() -> cotoroid_formats::jrl::Jrl {
    use cotoroid_formats::jrl::{Jrl, JrlCategory, JrlEntry};
    let entry = |id: u32, share: Option<f32>| JrlEntry {
        id: Some(id),
        xp_percentage: share,
        ..JrlEntry::default()
    };
    Jrl {
        categories: vec![JrlCategory {
            tag: Some("Q_XP".to_owned()),
            plot_index: Some(1),
            entries: vec![entry(10, None), entry(20, Some(0.1)), entry(30, Some(0.6))],
            ..JrlCategory::default()
        }],
        ..Jrl::default()
    }
}

/// An entry reached pays its share of the category's plot row (ADR-0018
/// amendment 10): by a node's quest fields, once for a state already held, and
/// nothing for an entry without a share or a quest not in the journal.
#[test]
fn a_journal_entry_pays_its_share_of_the_plot_row() {
    let mut dlg = two_step();
    dlg.entries[0].quest = Some("q_xp".to_owned());
    dlg.entries[0].quest_entry = Some(10);
    dlg.replies[0].quest = Some("q_xp".to_owned());
    dlg.replies[0].quest_entry = Some(30);
    dlg.entries[1].quest = Some("q_other".to_owned());
    dlg.entries[1].quest_entry = Some(20);
    let mut world = plot_world(&dlg);
    world.attach_journal_text(&journal_with_shares());
    let (mut events, snap) = until_awaiting(&mut world, 400);
    assert_eq!(player_xp(&world), 0, "entry 10 has no share");
    let node = snap.dialogue.unwrap().node;
    let (e, _) = world.step(&[cmd(1, select(node, 0))]);
    events.extend(e);
    events.extend(run(&mut world, 5).0);
    assert_eq!(player_xp(&world), 600, "entry 30: 1000 x 0.6");
    assert_eq!(xp_changes(&events), vec![600]);
}

/// A populated `Sound` with no WAV leaves the line unvoiced
/// even when `VO_ResRef` has a WAV: the one name serves voice and LIP, and the
/// LIP candidate is `Sound` only.
#[test]
fn populated_sound_without_wav_is_unvoiced_and_lips_by_sound() {
    let mut dlg = two_step();
    dlg.entries[0].sound = Some(ResRef::new("Syn_Snd"));
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_vo"));
    let mut m = module_with(&dlg);
    m.file("syn_vo.wav", wav(1500));
    let mut world = load(&m).world;
    let (events, snap) = run(&mut world, 2);
    assert!(
        !node_timing(&events)
            .iter()
            .any(|(_, t)| *t == NodeTiming::VoiceOver),
        "no voice-over timing: {:?}",
        node_timing(&events)
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::DialogueNodeEntered {
            voice_resref: None,
            entry: 0,
            lip_resrefs,
            ..
        } if lip_resrefs == &["syn_snd".to_owned()]
    )));
    assert_eq!(snap.dialogue.as_ref().unwrap().voice_resref, None);
    assert_eq!(
        snap.dialogue.as_ref().unwrap().lip_resrefs,
        vec!["syn_snd".to_owned()]
    );
}

/// An empty `Sound` takes `VO_ResRef` for both the voice and
/// the LIP; a populated `Sound` with a WAV gives that voice and that LIP.
#[test]
fn one_name_serves_voice_and_lip() {
    let mut dlg = two_step();
    dlg.entries[0].vo_resref = Some(ResRef::new("Syn_Vo"));
    dlg.entries[1].sound = Some(ResRef::new("syn_snd"));
    dlg.entries[1].vo_resref = Some(ResRef::new("syn_vo"));
    let mut m = module_with(&dlg);
    m.file("syn_vo.wav", wav(1500));
    m.file("syn_snd.wav", wav(500));
    let mut world = load(&m).world;
    let (first, first_snap) = run(&mut world, 2);
    assert_eq!(node_timing(&first), [(90, NodeTiming::VoiceOver)]);
    let view = first_snap.dialogue.as_ref().unwrap();
    assert_eq!(view.voice_resref.as_deref(), Some("syn_vo"));
    assert_eq!(view.lip_resrefs, vec!["syn_vo".to_owned()]);
    let (_, snap) = until_awaiting(&mut world, 400);
    let (second, second_snap) = world.step(&[cmd(1, select(snap.dialogue.unwrap().node, 0))]);
    assert_eq!(node_timing(&second), [(30, NodeTiming::VoiceOver)]);
    let view = second_snap.dialogue.as_ref().unwrap();
    assert_eq!(view.voice_resref.as_deref(), Some("syn_snd"));
    assert_eq!(view.lip_resrefs, vec!["syn_snd".to_owned()]);
}

/// A condition script that marks `syn_flag` and passes.
fn marking_condition() -> Vec<St> {
    let mut body = set_flag(1);
    body.extend(const_condition(1));
    body
}

/// The speaker is resolved before the link's condition runs (ADR-0018
/// amendment 43): a link whose named speaker is absent is passed over
/// without running its condition script; a link whose speaker is present
/// runs it.
#[test]
fn an_absent_speakers_link_does_not_run_its_condition() {
    for (speaker, ran) in [("syn_absent", false), ("SYN_DOOR", true)] {
        let mut dlg = two_step();
        dlg.entries.push(entry(strref(9), vec![]));
        dlg.entries[0].speaker = Some(speaker.into());
        dlg.starting = vec![cond_link(0, "syn_mark"), link(2)];
        let mut m = module_with(&dlg);
        m.script("syn_mark", marking_condition());
        let mut world = load(&m).world;
        let (events, _) = run(&mut world, 2);
        assert_eq!(
            entries_entered(&events).first().copied(),
            Some(if ran { 0 } else { 2 })
        );
        assert_eq!(global_flag(&world, "syn_flag"), ran, "{speaker}");
    }
}

/// The same order after a reply.
#[test]
fn a_reply_does_not_run_the_condition_of_an_absent_speakers_link() {
    for (speaker, ran) in [("syn_absent", false), ("SYN_DOOR", true)] {
        let mut first = entry(strref(2), vec![]);
        first.speaker = Some(speaker.into());
        let fallback = entry(strref(3), vec![]);
        let dlg = conversation(
            vec![entry(strref(1), vec![link(0)]), first, fallback],
            vec![reply(None, vec![cond_link(1, "syn_mark"), link(2)])],
            vec![link(0)],
        );
        let mut m = module_with(&dlg);
        m.script("syn_mark", marking_condition());
        let mut world = load(&m).world;
        let (events, _) = run(&mut world, 400);
        assert_eq!(entries_entered(&events), [0, if ran { 1 } else { 2 }]);
        assert_eq!(global_flag(&world, "syn_flag"), ran, "{speaker}");
    }
}

/// A tag shared by several objects names the one nearest to the owner, not
/// the first by handle (ADR-0018 amendment 43).
#[test]
fn a_speaker_tag_names_the_object_nearest_the_owner() {
    let mut dlg = two_step();
    dlg.entries[0].speaker = Some("syn_plc".into());
    let mut world = load(&module_with(&dlg)).world;
    let (_, snap) = run(&mut world, 2);
    let at = |id: cotoroid_protocol::EntityId| {
        snap.entities
            .iter()
            .find(|e| e.id == id)
            .expect("entity")
            .position
    };
    let h = |n| cotoroid_protocol::EntityId::new(n, 0);
    let d2 = |id| {
        let (p, o) = (at(id), at(creature()));
        let q = |a: i64, b: i64| i128::from(a - b).pow(2);
        q(p.x_mm, o.x_mm) + q(p.y_mm, o.y_mm) + q(p.z_mm, o.z_mm)
    };
    assert_ne!(
        d2(h(scripts_common::h::PLC)),
        d2(h(scripts_common::h::PLC2)),
        "fixture must differ"
    );
    let nearest = if d2(h(scripts_common::h::PLC)) < d2(h(scripts_common::h::PLC2)) {
        h(scripts_common::h::PLC)
    } else {
        h(scripts_common::h::PLC2)
    };
    assert_eq!(snap.dialogue.expect("a dialogue").speaker, Some(nearest));
}

/// `OWNER` in any case names the conversation's owner.
#[test]
fn the_owner_word_names_the_owner_as_speaker() {
    let mut dlg = two_step();
    dlg.entries[0].speaker = Some("Owner".into());
    let mut world = load(&module_with(&dlg)).world;
    let (events, snap) = run(&mut world, 2);
    assert_eq!(entries_entered(&events).first().copied(), Some(0));
    assert_eq!(snap.dialogue.expect("a dialogue").speaker, Some(creature()));
}

/// A speaker that is gone when the player answers ends the conversation
/// before the reply's script runs (ADR-0018 amendment 43).
#[test]
fn a_speaker_gone_before_the_reply_ends_the_conversation() {
    let mut dlg = two_step();
    dlg.entries[0].speaker = Some("SYN_DOOR".into());
    dlg.entries[0].script = Some(ResRef::new("syn_remove"));
    dlg.replies[0].script = Some(ResRef::new("syn_rnode"));
    let mut m = module_with(&dlg);
    m.script(
        "syn_remove",
        vec![d(
            "DestroyObject",
            vec![tag("SYN_DOOR"), E::F(0.0), E::I(1), E::F(0.0)],
        )],
    );
    m.script("syn_rnode", set_flag(1));
    let mut world = load(&m).world;
    let (_, snap) = until_awaiting(&mut world, 400);
    let view = snap.dialogue.expect("a dialogue");
    let (events, _) = world.step(&[cmd(1, select(view.node, 0))]);
    assert_eq!(ended(&events), [DialogueEndReason::Finished]);
    assert!(
        !global_flag(&world, "syn_flag"),
        "the reply script never ran"
    );
}

/// `m` started for `game` with a talk table of `texts`.
fn world_with_texts(dlg: &Dlg, game: GameId, texts: &[&str]) -> World {
    let mut tlk = Tlk::new(0);
    for text in texts {
        tlk.push(TlkRecord::with_text(text).expect("record"));
    }
    let mut world = load(&module_with(dlg)).world;
    world.set_game_for_test(game);
    assert!(world.set_test_hit_points(player(), 10));
    world.attach_talk_table(Arc::new(
        TalkTable::parse(tlk.to_bytes().expect("tlk")).expect("talk table"),
    ));
    world
}

/// (ADR-0018 amendment 48) A line that is all writers' notes and names no
/// delay is a blank line in KotOR II, and a single reply of notes is taken by
/// itself. In KotOR I braces are ordinary text.
#[test]
fn a_line_and_a_reply_of_notes_are_wordless_in_kotor_two_only() {
    let dlg = conversation(
        vec![entry(strref(0), vec![link(0)]), entry(strref(1), vec![])],
        vec![reply(strref(0), vec![link(1)])],
        vec![link(0)],
    );
    let texts = ["{the camera pans over the hall}", "{sadly}bbbb"];
    let mut world = world_with_texts(&dlg, GameId::K2, &texts);
    let (events, _) = run(&mut world, 10);
    assert_eq!(entries_entered(&events), [0, 1]);
    assert_eq!(node_timing(&events)[0], (1, NodeTiming::Text));
    let mut world = world_with_texts(&dlg, GameId::K1, &texts);
    let (events, _) = run(&mut world, 600);
    assert_eq!(entries_entered(&events), [0]);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DialogueAwaitingReply { .. }))
    );
}

/// (ADR-0018 amendment 54) A single reply that names a blank entry of the talk
/// table is taken by itself and one the table does not have waits, in both
/// games. Offered beside another, the blank one has an empty text.
#[test]
fn a_reply_the_talk_table_leaves_blank_is_wordless() {
    let going_on = |to: u32| {
        conversation(
            vec![entry(strref(0), vec![link(0)]), entry(strref(0), vec![])],
            vec![reply(strref(to), vec![link(1)])],
            vec![link(0)],
        )
    };
    for game in [GameId::K1, GameId::K2] {
        let mut world = world_with_texts(&going_on(1), game, &["Hm.", ""]);
        let (events, _) = run(&mut world, 600);
        assert_eq!(entries_entered(&events), [0, 1], "{game:?}");
        let mut world = world_with_texts(&going_on(2), game, &["Hm.", ""]);
        let (events, _) = run(&mut world, 600);
        assert_eq!(entries_entered(&events), [0], "{game:?}");
    }
    let dlg = conversation(
        vec![entry(strref(0), vec![link(0), link(1)])],
        vec![reply(strref(1), vec![]), reply(embedded("Go."), vec![])],
        vec![link(0)],
    );
    let mut world = world_with_texts(&dlg, GameId::K2, &["Hm.", ""]);
    let _ = run(&mut world, 600);
    match world.query(&[Query::DialogueText]).remove(0) {
        QueryResult::DialogueText(Some(view)) => {
            assert_eq!(view.replies, [Some(String::new()), Some("Go.".to_owned())]);
        }
        other => panic!("{other:?}"),
    }
}

/// The words round a note are what the player is shown, and what the line's
/// length counts.
#[test]
fn a_note_leaves_the_words_round_it() {
    let words = "b".repeat(50);
    let dlg = conversation(
        vec![entry(strref(0), vec![link(0), link(1)])],
        vec![reply(strref(1), vec![]), reply(embedded("Go."), vec![])],
        vec![link(0)],
    );
    let noted = format!("{{with a long note about the voice}}{words}");
    let mut world = world_with_texts(&dlg, GameId::K2, &[&noted, "{lie} Yes."]);
    let (events, _) = run(&mut world, 2 + 200);
    assert_eq!(node_timing(&events), [(200, NodeTiming::Text)]);
    let view = match world.query(&[Query::DialogueText]).remove(0) {
        QueryResult::DialogueText(Some(view)) => view,
        other => panic!("{other:?}"),
    };
    assert_eq!(view.entry.as_deref(), Some(words.as_str()));
    assert_eq!(
        view.replies,
        [Some("Yes.".to_owned()), Some("Go.".to_owned())]
    );
}

/// A terminal's single reply of notes is still a page the player reads.
#[test]
fn a_reply_of_notes_on_a_terminal_waits() {
    let mut dlg = conversation(
        vec![entry(strref(1), vec![link(0)]), entry(strref(1), vec![])],
        vec![reply(strref(0), vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.conversation_type = Some(1);
    let mut world = world_with_texts(&dlg, GameId::K2, &["{next page}", "Page"]);
    let (events, _) = run(&mut world, 600);
    assert_eq!(entries_entered(&events), [0]);
}

/// (ADR-0018 amendment 50) In KotOR II a conversation that a script starts
/// behind a film begins half a second after it, so what the script put off by
/// a fifth of a second comes first. In KotOR I it begins at once.
#[test]
fn a_conversation_behind_a_film_begins_after_what_was_put_off_a_moment() {
    let first_line = |game: GameId| {
        let mut m = TestModule::new();
        m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
        let mut script = vec![
            d("PlayMovie", vec![s("syn_film")]),
            d("DelayCommand", vec![E::F(0.2), act(set_flag(1))]),
        ];
        script.extend(start_from_creature(DLG));
        m.script("syn_start", script);
        m.on_module_load("syn_start");
        let mut world = load(&m).world;
        world.set_game_for_test(game);
        assert!(world.set_test_hit_points(player(), 10));
        for tick in 1..=60 {
            let (events, _) = world.step(&[]);
            if !entries_entered(&events).is_empty() {
                return (tick, global_flag(&world, "syn_flag"));
            }
        }
        panic!("no conversation");
    };
    let (tick, put_off_is_done) = first_line(GameId::K2);
    assert!((30..=33).contains(&tick), "{tick}");
    assert!(put_off_is_done);
    let (tick, put_off_is_done) = first_line(GameId::K1);
    assert!(tick <= 3, "{tick}");
    assert!(!put_off_is_done);
}

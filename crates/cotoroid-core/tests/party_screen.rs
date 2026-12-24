// SPDX-License-Identifier: GPL-3.0-or-later

//! The party selection screen (ADR-0027 amendment 1, `specs/party.md`
//! section 8) on the synthetic module: the screen opens from
//! `ShowPartySelectionGUI`, the forced NPCs, the size limit and the
//! refusals of `ChooseParty`, spawning from the spawn kit, the exit script
//! running after the members exist, cancel, the automatic policy, a
//! conversation that holds the screen back, `SpawnAvailableNPC`, serde and
//! determinism. Tests that pin a provisional choice say so.

use crate::dialogue_common;
use crate::party_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::{PartyState, ScheduledCommand, World, run_scheduled_keep};
use cotoroid_formats::gff::Value;
use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, PartyChoiceRefusal,
    PartySelectionEnd, PlayContext, Query, QueryResult, RejectReason, ScriptObject, ScriptSource,
};

use party_common::*;
use scripts_common::{E, St, TestModule, call, d, s};

/// The template the screen spawns from (a copy of the synthetic creature
/// template with its own tag and an `OnSpawn` hook).
const TMPL: &str = "pa_t";
const TMPL_TAG: &str = "PA_T";

/// The synthetic module with the spawn template and the exit and spawn
/// scripts: `pa_exit` records the member count (slot 1), whether the
/// template's creature is a member (2) and a marker (3); `pa_spawn` records
/// slot 5 (the creature's `OnSpawn`).
fn base() -> TestModule {
    let mut m = module();
    let utc = m.current("syn_c.utc").expect("template");
    m.file(&format!("{TMPL}.utc"), utc);
    m.set(
        &format!("{TMPL}.utc"),
        "Tag",
        Value::ExoString(TMPL_TAG.to_owned()),
    );
    m.hook(&format!("{TMPL}.utc"), "ScriptSpawn", "pa_spawn");
    m.script(
        "pa_exit",
        vec![
            record(1, nullary("GetPartyMemberCount")),
            record(2, call("IsObjectPartyMember", vec![obj(TMPL_TAG)])),
            record(3, E::I(1)),
        ],
    );
    m.script("pa_spawn", vec![record(5, E::I(1))]);
    m
}

/// The module-load body: the slots made available by template, then the
/// screen.
fn open(slots: &[i32], exit: &str, force1: i32, force2: i32) -> Vec<St> {
    let mut body: Vec<St> = slots
        .iter()
        .map(|n| d("AddAvailableNPCByTemplate", vec![E::I(*n), s(TMPL)]))
        .collect();
    body.push(d(
        "ShowPartySelectionGUI",
        vec![s(exit), E::I(force1), E::I(force2)],
    ));
    body
}

/// A world whose screen is open (slots `slots`, forced `force1`/`force2`).
fn with_screen(slots: &[i32], exit: &str, force1: i32, force2: i32) -> World {
    let mut m = base();
    load_and_run(&mut m, open(slots, exit, force1, force2))
}

fn choose(members: &[i32]) -> CoreCommand {
    CoreCommand::ChooseParty {
        members: members.to_vec(),
    }
}

fn refused(events: &[CoreEvent], id: u64) -> Option<RejectReason> {
    match outcome(events, id) {
        Some(CommandOutcome::Rejected(r)) => Some(r),
        _ => None,
    }
}

fn accepted(events: &[CoreEvent], id: u64) -> bool {
    matches!(outcome(events, id), Some(CommandOutcome::Accepted { .. }))
}

fn position_of(events: &[CoreEvent], f: impl Fn(&CoreEvent) -> bool) -> Option<usize> {
    events.iter().position(f)
}

// ---- the screen opens ---------------------------------------------------------

#[test]
fn the_call_opens_a_modal_screen_and_the_world_keeps_running() {
    let mut m = base();
    m.on_module_load("pa_load");
    m.script("pa_load", open(&[0], "pa_exit", 0, -1));
    let mut w = load(&m);
    let events = run(&mut w, 2);
    // The request is made in tick 1's scripts and the screen opens in the
    // party phase of tick 2.
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PartySelectionOpened { tick, exit_script, forced }
            if tick.0 == 2 && exit_script == "pa_exit" && forced == &[0]
    )));
    assert!(w.party_screen_open());
    assert_eq!(w.control().context(), PlayContext::PartySelection);
    assert!(w.control().screen_open());
    // The core does not freeze the world: the tick advances.
    let before = w.tick();
    run(&mut w, 3);
    assert_eq!(w.tick().0, before.0 + 3);
    // The view lists the slot, forced and chosen, with its template.
    let QueryResult::PartySelection(Some(view)) = w.query(&[Query::PartySelection]).remove(0)
    else {
        panic!("no view");
    };
    assert_eq!(view.exit_script, "pa_exit");
    assert_eq!(view.forced, vec![0]);
    assert_eq!(view.max_picks, 2);
    assert_eq!(view.slots.len(), 1);
    let slot = &view.slots[0];
    assert_eq!((slot.npc, slot.forced, slot.chosen), (0, true, true));
    assert_eq!(slot.template.as_deref(), Some(TMPL));
    assert_eq!(slot.entity, None);
    assert!(slot.selectable);
}

#[test]
fn the_screen_context_refuses_world_commands_and_the_leader_switch() {
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let b = by_tag(&w, B.0);
    w.party_add_member(1, b).expect("joins");
    let events = w
        .step(&[
            cmd(
                1,
                CoreCommand::MoveIntent {
                    entity: player(),
                    target: cotoroid_protocol::Position::new(2_000, 2_000, 0),
                },
            ),
            cmd(2, set_leader(b)),
            cmd(
                3,
                CoreCommand::Interact {
                    actor: player(),
                    target: b,
                    queue: cotoroid_protocol::QueueMode::Replace,
                },
            ),
            cmd(4, CoreCommand::Wait),
        ])
        .0;
    assert_eq!(refused(&events, 1), Some(RejectReason::WrongContext));
    assert_eq!(refused(&events, 2), Some(RejectReason::WrongContext));
    assert_eq!(refused(&events, 3), Some(RejectReason::WrongContext));
    // A command without a class goes through.
    assert!(accepted(&events, 4));
}

#[test]
fn choosing_with_no_screen_is_refused() {
    let mut m = base();
    let mut w = load_and_run(&mut m, vec![]);
    let events = w
        .step(&[
            cmd(1, choose(&[0])),
            cmd(2, CoreCommand::CancelPartySelection),
        ])
        .0;
    assert_eq!(refused(&events, 1), Some(RejectReason::NoPartySelection));
    assert_eq!(refused(&events, 2), Some(RejectReason::NoPartySelection));
}

#[test]
fn a_request_waits_for_a_conversation_and_opens_when_it_ends() {
    use dialogue_common::{DLG, bytes, start_from_creature, two_step};
    let mut m = base();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    // The conversation starts at load; the screen is asked for half a second
    // later, from inside it (as a node script does).
    let mut body = start_from_creature(DLG);
    body.push(d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)]));
    body.push(d(
        "DelayCommand",
        vec![
            E::F(0.5),
            scripts_common::act(vec![d(
                "ShowPartySelectionGUI",
                vec![s("pa_exit"), E::I(0), E::I(-1)],
            )]),
        ],
    ));
    m.script("pa_load", body).on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 45);
    // The conversation holds the context; the screen is asked for, not open.
    assert!(matches!(
        w.control().context(),
        PlayContext::Conversation { .. }
    ));
    assert!(w.party_screen().is_some_and(|s| !s.is_open()));
    assert!(!w.control().screen_open());
    // The leader ends the conversation; the screen opens in the next party
    // phase.
    let events = w
        .step(&[cmd(1, CoreCommand::AbortConversation { actor: player() })])
        .0;
    assert!(accepted(&events, 1));
    let events = run(&mut w, 2);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PartySelectionOpened { .. }))
    );
    assert_eq!(w.control().context(), PlayContext::PartySelection);
}

#[test]
fn a_conversation_cannot_start_while_the_screen_is_open() {
    use dialogue_common::{DLG, bytes, start_from_creature, two_step};
    let mut m = base();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    // The creature tries to talk 40 ticks after load, with the screen open.
    m.script("pa_talk", start_from_creature(DLG));
    let mut body = open(&[0], "pa_exit", 0, -1);
    body.push(d(
        "DelayCommand",
        vec![
            E::F(0.7),
            scripts_common::act(vec![d(
                "ExecuteScript",
                vec![s("pa_talk"), E::SelfObj, E::I(0)],
            )]),
        ],
    ));
    m.script("pa_load", body).on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 60);
    assert!(w.party_screen_open());
    assert_eq!(w.control().context(), PlayContext::PartySelection);
    let refusals: u64 = w
        .scripts()
        .map_or(0, |s| s.dialogue_stats.refused.values().sum());
    assert!(refusals >= 1, "the conversation was refused as busy");
}

// ---- the choice ---------------------------------------------------------------

#[test]
fn the_forced_npc_is_made_from_its_template_and_joins_before_the_exit_script() {
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let before = w.module_view().expect("view").entities.len();
    let events = w.step(&[cmd(1, choose(&[0]))]).0;
    assert!(accepted(&events, 1));
    let spawned = position_of(&events, |e| {
        matches!(e, CoreEvent::NpcSpawned { npc: 0, .. })
    })
    .expect("spawned");
    let joined = position_of(&events, |e| {
        matches!(e, CoreEvent::PartyMemberJoined { npc: 0, .. })
    })
    .expect("joined");
    let closed = position_of(&events, |e| {
        matches!(
            e,
            CoreEvent::PartySelectionClosed {
                reason: PartySelectionEnd::Confirmed,
                ..
            }
        )
    })
    .expect("closed");
    assert!(spawned < joined && joined < closed);
    // The new creature is a member, in the table, in the module view.
    let t = by_tag(&w, TMPL_TAG);
    assert!(w.control().in_party(t));
    assert_eq!(w.party().slot(0).and_then(|s| s.entity), Some(t));
    let view = w.module_view().expect("view");
    assert_eq!(view.entities.len(), before + 1);
    let d = view
        .entities
        .iter()
        .find(|d| d.id == t)
        .expect("descriptor");
    assert_eq!(d.template.as_deref(), Some(TMPL));
    assert_eq!(d.tag.as_deref(), Some(TMPL_TAG));
    assert_eq!(w.control().context(), PlayContext::World);
    assert!(!w.control().screen_open());
    assert!(w.party_screen().is_none());
    // The exit script ran in this tick's party phase, after the member
    // existed: it saw two members and the template's creature in the party.
    assert_eq!(pa(&w, 1), Some(2));
    assert_eq!(pa(&w, 2), Some(1));
    assert_eq!(pa(&w, 3), Some(1));
    let ran = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ScriptRan {
                script,
                caller,
                source,
                ..
            } if script == "pa_exit" => Some((*caller, *source)),
            _ => None,
        })
        .expect("exit script ran");
    assert_eq!(ran, (ScriptObject::Module, ScriptSource::PartySelection));
    let exit_at = position_of(
        &events,
        |e| matches!(e, CoreEvent::ScriptRan { script, .. } if script == "pa_exit"),
    )
    .expect("exit");
    assert!(joined < exit_at);
    assert_eq!(w.party().stats().exit_scripts_run, 1);
}

#[test]
fn a_spawned_member_stands_behind_the_leader_and_runs_its_spawn_hook() {
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let events = w.step(&[cmd(1, choose(&[0]))]).0;
    assert!(accepted(&events, 1));
    let t = by_tag(&w, TMPL_TAG);
    let behind = ground(at(&w, t), at(&w, player()));
    // 2.5 m behind and 1.2 m aside, snapped to the walkmesh.
    assert!((700..=4_500).contains(&behind), "{behind} mm");
    // Its OnSpawn runs on the next tick, with the creature as OBJECT_SELF.
    assert_eq!(pa(&w, 5), Some(0));
    run(&mut w, 2);
    assert_eq!(pa(&w, 5), Some(1));
    // It has its sheet, perception and a view of its own.
    assert!(w.sheet(t).is_some());
}

#[test]
fn the_size_limit_and_the_refusals_leave_the_screen_open() {
    let mut w = with_screen(&[0, 1, 2], "pa_exit", 0, -1);
    w.party_set_selectable(2, false);
    let events = w
        .step(&[
            // 1: an NPC the table lacks.
            cmd(1, choose(&[0, 9])),
            // 2: a slot that is not selectable.
            cmd(2, choose(&[0, 2])),
            // 3: the same NPC twice.
            cmd(3, choose(&[0, 1, 1])),
            // 4: the forced NPC left out.
            cmd(4, choose(&[1])),
            // 5: nobody forced is picked.
            cmd(5, choose(&[])),
            // 6: cancelling is refused while an NPC is forced.
            cmd(6, CoreCommand::CancelPartySelection),
        ])
        .0;
    for (id, why) in [
        (1, PartyChoiceRefusal::UnknownNpc),
        (2, PartyChoiceRefusal::NotSelectable),
        (3, PartyChoiceRefusal::Duplicate),
        (4, PartyChoiceRefusal::ForcedMissing),
        (5, PartyChoiceRefusal::ForcedMissing),
        (6, PartyChoiceRefusal::ForcedCannotCancel),
    ] {
        assert_eq!(
            refused(&events, id),
            Some(RejectReason::CannotChooseParty(why)),
            "command {id}"
        );
    }
    assert!(w.party_screen_open());
    assert_eq!(w.party().stats().spawned, 0);
    // The party is the player's alone: three picks are too many whatever
    // the slots are.
    let mut w = with_screen(&[0, 1, 2], "pa_exit", 0, -1);
    let events = w.step(&[cmd(1, choose(&[0, 1, 2]))]).0;
    assert_eq!(
        refused(&events, 1),
        Some(RejectReason::CannotChooseParty(PartyChoiceRefusal::TooMany))
    );
    assert!(w.party_screen_open());
    // Two picks are the most (the player makes the third).
    let events = w.step(&[cmd(2, choose(&[0, 1]))]).0;
    assert!(accepted(&events, 2));
    assert_eq!(w.control().party().len(), MAX_PARTY_FOR_TEST);
    assert!(!w.party_screen_open());
}

/// `MAX_PARTY` (three), spelled for the assertion above.
const MAX_PARTY_FOR_TEST: usize = cotoroid_core::MAX_PARTY;

#[test]
fn the_pick_joins_in_the_order_given_and_two_forced_are_both_required() {
    let mut w = with_screen(&[0, 1], "pa_exit", 1, 0);
    // Forced in the order the call gave them.
    assert_eq!(w.auto_party_choice(), Some(vec![1, 0]));
    let events = w.step(&[cmd(1, choose(&[0]))]).0;
    assert_eq!(
        refused(&events, 1),
        Some(RejectReason::CannotChooseParty(
            PartyChoiceRefusal::ForcedMissing
        ))
    );
    let events = w.step(&[cmd(2, choose(&[1, 0]))]).0;
    assert!(accepted(&events, 2));
    let joined: Vec<i32> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PartyMemberJoined { npc, .. } => Some(*npc),
            _ => None,
        })
        .collect();
    assert_eq!(joined, vec![1, 0]);
    // Two creatures of the same template, each its own entity.
    let a = w.party().slot(0).and_then(|s| s.entity).expect("slot 0");
    let b = w.party().slot(1).and_then(|s| s.entity).expect("slot 1");
    assert_ne!(a, b);
    assert_ne!(at(&w, a), at(&w, b));
}

#[test]
fn members_left_out_are_removed_and_a_member_that_stays_is_kept() {
    let mut w = with_screen(&[0, 1], "pa_exit", 0, -1);
    let b = by_tag(&w, B.0);
    let c = by_tag(&w, C.0);
    w.party_add_member(3, b).expect("b joins");
    w.party_add_member(4, c).expect("c joins");
    // The party is full (player, B, C): the screen must make room.
    let events = w.step(&[cmd(1, choose(&[0, 3]))]).0;
    assert!(accepted(&events, 1), "{events:?}");
    assert!(w.control().in_party(b), "B stays, where it stands");
    assert!(!w.contains(c), "C was left out and is gone");
    let stats = w.party().stats();
    assert_eq!((stats.screen_removed, stats.screen_kept), (1, 1));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PartyMemberLeft { npc: 4, .. }))
    );
    // C's slot stays available, without a creature.
    assert!(w.party().slot(4).is_some());
    assert_eq!(w.party().slot(4).and_then(|s| s.entity), None);
}

#[test]
fn a_creature_that_already_stands_for_the_slot_joins_instead_of_a_second_copy() {
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let c = by_tag(&w, C.0);
    assert!(w.party_add_available(3, None, Some(c)));
    // The screen was opened before slot 3 existed; the pick may still name it.
    let events = w.step(&[cmd(1, choose(&[0, 3]))]).0;
    assert!(accepted(&events, 1));
    assert!(w.control().in_party(c));
    assert_eq!(w.party().stats().spawned, 1, "only slot 0 was made");
}

#[test]
fn a_template_with_no_kit_is_skipped_and_counted_but_the_screen_still_closes() {
    let mut m = base();
    let mut body = vec![d(
        "AddAvailableNPCByTemplate",
        vec![E::I(0), s("pa_nowhere")],
    )];
    body.push(d(
        "ShowPartySelectionGUI",
        vec![s("pa_exit"), E::I(0), E::I(-1)],
    ));
    let mut w = load_and_run(&mut m, body);
    assert!(!w.has_spawn_kit("pa_nowhere"));
    let events = w.step(&[cmd(1, choose(&[0]))]).0;
    assert!(accepted(&events, 1));
    assert_eq!(w.control().party().len(), 1);
    assert_eq!(w.party().stats().spawn_refused.get("no_kit"), Some(&1));
    // The exit script still ran (the content goes on).
    assert_eq!(pa(&w, 3), Some(1));
    assert_eq!(pa(&w, 1), Some(1));
}

#[test]
fn the_kits_are_built_at_load_for_constant_templates_only() {
    let mut m = base();
    let loaded = {
        m.script("pa_load", open(&[0, 1], "pa_exit", -1, -1));
        m.on_module_load("pa_load");
        m.load(cotoroid_core::script::ScriptMode::Strict)
    };
    assert_eq!(loaded.report.party_kits, 1);
    assert!(loaded.report.party_kits_failed.is_empty());
    assert_eq!(loaded.report.party_exit_scripts, 1);
    assert!(loaded.world.has_spawn_kit(TMPL));
    assert_eq!(
        loaded.world.spawn_kit_templates().collect::<Vec<_>>(),
        [TMPL]
    );
}

// ---- cancel and the automatic policy ---------------------------------------------

#[test]
fn a_screen_with_nothing_forced_can_be_cancelled_and_the_exit_script_does_not_run() {
    let mut w = with_screen(&[0, 1], "pa_exit", -1, -1);
    assert_eq!(w.auto_party_choice(), Some(vec![]));
    let events = w.step(&[cmd(1, CoreCommand::CancelPartySelection)]).0;
    assert!(accepted(&events, 1));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PartySelectionClosed {
            reason: PartySelectionEnd::Cancelled,
            ..
        }
    )));
    assert_eq!(w.control().party().len(), 1);
    assert_eq!(w.party().stats().spawned, 0);
    run(&mut w, 4);
    assert_ne!(pa(&w, 3), Some(1), "the exit script did not run");
    assert_eq!(w.auto_party_choice(), None);
    assert_eq!(w.control().context(), PlayContext::World);
}

#[test]
fn an_empty_pick_with_nothing_forced_is_the_current_party_gone() {
    let mut w = with_screen(&[0, 1], "", -1, -1);
    let b = by_tag(&w, B.0);
    w.party_add_member(0, b).expect("joins");
    let events = w.step(&[cmd(1, choose(&[]))]).0;
    assert!(accepted(&events, 1));
    assert!(!w.contains(b));
    // No exit script was named: none ran.
    assert_eq!(w.party().stats().exit_scripts_run, 0);
    assert_eq!(pa(&w, 3), Some(0));
}

#[test]
fn the_automatic_policy_is_the_forced_npcs_and_nothing_else() {
    let mut w = with_screen(&[0, 1, 2], "pa_exit", 2, -1);
    let b = by_tag(&w, B.0);
    w.party_add_member(1, b).expect("joins");
    // The member B (slot 1) is not forced: the policy drops it.
    let choice = w.auto_party_choice().expect("a screen is open");
    assert_eq!(choice, vec![2]);
    let events = w.step(&[cmd(1, choose(&choice))]).0;
    assert!(accepted(&events, 1));
    assert!(!w.contains(b));
    let t = w.party().slot(2).and_then(|s| s.entity).expect("spawned");
    assert!(w.control().in_party(t));
    assert_eq!(w.control().party().len(), 2);
    assert_eq!(w.auto_party_choice(), None);
}

#[test]
fn a_forced_npc_the_table_lacks_is_dropped_so_the_screen_can_close() {
    let mut w = with_screen(&[0], "pa_exit", 7, 0);
    assert_eq!(w.auto_party_choice(), Some(vec![0]));
    assert_eq!(w.party().stats().forced_dropped, 1);
    let events = w.step(&[cmd(1, choose(&[0]))]).0;
    assert!(accepted(&events, 1));
}

#[test]
fn a_second_call_while_the_screen_is_open_changes_nothing() {
    let mut m = base();
    // 0.7 s after load, while the screen is open, a script asks again.
    m.script(
        "pa_again",
        vec![d(
            "ShowPartySelectionGUI",
            vec![s("pa_other"), E::I(-1), E::I(-1)],
        )],
    );
    let mut body = open(&[0], "pa_exit", 0, -1);
    body.push(d(
        "DelayCommand",
        vec![
            E::F(0.7),
            scripts_common::act(vec![d(
                "ExecuteScript",
                vec![s("pa_again"), E::SelfObj, E::I(0)],
            )]),
        ],
    ));
    m.script("pa_load", body).on_module_load("pa_load");
    let mut w = load(&m);
    run(&mut w, 60);
    let screen = w.party_screen().expect("still the first screen");
    assert!(screen.is_open());
    assert_eq!(screen.exit_script(), "pa_exit");
    assert_eq!(screen.forced(), &[0]);
    let stats = w.party().stats();
    assert_eq!((stats.screens_requested, stats.screens_busy), (1, 1));
    assert_eq!(
        stats.routine_defaults.get("ShowPartySelectionGUI"),
        Some(&1)
    );
}

// ---- SpawnAvailableNPC --------------------------------------------------------------

#[test]
fn spawn_available_npc_makes_the_creature_where_asked_without_joining() {
    let mut m = base();
    let mut body = vec![d("AddAvailableNPCByTemplate", vec![E::I(0), s(TMPL)])];
    // GetLocation(GetFirstPC()) twice: the first call spawns, the second
    // answers the creature that now stands in the slot.
    let spawn = || {
        call(
            "SpawnAvailableNPC",
            vec![
                E::I(0),
                call("GetLocation", vec![call("GetFirstPC", vec![])]),
            ],
        )
    };
    body.push(record(1, call("GetIsObjectValid", vec![spawn()])));
    body.push(record(2, call("GetIsObjectValid", vec![spawn()])));
    // A slot the table lacks answers OBJECT_INVALID.
    body.push(record(
        3,
        call(
            "GetIsObjectValid",
            vec![call(
                "SpawnAvailableNPC",
                vec![
                    E::I(9),
                    call("GetLocation", vec![call("GetFirstPC", vec![])]),
                ],
            )],
        ),
    ));
    let w = load_and_run(&mut m, body);
    assert_eq!(pa(&w, 1), Some(1));
    assert_eq!(pa(&w, 2), Some(1));
    assert_eq!(pa(&w, 3), Some(0));
    let t = by_tag(&w, TMPL_TAG);
    assert!(!w.control().in_party(t), "spawning does not join");
    assert_eq!(w.party().slot(0).and_then(|s| s.entity), Some(t));
    let stats = w.party().stats();
    assert_eq!((stats.spawned, stats.spawn_unavailable), (1, 1));
    // Only one creature of the template exists.
    let copies = w
        .scripts()
        .and_then(|s| s.tags.get(&TMPL_TAG.to_ascii_lowercase()))
        .map_or(0, Vec::len);
    assert_eq!(copies, 1);
}

// ---- state: serde, pause, determinism ---------------------------------------------------

#[test]
fn an_open_screen_and_its_arguments_are_saved_state() {
    let w = with_screen(&[0, 1], "pa_exit", 1, 0);
    let json = serde_json::to_string(w.party()).expect("serialises");
    let back: PartyState = serde_json::from_str(&json).expect("reads");
    let screen = back.screen().expect("the screen is in the state");
    assert!(screen.is_open());
    assert_eq!(screen.exit_script(), "pa_exit");
    assert_eq!(screen.forced(), &[1, 0]);
    // The slots travel; the kits are content and are not in the state.
    assert_eq!(back.slots().count(), 2);
    let again = serde_json::to_string(&back).expect("serialises again");
    assert_eq!(json, again);
}

#[test]
fn the_screen_answers_while_the_game_is_paused_without_a_tick() {
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let tick = w.tick();
    let events = w.apply(&[cmd(1, choose(&[0]))]).0;
    assert!(accepted(&events, 1));
    assert_eq!(w.tick(), tick, "no time passed");
    assert!(w.control().in_party(by_tag(&w, TMPL_TAG)));
    // The exit script runs in the next tick's party phase (nothing ran yet).
    assert_eq!(pa(&w, 3), Some(0));
    run(&mut w, 1);
    assert_eq!(pa(&w, 3), Some(1));
}

fn scripted(tick: u64, id: u64, members: &[i32]) -> ScheduledCommand {
    ScheduledCommand {
        tick,
        id: CommandId(id),
        command: choose(members),
    }
}

fn hash_of(members: &[i32], tick: u64) -> String {
    let mut m = base();
    m.script("pa_load", open(&[0, 1], "pa_exit", 0, -1))
        .on_module_load("pa_load");
    let w = m.load(cotoroid_core::script::ScriptMode::Strict).world;
    let (report, _) = run_scheduled_keep(w, &[scripted(tick, 1, members)], 40).expect("runs");
    report.hash
}

#[test]
fn the_same_run_gives_the_same_hash_and_another_pick_another() {
    let a = hash_of(&[0], 5);
    assert_eq!(a, hash_of(&[0], 5));
    assert_ne!(a, hash_of(&[0, 1], 5));
    assert_ne!(a, hash_of(&[0], 6));
}

#[test]
fn the_player_cannot_be_picked_as_an_npc() {
    // NPC ids are slots; -1 (`NPC_PLAYER`) is no slot.
    let mut w = with_screen(&[0], "pa_exit", 0, -1);
    let events = w.step(&[cmd(1, choose(&[0, -1]))]).0;
    assert_eq!(
        refused(&events, 1),
        Some(RejectReason::CannotChooseParty(
            PartyChoiceRefusal::UnknownNpc
        ))
    );
    let _unused: Option<EntityId> = None;
}

#[test]
fn a_module_change_ends_the_screen_without_its_exit_script_and_keeps_the_kits() {
    use cotoroid_core::script::ScriptMode;
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let mut a = base();
    a.script("pa_load", open(&[0], "pa_exit", 0, -1))
        .on_module_load("pa_load");
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    assert!(w.party_screen_open());
    w.force_transition(MOD_B, WP_B_IN);
    let events = run(&mut w, 1);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
    );
    assert!(w.party_screen().is_none());
    assert_eq!(w.control().context(), PlayContext::World);
    assert!(!w.control().screen_open());
    run(&mut w, 3);
    assert_eq!(w.party().stats().exit_scripts_run, 0);
    // The table and the spawn kits travel with the party.
    assert!(w.party().slot(0).is_some());
    assert!(w.has_spawn_kit(TMPL));
}

/// A spawn kit holds every hook program of its creature, also
/// those the engine of the module that built it already had, so a kit carried
/// to another module (or built again from a save) does not depend on which
/// programs the engine of the moment holds. Before, the kit of `end_trask`
/// built in the first module of the opening was unlike the one built from the
/// second module's engine and a save made after the module change could not
/// be restored.
#[test]
fn a_carried_kit_brings_its_hook_programs_to_the_module_entered() {
    use cotoroid_core::script::ScriptMode;
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let mut a = base();
    // A creature of module A names the template's spawn script as its own
    // hook, so that the engine of A holds the program before any kit is
    // built.
    a.hook("syn_c.utc", "ScriptSpawn", "pa_spawn");
    a.script("pa_load", open(&[0], "pa_exit", 0, -1))
        .on_module_load("pa_load");
    let b = module_b();
    let mut w = a.load(ScriptMode::Strict).world;
    assert!(
        w.scripts()
            .is_some_and(|s| s.engine.program("pa_spawn").is_some()),
        "module A's engine holds the template's spawn script"
    );
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    assert!(w.has_spawn_kit(TMPL));
    assert!(
        w.scripts()
            .is_some_and(|s| s.engine.program("pa_spawn").is_none()),
        "module B's engine does not hold it"
    );
    let at = cotoroid_protocol::Position::new(1_000, 1_000, 0);
    w.spawn_from_kit(TMPL, at, cotoroid_protocol::Facing::default())
        .expect("the carried kit spawns in module B");
    assert!(
        w.scripts()
            .is_some_and(|s| s.engine.program("pa_spawn").is_some()),
        "the kit brought its spawn script to module B's engine"
    );
}

/// ADR-0027 amendment 12: a companion's script that only the module entered holds is found there
/// in a straight run, as it is after a restore.
#[test]
fn a_carried_kit_is_read_again_under_the_module_entered() {
    use cotoroid_core::script::ScriptMode;
    use transition_common::{MOD_B, WP_B_IN, module_b, source};
    let mut a = base();
    a.script("pa_load", open(&[0], "pa_exit", 0, -1))
        .on_module_load("pa_load");
    a.hook(&format!("{TMPL}.utc"), "ScriptDialogue", "pa_only_b");
    let mut b = module_b();
    let utc = a.current(&format!("{TMPL}.utc")).expect("the template");
    b.file(&format!("{TMPL}.utc"), utc);
    b.script("pa_only_b", Vec::new());
    let mut w = a.load(ScriptMode::Strict).world;
    assert!(
        w.scripts()
            .is_some_and(|s| s.engine.program("pa_only_b").is_none()),
        "module A does not hold it"
    );
    w.attach_module_source(source(&a, &b, ScriptMode::Strict));
    run(&mut w, 2);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 3);
    let at = cotoroid_protocol::Position::new(1_000, 1_000, 0);
    w.spawn_from_kit(TMPL, at, cotoroid_protocol::Facing::default())
        .expect("the carried kit spawns in module B");
    assert!(
        w.scripts()
            .is_some_and(|s| s.engine.program("pa_only_b").is_some()),
        "the kit read under module B holds it"
    );
}

// ---- a stance by slot (ADR-0056 decision 14) ------------------------------------

#[test]
fn a_stance_is_set_by_slot_before_the_companion_joins_adr0056() {
    use cotoroid_protocol::PartyStance;
    let slot_stance = |npc: i32, stance: PartyStance| CoreCommand::SetSlotStance { npc, stance };
    let shown = |w: &World, npc: i32| {
        let view = w.party_selection_view().expect("the screen is open");
        view.slots
            .iter()
            .find(|s| s.npc == npc)
            .expect("the slot")
            .stance
    };
    let mut w = with_screen(&[0, 1], "pa_exit", -1, -1);
    assert_eq!(shown(&w, 0), PartyStance::Balanced);
    // Slot 0 has no creature and is not in the party; the clock is held.
    let tick = w.tick();
    let events = w.apply(&[cmd(1, slot_stance(0, PartyStance::Support))]).0;
    assert!(accepted(&events, 1), "{events:?}");
    assert_eq!(w.tick(), tick, "no time passed");
    assert_eq!(shown(&w, 0), PartyStance::Support);
    assert_eq!(shown(&w, 1), PartyStance::Balanced);
    assert_eq!(w.slot_stance(0), PartyStance::Support);
    // Nobody in the party has it yet.
    assert!(w.snapshot().party_stances.is_empty());
    // A slot the table lacks is refused and keeps nothing.
    let events = w
        .apply(&[cmd(2, slot_stance(9, PartyStance::Aggressive))])
        .0;
    assert_eq!(
        refused(&events, 2),
        Some(RejectReason::CannotChooseParty(
            PartyChoiceRefusal::UnknownNpc
        ))
    );
    assert_eq!(w.slot_stance(9), PartyStance::Balanced);
    // The companion joins with the stance set for its slot.
    let events = w.step(&[cmd(3, choose(&[0]))]).0;
    assert!(accepted(&events, 3));
    let member = w.party().slot(0).and_then(|s| s.entity).expect("slot 0");
    assert_eq!(w.party_stance(member), PartyStance::Support);
    assert_eq!(
        w.snapshot()
            .party_stances
            .iter()
            .map(|v| (v.member, v.stance))
            .collect::<Vec<_>>(),
        vec![(member, PartyStance::Support)]
    );
    // Balanced removes the entry again (no screen is needed).
    let events = w.step(&[cmd(4, slot_stance(0, PartyStance::Balanced))]).0;
    assert!(accepted(&events, 4));
    assert_eq!(w.party_stance(member), PartyStance::Balanced);
    assert!(w.snapshot().party_stances.is_empty());
}

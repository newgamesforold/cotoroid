// SPDX-License-Identifier: GPL-3.0-or-later

//! The party (ADR-0027, `specs/party.md`) on the synthetic module: the
//! routines through assembled scripts, membership and its refusals, the
//! leader switch, solo mode, the follow default (round a wall, held by a
//! queue), members through a transition, and a party read from a synthetic
//! save. Tests that pin a provisional choice say so.

use crate::control_common;
use crate::interact_common;
use crate::party_common;
use crate::perception_common;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::script::ScriptMode;
use cotoroid_core::{FOLLOW_START_MM, FOLLOW_STOP_MM, MAX_PARTY, PartyRefusal, run_scheduled_keep};
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, EntityKind, Facing, Gait, LeaderCause,
    PartyLeaveReason, PlayContext, Query, QueryResult, RejectReason, ScriptObject, SteerStopReason,
};

use party_common::*;
use scripts_common::{E, act, call, d, s};

/// Joins `tag`'s creature as NPC `npc`.
fn join(w: &mut cotoroid_core::World, npc: i32, tag: &str) -> cotoroid_protocol::EntityId {
    let e = by_tag(w, tag);
    w.party_add_member(npc, e).expect("joins");
    e
}

// ---- the routines, through assembled scripts --------------------------------

#[test]
fn membership_routines_run_through_assembled_scripts() {
    let mut m = module();
    let w = load_and_run(
        &mut m,
        vec![
            record(1, nullary("GetPartyMemberCount")),
            record(2, call("AddPartyMember", vec![E::I(2), obj(B.0)])),
            record(3, nullary("GetPartyMemberCount")),
            record(4, call("IsObjectPartyMember", vec![obj(B.0)])),
            record(5, call("IsObjectPartyMember", vec![obj(C.0)])),
            record(6, call("IsNPCPartyMember", vec![E::I(2)])),
            // The NPC id is taken by another member, and B is a member.
            record(7, call("AddPartyMember", vec![E::I(2), obj(C.0)])),
            record(8, call("AddPartyMember", vec![E::I(5), obj(B.0)])),
            record(9, call("RemovePartyMember", vec![E::I(2)])),
            record(10, nullary("GetPartyMemberCount")),
            record(11, call("RemovePartyMember", vec![E::I(2)])),
            // The slot stays after the member leaves.
            record(12, call("IsAvailableCreature", vec![E::I(2)])),
            record(
                13,
                call("IsObjectPartyMember", vec![call("GetFirstPC", vec![])]),
            ),
        ],
    );
    let got: Vec<_> = (1..=13).map(|i| pa(&w, i).expect("recorded")).collect();
    assert_eq!(got, [1, 1, 2, 1, 0, 1, 0, 0, 1, 1, 0, 1, 1]);
}

#[test]
fn index_zero_is_the_leader_then_join_order() {
    let mut m = module();
    let mut w = load(&m);
    let b = join(&mut w, 2, B.0);
    let c = join(&mut w, 3, C.0);
    assert_eq!(w.party_member_by_index(0), Some(player()));
    assert_eq!(w.party_member_by_index(1), Some(b));
    assert_eq!(w.party_member_by_index(2), Some(c));
    assert_eq!(w.party_member_by_index(3), None);
    // After a switch the new leader is index 0 and the others keep
    // their join order.
    assert_eq!(w.party_set_leader(c, LeaderCause::Command), Ok(true));
    assert_eq!(w.party_member_by_index(0), Some(c));
    assert_eq!(w.party_member_by_index(1), Some(player()));
    assert_eq!(w.party_member_by_index(2), Some(b));
    // The same through a script (a fresh world, so the loader's order
    // is the join order).
    m.script(
        "pa_idx",
        vec![
            record(
                1,
                call(
                    "GetIsPC",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
            record(
                2,
                call(
                    "GetIsObjectValid",
                    vec![call("GetPartyMemberByIndex", vec![E::I(1)])],
                ),
            ),
            record(
                3,
                call(
                    "GetIsObjectValid",
                    vec![call("GetPartyMemberByIndex", vec![E::I(-1)])],
                ),
            ),
            record(4, call("AddPartyMember", vec![E::I(2), obj(B.0)])),
            record(
                5,
                call(
                    "GetIsObjectValid",
                    vec![call("GetPartyMemberByIndex", vec![E::I(1)])],
                ),
            ),
        ],
    )
    .on_module_load("pa_idx");
    let mut w = load(&m);
    run(&mut w, 2);
    let got: Vec<_> = (1..=5).map(|i| pa(&w, i).expect("recorded")).collect();
    assert_eq!(got, [1, 0, 0, 1, 1]);
}

#[test]
fn leader_and_solo_routines() {
    let mut m = module();
    let w = load_and_run(
        &mut m,
        vec![
            record(1, nullary("GetSoloMode")),
            d("SetSoloMode", vec![E::I(1)]),
            record(2, nullary("GetSoloMode")),
            d("SetSoloMode", vec![E::I(0)]),
            record(3, nullary("GetSoloMode")),
            record(4, call("AddPartyMember", vec![E::I(2), obj(B.0)])),
            // NPC_PLAYER is the player: already leading.
            record(5, call("SetPartyLeader", vec![E::I(-1)])),
            record(6, call("SetPartyLeader", vec![E::I(2)])),
            record(
                7,
                call(
                    "IsObjectPartyMember",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
            // The new leader is index 0 and not the player.
            record(
                8,
                call(
                    "GetIsPC",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
            // An NPC that is not a member cannot lead.
            record(9, call("SetPartyLeader", vec![E::I(7)])),
            record(10, call("SetPartyLeader", vec![E::I(-1)])),
            record(
                11,
                call(
                    "GetIsPC",
                    vec![call("GetPartyMemberByIndex", vec![E::I(0)])],
                ),
            ),
        ],
    );
    let got: Vec<_> = (1..=11).map(|i| pa(&w, i).expect("recorded")).collect();
    // Record 8: the member at index 0 leads, so GetIsPC is true for it.
    assert_eq!(got, [0, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1]);
    assert!(!w.control().solo());
}

#[test]
fn available_npc_routines_and_the_counted_ones() {
    let mut m = module();
    let w = load_and_run(
        &mut m,
        vec![
            record(
                1,
                call("AddAvailableNPCByTemplate", vec![E::I(4), s("PA_Tmpl")]),
            ),
            // The same slot twice, an empty template and a bad id.
            record(
                2,
                call("AddAvailableNPCByTemplate", vec![E::I(4), s("p_other")]),
            ),
            record(3, call("AddAvailableNPCByTemplate", vec![E::I(5), s("")])),
            record(
                4,
                call("AddAvailableNPCByTemplate", vec![E::I(99), s("p_x")]),
            ),
            record(5, call("IsAvailableCreature", vec![E::I(4)])),
            record(6, call("IsAvailableCreature", vec![E::I(5)])),
            record(7, call("AddAvailableNPCByObject", vec![E::I(6), obj(B.0)])),
            record(8, call("AddAvailableNPCByObject", vec![E::I(6), obj(C.0)])),
            record(
                9,
                call("AddAvailableNPCByObject", vec![E::I(7), E::Invalid]),
            ),
            // A slot with no creature cannot be a member.
            record(10, call("IsNPCPartyMember", vec![E::I(4)])),
            record(11, call("GetNPCSelectability", vec![E::I(4)])),
            d("SetNPCSelectability", vec![E::I(4), E::I(0)]),
            record(12, call("GetNPCSelectability", vec![E::I(4)])),
            record(13, call("RemoveAvailableNPC", vec![E::I(4)])),
            record(14, call("IsAvailableCreature", vec![E::I(4)])),
            record(15, call("RemoveAvailableNPC", vec![E::I(4)])),
            // SpawnAvailableNPC answers the creature a slot already has.
            record(
                16,
                call(
                    "GetIsObjectValid",
                    vec![call(
                        "SpawnAvailableNPC",
                        vec![
                            E::I(6),
                            call("GetLocation", vec![call("GetFirstPC", vec![])]),
                        ],
                    )],
                ),
            ),
            d("ShowPartySelectionGUI", vec![s("")]),
            d("ActionFollowLeader", vec![]),
        ],
    );
    let got: Vec<_> = (1..=16).map(|i| pa(&w, i).expect("recorded")).collect();
    assert_eq!(got, [1, 0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 1, 0, 0, 1]);
    let stats = w.party().stats();
    assert_eq!(stats.spawn_unavailable, 0);
    // The screen is asked for, not defaulted; it waits for the world
    // context and opens in a later party phase.
    assert_eq!(stats.screens_requested, 1);
    assert_eq!(stats.routine_defaults.get("ShowPartySelectionGUI"), None);
    assert_eq!(stats.routine_defaults.get("ActionFollowLeader"), Some(&1));
    // The by-object slot points at its creature; the template slot's
    // template is lowercase.
    let b = by_tag(&w, B.0);
    assert_eq!(w.party().slot(6).and_then(|x| x.entity), Some(b));
}

#[test]
fn the_template_of_a_slot_is_kept_lowercase() {
    let mut m = module();
    let w = load_and_run(
        &mut m,
        vec![record(
            1,
            call("AddAvailableNPCByTemplate", vec![E::I(1), s("  P_Mixed ")]),
        )],
    );
    assert_eq!(
        w.party()
            .slot(1)
            .and_then(|x| x.template.clone())
            .as_deref(),
        Some("p_mixed")
    );
}

#[test]
fn set_available_npc_id_points_an_existing_slot_and_counts_a_missing_one() {
    let mut m = module();
    let w = load_and_run(
        &mut m,
        vec![
            record(
                1,
                call("AddAvailableNPCByTemplate", vec![E::I(4), s("p_x")]),
            ),
            d("SetAvailableNPCId", vec![E::I(4), obj(C.0)]),
            // No such slot: counted, nothing happens.
            d("SetAvailableNPCId", vec![E::I(3), obj(C.0)]),
        ],
    );
    assert_eq!(pa(&w, 1), Some(1));
    let c = by_tag(&w, C.0);
    assert_eq!(w.party().slot(4).and_then(|x| x.entity), Some(c));
    assert!(w.party().slot(3).is_none());
    assert_eq!(
        w.party().stats().routine_defaults.get("SetAvailableNPCId"),
        Some(&1)
    );
}

// ---- membership --------------------------------------------------------------

#[test]
fn joining_reports_an_event_and_the_snapshot_lists_the_member() {
    let mut w = load(&module());
    let b = by_tag(&w, B.0);
    w.party_add_member(2, b).expect("joins");
    let (events, snap) = w.step(&[]);
    // The join happened between steps: its event is in the next step's
    // stream only if made inside a step. Scripts do it inside a step:
    assert!(events.is_empty());
    assert_eq!(snap.control.party, vec![player(), b]);
    assert_eq!(snap.control.leader, Some(player()));

    let mut m = module();
    m.script(
        "pa_join",
        vec![record(1, call("AddPartyMember", vec![E::I(2), obj(B.0)]))],
    )
    .on_module_load("pa_join");
    let mut w = load(&m);
    let events = run(&mut w, 2);
    let b = by_tag(&w, B.0);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PartyMemberJoined { member, npc: 2, .. } if *member == b
    )));
}

#[test]
fn refusals_leave_the_party_unchanged() {
    let mut w = load(&module());
    let b = by_tag(&w, B.0);
    let c = by_tag(&w, C.0);
    let door = by_tag(&w, "SYN_DOOR");
    assert_eq!(w.party_add_member(-1, b), Err(PartyRefusal::BadNpcId));
    assert_eq!(w.party_add_member(32, b), Err(PartyRefusal::BadNpcId));
    assert_eq!(w.party_add_member(1, door), Err(PartyRefusal::NotACreature));
    assert_eq!(
        w.party_add_member(1, player()),
        Err(PartyRefusal::NotACreature)
    );
    w.party_add_member(1, b).expect("joins");
    assert_eq!(w.party_add_member(1, b), Err(PartyRefusal::AlreadyMember));
    assert_eq!(w.party_add_member(1, c), Err(PartyRefusal::NpcTaken));
    w.party_add_member(2, c).expect("joins");
    // The player and two companions: the party holds three.
    assert_eq!(MAX_PARTY, 3);
    let d_ = by_tag(&w, D.0);
    assert_eq!(w.party_add_member(3, d_), Err(PartyRefusal::Full));
    assert_eq!(w.control().party().len(), 3);
    let refused = &w.party().stats().refused;
    assert_eq!(refused.get("bad_npc_id"), Some(&2));
    assert_eq!(refused.get("full"), Some(&1));
}

#[test]
fn a_dead_creature_cannot_join_and_a_dead_leader_hands_over() {
    let mut m = module();
    m.set(
        "syn_c.utc",
        "MaxHitPoints",
        cotoroid_formats::gff::Value::Short(20),
    );
    m.set(
        "syn_c.utc",
        "CurrentHitPoints",
        cotoroid_formats::gff::Value::Short(20),
    );
    m.set(
        "syn_c.utc",
        "HitPoints",
        cotoroid_formats::gff::Value::Short(20),
    );
    let mut w = load(&m);
    let b = by_tag(&w, B.0);
    let c = by_tag(&w, C.0);
    w.party_add_member(1, b).expect("joins");
    w.party_add_member(2, c).expect("joins");
    // B leads and dies: the first living member in join order takes over
    // (the player, who joined first).
    assert_eq!(w.party_set_leader(b, LeaderCause::Command), Ok(true));
    assert!(w.set_test_hit_points(b, 0));
    let events = run(&mut w, 1);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LeaderChanged { from: Some(f), to, cause: LeaderCause::Succession, .. }
            if *f == b && *to == player()
    )));
    assert_eq!(w.control().leader(), Some(player()));
    // A dead creature does not join.
    let d_ = by_tag(&w, D.0);
    assert!(w.set_test_hit_points(d_, 0));
    w.party_remove_member(1).expect("B leaves");
    assert_eq!(w.party_add_member(3, d_), Err(PartyRefusal::Dead));
    // A dead member cannot lead.
    assert!(w.set_test_hit_points(c, 0));
    assert_eq!(
        w.party_set_leader(c, LeaderCause::Command),
        Err(PartyRefusal::Dead)
    );
    let (events, _) = w.step(&[cmd(1, set_leader(c))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::ActorDead))
    );
}

#[test]
fn removing_a_member_keeps_the_creature_and_the_slot_and_reports() {
    let mut m = module();
    m.script(
        "pa_rm",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(B.0)]),
            d("RemovePartyMember", vec![E::I(2)]),
        ],
    )
    .on_module_load("pa_rm");
    let mut w = load(&m);
    let events = run(&mut w, 2);
    let b = by_tag(&w, B.0);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PartyMemberLeft { member, npc: 2, reason: PartyLeaveReason::Removed, .. }
            if *member == b
    )));
    assert!(w.contains(b), "the creature stays in the world");
    assert_eq!(w.party().slot(2).and_then(|x| x.entity), Some(b));
    assert!(!w.control().in_party(b));
    assert_eq!(w.control().party(), [player()]);
}

#[test]
fn a_creature_that_rejoins_under_another_npc_id_leaves_its_old_slot() {
    // Found by the proptest: Add(21), Remove(21), Add(0) of one creature.
    let mut w = load(&module());
    let d_ = join(&mut w, 21, D.0);
    assert_eq!(w.party_remove_member(21), Ok(d_));
    w.party_add_member(0, d_).expect("rejoins");
    assert_eq!(w.party().slot(0).and_then(|s| s.entity), Some(d_));
    assert_eq!(w.party().slot(21).map(|s| s.entity), Some(None));
    assert_eq!(w.party().npc_of(d_), Some(0));
}

#[test]
fn a_removed_leader_hands_the_lead_to_the_player() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    w.party_set_leader(b, LeaderCause::Command).expect("leads");
    assert_eq!(w.party_remove_member(2), Ok(b));
    assert_eq!(w.control().leader(), Some(player()));
}

#[test]
fn a_destroyed_member_leaves_the_party_and_its_slot() {
    let mut m = module();
    m.script(
        "pa_kill",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(B.0)]),
            d("SetPartyLeader", vec![E::I(2)]),
            d("DestroyObject", vec![obj(B.0)]),
        ],
    )
    .on_module_load("pa_kill");
    let mut w = load(&m);
    let events = run(&mut w, 2);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PartyMemberLeft {
            npc: 2,
            reason: PartyLeaveReason::Destroyed,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LeaderChanged { cause: LeaderCause::Succession, to, .. } if *to == player()
    )));
    assert_eq!(w.control().party(), [player()]);
    assert_eq!(w.party().slot(2).and_then(|x| x.entity), None);
}

#[test]
fn removing_an_available_npc_removes_its_member() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    assert!(w.party_remove_available(2));
    assert!(!w.control().in_party(b));
    assert!(w.party().slot(2).is_none());
    assert!(!w.party_remove_available(2));
}

#[test]
fn the_party_query_lists_members_and_available_npcs() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    assert!(w.party_add_available(5, Some("p_x".into()), None));
    assert!(w.party_set_selectable(5, false));
    w.party_set_solo(true);
    let QueryResult::Party(view) = w.query(&[Query::Party]).remove(0) else {
        panic!("a party view");
    };
    assert_eq!(view.leader, Some(player()));
    assert_eq!(view.members, vec![player(), b]);
    assert_eq!(view.max_members, 3);
    assert!(view.solo);
    assert_eq!(view.available.len(), 2);
    assert_eq!(view.available[0].npc, 2);
    assert!(view.available[0].in_party);
    assert_eq!(view.available[0].entity, Some(b));
    assert_eq!(view.available[1].npc, 5);
    assert!(!view.available[1].selectable);
    assert_eq!(view.available[1].entity, None);
}

// ---- the leader switch --------------------------------------------------------

#[test]
fn set_leader_switches_the_leader_and_stops_the_old_steer() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    // The player steers east.
    let (e, _) = w.step(&[cmd(
        1,
        CoreCommand::Steer {
            actor: player(),
            heading: Facing(49_152),
            gait: Gait::Run,
        },
    )]);
    assert!(matches!(
        outcome(&e, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    let (events, snap) = w.step(&[cmd(2, set_leader(b))]);
    assert_eq!(
        outcome(&events, 2),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::SteerStopped { actor, reason: SteerStopReason::LeaderChanged, .. }
            if *actor == player()
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LeaderChanged { from: Some(f), to, cause: LeaderCause::Command, .. }
            if *f == player() && *to == b
    )));
    assert_eq!(snap.control.leader, Some(b));
    // The old leader no longer steers; the new one does.
    let steer = |actor| CoreCommand::Steer {
        actor,
        heading: Facing(0),
        gait: Gait::Run,
    };
    let (events, _) = w.step(&[cmd(3, steer(player())), cmd(4, steer(b))]);
    assert_eq!(
        outcome(&events, 3),
        Some(CommandOutcome::Rejected(RejectReason::NotLeader))
    );
    assert!(matches!(
        outcome(&events, 4),
        Some(CommandOutcome::Accepted { .. })
    ));
}

#[test]
fn set_leader_validates_the_actor_first() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    let c = by_tag(&w, C.0);
    let ghost = cotoroid_protocol::EntityId::new(999, 0);
    let (events, _) = w.step(&[
        cmd(1, set_leader(ghost)),
        cmd(2, set_leader(c)),
        cmd(3, set_leader(b)),
        cmd(4, set_leader(b)),
    ]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Rejected(RejectReason::UnknownEntity))
    );
    assert_eq!(
        outcome(&events, 2),
        Some(CommandOutcome::Rejected(RejectReason::NotInParty))
    );
    assert_eq!(
        outcome(&events, 3),
        Some(CommandOutcome::Accepted { action: None })
    );
    // Naming the leader again is accepted and changes nothing.
    assert_eq!(
        outcome(&events, 4),
        Some(CommandOutcome::Accepted { action: None })
    );
    let changes = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::LeaderChanged { .. }))
        .count();
    assert_eq!(changes, 1);
}

#[test]
fn set_leader_is_allowed_while_paused_and_is_not_blocked_by_no_clicks() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    let tick = w.tick();
    let (events, snap) = w.apply(&[cmd(1, set_leader(b))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
    assert_eq!(snap.control.leader, Some(b));
    assert_eq!(w.tick(), tick, "the game did not advance");
    // NoClicksFor does not stop a character switch.
    let mut m = module();
    m.script("pa_nc", vec![d("NoClicksFor", vec![E::F(5.0)])])
        .on_module_load("pa_nc");
    let mut w = load(&m);
    let b = join(&mut w, 2, B.0);
    run(&mut w, 2);
    assert!(
        w.control()
            .blocking(cotoroid_protocol::CommandClass::Movement)
            .is_some()
    );
    let (events, _) = w.step(&[cmd(1, set_leader(b))]);
    assert_eq!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { action: None })
    );
}

#[test]
fn a_new_leader_stops_following_and_the_old_one_starts() {
    let mut w = load(&module());
    let d_ = join(&mut w, 2, D.0);
    // D is far: it sets out.
    run(&mut w, 3);
    assert!(
        w.locomotion(d_)
            .is_some_and(|l| matches!(l, cotoroid_core::Locomotion::Path { .. }))
    );
    w.party_set_leader(d_, LeaderCause::Command).expect("leads");
    assert!(matches!(
        w.locomotion(d_),
        Some(cotoroid_core::Locomotion::Idle)
    ));
    // The player now follows D (it stands 5 m away).
    run(&mut w, 3);
    assert!(matches!(
        w.locomotion(player()),
        Some(cotoroid_core::Locomotion::Path { .. })
    ));
}

// ---- solo mode ------------------------------------------------------------------

#[test]
fn solo_mode_stops_the_members_and_reports() {
    let mut m = module();
    m.script(
        "pa_solo",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(D.0)]),
            d("SetSoloMode", vec![E::I(1)]),
        ],
    )
    .on_module_load("pa_solo");
    let mut w = load(&m);
    let events = run(&mut w, 60);
    let d_ = by_tag(&w, D.0);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::SoloModeChanged { solo: true, .. }))
    );
    assert!(w.control().solo());
    // D never moved.
    assert_eq!(
        at(&w, d_),
        cotoroid_protocol::Position::new(5500, 1000, at(&w, d_).z_mm)
    );
    assert!(
        w.party()
            .stats()
            .follow_held
            .get("solo")
            .copied()
            .unwrap_or(0)
            > 0
    );
    // Switching it off sends D after the leader.
    w.party_set_solo(false);
    run(&mut w, 400);
    assert!(ground(at(&w, d_), at(&w, player())) <= FOLLOW_START_MM);
}

// ---- the follow default ------------------------------------------------------------

#[test]
fn a_member_follows_round_a_wall() {
    let mut w = load(&module());
    let d_ = join(&mut w, 2, D.0);
    let leader_at = at(&w, player());
    assert!(ground(at(&w, d_), leader_at) > FOLLOW_START_MM);
    let mut min_y_beyond_wall = i64::MAX;
    let mut steps = 0;
    for _ in 0..600 {
        let (events, _) = w.step(&[]);
        steps += events
            .iter()
            .filter(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == d_))
            .count();
        let p = at(&w, d_);
        // The wall column of room 0: x in 3..4 m, y in 0..3 m.
        let in_wall = p.x_mm > 3_000 && p.x_mm < 4_000 && p.y_mm >= 0 && p.y_mm < 3_000;
        assert!(!in_wall, "D walked through the wall at {p:?}");
        if p.x_mm > 3_000 && p.x_mm < 4_000 {
            min_y_beyond_wall = min_y_beyond_wall.min(p.y_mm);
        }
    }
    assert!(steps > 20, "D moved ({steps} steps)");
    // It crossed the wall's column through the gap at y >= 3 m.
    assert!(min_y_beyond_wall != i64::MAX, "D crossed the column");
    assert!(min_y_beyond_wall >= 3_000, "gap used: {min_y_beyond_wall}");
    // And it ends within the start distance of the leader, on the mesh.
    let end = at(&w, d_);
    assert!(
        ground(end, leader_at) <= FOLLOW_START_MM,
        "ended at {end:?}"
    );
    assert!(w.party().stats().follow_plans >= 1);
    // A following member reports no TargetReached events.
    let events = run(&mut w, 5);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::TargetReached { entity, .. } if *entity == d_))
    );
}

#[test]
fn a_member_that_is_close_enough_does_not_move() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    let before = at(&w, b);
    let events = run(&mut w, 120);
    assert_eq!(at(&w, b), before);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::EntityMoved { entity, .. } if *entity == b))
    );
    const { assert!(FOLLOW_STOP_MM < FOLLOW_START_MM) };
}

#[test]
fn following_tracks_a_moving_leader() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    // The leader walks 6 m east in a straight line (room 0, then room 1).
    let target = cotoroid_protocol::Position::new(5_500, 3_500, 0);
    w.step(&[cmd(
        1,
        CoreCommand::MoveIntent {
            entity: player(),
            target,
        },
    )]);
    run(&mut w, 500);
    assert!(
        ground(at(&w, b), at(&w, player())) <= FOLLOW_START_MM,
        "B at {:?}, leader at {:?}",
        at(&w, b),
        at(&w, player())
    );
}

#[test]
fn a_member_with_a_queued_action_does_not_follow_until_it_is_done() {
    let mut m = module();
    m.script(
        "pa_busy",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(D.0)]),
            d(
                "AssignCommand",
                vec![obj(D.0), act(vec![d("ActionWait", vec![E::F(2.0)])])],
            ),
        ],
    )
    .on_module_load("pa_busy");
    let mut w = load(&m);
    let d_ = by_tag(&w, D.0);
    let start = at(&w, d_);
    // The wait is 120 ticks long, and a member whose queue is not empty
    // stays put (its own scripts decide what it does).
    run(&mut w, 100);
    assert_eq!(at(&w, d_), start);
    assert!(
        w.party()
            .stats()
            .follow_held
            .get("queue")
            .copied()
            .unwrap_or(0)
            > 0
    );
    run(&mut w, 200);
    assert!(at(&w, d_) != start, "it follows once the queue is empty");
}

#[test]
fn a_member_that_is_not_commandable_does_not_follow() {
    let mut m = module();
    m.script(
        "pa_nc",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(D.0)]),
            d("SetCommandable", vec![E::I(0), obj(D.0)]),
        ],
    )
    .on_module_load("pa_nc");
    let mut w = load(&m);
    let d_ = by_tag(&w, D.0);
    let start = at(&w, d_);
    run(&mut w, 200);
    assert_eq!(at(&w, d_), start);
}

// ---- determinism -------------------------------------------------------------------

fn scenario() -> cotoroid_core::World {
    let mut m = module();
    m.script(
        "pa_scn",
        vec![
            d("AddPartyMember", vec![E::I(2), obj(D.0)]),
            d("AddPartyMember", vec![E::I(3), obj(B.0)]),
        ],
    )
    .on_module_load("pa_scn");
    m.load(ScriptMode::Strict).world
}

#[test]
fn a_party_run_is_deterministic_and_a_clone_runs_alike() {
    let script = [cotoroid_core::ScheduledCommand {
        tick: 30,
        id: cotoroid_core::CommandId(1),
        command: set_leader(cotoroid_protocol::EntityId::new(0, 0)),
    }];
    let (r1, w1) = run_scheduled_keep(scenario(), &script, 700).expect("runs");
    let (r2, w2) = run_scheduled_keep(scenario(), &script, 700).expect("runs");
    assert_eq!(r1.hash, r2.hash);
    assert_eq!(w1.party_view(), w2.party_view());
    let mut a = scenario();
    let mut b = a.clone();
    for _ in 0..300 {
        assert_eq!(a.step(&[]), b.step(&[]));
    }
}

#[test]
fn the_party_table_round_trips_through_serde() {
    let mut w = load(&module());
    join(&mut w, 2, B.0);
    w.party_add_available(6, Some("p_x".into()), None);
    let json = serde_json::to_string(w.party()).expect("serialises");
    let back: cotoroid_core::PartyState = serde_json::from_str(&json).expect("reads");
    assert_eq!(
        back.slots()
            .map(|(n, s)| (n, s.clone()))
            .collect::<Vec<_>>(),
        w.party()
            .slots()
            .map(|(n, s)| (n, s.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(back.ai_style(), w.party().ai_style());
}

#[test]
fn the_module_has_four_creatures_and_only_creatures_join() {
    let w = load(&module());
    let creatures = w
        .module_view()
        .expect("module")
        .entities
        .iter()
        .filter(|d| d.kind == EntityKind::Creature)
        .count();
    assert_eq!(creatures, 4, "SYN_CREATURE and the three companions");
}

// ---- members through a transition (ADR-0023, ADR-0027 decision 4) ----------------

use transition_common::{MOD_A, MOD_B, WP_B_IN, changes, module_a, module_b, source, world};

/// Module A with the three companions and a heartbeat that prints, which
/// module B does not have.
fn module_a_with_party() -> scripts_common::TestModule {
    let mut a = module_a();
    for (tag, at) in [B, C, D] {
        add_creature(&mut a, tag, at);
    }
    catalogue(&mut a);
    a.script("pa_beat", vec![scripts_common::print("pa beat")]);
    a.hook("syn_c.utc", "ScriptHeartbeat", "pa_beat");
    a
}

fn party_world() -> cotoroid_core::World {
    let a = module_a_with_party();
    let b = module_b();
    let mut w = world(&a, &b);
    join(&mut w, 2, B.0);
    join(&mut w, 3, C.0);
    w
}

#[test]
fn members_travel_with_the_leader_and_arrive_around_the_player() {
    let mut w = party_world();
    let old_b = by_tag(&w, B.0);
    w.force_transition(MOD_B, WP_B_IN);
    let events = run(&mut w, 1);
    assert_eq!(changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let party = w.control().party().to_vec();
    assert_eq!(party.len(), 3);
    assert_eq!(party[0], player());
    // New handles in the new module; the tags, slots and the table follow.
    let b = by_tag(&w, B.0);
    let c = by_tag(&w, C.0);
    assert_eq!(party[1], b);
    assert_eq!(party[2], c);
    assert_eq!(w.party().slot(2).and_then(|s| s.entity), Some(b));
    assert_eq!(w.party().slot(3).and_then(|s| s.entity), Some(c));
    let _ = old_b;
    // They stand around the player: within the formation
    // distance and on the mesh, not on top of each other.
    let p = at(&w, player());
    let (pb, pc) = (at(&w, b), at(&w, c));
    for q in [pb, pc] {
        let dist = ground(p, q);
        assert!(dist > 0 && dist <= FOLLOW_START_MM, "{q:?} {dist}");
        assert!(
            w.walkmesh()
                .expect("mesh")
                .snap([q.x_mm as i32, q.y_mm as i32, q.z_mm as i32])
                .is_some()
        );
    }
    assert!(pb != pc);
    // The module view describes them, with their handles and tags.
    let view = w.module_view().expect("view");
    for id in [b, c] {
        let d = view
            .entities
            .iter()
            .find(|d| d.id == id)
            .expect("descriptor");
        assert_eq!(d.kind, EntityKind::Creature);
        assert!(d.tag.is_some() || d.template.is_some());
    }
    // The snapshot lists the party.
    let (_, snap) = w.step(&[]);
    assert_eq!(snap.control.party, party);
    assert!(snap.entities.iter().any(|e| e.id == b));
    let stats = w.party().stats();
    assert_eq!((stats.carried, stats.arrived), (2, 2));
}

#[test]
fn the_left_module_keeps_no_copy_and_going_back_brings_them_along() {
    let mut w = party_world();
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let kept = w.kept_module(MOD_A).expect("A is kept");
    let tags = kept.scripts().expect("scripts").tags.clone();
    assert!(!tags.contains_key("pa_b") && !tags.contains_key("pa_c"));
    assert!(tags.contains_key("pa_d"), "the others stay");
    // Back to A: the members return as exactly one copy each.
    w.force_transition(MOD_A, "");
    let events = run(&mut w, 1);
    assert_eq!(changes(&events).len(), 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    for t in ["pa_b", "pa_c"] {
        let list = w
            .scripts()
            .expect("scripts")
            .tags
            .get(t)
            .cloned()
            .unwrap_or_default();
        assert_eq!(list.len(), 1, "{t}");
        assert!(w.control().in_party(list[0]));
    }
    assert_eq!(w.control().party().len(), 3);
}

#[test]
fn the_leader_and_solo_mode_survive_a_transition() {
    let mut w = party_world();
    let b = by_tag(&w, B.0);
    w.party_set_leader(b, LeaderCause::Command).expect("leads");
    w.party_set_solo(true);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let new_b = by_tag(&w, B.0);
    assert_eq!(w.control().leader(), Some(new_b));
    assert!(w.control().solo());
    // Index 0 is the carried leader.
    assert_eq!(w.party_member_by_index(0), Some(new_b));
}

/// ADR-0027 amendment 31: the leader stands at the
/// arrival point, the main character takes its place in the formation, and
/// both enter the polygon there.
#[test]
fn a_leading_companion_arrives_at_the_arrival_point() {
    let arrive = |module: &str, waypoint: &str, lead: bool| {
        let mut a = module_a_with_party();
        a.script("pa_enter", vec![scripts_common::print("pa enter")]);
        a.hook("syn_t.utt", "ScriptOnEnter", "pa_enter");
        a.script("pa_area", vec![scripts_common::print("pa area")]);
        a.hook(&scripts_common::are_file(), "OnEnter", "pa_area");
        let mut w = world(&a, &module_b());
        join(&mut w, 2, B.0);
        join(&mut w, 3, C.0);
        if lead {
            let b = by_tag(&w, B.0);
            w.party_set_leader(b, LeaderCause::Command).expect("leads");
        }
        run(&mut w, 2);
        let before = w.scripts().expect("scripts").log.len();
        w.force_transition(module, waypoint);
        let events = run(&mut w, 3);
        // What the scripts printed on arrival, in order.
        let printed: Vec<String> = w.scripts().expect("scripts").log[before..]
            .iter()
            .map(|(_, t)| t.clone())
            .collect();
        (w, events, printed)
    };
    for (module, waypoint) in [(MOD_B, WP_B_IN), (MOD_A, "WP_A_TRIG")] {
        let (plain, _, _) = arrive(module, waypoint, false);
        let (led, events, printed) = arrive(module, waypoint, true);
        let leader = by_tag(&led, B.0);
        assert_eq!(led.control().leader(), Some(leader));
        assert_eq!(at(&led, leader), at(&plain, player()), "{module}");
        assert_eq!(at(&led, player()), at(&plain, by_tag(&plain, B.0)));
        assert_eq!(
            at(&led, by_tag(&led, C.0)),
            at(&plain, by_tag(&plain, C.0)),
            "the others are where they were"
        );
        let arrival = changes(&events).iter().find_map(|e| match e {
            CoreEvent::ModuleChanged { arrival, .. } => Some(*arrival),
            _ => None,
        });
        assert_eq!(arrival, Some(at(&led, leader)));
        if module == MOD_A {
            let entered: Vec<_> = events
                .iter()
                .filter_map(|e| match e {
                    CoreEvent::TriggerEntered { entity, .. } => Some(*entity),
                    _ => None,
                })
                .collect();
            assert!(entered.contains(&leader), "{entered:?}");
            assert!(!entered.contains(&by_tag(&led, C.0)), "{entered:?}");
            // The main character's place is outside the polygon; it enters
            // with the leader all the same (amendment 32).
            assert_eq!(entries(&led), 2);
            assert!(entered.contains(&player()), "{entered:?}");
            // Both at placement, before the area's OnEnter (ADR-0012
            // amendment 40).
            assert_eq!(
                printed
                    .iter()
                    .filter(|t| *t == "pa enter" || *t == "pa area")
                    .collect::<Vec<_>>(),
                ["pa enter", "pa enter", "pa area"]
            );
        }
    }
}

/// `<name> pc` is printed where `GetIsPC(<whom>)` holds.
fn print_if_pc(name: &str, whom: &'static str) -> scripts_common::St {
    let pc = call("GetIsPC", vec![nullary(whom)]);
    scripts_common::St::If(
        pc,
        vec![scripts_common::print(&format!("{name} pc"))],
        vec![scripts_common::print(&format!("{name} other"))],
    )
}

fn printed(w: &cotoroid_core::World, text: &str) -> usize {
    let log = &w.scripts().expect("scripts").log;
    log.iter().filter(|(_, t)| t == text).count()
}

/// Walks the leader to a point of the ground and steps `ticks`.
fn lead_to(w: &mut cotoroid_core::World, x: i64, y: i64, ticks: u64) -> Vec<CoreEvent> {
    let entity = w.control().leader().expect("a leader");
    let target = cotoroid_protocol::Position::new(x, y, 0);
    let (mut events, _) = w.step(&[cmd(90, CoreCommand::MoveIntent { entity, target })]);
    events.extend(run(w, ticks));
    events
}

/// Who entered (true) and left (false) a trigger, in order.
fn crossings(events: &[CoreEvent]) -> Vec<(cotoroid_protocol::EntityId, bool)> {
    let one = |e: &CoreEvent| match e {
        CoreEvent::TriggerEntered { entity, .. } => Some((*entity, true)),
        CoreEvent::TriggerExited { entity, .. } => Some((*entity, false)),
        _ => None,
    };
    events.iter().filter_map(one).collect()
}

/// The synthetic module with `B` leading beside the main character, and a
/// script on the trigger (x 4.5..5.5, y 1..2).
fn led_past_a_trigger(edit: impl FnOnce(&mut scripts_common::TestModule)) -> cotoroid_core::World {
    let mut m = module();
    m.script("pa_enter", vec![print_if_pc("enter", "GetEnteringObject")]);
    m.script("pa_exit", vec![print_if_pc("exit", "GetExitingObject")]);
    m.hook("syn_t.utt", "ScriptOnEnter", "pa_enter");
    m.hook("syn_t.utt", "ScriptOnExit", "pa_exit");
    edit(&mut m);
    let mut w = load(&m);
    let b = join(&mut w, 2, B.0);
    w.party_set_leader(b, LeaderCause::Command).expect("leads");
    w
}

#[test]
fn the_main_character_enters_a_trigger_with_the_companion_that_leads() {
    let mut w = led_past_a_trigger(|_| {});
    let b = by_tag(&w, B.0);
    // B stops inside, on the near side; the main character stays behind it,
    // outside, and has entered all the same: once each, B first.
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert!(at(&w, player()).x_mm < 4_500 || at(&w, player()).y_mm > 2_000);
    assert_eq!(crossings(&events), [(b, true), (player(), true)]);
    assert_eq!(
        (printed(&w, "enter pc"), printed(&w, "enter other")),
        (1, 1)
    );
    // Walking on, the main character comes past or through the trigger: it
    // does not enter a second time, and both leave.
    let events = lead_to(&mut w, 5_500, 3_500, 900);
    let mut left = crossings(&events);
    left.sort_unstable();
    assert_eq!(left, [(player(), false), (b, false)]);
    assert_eq!((printed(&w, "exit pc"), printed(&w, "exit other")), (1, 1));
    // The next visit counts again.
    let events = lead_to(&mut w, 4_900, 1_900, 900);
    let entered = crossings(&events).into_iter().filter(|c| c.1).count();
    assert_eq!(entered, 2);
}

#[test]
fn the_main_character_does_not_enter_what_it_is_not_with_the_leader_for() {
    // Told to stay behind (solo mode), it is not there.
    let mut w = led_past_a_trigger(|_| {});
    let b = by_tag(&w, B.0);
    w.party_set_solo(true);
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert!(ground(at(&w, b), at(&w, player())) > FOLLOW_START_MM);
    assert_eq!(crossings(&events), [(b, true)]);
    // A trap has only who stands in it.
    let mut w = led_past_a_trigger(|m| {
        m.set(
            "syn_t.utt",
            "TrapFlag",
            cotoroid_formats::gff::Value::Byte(1),
        );
    });
    let b = by_tag(&w, B.0);
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert_eq!(crossings(&events), [(b, true)]);
}

/// A scene with `C`, who is not in the party, for [`led_past_a_trigger`]: the
/// trigger has it talk to whoever the player controls and walks in.
fn scene_with_c(m: &mut scripts_common::TestModule, dialogue: &cotoroid_formats::dlg::Dlg) {
    use crate::dialogue_common::bytes;
    m.file("syn_talk.dlg", bytes(dialogue));
    let start = d(
        "ActionStartConversation",
        vec![nullary("GetEnteringObject"), s("syn_talk")],
    );
    let pc = call("GetIsPC", vec![nullary("GetEnteringObject")]);
    let scene = d("AssignCommand", vec![obj(C.0), act(vec![start])]);
    m.script(
        "pa_enter",
        vec![
            print_if_pc("enter", "GetEnteringObject"),
            scripts_common::St::If(pc, vec![scene], vec![]),
        ],
    );
}

/// The conversations that started: owner and listener.
fn talks(events: &[CoreEvent]) -> Vec<(ScriptObject, Option<cotoroid_protocol::EntityId>)> {
    let one = |e: &CoreEvent| match e {
        CoreEvent::DialogueStarted {
            owner, listener, ..
        } => Some((*owner, *listener)),
        _ => None,
    };
    events.iter().filter_map(one).collect()
}

#[test]
fn a_scene_started_with_the_leading_companion_is_the_main_characters() {
    use crate::dialogue_common::two_step;
    let mut w = led_past_a_trigger(|m| scene_with_c(m, &two_step()));
    let (b, c) = (by_tag(&w, B.0), by_tag(&w, C.0));
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert_eq!(
        talks(&events),
        [(ScriptObject::Entity(c), Some(player()))],
        "C talks to the main character, once"
    );
    assert_eq!(w.control().leader(), Some(player()));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::LeaderChanged { from: Some(f), to, cause: LeaderCause::Script, .. }
            if *f == b && *to == player()
    )));
    // However long the talk lasts, the main character counts as inside: the
    // way on through the trigger does not start the scene again.
    assert!(!matches!(w.control().context(), PlayContext::World));
    let (mut events, _) = w.step(&[cmd(91, CoreCommand::AbortConversation { actor: player() })]);
    events.extend(lead_to(&mut w, 5_000, 1_500, 120));
    assert!(matches!(
        outcome(&events, 91),
        Some(CommandOutcome::Accepted { .. })
    ));
    assert!(matches!(w.control().context(), PlayContext::World));
    assert_eq!(talks(&events), []);
}

#[test]
fn a_companion_keeps_the_lead_where_no_scene_takes_it() {
    use crate::dialogue_common::{bytes, conversation, embedded, entry, link, reply, two_step};
    // A passing remark.
    let remark = conversation(
        vec![entry(embedded("hm"), vec![link(0)])],
        vec![reply(None, vec![])],
        vec![link(0)],
    );
    let mut w = led_past_a_trigger(|m| scene_with_c(m, &remark));
    let b = by_tag(&w, B.0);
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert_eq!(talks(&events).first().map(|t| t.1), Some(Some(b)));
    assert_eq!(w.control().leader(), Some(b));
    // The main character was told to stay behind.
    let mut w = led_past_a_trigger(|m| scene_with_c(m, &two_step()));
    w.party_set_solo(true);
    let events = lead_to(&mut w, 4_600, 1_900, 900);
    assert_eq!(talks(&events).first().map(|t| t.1), Some(Some(b)));
    assert_eq!(w.control().leader(), Some(b));
    // A script that no one's entry runs, such as a terminal's.
    let mut w = led_past_a_trigger(|m| {
        m.file("syn_talk.dlg", bytes(&two_step()));
        let leader = call("GetPartyMemberByIndex", vec![E::I(0)]);
        let start = d("ActionStartConversation", vec![leader, s("syn_talk")]);
        m.script("pa_beat", vec![start]);
        m.hook("syn_c.utc", "ScriptHeartbeat", "pa_beat");
    });
    let events = run(&mut w, 400);
    assert_eq!(talks(&events).first().map(|t| t.1), Some(Some(b)));
    assert_eq!(w.control().leader(), Some(b));
}

#[test]
fn an_areas_scripts_take_the_arriving_main_character_for_the_player() {
    use crate::k2_common::K2Module;
    for lead in [false, true] {
        let mut b = module_b();
        // Both games' tests of the entering creature, and the same question
        // about the main character from a script that is no arrival's.
        let leads = call("GetIsPartyLeader", vec![nullary("GetEnteringObject")]);
        b.k2_script(
            "pa_area",
            vec![
                print_if_pc("area", "GetEnteringObject"),
                record(1, leads),
                record(2, call("GetIsPC", vec![nullary("GetFirstPC")])),
            ],
        );
        b.k2_script(
            "pa_client",
            vec![print_if_pc("module", "GetEnteringObject")],
        );
        b.k2_script("pa_beat", vec![print_if_pc("beat", "GetFirstPC")]);
        b.hook(&scripts_common::are_file(), "OnEnter", "pa_area");
        b.hook(&scripts_common::are_file(), "OnHeartbeat", "pa_beat");
        b.hook("module.ifo", "Mod_OnClientEntr", "pa_client");
        let mut a = module_a_with_party();
        crate::k2_common::K2Module::with_k2_nss(&mut a);
        let mut w = world(&a, &b);
        join(&mut w, 2, B.0);
        if lead {
            let b = by_tag(&w, B.0);
            w.party_set_leader(b, LeaderCause::Command).expect("leads");
        }
        for visit in 1..=2 {
            w.force_transition(MOD_B, WP_B_IN);
            run(&mut w, 400);
            assert_eq!(printed(&w, "area pc"), visit, "lead {lead}");
            assert_eq!(printed(&w, "module pc"), visit, "lead {lead}");
            assert_eq!((pa(&w, 1), pa(&w, 2)), (Some(1), Some(1)), "lead {lead}");
            let beat = if lead { "beat other" } else { "beat pc" };
            assert!(printed(&w, beat) > 0, "lead {lead}");
        }
        assert_eq!(printed(&w, "area other") + printed(&w, "module other"), 0);
    }
}

#[test]
fn a_members_scripts_come_along_and_its_heartbeat_still_runs() {
    let mut w = party_world();
    w.force_transition(MOD_B, WP_B_IN);
    let events = run(&mut w, 1);
    assert_eq!(changes(&events).len(), 1);
    // Module B has no `pa_beat` of its own; the carried members run theirs
    // (a creature heartbeat 180..=251 ticks after arrival: observed in the original game).
    let beats = |w: &cotoroid_core::World| {
        w.scripts()
            .expect("scripts")
            .log
            .iter()
            .filter(|(_, t)| t == "pa beat")
            .count()
    };
    assert_eq!(beats(&w), 0);
    run(&mut w, 260);
    assert_eq!(beats(&w), 2, "one beat for each of the two members");
    assert!(w.party().stats().programs_carried >= 1);
    assert_eq!(w.party().stats().hooks_dropped, 0);
}

#[test]
fn the_same_module_again_gathers_the_party_around_the_player() {
    let mut w = party_world();
    // D is not a member; the two members are moved to the player.
    let b = by_tag(&w, B.0);
    let c = by_tag(&w, C.0);
    w.force_transition(MOD_A, "WP_A_TRIG");
    run(&mut w, 1);
    let p = at(&w, player());
    for m in [b, c] {
        assert!(ground(at(&w, m), p) <= FOLLOW_START_MM);
    }
    assert_eq!(w.control().party().len(), 3);
}

/// How many times `pa_enter` has run, read from what it printed.
fn entries(world: &cotoroid_core::World) -> usize {
    world
        .scripts()
        .expect("scripts")
        .log
        .iter()
        .filter(|(_, t)| t == "pa enter")
        .count()
}

/// The party of three arrives (the same module again) inside a trigger wide
/// enough to hold the whole formation, in `game`: what the trigger's and
/// the area's `OnEnter` printed on arrival, in order, who entered the
/// trigger, the two members, and how many trigger runs there were in all
/// after two more seconds.
fn arrive_in_a_wide_trigger(
    game: cotoroid_resources::GameId,
) -> (
    Vec<String>,
    Vec<cotoroid_protocol::EntityId>,
    [cotoroid_protocol::EntityId; 2],
    usize,
) {
    let mut a = module_a_with_party();
    a.script("pa_enter", vec![scripts_common::print("pa enter")]);
    a.hook("syn_t.utt", "ScriptOnEnter", "pa_enter");
    a.script("pa_area", vec![scripts_common::print("pa area")]);
    a.hook(&scripts_common::are_file(), "OnEnter", "pa_area");
    let corner = |x: f32, y: f32| {
        let mut p = cotoroid_formats::gff::Struct::new(0);
        p.push("PointX", cotoroid_formats::gff::Value::Float(x));
        p.push("PointY", cotoroid_formats::gff::Value::Float(y));
        p.push("PointZ", cotoroid_formats::gff::Value::Float(0.0));
        p
    };
    transition_common::set_git_field(
        &mut a,
        "TriggerList",
        0,
        "Geometry",
        cotoroid_formats::gff::Value::List(vec![
            corner(-6.0, -6.0),
            corner(6.0, -6.0),
            corner(6.0, 6.0),
            corner(-6.0, 6.0),
        ]),
    );
    let b = module_b();
    let mut w = world(&a, &b);
    w.set_game_for_test(game);
    join(&mut w, 2, B.0);
    join(&mut w, 3, C.0);
    run(&mut w, 2);
    let earlier = entries(&w);
    let before = w.scripts().expect("scripts").log.len();
    w.force_transition(MOD_A, "WP_A_TRIG");
    let events = run(&mut w, 3);
    let order: Vec<String> = w.scripts().expect("scripts").log[before..]
        .iter()
        .map(|(_, t)| t.clone())
        .filter(|t| t == "pa enter" || t == "pa area")
        .collect();
    let entered: Vec<cotoroid_protocol::EntityId> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::TriggerEntered { entity, .. } => Some(*entity),
            _ => None,
        })
        .collect();
    let members = [by_tag(&w, B.0), by_tag(&w, C.0)];
    run(&mut w, 120);
    (order, entered, members, entries(&w) - earlier)
}

#[test]
fn members_placed_in_a_trigger_at_an_arrival_enter_it_after_the_leader_and_the_area() {
    // KotOR I: each member placed inside a trigger by an arrival enters it,
    // as the entering object of its own run: the leader at placement,
    // before the area's OnEnter, the followers on the first update after it
    // (ADR-0012 amendment 40, replacing amendment 13).
    let (order, entered, [mb, mc], runs) = arrive_in_a_wide_trigger(cotoroid_resources::GameId::K1);
    assert_eq!(order, ["pa enter", "pa area", "pa enter", "pa enter"]);
    assert_eq!(entered.first(), Some(&player()), "{entered:?}");
    assert!(
        entered.contains(&mb) && entered.contains(&mc),
        "{entered:?}"
    );
    // Standing inside does not enter it again.
    assert_eq!(runs, 3);
}

#[test]
fn kotor_ii_followers_placed_in_a_trigger_at_an_arrival_do_not_enter_it() {
    // KotOR II keeps amendment 13 for followers, pending research: they
    // count as inside and enter only by walking in. The leader still enters
    // before the area's OnEnter (ADR-0012 amendment 40).
    let (order, entered, [mb, mc], runs) = arrive_in_a_wide_trigger(cotoroid_resources::GameId::K2);
    assert_eq!(order, ["pa enter", "pa area"]);
    assert_eq!(entered, [player()]);
    assert!(!entered.contains(&mb) && !entered.contains(&mc));
    assert_eq!(runs, 1);
}

#[test]
fn a_transition_refused_leaves_the_members_where_they_are() {
    let mut w = party_world();
    let b = by_tag(&w, B.0);
    let before = at(&w, b);
    w.force_transition("syn_nowhere", "");
    let events = run(&mut w, 1);
    assert!(changes(&events).is_empty());
    assert_eq!(w.control().party().len(), 3);
    assert!(w.contains(b));
    assert_eq!(at(&w, b), before);
    let _ = source;
}

#[test]
fn members_carry_their_script_locals() {
    let mut m = module_a_with_party();
    m.script(
        "pa_loc",
        vec![
            d("SetLocalNumber", vec![obj(B.0), E::I(1), E::I(5)]),
            d("AddPartyMember", vec![E::I(2), obj(B.0)]),
        ],
    )
    .on_module_load("pa_loc");
    let b = module_b();
    let mut w = world(&m, &b);
    run(&mut w, 2);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let nb = by_tag(&w, B.0);
    let locals = &w.scripts().expect("scripts").objects[&nb].locals;
    assert_eq!(locals.numbers.get(&1), Some(&5));
}

#[test]
fn a_member_held_by_a_scene_arrives_commandable_adr27_a19() {
    // A scene's `SetCommandable(FALSE)` whose queued `SetCommandable(TRUE)`
    // is lost with the queue at the transition must not strand the member.
    let mut m = module_a_with_party();
    m.script(
        "pa_hold",
        vec![
            d("SetCommandable", vec![E::I(0), obj(B.0)]),
            d("AddPartyMember", vec![E::I(2), obj(B.0)]),
        ],
    )
    .on_module_load("pa_hold");
    let b = module_b();
    let mut w = world(&m, &b);
    run(&mut w, 2);
    let ob = by_tag(&w, B.0);
    assert!(!w.scripts().expect("scripts").objects[&ob].commandable);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let nb = by_tag(&w, B.0);
    assert!(w.scripts().expect("scripts").objects[&nb].commandable);
    let held = |w: &cotoroid_core::World| {
        w.party()
            .stats()
            .follow_held
            .get("not_commandable")
            .copied()
            .unwrap_or(0)
    };
    let before = held(&w);
    run(&mut w, 30);
    assert_eq!(held(&w), before, "the member follows again");
}

// ---- conversations ---------------------------------------------------------------------

#[test]
fn a_conversation_refuses_a_leader_switch_and_holds_the_followers() {
    use cotoroid_protocol::{PlayContext, QueueMode};

    let mut m = interact_common::module();
    interact_common::move_object(&mut m, "Creature List", 0, 1.0, 0.5);
    add_creature(&mut m, D.0, D.1);
    catalogue(&mut m);
    let mut w = interact_common::load(&m);
    let d_ = by_tag(&w, D.0);
    w.party_add_member(2, d_).expect("joins");
    let talker = interact_common::creature();
    let (events, _) = w.step(&[cmd(
        1,
        CoreCommand::Interact {
            actor: player(),
            target: talker,
            queue: QueueMode::Replace,
        },
    )]);
    assert!(matches!(
        outcome(&events, 1),
        Some(CommandOutcome::Accepted { .. })
    ));
    let mut context = PlayContext::World;
    for _ in 0..600 {
        let (_, snap) = w.step(&[]);
        context = snap.control.context;
        if context != PlayContext::World {
            break;
        }
    }
    assert!(
        matches!(context, PlayContext::Conversation { .. }),
        "{context:?}"
    );
    let (events, _) = w.step(&[cmd(2, set_leader(d_))]);
    assert_eq!(
        outcome(&events, 2),
        Some(CommandOutcome::Rejected(RejectReason::WrongContext))
    );
    // The follower stands still while the conversation lasts.
    let held_before = w
        .party()
        .stats()
        .follow_held
        .get("conversation")
        .copied()
        .unwrap_or(0);
    run(&mut w, 5);
    let held_after = w
        .party()
        .stats()
        .follow_held
        .get("conversation")
        .copied()
        .unwrap_or(0);
    assert!(held_after > held_before);
}

#[test]
fn the_level_up_policy_levels_the_player_then_the_members_in_party_order() {
    let mut w = load(&module());
    let c = join(&mut w, 5, C.0);
    let b = join(&mut w, 2, B.0);
    let subjects = w.level_up_subjects();
    assert_eq!(subjects.first(), Some(&player()));
    assert_eq!(subjects.len(), 3);
    assert!(subjects.contains(&b) && subjects.contains(&c));
    assert_eq!(subjects[1..].to_vec(), w.control().party()[1..].to_vec());
}

/// A plain item in `owner`'s pack (handles are what the tests below read).
fn plain_item(
    w: &mut cotoroid_core::World,
    owner: cotoroid_protocol::EntityId,
    tag: &str,
) -> cotoroid_protocol::ItemId {
    use cotoroid_core::items::{Item, ItemLocation};
    w.add_item(Item {
        template: None,
        tag: tag.to_owned(),
        base_item: 0,
        stack_size: 1,
        charges: 0,
        plot: false,
        identified: true,
        stolen: false,
        droppable: true,
        non_equippable: false,
        properties: 0,
        props: Vec::new(),
        model_variation: 1,
        texture_variation: 0,
        value: 0,
        text: None,
        upgrades: Vec::new(),
        arrived: 0,
        location: ItemLocation::Inventory(owner),
    })
    .expect("a holder")
}

#[test]
fn a_members_items_keep_their_handles_through_a_change_and_a_return() {
    let mut w = party_world();
    let member = by_tag(&w, B.0);
    let first = plain_item(&mut w, member, "id_one");
    let second = plain_item(&mut w, member, "id_two");
    let mark = w.item_high_water();
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    let there = by_tag(&w, B.0);
    assert_ne!(there, member, "the member has a new entity handle");
    // Its pack items join the party pack on arrival (ADR-0058), with
    // their handles, in order.
    assert!(w.items().inventory(there).is_empty());
    let pack = w.items().inventory(player());
    assert_eq!(
        &pack[pack.len() - 2..],
        &[first, second],
        "the items keep theirs, in order"
    );
    // Nothing the module entered numbered collides with them.
    let own: Vec<_> = w
        .items()
        .iter()
        .map(|(id, _)| id)
        .filter(|id| *id != first && *id != second)
        .collect();
    assert!(own.iter().all(|id| id.0 >= mark), "{own:?} vs {mark}");
    assert_eq!(w.item_stats().id_collisions, 0);
    // And back: still the same handles, one copy of each.
    w.force_transition(MOD_A, "");
    run(&mut w, 1);
    let back = by_tag(&w, B.0);
    assert!(w.items().inventory(back).is_empty());
    let pack = w.items().inventory(player());
    assert_eq!(&pack[pack.len() - 2..], &[first, second]);
    assert_eq!(
        w.items().iter().filter(|(id, _)| *id == first).count(),
        1,
        "one copy"
    );
    assert_eq!(w.item_stats().id_collisions, 0);
}

/// Module B's waypoint moved to `(x, y)` metres facing `(dx, dy)`.
fn waypoint_at(m: &mut scripts_common::TestModule, x: f32, y: f32, dx: f32, dy: f32) {
    use cotoroid_formats::gff::{Gff, Value};
    let name = format!("{}.git", cotoroid_core::synthetic::SYNTHETIC_AREA);
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    let list = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == "WaypointList")
        .expect("waypoints");
    let Value::List(items) = &mut list.value else {
        panic!("not a list");
    };
    let w = items.last_mut().expect("the added waypoint");
    for (label, v) in [
        ("XPosition", x),
        ("YPosition", y),
        ("XOrientation", dx),
        ("YOrientation", dy),
    ] {
        w.fields
            .iter_mut()
            .find(|f| f.label == label)
            .expect("field")
            .value = Value::Float(v);
    }
    m.file(&name, g.to_bytes().expect("git"));
}

/// Module B with its door wall at x = 6 m, a waypoint 1 m west of it facing
/// west (so "behind" the player is east, through the wall; the members
/// arrive there) and the files that make the door block. `locked` locks the
/// door.
fn arrival_before_a_wall(locked: bool) -> cotoroid_core::World {
    arrival_before_a_wall_of(locked, None)
}

/// [`arrival_before_a_wall`] with the companions' Intelligence set to `int`.
fn arrival_before_a_wall_of(locked: bool, int: Option<u8>) -> cotoroid_core::World {
    let mut a = module_a_with_party();
    if let Some(int) = int {
        a.set("syn_c.utc", "Int", cotoroid_formats::gff::Value::Byte(int));
    }
    let mut b = module_b();
    waypoint_at(&mut b, 5.0, 2.0, -1.0, 0.0);
    b.file("surfacemat.2da", perception_common::surfacemat());
    b.file(
        "syn_md0.dwk",
        perception_common::door_dwk(cotoroid_core::synthetic::WALL_MATERIAL),
    );
    if locked {
        b.set("syn_d.utd", "Locked", cotoroid_formats::gff::Value::Byte(1));
    }
    let mut w = world(&a, &b);
    join(&mut w, 2, B.0);
    join(&mut w, 3, C.0);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    w
}

#[test]
fn nobody_arrives_beyond_the_open_exit_they_stand_before_adr23() {
    // The waypoint is 1 m west of an exit door that stands open, facing west:
    // the formation points behind it are beyond the doorway. A companion who
    // leads and arrived there would leave again with the first step.
    let a = module_a_with_party();
    let mut b = module_b();
    waypoint_at(&mut b, 5.0, 2.0, -1.0, 0.0);
    transition_common::link(&mut b, "Door List", 0, MOD_A, WP_B_IN, 1);
    transition_common::set_git_field(
        &mut b,
        "Door List",
        0,
        "OpenState",
        cotoroid_formats::gff::Value::Byte(1),
    );
    let mut w = world(&a, &b);
    join(&mut w, 2, B.0);
    join(&mut w, 3, C.0);
    w.force_transition(MOD_B, WP_B_IN);
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    for tag in [B.0, C.0] {
        let spot = at(&w, by_tag(&w, tag));
        assert!(spot.x_mm < 6_000, "{tag} arrived beyond the exit: {spot:?}");
    }
}

#[test]
fn a_follower_behind_a_door_it_cannot_open_rejoins_at_a_spot_it_can_reach() {
    // A member east of the locked door wall, the leader west of it (the
    // garage elevator of Taris is a transition door in the same place).
    // Arrival no longer puts it there (ADR-0015 amendment 17), so the test
    // does. A follower whose walk gave up against the door (`rejoin_leader`
    // is what the movement phase calls then) stands at a formation spot on
    // the leader's side.
    let mut w = arrival_before_a_wall(true);
    let anchor = at(&w, player());
    let b = by_tag(&w, B.0);
    let behind = cotoroid_protocol::Position {
        x_mm: 7_500,
        ..anchor
    };
    assert!(w.test_set_position(b, behind));
    assert!(at(&w, b).x_mm > 6_000, "the member is behind the wall");
    w.rejoin_leader(b);
    assert_eq!(w.blocking_stats().party_rejoins, 1);
    let spot = at(&w, b);
    assert!(ground(anchor, spot) > 0);
    assert_eq!(
        w.step_blocked_by(b, anchor, spot)
            .filter(|(_, kind)| *kind != cotoroid_core::BlockerKind::Creature),
        None,
        "stands at {spot:?}, behind a locked door from {anchor:?}"
    );
    // The leader never rejoins itself.
    w.rejoin_leader(player());
    assert_eq!(w.blocking_stats().party_rejoins, 1);
}

#[test]
fn arriving_members_stand_on_the_leaders_side_of_a_door_they_cannot_open_adr15() {
    // The waypoint is 1 m west of the locked door wall, facing west: the
    // formation points behind the leader are east of the wall. Arrival
    // takes only spots a follower can reach from the anchor, as a rejoin
    // does (Taris: the garage elevator shaft, Gadon's office).
    let w = arrival_before_a_wall(true);
    let anchor = at(&w, player());
    for tag in [B.0, C.0] {
        let m = by_tag(&w, tag);
        let spot = at(&w, m);
        assert!(
            spot.x_mm < 6_000,
            "{tag} arrived behind the wall at {spot:?}"
        );
        assert_eq!(
            w.step_blocked_by(m, anchor, spot)
                .filter(|(_, kind)| *kind != cotoroid_core::BlockerKind::Creature),
            None,
            "{tag} at {spot:?} is behind a door from {anchor:?}"
        );
    }
    assert_eq!(w.blocking_stats().party_rejoins, 0);
}

#[test]
fn arriving_members_may_stand_beyond_a_plain_closed_door_adr15() {
    // A plain unlocked door is no obstacle: a follower opens it.
    let w = arrival_before_a_wall(false);
    assert!(
        [B.0, C.0]
            .iter()
            .any(|t| at(&w, by_tag(&w, t)).x_mm > 6_000),
        "the formation spots beyond a plain door are kept"
    );
}

#[test]
fn a_follower_behind_a_plain_closed_door_opens_it_and_does_not_rejoin() {
    let mut w = arrival_before_a_wall(false);
    w.step(&[cmd(
        900,
        control_common::move_intent(player(), 1_000, 2_000),
    )]);
    run(&mut w, 1_500);
    assert_eq!(w.blocking_stats().party_rejoins, 0);
}

/// (ADR-0015 amendment 36) A follower opens a plain closed door it walks into
/// only with Intelligence 7 or more; below that the door stays shut for it and
/// it reaches the leader another way.
#[test]
fn a_follower_of_low_intelligence_does_not_open_a_door_it_walks_into() {
    let walk = |int: u8| {
        let mut w = arrival_before_a_wall_of(false, Some(int));
        let anchor = at(&w, player());
        let b = by_tag(&w, B.0);
        // The member stands east of the door wall, the leader west of it.
        let behind = cotoroid_protocol::Position {
            x_mm: 7_500,
            ..anchor
        };
        assert!(w.test_set_position(b, behind));
        w.step(&[cmd(
            900,
            control_common::move_intent(player(), 1_000, 2_000),
        )]);
        run(&mut w, 1_500);
        (w, b)
    };
    let (w, b) = walk(7);
    assert!(w.blocking_stats().auto_opens > 0, "7 opens the door");
    assert!(at(&w, b).x_mm < 6_000, "and follows through it");
    let (w, b) = walk(6);
    assert_eq!(w.blocking_stats().auto_opens, 0, "6 does not");
    // It is held by the door as by a locked one and finds the leader by
    // the way round the door wall or by rejoining.
    assert!(at(&w, b).x_mm < 6_000, "it reaches the leader's side");
}

#[test]
fn a_member_taken_away_who_fell_comes_back_and_gets_up() {
    let mut m = module();
    m.set(
        "syn_c.utc",
        "MaxHitPoints",
        cotoroid_formats::gff::Value::Short(20),
    );
    let mut w = load(&m);
    let c = by_tag(&w, C.0);
    w.party_add_member(1, c).expect("joins");
    w.party_remove_member(1).expect("taken away");
    assert!(w.set_test_hit_points(c, 0));
    assert!(w.is_dead(c));
    w.party_add_member(1, c).expect("comes back");
    assert!(w.control().in_party(c));
    for _ in 0..2_000 {
        w.step(&[]);
    }
    assert!(!w.is_dead(c), "it gets up when nothing is fighting");
}

#[test]
fn removing_a_member_strips_the_ordinary_effects_it_holds() {
    let mut w = load(&module());
    let b = join(&mut w, 2, B.0);
    w.test_apply_effect(
        b,
        cotoroid_core::EffectKind::AssuredDeflection { returns: 1 },
        cotoroid_protocol::EffectDuration::Permanent,
        0,
        None,
    );
    assert_eq!(w.effects_of(b).len(), 1);
    assert_eq!(w.party_remove_member(2), Ok(b));
    assert!(w.effects_of(b).is_empty(), "the removal cleared it");
}

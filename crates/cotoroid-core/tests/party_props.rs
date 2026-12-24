// SPDX-License-Identifier: GPL-3.0-or-later

//! Property: random sequences of party operations (joining, removing, leader
//! switches by command and by script, solo mode, deaths, transitions between
//! two modules, moves) never panic, keep the party within its limits with
//! the player in it and a member as leader, keep the table's creature
//! pointers on live entities, and are deterministic (ADR-0027).

use crate::party_common;
use crate::transition_common;

use cotoroid_core::{MAX_PARTY, World, determinism_hash};
use cotoroid_protocol::{CoreCommand, CoreEvent, EntityId, LeaderCause, Position};
use proptest::prelude::*;

use party_common::{B, C, D, add_creature, catalogue, cmd, player, set_leader};
use transition_common::{MOD_A, MOD_B, WP_B_IN, module_a, module_b, world};

#[derive(Debug, Clone)]
enum Op {
    Add { npc: i32, who: usize },
    Remove { npc: i32 },
    CommandLeader { who: usize },
    ScriptLeader { who: usize },
    Solo(bool),
    Kill { who: usize },
    Transit { to_b: bool },
    Move { x: i64, y: i64 },
}

/// The creatures the operations name, by tag.
const WHO: [&str; 5] = [B.0, C.0, D.0, "SYN_CREATURE", "PA_NOBODY"];

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (-1_i32..34, 0..WHO.len()).prop_map(|(npc, who)| Op::Add { npc, who }),
        2 => (-1_i32..34).prop_map(|npc| Op::Remove { npc }),
        3 => (0..WHO.len()).prop_map(|who| Op::CommandLeader { who }),
        2 => (0..WHO.len()).prop_map(|who| Op::ScriptLeader { who }),
        1 => any::<bool>().prop_map(Op::Solo),
        1 => (0..WHO.len()).prop_map(|who| Op::Kill { who }),
        2 => any::<bool>().prop_map(|to_b| Op::Transit { to_b }),
        2 => (-500_i64..12_500, -500_i64..4_500).prop_map(|(x, y)| Op::Move { x, y }),
    ]
}

fn plan() -> impl Strategy<Value = Vec<(u64, Op)>> {
    prop::collection::vec((1_u64..500, op()), 0..24)
}

fn find(w: &World, tag: &str) -> Option<EntityId> {
    w.scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .and_then(|l| l.first().copied())
}

fn invariants(w: &World) {
    let control = w.control();
    let party = control.party();
    let player = w.player().expect("module world");
    assert!(party.contains(&player), "the player is always in the party");
    assert!(party.len() <= MAX_PARTY, "{party:?}");
    let mut sorted = party.to_vec();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), party.len(), "no member twice");
    let leader = control.leader().expect("a leader");
    assert!(party.contains(&leader));
    for m in party {
        assert!(w.contains(*m), "member {m:?} exists");
    }
    for (npc, slot) in w.party().slots() {
        if let Some(e) = slot.entity {
            assert!(w.contains(e), "slot {npc} points at a live entity");
        }
    }
    // A member is the creature of exactly one slot.
    for m in party.iter().filter(|m| **m != player) {
        let slots = w
            .party()
            .slots()
            .filter(|(_, s)| s.entity == Some(*m))
            .count();
        assert_eq!(slots, 1, "member {m:?}");
    }
    let view = w.party_view();
    assert_eq!(view.members, party);
    assert_eq!(view.leader, Some(leader));
}

fn run_plan(plan: &[(u64, Op)]) -> (String, Vec<CoreEvent>) {
    let mut a = module_a();
    for (tag, at) in [B, C, D] {
        add_creature(&mut a, tag, at);
    }
    catalogue(&mut a);
    let b = module_b();
    let mut w: World = world(&a, &b);
    let mut events = Vec::new();
    let mut snapshot = w.snapshot();
    let mut id = 0_u64;
    for tick in 1..=600_u64 {
        let mut commands = Vec::new();
        for (_, op) in plan.iter().filter(|(t, _)| *t == tick) {
            match op {
                Op::Add { npc, who } => {
                    if let Some(e) = find(&w, WHO[*who]) {
                        let _ = w.party_add_member(*npc, e);
                    }
                }
                Op::Remove { npc } => {
                    let _ = w.party_remove_member(*npc);
                }
                Op::CommandLeader { who } => {
                    id += 1;
                    let target = find(&w, WHO[*who]).unwrap_or(player());
                    commands.push(cmd(id, set_leader(target)));
                }
                Op::ScriptLeader { who } => {
                    if let Some(e) = find(&w, WHO[*who]) {
                        let _ = w.party_set_leader(e, LeaderCause::Script);
                    }
                }
                Op::Solo(on) => {
                    w.party_set_solo(*on);
                }
                Op::Kill { who } => {
                    if let Some(e) = find(&w, WHO[*who]) {
                        w.set_test_hit_points(e, 0);
                    }
                }
                Op::Transit { to_b } => {
                    if *to_b {
                        w.force_transition(MOD_B, WP_B_IN);
                    } else {
                        w.force_transition(MOD_A, "");
                    }
                }
                Op::Move { x, y } => {
                    id += 1;
                    commands.push(cmd(
                        id,
                        CoreCommand::MoveIntent {
                            entity: w.control().leader().unwrap_or(player()),
                            target: Position::new(*x, *y, 0),
                        },
                    ));
                }
            }
        }
        let (e, s) = w.step(&commands);
        events.extend(e);
        snapshot = s;
        invariants(&w);
    }
    (determinism_hash(&events, &snapshot).expect("hash"), events)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(40))]

    #[test]
    fn random_party_operations_keep_the_invariants_and_are_deterministic(plan in plan()) {
        let (h1, e1) = run_plan(&plan);
        let (h2, e2) = run_plan(&plan);
        prop_assert_eq!(h1, h2);
        prop_assert_eq!(e1, e2);
    }
}

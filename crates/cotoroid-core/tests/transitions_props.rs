// SPDX-License-Identifier: GPL-3.0-or-later

//! Property: random transition requests (to either module, to missing
//! modules, with good and bad waypoints) mixed with moves and door
//! interactions never panic, keep the player as entity 0 of whichever module
//! is loaded, never keep the loaded module in the kept map, and are
//! deterministic (ADR-0023).

use crate::interact_common;
use crate::transition_common;

use cotoroid_core::{World, determinism_hash};
use cotoroid_protocol::{CoreCommand, CoreEvent, Position, QueueMode};
use proptest::prelude::*;

use interact_common::{cmd, door, interact};
use transition_common::*;

#[derive(Debug, Clone)]
enum Input {
    Request { module: usize, waypoint: usize },
    Move { x: i64, y: i64 },
    Door,
}

const MODULES: [&str; 5] = [MOD_A, MOD_B, "syn_nope", "", "Syn_B"];
const WAYPOINTS: [&str; 6] = ["", "SYN_WP", WP_B_IN, WP_A_IN_TRIGGER, "NO_SUCH", "syn_wp"];

fn input() -> impl Strategy<Value = Input> {
    prop_oneof![
        4 => (0..MODULES.len(), 0..WAYPOINTS.len())
            .prop_map(|(module, waypoint)| Input::Request { module, waypoint }),
        2 => (-500_i64..12_500, -500_i64..4_500).prop_map(|(x, y)| Input::Move { x, y }),
        1 => Just(Input::Door),
    ]
}

fn plan() -> impl Strategy<Value = Vec<(u64, Input)>> {
    prop::collection::vec((1_u64..300, input()), 0..12)
}

fn run_plan(plan: &[(u64, Input)]) -> (String, Vec<CoreEvent>) {
    let mut a = module_a();
    let mut b = module_b();
    link(&mut a, "Door List", 0, MOD_B, WP_B_IN, 2);
    link(&mut a, "TriggerList", 0, MOD_B, "", 2);
    link(&mut b, "Door List", 0, MOD_A, "SYN_WP", 2);
    link(&mut b, "TriggerList", 0, MOD_A, WP_A_IN_TRIGGER, 2);
    let mut w: World = world(&a, &b);
    let mut events = Vec::new();
    let mut snapshot = w.snapshot();
    let mut id = 0_u64;
    for tick in 1..=400_u64 {
        let mut commands = Vec::new();
        for (_, input) in plan.iter().filter(|(t, _)| *t == tick) {
            match input {
                Input::Request { module, waypoint } => {
                    w.force_transition(MODULES[*module], WAYPOINTS[*waypoint]);
                }
                Input::Move { x, y } => {
                    id += 1;
                    commands.push(cmd(
                        id,
                        CoreCommand::MoveIntent {
                            entity: player(),
                            target: Position::new(*x, *y, 0),
                        },
                    ));
                }
                Input::Door => {
                    id += 1;
                    commands.push(cmd(id, interact(door(), QueueMode::Replace)));
                }
            }
        }
        let (e, s) = w.step(&commands);
        events.extend(e);
        snapshot = s;
        let name = w.module_name().expect("a module is loaded").to_owned();
        assert!(name == MOD_A || name == MOD_B, "{name}");
        assert!(!w.kept_modules().contains(&name.as_str()));
        assert!(w.contains(player()));
        assert!(snapshot.entities.iter().any(|x| x.id == player()));
        assert_eq!(w.control().leader(), Some(player()));
    }
    (determinism_hash(&events, &snapshot).expect("hash"), events)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn random_transitions_never_panic_and_are_deterministic(plan in plan()) {
        let (hash, events) = run_plan(&plan);
        let (again, events_again) = run_plan(&plan);
        prop_assert_eq!(&hash, &again);
        prop_assert_eq!(&events, &events_again);
        // Every change names the module it came from and the one it went to.
        for e in &events {
            if let CoreEvent::ModuleChanged { from, module, .. } = e {
                prop_assert!(from == MOD_A || from == MOD_B);
                prop_assert!(module == MOD_A || module == MOD_B);
            }
        }
    }
}

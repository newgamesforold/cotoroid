// SPDX-License-Identifier: GPL-3.0-or-later

//! The growth rule of ADR-0013 decision 8 for `Steer`: two input adapters (the
//! original-style keyboard and a stick) driving the same intent produce the
//! same commands, the same results and the same final hash, and the recorded
//! command log replays to that hash.
//!
//! Synthetic module only; no Godot process.

// Frontend test code: the camera yaw is a presentation float (ADR-0006).
#![allow(clippy::disallowed_methods)]

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_godot::input::{ClassicKeyboard, SteerFilter, SteerRequest, StickAdapter};
use cotoroid_godot::stepper::{Stepper, StepperConfig, replay_command_log};
use cotoroid_protocol::{Command, CommandId, CommandOutcome, CoreCommand, Gait, Tick};

const DT: f64 = 1.0 / 60.0;
const TICKS_PER_STEP: u64 = 40;

/// One moment of the intent: the keys held, the stick vector `[right,
/// forward]` that says the same thing, and the camera yaw.
struct Intent {
    keys: &'static str,
    stick: [f64; 2],
    yaw: f64,
}

/// The same intent in both vocabularies. The stick values are exact scalings
/// of the key axes (powers of two), so both adapters hand the same direction
/// to the same integer mapping; a magnitude below the stick adapter's walk
/// threshold stands for "B held".
const INTENT: [Intent; 8] = [
    // W: run forward.
    Intent {
        keys: "W",
        stick: [0.0, 1.0],
        yaw: 0.4,
    },
    // W and B: walk, same heading.
    Intent {
        keys: "WB",
        stick: [0.0, 0.5],
        yaw: 0.4,
    },
    // W and C: run on the forward-right diagonal.
    Intent {
        keys: "WC",
        stick: [1.0, 1.0],
        yaw: 0.4,
    },
    // C with another camera yaw: run to the camera's right.
    Intent {
        keys: "C",
        stick: [1.0, 0.0],
        yaw: 1.2,
    },
    // S, Z and B: walk to the back-left.
    Intent {
        keys: "SZB",
        stick: [-0.25, -0.25],
        yaw: 1.2,
    },
    // Nothing held.
    Intent {
        keys: "",
        stick: [0.0, 0.0],
        yaw: 1.2,
    },
    // W again with a negative yaw.
    Intent {
        keys: "W",
        stick: [0.0, 1.0],
        yaw: -0.7,
    },
    // Nothing held.
    Intent {
        keys: "",
        stick: [0.0, 0.0],
        yaw: -0.7,
    },
];

fn world() -> World {
    let manager = synthetic::manager().expect("synthetic content");
    load_module(&manager, SYNTHETIC_MODULE, 0)
        .expect("synthetic module")
        .world
}

fn stepper() -> Stepper {
    Stepper::with_world(
        world(),
        StepperConfig {
            record: true,
            ..StepperConfig::new(0)
        },
    )
}

/// Runs the intent through `request` (an adapter) and a `SteerFilter`, one
/// poll per tick, and returns the stepper.
fn drive(mut request: impl FnMut(&Intent) -> Option<SteerRequest>) -> Stepper {
    let mut s = stepper();
    let player = s.player_index().expect("the module has a player");
    let mut filter = SteerFilter::new();
    for intent in &INTENT {
        for _ in 0..TICKS_PER_STEP {
            if let Some(req) = filter.update(request(intent)) {
                s.steer(player, req.heading, req.gait).expect("steer");
            }
            s.advance(DT);
        }
    }
    s
}

fn keyboard_run() -> Stepper {
    keyboard_run_with_yaw_offset(0.0)
}

fn keyboard_run_with_yaw_offset(offset: f64) -> Stepper {
    let mut keys = ClassicKeyboard::new();
    let mut held = "";
    drive(|intent| {
        if intent.keys != held {
            keys.release_all();
            for ch in intent.keys.chars() {
                assert!(keys.key_event(&ch.to_string(), true), "{ch}");
            }
            held = intent.keys;
        }
        keys.request(intent.yaw + offset)
    })
}

fn stick_run() -> Stepper {
    let stick = StickAdapter::default();
    drive(|intent| stick.request(intent.stick, intent.yaw))
}

fn commands(s: &Stepper) -> Vec<(Tick, Vec<Command>)> {
    s.command_log().to_vec()
}

#[test]
fn two_input_adapters_produce_the_same_steers_and_the_same_hash() {
    let keyboard = keyboard_run();
    let stick = stick_run();

    let log = commands(&keyboard);
    // One steer per change: run, walk, run (new heading), run (new heading),
    // walk, stop, run, stop.
    let gaits: Vec<Gait> = log
        .iter()
        .flat_map(|(_, c)| c.iter())
        .map(|c| match c.body {
            CoreCommand::Steer { gait, .. } => gait,
            _ => panic!("only steers expected: {c:?}"),
        })
        .collect();
    assert_eq!(
        gaits,
        [
            Gait::Run,
            Gait::Walk,
            Gait::Run,
            Gait::Run,
            Gait::Walk,
            Gait::Stop,
            Gait::Run,
            Gait::Stop
        ]
    );
    // The same commands (ids, ticks, headings, gaits) from the stick ...
    assert_eq!(commands(&stick), log);
    // ... the same results ...
    for id in 1..=8 {
        let id = CommandId(id);
        assert_eq!(keyboard.result(id), stick.result(id), "{id:?}");
        assert!(
            matches!(
                keyboard.result(id),
                Some((_, CommandOutcome::Accepted { .. }))
            ),
            "{id:?}: {:?}",
            keyboard.result(id)
        );
    }
    // ... and the same final hash.
    let hash = keyboard.determinism_hash().unwrap().expect("recorded");
    assert_eq!(stick.determinism_hash().unwrap().as_deref(), Some(&*hash));
    // The player really moved, and the recorded log replays to the hash.
    let spawn = world().snapshot().entities[0].position;
    assert_ne!(keyboard.snapshot().entities[0].position, spawn);
    let ticks = keyboard.tick().0;
    assert_eq!(ticks, TICKS_PER_STEP * INTENT.len() as u64);
    assert_eq!(
        replay_command_log(world(), &log, ticks).unwrap(),
        hash,
        "the recorded command log replays to the live hash"
    );
}

#[test]
fn the_comparison_can_fail() {
    // The same keys with the camera turned a little further: the commands and
    // so the hash differ, so the equality above is not vacuous.
    let a = keyboard_run();
    let b = keyboard_run_with_yaw_offset(0.3);
    assert_ne!(commands(&a), commands(&b));
    assert_ne!(
        a.determinism_hash().unwrap().unwrap(),
        b.determinism_hash().unwrap().unwrap()
    );
}

/// ADR-0014 decision 1 and ADR-0018: while the control view says
/// `Conversation`, the world input context is suspended. Whatever is held,
/// the controller hands the stepper no movement command (the command log
/// stays empty) and the player does not move.
#[test]
fn a_conversation_context_emits_no_movement_command() {
    use cotoroid_godot::input::{ClassicController, world_input_suspended};
    use cotoroid_protocol::{CameraOwner, PlayContext, ScriptObject};

    let mut s = stepper();
    let player = s.player_index().expect("the module has a player");
    let start = s.snapshot().entities[0].position;
    let mut talk = s.control().clone();
    talk.context = PlayContext::Conversation {
        owner: ScriptObject::Entity(s.entity_id(player).expect("player id")),
        speaker: None,
    };
    talk.camera = CameraOwner::Content;
    assert!(!world_input_suspended(s.control()));
    assert!(world_input_suspended(&talk));

    let mut c = ClassicController::new();
    for key in ["W", "C", "B"] {
        assert!(c.key_event(key, true));
    }
    for _ in 0..(TICKS_PER_STEP * 2) {
        if let Some(req) = c.poll(0.4, &talk) {
            s.steer(player, req.heading, req.gait).expect("steer");
        }
        s.advance(DT);
    }
    assert!(s.command_log().is_empty(), "{:?}", s.command_log());
    assert_eq!(s.snapshot().entities[0].position, start);

    // The same held keys steer once the context is the world again.
    let free = s.control().clone();
    let req = c.poll(0.4, &free).expect("steers in the world context");
    s.steer(player, req.heading, req.gait).expect("steer");
    s.advance(DT);
    assert_eq!(s.command_log().len(), 1);
}

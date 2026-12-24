// SPDX-License-Identifier: GPL-3.0-or-later

//! The growth rule of ADR-0013 decision 8 for `Interact` (ADR-0020): an
//! original-style object click on a target and a modern contextual key that
//! picks the nearest available entry of `Affordances` produce the same
//! command, the same result (the same action id) and the same final hash,
//! and the recorded command log replays to that hash. The hover highlight
//! follows the affordance set.
//!
//! Synthetic module with the synthetic `nwscript.nss` (scripts on, so the
//! action queues exist); no Godot process.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};
use cotoroid_core::{World, load_module};
use cotoroid_godot::input::{contextual_interact, hover_highlight, object_click};
use cotoroid_godot::stepper::{Stepper, StepperConfig, replay_command_log};
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId, EntityKind, QueueMode};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");
const DT: f64 = 1.0 / 60.0;
/// The door of the synthetic module (ADR-0010 handle order).
const DOOR: EntityId = EntityId::new(2, 0);

fn world() -> World {
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in synthetic::module_files() {
        p.push(ResourceKey::parse(&name).expect("key"), bytes);
    }
    p.push(
        ResourceKey::parse("nwscript.nss").expect("key"),
        NSS.to_vec(),
    );
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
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

fn run(mut s: Stepper, command: CoreCommand) -> Stepper {
    let id = s.queue(command);
    assert_eq!(id.0, 1);
    for _ in 0..1_500 {
        s.advance(DT);
    }
    s
}

#[test]
fn object_click_and_contextual_key_give_the_same_command_result_and_hash() {
    let click_stepper = stepper();
    let key_stepper = stepper();
    // The original-style adapter: the frontend picked the door.
    let clicked = object_click(click_stepper.control(), DOOR).expect("leader");
    // The modern adapter: the nearest available affordance.
    let list = key_stepper.affordances();
    assert!(!list.is_empty());
    assert!(list.iter().any(|a| a.kind == EntityKind::Door));
    let keyed = contextual_interact(key_stepper.control(), &list).expect("an available entry");
    assert_eq!(clicked, keyed, "the same command");
    assert!(matches!(
        clicked,
        CoreCommand::Interact {
            target: DOOR,
            queue: QueueMode::Replace,
            ..
        }
    ));

    let a = run(click_stepper, clicked);
    let b = run(key_stepper, keyed);
    let id = cotoroid_protocol::CommandId(1);
    assert_eq!(a.result(id), b.result(id));
    assert!(
        matches!(
            a.result(id),
            Some((_, CommandOutcome::Accepted { action: Some(_) }))
        ),
        "{:?}",
        a.result(id)
    );
    let hash = a.determinism_hash().unwrap().expect("recorded");
    assert_eq!(b.determinism_hash().unwrap().as_deref(), Some(&*hash));
    // The door opened in both, and the hover set no longer lists it.
    let log = a.command_log().to_vec();
    assert_eq!(log, b.command_log().to_vec());
    assert!(!hover_highlight(&a.affordances(), DOOR));
    assert_eq!(
        replay_command_log(world(), &log, a.tick().0).unwrap(),
        hash,
        "the recorded command log replays to the live hash"
    );
}

#[test]
fn the_stepper_click_queues_the_adapters_command() {
    let mut s = stepper();
    let index = s.index_of(DOOR).expect("door index");
    assert!(hover_highlight(&s.affordances(), DOOR));
    let player = s.player_index().expect("player");
    // The player is not in its own affordance set.
    assert!(
        !s.affordances()
            .iter()
            .any(|a| Some(a.target) == s.entity_id(player))
    );
    let id = s.interact(index).expect("queued");
    let expected = object_click(s.control(), DOOR).expect("leader");
    assert_eq!(
        s.pending_commands().last().map(|c| (&c.id, &c.body)),
        Some((&id, &expected))
    );
    s.advance(DT);
    assert!(matches!(
        s.result(id),
        Some((_, CommandOutcome::Accepted { action: Some(_) }))
    ));
}

#[test]
fn a_scheduled_interact_matches_the_core_reference() {
    let mut s = stepper();
    let index = s.index_of(DOOR).expect("door index");
    s.schedule_interact(3, index, false).expect("scheduled");
    for _ in 0..600 {
        s.advance(DT);
    }
    let reference = cotoroid_core::run_scheduled(
        world(),
        &[cotoroid_core::ScheduledCommand {
            tick: 3,
            id: cotoroid_protocol::CommandId(1),
            command: CoreCommand::Interact {
                actor: EntityId::new(0, 0),
                target: DOOR,
                queue: QueueMode::Replace,
            },
        }],
        s.tick().0,
    )
    .expect("reference");
    assert!(
        reference
            .events
            .iter()
            .any(|e| matches!(e, CoreEvent::InteractionCompleted { .. }))
    );
    assert_eq!(
        s.determinism_hash().unwrap().as_deref(),
        Some(&*reference.hash)
    );
}

/// The open state the camera collision reads: a closed door says `Some(false)`
/// and `Some(true)` once it has opened; an entity that is not a door or a
/// placeable, and an index the core does not know, say `None`.
#[test]
fn entity_open_follows_the_door_and_is_none_for_other_kinds() {
    let s = stepper();
    let door = s.index_of(DOOR).expect("door index");
    assert_eq!(s.entity_open(door), Some(false), "closed at the start");
    let player = s.player_index().expect("player");
    assert_eq!(s.entity_open(player), None, "a creature has no open state");
    assert_eq!(s.entity_open(9_999), None, "unknown index");

    let opened = run(s, object_click(stepper().control(), DOOR).expect("leader"));
    assert_eq!(opened.entity_open(door), Some(true), "open after Interact");
}

// The list is kept until the world changes: asked again it is the same, and once the door
// has opened it no longer lists the door, as a fresh stepper's query for that state would say.
#[test]
fn the_affordances_kept_between_steps_follow_the_world() {
    let s = stepper();
    let before = s.affordances();
    assert_eq!(s.affordances(), before);
    assert!(hover_highlight(&before, DOOR));
    let click = object_click(s.control(), DOOR).expect("leader");
    let opened = run(s, click);
    assert!(!hover_highlight(&opened.affordances(), DOOR));
}

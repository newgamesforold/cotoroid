// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the protocol v5 tests (command results, control and
//! locks, steering) on the synthetic module. Nothing here comes from game
//! content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::{ObjState, ScriptMode};
use cotoroid_core::{Locomotion, World};
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, Facing, Gait, Position,
    RejectReason, WorldSnapshot,
};

use crate::scripts_common::{St, TestModule, h};

/// Entity `i` of the synthetic module.
pub fn ent(i: u32) -> EntityId {
    EntityId::new(i, 0)
}

/// The player.
pub fn player() -> EntityId {
    ent(h::PLAYER)
}

/// A command with an id.
pub fn cmd(id: u64, body: CoreCommand) -> Command {
    Command::new(CommandId(id), body)
}

/// `MoveIntent` of `entity` to ground point `(x, y)`.
pub fn move_intent(entity: EntityId, x: i64, y: i64) -> CoreCommand {
    CoreCommand::MoveIntent {
        entity,
        target: Position::new(x, y, 0),
    }
}

/// `Steer` of `actor`.
pub fn steer(actor: EntityId, heading: u16, gait: Gait) -> CoreCommand {
    CoreCommand::Steer {
        actor,
        heading: Facing(heading),
        gait,
    }
}

/// Facing that looks along +X (east).
pub const EAST: u16 = 49_152;
/// Facing that looks along +Y (north).
pub const NORTH: u16 = 0;
/// Facing that looks along -X (west).
pub const WEST: u16 = 16_384;
/// Facing that looks along -Y (south).
pub const SOUTH: u16 = 32_768;

/// The synthetic module with `t_load` as `Mod_OnModLoad` (when given).
pub fn module(load: Option<Vec<St>>) -> TestModule {
    let mut m = TestModule::new();
    if let Some(body) = load {
        m.script("t_load", body).on_module_load("t_load");
    }
    m
}

/// Loads `m` in fallback mode.
pub fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Fallback).world
}

/// Every `CommandResult` of `events`, in order.
pub fn results(events: &[CoreEvent]) -> Vec<(CommandId, CommandOutcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::CommandResult { id, outcome, .. } => Some((*id, *outcome)),
            _ => None,
        })
        .collect()
}

/// The single result of a one-command step.
pub fn only_result(events: &[CoreEvent]) -> CommandOutcome {
    let r = results(events);
    assert_eq!(r.len(), 1, "{events:?}");
    r[0].1
}

/// Accepted with no action.
pub const ACCEPTED: CommandOutcome = CommandOutcome::Accepted { action: None };

/// Rejected with `reason`.
pub fn rejected(reason: RejectReason) -> CommandOutcome {
    CommandOutcome::Rejected(reason)
}

/// Steps the world `n` times without commands; returns every event.
pub fn idle(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// Everything a rejected command must leave untouched: the snapshot, every
/// object's script state (module and area included) and every entity's
/// locomotion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateProbe {
    /// The snapshot.
    pub snapshot: WorldSnapshot,
    /// Per-entity script state.
    pub objects: Vec<(EntityId, ObjState)>,
    /// Module and area script state.
    pub module_area: Option<(ObjState, ObjState)>,
    /// Per-entity locomotion.
    pub locomotion: Vec<(EntityId, Locomotion)>,
    /// The action-id counter.
    pub last_action: u64,
    /// The RNG position.
    pub rng: u64,
}

/// Captures a [`StateProbe`].
pub fn probe(world: &World, snapshot: WorldSnapshot) -> StateProbe {
    let locomotion = snapshot
        .entities
        .iter()
        .filter_map(|e| world.locomotion(e.id).map(|l| (e.id, l.clone())))
        .collect();
    StateProbe {
        objects: world
            .scripts()
            .map(|s| s.objects.iter().map(|(k, v)| (*k, v.clone())).collect())
            .unwrap_or_default(),
        module_area: world.scripts().map(|s| (s.module.clone(), s.area.clone())),
        locomotion,
        last_action: world.last_action_id().0,
        rng: world.rng_probe(),
        snapshot,
    }
}

/// Events other than command results.
pub fn consequences(events: &[CoreEvent]) -> Vec<CoreEvent> {
    events
        .iter()
        .filter(|e| !matches!(e, CoreEvent::CommandResult { .. }))
        .cloned()
        .collect()
}

/// The ground position of `id` in `snapshot`.
pub fn pos(snapshot: &WorldSnapshot, id: EntityId) -> Position {
    snapshot
        .entities
        .iter()
        .find(|e| e.id == id)
        .map(|e| e.position)
        .expect("entity in snapshot")
}

/// The facing of `id` in `snapshot`.
pub fn facing(snapshot: &WorldSnapshot, id: EntityId) -> Facing {
    snapshot
        .entities
        .iter()
        .find(|e| e.id == id)
        .map(|e| e.facing)
        .expect("entity in snapshot")
}

/// The number of queued actions of `id`.
pub fn queue_len(world: &World, id: EntityId) -> usize {
    world
        .scripts()
        .and_then(|s| s.objects.get(&id))
        .map_or(0, |o| o.actions.len())
}

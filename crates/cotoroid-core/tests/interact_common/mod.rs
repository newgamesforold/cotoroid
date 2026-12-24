// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the interaction tests (ADR-0020) on the synthetic
//! module: a module whose creature has a conversation, whose first
//! placeable is useable, hook scripts that record what they saw in
//! globals, GIT edits for layouts, and event readers. Nothing here comes
//! from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_core::{Command, CommandId, World};
use cotoroid_formats::gff::{Gff, ResRef, Value};
use cotoroid_protocol::{
    ActionId, CommandOutcome, CoreCommand, CoreEvent, EntityId, InteractionFailure, QueueMode,
};

use crate::dialogue_common::{DLG, bytes, two_step};
use crate::scripts_common::{E, St, TestModule, call, d, h, s};

/// Entity `i`.
pub fn ent(i: u32) -> EntityId {
    EntityId::new(i, 0)
}

/// The player.
pub fn player() -> EntityId {
    ent(h::PLAYER)
}

/// The creature.
pub fn creature() -> EntityId {
    ent(h::CREATURE)
}

/// The door.
pub fn door() -> EntityId {
    ent(h::DOOR)
}

/// The first (useable) placeable.
pub fn plc() -> EntityId {
    ent(h::PLC)
}

/// The second placeable (not useable).
pub fn plc2() -> EntityId {
    ent(h::PLC2)
}

/// `SetGlobalBoolean("syn_flag", GetIsPC(routine()))`: records whether a
/// "last ..." accessor names the player.
pub fn record_pc(routine: &'static str) -> Vec<St> {
    vec![d(
        "SetGlobalBoolean",
        vec![s("syn_flag"), call("GetIsPC", vec![call(routine, vec![])])],
    )]
}

/// `SetGlobalNumber("syn_num", n)`.
pub fn set_num(n: i32) -> Vec<St> {
    vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(n)])]
}

/// The synthetic module for interaction tests: the creature has the
/// two-step conversation, the first placeable is useable, the door opens
/// with `syn_open` (records `GetLastOpenedBy`), fails with `syn_fail` (sets
/// `syn_num` 7), the placeable's `OnUsed` is `syn_used` (records
/// `GetLastUsedBy`).
pub fn module() -> TestModule {
    let mut m = TestModule::new();
    m.file(&format!("{DLG}.dlg"), bytes(&two_step()));
    m.set("syn_c.utc", "Conversation", Value::ResRef(ResRef::new(DLG)));
    m.set("syn_p.utp", "Useable", Value::Byte(1));
    m.script("syn_open", record_pc("GetLastOpenedBy"));
    m.script("syn_fail", set_num(7));
    m.script("syn_used", record_pc("GetLastUsedBy"));
    m.hook("syn_d.utd", "OnOpen", "syn_open");
    m.hook("syn_d.utd", "OnFailToOpen", "syn_fail");
    m.hook("syn_p.utp", "OnUsed", "syn_used");
    m
}

/// Moves GIT object `index` of list `list` (`Creature List`, `Door List`,
/// `Placeable List`, ...) to ground point `(x, y)` metres, `z` unchanged.
pub fn move_object(m: &mut TestModule, list: &str, index: usize, x: f32, y: f32) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let current = m.current(&name).expect("git");
    let mut g = Gff::parse(&current).expect("gff");
    if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == list)
        && let Value::List(items) = &mut f.value
        && let Some(item) = items.get_mut(index)
    {
        for field in &mut item.fields {
            match field.label.as_str() {
                "X" | "XPosition" => field.value = Value::Float(x),
                "Y" | "YPosition" => field.value = Value::Float(y),
                _ => {}
            }
        }
    }
    m.file(&name, g.to_bytes().expect("git bytes"));
}

/// Loads strictly (an unimplemented routine aborts the script).
pub fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

/// `Interact` by the player.
pub fn interact(target: EntityId, queue: QueueMode) -> CoreCommand {
    CoreCommand::Interact {
        actor: player(),
        target,
        queue,
    }
}

/// A command with an id.
pub fn cmd(id: u64, body: CoreCommand) -> Command {
    Command::new(CommandId(id), body)
}

/// The outcome of command `id` in `events`.
pub fn outcome(events: &[CoreEvent], id: u64) -> Option<CommandOutcome> {
    events.iter().find_map(|e| match e {
        CoreEvent::CommandResult { id: i, outcome, .. } if i.0 == id => Some(*outcome),
        _ => None,
    })
}

/// The action id an accepted command queued.
pub fn queued_action(events: &[CoreEvent], id: u64) -> Option<ActionId> {
    match outcome(events, id)? {
        CommandOutcome::Accepted { action } => action,
        _ => None,
    }
}

/// Steps until an interaction outcome event for `action` (at most
/// `limit` ticks); returns every event of those ticks.
pub fn until_outcome(world: &mut World, action: ActionId, limit: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..limit {
        let (events, _) = world.step(&[]);
        let done = events.iter().any(|e| is_outcome_of(e, action));
        out.extend(events);
        if done {
            break;
        }
    }
    out
}

/// Whether `e` is the completion or failure of `action`.
pub fn is_outcome_of(e: &CoreEvent, action: ActionId) -> bool {
    matches!(
        e,
        CoreEvent::InteractionCompleted { action: a, .. }
        | CoreEvent::InteractionFailed { action: a, .. } if *a == action
    )
}

/// The failure reason of `action`, if it failed.
pub fn failure(events: &[CoreEvent], action: ActionId) -> Option<InteractionFailure> {
    events.iter().find_map(|e| match e {
        CoreEvent::InteractionFailed {
            action: a, reason, ..
        } if *a == action => Some(*reason),
        _ => None,
    })
}

/// Steps `n` ticks without commands.
pub fn idle(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// A global boolean.
pub fn flag(world: &World, name: &str) -> Option<bool> {
    world
        .scripts()
        .and_then(|s| s.globals.booleans.get(name).copied())
}

/// A global number.
pub fn num(world: &World, name: &str) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(name).copied())
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the party tests (ADR-0027) on the synthetic module:
//! extra creatures at known places, a global catalogue with number slots
//! `pa_1`..`pa_16` for scripts to record results in, handle lookup by tag,
//! and event readers. Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_core::{Command, CommandId, World};
use cotoroid_formats::gff::{Gff, ResRef, Struct, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CommandOutcome, CoreCommand, CoreEvent, EntityId, Position};

use crate::scripts_common::{E, St, TestModule, call, d, s, tag};

/// The player.
pub fn player() -> EntityId {
    EntityId::new(0, 0)
}

/// Companion tags of [`module`], with their ground positions (metres).
pub const B: (&str, [f32; 3]) = ("PA_B", [1.5, 1.5, 0.0]);
/// A second companion, near the player.
pub const C: (&str, [f32; 3]) = ("PA_C", [2.0, 2.5, 0.0]);
/// A third creature, east of the wall column of room 0 (a walk to the
/// player must go round it).
pub const D: (&str, [f32; 3]) = ("PA_D", [5.5, 1.0, 0.0]);

fn edit_git(m: &mut TestModule, edit: impl FnOnce(&mut Gff)) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    edit(&mut g);
    m.file(&name, g.to_bytes().expect("git bytes"));
}

/// Appends a creature of the synthetic template with `tag` at `at` metres,
/// looking along +Y.
pub fn add_creature(m: &mut TestModule, tag: &str, at: [f32; 3]) {
    edit_git(m, |g| {
        let mut c = Struct::new(0);
        c.push("TemplateResRef", Value::ResRef(ResRef::new("syn_c")));
        c.push("Tag", Value::ExoString(tag.to_owned()));
        c.push("XOrientation", Value::Float(0.0));
        c.push("YOrientation", Value::Float(1.0));
        c.push("XPosition", Value::Float(at[0]));
        c.push("YPosition", Value::Float(at[1]));
        c.push("ZPosition", Value::Float(at[2]));
        let list = g
            .root
            .fields
            .iter_mut()
            .find(|f| f.label == "Creature List")
            .expect("creature list");
        match &mut list.value {
            Value::List(items) => items.push(c),
            other => panic!("not a list: {other:?}"),
        }
    });
}

/// The synthetic module with the three companions of this file and a
/// catalogue of number globals `pa_1`..`pa_16`.
pub fn module() -> TestModule {
    let mut m = TestModule::new();
    for (tag, at) in [B, C, D] {
        add_creature(&mut m, tag, at);
    }
    catalogue(&mut m);
    m
}

/// Replaces the global catalogue with the synthetic names plus `pa_1`..
/// `pa_16` (numbers).
pub fn catalogue(m: &mut TestModule) {
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    for (n, t) in [
        ("syn_num", "Number"),
        ("syn_flag", "Boolean"),
        ("SYN_Text", "String"),
    ] {
        cat.push_row(vec![Some(n.into()), Some(t.into())]);
    }
    for i in 1..=16 {
        cat.push_row(vec![Some(format!("pa_{i}")), Some("Number".into())]);
    }
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
}

/// Loads strictly (an unimplemented routine aborts the script).
pub fn load(m: &TestModule) -> World {
    m.load(ScriptMode::Strict).world
}

/// The entity with `tag` (the first, in handle order).
pub fn by_tag(world: &World, tag: &str) -> EntityId {
    world
        .scripts()
        .and_then(|s| s.tags.get(&tag.to_ascii_lowercase()))
        .and_then(|l| l.first().copied())
        .unwrap_or_else(|| panic!("no entity tagged {tag}"))
}

/// `SetGlobalNumber("pa_<slot>", <expr>)`.
pub fn record(slot: u32, value: E) -> St {
    d("SetGlobalNumber", vec![s(&format!("pa_{slot}")), value])
}

/// A global number.
pub fn pa(world: &World, slot: u32) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(&format!("pa_{slot}")).copied())
}

/// `GetObjectByTag(tag)` as an argument.
pub fn obj(t: &str) -> E {
    tag(t)
}

/// A command with an id.
pub fn cmd(id: u64, body: CoreCommand) -> Command {
    Command::new(CommandId(id), body)
}

/// `SetLeader`.
pub fn set_leader(actor: EntityId) -> CoreCommand {
    CoreCommand::SetLeader { actor }
}

/// Steps `n` ticks, collecting every event.
pub fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// The outcome of command `id`.
pub fn outcome(events: &[CoreEvent], id: u64) -> Option<CommandOutcome> {
    events.iter().find_map(|e| match e {
        CoreEvent::CommandResult { id: i, outcome, .. } if i.0 == id => Some(*outcome),
        _ => None,
    })
}

/// Where an entity stands.
pub fn at(world: &World, e: EntityId) -> Position {
    world.placement(e).expect("entity").0
}

/// Ground distance in millimetres.
pub fn ground(a: Position, b: Position) -> i64 {
    let dx = i128::from(a.x_mm - b.x_mm);
    let dy = i128::from(a.y_mm - b.y_mm);
    i64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(i64::MAX)
}

/// Runs `body` once, at module load, on a freshly loaded `m`, and steps two
/// ticks so the load events have fired.
pub fn load_and_run(m: &mut TestModule, body: Vec<St>) -> World {
    m.script("pa_load", body).on_module_load("pa_load");
    let mut w = load(m);
    run(&mut w, 2);
    w
}

/// A routine call with no arguments.
pub fn nullary(name: &'static str) -> E {
    call(name, vec![])
}

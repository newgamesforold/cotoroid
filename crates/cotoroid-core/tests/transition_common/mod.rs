// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the module-transition tests (ADR-0023): two synthetic
//! modules (`syn_mod`, the synthetic module of the other tests, and `syn_b`,
//! a copy with its own tag, waypoint and hooks), GIT edits for links and
//! waypoints, a module source over both, and event readers. Nothing here
//! comes from game content.

#![allow(dead_code, unreachable_pub)]

use std::sync::Arc;

use cotoroid_core::creature::AbilityScores;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::{SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{FilesModuleSource, LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::{Field, Gff, ResRef, Struct, Value};
use cotoroid_protocol::{
    CoreEvent, EntityId, Facing, Position, ScriptHook, ScriptSource, TransitionRefusal,
    TransitionSource,
};

use crate::scripts_common::TestModule;

/// The second module's name.
pub const MOD_B: &str = "syn_b";
/// The first module's name.
pub const MOD_A: &str = SYNTHETIC_MODULE;

/// A waypoint of module A inside the area of the synthetic trigger
/// `SYN_TRIG` (which spans x 4.5..5.5, y 1..2).
pub const WP_A_IN_TRIGGER: &str = "WP_A_TRIG";
/// A waypoint of module B.
pub const WP_B_IN: &str = "WP_B_IN";

fn edit_git(m: &mut TestModule, edit: impl FnOnce(&mut Gff)) {
    let name = format!("{SYNTHETIC_AREA}.git");
    let mut g = Gff::parse(&m.current(&name).expect("git")).expect("gff");
    edit(&mut g);
    m.file(&name, g.to_bytes().expect("git bytes"));
}

fn list_mut<'a>(g: &'a mut Gff, list: &str) -> &'a mut Vec<Struct> {
    let field = g
        .root
        .fields
        .iter_mut()
        .find(|f| f.label == list)
        .unwrap_or_else(|| panic!("no list {list}"));
    match &mut field.value {
        Value::List(items) => items,
        other => panic!("{list} is not a list: {other:?}"),
    }
}

fn set_field(s: &mut Struct, label: &str, value: Value) {
    if let Some(f) = s.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        s.fields.push(Field {
            label: label.to_owned(),
            value,
        });
    }
}

/// Sets `LinkedToModule`, `LinkedTo` and `LinkedToFlags` on GIT object
/// `index` of `list` (`Door List`, `TriggerList`).
pub fn link(m: &mut TestModule, list: &str, index: usize, module: &str, target: &str, flags: u8) {
    edit_git(m, |g| {
        let item = &mut list_mut(g, list)[index];
        set_field(item, "LinkedToModule", Value::ResRef(ResRef::new(module)));
        set_field(item, "LinkedTo", Value::ExoString(target.to_owned()));
        set_field(item, "LinkedToFlags", Value::Byte(flags));
    });
}

/// Sets field `label` of GIT object `index` of `list` to `value`.
pub fn set_git_field(m: &mut TestModule, list: &str, index: usize, label: &str, value: Value) {
    edit_git(m, |g| {
        set_field(&mut list_mut(g, list)[index], label, value)
    });
}

/// Appends a waypoint with `tag` at `(x, y, z)` metres facing +Y.
pub fn add_waypoint(m: &mut TestModule, tag: &str, at: [f32; 3]) {
    edit_git(m, |g| {
        let mut w = Struct::new(0);
        w.push("TemplateResRef", Value::ResRef(ResRef::new("syn_w")));
        w.push("Tag", Value::ExoString(tag.to_owned()));
        w.push("XOrientation", Value::Float(0.0));
        w.push("YOrientation", Value::Float(1.0));
        w.push("XPosition", Value::Float(at[0]));
        w.push("YPosition", Value::Float(at[1]));
        w.push("ZPosition", Value::Float(at[2]));
        list_mut(g, "WaypointList").push(w);
    });
}

/// Module A: the synthetic module plus a waypoint inside its trigger.
pub fn module_a() -> TestModule {
    let mut m = TestModule::new();
    add_waypoint(&mut m, WP_A_IN_TRIGGER, [5.0, 1.5, 0.0]);
    m
}

/// Module B: the synthetic module with another module tag and a waypoint of
/// its own; its player entry point is the same as A's.
pub fn module_b() -> TestModule {
    let mut m = TestModule::new();
    m.set(
        "module.ifo",
        "Mod_Tag",
        Value::ExoString("SYN_MOD_B".into()),
    );
    add_waypoint(&mut m, WP_B_IN, [8.0, 1.0, 0.5]);
    m
}

/// A source holding `a` as [`MOD_A`] and `b` as [`MOD_B`].
pub fn source(a: &TestModule, b: &TestModule, mode: ScriptMode) -> Arc<FilesModuleSource> {
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode,
            ..ScriptConfig::default()
        },
    };
    let mut s = FilesModuleSource::new(Vec::new(), options);
    s.add(MOD_A, a.files());
    s.add(MOD_B, b.files());
    Arc::new(s)
}

/// Module A loaded strictly with a source over both modules attached.
pub fn world(a: &TestModule, b: &TestModule) -> World {
    let mut w = a.load(ScriptMode::Strict).world;
    w.attach_module_source(source(a, b, ScriptMode::Strict));
    w
}

/// The player of [`world_with_player`]: male, with the appearance row of
/// the `syn_mc` model and distinctive abilities, so a carried sheet shows.
pub fn custom_player() -> PlayerSpec {
    PlayerSpec {
        gender: Some(0),
        appearance: Some(0),
        abilities: Some(AbilityScores::from_array([18, 14, 12, 10, 8, 6])),
        ..PlayerSpec::default()
    }
}

/// [`world`] with [`custom_player`].
pub fn world_with_player(a: &TestModule, b: &TestModule) -> World {
    let mut w = load_module_with_player(
        &a.manager(),
        MOD_A,
        0,
        &LoadOptions::default(),
        &custom_player(),
    )
    .expect("loads")
    .world;
    w.attach_module_source(source(a, b, ScriptMode::Fallback));
    w
}

/// Steps `n` ticks, collecting every event.
pub fn run(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// The `ModuleChanged` events of `events`.
pub fn changes(events: &[CoreEvent]) -> Vec<&CoreEvent> {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        .collect()
}

/// `(from, module, source, reentered, waypoint)` of a `ModuleChanged`.
pub fn change(e: &CoreEvent) -> (String, String, TransitionSource, bool, String) {
    match e {
        CoreEvent::ModuleChanged {
            from,
            module,
            source,
            reentered,
            waypoint,
            ..
        } => (
            from.clone(),
            module.clone(),
            *source,
            *reentered,
            waypoint.clone(),
        ),
        other => panic!("not a ModuleChanged: {other:?}"),
    }
}

/// The reasons of the `ModuleTransitionRefused` events of `events`.
pub fn refusals(events: &[CoreEvent]) -> Vec<TransitionRefusal> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ModuleTransitionRefused { reason, .. } => Some(*reason),
            _ => None,
        })
        .collect()
}

/// The scripts run by `hook`, in order, with their ticks.
pub fn hook_runs(events: &[CoreEvent], hook: ScriptHook) -> Vec<(u64, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan {
                tick,
                script,
                source: ScriptSource::Hook(h),
                ..
            } if *h == hook => Some((tick.0, script.clone())),
            _ => None,
        })
        .collect()
}

/// How many times `script` ran (any source).
pub fn runs_of(events: &[CoreEvent], script: &str) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ScriptRan { script: s, .. } if s == script))
        .count()
}

/// The player.
pub fn player() -> EntityId {
    EntityId::new(0, 0)
}

/// Where the player stands.
pub fn player_at(world: &World) -> (Position, Facing) {
    world.placement(player()).expect("player")
}

/// A global number.
pub fn num(world: &World, name: &str) -> Option<i8> {
    world
        .scripts()
        .and_then(|s| s.globals.numbers.get(name).copied())
}

/// A global boolean.
pub fn flag(world: &World, name: &str) -> Option<bool> {
    world
        .scripts()
        .and_then(|s| s.globals.booleans.get(name).copied())
}

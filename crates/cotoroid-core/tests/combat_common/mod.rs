// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the combat tests (ADR-0022) on the synthetic module:
//! the synthetic rules tables of `cotoroid-rules` as module files, a
//! hostile creature with hit points next to the player, a synthetic model
//! with an attack animation whose `hit` event is known, and event readers.
//! Nothing here comes from game content.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::{LoadOptions, PlayerSpec, World, load_module_with_player};
use cotoroid_formats::gff::Value;
use cotoroid_formats::mdl::synthetic::{SynAnimation, SyntheticModel};
use cotoroid_protocol::{
    ActionId, AttackEndReason, Command, CommandId, CommandOutcome, CoreCommand, CoreEvent,
    EntityId, QueueMode,
};

use crate::interact_common::move_object;
use crate::scripts_common::{TestModule, h};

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

/// Length of the synthetic attack animation (seconds): 90 ticks.
pub const SWING_S: f32 = 1.5;
/// Time of its `hit` event (seconds): 48 ticks.
pub const HIT_S: f32 = 0.8;
/// The hit event in ticks.
pub const HIT_TICKS: u64 = 48;

/// The synthetic tables of `cotoroid-rules` (all but `appearance`, which
/// the synthetic module's models use) as module files.
pub fn add_rules_tables(m: &mut TestModule) {
    let mut source = cotoroid_rules::testing::synthetic_source();
    for name in [
        "classes",
        "exptable",
        "xptable",
        "feat",
        "skills",
        "baseitems",
        "racialtypes",
        "creaturesize",
        "featgain",
        "classpowergain",
        "acbonus",
        "spells",
        "t_atk_a",
        "t_atk_b",
        "t_st_a",
        "t_st_b",
        "t_st_c",
    ] {
        let table = source.remove(name).expect("synthetic table");
        m.file(&format!("{name}.2da"), table.to_binary().expect("2da"));
    }
}

/// A model `syn_mc` with an attack animation `g8a1` (90 ticks, `hit` at
/// 48 ticks) and a die animation (120 ticks).
pub fn combat_model() -> Vec<u8> {
    let mut m = SyntheticModel::new("syn_mc");
    for (name, length, events) in [
        ("g8a1", SWING_S, vec![(HIT_S, "Hit".to_owned())]),
        ("g8d1", 1.0, Vec::new()),
        ("g8g1", 1.0, Vec::new()),
        ("die", 2.0, Vec::new()),
    ] {
        m.animations.push(SynAnimation {
            name: name.to_owned(),
            length,
            transition: 0.0,
            root: "syn_mc".to_owned(),
            events,
            nodes: vec![("syn_mc".to_owned(), None, Vec::new())],
        });
    }
    m.build().0
}

/// The combat module: the synthetic rules tables, the creature hostile
/// (`FactionID` 1, `STANDARD_FACTION_HOSTILE_1` of the synthetic
/// declarations), hostile through the synthetic `repute.2da` (ADR-0024), with 20 hit points and default abilities, standing 1.5 m
/// east of the player's entry, and the combat model.
pub fn module() -> TestModule {
    let mut m = TestModule::new();
    add_rules_tables(&mut m);
    m.file("repute.2da", repute());
    m.set("syn_c.utc", "FactionID", Value::Word(1));
    m.set("syn_c.utc", "MaxHitPoints", Value::Short(20));
    m.set("syn_c.utc", "CurrentHitPoints", Value::Short(20));
    m.set("syn_c.utc", "HitPoints", Value::Short(20));
    m.file("syn_mc.mdl", combat_model());
    move_object(&mut m, "Creature List", 0, 2.0, 0.5);
    m
}

/// Loads `m` strictly with seed `seed` and a player with appearance row 0
/// (model `syn_mc`), so both fighters have the combat model.
pub fn load(m: &TestModule, seed: u64) -> World {
    let spec = PlayerSpec {
        appearance: Some(0),
        ..PlayerSpec::default()
    };
    load_module_with_player(
        &m.manager(),
        SYNTHETIC_MODULE,
        seed,
        &LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
        &spec,
    )
    .expect("loads")
    .world
}

/// A command with an id.
pub fn cmd(id: u64, body: CoreCommand) -> Command {
    Command::new(CommandId(id), body)
}

/// `Attack` of the player.
pub fn attack(target: EntityId, queue: QueueMode) -> CoreCommand {
    CoreCommand::Attack {
        actor: player(),
        target,
        queue,
    }
}

/// The outcome of command `id`.
pub fn outcome(events: &[CoreEvent], id: u64) -> Option<CommandOutcome> {
    events.iter().find_map(|e| match e {
        CoreEvent::CommandResult { id: i, outcome, .. } if i.0 == id => Some(*outcome),
        _ => None,
    })
}

/// The action an accepted command queued.
pub fn queued(events: &[CoreEvent], id: u64) -> Option<ActionId> {
    match outcome(events, id)? {
        CommandOutcome::Accepted { action } => action,
        _ => None,
    }
}

/// Steps `n` ticks without commands; every event.
pub fn idle(world: &mut World, n: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..n {
        out.extend(world.step(&[]).0);
    }
    out
}

/// Steps until `action` ends (at most `limit` ticks); every event.
pub fn until_end(world: &mut World, action: ActionId, limit: u64) -> Vec<CoreEvent> {
    let mut out = Vec::new();
    for _ in 0..limit {
        let (events, _) = world.step(&[]);
        let done = events
            .iter()
            .any(|e| matches!(e, CoreEvent::AttackEnded { action: a, .. } if *a == action));
        out.extend(events);
        if done {
            break;
        }
    }
    out
}

/// The end reason of `action`.
pub fn ended(events: &[CoreEvent], action: ActionId) -> Option<(u64, AttackEndReason, u32)> {
    events.iter().find_map(|e| match e {
        CoreEvent::AttackEnded {
            tick,
            action: a,
            reason,
            rounds,
            ..
        } if *a == action => Some((tick.0, *reason, *rounds)),
        _ => None,
    })
}

/// Every `AttackResolved` as `(tick, roll, bonus, defence, hit, critical,
/// damage total, hit tick, round end)`.
pub type Resolved = (u64, u32, i32, i32, bool, bool, Option<i32>, u64, u64);

/// The resolved attacks in `events`.
pub fn resolved(events: &[CoreEvent]) -> Vec<Resolved> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::AttackResolved {
                tick,
                roll,
                bonus,
                defence,
                hit,
                critical,
                damage,
                hit_tick,
                round_end,
                ..
            } => Some((
                tick.0,
                *roll,
                *bonus,
                *defence,
                *hit,
                *critical,
                damage.as_ref().map(|d| d.total),
                hit_tick.0,
                round_end.0,
            )),
            _ => None,
        })
        .collect()
}

/// Every `Damaged` as `(tick, target, amount, applied, hit points)`.
pub fn damaged(events: &[CoreEvent]) -> Vec<(u64, EntityId, i32, i32, i32)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::Damaged {
                tick,
                target,
                amount,
                applied,
                hit_points,
                ..
            } => Some((tick.0, *target, *amount, *applied, *hit_points)),
            _ => None,
        })
        .collect()
}

/// The current hit points of `id`.
pub fn hp(world: &World, id: EntityId) -> i32 {
    world.sheet(id).expect("sheet").hit_points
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

/// `repute.2da` for the combat module (ADR-0024): faction 0 is the player,
/// faction 1 is hostile to the player and the player to it, faction 2 is
/// friendly both ways. The data columns start at faction 1; the player's
/// column is mirrored from its row.
pub fn repute() -> Vec<u8> {
    let mut t = cotoroid_formats::twoda::TwoDa::new(
        ["label", "hostile", "friendly"]
            .iter()
            .map(|c| (*c).to_owned())
            .collect(),
    );
    for row in [
        ["Player", "0", "100"],
        ["Hostile", "100", "0"],
        ["Friendly", "0", "100"],
    ] {
        t.push_row(row.iter().map(|c| Some((*c).to_owned())).collect());
    }
    t.to_binary().expect("2da")
}

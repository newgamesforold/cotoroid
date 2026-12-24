// SPDX-License-Identifier: GPL-3.0-or-later

//! The minigame stand-in pinned (ADR-0049 decision 13, piece 0): the
//! version-neutral determinism hash of a synthetic race and a synthetic turret
//! run, ending in a win and in a loss, recorded on protocol v35. Every later
//! piece of the real minigames runs these unchanged: the stand-in and `Off`
//! must not move. Also the probe of decision 8: whether a kept minigame module
//! restored from a save arms its session again. Nothing here comes from game
//! content.

use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::minigame::MinigameStandIn;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, version_neutral_hash};
use cotoroid_formats::gff::{Field, ResRef, Struct, Value};
use cotoroid_protocol::CoreEvent;
use cotoroid_save::native::NativeSave;

use scripts_common::{E, St, TestModule, act, are_file, call, d, s};
use transition_common::*;

/// The protocol the digests below were recorded on. They are version-neutral,
/// so they survived every bump from v36; v52 removed a snapshot field that was
/// always serialised (ADR-0029 amendment 24) and recorded them again. This is
/// only a note of where they came from.
const RECORDED_ON_PROTOCOL: u32 = 52;

fn field(label: &str, value: Value) -> Field {
    Field {
        label: label.to_owned(),
        value,
    }
}

fn scripts(pairs: &[(&str, &str)]) -> Value {
    let mut sc = Struct::new(0);
    for (label, name) in pairs {
        sc.fields
            .push(field(label, Value::ResRef(ResRef::new(name))));
    }
    Value::Struct(Box::new(sc))
}

fn follower(hp: u32, trigger: Option<bool>, pairs: &[(&str, &str)]) -> Struct {
    let mut f = Struct::new(0);
    f.fields
        .push(field("Track", Value::ResRef(ResRef::new("trk"))));
    f.fields.push(field("Hit_Points", Value::Dword(hp)));
    f.fields.push(field("Max_HPs", Value::Dword(hp)));
    f.fields.push(field("Sphere_Radius", Value::Float(3.0)));
    f.fields.push(field("Num_Loops", Value::Int(1)));
    if let Some(t) = trigger {
        f.fields.push(field("Trigger", Value::Byte(u8::from(t))));
    }
    f.fields.push(field("Scripts", scripts(pairs)));
    f
}

fn minigame(kind: u32, player: Struct, enemies: Vec<Struct>) -> Value {
    let mut m = Struct::new(0);
    m.fields.push(field("Type", Value::Dword(kind)));
    m.fields.push(field("MovementPerSec", Value::Float(100.0)));
    m.fields.push(field("LateralAccel", Value::Float(300.0)));
    m.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    m.fields.push(field("Enemies", Value::List(enemies)));
    m.fields.push(field("Obstacles", Value::List(Vec::new())));
    Value::Struct(Box::new(m))
}

fn end_in_half_a_second() -> St {
    d(
        "DelayCommand",
        vec![
            E::F(0.5),
            act(vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])]),
        ],
    )
}

fn two(a: &TestModule, b: &TestModule) -> World {
    let mut w = a.load(ScriptMode::Fallback).world;
    w.attach_module_source(source(a, b, ScriptMode::Fallback));
    w
}

/// A race: the content writes a global, reads the virtual clock, then ends.
fn race() -> TestModule {
    let mut m = module_a();
    m.script(
        "mg_create",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(5)])],
    );
    m.script(
        "mg_beat",
        vec![St::If(
            E::EqI(
                Box::new(call("GetGlobalNumber", vec![s("syn_num")])),
                Box::new(E::I(5)),
            ),
            vec![d(
                "SetGlobalNumber",
                vec![s("syn_num"), call("GetTimeMillisecond", vec![])],
            )],
            vec![end_in_half_a_second()],
        )],
    );
    let player = follower(
        999,
        None,
        &[("OnCreate", "mg_create"), ("OnHeartbeat", "mg_beat")],
    );
    m.set(&are_file(), "MiniGame", minigame(1, player, Vec::new()));
    m
}

/// A turret game: targets die through their `OnDeath` scripts; the last one
/// ends the session; the player's craft answers damage.
fn turret() -> TestModule {
    let mut m = module_a();
    m.script(
        "mg_die0",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    m.script(
        "mg_die1",
        vec![d("SWMG_OnDeath", vec![]), end_in_half_a_second()],
    );
    m.script(
        "mg_pickup",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(99)])],
    );
    m.script(
        "mg_hit",
        vec![d("SetGlobalNumber", vec![s("syn_flag"), E::I(1)])],
    );
    let player = follower(30, None, &[("OnDamage", "mg_hit")]);
    let enemies = vec![
        follower(10, Some(false), &[("OnDeath", "mg_die0")]),
        follower(1, Some(true), &[("OnDeath", "mg_pickup")]),
        follower(10, Some(false), &[("OnDeath", "mg_die1")]),
    ];
    m.set(&are_file(), "MiniGame", minigame(2, player, enemies));
    m
}

const TICKS: u64 = 200;

/// Version-neutral digests of 200 ticks of each synthetic module, recorded on
/// protocol v35 (piece 0), again on v52. The race has no way for the player's craft to take
/// damage, so the stand-in's loss ends it as its win does and the two agree.
const RACE_WIN: &str = "f8a996cf42626095752bd0e9c2336d48372db268f8459038651408b4928b0a00";
const RACE_LOSE: &str = "f8a996cf42626095752bd0e9c2336d48372db268f8459038651408b4928b0a00";
const TURRET_WIN: &str = "3557064fa65ec6f262bb0c23963b7d016b0913c24356f294969117dfbc4ebd16";
const TURRET_LOSE: &str = "2799d2237d3fcde95c18e01110fa3664cfff551613eed3532f4b914a7d3616d9";

/// Runs `a` with the option and returns the neutral hash of every event of the
/// run plus the final snapshot.
fn neutral_digest(a: &TestModule, option: MinigameStandIn) -> String {
    let b = module_b();
    let mut w = two(a, &b);
    w.set_minigame_stand_in(option);
    let mut events = Vec::new();
    let mut snapshot = None;
    for _ in 0..TICKS {
        let (e, snap) = w.step(&[]);
        events.extend(e);
        snapshot = Some(snap);
    }
    let snapshot = snapshot.expect("a tick ran");
    // The digests are version-neutral: recorded on v35, they must hold on
    // every later protocol (ADR-0049 decision 13).
    assert!(
        snapshot.protocol_version >= RECORDED_ON_PROTOCOL,
        "recorded on protocol v{RECORDED_ON_PROTOCOL}"
    );
    version_neutral_hash(&events, &snapshot).expect("hashes")
}

#[test]
fn stand_in_win_lose_race_turret_digests_are_pinned() {
    assert_eq!(neutral_digest(&race(), MinigameStandIn::Win), RACE_WIN);
    assert_eq!(neutral_digest(&race(), MinigameStandIn::Lose), RACE_LOSE);
    assert_eq!(neutral_digest(&turret(), MinigameStandIn::Win), TURRET_WIN);
    assert_eq!(
        neutral_digest(&turret(), MinigameStandIn::Lose),
        TURRET_LOSE
    );
}

// ---- the probe of ADR-0049 decision 8 ---------------------------------------

fn changed_modules(events: &[CoreEvent]) -> Vec<String> {
    changes(events).into_iter().map(|e| change(e).1).collect()
}

/// Leaves the minigame module for `b` (so it is kept), saves, restores, and
/// enters it again with the stand-in on. The world that was never saved is the
/// control: it runs the session, and the content's continuation moves the
/// module on to `b`.
///
/// Result on v35 (piece 0): the gap is real. The restored kept module has no
/// declaration, so entering it runs no session. Fixed in P3 (ADR-0049
/// decision 8), not here, because the fix moves a resumed run.
#[test]
fn a_kept_minigame_module_restored_from_a_save_arms_again() {
    let a = race();
    let b = module_b();

    // The control: never saved.
    let mut control = two(&a, &b);
    control.force_transition(MOD_B, WP_B_IN);
    let _ = run(&mut control, 2);
    assert_eq!(control.kept_modules(), vec![MOD_A]);
    control.set_minigame_stand_in(MinigameStandIn::Win);
    control.force_transition(MOD_A, "");
    let control_events = run(&mut control, 200);
    assert_eq!(
        control.minigame_stats().sessions.get("ended"),
        Some(&1),
        "the control runs the session: {control_events:?}"
    );

    // The same, through a save in module B with module A kept.
    let mut w = two(&a, &b);
    w.force_transition(MOD_B, WP_B_IN);
    let _ = run(&mut w, 2);
    assert_eq!(w.kept_modules(), vec![MOD_A]);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(&w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    // A synthetic manager is one layer: module A's files hold every program
    // of the save (module B has none of its own).
    let mut manager = a.manager();
    let mut restored = restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: Some(source(&a, &b, ScriptMode::Fallback)),
        },
    )
    .expect("restores")
    .world;
    assert_eq!(restored.kept_modules(), vec![MOD_A]);
    let declared = |w: &World| {
        w.kept_module(MOD_A)
            .is_some_and(|k| k.minigame_decl().is_some())
    };
    assert!(
        declared(&w),
        "the kept module declares its minigame before the save"
    );
    assert!(
        declared(&restored),
        "the kept module restored from the save lost its minigame declaration"
    );
    restored.set_minigame_stand_in(MinigameStandIn::Win);
    restored.force_transition(MOD_A, "");
    let events = run(&mut restored, 200);

    assert_eq!(
        restored.minigame_stats().sessions.get("ended"),
        control.minigame_stats().sessions.get("ended"),
        "the restored kept module did not arm its session: modules entered {:?}, \
         control entered {:?}",
        changed_modules(&events),
        changed_modules(&control_events),
    );
    assert_eq!(changed_modules(&events), changed_modules(&control_events));
}

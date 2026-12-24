// SPDX-License-Identifier: GPL-3.0-or-later

//! The minigame stand-in (ADR-0041, `specs/minigame.md`) on synthetic
//! modules: an area file with a `MiniGame` struct is read, and with the host
//! option on, the content's own scripts end it through a continuation that
//! starts a module. Nothing here comes from game content.

use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::minigame::{
    MAX_SESSION_MS, MinigameStandIn, STEP_MS, decode_follower, encode_follower, parse as parse_decl,
};
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::{Field, ResRef, Struct, Value};
use cotoroid_protocol::CoreEvent;

use scripts_common::{E, St, TestModule, act, are_file, call, d, s};
use transition_common::*;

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

/// The `MiniGame` struct: the player's craft and the enemies.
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

/// Ends the session: `DelayCommand(0.5, StartNewModule(MOD_B, WP_B_IN))`.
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

fn racing_module() -> TestModule {
    let mut m = module_a();
    // OnCreate writes 5; the first heartbeat writes the virtual clock's
    // milliseconds; the second ends the session.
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

fn number(w: &World, name: &str) -> i32 {
    w.scripts()
        .expect("scripts")
        .globals
        .numbers
        .get(name)
        .map_or(0, |v| i32::from(*v))
}

fn module_of(w: &World) -> String {
    w.module_name().unwrap_or_default().to_owned()
}

fn ran(events: &[CoreEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::ScriptRan { script, .. } => Some(script.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_area_s_minigame_struct_is_read() {
    let m = racing_module();
    let w = m.load(ScriptMode::Fallback).world;
    let decl = w.minigame_decl().expect("a minigame");
    assert_eq!(decl.kind, 1);
    assert_eq!(decl.player.hit_points, 999);
    assert_eq!(decl.player.name, "trk");
    assert_eq!(
        decl.player.scripts.get("OnHeartbeat").map(String::as_str),
        Some("mg_beat")
    );
    assert_eq!(decl.script_names(), vec!["mg_beat", "mg_create"]);
    assert!(
        parse_decl(&Struct::new(0)).is_none(),
        "an area without the struct declares none"
    );
}

#[test]
fn the_minigame_scripts_are_loaded_with_the_module() {
    let m = racing_module();
    let w = m.load(ScriptMode::Fallback).world;
    let engine = &w.scripts().expect("scripts").engine;
    assert!(engine.program("mg_beat").is_some());
    assert!(engine.program("mg_create").is_some());
}

#[test]
fn off_leaves_the_minigame_module_as_it_is() {
    let a = racing_module();
    let b = module_b();
    let mut w = two(&a, &b);
    assert_eq!(w.minigame_stand_in(), MinigameStandIn::Off);
    run(&mut w, 200);
    assert_eq!(module_of(&w), MOD_A);
    assert!(w.minigame_stats().sessions.is_empty());
    assert_eq!(number(&w, "syn_num"), 0);
}

#[test]
fn win_runs_the_content_s_scripts_on_a_virtual_clock_and_the_module_changes() {
    let a = racing_module();
    let b = module_b();
    let mut w = two(&a, &b);
    w.set_minigame_stand_in(MinigameStandIn::Win);
    let events = run(&mut w, 200);
    // OnCreate wrote 5, the first heartbeat wrote the clock: one step of
    // 10 ms into the virtual session (the time of day starts at noon, whole
    // seconds).
    assert_eq!(number(&w, "syn_num"), i32::try_from(STEP_MS).unwrap());
    let stats = w.minigame_stats();
    assert_eq!(stats.sessions.get("ended"), Some(&1));
    assert_eq!(stats.steps, 2);
    assert_eq!(stats.virtual_ms, 2 * STEP_MS);
    assert_eq!(stats.scripts_missing, 0);
    // The continuation the content queued changed the module half a second
    // later, by the ordinary path.
    let moved = changes(&events);
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(change(moved[0]).1, MOD_B);
    assert_eq!(module_of(&w), MOD_B);
}

#[test]
fn a_session_that_the_content_never_ends_is_abandoned_and_counted() {
    let mut a = racing_module();
    a.script(
        "mg_beat",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    let b = module_b();
    let mut w = two(&a, &b);
    w.set_minigame_stand_in(MinigameStandIn::Win);
    run(&mut w, 5);
    let stats = w.minigame_stats();
    assert_eq!(stats.sessions.get("abandoned"), Some(&1));
    assert_eq!(stats.virtual_ms, MAX_SESSION_MS);
    assert_eq!(module_of(&w), MOD_A);
}

fn shooting_module() -> TestModule {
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

#[test]
fn win_destroys_the_enemies_that_are_targets_through_their_on_death_scripts() {
    let a = shooting_module();
    let b = module_b();
    let mut w = two(&a, &b);
    w.set_minigame_stand_in(MinigameStandIn::Win);
    let events = run(&mut w, 100);
    let ran = ran(&events);
    assert!(
        ran.iter().any(|n| n == "mg_die0") && ran.iter().any(|n| n == "mg_die1"),
        "{ran:?}"
    );
    assert!(
        !ran.iter().any(|n| n == "mg_pickup"),
        "a pickup is not a target: {ran:?}"
    );
    assert_eq!(number(&w, "syn_num"), 1);
    assert_eq!(module_of(&w), MOD_B);
}

#[test]
fn lose_destroys_the_player_s_craft_through_its_on_damage_script() {
    let a = shooting_module();
    let b = module_b();
    let mut w = two(&a, &b);
    w.set_minigame_stand_in(MinigameStandIn::Lose);
    let events = run(&mut w, 20);
    let ran = ran(&events);
    assert!(ran.iter().any(|n| n == "mg_hit"), "{ran:?}");
    assert!(!ran.iter().any(|n| n == "mg_die0"), "{ran:?}");
}

#[test]
fn a_world_without_a_minigame_is_the_same_with_the_option_on() {
    let a = module_a();
    let b = module_b();
    let mut off = two(&a, &b);
    let mut win = two(&a, &b);
    win.set_minigame_stand_in(MinigameStandIn::Win);
    let (mut e_off, mut e_win) = (Vec::new(), Vec::new());
    for _ in 0..120 {
        e_off.extend(off.step(&[]).0);
        e_win.extend(win.step(&[]).0);
    }
    assert_eq!(e_off, e_win);
}

#[test]
fn the_option_leaves_no_trace_in_the_snapshot() {
    let a = racing_module();
    let b = module_b();
    let mut on = two(&a, &b);
    on.set_minigame_stand_in(MinigameStandIn::Win);
    assert_eq!(on.minigame_stand_in(), MinigameStandIn::Win);
    let mut off = two(&a, &b);
    // Tick 1 runs no session yet (the module-load scripts run first, the
    // session follows in the same tick; compare before it matters: the
    // snapshot type has no field for the option).
    let snapshot_on = format!("{:?}", on.step(&[]).1.control);
    let snapshot_off = format!("{:?}", off.step(&[]).1.control);
    assert_eq!(snapshot_on, snapshot_off);
}

#[test]
fn follower_handles_round_trip_and_are_neither_entities_nor_items() {
    for i in [0usize, 1, 7, 4_000_000] {
        let id = encode_follower(i);
        assert_eq!(decode_follower(id), Some(i));
        assert_eq!(cotoroid_core::script::decode_object(id), None);
        assert_eq!(cotoroid_core::script::decode_item_object(id), None);
    }
    assert_eq!(decode_follower(cotoroid_ncs::vm::ObjectId::INVALID), None);
    assert_eq!(decode_follower(cotoroid_ncs::vm::ObjectId(0)), None);
}

#[test]
fn the_clock_is_implemented_outside_a_session_too() {
    let mut m = module_a();
    m.script(
        "clock",
        vec![d(
            "SetGlobalNumber",
            vec![s("syn_num"), call("GetTimeMillisecond", vec![])],
        )],
    );
    m.on_module_load("clock");
    let mut w = m.load(ScriptMode::Fallback).world;
    run(&mut w, 3);
    assert!(
        !w.scripts()
            .expect("scripts")
            .stats
            .fallback_by_routine
            .contains_key("GetTimeMillisecond"),
        "the clock is implemented"
    );
    assert!(
        w.scripts()
            .expect("scripts")
            .stats
            .implemented_by_routine
            .contains_key("GetTimeMillisecond")
    );
}

// ---- gun banks and the end of a game ---------------------------------------

/// A `Gun_Banks` list: each bank's bullet does `damage` every `rate` seconds.
fn banks(list: &[(u32, f32)]) -> Field {
    let banks = list
        .iter()
        .map(|(damage, rate)| {
            let mut bullet = Struct::new(0);
            bullet.fields.push(field("Damage", Value::Dword(*damage)));
            bullet
                .fields
                .push(field("Rate_Of_Fire", Value::Float(*rate)));
            let mut bank = Struct::new(0);
            bank.fields
                .push(field("Bullet", Value::Struct(Box::new(bullet))));
            bank
        })
        .collect();
    field("Gun_Banks", Value::List(banks))
}

fn armed(mut f: Struct, list: &[(u32, f32)]) -> Struct {
    f.fields.push(banks(list));
    f
}

#[test]
fn the_declaration_reads_gun_banks_tunnel_inertia_and_invulnerability() {
    let mut player = armed(follower(3000, None, &[]), &[(30, 0.3), (30, 0.3)]);
    player
        .fields
        .push(field("Invince_Period", Value::Float(0.3)));
    player.fields.push(field("TunnelXPos", Value::Float(45.0)));
    player.fields.push(field("TunnelXNeg", Value::Float(2.0)));
    let Value::Struct(mut mg) = minigame(2, player, Vec::new()) else {
        unreachable!()
    };
    mg.fields.push(field("UseInertia", Value::Byte(1)));
    let mut are = Struct::new(0);
    are.fields.push(field("MiniGame", Value::Struct(mg)));
    let decl = parse_decl(&are).expect("a minigame");
    assert!(decl.use_inertia);
    assert_eq!(decl.player.gun_banks.len(), 2);
    assert_eq!(decl.player.gun_banks[0].damage, 30);
    assert!((decl.player.gun_banks[0].rate_of_fire - 0.3).abs() < 1e-6);
    assert!((decl.player.invince_period - 0.3).abs() < 1e-6);
    assert_eq!(decl.player.tunnel_pos, [45.0, 0.0, 0.0]);
    assert_eq!(decl.player.tunnel_neg, [2.0, 0.0, 0.0]);
}

#[test]
fn win_shoots_each_target_down_with_the_player_s_gun_banks() {
    // Two banks of 30 every 0.3 s against two targets of 100:
    // four hits each, a volley at 10, 310, 610 and 910 ms.
    let mut m = module_a();
    m.script(
        "mg_die0",
        vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
    );
    m.script("mg_die1", vec![end_in_half_a_second()]);
    let player = armed(follower(3000, None, &[]), &[(30, 0.3), (30, 0.3)]);
    let enemies = vec![
        follower(100, Some(false), &[("OnDeath", "mg_die0")]),
        follower(100, Some(false), &[("OnDeath", "mg_die1")]),
    ];
    m.set(&are_file(), "MiniGame", minigame(2, player, enemies));
    let b = module_b();
    let mut w = two(&m, &b);
    w.set_minigame_stand_in(MinigameStandIn::Win);
    run(&mut w, 100);
    assert_eq!(number(&w, "syn_num"), 1);
    let stats = w.minigame_stats();
    assert_eq!(stats.sessions.get("ended"), Some(&1));
    assert_eq!(stats.virtual_ms, 910);
    assert_eq!(module_of(&w), MOD_B);
}

#[test]
fn on_damage_sees_the_hit_points_from_before_the_hit_and_end_game_ends_it() {
    // The craft's OnDamage notes whether it sees the hit points from before
    // its first hit, applies a hit with SWMG_OnDamage while it has more than
    // 2970, and at 2970 ends the game four seconds later (the shape of
    // the content's script).
    let mut m = module_a();
    m.script(
        "mg_hit",
        vec![
            // Only a read from before the hit sees all 3000.
            St::If(
                E::EqI(
                    Box::new(call("SWMG_GetHitPoints", vec![E::SelfObj])),
                    Box::new(E::I(3000)),
                ),
                vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
                vec![],
            ),
            St::If(
                E::EqI(
                    Box::new(call("SWMG_GetHitPoints", vec![E::SelfObj])),
                    Box::new(E::I(2970)),
                ),
                vec![d(
                    "DelayCommand",
                    vec![E::F(4.0), act(vec![d("EndGame", vec![E::I(0)])])],
                )],
                vec![d("SWMG_OnDamage", vec![])],
            ),
        ],
    );
    let player = follower(3000, None, &[("OnDamage", "mg_hit")]);
    // One enemy bank: 10 every 0.4 s, hits at 10, 410, 810 and 1210 ms.
    let enemies = vec![armed(follower(100, Some(false), &[]), &[(10, 0.4)])];
    m.set(&are_file(), "MiniGame", minigame(2, player, enemies));
    let b = module_b();
    let mut w = two(&m, &b);
    w.set_minigame_stand_in(MinigameStandIn::Lose);
    let events = run(&mut w, 400);
    assert_eq!(number(&w, "syn_num"), 1, "the hit points before the hit");
    let stats = w.minigame_stats();
    assert_eq!(stats.sessions.get("ended"), Some(&1));
    assert_eq!(
        stats.virtual_ms, 1210,
        "three hits applied, the fourth ends it"
    );
    let ended: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, CoreEvent::GameEnded { .. }))
        .collect();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(matches!(
        ended[0],
        CoreEvent::GameEnded {
            show_gui: false,
            ..
        }
    ));
    assert!(w.game_ended().is_some());
    assert_eq!(stats.end_game.get(&0), Some(&1));
    assert_eq!(module_of(&w), MOD_A);
}

/// A race: the first press of fire sets a target speed, a later press sets
/// `syn_flag`; the heartbeat ends the race 50 ms into the session. The
/// player's `slot` holds the script of the press.
fn firing_module(slot: &str) -> TestModule {
    let mut m = module_a();
    m.script(
        "mg_fire",
        vec![St::If(
            E::EqI(
                Box::new(call("GetGlobalNumber", vec![s("syn_num")])),
                Box::new(E::I(0)),
            ),
            vec![
                d("SetGlobalNumber", vec![s("syn_num"), E::I(1)]),
                d("SWMG_SetPlayerMaxSpeed", vec![E::F(70.0)]),
                d("SWMG_SetPlayerAccelerationPerSecond", vec![E::F(20.0)]),
            ],
            vec![d("SetGlobalBoolean", vec![s("syn_flag"), E::I(1)])],
        )],
    );
    m.script(
        "mg_beat",
        vec![St::If(
            E::EqI(
                Box::new(call("GetTimeMillisecond", vec![])),
                Box::new(E::I(50)),
            ),
            vec![end_in_half_a_second()],
            vec![],
        )],
    );
    let player = follower(999, None, &[(slot, "mg_fire"), ("OnHeartbeat", "mg_beat")]);
    m.set(&are_file(), "MiniGame", minigame(1, player, Vec::new()));
    m
}

#[test]
fn win_holds_fire_and_lose_only_starts_the_craft() {
    starts_and_shifts("OnFire");
}

/// A race may shift gear in `OnAccelerate` and leave `OnFire` empty, as
/// KotOR II's do: the stand-in holds the same input as the real session.
#[test]
fn win_holds_the_accelerate_slot_too_adr41_a3() {
    starts_and_shifts("OnAccelerate");
}

fn starts_and_shifts(slot: &str) {
    let a = firing_module(slot);
    let b = module_b();
    for (mode, shifted) in [(MinigameStandIn::Win, true), (MinigameStandIn::Lose, false)] {
        let mut w = two(&a, &b);
        w.set_minigame_stand_in(mode);
        run(&mut w, 100);
        assert_eq!(number(&w, "syn_num"), 1, "{mode:?} starts the craft");
        assert_eq!(flag(&w, "syn_flag").unwrap_or(false), shifted, "{mode:?}");
        assert_eq!(w.minigame_stats().virtual_ms, 50);
    }
}

#[test]
fn the_declaration_reads_models_sounds_banks_and_offsets() {
    let mut player = follower(3000, None, &[]);
    let mut bullet = Struct::new(0);
    bullet.fields.push(field("Damage", Value::Int(30)));
    bullet.fields.push(field("Rate_Of_Fire", Value::Float(0.3)));
    bullet.fields.push(field("Speed", Value::Float(300.0)));
    bullet.fields.push(field("Lifespan", Value::Float(3.0)));
    bullet.fields.push(field("Target_Type", Value::Int(2)));
    bullet
        .fields
        .push(field("Bullet_Model", Value::ResRef(ResRef::new("Blt_Mdl"))));
    bullet.fields.push(field(
        "Collision_Sound",
        Value::ResRef(ResRef::new("Hit_Snd")),
    ));
    let mut bank = Struct::new(0);
    bank.fields.push(field("BankID", Value::Int(1)));
    bank.fields
        .push(field("Gun_Model", Value::ResRef(ResRef::new("Gun_Mdl"))));
    bank.fields
        .push(field("Fire_Sound", Value::ResRef(ResRef::new("Fire_Snd"))));
    bank.fields.push(field("Horiz_Spread", Value::Float(70.0)));
    bank.fields.push(field("Vert_Spread", Value::Float(60.0)));
    bank.fields
        .push(field("Sensing_Radius", Value::Float(200.0)));
    bank.fields.push(field("Inaccuracy", Value::Float(0.01)));
    bank.fields
        .push(field("Bullet", Value::Struct(Box::new(bullet))));
    player
        .fields
        .push(field("Gun_Banks", Value::List(vec![bank])));
    let mut model = Struct::new(0);
    model
        .fields
        .push(field("Model", Value::ResRef(ResRef::new("Cam_Mdl"))));
    model.fields.push(field("RotatingModel", Value::Byte(1)));
    player
        .fields
        .push(field("Models", Value::List(vec![model])));
    let mut sounds = Struct::new(0);
    sounds
        .fields
        .push(field("Engine", Value::ResRef(ResRef::new("Eng_Snd"))));
    sounds
        .fields
        .push(field("Death", Value::ResRef(ResRef::new("Die_Snd"))));
    player
        .fields
        .push(field("Sounds", Value::Struct(Box::new(sounds))));
    player
        .fields
        .push(field("Camera", Value::ResRef(ResRef::new("Cam_One"))));
    player
        .fields
        .push(field("Start_Offset_X", Value::Float(7.0)));
    player
        .fields
        .push(field("Target_Offset_Z", Value::Float(-2.0)));
    player
        .fields
        .push(field("TunnelZPos", Value::Float(9999.0)));
    let Value::Struct(mut mg) = minigame(2, player, Vec::new()) else {
        unreachable!()
    };
    mg.fields.push(field("CameraViewAngle", Value::Float(65.0)));
    mg.fields
        .push(field("Music", Value::ResRef(ResRef::new("Mus_One"))));
    mg.fields.push(field("DoBumping", Value::Byte(0)));
    let mut are = Struct::new(0);
    are.fields.push(field("MiniGame", Value::Struct(mg)));
    let decl = parse_decl(&are).expect("a minigame");
    assert!((decl.camera_view_angle - 65.0).abs() < 1e-6);
    assert_eq!(decl.music, "mus_one");
    assert!(!decl.do_bumping);
    let p = &decl.player;
    assert_eq!(p.camera, "cam_one");
    assert_eq!(
        p.models,
        vec![cotoroid_core::minigame::ModelDecl {
            model: "cam_mdl".into(),
            rotating: true
        }]
    );
    assert_eq!(p.sounds.get("Engine").map(String::as_str), Some("eng_snd"));
    assert_eq!(p.sounds.get("Death").map(String::as_str), Some("die_snd"));
    assert_eq!(p.start_offset, [7.0, 0.0, 0.0]);
    assert_eq!(p.target_offset, [0.0, 0.0, -2.0]);
    assert_eq!(p.tunnel_pos, [0.0, 0.0, 9999.0]);
    let b = &p.gun_banks[0];
    assert_eq!(b.damage, 30);
    assert_eq!(b.bank_id, 1);
    assert_eq!(b.gun_model, "gun_mdl");
    assert_eq!(b.fire_sound, "fire_snd");
    assert_eq!(b.bullet_model, "blt_mdl");
    assert_eq!(b.collision_sound, "hit_snd");
    assert_eq!(b.target_type, 2);
    assert!((b.speed - 300.0).abs() < 1e-6 && (b.lifespan - 3.0).abs() < 1e-6);
    assert!((b.horiz_spread - 70.0).abs() < 1e-6 && (b.vert_spread - 60.0).abs() < 1e-6);
    assert!((b.sensing_radius - 200.0).abs() < 1e-6 && (b.inaccuracy - 0.01).abs() < 1e-6);
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigames (ADR-0049, pieces 4 and 5): a synthetic race and a
//! synthetic turret played tick by tick. Everything is hand-built: a track
//! model with a `track` animation, an obstacle with a `hitbump` node, a layout
//! and compiled test scripts. Nothing comes from game content.

use crate::k2_common::K2Module;
use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::World;
use cotoroid_core::minigame::{MinigameMode, MinigameStandIn};
use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::SYNTHETIC_AREA;
use cotoroid_core::world_save::{SaveError, SaveInfo, save_world};
use cotoroid_formats::gff::{Field, ResRef, Struct, Value};
use cotoroid_formats::lyt::{Lyt, LytRoom};
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};
use cotoroid_formats::mdl::{CONTROLLER_ORIENTATION, CONTROLLER_POSITION};
use cotoroid_protocol::{
    Command, CommandId, CommandOutcome, CoreCommand, CoreEvent, MinigameKind, MinigameView,
    PlayContext, RejectReason,
};

use scripts_common::{E, St, TestModule, act, are_file, call, d};
use transition_common::*;

fn field(label: &str, value: Value) -> Field {
    Field {
        label: label.to_owned(),
        value,
    }
}

fn s(text: &str) -> E {
    scripts_common::s(text)
}

fn resref(name: &str) -> Value {
    Value::ResRef(ResRef::new(name))
}

fn script_slots(pairs: &[(&str, &str)]) -> Value {
    let mut sc = Struct::new(0);
    for (label, name) in pairs {
        sc.fields.push(field(label, resref(name)));
    }
    Value::Struct(Box::new(sc))
}

fn follower(track: &str, hp: i32, radius: f32, loops: i32, slots: &[(&str, &str)]) -> Struct {
    let mut f = Struct::new(0);
    f.fields.push(field("Track", resref(track)));
    f.fields.push(field("Hit_Points", Value::Int(hp)));
    f.fields.push(field("Max_HPs", Value::Int(hp.max(1))));
    f.fields.push(field("Sphere_Radius", Value::Float(radius)));
    f.fields.push(field("Num_Loops", Value::Int(loops)));
    f.fields.push(field("Scripts", script_slots(slots)));
    f
}

/// A track model whose `modelhook` runs from the origin to `end` in `secs`.
fn track_model(name: &str, end: [f32; 3], secs: f32) -> Vec<u8> {
    let mut m = SyntheticModel::new(name);
    m.animations.push(SynAnimation {
        name: "track".to_owned(),
        length: secs,
        transition: 0.0,
        root: name.to_owned(),
        events: Vec::new(),
        nodes: vec![
            (name.to_owned(), None, Vec::new()),
            (
                "modelhook".to_owned(),
                Some(0),
                vec![
                    SynController {
                        type_id: CONTROLLER_POSITION,
                        column_count: 3,
                        times: vec![0.0, secs],
                        values: vec![0.0, 0.0, 0.0, end[0], end[1], end[2]],
                    },
                    SynController {
                        type_id: CONTROLLER_ORIENTATION,
                        column_count: 4,
                        times: vec![0.0, secs],
                        values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                    },
                ],
            ),
        ],
    });
    m.build().0
}

/// `track_model`, with the `modelhook` node of the model resting at `rest`.
fn track_model_at_rest(name: &str, end: [f32; 3], secs: f32, rest: [f32; 3]) -> Vec<u8> {
    let mut m = SyntheticModel::new(name);
    let mut hook = SynNode::dummy("modelhook", Some(0));
    hook.position = rest;
    m.add(hook);
    m.animations.push(SynAnimation {
        name: "track".to_owned(),
        length: secs,
        transition: 0.0,
        root: name.to_owned(),
        events: Vec::new(),
        nodes: vec![
            (name.to_owned(), None, Vec::new()),
            (
                "modelhook".to_owned(),
                Some(0),
                vec![SynController {
                    type_id: CONTROLLER_POSITION,
                    column_count: 3,
                    times: vec![0.0, secs],
                    values: vec![0.0, 0.0, 0.0, end[0], end[1], end[2]],
                }],
            ),
        ],
    });
    m.build().0
}

fn box_model(name: &str) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy("hitbump", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], [1.0, 0.0, 0.0]],
        faces: vec![[0, 1, 2]],
        render: true,
        ..SynMesh::default()
    });
    m.add(n);
    m.build()
}

/// What a fixture module has.
#[derive(Clone)]
struct Cfg {
    kind: u32,
    loops: i32,
    track_secs: f32,
    pad: Option<(i32, f32)>,
    obstacle: Option<f32>,
    player_slots: Vec<(&'static str, &'static str)>,
    tracks_present: bool,
    /// Where the player's `modelhook` node rests (units), and the pad's layout x.
    player_rest: [f32; 3],
    pad_x: f32,
    /// The pad's model has a hook resting here (units) and no `track` animation:
    /// a pad that stands still, as the races' are.
    pad_static_rest: Option<[f32; 3]>,
}

impl Default for Cfg {
    fn default() -> Self {
        Self {
            kind: 1,
            loops: 1,
            track_secs: 48.0,
            pad: None,
            obstacle: None,
            player_slots: vec![("OnCreate", "mg_create")],
            tracks_present: true,
            player_rest: [0.0; 3],
            pad_x: 0.0,
            pad_static_rest: None,
        }
    }
}

fn lyt_of(m: &TestModule, tracks: &[(&str, [f32; 3])], obstacles: &[(&str, [f32; 3])]) -> Vec<u8> {
    let name = format!("{SYNTHETIC_AREA}.lyt");
    let (mut lyt, _) = Lyt::parse(&m.current(&name).expect("lyt")).expect("parses");
    let obj = |(n, p): &(&str, [f32; 3])| LytRoom {
        name: (*n).to_owned(),
        position: *p,
    };
    lyt.tracks = tracks.iter().map(obj).collect();
    lyt.obstacles = obstacles.iter().map(obj).collect();
    lyt.to_bytes(cotoroid_formats::lyt::LineEnding::Lf)
        .expect("writes")
}

/// Module A as a race or a turret game.
fn fixture(cfg: &Cfg) -> TestModule {
    let mut m = module_a();
    let mut mg = Struct::new(0);
    mg.fields.push(field("Type", Value::Dword(cfg.kind)));
    mg.fields.push(field("MovementPerSec", Value::Float(100.0)));
    mg.fields.push(field("LateralAccel", Value::Float(300.0)));
    mg.fields.push(field("UseInertia", Value::Byte(1)));
    let player = follower("trk_p", 999, 3.0, cfg.loops, &cfg.player_slots);
    mg.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    let mut enemies = Vec::new();
    let mut tracks: Vec<(&str, [f32; 3])> = vec![("trk_p", [0.0; 3])];
    if let Some((hp, y)) = cfg.pad {
        let mut pad = follower("trk_pad", hp, 3.0, 1, &[]);
        pad.fields.push(field("Trigger", Value::Byte(1)));
        enemies.push(pad);
        tracks.push(("trk_pad", [cfg.pad_x, y, 0.0]));
        if let Some(rest) = cfg.pad_static_rest {
            let mut model = SyntheticModel::new("trk_pad");
            let mut hook = SynNode::dummy("modelhook", Some(0));
            hook.position = rest;
            model.add(hook);
            m.file("trk_pad.mdl", model.build().0);
        } else if cfg.tracks_present {
            m.file("trk_pad.mdl", track_model("trk_pad", [0.0; 3], 60.0));
        }
    }
    mg.fields.push(field("Enemies", Value::List(enemies)));
    let mut obstacles = Vec::new();
    let mut layout_obstacles: Vec<(&str, [f32; 3])> = Vec::new();
    if let Some(y) = cfg.obstacle {
        let mut o = Struct::new(0);
        o.fields.push(field("Name", resref("obs")));
        obstacles.push(o);
        layout_obstacles.push(("obs", [0.0, y, 0.0]));
        let (mdl, mdx) = box_model("obs");
        m.file("obs.mdl", mdl);
        m.file("obs.mdx", mdx);
    }
    mg.fields.push(field("Obstacles", Value::List(obstacles)));
    m.set(&are_file(), "MiniGame", Value::Struct(Box::new(mg)));
    if cfg.tracks_present {
        m.file(
            "trk_p.mdl",
            track_model_at_rest("trk_p", [0.0, 4800.0, 0.0], cfg.track_secs, cfg.player_rest),
        );
    }
    let lyt = lyt_of(&m, &tracks, &layout_obstacles);
    m.file(&format!("{SYNTHETIC_AREA}.lyt"), lyt);
    m
}

fn world(m: &TestModule, mode: MinigameMode) -> World {
    let b = module_b();
    let mut w = m.load(ScriptMode::Fallback).world;
    w.attach_module_source(source(m, &b, ScriptMode::Fallback));
    w.set_minigame_stand_in(mode);
    w
}

fn view(w: &World) -> MinigameView {
    w.snapshot().minigame.expect("a session is open")
}

fn input(steer: i16, fire: bool) -> Command {
    Command {
        id: CommandId(1),
        body: CoreCommand::MinigameInput {
            steer,
            fire,
            jump: false,
        },
    }
}

fn ran(events: &[CoreEvent], script: &str) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::ScriptRan { script: s, .. } if s == script))
        .count()
}

fn count(events: &[CoreEvent], f: impl Fn(&CoreEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

/// A script that sets the craft's target speed and acceleration.
fn create_script(m: &mut TestModule, max: f32, accel: f32, extra: Vec<St>) {
    let mut body = vec![
        d("SWMG_SetPlayerMaxSpeed", vec![E::F(max)]),
        d("SWMG_SetPlayerAccelerationPerSecond", vec![E::F(accel)]),
    ];
    body.extend(extra);
    m.script("mg_create", body);
}

/// Steps until the session is open (it opens in the tick after the entry).
fn open(w: &mut World) -> Vec<CoreEvent> {
    run(w, 3)
}

fn end_in(seconds: f32) -> St {
    d(
        "DelayCommand",
        vec![
            E::F(seconds),
            act(vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])]),
        ],
    )
}

#[test]
fn the_session_opens_with_the_context_and_events_and_play_is_off_by_default() {
    let mut m = fixture(&Cfg::default());
    create_script(&mut m, 70.0, 20.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let events = open(&mut w);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::MinigameOpened {
            kind: MinigameKind::Race,
            ..
        }
    )));
    let snap = w.snapshot();
    assert_eq!(
        snap.control.context,
        PlayContext::Minigame {
            kind: MinigameKind::Race
        }
    );
    assert!(snap.minigame.is_some());
    // Off, the default, leaves the module inert.
    let mut off = world(&m, MinigameStandIn::Off);
    let _ = open(&mut off);
    assert!(off.snapshot().minigame.is_none());
    assert_eq!(off.snapshot().control.context, PlayContext::World);
}

#[test]
fn held_fire_runs_the_gear_slots_and_held_jump_the_jump_slot_mg_r_1() {
    // KotOR II's races name `OnAccelerate` (the gears) and `OnBrake` (the
    // jump) and leave `OnFire` empty; KotOR I's name `OnFire` only. Each runs
    // every tick its button is held, on the player only.
    let mut m = fixture(&Cfg {
        player_slots: vec![
            ("OnCreate", "mg_create"),
            ("OnAccelerate", "mg_gear"),
            ("OnBrake", "mg_jump"),
        ],
        ..Cfg::default()
    });
    create_script(&mut m, 70.0, 20.0, vec![]);
    m.script("mg_gear", vec![scripts_common::print("gear")]);
    m.script("mg_jump", vec![scripts_common::print("jump")]);
    let mut w = world(&m, MinigameMode::Play);
    open(&mut w);
    let events = run(&mut w, 5);
    assert_eq!((ran(&events, "mg_gear"), ran(&events, "mg_jump")), (0, 0));
    let hold = |fire, jump| Command {
        id: CommandId(1),
        body: CoreCommand::MinigameInput {
            steer: 0,
            fire,
            jump,
        },
    };
    let mut events = w.step(&[hold(true, false)]).0;
    events.extend(run(&mut w, 4));
    assert_eq!((ran(&events, "mg_gear"), ran(&events, "mg_jump")), (5, 0));
    let mut events = w.step(&[hold(false, true)]).0;
    events.extend(run(&mut w, 2));
    assert_eq!((ran(&events, "mg_gear"), ran(&events, "mg_jump")), (0, 3));
    let mut events = w.step(&[hold(false, false)]).0;
    events.extend(run(&mut w, 2));
    assert_eq!((ran(&events, "mg_gear"), ran(&events, "mg_jump")), (0, 0));
}

#[test]
fn speed_moves_toward_the_target_on_real_ticks() {
    let mut m = fixture(&Cfg::default());
    // Gear 1: target 70, 20 per second.
    create_script(&mut m, 70.0, 20.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let t0 = view(&w).clock_ticks;
    let _ = run(&mut w, 60);
    let v = view(&w);
    assert_eq!(v.clock_ticks - t0, 60);
    // One second at 20 per second: 20 (to a tick's rounding).
    let speed = v.craft.speed_milli;
    assert!((19_000..=21_100).contains(&speed), "{speed}");
    assert_eq!(v.craft.target_speed_milli, 70_000);
    assert_eq!(v.craft.raises, 1, "the content raised the target once");
    let _ = run(&mut w, 60 * 10);
    assert_eq!(view(&w).craft.speed_milli, 70_000, "stops at the target");
}

#[test]
fn forward_rate_is_the_track_s_hook_rate_over_m() {
    // The hook travels 4800 units in 48 s: 100 per second at rate 1, and M is
    // 100, so a speed of 100 is rate 1 and a speed of 50 is rate 0.5.
    for (speed, per_second) in [(100.0f32, 100_000i64), (50.0, 50_000)] {
        let mut m = fixture(&Cfg::default());
        create_script(
            &mut m,
            speed,
            1.0e6,
            vec![d("SWMG_SetPlayerSpeed", vec![E::F(speed)])],
        );
        let mut w = world(&m, MinigameMode::Play);
        let _ = open(&mut w);
        let y0 = view(&w).craft.position.y_mm;
        let _ = run(&mut w, 120);
        let y = view(&w).craft.position.y_mm - y0;
        let expected = per_second * 2;
        assert!(
            (y - expected).abs() <= expected / 200,
            "speed {speed}: moved {y} mm, expected about {expected}"
        );
    }
}

#[test]
fn steering_follows_the_lateral_equation() {
    let mut m = fixture(&Cfg::default());
    create_script(&mut m, 100.0, 1.0e6, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let (events, _) = w.step(&[input(1000, false)]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Accepted { .. },
                ..
            }
        )),
        "{events:?}"
    );
    let _ = run(&mut w, 20);
    let mid = view(&w).craft.offset_micro[0];
    assert!(mid > 0);
    let _ = run(&mut w, 60 * 3);
    // The velocity tends to M, so x grows by about 100 units a second.
    let a = view(&w).craft.offset_micro[0];
    let _ = run(&mut w, 60);
    let b = view(&w).craft.offset_micro[0];
    let per_second = (b - a) / 1_000_000;
    assert!((98..=101).contains(&per_second), "{per_second}");
    // Released, it decays.
    let _ = w.step(&[input(0, false)]);
    let _ = run(&mut w, 60 * 4);
    let c = view(&w).craft.offset_micro[0];
    let _ = run(&mut w, 60);
    let after = (view(&w).craft.offset_micro[0] - c).abs() / 1_000_000;
    assert!(after < 2, "{after}");
}

#[test]
fn the_clamp_leaves_the_velocity() {
    let mut m = fixture(&Cfg::default());
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![
            d("SWMG_SetPlayerTunnelPos", vec![E::V(20.0, 0.0, 0.0)]),
            d("SWMG_SetPlayerTunnelNeg", vec![E::V(-20.0, 0.0, 0.0)]),
        ],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = w.step(&[input(-1000, false)]);
    let _ = run(&mut w, 60 * 2);
    assert_eq!(view(&w).craft.offset_micro[0], -20_000_000);
    // Steer back: the velocity was still strongly negative, so it takes a
    // moment to turn (no bounce at the clamp).
    let _ = w.step(&[input(1000, false)]);
    let _ = run(&mut w, 3);
    assert_eq!(view(&w).craft.offset_micro[0], -20_000_000);
}

#[test]
fn input_is_refused_without_a_session_and_out_of_range() {
    let mut m = fixture(&Cfg::default());
    create_script(&mut m, 70.0, 20.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let (events, _) = w.step(&[input(0, false)]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::NoMinigame),
                ..
            }
        )),
        "{events:?}"
    );
    let _ = open(&mut w);
    let (events, _) = w.step(&[input(2000, false)]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotPlayMinigame(_)),
                ..
            }
        )),
        "{events:?}"
    );
    let aim = Command {
        id: CommandId(2),
        body: CoreCommand::MinigameAim {
            x_mdeg: 1,
            z_mdeg: 1,
        },
    };
    let (events, _) = w.step(&[aim]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotPlayMinigame(_)),
                ..
            }
        )),
        "a race takes no aim: {events:?}"
    );
}

#[test]
fn a_pad_fires_on_hit_follower_once_per_contact() {
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    // 100 units at 100 per second: contact begins within the second and the
    // craft is inside the pad for several ticks.
    let events = run(&mut w, 120);
    assert_eq!(ran(&events, "mg_hitf"), 1, "once per contact");
    assert_eq!(
        count(&events, |e| matches!(
            e,
            CoreEvent::MinigameContact {
                follower: Some(1),
                obstacle: None,
                ..
            }
        )),
        1
    );
}

#[test]
fn a_fast_craft_does_not_miss_a_pad_between_two_ticks() {
    // 600 units a second is 10 units a tick, more than both radii together.
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        600.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(600.0)])],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let events = run(&mut w, 60);
    assert_eq!(ran(&events, "mg_hitf"), 1);
}

#[test]
fn a_dead_pad_does_not_collide() {
    // A pad with no hit points dies at the first step.
    let cfg = Cfg {
        pad: Some((0, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let mut events = open(&mut w);
    events.extend(run(&mut w, 120));
    assert_eq!(ran(&events, "mg_hitf"), 0);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::MinigameFollowerDied { follower: 1, .. }))
    );
    assert_eq!(view(&w).gone, vec![1]);
}

#[test]
fn an_obstacle_runs_on_hit_obstacle() {
    let cfg = Cfg {
        obstacle: Some(50.0),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitObstacle", "mg_hito")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script("mg_hito", vec![scripts_common::print("obs")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let events = run(&mut w, 120);
    assert_eq!(ran(&events, "mg_hito"), 1);
    assert_eq!(
        count(&events, |e| matches!(
            e,
            CoreEvent::MinigameContact {
                follower: None,
                obstacle: Some(_),
                ..
            }
        )),
        1
    );
}

#[test]
fn the_content_s_delay_ends_the_session_through_the_transition() {
    let mut m = fixture(&Cfg::default());
    create_script(&mut m, 70.0, 20.0, vec![end_in(1.0)]);
    let mut w = world(&m, MinigameMode::Play);
    let events = run(&mut w, 200);
    assert_eq!(module_of(&w), MOD_B);
    let closed = events
        .iter()
        .position(|e| matches!(e, CoreEvent::MinigameClosed { .. }))
        .expect("closed");
    let changed = events
        .iter()
        .position(|e| matches!(e, CoreEvent::ModuleChanged { .. }))
        .expect("changed");
    assert!(
        closed < changed,
        "the session closes before the module changes"
    );
    let snap = w.snapshot();
    assert!(snap.minigame.is_none());
    assert_eq!(snap.control.context, PlayContext::World);
}

fn module_of(w: &World) -> String {
    w.module_name().unwrap_or_default().to_owned()
}

#[test]
fn a_save_in_a_session_is_refused() {
    let mut m = fixture(&Cfg::default());
    create_script(&mut m, 70.0, 20.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    // Armed, before the session opens.
    let r = save_world(&w, &info);
    assert!(
        matches!(r, Err(SaveError::MinigameInProgress)),
        "{:?}",
        r.err()
    );
    let _ = open(&mut w);
    let r = save_world(&w, &info);
    assert!(matches!(r, Err(SaveError::MinigameInProgress)));
    // The stand-in and Off still save.
    let off = world(&m, MinigameMode::Off);
    assert!(save_world(&off, &info).is_ok());
}

#[test]
fn the_end_of_a_track_holds_or_wraps() {
    // A 1 s track, travelled at rate 1.
    let loops_seen = |loops: i32| {
        let cfg = Cfg {
            loops,
            track_secs: 1.0,
            player_slots: vec![("OnCreate", "mg_create"), ("OnTrackLoop", "mg_loop")],
            ..Cfg::default()
        };
        let mut m = fixture(&cfg);
        create_script(
            &mut m,
            100.0,
            1.0e6,
            vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
        );
        m.script("mg_loop", vec![scripts_common::print("loop")]);
        let mut w = world(&m, MinigameMode::Play);
        let _ = open(&mut w);
        let events = run(&mut w, 60 * 3 + 10);
        (ran(&events, "mg_loop"), view(&w).craft.position.y_mm)
    };
    let (held_runs, held_y) = loops_seen(1);
    assert_eq!(held_runs, 1, "the one pass ends once");
    assert!(
        (held_y - 4_800_000).abs() <= 1000, // the synthetic hook travels 4800 units
        "held at the end: {held_y}"
    );
    let (wrap_runs, _) = loops_seen(-1);
    assert!((2..=4).contains(&wrap_runs), "wrapped {wrap_runs} times");
}

#[test]
fn a_missing_track_still_opens_and_runs() {
    let cfg = Cfg {
        tracks_present: false,
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(&mut m, 70.0, 20.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = run(&mut w, 30);
    assert_eq!(view(&w).craft.position.y_mm, 0);
    assert_eq!(
        w.minigame_assets().map(|a| a.counts.tracks_missing),
        Some(1)
    );
}

#[test]
fn the_stand_in_and_off_never_write_a_minigame_view() {
    for mode in [MinigameMode::Off, MinigameMode::Win, MinigameMode::Lose] {
        let mut m = fixture(&Cfg::default());
        create_script(&mut m, 70.0, 20.0, vec![end_in(0.5)]);
        let mut w = world(&m, mode);
        for _ in 0..90 {
            let (_, snap) = w.step(&[]);
            let json = serde_json::to_string(&snap).expect("json");
            assert!(!json.contains("\"minigame\""), "{mode:?}: {json}");
        }
    }
}

// ---- the stand-in's winning player takes the pickups (ADR-0041 amendment 2) --

/// The whole second of virtual time the stand-in's session ended in: the
/// heartbeat that saw the finish queued the end in the same step.
fn finished_second(w: &World) -> u64 {
    let line = w
        .minigame_stats()
        .log
        .last()
        .expect("a session ran")
        .clone();
    let ms: u64 = line
        .split(" after ")
        .nth(1)
        .and_then(|r| r.strip_suffix(" ms"))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no time in `{line}`"));
    ms / 1000
}

/// `GetGlobalNumber(name)` after a run (0 when unset).
fn global(w: &World, name: &str) -> i8 {
    w.scripts()
        .and_then(|s| s.globals.numbers.get(name).copied())
        .unwrap_or(0)
}

/// A stand-in race shaped like the content's: the
/// craft runs at 70 (20 per second); a pickup's `OnHitFollower` script sets
/// the speed to 140; the heartbeat finishes once the craft is past `finish`
/// along the track, and judges the second it finished in the way
/// the destination's script does: strictly faster than `tier` seconds wins
/// (`syn_num` 1), otherwise it loses (`syn_num` 2). Returns the world after
/// the run and the events.
fn stand_in_race(cfg: &Cfg, mode: MinigameMode, finish: i32, tier: i32) -> (World, Vec<CoreEvent>) {
    let mut m = fixture(cfg);
    create_script(&mut m, 70.0, 20.0, vec![]);
    m.script(
        "mg_hitf",
        vec![
            d("SWMG_SetPlayerMaxSpeed", vec![E::F(140.0)]),
            d("SWMG_SetPlayerSpeed", vec![E::F(140.0)]),
            d(
                "SWMG_AdjustFollowerHitPoints",
                vec![call("SWMG_GetLastFollowerHit", vec![]), E::I(-100), E::I(0)],
            ),
        ],
    );
    m.script(
        "mg_beat",
        vec![St::If(
            E::LtI(Box::new(E::I(finish)), Box::new(along_the_track())),
            vec![
                St::If(
                    E::LtI(
                        Box::new(call("GetTimeSecond", vec![])),
                        Box::new(E::I(tier)),
                    ),
                    vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
                    vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(2)])],
                ),
                end_in(0.5),
            ],
            vec![],
        )],
    );
    let mut w = world(&m, mode);
    let events = run(&mut w, 60);
    (w, events)
}

/// How far the player's craft is from the origin, whole units: its place
/// along the track while it does not steer.
fn along_the_track() -> E {
    let at = |v: E| call("Location", vec![v, E::F(0.0)]);
    call(
        "FloatToInt",
        vec![call(
            "GetDistanceBetweenLocations",
            vec![
                at(call(
                    "SWMG_GetPosition",
                    vec![call("SWMG_GetPlayer", vec![])],
                )),
                at(E::V(0.0, 0.0, 0.0)),
            ],
        )],
    )
}

fn race_cfg(pad: Option<(i32, f32)>) -> Cfg {
    Cfg {
        pad,
        player_slots: vec![
            ("OnCreate", "mg_create"),
            ("OnHeartbeat", "mg_beat"),
            ("OnHitFollower", "mg_hitf"),
        ],
        ..Cfg::default()
    }
}

#[test]
fn a_winning_stand_in_takes_the_pickup_and_beats_the_tier_time_adr41_a2() {
    // To 400 at 70: 3.5 s to reach 70 at 122.5, then 3.96 s: second 7, a
    // loss against 6. The pickup at 50 (2.24 s) lifts the craft to 140:
    // 350 more in 2.5 s, second 4, a win.
    let (w, events) = stand_in_race(&race_cfg(Some((1, 50.0))), MinigameMode::Win, 400, 6);
    assert_eq!(ran(&events, "mg_hitf"), 1, "the pickup is met once");
    assert_eq!(finished_second(&w), 4);
    assert_eq!(
        global(&w, "syn_num"),
        1,
        "the content's own comparison wins"
    );
    assert_eq!(w.module_name(), Some(MOD_B), "the content ended the race");
    // The script took the pickup's hit points: it is dead and met no more.
    assert!(
        w.minigame_stats()
            .log
            .iter()
            .any(|l| l.contains("win ended"))
    );
}

#[test]
fn without_the_pickup_the_same_race_is_lost_adr41_a2() {
    let (w, events) = stand_in_race(&race_cfg(None), MinigameMode::Win, 400, 6);
    assert_eq!(ran(&events, "mg_hitf"), 0);
    assert_eq!(finished_second(&w), 7);
    assert_eq!(global(&w, "syn_num"), 2);
}

#[test]
fn a_losing_stand_in_passes_the_pickup_by_adr41_a2() {
    let (w, events) = stand_in_race(&race_cfg(Some((1, 50.0))), MinigameMode::Lose, 400, 6);
    assert_eq!(ran(&events, "mg_hitf"), 0);
    assert_eq!(global(&w, "syn_num"), 2);
}

#[test]
fn without_the_track_models_the_stand_in_knows_no_course_adr41_a2() {
    // The pickup's place comes from the layout and the models the real game
    // reads; without the player's track model the course is unknown and the
    // stand-in runs as before ADR-0041 amendment 2.
    let cfg = Cfg {
        tracks_present: false,
        ..race_cfg(Some((1, 50.0)))
    };
    let (w, events) = stand_in_race(&cfg, MinigameMode::Win, 400, 6);
    assert_eq!(ran(&events, "mg_hitf"), 0);
    assert_eq!(global(&w, "syn_num"), 2);
}

#[test]
fn a_pickup_beyond_the_tunnel_is_out_of_reach_adr41_a2() {
    // The tunnel is 20 each side and the radii add 3 + 3: a pickup 50 across
    // is passed by, one 26 across is met.
    let tunnel = vec![
        d("SWMG_SetPlayerTunnelPos", vec![E::V(20.0, 0.0, 0.0)]),
        d("SWMG_SetPlayerTunnelNeg", vec![E::V(20.0, 0.0, 0.0)]),
    ];
    for (pad_x, met) in [(50.0, 0), (26.0, 1), (-26.0, 1), (-50.0, 0)] {
        let cfg = Cfg {
            pad_x,
            ..race_cfg(Some((1, 50.0)))
        };
        let mut m = fixture(&cfg);
        create_script(&mut m, 70.0, 20.0, tunnel.clone());
        m.script("mg_hitf", vec![scripts_common::print("pad")]);
        // The race ends once the craft is past the pickup.
        m.script(
            "mg_beat",
            vec![St::If(
                E::LtI(Box::new(E::I(100)), Box::new(along_the_track())),
                vec![end_in(0.5)],
                vec![],
            )],
        );
        let mut w = world(&m, MinigameMode::Win);
        let events = run(&mut w, 60);
        assert_eq!(ran(&events, "mg_hitf"), met, "pickup {pad_x} across");
    }
}

#[test]
fn the_stand_in_s_craft_starts_on_its_course_adr41_a2() {
    // The player's hook rests 100 along the track (ADR-0049 amendment 2): the
    // craft has 300 to go to 400, 6.04 s, second 6, a win against 7. From
    // the origin it would be 7.46 s, second 7, a loss.
    let on_course = Cfg {
        player_rest: [0.0, 100.0, 0.0],
        ..race_cfg(None)
    };
    let (w, _) = stand_in_race(&on_course, MinigameMode::Win, 400, 7);
    assert_eq!(finished_second(&w), 6);
    assert_eq!(global(&w, "syn_num"), 1);
    let (w, _) = stand_in_race(&race_cfg(None), MinigameMode::Win, 400, 7);
    assert_eq!(finished_second(&w), 7);
    assert_eq!(global(&w, "syn_num"), 2);
}

#[test]
fn no_float_in_play_state() {
    // ADR-0049 decision 4: no `f32` or `f64` in the session, its guns, its
    // view or its collision tests. (`assets.rs`, `compile.rs` and the
    // conversion helpers of `fixed.rs` are the boundary.)
    for (name, text) in [
        (
            "session.rs",
            include_str!("../src/minigame/play/session.rs"),
        ),
        ("guns.rs", include_str!("../src/minigame/play/guns.rs")),
        ("view.rs", include_str!("../src/minigame/play/view.rs")),
        (
            "collide.rs",
            include_str!("../src/minigame/play/collide.rs"),
        ),
    ] {
        let tokens = text
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|t| *t == "f32" || *t == "f64")
            .count();
        assert_eq!(tokens, 0, "{name} names a float type");
    }
}

// ---- the turret (piece 5) -------------------------------------------------------

/// A bank with a bullet struct.
fn bullet_bank(
    damage: i32,
    rate: f32,
    speed: f32,
    life: f32,
    target: i32,
    extra: &[(&str, f32)],
) -> Struct {
    let mut bullet = Struct::new(0);
    bullet.fields.push(field("Damage", Value::Int(damage)));
    bullet
        .fields
        .push(field("Rate_Of_Fire", Value::Float(rate)));
    bullet.fields.push(field("Speed", Value::Float(speed)));
    bullet.fields.push(field("Lifespan", Value::Float(life)));
    bullet.fields.push(field("Target_Type", Value::Int(target)));
    let mut bank = Struct::new(0);
    bank.fields
        .push(field("Bullet", Value::Struct(Box::new(bullet))));
    for (label, v) in extra {
        bank.fields.push(field(label, Value::Float(*v)));
    }
    bank
}

/// A track model whose hook goes from the origin to `end` in `secs`, with the
/// rotation `q` (x, y, z, w) throughout.
fn track_model_rot(name: &str, end: [f32; 3], secs: f32, q: [f32; 4]) -> Vec<u8> {
    let mut m = SyntheticModel::new(name);
    m.animations.push(SynAnimation {
        name: "track".to_owned(),
        length: secs,
        transition: 0.0,
        root: name.to_owned(),
        events: Vec::new(),
        nodes: vec![
            (name.to_owned(), None, Vec::new()),
            (
                "modelhook".to_owned(),
                Some(0),
                vec![
                    SynController {
                        type_id: CONTROLLER_POSITION,
                        column_count: 3,
                        times: vec![0.0, secs],
                        values: vec![0.0, 0.0, 0.0, end[0], end[1], end[2]],
                    },
                    SynController {
                        type_id: CONTROLLER_ORIENTATION,
                        column_count: 4,
                        times: vec![0.0, secs],
                        values: vec![q[0], q[1], q[2], q[3], q[0], q[1], q[2], q[3]],
                    },
                ],
            ),
        ],
    });
    m.build().0
}

/// One enemy of a turret fixture.
struct Foe {
    name: &'static str,
    at: [f32; 3],
    end: [f32; 3],
    hp: i32,
    radius: f32,
    q: [f32; 4],
    slots: Vec<(&'static str, &'static str)>,
    bank: Option<Struct>,
}

fn foe(name: &'static str, y: f32) -> Foe {
    Foe {
        name,
        at: [0.0, y, 0.0],
        end: [0.0; 3],
        hp: 100,
        radius: 20.0,
        q: [0.0, 0.0, 0.0, 1.0],
        slots: Vec::new(),
        bank: None,
    }
}

fn turret_module(foes: &[Foe], player_bank: Option<Struct>, start_x: f32) -> TestModule {
    turret_module_with(foes, player_bank, start_x, &[])
}

/// As [`turret_module`], with the player's `Models` list (each rotating).
fn turret_module_with(
    foes: &[Foe],
    player_bank: Option<Struct>,
    start_x: f32,
    models: &[&str],
) -> TestModule {
    let mut m = module_a();
    let mut mg = Struct::new(0);
    mg.fields.push(field("Type", Value::Dword(2)));
    mg.fields.push(field("MovementPerSec", Value::Float(100.0)));
    mg.fields.push(field("LateralAccel", Value::Float(1200.0)));
    let mut player = follower("trk_p", 3000, 40.0, -1, &[("OnCreate", "mg_create")]);
    for (label, v) in [
        ("Start_Offset_X", start_x),
        ("TunnelXPos", 45.0),
        ("TunnelXNeg", 2.0),
        ("TunnelZPos", 9999.0),
        ("TunnelZNeg", 9999.0),
    ] {
        player.fields.push(field(label, Value::Float(v)));
    }
    player
        .fields
        .push(field("TunnelInfinite", Value::Vector([0.0, 0.0, 1.0])));
    if let Some(b) = player_bank {
        player.fields.push(field("Gun_Banks", Value::List(vec![b])));
    }
    if !models.is_empty() {
        let list = models
            .iter()
            .map(|name| {
                let mut md = Struct::new(0);
                md.fields.push(field("Model", resref(name)));
                md.fields.push(field("RotatingModel", Value::Int(1)));
                md
            })
            .collect();
        player.fields.push(field("Models", Value::List(list)));
    }
    mg.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    m.file("trk_p.mdl", track_model("trk_p", [0.0; 3], 60.0));
    let mut enemies = Vec::new();
    let mut tracks: Vec<(&str, [f32; 3])> = vec![("trk_p", [0.0; 3])];
    for f in foes {
        let mut e = follower(f.name, f.hp, f.radius, 1, &f.slots);
        if let Some(b) = &f.bank {
            e.fields
                .push(field("Gun_Banks", Value::List(vec![b.clone()])));
        }
        enemies.push(e);
        tracks.push((f.name, f.at));
        m.file(
            &format!("{}.mdl", f.name),
            track_model_rot(f.name, f.end, 60.0, f.q),
        );
    }
    mg.fields.push(field("Enemies", Value::List(enemies)));
    mg.fields.push(field("Obstacles", Value::List(Vec::new())));
    m.set(&are_file(), "MiniGame", Value::Struct(Box::new(mg)));
    let lyt = lyt_of(&m, &tracks, &[]);
    m.file(&format!("{SYNTHETIC_AREA}.lyt"), lyt);
    create_script(&mut m, 0.0, 0.0, vec![]);
    m
}

fn aim(x_mdeg: i32, z_mdeg: i32) -> Command {
    Command {
        id: CommandId(7),
        body: CoreCommand::MinigameAim { x_mdeg, z_mdeg },
    }
}

fn shots(events: &[CoreEvent]) -> Vec<(u16, u64)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::MinigameShot { shooter, tick, .. } => Some((*shooter, tick.0)),
            _ => None,
        })
        .collect()
}

#[test]
fn aim_clamps_and_wraps_by_axis() {
    let m = turret_module(&[], None, 7.0);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    assert_eq!(view(&w).kind, MinigameKind::Turret);
    assert_eq!(view(&w).craft.offset_micro, [7_000_000, 0, 0]);
    // Up beyond the limit clamps at +45, down beyond it at -2.
    let _ = w.step(&[aim(100_000, 0)]);
    assert_eq!(view(&w).craft.offset_micro[0], 45_000_000);
    let _ = w.step(&[aim(-100_000, 0)]);
    assert_eq!(view(&w).craft.offset_micro[0], -2_000_000);
    // The infinite axis wraps: 400 degrees is 40.
    let _ = w.step(&[aim(0, 400_000)]);
    assert_eq!(view(&w).craft.offset_micro[2], 40_000_000);
    // Two deltas in one tick are summed.
    let _ = w.step(&[aim(0, 10_000), aim(0, 10_000)]);
    assert_eq!(view(&w).craft.offset_micro[2], 60_000_000);
}

#[test]
fn a_bank_fires_at_its_interval_only_while_held() {
    let m = turret_module(
        &[foe("trk_e", 3000.0)],
        Some(bullet_bank(30, 0.3, 300.0, 3.0, 2, &[])),
        0.0,
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let (mut events, _) = w.step(&[input(0, true)]);
    events.extend(run(&mut w, 60));
    let s = shots(&events);
    // 61 ticks held, an interval of 18 ticks: four shots.
    assert_eq!(s.len(), 4, "{s:?}");
    assert!(s.windows(2).all(|p| p[1].1 - p[0].1 == 18), "{s:?}");
    let (mut events, _) = w.step(&[input(0, false)]);
    events.extend(run(&mut w, 100));
    assert!(shots(&events).is_empty(), "no shots once released");
}

#[test]
fn a_bullet_hits_within_its_life_and_ends_after_it() {
    // An enemy 150 units away is reached in 30 ticks (5000 mm a tick); one
    // 2000 units away is beyond the 3 s of life.
    let near = turret_module(
        &[foe("trk_e", 150.0)],
        Some(bullet_bank(30, 0.3, 300.0, 3.0, 2, &[])),
        0.0,
    );
    let mut w = world(&near, MinigameMode::Play);
    let _ = open(&mut w);
    let (mut events, _) = w.step(&[input(0, true)]);
    events.extend(w.step(&[input(0, false)]).0);
    events.extend(run(&mut w, 100));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::MinigameBulletEnded { hit: Some(1), .. })),
        "hit"
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::MinigameDamaged {
            follower: 1,
            change: -30,
            ..
        }
    )));
    let far = turret_module(
        &[foe("trk_e", 2000.0)],
        Some(bullet_bank(30, 0.3, 300.0, 3.0, 2, &[])),
        0.0,
    );
    let mut w = world(&far, MinigameMode::Play);
    let _ = open(&mut w);
    let (mut events, _) = w.step(&[input(0, true)]);
    events.extend(w.step(&[input(0, false)]).0);
    events.extend(run(&mut w, 300));
    let ended: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::MinigameBulletEnded { hit, tick, .. } => Some((*hit, tick.0)),
            _ => None,
        })
        .collect();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].0, None, "the life ran out");
    assert!(view(&w).bullets.is_empty());
}

#[test]
fn on_damage_sees_hit_points_before_the_hit_in_real_ticks() {
    let mut e = foe("trk_e", 150.0);
    e.hp = 100;
    e.slots = vec![("OnDamage", "mg_dmg")];
    let mut m = turret_module(&[e], Some(bullet_bank(30, 0.3, 300.0, 3.0, 2, &[])), 0.0);
    m.script(
        "mg_dmg",
        vec![
            St::If(
                E::EqI(
                    Box::new(scripts_common::call("SWMG_GetHitPoints", vec![E::SelfObj])),
                    Box::new(E::I(100)),
                ),
                vec![d("SetGlobalNumber", vec![s("syn_num"), E::I(1)])],
                vec![],
            ),
            d("SWMG_OnDamage", vec![]),
        ],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = w.step(&[input(0, true)]);
    let _ = w.step(&[input(0, false)]);
    let _ = run(&mut w, 60);
    let n = w
        .scripts()
        .expect("scripts")
        .globals
        .numbers
        .get("syn_num")
        .copied();
    assert_eq!(n, Some(1), "OnDamage saw 100 before the hit");
    let hp = view(&w)
        .followers
        .iter()
        .find(|f| f.index == 1)
        .map(|f| f.hit_points);
    assert_eq!(hp, Some(70), "SWMG_OnDamage applied the change once");
}

#[test]
fn an_enemy_fires_only_within_radius_and_spread() {
    let bank = |sense: f32| {
        bullet_bank(
            10,
            0.4,
            200.0,
            2.0,
            1,
            &[
                ("Sensing_Radius", sense),
                ("Horiz_Spread", 70.0),
                ("Vert_Spread", 70.0),
            ],
        )
    };
    // Facing the craft (a half turn about z) and within 200 units.
    let mut a = foe("trk_a", 150.0);
    a.q = [0.0, 0.0, 1.0, 0.0];
    a.bank = Some(bank(200.0));
    // Facing the craft but 400 units away: out of the radius.
    let mut b = foe("trk_b", 400.0);
    b.q = [0.0, 0.0, 1.0, 0.0];
    b.bank = Some(bank(200.0));
    // Within the radius but facing away.
    let mut c = foe("trk_c", 150.0);
    c.bank = Some(bank(200.0));
    let m = turret_module(&[a, b, c], None, 0.0);
    let mut w = world(&m, MinigameMode::Play);
    let mut events = open(&mut w);
    events.extend(run(&mut w, 120));
    let who: std::collections::BTreeSet<u16> = shots(&events).into_iter().map(|s| s.0).collect();
    assert_eq!(who, [1u16].into_iter().collect(), "only the first fires");
    // Its shots reach the craft: 10 damage each, applied at once.
    let hp = view(&w).craft.hit_points;
    assert!(hp < 3000 && (3000 - hp) % 10 == 0, "{hp}");
}

#[test]
fn inaccuracy_is_seeded_and_moves_no_other_stream() {
    let digest = |seed: u64, inaccuracy: f32| {
        let mut a = foe("trk_a", 150.0);
        a.q = [0.0, 0.0, 1.0, 0.0];
        a.bank = Some(bullet_bank(
            10,
            0.2,
            200.0,
            2.0,
            1,
            &[
                ("Sensing_Radius", 400.0),
                ("Horiz_Spread", 70.0),
                ("Vert_Spread", 70.0),
                ("Inaccuracy", inaccuracy),
            ],
        ));
        let m = turret_module(&[a], None, 0.0);
        let b = module_b();
        let loaded = m.load_seeded(
            cotoroid_core::script::ScriptConfig {
                mode: ScriptMode::Fallback,
                ..Default::default()
            },
            seed,
        );
        let mut w = loaded.world;
        w.attach_module_source(source(&m, &b, ScriptMode::Fallback));
        w.set_minigame_stand_in(MinigameMode::Play);
        let mut events = Vec::new();
        let mut snap = None;
        for _ in 0..200 {
            let (e, s) = w.step(&[]);
            events.extend(e);
            snap = Some(s);
        }
        cotoroid_core::version_neutral_hash(&events, &snap.expect("ran")).expect("hash")
    };
    assert_eq!(
        digest(5, 0.05),
        digest(5, 0.05),
        "a pure function of the seed"
    );
    assert_ne!(
        digest(5, 0.05),
        digest(6, 0.05),
        "the seed matters when it draws"
    );
    assert_eq!(
        digest(5, 0.0),
        digest(6, 0.0),
        "without inaccuracy nothing draws"
    );
}

#[test]
fn fighters_follow_their_track_and_stop_when_dead() {
    let mut e = foe("trk_e", 500.0);
    e.end = [0.0, 600.0, 0.0];
    e.hp = 0;
    let mut alive = foe("trk_f", 500.0);
    alive.end = [0.0, 600.0, 0.0];
    let m = turret_module(&[e, alive], None, 0.0);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let at = |w: &World| {
        view(w)
            .followers
            .iter()
            .find(|f| f.index == 2)
            .map(|f| f.position.y_mm)
            .expect("the live fighter")
    };
    let y0 = at(&w);
    let _ = run(&mut w, 120);
    let v = view(&w);
    // 600 units in 60 s: 10 units a second, 20 in two seconds.
    assert!((at(&w) - y0 - 20_000).abs() <= 400, "{}", at(&w) - y0);
    assert_eq!(v.gone, vec![1]);
    assert!(
        v.followers.iter().all(|f| f.index != 1),
        "a dead fighter is not in the view"
    );
}

// ---- policies (piece 6) ---------------------------------------------------------

use cotoroid_core::minigame::play::policy::{MinigamePolicy, MinigameWords, PolicyMemory, decide};

/// Plays `w` for `ticks` with a policy; returns the commands it sent with
/// their ticks and the hash of the whole run.
fn play_with_policy(
    w: &mut World,
    policy: MinigamePolicy,
    ticks: u64,
) -> (Vec<(u64, CoreCommand)>, String) {
    let mut memory = PolicyMemory::default();
    let mut events = Vec::new();
    let mut snap = w.snapshot();
    let mut sent = Vec::new();
    let mut id = 1;
    for tick in 1..=ticks {
        let mut commands = Vec::new();
        if let Some(v) = snap.minigame.as_ref() {
            for body in decide(policy, v, &mut memory) {
                sent.push((tick, body.clone()));
                commands.push(Command {
                    id: CommandId(id),
                    body,
                });
                id += 1;
            }
        }
        let (e, s) = w.step(&commands);
        events.extend(e);
        snap = s;
    }
    (
        sent,
        cotoroid_core::determinism_hash(&events, &snap).expect("hash"),
    )
}

fn race_to_the_finish() -> TestModule {
    // A 1 s track at rate 1; the content ends the race when the track ends.
    let cfg = Cfg {
        loops: 1,
        track_secs: 1.0,
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnTrackLoop", "mg_loop")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script(
        "mg_loop",
        vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])],
    );
    m
}

#[test]
fn a_policy_finishes_a_synthetic_race() {
    for policy in [MinigamePolicy::Hold, MinigamePolicy::Seek] {
        let m = race_to_the_finish();
        let mut w = world(&m, MinigameMode::Play);
        let _ = play_with_policy(&mut w, policy, 240);
        assert_eq!(module_of(&w), MOD_B, "{policy:?} finished the race");
        assert!(w.snapshot().minigame.is_none());
    }
}

/// A model whose only node is a dummy `node` at `at` (metres, the model's frame).
fn hook_model(name: &str, node: &str, at: [f32; 3]) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy(node, Some(0));
    n.position = at;
    m.add(n);
    m.build()
}

#[test]
fn a_turret_shot_leaves_its_gun_muzzle_turned_with_the_aim() {
    // The craft's model has the hook `GunBank0` 1 m right, 2 m ahead and 0.5 m
    // up; the bank's gun model has `bullethook0` 3 m ahead of its origin: the
    // muzzle is (1, 5, 0.5) m in the craft's frame (ADR-0049 amendment 12).
    let mut bank = bullet_bank(30, 0.3, 60.0, 3.0, 2, &[]);
    bank.fields.push(field("BankID", Value::Int(0)));
    bank.fields.push(field("Gun_Model", resref("gun_t")));
    let mut m = turret_module_with(&[], Some(bank), 0.0, &["craft_t"]);
    let (craft, craft_mdx) = hook_model("craft_t", "GunBank0", [1.0, 2.0, 0.5]);
    let (gun, gun_mdx) = hook_model("gun_t", "bullethook0", [0.0, 3.0, 0.0]);
    m.file("craft_t.mdl", craft);
    m.file("craft_t.mdx", craft_mdx);
    m.file("gun_t.mdl", gun);
    m.file("gun_t.mdx", gun_mdx);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let first_shot = |w: &mut World| {
        let _ = w.step(&[input(0, true)]);
        let _ = w.step(&[input(0, false)]);
        let v = view(w);
        let c = v.craft.position;
        let b = v.bullets.last().expect("a bullet").position;
        (
            [b.x_mm - c.x_mm, b.y_mm - c.y_mm, b.z_mm - c.z_mm],
            v.bullets.len(),
        )
    };
    // Aim ahead (+y): the shot flies along y, so its x and z are the muzzle's.
    let (d, _) = first_shot(&mut w);
    assert_eq!((d[0], d[2]), (1000, 500), "muzzle aside and up: {d:?}");
    assert!(d[1] >= 5000, "ahead of the muzzle: {d:?}");
    // Yawed 90 degrees (+y turns to -x): the muzzle turns with the aim to
    // (-5, 1, 0.5) m and the shot flies along -x.
    let _ = run(&mut w, 30);
    let _ = w.step(&[aim(0, 90_000)]);
    let (d, _) = first_shot(&mut w);
    assert_eq!(
        (d[1], d[2]),
        (1000, 500),
        "the muzzle turned with the aim: {d:?}"
    );
    assert!(d[0] <= -5000, "ahead of the turned muzzle: {d:?}");
}

/// As [`hook_model`], the node turned by the quaternion `q` (w, x, y, z).
fn hook_model_turned(name: &str, node: &str, at: [f32; 3], q: [f32; 4]) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    let mut n = SynNode::dummy(node, Some(0));
    n.position = at;
    n.orientation = q;
    m.add(n);
    m.build()
}

/// A turret module whose one player bank sits on a hook pitched below the craft's forward (the
/// sine and cosine of half the angle: the quaternion's x and w), on a gun model whose bullet hook has no turn.
fn turret_with_pitched_gun(foes: &[Foe], half_sin_cos: (f32, f32)) -> TestModule {
    let mut bank = bullet_bank(30, 0.3, 300.0, 3.0, 2, &[]);
    bank.fields.push(field("BankID", Value::Int(0)));
    bank.fields.push(field("Gun_Model", resref("gun_t")));
    let mut m = turret_module_with(foes, Some(bank), 0.0, &["craft_t"]);
    let (craft, craft_mdx) = hook_model_turned(
        "craft_t",
        "GunBank0",
        [0.5, 0.0, 0.0],
        [half_sin_cos.1, -half_sin_cos.0, 0.0, 0.0],
    );
    let (gun, gun_mdx) = hook_model("gun_t", "bullethook0", [0.0, 1.0, 0.0]);
    m.file("craft_t.mdl", craft);
    m.file("craft_t.mdx", craft_mdx);
    m.file("gun_t.mdl", gun);
    m.file("gun_t.mdx", gun_mdx);
    m
}

#[test]
fn a_turret_shot_flies_along_its_gun_s_fixed_line_not_the_aim() {
    // The hook is pitched 10 degrees down, so a shot
    // fired with the aim level goes 10 degrees down; turned with the cockpit
    // by a 90-degree yaw it goes toward -x, still 10 degrees down.
    let m = turret_with_pitched_gun(&[], (0.087_155_74, 0.996_194_7));
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let flight = |w: &mut World| {
        let _ = w.step(&[input(0, true)]);
        let _ = w.step(&[input(0, false)]);
        let a = view(w).bullets.last().expect("a bullet").position;
        let _ = w.step(&[]);
        let v = view(w);
        let b = v.bullets.last().expect("a bullet").position;
        [b.x_mm - a.x_mm, b.y_mm - a.y_mm, b.z_mm - a.z_mm]
    };
    let d = flight(&mut w);
    // tan(-10 degrees) is -0.176327.
    let slope = d[2] as f64 / d[1] as f64;
    assert!(
        (slope - -0.176_327).abs() < 0.003,
        "10 degrees down: {d:?} {slope}"
    );
    assert!(d[0].abs() <= 2, "straight ahead: {d:?}");
    let _ = run(&mut w, 30);
    let _ = w.step(&[aim(0, 90_000)]);
    let d = flight(&mut w);
    let flat = ((d[0] * d[0] + d[1] * d[1]) as f64).sqrt();
    let slope = d[2] as f64 / flat;
    assert!(
        (slope - -0.176_327).abs() < 0.004,
        "still down: {d:?} {slope}"
    );
    assert!(d[0] < 0 && d[1].abs() <= 3, "toward -x with the yaw: {d:?}");
}

#[test]
fn a_policy_hits_a_fighter_with_guns_that_do_not_follow_the_aim() {
    // The guns are 12 degrees off the aim and fixed: the policy has to aim so
    // the gun line, not the aim, meets the fighter.
    let mut e = foe("trk_e", 150.0);
    e.slots = vec![("OnDeath", "mg_end")];
    let mut m = turret_with_pitched_gun(&[e], (0.104_528_46, 0.994_521_9));
    m.script(
        "mg_end",
        vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = play_with_policy(&mut w, MinigamePolicy::Aim, 900);
    assert_eq!(module_of(&w), MOD_B, "the fighter was shot down");
}

#[test]
fn a_policy_finishes_a_synthetic_turret() {
    // The content ends the game when the last fighter dies.
    let mut e = foe("trk_e", 150.0);
    e.slots = vec![("OnDeath", "mg_end")];
    let mut m = turret_module(&[e], Some(bullet_bank(30, 0.3, 300.0, 3.0, 2, &[])), 7.0);
    m.script(
        "mg_end",
        vec![d("StartNewModule", vec![s(MOD_B), s(WP_B_IN)])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = play_with_policy(&mut w, MinigamePolicy::Aim, 600);
    assert_eq!(module_of(&w), MOD_B, "the fighter was shot down");
}

#[test]
fn the_words_and_the_policy_give_the_same_hash_for_the_same_commands() {
    let m = race_to_the_finish();
    let mut w = world(&m, MinigameMode::Play);
    let (sent, policy_hash) = play_with_policy(&mut w, MinigamePolicy::Seek, 200);
    assert!(!sent.is_empty());
    let words = MinigameWords::from_commands(sent.iter().map(|(t, c)| (*t, c)));
    let mut w = world(&m, MinigameMode::Play);
    let mut events = Vec::new();
    let mut snap = w.snapshot();
    let mut id = 1;
    for tick in 1..=200u64 {
        let commands: Vec<Command> = words
            .commands_at(tick)
            .into_iter()
            .map(|body| {
                id += 1;
                Command {
                    id: CommandId(id - 1),
                    body,
                }
            })
            .collect();
        let (e, s) = w.step(&commands);
        events.extend(e);
        snap = s;
    }
    let words_hash = cotoroid_core::determinism_hash(&events, &snap).expect("hash");
    assert_eq!(policy_hash, words_hash);
}

/// The hook node of a track model rests away from the model's origin and the
/// animation's keys are offsets from it: a craft whose layout place is the
/// origin (the Manaan and Tatooine races) starts at the rest, on its course,
/// and meets the pads standing there. Without the rest it flew 100 units
/// beside every pad and made no contact.
#[test]
fn the_hook_s_rest_position_places_the_craft_on_its_course() {
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        player_rest: [50.0, 20.0, 2.0],
        pad_x: 50.0,
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let start = view(&w).craft.position;
    assert_eq!(
        (start.x_mm, start.z_mm),
        (50_000, 2_000),
        "the craft starts at the layout's place plus the hook's rest"
    );
    assert!(
        start.y_mm >= 20_000,
        "and 20 units along, not at the origin"
    );
    // The pad stands at x 50, y 100: the craft reaches it and touches it once.
    let events = run(&mut w, 120);
    assert_eq!(ran(&events, "mg_hitf"), 1);
}

#[test]
fn a_craft_beside_the_pads_makes_no_contact() {
    // The same module with the pad 50 units to the side: nothing is touched,
    // so the test above passes because of the rest and not by accident.
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        player_rest: [50.0, 20.0, 2.0],
        pad_x: 0.0,
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let events = run(&mut w, 120);
    assert_eq!(ran(&events, "mg_hitf"), 0);
}

// ---- still pads in the view (ADR-0049 amendment 4) --------------------------

#[test]
fn a_still_pad_is_in_the_view_at_its_layout_place_plus_its_rest() {
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        pad_x: 7.0,
        pad_static_rest: Some([5.0, 0.0, 2.0]),
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(&mut m, 0.0, 0.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = run(&mut w, 10);
    let pad = view(&w)
        .followers
        .into_iter()
        .find(|f| f.index == 1)
        .expect("a still pad is drawn from the view");
    assert_eq!(
        (pad.position.x_mm, pad.position.y_mm, pad.position.z_mm),
        (12_000, 100_000, 2_000),
        "layout (7, 100, 0) plus rest (5, 0, 2)"
    );
    assert_eq!(pad.hit_points, 1);
}

#[test]
fn a_dead_still_pad_leaves_the_view() {
    let cfg = Cfg {
        pad: Some((0, 100.0)),
        pad_static_rest: Some([0.0, 0.0, 1.0]),
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    create_script(&mut m, 0.0, 0.0, vec![]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = run(&mut w, 10);
    let v = view(&w);
    assert!(
        v.followers.iter().all(|f| f.index != 1),
        "{:?}",
        v.followers
    );
    assert_eq!(v.gone, vec![1]);
}

// ---- KotOR II: the swoop race routines ---------------------------
//
// The five routines are KotOR II's, so these scripts are compiled against the
// K2 declarations of `k2_common`. Every number is observed in the original game
// (gravity 45.8, the floor, the 3D hit test, force in track axes) or a
// provisional choice named in the test.

/// `create_script`, compiled against KotOR II's declarations.
fn k2_create(m: &mut TestModule, max: f32, accel: f32, extra: Vec<St>) {
    let mut body = vec![
        d("SWMG_SetPlayerMaxSpeed", vec![E::F(max)]),
        d("SWMG_SetPlayerAccelerationPerSecond", vec![E::F(accel)]),
    ];
    body.extend(extra);
    m.k2_script("mg_create", body);
}

fn the_player() -> E {
    call("SWMG_GetPlayer", vec![])
}

/// The craft's height (micro-units) after each of `n` ticks.
fn heights(w: &mut World, n: usize) -> Vec<i64> {
    (0..n)
        .map(|_| {
            let _ = run(w, 1);
            view(w).craft.offset_micro[2]
        })
        .collect()
}

fn jump_world(speed: f32, extra: Vec<St>) -> World {
    let mut m = fixture(&Cfg::default());
    let mut body = vec![d("SWMG_SetJumpSpeed", vec![E::F(speed)])];
    body.extend(extra);
    k2_create(&mut m, 100.0, 1.0e6, body);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    w
}

#[test]
fn a_jump_rises_and_falls_under_gravity_to_the_floor() {
    let mut w = jump_world(30.0, vec![]);
    let z = heights(&mut w, 120);
    let peak = *z.iter().max().unwrap();
    // v^2 / 2g = 9.83 units; height-then-gravity at 60 Hz adds v dt / 2
    // (0.25), so the discrete peak is about 10.1.
    assert!((9_800_000..=10_200_000).contains(&peak), "{peak}");
    assert!(z.iter().all(|h| *h >= 0), "never below the track");
    assert_eq!(*z.last().unwrap(), 0, "back on the track");
    let top = z.iter().position(|h| *h == peak).unwrap();
    assert!(z[..top].windows(2).all(|p| p[0] <= p[1]), "rising");
    assert!(z[top..].windows(2).all(|p| p[0] >= p[1]), "falling");
    // About 2 v / g = 1.31 s in the air, 79 ticks from the call.
    let landed = z.iter().position(|h| *h == 0).unwrap();
    assert!((70..=90).contains(&landed), "{landed}");
}

#[test]
fn a_second_jump_in_the_air_replaces_the_velocity() {
    // At 0.5 s the craft is 9.3 units up and rising; a speed of 0 replaces
    // the velocity, so it never gets higher than that.
    let mut w = jump_world(
        30.0,
        vec![d(
            "DelayCommand",
            vec![
                E::F(0.5),
                act(vec![d("SWMG_SetJumpSpeed", vec![E::F(0.0)])]),
            ],
        )],
    );
    let z = heights(&mut w, 120);
    let peak = *z.iter().max().unwrap();
    assert!((8_800_000..=9_500_000).contains(&peak), "{peak}");
    assert_eq!(*z.last().unwrap(), 0);
}

#[test]
fn driving_goes_on_in_the_air() {
    let mut w = jump_world(30.0, vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])]);
    let before = view(&w).craft;
    let _ = w.step(&[input(1000, false)]);
    let mut up_and_across = false;
    for _ in 0..30 {
        let _ = run(&mut w, 1);
        let c = view(&w).craft;
        up_and_across |=
            c.offset_micro[2] > 1_000_000 && c.offset_micro[0] > before.offset_micro[0];
    }
    assert!(up_and_across, "steering moved the craft while it was up");
    let after = view(&w).craft;
    assert!(after.position.y_mm > before.position.y_mm, "and it went on");
}

#[test]
fn a_high_jump_passes_over_a_pad_a_low_one_does_not() {
    let run_pad = |speed: Option<f32>| {
        let cfg = Cfg {
            pad: Some((1, 100.0)),
            player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
            ..Cfg::default()
        };
        let mut m = fixture(&cfg);
        let mut body = vec![d("SWMG_SetPlayerSpeed", vec![E::F(100.0)])];
        if let Some(v) = speed {
            body.push(d("SWMG_SetJumpSpeed", vec![E::F(v)]));
        }
        k2_create(&mut m, 100.0, 1.0e6, body);
        m.script("mg_hitf", vec![scripts_common::print("pad")]);
        let mut w = world(&m, MinigameMode::Play);
        let _ = open(&mut w);
        ran(&run(&mut w, 120), "mg_hitf")
    };
    assert_eq!(run_pad(None), 1, "on the track it hits");
    assert_eq!(run_pad(Some(60.0)), 0, "high above, it does not");
}

#[test]
fn a_force_across_adds_to_the_lateral_velocity_and_the_drag_takes_it() {
    // The decay is UNKNOWN. Provisional: the force joins the lateral
    // velocity, whose own drag (`L / M` = 3 per second here) is the only
    // decay, so 30 units a second carries the craft 30 / 3 = 10 units.
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_PlayerApplyForce", vec![E::V(30.0, 0.0, 0.0)])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = run(&mut w, 60 * 5);
    let x = view(&w).craft.offset_micro[0];
    assert!((9_400_000..=10_100_000).contains(&x), "{x}");
    let again = run(&mut w, 60);
    let _ = again;
    assert_eq!(view(&w).craft.offset_micro[0], x, "it has stopped");
}

#[test]
fn a_force_up_feeds_the_jump_velocity_and_forces_add() {
    let mut a = jump_world(30.0, vec![]);
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![
            d("SWMG_PlayerApplyForce", vec![E::V(0.0, 0.0, 10.0)]),
            d("SWMG_PlayerApplyForce", vec![E::V(0.0, 0.0, 20.0)]),
        ],
    );
    let mut b = world(&m, MinigameMode::Play);
    let _ = open(&mut b);
    assert_eq!(heights(&mut a, 100), heights(&mut b, 100));
}

#[test]
fn a_force_along_the_track_is_dropped_and_counted() {
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_PlayerApplyForce", vec![E::V(0.0, 30.0, 0.0)])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let _ = run(&mut w, 10);
    let calls = &w.minigame_stats().routine_calls;
    assert_eq!(calls.get("SWMG_PlayerApplyForce:along_ignored"), Some(&1));
    assert_eq!(view(&w).craft.offset_micro, [0, 0, 0]);
}

#[test]
fn set_follower_position_keeps_a_clamped_offset_and_clears_the_velocity() {
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![
            d("SWMG_SetPlayerTunnelPos", vec![E::V(20.0, 0.0, 0.0)]),
            d("SWMG_SetPlayerTunnelNeg", vec![E::V(-20.0, 0.0, 0.0)]),
            // A velocity to be cleared, then a place beyond the bound.
            d("SWMG_PlayerApplyForce", vec![E::V(30.0, 0.0, 0.0)]),
            d("SWMG_SetFollowerPosition", vec![E::V(-50.0, 0.0, 0.0)]),
        ],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    assert_eq!(view(&w).craft.offset_micro[0], -20_000_000);
    // It stays: no velocity pushes it off, and it is not given back.
    let _ = run(&mut w, 120);
    assert_eq!(view(&w).craft.offset_micro[0], -20_000_000);
}

#[test]
fn a_follower_set_above_the_track_falls_back() {
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_SetFollowerPosition", vec![E::V(0.0, 0.0, 8.0)])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    let z = heights(&mut w, 120);
    assert!(z.iter().all(|h| (0..=8_000_000).contains(h)), "{z:?}");
    assert_eq!(*z.last().unwrap(), 0);
}

#[test]
fn the_track_position_leaves_out_the_offset() {
    let cfg = Cfg {
        player_rest: [3.0, 4.0, 5.0],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    k2_create(
        &mut m,
        0.0,
        0.0,
        vec![
            d("SWMG_SetPlayerOffset", vec![E::V(50.0, 0.0, 0.0)]),
            d(
                "SWMG_SetPlayerOffset",
                vec![call("SWMG_GetTrackPosition", vec![the_player()])],
            ),
        ],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    // The node's place at the start: the hook's rest, no x of 50.
    assert_eq!(
        view(&w).craft.offset_micro,
        [3_000_000, 4_000_000, 5_000_000]
    );
}

#[test]
fn a_destroyed_object_is_gone_at_once_without_a_death() {
    let cfg = Cfg {
        pad: Some((1, 100.0)),
        player_slots: vec![("OnCreate", "mg_create"), ("OnHitFollower", "mg_hitf")],
        ..Cfg::default()
    };
    let mut m = fixture(&cfg);
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![
            d("SWMG_SetPlayerSpeed", vec![E::F(100.0)]),
            d(
                "SWMG_DestroyMiniGameObject",
                vec![call("SWMG_GetEnemy", vec![E::I(0)])],
            ),
        ],
    );
    m.script("mg_hitf", vec![scripts_common::print("pad")]);
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    assert_eq!(
        view(&w).gone,
        vec![1],
        "gone in the call, not a frame later"
    );
    let events = run(&mut w, 120);
    assert_eq!(ran(&events, "mg_hitf"), 0, "and it hits nothing");
    assert_eq!(
        count(&events, |e| matches!(
            e,
            CoreEvent::MinigameFollowerDied { .. }
        )),
        0,
        "no death is announced"
    );
}

#[test]
fn the_player_is_not_guarded_against_destruction() {
    let mut m = fixture(&Cfg::default());
    k2_create(
        &mut m,
        100.0,
        1.0e6,
        vec![d("SWMG_DestroyMiniGameObject", vec![the_player()])],
    );
    let mut w = world(&m, MinigameMode::Play);
    let _ = open(&mut w);
    assert!(view(&w).gone.contains(&0));
    let (events, _) = w.step(&[input(0, false)]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotPlayMinigame(
                    cotoroid_protocol::MinigameRefusal::CraftDestroyed
                )),
                ..
            }
        )),
        "{events:?}"
    );
}

#[test]
fn outside_a_real_session_the_routines_are_counted_defaults() {
    let mut m = fixture(&Cfg::default());
    m.on_module_load("mg_load");
    m.k2_script(
        "mg_load",
        vec![
            d("SWMG_SetJumpSpeed", vec![E::F(30.0)]),
            d("SWMG_PlayerApplyForce", vec![E::V(1.0, 0.0, 0.0)]),
            d("SWMG_SetFollowerPosition", vec![E::V(1.0, 0.0, 0.0)]),
            d("SWMG_DestroyMiniGameObject", vec![the_player()]),
        ],
    );
    let mut w = world(&m, MinigameMode::Off);
    let _ = run(&mut w, 10);
    let defaults = &w.party().stats().routine_defaults;
    for name in [
        "SWMG_SetJumpSpeed",
        "SWMG_PlayerApplyForce",
        "SWMG_SetFollowerPosition",
        "SWMG_DestroyMiniGameObject",
    ] {
        assert_eq!(defaults.get(name), Some(&1), "{name}");
    }
}

// ---- bumping (KotOR II races; specs/minigame.md) --------

/// One rival of a bump fixture: a still craft at `x` units across.
#[derive(Clone)]
struct Rival {
    x: f32,
    radius: f32,
    trigger: bool,
    bump_damage: i32,
    /// Hit points.
    hp: i32,
    slots: Vec<(&'static str, &'static str)>,
}

impl Rival {
    fn at(x: f32) -> Self {
        Self {
            x,
            radius: 3.0,
            trigger: false,
            bump_damage: 0,
            hp: 100,
            slots: Vec::new(),
        }
    }
}

/// A race whose player (radius 3, 999 hit points, a 1 s invincibility) stands
/// still at the origin beside the given still rivals (a 1 s invincibility
/// each); no model is needed.
fn bump_fixture(
    bumping: bool,
    player_tunnel: f32,
    player_slots: &[(&'static str, &'static str)],
    rivals: &[Rival],
) -> TestModule {
    let mut m = module_a();
    let mut mg = Struct::new(0);
    mg.fields.push(field("Type", Value::Dword(1)));
    mg.fields.push(field("MovementPerSec", Value::Float(100.0)));
    mg.fields.push(field("LateralAccel", Value::Float(300.0)));
    mg.fields.push(field("UseInertia", Value::Byte(1)));
    mg.fields
        .push(field("DoBumping", Value::Byte(u8::from(bumping))));
    let mut player = follower("trk_p", 999, 3.0, 1, player_slots);
    player
        .fields
        .push(field("Invince_Period", Value::Float(1.0)));
    player
        .fields
        .push(field("TunnelXPos", Value::Float(player_tunnel)));
    player
        .fields
        .push(field("TunnelXNeg", Value::Float(player_tunnel)));
    mg.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    let mut enemies = Vec::new();
    let mut tracks: Vec<(String, [f32; 3])> = vec![("trk_p".to_owned(), [0.0; 3])];
    for (i, r) in rivals.iter().enumerate() {
        let name = format!("rv{i}");
        let mut f = follower(&name, r.hp, r.radius, 1, &r.slots);
        f.fields
            .push(field("Trigger", Value::Byte(u8::from(r.trigger))));
        f.fields
            .push(field("Bump_Damage", Value::Int(r.bump_damage)));
        f.fields.push(field("Invince_Period", Value::Float(1.0)));
        enemies.push(f);
        tracks.push((name, [r.x, 0.0, 0.0]));
    }
    mg.fields.push(field("Enemies", Value::List(enemies)));
    mg.fields.push(field("Obstacles", Value::List(Vec::new())));
    m.set(&are_file(), "MiniGame", Value::Struct(Box::new(mg)));
    let named: Vec<(&str, [f32; 3])> = tracks.iter().map(|(n, p)| (n.as_str(), *p)).collect();
    let lyt = lyt_of(&m, &named, &[]);
    m.file(&format!("{SYNTHETIC_AREA}.lyt"), lyt);
    m.script("mg_create", vec![]);
    m
}

fn rival_view(w: &World, index: u16) -> cotoroid_protocol::FollowerView {
    view(w)
        .followers
        .into_iter()
        .find(|f| f.index == index)
        .expect("the rival is alive")
}

/// Opens the session and steps once more, so the first bump step has run.
fn bump_step(m: &TestModule, ticks: u64) -> (World, Vec<CoreEvent>) {
    let mut w = world(m, MinigameMode::Play);
    let mut events = open(&mut w);
    events.extend(run(&mut w, ticks));
    (w, events)
}

#[test]
fn a_touch_pushes_the_player_alone_to_the_radii_and_1_1_units_swoop() {
    let m = bump_fixture(true, 0.0, &[], &[Rival::at(4.0)]);
    let (w, _) = bump_step(&m, 1);
    let v = view(&w);
    // 3 + 3 + 1.1 = 7.1 from the rival, which stays where its track has it.
    assert_eq!(v.craft.offset_micro, [-3_100_000, 0, 0]);
    assert_eq!(v.craft.position.x_mm, -3_100);
    assert_eq!(rival_view(&w, 1).position.x_mm, 4_000);
    // Apart now: nothing more happens on the next steps.
    let (w2, _) = bump_step(&m, 20);
    assert_eq!(view(&w2).craft.offset_micro, [-3_100_000, 0, 0]);
}

#[test]
fn rivals_do_not_bump_each_other_swoop() {
    let rival = Rival {
        bump_damage: 30,
        slots: vec![("OnHitFollower", "mg_rival_hit")],
        ..Rival::at(50.0)
    };
    let other = Rival {
        x: 51.0,
        ..rival.clone()
    };
    let mut m = bump_fixture(true, 0.0, &[], &[rival, other]);
    m.script("mg_rival_hit", vec![scripts_common::print("rival")]);
    let (w, events) = bump_step(&m, 70);
    for (i, x) in [(1, 50_000), (2, 51_000)] {
        assert_eq!(rival_view(&w, i).position.x_mm, x);
        assert_eq!(rival_view(&w, i).hit_points, 100);
    }
    assert_eq!(ran(&events, "mg_rival_hit"), 0);
}

#[test]
fn simultaneous_touches_average_their_pushes_swoop() {
    // Two rivals on one spot, radius 0: each alone moves the player 2.1 (to
    // 0 + 3 + 1.1 = 4.1 from x = 2); the sum would be 4.2.
    let r = Rival {
        radius: 0.0,
        ..Rival::at(2.0)
    };
    let m = bump_fixture(true, 0.0, &[], &[r.clone(), r]);
    let (w, _) = bump_step(&m, 1);
    assert_eq!(view(&w).craft.offset_micro, [-2_100_000, 0, 0]);
}

#[test]
fn a_push_is_clamped_to_the_tunnel_swoop() {
    let m = bump_fixture(true, 2.0, &[], &[Rival::at(4.0)]);
    let (w, _) = bump_step(&m, 1);
    assert_eq!(view(&w).craft.offset_micro, [-2_000_000, 0, 0]);
}

#[test]
fn a_hit_is_taken_once_per_two_periods_and_pauses_the_speed_swoop() {
    // The player is pinned beside the rival: they keep touching every step.
    let rival = |bump_damage| Rival {
        bump_damage,
        ..Rival::at(1.0)
    };
    let race = |bumping: bool, bump_damage: i32, ticks: u64| {
        let mut m = bump_fixture(
            bumping,
            0.001,
            &[("OnCreate", "mg_create")],
            &[rival(bump_damage)],
        );
        create_script(&mut m, 1000.0, 60.0, vec![]);
        let (w, _) = bump_step(&m, ticks);
        (view(&w).craft.hit_points, view(&w).craft.speed_milli)
    };
    let (hp_hit, speed_hit) = race(true, 30, 30);
    let (hp_zero, speed_zero) = race(true, 0, 30);
    let (_, speed_free) = race(false, 30, 30);
    assert_eq!(hp_hit, 969, "one hit in 30 ticks of touching");
    assert_eq!(hp_zero, 999);
    assert_eq!(speed_free - speed_hit, 1_000, "one step of approach paused");
    assert_eq!(speed_zero, speed_hit, "a hit of 0 pauses it too");
    // The period is 1 s and the player's timer runs two of them.
    assert_eq!(race(true, 30, 110).0, 969);
    assert_eq!(race(true, 30, 130).0, 939);
}

#[test]
fn the_player_takes_the_greatest_damage_and_rivals_take_the_players_swoop() {
    let rival = |x, bump_damage| Rival {
        bump_damage,
        slots: vec![("OnDamage", "mg_rival_dmg")],
        ..Rival::at(x)
    };
    let mut m = bump_fixture(true, 0.001, &[], &[rival(1.0, 10), rival(-1.0, 25)]);
    m.script("mg_rival_dmg", vec![d("SWMG_OnDamage", vec![])]);
    let (w, events) = bump_step(&m, 30);
    assert_eq!(view(&w).craft.hit_points, 974, "25, not 35");
    // The player's own `Bump_Damage` is 0: the hit is taken all the same.
    assert_eq!(ran(&events, "mg_rival_dmg"), 2, "once each");
    for i in [1, 2] {
        assert_eq!(rival_view(&w, i).hit_points, 100);
    }
}

#[test]
fn a_damage_script_runs_instead_of_the_native_reduction_swoop() {
    let rival = |x| Rival {
        bump_damage: 30,
        ..Rival::at(x)
    };
    // A script that never calls SWMG_OnDamage: the hit points stay.
    let mut m = bump_fixture(true, 0.001, &[("OnDamage", "mg_dmg")], &[rival(1.0)]);
    m.script("mg_dmg", vec![scripts_common::print("hurt")]);
    let (w, events) = bump_step(&m, 30);
    assert_eq!(ran(&events, "mg_dmg"), 1, "once, then the timer runs");
    assert_eq!(view(&w).craft.hit_points, 999);
    // One that does: it applies the change once.
    let mut m = bump_fixture(true, 0.001, &[("OnDamage", "mg_dmg")], &[rival(1.0)]);
    m.script("mg_dmg", vec![d("SWMG_OnDamage", vec![])]);
    let (w, events) = bump_step(&m, 30);
    assert_eq!(ran(&events, "mg_dmg"), 1);
    assert_eq!(view(&w).craft.hit_points, 969);
}

#[test]
fn a_trigger_gets_its_hit_script_but_no_push_or_damage_and_nothing_runs_twice_swoop() {
    let trigger = Rival {
        trigger: true,
        bump_damage: 30,
        slots: vec![("OnHitFollower", "mg_rival_hit")],
        ..Rival::at(4.0)
    };
    let mut m = bump_fixture(true, 0.0, &[("OnHitFollower", "mg_hitf")], &[trigger]);
    m.script("mg_hitf", vec![scripts_common::print("player")]);
    m.script("mg_rival_hit", vec![scripts_common::print("rival")]);
    let (w, events) = bump_step(&m, 30);
    assert_eq!(ran(&events, "mg_hitf"), 1, "the player's script runs once");
    assert_eq!(ran(&events, "mg_rival_hit"), 1, "and the trigger's once");
    let t = rival_view(&w, 1);
    assert_eq!(t.position.x_mm, 4_000, "the trigger is not pushed");
    assert_eq!(
        view(&w).craft.offset_micro,
        [0, 0, 0],
        "nor is the craft that touches it"
    );
    assert_eq!(t.hit_points, 100, "and takes no damage");
}

#[test]
fn a_rival_runs_its_hit_script_when_the_touch_begins_swoop() {
    let rival = Rival {
        slots: vec![("OnHitFollower", "mg_rival_hit")],
        ..Rival::at(4.0)
    };
    let mut m = bump_fixture(true, 0.0, &[], &[rival]);
    m.script("mg_rival_hit", vec![scripts_common::print("rival")]);
    let (_, events) = bump_step(&m, 30);
    assert_eq!(ran(&events, "mg_rival_hit"), 1);
}

#[test]
fn with_bumping_off_nothing_is_pushed_hurt_or_run_swoop() {
    let rival = Rival {
        bump_damage: 30,
        slots: vec![("OnHitFollower", "mg_rival_hit")],
        ..Rival::at(4.0)
    };
    let mut m = bump_fixture(false, 0.0, &[("OnHitFollower", "mg_hitf")], &[rival]);
    m.script("mg_hitf", vec![scripts_common::print("player")]);
    m.script("mg_rival_hit", vec![scripts_common::print("rival")]);
    let (w, events) = bump_step(&m, 30);
    let v = view(&w);
    assert_eq!(v.craft.offset_micro, [0, 0, 0]);
    assert_eq!(v.craft.hit_points, 999);
    assert_eq!(rival_view(&w, 1).position.x_mm, 4_000);
    assert_eq!(ran(&events, "mg_hitf"), 1, "the contact is as it was");
    assert_eq!(ran(&events, "mg_rival_hit"), 0);
}

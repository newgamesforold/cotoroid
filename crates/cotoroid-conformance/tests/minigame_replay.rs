// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigames are replayable (ADR-0049 decision 8): a run is its seed,
//! the mode word and its commands. A synthetic race and a synthetic turret
//! (hand-built areas, track models and layouts; no scripts, no game content)
//! are played by hand, through the packaged driver harness, and again from the
//! words the policy sent. All three give the same hash. A different seed
//! changes only a run that draws.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::minigame::MinigameMode;
use cotoroid_core::minigame::play::policy::{MinigamePolicy, MinigameWords, PolicyMemory, decide};
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{DialoguePlan, ScheduledCommand, number_commands, run_with_dialogue_driven};
use cotoroid_core::{LoadOptions, World, determinism_hash, load_module_with};
use cotoroid_formats::gff::{Field, Gff, ResRef, Struct, Value};
use cotoroid_formats::lyt::{LineEnding, Lyt, LytRoom};
use cotoroid_formats::mdl::synthetic::{SynAnimation, SynController, SyntheticModel};
use cotoroid_formats::mdl::{CONTROLLER_ORIENTATION, CONTROLLER_POSITION};
use cotoroid_protocol::{Command, CommandId, CoreCommand};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

/// The synthetic declaration file every script engine needs to load.
const NSS: &[u8] = include_bytes!("../../cotoroid-core/tests/fixtures/synthetic_world.nss");

const TICKS: u64 = 400;

fn field(label: &str, value: Value) -> Field {
    Field {
        label: label.to_owned(),
        value,
    }
}

fn follower(track: &str, hp: i32, radius: f32) -> Struct {
    let mut f = Struct::new(0);
    f.fields
        .push(field("Track", Value::ResRef(ResRef::new(track))));
    f.fields.push(field("Hit_Points", Value::Int(hp)));
    f.fields.push(field("Max_HPs", Value::Int(hp)));
    f.fields.push(field("Sphere_Radius", Value::Float(radius)));
    f.fields.push(field("Num_Loops", Value::Int(1)));
    f
}

fn track_model(name: &str, end: [f32; 3], q: [f32; 4]) -> Vec<u8> {
    let mut m = SyntheticModel::new(name);
    m.animations.push(SynAnimation {
        name: "track".to_owned(),
        length: 48.0,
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
                        times: vec![0.0, 48.0],
                        values: vec![0.0, 0.0, 0.0, end[0], end[1], end[2]],
                    },
                    SynController {
                        type_id: CONTROLLER_ORIENTATION,
                        column_count: 4,
                        times: vec![0.0, 48.0],
                        values: vec![q[0], q[1], q[2], q[3], q[0], q[1], q[2], q[3]],
                    },
                ],
            ),
        ],
    });
    m.build().0
}

fn bank(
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
    let mut b = Struct::new(0);
    b.fields
        .push(field("Bullet", Value::Struct(Box::new(bullet))));
    for (label, v) in extra {
        b.fields.push(field(label, Value::Float(*v)));
    }
    b
}

type Files = BTreeMap<String, Vec<u8>>;

fn set(files: &mut Files, file: &str, label: &str, value: Value) {
    let mut g = Gff::parse(files.get(file).expect("file")).expect("gff");
    if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == label) {
        f.value = value;
    } else {
        g.root.push(label, value);
    }
    files.insert(file.to_owned(), g.to_bytes().expect("bytes"));
}

fn layout(files: &mut Files, tracks: &[(&str, [f32; 3])]) {
    let name = format!("{SYNTHETIC_AREA}.lyt");
    let (mut lyt, _) = Lyt::parse(files.get(&name).expect("lyt")).expect("parses");
    lyt.tracks = tracks
        .iter()
        .map(|(n, p)| LytRoom {
            name: (*n).to_owned(),
            position: *p,
        })
        .collect();
    files.insert(name, lyt.to_bytes(LineEnding::Lf).expect("writes"));
}

fn base() -> Files {
    let mut files: Files = synthetic::module_files().into_iter().collect();
    files.insert("nwscript.nss".into(), NSS.to_vec());
    files
}

/// A race: a pad 100 units ahead, the craft heading for a speed of 100.
fn race_files() -> Files {
    let mut files = base();
    let mut mg = Struct::new(0);
    mg.fields.push(field("Type", Value::Dword(1)));
    mg.fields.push(field("MovementPerSec", Value::Float(100.0)));
    mg.fields.push(field("LateralAccel", Value::Float(300.0)));
    mg.fields.push(field("UseInertia", Value::Byte(1)));
    let mut player = follower("trk_p", 999, 3.0);
    player
        .fields
        .push(field("Maximum_Speed", Value::Float(100.0)));
    player.fields.push(field("Accel_Secs", Value::Float(50.0)));
    mg.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    let mut pad = follower("trk_pad", 1, 3.0);
    pad.fields.push(field("Trigger", Value::Byte(1)));
    mg.fields.push(field("Enemies", Value::List(vec![pad])));
    mg.fields.push(field("Obstacles", Value::List(Vec::new())));
    set(
        &mut files,
        &format!("{SYNTHETIC_AREA}.are"),
        "MiniGame",
        Value::Struct(Box::new(mg)),
    );
    files.insert(
        "trk_p.mdl".into(),
        track_model("trk_p", [0.0, 4800.0, 0.0], [0.0, 0.0, 0.0, 1.0]),
    );
    files.insert(
        "trk_pad.mdl".into(),
        track_model("trk_pad", [0.0; 3], [0.0, 0.0, 0.0, 1.0]),
    );
    layout(
        &mut files,
        &[("trk_p", [0.0; 3]), ("trk_pad", [0.0, 100.0, 0.0])],
    );
    files
}

/// A turret: one fighter that faces the craft and fires, one that does not.
fn turret_files(inaccuracy: f32) -> Files {
    let mut files = base();
    let mut mg = Struct::new(0);
    mg.fields.push(field("Type", Value::Dword(2)));
    mg.fields.push(field("MovementPerSec", Value::Float(100.0)));
    mg.fields.push(field("LateralAccel", Value::Float(1200.0)));
    let mut player = follower("trk_p", 3000, 40.0);
    for (label, v) in [("TunnelXPos", 45.0), ("TunnelXNeg", 2.0)] {
        player.fields.push(field(label, Value::Float(v)));
    }
    player
        .fields
        .push(field("TunnelInfinite", Value::Vector([0.0, 0.0, 1.0])));
    player.fields.push(field(
        "Gun_Banks",
        Value::List(vec![bank(30, 0.3, 300.0, 3.0, 2, &[])]),
    ));
    mg.fields
        .push(field("Player", Value::Struct(Box::new(player))));
    let mut shooter = follower("trk_a", 90, 20.0);
    shooter.fields.push(field(
        "Gun_Banks",
        Value::List(vec![bank(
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
        )]),
    ));
    let target = follower("trk_b", 90, 20.0);
    mg.fields
        .push(field("Enemies", Value::List(vec![shooter, target])));
    mg.fields.push(field("Obstacles", Value::List(Vec::new())));
    set(
        &mut files,
        &format!("{SYNTHETIC_AREA}.are"),
        "MiniGame",
        Value::Struct(Box::new(mg)),
    );
    files.insert(
        "trk_p.mdl".into(),
        track_model("trk_p", [0.0; 3], [0.0, 0.0, 0.0, 1.0]),
    );
    files.insert(
        "trk_a.mdl".into(),
        track_model("trk_a", [0.0; 3], [0.0, 0.0, 1.0, 0.0]),
    );
    files.insert(
        "trk_b.mdl".into(),
        track_model("trk_b", [0.0; 3], [0.0, 0.0, 0.0, 1.0]),
    );
    layout(
        &mut files,
        &[
            ("trk_p", [0.0; 3]),
            ("trk_a", [0.0, 150.0, 0.0]),
            ("trk_b", [40.0, 250.0, 10.0]),
        ],
    );
    files
}

fn world(files: &Files, seed: u64) -> World {
    let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
    for (name, bytes) in files {
        p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
    }
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
    let manager = ResourceManager::from_layers(layers).expect("stack");
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..ScriptConfig::default()
        },
    };
    let mut w = load_module_with(&manager, SYNTHETIC_MODULE, seed, &options)
        .expect("loads")
        .world;
    w.set_minigame_stand_in(MinigameMode::Play);
    w
}

/// Played by hand: the policy decides from the snapshot after each tick, ids
/// numbered in the order sent.
fn by_hand(w: &mut World, policy: MinigamePolicy) -> String {
    let mut memory = PolicyMemory::default();
    let mut events = Vec::new();
    let mut snapshot = w.snapshot();
    let mut next_id = 1;
    for _ in 1..=TICKS {
        let mut commands = Vec::new();
        if let Some(view) = snapshot.minigame.as_ref() {
            for body in decide(policy, view, &mut memory) {
                commands.push(Command::new(CommandId(next_id), body));
                next_id += 1;
            }
        }
        let (e, s) = w.step(&commands);
        events.extend(e);
        snapshot = s;
    }
    determinism_hash(&events, &snapshot).expect("hash")
}

fn packaged(w: World, policy: MinigamePolicy) -> (String, Vec<ScheduledCommand>) {
    let mut memory = PolicyMemory::default();
    let mut driver = move |_: u64, _: &World, snapshot: &cotoroid_protocol::WorldSnapshot| {
        snapshot
            .minigame
            .as_ref()
            .map(|view| decide(policy, view, &mut memory))
            .unwrap_or_default()
    };
    let run = run_with_dialogue_driven(w, &[], TICKS, &DialoguePlan::default(), 1, &mut driver)
        .expect("runs");
    (run.report.hash, run.driven)
}

/// The commands a policy sent, written as words and run again as a plain
/// script.
fn from_words(w: World, driven: &[ScheduledCommand]) -> String {
    let words = MinigameWords::from_commands(driven.iter().map(|c| (c.tick, &c.command)));
    let mut script: Vec<ScheduledCommand> = Vec::new();
    for tick in 1..=TICKS {
        for command in words.commands_at(tick) {
            script.push(ScheduledCommand {
                tick,
                id: CommandId(0),
                command,
            });
        }
    }
    number_commands(&mut script, 1);
    cotoroid_core::run_scheduled(w, &script, TICKS)
        .expect("runs")
        .hash
}

fn check(files: &Files, policy: MinigamePolicy) {
    let mut manual_world = world(files, 7);
    let manual = by_hand(&mut manual_world, policy);
    let (harness, driven) = packaged(world(files, 7), policy);
    assert_eq!(manual, harness, "by hand and through the harness");
    assert!(
        driven.iter().any(|c| matches!(
            c.command,
            CoreCommand::MinigameInput { .. } | CoreCommand::MinigameAim { .. }
        )),
        "the policy sent commands: the session opened"
    );
    assert_eq!(from_words(world(files, 7), &driven), harness, "from words");
}

#[test]
fn race_replay_is_independent_of_how_it_is_driven() {
    check(&race_files(), MinigamePolicy::Seek);
    check(&race_files(), MinigamePolicy::Hold);
}

#[test]
fn turret_replay_is_independent_of_how_it_is_driven() {
    check(&turret_files(0.0), MinigamePolicy::Aim);
    check(&turret_files(0.05), MinigamePolicy::Aim);
}

#[test]
fn a_different_seed_changes_only_a_run_that_draws() {
    let hash = |files: &Files, seed: u64, policy| packaged(world(files, seed), policy).0;
    // The race draws nothing.
    let race = race_files();
    assert_eq!(
        hash(&race, 1, MinigamePolicy::Hold),
        hash(&race, 2, MinigamePolicy::Hold)
    );
    // A turret without inaccuracy draws nothing; with it, the seed matters.
    let steady = turret_files(0.0);
    assert_eq!(
        hash(&steady, 1, MinigamePolicy::Aim),
        hash(&steady, 2, MinigamePolicy::Aim)
    );
    // With no input the fighter's shots are still in flight at the end, so
    // their positions show the deviation the seed drew.
    let idle = |files: &Files, seed| {
        cotoroid_core::run_scheduled(world(files, seed), &[], TICKS)
            .expect("runs")
            .hash
    };
    let shaky = turret_files(0.05);
    assert_ne!(idle(&shaky, 1), idle(&shaky, 2));
    assert_eq!(idle(&steady, 1), idle(&steady, 2));
}

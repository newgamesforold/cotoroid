// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;

use cotoroid_content::plot::PlotGraph;
use cotoroid_core::World;
use cotoroid_core::module::ReadRecord;
use cotoroid_playtest::{
    Decision, DecisionReason, EntityBinder, FP_PROFILE, FP_START_MODULE_RESOURCES,
    FP_WORLD_CONTENT, GoalInfo, Observation, POLICY_VERSION, PlaytestError, PlaytestReplayer,
    PlaytestRunner, Policy, RECORDING_FORMAT_VERSION, RecordingHeader, RecordingWriter,
    ScenarioConfig, TerminalOutcome, content_fingerprints, dense_diagnose_divergence,
    load_recorded_checkpoints, load_recording_header, resource_reads_digest, validate_run_name,
    verify_content_fingerprints,
};
use cotoroid_protocol::{
    AreaAudioView, CoreCommand, EntityDescriptor, EntityId, EntityKind, Facing, ModuleView,
    PROTOCOL_VERSION, Position, WalkmeshView,
};

struct ScriptedPolicy {
    commands: Vec<Option<CoreCommand>>,
    step: usize,
}

impl ScriptedPolicy {
    fn new(commands: Vec<Option<CoreCommand>>) -> Self {
        Self { commands, step: 0 }
    }
}

impl Policy for ScriptedPolicy {
    fn name(&self) -> &'static str {
        POLICY_VERSION
    }

    fn decide(&mut self, _obs: &Observation<'_>) -> Decision {
        let cmd = if self.step < self.commands.len() {
            let c = self.commands[self.step].clone();
            self.step += 1;
            c
        } else {
            None
        };

        Decision {
            queries: Vec::new(),
            commands: cmd.into_iter().collect(),
            reasons: vec![DecisionReason {
                code: "scripted".to_string(),
                explanation: "test command".to_string(),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: None,
        }
    }
}

#[test]
fn scripted_synthetic_run_records_and_replays_exactly() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("test_run_01");

    let world = World::synthetic(42);
    let graph = PlotGraph::new("synthetic");
    let scenario = ScenarioConfig::synthetic(100);

    let header = RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 42,
        content_fingerprints: BTreeMap::new(),
    };

    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let mut runner = PlaytestRunner::new(world, scenario, &graph);

    let commands = vec![
        Some(CoreCommand::Wait),
        None,
        Some(CoreCommand::Wait),
        None,
        Some(CoreCommand::Wait),
    ];
    let mut policy = ScriptedPolicy::new(commands);

    let report = runner.run(&mut policy, Some(&mut writer)).expect("run");
    assert_eq!(report.outcome, TerminalOutcome::TickLimit);

    // Now replay using a fresh synthetic world with the same seed
    let replay_world = World::synthetic(42);
    let mut replayer = PlaytestReplayer::open(&run_dir, replay_world).expect("replayer open");
    let replay_report = replayer.replay().expect("replay");
    assert!(replay_report.completed);
    assert_eq!(
        replay_report.checkpoints_recorded,
        report.checkpoints_recorded
    );
}

#[test]
fn sparse_checkpoint_schedule_includes_required_ticks_without_duplicates() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("test_schedule");

    let world = World::synthetic(123);
    let graph = PlotGraph::new("synthetic");
    let scenario = ScenarioConfig {
        checkpoint_interval: 10,
        max_ticks: 35,
        ..ScenarioConfig::synthetic(35)
    };

    let header = RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 123,
        content_fingerprints: BTreeMap::new(),
    };

    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let mut runner = PlaytestRunner::new(world, scenario, &graph);

    let mut cmds = vec![None; 35];
    cmds[5] = Some(CoreCommand::CancelPartySelection); // command submitted at tick 5 (stepped, finishes at tick 6)
    cmds[10] = Some(CoreCommand::CancelPartySelection); // command submitted at tick 10 (stepped, finishes at tick 11)
    cmds[25] = Some(CoreCommand::CancelPartySelection); // command submitted at tick 25 (stepped, finishes at tick 26)

    let mut policy = ScriptedPolicy::new(cmds);
    runner.run(&mut policy, Some(&mut writer)).expect("run");

    let checks = load_recorded_checkpoints(&run_dir.join("checks.jsonl")).expect("load checks");
    assert!(!checks.is_empty());

    let ticks: Vec<u64> = checks.iter().map(|c| c.tick).collect();
    assert_eq!(ticks[0], 0, "first checkpoint must be tick 0");
    assert_eq!(
        *ticks.last().unwrap(),
        35,
        "last checkpoint must be final tick"
    );
    assert_eq!(ticks, vec![0, 6, 10, 11, 20, 26, 30, 35]);

    // Strictly ascending (no duplicates)
    for i in 1..ticks.len() {
        assert!(
            ticks[i] > ticks[i - 1],
            "checkpoint ticks must be strictly ascending: {:?}",
            ticks
        );
    }
}

#[test]
fn event_reordering_and_snapshot_tampering_triggers_divergence() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("test_tamper");

    let world = World::synthetic(7);
    let graph = PlotGraph::new("synthetic");
    let scenario = ScenarioConfig::synthetic(20);

    let header = RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 7,
        content_fingerprints: BTreeMap::new(),
    };

    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let mut runner = PlaytestRunner::new(world, scenario, &graph);
    let mut policy = ScriptedPolicy::new(vec![Some(CoreCommand::Wait); 20]);
    runner.run(&mut policy, Some(&mut writer)).expect("run");

    // Tamper with checks.jsonl: corrupt the digest of the last checkpoint
    let checks_path = run_dir.join("checks.jsonl");
    let mut checks = load_recorded_checkpoints(&checks_path).expect("load");
    checks.last_mut().unwrap().digest =
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_string();

    let mut file = File::create(&checks_path).expect("truncate");
    for c in &checks {
        let json = serde_json::to_string(c).unwrap();
        writeln!(file, "{json}").unwrap();
    }

    let replay_world = World::synthetic(7);
    let mut replayer = PlaytestReplayer::open(&run_dir, replay_world).expect("replayer open");
    let err = replayer
        .replay()
        .expect_err("tampered digest must fail replay");
    match err {
        PlaytestError::ReplayMismatch { .. } => {}
        other => panic!("expected ReplayMismatch, got {other:?}"),
    }
}

#[test]
fn dense_diagnosis_finds_deliberately_injected_divergent_tick() {
    let divergent_tick = 17;

    let baseline = |t: u64| {
        let mut snap = World::synthetic(1).snapshot();
        snap.tick = cotoroid_protocol::Tick(t);
        (vec![], snap)
    };

    let candidate = |t: u64| {
        let mut snap = World::synthetic(1).snapshot();
        snap.tick = cotoroid_protocol::Tick(t);
        if t >= divergent_tick {
            snap.entities[0].position = Position::new(999, 999, 0);
        }
        (vec![], snap)
    };

    let found = dense_diagnose_divergence(baseline, candidate, (0, 30));
    assert_eq!(found, Some(divergent_tick));
}

#[test]
fn incompatible_headers_and_invalid_names_are_rejected() {
    // 1. Name validation
    assert!(validate_run_name("opening-01").is_ok());
    assert!(validate_run_name("test_run_123").is_ok());
    assert!(validate_run_name("").is_err());
    assert!(validate_run_name("a/b").is_err());
    assert!(validate_run_name("a\\b").is_err());
    assert!(validate_run_name("a.b").is_err());
    assert!(validate_run_name("/c/opening").is_err());
    assert!(validate_run_name("CON").is_err());
    assert!(validate_run_name("con").is_err());
    assert!(validate_run_name("prn").is_err());
    assert!(validate_run_name("nul").is_err());
    assert!(validate_run_name("COM1").is_err());
    assert!(validate_run_name(&"x".repeat(65)).is_err());

    // 2. Header compatibility
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("bad_header");
    std::fs::create_dir_all(&run_dir).unwrap();

    let mut header = RecordingHeader {
        format_version: 999, // unsupported format
        build_commit: "abc".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: ScenarioConfig::synthetic(10),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 0,
        content_fingerprints: BTreeMap::new(),
    };
    std::fs::write(
        run_dir.join("header.json"),
        serde_json::to_string(&header).unwrap(),
    )
    .unwrap();

    let err = load_recording_header(&run_dir).expect_err("should reject incompatible format");
    assert!(matches!(err, PlaytestError::IncompatibleHeader(_)));

    header.format_version = RECORDING_FORMAT_VERSION;
    header.protocol_version = 999; // unsupported protocol
    std::fs::write(
        run_dir.join("header.json"),
        serde_json::to_string(&header).unwrap(),
    )
    .unwrap();

    let err = load_recording_header(&run_dir).expect_err("should reject incompatible protocol");
    assert!(matches!(err, PlaytestError::IncompatibleHeader(_)));
}

#[test]
fn duplicate_tags_templates_generations_refresh_bindings() {
    let mut binder = EntityBinder::new();
    let mut graph = PlotGraph::new("synthetic");

    let node_placed = graph.node(cotoroid_content::plot::NodeKind::Object, "obj:m01/door#0");
    graph.set_attr(node_placed, "kind", "door");

    let node_unplaced = graph.node(
        cotoroid_content::plot::NodeKind::Template,
        "template:soldier",
    );
    graph.set_attr(node_unplaced, "kind", "creature");
    graph.set_attr(node_unplaced, "template", "soldier");

    let module = ModuleView {
        module: "m01".to_string(),
        area: "a".to_string(),
        rooms: Vec::new(),
        player: EntityId::new(0, 0),
        entry: Position::new(0, 0, 0),
        entry_facing: Facing(0),
        entities: vec![
            EntityDescriptor {
                id: EntityId::new(10, 0),
                kind: EntityKind::Door,
                tag: Some("door_tag".to_string()),
                template: None,
                model: None,
                head: None,
                git_index: Some(0),
                sound_audio: None,
            },
            EntityDescriptor {
                id: EntityId::new(5, 2), // duplicate template, generation 2
                kind: EntityKind::Creature,
                tag: Some("guard".to_string()),
                template: Some("soldier".to_string()),
                model: None,
                head: None,
                git_index: None,
                sound_audio: None,
            },
            EntityDescriptor {
                id: EntityId::new(5, 1), // duplicate template, generation 1 (should sort before gen 2)
                kind: EntityKind::Creature,
                tag: Some("guard".to_string()),
                template: Some("soldier".to_string()),
                model: None,
                head: None,
                git_index: None,
                sound_audio: None,
            },
        ],
        walkmesh: WalkmeshView {
            vertices: Vec::new(),
            faces: Vec::new(),
        },
        polygons: Vec::new(),
        cameras: Vec::new(),
        audio: AreaAudioView::default(),
        lighting: cotoroid_protocol::AreaLightingView::default(),
    };

    binder.refresh(&module);

    // 1. Placed object resolves by git_index
    let bound_placed = binder.resolve_node(&graph, node_placed, &module);
    assert_eq!(bound_placed, vec![EntityId::new(10, 0)]);

    // 2. Unplaced template resolves duplicates sorted by full EntityId (index, then generation)
    let bound_unplaced = binder.resolve_node(&graph, node_unplaced, &module);
    assert_eq!(
        bound_unplaced,
        vec![EntityId::new(5, 1), EntityId::new(5, 2)]
    );
}

fn synthetic_header(
    scenario: &ScenarioConfig,
    seed: u64,
    content_fingerprints: BTreeMap<String, String>,
) -> RecordingHeader {
    RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed,
        content_fingerprints,
    }
}

fn read_record(key: &str, sha: Option<&str>) -> ReadRecord {
    ReadRecord {
        key: key.to_string(),
        provider: sha.map(|_| "provider-a".to_string()),
        layer: sha.map(|_| 3),
        size: sha.map(|_| 10),
        sha256: sha.map(str::to_string),
        shadowed: Vec::new(),
    }
}

fn checkpoint_ticks(run_dir: &std::path::Path) -> Vec<u64> {
    load_recorded_checkpoints(&run_dir.join("checks.jsonl"))
        .expect("load checks")
        .iter()
        .map(|c| c.tick)
        .collect()
}

/// A policy that changes its goal on every tick and never sends a command.
struct GoalChangingPolicy {
    n: u64,
}

impl Policy for GoalChangingPolicy {
    fn name(&self) -> &'static str {
        POLICY_VERSION
    }

    fn decide(&mut self, _obs: &Observation<'_>) -> Decision {
        self.n += 1;
        Decision {
            goal: Some(GoalInfo {
                kind: "test".to_string(),
                target_node: None,
                entity_id: None,
                summary: format!("goal {}", self.n),
            }),
            ..Decision::default()
        }
    }
}

#[test]
fn decision_change_without_a_command_writes_no_extra_checkpoint() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("goal_only");
    let scenario = ScenarioConfig {
        checkpoint_interval: 10,
        ..ScenarioConfig::synthetic(35)
    };
    let header = synthetic_header(&scenario, 5, BTreeMap::new());
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(5), scenario, &graph);
    let report = runner
        .run(&mut GoalChangingPolicy { n: 0 }, Some(&mut writer))
        .expect("run");

    // A goal change on every tick is recorded as a decision ...
    assert_eq!(report.decisions_made, 35);
    assert_eq!(report.commands_sent, 0);
    // ... but forces no checkpoint: tick 0, the interval and the final tick.
    assert_eq!(checkpoint_ticks(&run_dir), vec![0, 10, 20, 30, 35]);
}

#[test]
fn waiting_forces_no_checkpoint_but_a_state_changing_command_does() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("wait_vs_command");
    let scenario = ScenarioConfig {
        checkpoint_interval: 10,
        ..ScenarioConfig::synthetic(25)
    };
    let header = synthetic_header(&scenario, 6, BTreeMap::new());
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(6), scenario, &graph);

    let mut cmds = vec![Some(CoreCommand::Wait); 25];
    cmds[3] = Some(CoreCommand::CancelPartySelection);
    let mut policy = ScriptedPolicy::new(cmds);
    let report = runner.run(&mut policy, Some(&mut writer)).expect("run");
    assert_eq!(
        report.commands_sent, 1,
        "a Wait is neither submitted nor recorded; the real command is"
    );

    // 24 waits add nothing; the command stepped at tick 3 ends at tick 4.
    assert_eq!(checkpoint_ticks(&run_dir), vec![0, 4, 10, 20, 25]);

    // Replay still verifies the chained digest at each of them.
    let mut replayer = PlaytestReplayer::open(&run_dir, World::synthetic(6)).expect("open");
    let replay = replayer.replay().expect("replay");
    assert_eq!(replay.checkpoints_recorded, 5);
    assert_eq!(replay.final_tick, 25);
}

#[test]
fn tampering_with_a_command_tick_checkpoint_fails_replay() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("tamper_command_tick");
    let scenario = ScenarioConfig {
        checkpoint_interval: 10,
        ..ScenarioConfig::synthetic(25)
    };
    let header = synthetic_header(&scenario, 8, BTreeMap::new());
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(8), scenario, &graph);
    let mut cmds = vec![None; 25];
    cmds[3] = Some(CoreCommand::CancelPartySelection);
    runner
        .run(&mut ScriptedPolicy::new(cmds), Some(&mut writer))
        .expect("run");

    let checks_path = run_dir.join("checks.jsonl");
    let mut checks = load_recorded_checkpoints(&checks_path).expect("load");
    let idx = checks.iter().position(|c| c.tick == 4).expect("tick 4");
    checks[idx].digest = "0".repeat(64);
    let mut file = File::create(&checks_path).expect("truncate");
    for c in &checks {
        writeln!(file, "{}", serde_json::to_string(c).unwrap()).unwrap();
    }

    let mut replayer = PlaytestReplayer::open(&run_dir, World::synthetic(8)).expect("open");
    match replayer.replay().expect_err("tampered digest") {
        PlaytestError::ReplayMismatch {
            interval_start,
            interval_end,
            ..
        } => assert_eq!((interval_start, interval_end), (0, 4)),
        other => panic!("expected ReplayMismatch, got {other:?}"),
    }
}

#[test]
fn content_fingerprints_are_recorded_and_checked_on_replay() {
    let reads = vec![
        read_record("module.ifo", Some(&"a1".repeat(32))),
        read_record("missing.utc", None),
    ];
    let fingerprints =
        content_fingerprints(&World::synthetic(9), "synthetic", &reads).expect("fingerprints");
    assert_eq!(
        fingerprints.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![FP_PROFILE, FP_START_MODULE_RESOURCES, FP_WORLD_CONTENT]
    );
    assert_eq!(fingerprints[FP_PROFILE], "synthetic");
    assert_eq!(fingerprints[FP_WORLD_CONTENT].len(), 64);
    assert_eq!(fingerprints[FP_START_MODULE_RESOURCES].len(), 64);
    // Stable: the same content gives the same values.
    assert_eq!(
        fingerprints,
        content_fingerprints(&World::synthetic(9), "synthetic", &reads).expect("again")
    );

    // Record a run with them in the header; the header round-trips.
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("with_fingerprints");
    let scenario = ScenarioConfig::synthetic(20);
    let header = synthetic_header(&scenario, 9, fingerprints.clone());
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(9), scenario, &graph);
    runner
        .run(&mut ScriptedPolicy::new(vec![None; 20]), Some(&mut writer))
        .expect("run");
    let loaded = load_recording_header(&run_dir).expect("header");
    assert_eq!(loaded.content_fingerprints, fingerprints);

    // Same content: accepted, and the replay verifies.
    let mut replayer = PlaytestReplayer::open(&run_dir, World::synthetic(9)).expect("open");
    replayer.check_content(&fingerprints).expect("same content");
    replayer.replay().expect("replay");
}

#[test]
fn a_mismatched_fingerprint_is_refused_naming_the_key() {
    let reads = vec![read_record("module.ifo", Some(&"a1".repeat(32)))];
    let recorded =
        content_fingerprints(&World::synthetic(9), "synthetic", &reads).expect("fingerprints");

    // One resource changed: the resource digest differs, the others do not.
    let changed = vec![read_record("module.ifo", Some(&"b2".repeat(32)))];
    assert_ne!(
        resource_reads_digest(&reads),
        resource_reads_digest(&changed)
    );
    let current =
        content_fingerprints(&World::synthetic(9), "synthetic", &changed).expect("fingerprints");
    match verify_content_fingerprints(&recorded, &current).expect_err("must refuse") {
        PlaytestError::ContentMismatch { key, .. } => assert_eq!(key, FP_START_MODULE_RESOURCES),
        other => panic!("expected ContentMismatch, got {other:?}"),
    }

    // Another profile differs in the profile key (checked first, in key order).
    let other_profile =
        content_fingerprints(&World::synthetic(9), "k1-patched", &reads).expect("fingerprints");
    match verify_content_fingerprints(&recorded, &other_profile).expect_err("must refuse") {
        PlaytestError::ContentMismatch { key, .. } => assert_eq!(key, FP_PROFILE),
        other => panic!("expected ContentMismatch, got {other:?}"),
    }

    // A key one side lacks is a mismatch too (an empty v2 header is refused).
    let message = verify_content_fingerprints(&BTreeMap::new(), &recorded)
        .expect_err("must refuse")
        .to_string();
    assert!(message.contains("`profile`"), "{message}");
    assert!(message.contains("differs"), "{message}");
    assert!(verify_content_fingerprints(&recorded, &recorded).is_ok());

    // The replayer reports the same refusal.
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("mismatch");
    let scenario = ScenarioConfig::synthetic(5);
    RecordingWriter::create(&run_dir, &synthetic_header(&scenario, 9, recorded)).expect("writer");
    let replayer = PlaytestReplayer::open(&run_dir, World::synthetic(9)).expect("open");
    let err = replayer.check_content(&current).expect_err("must refuse");
    assert!(err.to_string().contains(FP_START_MODULE_RESOURCES), "{err}");
}

#[test]
fn a_version_1_recording_is_refused_with_a_clear_message() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("v1");
    let scenario = ScenarioConfig::synthetic(10);
    let mut header = synthetic_header(&scenario, 0, BTreeMap::new());
    header.format_version = 1;
    std::fs::create_dir_all(&run_dir).unwrap();
    std::fs::write(
        run_dir.join("header.json"),
        serde_json::to_string_pretty(&header).unwrap(),
    )
    .unwrap();

    let err = load_recording_header(&run_dir).expect_err("v1 must be refused");
    assert!(matches!(err, PlaytestError::IncompatibleHeader(_)));
    let message = err.to_string();
    assert!(message.contains("format version 1"), "{message}");
    assert!(message.contains("reads version 2"), "{message}");
    // Opening a replayer refuses it too, before reading anything else.
    assert!(matches!(
        PlaytestReplayer::open(&run_dir, World::synthetic(0)),
        Err(PlaytestError::IncompatibleHeader(_))
    ));

    // A header of another shape gets the same refusal: the version is read first.
    std::fs::write(run_dir.join("header.json"), r#"{"format_version":1}"#).unwrap();
    assert!(matches!(
        load_recording_header(&run_dir),
        Err(PlaytestError::IncompatibleHeader(_))
    ));
}

#[test]
fn replay_observer_sees_every_step_once_and_changes_no_digest() {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("observed");

    let graph = PlotGraph::new("synthetic");
    let scenario = ScenarioConfig::synthetic(40);
    let header = RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed: 7,
        content_fingerprints: BTreeMap::new(),
    };
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let mut runner = PlaytestRunner::new(World::synthetic(7), scenario, &graph);
    let mut policy = ScriptedPolicy::new(vec![Some(CoreCommand::Wait); 40]);
    let report = runner.run(&mut policy, Some(&mut writer)).expect("run");

    let mut seen: Vec<(u64, usize)> = Vec::new();
    let mut replayer = PlaytestReplayer::open(&run_dir, World::synthetic(7)).expect("open");
    let observed = replayer
        .replay_observed(&mut |tick, events| seen.push((tick, events.len())))
        .expect("observed replay verifies");
    assert_eq!(observed.final_tick, report.final_tick);

    // One call per step, ticks 1..=final, in order.
    let ticks: Vec<u64> = seen.iter().map(|(t, _)| *t).collect();
    assert_eq!(ticks, (1..=report.final_tick).collect::<Vec<_>>());

    // The same events a fresh world produces for the recorded commands.
    let recorded = cotoroid_playtest::load_recorded_commands(&run_dir.join("commands.jsonl"))
        .expect("commands");
    let mut world = World::synthetic(7);
    for (tick, count) in &seen {
        let cmds = recorded.get(&(tick - 1)).cloned().unwrap_or_default();
        let (events, _) = world.step(&cmds);
        assert_eq!(events.len(), *count, "events of tick {tick}");
    }

    // A plain replay of the same recording agrees.
    let mut plain = PlaytestReplayer::open(&run_dir, World::synthetic(7)).expect("open");
    assert!(plain.replay().expect("plain replay").completed);
}

fn run_with_plan(
    plan: &str,
    destination: &str,
    max_ticks: u64,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    cotoroid_playtest::PlaytestReport,
) {
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run_dir = temp_dir.path().join("goal_run");
    let scenario = ScenarioConfig {
        destination_module: destination.to_string(),
        goals: Some(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan")),
        ..ScenarioConfig::synthetic(max_ticks)
    };
    let header = synthetic_header(&scenario, 5, BTreeMap::new());
    let mut writer = RecordingWriter::create(&run_dir, &header).expect("writer create");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(5), scenario, &graph);
    let mut policy = ScriptedPolicy::new(Vec::new());
    let report = runner.run(&mut policy, Some(&mut writer)).expect("run");
    (temp_dir, run_dir, report)
}

#[test]
fn a_run_with_a_goal_plan_completes_at_its_last_main_milestone_and_writes_goals_jsonl() {
    let (_keep, run_dir, report) = run_with_plan("main only module:syn_m01\n", "syn_m02", 1000);
    assert_eq!(
        report.outcome,
        TerminalOutcome::Completed,
        "{:?} {:?}",
        report.diagnostics,
        std::fs::read_to_string(run_dir.join("final.json"))
    );
    let lines = std::fs::read_to_string(run_dir.join("goals.jsonl")).expect("goals.jsonl");
    assert_eq!(lines.lines().count(), 1, "{lines}");
    assert!(lines.contains("\"only\""), "{lines}");
    let fin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(run_dir.join("final.json")).expect("final.json"))
            .expect("json");
    let goals = &fin["goals"];
    assert!(goals.is_object(), "{fin}");
    assert_eq!(goals["main_total"], 1);
    assert_eq!(goals["main_reached"], 1);
}

#[test]
fn an_unreached_goal_plan_ends_by_the_tick_limit_even_in_the_destination_module() {
    // The run sits in `syn_m01`, which is also the scenario's destination: with
    // a plan the destination is ignored.
    let (_keep, run_dir, report) = run_with_plan("main never module:syn_nowhere\n", "syn_m01", 60);
    assert_eq!(report.outcome, TerminalOutcome::TickLimit);
    let lines = std::fs::read_to_string(run_dir.join("goals.jsonl")).unwrap_or_default();
    assert_eq!(lines.lines().count(), 0, "{lines}");
    let fin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(run_dir.join("final.json")).expect("final.json"))
            .expect("json");
    assert_eq!(fin["goals"]["main_reached"], 0);
}

/// BUG (found by this test): a plan whose last main milestone is already
/// reached by the start state (read at tick 0) is not ended at once. The
/// runner ignores `track_goals`'s result at start, and in the loop
/// `track_goals` returns `Ok(false)` while nothing changed, so the run goes on
/// until the next periodic read (`GOAL_POLL_TICKS`, 300) or the tick limit.
#[test]
fn a_plan_complete_at_the_start_ends_the_run_at_once() {
    let (_keep, _run_dir, report) = run_with_plan("main only module:syn_m01\n", "syn_m02", 200);
    assert_eq!(report.outcome, TerminalOutcome::Completed);
}

/// `--save-at-goal`: a run ends when the milestone it names is reached,
/// though the plan goes on, so the caller can save the world there.
#[test]
fn a_run_stops_at_the_milestone_it_is_told_to_stop_at() {
    let plan = "main first module:syn_m01\nmain later module:syn_nowhere\n";
    let temp_dir = tempfile::tempdir().expect("tempdir");
    let run = |plan: &str, stop: Option<&str>, name: &str| {
        let scenario = ScenarioConfig {
            destination_module: "syn_m02".to_string(),
            goals: Some(cotoroid_playtest::goals::GoalPlan::parse(plan).expect("a plan")),
            ..ScenarioConfig::synthetic(120)
        };
        let header = synthetic_header(&scenario, 5, BTreeMap::new());
        let mut writer =
            RecordingWriter::create(&temp_dir.path().join(name), &header).expect("writer create");
        let graph = PlotGraph::new("synthetic");
        let mut runner = PlaytestRunner::new(World::synthetic(5), scenario, &graph);
        runner.stop_at_goal = stop.map(str::to_owned);
        let mut policy = ScriptedPolicy::new(Vec::new());
        runner.run(&mut policy, Some(&mut writer)).expect("run")
    };
    let stopped = run(plan, Some("first"), "stopped");
    assert_eq!(
        stopped.outcome,
        TerminalOutcome::Completed,
        "{:?}",
        stopped.diagnostics
    );
    assert!(stopped.final_tick < 120, "{}", stopped.final_tick);
    assert!(
        stopped
            .diagnostics
            .iter()
            .any(|d| d.contains("(--save-at-goal)")),
        "{:?}",
        stopped.diagnostics
    );
    // The plan's last milestone can be the one to save at.
    let last = run("main first module:syn_m01\n", Some("first"), "last");
    assert!(
        last.diagnostics
            .iter()
            .any(|d| d.contains("(--save-at-goal)")),
        "{:?}",
        last.diagnostics
    );
    let full = run(plan, None, "full");
    assert_eq!(
        full.outcome,
        TerminalOutcome::TickLimit,
        "{:?}",
        full.diagnostics
    );
}

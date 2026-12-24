// SPDX-License-Identifier: GPL-3.0-or-later

//! Bot run 98: no `Wait` commands, a decisions log that counts repeats,
//! milestones, the end-of-run evidence, the cycle outcome, the sweep table and
//! `playtest compare`. All on synthetic worlds.

use std::collections::BTreeMap;
use std::path::Path;

use cotoroid_content::plot::PlotGraph;
use cotoroid_core::World;
use cotoroid_playtest::{
    ChosenAction, CommandRecord, Decision, DecisionRecord, EntryTick, FinalEvidence, GoalInfo,
    MemberFinal, MemberSheet, Observation, POLICY_VERSION, PlaytestReplayer, PlaytestReport,
    PlaytestRunner, Policy, RECORDING_FORMAT_VERSION, RecordingHeader, RecordingWriter,
    ScenarioConfig, SeedRange, SweepRow, SweepSettings, SweepSummary, TerminalOutcome,
    compare_sweeps, compute_checkpoint_digest, read_final, read_party,
};
use cotoroid_protocol::{Command, CommandId, CoreCommand, EntityId, PROTOCOL_VERSION};

fn header(scenario: &ScenarioConfig, seed: u64) -> RecordingHeader {
    RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit: "0000000000000000000000000000000000000000".to_string(),
        dirty: false,
        protocol_version: PROTOCOL_VERSION,
        policy_version: POLICY_VERSION.to_string(),
        scenario: scenario.clone(),
        player_spec: cotoroid_core::PlayerSpec::default(),
        seed,
        content_fingerprints: BTreeMap::new(),
    }
}

/// Sends the given command on each tick (`None` sends nothing) with the goal
/// and action of the tick.
struct Script {
    steps: Vec<(Option<CoreCommand>, GoalInfo, Option<ChosenAction>)>,
    n: usize,
}

fn goal(kind: &str, summary: &str, entity: u32) -> GoalInfo {
    GoalInfo {
        kind: kind.to_string(),
        target_node: None,
        entity_id: Some(EntityId::new(entity, 0)),
        summary: summary.to_string(),
    }
}

fn action(name: &str, command: Option<CoreCommand>) -> Option<ChosenAction> {
    Some(ChosenAction {
        name: name.to_string(),
        target_node: None,
        entity_id: None,
        command,
    })
}

impl Policy for Script {
    fn name(&self) -> &'static str {
        POLICY_VERSION
    }

    fn decide(&mut self, _obs: &Observation<'_>) -> Decision {
        let i = self.n.min(self.steps.len() - 1);
        self.n += 1;
        let (cmd, goal, act) = self.steps[i].clone();
        Decision {
            commands: cmd.into_iter().collect(),
            goal: Some(goal),
            chosen_action: act,
            ..Decision::default()
        }
    }
}

fn run_script(
    dir: &Path,
    name: &str,
    ticks: u64,
    steps: Vec<(Option<CoreCommand>, GoalInfo, Option<ChosenAction>)>,
) -> (PlaytestReport, std::path::PathBuf) {
    let run_dir = dir.join(name);
    let scenario = ScenarioConfig {
        checkpoint_interval: 10,
        ..ScenarioConfig::synthetic(ticks)
    };
    let mut writer = RecordingWriter::create(&run_dir, &header(&scenario, 3)).expect("writer");
    let graph = PlotGraph::new("synthetic");
    let mut runner = PlaytestRunner::new(World::synthetic(3), scenario, &graph);
    let report = runner
        .run(&mut Script { steps, n: 0 }, Some(&mut writer))
        .expect("run");
    (report, run_dir)
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn final_digest(run_dir: &Path) -> String {
    let last = lines(&run_dir.join("checks.jsonl"))
        .pop()
        .expect("a checkpoint");
    serde_json::from_str::<serde_json::Value>(&last).expect("json")["digest"]
        .as_str()
        .expect("digest")
        .to_string()
}

#[test]
fn a_wait_is_neither_submitted_nor_recorded_so_a_waiting_run_equals_an_idle_run() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let g = goal("wait", "idle", 1);
    let waiting = vec![(Some(CoreCommand::Wait), g.clone(), None)];
    let idle = vec![(None, g, None)];
    let (a, dir_a) = run_script(tmp.path(), "waiting", 40, waiting);
    let (b, dir_b) = run_script(tmp.path(), "idle", 40, idle);
    assert_eq!(a.commands_sent, 0);
    assert!(lines(&dir_a.join("commands.jsonl")).is_empty());
    // The core gets nothing in either run, so every digest is the same.
    assert_eq!(final_digest(&dir_a), final_digest(&dir_b));
    assert_eq!(b.commands_sent, 0);
    // A real command is still sent and recorded, with the next command id.
    let g = goal("wait", "idle", 1);
    let (c, dir_c) = run_script(
        tmp.path(),
        "mixed",
        20,
        vec![
            (Some(CoreCommand::Wait), g.clone(), None),
            (Some(CoreCommand::CancelPartySelection), g.clone(), None),
            (Some(CoreCommand::Wait), g, None),
        ],
    );
    assert_eq!(c.commands_sent, 1);
    let rec: CommandRecord =
        serde_json::from_str(&lines(&dir_c.join("commands.jsonl"))[0]).expect("record");
    assert_eq!((rec.tick, rec.command_id), (1, 1));
}

#[test]
fn a_recording_made_with_waits_still_replays_as_recorded() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let run_dir = tmp.path().join("old");
    let scenario = ScenarioConfig {
        checkpoint_interval: 5,
        ..ScenarioConfig::synthetic(10)
    };
    let mut writer = RecordingWriter::create(&run_dir, &header(&scenario, 9)).expect("writer");
    let mut world = World::synthetic(9);
    let mut last = compute_checkpoint_digest("", &[], &world.snapshot()).expect("digest");
    writer
        .record_checkpoint(&cotoroid_playtest::CheckpointRecord {
            tick: 0,
            event_count: 0,
            digest: last.clone(),
        })
        .expect("checkpoint");
    let mut acc = Vec::new();
    for tick in 0..10u64 {
        writer
            .record_command(&CommandRecord {
                tick,
                command_id: tick + 1,
                command: CoreCommand::Wait,
            })
            .expect("command");
        let (events, snap) = world.step(&[Command {
            id: CommandId(tick + 1),
            body: CoreCommand::Wait,
        }]);
        acc.extend(events);
        if (tick + 1).is_multiple_of(5) {
            last = compute_checkpoint_digest(&last, &acc, &snap).expect("digest");
            acc.clear();
            writer
                .record_checkpoint(&cotoroid_playtest::CheckpointRecord {
                    tick: tick + 1,
                    event_count: 0,
                    digest: last.clone(),
                })
                .expect("checkpoint");
        }
    }
    // The recorded Waits produce CommandResult events, which the digests
    // cover; the replay must submit them exactly as recorded.
    let mut replayer = PlaytestReplayer::open(&run_dir, World::synthetic(9)).expect("open");
    // `event_count` is not checked by the replayer; the digests are.
    let report = replayer.replay().expect("an old recording replays");
    assert_eq!(report.final_tick, 10);
    assert_eq!(report.commands_sent, 10);
}

#[test]
fn a_repeated_decision_is_counted_on_the_next_record_not_rewritten() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let g = |entity| goal("dialogue", "talking", entity);
    let mut steps = Vec::new();
    // 10 ticks of one goal and action; the entity and the Wait vary and do not
    // count as changes (the action's own command is not compared).
    for i in 0..10u32 {
        steps.push((
            Some(CoreCommand::Wait),
            g(i),
            action("pick", Some(CoreCommand::Wait)),
        ));
    }
    // A new goal summary: a new record, carrying the 9 repeats before it.
    steps.push((None, goal("dialogue", "listening", 0), action("pick", None)));
    for _ in 0..5 {
        steps.push((None, goal("dialogue", "listening", 0), action("pick", None)));
    }
    let (report, dir) = run_script(tmp.path(), "repeats", 16, steps);
    let recs: Vec<DecisionRecord> = lines(&dir.join("decisions.jsonl"))
        .iter()
        .map(|l| serde_json::from_str(l).expect("record"))
        .collect();
    assert_eq!(report.decisions_made, 3, "first, change, closing repeats");
    assert_eq!(recs.len(), 3);
    assert_eq!((recs[0].tick, recs[0].repeats), (0, 0));
    assert_eq!((recs[1].tick, recs[1].repeats), (10, 9));
    assert_eq!(recs[1].goal.as_ref().expect("goal").summary, "listening");
    // The 5 ticks after it repeat; the run's end writes them down.
    assert_eq!((recs[2].tick, recs[2].repeats), (16, 5));
    // A record with no repeats leaves the key out.
    assert!(!lines(&dir.join("decisions.jsonl"))[0].contains("repeats"));
}

#[test]
fn a_new_real_command_is_a_decision_but_the_same_command_again_is_a_repeat() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let g = goal("x", "y", 1);
    let a = action("a", None);
    let steps = vec![
        (
            Some(CoreCommand::CancelPartySelection),
            g.clone(),
            a.clone(),
        ),
        (
            Some(CoreCommand::CancelPartySelection),
            g.clone(),
            a.clone(),
        ),
        (Some(CoreCommand::Wait), g.clone(), a.clone()),
        (Some(CoreCommand::CancelGalaxyMap), g, a),
    ];
    let (report, dir) = run_script(tmp.path(), "cmds", 4, steps);
    // Every real command is in commands.jsonl; decisions only where it changes.
    assert_eq!(report.commands_sent, 3);
    let recs: Vec<DecisionRecord> = lines(&dir.join("decisions.jsonl"))
        .iter()
        .map(|l| serde_json::from_str(l).expect("record"))
        .collect();
    assert_eq!(recs.iter().map(|r| r.tick).collect::<Vec<_>>(), vec![0, 3]);
    assert_eq!(recs[1].repeats, 2);
}

#[test]
fn a_decision_record_from_before_repeats_existed_still_reads() {
    let old = r#"{"tick":5,"chosen_action":null,"goal":null,"reasons":[],"candidates":[]}"#;
    let rec: DecisionRecord = serde_json::from_str(old).expect("old record");
    assert_eq!(rec.repeats, 0);
}

#[test]
fn a_run_writes_milestones_a_final_sheet_and_the_event_tail() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let g = goal("x", "y", 1);
    let (report, dir) = run_script(
        tmp.path(),
        "evidence",
        30,
        vec![
            (None, g.clone(), None),
            (Some(CoreCommand::CancelPartySelection), g, None),
        ],
    );
    assert_eq!(report.outcome, TerminalOutcome::TickLimit);

    let milestones = lines(&dir.join("milestones.jsonl"));
    assert_eq!(
        milestones.len(),
        1,
        "the start; the synthetic world never changes module"
    );
    let start: serde_json::Value = serde_json::from_str(&milestones[0]).expect("json");
    assert_eq!(start["kind"], "start");
    assert_eq!(start["tick"], 0);
    assert_eq!(start["module"], "syn_m01");
    assert!(start["party"].is_array());

    let fin: FinalEvidence =
        serde_json::from_slice(&std::fs::read(dir.join("final.json")).expect("final.json"))
            .expect("parses");
    assert_eq!(fin.outcome, "TickLimit");
    assert_eq!(fin.tick, 30);
    assert_eq!(fin.module, "syn_m01");
    assert_eq!(fin.furthest_module, "syn_m01");
    assert!(fin.module_entries.is_empty());

    // The one real command left a result event; every tail line is
    // `t=<tick> <event>`.
    let tail = lines(&dir.join("tail.txt"));
    assert!(!tail.is_empty() && tail.len() <= 400);
    assert!(tail.iter().all(|l| l.starts_with("t=")), "{tail:?}");
    assert!(tail.iter().any(|l| l.contains("CommandResult")), "{tail:?}");

    // Why the run ended, on one page.
    let why = lines(&dir.join("why.txt"));
    assert_eq!(why[0], "TickLimit at tick 30 (0 min) in syn_m01");
    assert!(why.len() <= 30, "{why:?}");
}

#[test]
fn reading_the_party_changes_no_digest() {
    let mut a = World::synthetic(11);
    let mut b = a.clone();
    for _ in 0..5 {
        a.step(&[]);
        b.step(&[]);
    }
    let snap = a.snapshot();
    let read = read_party(&a, &snap);
    let fin = read_final(&a, &snap, "TickLimit", 5, "syn_m01", "syn_m01", &[], 0);
    assert_eq!(fin.party.len(), read.members.len());
    for _ in 0..20 {
        let (ea, sa) = a.step(&[]);
        let (eb, sb) = b.step(&[]);
        assert_eq!(ea, eb);
        assert_eq!(sa, sb);
    }
}

fn row(seed: u64, outcome: &str) -> SweepRow {
    let mut r = SweepRow::from_error(seed, format!("t-seed{seed}"), String::new());
    r.error = None;
    r.outcome = outcome.to_string();
    r
}

fn summary(name: &str, rows: Vec<SweepRow>) -> SweepSummary {
    SweepSummary::new(
        &SweepSettings {
            name: name.to_string(),
            scenario: "synthetic".to_string(),
            profile: "synthetic".to_string(),
            destination: "syn_m02".to_string(),
            policy_version: POLICY_VERSION.to_string(),
            protocol_version: PROTOCOL_VERSION,
            build_commit: "0".repeat(40),
            dirty: false,
            player_spec: cotoroid_core::PlayerSpec::default(),
            seeds: SeedRange::parse("1..4").expect("range"),
            replay_checked: false,
        },
        rows,
    )
}

fn final_for(furthest: &str, level: u32, xp: i32, credits: u32) -> FinalEvidence {
    FinalEvidence {
        outcome: "TickLimit".to_string(),
        tick: 100,
        module: furthest.to_string(),
        furthest_module: furthest.to_string(),
        module_entries: vec![EntryTick {
            module: furthest.to_string(),
            tick: 40,
        }],
        journal_updates: 0,
        credits: Some(credits),
        healing_units: Some(2),
        goals: None,
        party: vec![MemberFinal {
            sheet: MemberSheet {
                level: Some(level),
                xp: Some(xp),
                ..MemberSheet::default()
            },
            pack: Vec::new(),
            worn: Vec::new(),
            alive: true,
        }],
    }
}

#[test]
fn the_cycling_outcome_is_an_unsuccessful_run_counted_in_the_sweep_totals() {
    assert_eq!(TerminalOutcome::Cycling.exit_code(), 1);
    let s = summary(
        "t",
        vec![
            row(1, "Cycling"),
            row(2, "TickLimit"),
            row(3, "Cycling"),
            row(4, "Completed"),
        ],
    );
    assert_eq!(s.totals.outcomes["Cycling"], 2);
    assert!(s.render_totals().contains("Cycling 2"));
}

#[test]
fn the_sweep_row_and_table_carry_the_furthest_module_level_xp_and_credits() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("t-seed1");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("final.json"),
        serde_json::to_vec(&final_for("tar_m02ab", 4, 6320, 55)).expect("json"),
    )
    .expect("write");
    let with = row(1, "TickLimit").with_final_from(&dir);
    assert_eq!(with.furthest_module.as_deref(), Some("tar_m02ab"));
    assert_eq!(
        (with.level, with.xp, with.credits),
        (Some(4), Some(6320), Some(55))
    );
    // A run without the file keeps nothing and does not fail.
    let without = row(2, "TickLimit").with_final_from(&tmp.path().join("nope"));
    assert_eq!(without.furthest_module, None);

    let text = summary("t", vec![with, without]).render_text();
    let header = text
        .lines()
        .find(|l| l.contains("furthest"))
        .expect("header");
    for col in ["lvl", "xp", "credits"] {
        assert!(header.contains(col), "{header}");
    }
    let line = text.lines().find(|l| l.contains("tar_m02ab")).expect("row");
    assert!(line.contains("6320") && line.contains(" 55 "), "{line}");
    // An older summary row (no final.json fields) still reads.
    let json = serde_json::to_string(&row(3, "Stalled")).expect("json");
    let mut v: serde_json::Value = serde_json::from_str(&json).expect("value");
    for k in [
        "furthest_module",
        "level",
        "xp",
        "credits",
        "module_entries",
    ] {
        v.as_object_mut().expect("object").remove(k);
    }
    let old: SweepRow = serde_json::from_value(v).expect("an old row reads");
    assert_eq!(old.furthest_module, None);
}

#[test]
fn compare_counts_the_seeds_that_moved_and_skips_what_one_side_lacks() {
    let mk = |seed, outcome: &str, furthest: Option<&str>, xp: Option<i32>, tick: u64| {
        let mut r = row(seed, outcome);
        r.furthest_module = furthest.map(str::to_string);
        r.xp = xp;
        r.module_entries = furthest.map(|m| {
            vec![EntryTick {
                module: m.to_string(),
                tick,
            }]
        });
        r
    };
    let a = summary(
        "a",
        vec![
            mk(1, "TickLimit", Some("m1"), Some(100), 10),
            mk(2, "TickLimit", Some("m1"), Some(100), 10),
            mk(3, "TickLimit", Some("m1"), Some(100), 10),
            mk(4, "TickLimit", None, None, 0),
            mk(6, "Completed", None, None, 0),
        ],
    );
    let b = summary(
        "b",
        vec![
            mk(1, "TickLimit", Some("m1"), Some(100), 10), // same
            mk(2, "Cycling", Some("m2"), Some(150), 10),   // outcome, furthest, xp
            mk(3, "TickLimit", Some("m1"), Some(100), 12), // entry tick only
            mk(4, "TickLimit", Some("m9"), Some(5), 3),    // A has no detail: not compared
            mk(5, "Completed", None, None, 0),
        ],
    );
    let c = compare_sweeps(&a, &b);
    assert_eq!(c.compared, 4);
    assert_eq!(c.moved, 2, "seeds 2 and 3 moved");
    assert_eq!(
        (
            c.outcome_changed,
            c.furthest_changed,
            c.entries_changed,
            c.xp_changed
        ),
        (1, 1, 2, 1)
    );
    assert_eq!(c.only_in_a, vec![6]);
    assert_eq!(c.only_in_b, vec![5]);
    let text = c.render();
    assert!(
        text.contains("seed 2: outcome TickLimit -> Cycling; furthest m1 -> m2; xp 100 -> 150"),
        "{text}"
    );
    assert!(
        text.contains("seed 3: entries 1 -> 1, first difference m1@10 vs m1@12"),
        "{text}"
    );
    assert!(text.contains("moved 2/4 seeds (50.0 percent)"), "{text}");
    // The same summary against itself moves nothing.
    assert_eq!(compare_sweeps(&a, &a).moved, 0);
}

#[test]
fn the_no_progress_outcome_is_an_unsuccessful_run_counted_in_the_sweep_totals() {
    assert_eq!(TerminalOutcome::NoProgress.exit_code(), 1);
    let s = summary("t", vec![row(1, "NoProgress"), row(2, "Completed")]);
    assert_eq!(s.totals.outcomes["NoProgress"], 1);
    assert!(s.render_totals().contains("NoProgress 1"));
}

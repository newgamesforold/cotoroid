// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: `cotoroid-cli playtest sweep` and `playtest replay
//! --events` on the synthetic scenario, which needs no game content.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Output;

use common::{new_lab_dir, run_cli, stderr, stdout};

fn sweeps_dir(lab: &Path, name: &str) -> PathBuf {
    lab.join("private/logs/playtest/sweeps").join(name)
}

fn read(lab: &Path, name: &str, file: &str) -> String {
    std::fs::read_to_string(sweeps_dir(lab, name).join(file)).unwrap()
}

fn cli(lab: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut all = vec!["playtest"];
    all.extend_from_slice(args);
    run_cli(cwd, lab, &all)
}

#[test]
fn sweep_writes_summary_with_one_row_per_seed_and_the_totals() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "sweep",
            "--name",
            "sw",
            "--seeds",
            "1..3",
            "--scenario",
            "synthetic",
            "--replay",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    // The table and the rate are printed.
    let printed = stdout(&out);
    assert!(printed.contains("completed 0/3 (0.0 percent)"), "{printed}");
    assert!(printed.contains("replay: 3 OK, 0 failed"), "{printed}");

    // summary.json: a row per seed, in order, with a replay verdict.
    let json: serde_json::Value =
        serde_json::from_str(&read(lab.path(), "sw", "summary.json")).unwrap();
    assert_eq!(json["name"], "sw");
    assert_eq!(json["scenario"], "synthetic");
    assert_eq!(json["first_seed"], 1);
    assert_eq!(json["last_seed"], 3);
    assert_eq!(json["complete"], true);
    assert_eq!(json["replay_checked"], true);
    let rows = json["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let mut digests = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let seed = (i + 1) as u64;
        assert_eq!(row["seed"], seed);
        assert_eq!(row["run_name"], format!("sw-seed{seed}"));
        assert_eq!(row["outcome"], "TickLimit");
        assert_eq!(row["completed"], false);
        assert_eq!(row["ticks"], 1000);
        assert_eq!(row["replay"], "OK");
        assert!(row["error"].is_null());
        let digest = row["final_digest"].as_str().unwrap().to_string();
        assert_eq!(digest.len(), 64);
        digests.push(digest);
    }
    digests.sort();
    digests.dedup();
    assert_eq!(digests.len(), 3, "each seed is a different world");
    assert_eq!(json["totals"]["runs"], 3);
    assert_eq!(json["totals"]["completed"], 0);
    assert_eq!(json["totals"]["replay_ok"], 3);
    assert_eq!(json["totals"]["outcomes"]["TickLimit"], 3);

    // summary.txt carries the same table; each seed is a normal recording.
    let text = read(lab.path(), "sw", "summary.txt");
    assert!(text.contains("final digest"), "{text}");
    assert!(text.contains(&digests[0][..16]) || text.contains(&digests[1][..16]));
    for seed in 1..=3 {
        let rec = lab
            .path()
            .join(format!("private/logs/playtest/sw-seed{seed}"));
        assert!(rec.join("header.json").is_file());
        assert!(rec.join("checks.jsonl").is_file());
    }
    // The recording replays on its own.
    let again = cli(lab.path(), cwd.path(), &["replay", "--name", "sw-seed2"]);
    assert!(again.status.success(), "{}", stderr(&again));
    assert!(stdout(&again).contains("OK"), "{}", stdout(&again));
}

#[test]
fn sweep_completion_rate_counts_completed_runs() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    // The synthetic world stands in the scenario's start module, so naming it
    // the destination ends every run at once.
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "sweep",
            "--name",
            "done",
            "--seeds",
            "4..5",
            "--scenario",
            "synthetic",
            "--destination",
            "SYN_M01",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("completed 2/2 (100.0 percent)"));
    let json: serde_json::Value =
        serde_json::from_str(&read(lab.path(), "done", "summary.json")).unwrap();
    assert_eq!(json["destination"], "syn_m01");
    assert_eq!(json["totals"]["completion_rate"], 1.0);
    assert_eq!(json["rows"][0]["outcome"], "Completed");
    assert!(json["rows"][0]["replay"].is_null());
}

#[test]
fn sweep_summary_is_identical_across_runs() {
    let args = [
        "sweep",
        "--name",
        "det",
        "--seeds",
        "1..4",
        "--scenario",
        "synthetic",
        "--replay",
    ];
    let cwd = new_lab_dir();
    let lab_a = new_lab_dir();
    let lab_b = new_lab_dir();
    assert!(cli(lab_a.path(), cwd.path(), &args).status.success());
    assert!(cli(lab_b.path(), cwd.path(), &args).status.success());
    for file in ["summary.json", "summary.txt"] {
        assert_eq!(
            read(lab_a.path(), "det", file),
            read(lab_b.path(), "det", file),
            "{file} differs between two runs"
        );
    }
}

#[test]
fn sweep_run_matches_a_single_run_of_the_same_seed() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    assert!(
        cli(
            lab.path(),
            cwd.path(),
            &[
                "sweep",
                "--name",
                "m",
                "--seeds",
                "2",
                "--scenario",
                "synthetic"
            ],
        )
        .status
        .success()
    );
    let single = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "single",
            "--seed",
            "2",
            "--scenario",
            "synthetic",
        ],
    );
    assert!(single.status.success() || single.status.code() == Some(1));
    let a = std::fs::read(
        lab.path()
            .join("private/logs/playtest/m-seed2/checks.jsonl"),
    )
    .unwrap();
    let b = std::fs::read(lab.path().join("private/logs/playtest/single/checks.jsonl")).unwrap();
    assert_eq!(a, b, "a sweep seed is a normal run");
}

#[test]
fn sweep_refuses_existing_names_and_bad_arguments() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let ok = [
        "sweep",
        "--name",
        "x",
        "--seeds",
        "1..2",
        "--scenario",
        "synthetic",
    ];
    assert!(cli(lab.path(), cwd.path(), &ok).status.success());

    // The same sweep name again.
    let again = cli(lab.path(), cwd.path(), &ok);
    assert_eq!(again.status.code(), Some(2));
    assert!(
        stderr(&again).contains("already exists"),
        "{}",
        stderr(&again)
    );

    // A new sweep whose recording `x-seed1` is taken by the first.
    let clash = cli(
        lab.path(),
        cwd.path(),
        &[
            "sweep",
            "--name",
            "x",
            "--seeds",
            "1",
            "--scenario",
            "synthetic",
        ],
    );
    assert_eq!(clash.status.code(), Some(2));

    for (name, seeds) in [
        ("bad name", "1..2"),
        ("../up", "1..2"),
        ("sweeps", "1..2"),
        ("y", "5..1"),
        ("y", "abc"),
        ("y", ""),
    ] {
        let out = cli(
            lab.path(),
            cwd.path(),
            &[
                "sweep",
                "--name",
                name,
                "--seeds",
                seeds,
                "--scenario",
                "synthetic",
            ],
        );
        assert_eq!(out.status.code(), Some(2), "{name} / {seeds}");
    }
    // Nothing was run for the refused sweeps.
    assert!(!lab.path().join("private/logs/playtest/y-seed1").exists());
    assert!(!sweeps_dir(lab.path(), "y").exists());
}

#[test]
fn replay_events_prints_the_range_and_leaves_the_verdict_alone() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    assert!(
        cli(
            lab.path(),
            cwd.path(),
            &[
                "sweep",
                "--name",
                "ev",
                "--seeds",
                "1",
                "--scenario",
                "synthetic"
            ],
        )
        .status
        .success()
    );

    let plain = cli(lab.path(), cwd.path(), &["replay", "--name", "ev-seed1"]);
    let with = cli(
        lab.path(),
        cwd.path(),
        &["replay", "--name", "ev-seed1", "--events", "3..5"],
    );
    assert!(with.status.success(), "{}", stderr(&with));

    let lines: Vec<String> = stdout(&with)
        .lines()
        .filter(|l| l.starts_with("t="))
        .map(str::to_string)
        .collect();
    assert!(!lines.is_empty(), "the wandering entity moves every tick");
    let mut last = 0;
    for l in &lines {
        let tick: u64 = l[2..l.find(' ').unwrap()].parse().unwrap();
        assert!((3..=5).contains(&tick), "{l}");
        assert!(tick >= last, "ticks are in order");
        last = tick;
        let json: serde_json::Value = serde_json::from_str(&l[l.find(' ').unwrap() + 1..]).unwrap();
        assert!(json.is_object(), "{l}");
    }
    assert!(lines.iter().any(|l| l.starts_with("t=3 ")));
    assert!(lines.iter().any(|l| l.starts_with("t=5 ")));

    // Same verdict line with and without the events, so the digests agree.
    let verdict = |o: &Output| {
        stdout(o)
            .lines()
            .find(|l| l.starts_with("playtest replay"))
            .unwrap()
            .to_string()
    };
    assert_eq!(verdict(&plain), verdict(&with));

    // A range past the end prints no events but still verifies.
    let late = cli(
        lab.path(),
        cwd.path(),
        &["replay", "--name", "ev-seed1", "--events", "5000..6000"],
    );
    assert!(late.status.success());
    assert!(!stdout(&late).lines().any(|l| l.starts_with("t=")));
}

#[test]
fn replay_events_refuses_a_bad_range_before_replaying() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    assert!(
        cli(
            lab.path(),
            cwd.path(),
            &[
                "sweep",
                "--name",
                "br",
                "--seeds",
                "1",
                "--scenario",
                "synthetic"
            ],
        )
        .status
        .success()
    );
    for bad in ["9..3", "a..b", "5.."] {
        let out = cli(
            lab.path(),
            cwd.path(),
            &["replay", "--name", "br-seed1", "--events", bad],
        );
        assert_eq!(out.status.code(), Some(2), "{bad}");
        assert!(
            stderr(&out).contains("invalid tick range"),
            "{}",
            stderr(&out)
        );
    }
}

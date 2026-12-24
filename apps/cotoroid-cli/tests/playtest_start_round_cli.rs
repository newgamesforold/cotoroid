// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: `playtest` starts from saves, `--jobs` and `playtest
//! round`, on the synthetic scenario and on saves that do not exist, so no game
//! content is needed.

use crate::common;

use std::path::Path;
use std::process::Output;

use common::{new_lab_dir, run_cli, stderr, stdout};

fn cli(lab: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut all = vec!["playtest"];
    all.extend_from_slice(args);
    run_cli(cwd, lab, &all)
}

fn logs(lab: &Path) -> std::path::PathBuf {
    lab.join("private/logs/playtest")
}

fn read_sweep(lab: &Path, rel: &str, file: &str) -> String {
    std::fs::read_to_string(logs(lab).join("sweeps").join(rel).join(file)).unwrap()
}

#[test]
fn a_parallel_sweep_has_the_summary_of_a_serial_one() {
    let cwd = new_lab_dir();
    let serial = new_lab_dir();
    let parallel = new_lab_dir();
    for (lab, jobs) in [(&serial, "1"), (&parallel, "3")] {
        let out = cli(
            lab.path(),
            cwd.path(),
            &[
                "sweep",
                "--name",
                "par",
                "--seeds",
                "1..6",
                "--jobs",
                jobs,
                "--scenario",
                "synthetic",
                "--replay",
            ],
        );
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(stdout(&out).contains("replay: 6 OK, 0 failed"));
    }
    for file in ["summary.json", "summary.txt"] {
        assert_eq!(
            read_sweep(serial.path(), "par", file),
            read_sweep(parallel.path(), "par", file),
            "{file} differs between --jobs 1 and --jobs 3"
        );
    }
}

#[test]
fn zero_jobs_is_refused() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "sweep",
            "--name",
            "j0",
            "--seeds",
            "1",
            "--jobs",
            "0",
            "--scenario",
            "synthetic",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("--jobs wants at least 1"));
}

#[test]
fn a_save_start_refuses_player_flags_a_missing_destination_and_the_synthetic_world() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let flags_pc = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "a",
            "--from-cotoroid-save",
            "x",
            "--destination",
            "tar_m10aa",
            "--pc-class",
            "soldier",
        ],
    );
    assert_eq!(flags_pc.status.code(), Some(2));
    assert!(
        stderr(&flags_pc).contains("--pc-* cannot be combined with --from-cotoroid-save"),
        "{}",
        stderr(&flags_pc)
    );

    let pc_original = cli(
        lab.path(),
        cwd.path(),
        &[
            "sweep",
            "--name",
            "b",
            "--seeds",
            "1",
            "--from-save",
            "0123abcd",
            "--destination",
            "tar_m10aa",
            "--pc-gender",
            "male",
        ],
    );
    assert_eq!(pc_original.status.code(), Some(2));
    assert!(stderr(&pc_original).contains("--pc-* cannot be combined with --from-save"));

    let no_destination = cli(
        lab.path(),
        cwd.path(),
        &["run", "--name", "c", "--from-cotoroid-save", "x"],
    );
    assert_eq!(no_destination.status.code(), Some(2));
    assert!(stderr(&no_destination).contains("needs --destination"));

    let synthetic = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "d",
            "--scenario",
            "synthetic",
            "--from-cotoroid-save",
            "x",
            "--destination",
            "tar_m10aa",
        ],
    );
    assert_eq!(synthetic.status.code(), Some(2));
    assert!(stderr(&synthetic).contains("cannot start the synthetic scenario"));

    // Nothing was recorded by a refused start.
    assert!(!logs(lab.path()).join("a").exists());
}

#[test]
fn the_two_save_starts_exclude_each_other() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "both",
            "--from-cotoroid-save",
            "x",
            "--from-save",
            "0123abcd",
            "--destination",
            "tar_m10aa",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("cannot be used with"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_missing_cotoroid_save_is_an_error_not_a_new_game() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "missing",
            "--from-cotoroid-save",
            "no-such-save",
            "--destination",
            "tar_m10aa",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("no-such-save"), "{}", stderr(&out));
    assert!(!logs(lab.path()).join("missing").exists());
}

#[test]
fn a_replay_of_a_save_start_whose_save_is_gone_says_so_and_exits_2() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    assert!(
        cli(
            lab.path(),
            cwd.path(),
            &["run", "--name", "g", "--scenario", "synthetic"],
        )
        .status
        .code()
        .is_some_and(|c| c <= 1)
    );
    // Rewrite the header as the header of a Cotoroid-save start of a save that
    // does not exist.
    let header = logs(lab.path()).join("g/header.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&header).unwrap()).unwrap();
    let s = &mut value["scenario"];
    s["name"] = "endar-spire".into();
    s["profile"] = "k1-patched".into();
    s["start_kind"] = "cotoroid-save".into();
    s["start_name"] = "gone-save".into();
    s["start_sha256"] = "00".repeat(32).into();
    s["reseed"] = 3.into();
    std::fs::write(&header, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    let out = cli(lab.path(), cwd.path(), &["replay", "--name", "g"]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(stderr(&out).contains("gone-save"), "{}", stderr(&out));
}

#[test]
fn a_round_runs_a_sweep_per_line_and_prints_one_table() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let plan = cwd.path().join("plan.txt");
    std::fs::write(
        &plan,
        "# two synthetic scenarios\nalpha - syn_m02 500\nbeta - syn_m01 500\n",
    )
    .unwrap();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "round",
            "--plan",
            plan.to_str().unwrap(),
            "--name",
            "rd",
            "--seeds",
            "1..4",
            "--jobs",
            "2",
            "--scenario",
            "synthetic",
            "--replay",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let table = stdout(&out);
    assert!(table.contains("round rd"), "{table}");
    for word in [
        "scenario",
        "completed",
        "party down",
        "cycling",
        "tick limit",
        "stalled",
        "median ticks",
    ] {
        assert!(table.contains(word), "{word} in {table}");
    }
    // alpha runs to the tick limit (the destination is never reached), beta
    // ends at once (the start module is its destination).
    let alpha = table.lines().find(|l| l.starts_with("alpha")).unwrap();
    assert!(alpha.contains("0/4"), "{alpha}");
    let beta = table.lines().find(|l| l.starts_with("beta")).unwrap();
    assert!(beta.contains("4/4"), "{beta}");

    // One folder per scenario with its summary; recordings are named
    // ROUND-SCENARIO-seedN; the table is kept.
    for scenario in ["alpha", "beta"] {
        let json: serde_json::Value = serde_json::from_str(&read_sweep(
            lab.path(),
            &format!("rd/{scenario}"),
            "summary.json",
        ))
        .unwrap();
        assert_eq!(json["totals"]["runs"], 4);
        assert_eq!(json["totals"]["replay_ok"], 4);
        assert_eq!(json["complete"], true);
        for seed in 1..=4 {
            assert!(
                logs(lab.path())
                    .join(format!("rd-{scenario}-seed{seed}/header.json"))
                    .is_file()
            );
        }
    }
    assert!(table.contains(&read_sweep(lab.path(), "rd", "round.txt")));
}

#[test]
fn a_round_line_whose_save_cannot_start_fails_the_round_loudly() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let plan = cwd.path().join("plan.txt");
    std::fs::write(&plan, "lost no-such-seam tar_m10aa 1000\n").unwrap();
    let out = cli(
        lab.path(),
        cwd.path(),
        &[
            "round",
            "--plan",
            plan.to_str().unwrap(),
            "--name",
            "bad",
            "--seeds",
            "1..2",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("no-such-seam"), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("did not start or finish"),
        "{}",
        stderr(&out)
    );
    let table = stdout(&out);
    assert!(table.contains("FAILED lost"), "{table}");
}

#[test]
fn a_bad_plan_or_an_existing_round_is_refused_before_anything_runs() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let plan = cwd.path().join("plan.txt");
    std::fs::write(&plan, "only three fields\n").unwrap();
    let args = |name: &'static str| {
        vec![
            "round".to_string(),
            "--plan".to_string(),
            plan.to_str().unwrap().to_string(),
            "--name".to_string(),
            name.to_string(),
            "--seeds".to_string(),
            "1".to_string(),
            "--scenario".to_string(),
            "synthetic".to_string(),
        ]
    };
    let run = |name: &'static str| {
        let a = args(name);
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        cli(lab.path(), cwd.path(), &refs)
    };
    let bad = run("p1");
    assert_eq!(bad.status.code(), Some(2));
    assert!(stderr(&bad).contains("plan line 1"), "{}", stderr(&bad));

    std::fs::write(&plan, "ok - syn_m02 100\n").unwrap();
    assert!(run("p2").status.success());
    let again = run("p2");
    assert_eq!(again.status.code(), Some(2));
    assert!(
        stderr(&again).contains("already exists"),
        "{}",
        stderr(&again)
    );
}

/// ADR-0031 amendment 26: `--bring-forward` belongs to a Cotoroid-save start,
/// in `playtest run` and in `module run`, and is refused without one.
#[test]
fn bring_forward_needs_a_cotoroid_save_start() {
    let lab = new_lab_dir();
    let cwd = new_lab_dir();
    let playtest = cli(
        lab.path(),
        cwd.path(),
        &["run", "--name", "bf", "--bring-forward"],
    );
    assert_eq!(playtest.status.code(), Some(2), "{}", stderr(&playtest));
    assert!(
        stderr(&playtest).contains("--from-cotoroid-save"),
        "{}",
        stderr(&playtest)
    );
    let module = run_cli(
        cwd.path(),
        lab.path(),
        &["module", "run", "syn_m01", "--bring-forward"],
    );
    assert_eq!(module.status.code(), Some(2), "{}", stderr(&module));
    assert!(
        stderr(&module).contains("--from-cotoroid-save"),
        "{}",
        stderr(&module)
    );
    // With a save start it parses: the run then fails on the missing save,
    // not on the flag.
    let missing = cli(
        lab.path(),
        cwd.path(),
        &[
            "run",
            "--name",
            "bf2",
            "--from-cotoroid-save",
            "no_such_save",
            "--destination",
            "tar_m10aa",
            "--bring-forward",
        ],
    );
    assert!(!missing.status.success());
    assert!(
        !stderr(&missing).contains("unexpected argument"),
        "{}",
        stderr(&missing)
    );
}

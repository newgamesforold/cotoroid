// SPDX-License-Identifier: GPL-3.0-or-later

//! `playtest round`: one sweep per line of a plan file, one combined table.
//!
//! The plan is a private text file, one scenario per line
//! (`name start-save destination max-ticks`, see [`cotoroid_playtest::plan`]).
//! Each line runs a sweep of the round's seeds from its save into
//! `sweeps/<NAME>/<scenario>` under the playtest logs (recordings
//! `<NAME>-<scenario>-seedN`), and the round prints and writes
//! `sweeps/<NAME>/round.txt`.
//!
//! No line fails silently: a save that is missing, changed or refused by this
//! build fails its line (every seed of it counts as an error), the table says
//! so under the rows, and the exit code is not zero.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use cotoroid_playtest::{
    PlanLine, RoundRow, SWEEP_DIR, SeedOutcome, SeedRange, SweepSummary, check_recording_names,
    parse_plan, render_round, validate_run_name,
};

use crate::context::{ConfigArgs, Loaded, load_from_cwd};
use crate::module_sheet::PcFlags;
use crate::playtest_cmd::{SweepJob, plot_graph, prepare, run_sweep, sweep_settings};

/// Arguments of `playtest round`.
#[derive(Debug, Args)]
pub struct RoundArgs {
    /// The plan file: one scenario per line, `name start-save destination
    /// max-ticks` (`#` starts a comment). `start-save` is a bare Cotoroid save
    /// name, `save:ID` for an original save, or `-` for a new game.
    #[arg(long, value_name = "FILE")]
    pub plan: PathBuf,
    /// Round name (ASCII alphanumeric, '_', '-'): the folder under the
    /// playtest `sweeps` logs, and the start of every recording name.
    #[arg(long)]
    pub name: String,
    /// Seeds of every scenario, `A..B` (both included) or one seed.
    #[arg(long, value_name = "A..B")]
    pub seeds: String,
    /// Seeds played at the same time within each scenario (default 1).
    #[arg(long, default_value_t = 1, value_name = "N")]
    pub jobs: usize,
    /// Replay every recording once its run ends and record the verdict.
    #[arg(long)]
    pub replay: bool,
    /// Scenario preset of the plan lines that start a new game (`-`).
    #[arg(long, default_value = "endar-spire")]
    pub scenario: String,
    /// Profile override (a profile name such as "k1-patched" or "k2-vanilla").
    #[arg(long)]
    pub profile: Option<String>,
    /// How minigame modules are run: `off` (default), `win` or `lose`.
    #[arg(long, value_name = "WORD")]
    pub minigame: Option<String>,
    /// How the player's levels are spent on every line: see `playtest run --build`.
    #[arg(long, value_name = "WORD")]
    pub build: Option<String>,
}

/// A line that could not run at all: every seed of it counts as an error.
fn failed_line(line: &PlanLine, seeds: SeedRange, message: &str) -> RoundRow {
    eprintln!("playtest round: scenario {}: {message}", line.name);
    let outcomes: Vec<SeedOutcome> = seeds
        .seeds()
        .map(|seed| SeedOutcome {
            row: cotoroid_playtest::SweepRow::from_error(
                seed,
                format!("{}-seed{seed}", line.name),
                message.to_string(),
            ),
            cycling: false,
            no_progress: false,
        })
        .collect();
    RoundRow::of(&line.name, &outcomes)
}

fn run_line(
    loaded: &Loaded,
    args: &RoundArgs,
    line: &PlanLine,
    seeds: SeedRange,
    round_dir: &std::path::Path,
) -> RoundRow {
    let (kind, save) = line.start.kind_and_name();
    let prepared = match prepare(
        loaded,
        &args.scenario,
        args.profile.as_deref(),
        Some(&line.destination),
        Some(line.max_ticks),
        args.minigame.as_deref(),
        args.build.as_deref(),
        None,
        &PcFlags::default(),
        Some((kind, save)),
    ) {
        Ok(p) => p,
        Err(e) => return failed_line(line, seeds, &e),
    };
    let graph = match plot_graph(loaded, &prepared) {
        Ok(g) => g,
        Err(e) => return failed_line(line, seeds, &e),
    };
    let prefix = format!("{}-{}", args.name, line.name);
    let summary_dir = round_dir.join(&line.name);
    let settings = sweep_settings(loaded, &prepared, &prefix, seeds, args.replay);
    let job = SweepJob {
        loaded,
        prepared: &prepared,
        graph: &graph,
        prefix: &prefix,
        seeds,
        replay: args.replay,
        jobs: args.jobs,
        settings: &settings,
        summary_dir: &summary_dir,
    };
    match run_sweep(&job) {
        Ok(outcomes) => {
            let rows = outcomes.iter().map(|o| o.row.clone()).collect();
            println!(
                "scenario {}: {}",
                line.name,
                SweepSummary::new(&settings, rows)
                    .render_totals()
                    .trim_end()
            );
            RoundRow::of(&line.name, &outcomes)
        }
        Err(e) => failed_line(line, seeds, &e),
    }
}

/// Runs the round.
///
/// # Errors
/// Never; every failure is printed and shown in the exit code.
pub fn execute_round(args: &RoundArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = match load_from_cwd(config_args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("playtest round: cannot load configuration: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let refuse = |message: String| {
        eprintln!("playtest round: {message}");
        Ok(ExitCode::from(2))
    };
    let seeds = match SeedRange::parse(&args.seeds) {
        Ok(s) => s,
        Err(e) => return refuse(e.to_string()),
    };
    if args.jobs == 0 {
        return refuse("--jobs wants at least 1".to_string());
    }
    if let Err(e) = validate_run_name(&args.name) {
        return refuse(e.to_string());
    }
    let text = match std::fs::read_to_string(&args.plan) {
        Ok(t) => t,
        Err(e) => return refuse(format!("cannot read the plan {}: {e}", args.plan.display())),
    };
    let lines = match parse_plan(&text) {
        Ok(l) => l,
        Err(e) => return refuse(format!("{}: {e}", args.plan.display())),
    };
    let logs = &loaded.config.playtest_logs;
    let approved_logs = loaded.config.lab_root.join("private").join("logs");
    if !logs.starts_with(&approved_logs) {
        return refuse(format!(
            "log directory `{}` is outside approved private logs",
            logs.display()
        ));
    }
    if let Err(e) = check_recording_names(&args.name, &lines, seeds.last) {
        return refuse(e.to_string());
    }
    let round_dir = logs.join(SWEEP_DIR).join(&args.name);
    if round_dir.exists() {
        return refuse(format!(
            "round `{}` already exists at {}; refusing to overwrite",
            args.name,
            round_dir.display()
        ));
    }
    for line in &lines {
        for seed in seeds.seeds() {
            let run = format!("{}-{}-seed{seed}", args.name, line.name);
            if logs.join(&run).exists() {
                return refuse(format!("run `{run}` already exists; refusing to overwrite"));
            }
        }
    }

    let rows: Vec<RoundRow> = lines
        .iter()
        .map(|line| run_line(&loaded, args, line, seeds, &round_dir))
        .collect();

    let table = render_round(&args.name, &rows);
    print!("{table}");
    if let Err(e) = std::fs::create_dir_all(&round_dir)
        .and_then(|()| std::fs::write(round_dir.join("round.txt"), &table))
    {
        eprintln!("playtest round: cannot write round.txt: {e}");
        return Ok(ExitCode::from(2));
    }
    println!("round: {}", round_dir.display());

    let failed_lines = rows.iter().filter(|r| r.errors > 0).count();
    let failed_replays = rows.iter().filter(|r| r.replay_failed > 0).count();
    if failed_lines > 0 {
        eprintln!(
            "playtest round {}: {failed_lines} scenario(s) did not start or finish all their runs",
            args.name
        );
        return Ok(ExitCode::from(2));
    }
    if failed_replays > 0 {
        eprintln!(
            "playtest round {}: {failed_replays} scenario(s) had a replay that did not reproduce",
            args.name
        );
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::from(0))
}

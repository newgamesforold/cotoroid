// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use clap::{Args, Subcommand};
use cotoroid_content::plot::{self, PlotGraph};
use cotoroid_core::{PlayerSpec, World};
use cotoroid_playtest::{
    Observation, POLICY_VERSION, PlaytestError, PlaytestReplayer, PlaytestReport, PlaytestRunner,
    Policy, RECORDING_FORMAT_VERSION, REPLAY_OK, RecordingHeader, RecordingWriter, RoutePolicy,
    ScenarioConfig, SeedOutcome, SeedRange, StartKind, SweepRow, SweepSettings, SweepSummary,
    TerminalOutcome, TickRange, detect_build_info, event_lines, final_digest, plan_sweep,
    resolve_run_dir, seed_run_name, validate_run_name,
};
use cotoroid_protocol::PROTOCOL_VERSION;
use cotoroid_resources::{ProfileId, ResourceManager, StackOptions};

use crate::context::{ConfigArgs, Loaded, load_from_cwd};
use crate::module_sheet::PcFlags;
use crate::playtest_start::{StartArgs, build_world, resolve_start};

/// Scenario name of the world that needs no game content (tests, tooling).
const SYNTHETIC: &str = "synthetic";

/// Command-line arguments for `playtest`.
#[derive(Debug, Args)]
pub struct PlaytestArgs {
    #[command(subcommand)]
    pub action: PlaytestAction,
}

#[derive(Debug, Subcommand)]
pub enum PlaytestAction {
    /// Run a playtest scenario with the bot policy and record execution.
    Run(Box<RunArgs>),
    /// Replay a recorded playtest run with policy disabled.
    Replay(ReplayArgs),
    /// Run the policy for each seed of a range and summarise the outcomes.
    Sweep(Box<SweepArgs>),
    /// Compare two sweep summaries seed by seed (how many seeds moved).
    Compare(CompareArgs),
    /// Run the sweeps of a plan file (one scenario per line) and print one
    /// combined table.
    Round(Box<crate::playtest_round::RoundArgs>),
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Scenario preset: "endar-spire" (KotOR I), "peragus" (KotOR II) or "synthetic".
    #[arg(long, default_value = "endar-spire")]
    pub scenario: String,
    /// Profile override (a profile name such as "k1-patched" or "k2-vanilla").
    #[arg(long)]
    pub profile: Option<String>,
    /// RNG seed.
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// Run recording name (ASCII alphanumeric, '_', '-', max 64).
    #[arg(long)]
    pub name: String,
    /// Act on combat hints (ADR-0047 am. 4): equip the better weapon or change
    /// target when the attack would be wasted. Off by default; the recording's
    /// policy version says so (`+act-on-hints`).
    #[arg(long)]
    pub act_on_hints: bool,
    /// Destination module resref that ends the run. Overrides the scenario
    /// preset's destination.
    #[arg(long, value_name = "MODULE")]
    pub destination: Option<String>,
    /// Hard tick limit of the run. Overrides the scenario preset (216,000).
    #[arg(long, value_name = "TICKS")]
    pub max_ticks: Option<u64>,
    /// How minigame modules are run: `off` (default), `win`, `lose` or
    /// `play` (the real minigame, played by the bot, route-v37; ADR-0049). Recorded in the header; a replay
    /// applies the same word.
    #[arg(long, value_name = "WORD")]
    pub minigame: Option<String>,
    /// How the player's levels are spent: `auto` (default), or parts joined by
    /// `+`: `hold-jedi[:N]` keeps pending levels from level N (default 6) until
    /// the content gives a Force class, `picks[:LABELS]` prefers listed feats.
    #[arg(long, value_name = "WORD")]
    pub build: Option<String>,
    /// (route-v21) A goal plan file: the run follows its milestones in order,
    /// is measured by those it reaches, and completes at its last main
    /// milestone (the destination is then not used). Recorded in the header.
    #[arg(long, value_name = "FILE")]
    pub goals: Option<std::path::PathBuf>,
    /// `MILESTONE:NAME`: end the run when the goal plan reaches MILESTONE
    /// and write the world as the Cotoroid save NAME (a bare name, in the
    /// configured saves folder): the start of a harness for what follows.
    #[arg(long, value_name = "MILESTONE:NAME", requires = "goals")]
    pub save_at_goal: Option<String>,
    /// `NAME`: when the run ends without the save of `--save-at-goal`
    /// (stalled, out of ticks, the party down), write the world it ended in
    /// as the Cotoroid save NAME, to look into what held it.
    #[arg(long, value_name = "NAME")]
    pub save_at_stop: Option<String>,
    /// Player options (`--pc-class`, `--pc-skill`, ...); recorded in the
    /// recording header so a replay builds the same player.
    #[command(flatten)]
    pub pc: PcFlags,
    /// Where the world comes from: a new game (default) or a save.
    #[command(flatten)]
    pub start: StartArgs,
}

#[derive(Debug, Args)]
pub struct ReplayArgs {
    /// Recorded run name to replay.
    #[arg(long)]
    pub name: String,
    /// Print the core events of the ticks FROM..TO (both included) while the
    /// replay verifies, one `t=<tick> <event as JSON>` line each. Read a
    /// recorded failure without re-running a policy; the digests are not
    /// affected.
    #[arg(long, value_name = "FROM..TO")]
    pub events: Option<String>,
}

#[derive(Debug, Args)]
pub struct SweepArgs {
    /// Sweep name (ASCII alphanumeric, '_', '-'). The recording of seed N is
    /// `NAME-seedN`; the summary is `sweeps/NAME/summary.json` and
    /// `summary.txt` under the playtest logs.
    #[arg(long)]
    pub name: String,
    /// Seeds to run, `A..B` (both included, so `1..40` is forty runs) or one
    /// seed.
    #[arg(long, value_name = "A..B")]
    pub seeds: String,
    /// Scenario preset: "endar-spire" (KotOR I), "peragus" (KotOR II) or "synthetic".
    #[arg(long, default_value = "endar-spire")]
    pub scenario: String,
    /// Profile override (a profile name such as "k1-patched" or "k2-vanilla").
    #[arg(long)]
    pub profile: Option<String>,
    /// Destination module resref that ends each run. Overrides the scenario
    /// preset's destination.
    #[arg(long, value_name = "MODULE")]
    pub destination: Option<String>,
    /// Hard tick limit of each run. Overrides the scenario preset (216,000).
    #[arg(long, value_name = "TICKS")]
    pub max_ticks: Option<u64>,
    /// How minigame modules are run: `off` (default), `win`, `lose` or `play`.
    #[arg(long, value_name = "WORD")]
    pub minigame: Option<String>,
    /// How the player's levels are spent: `auto` (default), or parts joined by
    /// `+`: `hold-jedi[:N]` keeps pending levels from level N (default 6) until
    /// the content gives a Force class, `picks[:LABELS]` prefers listed feats.
    #[arg(long, value_name = "WORD")]
    pub build: Option<String>,
    /// (route-v21) A goal plan file: the run follows its milestones in order,
    /// is measured by those it reaches, and completes at its last main
    /// milestone (the destination is then not used). Recorded in the header.
    #[arg(long, value_name = "FILE")]
    pub goals: Option<std::path::PathBuf>,
    /// Replay every recording once its run ends and record the verdict.
    #[arg(long)]
    pub replay: bool,
    /// Seeds played at the same time (default 1). The results and the summary
    /// are in seed order and the same as a serial sweep's.
    #[arg(long, default_value_t = 1, value_name = "N")]
    pub jobs: usize,
    /// Player options, as for `playtest run`.
    #[command(flatten)]
    pub pc: PcFlags,
    /// Where the worlds come from, as for `playtest run`.
    #[command(flatten)]
    pub start: StartArgs,
}

#[derive(Debug, Args)]
pub struct CompareArgs {
    /// The first sweep: a sweep name under the playtest logs, or the path of
    /// a `summary.json` (or the folder that holds it).
    pub a: String,
    /// The second sweep, in the same forms.
    pub b: String,
}

/// Fallback passive policy that submits Wait commands until destination or timeout.
struct PassivePolicy;

impl Policy for PassivePolicy {
    fn name(&self) -> &'static str {
        POLICY_VERSION
    }

    fn decide(&mut self, _obs: &Observation<'_>) -> cotoroid_playtest::Decision {
        cotoroid_playtest::Decision {
            queries: Vec::new(),
            commands: vec![cotoroid_protocol::CoreCommand::Wait],
            reasons: vec![cotoroid_playtest::DecisionReason {
                code: "passive_wait".to_string(),
                explanation: "waiting".to_string(),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: None,
        }
    }
}

/// Dispatches the `playtest` command.
///
/// # Errors
/// Returns error on unexpected runner or configuration failures.
pub fn run(args: &PlaytestArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.action {
        PlaytestAction::Run(run_args) => execute_run(run_args, config_args),
        PlaytestAction::Replay(replay_args) => execute_replay(replay_args, config_args),
        PlaytestAction::Sweep(sweep_args) => execute_sweep(sweep_args, config_args),
        PlaytestAction::Compare(compare_args) => execute_compare(compare_args, config_args),
        PlaytestAction::Round(round_args) => {
            crate::playtest_round::execute_round(round_args, config_args)
        }
    }
}

/// What every run of a command shares: the scenario, the profile and the
/// player, checked once.
pub(crate) struct Prepared {
    pub(crate) scenario_config: ScenarioConfig,
    pub(crate) synthetic: bool,
    pub(crate) profile_id: ProfileId,
    pub(crate) player_spec: PlayerSpec,
}

/// Resolves the scenario, destination, profile and player options. `start`
/// is where the world comes from when it is a save: the save names the start
/// module and the run needs an explicit destination.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare(
    loaded: &Loaded,
    scenario: &str,
    profile: Option<&str>,
    destination: Option<&str>,
    max_ticks: Option<u64>,
    minigame: Option<&str>,
    build: Option<&str>,
    goals: Option<&std::path::Path>,
    pc: &PcFlags,
    start: Option<(StartKind, &str)>,
) -> Result<Prepared, String> {
    let profile_id = if let Some(p) = profile {
        ProfileId::parse(p).ok_or_else(|| {
            format!(
                "invalid profile `{p}` (a profile name such as k1-patched, k1-vanilla, k2-vanilla)"
            )
        })?
    } else {
        loaded.config.content_profile
    };

    for (name, game) in [
        ("endar-spire", cotoroid_resources::GameId::K1),
        ("peragus", cotoroid_resources::GameId::K2),
    ] {
        if scenario.eq_ignore_ascii_case(name) && profile_id.game() != game {
            return Err(format!(
                "scenario `{name}` is {}; profile `{profile_id}` is {}",
                game.title(),
                profile_id.game().title()
            ));
        }
    }
    let synthetic = scenario.eq_ignore_ascii_case(SYNTHETIC);
    let mut scenario_config = if scenario.eq_ignore_ascii_case("endar-spire") {
        ScenarioConfig::endar_spire(profile_id.as_str())
    } else if scenario.eq_ignore_ascii_case("peragus") {
        ScenarioConfig::peragus(profile_id.as_str())
    } else if synthetic {
        ScenarioConfig::synthetic(1000)
    } else {
        return Err(format!("unknown scenario `{scenario}`"));
    };
    if let Some(dest) = destination {
        scenario_config.destination_module = dest.to_ascii_lowercase();
    }
    if let Some(t) = max_ticks {
        scenario_config.max_ticks = t;
    }
    if let Some(word) = minigame {
        let mode = cotoroid_core::minigame::MinigameMode::from_word(word)
            .ok_or_else(|| format!("--minigame wants off, win, lose or play, not `{word}`"))?;
        scenario_config.minigame = mode.word().to_string();
    }
    if let Some(word) = build {
        scenario_config.build = cotoroid_playtest::BuildPlan::parse(word)?;
    }
    if let Some(path) = goals {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("--goals: cannot read {}: {e}", path.display()))?;
        let plan = cotoroid_playtest::GoalPlan::parse(&text)
            .map_err(|e| format!("--goals {}: {e}", path.display()))?;
        scenario_config.goals = Some(plan);
    }
    let player_spec = pc.spec().map_err(|e| e.to_string())?;
    if let Some((kind, name)) = start.filter(|(k, _)| *k != StartKind::NewGame) {
        let flag = if kind == StartKind::CotoroidSave {
            "--from-cotoroid-save"
        } else {
            "--from-save"
        };
        if player_spec != PlayerSpec::default() {
            return Err(format!(
                "--pc-* cannot be combined with {flag}: the save holds the player"
            ));
        }
        if synthetic {
            return Err(format!("{flag} cannot start the synthetic scenario"));
        }
        if destination.is_none() && goals.is_none() {
            return Err(format!(
                "{flag} needs --destination: the preset's destination is the end of the Endar Spire"
            ));
        }
        let resolved = resolve_start(loaded, kind, name)?;
        scenario_config.start_module = resolved.module.clone();
        scenario_config.allowed_modules = vec![resolved.module];
        scenario_config.start_kind = kind;
        scenario_config.start_name = name.to_string();
        scenario_config.start_sha256 = resolved.sha256;
    }
    Ok(Prepared {
        scenario_config,
        synthetic,
        profile_id,
        player_spec,
    })
}

/// Sets the host option for minigame modules from a scenario's word (empty is
/// `off`).
pub(crate) fn apply_minigame_word(world: &mut World, word: &str) -> Result<(), String> {
    if word.is_empty() {
        return Ok(());
    }
    let mode = cotoroid_core::minigame::MinigameMode::from_word(word)
        .ok_or_else(|| format!("unknown minigame word `{word}` in the scenario"))?;
    world.set_minigame_stand_in(mode);
    Ok(())
}

/// Builds the plot graph a command's runs share: it depends on the content
/// and not on the seed, so a sweep builds it once. The graph's analysis runs
/// from the scenario's start module.
pub(crate) fn plot_graph(loaded: &Loaded, prepared: &Prepared) -> Result<PlotGraph, String> {
    if prepared.synthetic {
        return Ok(PlotGraph::new(SYNTHETIC));
    }
    let profile = loaded.config.profile(prepared.profile_id);
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .map_err(|e| format!("cannot open profile {}: {e}", profile.id))?;
    plot::run_plot(
        &mut manager,
        &profile.id.to_string(),
        Some(&prepared.scenario_config.start_module),
    )
    .map(|run| run.graph)
    .map_err(|e| {
        format!(
            "plot graph build failed from `{}`: {e}",
            prepared.scenario_config.start_module
        )
    })
}

/// Plays one seed of `prepared` and records it in `run_dir`.
pub(crate) fn play_seed(
    loaded: &Loaded,
    prepared: &Prepared,
    graph: &PlotGraph,
    seed: u64,
    run_dir: &Path,
    act_on_hints: bool,
) -> Result<PlaytestReport, String> {
    play_seed_to(loaded, prepared, graph, seed, run_dir, act_on_hints, None).map(|(r, _)| r)
}

/// [`play_seed`], ending at the milestone `stop_at_goal` if it is given, and
/// handing back the world as the run left it.
pub(crate) fn play_seed_to(
    loaded: &Loaded,
    prepared: &Prepared,
    graph: &PlotGraph,
    seed: u64,
    run_dir: &Path,
    act_on_hints: bool,
    stop_at_goal: Option<&str>,
) -> Result<(PlaytestReport, World), String> {
    let scenario_config = prepared.scenario_config.clone();
    let player_spec = prepared.player_spec.clone();

    // A Cotoroid save carries the dice key of the run that saved it: the
    // seed re-keys the dice, and the scenario records that it did.
    let mut scenario_config = scenario_config;
    if scenario_config.start_kind == StartKind::CotoroidSave {
        scenario_config.reseed = Some(seed);
    }

    let (world, fingerprints) = if prepared.synthetic {
        (World::synthetic(seed), BTreeMap::new())
    } else {
        let built = build_world(loaded, &scenario_config, &player_spec, seed)?;
        (built.world, built.fingerprints)
    };

    let (build_commit, dirty) = detect_build_info(
        &std::env::current_dir().unwrap_or_else(|_| loaded.config.lab_root.clone()),
    );
    let header = RecordingHeader {
        format_version: RECORDING_FORMAT_VERSION,
        build_commit,
        dirty,
        protocol_version: PROTOCOL_VERSION,
        policy_version: if act_on_hints {
            format!("{POLICY_VERSION}+act-on-hints")
        } else {
            POLICY_VERSION.to_string()
        },
        scenario: scenario_config.clone(),
        player_spec,
        seed,
        content_fingerprints: fingerprints,
    };

    let mut writer = RecordingWriter::create(run_dir, &header)
        .map_err(|e| format!("cannot initialize recording at {}: {e}", run_dir.display()))?;

    let mut runner = PlaytestRunner::new(world, scenario_config, graph);
    runner.stop_at_goal = stop_at_goal.map(str::to_owned);
    let mut policy: Box<dyn Policy> = if prepared.synthetic {
        Box::new(PassivePolicy)
    } else {
        Box::new(RoutePolicy::for_scenario(&runner.scenario).with_act_on_hints(act_on_hints))
    };

    let report = runner
        .run(policy.as_mut(), Some(&mut writer))
        .map_err(|e| format!("failure during execution: {e}"))?;
    Ok((report, runner.world))
}

fn execute_run(args: &RunArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = match load_from_cwd(config_args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("playtest: cannot load configuration: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    let approved_logs = loaded.config.lab_root.join("private").join("logs");
    let run_dir = match resolve_run_dir(&loaded.config.playtest_logs, &approved_logs, &args.name) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("playtest run: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    let mut prepared = match prepare(
        &loaded,
        &args.scenario,
        args.profile.as_deref(),
        args.destination.as_deref(),
        args.max_ticks,
        args.minigame.as_deref(),
        args.build.as_deref(),
        args.goals.as_deref(),
        &args.pc,
        args.start.request(),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("playtest run: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    prepared.scenario_config.bring_forward = args.start.bring_forward;

    let graph = match plot_graph(&loaded, &prepared) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("playtest run: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let save_at_goal = match args.save_at_goal.as_deref().map(|t| {
        t.split_once(':')
            .filter(|(m, n)| !m.trim().is_empty() && !n.trim().is_empty())
            .ok_or_else(|| format!("--save-at-goal {t}: expected MILESTONE:NAME"))
            .and_then(|(m, n)| {
                crate::cotoroid_saves::destination(&loaded.config, n.trim())
                    .map(|p| (m.trim().to_owned(), p))
                    .map_err(|e| format!("--save-at-goal {t}: {e}"))
            })
    }) {
        None => None,
        Some(Ok(v)) => Some(v),
        Some(Err(e)) => {
            eprintln!("playtest run: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let save_at_stop = match args
        .save_at_stop
        .as_deref()
        .map(|n| crate::cotoroid_saves::destination(&loaded.config, n.trim()))
        .transpose()
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("playtest run: --save-at-stop: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let (report, world) = match play_seed_to(
        &loaded,
        &prepared,
        &graph,
        args.seed,
        &run_dir,
        args.act_on_hints,
        save_at_goal.as_ref().map(|(m, _)| m.as_str()),
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("playtest run: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    println!(
        "playtest run {}: outcome={:?}, ticks={}, commands={}, decisions={}, checkpoints={}",
        args.name,
        report.outcome,
        report.final_tick,
        report.commands_sent,
        report.decisions_made,
        report.checkpoints_recorded
    );
    let at_goal = report
        .diagnostics
        .iter()
        .any(|d| d.contains("(--save-at-goal)"));
    let mut world = Some(world);
    if !at_goal
        && let Some(path) = &save_at_stop
        && let Some(world) = world.take()
    {
        let start = format!("playtest {} seed {}, as it ended", args.name, args.seed);
        match save_when_settled(world, &prepared.scenario_config.profile, &start, path) {
            Ok((tick, bytes)) => println!(
                "cotoroid save: the run's end, tick {tick} -> {} ({bytes} bytes)",
                path.display()
            ),
            Err(e) => eprintln!("playtest run: --save-at-stop: {e}"),
        }
    }
    if let Some((milestone, path)) = &save_at_goal {
        let Some(world) = world.filter(|_| at_goal) else {
            eprintln!("playtest run: milestone `{milestone}` was not reached; nothing saved");
            return Ok(ExitCode::from(1));
        };
        let start = format!("playtest {} seed {}", args.name, args.seed);
        match save_when_settled(world, &prepared.scenario_config.profile, &start, path) {
            Ok((tick, bytes)) => println!(
                "cotoroid save: milestone `{milestone}`, tick {tick} -> {} ({bytes} bytes)",
                path.display()
            ),
            Err(e) => {
                eprintln!("playtest run: {e}");
                return Ok(ExitCode::from(2));
            }
        }
    }

    Ok(ExitCode::from(report.outcome.exit_code() as u8))
}

/// Ticks a world may be stepped, with no command, until it can be saved: a
/// milestone can be met in the middle of a script or a party arrival.
const SETTLE_TICKS: u64 = 600;

/// Writes `world` to `path` as a Cotoroid save, stepping it with no command
/// while it is mid-step (a script running, members arriving). Returns the
/// tick saved at and the file's size.
fn save_when_settled(
    mut world: World,
    profile: &str,
    start: &str,
    path: &Path,
) -> Result<(u64, u64), String> {
    use cotoroid_core::world_save::{SaveError, SaveInfo, save_world_to};
    let info = SaveInfo {
        profile: profile.to_owned(),
        origin: cotoroid_core::world_save::RunOrigin::tool(start),
        driver: None,
        mod_set: None,
    };
    for _ in 0..=SETTLE_TICKS {
        match save_world_to(&world, &info, path) {
            Ok((header, bytes)) => return Ok((header.tick, bytes)),
            Err(SaveError::MidStep(_)) => {
                let _ = world.step(&[]);
            }
            Err(e) => return Err(format!("cannot save at tick {}: {e}", world.tick().0)),
        }
    }
    Err(format!(
        "the world did not settle within {SETTLE_TICKS} ticks; nothing saved"
    ))
}

/// How a replay ended.
enum ReplayVerdict {
    /// Every checkpoint reproduced.
    Ok(PlaytestReport),
    /// A checkpoint interval diverged.
    Mismatch {
        interval_start: u64,
        interval_end: u64,
        expected: String,
        actual: String,
    },
    /// The replay could not be done (configuration, content or recording).
    Failed(String),
}

/// Replays the recording `name` in `run_dir`, printing the events of `events`
/// as it goes.
fn replay_run(
    loaded: &Loaded,
    run_dir: &Path,
    name: &str,
    events: Option<TickRange>,
) -> ReplayVerdict {
    match replay_run_inner(loaded, run_dir, name, events) {
        Ok(v) => v,
        Err(e) => ReplayVerdict::Failed(e),
    }
}

fn replay_run_inner(
    loaded: &Loaded,
    run_dir: &Path,
    name: &str,
    events: Option<TickRange>,
) -> Result<ReplayVerdict, String> {
    let header = cotoroid_playtest::load_recording_header(run_dir).map_err(|e| e.to_string())?;

    // The world comes from the scenario alone, as in the run: a new game or
    // the same save (refused when its hash changed or this build refuses it).
    let (world, current) = if header.scenario.name == SYNTHETIC {
        (World::synthetic(header.seed), BTreeMap::new())
    } else {
        let built = build_world(loaded, &header.scenario, &header.player_spec, header.seed)
            .map_err(|e| format!("{name}: {e}"))?;
        // Refuse a recording made against other content before stepping anything.
        (built.world, built.fingerprints)
    };

    let mut replayer = PlaytestReplayer::open(run_dir, world).map_err(|e| e.to_string())?;
    replayer
        .check_content(&current)
        .map_err(|e| format!("{name}: {e}"))?;

    // The observer only reads the events the digests already cover.
    let stdout = std::io::stdout();
    let mut observer = |tick: u64, step_events: &[cotoroid_protocol::CoreEvent]| {
        if let Some(range) = events {
            let mut out = stdout.lock();
            for line in event_lines(range, tick, step_events) {
                // A closed pipe (`| head`) must not stop the verification.
                let _ = writeln!(out, "{line}");
            }
        }
    };

    match replayer.replay_observed(&mut observer) {
        Ok(report) => Ok(ReplayVerdict::Ok(report)),
        Err(PlaytestError::ReplayMismatch {
            interval_start,
            interval_end,
            expected,
            actual,
        }) => Ok(ReplayVerdict::Mismatch {
            interval_start,
            interval_end,
            expected,
            actual,
        }),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

fn execute_replay(args: &ReplayArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = match load_from_cwd(config_args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("playtest replay: cannot load configuration: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    if let Err(e) = validate_run_name(&args.name) {
        eprintln!("playtest replay: {e}");
        return Ok(ExitCode::from(2));
    }
    let events = match args.events.as_deref().map(TickRange::parse).transpose() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("playtest replay: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    let run_dir = loaded.config.playtest_logs.join(&args.name);
    if !run_dir.exists() {
        eprintln!(
            "playtest replay: recording `{}` does not exist at {}",
            args.name,
            run_dir.display()
        );
        return Ok(ExitCode::from(2));
    }

    match replay_run(&loaded, &run_dir, &args.name, events) {
        ReplayVerdict::Ok(report) => {
            println!(
                "playtest replay {}: OK, verified {} checkpoints through tick {}",
                args.name, report.checkpoints_recorded, report.final_tick
            );
            Ok(ExitCode::from(0))
        }
        ReplayVerdict::Mismatch {
            interval_start,
            interval_end,
            expected,
            actual,
        } => {
            eprintln!(
                "playtest replay {}: MISMATCH in checkpoint interval {}..={}\nexpected digest: {}\nactual digest:   {}",
                args.name, interval_start, interval_end, expected, actual
            );
            Ok(ExitCode::from(1))
        }
        ReplayVerdict::Failed(e) => {
            eprintln!("playtest replay: {e}");
            Ok(ExitCode::from(2))
        }
    }
}

/// What a sweep of one scenario needs besides the seeds.
pub(crate) struct SweepJob<'a> {
    pub(crate) loaded: &'a Loaded,
    pub(crate) prepared: &'a Prepared,
    pub(crate) graph: &'a PlotGraph,
    /// The recording of seed N is `<prefix>-seedN`.
    pub(crate) prefix: &'a str,
    pub(crate) seeds: SeedRange,
    pub(crate) replay: bool,
    /// Seeds played at the same time (at least 1).
    pub(crate) jobs: usize,
    pub(crate) settings: &'a SweepSettings,
    pub(crate) summary_dir: &'a Path,
}

/// Plays one seed, records it and, with `replay`, replays the recording.
fn sweep_seed(job: &SweepJob<'_>, seed: u64) -> SeedOutcome {
    let run_name = seed_run_name(job.prefix, seed);
    let run_dir = job.loaded.config.playtest_logs.join(&run_name);
    let (mut row, cycling, no_progress) =
        match play_seed(job.loaded, job.prepared, job.graph, seed, &run_dir, false) {
            Ok(report) => {
                let digest = final_digest(&run_dir).unwrap_or_default();
                let cycling = report.outcome == TerminalOutcome::Cycling;
                let no_progress = report.outcome == TerminalOutcome::NoProgress;
                (
                    SweepRow::from_report(seed, run_name.clone(), &report, digest)
                        .with_final_from(&run_dir),
                    cycling,
                    no_progress,
                )
            }
            Err(e) => (
                SweepRow::from_error(seed, run_name.clone(), e),
                false,
                false,
            ),
        };
    if job.replay && row.error.is_none() {
        row.replay = Some(match replay_run(job.loaded, &run_dir, &run_name, None) {
            ReplayVerdict::Ok(_) => REPLAY_OK.to_string(),
            ReplayVerdict::Mismatch {
                interval_start,
                interval_end,
                ..
            } => format!("MISMATCH {interval_start}..={interval_end}"),
            ReplayVerdict::Failed(e) => format!("ERROR {e}"),
        });
    }
    eprintln!(
        "playtest sweep {}: seed {seed}: {} after {} ticks{}{}",
        job.prefix,
        row.outcome,
        row.ticks,
        row.replay
            .as_deref()
            .map_or_else(String::new, |r| format!(", replay {r}")),
        row.error
            .as_deref()
            .map_or_else(String::new, |e| format!(" [{e}]")),
    );
    SeedOutcome {
        row,
        cycling,
        no_progress,
    }
}

/// Plays every seed of `job` on `job.jobs` threads and returns the outcomes
/// in seed order, the same whatever the number of threads: each seed has its
/// own world, and nothing is shared but the plot graph and the configuration,
/// which are only read. The summary is rewritten after each seed with the
/// rows done so far, in seed order.
///
/// # Errors
/// The summary cannot be written.
pub(crate) fn run_sweep(job: &SweepJob<'_>) -> Result<Vec<SeedOutcome>, String> {
    let seeds: Vec<u64> = job.seeds.seeds().collect();
    let threads = job.jobs.clamp(1, seeds.len());
    let done: Mutex<Vec<Option<SeedOutcome>>> = Mutex::new(vec![None; seeds.len()]);
    let failure: Mutex<Option<String>> = Mutex::new(None);
    let next = AtomicUsize::new(0);

    let finish = |index: usize, outcome: SeedOutcome| {
        let mut slots = done
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots[index] = Some(outcome);
        let rows: Vec<SweepRow> = slots.iter().flatten().map(|o| o.row.clone()).collect();
        if let Err(e) = SweepSummary::new(job.settings, rows).write(job.summary_dir) {
            let mut f = failure
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            f.get_or_insert_with(|| format!("cannot write the summary: {e}"));
        }
    };
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::SeqCst);
            let Some(&seed) = seeds.get(index) else {
                break;
            };
            finish(index, sweep_seed(job, seed));
        }
    };
    if threads == 1 {
        work();
    } else {
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(work);
            }
        });
    }

    if let Some(e) = failure
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        return Err(e);
    }
    Ok(done
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .into_iter()
        .flatten()
        .collect())
}

/// The summary settings of one sweep of `prepared`.
pub(crate) fn sweep_settings(
    loaded: &Loaded,
    prepared: &Prepared,
    name: &str,
    seeds: SeedRange,
    replay_checked: bool,
) -> SweepSettings {
    let (build_commit, dirty) = detect_build_info(
        &std::env::current_dir().unwrap_or_else(|_| loaded.config.lab_root.clone()),
    );
    SweepSettings {
        name: name.to_string(),
        scenario: prepared.scenario_config.name.clone(),
        profile: if prepared.synthetic {
            SYNTHETIC.to_string()
        } else {
            prepared.profile_id.as_str().to_string()
        },
        destination: prepared.scenario_config.destination_module.clone(),
        policy_version: POLICY_VERSION.to_string(),
        protocol_version: PROTOCOL_VERSION,
        build_commit,
        dirty,
        player_spec: prepared.player_spec.clone(),
        seeds,
        replay_checked,
    }
}

fn execute_sweep(args: &SweepArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = match load_from_cwd(config_args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("playtest: cannot load configuration: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let seeds = match SeedRange::parse(&args.seeds) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("playtest sweep: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    if args.jobs == 0 {
        eprintln!("playtest sweep: --jobs wants at least 1");
        return Ok(ExitCode::from(2));
    }
    let approved_logs = loaded.config.lab_root.join("private").join("logs");
    let plan = match plan_sweep(
        &loaded.config.playtest_logs,
        &approved_logs,
        &args.name,
        seeds,
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("playtest sweep: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let mut prepared = match prepare(
        &loaded,
        &args.scenario,
        args.profile.as_deref(),
        args.destination.as_deref(),
        args.max_ticks,
        args.minigame.as_deref(),
        args.build.as_deref(),
        args.goals.as_deref(),
        &args.pc,
        args.start.request(),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("playtest sweep: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    prepared.scenario_config.bring_forward = args.start.bring_forward;
    let graph = match plot_graph(&loaded, &prepared) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("playtest sweep: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    let settings = sweep_settings(&loaded, &prepared, &args.name, seeds, args.replay);
    let job = SweepJob {
        loaded: &loaded,
        prepared: &prepared,
        graph: &graph,
        prefix: &args.name,
        seeds,
        replay: args.replay,
        jobs: args.jobs,
        settings: &settings,
        summary_dir: &plan.summary_dir,
    };
    let rows: Vec<SweepRow> = match run_sweep(&job) {
        Ok(outcomes) => outcomes.into_iter().map(|o| o.row).collect(),
        Err(e) => {
            eprintln!("playtest sweep: {e}");
            return Ok(ExitCode::from(2));
        }
    };

    let summary = SweepSummary::new(&settings, rows);
    print!("{}", summary.render_text());
    println!("summary: {}", plan.summary_dir.display());

    let failed_run = summary.totals.errors > 0
        || summary
            .rows
            .iter()
            .any(|r| r.replay.as_deref().is_some_and(|v| v.starts_with("ERROR")));
    Ok(ExitCode::from(if failed_run {
        2
    } else {
        u8::from(summary.has_replay_mismatch())
    }))
}

/// Finds the `summary.json` named by a `playtest compare` argument.
fn summary_path(logs: &Path, arg: &str) -> std::path::PathBuf {
    let direct = Path::new(arg);
    if direct.is_file() {
        return direct.to_path_buf();
    }
    if direct.is_dir() {
        return direct.join("summary.json");
    }
    logs.join(cotoroid_playtest::SWEEP_DIR)
        .join(arg)
        .join("summary.json")
}

fn execute_compare(args: &CompareArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = match load_from_cwd(config_args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("playtest compare: cannot load configuration: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    let load = |arg: &str| SweepSummary::load(&summary_path(&loaded.config.playtest_logs, arg));
    let (a, b) = match (load(&args.a), load(&args.b)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("playtest compare: {e}");
            return Ok(ExitCode::from(2));
        }
    };
    print!("{}", cotoroid_playtest::compare_sweeps(&a, &b).render());
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::minigame::MinigameMode;

    #[test]
    fn the_scenario_word_sets_the_minigame_option_and_empty_leaves_it_off() {
        let mut world = World::synthetic(1);
        apply_minigame_word(&mut world, "").expect("empty is off");
        assert_eq!(world.minigame_stand_in(), MinigameMode::Off);
        apply_minigame_word(&mut world, "win").expect("win");
        assert_eq!(world.minigame_stand_in(), MinigameMode::Win);
        apply_minigame_word(&mut world, "lose").expect("lose");
        assert_eq!(world.minigame_stand_in(), MinigameMode::Lose);
        apply_minigame_word(&mut world, "play").expect("play");
        assert_eq!(world.minigame_stand_in(), MinigameMode::Play);
    }

    #[test]
    fn an_unknown_minigame_word_in_a_recording_is_an_error() {
        let mut world = World::synthetic(1);
        let e = apply_minigame_word(&mut world, "sideways").expect_err("unknown word");
        assert!(e.contains("sideways"), "{e}");
    }
}

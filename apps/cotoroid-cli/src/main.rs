// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use cotoroid_cli::context::{self, ConfigArgs};
use cotoroid_cli::{
    assets_cmd, content_cmd, doctor, formats_scan, inspect, leak_check, manifest, mods_cmd,
    movies_cmd, ncs_cmd, release_cmd, report_cmd, resources_cmd, rules_cmd, saves_cli, setup_cmd,
    simulate, stride_cmd,
};
use cotoroid_resources::process_env;

#[derive(Debug, Parser)]
#[command(name = "cotoroid-cli", version, about = "Cotoroid developer tooling")]
struct Cli {
    #[command(flatten)]
    config: GlobalConfigArgs,
    #[command(subcommand)]
    command: Command,
}

/// Configuration flags; they have the highest precedence (above the environment
/// variables KOTOR_LAB_ROOT, KOTOR_GAME_ROOT, KOTOR_K1CP_ROOT and the config file).
#[derive(Debug, Args)]
struct GlobalConfigArgs {
    /// Config file to use (default: config/local.paths.toml found upward from the cwd).
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Lab root (overrides KOTOR_LAB_ROOT and the config file).
    #[arg(long, global = true, value_name = "DIR")]
    lab_root: Option<String>,
    /// Install root of the active profile (overrides KOTOR_GAME_ROOT).
    #[arg(long, global = true, value_name = "DIR")]
    game_root: Option<String>,
    /// K1CP release directory (overrides KOTOR_K1CP_ROOT).
    #[arg(long, global = true, value_name = "DIR")]
    k1cp_root: Option<String>,
    /// Content profile: k1-vanilla, k1-patched, k1-modded, k2-vanilla, k2-patched or k2-modded (modded = the set last
    /// applied by `mods apply`). It picks the game too.
    #[arg(long, global = true, value_name = "PROFILE")]
    profile: Option<String>,
    /// Game: k1 or k2. Without --profile, k2 selects k2-patched and k1 the configured KotOR I profile.
    #[arg(long, global = true, value_name = "GAME")]
    game: Option<String>,
}

impl From<GlobalConfigArgs> for ConfigArgs {
    fn from(args: GlobalConfigArgs) -> Self {
        Self {
            config: args.config,
            lab_root: args.lab_root,
            game_root: args.game_root,
            k1cp_root: args.k1cp_root,
            profile: args.profile,
            game: args.game,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run the deterministic synthetic world and print a determinism hash.
    Simulate(SimulateArgs),
    /// Fail if the repository contains game content or private paths.
    LeakCheck(LeakCheckArgs),
    /// Read-only health report on the toolchain, configuration and content.
    Doctor(DoctorArgs),
    /// Hash every file in the content roots into private/manifests/.
    Manifest(ManifestArgs),
    /// Print the shape (or canonical JSON) of a 2DA or GFF file.
    Inspect(inspect::InspectArgs),
    /// Compare two `module run --events-out` dumps and report the first divergence.
    Divergence(cotoroid_cli::divergence::DivergenceArgs),
    /// Format tooling over loose files (`formats scan <dir>`).
    Formats(formats_scan::FormatsArgs),
    /// Resource stack tooling: trace, list, provenance and content probes.
    Resources(resources_cmd::ResourcesArgs),
    /// 2DA-driven D20 rules data: `rules check`, `rules show class`.
    Rules(rules_cmd::RulesArgs),
    /// Compiled scripts: scan, engine-action registry, call-site frequency.
    Ncs(ncs_cmd::NcsArgs),
    /// Bink movies of the resource stack: `movies list`, `movies check`.
    Movies(movies_cmd::MoviesArgs),
    /// Original save folders: scan, index, intake, query.
    Saves(saves_cli::SavesArgs),
    /// The mod manager: `mods scan|status|move|enable|disable|option|folder|plan|apply`.
    Mods(mods_cmd::ModsArgs),
    /// First-run setup: find, check and identify the game, and what it has of the community patches; `setup scan|check|identify|override|choose|status|saves|import-saves|make-identities`.
    Setup(setup_cmd::SetupArgs),
    /// Triage of an in-game report (ADR-0069): `report open <zip> [--to NAME]` prints its details and installs its save.
    Report(report_cmd::ReportArgs),
    /// Release signing (ADR-0061 amendment 7): `release keygen|sign|verify`.
    Release(release_cmd::ReleaseArgs),
    /// glTF + DDS asset cache: `assets convert`, `assets build`.
    Assets(assets_cmd::AssetsArgs),
    /// Content invariants (T2): `content check` over dialogues and the journal.
    Content(content_cmd::ContentArgs),
    // Module loading into the core.
    /// Load a module into the core: `module load|path|far|run`.
    Module(cotoroid_cli::module_cmd::ModuleArgs),
    /// The canonical chain by segments: run one from its stored start, or all; check the seams.
    Chain(cotoroid_cli::chain_cmd::ChainArgs),
    // Deterministic playtest bot.
    /// Run or replay the deterministic playtest bot: `playtest run|replay`.
    Playtest(cotoroid_cli::playtest_cmd::PlaytestArgs),
    // Stride measurement (review E4).
    /// Ground speed implied by the creature walk and run clips, against appearance.2da.
    Stride(stride_cmd::StrideArgs),
}

#[derive(Debug, Args)]
struct SimulateArgs {
    /// Use the built-in synthetic world (required for now).
    #[arg(long)]
    synthetic: bool,
    /// Number of ticks to simulate.
    #[arg(long, default_value_t = 1000)]
    ticks: u64,
    /// Seed for the world's RNG.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

#[derive(Debug, Args)]
struct LeakCheckArgs {
    /// Check only files staged in the Git index (for the pre-commit hook).
    #[arg(long)]
    staged: bool,
}

#[derive(Debug, Args)]
struct DoctorArgs {
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
    /// Exit non-zero if any check failed (warnings never do).
    #[arg(long)]
    strict: bool,
}

#[derive(Debug, Args)]
struct ManifestArgs {
    /// Hash the files and write the manifests (default: dry run).
    #[arg(long)]
    write: bool,
}

/// Wall-clock time is allowed in the CLI (only the simulation crates ban it); it
/// is used solely to report manifest ages in `doctor`.
#[allow(clippy::disallowed_methods)]
fn wall_clock_now() -> SystemTime {
    SystemTime::now()
}

fn main() -> anyhow::Result<ExitCode> {
    const STACK_SIZE: usize = 16 * 1024 * 1024;
    std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(run_main)?
        .join()
        .unwrap_or_else(|e| std::panic::resume_unwind(e))
}

fn run_main() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse_from(cotoroid_cli::args_file::expand(std::env::args_os())?);
    let config_args: ConfigArgs = cli.config.into();
    match cli.command {
        Command::Inspect(args) => inspect::run(&args, &config_args),
        Command::Formats(args) => formats_scan::run(&args, &config_args),
        Command::Resources(args) => resources_cmd::run(&args, &config_args),
        Command::Rules(args) => rules_cmd::run(&args, &config_args),
        Command::Mods(args) => mods_cmd::run(&args, &config_args),
        Command::Setup(args) => setup_cmd::run(&args, &config_args),
        Command::Release(args) => release_cmd::run(&args),
        Command::Assets(args) => assets_cmd::run(&args, &config_args),
        Command::Content(args) => content_cmd::run(&args, &config_args),
        // Module loading into the core.
        Command::Module(args) => cotoroid_cli::module_cmd::run(&args, &config_args),
        Command::Chain(args) => cotoroid_cli::chain_cmd::run(&args, &config_args),
        Command::Playtest(args) => cotoroid_cli::playtest_cmd::run(&args, &config_args),
        Command::Divergence(args) => cotoroid_cli::divergence::run(&args),
        Command::Stride(args) => stride_cmd::run(&args, &config_args),
        Command::Ncs(args) => ncs_cmd::run(&args, &config_args),
        Command::Movies(args) => movies_cmd::run(&args, &config_args),
        Command::Report(args) => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let loaded = context::load(&config_args, &cwd, &process_env())?;
            report_cmd::run(&args, &loaded.config)
        }
        Command::Saves(args) => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let loaded = context::load(&config_args, &cwd, &process_env())?;
            saves_cli::run(&args, &loaded.config)
        }
        Command::Simulate(args) => {
            if !args.synthetic {
                bail!("simulate currently requires --synthetic");
            }
            print!("{}", simulate::render(args.seed, args.ticks)?);
            Ok(ExitCode::SUCCESS)
        }
        Command::LeakCheck(args) => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let lab = context::optional_lab_root(&config_args, &cwd, &process_env())?;
            let report = leak_check::run(&cwd, args.staged, lab.as_deref())?;
            for violation in &report.violations {
                eprintln!("leak-check: {violation}");
            }
            if report.violations.is_empty() {
                println!("leak-check: OK ({} files checked)", report.files_checked);
                Ok(ExitCode::SUCCESS)
            } else {
                eprintln!(
                    "leak-check: FAILED ({} violation(s) in {} files)",
                    report.violations.len(),
                    report.files_checked
                );
                Ok(ExitCode::FAILURE)
            }
        }
        Command::Doctor(args) => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let env = process_env();
            let loaded = context::load(&config_args, &cwd, &env)?;
            let report = doctor::run(&doctor::DoctorInputs {
                config: &loaded.config,
                config_file: loaded.config_file.as_deref(),
                env: &env,
                home: loaded.home.as_deref(),
                toolchain: doctor::probe_toolchain(),
                now: wall_clock_now(),
            });
            if args.json {
                println!("{}", doctor::render_json(&report)?);
            } else {
                print!("{}", doctor::render_text(&report));
            }
            if args.strict && report.has_failures() {
                Ok(ExitCode::FAILURE)
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        Command::Manifest(args) => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let loaded = context::load(&config_args, &cwd, &process_env())?;
            let mut stdout = std::io::stdout().lock();
            manifest::run(&loaded.config, args.write, &mut stdout)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid saves on the command line (ADR-0031):
//!
//! * `module run ... --save-at TICK:PATH` writes a Cotoroid save after tick
//!   TICK (repeatable) and, at the end, prints for each save the hash a run
//!   resumed from it must print (`resume check`);
//! * `module run --from-cotoroid-save PATH --ticks M ...` restores the world
//!   and steps it to tick M (the same command flags as the run that saved;
//!   commands at ticks already stepped are not sent);
//! * `saves cotoroid inspect PATH` prints the header and the counts;
//! * `saves cotoroid size PATH` prints where the payload bytes go;
//! * `saves cotoroid bench-load NAME...` times exact restores by phase.
//!
//! A bare file name (no directory) goes to the configured Cotoroid saves
//! directory (`cotoroid_saves` in `config/local.paths.toml`, default
//! `private/saves/cotoroid/k1`, KotOR II `.../k2`); `.cotsav` is added when no extension is given.
//! A name `run/file` is a save of that run's folder there (ADR-0067).
//! No save is ever written inside `saves/inbox`, `saves/own` or
//! `saves/community` (AGENTS.md rule 2).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use cotoroid_core::dialogue::TalkTable;
use cotoroid_core::world_save::run::{
    RunOutcome, RunPlan, ScriptIds, continue_script_ids, run_resumable_until,
};
use cotoroid_core::world_save::{
    DriverState, RestoreContext, RestoreError, RestoreMode, SaveInfo, inspect_save,
    restore_world_with, save_world,
};
use cotoroid_core::{
    AnsweredPrompt, DialoguePlan, ForcedTransition, LoadOptions, LoadReport, LoadedModule,
    ManagerModuleSource, RunReport, ScheduledCommand, World,
};
use cotoroid_resources::{ContentProfile, ResRef, ResolvedConfig, ResourceManager};
use cotoroid_save::native::{EXTENSION, NativeHeader, NativeSave, runs};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::resources_cmd::stack_options;

/// A save point of `--save-at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavePoint {
    /// The tick after which the world is saved.
    pub tick: u64,
    /// Where.
    pub path: PathBuf,
}

/// The directories a Cotoroid save may never be written into.
fn forbidden(cfg: &ResolvedConfig) -> [PathBuf; 3] {
    ["inbox", "own", "community"].map(|d| cfg.saves_root.join(d))
}

/// Where a save named `text` goes (see the module docs).
///
/// # Errors
///
/// A destination inside `saves/inbox`, `saves/own` or `saves/community`.
pub fn destination(cfg: &ResolvedConfig, text: &str) -> anyhow::Result<PathBuf> {
    if cfg!(windows) && cotoroid_resources::is_msys_drive_path(text) {
        bail!(
            "{text} is a Git Bash path and would be written under C:\\{}; pass a bare save name (it goes to {}) or a Windows path",
            &text[1..2],
            cfg.cotoroid_saves.display()
        );
    }
    let given = PathBuf::from(text);
    let bare = given.parent().is_none_or(|p| p.as_os_str().is_empty());
    let mut path = if bare && !given.is_absolute() {
        cfg.cotoroid_saves.join(&given)
    } else if let Some((Some(run), file)) = runs::split(text)
        && cfg.cotoroid_saves.join(run).is_dir()
    {
        // A save of a run (ADR-0067). A folder of that name here too could be
        // meant as well: never guess.
        if Path::new(run).is_dir() {
            bail!(
                "`{text}` is in the run `{run}` of {} and in a folder here; pass a whole path",
                cfg.cotoroid_saves.display()
            );
        }
        cfg.cotoroid_saves.join(run).join(file)
    } else {
        given
    };
    if path.extension().is_none() {
        path.set_extension(EXTENSION);
    }
    let absolute = if path.is_absolute() {
        path.clone()
    } else {
        std::env::current_dir()
            .context("cannot determine the current directory")?
            .join(&path)
    };
    let target = checked_path(&absolute)?;
    for dir in forbidden(cfg) {
        let dir = checked_path(&dir)?;
        if target.starts_with(&dir) {
            bail!(
                "a Cotoroid save may not be written under {} (AGENTS.md rule 2); choose another path",
                dir.display()
            );
        }
    }
    Ok(path)
}

// Resolve existing ancestors as well as `..`, including junctions/symlinks.
// Comparing Path components avoids rejecting a sibling such as `ownership`.
fn checked_path(path: &Path) -> anyhow::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    let mut ancestor = normalized.as_path();
    let mut missing = Vec::new();
    while !ancestor.exists() {
        missing.push(
            ancestor
                .file_name()
                .context("save destination has no existing ancestor")?,
        );
        ancestor = ancestor
            .parent()
            .context("save destination has no parent")?;
    }
    let mut resolved = ancestor.canonicalize()?;
    for name in missing.into_iter().rev() {
        resolved.push(name);
    }
    #[cfg(windows)]
    {
        resolved = PathBuf::from(resolved.to_string_lossy().to_lowercase());
    }
    Ok(resolved)
}

/// Parses `--save-at TICK:PATH`.
///
/// # Errors
///
/// Malformed text or a forbidden destination.
pub fn parse_save_at(cfg: &ResolvedConfig, text: &str) -> anyhow::Result<SavePoint> {
    let (tick, path) = text
        .split_once(':')
        .with_context(|| format!("expected TICK:PATH, got `{text}`"))?;
    let tick: u64 = tick
        .trim()
        .parse()
        .with_context(|| format!("`{tick}` is not a tick number"))?;
    if path.trim().is_empty() {
        bail!("`--save-at {text}` names no file");
    }
    Ok(SavePoint {
        tick,
        path: destination(cfg, path.trim())?,
    })
}

/// The `--save-at` points of a run, sorted by tick.
///
/// # Errors
///
/// As [`parse_save_at`].
pub fn save_points(config_args: &ConfigArgs, texts: &[String]) -> anyhow::Result<Vec<SavePoint>> {
    if texts.is_empty() {
        return Ok(Vec::new());
    }
    let cfg = load_from_cwd(config_args)?.config;
    let mut points = texts
        .iter()
        .map(|t| parse_save_at(&cfg, t))
        .collect::<anyhow::Result<Vec<_>>>()?;
    points.sort_by_key(|p| p.tick);
    Ok(points)
}

/// The profile's talk table, read through its accessor (overlay-aware).
pub(crate) fn read_talk(profile: &ContentProfile) -> anyhow::Result<Option<Arc<TalkTable>>> {
    let Some(bytes) = profile
        .talk_table_bytes()
        .with_context(|| format!("cannot read the {} talk table", profile.id))?
    else {
        return Ok(None);
    };
    let table = TalkTable::parse(bytes)
        .with_context(|| format!("the {} dialog.tlk is not a talk table", profile.id))?;
    Ok(Some(Arc::new(table)))
}

/// A world restored for `module run --from-cotoroid-save`.
#[derive(Debug)]
pub struct Resumed {
    /// The world, as a load result (the report holds the module, area and
    /// entry point; the load counts are not repeated).
    pub loaded: LoadedModule,
    /// The profile.
    pub profile: String,
    /// The content profile (its talk table is read through it).
    pub content: ContentProfile,
    /// The save's header.
    pub header: NativeHeader,
    /// The file the world was restored from.
    pub save_path: PathBuf,
    /// The driver state it carried.
    pub driver: Option<DriverState>,
}

/// The words of a refused restore. A save refused only because the content
/// differs names `--bring-forward` (ADR-0031 amendment 26).
#[must_use]
pub fn restore_refusal(e: &RestoreError) -> String {
    let mut text = format!("the save cannot be restored ({}): {e}", e.code());
    if e.content_differs() {
        text.push_str(
            "; pass --bring-forward to bring it forward onto this content (ADR-0031 amendment 26)",
        );
    }
    text
}

/// Prints what a restore migrated (ADR-0055) and brought forward (stderr),
/// every step and every item by kind and name: a load from an older build or
/// onto other content is never silent.
pub fn print_brought_forward(restored: &cotoroid_core::world_save::Restored) {
    if let Some(m) = &restored.migrated {
        eprintln!("migrated: {}", m.summary());
        for step in &m.steps {
            eprintln!("migrated: {step}");
        }
    }
    let Some(report) = &restored.brought_forward else {
        return;
    };
    eprintln!(
        "brought forward: {} item(s) of content differ from the save's ({}); content {} -> {}",
        report.changed.len(),
        report.summary(),
        report
            .from_fingerprint
            .get(..16)
            .unwrap_or(&report.from_fingerprint),
        report
            .to_fingerprint
            .get(..16)
            .unwrap_or(&report.to_fingerprint),
    );
    for c in &report.changed {
        eprintln!(
            "brought forward: {} {} `{}`",
            c.change.as_str(),
            c.kind,
            c.name
        );
    }
    for name in &report.nameless {
        eprintln!(
            "brought forward: carried item template `{name}` was not found: the item has no name or description"
        );
    }
}

/// Restores the world of the save at `path` on the active profile, with the
/// talk table of the install root and a module source over the profile;
/// in `mode` (`--bring-forward`, ADR-0031 amendment 26).
///
/// # Errors
///
/// The file, the profile or the restore refuses.
pub fn restore_for_run(
    config_args: &ConfigArgs,
    path: &Path,
    options: &LoadOptions,
    mode: RestoreMode,
) -> anyhow::Result<Resumed> {
    let loaded_cfg = load_from_cwd(config_args)?;
    let profile = loaded_cfg.config.active_profile();
    let save_path = if path.exists() {
        path.to_path_buf()
    } else {
        destination(&loaded_cfg.config, &path.to_string_lossy())?
    };
    let save = NativeSave::read(&save_path)
        .map_err(|e| anyhow::anyhow!("{}: {} ({})", save_path.display(), e, e.code()))?;
    let (mut manager, _report) =
        ResourceManager::open_profile(&profile, stack_options(None, false)?)
            .with_context(|| format!("cannot open the {} profile", profile.id))?;
    if !save.header.module.is_empty() {
        let name = ResRef::new(&save.header.module)
            .with_context(|| format!("`{}` is not a module name", save.header.module))?;
        manager
            .set_module_by_name(Some(&name))
            .with_context(|| format!("cannot open module `{}`", save.header.module))?;
    }
    let talk = read_talk(&profile)?;
    let profile_id = profile.id.to_string();
    let restored = restore_world_with(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: &profile_id,
            talk,
            module_source: None,
        },
        mode,
    )
    .map_err(|e| anyhow::anyhow!("{}", restore_refusal(&e)))?;
    print_brought_forward(&restored);
    // ADR-0054 decision 10: another profile or mod set warns, never refuses
    // by itself.
    if let Some(warning) = cotoroid_core::world_save::save_difference(
        &restored.header,
        &profile_id,
        profile.mod_set_fingerprint().as_deref(),
    ) {
        eprintln!("warning: {warning}");
    }
    let mut world = restored.world;
    // (ADR-0059) The run's history names the save (its bare name).
    world.debug_name_restore(&save_path.to_string_lossy());
    world.attach_module_source(Arc::new(ManagerModuleSource::new(manager, *options)));
    let mut report = LoadReport::default();
    if let Some(view) = world.module_view() {
        report.module.clone_from(&view.module);
        report.area.clone_from(&view.area);
        report.entry = view.entry;
        report.entities = view.entities.len();
    }
    // A run brought forward is a new run: its origin (restored.header.origin)
    // says so, and the header line names the content it now runs on.
    let forward = restored
        .brought_forward
        .as_ref()
        .map(|b| {
            format!(
                " brought forward to content {}",
                b.to_fingerprint.get(..16).unwrap_or(&b.to_fingerprint)
            )
        })
        .unwrap_or_default();
    println!(
        "run header: start cotoroid-save sha256:{} tick {}{forward} ({})",
        save.file_sha256,
        restored.header.tick,
        restored.header.origin.header_line()
    );
    println!(
        "cotoroid save: restored tick {} module {} from {} ({} bytes; {} programs, {} conversations, {} item templates read again)",
        restored.header.tick,
        restored.header.module,
        path.display(),
        std::fs::metadata(&save_path).map_or(0, |m| m.len()),
        restored.content.programs,
        restored.content.dialogues,
        restored.content.item_templates,
    );
    Ok(Resumed {
        loaded: LoadedModule { world, report },
        profile: profile_id,
        content: profile.clone(),
        header: restored.header,
        driver: restored.driver,
        save_path,
    })
}

/// What `module run` hands to [`run`].
#[derive(Debug)]
pub struct SaveRun<'a> {
    /// The scheduled commands.
    pub script: &'a [ScheduledCommand],
    /// The last tick to step.
    pub end_tick: u64,
    /// The reply plan (`--dialogue-choose`).
    pub plan: Option<&'a DialoguePlan>,
    /// The id of the first generated reply.
    pub first_reply_id: u64,
    /// `--force-transition`.
    pub forced: &'a [ForcedTransition],
    /// `--save-at`.
    pub saves: &'a [SavePoint],
    /// The profile (for the header).
    pub profile: &'a str,
    /// The applied mod-set fingerprint (for the header; `k1-modded` only).
    pub mod_set: Option<String>,
    /// How the run began (for the header).
    pub origin: cotoroid_core::world_save::RunOrigin,
    /// The driver of the save the world was restored from.
    pub resumed_driver: Option<DriverState>,
    /// The tick the world was restored at, if it was.
    pub resumed_at: Option<u64>,
    /// The driver a probe run continues from (a probe that was advanced
    /// before, `module_deferred`): the run starts with it instead of the
    /// resumed save's or a new driver.
    pub continue_driver: Option<DriverState>,
    /// What the records of the marks' saves say (`chain_cmd`).
    pub records: &'a crate::chain_cmd::MarkRecords,
    /// Fire the marks and write nothing.
    pub dry_saves: bool,
    /// `--tick-hashes`: per-tick hashes for a run whose only saves are marks.
    pub tick_hashes: bool,
    /// `--party-select auto`: the automatic party choice answers an open
    /// party-selection screen (a function of the world, so nothing of it
    /// is saved; the ids it takes are in the driver state).
    pub party_auto: bool,
    /// `--pazaak play`: the simple Pazaak policy answers an open match.
    pub pazaak_play: bool,
    /// The live words (waits and names, `live_words`) of the run, if any.
    pub live: Option<crate::live_words::Shared>,
    /// Print nothing: a probe run that finds the world at some tick (the
    /// deferred entity words of `module_deferred`).
    pub quiet: bool,
}

/// What a run with saves produced.
#[derive(Debug)]
pub struct SavedRun {
    /// Events, final snapshot and hash.
    pub report: RunReport,
    /// The world after the last tick.
    pub world: World,
    /// The replies sent.
    pub replies: Vec<ScheduledCommand>,
    /// The prompts answered.
    pub prompts: Vec<AnsweredPrompt>,
    /// The commands the party driver sent.
    pub driven: Vec<ScheduledCommand>,
    /// The driver after the last tick (a probe continues from it).
    pub driver: DriverState,
}

/// Runs `world` to the end tick, saving at the save points (see the module
/// docs). Returns what `module run` prints from.
///
/// # Errors
///
/// Hashing, saving or writing fails.
pub fn run(world: World, r: &SaveRun<'_>) -> anyhow::Result<SavedRun> {
    let start_tick = world.tick().0;
    if r.end_tick < start_tick {
        bail!(
            "--ticks {} is before the save's tick {start_tick} (with --from-cotoroid-save, --ticks is the last tick)",
            r.end_tick
        );
    }
    for p in r.saves {
        if p.tick < start_tick || p.tick > r.end_tick {
            bail!(
                "--save-at {} is outside the ticks this run steps ({start_tick}..={})",
                p.tick,
                r.end_tick
            );
        }
    }
    let driver = r
        .continue_driver
        .clone()
        .or_else(|| r.resumed_driver.clone())
        .unwrap_or_else(|| DriverState::starting_at(r.first_reply_id));
    // A script is numbered by position, and a resumed run is given only the
    // words after the save: they take the ids the save's run gave them (the
    // ids reach the CommandResult events and so the hash).
    let script: Vec<ScheduledCommand> = match r.resumed_at {
        Some(at) => {
            let marks = r.resumed_driver.as_ref().map_or(&[][..], |d| &d.script[..]);
            let (script, ids) = continue_script_ids(r.script, at, marks);
            if let (ScriptIds::Differs { saved, given }, false) = (ids, r.quiet) {
                println!(
                    "WARNING: the {given} command words after tick {at} are not the {saved} the save was made with (other ticks or another number); they keep their own ids and the hash may differ from the save's resume check"
                );
            }
            script
        }
        None => r.script.to_vec(),
    };
    let mut lines: Vec<String> = Vec::new();
    let mark_ticks: std::cell::RefCell<Vec<(u64, String)>> = std::cell::RefCell::new(Vec::new());
    let mut save_here = |tick: u64, w: &World, d: &DriverState| -> anyhow::Result<()> {
        if let (Some(l), false) = (&r.live, r.quiet) {
            let due = l.borrow_mut().take_due();
            for (mark, at) in due {
                if r.dry_saves {
                    continue;
                }
                let info = SaveInfo {
                    profile: r.profile.to_owned(),
                    origin: r.origin.clone(),
                    driver: Some(d.clone().with_future_script(&script, tick)),
                    mod_set: r.mod_set.clone(),
                };
                let path = mark.path().to_path_buf();
                let mut save = save_world(w, &info)
                    .map_err(|e| anyhow::anyhow!("cannot save at tick {tick}: {e}"))?;
                stamp(&mut save)?;
                let bytes = save
                    .write(&path)
                    .map_err(|e| anyhow::anyhow!("{}: {e} ({})", path.display(), e.code()))?;
                println!(
                    "cotoroid save: tick {at} -> {} ({bytes} bytes, snapshot {})",
                    path.display(),
                    &save.header.snapshot_hash[..16],
                );
                let side = crate::live_words::sidecar_path(&path);
                let json = serde_json::to_string(&l.borrow().sidecar(tick))
                    .context("cannot encode the wait state")?;
                std::fs::write(&side, json)
                    .with_context(|| format!("cannot write {}", side.display()))?;
                if let Some(digest) = r.records.digests.get(mark.name()) {
                    let snapshot = w.snapshot();
                    let saved_driver = d.clone().with_future_script(&script, tick);
                    crate::chain_cmd::write_record(
                        &path,
                        &crate::chain_cmd::SeamRecord {
                            version: 1,
                            name: mark.name().to_owned(),
                            tick,
                            module: save.header.module.clone(),
                            snapshot_hash: save.header.snapshot_hash.clone(),
                            state_sha256: cotoroid_core::world_save::state_hash(
                                w,
                                Some(&saved_driver),
                            )
                            .map_err(|e| anyhow::anyhow!("{e}"))?,
                            payload_sha256: save.header.payload_sha256.clone(),
                            file_sha256: save.file_sha256.clone(),
                            digest: digest.clone(),
                            build: r.records.build.clone(),
                            tainted: r.records.tainted,
                            state: crate::module_state::render_state(w, &snapshot, false)
                                .lines()
                                .filter(|l| !l.starts_with("state: tick"))
                                .map(str::to_owned)
                                .collect(),
                        },
                    )?;
                }
                mark_ticks.borrow_mut().push((tick, mark.name().to_owned()));
            }
        }
        for p in r.saves.iter().filter(|p| p.tick == tick) {
            let info = SaveInfo {
                profile: r.profile.to_owned(),
                origin: r.origin.clone(),
                driver: (r.plan.is_some()
                    || r.live.is_some()
                    || script.iter().any(|c| c.tick > tick))
                .then(|| d.clone().with_future_script(&script, tick)),
                mod_set: r.mod_set.clone(),
            };
            let mut save = save_world(w, &info)
                .map_err(|e| anyhow::anyhow!("cannot save at tick {tick}: {e}"))?;
            stamp(&mut save)?;
            let bytes = save
                .write(&p.path)
                .map_err(|e| anyhow::anyhow!("{}: {e} ({})", p.path.display(), e.code()))?;
            let line = format!(
                "cotoroid save: tick {tick} -> {} ({bytes} bytes, payload {} bytes, snapshot {}, content {})",
                p.path.display(),
                save.header.payload_bytes,
                &save.header.snapshot_hash[..16],
                &save.header.content_fingerprint[..16],
            );
            println!("{line}");
            lines.push(line);
            if let Some(l) = &r.live {
                let side = crate::live_words::sidecar_path(&p.path);
                let json = serde_json::to_string(&l.borrow().sidecar(tick))
                    .context("cannot encode the wait state")?;
                std::fs::write(&side, json)
                    .with_context(|| format!("cannot write {}", side.display()))?;
            }
        }
        Ok(())
    };
    // A save at the start tick (before any step).
    save_here(start_tick, &world, &driver)?;
    let mut none = |_: u64, _: &World, _: &cotoroid_protocol::WorldSnapshot| Vec::new();
    let mut auto = crate::module_pazaak::driver(r.party_auto, r.pazaak_play);
    let frontend: &mut cotoroid_core::replay::Driver<'_> = if r.party_auto || r.pazaak_play {
        &mut auto
    } else {
        &mut none
    };
    let live = r.live.clone();
    let mut composed = |tick: u64, w: &World, s: &cotoroid_protocol::WorldSnapshot| {
        // The live words come first: a live `--party-select` beats `auto` in the tick the
        // screen is answered (chain restart).
        let mut v = Vec::new();
        if let Some(l) = &live {
            v.extend(l.borrow_mut().step(tick, w));
            v.extend(l.borrow_mut().answer(s));
        }
        let mut auto_part = frontend(tick, w, s);
        if v.iter()
            .any(|c| matches!(c, cotoroid_protocol::CoreCommand::ChooseParty { .. }))
        {
            auto_part.retain(|c| !matches!(c, cotoroid_protocol::CoreCommand::ChooseParty { .. }));
        }
        v.extend(auto_part);
        v
    };
    let mut watcher = |tick: u64, events: &[cotoroid_protocol::CoreEvent]| {
        if let Some(l) = &live {
            l.borrow_mut().watch(tick, events);
        }
    };
    let mut stop = |tick: u64| {
        !r.quiet
            && live
                .as_ref()
                .is_some_and(|l| l.borrow_mut().wants_stop(tick))
    };
    let outcome: RunOutcome = run_resumable_until::<anyhow::Error>(
        world,
        RunPlan {
            script: &script,
            end_tick: r.end_tick,
            plan: r.plan,
            forced: r.forced,
            // A probe (quiet) prints no chain, so it hashes nothing per tick.
            tick_hashes: !r.quiet
                && (r.tick_hashes
                    || !r.saves.is_empty()
                    || (r.resumed_at.is_some()
                        && !r.live.as_ref().is_some_and(|l| l.borrow().has_marks()))),
        },
        driver,
        &mut composed,
        &mut watcher,
        &mut |tick, w, d| save_here(tick, w, d),
        &mut stop,
    )?;
    let snapshot_line = format!(
        "final snapshot: tick {} hash={}",
        outcome.world.tick().0,
        cotoroid_core::world_save::snapshot_hash(&outcome.world)?
    );
    if !r.quiet {
        println!("{snapshot_line}");
    }
    for p in r.saves {
        println!(
            "resume check: saved after tick {} -> a run resumed from it prints hash={} chain={}",
            p.tick,
            outcome.tail_hash(p.tick)?,
            outcome.snapshot_chain(p.tick)
        );
    }
    for (tick, name) in mark_ticks.borrow().iter() {
        println!(
            "resume check: {name} saved after tick {tick} -> a run resumed from it prints hash={}{}",
            outcome.tail_hash(*tick)?,
            if r.tick_hashes {
                format!(" chain={}", outcome.snapshot_chain(*tick))
            } else {
                String::new()
            }
        );
    }
    if let (Some(at), false) = (r.resumed_at, r.quiet) {
        println!(
            "resumed run: from tick {at} hash={} chain={}",
            outcome.report.hash,
            outcome.snapshot_chain(at)
        );
    }
    let prompts = outcome
        .driver
        .prompts
        .iter()
        .map(AnsweredPrompt::from)
        .collect();
    Ok(SavedRun {
        report: outcome.report,
        world: outcome.world,
        replies: outcome.replies,
        prompts,
        driven: outcome.driven,
        driver: outcome.driver,
    })
}

/// Arguments of `saves cotoroid`.
#[derive(Debug, Args)]
pub struct CotoroidArgs {
    #[command(subcommand)]
    command: CotoroidCommand,
}

#[derive(Debug, Subcommand)]
enum CotoroidCommand {
    /// Print a Cotoroid save's header and what it holds (counts only).
    Inspect(InspectArgs),
    /// Print where two saves' payloads differ, by the path of each value.
    Diff(DiffArgs),
    /// Print where a save's payload bytes go, by field path (sizes only).
    Size(SizeArgs),
    /// Restore saves exactly and print where the time goes (times only).
    BenchLoad(BenchLoadArgs),
}

#[derive(Debug, Args)]
struct BenchLoadArgs {
    /// The save files (a bare name is looked up in the Cotoroid saves
    /// directory).
    #[arg(required = true)]
    paths: Vec<String>,
    /// Restores per save; the table shows the mean.
    #[arg(long, default_value_t = 3)]
    runs: usize,
    /// Also reattach each world of the save alone, as a restore that built a
    /// kept module only when it is entered would.
    #[arg(long)]
    per_world: bool,
    /// Also restore with the kept modules' content left for later, build it,
    /// and check both worlds save the same bytes (ADR-0031 amendment 34).
    #[arg(long)]
    deferred: bool,
    /// Time the check of a load instead: the exact restore and, when the
    /// content differs, the one brought forward (ADR-0031 amendment 37).
    #[arg(long, conflicts_with_all = ["per_world", "deferred"])]
    fit: bool,
}

#[derive(Debug, Args)]
struct SizeArgs {
    /// The save file (a bare name is looked up in the Cotoroid saves
    /// directory).
    path: String,
    /// Deepest path printed, in segments below `world`.
    #[arg(long, default_value_t = 6)]
    depth: usize,
    /// Smallest share of the payload printed, in percent.
    #[arg(long, default_value_t = 0.5)]
    min_share: f64,
    /// How many repeated subtrees to print.
    #[arg(long, default_value_t = 20)]
    repeats: usize,
    /// Smallest subtree checked for repeats, in bytes.
    #[arg(long, default_value_t = 4096)]
    repeat_min: usize,
    /// Group the structs holding this field (a path as printed in the
    /// all-worlds table, from `world.`) by its text: a string or a unit
    /// variant. Repeatable.
    #[arg(long)]
    group: Vec<String>,
    /// How many groups to print per field.
    #[arg(long, default_value_t = 40)]
    groups: usize,
    /// Also print every raw (unfolded) path that ends with this text.
    #[arg(long)]
    raw: Option<String>,
}

#[derive(Debug, Args)]
struct DiffArgs {
    /// The first save (a bare name is looked up in the Cotoroid saves directory).
    first: String,
    /// The second.
    second: String,
    /// How many differences to print.
    #[arg(long, default_value_t = 40)]
    max: usize,
}

#[derive(Debug, Args)]
struct InspectArgs {
    /// The save file (a bare name is looked up in the Cotoroid saves
    /// directory).
    path: String,
    /// Also print every action queue the save holds and its recent
    /// action-queue events (`actions.recent`, ADR-0059 amendment 1), and the
    /// last modules entered (`transit.recent`): ids,
    /// kinds, tags and script resrefs only.
    #[arg(long)]
    actions: bool,
    /// Also list every item the save holds, live module and kept ones:
    /// handle, template, units, holder, slot and installed upgrades.
    #[arg(long)]
    items: bool,
    /// Also list the live module's script globals that differ from their
    /// defaults: name and value.
    #[arg(long)]
    globals: bool,
}

/// `saves cotoroid ...`.
///
/// # Errors
///
/// The file cannot be read.
pub fn run_cli(args: &CotoroidArgs, cfg: &ResolvedConfig) -> anyhow::Result<ExitCode> {
    let located = |text: &str| -> anyhow::Result<PathBuf> {
        let given = PathBuf::from(text);
        if given.exists() {
            Ok(given)
        } else {
            destination(cfg, text)
        }
    };
    match &args.command {
        CotoroidCommand::BenchLoad(a) => {
            for p in &a.paths {
                if a.fit {
                    print!("{}", crate::save_bench::bench_fit(cfg, &located(p)?)?);
                    continue;
                }
                print!(
                    "{}",
                    crate::save_bench::bench(cfg, &located(p)?, a.runs, a.per_world)?
                );
                if a.deferred {
                    print!("{}", crate::save_bench::bench_deferred(cfg, &located(p)?)?);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        CotoroidCommand::Diff(a) => {
            let read = |p: PathBuf| {
                NativeSave::read(&p)
                    .map_err(|e| anyhow::anyhow!("{}: refused ({}): {e}", p.display(), e.code()))
            };
            let one = read(located(&a.first)?)?;
            let two = read(located(&a.second)?)?;
            print!(
                "{}",
                crate::save_diff::render(&one.payload, &two.payload, a.max)?
            );
            Ok(ExitCode::SUCCESS)
        }
        CotoroidCommand::Size(a) => {
            let path = located(&a.path)?;
            let save = NativeSave::read(&path)
                .map_err(|e| anyhow::anyhow!("{}: refused ({}): {e}", path.display(), e.code()))?;
            let wanted = &a.group;
            let profile = cotoroid_save::native::csb::size_profile_grouped(
                &save.payload,
                a.repeat_min,
                &|p| wanted.iter().any(|w| *w == crate::save_size::fold(p)),
            )
            .map_err(|e| anyhow::anyhow!("{}: payload: {e}", path.display()))?;
            println!(
                "cotoroid save: {} (protocol {}, tick {}, {} kept modules)",
                path.display(),
                save.header.protocol_version,
                save.header.tick,
                save.header.kept_modules.len()
            );
            if let Some(tail) = &a.raw {
                for (p, s) in profile
                    .paths
                    .iter()
                    .filter(|(p, _)| p.ends_with(tail.as_str()))
                {
                    println!("{:>12} bytes {:>9} values  {p}", s.bytes, s.count);
                }
            }
            print!(
                "{}",
                crate::save_size::render(
                    &profile,
                    &crate::save_size::SizeOptions {
                        depth: a.depth,
                        min_share: a.min_share,
                        repeats: a.repeats,
                        groups: a.groups,
                    }
                )
            );
            Ok(ExitCode::SUCCESS)
        }
        CotoroidCommand::Inspect(a) => {
            let path = {
                let given = PathBuf::from(&a.path);
                if given.exists() {
                    given
                } else {
                    destination(cfg, &a.path)?
                }
            };
            let save = match NativeSave::read(&path) {
                Ok(s) => s,
                Err(e) => {
                    println!("{}: refused ({}): {e}", path.display(), e.code());
                    return Ok(ExitCode::FAILURE);
                }
            };
            print!("{}", render_inspect(&path, &save));
            if a.actions {
                print_actions(&save);
            }
            if a.globals {
                match cotoroid_core::world_save::save_globals(&save) {
                    Ok(lines) => {
                        for (name, value) in lines {
                            println!("  global {name} = {value}");
                        }
                    }
                    Err(e) => println!("  globals: not read: {e}"),
                }
            }
            if a.items {
                match cotoroid_core::world_save::save_items(&save) {
                    Ok(lines) => {
                        for l in lines {
                            let module = if l.module.is_empty() {
                                "live"
                            } else {
                                l.module.as_str()
                            };
                            let slot = l
                                .slot
                                .map_or_else(|| "pack".to_string(), |s| format!("slot {s}"));
                            let who = if l.player { " (player)" } else { "" };
                            let ups: Vec<String> =
                                l.upgrades.iter().map(|(r, t)| format!("{r}:{t}")).collect();
                            println!(
                                "  item {module} #{} {} x{} holder {} {}{who} {slot} upgrades [{}]",
                                l.id,
                                l.template,
                                l.stack,
                                l.holder,
                                l.holder_tag,
                                ups.join(", ")
                            );
                        }
                    }
                    Err(e) => println!("  items: not read: {e}"),
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Prints what `saves cotoroid inspect --actions` prints: every action queue, the recent
/// action-queue events and the last modules entered.
pub fn print_actions(save: &NativeSave) {
    match cotoroid_core::world_save::save_actions(save) {
        Ok(s) => {
            let mut out = String::new();
            crate::module_state::render_action_lines(&s.queues, &s.recent, &mut out);
            print!("{out}");
            for e in &s.entered {
                println!(
                    "state: entered tick {} {} <- {} by {:?} ({})",
                    e.tick,
                    e.module,
                    e.from,
                    e.source,
                    if e.reentered { "kept" } else { "first" }
                );
            }
        }
        Err(e) => println!("  actions: not read: {e}"),
    }
}

/// The `saves cotoroid inspect` report.
#[must_use]
pub fn render_inspect(path: &Path, save: &NativeSave) -> String {
    let h = &save.header;
    let mut out = format!(
        "cotoroid save: {}\n  format {} encoding {} schema {} protocol {} writer {}\n  game {} profile {} content {}\n  module {} area {} tick {} kept modules {}\n  start: {}\n  snapshot {}\n  payload {} bytes sha256 {} (checked)\n  file sha256 {} (checked)\n",
        path.display(),
        h.format_version,
        h.payload_encoding,
        h.schema_version,
        h.protocol_version,
        h.writer,
        h.game.as_str(),
        h.profile,
        h.content_fingerprint,
        h.module,
        h.area,
        h.tick,
        if h.kept_modules.is_empty() {
            "-".to_owned()
        } else {
            h.kept_modules.join(",")
        },
        h.origin.header_line(),
        h.snapshot_hash,
        h.payload_bytes,
        h.payload_sha256,
        save.file_sha256,
    );
    match inspect_save(save) {
        Ok(s) => {
            let total: usize = s.debug.iter().map(|(_, _, b)| b).sum();
            let names: Vec<String> = s
                .debug
                .iter()
                .map(|(n, v, b)| format!("{n} v{v} {b} B"))
                .collect();
            out.push_str(&format!(
                "  debug section (ADR-0059): {} entries, {total} bytes: {}
",
                s.debug.len(),
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            ));
            out.push_str(&format!(
            "  holds: {} values; {} entities, {} worlds, {} items, party {}, {} effects, conversation {}\n  scripts: {} jobs queued ({} continuations), {} actions queued\n  content read again on restore: {} programs, {} conversations, {} item templates; driver {}\n",
            s.values,
            s.entities,
            s.worlds,
            s.items,
            s.party,
            s.effects,
            if s.conversation { "yes" } else { "no" },
            s.queued_jobs,
            s.continuations,
            s.queued_actions,
            s.programs,
            s.dialogues,
            s.item_templates,
            if s.driver { "yes" } else { "no" },
            ));
        }
        Err(e) => out.push_str(&format!(
            "  payload: does not decode into this build ({}): {e}\n",
            e.code()
        )),
    }
    out
}

/// Puts the date on a save the CLI writes (ADR-0031 amendment 48): the host
/// reads the clock, the simulation never does.
#[allow(clippy::disallowed_methods)] // the host reads the clock for the header, never the simulation
fn stamp(save: &mut cotoroid_save::native::NativeSave) -> anyhow::Result<()> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    cotoroid_core::world_save::HostStamp {
        unix_seconds: Some(now),
        ..Default::default()
    }
    .apply(save)
    .map_err(|e| anyhow::anyhow!("{e}"))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(root: &Path) -> ResolvedConfig {
        let file = cotoroid_resources::LocalPaths {
            lab_root: Some(root.to_string_lossy().into_owned()),
            ..cotoroid_resources::LocalPaths::default()
        };
        cotoroid_resources::resolve(
            Some(&file),
            &std::collections::BTreeMap::new(),
            Some(root),
            &cotoroid_resources::CliOverrides::default(),
        )
        .expect("resolves")
    }

    /// ADR-0031 amendment 26: a refusal only for other content names the
    /// flag; one bringing forward cannot help with does not.
    #[test]
    fn a_content_refusal_names_the_bring_forward_flag() {
        let content = RestoreError::Content {
            what: "talk table",
            name: "dialog.tlk".into(),
            detail: "another talk table".into(),
        };
        let text = restore_refusal(&content);
        assert!(text.contains("content:talk table"), "{text}");
        assert!(text.contains("--bring-forward"), "{text}");
        let unsafe_refusal = RestoreError::Unsafe(vec![cotoroid_core::world_save::UnsafeItem {
            kind: "dialogue".into(),
            name: "syn_dlg".into(),
            why: "the save was made during this conversation".into(),
        }]);
        let text = restore_refusal(&unsafe_refusal);
        assert!(text.contains("(unsafe)"), "{text}");
        assert!(text.contains("dialogue `syn_dlg`"), "{text}");
        assert!(!text.contains("--bring-forward"), "{text}");
        let protocol = RestoreError::Schema {
            found: 1,
            supported: 2,
        };
        assert!(!restore_refusal(&protocol).contains("--bring-forward"));
    }

    #[test]
    fn a_bare_name_goes_to_the_saves_directory_and_gets_the_extension() {
        let dir = tempfile::tempdir().expect("tempdir");
        let c = cfg(dir.path());
        let p = destination(&c, "quick").expect("allowed");
        assert_eq!(p, c.cotoroid_saves.join("quick.cotsav"));
        let explicit = dir.path().join("logs").join("a.cotsav");
        let p = destination(&c, &explicit.to_string_lossy()).expect("allowed");
        assert_eq!(p, explicit);
    }

    #[cfg(windows)]
    #[test]
    fn a_git_bash_drive_path_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let c = cfg(dir.path());
        let e = destination(&c, "/c/Users/x/run.cotsav").expect_err("refused");
        assert!(e.to_string().contains("bare save name"), "{e}");
    }

    #[test]
    fn the_inbox_own_and_community_folders_are_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let c = cfg(dir.path());
        for sub in ["inbox", "own", "community"] {
            let p = c.saves_root.join(sub).join("x.cotsav");
            assert!(destination(&c, &p.to_string_lossy()).is_err(), "{sub}");
        }
        let escaped = c
            .saves_root
            .join("unused")
            .join("..")
            .join("own")
            .join("x.cotsav");
        assert!(destination(&c, &escaped.to_string_lossy()).is_err());
        let sibling = c.saves_root.join("ownership").join("x.cotsav");
        assert!(destination(&c, &sibling.to_string_lossy()).is_ok());
        let p = parse_save_at(&c, "120:quick").expect("parses");
        assert_eq!(p.tick, 120);
        assert!(parse_save_at(&c, "x:quick").is_err());
        assert!(parse_save_at(&c, "12:").is_err());
    }
}

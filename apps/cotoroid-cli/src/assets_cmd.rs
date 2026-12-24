// SPDX-License-Identifier: GPL-3.0-or-later

//! `assets convert|build`: fill the glTF + DDS cache (ADR-0004).
//!
//! * `assets convert <resref> [--type mdl|tpc|tga] [--no-deps]` converts one
//!   resource (a model also converts its textures and supermodels unless
//!   `--no-deps`) and prints where the files went.
//! * `assets build --module <name>` converts what one module needs (see
//!   [`cotoroid_assets::convert::module_targets`]) and everything those assets
//!   name; `assets build --all` converts every model and texture in the
//!   profile's stack. Both print per-type counts and write the index.
//!
//! * `assets smoke-bake [--out DIR] [--grid N] [--force] [--preview]` bakes the
//!   smoke flipbooks into `<cache_root>/fx-smoke` (ADR-0004 section 30);
//!   `assets build` bakes them too when they are missing or from an older
//!   baker (`--no-smoke-bake` skips that).
//!
//! The profile comes from the global `--profile` flag or the configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Subcommand, ValueEnum};
use cotoroid_assets::cache::Index;
use cotoroid_assets::convert::{BuildRequest, BuildSummary, Converter, module_targets};
use cotoroid_core::{LoadOptions, PlayerSpec, load_module_with_player};
use cotoroid_protocol::EntityKind;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::resources_cmd::stack_options;

/// Arguments of `assets`.
#[derive(Debug, Args)]
pub struct AssetsArgs {
    #[command(subcommand)]
    kind: AssetsKind,
}

#[derive(Debug, Subcommand)]
enum AssetsKind {
    /// Convert one resource (and what it names) into the cache.
    Convert(ConvertArgs),
    /// Convert a module's assets, or every asset of the profile.
    Build(Box<BuildArgs>),
    /// Remove texture-store entries that no cache refers to (dry run unless --apply).
    Prune(PruneArgs),
    /// Bake the smoke flipbooks into <cache_root>/fx-smoke (ADR-0004 section 30).
    SmokeBake(SmokeBakeArgs),
}

#[derive(Debug, Args)]
struct SmokeBakeArgs {
    /// Output folder (default: <cache_root>/fx-smoke).
    #[arg(long, value_name = "DIR")]
    out: Option<std::path::PathBuf>,
    /// Simulation cells per side.
    #[arg(long, value_name = "N", default_value_t = 128)]
    grid: usize,
    /// Bake even when the folder already holds a matching set.
    #[arg(long)]
    force: bool,
    /// Also write preview PNGs into <out>/preview.
    #[arg(long)]
    preview: bool,
}

/// The asset type to convert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AssetType {
    /// A model (MDL with its MDX).
    Mdl,
    /// A TPC texture.
    Tpc,
    /// A TGA texture.
    Tga,
}

#[derive(Debug, Args)]
struct ConvertArgs {
    /// The resource name, without extension.
    resref: String,
    /// What it is (default: a model if there is one, else a texture).
    #[arg(long = "type", value_enum)]
    kind: Option<AssetType>,
    /// Do not convert the textures and supermodels a model names.
    #[arg(long)]
    no_deps: bool,
    /// Make this module current first (loads its capsules).
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// Quality texture pack (high, medium, low or 2, 1, 0).
    #[arg(long, value_name = "QUALITY")]
    texture_quality: Option<String>,
}

#[derive(Debug, Args)]
struct PruneArgs {
    /// Delete the unreferenced entries (without it, only report them).
    #[arg(long)]
    apply: bool,
}

#[derive(Debug, Args)]
struct BuildArgs {
    /// Convert what this module needs: its room models, the models of its
    /// doors, placeables and creatures, and every texture and supermodel those
    /// name.
    #[arg(long, value_name = "NAME", conflicts_with = "all")]
    module: Option<String>,
    /// Convert every model and texture in the profile's resource stack.
    #[arg(long)]
    all: bool,
    /// Only count and list the targets; write nothing.
    #[arg(long)]
    dry_run: bool,
    /// Do not use the content-addressed texture store (<cache_root>/textures):
    /// convert every texture. The cache is the same either way; for debugging.
    #[arg(long)]
    no_texture_store: bool,
    /// Do not use the content-addressed model store (<cache_root>/models):
    /// convert every model. The cache is the same either way; for debugging.
    #[arg(long)]
    no_model_store: bool,
    /// Quality texture pack (high, medium, low or 2, 1, 0).
    #[arg(long, value_name = "QUALITY")]
    texture_quality: Option<String>,
    /// Do not bake the smoke flipbooks (<cache_root>/fx-smoke) even when they
    /// are missing or from an older baker.
    #[arg(long)]
    no_smoke_bake: bool,
    /// The player of `--module` (the same `--pc-*` flags as `module run`): its
    /// body and head models are converted too, so a frontend can show it.
    /// Without flags this is the default player.
    #[command(flatten)]
    pc: crate::module_sheet::PcFlags,
    /// Time every model and texture: print a breakdown by kind and stored
    /// format, and write one JSON line per item to FILE. Changes no output.
    #[arg(long, value_name = "FILE")]
    timings: Option<std::path::PathBuf>,
    /// Encode BC7 on the CPU only. By default a quick test picks the graphics
    /// card when it is quicker (ADR-0004 section 39).
    #[arg(long)]
    cpu_bc7: bool,
}

/// The `--timings` breakdown: wall time of each step, then per (kind,
/// outcome, source format -> stored format) the count and the time summed
/// over worker threads, then texture encode time by size, then the slowest
/// items.
pub fn render_timings(items: &[cotoroid_assets::convert::ItemTiming]) -> String {
    #[allow(clippy::cast_precision_loss)]
    let secs = |us: u64| us as f64 / 1e6;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "timings (wall per step; summed thread time per group):"
    );
    for p in items.iter().filter(|t| t.kind == "phase") {
        let _ = writeln!(
            out,
            "  step {:<10} {:>9.1} s wall",
            p.resref,
            secs(p.micros)
        );
    }
    let mut groups: BTreeMap<(String, String, String), (u64, u64, u64)> = BTreeMap::new();
    let mut sizes: BTreeMap<(String, u32), (u64, u64)> = BTreeMap::new();
    for t in items.iter().filter(|t| t.kind != "phase") {
        let fmt = if t.kind == "texture" && !t.stored_format.is_empty() {
            format!("{} -> {}", t.source_format, t.stored_format)
        } else {
            String::new()
        };
        let g = groups
            .entry((t.kind.to_owned(), t.outcome.to_owned(), fmt))
            .or_default();
        g.0 += 1;
        g.1 += t.micros;
        g.2 = g.2.max(t.micros);
        if t.kind == "texture" && t.outcome == "converted" {
            let side = t.width.max(t.height).next_power_of_two();
            let z = sizes.entry((t.stored_format.clone(), side)).or_default();
            z.0 += 1;
            z.1 += t.micros;
        }
    }
    let _ = writeln!(
        out,
        "  {:<8} {:<10} {:<24} {:>7} {:>11} {:>10}",
        "kind", "outcome", "format", "count", "thread s", "max ms"
    );
    for ((kind, outcome, fmt), (n, us, max)) in &groups {
        let _ = writeln!(
            out,
            "  {kind:<8} {outcome:<10} {fmt:<24} {n:>7} {:>11.1} {:>10.0}",
            secs(*us),
            secs(*max) * 1e3
        );
    }
    let _ = writeln!(out, "converted textures by stored format and largest side:");
    for ((fmt, side), (n, us)) in &sizes {
        #[allow(clippy::cast_precision_loss)]
        let each = secs(*us) * 1e3 / (*n).max(1) as f64;
        let _ = writeln!(
            out,
            "  {fmt:<8} <= {side:>5} px {n:>7} items {:>9.1} thread s {each:>9.0} ms each",
            secs(*us)
        );
    }
    let mut slow: Vec<_> = items.iter().filter(|t| t.kind != "phase").collect();
    slow.sort_by(|a, b| {
        b.micros
            .cmp(&a.micros)
            .then_with(|| a.resref.cmp(&b.resref))
    });
    let _ = writeln!(out, "slowest items:");
    for t in slow.iter().take(20) {
        let _ = writeln!(
            out,
            "  {:>9.0} ms {:<8} {:<20} {}x{} {} {}",
            secs(t.micros) * 1e3,
            t.kind,
            t.resref,
            t.width,
            t.height,
            t.source_format,
            t.stored_format
        );
    }
    out
}

/// Wall-clock time is allowed in the CLI (only the simulation crates ban it).
#[allow(clippy::disallowed_methods)]
fn now() -> std::time::Instant {
    std::time::Instant::now()
}

fn open(
    config_args: &ConfigArgs,
    texture_quality: Option<&str>,
    module: Option<&str>,
) -> anyhow::Result<(
    ResourceManager,
    cotoroid_resources::ContentProfile,
    cotoroid_resources::ResolvedConfig,
    cotoroid_resources::TextureQuality,
)> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let options = stack_options(texture_quality, false)?;
    let quality = options.texture_quality;
    let (mut manager, _report) = ResourceManager::open_profile(&profile, options)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    if let Some(m) = module {
        let name = ResRef::new(m).with_context(|| format!("`{m}` is not a module name"))?;
        manager
            .set_module_by_name(Some(&name))
            .with_context(|| format!("cannot load module `{m}`"))?;
    }
    Ok((manager, profile, loaded.config, quality))
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// Replaces every run of ASCII digits with `#`.
fn category(error: &str) -> String {
    let mut out = String::with_capacity(error.len());
    let mut in_digits = false;
    for c in error.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(c);
        }
    }
    out
}

/// Renders a build summary: counts only.
#[must_use]
pub fn render_summary(
    summary: &BuildSummary,
    index: &Index,
    cache_dir: &Path,
    elapsed: Duration,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:<10} {:>9} {:>10} {:>7} {:>8} {:>8}",
        "type", "requested", "converted", "cached", "failed", "missing"
    );
    for (label, c) in [("models", summary.models), ("textures", summary.textures)] {
        let _ = writeln!(
            out,
            "{:<10} {:>9} {:>10} {:>7} {:>8} {:>8}",
            label, c.requested, c.converted, c.cached, c.failed, c.missing
        );
    }
    let _ = writeln!(
        out,
        "textures: {} converted, {} from the store{}",
        summary.textures_encoded(),
        summary.texture_store.from_store,
        if summary.texture_store.enabled {
            ""
        } else {
            " (store off)"
        }
    );
    let _ = writeln!(
        out,
        "models: {} converted, {} from the store{}",
        summary.models_converted_fresh(),
        summary.model_store.from_store,
        if summary.model_store.enabled {
            ""
        } else {
            " (store off)"
        }
    );
    if summary.model_store.corrupt_discarded + summary.model_store.write_errors > 0 {
        let _ = writeln!(
            out,
            "model store: {} damaged entries discarded and reconverted, {} writes failed",
            summary.model_store.corrupt_discarded, summary.model_store.write_errors
        );
    }
    if summary.texture_store.corrupt_discarded + summary.texture_store.write_errors > 0 {
        let _ = writeln!(
            out,
            "texture store: {} damaged entries discarded and re-encoded, {} writes failed",
            summary.texture_store.corrupt_discarded, summary.texture_store.write_errors
        );
    }
    let ts = &summary.texture_stats;
    let _ = writeln!(
        out,
        "texture storage: bc1 {}  bc3 {}  bc7 {}  rgba8 {}  (copied through {}, encoded {})",
        ts.bc1, ts.bc3, ts.bc7, ts.rgba8, ts.passthrough, ts.encoded
    );
    let _ = writeln!(
        out,
        "supermodels followed: {}   bytes written this run: {}",
        summary.supermodels_followed,
        mib(summary.bytes_written)
    );
    let _ = writeln!(
        out,
        "index: {} models, {} textures, {} failures, {} models with missing textures",
        index.models.len(),
        index.textures.len(),
        index.failures.len(),
        index.missing_textures.len()
    );
    let missing: BTreeSet<&String> = index.missing_textures.values().flatten().collect();
    let _ = writeln!(out, "distinct missing textures: {}", missing.len());
    let chain_errors = index
        .models
        .values()
        .filter(|m| m.supermodel_error.is_some())
        .count();
    let _ = writeln!(out, "models with a supermodel chain error: {chain_errors}");
    let mut cats: BTreeMap<String, usize> = BTreeMap::new();
    for e in index.failures.values() {
        *cats.entry(category(e)).or_default() += 1;
    }
    for (cat, n) in cats {
        let _ = writeln!(out, "  failure x{n}: {cat}");
    }
    let saber_models = index
        .models
        .values()
        .filter(|m| m.report.saber_nodes_exported > 0)
        .count();
    let mesh_track_models = index
        .models
        .values()
        .filter(|m| m.report.mesh_tracks > 0)
        .count();
    let light_track_models = index
        .models
        .values()
        .filter(|m| m.report.light_tracks > 0)
        .count();
    let report = index.models.values().fold(
        cotoroid_assets::model::ModelReport::default(),
        |mut acc, m| {
            let r = &m.report;
            acc.nodes += r.nodes;
            acc.meshes += r.meshes;
            acc.vertices += r.vertices;
            acc.triangles += r.triangles;
            acc.skins_exported += r.skins_exported;
            acc.skins_dropped += r.skins_dropped;
            acc.dangly_meshes += r.dangly_meshes;
            acc.dangly_constraints_dropped += r.dangly_constraints_dropped;
            acc.dangly_meshes_weighted += r.dangly_meshes_weighted;
            acc.dangly_constraints_exported += r.dangly_constraints_exported;
            acc.dangly_meshes_static += r.dangly_meshes_static;
            acc.mesh_tracks += r.mesh_tracks;
            acc.mesh_tracks_dropped += r.mesh_tracks_dropped;
            acc.saber_nodes_skipped += r.saber_nodes_skipped;
            acc.saber_nodes_exported += r.saber_nodes_exported;
            acc.anim_mesh_nodes_static += r.anim_mesh_nodes_static;
            acc.invalid_faces_dropped += r.invalid_faces_dropped;
            acc.unsamplable_uv_faces_dropped += r.unsamplable_uv_faces_dropped;
            acc.empty_meshes += r.empty_meshes;
            acc.animations += r.animations;
            acc.animations_exported += r.animations_exported;
            acc.animation_channels += r.animation_channels;
            acc.animation_channels_dropped += r.animation_channels_dropped;
            acc.lights += r.lights;
            acc.light_tracks += r.light_tracks;
            acc.light_tracks_dropped += r.light_tracks_dropped;
            acc.surface_env += r.surface_env;
            acc.surface_bump += r.surface_bump;
            acc.surface_cycle += r.surface_cycle;
            acc.surface_water += r.surface_water;
            acc.surface_distort += r.surface_distort;
            acc.surface_other_procedure += r.surface_other_procedure;
            acc.surface_named_missing += r.surface_named_missing;
            acc.self_illum_keyed += r.self_illum_keyed;
            acc.textures_omitted_missing += r.textures_omitted_missing;
            acc.diffuse_omitted_missing += r.diffuse_omitted_missing;
            acc.lightmaps_omitted_missing += r.lightmaps_omitted_missing;
            acc.emitter_textures_omitted_missing += r.emitter_textures_omitted_missing;
            acc
        },
    );
    let _ = writeln!(
        out,
        "geometry: {} nodes, {} meshes, {} vertices, {} triangles",
        report.nodes, report.meshes, report.vertices, report.triangles
    );
    let _ = writeln!(
        out,
        "lights: {} nodes, {} animation tracks in {} models ({} tracks dropped)",
        report.lights, report.light_tracks, light_track_models, report.light_tracks_dropped
    );
    let _ = writeln!(
        out,
        "swaying and glowing: {} dangly meshes ({} weighted with {} vertex weights, {} static), {} mesh animation tracks in {} models ({} tracks dropped)",
        report.dangly_meshes,
        report.dangly_meshes_weighted,
        report.dangly_constraints_exported,
        report.dangly_meshes_static,
        report.mesh_tracks,
        mesh_track_models,
        report.mesh_tracks_dropped
    );
    // Counts are per material per model, so a material shared by two models
    // counts twice.
    let _ = writeln!(
        out,
        "surface materials: {} env map, {} bump map, {} cycle, {} water, {} distort, {} other procedure ({} named textures not in the stack); {} meshes with a keyed self-illumination",
        report.surface_env,
        report.surface_bump,
        report.surface_cycle,
        report.surface_water,
        report.surface_distort,
        report.surface_other_procedure,
        report.surface_named_missing,
        report.self_illum_keyed
    );
    // Links the models would have made to textures that are not in the stack.
    let _ = writeln!(
        out,
        "links to missing textures left out: {} ({} diffuse, {} lightmap, {} emitter)",
        report.textures_omitted_missing,
        report.diffuse_omitted_missing,
        report.lightmaps_omitted_missing,
        report.emitter_textures_omitted_missing
    );
    let _ = writeln!(
        out,
        "dropped or approximated: {} skins static, {} skins exported, {} dangly meshes ({} constraints dropped from static ones), {} saber nodes exported ({} models) and {} skipped, {} animated meshes static, {} invalid faces, {} faces with unsamplable texture coordinates, {} empty meshes",
        report.skins_dropped,
        report.skins_exported,
        report.dangly_meshes,
        report.dangly_constraints_dropped,
        report.saber_nodes_exported,
        saber_models,
        report.saber_nodes_skipped,
        report.anim_mesh_nodes_static,
        report.invalid_faces_dropped,
        report.unsamplable_uv_faces_dropped,
        report.empty_meshes
    );
    let _ = writeln!(
        out,
        "animations: {} in the models, {} exported as clips ({} channels; {} tracks dropped because they name nodes of another model or have unusable times)",
        report.animations,
        report.animations_exported,
        report.animation_channels,
        report.animation_channels_dropped
    );
    let _ = writeln!(
        out,
        "cache: {}   size on disk: {}   time: {:.1}s",
        cache_dir.display(),
        mib(dir_size(cache_dir)),
        elapsed.as_secs_f64()
    );
    out
}

/// Runs `assets`.
///
/// # Errors
///
/// Configuration, opening and I/O errors.
pub fn run(args: &AssetsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    match &args.kind {
        AssetsKind::Convert(a) => convert(a, config_args),
        AssetsKind::Build(a) => build(a, config_args),
        AssetsKind::Prune(a) => prune_store(a, config_args),
        AssetsKind::SmokeBake(a) => smoke_bake(a, config_args),
    }
}

/// Renders the per-variant statistics of a smoke bake.
fn render_smoke_stats(v: &cotoroid_assets::smoke_bake::VariantBake) -> String {
    let s = &v.stats;
    let rows: Vec<String> = s.row_coverage.iter().map(|c| format!("{:.3}", c)).collect();
    format!(
        "{}: coverage by row [{}]  max |mv| {:.4} (range {})  mv clipped {:.2}%  light clipped {:.2}%",
        v.name,
        rows.join(" "),
        s.max_mv,
        cotoroid_assets::smoke_bake::MV_RANGE,
        s.mv_clipped * 100.0,
        s.light_clipped * 100.0
    )
}

/// Bakes the smoke set into `dir` (and previews into `dir/preview`).
fn run_smoke_bake(
    dir: &Path,
    opts: &cotoroid_assets::smoke_bake::SmokeBakeOptions,
    preview: bool,
) -> anyhow::Result<()> {
    use cotoroid_assets::smoke_bake as sb;
    let started = now();
    let mut last = now();
    let bake = sb::bake_with(opts, |v| {
        println!(
            "{}  ({:.1} s)",
            render_smoke_stats(v),
            last.elapsed().as_secs_f64()
        );
        last = now();
    })?;
    let simulated = started.elapsed();
    let encode_started = now();
    let files = sb::encode_set(&bake)?;
    sb::write_set(&files, dir)?;
    let total: u64 = files.iter().map(|(_, b)| b.len() as u64).sum();
    println!(
        "smoke flipbooks: {} files ({}) in {}: simulate+render {:.1} s, encode+write {:.1} s",
        files.len(),
        mib(total),
        dir.display(),
        simulated.as_secs_f64(),
        encode_started.elapsed().as_secs_f64()
    );
    if preview {
        let pdir = dir.join("preview");
        std::fs::create_dir_all(&pdir)
            .with_context(|| format!("cannot create {}", pdir.display()))?;
        for v in &bake.variants {
            for (name, png) in sb::previews(v, opts, 8)? {
                let p = pdir.join(name);
                std::fs::write(&p, png).with_context(|| format!("cannot write {}", p.display()))?;
            }
        }
        println!("previews: {}", pdir.display());
    }
    Ok(())
}

fn smoke_bake(a: &SmokeBakeArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    use cotoroid_assets::smoke_bake as sb;
    let dir = match &a.out {
        Some(d) => d.clone(),
        None => load_from_cwd(config_args)?
            .config
            .cache_root
            .join(sb::SMOKE_DIR),
    };
    let opts = sb::SmokeBakeOptions {
        grid: a.grid,
        ..sb::SmokeBakeOptions::default()
    };
    if !a.force && sb::set_matches(&dir, &opts) {
        println!(
            "smoke flipbooks: up to date in {} (baker v{}, grid {}); --force to rebake",
            dir.display(),
            sb::SMOKE_BAKER_VERSION,
            opts.grid
        );
        return Ok(ExitCode::SUCCESS);
    }
    run_smoke_bake(&dir, &opts, a.preview)?;
    Ok(ExitCode::SUCCESS)
}

/// The `assets build` hook: bakes the smoke set when it is missing or from an
/// older baker version.
fn smoke_bake_if_needed(cache_root: &Path) -> anyhow::Result<()> {
    use cotoroid_assets::smoke_bake as sb;
    let dir = cache_root.join(sb::SMOKE_DIR);
    match sb::needs_bake(&dir) {
        None => {
            println!("smoke flipbooks: up to date in {}", dir.display());
            Ok(())
        }
        Some(why) => {
            println!(
                "smoke flipbooks: {why} in {}, baking (a few minutes)",
                dir.display()
            );
            run_smoke_bake(&dir, &sb::SmokeBakeOptions::default(), false)
        }
    }
}

/// Renders what `assets prune` found.
fn render_prune(r: &cotoroid_assets::store::PruneReport, store: &Path, apply: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "texture store: {}", store.display());
    let _ = writeln!(
        out,
        "model store: {}",
        store.with_file_name("models").display()
    );
    let _ = writeln!(
        out,
        "caches scanned: {}   kept entries: {} ({})",
        r.caches_scanned,
        r.kept,
        mib(r.kept_bytes)
    );
    let verb = if r.applied {
        "removed"
    } else if apply {
        "NOT removed"
    } else {
        "would remove"
    };
    let _ = writeln!(
        out,
        "unreferenced entries: {} ({}), {verb}",
        r.orphans,
        mib(r.orphan_bytes)
    );
    let _ = writeln!(
        out,
        "model store kept entries: {} ({})   unreferenced entries: {} ({}), {verb}",
        r.model_kept,
        mib(r.model_kept_bytes),
        r.model_orphans,
        mib(r.model_orphan_bytes)
    );
    if r.header_only_indexes > 0 {
        let _ = writeln!(
            out,
            "{} cache index(es) of an older converter version keep every entry of their version",
            r.header_only_indexes
        );
    }
    if r.unreadable_indexes > 0 {
        let _ = writeln!(
            out,
            "{} cache index(es) could not be read, so what they refer to is unknown and nothing is removed",
            r.unreadable_indexes
        );
    } else if !apply && r.orphans + r.model_orphans > 0 {
        let _ = writeln!(out, "dry run: pass --apply to remove them");
    }
    out
}

fn prune_store(a: &PruneArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let root = &loaded.config.cache_root;
    let report = cotoroid_assets::store::prune(root, a.apply)?;
    print!("{}", render_prune(&report, &root.join("textures"), a.apply));
    Ok(if a.apply && !report.applied {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn convert(a: &ConvertArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let started = now();
    let (manager, profile, config, quality) = open(
        config_args,
        a.texture_quality.as_deref(),
        a.module.as_deref(),
    )?;
    let name = a.resref.to_ascii_lowercase();
    let resref = ResRef::new(&name).with_context(|| format!("`{name}` is not a resref"))?;
    let has_model = manager
        .lookup(&ResourceKey::new(resref, ResourceType::Mdl))?
        .is_some();
    let kind = a.kind.unwrap_or(if has_model {
        AssetType::Mdl
    } else {
        AssetType::Tpc
    });
    let mut request = BuildRequest {
        dependencies: !a.no_deps,
        ..BuildRequest::default()
    };
    match kind {
        AssetType::Mdl => request.models.insert(name.clone()),
        AssetType::Tpc | AssetType::Tga => request.textures.insert(name.clone()),
    };
    let mut converter = Converter::open(
        &manager,
        &profile,
        &config.cache_root,
        Some(&config.manifest_root),
        quality,
    )?;
    let summary = converter.build(&request)?;
    converter.save_index()?;
    let index = converter.index();
    let layout = converter.layout();
    match kind {
        AssetType::Mdl => {
            if let Some(m) = index.models.get(&name) {
                println!("model {}", layout.abs(&m.file).display());
                println!("  from {} ({})", m.source.provider, m.source.layer);
            }
        }
        AssetType::Tpc | AssetType::Tga => {
            if let Some(t) = index.textures.get(&name) {
                for f in &t.files {
                    println!("texture {}", layout.abs(f).display());
                }
                println!("  from {} ({})", t.source.provider, t.source.layer);
                if kind == AssetType::Tga && t.source.key.ends_with(".tpc")
                    || kind == AssetType::Tpc && t.source.key.ends_with(".tga")
                {
                    println!(
                        "  note: the stack's winning copy is {}, not the requested type",
                        t.source.key
                    );
                }
            }
        }
    }
    print!(
        "{}",
        render_summary(&summary, index, &layout.dir(), started.elapsed())
    );
    println!("index: {}", layout.index_path().display());
    let failed = summary.models.failed
        + summary.textures.failed
        + summary.models.missing
        + usize::from(
            matches!(kind, AssetType::Tpc | AssetType::Tga) && summary.textures.missing > 0,
        );
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The body and head models of the player a spec describes, loaded the way
/// `module run` loads it (scripts off: only the descriptor is needed). The
/// module's assets (`module_targets`) are those of the GIT objects; the
/// player is not one of them.
fn player_models(
    manager: &ResourceManager,
    module: &str,
    spec: &PlayerSpec,
) -> anyhow::Result<Vec<String>> {
    let options = LoadOptions {
        scripts: cotoroid_core::script::ScriptConfig {
            mode: cotoroid_core::script::ScriptMode::Off,
            ..Default::default()
        },
    };
    let loaded = load_module_with_player(manager, module, 0, &options, spec)
        .with_context(|| format!("cannot load module `{module}` for the player's models"))?;
    let view = loaded
        .world
        .module_view()
        .context("the loaded world has no module view")?;
    Ok(view
        .entities
        .iter()
        .filter(|e| e.kind == EntityKind::Player)
        .flat_map(|e| e.model.iter().chain(e.head.iter()).cloned())
        .collect())
}

fn build(a: &BuildArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let started = now();
    if a.module.is_none() && !a.all {
        bail!("assets build needs --module <name> or --all");
    }
    let (manager, profile, config, quality) = open(
        config_args,
        a.texture_quality.as_deref(),
        a.module.as_deref(),
    )?;
    let mut request = BuildRequest {
        dependencies: true,
        ..BuildRequest::default()
    };
    if let Some(m) = &a.module {
        let name = ResRef::new(m)?;
        let targets = module_targets(&manager, &name)?;
        for note in &targets.notes {
            println!("module {m}: {note}");
        }
        request.models = targets.models;
        request.textures = targets.textures;
        request.stunt_variants = targets.stunt_variants;
        let spec = a.pc.spec()?;
        let p_models = player_models(&manager, m, &spec)?;
        for model in &p_models {
            println!("module {m}: player model {model}");
            request.models.insert(model.clone());
        }
        for stunt in &targets.stunts {
            for model in &p_models {
                request
                    .stunt_variants
                    .insert((model.clone(), stunt.clone()));
            }
        }
        for model in crate::assets_cameras::camera_models(&manager, m)? {
            println!("module {m}: camera model {model}");
            request.models.insert(model);
        }
    } else {
        (request.models, request.textures) = cotoroid_assets::convert::all_targets(&manager)?;
    }
    println!(
        "targets: {} models, {} textures (plus what they name)",
        request.models.len(),
        request.textures.len()
    );
    if a.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    let mut converter = Converter::open(
        &manager,
        &profile,
        &config.cache_root,
        Some(&config.manifest_root),
        quality,
    )?;
    if a.no_texture_store {
        converter = converter.without_texture_store();
    }
    if a.no_model_store {
        converter = converter.without_model_store();
    }
    if a.timings.is_some() {
        converter = converter.with_timings();
    }
    if !a.cpu_bc7 {
        converter = converter.with_gpu_bc7();
    }
    let summary = converter.build(&request)?;
    let index_started = now();
    converter.save_index()?;
    let index_elapsed = index_started.elapsed();
    print!(
        "{}",
        render_summary(
            &summary,
            converter.index(),
            &converter.layout().dir(),
            started.elapsed()
        )
    );
    println!("index: {}", converter.layout().index_path().display());
    if let Some(report) = converter.bc7_report() {
        println!("{report}");
    }
    if let Some(path) = &a.timings {
        let items = converter.take_timings();
        print!("{}", render_timings(&items));
        println!("  index save {:.1} s", index_elapsed.as_secs_f64());
        let mut lines = String::new();
        for t in &items {
            lines.push_str(&serde_json::to_string(t)?);
            lines.push('\n');
        }
        std::fs::write(path, lines)?;
        println!("timings: {}", path.display());
    }
    if a.no_smoke_bake {
        println!("smoke flipbooks: skipped (--no-smoke-bake)");
    } else {
        let bake_started = now();
        smoke_bake_if_needed(&config.cache_root)?;
        if a.timings.is_some() {
            println!(
                "smoke flipbooks: {:.1} s",
                bake_started.elapsed().as_secs_f64()
            );
        }
    }
    Ok(if summary.models.failed + summary.textures.failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digit_runs_are_masked() {
        assert_eq!(category("node 12 of 300"), "node # of #");
    }

    #[test]
    fn the_summary_reports_converted_and_from_the_store() {
        let mut s = BuildSummary::default();
        s.textures.converted = 5;
        s.texture_store.enabled = true;
        s.texture_store.from_store = 3;
        s.models.converted = 4;
        s.model_store.enabled = true;
        s.model_store.from_store = 4;
        let index = Index::new(&cotoroid_assets::cache::Fingerprint {
            id: String::new(),
            profile: "k1-patched".into(),
            converter_version: 0,
            texture_quality: "high".into(),
            content: cotoroid_assets::cache::ContentDigest::Stat {
                files: 0,
                sha256: String::new(),
            },
        });
        let text = render_summary(&s, &index, Path::new("."), Duration::ZERO);
        assert!(
            text.contains(
                "textures: 2 converted, 3 from the store
"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "models: 0 converted, 4 from the store
"
            ),
            "{text}"
        );
        s.texture_store.enabled = false;
        let off = render_summary(&s, &index, Path::new("."), Duration::ZERO);
        assert!(off.contains("(store off)"));
    }

    #[test]
    fn prune_output_names_the_dry_run() {
        let r = cotoroid_assets::store::PruneReport {
            orphans: 2,
            ..Default::default()
        };
        let text = render_prune(&r, Path::new("s"), false);
        assert!(
            text.contains("would remove") && text.contains("--apply"),
            "{text}"
        );
        let done = cotoroid_assets::store::PruneReport { applied: true, ..r };
        assert!(render_prune(&done, Path::new("s"), true).contains("removed"));
    }

    #[test]
    fn the_timings_breakdown_groups_by_format_and_lists_the_slowest() {
        use cotoroid_assets::convert::ItemTiming;
        let item = |kind, resref: &str, micros, src: &str, stored: &str, side| ItemTiming {
            kind,
            resref: resref.to_owned(),
            micros,
            outcome: "converted",
            source_format: src.to_owned(),
            stored_format: stored.to_owned(),
            width: side,
            height: side,
            bytes: 1,
        };
        let items = vec![
            item("phase", "textures", 3_000_000, "", "", 0),
            item("texture", "a", 2_000_000, "tga", "Bc7", 4096),
            item("texture", "b", 1_000, "tpc:dxt1", "Bc1", 512),
            item("model", "m", 5_000, "", "", 0),
        ];
        let text = render_timings(&items);
        assert!(text.contains("step textures"), "{text}");
        assert!(text.contains("tga -> Bc7"), "{text}");
        assert!(text.contains("<=  4096 px"), "{text}");
        let slowest = text.split("slowest items:").nth(1).unwrap();
        assert!(
            slowest.trim_start().starts_with("2000 ms texture  a "),
            "{text}"
        );
    }

    #[test]
    fn mib_formats() {
        assert_eq!(mib(1024 * 1024), "1.0 MiB");
    }

    #[test]
    fn the_player_models_are_the_descriptor_models_of_the_spec() {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let module = cotoroid_core::synthetic::SYNTHETIC_MODULE;
        // The synthetic content has no portraits.2da: the default player has
        // no model, so there is nothing to convert.
        assert!(
            player_models(&manager, module, &PlayerSpec::default())
                .unwrap()
                .is_empty()
        );
        // An explicit appearance row gives the player its body.
        let spec = PlayerSpec::from_args(&[] as &[&str], None, Some(0), None).unwrap();
        assert_eq!(
            player_models(&manager, module, &spec).unwrap(),
            ["syn_mc".to_owned()]
        );
    }
}

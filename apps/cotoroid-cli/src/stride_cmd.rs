// SPDX-License-Identifier: GPL-3.0-or-later

//! `stride`: the ground speed that the creature locomotion clips imply
//! (review item E4), against `appearance.2da`
//! `walkdist`/`rundist`, `creaturespeed.2da` and the core's provisional gait
//! speeds.
//!
//! Counts, distributions and appearance row numbers only: node, animation and
//! texture names are never printed. The only resrefs printed are the model
//! resref of the few outlier rows and the supermodel resrefs of the skeleton
//! groups (identifiers, not content). Read-only: it opens the profile's
//! resource stack and writes nothing. The method is documented in
//! [`crate::stride_measure`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;
use std::rc::Rc;

use anyhow::{Context, bail};
use clap::Args;
use cotoroid_assets::convert::resolve_supermodel_chain;
use cotoroid_core::{PLAYER_SPEED_MM_PER_TICK, PLAYER_WALK_MM_PER_TICK};
use cotoroid_formats::mdl::{Animation, Mdl};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};

use crate::context::{ConfigArgs, load_from_cwd};
use crate::resources_cmd::stack_options;
use crate::stride_measure::{ClipMeasure, Params, Skip, measure_clip, median};

/// The tick rate that the core's speeds are per.
const TICKS_PER_SECOND: f64 = 60.0;

/// The locomotion clips of the question, in report order.
pub const CLIPS: [&str; 4] = ["walk", "run", "cwalk", "crun"];

/// Every locomotion clip that is measured: [`CLIPS`] first, then the variants
/// for a wielded weapon class and for injury, each with the base clip that
/// it is compared with (an index into [`CLIPS`]).
pub const VARIANTS: [(&str, usize); 11] = [
    ("walkss", 0),
    ("runss", 1),
    ("walkds", 0),
    ("runds", 1),
    ("walkst", 0),
    ("runst", 1),
    ("walkrf", 0),
    ("runrf", 1),
    ("walkinj", 0),
    ("runinj", 1),
    ("cwalkinj", 2),
];

/// Number of measured clips: [`CLIPS`] and [`VARIANTS`].
pub const CLIP_COUNT: usize = CLIPS.len() + VARIANTS.len();

/// The name of measured clip `i`.
#[must_use]
pub fn clip_name(i: usize) -> &'static str {
    if i < CLIPS.len() {
        CLIPS[i]
    } else {
        VARIANTS[i - CLIPS.len()].0
    }
}

/// Model columns of `appearance.2da`, in the order they are tried.
const MODEL_COLUMNS: [&str; 15] = [
    "race", "modela", "modelb", "modelc", "modeld", "modele", "modelf", "modelg", "modelh",
    "modeli", "modelj", "modelk", "modell", "modelm", "modeln",
];

/// Arguments of `stride`.
#[derive(Debug, Args)]
pub struct StrideArgs {
    /// Samples per clip cycle.
    #[arg(long, default_value_t = 240)]
    pub samples: usize,
    /// The stance height fraction of a foot's height range (sensitivity check).
    #[arg(long, default_value_t = crate::stride_measure::STANCE_HEIGHT_FRACTION)]
    pub stance_fraction: f64,
    /// How many outlier rows to list per gait.
    #[arg(long, default_value_t = 6)]
    pub outliers: usize,
    /// How many skeleton groups (by first supermodel) to list.
    #[arg(long, default_value_t = 6)]
    pub groups: usize,
}

/// The core's provisional gait speeds in metres per second.
#[must_use]
pub fn core_speeds_mps() -> (f64, f64) {
    let per_second = |mm_per_tick: i64| mm_per_tick as f64 * TICKS_PER_SECOND / 1000.0;
    (
        per_second(PLAYER_WALK_MM_PER_TICK),
        per_second(PLAYER_SPEED_MM_PER_TICK),
    )
}

/// One row of `appearance.2da`, as far as this report reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct AppearanceRow {
    /// The row number.
    pub row: usize,
    /// The model that the row resolved to (lowercase resref).
    pub model: Option<String>,
    /// `walkdist`.
    pub walkdist: Option<f64>,
    /// `rundist`.
    pub rundist: Option<f64>,
    /// The `creaturespeed.2da` row that `moverate` names.
    pub speed_row: Option<usize>,
    /// `walkrate` of the `creaturespeed.2da` row that `moverate` names.
    pub walkrate: Option<f64>,
    /// `runrate` of that row.
    pub runrate: Option<f64>,
}

/// What the report knows about one model.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelEntry {
    /// The nearest supermodel.
    pub supermodel: Option<String>,
    /// The model did not parse.
    pub parse_failed: bool,
    /// For each of [`CLIPS`]: `None` if the model has no such clip.
    pub clips: [Option<ClipMeasure>; CLIP_COUNT],
}

/// Measures the four locomotion clips of `model`, taking each from the model
/// itself or, failing that, from the first supermodel in `inherited` (chain
/// order, nearest first) that has it; the converter's rule.
#[must_use]
pub fn analyze_model(
    model: &Mdl,
    inherited: &[Animation],
    params: Params,
) -> [Option<ClipMeasure>; CLIP_COUNT] {
    let inherited_scale =
        if model.header.animation_scale.is_finite() && model.header.animation_scale > 0.0 {
            model.header.animation_scale
        } else {
            1.0
        };
    std::array::from_fn(|i| {
        let name = clip_name(i);
        let own = model
            .animations
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .map(|a| (a, 1.0));
        let found = own.or_else(|| {
            inherited
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(name))
                .map(|a| (a, inherited_scale))
        });
        found.map(|(clip, scale)| measure_clip(model, clip, scale, params))
    })
}

/// Count, minimum, median and maximum of a sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dist {
    /// Sample size.
    pub n: usize,
    /// Smallest value.
    pub min: f64,
    /// Median.
    pub median: f64,
    /// Largest value.
    pub max: f64,
}

impl Dist {
    /// The distribution of `values`, or `None` when empty.
    #[must_use]
    pub fn of(values: &[f64]) -> Option<Self> {
        let median = median(values)?;
        Some(Self {
            n: values.len(),
            min: values.iter().copied().fold(f64::MAX, f64::min),
            median,
            max: values.iter().copied().fold(f64::MIN, f64::max),
        })
    }

    fn cells(self) -> String {
        format!(
            "{:>4}  {:>7.2} {:>7.2} {:>7.2}",
            self.n, self.min, self.median, self.max
        )
    }
}

/// Pearson correlation of two equal-length samples, `None` below three pairs
/// or when either is constant.
#[must_use]
pub fn pearson(x: &[f64], y: &[f64]) -> Option<f64> {
    if x.len() != y.len() || x.len() < 3 {
        return None;
    }
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in x.iter().zip(y) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    (sxx > 1e-12 && syy > 1e-12).then(|| sxy / (sxx * syy).sqrt())
}

/// Coefficient of variation (standard deviation over mean), `None` for fewer
/// than two values or a zero mean.
#[must_use]
pub fn coefficient_of_variation(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    if mean.abs() < 1e-12 {
        return None;
    }
    let var = values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    Some(var.sqrt() / mean)
}

fn parse_num(cell: Option<&str>) -> Option<f64> {
    let v = cell?.trim();
    if v.is_empty() || v == "****" {
        return None;
    }
    v.parse::<f64>().ok().filter(|x| x.is_finite())
}

fn read_2da(manager: &ResourceManager, name: &str) -> anyhow::Result<TwoDa> {
    let key = ResourceKey::new(ResRef::new(name)?, ResourceType::TwoDa);
    let found = manager
        .resolve(&key)?
        .with_context(|| format!("{name}.2da is not in the resource stack"))?;
    TwoDa::parse(&found.bytes).with_context(|| format!("{name}.2da does not parse"))
}

/// How `moverate` cells were matched to `creaturespeed.2da` rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoveRateMatches {
    /// Matched as a row number.
    pub by_index: usize,
    /// Matched against the `2daname` column.
    pub by_2daname: usize,
    /// Matched against the `label` column.
    pub by_label: usize,
    /// No match (including empty cells).
    pub unmatched: usize,
}

fn creaturespeed_row(
    speeds: &TwoDa,
    cell: Option<&str>,
    matches: &mut MoveRateMatches,
) -> Option<usize> {
    let v = cell?.trim();
    if v.is_empty() || v == "****" {
        matches.unmatched += 1;
        return None;
    }
    if let Ok(i) = v.parse::<usize>()
        && i < speeds.row_count()
    {
        matches.by_index += 1;
        return Some(i);
    }
    for (column, counter) in [("2daname", 0), ("label", 1)] {
        if speeds.column_index(column).is_none() {
            continue;
        }
        if let Some(i) = (0..speeds.row_count()).find(|&r| {
            speeds
                .cell_by_name(r, column)
                .is_some_and(|c| c.trim().eq_ignore_ascii_case(v))
        }) {
            if counter == 0 {
                matches.by_2daname += 1;
            } else {
                matches.by_label += 1;
            }
            return Some(i);
        }
    }
    matches.unmatched += 1;
    None
}

fn has_model(manager: &ResourceManager, cache: &mut BTreeMap<String, bool>, name: &str) -> bool {
    *cache.entry(name.to_owned()).or_insert_with(|| {
        ResRef::new(name)
            .ok()
            .map(|r| ResourceKey::new(r, ResourceType::Mdl))
            .is_some_and(|k| manager.resolve(&k).ok().flatten().is_some())
    })
}

/// Reads `appearance.2da` and `creaturespeed.2da` into rows.
fn read_rows(
    manager: &ResourceManager,
) -> anyhow::Result<(Vec<AppearanceRow>, MoveRateMatches, TwoDa)> {
    let appearance = read_2da(manager, "appearance")?;
    let speeds = read_2da(manager, "creaturespeed")?;
    let mut matches = MoveRateMatches::default();
    let mut exists = BTreeMap::new();
    let mut rows = Vec::with_capacity(appearance.row_count());
    for row in 0..appearance.row_count() {
        let model = MODEL_COLUMNS.iter().find_map(|col| {
            let v = appearance
                .cell_by_name(row, col)?
                .trim()
                .to_ascii_lowercase();
            (!v.is_empty() && v != "****" && v != "null" && has_model(manager, &mut exists, &v))
                .then_some(v)
        });
        let speed_row = creaturespeed_row(
            &speeds,
            appearance.cell_by_name(row, "moverate"),
            &mut matches,
        );
        let rate = |col: &str| speed_row.and_then(|r| parse_num(speeds.cell_by_name(r, col)));
        rows.push(AppearanceRow {
            row,
            model,
            speed_row,
            walkdist: parse_num(appearance.cell_by_name(row, "walkdist")),
            rundist: parse_num(appearance.cell_by_name(row, "rundist")),
            walkrate: rate("walkrate"),
            runrate: rate("runrate"),
        });
    }
    Ok((rows, matches, speeds))
}

/// Parses and measures one model from the stack.
fn measure_model(
    manager: &ResourceManager,
    name: &str,
    supers: &mut BTreeMap<String, Rc<Vec<Animation>>>,
    params: Params,
) -> ModelEntry {
    let failed = ModelEntry {
        supermodel: None,
        parse_failed: true,
        clips: [None; CLIP_COUNT],
    };
    let Ok(resref) = ResRef::new(name) else {
        return failed;
    };
    let read = |ty| {
        manager
            .resolve(&ResourceKey::new(resref, ty))
            .ok()
            .flatten()
            .map(|r| r.bytes)
    };
    let Some(mdl_bytes) = read(ResourceType::Mdl) else {
        return failed;
    };
    let mdx_bytes = read(ResourceType::Mdx).unwrap_or_default();
    let Ok(model) = Mdl::parse(&mdl_bytes, &mdx_bytes) else {
        return failed;
    };
    let supermodel = model
        .header
        .supermodel
        .as_ref()
        .map(|s| s.to_ascii_lowercase());
    let inherited = supermodel.as_ref().map_or_else(
        || Rc::new(Vec::new()),
        |first| {
            Rc::clone(supers.entry(first.clone()).or_insert_with(|| {
                let chain = resolve_supermodel_chain(manager, name, Some(first));
                let mut all = Vec::new();
                for bytes in &chain.mdl_bytes {
                    if let Ok((_, animations)) = Mdl::parse_animations(bytes) {
                        all.extend(animations);
                    }
                }
                Rc::new(all)
            }))
        },
    );
    ModelEntry {
        supermodel,
        parse_failed: false,
        clips: analyze_model(&model, &inherited, params),
    }
}

/// Everything the report prints.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// The profile id.
    pub profile: String,
    /// The appearance rows.
    pub rows: Vec<AppearanceRow>,
    /// The measured models by resref.
    pub models: BTreeMap<String, ModelEntry>,
    /// `moverate` matching counts.
    pub matches: MoveRateMatches,
    /// The `walkrate`/`runrate` columns of every `creaturespeed.2da` row.
    pub speed_table: Vec<(Option<f64>, Option<f64>)>,
}

/// Report layout options.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    /// Outlier rows per gait.
    pub outliers: usize,
    /// Skeleton groups.
    pub groups: usize,
}

fn stride_speed(m: &Option<ClipMeasure>) -> Option<f64> {
    m.as_ref()?.stride.as_ref().ok().map(|s| s.speed_mps)
}

/// A gait: its clips (indices into [`CLIPS`]), and its core speed.
struct Gait {
    name: &'static str,
    clips: [usize; 2],
}

const GAITS: [Gait; 2] = [
    Gait {
        name: "walk",
        clips: [0, 2],
    },
    Gait {
        name: "run",
        clips: [1, 3],
    },
];

/// Renders the report.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn render(inputs: &Inputs, layout: Layout) -> String {
    let (core_walk, core_run) = core_speeds_mps();
    let mut out = String::new();
    let _ = writeln!(out, "stride report   profile: {}", inputs.profile);
    let modelled: Vec<&AppearanceRow> = inputs.rows.iter().filter(|r| r.model.is_some()).collect();
    let failed = inputs.models.values().filter(|m| m.parse_failed).count();
    let _ = writeln!(
        out,
        "appearance rows: {}   with a model: {}   distinct models: {} (unparsed: {failed})",
        inputs.rows.len(),
        modelled.len(),
        inputs.models.len()
    );
    let _ = writeln!(
        out,
        "core provisional speeds: walk {core_walk:.2} m/s ({PLAYER_WALK_MM_PER_TICK} mm/tick), run {core_run:.2} m/s ({PLAYER_SPEED_MM_PER_TICK} mm/tick), {TICKS_PER_SECOND:.0} Hz"
    );
    let m = inputs.matches;
    let _ = writeln!(
        out,
        "moverate cells matched to creaturespeed rows: by number {}, by 2daname {}, by label {}, none {}",
        m.by_index, m.by_2daname, m.by_label, m.unmatched
    );
    let mut per_speed_row: BTreeMap<usize, usize> = BTreeMap::new();
    for r in &inputs.rows {
        if let Some(s) = r.speed_row {
            *per_speed_row.entry(s).or_default() += 1;
        }
    }
    let _ = writeln!(
        out,
        "appearance rows per creaturespeed row (by moverate): {}",
        per_speed_row
            .iter()
            .map(|(s, n)| format!("{s}: {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        out,
        "creaturespeed.2da: {} rows (walkrate, runrate): {}",
        inputs.speed_table.len(),
        inputs
            .speed_table
            .iter()
            .map(|(w, r)| format!(
                "({}, {})",
                w.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}")),
                r.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}"))
            ))
            .collect::<Vec<_>>()
            .join(" ")
    );

    // 1. Root translation, per clip over distinct models.
    let _ = writeln!(out, "\n== 1. Root translation (distinct models) ==");
    let _ = writeln!(
        out,
        "clip    present measured  root-track root-moves  root travel max m | body travel m (n min med max) | body net per cycle max m"
    );
    for (ci, clip) in CLIPS.iter().enumerate() {
        let present: Vec<&ClipMeasure> = inputs
            .models
            .values()
            .filter_map(|e| e.clips[ci].as_ref())
            .collect();
        let measured = present.iter().filter(|c| c.stride.is_ok()).count();
        let track = present
            .iter()
            .filter(|c| c.root.root_position_track)
            .count();
        let moves = present.iter().filter(|c| c.root.root_moves()).count();
        let root_max = present
            .iter()
            .map(|c| c.root.root_range)
            .fold(0.0, f64::max);
        let body: Vec<f64> = present
            .iter()
            .filter(|c| c.stride.is_ok())
            .map(|c| c.root.body_range)
            .collect();
        let body_net = present
            .iter()
            .filter(|c| c.stride.is_ok())
            .map(|c| c.root.body_net)
            .fold(0.0, f64::max);
        let _ = writeln!(
            out,
            "{clip:<7} {:>7} {measured:>8}  {track:>10} {moves:>10}  {root_max:>17.3} | {} | {body_net:>8.3}",
            present.len(),
            Dist::of(&body).map_or_else(
                || "-".to_owned(),
                |d| format!("{:>3} {:>5.2} {:>5.2} {:>5.2}", d.n, d.min, d.median, d.max)
            ),
        );
    }
    let mut skips: BTreeMap<Skip, usize> = BTreeMap::new();
    for e in inputs.models.values() {
        for c in e.clips[..CLIPS.len()].iter().flatten() {
            if let Err(s) = c.stride {
                *skips.entry(s).or_default() += 1;
            }
        }
    }
    let _ = writeln!(
        out,
        "clips without a stride speed: {}",
        if skips.is_empty() {
            "none".to_owned()
        } else {
            skips
                .iter()
                .map(|(s, n)| format!("{} {n}", s.label()))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    let inconsistent = inputs
        .models
        .values()
        .flat_map(|e| e.clips[..CLIPS.len()].iter().flatten())
        .filter(|c| c.stride.as_ref().is_ok_and(|s| !s.consistent))
        .count();
    let _ = writeln!(
        out,
        "measured clips whose swing does not run the other way: {inconsistent}"
    );

    // 2. Ground speed per clip over distinct models.
    let _ = writeln!(
        out,
        "\n== 2. Ground speed implied by the stride, m/s (distinct models) =="
    );
    let _ = writeln!(
        out,
        "clip        n     min  median     max   | per cycle m: n min med max | clip length s: n min med max | duty med | foot spread med"
    );
    for (ci, clip) in CLIPS.iter().enumerate() {
        let strides: Vec<crate::stride_measure::Stride> = inputs
            .models
            .values()
            .filter_map(|e| e.clips[ci].as_ref()?.stride.ok())
            .collect();
        let speeds: Vec<f64> = strides.iter().map(|s| s.speed_mps).collect();
        let per_cycle: Vec<f64> = strides.iter().map(|s| s.stride_m).collect();
        let duty: Vec<f64> = strides.iter().map(|s| s.duty).collect();
        let spread: Vec<f64> = strides.iter().map(|s| s.spread).collect();
        let lengths: Vec<f64> = inputs
            .models
            .values()
            .filter_map(|e| e.clips[ci].as_ref())
            .filter(|c| c.stride.is_ok())
            .map(|c| c.length_s)
            .collect();
        let _ = writeln!(
            out,
            "{clip:<6} {}   | {} | {} | {:>8} | {:>8}",
            Dist::of(&speeds).map_or_else(|| "none".to_owned(), Dist::cells),
            Dist::of(&per_cycle).map_or_else(|| "-".to_owned(), Dist::cells),
            Dist::of(&lengths).map_or_else(|| "-".to_owned(), Dist::cells),
            median(&duty).map_or_else(|| "-".to_owned(), |v| format!("{v:.2}")),
            median(&spread).map_or_else(|| "-".to_owned(), |v| format!("{v:.2}")),
        );
    }

    // 3. Against appearance.2da and the core, per appearance row.
    let _ = writeln!(
        out,
        "\n== 3. Against appearance.2da and the core (appearance rows) =="
    );
    for gait in &GAITS {
        let (core, dist_col, rate_col) = if gait.name == "walk" {
            (core_walk, "walkdist", "walkrate")
        } else {
            (core_run, "rundist", "runrate")
        };
        let dist_of = |r: &AppearanceRow| {
            if gait.name == "walk" {
                r.walkdist
            } else {
                r.rundist
            }
        };
        let rate_of = |r: &AppearanceRow| {
            if gait.name == "walk" {
                r.walkrate
            } else {
                r.runrate
            }
        };
        let table_values: Vec<f64> = inputs
            .rows
            .iter()
            .filter_map(dist_of)
            .filter(|v| *v > 0.0)
            .collect();
        let _ = writeln!(
            out,
            "\n-- {} (core {core:.2} m/s); {dist_col}: {}; creaturespeed {rate_col} via moverate: {}",
            gait.name,
            Dist::of(&table_values).map_or_else(|| "none".to_owned(), Dist::cells),
            Dist::of(
                &inputs
                    .rows
                    .iter()
                    .filter_map(rate_of)
                    .filter(|v| *v > 0.0)
                    .collect::<Vec<_>>()
            )
            .map_or_else(|| "none".to_owned(), Dist::cells),
        );
        for &ci in &gait.clips {
            // One entry per row with a measured clip.
            let mut speeds = Vec::new();
            let mut over_dist = Vec::new();
            let mut over_core = Vec::new();
            let (mut pair_speed, mut pair_dist) = (Vec::new(), Vec::new());
            let (mut rate_speed, mut rate_val, mut over_rate) =
                (Vec::new(), Vec::new(), Vec::new());
            let mut rows_with_clip = 0;
            let (mut over_cycle, mut cycle_len, mut cycle_dist) =
                (Vec::new(), Vec::new(), Vec::new());
            for r in &inputs.rows {
                let Some(model) = r.model.as_ref().and_then(|m| inputs.models.get(m)) else {
                    continue;
                };
                if model.clips[ci].is_some() {
                    rows_with_clip += 1;
                }
                let Some(v) = stride_speed(&model.clips[ci]) else {
                    continue;
                };
                speeds.push(v);
                over_core.push(v / core);
                if let Some(d) = dist_of(r).filter(|d| *d > 0.0) {
                    over_dist.push(v / d);
                    if let Some(s) = model.clips[ci].as_ref().and_then(|c| c.stride.ok()) {
                        over_cycle.push(s.stride_m / d);
                        cycle_len.push(s.stride_m);
                        cycle_dist.push(d);
                    }
                    pair_speed.push(v);
                    pair_dist.push(d);
                }
                if let Some(d) = rate_of(r).filter(|d| *d > 0.0) {
                    over_rate.push(v / d);
                    rate_speed.push(v);
                    rate_val.push(d);
                }
            }
            let _ = writeln!(
                out,
                "{:<6} rows with the clip {rows_with_clip}, measured {}",
                CLIPS[ci],
                speeds.len()
            );
            let line = |label: &str, d: Option<Dist>, cv: Option<f64>, r: Option<f64>| {
                format!(
                    "    {label:<26} {}   cv {}   r {}",
                    d.map_or_else(|| "none".to_owned(), Dist::cells),
                    cv.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}")),
                    r.map_or_else(|| "-".to_owned(), |v| format!("{v:.2}")),
                )
            };
            let _ = writeln!(
                out,
                "{}",
                line(
                    "speed m/s",
                    Dist::of(&speeds),
                    coefficient_of_variation(&speeds),
                    None
                )
            );
            let _ = writeln!(
                out,
                "{}",
                line(
                    "speed / core constant",
                    Dist::of(&over_core),
                    coefficient_of_variation(&over_core),
                    None
                )
            );
            let _ = writeln!(
                out,
                "{}",
                line(
                    &format!("speed / {dist_col}"),
                    Dist::of(&over_dist),
                    coefficient_of_variation(&over_dist),
                    pearson(&pair_speed, &pair_dist)
                )
            );
            let _ = writeln!(
                out,
                "{}",
                line(
                    &format!("cycle distance / {dist_col}"),
                    Dist::of(&over_cycle),
                    coefficient_of_variation(&over_cycle),
                    pearson(&cycle_len, &cycle_dist)
                )
            );
            let _ = writeln!(
                out,
                "{}",
                line(
                    &format!("speed / {rate_col} (moverate)"),
                    Dist::of(&over_rate),
                    coefficient_of_variation(&over_rate),
                    pearson(&rate_speed, &rate_val)
                )
            );
        }
        // Outliers of the primary clip against its walkdist/rundist.
        let ci = gait.clips[0];
        let mut ratios: Vec<(usize, &str, f64, f64, f64)> = Vec::new();
        for r in &inputs.rows {
            let Some(model_name) = r.model.as_deref() else {
                continue;
            };
            let Some(model) = inputs.models.get(model_name) else {
                continue;
            };
            if let (Some(v), Some(d)) = (
                stride_speed(&model.clips[ci]),
                dist_of(r).filter(|d| *d > 0.0),
            ) {
                ratios.push((r.row, model_name, v, d, v / d));
            }
        }
        let med = median(&ratios.iter().map(|r| r.4).collect::<Vec<_>>());
        if let Some(med) = med {
            ratios.sort_by(|a, b| {
                (b.4 / med)
                    .max(med / b.4)
                    .total_cmp(&(a.4 / med).max(med / a.4))
            });
            let _ = writeln!(
                out,
                "  outliers of {} / {dist_col} (median ratio {med:.2}); row, model, speed, {dist_col}, ratio:",
                CLIPS[ci]
            );
            for (row, model, v, d, ratio) in ratios.iter().take(layout.outliers) {
                let _ = writeln!(
                    out,
                    "    row {row:>3}  {model:<14} {v:>6.2}  {d:>6.2}  {ratio:>6.2}"
                );
            }
        }
    }

    // 4. Skeleton groups.
    let _ = writeln!(
        out,
        "\n== 4. Groups by nearest supermodel (appearance rows) =="
    );
    let _ = writeln!(
        out,
        "median speed m/s (rows measured) of each clip, then the median table value (rows):"
    );
    let _ = writeln!(
        out,
        "{:<18} {:>5}  {:<11} {:<11} {:<11} {:<11}  {:<11} {:<11}",
        "supermodel", "rows", "walk", "run", "cwalk", "crun", "walkdist", "rundist"
    );
    let mut groups: BTreeMap<Option<&str>, Vec<&AppearanceRow>> = BTreeMap::new();
    for r in &inputs.rows {
        if let Some(e) = r.model.as_ref().and_then(|m| inputs.models.get(m)) {
            groups.entry(e.supermodel.as_deref()).or_default().push(r);
        }
    }
    let mut ordered: Vec<_> = groups.into_iter().collect();
    ordered.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (sup, rows) in ordered.iter().take(layout.groups) {
        let pick = |ci: usize| -> Vec<f64> {
            rows.iter()
                .filter_map(|r| stride_speed(&inputs.models.get(r.model.as_ref()?)?.clips[ci]))
                .collect()
        };
        let col = |f: fn(&AppearanceRow) -> Option<f64>| -> Vec<f64> {
            rows.iter()
                .filter_map(|r| f(r))
                .filter(|v| *v > 0.0)
                .collect()
        };
        let cell = |v: &[f64]| {
            median(v).map_or_else(|| "-".to_owned(), |m| format!("{m:.2} ({})", v.len()))
        };
        let _ = writeln!(
            out,
            "{:<18} {:>5}  {:<11} {:<11} {:<11} {:<11}  {:<11} {:<11}",
            sup.unwrap_or("(none)"),
            rows.len(),
            cell(&pick(0)),
            cell(&pick(1)),
            cell(&pick(2)),
            cell(&pick(3)),
            cell(&col(|r| r.walkdist)),
            cell(&col(|r| r.rundist)),
        );
    }

    // 5. Variants: does the wielded weapon class or injury change the stride?
    let _ = writeln!(
        out,
        "\n== 5. Locomotion variants against their base clip (distinct models) =="
    );
    let _ = writeln!(
        out,
        "clip        base     present measured   speed m/s (n min med max)        speed / base speed (n min med max)"
    );
    for (vi, (name, base)) in VARIANTS.iter().enumerate() {
        let ci = CLIPS.len() + vi;
        let present = inputs
            .models
            .values()
            .filter(|e| e.clips[ci].is_some())
            .count();
        let mut speeds = Vec::new();
        let mut ratios = Vec::new();
        for e in inputs.models.values() {
            if let Some(v) = stride_speed(&e.clips[ci]) {
                speeds.push(v);
                if let Some(b) = stride_speed(&e.clips[*base]).filter(|b| *b > 0.0) {
                    ratios.push(v / b);
                }
            }
        }
        let _ = writeln!(
            out,
            "{name:<11} {:<8} {present:>7} {:>8}   {}   {}",
            CLIPS[*base],
            speeds.len(),
            Dist::of(&speeds).map_or_else(|| "none".to_owned(), Dist::cells),
            Dist::of(&ratios).map_or_else(|| "none".to_owned(), Dist::cells),
        );
    }
    out
}

/// Runs `stride`.
///
/// # Errors
///
/// Configuration, opening and parse errors; a stack without
/// `appearance.2da` or `creaturespeed.2da`.
pub fn run(args: &StrideArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (manager, _report) = ResourceManager::open_profile(&profile, stack_options(None, false)?)
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let (rows, matches, speeds) = read_rows(&manager)?;
    if rows.is_empty() {
        bail!("appearance.2da has no rows");
    }
    let mut supers = BTreeMap::new();
    let mut models = BTreeMap::new();
    for name in rows.iter().filter_map(|r| r.model.as_ref()) {
        if !models.contains_key(name) {
            let entry = measure_model(
                &manager,
                name,
                &mut supers,
                Params {
                    samples: args.samples,
                    stance_fraction: args.stance_fraction,
                },
            );
            models.insert(name.clone(), entry);
        }
    }
    let speed_table = (0..speeds.row_count())
        .map(|r| {
            (
                parse_num(speeds.cell_by_name(r, "walkrate")),
                parse_num(speeds.cell_by_name(r, "runrate")),
            )
        })
        .collect();
    let inputs = Inputs {
        profile: profile.id.to_string(),
        rows,
        models,
        matches,
        speed_table,
    };
    print!(
        "{}",
        render(
            &inputs,
            Layout {
                outliers: args.outliers,
                groups: args.groups,
            }
        )
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stride_measure::testkit::{SynNode, SyntheticModel, walker};
    use cotoroid_formats::mdl::Mdl;

    /// A skeleton `kid` (feet, no clips, animation scale `scale`) whose
    /// clips live in the supermodel `walker`, as for the creatures.
    fn kid_and_walker(scale: f32) -> (Mdl, Vec<Animation>) {
        let mut kid = SyntheticModel::new("kid");
        kid.animation_scale = scale;
        let hip = kid.add(SynNode::dummy("hip", Some(0)));
        kid.add(SynNode::dummy("lfoot", Some(hip)));
        kid.add(SynNode::dummy("rfoot", Some(hip)));
        let (kid_mdl, kid_mdx) = kid.build();
        let model = Mdl::parse(&kid_mdl, &kid_mdx).unwrap();
        let (sup_mdl, _) = walker(0.6, 1.0).build();
        let (_, animations) = Mdl::parse_animations(&sup_mdl).unwrap();
        (model, animations)
    }

    fn entry(clips: [Option<ClipMeasure>; CLIP_COUNT]) -> ModelEntry {
        ModelEntry {
            supermodel: Some("walker".to_owned()),
            parse_failed: false,
            clips,
        }
    }

    #[test]
    fn inherited_clip_is_found_by_name_and_scaled() {
        let (model, inherited) = kid_and_walker(1.0);
        let clips = analyze_model(&model, &inherited, Params::default());
        // The synthetic walker's `walk` clip: 0.6 m of foot travel in 0.6 s.
        let walk = clips[0].unwrap().stride.unwrap();
        assert!((walk.speed_mps - 1.0).abs() < 0.03, "{}", walk.speed_mps);
        assert!(clips[1].is_none(), "the supermodel has no run clip");
        assert!(clips[CLIPS.len()..].iter().all(Option::is_none));

        let (scaled, inherited) = kid_and_walker(1.5);
        let walk = analyze_model(&scaled, &inherited, Params::default())[0]
            .unwrap()
            .stride
            .unwrap();
        assert!((walk.speed_mps - 1.5).abs() < 0.05, "{}", walk.speed_mps);
    }

    #[test]
    fn a_model_that_has_the_clip_itself_wins_over_the_supermodel() {
        let own = walker(0.5, 1.0);
        let (mdl, mdx) = own.build();
        let model = Mdl::parse(&mdl, &mdx).unwrap();
        let (_, inherited) = kid_and_walker(1.0);
        let clips = analyze_model(&model, &inherited, Params::default());
        let speed = clips[0].unwrap().stride.unwrap().speed_mps;
        // Own clip: duty 0.5 gives 0.6 / 0.5 = 1.2 m/s, not the inherited 1.0.
        assert!((speed - 1.2).abs() < 0.04, "{speed}");
    }

    #[test]
    fn distribution_and_correlation_helpers() {
        let d = Dist::of(&[3.0, 1.0, 2.0, 10.0]).unwrap();
        assert_eq!((d.n, d.min, d.median, d.max), (4, 1.0, 2.5, 10.0));
        assert!(Dist::of(&[]).is_none());
        let x = [1.0, 2.0, 3.0, 4.0];
        assert!((pearson(&x, &[2.0, 4.0, 6.0, 8.0]).unwrap() - 1.0).abs() < 1e-12);
        assert!((pearson(&x, &[8.0, 6.0, 4.0, 2.0]).unwrap() + 1.0).abs() < 1e-12);
        assert!(pearson(&x, &[1.0; 4]).is_none());
        assert!(pearson(&x[..2], &x[..2]).is_none());
        assert!((coefficient_of_variation(&[2.0, 2.0, 2.0]).unwrap()).abs() < 1e-12);
        assert!((coefficient_of_variation(&[1.0, 3.0]).unwrap() - 0.5).abs() < 1e-12);
        assert!(coefficient_of_variation(&[1.0]).is_none());
    }

    #[test]
    fn core_speeds_are_the_locomotion_constants() {
        let (walk, run) = core_speeds_mps();
        assert!((walk - 1.8).abs() < 1e-12);
        assert!((run - 4.5).abs() < 1e-12);
    }

    #[test]
    fn moverate_is_matched_by_row_number_then_2daname_then_label() {
        let mut t = TwoDa::new(vec![
            "label".to_owned(),
            "2daname".to_owned(),
            "walkrate".to_owned(),
        ]);
        t.push_row(vec![
            Some("Alpha".into()),
            Some("PLAYER".into()),
            Some("1.7".into()),
        ]);
        t.push_row(vec![
            Some("Beta".into()),
            Some("FAST".into()),
            Some("2.5".into()),
        ]);
        let mut m = MoveRateMatches::default();
        assert_eq!(creaturespeed_row(&t, Some("1"), &mut m), Some(1));
        assert_eq!(creaturespeed_row(&t, Some("player"), &mut m), Some(0));
        assert_eq!(creaturespeed_row(&t, Some("Beta"), &mut m), Some(1));
        assert_eq!(creaturespeed_row(&t, Some("nope"), &mut m), None);
        assert_eq!(creaturespeed_row(&t, Some("****"), &mut m), None);
        assert_eq!(creaturespeed_row(&t, None, &mut m), None);
        assert_eq!((m.by_index, m.by_2daname, m.by_label), (1, 1, 1));
        assert_eq!(m.unmatched, 2, "an absent cell is not counted");
    }

    #[test]
    fn the_report_compares_clip_speed_with_the_table_and_the_core() {
        let (model, inherited) = kid_and_walker(1.0);
        let clips = analyze_model(&model, &inherited, Params::default());
        let mut models = BTreeMap::new();
        models.insert("kid".to_owned(), entry(clips));
        let row = |row, walkdist| AppearanceRow {
            row,
            model: Some("kid".to_owned()),
            speed_row: Some(0),
            walkdist,
            rundist: None,
            walkrate: Some(0.5),
            runrate: None,
        };
        let inputs = Inputs {
            profile: "synthetic".to_owned(),
            rows: vec![row(0, Some(2.0)), row(1, Some(1.0)), row(2, None)],
            models,
            matches: MoveRateMatches::default(),
            speed_table: vec![(Some(0.5), None)],
        };
        let text = render(
            &inputs,
            Layout {
                outliers: 2,
                groups: 2,
            },
        );
        assert!(text.contains("appearance rows: 3   with a model: 3   distinct models: 1"));
        // Speed 1.0 m/s over the core's 1.8 m/s walk, over walkdist 2.0 and
        // 1.0 (median of 0.5 and 1.0 is 0.75), over walkrate 0.5 (2.0).
        let line = |label: &str| {
            text.lines()
                .find(|l| l.trim_start().starts_with(label))
                .unwrap_or_else(|| panic!("no `{label}` line in\n{text}"))
                .to_owned()
        };
        assert!(line("speed / core constant").contains("0.56"));
        assert!(line("speed / walkdist").contains("0.75"));
        assert!(line("speed / walkrate (moverate)").contains("2.00"));
        // The row without a walkdist counts for the core and the rate only.
        assert!(text.contains("rows with the clip 3, measured 3"));
        assert!(text.contains("outliers of walk / walkdist"));
        assert!(
            text.contains("walker"),
            "the group table names the supermodel"
        );
    }
}

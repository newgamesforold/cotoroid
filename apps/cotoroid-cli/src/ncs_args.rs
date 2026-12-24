// SPDX-License-Identifier: GPL-3.0-or-later

//! `ncs args`: the constant arguments of the call sites of chosen engine
//! routines, over the scripts that win in the resource stack.
//!
//! The compiler pushes the arguments of an `ACTION` right to left, so the
//! `arg_count` instructions before it are the arguments, the one just before
//! it being the first. A call site counts as constant when each of them is a
//! `CONSTI`, a `CONSTF` or a `CONSTF` followed by `NEGF` (how a negative
//! literal compiles); anything else (a local, an expression, a stored
//! state) is counted as not constant.
//!
//! The report is counts and numbers only, grouped by the sign of a float
//! argument: no script names, no strings. It was written to answer
//! how many `ActionPlayAnimation` / `PlayAnimation` call sites pass
//! a zero or negative speed, or a negative duration.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_core::script::animation::load_models;
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{
    ContentProfile, ProviderId, ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType,
    SharedProvider, StackOptions,
};
use rayon::prelude::*;

use crate::context::{ConfigArgs, load_from_cwd};
use crate::formats_scan::NCS_TYPE_ID;
use crate::ncs_cmd::load_registry;

/// Arguments of `ncs args`.
#[derive(Debug, Args)]
pub struct ArgsArgs {
    /// Routines to scan (default: ActionPlayAnimation and PlayAnimation).
    #[arg(long = "routine", value_name = "NAME")]
    routines: Vec<String>,
    /// Only the scripts of this module's capsules.
    #[arg(long, value_name = "NAME")]
    module: Option<String>,
    /// Also print the histogram of the constant integer values of this argument
    /// (1-based; for the animation of `ActionPlayAnimation` it is 1, for
    /// `CutsceneAttack` it is 2), marking the values the creature and the
    /// object animation tables of the core do not know.
    #[arg(long, value_name = "N")]
    values: Option<usize>,
    /// Histogram the N instructions that follow each call site.
    #[arg(long, value_name = "N")]
    follow: Option<usize>,
    /// Also write a TSV with one line per call site: layer/provider, module,
    /// script, routine, offset and the constant value of the `--values` argument
    /// (`-` if not constant; argument 1 when `--values` is not given).
    #[arg(long, value_name = "FILE")]
    sites: Option<std::path::PathBuf>,
}

/// One constant argument.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Const {
    Int(i32),
    Float(f32),
}

/// `--follow N`: how many instructions after each call site to histogram.
static FOLLOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FOLLOW_HIST: std::sync::Mutex<BTreeMap<String, usize>> =
    std::sync::Mutex::new(BTreeMap::new());

/// The decoded arguments of one call site, first argument first (`None`: not
/// a constant).
type Site = Vec<Option<Const>>;

/// The call sites of one winning script, with where it came from.
struct ScriptSites {
    /// The provider (layer) that won.
    provider: String,
    /// The module whose capsule it came from (empty: global).
    module: String,
    script: String,
    sites: Vec<(u16, Site, u32)>,
}

/// One line of the `--sites` TSV: provider, module, script, routine, offset
/// and the argument's constant value (`-` when it is not a constant).
fn site_line(script: &ScriptSites, routine: &str, offset: u32, value: Option<Const>) -> String {
    let value = match value {
        Some(Const::Int(v)) => v.to_string(),
        Some(Const::Float(f)) => f.to_string(),
        None => "-".to_owned(),
    };
    format!(
        "{}	{}	{}	{routine}	{offset}	{value}
",
        script.provider, script.module, script.script
    )
}

/// Call sites of the routines in one script.
fn sites_of(ncs: &Ncs, wanted: &BTreeSet<u16>) -> Vec<(u16, Site, u32)> {
    let mut out = Vec::new();
    for (i, ins) in ncs.instructions.iter().enumerate() {
        let Operands::Action { routine, arg_count } = ins.operands else {
            continue;
        };
        if !wanted.contains(&routine) {
            continue;
        }
        let n = usize::from(arg_count);
        if FOLLOW.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            let k = FOLLOW.load(std::sync::atomic::Ordering::Relaxed);
            let text = ncs
                .instructions
                .iter()
                .skip(i + 1)
                .take(k)
                .map(|x| format!("{:?}{:?}", x.opcode, x.operands))
                .collect::<Vec<_>>()
                .join(" ; ");
            *FOLLOW_HIST
                .lock()
                .expect("histogram lock")
                .entry(format!("{routine}: {text}"))
                .or_insert(0) += 1;
        }
        // Walk back from the ACTION: a constant is one instruction (CONSTI,
        // CONSTF) or two for a negated float (CONSTF, NEGF); a copy of a
        // variable (CPTOPSP) is one argument of unknown value. Past the first
        // argument that is none of these the boundaries are unknown.
        let mut args: Site = Vec::with_capacity(n);
        let mut cursor = i;
        while args.len() < n {
            let value = cursor.checked_sub(1).and_then(|j| {
                let ins = ncs.instructions.get(j)?;
                match (ins.opcode, &ins.operands) {
                    (Opcode::ConstI, Operands::Int(v)) => Some((Some(Const::Int(*v)), 1)),
                    (Opcode::ConstF, Operands::Float(bits)) => {
                        Some((Some(Const::Float(f32::from_bits(*bits))), 1))
                    }
                    (Opcode::NegF, _) => {
                        let before = ncs.instructions.get(j.checked_sub(1)?)?;
                        match (before.opcode, &before.operands) {
                            (Opcode::ConstF, Operands::Float(bits)) => {
                                Some((Some(Const::Float(-f32::from_bits(*bits))), 2))
                            }
                            _ => None,
                        }
                    }
                    // A string or object constant: one instruction, value not read.
                    (Opcode::ConstS | Opcode::ConstO, _) => Some((None, 1)),
                    // A copy of a variable: one instruction, value unknown.
                    (Opcode::CpTopSp, _) => Some((None, 1)),
                    _ => None,
                }
            });
            match value {
                Some((v, used)) => {
                    args.push(v);
                    cursor -= used;
                }
                None => {
                    args.resize(n, None);
                }
            }
        }
        out.push((routine, args, ins.offset));
    }
    out
}

fn float_class(v: Option<Const>) -> &'static str {
    match v {
        Some(Const::Float(f)) if f < 0.0 => "negative",
        Some(Const::Float(0.0)) => "zero",
        Some(Const::Float(_)) => "positive",
        _ => "not constant",
    }
}

/// Counts per routine.
#[derive(Debug, Default)]
struct RoutineCounts {
    sites: usize,
    scripts: BTreeSet<usize>,
    /// Class of argument 1 (speed) and argument 2 (duration).
    speed: BTreeMap<&'static str, usize>,
    duration: BTreeMap<&'static str, usize>,
    /// Sites whose speed is zero or negative, by value.
    odd_speeds: BTreeMap<String, usize>,
    /// Sites whose first argument (the animation) is not a constant.
    animation_not_constant: usize,
    /// Sites with a constant animation in `0..=32` and a negative constant
    /// duration (the direct path).
    direct_sites: usize,
    /// Sites with a negative or zero constant speed together with a
    /// positive constant duration.
    odd_speed_with_duration: usize,
    /// Constant integer values of the argument asked for with `--values`.
    values: BTreeMap<i32, usize>,
    /// Sites where that argument is not a constant integer.
    values_not_constant: usize,
    /// Constant float values of that argument, in thousandths (rounded).
    float_values: BTreeMap<i64, usize>,
}

/// What the `animations.2da` row a `CutsceneAttack` passes resolves to:
/// the row's `name`, and how many of the profile's creature
/// models (the `race` column of `appearance.2da`, supermodels followed) have
/// a clip of that name. Counts only; no names are printed.
struct RowResolution {
    /// Rows of `animations.2da` that have a name, by row index.
    names: Vec<Option<String>>,
    /// The animation names of each creature model (supermodels included).
    models: Vec<BTreeSet<String>>,
}

fn read_bytes(manager: &ResourceManager, name: &str, ty: ResourceType) -> Option<Vec<u8>> {
    let resref = ResRef::new(name).ok()?;
    manager
        .resolve(&ResourceKey::new(resref, ty))
        .ok()
        .flatten()
        .map(|r| r.bytes)
}

impl RowResolution {
    fn load(manager: &ResourceManager) -> Self {
        let table = |name: &str| {
            read_bytes(manager, name, ResourceType::TwoDa).and_then(|b| TwoDa::parse(&b).ok())
        };
        let names = table("animations")
            .map(|t| {
                (0..t.rows.len())
                    .map(|i| {
                        t.cell_by_name(i, "name")
                            .map(|n| n.trim().to_ascii_lowercase())
                            .filter(|n| !n.is_empty() && n != "****")
                    })
                    .collect()
            })
            .unwrap_or_default();
        let race: BTreeSet<String> = table("appearance")
            .map(|t| {
                (0..t.rows.len())
                    .filter_map(|i| t.cell_by_name(i, "race"))
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty() && m != "****")
                    .collect()
            })
            .unwrap_or_default();
        let mut read = |m: &str| read_bytes(manager, m, ResourceType::Mdl);
        let (loaded, _) = load_models(&race, &mut read);
        let models = loaded
            .values()
            .filter(|m| !m.is_empty())
            .map(|m| m.clip_names().map(str::to_owned).collect())
            .collect();
        Self { names, models }
    }

    /// `(named, models that have the clip)` for `row`.
    fn resolve(&self, row: i32) -> (bool, usize) {
        let name = usize::try_from(row)
            .ok()
            .and_then(|r| self.names.get(r))
            .and_then(|n| n.as_deref());
        match name {
            Some(n) => (true, self.models.iter().filter(|m| m.contains(n)).count()),
            None => (false, 0),
        }
    }
}

fn collect_winners(
    manager: &ResourceManager,
    keys: BTreeSet<ResourceKey>,
    seen: &mut BTreeSet<(String, ResourceKey)>,
) -> anyhow::Result<Vec<(ProviderId, ResourceKey)>> {
    let mut fresh = Vec::new();
    for key in keys {
        let Some(found) = manager.lookup(&key)? else {
            continue;
        };
        if seen.insert((found.provider.to_string(), key)) {
            fresh.push((found.provider, key));
        }
    }
    Ok(fresh)
}

fn ncs_keys(
    providers: &mut dyn Iterator<Item = &SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype.id() == NCS_TYPE_ID),
        );
    }
    Ok(keys)
}

/// Runs `ncs args`.
///
/// # Errors
///
/// Configuration, opening and I/O errors.
pub fn run(args: &ArgsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile: ContentProfile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let registry = load_registry(&manager)?.registry;
    let names: Vec<String> = if args.routines.is_empty() {
        vec!["ActionPlayAnimation".into(), "PlayAnimation".into()]
    } else {
        args.routines.clone()
    };
    let mut ids: BTreeMap<u16, String> = BTreeMap::new();
    for n in &names {
        let r = registry
            .routine_by_name(n)
            .with_context(|| format!("no routine `{n}` in this nwscript.nss"))?;
        ids.insert(r.id, r.name.clone());
    }
    let wanted: BTreeSet<u16> = ids.keys().copied().collect();
    FOLLOW.store(
        args.follow.unwrap_or(0),
        std::sync::atomic::Ordering::Relaxed,
    );

    let mut seen = BTreeSet::new();
    let mut scripts = 0_usize;
    let mut per_script: Vec<ScriptSites> = Vec::new();
    let take = |manager: &ResourceManager,
                fresh: Vec<(ProviderId, ResourceKey)>,
                module: &str,
                per_script: &mut Vec<ScriptSites>| {
        let decoded: Vec<Option<ScriptSites>> = fresh
            .par_iter()
            .map(|(provider, key)| {
                let bytes = manager.read_from(provider, key).ok().flatten()?;
                let ncs = Ncs::parse(&bytes).ok()?;
                let sites = sites_of(&ncs, &wanted);
                Some(ScriptSites {
                    provider: provider.to_string(),
                    module: module.to_owned(),
                    script: key.resref.to_string(),
                    sites,
                })
            })
            .collect();
        let n = decoded.len();
        per_script.extend(decoded.into_iter().flatten());
        n
    };
    let only: Option<ResRef> = match &args.module {
        Some(m) => Some(
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ),
        None => None,
    };
    let module_names: Vec<ResRef> = if let Some(m) = only {
        vec![m]
    } else {
        let global = ncs_keys(&mut manager.providers())?;
        let fresh = collect_winners(&manager, global, &mut seen)?;
        scripts += take(&manager, fresh, "", &mut per_script);
        manager.module_names()?
    };
    for name in &module_names {
        manager
            .set_module_by_name(Some(name))
            .with_context(|| format!("cannot load module `{name}`"))?;
        let keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            ncs_keys(&mut layers)?
        };
        let fresh = collect_winners(&manager, keys, &mut seen)?;
        scripts += take(&manager, fresh, &name.to_string(), &mut per_script);
    }
    manager.set_module_by_name(None)?;

    if let Some(path) = &args.sites {
        let mut tsv = String::new();
        let arg = args.values.unwrap_or(1).saturating_sub(1);
        for script in &per_script {
            for (id, site, offset) in &script.sites {
                tsv.push_str(&site_line(
                    script,
                    &ids[id],
                    *offset,
                    site.get(arg).copied().flatten(),
                ));
            }
        }
        std::fs::write(path, tsv).with_context(|| format!("cannot write {}", path.display()))?;
    }

    for (k, n) in FOLLOW_HIST.lock().expect("histogram lock").iter() {
        println!("follow {n:>4}  {k}");
    }
    let mut counts: BTreeMap<u16, RoutineCounts> = BTreeMap::new();
    for (script_index, script) in per_script.iter().enumerate() {
        for (id, site, _) in &script.sites {
            let c = counts.entry(*id).or_default();
            c.sites += 1;
            c.scripts.insert(script_index);
            let speed = site.get(1).copied().flatten();
            let duration = site.get(2).copied().flatten();
            let anim = site.first().copied().flatten();
            if let Some(n) = args.values {
                match site.get(n.saturating_sub(1)).copied().flatten() {
                    Some(Const::Int(v)) => *c.values.entry(v).or_insert(0) += 1,
                    Some(Const::Float(f)) => {
                        // Thousandths, so the counts sort by value; casts saturate.
                        #[allow(clippy::cast_possible_truncation)]
                        let key = (f64::from(f) * 1000.0).round() as i64;
                        *c.float_values.entry(key).or_insert(0) += 1;
                    }
                    None => c.values_not_constant += 1,
                }
            }
            *c.speed.entry(float_class(speed)).or_insert(0) += 1;
            *c.duration.entry(float_class(duration)).or_insert(0) += 1;
            if let Some(Const::Float(f)) = speed
                && f <= 0.0
            {
                *c.odd_speeds.entry(format!("{f}")).or_insert(0) += 1;
                if matches!(duration, Some(Const::Float(d)) if d > 0.0) {
                    c.odd_speed_with_duration += 1;
                }
            }
            match anim {
                Some(Const::Int(a)) => {
                    if (0..=32).contains(&a) && matches!(duration, Some(Const::Float(d)) if d < 0.0)
                    {
                        c.direct_sites += 1;
                    }
                }
                _ => c.animation_not_constant += 1,
            }
        }
    }

    let mut rows: Option<RowResolution> = None;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "profile: {}; winning scripts decoded: {}; with a call site: {}",
        profile.id,
        scripts,
        per_script.iter().filter(|s| !s.sites.is_empty()).count()
    );
    for (id, name) in &ids {
        let c = counts.remove(id).unwrap_or_default();
        let fmt = |m: &BTreeMap<&'static str, usize>| {
            m.iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            out,
            "{name}: call sites {}, in {} scripts\n  speed (argument 2): {}\n  duration (argument 3): {}\n  zero or negative constant speeds, by value: {}\n  of those with a positive constant duration: {}\n  animation not a constant: {}\n  sites a creature takes directly (constant 0..=32, negative constant duration): {}",
            c.sites,
            c.scripts.len(),
            fmt(&c.speed),
            fmt(&c.duration),
            if c.odd_speeds.is_empty() {
                "none".to_owned()
            } else {
                c.odd_speeds
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            },
            c.odd_speed_with_duration,
            c.animation_not_constant,
            c.direct_sites
        );
        if args.values.is_some() && name == "CutsceneAttack" {
            // The argument is an `animations.2da` row.
            let rows = rows.get_or_insert_with(|| RowResolution::load(&manager));
            let (mut sites, mut named_sites, mut in_models, mut in_most) = (0, 0, 0, 0);
            let mut list = Vec::new();
            for (v, n) in &c.values {
                let (named, have) = rows.resolve(*v);
                sites += n;
                if named {
                    named_sites += n;
                }
                if have > 0 {
                    in_models += n;
                }
                // "most": at least half of the creature models have the clip.
                if have * 2 >= rows.models.len() && have > 0 {
                    in_most += n;
                }
                list.push(format!(
                    "{v}: {n} sites, {}, {have} of {} models",
                    if named { "named" } else { "no name" },
                    rows.models.len()
                ));
            }
            let _ = writeln!(
                out,
                "  rows (argument {}): {}; not a constant: {}",
                args.values.unwrap_or(0),
                list.join("; "),
                c.values_not_constant
            );
            let _ = writeln!(
                out,
                "  constant sites {sites}: row named {named_sites}; clip in at least one creature model {in_models}; in at least half of them {in_most}"
            );
        } else if args.values.is_some() {
            use cotoroid_core::script::animation::spec_for;
            use cotoroid_protocol::EntityKind;
            let known = |v: i32| {
                // KotOR II: a number above 10000 is a row of `animations.2da`.
                v > 10_000
                    || spec_for(EntityKind::Creature, v).is_some()
                    || spec_for(EntityKind::Door, v).is_some()
            };
            let list = c
                .values
                .iter()
                .map(|(v, n)| format!("{v}{}: {n}", if known(*v) { "" } else { " (unknown)" }))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(
                out,
                "  values: {list}; not a constant: {}",
                c.values_not_constant
            );
            if !c.float_values.is_empty() {
                let floats = c
                    .float_values
                    .iter()
                    .map(|(k, n)| format!("{}: {n}", *k as f64 / 1000.0))
                    .collect::<Vec<_>>()
                    .join(", ");
                let _ = writeln!(out, "  float values: {floats}");
            }
        }
    }
    if args.values.is_some() {
        let _ = writeln!(
            out,
            "(values: counts per constant; \"unknown\" = in neither core table; CutsceneAttack rows are animations.2da rows)"
        );
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_line_names_its_script_and_value() {
        let script = ScriptSites {
            provider: "module:m.mod".to_owned(),
            module: "m".to_owned(),
            script: "s".to_owned(),
            sites: Vec::new(),
        };
        assert_eq!(
            site_line(&script, "EffectVisualEffect", 12, Some(Const::Int(1019))),
            "module:m.mod	m	s	EffectVisualEffect	12	1019
"
        );
        assert_eq!(
            site_line(&script, "EffectBeam", 7, None),
            "module:m.mod	m	s	EffectBeam	7	-
"
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `content vitality`: how the creature templates of the profile set their
//! starting hit points.
//!
//! Over the winning UTCs of the global stack and of each module's capsules,
//! counted per `FactionID`: templates that start at their maximum
//! (`CurrentHitPoints >= MaxHitPoints`), templates whose current value is
//! their base (`CurrentHitPoints == HitPoints < MaxHitPoints`, the base
//! without the Constitution and feat bonus) and templates below their base (a
//! wound the content wrote on purpose, or a mistake). The last group is listed
//! by resref with its numbers. Resrefs and numbers only, never game text.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_formats::gff::Gff;
use cotoroid_resources::{
    ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType, SharedProvider, StackOptions,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content vitality`.
#[derive(Debug, Args)]
pub struct VitalityArgs {
    /// Only this module's capsules (and the global stack).
    #[arg(long, value_name = "MODULE")]
    module: Option<String>,
}

fn utc_keys(
    providers: &mut dyn Iterator<Item = &SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype == ResourceType::Utc),
        );
    }
    Ok(keys)
}

/// The counts of one faction.
#[derive(Debug, Default)]
struct Counts {
    full: u32,
    full_above_base: u32,
    at_base: u32,
    below_base: u32,
    missing: u32,
}

/// Runs `content vitality`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &VitalityArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut scopes: Vec<(Option<ResRef>, BTreeSet<ResourceKey>)> =
        vec![(None, utc_keys(&mut manager.providers())?)];
    let names: Vec<ResRef> = match &a.module {
        Some(m) => vec![
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ],
        None => manager.module_names()?,
    };
    for name in &names {
        manager.set_module_by_name(Some(name))?;
        let keys = {
            let mut layers = manager.layer(ProviderKind::ModuleCapsule).iter();
            utc_keys(&mut layers)?
        };
        if !keys.is_empty() {
            scopes.push((Some(*name), keys));
        }
    }
    let mut seen = BTreeSet::new();
    let mut counts: BTreeMap<i128, Counts> = BTreeMap::new();
    let mut below = Vec::new();
    let mut unreadable = 0u32;
    for (scope, keys) in &scopes {
        manager.set_module_by_name(scope.as_ref())?;
        for key in keys {
            let Some(found) = manager.resolve(key)? else {
                continue;
            };
            if !seen.insert((found.provider.to_string(), key.resref.to_string())) {
                continue;
            }
            let Ok(gff) = Gff::parse(&found.bytes) else {
                unreadable += 1;
                continue;
            };
            let root = &gff.root;
            let faction = root.get_integer("FactionID").unwrap_or(0);
            let c = counts.entry(faction).or_default();
            let (Some(max), Some(base), Some(cur)) = (
                root.get_integer("MaxHitPoints"),
                root.get_integer("HitPoints"),
                root.get_integer("CurrentHitPoints"),
            ) else {
                c.missing += 1;
                continue;
            };
            if cur >= max {
                c.full += 1;
                if cur > base {
                    c.full_above_base += 1;
                }
            } else if cur == base {
                c.at_base += 1;
            } else {
                c.below_base += 1;
                below.push(format!(
                    "{} faction {faction} current {cur} base {base} max {max} scope {}",
                    key.resref,
                    scope.map_or_else(|| "global".to_owned(), |s| s.to_string())
                ));
            }
        }
    }
    manager.set_module_by_name(None)?;
    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(out, "templates: {} (unreadable {unreadable})", seen.len());
    for (faction, c) in &counts {
        let _ = writeln!(
            out,
            "faction {faction}: full {} (current above base {}), at base below max {}, below base {}, missing fields {}",
            c.full, c.full_above_base, c.at_base, c.below_base, c.missing
        );
    }
    let _ = writeln!(out, "-- below base ({})", below.len());
    for line in &below {
        let _ = writeln!(out, "{line}");
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `content encounters`: what the encounters of the profile would do at a
//! given party level (ADR-0053).
//!
//! Read-only. It runs the core's own choice ([`plan_spawn_list`]) over every
//! placed encounter of the winning resources, with a fixed die, and prints
//! counts and numbers, never names or game text beyond a module count.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_core::encounter::{EncounterDef, challenge_micro, difficulty_base, plan_spawn_list};
use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::git::{Git, GitKind};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::Position;
use cotoroid_resources::{
    ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType, StackOptions,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content encounters`.
#[derive(Debug, Args)]
pub struct EncountersArgs {
    /// Also load each module that holds an encounter and report what the
    /// core built for it (slow).
    #[arg(long)]
    load: bool,
    /// Party average levels to count at.
    #[arg(long = "level", value_name = "N", default_values_t = [5, 10, 15])]
    levels: Vec<i64>,
}

fn table(manager: &ResourceManager, name: &str) -> anyhow::Result<Option<TwoDa>> {
    let key = ResourceKey::new(name.parse()?, ResourceType::TwoDa);
    Ok(manager
        .resolve(&key)?
        .and_then(|r| TwoDa::parse(&r.bytes).ok()))
}

/// One placed encounter, as the count needs it.
struct Placed {
    module: String,
    active: bool,
    def: EncounterDef,
    missing: usize,
}

/// A die that always rolls low: the census shows the count, and every
/// creature it could be has the same effect on it.
fn low(_: u32) -> u32 {
    0
}

/// Runs `content encounters`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &EncountersArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let values: Vec<i64> = table(&manager, "encdifficulty")?
        .map(|t| {
            (0..t.row_count())
                .map(|r| {
                    t.cell_by_name(r, "value")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0)
                })
                .collect()
        })
        .unwrap_or_default();
    let mut placed = Vec::new();
    let names: Vec<ResRef> = manager.module_names()?;
    for name in &names {
        manager.set_module_by_name(Some(name))?;
        let mut keys = Vec::new();
        for p in manager.layer(ProviderKind::ModuleCapsule) {
            keys.extend(
                p.keys()?
                    .into_iter()
                    .filter(|k| k.restype == ResourceType::Git),
            );
        }
        for key in keys {
            let Some(found) = manager.resolve(&key)? else {
                continue;
            };
            let Ok(git) = Gff::parse(&found.bytes).map(|g| Git::from_gff(&g)) else {
                continue;
            };
            let Ok(git) = git else { continue };
            for object in git.of_kind(GitKind::Encounter) {
                let Some(template) = &object.template else {
                    continue;
                };
                let k = ResourceKey::new(template.parse()?, ResourceType::Ute);
                let Some(ute) = manager.resolve(&k)? else {
                    continue;
                };
                let Ok(bp) = Blueprint::from_gff(&Gff::parse(&ute.bytes)?, BlueprintKind::Ute)
                else {
                    continue;
                };
                let def = EncounterDef::from_ute(&bp.fields, Vec::new(), Position::new(0, 0, 0));
                let active = bp.fields.get_integer("Active").is_none_or(|v| v != 0);
                let mut missing = 0;
                for row in &def.rows {
                    let utc = ResourceKey::new(row.resref.parse()?, ResourceType::Utc);
                    if manager.resolve(&utc)?.is_none() {
                        missing += 1;
                    }
                }
                placed.push(Placed {
                    module: name.to_string(),
                    active,
                    def,
                    missing,
                });
            }
        }
    }
    manager.set_module_by_name(None)?;

    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(out, "placed: {}", placed.len());
    let _ = writeln!(
        out,
        "active: {}",
        placed.iter().filter(|p| p.active).count()
    );
    let _ = writeln!(
        out,
        "rows missing a template: {}",
        placed.iter().map(|p| p.missing).sum::<usize>()
    );
    let _ = writeln!(
        out,
        "difficulty rows in encdifficulty.2da: {}",
        values.len()
    );
    for level in &a.levels {
        let mut encounters = 0_u64;
        let mut creatures = 0_u64;
        let mut modules = BTreeMap::<&str, u64>::new();
        let mut sizes = BTreeMap::<usize, u64>::new();
        for p in placed.iter().filter(|p| p.active) {
            let value = usize::try_from(p.def.difficulty_index)
                .ok()
                .and_then(|r| values.get(r))
                .copied()
                .unwrap_or(0);
            // the challenge of a party of one creature
            // of the player's level, then DifficultyIndex and SpawnPool.
            let area = challenge_micro(level.saturating_mul(1000));
            let pool = difficulty_base(area).map_or(0, |base| {
                challenge_micro((base + value - 1).saturating_mul(1000))
            });
            let slots = usize::try_from(p.def.max_creatures.max(0)).unwrap_or(0);
            let rec = usize::try_from(p.def.rec_creatures.max(0))
                .unwrap_or(0)
                .min(slots);
            let usable = vec![true; p.def.rows.len()];
            let group = plan_spawn_list(
                &p.def.rows,
                &usable,
                &BTreeSet::new(),
                slots,
                rec,
                pool,
                &mut low,
            )
            .picks;
            if !group.is_empty() {
                encounters += 1;
                creatures += group.len() as u64;
                *modules.entry(&p.module).or_insert(0) += 1;
            }
            *sizes.entry(group.len()).or_insert(0) += 1;
        }
        let _ = writeln!(
            out,
            "party level {level}: {encounters} encounters spawn, {creatures} creatures, in {} modules; group sizes (active encounters): {sizes:?}",
            modules.len(),
        );
    }
    let _ = writeln!(
        out,
        "note: first spawn only; a reset encounter can spawn again; party of one at that level"
    );
    if a.load {
        let mut modules: Vec<&str> = placed.iter().map(|p| p.module.as_str()).collect();
        modules.sort_unstable();
        modules.dedup();
        let (mut defs, mut prepared, mut unreadable, mut missing) = (0, 0, 0_u64, 0_u64);
        for module in &modules {
            let (loaded, _) = crate::module_cmd::load_named(config_args, module, 0)
                .with_context(|| format!("cannot load {module}"))?;
            let data = loaded.world.encounter_data();
            defs += data.defs.len();
            prepared += data.prepared();
            unreadable += data.unreadable;
            missing += data.rows_missing.values().sum::<u64>();
        }
        let _ = writeln!(
            out,
            "loaded {} modules: {defs} definitions built, {prepared} encounter-only templates prepared, {unreadable} unreadable, {missing} rows missing",
            modules.len(),
        );
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

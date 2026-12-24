// SPDX-License-Identifier: GPL-3.0-or-later

//! `content upgrades`: the upgrade data of the profile as counts and numbers
//! (ADR-0030 amendment 5).
//!
//! The report reads `upgrade.2da` (row, `upgradetype`) and every winning UTI
//! of the global stack and of each module's capsules. It prints the upgrade
//! items (templates named by `upgrade.2da`) by base item and upgrade type,
//! the item fields whose label mentions an upgrade, and the templates whose
//! properties are gated by `UpgradeType`, per base item and per upgrade
//! type. Numbers only: no name, text or resref is printed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::uti::Uti;
use cotoroid_resources::{
    ProviderKind, ResourceKey, ResourceManager, ResourceType, SharedProvider, StackOptions,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content upgrades`.
#[derive(Debug, Args)]
pub struct UpgradesArgs {
    /// Only the templates of this module's capsules (and the global stack).
    #[arg(long, value_name = "MODULE")]
    module: Option<String>,
}

#[derive(Debug, Default)]
struct Totals {
    templates: usize,
    rows_by_type: BTreeMap<i32, usize>,
    upgrade_items: BTreeMap<(i32, i32), usize>,
    upgrade_item_props: BTreeMap<usize, usize>,
    upgrade_item_prop_kinds: BTreeMap<(i32, i32), usize>,
    upgrade_fields: BTreeMap<String, (usize, BTreeMap<i64, usize>)>,
    by_base: BTreeMap<i32, (usize, usize, usize)>,
    gated: BTreeMap<(i32, i32), usize>,
    gated_by_property: BTreeMap<(i32, i32), usize>,
    gated_per_template: BTreeMap<usize, usize>,
    types_per_template: BTreeMap<usize, usize>,
}

fn keys_of(
    providers: &mut dyn Iterator<Item = &SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype == ResourceType::Uti),
        );
    }
    Ok(keys)
}

fn collect(
    manager: &ResourceManager,
    keys: BTreeSet<ResourceKey>,
    seen: &mut BTreeSet<(String, String)>,
    upgrade_rows: &BTreeMap<String, i32>,
    t: &mut Totals,
) -> anyhow::Result<()> {
    for key in keys {
        let Some(found) = manager.resolve(&key)? else {
            continue;
        };
        if !seen.insert((found.provider.to_string(), key.resref.to_string())) {
            continue;
        }
        let Some(uti) = Gff::parse(&found.bytes)
            .ok()
            .and_then(|g| Uti::from_gff(&g).ok())
        else {
            continue;
        };
        t.templates += 1;
        let int = |s: &cotoroid_formats::gff::Struct, l: &str| {
            s.get_integer(l).and_then(|v| i32::try_from(v).ok())
        };
        let resref = key.resref.to_string().to_ascii_lowercase();
        let upgrade_type = upgrade_rows.get(&resref).copied();
        let mut field_here = false;
        for f in &uti.fields.fields {
            if f.label.to_ascii_lowercase().contains("pgrade") {
                field_here = true;
                let e = t.upgrade_fields.entry(f.label.clone()).or_default();
                e.0 += 1;
                if let Some(v) = uti.fields.get_integer(&f.label) {
                    *e.1.entry(i64::try_from(v).unwrap_or(i64::MAX)).or_default() += 1;
                }
            }
        }
        let list = uti.fields.get_list("PropertiesList").unwrap_or(&[]);
        let mut gated_here = 0usize;
        let mut types: BTreeSet<i32> = BTreeSet::new();
        for p in list {
            let name = int(p, "PropertyName").unwrap_or(-1);
            let up = int(p, "UpgradeType").filter(|u| (0..255).contains(u));
            if upgrade_type.is_some() {
                *t.upgrade_item_prop_kinds
                    .entry((name, up.unwrap_or(-1)))
                    .or_default() += 1;
            } else if let Some(up) = up {
                gated_here += 1;
                types.insert(up);
                *t.gated.entry((uti.base_item, up)).or_default() += 1;
                *t.gated_by_property.entry((name, up)).or_default() += 1;
            }
        }
        if let Some(ty) = upgrade_type {
            *t.upgrade_items.entry((uti.base_item, ty)).or_default() += 1;
            *t.upgrade_item_props.entry(list.len()).or_default() += 1;
        } else {
            let e = t.by_base.entry(uti.base_item).or_default();
            e.0 += 1;
            e.1 += usize::from(gated_here > 0);
            e.2 += usize::from(field_here);
            if gated_here > 0 {
                *t.gated_per_template.entry(gated_here).or_default() += 1;
                *t.types_per_template.entry(types.len()).or_default() += 1;
            }
        }
    }
    Ok(())
}

/// Runs `content upgrades`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &UpgradesArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let up = manager
        .resolve(&ResourceKey::new("upgrade".parse()?, ResourceType::TwoDa))?
        .and_then(|r| TwoDa::parse(&r.bytes).ok());
    let mut t = Totals::default();
    let mut upgrade_rows = BTreeMap::new();
    if let Some(up) = &up {
        for row in 0..up.row_count() {
            let ty = up
                .cell_by_name(row, "upgradetype")
                .and_then(|v| v.trim().parse::<i32>().ok());
            let template = up.cell_by_name(row, "template").map(str::trim);
            if let (Some(ty), Some(template)) = (ty, template) {
                *t.rows_by_type.entry(ty).or_default() += 1;
                upgrade_rows.insert(template.to_ascii_lowercase(), ty);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let global = keys_of(&mut manager.providers())?;
    collect(&manager, global, &mut seen, &upgrade_rows, &mut t)?;
    let names = match &a.module {
        Some(m) => vec![
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ],
        None => manager.module_names()?,
    };
    for name in &names {
        manager.set_module_by_name(Some(name))?;
        let keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            keys_of(&mut layers)?
        };
        collect(&manager, keys, &mut seen, &upgrade_rows, &mut t)?;
    }
    manager.set_module_by_name(None)?;

    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(
        out,
        "upgrade.2da: {} rows, templates read: {}",
        up.as_ref().map_or(0, TwoDa::row_count),
        t.templates
    );
    let _ = writeln!(out, "upgrade.2da rows by upgradetype:");
    for (ty, n) in &t.rows_by_type {
        let _ = writeln!(out, "  {ty}: {n}");
    }
    let _ = writeln!(
        out,
        "upgrade-item templates (base item, upgradetype): count"
    );
    for ((b, ty), n) in &t.upgrade_items {
        let _ = writeln!(out, "  ({b}, {ty}): {n}");
    }
    let _ = writeln!(out, "upgrade items by property count: templates");
    for (k, n) in &t.upgrade_item_props {
        let _ = writeln!(out, "  {k}: {n}");
    }
    let _ = writeln!(
        out,
        "upgrade items' properties (property id, UpgradeType or -1): count"
    );
    for ((p, u), n) in &t.upgrade_item_prop_kinds {
        let _ = writeln!(out, "  ({p}, {u}): {n}");
    }
    let _ = writeln!(out, "item fields mentioning an upgrade: templates, values");
    for (l, (n, vals)) in &t.upgrade_fields {
        let _ = writeln!(out, "  {l}: {n} {vals:?}");
    }
    let _ = writeln!(
        out,
        "base item: templates / with a gated property / with an upgrade field (non-upgrade items)"
    );
    for (b, (n, g, f)) in &t.by_base {
        if *g > 0 || *f > 0 {
            let _ = writeln!(out, "  {b}: {n} / {g} / {f}");
        }
    }
    let _ = writeln!(out, "gated properties (base item, UpgradeType): count");
    for ((b, u), n) in &t.gated {
        let _ = writeln!(out, "  ({b}, {u}): {n}");
    }
    let _ = writeln!(out, "gated properties (property id, UpgradeType): count");
    for ((p, u), n) in &t.gated_by_property {
        let _ = writeln!(out, "  ({p}, {u}): {n}");
    }
    let _ = writeln!(out, "gated properties per template: templates");
    for (k, n) in &t.gated_per_template {
        let _ = writeln!(out, "  {k}: {n}");
    }
    let _ = writeln!(out, "distinct UpgradeTypes per gated template: templates");
    for (k, n) in &t.types_per_template {
        let _ = writeln!(out, "  {k}: {n}");
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

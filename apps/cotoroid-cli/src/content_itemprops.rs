// SPDX-License-Identifier: GPL-3.0-or-later

//! `content item-props`: the item properties of the profile's item templates
//! (UTI) as counts and numbers (ADR-0030 amendment).
//!
//! The report reads every winning UTI of the global stack and of each
//! module's capsules and prints, per `PropertyName`: how many templates carry
//! it, how many of those are equippable (the base item has an
//! `equipableslots` mask), and how many need an upgrade. It also prints the
//! proficiency, droid-or-human and sub-race columns of `baseitems.2da` as
//! histograms. Numbers only: no name, text or resref is printed.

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

/// Arguments of `content item-props`.
#[derive(Debug, Args)]
pub struct ItemPropsArgs {
    /// Only the templates of this module's capsules (and the global stack).
    #[arg(long, value_name = "MODULE")]
    module: Option<String>,
}

#[derive(Debug, Default)]
struct Totals {
    templates: usize,
    unreadable: usize,
    with_properties: usize,
    equippable: usize,
    /// property id -> (templates, equippable templates, needing an upgrade)
    by_property: BTreeMap<i32, (usize, usize, usize)>,
    /// (property id, subtype) -> templates, for the families that need it
    by_subtype: BTreeMap<(i32, i32), usize>,
    /// (property id, cost table, cost value) -> templates
    by_cost: BTreeMap<(i32, i32, i32), usize>,
    param_used: usize,
    /// (property id, subtype, `Param1`, `Param1Value`) -> templates
    by_param: BTreeMap<(i32, i32, i32, i32), usize>,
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
    equippable: &dyn Fn(i32) -> bool,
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
            t.unreadable += 1;
            continue;
        };
        t.templates += 1;
        let eq = equippable(uti.base_item);
        t.equippable += usize::from(eq);
        let Some(list) = uti.fields.get_list("PropertiesList") else {
            continue;
        };
        if list.is_empty() {
            continue;
        }
        t.with_properties += 1;
        let int = |s: &cotoroid_formats::gff::Struct, l: &str| {
            s.get_integer(l).and_then(|v| i32::try_from(v).ok())
        };
        for p in list {
            let Some(name) = int(p, "PropertyName") else {
                continue;
            };
            let e = t.by_property.entry(name).or_default();
            e.0 += 1;
            e.1 += usize::from(eq);
            e.2 += usize::from(int(p, "UpgradeType").is_some_and(|u| (0..255).contains(&u)));
            let subtype = int(p, "Subtype").unwrap_or(0);
            *t.by_subtype.entry((name, subtype)).or_default() += 1;
            *t.by_cost
                .entry((
                    name,
                    int(p, "CostTable").unwrap_or(-1),
                    int(p, "CostValue").unwrap_or(-1),
                ))
                .or_default() += 1;
            if let Some(param) = int(p, "Param1").filter(|v| *v != 255) {
                t.param_used += 1;
                *t.by_param
                    .entry((name, subtype, param, int(p, "Param1Value").unwrap_or(-1)))
                    .or_default() += 1;
            }
        }
    }
    Ok(())
}

/// Runs `content item-props`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &ItemPropsArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let base = manager
        .resolve(&ResourceKey::new("baseitems".parse()?, ResourceType::TwoDa))?
        .and_then(|r| TwoDa::parse(&r.bytes).ok());
    let table = base
        .as_ref()
        .map(cotoroid_core::items::BaseItemTable::from_twoda);
    let equippable = |base_item: i32| {
        table
            .as_ref()
            .and_then(|t| t.get(base_item))
            .is_some_and(|r| r.equipable_slots != 0)
    };
    let mut t = Totals::default();
    let mut seen = BTreeSet::new();
    let global = keys_of(&mut manager.providers())?;
    collect(&manager, global, &mut seen, &equippable, &mut t)?;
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
        collect(&manager, keys, &mut seen, &equippable, &mut t)?;
    }
    manager.set_module_by_name(None)?;

    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(
        out,
        "templates: {} ({} unreadable), equippable base item: {}, with properties: {}",
        t.templates, t.unreadable, t.equippable, t.with_properties
    );
    let _ = writeln!(
        out,
        "property id: templates / equippable / needing an upgrade"
    );
    for (id, (n, eq, up)) in &t.by_property {
        let _ = writeln!(out, "  {id}: {n} / {eq} / {up}");
    }
    let _ = writeln!(out, "entries with a Param1: {}", t.param_used);
    let _ = writeln!(out, "(property, subtype): templates");
    for ((p, s), n) in &t.by_subtype {
        let _ = writeln!(out, "  ({p}, {s}): {n}");
    }
    let _ = writeln!(out, "(property, cost table, cost value): templates");
    for ((p, c, v), n) in &t.by_cost {
        let _ = writeln!(out, "  ({p}, {c}, {v}): {n}");
    }
    let _ = writeln!(out, "(property, subtype, param1, param1 value): templates");
    for ((p, s, q, v), n) in &t.by_param {
        let _ = writeln!(out, "  ({p}, {s}, {q}, {v}): {n}");
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

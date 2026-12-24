// SPDX-License-Identifier: GPL-3.0-or-later

//! `content grenades`: the item templates (UTI) that carry the activation
//! property, grouped by the `spells.2da` row they cast. Counts, row numbers and names (labels, script names,
//! resrefs) only: no text and no string of the game.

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

/// Arguments of `content grenades`.
#[derive(Debug, Args)]
pub struct GrenadesArgs {
    /// Only the activation spells whose label or base item label contains
    /// this text (case-insensitive); all of them when omitted.
    #[arg(long, value_name = "TEXT")]
    filter: Option<String>,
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

/// (spell row, base item row) -> template resrefs
type Groups = BTreeMap<(i32, i32), BTreeSet<String>>;

fn collect(
    manager: &ResourceManager,
    keys: BTreeSet<ResourceKey>,
    activate: i32,
    seen: &mut BTreeSet<(String, String)>,
    groups: &mut Groups,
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
        let Some(list) = uti.fields.get_list("PropertiesList") else {
            continue;
        };
        for p in list {
            let int = |l: &str| p.get_integer(l).and_then(|v| i32::try_from(v).ok());
            if int("PropertyName") == Some(activate) && int("UpgradeType").is_none_or(|u| u == 255)
            {
                groups
                    .entry((int("Subtype").unwrap_or(-1), uti.base_item))
                    .or_default()
                    .insert(key.resref.to_string());
            }
        }
    }
    Ok(())
}

fn twoda(manager: &ResourceManager, name: &str) -> anyhow::Result<Option<TwoDa>> {
    Ok(manager
        .resolve(&ResourceKey::new(name.parse()?, ResourceType::TwoDa))?
        .and_then(|r| TwoDa::parse(&r.bytes).ok()))
}

/// Runs `content grenades`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &GrenadesArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let spells = twoda(&manager, "spells")?;
    let base = twoda(&manager, "baseitems")?;
    let mut groups = Groups::new();
    let mut seen = BTreeSet::new();
    let global = keys_of(&mut manager.providers())?;
    collect(&manager, global, 10, &mut seen, &mut groups)?;
    for name in &manager.module_names()? {
        manager.set_module_by_name(Some(name))?;
        let keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            keys_of(&mut layers)?
        };
        collect(&manager, keys, 10, &mut seen, &mut groups)?;
    }
    manager.set_module_by_name(None)?;

    let cell = |t: &Option<TwoDa>, row: i32, col: &str| -> String {
        usize::try_from(row)
            .ok()
            .and_then(|r| t.as_ref()?.cell_by_name(r, col).map(str::to_owned))
            .unwrap_or_default()
    };
    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(
        out,
        "spell row | spell label | impact script | range | hostile | conj+cast ms | base item row | base item label | templates"
    );
    let needle = a.filter.as_ref().map(|f| f.to_lowercase());
    for ((spell, item), refs) in &groups {
        let slabel = cell(&spells, *spell, "label");
        let ilabel = cell(&base, *item, "label");
        if let Some(n) = &needle
            && !slabel.to_lowercase().contains(n)
            && !ilabel.to_lowercase().contains(n)
        {
            continue;
        }
        let _ = writeln!(
            out,
            "{spell} | {slabel} | {} | {} | {} | {}+{} | {item} | {ilabel} | {}",
            cell(&spells, *spell, "impactscript"),
            cell(&spells, *spell, "range"),
            cell(&spells, *spell, "hostilesetting"),
            cell(&spells, *spell, "conjtime"),
            cell(&spells, *spell, "casttime"),
            refs.len()
        );
        let _ = writeln!(
            out,
            "    {}",
            refs.iter().cloned().collect::<Vec<_>>().join(" ")
        );
    }
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

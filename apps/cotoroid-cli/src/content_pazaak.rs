// SPDX-License-Identifier: GPL-3.0-or-later

//! `content pazaak`: the side-deck card items of the profile (base items
//! `Pazaak_Card` and `Pazaak_Sideboard` by label) as counts, tags, and
//! property triples (ADR-0043). Tags and numbers only; no text.
//! Save the output under `private/logs/`, never in the repository.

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

/// Arguments of `content pazaak`.
#[derive(Debug, Args)]
pub struct PazaakArgs {}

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

/// Runs `content pazaak`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(_a: &PazaakArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let base = manager
        .resolve(&ResourceKey::new("baseitems".parse()?, ResourceType::TwoDa))?
        .and_then(|r| TwoDa::parse(&r.bytes).ok())
        .context("baseitems.2da is missing")?;
    let mut card_rows = BTreeSet::new();
    for row in 0..base.row_count() {
        let label = base
            .cell_by_name(row, "label")
            .unwrap_or("")
            .to_ascii_lowercase();
        if label.starts_with("pazaak") {
            card_rows.insert(i32::try_from(row)?);
        }
    }
    let mut seen = BTreeSet::new();
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    let mut scopes = vec![keys_of(&mut manager.providers())?];
    let mut names = vec![None];
    for n in manager.module_names()? {
        names.push(Some(n));
    }
    let mut first = true;
    for name in names {
        let keys = if first {
            first = false;
            scopes.remove(0)
        } else {
            manager.set_module_by_name(name.as_ref())?;
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            keys_of(&mut layers)?
        };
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
            if !card_rows.contains(&uti.base_item) {
                continue;
            }
            let mut props = String::new();
            if let Some(list) = uti.fields.get_list("PropertiesList") {
                for p in list {
                    let int = |l: &str| p.get_integer(l).unwrap_or(-1);
                    let _ = write!(
                        props,
                        " [{} sub {} tbl {} val {} p1 {}]",
                        int("PropertyName"),
                        int("Subtype"),
                        int("CostTable"),
                        int("CostValue"),
                        int("Param1")
                    );
                }
            }
            let line = format!(
                "base {} tag {} variation {:?} cost {:?} stack {:?} props{}",
                uti.base_item,
                uti.tag.clone().unwrap_or_default().to_ascii_lowercase(),
                uti.model_variation,
                uti.cost,
                uti.stack_size,
                props
            );
            lines.insert(key.resref.to_string(), line);
        }
    }
    manager.set_module_by_name(None)?;
    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(out, "pazaak base item rows: {card_rows:?}");
    let _ = writeln!(out, "templates: {}", lines.len());
    for (r, l) in &lines {
        let _ = writeln!(out, "  {r}: {l}");
    }
    let decks = manager
        .resolve(&ResourceKey::new(
            "pazaakdecks".parse()?,
            ResourceType::TwoDa,
        ))?
        .and_then(|r| TwoDa::parse(&r.bytes).ok());
    let _ = write!(out, "{}", decks.as_ref().map_or_else(no_decks, deck_lines));
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

fn no_decks() -> String {
    "decks: pazaakdecks.2da is missing\n".into()
}

/// The opponents' deck table as counts: rows, and how often each cell
/// notation occurs.
fn deck_lines(decks: &TwoDa) -> String {
    let mut cells: BTreeMap<String, usize> = BTreeMap::new();
    for row in 0..decks.row_count() {
        for i in 0..10 {
            let cell = decks
                .cell_by_name(row, &format!("card{i}"))
                .unwrap_or("(empty)");
            *cells.entry(cell.trim().to_owned()).or_insert(0) += 1;
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "decks: {} rows", decks.row_count());
    for (cell, n) in &cells {
        let _ = writeln!(out, "  cell `{cell}`: {n}");
    }
    out
}

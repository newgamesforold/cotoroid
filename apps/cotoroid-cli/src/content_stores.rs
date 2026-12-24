// SPDX-License-Identifier: GPL-3.0-or-later

//! `content stores`: the store templates (UTM) of the active profile, as
//! counts and numbers (ADR-0037).
//!
//! The report reads every winning UTM of the global stack and of each
//! module's capsules, and the UTI of every template they stock. It prints
//! how many stores there are, the histograms of `BuySellFlag`, `MarkUp` and
//! `MarkDown`, the stock entries (infinite or not), and how the stocked
//! items' stored `Cost` relates to the base cost of the base item table. No
//! name, text or resref is printed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use cotoroid_formats::gff::Gff;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::uti::Uti;
use cotoroid_formats::utm::Utm;
use cotoroid_resources::{
    ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType, SharedProvider, StackOptions,
};

use crate::context::{ConfigArgs, load_from_cwd};

/// Arguments of `content stores`.
#[derive(Debug, Args)]
pub struct StoresArgs {
    /// Only the stores of this module's capsules (and the global stack).
    #[arg(long, value_name = "MODULE")]
    module: Option<String>,
}

#[derive(Debug, Default)]
struct Totals {
    stores: usize,
    unreadable: usize,
    flags: BTreeMap<i64, usize>,
    mark_up: BTreeMap<i64, usize>,
    mark_down: BTreeMap<i64, usize>,
    entries: usize,
    infinite: usize,
    inline_entries: usize,
    templates: BTreeSet<String>,
    with_on_open: usize,
    with_tag: usize,
    notes: usize,
}

fn keys_of(
    providers: &mut dyn Iterator<Item = &SharedProvider>,
) -> anyhow::Result<BTreeSet<ResourceKey>> {
    let mut keys = BTreeSet::new();
    for p in providers {
        keys.extend(
            p.keys()?
                .into_iter()
                .filter(|k| k.restype == ResourceType::Utm),
        );
    }
    Ok(keys)
}

fn collect(
    manager: &ResourceManager,
    keys: BTreeSet<ResourceKey>,
    seen: &mut BTreeSet<(String, String)>,
    t: &mut Totals,
) -> anyhow::Result<()> {
    for key in keys {
        let Some(found) = manager.resolve(&key)? else {
            continue;
        };
        if !seen.insert((found.provider.to_string(), key.resref.to_string())) {
            continue;
        }
        let Ok(gff) = Gff::parse(&found.bytes) else {
            t.unreadable += 1;
            continue;
        };
        let utm = Utm::from_gff(&gff);
        t.stores += 1;
        t.notes += utm.notes.len();
        *t.flags
            .entry(i64::from(utm.buy_sell_flag.unwrap_or(0)))
            .or_default() += 1;
        *t.mark_up
            .entry(i64::from(utm.mark_up.unwrap_or(0)))
            .or_default() += 1;
        *t.mark_down
            .entry(i64::from(utm.mark_down.unwrap_or(0)))
            .or_default() += 1;
        t.with_on_open += usize::from(utm.on_open_store.is_some());
        t.with_tag += usize::from(utm.tag.as_deref().is_some_and(|s| !s.is_empty()));
        for e in &utm.items {
            t.entries += 1;
            t.infinite += usize::from(e.infinite);
            match &e.resref {
                Some(r) => {
                    t.templates.insert(r.clone());
                }
                None => t.inline_entries += 1,
            }
        }
    }
    Ok(())
}

fn histogram(m: &BTreeMap<i64, usize>) -> String {
    m.iter()
        .map(|(k, n)| format!("{k}x{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Counts of the stocked templates against the base item table.
#[derive(Debug, Default)]
struct StockCosts {
    readable: usize,
    missing: usize,
    cost_pos: usize,
    cost_zero: usize,
    add_pos: usize,
    stacked: usize,
    base_known: usize,
    eq_base: usize,
    ne_base: usize,
    eq_with_add: usize,
    cost_above_base: usize,
    cost_below_base: usize,
}

fn stock_costs(manager: &ResourceManager, t: &Totals) -> anyhow::Result<StockCosts> {
    let base_key = ResourceKey::new("baseitems".parse()?, ResourceType::TwoDa);
    let base = manager
        .resolve(&base_key)?
        .and_then(|r| TwoDa::parse(&r.bytes).ok());
    let col = |name: &str| base.as_ref().and_then(|b| b.column_index(name));
    let (basecost_col, mult_col) = (col("basecost"), col("itemmultiplier"));
    let mut c = StockCosts::default();
    for name in &t.templates {
        let Ok(rr) = name.parse::<ResRef>() else {
            c.missing += 1;
            continue;
        };
        let Some(found) = manager.resolve(&ResourceKey::new(rr, ResourceType::Uti))? else {
            c.missing += 1;
            continue;
        };
        let Some(uti) = Gff::parse(&found.bytes)
            .ok()
            .and_then(|g| Uti::from_gff(&g).ok())
        else {
            c.missing += 1;
            continue;
        };
        c.readable += 1;
        let cost = uti.cost.unwrap_or(0);
        c.cost_pos += usize::from(cost > 0);
        c.cost_zero += usize::from(cost == 0);
        c.add_pos += usize::from(uti.add_cost.unwrap_or(0) > 0);
        c.stacked += usize::from(uti.stack_size.unwrap_or(1) > 1);
        if let (Some(b), Some(bc), Some(mc), Ok(row)) = (
            base.as_ref(),
            basecost_col,
            mult_col,
            usize::try_from(uti.base_item),
        ) {
            let number = |col: usize| b.cell(row, col).and_then(|v| v.trim().parse::<f64>().ok());
            if let (Some(bcost), Some(mult)) = (number(bc), number(mc)) {
                c.base_known += 1;
                let add = f64::from(uti.add_cost.unwrap_or(0));
                c.eq_with_add += usize::from((bcost * mult + add - f64::from(cost)).abs() < 0.5);
                c.cost_above_base += usize::from(f64::from(cost) > bcost * mult + 0.5);
                c.cost_below_base += usize::from(f64::from(cost) < bcost * mult - 0.5);
                if (bcost * mult - f64::from(cost)).abs() < 0.5 {
                    c.eq_base += 1;
                } else {
                    c.ne_base += 1;
                }
            }
        }
    }
    Ok(c)
}

/// Runs `content stores`.
///
/// # Errors
///
/// Configuration and resource errors.
pub fn run(a: &StoresArgs, config_args: &ConfigArgs) -> anyhow::Result<ExitCode> {
    let loaded = load_from_cwd(config_args)?;
    let profile = loaded.config.active_profile();
    let (mut manager, _) = ResourceManager::open_profile(&profile, StackOptions::default())
        .with_context(|| format!("cannot open the {} profile", profile.id))?;
    let mut t = Totals::default();
    let mut seen = BTreeSet::new();
    let global = keys_of(&mut manager.providers())?;
    let global_n = global.len();
    collect(&manager, global, &mut seen, &mut t)?;
    let names: Vec<ResRef> = match &a.module {
        Some(m) => vec![
            m.parse()
                .with_context(|| format!("bad module name `{m}`"))?,
        ],
        None => manager.module_names()?,
    };
    let mut modules_with = 0usize;
    for name in &names {
        manager.set_module_by_name(Some(name))?;
        let keys = {
            let mut layers = [ProviderKind::ModuleCapsule, ProviderKind::ModuleLips]
                .into_iter()
                .flat_map(|k| manager.layer(k).iter());
            keys_of(&mut layers)?
        };
        if !keys.is_empty() {
            modules_with += 1;
        }
        collect(&manager, keys, &mut seen, &mut t)?;
    }
    manager.set_module_by_name(None)?;
    let c = stock_costs(&manager, &t)?;

    let mut out = String::new();
    let _ = writeln!(out, "profile: {}", profile.id);
    let _ = writeln!(
        out,
        "stores: {} winning templates ({} global keys, {} modules with stores, {} unreadable, {} view notes)",
        t.stores, global_n, modules_with, t.unreadable, t.notes
    );
    let _ = writeln!(out, "BuySellFlag: {}", histogram(&t.flags));
    let _ = writeln!(out, "MarkUp: {}", histogram(&t.mark_up));
    let _ = writeln!(out, "MarkDown: {}", histogram(&t.mark_down));
    let _ = writeln!(
        out,
        "stock entries: {} ({} infinite, {} inline); {} distinct templates; with a tag {}, with an OnOpenStore script {}",
        t.entries,
        t.infinite,
        t.inline_entries,
        t.templates.len(),
        t.with_tag,
        t.with_on_open
    );
    let _ = writeln!(
        out,
        "stocked templates: {} readable, {} missing or unreadable; Cost > 0: {}, Cost == 0: {}, AddCost > 0: {}, StackSize > 1: {}",
        c.readable, c.missing, c.cost_pos, c.cost_zero, c.add_pos, c.stacked
    );
    let _ = writeln!(
        out,
        "against baseitems basecost x itemmultiplier: {} comparable, {} equal to Cost, {} different; Cost equals it plus AddCost: {}, Cost above it: {}, below it: {}",
        c.base_known, c.eq_base, c.ne_base, c.eq_with_add, c.cost_above_base, c.cost_below_base
    );
    print!("{out}");
    Ok(ExitCode::SUCCESS)
}

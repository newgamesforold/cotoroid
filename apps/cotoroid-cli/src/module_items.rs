// SPDX-License-Identifier: GPL-3.0-or-later

//! The item reports of `module load` and `module run` (ADR-0025,
//! `specs/items.md`): what the load found, what every creature and
//! container holds, and what the item routines did during a run.
//!
//! Output is entity ids, kinds, base item ids, slot names, counts and
//! routine and template resref names; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::items::{ItemId, slots};
use cotoroid_core::{LoadedModule, World};
use cotoroid_protocol::{EntityId, EntityKind};

fn kind_name(k: EntityKind) -> &'static str {
    match k {
        EntityKind::Creature => "creature",
        EntityKind::Placeable => "placeable",
        EntityKind::Player => "player",
        _ => "other",
    }
}

fn base_ids(world: &World, ids: &[ItemId]) -> String {
    // Base item ids with their counts: `base x stacks(units)`.
    let mut by_base: BTreeMap<i32, (u64, u64)> = BTreeMap::new();
    for id in ids {
        if let Some(i) = world.item(*id) {
            let e = by_base.entry(i.base_item).or_default();
            e.0 += 1;
            e.1 += u64::from(i.stack_size);
        }
    }
    by_base
        .iter()
        .map(|(b, (stacks, units))| format!("{b}:{stacks}({units})"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn holders(world: &World) -> Vec<(EntityId, EntityKind)> {
    let Some(view) = world.module_view() else {
        return Vec::new();
    };
    let mut out: Vec<(EntityId, EntityKind)> = view
        .entities
        .iter()
        .filter(|e| world.items().owners().contains(&e.id))
        .map(|e| (e.id, e.kind))
        .collect();
    out.sort_unstable();
    out
}

/// The load part: the report, then one line per entity that holds items.
#[must_use]
pub fn render_items(loaded: &LoadedModule) -> String {
    let r = &loaded.report.items;
    let world = &loaded.world;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "items: baseitems.2da {}; item lists on {} objects ({} inventory entries, {} equipment entries; {} inline, {} unusable); {} items loaded, {} equipped",
        if r.base_items_unavailable {
            "unavailable".to_owned()
        } else {
            format!("{} rows", r.base_item_rows)
        },
        r.objects_with_lists,
        r.inventory_entries,
        r.equipment_entries,
        r.inline_entries,
        r.entries_unusable,
        r.items_loaded,
        r.equipped_at_load,
    );
    let _ = writeln!(
        out,
        "item templates: {} named, missing {}, unreadable {}; base items without a row {}; equip slots inferred {}, unplaceable {}, outside the base item's mask {}, on a non-creature {}",
        r.templates_named,
        r.templates_missing.len(),
        r.templates_unreadable.len(),
        r.unknown_base_item,
        r.equip_slot_inferred,
        r.equip_slot_unplaceable,
        r.equip_slot_outside_mask,
        r.equipment_on_non_creature,
    );
    if !r.templates_missing.is_empty() {
        let _ = writeln!(
            out,
            "item templates missing: {}",
            r.templates_missing.join(" ")
        );
    }
    if !r.templates_unreadable.is_empty() {
        let _ = writeln!(
            out,
            "item templates unreadable: {}",
            r.templates_unreadable.join(" ")
        );
    }
    let missing: Vec<String> = r
        .missing_fields
        .iter()
        .map(|(k, n)| format!("{k}={n}"))
        .collect();
    let _ = writeln!(
        out,
        "missing item fields (templates lacking an optional label): {}",
        if missing.is_empty() {
            "none".to_owned()
        } else {
            missing.join(" ")
        }
    );
    let _ = writeln!(
        out,
        "script item creation: {} CreateItemOnObject call sites ({} with a constant template, {} computed), {} templates named, {} newly read; {} other constants probed, {} are templates, {} more are one and a number; slot constants checked {} (mismatched {}; absent: {})",
        r.create_sites,
        r.create_sites_constant,
        r.create_sites_computed,
        r.create_named,
        r.create_loaded,
        r.create_probed,
        r.create_probe_hits,
        r.create_numbered,
        r.slot_constants_checked,
        r.slot_constants_mismatched,
        if r.slot_constants_absent.is_empty() {
            "none".to_owned()
        } else {
            r.slot_constants_absent.join(" ")
        },
    );
    let s = &loaded.report.scripts.spawn;
    let _ = writeln!(
        out,
        "script object creation: {} CreateObject call sites ({} constant, {} computed), {} templates; {} constants probed, hits {} (prefix and digit {}, affix {}, ending {}); missing {}",
        s.sites,
        s.sites_constant,
        s.sites_computed,
        s.templates,
        s.probed,
        s.probe_hits,
        s.prefix_hits,
        s.affix_hits,
        s.suffix_hits,
        s.missing.len(),
    );
    let store = world.items();
    let held = holders(world);
    let count = |kind: EntityKind| held.iter().filter(|(_, k)| *k == kind).count();
    let _ = writeln!(
        out,
        "item holders: {} creatures, {} containers (placeables), {} player; {} items in all ({} equipped)",
        count(EntityKind::Creature),
        count(EntityKind::Placeable),
        count(EntityKind::Player),
        store.len(),
        store
            .iter()
            .filter(|(_, i)| matches!(
                i.location,
                cotoroid_core::items::ItemLocation::Equipped { .. }
            ))
            .count(),
    );
    for (id, kind) in held {
        let pack = world.inventory_of(id);
        let equipment = world.items().equipment(id);
        let worn: Vec<String> = equipment
            .iter()
            .map(|(slot, item)| {
                format!(
                    "{}={}",
                    slots::slot_name(*slot),
                    world.item(*item).map_or(-1, |i| i.base_item)
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "item holder #{} {}: inventory {} items [{}]; equipped {} [{}]",
            id.index,
            kind_name(kind),
            pack.len(),
            base_ids(world, pack),
            equipment.len(),
            worn.join(" "),
        );
    }
    out
}

/// The run part: the item counters and the item routines that were called.
#[must_use]
pub fn render_run(world: &World) -> String {
    let st = world.item_stats();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "items at the end: {} (created {}, merged units {}, destroyed {} (with their owner {}), equips {}, unequips {}, transfers {})",
        world.items().len(),
        st.created,
        st.merged_units,
        st.destroyed,
        st.destroyed_with_owner,
        st.equips,
        st.unequips,
        st.transfers,
    );
    let held = holders(world);
    let on = |kind: EntityKind| {
        let ids: Vec<EntityId> = held
            .iter()
            .filter(|(_, k)| *k == kind)
            .map(|(id, _)| *id)
            .collect();
        let items: usize = ids
            .iter()
            .map(|id| world.inventory_of(*id).len() + world.items().equipment(*id).len())
            .sum();
        format!("{} holders, {items} items", ids.len())
    };
    let _ = writeln!(
        out,
        "item holders at the end: creatures {}; containers {}; player {}",
        on(EntityKind::Creature),
        on(EntityKind::Placeable),
        on(EntityKind::Player),
    );
    let pairs = |m: &BTreeMap<String, u64>| {
        if m.is_empty() {
            "none".to_owned()
        } else {
            m.iter()
                .map(|(k, n)| format!("{k}={n}"))
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    let _ = writeln!(
        out,
        "item refusals: {}; template unavailable: {}; unmodelled: {}",
        pairs(&st.refused),
        pairs(&st.template_unavailable),
        pairs(&st.unmodelled),
    );
    let _ = writeln!(
        out,
        "item clamps and notes: stack requests clamped {}, stack sizes clamped {}, delayed destroys done at once {}, bad slot reads {}, non-item objects passed {}, base items without a row {}",
        st.stack_clamped,
        st.stack_size_clamped,
        st.destroy_delay_ignored,
        st.bad_slot_reads,
        st.not_an_item,
        st.unknown_base_item,
    );
    let _ = writeln!(
        out,
        "containers opened by interaction: {} ({} items listed)",
        st.containers_opened, st.container_items_listed
    );
    for open in &st.container_log {
        let _ = writeln!(
            out,
            "container opened tick {}: #{} by #{}: {} items [{}]",
            open.tick,
            open.container.index,
            open.actor.index,
            open.items.len(),
            {
                let mut by_base: BTreeMap<i32, (u64, u64)> = BTreeMap::new();
                for (_, base, stack) in &open.items {
                    let e = by_base.entry(*base).or_default();
                    e.0 += 1;
                    e.1 += u64::from(*stack);
                }
                by_base
                    .iter()
                    .map(|(b, (s, u))| format!("{b}:{s}({u})"))
                    .collect::<Vec<_>>()
                    .join(" ")
            },
        );
    }
    if let Some(stats) = world.script_stats() {
        let names = cotoroid_core::script::item_routine_names();
        let hit: Vec<String> = names
            .iter()
            .filter_map(|n| {
                stats
                    .implemented_by_routine
                    .get(*n)
                    .map(|c| format!("{n}={c}"))
            })
            .collect();
        let _ = writeln!(
            out,
            "item routines called: {} of {} ({})",
            hit.len(),
            names.len(),
            if hit.is_empty() {
                "none".to_owned()
            } else {
                hit.join(" ")
            }
        );
        let fallback: Vec<String> = stats
            .fallback_by_routine
            .iter()
            .filter(|(n, _)| {
                ["Item", "Inventory", "Gold", "Store", "Equip", "Stack"]
                    .iter()
                    .any(|k| n.contains(k))
            })
            .map(|(n, c)| format!("{n}={c}"))
            .collect();
        let _ = writeln!(
            out,
            "item-related routines still on the fallback: {}",
            if fallback.is_empty() {
                "none".to_owned()
            } else {
                fallback.join(" ")
            }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic() -> LoadedModule {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0).unwrap()
    }

    #[test]
    fn the_load_report_of_a_module_without_items_says_so() {
        let text = render_items(&synthetic());
        assert!(
            text.starts_with("items: baseitems.2da unavailable; item lists on 0 objects"),
            "{text}"
        );
        assert!(text.contains("item holders: 0 creatures, 0 containers (placeables), 0 player; 0 items in all (0 equipped)"));
        assert!(text.contains("missing item fields (templates lacking an optional label): none"));
        assert!(!text.contains("item holder #"), "{text}");
    }

    #[test]
    fn the_run_report_counts_without_scripts() {
        let loaded = synthetic();
        let text = render_run(&loaded.world);
        assert!(
            text.starts_with("items at the end: 0 (created 0,"),
            "{text}"
        );
        assert!(text.contains("item refusals: none; template unavailable: none; unmodelled: none"));
        assert!(text.contains("containers opened by interaction: 0 (0 items listed)"));
        // Scripts are off in the synthetic content: no routine line.
        assert!(!text.contains("item routines called"), "{text}");
    }
}

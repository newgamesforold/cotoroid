// SPDX-License-Identifier: GPL-3.0-or-later

//! `COTOROID_ENTITY_REPORT=1,2,3` (environment, not a flag): at the end of a
//! `module run`, one line per listed entity index with its tag, faction, hit
//! points, position, discovered flag, action queue and what it sees and
//! hears, then the directed hostility between each listed pair. A developer
//! aid for creatures made at run time; ids and numbers only.

use std::fmt::Write as _;

use cotoroid_core::{Hostility, World, hostility};

fn name(h: Hostility) -> &'static str {
    match h {
        Hostility::Hostile => "H",
        Hostility::Neutral => "N",
        Hostility::Friendly => "F",
    }
}

/// The report, empty when the variable is unset.
#[must_use]
pub fn render(world: &World) -> String {
    let Ok(list) = std::env::var("COTOROID_ENTITY_REPORT") else {
        return String::new();
    };
    let wanted: Vec<u32> = list
        .split(',')
        .filter_map(|s| s.trim().trim_start_matches('#').parse().ok())
        .collect();
    let Some(state) = world.scripts() else {
        return String::new();
    };
    let ids: Vec<_> = state
        .objects
        .keys()
        .filter(|id| wanted.contains(&id.index))
        .copied()
        .collect();
    let mut out = String::new();
    for id in &ids {
        let Some(o) = state.objects.get(id) else {
            continue;
        };
        let sheet = world.sheet(*id);
        let queue: Vec<String> = o
            .actions
            .iter()
            .map(|q| {
                let t = format!("{:?}", q.action);
                t.chars().take(70).collect()
            })
            .collect();
        let list = |s: Option<&std::collections::BTreeSet<cotoroid_protocol::EntityId>>| {
            s.map(|s| {
                s.iter()
                    .map(|e| format!("#{}", e.index))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
        };
        let p = world.perceiver(*id);
        let _ = writeln!(
            out,
            "entity: #{} locked {} tag {} faction {:?} hp {:?} dead {:?} good_evil {:?} at {:?} discovered {} queue [{}] seen [{}] heard [{}]",
            id.index,
            o.locked,
            o.tag,
            sheet.map(|s| s.faction),
            sheet.map(|s| s.hit_points),
            sheet.map(cotoroid_core::CreatureSheet::is_dead),
            sheet.map(|s| s.good_evil),
            world.placement(*id).map(|(p, _)| (p.x_mm, p.y_mm, p.z_mm)),
            world.is_discovered(*id),
            queue.join(" | "),
            list(p.map(|p| &p.seen)),
            list(p.map(|p| &p.heard)),
        );
    }
    for a in &ids {
        let row: Vec<String> = ids
            .iter()
            .filter(|b| b != &a)
            .map(|b| format!("#{}:{}", b.index, name(hostility(world, *a, *b))))
            .collect();
        let _ = writeln!(out, "entity: #{} feels {}", a.index, row.join(" "));
    }
    out
}

/// The reputation matrix rows `0..n` as numbers (`COTOROID_REPUTE=n`).
#[must_use]
pub fn render_repute(world: &World) -> String {
    let Some(n) = std::env::var("COTOROID_REPUTE")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
    else {
        return String::new();
    };
    let t = world.factions().table();
    let mut out = String::new();
    for r in 0..n {
        let row: Vec<String> = (0..n).map(|c| t.reputation(r, c).to_string()).collect();
        let _ = writeln!(
            out,
            "repute: {r} {} : {}",
            t.label(r).unwrap_or("-"),
            row.join(" ")
        );
    }
    out
}

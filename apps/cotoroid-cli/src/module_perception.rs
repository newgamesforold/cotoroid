// SPDX-License-Identifier: GPL-3.0-or-later

//! Faction and perception reports of `module load` and `module run`
//! (ADR-0024, `specs/perception.md`). Output is counts, entity handles,
//! faction labels and ticks; never text from the files.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use cotoroid_core::{Hostility, LoadReport, World, hostility};
use cotoroid_protocol::{EntityId, EntityKind};

/// The faction and perception lines of `module load`.
#[must_use]
pub fn render_load(report: &LoadReport) -> String {
    let f = &report.factions;
    let p = &report.perception;
    let s = &p.sight;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "factions: repute.2da {}; {} factions, {} columns, {} cells ({} unreadable, {} clamped); \
         header mismatches {}; creatures with a faction outside the table {}",
        if f.table_read { "read" } else { "unavailable" },
        f.factions,
        f.columns,
        f.cells,
        f.cells_unreadable,
        f.cells_clamped,
        f.header_mismatches,
        f.creatures_outside_table
    );
    let g = &report.gait;
    let speeds: Vec<String> = g
        .by_speeds
        .iter()
        .map(|((walk, run), n)| format!("{walk}/{run} mm per tick {n}"))
        .collect();
    let _ = writeln!(
        out,
        "gait: {} creatures with speeds from creaturespeed.2da, {} on the fallback constants; by walk/run: {}",
        g.from_content,
        g.fallback,
        if speeds.is_empty() {
            "none".to_owned()
        } else {
            speeds.join(", ")
        }
    );
    let sources: Vec<String> = p
        .by_source
        .iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect();
    let _ = writeln!(
        out,
        "perception: ranges.2da {} ({} rows); {} perceivers by range source: {}",
        if p.ranges_read { "read" } else { "unavailable" },
        p.range_rows,
        p.perceivers,
        if sources.is_empty() {
            "none".to_owned()
        } else {
            sources.join(", ")
        }
    );
    let _ = writeln!(
        out,
        "line of sight: {} lineofsight rows; walkmesh faces {} ({} block sight, {} unknown material, \
         {} degenerate); grid cell {} mm, {} cells; doors {} (walkmesh found {}, none {}; \
         {} faces, {} block sight)",
        s.table_rows,
        s.faces,
        s.blocking,
        s.unknown_material,
        s.degenerate,
        s.grid_cell_mm,
        s.grid_cells,
        s.doors,
        s.doors_with_mesh,
        s.doors_without_mesh,
        s.door_faces,
        s.door_faces_blocking
    );
    out
}

fn label_of(world: &World, faction: i32) -> String {
    world
        .factions()
        .table()
        .label(faction)
        .map_or_else(|| format!("#{faction}"), str::to_owned)
}

/// The perception and reputation summary after a run: counts per observer
/// and, per faction, how the player and the creatures of that faction feel
/// about one another.
#[must_use]
pub fn render_run(world: &World, ticks: u64) -> String {
    let mut out = String::new();
    let stats = world.perception_stats();
    let _ = writeln!(
        out,
        "perception run: {ticks} ticks; passes {}, pairs {}, line-of-sight tests {} (blocked {}), \
         OnPerception hooks queued {}, engagement re-notices {}, observers dropped {}",
        stats.passes,
        stats.pairs,
        stats.los_tests,
        stats.los_blocked,
        stats.hooks_queued,
        stats.engagement_renotices,
        stats.dropped
    );
    let snapshot = world.snapshot();
    let creatures: Vec<(EntityId, EntityKind)> = snapshot
        .entities
        .iter()
        .filter(|e| matches!(e.kind, EntityKind::Creature | EntityKind::Player))
        .map(|e| (e.id, e.kind))
        .collect();
    let mut total = [0_u64; 4];
    let _ = writeln!(
        out,
        "perception events per observer (seen / vanished / heard / inaudible):"
    );
    for (id, kind) in &creatures {
        let c = stats.events.get(id).copied().unwrap_or_default();
        total[0] += c.seen;
        total[1] += c.vanished;
        total[2] += c.heard;
        total[3] += c.inaudible;
        let faction = world.faction_of(*id).map_or_else(
            || "none".to_owned(),
            |f| format!("{}({f})", label_of(world, f)),
        );
        let p = world.perceiver(*id);
        let _ = writeln!(
            out,
            "  #{}{} faction {faction}: {} / {} / {} / {}; sees {} hears {} at the end",
            id.index,
            if *kind == EntityKind::Player {
                " player"
            } else {
                ""
            },
            c.seen,
            c.vanished,
            c.heard,
            c.inaudible,
            p.map_or(0, |p| p.seen.len()),
            p.map_or(0, |p| p.heard.len()),
        );
    }
    let _ = writeln!(
        out,
        "perception events total: seen {}, vanished {}, heard {}, inaudible {}",
        total[0], total[1], total[2], total[3]
    );
    let _ = writeln!(
        out,
        "GetNearestCreature: calls {}, found {}, unknown criterion types {:?}",
        stats.nearest_calls, stats.nearest_found, stats.nearest_unknown
    );
    out.push_str(&render_reputation(world));
    out
}

/// Per faction of the creatures: how many, and how the player feels about
/// them and they about the player (`GetIsEnemy` / `GetIsFriend` /
/// `GetIsNeutral` counts).
#[must_use]
pub fn render_reputation(world: &World) -> String {
    let mut out = String::new();
    let Some(player) = world.player() else {
        return out;
    };
    // faction -> [player->c hostile, neutral, friendly, c->player hostile, neutral, friendly, creatures]
    let mut per: BTreeMap<i32, [u64; 7]> = BTreeMap::new();
    for e in &world.snapshot().entities {
        if e.kind != EntityKind::Creature {
            continue;
        }
        let Some(f) = world.faction_of(e.id) else {
            continue;
        };
        let row = per.entry(f).or_default();
        row[6] += 1;
        let slot = |h: Hostility| match h {
            Hostility::Hostile => 0,
            Hostility::Neutral => 1,
            Hostility::Friendly => 2,
        };
        row[slot(hostility(world, player, e.id))] += 1;
        row[3 + slot(hostility(world, e.id, player))] += 1;
    }
    let _ = writeln!(
        out,
        "reputation of the player and the creatures, per faction \
         (GetIsEnemy/GetIsNeutral/GetIsFriend counts; adjustments {}):",
        world.factions().adjustments().len()
    );
    let mut sum = [0_u64; 7];
    for (f, row) in &per {
        let _ = writeln!(
            out,
            "  faction {} ({f}): {} creatures; the player sees them enemy {} / neutral {} / friend {}; \
             they see the player enemy {} / neutral {} / friend {}",
            label_of(world, *f),
            row[6],
            row[0],
            row[1],
            row[2],
            row[3],
            row[4],
            row[5]
        );
        for (s, v) in sum.iter_mut().zip(row) {
            *s += v;
        }
    }
    let _ = writeln!(
        out,
        "  all: {} creatures; the player sees them enemy {} / neutral {} / friend {}; \
         they see the player enemy {} / neutral {} / friend {}",
        sum[6], sum[0], sum[1], sum[2], sum[3], sum[4], sum[5]
    );
    out
}

/// One line per perception event, in order (`--perception-trace`).
#[must_use]
pub fn render_trace(world: &World) -> String {
    let mut out = String::new();
    for (tick, observer, other, kind) in &world.perception_stats().trace {
        let _ = writeln!(
            out,
            "perception: tick {tick} #{} {} #{}",
            observer.index,
            kind.name(),
            other.index
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::load_module;
    use cotoroid_core::synthetic::{self, SYNTHETIC_MODULE};

    fn synthetic_loaded() -> cotoroid_core::LoadedModule {
        let manager = synthetic::manager().expect("manager");
        load_module(&manager, SYNTHETIC_MODULE, 1).expect("loads")
    }

    #[test]
    fn the_load_lines_have_the_counts() {
        let loaded = synthetic_loaded();
        let text = render_load(&loaded.report);
        assert!(text.starts_with("factions: repute.2da unavailable; 0 factions"));
        assert!(text.contains("perception: ranges.2da unavailable (0 rows); 2 perceivers"));
        assert!(text.contains("line of sight: "));
        assert!(text.contains("doors 1 (walkmesh found 0, none 1;"));
    }

    #[test]
    fn the_run_report_lists_every_creature_and_the_totals() {
        let mut loaded = synthetic_loaded();
        for _ in 0..130 {
            loaded.world.step(&[]);
        }
        let text = render_run(&loaded.world, 130);
        assert!(text.contains("perception run: 130 ticks; passes 10,"));
        assert!(text.contains("  #0 player faction #0(0): 0 / 0 / 0 / 0"));
        assert!(text.contains("perception events total: seen 0, vanished 0, heard 0, inaudible 0"));
        assert!(text.contains("all: 1 creatures"));
        assert_eq!(render_trace(&loaded.world), "");
    }
}

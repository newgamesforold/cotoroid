// SPDX-License-Identifier: GPL-3.0-or-later

//! Blocking reports of `module load` and `module run` (ADR-0015 amendment 4,
//! `specs/movement.md` section 7). Output is counts, entity handles, kinds,
//! millimetres and ticks; never text from the files.

use std::fmt::Write as _;

use cotoroid_core::{BlockerKind, GIVE_UP_TICKS, LoadReport, World};

/// The blocking line of `module load`: what the door and placeable
/// walkmeshes gave.
#[must_use]
pub fn render_load(report: &LoadReport) -> String {
    let b = &report.blocking;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "blocking: doors {} (closed walkmesh read {}, none {}; {} faces, {} solid, {} footprints, {} with a slit closed); \
         placeables {} (walkmesh read {}, none {}; {} faces, {} solid, {} footprints); \
         faces walkable by material {}, material unknown {}; edges {}",
        b.doors,
        b.doors_with_mesh,
        b.doors_without_mesh,
        b.door_faces,
        b.door_faces_solid,
        b.door_footprints,
        b.doors_sealed,
        b.placeables,
        b.placeables_with_mesh,
        b.placeables_without_mesh,
        b.placeable_faces,
        b.placeable_faces_solid,
        b.placeable_footprints,
        b.walkable_faces,
        b.unknown_material,
        b.edges
    );
    out
}

/// The blocking counters after a run.
#[must_use]
pub fn render_run(world: &World) -> String {
    let s = world.blocking_stats();
    let by_kind = |a: &[u64; 3]| format!("door {}, placeable {}, creature {}", a[0], a[1], a[2]);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "blocking: blocked steps {} ({}); slid ({}); held ({}); steer held {}; \
         doors opened by walking into them {}; path wait ticks {}, path give-ups {} (after {} ticks); \n         most bodies at once {}",
        s.blocked_total(),
        by_kind(&s.blocked),
        by_kind(&s.slid),
        by_kind(&s.held),
        s.steer_held,
        s.auto_opens,
        s.path_wait_ticks,
        s.path_give_ups,
        GIVE_UP_TICKS,
        s.max_bodies
    );
    out
}

/// One line per footprint (handle, kind, bounding box in millimetres, edges,
/// whether it blocks now) and one per creature body (handle, radius), for
/// `--blocking-report`.
#[must_use]
pub fn render_bodies(world: &World) -> String {
    let mut out = String::new();
    let Some(index) = world.blocking_index() else {
        let _ = writeln!(out, "blocking footprints: none (no module)");
        return out;
    };
    let snapshot = world.snapshot();
    let _ = writeln!(out, "blocking footprints: {}", index.len());
    for f in index.footprints() {
        let (lo, hi) = f.bounds();
        let data = world.interactable(f.entity);
        let open = data.is_some_and(|i| i.open && f.kind == BlockerKind::Door);
        let flags = if f.kind == BlockerKind::Door {
            let mut v = Vec::new();
            if world.is_locked(f.entity) {
                v.push("locked");
            }
            if data.is_some_and(|i| i.is_static) {
                v.push("static");
            }
            if data.is_some_and(|i| i.transition) {
                v.push("transition");
            }
            if data.is_some_and(|i| i.linked_to) {
                v.push("linked");
            }
            if v.is_empty() {
                String::new()
            } else {
                format!(" [{}]", v.join(", "))
            }
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "  {} #{} bounds ({}, {}) to ({}, {}) mm, {} edges, {}{}",
            f.kind.name(),
            f.entity.index,
            lo[0],
            lo[1],
            hi[0],
            hi[1],
            f.edge_count(),
            if open { "open" } else { "blocking" },
            flags
        );
    }
    let mut radii: std::collections::BTreeMap<i64, usize> = std::collections::BTreeMap::new();
    let mut bodies = 0_usize;
    for e in &snapshot.entities {
        if let Some(r) = world.body_radius_mm(e.id) {
            bodies += 1;
            *radii.entry(r).or_insert(0) += 1;
        }
    }
    let list: Vec<String> = radii.iter().map(|(r, n)| format!("{r} mm x{n}")).collect();
    let _ = writeln!(out, "creature bodies: {} ({})", bodies, list.join(", "));
    // The three candidate columns of the appearance rows in use, in
    // thousandths: creperspace / perspace / hitradius.
    type Columns = (Option<i32>, Option<i32>, Option<i32>);
    let mut rows: std::collections::BTreeMap<i32, Columns> = std::collections::BTreeMap::new();
    if let Some(rules) = world.rules() {
        for e in &snapshot.entities {
            let Some(sheet) = world.sheet(e.id) else {
                continue;
            };
            if let Some(row) = cotoroid_rules::AppearanceId::from_cell(sheet.appearance)
                .and_then(|id| rules.appearances.get(id))
            {
                rows.insert(
                    sheet.appearance,
                    (
                        row.creature_per_space_x1000,
                        row.per_space_x1000,
                        row.hit_radius_x1000,
                    ),
                );
            }
        }
    }
    let cell = |v: Option<i32>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
    let list: Vec<String> = rows
        .iter()
        .map(|(a, (c, p, h))| format!("{a}: {}/{}/{}", cell(*c), cell(*p), cell(*h)))
        .collect();
    let _ = writeln!(
        out,
        "appearance rows in use (creperspace/perspace/hitradius, thousandths): {}",
        list.join(", ")
    );
    out
}

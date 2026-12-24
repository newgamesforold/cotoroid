// SPDX-License-Identifier: GPL-3.0-or-later

//! What the content says about a world's encounters (ADR-0053): each placed
//! encounter's UTE and spawn points, `encdifficulty.2da`, and the creature
//! templates only encounters name, prepared by the same functions as the
//! `CreateObject` catalog. Built at module load and again on a restore, from
//! the current GIT and profile, with its own reader so the load report's
//! reads stay what they were. Nothing here is saved, and nothing here enters
//! the catalog, item templates or kits a save names and digests.
//!
//! Nothing read here can fail a load: a save made before this existed must
//! still restore. What cannot be read is counted on the result.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::blueprint::{Blueprint, BlueprintKind};
use cotoroid_formats::git::{Git, GitKind, GitObject};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EntityKind, Facing, Position};
use cotoroid_resources::{ResourceManager, ResourceType};

use super::{ObjectsLoadReport, Reader, quantise3};
use crate::angle::bearing_to_facing;
use crate::encounter::{EncounterDef, EncounterStatic};
use crate::items::{BaseItemTable, ItemLoader};
use crate::perception::RangeTable;
use crate::script::make_spawn_template;
use crate::world::World;

/// Builds and installs the encounters' content on `world`. `construct` is
/// true for a module load (not a restore): the first encounter update then
/// scans the occupants of every active encounter.
pub(super) fn install(
    world: &mut World,
    manager: &ResourceManager,
    ranges: &RangeTable,
    construct: bool,
) {
    let mut data = build(world, manager, ranges);
    data.construct = construct && !data.defs.is_empty();
    world.set_encounter_static(data);
}

fn spawn_points(object: &GitObject) -> Vec<(Position, Facing)> {
    object
        .spawn_points
        .iter()
        .map(|p| {
            (
                quantise3([p[0], p[1], p[2]]),
                // Stored as a counter-clockwise radians bearing (ADR-0053; the
                // encounter content digest covers it). The original
                // reads `Orientation` as a compass bearing: the spawn turns
                // it with `encounter::spawn_facing`.
                bearing_to_facing(p[3]).unwrap_or_default(),
            )
        })
        .collect()
}

fn centre(object: &GitObject) -> Position {
    if object.geometry.is_empty() {
        return quantise3(object.position);
    }
    let n = object.geometry.len() as f32;
    let sum = object
        .geometry
        .iter()
        .fold([0.0_f32; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
    quantise3([sum[0] / n, sum[1] / n, sum[2] / n])
}

fn difficulty_table(reader: &mut Reader<'_>) -> Vec<i64> {
    let Some(table) = reader
        .read("encdifficulty", ResourceType::TwoDa)
        .ok()
        .flatten()
        .and_then(|b| TwoDa::parse(&b).ok())
    else {
        return Vec::new();
    };
    (0..table.row_count())
        .map(|r| {
            table
                .cell_by_name(r, "value")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0)
        })
        .collect()
}

fn build(world: &World, manager: &ResourceManager, ranges: &RangeTable) -> EncounterStatic {
    let mut data = EncounterStatic::default();
    let (Some(view), Some(state)) = (world.module_view(), world.script.as_deref()) else {
        return data;
    };
    let placed: Vec<_> = view
        .entities
        .iter()
        .filter(|d| d.kind == EntityKind::Encounter)
        .collect();
    if placed.is_empty() {
        return data;
    }
    let mut reader = Reader::new(manager);
    let Some(git) = reader
        .gff(&view.area, ResourceType::Git)
        .ok()
        .and_then(|g| Git::from_gff(&g).ok())
    else {
        data.unreadable = placed.len() as u64;
        return data;
    };
    let objects: BTreeMap<usize, &GitObject> = git
        .of_kind(GitKind::Encounter)
        .map(|o| (o.index, o))
        .collect();
    data.difficulty = difficulty_table(&mut reader);
    let mut templates = BTreeMap::new();
    for descriptor in placed {
        let object = descriptor
            .git_index
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| objects.get(&i));
        let blueprint = object
            .and_then(|o| o.template.as_deref())
            .and_then(|t| reader.gff(t, ResourceType::Ute).ok())
            .and_then(|g| Blueprint::from_gff(&g, BlueprintKind::Ute).ok());
        let (Some(object), Some(blueprint)) = (object, blueprint) else {
            data.unreadable += 1;
            continue;
        };
        let mut def =
            EncounterDef::from_ute(&blueprint.fields, spawn_points(object), centre(object));
        // The encounter's own position: the fallback.
        def.position = quantise3(object.position);
        for row in &def.rows {
            let key = (EntityKind::Creature, row.resref.clone());
            if state.spawn_templates.contains_key(&key) || templates.contains_key(&key) {
                continue;
            }
            let read = reader
                .gff(&row.resref, ResourceType::Utc)
                .ok()
                .and_then(|g| Blueprint::from_gff(&g, BlueprintKind::Utc).ok());
            match read {
                Some(bp) => {
                    templates.insert(
                        key,
                        // Hooks bind to this module's scripts only, so a
                        // restore whose engine holds programs a party carried
                        // in builds the load's template.
                        make_spawn_template(EntityKind::Creature, bp, &state.engine, &mut |s| {
                            reader.holds_script(s)
                        }),
                    );
                }
                None => *data.rows_missing.entry(row.resref.clone()).or_insert(0) += 1,
            }
        }
        data.defs.insert(descriptor.id, def);
    }
    let mut item_loader = ItemLoader::new(
        reader
            .read("baseitems", ResourceType::TwoDa)
            .ok()
            .flatten()
            .and_then(|b| TwoDa::parse(&b).ok())
            .map(|t| BaseItemTable::from_twoda(&t)),
    );
    let mut report = ObjectsLoadReport::default();
    match super::spawn_catalog::build_from(
        &mut reader,
        &templates,
        ranges,
        &mut item_loader,
        &mut report,
    ) {
        Ok(catalog) => {
            data.catalog = Arc::new(catalog);
            data.templates = templates;
        }
        Err(_) => data.unreadable += templates.len() as u64,
    }
    data.items = Arc::new(item_loader.into_static());
    data
}

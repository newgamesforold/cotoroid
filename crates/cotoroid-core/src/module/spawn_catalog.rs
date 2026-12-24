// SPDX-License-Identifier: GPL-3.0-or-later

//! The templates `CreateObject` can make, prepared at module load (ADR-0012
//! amendment 5, `spawn.rs`).
//!
//! The script installer found which templates the loaded programs name
//! (`script/spawn_scan.rs`); this file resolves for each what a GIT
//! placement resolves for an object of that template: the model and head
//! from the 2DAs, the interaction data, the creature sheet, perception
//! ranges, talents and name, the animation timing of the model, and the item
//! templates of its lists. It uses the same functions as the GIT loop of
//! `module.rs`, with an empty instance in place of the GIT entry.

use std::collections::BTreeMap;

use cotoroid_formats::gff::Struct;
use cotoroid_formats::git::GitKind;
use cotoroid_protocol::{EntityId, EntityKind};

use super::{CreatureModels, HeadOutcome, ModuleError, Reader, UtiReads, resolve_model};
use crate::ai::{CreatureName, KnownTalents};
use crate::creature::{CreatureSheet, SheetReport};
use crate::items::ItemLoader;
use crate::perception::RangeTable;
use crate::script::SpawnTemplate;
use crate::script::animation::load_for_entities;
use crate::spawn::{Prepared, SpawnCatalog};
use crate::world::World;
use cotoroid_resources::ResourceType;

/// What preparing the catalog found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectsLoadReport {
    /// Templates prepared (creatures and placeables).
    pub prepared: usize,
    /// Of those, with a body model in the stack.
    pub with_model: usize,
    /// Rows of `plot.2da` (0 when the profile has none).
    pub plot_rows: usize,
    /// The profile has no `plot.2da`.
    pub plot_table_missing: bool,
}

fn utc_row(template: &Struct, label: &str) -> Option<i64> {
    template
        .get_integer(label)
        .and_then(|v| i64::try_from(v).ok())
}

/// Prepares every template the installed scripts can create.
pub(super) fn build(
    reader: &mut Reader<'_>,
    world: &World,
    ranges: &RangeTable,
    item_loader: &mut ItemLoader,
    report: &mut ObjectsLoadReport,
) -> Result<SpawnCatalog, ModuleError> {
    let Some(state) = world.scripts() else {
        return Ok(SpawnCatalog::default());
    };
    build_from(reader, &state.spawn_templates, ranges, item_loader, report)
}

/// Prepares the given templates (the `CreateObject` ones, or an encounter's).
pub(super) fn build_from(
    reader: &mut Reader<'_>,
    templates: &BTreeMap<(EntityKind, String), SpawnTemplate>,
    ranges: &RangeTable,
    item_loader: &mut ItemLoader,
    report: &mut ObjectsLoadReport,
) -> Result<SpawnCatalog, ModuleError> {
    let mut catalog = SpawnCatalog::default();
    let empty = Struct::new(u32::MAX);
    let mut models: Vec<(EntityId, Option<String>)> = Vec::new();
    let mut order: Vec<(EntityKind, String)> = Vec::new();
    for ((kind, name), template) in templates {
        let blueprint = &template.blueprint;
        let git_kind = match kind {
            EntityKind::Creature => GitKind::Creature,
            _ => GitKind::Placeable,
        };
        let CreatureModels { body, head } = resolve_model(reader, git_kind, blueprint)?;
        let head = match head {
            HeadOutcome::Resolved { model, .. } => Some(model),
            _ => None,
        };
        let interactable =
            crate::interact::read_interactable(*kind, Some(&blueprint.fields), &empty);
        let link = crate::transition::read_link(*kind, Some(&blueprint.fields), &empty);
        let (mut sheet, mut perception, mut talents, mut creature_name) = (None, None, None, None);
        let mut gait = None;
        if *kind == EntityKind::Creature {
            // The counters of the sheet report belong to the placed objects.
            let mut scratch = SheetReport::default();
            let s = CreatureSheet::from_utc(Some(&blueprint.fields), Some(&empty), &mut scratch);
            let template_row = utc_row(&blueprint.fields, "PerceptionRange");
            let appearance_row = reader
                .cell("appearance", i64::from(s.appearance), "perceptiondist")?
                .and_then(|c| c.parse::<i64>().ok());
            let (sight, hearing, _) = ranges.for_creature(template_row, appearance_row);
            perception = Some((sight, hearing));
            gait = reader.gait_speeds(i64::from(s.appearance))?;
            talents = Some(KnownTalents::from_utc(
                Some(&blueprint.fields),
                Some(&empty),
            ));
            creature_name = Some(CreatureName::from_utc(
                Some(&blueprint.fields),
                Some(&empty),
            ));
            sheet = Some(s);
        }
        item_loader.preload_lists(Some(&blueprint.fields), &empty, &mut UtiReads(reader))?;
        let id = EntityId::new(u32::MAX - u32::try_from(order.len()).unwrap_or(0), 0);
        order.push((*kind, name.clone()));
        models.push((id, body.clone()));
        report.with_model += usize::from(body.is_some());
        catalog.entries.insert(
            (*kind, name.clone()),
            Prepared {
                kind: *kind,
                resref: name.clone(),
                tag: blueprint.tag.clone().unwrap_or_default(),
                template: blueprint.fields.clone(),
                model: body,
                head,
                interactable,
                link,
                sheet,
                perception,
                gait,
                talents,
                name: creature_name,
                animations: None,
            },
        );
    }
    // The animation timing of each model (shared by templates that share a
    // model, as the loader shares it between entities).
    let (animations, _) = load_for_entities(
        models.iter().map(|(id, m)| (*id, m.as_deref())),
        &mut |name| reader.read(name, ResourceType::Mdl).ok().flatten(),
    );
    for ((id, _), key) in models.iter().zip(&order) {
        if let (Some(a), Some(p)) = (animations.get(id), catalog.entries.get_mut(key)) {
            p.animations = Some(a.clone());
        }
    }
    report.prepared = catalog.entries.len();
    Ok(catalog)
}

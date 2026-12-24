// SPDX-License-Identifier: GPL-3.0-or-later

//! Floor items: `CreateItemOnFloor` (ADR-0025 amendment 5, `specs/items.md`
//! section 11).
//!
//! # The smallest representation
//!
//! An item is not an entity and has no position (ADR-0025 decision 1), so an
//! item on the ground needs something to hold it. The core makes a **floor
//! item** an ordinary placeable container: a `Placeable` entity at the place
//! the script named, `Useable` and with an inventory, empty of script data
//! (no tag, no hooks), that holds the one item. Every existing path then
//! applies unchanged:
//!
//! * the default action on it is `OpenContainer` (`specs/interaction.md`);
//! * `Interact` opens it and records the contents, `TakeItem` / `TakeAll`
//!   move the item into the leader's pack (ADR-0025 amendment 1; the
//!   party's acquire hook and the credits absorption run as for any
//!   container);
//! * a script can hold the item (the routine returns it) and move or
//!   destroy it (`GiveItem`, `DestroyObject`).
//!
//! When the container holds nothing any more, the **floor-item phase**
//! (after the commands of a tick) destroys the entity, so a picked-up item
//! leaves nothing behind. The entity is announced with
//! [`CoreEvent::ObjectCreated`] like any object made at run time; its
//! descriptor carries a model resref when the base item's `itemclass`
//! names one (`<itemclass>_<variation:03>`, the rule the equipment
//! presentation uses; the core cannot see whether the stack holds it).
//!
//! # Saved state
//!
//! The entity, the item and the container's open state are ordinary world
//! state. [`ObjectsState::floor_items`](crate::spawn::ObjectsState) records
//! which entities are floor items and their model, and is left out of the
//! payload while empty (ADR-0031 amendment 11), so a world that never made a
//! floor item encodes as before.
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_protocol::{CoreEvent, EntityDescriptor, EntityId, EntityKind, Facing, Position};
use serde::{Deserialize, Serialize};

use super::ops::template_key;
use super::{Item, ItemId, ItemRefusal};
use crate::interact::Interactable;
use crate::script::ObjState;
use crate::spawn::{CreatedRecord, MAX_CREATED};
use crate::world::World;

/// What the world keeps of one floor item's container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorItem {
    /// The model resref the descriptor named (`None`: the base item names
    /// no item class).
    pub model: Option<String>,
}

/// The model resref of `item`: `<itemclass>_<variation:03>`.
fn item_model(world: &World, item: &Item) -> Option<String> {
    let class = world
        .items
        .stat
        .table
        .get(item.base_item)
        .and_then(|r| r.item_class.as_deref())?
        .trim()
        .to_ascii_lowercase();
    if class.is_empty() || class == "****" {
        return None;
    }
    Some(format!("{class}_{:03}", item.model_variation.max(1)))
}

impl World {
    /// `CreateItemOnFloor`: makes one `template` item lying at `at`, held by
    /// a new floor container (see the module docs). The container is
    /// announced by [`CoreEvent::ObjectCreated`].
    ///
    /// # Errors
    ///
    /// `BadTarget` when the world has no scripts or no module, or has made
    /// the most objects it makes; `TemplateUnavailable` when the world does
    /// not have the template (not a load-time constant). Nothing changes
    /// then.
    pub fn create_item_on_floor(
        &mut self,
        template: &str,
        at: Position,
        facing: Facing,
        creator: Option<EntityId>,
    ) -> Result<ItemId, ItemRefusal> {
        if self.script.is_none()
            || self.module.is_none()
            || self.objects.created.len() >= MAX_CREATED
        {
            self.items.stats.floor_refused += 1;
            return Err(ItemRefusal::BadTarget);
        }
        let key = template_key(template);
        if !self.items.stat.templates.contains_key(&key) {
            *self
                .items
                .stats
                .template_unavailable
                .entry(key)
                .or_insert(0) += 1;
            self.items.stats.floor_refused += 1;
            return Err(ItemRefusal::TemplateUnavailable);
        }
        let container = self.spawn_container(at, facing, None);
        let item = match self.create_item_on(template, container, 1) {
            Ok(item) => item,
            Err(why) => {
                // Nothing was made but the entity: take it back (no event
                // was sent).
                self.entities.remove(&container);
                if let Some(state) = self.script.as_deref_mut() {
                    state.objects.remove(&container);
                }
                self.items.stats.floor_refused += 1;
                return Err(why);
            }
        };
        let model = self.items.store.get(item).and_then(|i| item_model(self, i));
        self.announce_container(container, at, facing, creator, model);
        self.items.stats.floor_created += 1;
        Ok(item)
    }

    /// A placeable container with no tag, hooks or template: useable and
    /// holding an inventory, at `slot` (a destroyed entity's slot, next generation)
    /// or else the next free index. Not announced yet ([`World::announce_container`]).
    pub(crate) fn spawn_container(
        &mut self,
        at: Position,
        facing: Facing,
        slot: Option<EntityId>,
    ) -> EntityId {
        let container = match slot {
            Some(id) => self.spawn_as(id, EntityKind::Placeable, at, facing, 0, None),
            None => self.spawn(EntityKind::Placeable, at, facing, 0, None),
        };
        self.set_interactable(
            container,
            Some(Interactable {
                useable: true,
                has_inventory: true,
                ..Interactable::default()
            }),
        );
        if let Some(state) = self.script.as_deref_mut() {
            state
                .objects
                .insert(container, ObjState::new(String::new()));
        }
        container
    }

    /// Records a container made by [`World::spawn_container`] as a made
    /// object and announces it ([`CoreEvent::ObjectCreated`]); it is a
    /// floor container from now on (destroyed once empty).
    pub(crate) fn announce_container(
        &mut self,
        container: EntityId,
        at: Position,
        facing: Facing,
        creator: Option<EntityId>,
        model: Option<String>,
    ) {
        let tick = self.tick();
        let position = self.entities.get(&container).map_or(at, |e| e.position);
        self.objects.created.push(CreatedRecord {
            id: container,
            kind: EntityKind::Placeable,
            template: String::new(),
            position,
            facing,
            tick: tick.0,
        });
        *self
            .objects
            .stats
            .created
            .entry("placeable".to_owned())
            .or_insert(0) += 1;
        self.objects.floor_items.insert(
            container,
            FloorItem {
                model: model.clone(),
            },
        );
        let descriptor = EntityDescriptor {
            id: container,
            kind: EntityKind::Placeable,
            tag: None,
            template: None,
            model,
            head: None,
            git_index: None,
            sound_audio: None,
        };
        self.objects.descriptors.push(descriptor.clone());
        self.out.push(CoreEvent::ObjectCreated {
            tick,
            descriptor,
            creator,
        });
    }

    /// The floor-item phase: a floor container that holds nothing any more
    /// (its item was taken, moved or destroyed) is destroyed.
    pub(crate) fn floor_item_phase(&mut self) {
        if self.objects.floor_items.is_empty() {
            return;
        }
        let empty: Vec<EntityId> = self
            .objects
            .floor_items
            .keys()
            .copied()
            .filter(|id| {
                self.entities.contains_key(id) && self.items.store.inventory(*id).is_empty()
            })
            .collect();
        for id in empty {
            self.destroy_entity(id);
            self.items.stats.floor_emptied += 1;
        }
    }

    /// Whether `id` is the container of a floor item.
    #[must_use]
    pub fn is_floor_item(&self, id: EntityId) -> bool {
        self.objects.floor_items.contains_key(&id)
    }
}

impl World {
    /// The items lying on the floor with the place each lies at: the items
    /// held by a floor container (see the module docs), in handle order.
    /// Items in a creature's pack or in an ordinary container are not on
    /// the floor. The script object queries use this (`OBJECT_TYPE_ITEM`).
    #[must_use]
    pub fn floor_item_positions(&self) -> Vec<(ItemId, Position)> {
        let mut found = Vec::new();
        for container in self.objects.floor_items.keys() {
            let Some(entity) = self.entities.get(container) else {
                continue;
            };
            for item in self.items.store.inventory(*container) {
                found.push((*item, entity.position));
            }
        }
        found.sort_unstable_by_key(|(item, _)| *item);
        found
    }

    /// Whether `item` exists and lies on the floor now.
    #[must_use]
    pub fn item_is_on_floor(&self, item: ItemId) -> bool {
        self.items.store.owner_of(item).is_some_and(|o| {
            self.objects.floor_items.contains_key(&o) && self.entities.contains_key(&o)
        })
    }
}

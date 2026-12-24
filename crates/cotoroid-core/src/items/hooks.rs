// SPDX-License-Identifier: GPL-3.0-or-later

//! The content hooks of the item layer (ADR-0025 amendment 1): the module's
//! `OnAcquireItem` and `OnUnAcquireItem` and the `OnInventoryDisturbed` of a
//! container.
//!
//! * **Acquire** (`Mod_OnAcquirItem`, `ScriptHook::AcquireItem`): an item
//!   arrives in the inventory of a **party member** (the player included)
//!   from somewhere else: a take, a give, a transfer by a script, or a
//!   `CreateItemOnObject` on it. `GetModuleItemAcquired` is the item and
//!   `GetModuleItemAcquiredFrom` the holder it came from (none for a
//!   created item).
//! * **Unacquire** (`Mod_OnUnAqreItem`, `ScriptHook::UnacquireItem`): an item
//!   leaves a party member's possession by a transfer. `GetModuleItemLost`
//!   is the item and `GetModuleItemLostBy` the member.
//! * **Inventory disturbed** (`OnInvDisturbed`,
//!   `ScriptHook::InventoryDisturbed`, a placeable or door): an item was put
//!   in or taken out by a transfer. `GetInventoryDisturbType`,
//!   `GetInventoryDisturbItem` and `GetLastDisturbed` (the creature that did
//!   it, when the core knows it) read the event. The container remembers its
//!   last one, which the same routines read in its `OnClosed` (ADR-0045
//!   amendment 1).
//!
//! An equip or an unequip changes no one's possession, so it fires none of
//! them. Hooks are queued due now and run in the script phase (like the
//! hooks of an `Interact`); a hook the object does not have is not queued.
//! Each choice is provisional.

use cotoroid_protocol::{EntityId, ScriptHook, ScriptObject};
use serde::{Deserialize, Serialize};

use super::ItemId;
use crate::script::{EventData, Job};
use crate::world::World;

/// The item event of an item hook run, read by the `GetModuleItem*` and
/// `GetInventoryDisturb*` routines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemEvent {
    /// The item.
    pub item: ItemId,
    /// Acquire: the holder it came from. Unacquire: the holder that lost it.
    /// Disturbed: the creature that did it. `None` when not known.
    pub other: Option<EntityId>,
    /// Disturbed: the item was put in (`true`) or taken out (`false`).
    pub added: bool,
}

impl World {
    fn queue_item_hook(&mut self, owner: ScriptObject, hook: ScriptHook, event: ItemEvent) {
        let present = self
            .script
            .as_deref()
            .and_then(|s| s.obj(owner))
            .is_some_and(|o| o.hooks.contains_key(&hook));
        let key = format!(
            "{}:{}",
            hook_name(hook),
            if present { "queued" } else { "no_hook" }
        );
        *self.items.stats.hooks.entry(key).or_insert(0) += 1;
        if !present {
            return;
        }
        let now = self.now();
        self.queue_job(
            now,
            Job::Hook {
                owner,
                hook,
                data: EventData {
                    item: Some(event),
                    ..EventData::default()
                },
            },
        );
    }

    /// The hooks of an item that changed holder: `held` is the item that
    /// holds its units now, `from` the holder it left (`None`: it was
    /// created), `to` the holder it entered, `by` the creature that did it.
    pub(crate) fn item_holder_changed(
        &mut self,
        held: ItemId,
        from: Option<EntityId>,
        to: EntityId,
        by: Option<EntityId>,
    ) {
        if from == Some(to) {
            return;
        }
        if self.control.in_party(to) {
            let event = ItemEvent {
                item: held,
                other: from,
                added: true,
            };
            self.queue_item_hook(ScriptObject::Module, ScriptHook::AcquireItem, event);
        }
        if let Some(f) = from {
            if self.control.in_party(f) {
                let event = ItemEvent {
                    item: held,
                    other: Some(f),
                    added: false,
                };
                self.queue_item_hook(ScriptObject::Module, ScriptHook::UnacquireItem, event);
            }
            if self.is_container(f) {
                let event = ItemEvent {
                    item: held,
                    other: by,
                    added: false,
                };
                self.note_disturbed(f, event);
                self.queue_item_hook(
                    ScriptObject::Entity(f),
                    ScriptHook::InventoryDisturbed,
                    event,
                );
            }
        }
        if self.is_container(to) && from.is_some() {
            let event = ItemEvent {
                item: held,
                other: by,
                added: true,
            };
            self.note_disturbed(to, event);
            self.queue_item_hook(
                ScriptObject::Entity(to),
                ScriptHook::InventoryDisturbed,
                event,
            );
        }
    }

    /// Remembers the container's last disturbance for its `OnClosed`
    /// (ADR-0045 amendment 1).
    fn note_disturbed(&mut self, container: EntityId, event: ItemEvent) {
        if let Some(i) = self
            .entities
            .get_mut(&container)
            .and_then(|e| e.interact.as_deref_mut())
        {
            i.last_disturbed = Some(event);
        }
    }

    fn is_container(&self, id: EntityId) -> bool {
        self.entities.get(&id).is_some_and(|e| {
            e.kind == cotoroid_protocol::EntityKind::Placeable
                && e.interact.as_deref().is_some_and(|i| i.has_inventory)
        })
    }
}

/// A stable name of an item hook (counters, the CLI).
#[must_use]
pub const fn hook_name(hook: ScriptHook) -> &'static str {
    match hook {
        ScriptHook::AcquireItem => "acquire_item",
        ScriptHook::UnacquireItem => "unacquire_item",
        ScriptHook::InventoryDisturbed => "inventory_disturbed",
        _ => "other",
    }
}

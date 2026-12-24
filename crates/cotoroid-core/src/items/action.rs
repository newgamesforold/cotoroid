// SPDX-License-Identifier: GPL-3.0-or-later

//! The item actions on an object's action queue (ADR-0025 decision 4):
//! `ActionEquipItem`, `ActionUnequipItem`, `ActionGiveItem`,
//! `ActionTakeItem`, `ActionEquipMostDamagingMelee` and
//! `ActionEquipMostDamagingRanged`.
//!
//! Each is one queued action that completes in the tick it reaches the front
//! of the queue (the original plays an equip animation and walks to
//! the other party of a give or take; neither is modelled). A refused action
//! is counted and dropped. They are not committed kinds (ADR-0015 decision
//! 3): a steer removes a queued one like any other action.

use cotoroid_protocol::{EntityId, ScriptObject};
use serde::{Deserialize, Serialize};

use super::{ItemId, ItemRefusal, slots};
use crate::script::{Action, QueuedAction};
use crate::world::World;

/// What a queued item action does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemAction {
    /// `ActionEquipItem`.
    Equip {
        /// The item.
        item: ItemId,
        /// The `INVENTORY_SLOT_*` number.
        slot: u8,
    },
    /// `ActionUnequipItem`.
    Unequip {
        /// The item.
        item: ItemId,
    },
    /// `ActionGiveItem`: the actor gives an item it holds.
    Give {
        /// The item.
        item: ItemId,
        /// Who receives it.
        to: EntityId,
    },
    /// `ActionTakeItem`: the actor takes an item `from` holds.
    Take {
        /// The item.
        item: ItemId,
        /// Who holds it.
        from: EntityId,
    },
    /// `ActionEquipMostDamagingMelee` (`ranged: false`) and
    /// `ActionEquipMostDamagingRanged` (`ranged: true`).
    EquipMostDamaging {
        /// Pick among ranged weapons.
        ranged: bool,
        /// `bOffHand` of the melee form: equip the best melee weapon
        /// that fits the left weapon slot there, for a second-hand attack
        /// (ADR-0022 amendment 12).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        off_hand: bool,
    },
}

impl ItemAction {
    /// A stable name (counters, the CLI).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Equip { .. } => "equip",
            Self::Unequip { .. } => "unequip",
            Self::Give { .. } => "give",
            Self::Take { .. } => "take",
            Self::EquipMostDamaging { .. } => "equip_most_damaging",
        }
    }
}

impl World {
    /// Queues an item action on `owner` (refused, counted, when the owner is
    /// not commandable or not an entity).
    pub(crate) fn queue_item_action(&mut self, owner: ScriptObject, action: ItemAction) {
        let ScriptObject::Entity(id) = owner else {
            return;
        };
        let Some(s) = self.script.as_deref_mut() else {
            return;
        };
        match s.objects.get(&id).map(|o| o.commandable) {
            None => return,
            Some(false) => {
                s.stats.refused_uncommandable += 1;
                return;
            }
            Some(true) => {}
        }
        // A pending equip for the same slot or the same item
        // is updated in place instead of adding another request.
        if let ItemAction::Equip { item, slot } = action
            && let Some(pending) = self
                .script
                .as_deref_mut()
                .and_then(|s| s.objects.get_mut(&id))
                .and_then(|o| {
                    o.actions.iter_mut().find_map(|q| match &mut q.action {
                        Action::Item(ItemAction::Equip { item: i, slot: sl })
                            if *sl == slot || *i == item =>
                        {
                            Some((i, sl))
                        }
                        _ => None,
                    })
                })
        {
            *pending.0 = item;
            *pending.1 = slot;
            return;
        }
        let action_id = self.next_action_id();
        if let Some(o) = self
            .script
            .as_deref_mut()
            .and_then(|s| s.objects.get_mut(&id))
        {
            o.actions.push_back(QueuedAction {
                id: action_id,
                action: Action::Item(action),
                started: false,
                user: false,
            });
        }
    }

    /// Runs an item action that reached the front of `owner`'s queue.
    pub(crate) fn run_item_action(&mut self, owner: ScriptObject, action: &ItemAction) {
        let ScriptObject::Entity(actor) = owner else {
            return;
        };
        let name = action.name();
        let result = match *action {
            ItemAction::Equip { item, slot } => self.equip_item(actor, item, slot),
            ItemAction::Unequip { item } => self.unequip_item(actor, item),
            ItemAction::Give { item, to } => {
                if self.items.store.owner_of(item) == Some(self.pack_holder(actor)) {
                    self.transfer_item_by(item, to, Some(actor)).map(|_| ())
                } else if self.items.store.get(item).is_some() {
                    Err(ItemRefusal::NotPossessed)
                } else {
                    Err(ItemRefusal::NoSuchItem)
                }
            }
            ItemAction::Take { item, from } => {
                if self.items.store.owner_of(item) == Some(self.pack_holder(from)) {
                    self.transfer_item_by(item, actor, Some(actor)).map(|_| ())
                } else if self.items.store.get(item).is_some() {
                    Err(ItemRefusal::NotPossessed)
                } else {
                    Err(ItemRefusal::NoSuchItem)
                }
            }
            ItemAction::EquipMostDamaging {
                off_hand: true,
                ranged: false,
            } => self.equip_most_damaging_off_hand(actor),
            ItemAction::EquipMostDamaging { ranged, .. } => self.equip_most_damaging(actor, ranged),
        };
        if let Err(why) = result {
            // The operations count their own refusals; a give or take that
            // failed the possession check is counted here.
            if matches!(name, "give" | "take") && why != ItemRefusal::BadTarget {
                self.items.stats.refuse(name, why);
            }
        }
    }

    fn equip_most_damaging(&mut self, actor: EntityId, ranged: bool) -> Result<(), ItemRefusal> {
        let Some(candidate) = self.most_damaging_weapon(actor, ranged) else {
            self.items
                .stats
                .refuse("equip_most_damaging", ItemRefusal::NoSuchItem);
            return Err(ItemRefusal::NoSuchItem);
        };
        // Keep the weapon in hand when it is of the wanted kind and at
        // least as damaging as the candidate.
        let score =
            |w: &Self, id: ItemId| w.base_item_of(id).map(|r| (r.ranged, r.damage_halves()));
        if let (Some(held), Some((cand_ranged, cand_score))) = (
            self.items.store.equipped(actor, slots::RIGHT_WEAPON),
            score(self, candidate),
        ) && let Some((held_ranged, held_score)) = score(self, held)
            && held_ranged == cand_ranged
            && held_score >= cand_score
        {
            return Ok(());
        }
        self.equip_item(actor, candidate, slots::RIGHT_WEAPON)
    }

    /// `ActionEquipMostDamagingMelee(_, TRUE)`: the most damaging
    /// melee weapon in the pack that the left weapon slot takes goes there,
    /// unless the one held there already is at least as damaging. The
    /// equip rules (`equip_item`) decide whether the main hand allows it.
    fn equip_most_damaging_off_hand(&mut self, actor: EntityId) -> Result<(), ItemRefusal> {
        let score =
            |w: &Self, id: ItemId| w.base_item_of(id).map(|r| (r.ranged, r.damage_halves()));
        let candidate = self
            .items
            .store
            .inventory(self.pack_holder(actor))
            .iter()
            .filter_map(|id| {
                let item = self.items.store.get(*id)?;
                let row = self.items.stat.table.get(item.base_item)?;
                (!item.non_equippable && row.allows(slots::LEFT_WEAPON) && !row.ranged)
                    .then(|| (row.damage_halves(), *id))
            })
            .fold(None::<(u64, ItemId)>, |best, (s, id)| match best {
                Some((b, _)) if b >= s => best,
                _ => Some((s, id)),
            })
            .map(|(_, id)| id);
        let Some(candidate) = candidate else {
            self.items
                .stats
                .refuse("equip_most_damaging", ItemRefusal::NoSuchItem);
            return Err(ItemRefusal::NoSuchItem);
        };
        if let (Some(held), Some((false, cand))) = (
            self.items.store.equipped(actor, slots::LEFT_WEAPON),
            score(self, candidate),
        ) && score(self, held).is_some_and(|(r, s)| !r && s >= cand)
        {
            return Ok(());
        }
        self.equip_item(actor, candidate, slots::LEFT_WEAPON)
    }
}

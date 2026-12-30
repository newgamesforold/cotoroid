// SPDX-License-Identifier: GPL-3.0-or-later

//! Using an item (ADR-0030 decision 1).
//!
//! # What an item can do
//!
//! The only item property acted on is the **activation** property: the id
//! the registry names `ITEM_PROPERTY_ACTIVATE_ITEM` (10 in both local
//! profiles), whose subtype is a row of `spells.2da` (KotOR.js
//! `ModuleItem.useItemOnObject`; reone has no item use). Each such
//! property is a power the item offers while it is ungated or its upgrade
//! row is installed ([`World::item_activation_spells`]); a
//! use that names no power casts the first ([`World::item_activation_spell`]),
//! and a talent use by row finds the matching property. A
//! property whose upgrade is not installed is skipped.
//!
//! # The use
//!
//! `UseItem` queues the ADR-0028 cast of that power with the item on the
//! cast (`CastAction::item`) and the **cheat** flag (no Force points, no
//! knowledge needed: an item's power is the item's). Everything else is the
//! cast: range from `spells.2da`, facing, the conjuration animation, the
//! committed times, the impact script (so the content's own script heals or
//! throws the grenade), the end of the round.
//!
//! # When the power takes effect ([`World::item_cast_effect`])
//!
//! The property's row of `iprp_chargecost.2da` sets the cost
//! ([`super::timing::UseCost`]): an unlimited item costs
//! nothing, and a counted or timed one keeps the item and switches the
//! property off. All of these are paid by **one unit**: the first such use of a
//! stack puts the other units aside as they were
//! ([`World::put_rest_aside`]), and the last charge takes that unit alone,
//! so a stack is worth its units times their charges (a design decision). The single-use row (medpacs, stims, grenades)
//! takes **one unit of the stack**. A cancelled or failed cast costs nothing.
//! [`CoreEvent::ItemUsed`] reports it. The module's item-activation
//! hook (`Mod_OnActvtItem`, [`ScriptHook::ActivateItem`]) is queued due now
//! with the item, the activator and the target (`GetItemActivated`,
//! `GetItemActivator`, `GetItemActivatedTarget`,
//! `GetItemActivatedTargetLocation`); it runs in the same tick's script
//! phase, after the impact script. When the last unit was spent, the item
//! stays valid until the hook has run and is destroyed right after it
//! (`Job::DestroyItem`), so `GetItemActivated` and `GetTag` work in the hook.
//!
//! Nothing here names an item, tag or power of the game.

use cotoroid_protocol::{CoreEvent, EntityId, PowerView, ScriptHook, ScriptObject};
use serde::{Deserialize, Serialize};

use super::bump;
use super::props::ItemProp;
use super::timing::UseCost;
use crate::items::{Item, ItemId, ItemLocation};
use crate::powers::CastAction;
use crate::script::{EventData, Job};
use crate::world::World;

/// The item event of an item-activation hook run (`GetItemActivated*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivationEvent {
    /// The item used.
    pub item: ItemId,
    /// Who used it.
    pub activator: EntityId,
    /// The object the power was cast at.
    pub target: Option<EntityId>,
}

impl World {
    /// The id of the activation property in the profile's registry.
    fn activation_property(&self) -> i32 {
        self.script_constant("ITEM_PROPERTY_ACTIVATE_ITEM", 10)
    }

    /// The powers `item` can cast: the subtype of each
    /// activation property that is ungated or whose upgrade row is among
    /// the item's installed upgrades (the `Upgrades` mask bits), in property
    /// order. The item data has no other usability flag; a row the profile
    /// lacks is left to [`Self::item_usable`].
    #[must_use]
    pub fn item_activation_spells(&self, item: ItemId) -> Vec<i32> {
        let wanted = self.activation_property();
        let Some(it) = self.item(item) else {
            return Vec::new();
        };
        let now = self.now();
        self.live_props(it)
            .iter()
            .filter(|p| p.name == wanted && super::timing::has_use_left(p, it.charges, now))
            .map(|p| p.subtype)
            .collect()
    }

    /// The power a use of `item` casts when the command names none: the
    /// first of [`Self::item_activation_spells`].
    #[must_use]
    pub fn item_activation_spell(&self, item: ItemId) -> Option<i32> {
        self.item_activation_spells(item).first().copied()
    }

    /// Whether `item` can be used: it has an activation property and the
    /// profile's `spells.2da` has the power.
    #[must_use]
    pub fn item_usable(&self, item: ItemId) -> bool {
        self.item_activation_spell(item)
            .is_some_and(|s| self.power(s).is_some())
    }

    /// Whether a member of the party holds `item` (in the pack or worn).
    #[must_use]
    pub fn party_holds_item(&self, item: ItemId) -> bool {
        self.items
            .store
            .owner_of(item)
            .is_some_and(|o| self.holds_party_pack(o))
    }

    /// Spends one unit of `item`'s stack: the stack goes down by one, or
    /// the item is destroyed when it was the last unit. Returns whether the
    /// item is gone.
    pub(crate) fn spend_unit(&mut self, item: ItemId) -> bool {
        let Some(stack) = self.item(item).map(|i| i.stack_size) else {
            return true;
        };
        self.use_stats.units_spent += 1;
        if stack <= 1 {
            self.use_stats.items_consumed += 1;
            self.destroy_item(item);
            true
        } else {
            self.update_item(item, |i| i.stack_size = stack - 1);
            false
        }
    }

    /// The used `item` becomes one unit, and the other units of its stack go
    /// to the pack of its holder as they were before the use (`before`). The
    /// unit keeps the id, so a queued or repeated use goes on with it.
    fn put_rest_aside(&mut self, item: ItemId, before: Item) {
        let pack = self.pack_holder(before.location.owner());
        let mut rest = before;
        rest.stack_size -= 1;
        rest.upgrades.clear();
        rest.location = ItemLocation::Inventory(pack);
        self.update_item(item, |i| i.stack_size = 1);
        self.items.stats.created += 1;
        let rest = self.items.store.insert(rest);
        self.add_to_inventory(rest, pack);
    }

    /// The cast of an item takes effect: spends a charge or a unit, reports
    /// [`CoreEvent::ItemUsed`] and queues the module's activation hook (see
    /// the module docs). Called by the cast's effect step, before the
    /// impact script runs.
    pub(crate) fn item_cast_effect(
        &mut self,
        actor: EntityId,
        action: cotoroid_protocol::ActionId,
        cast: &CastAction,
    ) {
        let Some(item) = cast.item else {
            return;
        };
        let prop = self.activation_property();
        let Some(it) = self.item(item) else {
            self.use_stats.items_gone += 1;
            return;
        };
        let (base_item, charges, stack) = (it.base_item, it.charges, it.stack_size);
        // One unit pays, not the whole stack as has it
        // (a design decision).
        let whole = (stack > 1).then(|| it.clone());
        // The property used: the item's own, or one of a KotOR II upgrade in
        // it (that upgrade's index first).
        let now = self.now();
        let named = |p: &ItemProp| {
            p.name == prop
                && p.subtype == cast.spell
                && super::timing::has_use_left(p, charges, now)
        };
        let own = it.props.iter().position(named).map(|i| (None, i));
        let at = own.or_else(|| {
            let carry = self.upgrades_carry_properties();
            let mut held = it.upgrades.iter().enumerate().filter(|_| carry);
            held.find_map(|(k, u)| Some((Some(k), u.item.props.iter().position(named)?)))
        });
        let used = at.and_then(|(k, i)| match k {
            None => it.props.get(i).copied(),
            Some(k) => it.upgrades.get(k)?.item.props.get(i).copied(),
        });
        let cost = used.as_ref().map_or(UseCost::UnitOrCharge, UseCost::of);
        let limit = used
            .and_then(|p| p.uses_per_day)
            .filter(|u| (1..255).contains(u));
        if limit.is_some() && !matches!(cost, UseCost::Counted(_)) {
            bump(&mut self.use_stats.unmodelled, "uses_per_day");
        }
        // Charges, one unit of the stack, nothing,
        // or a use of the property's own allowance.
        let per_use = match cost {
            UseCost::Charges(n) => n,
            _ => 1,
        };
        let (charges_left, units_gone) = match cost {
            UseCost::Free => (charges, 0),
            UseCost::Counted(_) | UseCost::Timed(_) => {
                let left = match cost {
                    UseCost::Counted(n) => limit.unwrap_or(n) - 1,
                    _ => 0,
                };
                if let Some((held, at)) = at {
                    self.update_item(item, |i| {
                        let props = match held {
                            None => Some(&mut i.props),
                            Some(k) => i.upgrades.get_mut(k).map(|u| &mut u.item.props),
                        };
                        if let Some(p) = props.and_then(|l| l.get_mut(at)) {
                            if matches!(cost, UseCost::Counted(_)) {
                                p.uses_per_day = Some(left);
                            }
                            p.spent = left <= 0;
                            p.ready_at = match cost {
                                UseCost::Timed(m) => Some(now + super::timing::minutes_to_ticks(m)),
                                _ => None,
                            };
                        }
                    });
                }
                (charges, 0)
            }
            UseCost::UnitOrCharge | UseCost::Charges(_) if charges > 0 => {
                self.use_stats.charges_spent += u64::from(per_use.unsigned_abs());
                let left = charges.saturating_sub(per_use).max(0);
                if left == 0 && stack > 1 {
                    // The unit goes; the others keep their charges.
                    (charges, 1)
                } else {
                    (left, u32::from(left == 0))
                }
            }
            UseCost::Unit => (charges, 1),
            UseCost::UnitOrCharge | UseCost::Charges(_) => (0, 1),
        };
        // A use that leaves the unit partly used parts it from the others.
        let parted = whole.filter(|_| units_gone == 0 && cost != UseCost::Free);
        let stack_left = if parted.is_some() {
            1
        } else {
            stack.saturating_sub(units_gone)
        };
        if charges_left != charges {
            self.update_item(item, |i| i.charges = charges_left);
        }
        if let Some(rest) = parted {
            self.put_rest_aside(item, rest);
        }
        let consumed = units_gone > 0 && stack <= units_gone;
        if units_gone > 0 {
            self.use_stats.units_spent += u64::from(units_gone);
            if consumed {
                self.use_stats.items_consumed += 1;
            } else {
                self.update_item(item, |i| i.stack_size = stack_left);
            }
        }
        self.use_stats.items_used += 1;
        let tick = self.tick();
        let target = cast.target.object();
        self.out.push(CoreEvent::ItemUsed {
            tick,
            action,
            actor,
            item,
            base_item,
            spell: cast.spell,
            target,
            charges_left,
            stack_left,
            consumed,
        });
        let hooked = self.queue_activation_hook(ActivationEvent {
            item,
            activator: actor,
            target,
        });
        if consumed {
            if hooked {
                // The item stays valid until the hook has run.
                self.queue_job(now, Job::DestroyItem { item });
            } else {
                self.destroy_item(item);
            }
        }
    }

    /// Queues `Mod_OnActvtItem` on the module when it has the hook; returns
    /// whether it was queued.
    fn queue_activation_hook(&mut self, event: ActivationEvent) -> bool {
        let present = self
            .script
            .as_deref()
            .and_then(|s| s.obj(ScriptObject::Module))
            .is_some_and(|o| o.hooks.contains_key(&ScriptHook::ActivateItem));
        bump(
            &mut self.use_stats.activation_hooks,
            if present { "queued" } else { "no_hook" },
        );
        if present {
            let now = self.now();
            self.queue_job(
                now,
                Job::Hook {
                    owner: ScriptObject::Module,
                    hook: ScriptHook::ActivateItem,
                    data: EventData {
                        activation: Some(event),
                        ..EventData::default()
                    },
                },
            );
        }
        present
    }

    /// `Query::Powers`: the powers `owner` knows that the profile's
    /// `spells.2da` has, by row, with cost, reach and whether `owner` can
    /// pay now. Conversation powers are listed and marked: a frontend leaves
    /// them off its action bar (ADR-0047 amendment 8).
    #[must_use]
    pub fn power_views(&self, owner: EntityId) -> Vec<PowerView> {
        let points = self.sheet(owner).map_or(0, |s| s.force_points);
        self.known_powers(owner)
            .into_iter()
            .filter_map(|spell| {
                let row = self.power_for(owner, spell)?;
                let split = self.force_cost_split(owner, row.cost);
                let rules = self.rules.as_deref();
                let id = u32::try_from(spell).ok().map(cotoroid_rules::SpellId);
                let label = id
                    .and_then(|s| rules?.spells.get(s))
                    .and_then(|r| r.label.clone())
                    .unwrap_or_default();
                let (line, tier) = match (rules, id) {
                    (Some(r), Some(s)) => r.power_line(s),
                    _ => (spell, 0),
                };
                Some(PowerView {
                    spell,
                    label,
                    cost: split.force,
                    vitality: split.vitality,
                    range_mm: row.range_mm,
                    hostile: row.hostile,
                    affordable: points >= split.force,
                    line,
                    tier,
                    blocked: self.equipment_refusal_for(owner, spell),
                    conversation: rules
                        .zip(id)
                        .is_some_and(|(rules, id)| rules.is_conversation_power(id)),
                })
            })
            .collect()
    }
}

impl World {
    /// Whether the power `item` casts is cast against an enemy (the
    /// profile's `hostilesetting`): a frontend asks the player for a target
    /// instead of using the item on the leader.
    #[must_use]
    pub fn item_power_is_hostile(&self, item: ItemId) -> bool {
        self.item_activation_spell(item)
            .and_then(|s| self.power(s))
            .is_some_and(|p| p.hostile)
    }
}

impl World {
    /// Whether `item` is thrown when used: its power is hostile and has a
    /// range (the throw rule of `powers::throw`, from the data), and it is
    /// not a droid's utility device.
    #[must_use]
    pub fn item_is_thrown(&self, item: ItemId) -> bool {
        self.item_activation_spell(item)
            .and_then(|s| self.power(s))
            .is_some_and(|p| p.hostile && p.range_mm.is_some())
            && self
                .item(item)
                .is_some_and(|i| !self.is_droid_device(i.base_item))
    }

    /// `Query::Quickbar`: the units of the party's packs that cast a power,
    /// grouped by base item and power with the stacks added, by base item then
    /// power. `item` is the lowest id of a group. Empty for an actor outside
    /// the party. Grouping is by what the data says, never by named item.
    #[must_use]
    pub fn quickbar_view(&self, actor: EntityId) -> Vec<cotoroid_protocol::QuickbarEntry> {
        use std::collections::BTreeMap;
        if !self.control.in_party(actor) {
            return Vec::new();
        }
        let mut groups: BTreeMap<(i32, i32), (u32, ItemId)> = BTreeMap::new();
        for member in self.party_pack_holders() {
            for &id in self.items.store.inventory(member) {
                let (Some(item), Some(power)) = (self.item(id), self.item_activation_spell(id))
                else {
                    continue;
                };
                if !self.item_usable(id) {
                    continue;
                }
                let g = groups.entry((item.base_item, power)).or_insert((0, id));
                g.0 = g.0.saturating_add(item.stack_size);
                g.1 = g.1.min(id);
            }
        }
        groups
            .into_iter()
            .map(
                |((base_item, power), (count, item))| cotoroid_protocol::QuickbarEntry {
                    base_item,
                    power,
                    count,
                    item,
                    hostile: self.item_power_is_hostile(item),
                    thrown: self.item_is_thrown(item),
                    healing: self.item_options_view(actor, item).is_some_and(|o| {
                        o.use_category == cotoroid_protocol::ItemUseCategory::HealingItem
                    }),
                    group: self.quick_group(item, power),
                    self_only: self.power(power).is_some_and(|p| p.self_only),
                },
            )
            .collect()
    }

    /// The quick-slot group of an item casting `power` (ADR-0047 amendment
    /// 6), from the data only: hostile and thrown is a grenade; a friendly
    /// power in the healing talent family (0x14xx) heals; one in the
    /// enhancement category 0x1808 is a stim when its `exclusion` is set and
    /// a shield when it is 0; anything else is other.
    fn quick_group(&self, item: ItemId, power: i32) -> cotoroid_protocol::QuickGroup {
        use cotoroid_protocol::QuickGroup;
        /// The enhancement talent category of stims and energy shields.
        const ENHANCEMENT: i32 = 0x1808;
        /// The healing talent family (`category >> 8`).
        const HEALING_FAMILY: i32 = 0x14;
        if self.item_is_thrown(item) {
            return QuickGroup::Grenades;
        }
        if self.item_power_is_hostile(item) {
            return QuickGroup::Other;
        }
        let Some(meta) = self.talent_meta(crate::ai::TalentKind::Spell, power) else {
            return QuickGroup::Other;
        };
        if meta.category >> 8 == HEALING_FAMILY {
            QuickGroup::Healing
        } else if meta.category == ENHANCEMENT {
            if meta.exclusion == 0 {
                QuickGroup::Shields
            } else {
                QuickGroup::Stims
            }
        } else {
            QuickGroup::Other
        }
    }
}

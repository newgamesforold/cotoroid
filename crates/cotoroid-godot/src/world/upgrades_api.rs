// SPDX-License-Identifier: GPL-3.0-or-later

//! The upgrade screen's part of the `CotoroidWorld` node (protocol v30,
//! ADR-0030 amendment 5): the panel reads the party's upgradeable items and
//! one item's slots, what they hold, the pack items that fit and the gated
//! properties, and sends `InstallUpgrade`, `RemoveUpgrade` and
//! `CloseUpgradeScreen`; the verification script schedules the same three.
//! Glue only: the stepper holds the logic (`stepper/upgrades.rs`) and the core
//! validates every command and decides every fit. Item rows are the inventory
//! panel's (`inventory_api::item_dict`, with the core's item text).

use cotoroid_protocol::{EntityId, ItemId};
use godot::prelude::*;

use super::inventory_api::{card_dict, item_dict};
use super::{CotoroidWorld, saturating_i64};
use crate::stepper::Stepper;

fn command_id<E>(r: Result<cotoroid_protocol::CommandId, E>) -> i64 {
    r.map_or(-1, |id| saturating_i64(id.0))
}

/// The entity index of the party member wearing an item (-1 when none or when
/// the entity has no index).
fn wearer_index(stepper: &Stepper, wearer: Option<EntityId>) -> i64 {
    wearer
        .and_then(|e| stepper.index_of(e))
        .map_or(-1, |i| saturating_i64(i as u64))
}

/// The name of the party member wearing an item, as the player reads it
/// (empty when none or unknown).
fn wearer_name(stepper: &Stepper, wearer: Option<EntityId>) -> GString {
    wearer
        .and_then(|e| stepper.creature_display_name(e))
        .map_or_else(GString::new, |n| GString::from(n.as_str()))
}

/// The script tag of the party member wearing an item (empty when none).
fn wearer_tag(stepper: &Stepper, wearer: Option<EntityId>) -> GString {
    wearer
        .and_then(|e| stepper.index_of(e))
        .and_then(|i| stepper.entity_descriptor(i))
        .and_then(|d| d.tag.clone())
        .map_or_else(GString::new, |t| GString::from(t.as_str()))
}

/// The name of the benched companion wearing `item` (ADR-0030 amendment 16;
/// empty when the item is not on the bench).
fn benched_name(stepper: &Stepper, item: ItemId) -> GString {
    stepper
        .benched_wearer_name(item)
        .map_or_else(GString::new, |t| GString::from(t.as_str()))
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while the core's play context is the upgrade screen.
    #[func]
    fn upgrade_screen_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::upgrade_screen_open)
    }

    /// Counts upgrade screens opened (0 before the first): a panel resets its
    /// selection when it changes.
    #[func]
    fn upgrade_screen_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.upgrade_screen_serial()))
    }

    /// Counts everything that can change what the panel shows (an opening, an
    /// install or removal, an item move, a message): a panel rebuilds its
    /// rows when it changes.
    #[func]
    fn upgrade_change_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.upgrade_change_serial()))
    }

    /// The panel's one-line message: the last install or removal, or the last
    /// refusal (`install refused: cannot_upgrade:wrong_type`). Empty after an
    /// opening or a close.
    #[func]
    fn upgrade_message(&self) -> GString {
        self.stepper
            .as_ref()
            .map_or_else(GString::new, |s| GString::from(s.upgrade_message()))
    }

    /// The open screen as a dictionary, empty without a screen: `selected`
    /// (the item the opening call named, -1 when none) and `hosts`, one
    /// dictionary per upgradeable item in the core's order (worn items first
    /// by member, then the packs): the item row of the inventory panel plus
    /// `equipped_by` (entity index of the wearer, -1 in a pack),
    /// `equipped_tag`, `equipped_name` (the wearer's name, empty when
    /// unknown), `benched_name` (the name of the benched companion who
    /// wears it, empty otherwise: ADR-0030 amendment 16), `slot_count` and
    /// `filled`.
    #[func]
    fn upgrade_screen_view(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let Some(view) = stepper.upgrade_screen_view() else {
            return out;
        };
        let mut hosts: Array<VarDictionary> = Array::new();
        for h in &view.hosts {
            let mut d = item_dict(stepper, &h.item);
            d.set("equipped_by", wearer_index(stepper, h.equipped_by));
            d.set(
                "equipped_tag",
                &wearer_tag(stepper, h.equipped_by).to_variant(),
            );
            d.set(
                "equipped_name",
                &wearer_name(stepper, h.equipped_by).to_variant(),
            );
            d.set(
                "benched_name",
                &benched_name(stepper, h.item.item).to_variant(),
            );
            d.set("slot_count", i64::from(h.slot_count));
            d.set("filled", i64::from(h.filled));
            hosts.push(&d);
        }
        out.set("selected", view.selected.map_or(-1, |i| i64::from(i.0)));
        // (v44, ADR-0065) The station and the two flags: `station` is "workbench" or "lab".
        out.set(
            "station",
            &GString::from(station_name(view.station)).to_variant(),
        );
        out.set("creation_disabled", view.creation_disabled);
        out.set("upgrade_disabled", view.upgrade_disabled);
        out.set("hosts", &hosts.to_variant());
        out
    }

    /// One item's upgrade slots as a dictionary, empty when the core has no
    /// such item: `item` (the item row), `equipped_by`, `equipped_tag`,
    /// `equipped_name`, `benched_name`,
    /// `slots` (one per slot, in index order: `slot`, `upgrade_type`, `colour`
    /// (a lightsaber's colour crystal slot: swapped, never emptied; its fits
    /// list the other colours even while it is filled),
    /// `installed` (empty, or `row`, `base_item`, `tag`, `name`,
    /// `description`, `icon`: the path of its icon PNG, empty when none) and
    /// `fits`, the pack items that fit, each an item row
    /// plus `row` and `activates`), and `gates` (the properties that wait for
    /// an upgrade: `row`, `active`, `property`, `subtype`, `cost_table`,
    /// `cost_value`, and `text`: the resolved name, empty when unknown).
    #[func]
    fn upgrade_item_view(&self, item: i64) -> VarDictionary {
        let mut out = VarDictionary::new();
        let (Some(stepper), Ok(item)) = (self.stepper.as_ref(), u32::try_from(item)) else {
            return out;
        };
        let Some(view) = stepper.upgrade_item_view(ItemId(item)) else {
            return out;
        };
        let mut slots: Array<VarDictionary> = Array::new();
        for s in &view.slots {
            let mut sd = VarDictionary::new();
            sd.set("slot", i64::from(s.slot));
            sd.set("upgrade_type", i64::from(s.upgrade_type));
            sd.set(
                "colour",
                matches!(s.kind, cotoroid_protocol::UpgradeSlotKind::Colour),
            );
            let mut installed = VarDictionary::new();
            if let Some(i) = &s.installed {
                installed.set("row", i64::from(i.row));
                installed.set("base_item", i64::from(i.base_item));
                // A colour crystal's row is a row of `upcrystals.2da`, not of the host's
                // installed list: its icon is the crystal template's.
                let icon = if matches!(s.kind, cotoroid_protocol::UpgradeSlotKind::Colour) {
                    stepper.colour_crystal_icon_resref(ItemId(item))
                } else {
                    stepper.installed_upgrade_icon_resref(ItemId(item), i.row)
                };
                installed.set("icon", &self.icon_file_path(icon.as_deref()).to_variant());
                installed.set("tag", &GString::from(i.tag.as_str()).to_variant());
                installed.set(
                    "name",
                    &GString::from(i.text.name.as_deref().unwrap_or("")).to_variant(),
                );
                installed.set(
                    "description",
                    &GString::from(i.text.description.as_deref().unwrap_or("")).to_variant(),
                );
            }
            sd.set("installed", &installed.to_variant());
            let mut fits: Array<VarDictionary> = Array::new();
            for c in &s.fits {
                let mut cd = item_dict(stepper, &c.item);
                cd.set("row", i64::from(c.row));
                cd.set("activates", c.activates);
                fits.push(&cd);
            }
            sd.set("fits", &fits.to_variant());
            slots.push(&sd);
        }
        let mut gates: Array<VarDictionary> = Array::new();
        for g in &view.gates {
            let mut gd = VarDictionary::new();
            gd.set("row", i64::from(g.row));
            gd.set("active", g.active);
            gd.set("property", i64::from(g.property));
            gd.set("subtype", i64::from(g.subtype));
            gd.set("cost_table", i64::from(g.cost_table));
            gd.set("cost_value", i64::from(g.cost_value));
            gd.set(
                "text",
                &GString::from(g.text.as_deref().unwrap_or("")).to_variant(),
            );
            gates.push(&gd);
        }
        out.set("item", &item_dict(stepper, &view.item).to_variant());
        out.set("equipped_by", wearer_index(stepper, view.equipped_by));
        out.set(
            "equipped_tag",
            &wearer_tag(stepper, view.equipped_by).to_variant(),
        );
        out.set(
            "equipped_name",
            &wearer_name(stepper, view.equipped_by).to_variant(),
        );
        out.set(
            "benched_name",
            &benched_name(stepper, ItemId(item)).to_variant(),
        );
        out.set("slots", &slots.to_variant());
        out.set("gates", &gates.to_variant());
        out
    }

    /// (ADR-0030 amendment 16) The figures of `host` as they would be with the
    /// pack item `upgrade` installed in `slot` (`upgrade` < 0: with the slot
    /// emptied), with the keys of `item_stats`; `ok` false when the bench
    /// would not take it (or for a colour slot).
    #[func]
    fn upgrade_preview_stats(&self, host: i64, slot: i64, upgrade: i64) -> VarDictionary {
        let (Some(s), Ok(host), Ok(slot)) = (
            self.stepper.as_ref(),
            u32::try_from(host),
            u8::try_from(slot),
        ) else {
            return not_ok();
        };
        let upgrade = u32::try_from(upgrade).ok().map(ItemId);
        s.upgrade_preview_card(ItemId(host), slot, upgrade)
            .map_or_else(not_ok, |c| card_dict(&c))
    }

    /// Queues `InstallUpgrade` of the pack item `upgrade` into slot `slot` of
    /// `host` for the leader. Returns the command's id, or -1 without a
    /// leader or with ids out of range. The core decides (message: last
    /// result).
    #[func]
    fn install_upgrade(&mut self, host: i64, slot: i64, upgrade: i64) -> i64 {
        let (Some(s), Ok(host), Ok(slot), Ok(upgrade)) = (
            self.stepper.as_mut(),
            u32::try_from(host),
            u8::try_from(slot),
            u32::try_from(upgrade),
        ) else {
            return -1;
        };
        command_id(s.install_upgrade(ItemId(host), slot, ItemId(upgrade)))
    }

    /// (v45) Queues `InstallUpgradeUnequipping`: the install the player
    /// confirmed after the core said the worn host would come off. Returns
    /// the command's id, or -1.
    #[func]
    fn install_upgrade_unequipping(&mut self, host: i64, slot: i64, upgrade: i64) -> i64 {
        let (Some(s), Ok(host), Ok(slot), Ok(upgrade)) = (
            self.stepper.as_mut(),
            u32::try_from(host),
            u8::try_from(slot),
            u32::try_from(upgrade),
        ) else {
            return -1;
        };
        command_id(s.install_upgrade_unequipping(ItemId(host), slot, ItemId(upgrade)))
    }

    /// Queues `RemoveUpgrade` of slot `slot` of `host` for the leader.
    /// Returns the command's id, or -1.
    #[func]
    fn remove_upgrade(&mut self, host: i64, slot: i64) -> i64 {
        let (Some(s), Ok(host), Ok(slot)) = (
            self.stepper.as_mut(),
            u32::try_from(host),
            u8::try_from(slot),
        ) else {
            return -1;
        };
        command_id(s.remove_upgrade(ItemId(host), slot))
    }

    /// Queues `CloseUpgradeScreen` for the leader. Returns the command's id,
    /// or -1 without a leader.
    #[func]
    fn close_upgrade_screen(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| command_id(s.close_upgrade_screen()))
    }

    /// Schedules `InstallUpgrade` of the leader at core tick `tick`
    /// (verification scripts). Returns the command's id, or -1.
    #[func]
    fn schedule_install_upgrade(&mut self, tick: i64, host: i64, slot: i64, upgrade: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(host), Ok(slot), Ok(upgrade)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            u32::try_from(host),
            u8::try_from(slot),
            u32::try_from(upgrade),
        ) else {
            return -1;
        };
        command_id(s.schedule_install_upgrade(tick, ItemId(host), slot, ItemId(upgrade)))
    }

    /// Schedules `RemoveUpgrade` of the leader at core tick `tick`. Returns
    /// the command's id, or -1.
    #[func]
    fn schedule_remove_upgrade(&mut self, tick: i64, host: i64, slot: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(host), Ok(slot)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            u32::try_from(host),
            u8::try_from(slot),
        ) else {
            return -1;
        };
        command_id(s.schedule_remove_upgrade(tick, ItemId(host), slot))
    }

    /// Schedules `CloseUpgradeScreen` of the leader at core tick `tick`.
    /// Returns the command's id, or -1.
    #[func]
    fn schedule_close_upgrade_screen(&mut self, tick: i64) -> i64 {
        let (Some(s), Ok(tick)) = (self.stepper.as_mut(), u64::try_from(tick)) else {
            return -1;
        };
        command_id(s.schedule_close_upgrade_screen(tick))
    }
}

fn not_ok() -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", false);
    d
}

/// The station as GDScript reads it: "lab" for the lab station, else "workbench".
fn station_name(station: cotoroid_protocol::CraftStation) -> &'static str {
    match station {
        cotoroid_protocol::CraftStation::LabStation => "lab",
        _ => "workbench",
    }
}

/// The pieces a station spends as GDScript reads them: "chemicals" or "components".
fn piece_name(piece: cotoroid_protocol::CraftPiece) -> &'static str {
    match piece {
        cotoroid_protocol::CraftPiece::Chemicals => "chemicals",
        cotoroid_protocol::CraftPiece::Components => "components",
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// (v44, ADR-0065) The item creation side of the open screen as a
    /// dictionary, empty when no screen is open or the game has no crafting
    /// (KotOR I): `station` ("workbench" or "lab"), `piece` ("components" or
    /// "chemicals"), `pieces` (the party's count), `confirm_cost_above`,
    /// `confirm_yield_above`, `crafter`, `creation_disabled`, `recipes` (in table order: `recipe`, `template`,
    /// `base_item`, `name`, `description`, `group`, `skill`, `skill_name`,
    /// `rank`, `cost`, `skill_met`, `affordable`, `template_known`,
    /// `needs_confirm`) and `breakdown` (the item row of the inventory panel
    /// plus `gives` and `needs_confirm`).
    #[func]
    fn craft_screen_view(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(stepper) = self.stepper.as_ref() else {
            return out;
        };
        let Some(view) = stepper.craft_screen_view() else {
            return out;
        };
        let mut recipes: Array<VarDictionary> = Array::new();
        for r in &view.recipes {
            let mut d = VarDictionary::new();
            d.set("recipe", i64::from(r.recipe));
            d.set("template", &GString::from(r.template.as_str()).to_variant());
            d.set("base_item", i64::from(r.base_item));
            d.set(
                "name",
                &GString::from(r.text.name.as_deref().unwrap_or("")).to_variant(),
            );
            d.set(
                "description",
                &GString::from(r.text.description.as_deref().unwrap_or("")).to_variant(),
            );
            d.set("group", i64::from(r.group));
            d.set("skill", i64::from(r.skill));
            d.set(
                "skill_name",
                &stepper
                    .skill_name(r.skill)
                    .map_or_else(GString::new, |n| GString::from(n.as_str()))
                    .to_variant(),
            );
            d.set("rank", i64::from(r.rank));
            d.set("cost", i64::from(r.cost));
            d.set("skill_met", r.skill_met);
            d.set("affordable", r.affordable);
            d.set("template_known", r.template_known);
            d.set("needs_confirm", r.needs_confirm);
            recipes.push(&d);
        }
        let mut breakdown: Array<VarDictionary> = Array::new();
        for b in &view.breakdown {
            let mut d = item_dict(stepper, &b.item);
            d.set("gives", i64::from(b.gives));
            d.set("needs_confirm", b.needs_confirm);
            breakdown.push(&d);
        }
        out.set(
            "station",
            &GString::from(station_name(view.station)).to_variant(),
        );
        out.set("piece", &GString::from(piece_name(view.piece)).to_variant());
        out.set("pieces", i64::from(view.pieces));
        out.set("confirm_cost_above", i64::from(view.confirm_cost_above));
        out.set("confirm_yield_above", i64::from(view.confirm_yield_above));
        out.set("creation_disabled", view.creation_disabled);
        out.set("recipes", &recipes.to_variant());
        out.set("breakdown", &breakdown.to_variant());
        out
    }

    /// (v44) The name of skill `row` as the talk table gives it, else the
    /// table's label; empty when the table has no such row.
    #[func]
    fn skill_name(&self, row: i64) -> GString {
        i32::try_from(row)
            .ok()
            .and_then(|r| self.stepper.as_ref()?.skill_name(r))
            .map_or_else(GString::new, |n| GString::from(n.as_str()))
    }

    /// (v44) Queues `CraftItem` of recipe `recipe` for the leader. Returns
    /// the command's id, or -1 without a leader or with a recipe out of
    /// range. The core decides (message: last result).
    #[func]
    fn craft_item(&mut self, recipe: i64) -> i64 {
        let (Some(s), Ok(recipe)) = (self.stepper.as_mut(), u16::try_from(recipe)) else {
            return -1;
        };
        command_id(s.craft_item(recipe))
    }

    /// (v44) Queues `BreakDownItem` of the pack item `item` for the leader.
    /// Returns the command's id, or -1.
    #[func]
    fn break_down_item(&mut self, item: i64) -> i64 {
        let (Some(s), Ok(item)) = (self.stepper.as_mut(), u32::try_from(item)) else {
            return -1;
        };
        command_id(s.break_down_item(ItemId(item)))
    }
}

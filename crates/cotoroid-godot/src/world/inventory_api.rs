// SPDX-License-Identifier: GPL-3.0-or-later

//! The item and module-change calls of `CotoroidWorld` (protocol v9,
//! ADR-0025 amendment 1; ADR-0023): the container and inventory panels read
//! these and send the take, take-all, equip and unequip commands; the scene
//! watches `module_serial()` and rebuilds itself when the core changed
//! module. Glue only: the stepper holds the logic
//! (`stepper/inventory.rs`) and the core validates every command.

use crate::stepper::OffHandState;
use cotoroid_core::items::slots;
use cotoroid_protocol::{EquippedView, ItemId, ItemView};
use godot::prelude::*;

use super::player_screens_api::{pack, unpack};
use super::{CotoroidWorld, saturating_i64};
use crate::session::read_cache_index;
use crate::stepper::Stepper;

/// A panel row for an item: `item`, `base_item`, `stack`, `tag`,
/// `equip_slots` (a bit mask over slot numbers), `usable`, and since protocol
/// v20 the core's item text: `name` and `description` (resolved through the
/// talk table; empty when the core has none), `identified`, and `name_ref` and
/// `description_ref` (the talk-table references, -1 when none), and
/// `charges`, the charges left (0 when the item carries none).
pub(super) fn item_dict(s: &Stepper, i: &ItemView) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("charges", i64::from(s.item_charges(i.item)));
    d.set("item", i64::from(i.item.0));
    d.set("base_item", i64::from(i.base_item));
    d.set("stack", i64::from(i.stack));
    d.set("tag", &GString::from(i.tag.as_str()).to_variant());
    d.set("equip_slots", i64::from(i.equip_slots));
    d.set("usable", i.usable);
    d.set("identified", i.text.identified);
    d.set(
        "name",
        &GString::from(i.text.name.as_deref().unwrap_or("")).to_variant(),
    );
    d.set(
        "description",
        &GString::from(i.text.description.as_deref().unwrap_or("")).to_variant(),
    );
    d.set("name_ref", i.text.name_ref.map_or(-1, i64::from));
    d.set(
        "description_ref",
        i.text.description_ref.map_or(-1, i64::from),
    );
    d
}

/// A panel row for an equipped item: the item row plus `slot` and
/// `slot_name`.
fn equipped_dict(s: &Stepper, e: &EquippedView) -> VarDictionary {
    let mut d = item_dict(s, &e.item);
    d.set("slot", i64::from(e.slot));
    d.set(
        "slot_name",
        &GString::from(slots::slot_name(e.slot).as_str()).to_variant(),
    );
    d
}

fn command_id<E>(r: Result<cotoroid_protocol::CommandId, E>) -> i64 {
    r.map_or(-1, |id| saturating_i64(id.0))
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The item notices since the last call, oldest first: `kind`
    /// (`received`, `lost`, `credits_received`, `credits_lost`,
    /// `received_many`, `lost_many`, `influence_gained`, `influence_lost`, `bonus_force_points_gained`, `bonus_force_points_lost`), `name` (the item's or companion's, empty for credits,
    /// the first names for a grouped line), `count` and `line`, the words the
    /// HUD shows ("Received: Medpac x2"). Taking them empties the queue; what
    /// piled up since the last call comes folded (`group_item_notices`).
    #[func]
    fn take_item_notices(&mut self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(s) = self.stepper.as_mut() else {
            return out;
        };
        let notices = s.take_item_notices();
        for mut n in notices {
            // A companion who is not in the module: their template names them.
            if let Some(name) = n.template.as_deref().and_then(|t| self.template_name(t)) {
                n.name = name;
            }
            let mut d = VarDictionary::new();
            d.set("kind", &GString::from(n.kind.word()).to_variant());
            d.set("name", &GString::from(n.name.as_str()).to_variant());
            d.set("count", i64::from(n.count));
            d.set("line", &GString::from(n.line().as_str()).to_variant());
            out.push(&d);
        }
        out
    }

    /// Counts the module changes the core made since the load (0 before the
    /// first). When it changes the scene rebuilds itself from the new
    /// module: the room, entity and overlay calls answer for the new
    /// module. Reading it also re-reads the asset cache index, so models
    /// converted for the new module are found by `model_path`.
    #[func]
    fn module_serial(&mut self) -> i64 {
        let serial = self.stepper.as_ref().map_or(0, |s| s.module_serial());
        if serial != self.models_serial {
            self.models_serial = serial;
            if let Some(dir) = self.cache_dir.clone() {
                match read_cache_index(&dir) {
                    Ok((dir, models)) => {
                        self.cache_dir = Some(dir);
                        self.models = models;
                    }
                    Err(e) => godot_warn!("CotoroidWorld: asset cache after a transition: {e}"),
                }
            }
        }
        saturating_i64(serial)
    }

    /// The name of the module the core is in (empty without a module).
    #[func]
    fn module_name(&self) -> GString {
        self.view()
            .map_or_else(GString::new, |v| GString::from(v.module.as_str()))
    }

    /// What using an item does to its user, for the item tooltip: `ok` and
    /// `lines` (one English line per effect, with its duration, e.g.
    /// "Dexterity +4 for 120 s"). `ok` is false when nothing applies (the
    /// item is not usable, is thrown at others, or the use is refused). The
    /// core runs the use on a clone of the world; nothing changes.
    #[func]
    fn item_effects(&self, item: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        let mut lines = Array::<GString>::new();
        if let (Some(s), Ok(item)) = (self.stepper.as_ref(), u32::try_from(item)) {
            for l in s.item_effects(ItemId(item)) {
                lines.push(&GString::from(l.as_str()));
            }
        }
        d.set("ok", !lines.is_empty());
        d.set("lines", &lines.to_variant());
        d
    }

    /// Moves when anything anyone holds changed (by any path: a script's
    /// stack change or destroy too, ADR-0025 amendment 17), the party's
    /// credits changed, a container opened or the module changed: a panel
    /// that shows items re-reads them when it moves.
    #[func]
    fn item_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.item_serial()))
    }

    /// Counts container openings (0 before the first): a panel shows itself
    /// when it changes.
    #[func]
    fn container_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .and_then(|s| s.container_shown())
            .map_or(0, |c| saturating_i64(c.serial))
    }

    /// Whether a container is shown (opened by an `Interact` and not
    /// closed).
    #[func]
    fn container_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.container_shown().is_some())
    }

    /// The entity index of the shown container (-1 when none).
    #[func]
    fn container_index(&self) -> i64 {
        let Some(stepper) = self.stepper.as_ref() else {
            return -1;
        };
        stepper
            .container_shown()
            .and_then(|c| stepper.index_of(c.container))
            .map_or(-1, |i| saturating_i64(i as u64))
    }

    /// The name of the shown container for its panel title: its own
    /// localized name (`LocName`, through the talk table), else empty (the
    /// panel then says what kind of thing it is). Never the tag.
    #[func]
    fn container_name(&self) -> GString {
        let Some(s) = self.stepper.as_ref() else {
            return GString::new();
        };
        s.container_shown()
            .and_then(|c| s.placeable_name(c.container))
            .map_or_else(GString::new, |n| GString::from(n.as_str()))
    }

    /// The localized name of placeable `i` (its `LocName`, through the talk
    /// table), else empty. Never the tag.
    #[func]
    fn placeable_display_name(&self, i: i64) -> GString {
        let Some(s) = self.stepper.as_ref() else {
            return GString::new();
        };
        usize::try_from(i)
            .ok()
            .and_then(|i| s.entity_id(i))
            .and_then(|id| s.placeable_name(id))
            .map_or_else(GString::new, |n| GString::from(n.as_str()))
    }

    /// What the shown container holds now, as rows (`item`, `base_item`,
    /// `stack`, `tag`, `equip_slots`).
    #[func]
    fn container_items(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(c) = s.container_shown()
        {
            for i in &c.items {
                out.push(&item_dict(s, i));
            }
        }
        out
    }

    /// Closes the container panel and the container (`CloseContainer`).
    #[func]
    fn close_container(&mut self) {
        if let Some(s) = self.stepper.as_mut() {
            let _ = s.close_container();
        }
    }

    /// Whether the inventory panel is open in the stepper.
    #[func]
    fn inventory_open(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::inventory_open)
    }

    /// Sets whether the inventory panel is open in the stepper.
    #[func]
    fn set_inventory_open(&mut self, open: bool) {
        if let Some(s) = self.stepper.as_mut() {
            s.set_inventory_open(open);
        }
    }

    /// Toggles whether the inventory panel is open in the stepper. Returns
    /// the new state.
    #[func]
    fn toggle_inventory(&mut self) -> bool {
        self.stepper.as_mut().is_some_and(Stepper::toggle_inventory)
    }

    /// The leader's pack, as rows (see `container_items`).
    #[func]
    fn inventory_items(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(leader) = s.leader()
        {
            for i in &s.inventory(leader) {
                out.push(&item_dict(s, i));
            }
        }
        out
    }

    /// The leader's equipment, as rows (the item row plus `slot` and
    /// `slot_name`), by slot.
    #[func]
    fn equipment_items(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref()
            && let Some(leader) = s.leader()
        {
            for e in &s.equipment(leader) {
                out.push(&equipped_dict(s, e));
            }
        }
        out
    }

    /// The party's shared pack (ADR-0027): the unworn items of every member as
    /// rows (see `container_items`) plus `two_handed` (the core's rule), `plot`, `upgrade` and `holder`, the packed handle of the
    /// member whose pack holds the item, in member order then arrival order.
    #[func]
    fn party_pack(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let Some(s) = self.stepper.as_ref() {
            for (holder, i) in &s.party_pack() {
                let mut d = item_dict(s, i);
                d.set("holder", pack(*holder));
                d.set("arrived", s.arrived(i.item));
                d.set("two_handed", s.uses_both_hands(i.item));
                d.set("plot", s.is_plot(i.item));
                d.set("upgrade", s.is_upgrade(i.item));
                out.push(&d);
            }
        }
        out
    }

    /// `actor`'s equipment (a packed handle from `party_members`), as
    /// `equipment_items` rows plus `two_handed`.
    #[func]
    fn member_equipment(&self, actor: i64) -> Array<VarDictionary> {
        let mut out = Array::new();
        if let (Some(s), Some(id)) = (self.stepper.as_ref(), unpack(actor)) {
            for e in &s.equipment(id) {
                let mut d = equipped_dict(s, e);
                d.set("two_handed", s.uses_both_hands(e.item.item));
                out.push(&d);
            }
        }
        out
    }

    /// Whether `item` would be a light off-hand weapon for `actor` (a packed
    /// handle): `light` (its `weaponsize` is below the wielder's size, so the
    /// main hand's two-weapon penalty eases by 2), `normal`, or `none` when it
    /// cannot go in an off hand.
    #[func]
    fn member_off_hand_weight(&self, actor: i64, item: i64) -> GString {
        let answer = match (self.stepper.as_ref(), unpack(actor), u32::try_from(item)) {
            (Some(s), Some(id), Ok(i)) => s.light_off_hand(id, ItemId(i)),
            _ => None,
        };
        GString::from(match answer {
            Some(true) => "light",
            Some(false) => "normal",
            None => "none",
        })
    }

    /// What `actor`'s left hand holds: `item`, `double` or `empty`.
    #[func]
    fn member_off_hand(&self, actor: i64) -> GString {
        let state = match (self.stepper.as_ref(), unpack(actor)) {
            (Some(s), Some(id)) => s.off_hand_of(id),
            _ => OffHandState::Empty,
        };
        GString::from(match state {
            OffHandState::Item => "item",
            OffHandState::DoubleWeapon => "double",
            OffHandState::Empty => "empty",
        })
    }

    /// The slots `item` may go in for `actor` (`Query::ItemOptions`): `ok`
    /// (false when the core does not know the pair), `slots` (rows of
    /// `slot`, `slot_name`, `legal`; the comparison integer is not
    /// exposed: the screen shows no verdicts yet), `usable` and `stack`.
    #[func]
    fn item_options(&self, actor: i64, item: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("ok", false);
        let (Some(s), Some(id), Ok(item)) =
            (self.stepper.as_ref(), unpack(actor), u32::try_from(item))
        else {
            return d;
        };
        let Some(o) = s.item_options(id, ItemId(item)) else {
            return d;
        };
        d.set("ok", true);
        let mut rows = Array::<VarDictionary>::new();
        for e in &o.equipment {
            let mut r = VarDictionary::new();
            r.set("slot", i64::from(e.slot));
            r.set(
                "slot_name",
                &GString::from(slots::slot_name(e.slot).as_str()).to_variant(),
            );
            r.set("legal", e.legal);
            rows.push(&r);
        }
        d.set("slots", &rows.to_variant());
        d.set("usable", o.activation_power.is_some());
        d.set("stack", i64::from(o.stack_size));
        d
    }

    /// The names of the Force powers `actor` knows that a body item of
    /// `base_item` would block when worn (ADR-0028 amendment 9); empty for
    /// robes, clothes and anything that is not armour.
    #[func]
    fn powers_blocked_by_armour(&self, actor: i64, base_item: i64) -> PackedStringArray {
        let (Some(s), Some(id), Ok(base)) = (
            self.stepper.as_ref(),
            unpack(actor),
            i32::try_from(base_item),
        ) else {
            return PackedStringArray::new();
        };
        s.powers_blocked_by_armour(id, base)
            .iter()
            .map(|n| GString::from(n.as_str()))
            .collect()
    }

    /// Queues `Equip` of `item` in `slot` for `actor` (a party member). Returns
    /// the command's id, or -1 for a malformed argument.
    #[func]
    fn equip_for(&mut self, actor: i64, item: i64, slot: i64) -> i64 {
        let (Some(s), Some(id), Ok(item), Ok(slot)) = (
            self.stepper.as_mut(),
            unpack(actor),
            u32::try_from(item),
            u8::try_from(slot),
        ) else {
            return -1;
        };
        saturating_i64(s.equip_for(id, ItemId(item), slot).0)
    }

    /// Queues `Unequip` of `item` for `actor` (a party member). Returns the
    /// command's id, or -1.
    #[func]
    fn unequip_for(&mut self, actor: i64, item: i64) -> i64 {
        let (Some(s), Some(id), Ok(item)) =
            (self.stepper.as_mut(), unpack(actor), u32::try_from(item))
        else {
            return -1;
        };
        saturating_i64(s.unequip_for(id, ItemId(item)).0)
    }

    /// Queues `TakeItem` of the shown container's item `item` for the
    /// leader. Returns the command's id, or -1 when no container is shown.
    /// The core decides (range, lock, possession).
    #[func]
    fn take_item(&mut self, item: i64) -> i64 {
        let (Some(s), Ok(item)) = (self.stepper.as_mut(), u32::try_from(item)) else {
            return -1;
        };
        command_id(s.take_item(ItemId(item)))
    }

    /// Queues `PutItem` of the party pack's item `item` into the shown
    /// container for the leader (v33, ADR-0045). Returns the command's id,
    /// or -1 when no container is shown. The core decides (range, plot).
    #[func]
    fn put_item(&mut self, item: i64) -> i64 {
        let (Some(s), Ok(item)) = (self.stepper.as_mut(), u32::try_from(item)) else {
            return -1;
        };
        command_id(s.put_item(ItemId(item)))
    }

    /// The figures of an item for the item screens (read-only; the core's
    /// numbers, nothing decided here): `ok`, `kind` (`weapon`, `armour` or
    /// `item`), for a weapon `dice_count`, `dice_sides`, `damage_type` (text),
    /// `damage_min`, `damage_max`, `damage_avg` (the dice plus the damage the
    /// properties add, whose dice are the text `damage_bonus_dice`), `crit_from`, `crit_multiplier`, `ranged`; for armour
    /// `base_defence`, `dex_cap` (-1: none) and `defence` (base plus the
    /// properties'); `attack_bonus`, `damage_bonus`, `defence_bonus` from the
    /// properties, `properties` (one line of text each) and `property_signs`
    /// (one int per line: 1 a higher number is better, -1 a penalty where a
    /// higher number is worse, 0 unknown), so a screen compares lines without
    /// reading the wording.
    #[func]
    fn item_stats(&self, item: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("ok", false);
        let (Some(s), Ok(item)) = (self.stepper.as_ref(), u32::try_from(item)) else {
            return d;
        };
        let Some(c) = s.item_card(ItemId(item)) else {
            return d;
        };
        card_dict(&c)
    }

    /// The whole damage of a weapon in `slot` of `actor` (read-only; the
    /// core's numbers): the weapon, its properties and what the wielder adds.
    /// `ok`, `min`, `max`, `avg`, `crit_min`, `crit_max` and `wielder`, the
    /// wielder's share as text ("Strength +3, specialisation +2"; empty for
    /// nothing). `ok` false for an item that is not a weapon.
    #[func]
    fn weapon_total(&self, actor: i64, item: i64, slot: i64) -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("ok", false);
        let (Some(s), Some(actor), Ok(item), Ok(slot)) = (
            self.stepper.as_ref(),
            unpack(actor),
            u32::try_from(item),
            u8::try_from(slot),
        ) else {
            return d;
        };
        let Some(t) = s.weapon_total(actor, ItemId(item), slot) else {
            return d;
        };
        let (min, max) = (i64::from(t.damage.0), i64::from(t.damage.1));
        d.set("ok", true);
        d.set("min", min);
        d.set("max", max);
        d.set("avg", (min + max) as f64 / 2.0);
        d.set("crit_min", i64::from(t.critical.0));
        d.set("crit_max", i64::from(t.critical.1));
        d.set(
            "wielder",
            &GString::from(wielder_text(&t).as_str()).to_variant(),
        );
        d
    }

    /// Queues `TakeAll` of the shown container. Returns the command's id,
    /// or -1.
    #[func]
    fn take_all(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| command_id(s.take_all()))
    }

    /// Queues `Equip` of `item` in `slot` for the leader. Returns the
    /// command's id, or -1 without a leader.
    #[func]
    fn equip_item(&mut self, item: i64, slot: i64) -> i64 {
        let (Some(s), Ok(item), Ok(slot)) = (
            self.stepper.as_mut(),
            u32::try_from(item),
            u8::try_from(slot),
        ) else {
            return -1;
        };
        command_id(s.equip(ItemId(item), slot))
    }

    /// Queues `Unequip` of `item` for the leader. Returns the command's id,
    /// or -1.
    #[func]
    fn unequip_item(&mut self, item: i64) -> i64 {
        let (Some(s), Ok(item)) = (self.stepper.as_mut(), u32::try_from(item)) else {
            return -1;
        };
        command_id(s.unequip(ItemId(item)))
    }

    /// Schedules a `TakeItem` (`item` 0 or more) or `TakeAll` (`item` below
    /// 0) of the leader from entity `container_index` at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --take TICK:#INDEX[:ITEM|all]`). Returns the command's id, or -1.
    #[func]
    fn schedule_take(&mut self, tick: i64, container_index: i64, item: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(index)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            usize::try_from(container_index),
        ) else {
            return -1;
        };
        let item = u32::try_from(item).ok().map(ItemId);
        command_id(s.schedule_take(tick, index, item))
    }

    /// Schedules an `Equip` of the leader at core tick `tick` (same meaning
    /// as `cotoroid-cli module run --equip TICK:ITEM:SLOT`). Returns the
    /// command's id, or -1.
    #[func]
    fn schedule_equip(&mut self, tick: i64, item: i64, slot: i64) -> i64 {
        let (Some(s), Ok(tick), Ok(item), Ok(slot)) = (
            self.stepper.as_mut(),
            u64::try_from(tick),
            u32::try_from(item),
            u8::try_from(slot),
        ) else {
            return -1;
        };
        command_id(s.schedule_equip(tick, ItemId(item), slot))
    }

    /// The name of an inventory slot (`body`, `rightweapon`, ...).
    #[func]
    fn slot_name(&self, slot: i64) -> GString {
        u8::try_from(slot).map_or_else(
            |_| GString::new(),
            |s| GString::from(slots::slot_name(s).as_str()),
        )
    }
}

/// What the wielder adds to a weapon's damage, as one line.
fn wielder_text(t: &cotoroid_core::items::weapon_total::WeaponTotal) -> String {
    use cotoroid_protocol::ModifierSource;
    let mut parts: Vec<String> = t
        .wielder
        .iter()
        .map(|m| {
            let name = match m.source {
                ModifierSource::Strength => "Strength",
                ModifierSource::Feat => "specialisation",
                ModifierSource::AttackMode => "form",
                _ => "effects",
            };
            format!("{name} {:+}", m.value)
        })
        .collect();
    parts.extend(
        t.wielder_dice
            .iter()
            .map(|(n, sides)| format!("mastery +{n}d{sides}")),
    );
    parts.join(", ")
}

/// The names of the `DAMAGE_TYPE_*` bits of a base item's `damageflags`, joined
/// with `/`; empty without flags.
pub(crate) fn damage_type_text(flags: Option<i64>) -> &'static str {
    // The common single types and pairs; the mask is the engine's constants.
    match flags.unwrap_or(0) {
        0 => "",
        1 => "Bludgeoning",
        2 => "Piercing",
        3 => "Bludgeoning/Piercing",
        4 => "Slashing",
        5 => "Bludgeoning/Slashing",
        6 => "Piercing/Slashing",
        7 => "Physical",
        8 => "Universal",
        16 => "Acid",
        32 => "Cold",
        64 => "Light side",
        128 => "Electrical",
        256 => "Fire",
        512 => "Dark side",
        1024 => "Sonic",
        2048 => "Ion",
        4096 => "Blaster",
        _ => "Mixed",
    }
}

/// The figures of a card as the item screens read them (`item_stats`; the
/// upgrade bench's preview uses the same keys).
pub(super) fn card_dict(c: &cotoroid_core::items::card::ItemCard) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("ok", true);
    d.set("attack_bonus", i64::from(c.attack_bonus));
    d.set("damage_bonus", i64::from(c.damage_bonus));
    let bonus_dice: Vec<String> = c
        .damage_dice
        .iter()
        .map(|(n, sides)| format!("{n}d{sides}"))
        .collect();
    d.set(
        "damage_bonus_dice",
        &GString::from(bonus_dice.join(" +").as_str()).to_variant(),
    );
    d.set("defence_bonus", i64::from(c.defence_bonus));
    let mut lines = Array::<GString>::new();
    for p in &c.properties {
        lines.push(&GString::from(p.as_str()));
    }
    d.set("properties", &lines.to_variant());
    let mut signs = Array::<i64>::new();
    for s in &c.property_signs {
        signs.push(i64::from(*s));
    }
    d.set("property_signs", &signs.to_variant());
    d.set("ranged", c.ranged);
    if let Some((n, sides)) = c.dice {
        let bonus = i64::from(c.damage_bonus);
        let (extra_min, extra_max) = c.damage_dice.iter().fold((0, 0), |(lo, hi), (n, s)| {
            let n = i64::from(*n);
            (lo + n, hi + n * i64::from(*s))
        });
        let (n, sides) = (i64::from(n), i64::from(sides));
        d.set("kind", &GString::from("weapon").to_variant());
        d.set("dice_count", n);
        d.set("dice_sides", sides);
        d.set(
            "damage_type",
            &GString::from(damage_type_text(c.damage_flags)).to_variant(),
        );
        let (min, max) = (n + extra_min + bonus, n * sides + extra_max + bonus);
        d.set("damage_min", min);
        d.set("damage_max", max);
        d.set("damage_avg", (min + max) as f64 / 2.0);
        d.set("crit_from", i64::from(c.crit_from.unwrap_or(20)));
        d.set("crit_multiplier", i64::from(c.crit_multiplier.unwrap_or(2)));
    } else if let Some(ac) = c.base_defence {
        d.set("kind", &GString::from("armour").to_variant());
        d.set("base_defence", i64::from(ac));
        d.set("dex_cap", c.dex_cap.map_or(-1, i64::from));
        d.set("defence", i64::from(ac) + i64::from(c.defence_bonus));
    } else {
        d.set("kind", &GString::from("item").to_variant());
    }
    d
}

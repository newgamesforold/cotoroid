// SPDX-License-Identifier: GPL-3.0-or-later

//! Upgrade slots, installing and removing, and the workbench screen
//! (ADR-0030 amendment 5, `specs/items.md` section 16).
//!
//! # The model in one place
//!
//! * **The table.** `upgrade.2da` lists the upgrade items: a row has a
//!   `template` (the item template) and an `upgradetype`. The row number is
//!   the upgrade's identity: an item property whose `UpgradeType` is `N`
//!   acts only while the upgrade of row `N` is installed in the item
//!   ([`crate::items::properties`]).
//! * **KotOR II** (ADR-0030 amendment 25): an upgrade brings the properties
//!   of its own template to the item it is in, and a property of the item that
//!   waits for a row never acts ([`World::live_props`]).
//! * **Slots.** `baseitems.2da` and the UTI hold no slot column, so an
//!   item's slots are read from its own gated properties: one slot
//!   for each distinct `upgradetype` among the rows its properties wait
//!   for, in ascending type. The slot index is the position in that list.
//!   A lightsaber (bases 8, 9, 10) has **two** slots of each such type: the
//!   two power-crystal slots beside its colour crystal (ADR-0030 amendment
//!   12). Slots of one type fill in row order, and one row is held
//!   at most once (the original save's `Upgrades` field is one bit a row).
//! * **Installing** moves one unit of an upgrade item from a party pack into
//!   the slot (the item is kept inside the host, saved with it); **removing**
//!   puts it back into the leader's pack. The host may be in a pack or
//!   worn; a worn host has its property grant rebuilt.
//! * **The screen.** `ShowUpgradeScreen` asks for a modal screen
//!   ([`PlayContext::UpgradeScreen`]) that opens in the first tick whose
//!   context is the world. The commands act only while it is open.
//!
//! Nothing here names an item, tag or resref of the game, draws a random
//! number, reads a clock or iterates a hash container.

use std::collections::BTreeSet;

use cotoroid_formats::gff::Struct;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, CraftStation, EntityId, InstalledUpgradeView, ItemId, PlayContext,
    RejectReason, SteerStopReason, UpgradeCandidateView, UpgradeGateView, UpgradeHostView,
    UpgradeItemView, UpgradeRefusal, UpgradeScreenView, UpgradeSlotKind, UpgradeSlotView,
};
use serde::{Deserialize, Serialize};

use super::ops::Arrival;
use super::{Item, ItemLocation};
use crate::use_actions::ItemProp;
use crate::world::World;

/// One row of `upgrade.2da`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeRow {
    /// `template`, lowercase: the upgrade item's template.
    pub template: String,
    /// `upgradetype`.
    pub upgrade_type: u8,
}

/// The three hilt families of a lightsaber, the columns of `upcrystals.2da`
/// (`shortmdlvar`, `longmdlvar`, `doublemdlvar`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hilt {
    Short,
    Long,
    Double,
}

impl Hilt {
    const fn index(self) -> usize {
        match self {
            Self::Short => 0,
            Self::Long => 1,
            Self::Double => 2,
        }
    }
}

/// (ADR-0030 amendment 14) One row of `upcrystals.2da`: a
/// colour crystal and the lightsaber template each hilt family becomes when
/// the crystal is fitted. The colour crystals are not rows of `upgrade.2da`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColourRow {
    /// `template`, lowercase: the colour crystal item.
    pub crystal: String,
    /// The saber template per hilt (short, long, double), lowercase; blank
    /// where the table has none.
    pub hilts: [String; 3],
    /// The `ModelVariation` of each of those templates (0 when unread).
    #[serde(default)]
    pub variations: [u8; 3],
}

/// The rows of `upgrade.2da` and `upcrystals.2da` (static data, saved with
/// the base item table).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeTable {
    rows: Vec<UpgradeRow>,
    /// (ADR-0030 amendment 14) The colour crystals; left out while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    colours: Vec<ColourRow>,
}

impl UpgradeTable {
    /// Reads the table; a row without a usable `template` or `upgradetype`
    /// is kept as an unusable row (so row numbers stay the file's).
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let rows = (0..table.row_count())
            .map(|row| {
                let cell = |c: &str| {
                    table
                        .cell_by_name(row, c)
                        .map(str::trim)
                        .filter(|v| !v.is_empty() && *v != "****")
                };
                UpgradeRow {
                    template: cell("template")
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default(),
                    upgrade_type: cell("upgradetype")
                        .and_then(|v| v.parse::<u8>().ok())
                        .unwrap_or(u8::MAX),
                }
            })
            .collect();
        Self {
            rows,
            colours: Vec::new(),
        }
    }

    /// Builds a table from rows (tests and tools).
    #[must_use]
    pub fn from_rows(rows: Vec<UpgradeRow>) -> Self {
        Self {
            rows,
            colours: Vec::new(),
        }
    }

    /// Reads `upcrystals.2da` (columns `template`, `shortmdlvar`,
    /// `longmdlvar`, `doublemdlvar`); `variation_of` gives the
    /// `ModelVariation` of a saber template (module load reads it from the
    /// template). A row without a crystal is dropped.
    #[must_use]
    pub fn colours_from_twoda(
        table: &TwoDa,
        variation_of: &mut dyn FnMut(&str) -> Option<u8>,
    ) -> Vec<ColourRow> {
        let mut out = Vec::new();
        for row in 0..table.row_count() {
            let cell = |c: &str| {
                table
                    .cell_by_name(row, c)
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && *v != "****")
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default()
            };
            let crystal = cell("template");
            if crystal.is_empty() {
                continue;
            }
            let hilts = [
                cell("shortmdlvar"),
                cell("longmdlvar"),
                cell("doublemdlvar"),
            ];
            let variations = [0, 1, 2].map(|i| {
                if hilts[i].is_empty() {
                    0
                } else {
                    variation_of(&hilts[i]).unwrap_or(0)
                }
            });
            out.push(ColourRow {
                crystal,
                hilts,
                variations,
            });
        }
        out
    }

    /// Installs the colour crystals (module load, tests).
    pub fn set_colours(&mut self, colours: Vec<ColourRow>) {
        self.colours = colours;
    }

    /// The colour crystals, by `upcrystals.2da` row.
    #[must_use]
    pub fn colours(&self) -> &[ColourRow] {
        &self.colours
    }

    /// The `upcrystals.2da` row of a colour crystal template (lowercase).
    #[must_use]
    pub(crate) fn colour_of_crystal(&self, template: &str) -> Option<u16> {
        self.colours
            .iter()
            .position(|c| c.crystal == template)
            .and_then(|i| u16::try_from(i).ok())
    }

    /// The `upcrystals.2da` row whose saber of `hilt` is `template`.
    #[must_use]
    pub(crate) fn colour_of_saber(&self, hilt: Hilt, template: &str) -> Option<u16> {
        self.colours
            .iter()
            .position(|c| !template.is_empty() && c.hilts[hilt.index()] == template)
            .and_then(|i| u16::try_from(i).ok())
    }

    /// Whether the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.colours.is_empty()
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// A row.
    #[must_use]
    pub fn get(&self, row: u16) -> Option<&UpgradeRow> {
        self.rows.get(usize::from(row))
    }

    /// The upgrade type of a row; `None` for a row the table lacks or one
    /// without a type.
    #[must_use]
    pub fn type_of(&self, row: u16) -> Option<u8> {
        self.get(row)
            .map(|r| r.upgrade_type)
            .filter(|t| *t != u8::MAX)
    }

    /// The first row whose template is `template` (lowercase).
    #[must_use]
    pub fn row_of_template(&self, template: &str) -> Option<u16> {
        self.rows
            .iter()
            .position(|r| !r.template.is_empty() && r.template == template)
            .and_then(|i| u16::try_from(i).ok())
    }
}

/// The slots a lightsaber has for each upgrade type it takes: the
/// two power-crystal slots (the guides: one colour crystal and two that
/// change the blade; the colour crystals are not rows of `upgrade.2da`).
const LIGHTSABER_SLOTS_PER_TYPE: usize = 2;

/// The saber bases by script constant name, with the
/// fallback row and the hilt column of `upcrystals.2da` each uses.
const LIGHTSABER_HILTS: [(&str, i32, Hilt); 3] = [
    ("BASE_ITEM_LIGHTSABER", 8, Hilt::Long),
    ("BASE_ITEM_DOUBLE_BLADED_LIGHTSABER", 9, Hilt::Double),
    ("BASE_ITEM_SHORT_LIGHTSABER", 10, Hilt::Short),
];

/// One slot of an item at the workbench.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// An upgrade slot of that `upgradetype`.
    Type(u8),
    /// (ADR-0030 amendment 14) A lightsaber's colour crystal.
    Colour,
}

/// An upgrade held in a slot of an item. The upgrade item itself is kept, so
/// removing it gives back the same item (saved with the host).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledUpgrade {
    /// The row of `upgrade.2da`.
    pub row: u16,
    /// The upgrade item (one unit).
    pub item: Box<Item>,
}

/// The most upgrade flags an `Upgrades` mask holds.
const UPGRADE_MASK_BITS: u16 = 32;

/// The upgrades an original save item holds: bit `n` of its unsigned
/// `Upgrades` field is the installed upgrade of row `n` (the row a gated
/// property's `UpgradeType` names), so the properties that wait for it are
/// active. The upgrade items themselves are not in the save; each is a
/// placeholder ([`name_installed`] gives it its template where the table
/// knows one). A value that is not an unsigned 32-bit integer gives none.
#[must_use]
pub(crate) fn installed_from_mask(
    mask: Option<i128>,
    location: ItemLocation,
) -> Vec<InstalledUpgrade> {
    let Some(mask) = mask.and_then(|m| u32::try_from(m).ok()) else {
        return Vec::new();
    };
    (0..UPGRADE_MASK_BITS)
        .filter(|n| mask & (1u32 << n) != 0)
        .map(|row| placeholder(row, Vec::new(), location))
        .collect()
}

/// An upgrade an original save names by its row only.
fn placeholder(row: u16, props: Vec<ItemProp>, location: ItemLocation) -> InstalledUpgrade {
    InstalledUpgrade {
        row,
        item: Box::new(Item {
            template: None,
            tag: String::new(),
            base_item: -1,
            stack_size: 1,
            charges: 0,
            plot: false,
            identified: true,
            stolen: false,
            droppable: true,
            non_equippable: false,
            properties: u32::try_from(props.len()).unwrap_or(u32::MAX),
            props,
            model_variation: 1,
            texture_variation: 0,
            value: 0,
            text: None,
            upgrades: Vec::new(),
            arrived: 0,
            location,
        }),
    }
}

/// The upgrades an original save item holds: KotOR I's `Upgrades` mask
/// ([`installed_from_mask`]) and KotOR II's six slots (ADR-0030 amendment 25;
/// its mask is always 0).
#[must_use]
pub(crate) fn installed_in_save(fields: &Struct, location: ItemLocation) -> Vec<InstalledUpgrade> {
    let mut out = installed_from_mask(fields.get_integer("Upgrades"), location);
    for (row, props) in crate::use_actions::decode_saved_upgrades(fields) {
        if !out.iter().any(|u| u.row == row) {
            out.push(placeholder(row, props, location));
        }
    }
    out
}

/// Gives the placeholder upgrades of an imported item the template of their
/// row in `upgrade.2da` and, through `base_of`, that template's base item;
/// then orders them by slot type as an install does.
pub(crate) fn name_installed(
    upgrades: &mut [InstalledUpgrade],
    table: &UpgradeTable,
    base_of: &dyn Fn(&str) -> Option<i32>,
) {
    for u in upgrades.iter_mut() {
        if u.item.template.is_some() {
            continue;
        }
        if let Some(row) = table.get(u.row).filter(|r| !r.template.is_empty()) {
            u.item.template = Some(row.template.clone());
            if let Some(base) = base_of(&row.template) {
                u.item.base_item = base;
            }
        }
    }
    upgrades.sort_by_key(|u| (table.type_of(u.row).unwrap_or(u8::MAX), u.row));
}

/// The upgrade screen, when one is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeScreenState {
    /// The item the call named.
    pub selected: Option<ItemId>,
    /// Whether the screen is open (false: waiting for the world context).
    pub open: bool,
    /// (ADR-0065) The station: the workbench, or the lab station
    /// (`ShowChemicalUpgradeScreen`).
    pub station: CraftStation,
    /// (ADR-0065) `nDisableItemCreation`. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub creation_disabled: bool,
    /// (ADR-0065) `nDisableUpgrade` (always set at the lab station). Left out
    /// when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub upgrade_disabled: bool,
    /// (v45) `sOverride2DA`: the workbench table the call
    /// named (lowercase). Left out when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub override_table: Option<String>,
    /// (v45) `oCharacter`, stored with the screen. Left out
    /// when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<EntityId>,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(v: &bool) -> bool {
    !*v
}

/// What a screen request asks for besides the item to show first
/// (ADR-0065): the station and the two disable flags of KotOR II's
/// `ShowUpgradeScreen`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenMode {
    /// The station.
    pub station: CraftStation,
    /// Item creation and breakdown are off.
    pub creation_disabled: bool,
    /// Upgrading is off.
    pub upgrade_disabled: bool,
    /// `sOverride2DA`, lowercase, when the call named one.
    pub override_table: Option<String>,
    /// `oCharacter`.
    pub character: Option<EntityId>,
}

/// A stable name of a refusal (counters, the CLI).
#[must_use]
pub const fn refusal_name(r: UpgradeRefusal) -> &'static str {
    match r {
        UpgradeRefusal::NoSuchItem => "no_such_item",
        UpgradeRefusal::NotPossessed => "not_possessed",
        UpgradeRefusal::NoSlots => "no_slots",
        UpgradeRefusal::NoSuchSlot => "no_such_slot",
        UpgradeRefusal::NotAnUpgrade => "not_an_upgrade",
        UpgradeRefusal::WrongType => "wrong_type",
        UpgradeRefusal::SlotFilled => "slot_filled",
        UpgradeRefusal::SlotEmpty => "slot_empty",
        UpgradeRefusal::AlreadyInstalled => "already_installed",
        UpgradeRefusal::CannotEmpty => "cannot_empty",
        UpgradeRefusal::UpgradesDisabled => "upgrades_disabled",
        UpgradeRefusal::LevelTooHigh => "level_too_high",
        UpgradeRefusal::WouldUnequip => "would_unequip",
        _ => "other",
    }
}

/// Whether `body` is one of the three upgrade commands.
#[must_use]
pub(crate) fn is_upgrade_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::InstallUpgrade { .. }
            | CoreCommand::InstallUpgradeUnequipping { .. }
            | CoreCommand::RemoveUpgrade { .. }
            | CoreCommand::CloseUpgradeScreen { .. }
    )
}

/// Whether an item is worn (a benched companion's pack is the party's, so
/// only what they wear stays with them).
fn is_worn(item: &Item) -> bool {
    matches!(item.location, ItemLocation::Equipped { .. })
}

fn refuse(r: UpgradeRefusal) -> RejectReason {
    RejectReason::CannotUpgrade(r)
}

impl World {
    /// (ADR-0030 amendment 25) Whether an upgrade brings its own properties to
    /// the item it is in (KotOR II), or turns on those of the item that wait
    /// for its row (KotOR I).
    pub(crate) fn upgrades_carry_properties(&self) -> bool {
        self.game.traits().upgrades_carry_properties
    }

    /// The properties of `item` that act now. KotOR I: its own, less those
    /// whose upgrade is not installed. KotOR II: its own that wait for no
    /// upgrade, then those of each installed upgrade; one that waits for a row
    /// never acts (388 original saves: every upgrade's properties are copied
    /// to the item, and the `Upgrades` mask is always 0).
    pub(crate) fn live_props(&self, item: &Item) -> Vec<ItemProp> {
        if self.upgrades_carry_properties() {
            return self
                .carried_props(item)
                .filter(|p| p.upgrade.is_none())
                .copied()
                .collect();
        }
        item.props
            .iter()
            .filter(|p| {
                p.upgrade
                    .is_none_or(|row| item.upgrades.iter().any(|u| i32::from(u.row) == row))
            })
            .copied()
            .collect()
    }

    /// Every property `item` lists, acting or not: its own and, where upgrades
    /// bring theirs (KotOR II), those of the installed ones.
    pub(crate) fn carried_props<'a>(
        &self,
        item: &'a Item,
    ) -> impl Iterator<Item = &'a ItemProp> + use<'a> {
        let carry = self.upgrades_carry_properties();
        let held = item.upgrades.iter().filter(move |_| carry);
        item.props
            .iter()
            .chain(held.flat_map(|u| u.item.props.iter()))
    }

    fn count_upgrade(&mut self, key: String) {
        *self.items.stats.unmodelled.entry(key).or_insert(0) += 1;
    }

    /// The row of `upgrade.2da` an item is the upgrade of (by template).
    fn upgrade_row_of(&self, item: &Item) -> Option<u16> {
        let template = item.template.as_deref()?;
        self.items.stat.table.upgrades().row_of_template(template)
    }

    /// The `UpgradeLevel` of an item's template; `None`
    /// when the item has no template the world knows.
    fn upgrade_level_of(&self, item: &Item) -> Option<i128> {
        let uti = self.items.stat.templates.get(item.template.as_deref()?)?;
        Some(uti.fields.get_integer("UpgradeLevel").unwrap_or(0))
    }

    /// The slot types a game with upgrade categories gives
    /// an item: its category's, when its `UpgradeLevel` is above 0; those of
    /// upgrades it holds beyond them come after. `None` for a game without
    /// categories (KotOR I reads the item's own gated properties).
    fn category_slot_types(&self, item: &Item) -> Option<Vec<u8>> {
        let cats = self.game.traits().upgrade_categories;
        if cats.is_empty() {
            return None;
        }
        let table = self.items.stat.table.upgrades();
        let mut out: Vec<u8> = self
            .items
            .stat
            .table
            .get(item.base_item)
            .and_then(|r| r.item_type)
            .and_then(|t| cats.iter().find(|c| c.item_types.contains(&t)))
            .filter(|_| self.upgrade_level_of(item).is_none_or(|l| l > 0))
            .map(|c| c.slot_types.to_vec())
            .unwrap_or_default();
        for t in self.upgrade_types_of(item) {
            let held = item
                .upgrades
                .iter()
                .filter(|u| table.type_of(u.row) == Some(t))
                .count();
            let have = out.iter().filter(|x| **x == t).count();
            out.extend(std::iter::repeat_n(t, held.saturating_sub(have)));
        }
        out.sort_unstable();
        Some(out)
    }

    /// `InstallUpgrade` needs the upgrade's `UpgradeLevel` not
    /// above the host's (games with upgrade categories only; an unknown level
    /// passes).
    fn check_upgrade_level(&self, host: ItemId, upgrade: ItemId) -> Result<(), RejectReason> {
        if self.game.traits().upgrade_categories.is_empty() {
            return Ok(());
        }
        let (Some(h), Some(u)) = (self.items.store.get(host), self.items.store.get(upgrade)) else {
            return Ok(());
        };
        match (self.upgrade_level_of(u), self.upgrade_level_of(h)) {
            (Some(up), Some(base)) if up > base => Err(refuse(UpgradeRefusal::LevelTooHigh)),
            _ => Ok(()),
        }
    }

    /// Whether installing upgrade row `row` into the worn
    /// `host` adds a limit its wearer fails (a feat, class, race or
    /// alignment limit), so the host would come off. `false` for a host that
    /// is not worn, a game without upgrade categories, and a host the wearer
    /// could not use already.
    fn install_would_unequip(
        &self,
        host: ItemId,
        upgrade: ItemId,
        row: u16,
    ) -> Result<bool, RejectReason> {
        if self.game.traits().upgrade_categories.is_empty() {
            return Ok(false);
        }
        let Some(h) = self.items.store.get(host) else {
            return Ok(false);
        };
        let ItemLocation::Equipped { owner, .. } = h.location else {
            return Ok(false);
        };
        if !self.control.in_party(owner) {
            return Ok(false);
        }
        let Some(sheet) = self.sheet(owner) else {
            return Ok(false);
        };
        let Some(up) = self.items.store.get(upgrade) else {
            return Ok(false);
        };
        let before = self
            .check_limitations(owner, sheet, &self.live_props(h))
            .is_ok();
        let mut fitted = h.clone();
        fitted.upgrades.push(InstalledUpgrade {
            row,
            item: Box::new(up.clone()),
        });
        let after = self
            .check_limitations(owner, sheet, &self.live_props(&fitted))
            .is_ok();
        Ok(before && !after)
    }

    /// The upgrade-type slots of an item, one entry per slot: the types of
    /// the rows its properties wait for and of the upgrades it holds,
    /// ascending, each once; a lightsaber's each twice, and
    /// never fewer than the upgrades of that type it holds.
    fn upgrade_slot_types(&self, item: &Item) -> Vec<u8> {
        if let Some(types) = self.category_slot_types(item) {
            return types;
        }
        let table = self.items.stat.table.upgrades();
        let per_type = if self.is_lightsaber_base(item.base_item) {
            LIGHTSABER_SLOTS_PER_TYPE
        } else {
            1
        };
        let mut out = Vec::new();
        for t in self.upgrade_types_of(item) {
            let held = item
                .upgrades
                .iter()
                .filter(|u| table.type_of(u.row) == Some(t))
                .count();
            out.extend(std::iter::repeat_n(t, per_type.max(held)));
        }
        out
    }

    /// The hilt family of a lightsaber that has a colour slot: the base item
    /// is one of the three saber bases and the content has `upcrystals.2da`.
    fn colour_hilt(&self, item: &Item) -> Option<Hilt> {
        if self.items.stat.table.upgrades().colours().is_empty() {
            return None;
        }
        LIGHTSABER_HILTS
            .iter()
            .find(|(name, row, _)| item.base_item == self.script_constant(name, *row))
            .map(|(_, _, hilt)| *hilt)
    }

    /// The slots of an item in index order. A lightsaber
    /// with colour crystals in the content shows Power, Colour, Power: the
    /// colour slot sits after the first upgrade slot.
    fn upgrade_slots(&self, item: &Item) -> Vec<Slot> {
        let mut out: Vec<Slot> = self
            .upgrade_slot_types(item)
            .into_iter()
            .map(Slot::Type)
            .collect();
        if self.colour_hilt(item).is_some() {
            out.insert(1.min(out.len()), Slot::Colour);
        }
        out
    }

    /// The `upcrystals.2da` row of the colour a saber has now: the row whose
    /// saber of the item's hilt is the item's template. `None` for a saber
    /// the table does not list.
    fn colour_current(&self, item: &Item) -> Option<u16> {
        let hilt = self.colour_hilt(item)?;
        self.items
            .stat
            .table
            .upgrades()
            .colour_of_saber(hilt, item.template.as_deref()?)
    }

    /// The `upcrystals.2da` row an item is the crystal of (by template).
    fn colour_row_of(&self, item: &Item) -> Option<u16> {
        self.items
            .stat
            .table
            .upgrades()
            .colour_of_crystal(item.template.as_deref()?)
    }

    /// The index in `item.upgrades` of what slot `slot` holds: the slot is
    /// the `k`-th of its type, so it holds the `k`-th upgrade of that type
    /// (they are kept in type and row order). A colour slot holds no entry of
    /// `upgrades` (its crystal is the saber's template).
    fn slot_occupant(&self, item: &Item, slots: &[Slot], slot: usize) -> Option<usize> {
        let Slot::Type(ty) = *slots.get(slot)? else {
            return None;
        };
        let k = slots[..slot]
            .iter()
            .filter(|s| **s == Slot::Type(ty))
            .count();
        let table = self.items.stat.table.upgrades();
        item.upgrades
            .iter()
            .enumerate()
            .filter(|(_, u)| table.type_of(u.row) == Some(ty))
            .nth(k)
            .map(|(i, _)| i)
    }

    /// Whether slot `slot` of the item holds something.
    fn slot_filled(&self, item: &Item, slots: &[Slot], slot: usize) -> bool {
        match slots.get(slot) {
            Some(Slot::Colour) => self.colour_current(item).is_some(),
            Some(Slot::Type(_)) => self.slot_occupant(item, slots, slot).is_some(),
            None => false,
        }
    }

    /// The distinct upgrade types an item has slots for, ascending.
    fn upgrade_types_of(&self, item: &Item) -> Vec<u8> {
        let table = self.items.stat.table.upgrades();
        let mut types = BTreeSet::new();
        for p in &item.props {
            if let Some(t) = p
                .upgrade
                .and_then(|r| u16::try_from(r).ok())
                .and_then(|r| table.type_of(r))
            {
                types.insert(t);
            }
        }
        for u in &item.upgrades {
            if let Some(t) = table.type_of(u.row) {
                types.insert(t);
            }
        }
        types.into_iter().collect()
    }

    /// Whether `item` is an upgrade: its template is a row of `upgrade.2da`
    /// (what the upgrade screen fits into a slot). Read by the item panels.
    #[must_use]
    pub fn item_is_upgrade(&self, item: ItemId) -> bool {
        self.items
            .store
            .get(item)
            .is_some_and(|it| self.upgrade_row_of(it).is_some())
    }

    /// Whether `item` carries the plot flag (it cannot be sold). Read by the
    /// item panels.
    #[must_use]
    pub fn item_is_plot(&self, item: ItemId) -> bool {
        self.items.store.get(item).is_some_and(|it| it.plot)
    }

    /// Where a party-held item is: `Some((owner, worn))`.
    fn party_held(&self, id: ItemId) -> Option<(EntityId, bool)> {
        let it = self.items.store.get(id)?;
        let owner = it.location.owner();
        if !self.is_party_creature(owner) {
            return None;
        }
        Some((owner, matches!(it.location, ItemLocation::Equipped { .. })))
    }

    /// The companions who stand in the loaded module for a party-table slot
    /// without being in the party (`SpawnAvailableNPC`: the crew aboard the
    /// party's ship), in slot order. Their gear is the party's to upgrade
    /// like a benched companion's (ADR-0030 amendment 16).
    fn crew_out_of_party(&self) -> Vec<EntityId> {
        self.party
            .slots
            .values()
            .filter_map(|s| s.entity)
            .filter(|e| self.entities.contains_key(e) && !self.control.in_party(*e))
            .collect()
    }

    /// Where a host the bench may work on is: a party-held item
    /// ([`Self::party_held`]), or an item worn by a companion standing in the
    /// module out of the party ([`Self::crew_out_of_party`]):
    /// `Some((owner, worn))`.
    fn bench_held(&self, id: ItemId) -> Option<(EntityId, bool)> {
        if let Some(held) = self.party_held(id) {
            return Some(held);
        }
        let it = self.items.store.get(id)?;
        let ItemLocation::Equipped { owner, .. } = it.location else {
            return None;
        };
        self.crew_out_of_party()
            .contains(&owner)
            .then_some((owner, true))
    }

    /// (ADR-0030 amendment 16) An item a benched companion wears, by the
    /// handle it keeps on the bench (handles are unique in the run, ADR-0025
    /// amendment 3). The bench lists it and the commands act on it.
    pub(crate) fn benched_item(&self, id: ItemId) -> Option<&Item> {
        self.party
            .benched
            .values()
            .flat_map(|c| c.items.iter())
            .find(|(kept, it)| *kept == Some(id) && is_worn(it))
            .map(|(_, it)| it)
    }

    fn benched_item_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        self.party
            .benched
            .values_mut()
            .flat_map(|c| c.items.iter_mut())
            .find(|(kept, it)| *kept == Some(id) && is_worn(it))
            .map(|(_, it)| it)
    }

    /// The worn items of the benched companions, by table slot then slot
    /// order.
    fn benched_worn(&self) -> Vec<ItemId> {
        self.party
            .benched
            .values()
            .flat_map(|c| c.items.iter())
            .filter(|(_, it)| is_worn(it))
            .filter_map(|(kept, _)| *kept)
            .collect()
    }

    /// The name of the benched companion wearing `id` (the bench names who
    /// it belongs to): their first and last name as `GetName` reads them,
    /// else their script tag. `None` for an item that is not benched.
    #[must_use]
    pub fn benched_wearer_name(&self, id: ItemId) -> Option<String> {
        let carry = self.party.benched.values().find(|c| {
            c.items
                .iter()
                .any(|(kept, it)| *kept == Some(id) && is_worn(it))
        })?;
        let named = carry
            .name
            .as_ref()
            .and_then(|n| self.name_parts_text(n))
            .or_else(|| {
                let sheet = carry.entity.sheet.as_ref()?;
                sheet.name.as_ref().map(|n| n.full())
            })
            .filter(|n| !n.is_empty());
        named
            .or_else(|| carry.descriptor.as_ref().and_then(|d| d.tag.clone()))
            .or_else(|| carry.obj.as_ref().map(|o| o.tag.clone()))
            .filter(|t| !t.is_empty())
    }

    /// A host item of the bench: in the store, else worn by a benched
    /// companion.
    fn upgrade_host(&self, id: ItemId) -> Option<&Item> {
        self.items.store.get(id).or_else(|| self.benched_item(id))
    }

    fn upgrade_host_mut(&mut self, id: ItemId) -> Option<&mut Item> {
        if self.items.store.get(id).is_some() {
            self.items.store.get_mut(id)
        } else {
            self.benched_item_mut(id)
        }
    }

    /// The row of a host as the bench lists it: the store's view, or for a
    /// benched companion's item the same fields read from the item itself
    /// (not usable from where it is).
    fn host_view(&self, id: ItemId) -> Option<cotoroid_protocol::ItemView> {
        if let Some(v) = self.item_view(id) {
            return Some(v);
        }
        let item = self.benched_item(id)?;
        Some(cotoroid_protocol::ItemView {
            item: id,
            base_item: item.base_item,
            stack: item.stack_size,
            tag: item.tag.clone(),
            equip_slots: self
                .items
                .stat
                .table
                .get(item.base_item)
                .map_or(0, |r| r.equipable_slots),
            usable: false,
            text: self.text_of_item(item),
        })
    }

    /// (ADR-0030 amendment 16) The card `host` would have with `upgrade`
    /// installed in `slot` (`Some`), or with `slot` emptied (`None`): the
    /// bench shows what an install or a removal changes before it is made.
    /// Read-only; `None` when the host, the slot or the upgrade is not one
    /// the bench would take, and for a colour slot (the crystal changes the
    /// blade, not the figures).
    #[must_use]
    pub fn upgrade_preview_card(
        &self,
        host: ItemId,
        slot: u8,
        upgrade: Option<ItemId>,
    ) -> Option<super::card::ItemCard> {
        let item = self.upgrade_host(host)?;
        let slots = self.upgrade_slots(item);
        let Slot::Type(ty) = *slots.get(usize::from(slot))? else {
            return None;
        };
        let occupant = self.slot_occupant(item, &slots, usize::from(slot));
        let mut after = item.clone();
        match upgrade {
            Some(u) => {
                if occupant.is_some() {
                    return None;
                }
                let up = self.items.store.get(u)?;
                let row = self.upgrade_row_of(up)?;
                let table = self.items.stat.table.upgrades();
                if table.type_of(row) != Some(ty) || after.upgrades.iter().any(|x| x.row == row) {
                    return None;
                }
                after.upgrades.push(InstalledUpgrade {
                    row,
                    item: Box::new(up.clone()),
                });
            }
            None => {
                after.upgrades.remove(occupant?);
            }
        }
        Some(self.card_of(&after))
    }

    /// The party-pack items (not worn), in member order then handle order.
    pub(crate) fn party_pack_items(&self) -> Vec<ItemId> {
        self.party_pack_holders()
            .iter()
            .flat_map(|m| self.items.store.inventory(*m).iter().copied())
            .collect()
    }

    /// Asks for the upgrade screen as `ShowUpgradeScreen` does (tests and
    /// tools).
    #[doc(hidden)]
    pub fn test_show_upgrade_screen(&mut self, selected: Option<ItemId>) -> bool {
        self.upgrade_request_screen(selected)
    }

    /// (ADR-0065) Asks for the screen with a station and the disable flags,
    /// as KotOR II's `ShowUpgradeScreen` and `ShowChemicalUpgradeScreen` do
    /// (tests and tools).
    #[doc(hidden)]
    pub fn test_show_screen_mode(&mut self, selected: Option<ItemId>, mode: ScreenMode) -> bool {
        self.upgrade_request_screen_mode(selected, mode)
    }

    /// (ADR-0065) The open screen's station and flags; `None` while no screen
    /// is open.
    #[must_use]
    pub fn upgrade_screen_mode(&self) -> Option<ScreenMode> {
        self.upgrade_screen
            .as_ref()
            .filter(|s| s.open)
            .map(|s| ScreenMode {
                station: s.station,
                creation_disabled: s.creation_disabled,
                upgrade_disabled: s.upgrade_disabled,
                override_table: s.override_table.clone(),
                character: s.character,
            })
    }

    /// Whether the screen is open.
    #[must_use]
    pub fn upgrade_screen_open(&self) -> bool {
        self.upgrade_screen.as_ref().is_some_and(|s| s.open)
    }

    // ---- the screen ----------------------------------------------------------

    /// `ShowUpgradeScreen(oItem)`: asks for the screen. A call while the
    /// screen is open is refused (`false`, counted); one while a request
    /// waits replaces it.
    pub(crate) fn upgrade_request_screen(&mut self, selected: Option<ItemId>) -> bool {
        self.upgrade_request_screen_mode(selected, ScreenMode::default())
    }

    /// (ADR-0065) [`Self::upgrade_request_screen`] with a station and the
    /// disable flags. The lab station never upgrades.
    pub(crate) fn upgrade_request_screen_mode(
        &mut self,
        selected: Option<ItemId>,
        mode: ScreenMode,
    ) -> bool {
        if self.upgrade_screen_open() {
            self.count_upgrade("upgrade:request_busy".to_owned());
            return false;
        }
        let lab = matches!(mode.station, CraftStation::LabStation);
        self.upgrade_screen = Some(UpgradeScreenState {
            selected,
            open: false,
            station: mode.station,
            creation_disabled: mode.creation_disabled,
            upgrade_disabled: mode.upgrade_disabled || lab,
            override_table: mode.override_table,
            character: mode.character,
        });
        self.count_upgrade("upgrade:requested".to_owned());
        true
    }

    /// The workbench part of the tick: a waiting request opens when the
    /// context is the world.
    pub(crate) fn upgrade_phase(&mut self) {
        let Some(screen) = self.upgrade_screen.as_ref() else {
            return;
        };
        if screen.open || !matches!(self.control.context(), PlayContext::World) {
            return;
        }
        let selected = screen.selected.filter(|i| self.bench_held(*i).is_some());
        let (station, creation_disabled, upgrade_disabled) = (
            screen.station,
            screen.creation_disabled,
            screen.upgrade_disabled,
        );
        if let Some(s) = self.upgrade_screen.as_mut() {
            s.open = true;
            s.selected = selected;
        }
        self.control.open_screen(PlayContext::UpgradeScreen);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::UpgradeScreen);
        }
        self.count_upgrade("upgrade:opened".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::UpgradeScreenOpened {
            tick,
            selected,
            station,
            creation_disabled,
            upgrade_disabled,
        });
    }

    fn close_upgrade_screen(&mut self) {
        let was_open = self.upgrade_screen_open();
        self.upgrade_screen = None;
        if was_open {
            self.control.close_screen();
            self.renotice_after_scene();
            let tick = self.tick;
            self.out.push(CoreEvent::UpgradeScreenClosed { tick });
            self.count_upgrade("upgrade:closed".to_owned());
        }
    }

    /// Called when a module is left: an open screen is closed (its event
    /// travels with the old world's events); a waiting request is dropped.
    pub(crate) fn close_upgrade_for_transition(&mut self) {
        if self.upgrade_screen_open() {
            let tick = self.tick;
            self.upgrade_screen = None;
            self.out.push(CoreEvent::UpgradeScreenClosed { tick });
        }
        self.upgrade_screen = None;
    }

    // ---- views ---------------------------------------------------------------

    /// The properties that wait for an upgrade. None where upgrades bring their
    /// own: there one that names a row never acts.
    fn upgrade_gates(&self, item: &Item) -> Vec<UpgradeGateView> {
        if self.upgrades_carry_properties() {
            return Vec::new();
        }
        item.props
            .iter()
            .filter_map(|p| {
                let row = u16::try_from(p.upgrade?).ok()?;
                Some(UpgradeGateView {
                    row,
                    active: item.upgrades.iter().any(|u| u.row == row),
                    property: p.name,
                    subtype: p.subtype,
                    cost_table: p.cost_table.unwrap_or(-1),
                    text: self.property_text(
                        p.name,
                        p.subtype,
                        p.cost_table.unwrap_or(-1),
                        p.cost_value.unwrap_or(-1),
                    ),
                    cost_value: p.cost_value.unwrap_or(-1),
                })
            })
            .collect()
    }

    /// `Query::UpgradeItem`: the slots of an item, what they hold, which
    /// party-pack items fit each, and the gated properties. `None` for an
    /// unknown item.
    #[must_use]
    pub fn upgrade_item_view(&self, id: ItemId) -> Option<UpgradeItemView> {
        let item = self.upgrade_host(id)?;
        let view = self.host_view(id)?;
        let table = self.items.stat.table.upgrades();
        let kinds = self.upgrade_slots(item);
        let pack = self.party_pack_items();
        let slots = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| {
                let slot = u8::try_from(i).unwrap_or(u8::MAX);
                let ty = match kind {
                    Slot::Type(t) => *t,
                    Slot::Colour => 0,
                };
                if matches!(kind, Slot::Colour) {
                    return self.colour_slot_view(id, item, slot, &view, &pack);
                }
                let installed = self
                    .slot_occupant(item, &kinds, i)
                    .and_then(|k| item.upgrades.get(k))
                    .map(|u| InstalledUpgradeView {
                        row: u.row,
                        base_item: u.item.base_item,
                        tag: u.item.tag.clone(),
                        text: self.text_of_item(&u.item),
                    });
                let fits = if installed.is_some() {
                    Vec::new()
                } else {
                    pack.iter()
                        .filter(|p| **p != id)
                        .filter_map(|p| {
                            let cand = self.items.store.get(*p)?;
                            let row = self.upgrade_row_of(cand)?;
                            let held = item.upgrades.iter().any(|u| u.row == row);
                            (table.type_of(row) == Some(ty) && !held).then(|| {
                                UpgradeCandidateView {
                                    item: self.item_view(*p).unwrap_or_else(|| view.clone()),
                                    row,
                                    activates: if self.upgrades_carry_properties() {
                                        !cand.props.is_empty()
                                    } else {
                                        item.props.iter().any(|g| {
                                            g.upgrade.and_then(|r| u16::try_from(r).ok())
                                                == Some(row)
                                        })
                                    },
                                }
                            })
                        })
                        .collect()
                };
                UpgradeSlotView {
                    slot,
                    upgrade_type: ty,
                    installed,
                    fits,
                    kind: UpgradeSlotKind::Upgrade,
                }
            })
            .collect();
        Some(UpgradeItemView {
            item: view,
            equipped_by: self.bench_held(id).and_then(|(o, worn)| worn.then_some(o)),
            slots,
            gates: self.upgrade_gates(item),
        })
    }

    /// (Upgrade bench) The icon of the colour crystal a saber holds now (the
    /// crystal of `upcrystals.2da` whose saber is the item's template), by the
    /// rule of [`World::item_icon_resref`]. `None` for an unknown item, an
    /// item without a colour slot, an unlisted colour or a missing crystal
    /// template. Pure; not hashed.
    #[must_use]
    pub fn colour_crystal_icon_resref(&self, host: ItemId) -> Option<String> {
        let item = self.upgrade_host(host)?;
        let row = self.colour_current(item)?;
        let colour = self
            .items
            .stat
            .table
            .upgrades()
            .colours()
            .get(usize::from(row))?;
        let uti = self.items.stat.templates.get(&colour.crystal)?;
        self.icon_of_item(&Item::from_uti(uti, item.location))
    }

    /// The colour slot of a saber: the crystal of its
    /// current colour (when its template is a listed one) and the other colour
    /// crystals of the party packs, which it takes in exchange.
    fn colour_slot_view(
        &self,
        id: ItemId,
        item: &Item,
        slot: u8,
        view: &cotoroid_protocol::ItemView,
        pack: &[ItemId],
    ) -> UpgradeSlotView {
        let table = self.items.stat.table.upgrades();
        let current = self.colour_current(item);
        let installed = current
            .and_then(|r| table.colours().get(usize::from(r)).map(|c| (r, c)))
            .map(|(row, c)| {
                let crystal = self
                    .items
                    .stat
                    .templates
                    .get(&c.crystal)
                    .map(|uti| Item::from_uti(uti, item.location));
                match crystal {
                    Some(mut it) => {
                        it.template = Some(c.crystal.clone());
                        InstalledUpgradeView {
                            row,
                            base_item: it.base_item,
                            tag: it.tag.clone(),
                            text: self.text_of_item(&it),
                        }
                    }
                    None => InstalledUpgradeView {
                        row,
                        base_item: -1,
                        tag: c.crystal.clone(),
                        text: cotoroid_protocol::ItemText::default(),
                    },
                }
            });
        let fits = pack
            .iter()
            .filter(|p| **p != id)
            .filter_map(|p| {
                let cand = self.items.store.get(*p)?;
                let row = self.colour_row_of(cand).filter(|r| Some(*r) != current)?;
                let hilt = self.colour_hilt(item)?;
                let usable = table
                    .colours()
                    .get(usize::from(row))
                    .is_some_and(|c| !c.hilts[hilt.index()].is_empty());
                usable.then(|| UpgradeCandidateView {
                    item: self.item_view(*p).unwrap_or_else(|| view.clone()),
                    row,
                    activates: false,
                })
            })
            .collect();
        UpgradeSlotView {
            slot,
            upgrade_type: 0,
            installed,
            fits,
            kind: UpgradeSlotKind::Colour,
        }
    }

    /// `Query::UpgradeScreen`: the party's items that have slots, worn items
    /// first (by member), then the packs; `None` unless the screen is open.
    #[must_use]
    pub fn upgrade_screen_view(&self) -> Option<UpgradeScreenView> {
        let screen = self.upgrade_screen.as_ref().filter(|s| s.open)?;
        let mut ids: Vec<ItemId> = Vec::new();
        for m in self.control.party() {
            ids.extend(self.items.store.equipment(*m).into_iter().map(|(_, i)| i));
        }
        // (ADR-0030 amendment 16) What the benched companions wear, so the
        // whole party's gear is upgraded at one bench; and what the
        // companions standing in the module out of the party wear (the crew
        // aboard the ship).
        for m in self.crew_out_of_party() {
            ids.extend(self.items.store.equipment(m).into_iter().map(|(_, i)| i));
        }
        ids.extend(self.benched_worn());
        ids.extend(self.party_pack_items());
        let hosts = ids
            .into_iter()
            .filter_map(|id| {
                let item = self.upgrade_host(id)?;
                let slots = self.upgrade_slots(item);
                if slots.is_empty() {
                    return None;
                }
                let filled = (0..slots.len())
                    .filter(|i| self.slot_filled(item, &slots, *i))
                    .count();
                Some(UpgradeHostView {
                    item: self.host_view(id)?,
                    equipped_by: self.bench_held(id).and_then(|(o, worn)| worn.then_some(o)),
                    slot_count: u8::try_from(slots.len()).unwrap_or(u8::MAX),
                    filled: u8::try_from(filled).unwrap_or(u8::MAX),
                })
            })
            .collect();
        Some(UpgradeScreenView {
            selected: screen.selected,
            hosts,
            station: screen.station,
            creation_disabled: screen.creation_disabled,
            upgrade_disabled: screen.upgrade_disabled,
        })
    }

    // ---- commands ------------------------------------------------------------

    /// Validates and applies one upgrade command (see the module docs). A
    /// refused command changes nothing.
    ///
    /// # Errors
    ///
    /// The command's reject reason.
    pub(crate) fn run_upgrade_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let (name, result) = match *body {
            CoreCommand::InstallUpgrade {
                actor,
                host,
                slot,
                upgrade,
            } => (
                "install",
                self.command_install(actor, host, slot, upgrade, false),
            ),
            CoreCommand::InstallUpgradeUnequipping {
                actor,
                host,
                slot,
                upgrade,
            } => (
                "install",
                self.command_install(actor, host, slot, upgrade, true),
            ),
            CoreCommand::RemoveUpgrade { actor, host, slot } => {
                ("remove", self.command_remove(actor, host, slot))
            }
            CoreCommand::CloseUpgradeScreen { actor } => ("close", self.command_close(actor)),
            _ => ("other", Err(RejectReason::UnsupportedCommand)),
        };
        let key = match &result {
            Ok(()) => format!("upgrade:{name}:accepted"),
            Err(RejectReason::CannotUpgrade(why)) => {
                format!("upgrade:{name}:rejected:{}", refusal_name(*why))
            }
            Err(RejectReason::NoUpgradeScreen) => format!("upgrade:{name}:rejected:no_screen"),
            Err(_) => format!("upgrade:{name}:rejected:actor"),
        };
        self.count_upgrade(key);
        result
    }

    fn check_upgrade_actor(&self, actor: EntityId) -> Result<(), RejectReason> {
        self.check_actor(actor, true, None, true)?;
        if self.upgrade_screen_open() {
            Ok(())
        } else {
            Err(RejectReason::NoUpgradeScreen)
        }
    }

    /// (ADR-0065) Install and remove act only on a screen opened with
    /// upgrading on.
    fn check_upgrades_on(&self) -> Result<(), RejectReason> {
        if self
            .upgrade_screen_mode()
            .is_some_and(|m| m.upgrade_disabled)
        {
            Err(refuse(UpgradeRefusal::UpgradesDisabled))
        } else {
            Ok(())
        }
    }

    fn command_close(&mut self, actor: EntityId) -> Result<(), RejectReason> {
        self.check_upgrade_actor(actor)?;
        self.close_upgrade_screen();
        Ok(())
    }

    /// The host checks shared by install and remove: the host is an item a
    /// party member holds (or a benched companion or one aboard out of the
    /// party wears, amendment 16), it
    /// has slots, and `slot` is one. Returns the slot.
    fn check_host_slot(&self, host: ItemId, slot: u8) -> Result<Slot, RejectReason> {
        let item = self
            .upgrade_host(host)
            .ok_or(refuse(UpgradeRefusal::NoSuchItem))?;
        if self.bench_held(host).is_none() && self.benched_item(host).is_none() {
            return Err(refuse(UpgradeRefusal::NotPossessed));
        }
        let slots = self.upgrade_slots(item);
        if slots.is_empty() {
            return Err(refuse(UpgradeRefusal::NoSlots));
        }
        slots
            .get(usize::from(slot))
            .copied()
            .ok_or(refuse(UpgradeRefusal::NoSuchSlot))
    }

    /// Takes one unit of an upgrade item out of the pack: the unit, and the
    /// base item row of the upgrade.
    fn take_one_unit(&mut self, upgrade: ItemId) -> Result<(i32, Item), RejectReason> {
        let Some(it) = self.items.store.get_mut(upgrade) else {
            return Err(refuse(UpgradeRefusal::NoSuchItem));
        };
        let base_item = it.base_item;
        let mut one = it.clone();
        one.stack_size = 1;
        one.upgrades.clear();
        if it.stack_size > 1 {
            it.stack_size -= 1;
            Ok((base_item, one))
        } else {
            let _ = it;
            let removed = self.items.store.remove(upgrade);
            self.items.stats.destroyed += 1;
            Ok((
                base_item,
                removed.map_or(one, |mut r| {
                    r.stack_size = 1;
                    r.upgrades.clear();
                    r
                }),
            ))
        }
    }

    /// The bench works on one weapon (ADR-0030 amendment 33): of a stack in
    /// a pack, `host` stays as the one unit that is changed, and the others
    /// become an item of their own beside it, as they were.
    fn split_host(&mut self, host: ItemId) {
        let Some(it) = self.items.store.get_mut(host) else {
            return;
        };
        let ItemLocation::Inventory(owner) = it.location else {
            return;
        };
        if it.stack_size <= 1 {
            return;
        }
        let mut rest = it.clone();
        rest.stack_size -= 1;
        it.stack_size = 1;
        let arrived = rest.arrived;
        let rest = self.items.store.insert(rest);
        self.settle_in_pack(rest, owner, Arrival::Gained);
        // It was in the pack all along: it is no new arrival.
        if let Some(it) = self.items.store.get_mut(rest) {
            it.arrived = arrived;
        }
        self.items.stats.created += 1;
        self.count_upgrade("upgrade:stack_split".to_owned());
    }

    fn command_install(
        &mut self,
        actor: EntityId,
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
        unequip: bool,
    ) -> Result<(), RejectReason> {
        self.check_upgrade_actor(actor)?;
        self.check_upgrades_on()?;
        let slot_kind = self.check_host_slot(host, slot)?;
        let up_item = self
            .items
            .store
            .get(upgrade)
            .ok_or(refuse(UpgradeRefusal::NoSuchItem))?;
        match self.party_held(upgrade) {
            Some((_, false)) if upgrade != host => {}
            _ => return Err(refuse(UpgradeRefusal::NotPossessed)),
        }
        let slot_type = match slot_kind {
            Slot::Colour => return self.install_colour(actor, host, slot, upgrade),
            Slot::Type(t) => t,
        };
        let row = self.upgrade_row_of(up_item).ok_or_else(|| {
            // A colour crystal is an upgrade of a kind, for the colour slot.
            if self.colour_row_of(up_item).is_some() {
                refuse(UpgradeRefusal::WrongType)
            } else {
                refuse(UpgradeRefusal::NotAnUpgrade)
            }
        })?;
        let table = self.items.stat.table.upgrades();
        if table.type_of(row) != Some(slot_type) {
            return Err(refuse(UpgradeRefusal::WrongType));
        }
        let filled = self.upgrade_host(host).is_some_and(|h| {
            let slots = self.upgrade_slots(h);
            self.slot_occupant(h, &slots, usize::from(slot)).is_some()
        });
        if filled {
            return Err(refuse(UpgradeRefusal::SlotFilled));
        }
        // One row at most once: an original save keeps one bit a row.
        if self
            .upgrade_host(host)
            .is_some_and(|h| h.upgrades.iter().any(|u| u.row == row))
        {
            return Err(refuse(UpgradeRefusal::AlreadyInstalled));
        }
        // The upgrade's level and the wearer's feats.
        self.check_upgrade_level(host, upgrade)?;
        let takes_off = self.install_would_unequip(host, upgrade, row)?;
        if takes_off && !unequip {
            return Err(refuse(UpgradeRefusal::WouldUnequip));
        }
        // Validated: take one unit out of the pack and keep it in the host.
        let (base_item, one) = self.take_one_unit(upgrade)?;
        self.split_host(host);
        let owner = self
            .items
            .store
            .get(host)
            .map_or(actor, |h| h.location.owner());
        let mut kept = one;
        kept.location = ItemLocation::Inventory(owner);
        let stat = std::sync::Arc::clone(&self.items.stat);
        if let Some(h) = self.upgrade_host_mut(host) {
            h.upgrades.push(InstalledUpgrade {
                row,
                item: Box::new(kept),
            });
            let table = stat.table.upgrades();
            h.upgrades
                .sort_by_key(|u| (table.type_of(u.row).unwrap_or(u8::MAX), u.row));
        }
        self.upgrade_resync(host);
        self.count_upgrade("upgrade:installed".to_owned());
        if takes_off {
            if let Some(ItemLocation::Equipped { owner, .. }) =
                self.items.store.get(host).map(|i| i.location)
            {
                let _ = self.unequip_item(owner, host);
            }
            self.count_upgrade("upgrade:unequipped_by_install".to_owned());
        }
        let tick = self.tick;
        self.out.push(CoreEvent::UpgradeInstalled {
            tick,
            actor,
            host,
            slot,
            upgrade_type: slot_type,
            row,
            base_item,
        });
        Ok(())
    }

    /// (ADR-0030 amendment 14) Swaps a lightsaber's colour
    /// crystal. The saber keeps its item and its installed upgrades and takes
    /// the template and model variation the crystal's row names for its hilt
    /// (the blade colour); one unit of the new crystal leaves the pack and one
    /// unit of the crystal it had returns to the actor's pack.
    fn install_colour(
        &mut self,
        actor: EntityId,
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
    ) -> Result<(), RejectReason> {
        let (Some(h), Some(up)) = (self.upgrade_host(host), self.items.store.get(upgrade)) else {
            return Err(refuse(UpgradeRefusal::NoSuchItem));
        };
        let new_row = self.colour_row_of(up).ok_or_else(|| {
            if self.upgrade_row_of(up).is_some() {
                refuse(UpgradeRefusal::WrongType)
            } else {
                refuse(UpgradeRefusal::NotAnUpgrade)
            }
        })?;
        let hilt = self.colour_hilt(h).ok_or(refuse(UpgradeRefusal::NoSlots))?;
        self.check_upgrade_level(host, upgrade)?;
        let current = self.colour_current(h);
        if current == Some(new_row) {
            return Err(refuse(UpgradeRefusal::AlreadyInstalled));
        }
        let table = self.items.stat.table.upgrades();
        let Some(target) = table
            .colours()
            .get(usize::from(new_row))
            .filter(|c| !c.hilts[hilt.index()].is_empty())
        else {
            return Err(refuse(UpgradeRefusal::WrongType));
        };
        let new_template = target.hilts[hilt.index()].clone();
        let variation = target.variations[hilt.index()];
        let old_crystal = current
            .and_then(|r| table.colours().get(usize::from(r)))
            .map(|c| c.crystal.clone());
        // Validated: the crystal in, the old crystal back, the saber changed.
        let (base_item, _) = self.take_one_unit(upgrade)?;
        self.split_host(host);
        if let Some(old) = old_crystal
            && self.create_item_on(&old, actor, 1).is_err()
        {
            // The content's crystal template is not loaded: counted, not hidden.
            self.count_upgrade("upgrade:colour_crystal_not_returned".to_owned());
        }
        if let Some(h) = self.upgrade_host_mut(host) {
            h.template = Some(new_template);
            if variation > 0 {
                h.model_variation = variation;
            }
        }
        self.upgrade_resync(host);
        self.count_upgrade("upgrade:colour_swapped".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::UpgradeInstalled {
            tick,
            actor,
            host,
            slot,
            upgrade_type: 0,
            row: new_row,
            base_item,
        });
        Ok(())
    }

    fn command_remove(
        &mut self,
        actor: EntityId,
        host: ItemId,
        slot: u8,
    ) -> Result<(), RejectReason> {
        self.check_upgrade_actor(actor)?;
        self.check_upgrades_on()?;
        let slot_type = match self.check_host_slot(host, slot)? {
            Slot::Type(t) => t,
            Slot::Colour => return Err(refuse(UpgradeRefusal::CannotEmpty)),
        };
        let index = self
            .upgrade_host(host)
            .and_then(|h| {
                let slots = self.upgrade_slots(h);
                self.slot_occupant(h, &slots, usize::from(slot))
            })
            .ok_or(refuse(UpgradeRefusal::SlotEmpty))?;
        self.split_host(host);
        let Some(installed) = self
            .upgrade_host_mut(host)
            .map(|h| h.upgrades.remove(index))
        else {
            return Err(refuse(UpgradeRefusal::NoSuchItem));
        };
        let row = installed.row;
        let mut item = *installed.item;
        item.location = ItemLocation::Inventory(actor);
        let id = self.items.store.insert(item);
        let id = self.add_to_inventory(id, actor);
        self.upgrade_resync(host);
        self.count_upgrade("upgrade:removed".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::UpgradeRemoved {
            tick,
            actor,
            host,
            slot,
            upgrade_type: slot_type,
            row,
            item: id,
        });
        Ok(())
    }

    /// Rebuilds what a worn host gives after its upgrades changed.
    fn upgrade_resync(&mut self, host: ItemId) {
        if let Some(ItemLocation::Equipped { owner, slot }) =
            self.items.store.get(host).map(|i| i.location)
        {
            self.apply_item_properties(owner, host, slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> UpgradeTable {
        let mut t = TwoDa::new(
            ["label", "template", "upgradetype"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        );
        let row = |c: &[&str]| {
            c.iter()
                .map(|v| (*v != "****").then(|| (*v).to_owned()))
                .collect::<Vec<_>>()
        };
        t.push_row(row(&["a", "Crystal_A", "0"]));
        t.push_row(row(&["b", "scope_b", "4"]));
        t.push_row(row(&["c", "****", "x"]));
        UpgradeTable::from_twoda(&t)
    }

    #[test]
    fn the_table_reads_rows_and_keeps_row_numbers() {
        let t = table();
        assert_eq!(t.len(), 3);
        assert_eq!(t.row_of_template("crystal_a"), Some(0));
        assert_eq!(t.row_of_template("scope_b"), Some(1));
        assert_eq!(
            t.row_of_template(""),
            None,
            "a blank template is no upgrade"
        );
        assert_eq!(t.type_of(1), Some(4));
        assert_eq!(t.type_of(2), None, "an unreadable type is no type");
        assert_eq!(t.type_of(9), None);
    }
}

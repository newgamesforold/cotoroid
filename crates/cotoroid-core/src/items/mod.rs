// SPDX-License-Identifier: GPL-3.0-or-later

//! Items, inventories and equipment (ADR-0025, `specs/items.md`).
//!
//! # The model in one place
//!
//! * An **item is a world object but not an entity**: it has a handle
//!   ([`ItemId`], and a VM object handle in a reserved range, so scripts can
//!   hold it), a template, fields and one place. It has no position, is not
//!   in the snapshot; a frontend sees it through the item views and queries
//!   of protocol v9 (ADR-0025 decision 1 and amendment 1), with its text since
//!   v20 ([`text`], amendment 2).
//! * A **place** is an inventory (a creature, the player or a container) or
//!   an equipment slot of a creature ([`ItemLocation`]); the order of an
//!   inventory is the order items arrived in.
//! * Templates and the `baseitems.2da` rows are **static data** read at
//!   module load ([`load::ItemLoader`]); a script can only create items whose
//!   template the load found (a constant argument of a
//!   `CreateItemOnObject` call, or an inventory entry).
//! * Equipping is `ActionEquipItem` on the actor's queue and takes one tick;
//!   the item must be in the actor's possession and the slot must be in the
//!   base item's `equipableslots` ([`ops`]).
//! * The combat part asks [`equipped_weapon`].
//!
//! Nothing here names a module, tag or resref of the game, reads a clock or
//! iterates a hash container.

pub mod action;
pub mod body;
pub mod card;
pub mod carry;
pub mod commands;
pub mod crafting;
pub mod floor;
pub mod hooks;
pub mod load;
pub mod meaning;
pub use meaning::PoisonRow;
mod on_hit;
pub mod ops;
pub mod properties;
pub mod propnames;
pub mod restrict;
pub mod saved;
pub mod slots;
pub mod store;
pub mod table;
pub mod text;
pub mod upgrades;
pub mod use_preview;
mod weapon_props;
pub mod weapon_total;

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::uti::Uti;
use cotoroid_protocol::EntityId;

pub use action::ItemAction;
pub use body::{BodyAppearance, body_appearance_for};
pub use hooks::ItemEvent;
pub(crate) use load::numbered_names;
pub use load::{ItemLoader, ItemReport};
pub use store::{Item, ItemId, ItemLocation, ItemStore};
pub use table::{BaseItemRow, BaseItemTable, WeaponFamily};

use crate::world::World;

/// The static data the item layer reads at run time: the `baseitems.2da`
/// rows and the item templates the module load found.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ItemStatic {
    /// The `baseitems.2da` rows and the property tables items read.
    /// Content: built again from the profile on restore and checked against
    /// `table_digest` (ADR-0031 amendment 32).
    #[serde(skip)]
    pub table: BaseItemTable,
    /// The digest of `table` as the module load built it ([`table_digest`]);
    /// empty in a world migrated from before amendment 32.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) table_digest: String,
    /// The templates a script can create items from, by lowercase resref.
    /// Content: re-read by name on restore (ADR-0031).
    #[serde(skip)]
    pub templates: BTreeMap<String, Uti>,
}

/// The digest of an item table (ADR-0031 amendment 32): the table as CSB,
/// SHA-256 in hex.
pub(crate) fn table_digest(table: &BaseItemTable) -> String {
    cotoroid_save::native::csb::to_vec(table)
        .map(|b| crate::dialogue::library::sha256_hex(&b))
        .unwrap_or_default()
}

/// Why an item operation was refused. The operation changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ItemRefusal {
    /// The target is not a creature, the player or a container.
    BadTarget,
    /// The creature is not a creature (equipment needs one).
    NotACreature,
    /// The world does not have the template (not a load-time constant).
    TemplateUnavailable,
    /// No such item.
    NoSuchItem,
    /// The item is not in the actor's possession.
    NotPossessed,
    /// The item was credits (or components or chemicals) and became the party's credits (ADR-0037
    /// decision 7); there is no item to return.
    CreditsAbsorbed,
    /// `SetItemNonEquippable`.
    NonEquippable,
    /// The base item does not allow the slot, or is unknown.
    SlotNotAllowed,
    /// The slot number is outside 0..=31.
    BadSlot,
    /// The item is not equipped (for an unequip).
    NotEquipped,
    /// A proficiency feat of the base item is missing.
    NotProficient,
    /// The base item or a property excludes the wearer's body (droid
    /// or not, the denied sub-race, a racial limit).
    WrongBody,
    /// A class limit property is not met.
    ClassLimit,
    /// A feat limit property is not met.
    FeatLimit,
    /// An alignment limit property is not met.
    AlignmentLimit,
    /// An ability the item asks for is too low (KotOR II).
    AbilityLimit,
    /// The main hand holds a weapon that uses both hands.
    OffHandBlocked,
    /// Body armour cannot be changed while the creature is in
    /// combat. Has no protocol reason of its own: a command reports it as
    /// `EquipRefusal::SlotNotAllowed`.
    InCombat,
}

impl ItemRefusal {
    /// A stable name (counters, the CLI).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::BadTarget => "bad_target",
            Self::NotACreature => "not_a_creature",
            Self::TemplateUnavailable => "template_unavailable",
            Self::NoSuchItem => "no_such_item",
            Self::NotPossessed => "not_possessed",
            Self::CreditsAbsorbed => "credits_absorbed",
            Self::NonEquippable => "non_equippable",
            Self::SlotNotAllowed => "slot_not_allowed",
            Self::BadSlot => "bad_slot",
            Self::NotEquipped => "not_equipped",
            Self::NotProficient => "not_proficient",
            Self::WrongBody => "wrong_body",
            Self::ClassLimit => "class_limit",
            Self::FeatLimit => "feat_limit",
            Self::AlignmentLimit => "alignment_limit",
            Self::AbilityLimit => "ability_limit",
            Self::OffHandBlocked => "off_hand_blocked",
            Self::InCombat => "in_combat",
        }
    }
}

/// A container opened by an `Interact` (ADR-0025 decision 5): the contents
/// as ids and counts. The protocol has no event for it yet, so the world
/// keeps the first [`CONTAINER_LOG_CAPACITY`] of them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContainerOpened {
    /// The tick of the open.
    pub tick: u64,
    /// The container.
    pub container: EntityId,
    /// Who opened it.
    pub actor: EntityId,
    /// The contents: item, base item, stack size.
    pub items: Vec<(ItemId, i32, u32)>,
}

/// How many [`ContainerOpened`] records a world keeps.
pub const CONTAINER_LOG_CAPACITY: usize = 256;

/// Item counters (tooling; not hashed, not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ItemStats {
    /// Items created by `CreateItemOnObject`.
    pub created: u64,
    /// Units added to an existing stack by a create or a transfer.
    pub merged_units: u64,
    /// Stackable items that reached a pack with upgrades installed and so
    /// were kept apart instead of merged.
    #[serde(default)]
    pub upgraded_not_merged: u64,
    /// Items moved from a member's own pack into the party's (ADR-0058).
    #[serde(skip)]
    pub pooled: u64,
    /// Items destroyed (by `DestroyObject`, by merging, or with their owner).
    pub destroyed: u64,
    /// Items destroyed because their owner was destroyed.
    pub destroyed_with_owner: u64,
    /// Equips done.
    pub equips: u64,
    /// Unequips done.
    pub unequips: u64,
    /// Transfers done (`GiveItem`, `ActionGiveItem`, `ActionTakeItem`).
    pub transfers: u64,
    /// Refused operations by `operation:reason`.
    pub refused: BTreeMap<String, u64>,
    /// Template names a create asked for and the world did not have.
    pub template_unavailable: BTreeMap<String, u64>,
    /// Creates that asked for more than one of a non-stackable item.
    pub stack_clamped: u64,
    /// `SetItemStackSize` values clamped to `1..=max stack`.
    pub stack_size_clamped: u64,
    /// `DestroyObject` calls on an item with a delay (done at once).
    pub destroy_delay_ignored: u64,
    /// Items whose base item the table has no row for, when one mattered.
    pub unknown_base_item: u64,
    /// `GetItemInSlot` and similar reads of a slot number outside 0..=31.
    pub bad_slot_reads: u64,
    /// Calls that named an object that is not an item where one was needed.
    pub not_an_item: u64,
    /// Containers opened by an interaction.
    pub containers_opened: u64,
    /// Items listed by those opens.
    pub container_items_listed: u64,
    /// The first opens, with their contents.
    pub container_log: Vec<ContainerOpened>,
    /// Routines this layer answers with a documented default because the
    /// feature is not built (stores, gold, item properties), by routine.
    pub unmodelled: BTreeMap<String, u64>,
    /// Item commands (protocol v9) by `command:accepted|rejected`.
    pub commands: BTreeMap<String, u64>,
    /// Item hooks (`acquire_item`, `unacquire_item`, `inventory_disturbed`)
    /// by `hook:queued|no_hook`.
    pub hooks: BTreeMap<String, u64>,
    /// (ADR-0025 amendment 3) Carried items that could not keep their handle
    /// because the world entered already held it. The rule makes this 0;
    /// left out of a checkpoint when 0.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub id_collisions: u64,
    /// (Not saved) Floor items made by `CreateItemOnFloor`.
    #[serde(skip)]
    pub floor_created: u64,
    /// `CreateItemOnFloor` calls that made nothing.
    #[serde(skip)]
    pub floor_refused: u64,
    /// Floor containers destroyed because nothing was left in them.
    #[serde(skip)]
    pub floor_emptied: u64,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

impl ItemStats {
    pub(crate) fn refuse(&mut self, operation: &str, why: ItemRefusal) {
        *self
            .refused
            .entry(format!("{operation}:{}", why.name()))
            .or_insert(0) += 1;
    }
}

/// The item part of a world.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ItemWorld {
    pub(crate) store: ItemStore,
    pub(crate) stat: Arc<ItemStatic>,
    #[serde(skip)] // ADR-0059: in the debug section
    pub(crate) stats: ItemStats,
    /// What each equipped item gave its wearer
    /// ([`properties::Grant`]); left out of a checkpoint while empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) granted: BTreeMap<ItemId, properties::Grant>,
}

/// The item the creature fights with (ADR-0025 decision 7): the one in the
/// main-hand slot ([`slots::RIGHT_WEAPON`]); a creature with nothing there
/// falls back to its natural weapons in [`slots::NATURAL_WEAPON_ORDER`]
/// (provisional); `None` is unarmed. This is the function the combat
/// part calls; the base item row it implies is
/// [`World::base_item_of`] or [`equipped_weapon_row`].
#[must_use]
pub fn equipped_weapon(world: &World, creature: EntityId) -> Option<ItemId> {
    let store = &world.items.store;
    std::iter::once(slots::RIGHT_WEAPON)
        .chain(slots::NATURAL_WEAPON_ORDER)
        .find_map(|slot| store.equipped(creature, slot))
}

/// [`equipped_weapon`] with the `baseitems.2da` row it implies (`None` for
/// a base item the table has no row for).
#[must_use]
pub fn equipped_weapon_row(world: &World, creature: EntityId) -> Option<(ItemId, &BaseItemRow)> {
    let id = equipped_weapon(world, creature)?;
    let row = world.base_item_of(id)?;
    Some((id, row))
}

/// Checks the K1 slot list against the profile's registry: returns
/// `(checked, mismatched, absent)`. A constant the registry lacks is listed
/// as absent and not checked; one with another value is a mismatch, and the
/// load report says so.
#[must_use]
pub fn check_slot_constants(world: &World) -> (usize, usize, Vec<&'static str>) {
    use cotoroid_ncs::nss::ConstValue;
    let Some(state) = world.script.as_deref() else {
        return (0, 0, Vec::new());
    };
    let mut checked = 0;
    let mut mismatched = 0;
    let mut absent = Vec::new();
    for (name, number) in slots::K1_SLOTS {
        if let Some(ConstValue::Int(v)) = state.engine.registry().resolve_const(name) {
            checked += 1;
            if *v != i32::from(number) {
                mismatched += 1;
            }
        } else {
            absent.push(name);
        }
    }
    (checked, mismatched, absent)
}

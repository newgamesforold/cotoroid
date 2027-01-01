// SPDX-License-Identifier: GPL-3.0-or-later

//! Items, containers and module changes in the stepper (protocol v9,
//! ADR-0025 amendment 1; ADR-0023). Engine-free, like the rest of the
//! stepper; `world/inventory_api.rs` forwards these calls to GDScript.
//!
//! * The container panel shows what the core reported in the latest
//!   [`CoreEvent::ContainerOpened`] and is refreshed from
//!   [`Query::Inventory`] whenever an item moves; it takes and takes all
//!   with `TakeItem` and `TakeAll`, and puts a pack item in with `PutItem`
//!   (v33, ADR-0045). The inventory panel reads
//!   [`Query::Inventory`] and [`Query::Equipment`] of the leader and sends
//!   `Equip` and `Unequip`. The core validates every command; nothing here
//!   decides an outcome.
//! * [`CoreEvent::ModuleChanged`] makes the stepper recompute what it derived
//!   from the module (the entity slots, the pick triangles) and drop what
//!   belonged to the old one (paths, animation cues, the open container);
//!   the scene sees [`Stepper::module_serial`] change and rebuilds itself
//!   from the new [`ModuleView`] and snapshot.

use super::{
    Command, CommandId, CoreCommand, CoreEvent, EntityId, ModuleView, Query, QueryResult, Stepper,
    World, WorldSnapshot, core_to_frontend_m,
};
use std::collections::BTreeMap;

use cotoroid_protocol::{EquippedView, ItemId, ItemOptionsView, ItemPlace, ItemView};

/// The container the panel shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerShown {
    /// Counts openings (1, 2, ...) so a frontend sees a container shown
    /// again as new.
    pub serial: u64,
    /// The container.
    pub container: EntityId,
    /// What it holds now.
    pub items: Vec<ItemView>,
}

/// Why an item command could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ItemUiError {
    /// No container is shown.
    #[error("no container is open")]
    NoContainer,
    /// No entity at that index.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
}

/// The item and module-change state of a stepper.
#[derive(Debug, Default)]
pub(super) struct ItemUi {
    /// Counts module changes seen (0 before the first).
    pub(super) module_serial: u64,
    /// The container panel content.
    pub(super) container: Option<ContainerShown>,
    /// Container openings so far.
    pub(super) openings: u64,
    /// Counts the ticks that changed what anyone holds (`ItemsChanged`,
    /// ADR-0025 amendment 17), the party's credits, container openings and
    /// module changes.
    pub(super) item_serial: u64,
    /// Whether the inventory panel is open.
    pub(super) inventory_open: bool,
    /// What the party held after the last item change: the members, and per
    /// item (tag and name) the units held, worn or not. `None` before the
    /// stepper primed it.
    pub(super) tally: Option<PartyTally>,
    /// The notices not yet taken by the HUD, oldest first.
    pub(super) notices: Vec<ItemNotice>,
}

/// What the party holds, for the item notices.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct PartyTally {
    members: Vec<EntityId>,
    /// `(tag, name)` to `(units, usable)`.
    units: BTreeMap<(String, String), (u32, bool)>,
    /// Each item the party holds to its `(tag, name)` key.
    keys: BTreeMap<ItemId, (String, String)>,
}

/// What an item notice says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemNoticeKind {
    /// The party gained units of an item.
    Received,
    /// The party lost units of an item.
    Lost,
    /// The party gained credits (`count`).
    CreditsReceived,
    /// The party lost credits (`count`).
    CreditsLost,
    /// The party gained [`GROUP_FROM`] or more different items at once
    /// (`count` items; `name` names the first [`GROUP_NAMES`]).
    ReceivedMany,
    /// The party lost [`GROUP_FROM`] or more different items at once
    /// (`count` items; `name` names the first [`GROUP_NAMES`]).
    LostMany,
    /// (v46, ADR-0066) A companion's influence rose (`name`: the companion;
    /// no figure is told, as in the original).
    InfluenceGained,
    /// (v46, ADR-0066) A companion's influence fell.
    InfluenceLost,
    /// (v46, ADR-0066) The player's own character gained bonus
    /// Force points (`count`: how many).
    BonusForcePointsGained,
    /// (v46, ADR-0066) It lost bonus Force points (`count`: how many).
    BonusForcePointsLost,
}

/// From this many different items gained, or lost, in one batch the HUD
/// shows one line for them all instead of a line each (a capture that takes
/// the party's gear, a chest of loot handed over).
pub const GROUP_FROM: usize = 4;
/// The items a grouped line names before "and N more".
pub const GROUP_NAMES: usize = 2;

/// A line for the HUD: the party gained or lost an item or credits
/// (the original's item-received, item-lost and credits icons, named).
/// Presentation only: derived from [`Query::Inventory`] and
/// [`Query::Equipment`] after [`CoreEvent::ItemsChanged`], and from
/// [`CoreEvent::CreditsChanged`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemNotice {
    /// What happened.
    pub kind: ItemNoticeKind,
    /// The item's name (its tag when it has none); empty for credits; for a
    /// grouped line the first names, joined with ", ".
    pub name: String,
    /// Units, or credits; for a grouped line the different items.
    pub count: u32,
    /// An influence notice of a companion with no creature in the module: the
    /// creature template of their party slot. `name` is then a stand-in, and
    /// whoever can read the template puts the real name there.
    pub template: Option<String>,
}

impl ItemNoticeKind {
    /// The kind as a word for GDScript.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Received => "received",
            Self::Lost => "lost",
            Self::CreditsReceived => "credits_received",
            Self::CreditsLost => "credits_lost",
            Self::ReceivedMany => "received_many",
            Self::LostMany => "lost_many",
            Self::InfluenceGained => "influence_gained",
            Self::InfluenceLost => "influence_lost",
            Self::BonusForcePointsGained => "bonus_force_points_gained",
            Self::BonusForcePointsLost => "bonus_force_points_lost",
        }
    }
}

impl ItemNotice {
    /// The words the HUD shows: "Received: Medpac ×2", "Lost: Datapad",
    /// "Received 50 credits", "Lost 12 items: Blaster, Datapad and 10 more".
    #[must_use]
    pub fn line(&self) -> String {
        let units = if self.count > 1 {
            format!(" \u{d7}{}", self.count)
        } else {
            String::new()
        };
        let group = |verb: &str| {
            let count = self.count as usize;
            let more = count.saturating_sub(GROUP_NAMES.min(count));
            let and_more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            format!("{verb} {} items: {}{and_more}", self.count, self.name)
        };
        match self.kind {
            ItemNoticeKind::Received => format!("Received: {}{units}", self.name),
            ItemNoticeKind::Lost => format!("Lost: {}{units}", self.name),
            ItemNoticeKind::CreditsReceived => format!("Received {} credits", self.count),
            ItemNoticeKind::CreditsLost => format!("Lost {} credits", self.count),
            ItemNoticeKind::ReceivedMany => group("Received"),
            ItemNoticeKind::LostMany => group("Lost"),
            ItemNoticeKind::InfluenceGained => format!("Influence gained: {}", self.name),
            ItemNoticeKind::InfluenceLost => format!("Influence lost: {}", self.name),
            ItemNoticeKind::BonusForcePointsGained => {
                format!("Bonus Force points gained: {}", self.count)
            }
            ItemNoticeKind::BonusForcePointsLost => {
                format!("Bonus Force points lost: {}", self.count)
            }
        }
    }
}

/// Folds a batch of notices (what piled up since the HUD last took them):
/// the same item told twice becomes one line with the units added; credits
/// gained, and credits lost, become one line each; and [`GROUP_FROM`] or
/// more different items gained, or lost, become one grouped line in place
/// of the first. Order otherwise holds.
#[must_use]
pub fn group_item_notices(batch: Vec<ItemNotice>) -> Vec<ItemNotice> {
    let mut merged: Vec<ItemNotice> = Vec::with_capacity(batch.len());
    for n in batch {
        let same = merged.iter_mut().find(|m| {
            m.kind == n.kind
                && match n.kind {
                    ItemNoticeKind::CreditsReceived | ItemNoticeKind::CreditsLost => true,
                    ItemNoticeKind::Received | ItemNoticeKind::Lost => m.name == n.name,
                    ItemNoticeKind::ReceivedMany
                    | ItemNoticeKind::LostMany
                    | ItemNoticeKind::InfluenceGained
                    | ItemNoticeKind::InfluenceLost
                    | ItemNoticeKind::BonusForcePointsGained
                    | ItemNoticeKind::BonusForcePointsLost => false,
                }
        });
        match same {
            Some(m) => m.count = m.count.saturating_add(n.count),
            None => merged.push(n),
        }
    }
    for (single, many) in [
        (ItemNoticeKind::Received, ItemNoticeKind::ReceivedMany),
        (ItemNoticeKind::Lost, ItemNoticeKind::LostMany),
    ] {
        let items: Vec<String> = merged
            .iter()
            .filter(|m| m.kind == single)
            .map(|m| m.name.clone())
            .collect();
        if items.len() < GROUP_FROM {
            continue;
        }
        let Some(first) = merged.iter().position(|m| m.kind == single) else {
            continue;
        };
        merged[first] = ItemNotice {
            kind: many,
            name: items[..GROUP_NAMES.min(items.len())].join(", "),
            count: u32::try_from(items.len()).unwrap_or(u32::MAX),
            template: None,
        };
        merged.retain(|m| m.kind != single);
    }
    merged
}

/// What a stepper derives from a module: the walkmesh triangles for the
/// pick (frontend metres) and the entity behind each frontend index.
pub(super) fn module_caches(
    world: &World,
    snapshot: &WorldSnapshot,
) -> (Vec<[[f64; 3]; 3]>, Vec<EntityId>) {
    let pick_triangles = world
        .module_view()
        .map(|v| {
            let verts: Vec<[f64; 3]> = v
                .walkmesh
                .vertices
                .iter()
                .map(|p| core_to_frontend_m(*p))
                .collect();
            v.walkmesh
                .faces
                .iter()
                .filter_map(|f| {
                    let [a, b, c] = f.vertices;
                    Some([
                        *verts.get(a as usize)?,
                        *verts.get(b as usize)?,
                        *verts.get(c as usize)?,
                    ])
                })
                .collect()
        })
        .unwrap_or_default();
    let mut slots: Vec<EntityId> = world.module_view().map_or_else(
        || snapshot.entities.iter().map(|e| e.id).collect(),
        |v: &ModuleView| v.entities.iter().map(|d| d.id).collect(),
    );
    // Objects the core made at run time (`CreateObject`) have their
    // descriptors in the world, not in the module view. A world that was
    // restored from a Cotoroid save (ADR-0031) already holds some, and no
    // `ObjectCreated` event will announce them: give them their indices here,
    // in creation order after the module's own.
    for d in world.created_descriptors() {
        if !slots.contains(&d.id) {
            slots.push(d.id);
        }
    }
    (pick_triangles, slots)
}

impl Stepper {
    /// Counts the module changes the stepper has followed (0 before the
    /// first). A scene that sees it change rebuilds itself from
    /// [`Stepper::module_view`] and the snapshot.
    #[must_use]
    pub fn module_serial(&self) -> u64 {
        self.items.module_serial
    }

    /// Moves when anything anyone holds changed, by any path (`ItemsChanged`,
    /// ADR-0025 amendment 17), when the party's credits changed, a container
    /// opened or the module changed: a panel that shows items re-reads them
    /// when it moves.
    #[must_use]
    pub fn item_serial(&self) -> u64 {
        self.items.item_serial
    }

    /// Starts this stepper's item serial past `previous`, the serial of the
    /// stepper it replaces (a restore or a new game), so a panel that saw the
    /// old one re-reads.
    pub fn continue_item_serial(&mut self, previous: u64) {
        self.items.item_serial = self.items.item_serial.max(previous.saturating_add(1));
    }

    /// The container the panel shows, if one was opened and not closed.
    #[must_use]
    pub fn container_shown(&self) -> Option<&ContainerShown> {
        self.items.container.as_ref()
    }

    /// Closes the container panel and queues `CloseContainer` for the leader:
    /// the container closes in the core and its `OnClosed` runs (ADR-0045
    /// amendment 1). Returns the command's id, if one was queued.
    pub fn close_container(&mut self) -> Option<CommandId> {
        let shown = self.items.container.take()?;
        self.queue_close_container(shown.container)
    }

    fn queue_close_container(&mut self, container: EntityId) -> Option<CommandId> {
        let actor = self.leader()?;
        Some(self.queue(CoreCommand::CloseContainer { actor, container }))
    }

    /// Whether the inventory panel is open.
    #[must_use]
    pub fn inventory_open(&self) -> bool {
        self.items.inventory_open
    }

    /// Sets whether the inventory panel is open.
    pub fn set_inventory_open(&mut self, open: bool) {
        self.items.inventory_open = open;
    }

    /// Toggles the inventory panel open or closed. Returns the new state.
    pub fn toggle_inventory(&mut self) -> bool {
        self.items.inventory_open = !self.items.inventory_open;
        self.items.inventory_open
    }

    /// The pack of `owner` (a creature, the player or a container), from
    /// the core pure [`Query::Inventory`].
    #[must_use]
    pub fn inventory(&self, owner: EntityId) -> Vec<ItemView> {
        self.world
            .query(&[Query::Inventory { owner }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Inventory(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The equipment of `owner`, from [`Query::Equipment`].
    #[must_use]
    pub fn equipment(&self, owner: EntityId) -> Vec<EquippedView> {
        self.world
            .query(&[Query::Equipment { owner }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Equipment(v) => Some(v),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The party's shared pack (K1 shares one inventory, ADR-0027): the
    /// unworn items of every pack holder ([`World::party_pack_holders`]: the
    /// module's player character first, then the members), in that order
    /// then pack order, each with the creature that holds it. Any member
    /// may equip an item of this pack (the core's pooled rule,
    /// `check_equip`). The player character holds the pack even while a
    /// `SwitchPlayerCharacter` keeps it out of the roster (the Leviathan
    /// escape, ADR-0027 amendment 15, ADR-0058), so the roster alone would
    /// hide everything the switched-in creature picks up.
    #[must_use]
    pub fn party_pack(&self) -> Vec<(EntityId, ItemView)> {
        self.world
            .party_pack_holders()
            .into_iter()
            .flat_map(|m| self.inventory(m).into_iter().map(move |i| (m, i)))
            .collect()
    }

    /// When `item` reached the party's pack, counted up; 0 when not known
    /// (the pack lists those in the order they arrived, before the others).
    #[must_use]
    pub fn arrived(&self, item: ItemId) -> i64 {
        self.world.item(item).map_or(0, |i| i64::from(i.arrived))
    }

    /// Whether `item` is a weapon that uses both hands (the core's rule).
    #[must_use]
    pub fn uses_both_hands(&self, item: ItemId) -> bool {
        self.world.item_uses_both_hands(item)
    }

    /// Which family of weapons `item` belongs to (`None`: no weapon).
    #[must_use]
    pub fn weapon_family(&self, item: ItemId) -> Option<cotoroid_core::items::WeaponFamily> {
        self.world.item_weapon_family(item)
    }

    /// `None` when `item` cannot go in an off hand; otherwise whether it is a
    /// light off-hand weapon for `member` (the core's two-weapon rule).
    #[must_use]
    pub fn light_off_hand(&self, member: EntityId, item: ItemId) -> Option<bool> {
        self.world.item_light_off_hand(member, item)
    }

    /// Whether `item` is an upgrade (a row of `upgrade.2da`).
    #[must_use]
    pub fn is_upgrade(&self, item: ItemId) -> bool {
        self.world.item_is_upgrade(item)
    }

    /// The figures of `item` for the item screens (damage dice, defence, the
    /// attack, damage and defence its properties add, and its property lines).
    #[must_use]
    pub fn item_card(&self, item: ItemId) -> Option<cotoroid_core::items::card::ItemCard> {
        self.world.item_card(item)
    }

    /// The damage of `item` in `slot` of `actor`, the wielder's
    /// bonuses included (read-only). `None` for an item that is no weapon.
    #[must_use]
    pub fn weapon_total(
        &self,
        actor: EntityId,
        item: ItemId,
        slot: u8,
    ) -> Option<cotoroid_core::items::weapon_total::WeaponTotal> {
        self.world.weapon_total(actor, item, slot)
    }

    /// What using `item` does to its holder, one line per effect with its
    /// duration (read-only; a clone of the world runs the use). Empty when
    /// nothing applies.
    #[must_use]
    pub fn item_effects(&self, item: ItemId) -> Vec<String> {
        self.world.item_use_preview(item)
    }

    /// The localized name of a placeable (empty without one).
    #[must_use]
    pub fn placeable_name(&self, id: cotoroid_protocol::EntityId) -> Option<String> {
        self.world.placeable_name(id)
    }

    /// The name of where door `id` leads (`TransitionDestin`), for the
    /// area-transition panel (ADR-0023 amendment 8). Presentation only.
    #[must_use]
    pub fn door_destination(&self, id: cotoroid_protocol::EntityId) -> Option<String> {
        self.world.door_destination(id)
    }

    /// The named trigger exit nearest the leader within `reach_mm`: the
    /// trigger, the ground distance (mm) and the name (ADR-0023 amendment
    /// 10). Presentation only.
    #[must_use]
    pub fn trigger_exit_near(
        &self,
        reach_mm: i64,
    ) -> Option<(cotoroid_protocol::EntityId, i64, String)> {
        self.world.trigger_exit_near(reach_mm)
    }

    /// Whether `item` carries the plot flag.
    #[must_use]
    pub fn is_plot(&self, item: ItemId) -> bool {
        self.world.item_is_plot(item)
    }

    /// Queues `Equip` for `actor` (any party member; the core validates).
    #[must_use]
    pub fn equip_for(&mut self, actor: EntityId, item: ItemId, slot: u8) -> CommandId {
        self.queue(CoreCommand::Equip { actor, item, slot })
    }

    /// Queues `Unequip` for `actor` (any party member; the core validates).
    #[must_use]
    pub fn unequip_for(&mut self, actor: EntityId, item: ItemId) -> CommandId {
        self.queue(CoreCommand::Unequip { actor, item })
    }

    /// The charges left on `item` (0 when it carries none or is unknown), for
    /// the item panels' charge readout. Read-only: the core spends charges.
    #[must_use]
    pub fn item_charges(&self, item: ItemId) -> i32 {
        self.world.item(item).map_or(0, |i| i.charges.max(0))
    }

    /// What `actor` could do with `item`, from [`Query::ItemOptions`]: the
    /// legal slots for that member, and the activation data. `None` when the
    /// item or the actor is unknown.
    #[must_use]
    pub fn item_options(&self, actor: EntityId, item: ItemId) -> Option<ItemOptionsView> {
        self.world
            .query(&[Query::ItemOptions { actor, item }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::ItemOptions(v) => v,
                _ => None,
            })
    }

    /// The leader (the actor of the item panels), if any.
    #[must_use]
    pub fn leader(&self) -> Option<EntityId> {
        self.current.control.leader
    }

    /// Queues `TakeItem` for the shown container.
    ///
    /// # Errors
    ///
    /// No container shown, or no leader.
    pub fn take_item(&mut self, item: ItemId) -> Result<CommandId, ItemUiError> {
        let container = self.shown_container()?;
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.queue(CoreCommand::TakeItem {
            actor,
            container,
            item,
        }))
    }

    /// Queues `TakeAll` for the shown container.
    ///
    /// # Errors
    ///
    /// No container shown, or no leader.
    pub fn take_all(&mut self) -> Result<CommandId, ItemUiError> {
        let container = self.shown_container()?;
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.queue(CoreCommand::TakeAll { actor, container }))
    }

    /// Queues `PutItem` of a party pack item into the shown container.
    ///
    /// # Errors
    ///
    /// No container shown, or no leader.
    pub fn put_item(&mut self, item: ItemId) -> Result<CommandId, ItemUiError> {
        let container = self.shown_container()?;
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.queue(CoreCommand::PutItem {
            actor,
            container,
            item,
        }))
    }

    /// Queues `Equip` for the leader.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn equip(&mut self, item: ItemId, slot: u8) -> Result<CommandId, ItemUiError> {
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.queue(CoreCommand::Equip { actor, item, slot }))
    }

    /// Queues `Unequip` for the leader.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn unequip(&mut self, item: ItemId) -> Result<CommandId, ItemUiError> {
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.queue(CoreCommand::Unequip { actor, item }))
    }

    /// Schedules a `TakeItem` (`item` given) or `TakeAll` of the leader from
    /// the container at entity index `index`, at core tick `tick`
    /// (verification scripts; same meaning as `cotoroid-cli module run
    /// --take TICK:#INDEX[:ITEM|all]`).
    ///
    /// # Errors
    ///
    /// No entity at `index`, or no leader.
    pub fn schedule_take(
        &mut self,
        tick: u64,
        index: usize,
        item: Option<ItemId>,
    ) -> Result<CommandId, ItemUiError> {
        let container = *self.slots.get(index).ok_or(ItemUiError::UnknownEntity)?;
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        let command = match item {
            Some(item) => CoreCommand::TakeItem {
                actor,
                container,
                item,
            },
            None => CoreCommand::TakeAll { actor, container },
        };
        Ok(self.schedule_command(tick, command))
    }

    /// Schedules an `Equip` of the leader at core tick `tick` (same meaning
    /// as `cotoroid-cli module run --equip TICK:ITEM:SLOT`).
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn schedule_equip(
        &mut self,
        tick: u64,
        item: ItemId,
        slot: u8,
    ) -> Result<CommandId, ItemUiError> {
        let actor = self.leader().ok_or(ItemUiError::NoLeader)?;
        Ok(self.schedule_command(tick, CoreCommand::Equip { actor, item, slot }))
    }

    fn shown_container(&self) -> Result<EntityId, ItemUiError> {
        self.items
            .container
            .as_ref()
            .map(|c| c.container)
            .ok_or(ItemUiError::NoContainer)
    }

    /// Reads the item events of a tick, given the commands the tick applied
    /// and the party after it (`self.current` is still the snapshot before
    /// the tick): a container opening replaces the panel content, a move
    /// refreshes it.
    pub(super) fn note_item_events(
        &mut self,
        events: &[CoreEvent],
        commands: &[Command],
        party: &[EntityId],
    ) {
        // What the player took out of a container, a corpse or the floor
        // this tick: the player chose it, so it is no "Received" notice
        // even when the panel closed in the same frame
        // as the take (the take-all key takes and closes).
        let looted_from: Vec<EntityId> = commands
            .iter()
            .filter_map(|c| match &c.body {
                CoreCommand::TakeItem { container, .. }
                | CoreCommand::TakeAll { container, .. } => Some(*container),
                _ => None,
            })
            .collect();
        let looted: Vec<(ItemId, u32)> = events
            .iter()
            .filter_map(|e| match e {
                CoreEvent::ItemMoved {
                    held_as,
                    from: ItemPlace::Inventory(from),
                    units,
                    ..
                } if looted_from.contains(from) => Some((*held_as, *units)),
                _ => None,
            })
            .collect();
        // Units a script made or destroyed and asked not to tell
        // (ADR-0025 amendment 24).
        let hidden = |came: bool| {
            events.iter().filter_map(move |e| match e {
                CoreEvent::ItemNoticeHidden {
                    item,
                    units,
                    gained,
                    ..
                } if *gained == came => Some((*item, *units)),
                _ => None,
            })
        };
        let untold_gains: Vec<(ItemId, u32)> = looted.iter().copied().chain(hidden(true)).collect();
        let untold_losses: Vec<(ItemId, u32)> = hidden(false).collect();
        // Credits taken out of a container stop being items when the party
        // gets them (ADR-0037 decision 7): a looted move the party holds no
        // item for afterwards was credits, and its units are not told either.
        let mut looted_credits: u64 = if looted.is_empty() {
            0
        } else {
            let held = self.party_tally(party).keys;
            looted
                .iter()
                .filter(|(item, _)| !held.contains_key(item))
                .map(|(_, units)| u64::from(*units))
                .sum()
        };
        let mut items_changed = false;
        for event in events {
            match event {
                CoreEvent::ItemsChanged { .. } => items_changed = true,
                CoreEvent::CreditsChanged { delta, .. } if *delta != 0 && self.notices_told() => {
                    let mut magnitude = delta.unsigned_abs();
                    if *delta > 0 {
                        let taken = magnitude.min(looted_credits);
                        looted_credits -= taken;
                        magnitude -= taken;
                        if magnitude == 0 {
                            continue;
                        }
                    }
                    let count = u32::try_from(magnitude).unwrap_or(u32::MAX);
                    self.items.notices.push(ItemNotice {
                        kind: if *delta > 0 {
                            ItemNoticeKind::CreditsReceived
                        } else {
                            ItemNoticeKind::CreditsLost
                        },
                        name: String::new(),
                        count,
                        template: None,
                    });
                }
                // (v46, ADR-0066) A companion's influence moved: told by name, with
                // no figure (the original shows none). The creature's display name,
                // else the name of their party slot's template (read by the node,
                // which has the resources), else "a companion".
                CoreEvent::InfluenceChanged {
                    npc,
                    creature,
                    change,
                    ..
                } if *change != 0 => {
                    let name = creature
                        .and_then(|c| self.creature_display_name(c))
                        .filter(|n| !n.is_empty());
                    let template = if name.is_some() {
                        None
                    } else {
                        self.world
                            .party()
                            .slot(*npc)
                            .and_then(|s| s.template.clone())
                    };
                    let name = name.unwrap_or_else(|| "a companion".to_owned());
                    self.items.notices.push(ItemNotice {
                        kind: if *change > 0 {
                            ItemNoticeKind::InfluenceGained
                        } else {
                            ItemNoticeKind::InfluenceLost
                        },
                        name,
                        count: 1,
                        template,
                    });
                }
                // (v46, ADR-0066) The player's own bonus Force
                // points moved: told with the figure of the change.
                CoreEvent::BonusForcePointsChanged { change, .. } if *change != 0 => {
                    self.items.notices.push(ItemNotice {
                        kind: if *change > 0 {
                            ItemNoticeKind::BonusForcePointsGained
                        } else {
                            ItemNoticeKind::BonusForcePointsLost
                        },
                        name: String::new(),
                        count: change.unsigned_abs(),
                        template: None,
                    });
                }
                // Components and chemicals picked up become pool
                // units: told as a gain, like an item. The station's own gains
                // (a breakdown) show on its screen.
                CoreEvent::CraftPiecesChanged { piece, delta, .. }
                    if *delta > 0 && self.notices_told() && !self.upgrade_screen_open() =>
                {
                    self.items.notices.push(ItemNotice {
                        kind: ItemNoticeKind::Received,
                        name: match piece {
                            cotoroid_protocol::CraftPiece::Chemicals => "Chemicals",
                            _ => "Components",
                        }
                        .to_owned(),
                        count: u32::try_from(*delta).unwrap_or(u32::MAX),
                        template: None,
                    });
                }
                _ => {}
            }
        }
        // A module change gives the party the new module's handles, and the
        // snapshot this tick is read against still holds the old ones, which
        // answer nothing: compared now, every companion's worn gear would be
        // told as lost. `follow_module_change` takes a fresh tally instead.
        let module_changed = events
            .iter()
            .any(|e| matches!(e, CoreEvent::ModuleChanged { .. }));
        if items_changed && !module_changed {
            self.note_tally_change(&untold_gains, &untold_losses, party);
        }
        // A companion who leaves takes their gear and one who joins brings
        // theirs: neither is a gain or a loss. Read
        // against the old members, a member who left would answer nothing
        // and their gear would be told as lost; a new tally of the new
        // members is taken quietly instead, on the tick the party changes.
        if !module_changed
            && self
                .items
                .tally
                .as_ref()
                .is_some_and(|t| t.members.as_slice() != party)
        {
            self.items.tally = Some(self.party_tally(party));
        }
        for event in events {
            match event {
                CoreEvent::ContainerOpened {
                    container, items, ..
                } => {
                    self.items.openings += 1;
                    self.items.item_serial += 1;
                    // One panel: the container it showed before is left.
                    if let Some(left) = self.items.container.take()
                        && left.container != *container
                    {
                        let _ = self.queue_close_container(left.container);
                    }
                    self.items.container = Some(ContainerShown {
                        serial: self.items.openings,
                        container: *container,
                        items: items.clone(),
                    });
                }
                // Every item change of the tick, whatever made it, ends in
                // one `ItemsChanged`; credits are shown beside the items.
                CoreEvent::ItemsChanged { .. }
                | CoreEvent::CreditsChanged { .. }
                | CoreEvent::CraftPiecesChanged { .. } => {
                    self.items.item_serial += 1;
                }
                _ => {}
            }
        }
        if let Some(shown) = self.items.container.as_ref() {
            let items = self.inventory(shown.container);
            if let Some(shown) = self.items.container.as_mut() {
                shown.items = items;
            }
        }
    }

    /// Takes the item notices since the last call, oldest first, folded by
    /// [`group_item_notices`]: a HUD that takes them only when it has room
    /// gets one line for what piled up meanwhile.
    pub fn take_item_notices(&mut self) -> Vec<ItemNotice> {
        group_item_notices(std::mem::take(&mut self.items.notices))
    }

    /// Records what the party holds now without a notice (a new stepper: a
    /// game loaded or begun).
    pub(super) fn prime_item_tally(&mut self) {
        let party = self.current.control.party.clone();
        self.items.tally = Some(self.party_tally(&party));
    }

    /// What the party holds now: every member's pack and worn items, and the
    /// pack of a holder out of the roster (the player character while a
    /// switch keeps it out, ADR-0058). `members` stays the roster: a change
    /// of it retakes the tally quietly.
    fn party_tally(&self, party: &[EntityId]) -> PartyTally {
        let members = party.to_vec();
        let mut holders = members.clone();
        for h in self.world.party_pack_holders() {
            if !holders.contains(&h) {
                holders.push(h);
            }
        }
        let mut units: BTreeMap<(String, String), (u32, bool)> = BTreeMap::new();
        let mut keys = BTreeMap::new();
        for m in &holders {
            let worn = self.equipment(*m).into_iter().map(|e| e.item);
            for item in self.inventory(*m).into_iter().chain(worn) {
                let name = item
                    .text
                    .name
                    .clone()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| item.tag.clone());
                let key = (item.tag.clone(), name);
                let row = units.entry(key.clone()).or_insert((0, false));
                row.0 = row.0.saturating_add(item.stack.max(1));
                row.1 |= item.usable;
                keys.insert(item.item, key);
            }
        }
        PartyTally {
            members,
            units,
            keys,
        }
    }

    /// Whether item and credit changes are told now: not while a store's or
    /// a container's panel shows the moves itself (no
    /// "Received" for what is taken out of a container). The upgrade screen
    /// shows what left the party, so a loss is not told then either.
    fn notices_told(&self) -> bool {
        self.store.shown.is_none() && self.items.container.is_none()
    }

    /// Compares what the party holds with the last tally and queues a notice
    /// per item whose units changed. A change of party members takes a new
    /// tally without notices (a companion arrives with their own gear). A
    /// usable item that runs down (a medpac used) is not told, nor are the
    /// units in `looted` (an item the party now holds as, and the units the
    /// player took into it this tick).
    fn note_tally_change(
        &mut self,
        looted: &[(ItemId, u32)],
        hidden_losses: &[(ItemId, u32)],
        party: &[EntityId],
    ) {
        let now = self.party_tally(party);
        let Some(before) = self.items.tally.replace(now.clone()) else {
            return;
        };
        if before.members != now.members || !self.notices_told() {
            return;
        }
        let losses_told = !self.upgrade_screen_open();
        let (received, lost) = tally_diff(&before, &now, looted, hidden_losses, losses_told);
        for (name, count) in received {
            self.items.notices.push(ItemNotice {
                kind: ItemNoticeKind::Received,
                name,
                count,
                template: None,
            });
        }
        for (name, count) in lost {
            self.items.notices.push(ItemNotice {
                kind: ItemNoticeKind::Lost,
                name,
                count,
                template: None,
            });
        }
    }

    /// Recomputes what the stepper derived from the module after a
    /// [`CoreEvent::ModuleChanged`] and forgets what belonged to the old one.
    pub(super) fn follow_module_change(&mut self) {
        let (pick_triangles, slots) = module_caches(&self.world, &self.current);
        self.pick_triangles = pick_triangles;
        self.slots = slots;
        self.paths.clear();
        self.animations.clear();
        self.door_sides.clear();
        self.scripted_ready.clear();
        self.combat_ui.reset();
        // The effects that travelled with the player still hold (41b).
        self.restore_poses();
        // An area shown again: its people are in the loops their scripts left
        // them in.
        self.restore_open_loops();
        self.items.container = None;
        self.items.inventory_open = false;
        // The core closes an open store with the module change; forget the
        // panel even if its event was missed.
        self.store.shown = None;
        self.items.module_serial += 1;
        self.items.item_serial += 1;
        // The entities of the old module are gone: nothing to interpolate
        // from.
        self.previous = self.current.clone();
        // What the party holds under its new handles, without a notice: the
        // party carried everything across.
        self.prime_item_tally();
    }

    /// The commands queued for the next tick, for tests.
    #[must_use]
    pub fn queued_commands(&self) -> &[Command] {
        &self.pending
    }
}

/// An item name and a count of units.
type Units = (String, u32);

/// What changed between two tallies of the same party, as `(name, units)`:
/// the items gained, less the units the player took this tick (`looted`: an
/// item the party now holds them as, and the units), and, when `losses_told`,
/// the items lost that are not usable (a medpac used runs down untold), less
/// the units a script took away untold (`hidden_losses`: an item the party held
/// them as before, and the units).
fn tally_diff(
    before: &PartyTally,
    now: &PartyTally,
    looted: &[(ItemId, u32)],
    hidden_losses: &[(ItemId, u32)],
    losses_told: bool,
) -> (Vec<Units>, Vec<Units>) {
    let mut taken: BTreeMap<&(String, String), u32> = BTreeMap::new();
    for (held_as, count) in looted {
        if let Some(key) = now.keys.get(held_as) {
            let row = taken.entry(key).or_insert(0);
            *row = row.saturating_add(*count);
        }
    }
    let mut hidden: BTreeMap<&(String, String), u32> = BTreeMap::new();
    for (held_as, count) in hidden_losses {
        if let Some(key) = before.keys.get(held_as) {
            let row = hidden.entry(key).or_insert(0);
            *row = row.saturating_add(*count);
        }
    }
    let told_lost = |key: &(String, String), units: u32| {
        let told = units.saturating_sub(hidden.get(key).copied().unwrap_or(0));
        (told > 0).then(|| (key.1.clone(), told))
    };
    let mut received = Vec::new();
    let mut lost = Vec::new();
    for (key, (units, usable)) in &now.units {
        let had = before.units.get(key).map_or(0, |r| r.0);
        let gained = units.saturating_sub(had);
        let told = gained.saturating_sub(taken.get(key).copied().unwrap_or(0));
        if told > 0 {
            received.push((key.1.clone(), told));
        }
        if *units < had && losses_told && !usable {
            lost.extend(told_lost(key, had - units));
        }
    }
    for (key, (had, usable)) in &before.units {
        if !now.units.contains_key(key) && losses_told && !usable {
            lost.extend(told_lost(key, *had));
        }
    }
    (received, lost)
}

#[cfg(test)]
mod tests {
    use super::{ItemId, PartyTally, tally_diff};

    /// A tally of one member holding `(tag, units, item ids)` rows.
    fn tally(rows: &[(&str, u32, &[u32])]) -> PartyTally {
        let mut t = PartyTally::default();
        for (tag, units, ids) in rows {
            let key = ((*tag).to_owned(), (*tag).to_owned());
            t.units.insert(key.clone(), (*units, false));
            for id in *ids {
                t.keys.insert(ItemId(*id), key.clone());
            }
        }
        t
    }

    #[test]
    fn a_gift_is_told_but_what_the_player_took_is_not() {
        let before = tally(&[("medpac", 2, &[1])]);
        let now = tally(&[
            ("medpac", 7, &[1]),
            ("sword", 1, &[2]),
            ("crystal", 1, &[3]),
        ]);
        // Five medpacs and the sword came out of a container; the crystal was
        // given.
        let (received, lost) =
            tally_diff(&before, &now, &[(ItemId(1), 5), (ItemId(2), 1)], &[], true);
        assert_eq!(received, vec![("crystal".to_owned(), 1)]);
        assert!(lost.is_empty());
        // The same gains with nothing taken are all told.
        let (received, _) = tally_diff(&before, &now, &[], &[], true);
        assert_eq!(
            received,
            vec![
                ("crystal".to_owned(), 1),
                ("medpac".to_owned(), 5),
                ("sword".to_owned(), 1),
            ]
        );
    }

    #[test]
    fn a_take_into_a_stack_that_also_got_a_gift_tells_only_the_gift() {
        let before = tally(&[("medpac", 2, &[1])]);
        let now = tally(&[("medpac", 6, &[1])]);
        let (received, _) = tally_diff(&before, &now, &[(ItemId(1), 3)], &[], true);
        assert_eq!(received, vec![("medpac".to_owned(), 1)]);
    }

    #[test]
    fn a_bonus_force_points_change_is_told_with_its_figure() {
        use super::super::StepperConfig;
        use super::{ItemNotice, ItemNoticeKind, group_item_notices};
        use cotoroid_protocol::{CoreEvent, EntityId, Tick};
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let mut s = super::Stepper::with_world(loaded.world, StepperConfig::new(0));
        let event = |bonus, change| CoreEvent::BonusForcePointsChanged {
            tick: Tick(1),
            creature: EntityId::new(9, 9),
            bonus,
            change,
        };
        s.note_item_events(&[event(10, 10), event(0, -10), event(0, 0)], &[], &[]);
        let told = group_item_notices(s.take_item_notices());
        let lines: Vec<String> = told.iter().map(ItemNotice::line).collect();
        assert_eq!(
            lines,
            vec![
                "Bonus Force points gained: 10".to_owned(),
                "Bonus Force points lost: 10".to_owned()
            ],
            "none for a change of 0"
        );
        assert_eq!(told[0].kind, ItemNoticeKind::BonusForcePointsGained);
        assert_eq!(told[0].kind.word(), "bonus_force_points_gained");
        assert_eq!(told[1].kind.word(), "bonus_force_points_lost");
    }

    /// Units a KotOR II script moved untold are left out,
    /// the rest of the same item is told.
    #[test]
    fn units_a_script_hides_are_not_told() {
        let before = tally(&[("robe", 1, &[1]), ("key", 3, &[2])]);
        let now = tally(&[("key", 1, &[2]), ("saber", 1, &[3])]);
        let (received, lost) = tally_diff(
            &before,
            &now,
            &[(ItemId(3), 1)],
            &[(ItemId(1), 1), (ItemId(2), 1)],
            true,
        );
        assert!(received.is_empty());
        assert_eq!(lost, vec![("key".to_owned(), 1)]);
    }

    #[test]
    fn an_influence_change_is_told_by_name_and_without_a_figure() {
        use super::super::StepperConfig;
        use super::{ItemNotice, ItemNoticeKind, group_item_notices};
        use cotoroid_protocol::{CoreEvent, EntityId, Tick};
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        let mut s = super::Stepper::with_world(loaded.world, StepperConfig::new(0));
        let event = |change| CoreEvent::InfluenceChanged {
            tick: Tick(1),
            npc: 3,
            creature: Some(EntityId::new(9, 9)),
            influence: 50,
            change,
        };
        s.note_item_events(&[event(4), event(-2), event(0)], &[], &[]);
        let told = group_item_notices(s.take_item_notices());
        // Two notices (no merge, none for 0); the creature is unknown here.
        let lines: Vec<String> = told.iter().map(ItemNotice::line).collect();
        assert_eq!(
            lines,
            vec![
                "Influence gained: a companion".to_owned(),
                "Influence lost: a companion".to_owned()
            ]
        );
        assert_eq!(told[0].kind, ItemNoticeKind::InfluenceGained);
        assert_eq!(told[0].kind.word(), "influence_gained");
        assert_eq!(told[0].template, None, "no party slot, nothing to ask");
        // A companion of the party table who is not here: their template is
        // handed on, for the node to read the name from.
        s.world
            .party_add_available(3, Some("made_up_npc".to_owned()), None);
        s.note_item_events(&[event(4)], &[], &[]);
        let told = s.take_item_notices();
        assert_eq!(told[0].template.as_deref(), Some("made_up_npc"));
    }
}

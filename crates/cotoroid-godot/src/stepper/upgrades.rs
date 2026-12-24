// SPDX-License-Identifier: GPL-3.0-or-later

//! The upgrade screen in the stepper (protocol v30, ADR-0030 amendment 5,
//! `specs/items.md` section 16). Engine-free, like the rest of the stepper;
//! `world/upgrades_api.rs` forwards these calls to GDScript.
//!
//! * The screen is the core's: [`PlayContext::UpgradeScreen`] in the control
//!   view while it is open (a script's `ShowUpgradeScreen`), the party's
//!   upgradeable items from [`Query::UpgradeScreen`], one item's slots, what
//!   they hold, which pack items fit and which properties wait for an upgrade
//!   from [`Query::UpgradeItem`], and three commands
//!   ([`CoreCommand::InstallUpgrade`], [`CoreCommand::RemoveUpgrade`],
//!   [`CoreCommand::CloseUpgradeScreen`]). The core validates every one and
//!   decides every fit; nothing here works out a rule.
//! * **Holding the clock** is the party screen's rule (`holds_clock` in
//!   `party_screen.rs`): with [`Stepper::set_hold_clock_for_screens`] on, an
//!   open screen runs no tick and a queued command is applied at the current
//!   tick. The flag is off by default, so a headless run never pauses.
//! * The panel's one-line message names the last install or removal (from the
//!   core's events) or the last refusal (from the command's result).
//!   [`Stepper::upgrade_change_serial`] counts everything that can change what
//!   the panel shows, so it rebuilds only when the core's numbers moved.

use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, CraftScreenView, EntityId, ItemId,
    PlayContext, Query, QueryResult, UpgradeItemView, UpgradeScreenView,
};

use super::{Stepper, reject_name};

/// Why an upgrade command could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UpgradeUiError {
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
}

/// The upgrade screen state of a stepper.
#[derive(Debug, Default)]
pub(super) struct UpgradeUi {
    /// Screens opened so far.
    openings: u64,
    /// Counts everything that can change what the panel shows.
    changes: u64,
    /// Commands the panel sent that have no result yet, with their kind.
    waiting: Vec<(CommandId, &'static str)>,
    /// The panel's one-line message.
    message: String,
    /// Counts message changes.
    message_serial: u64,
}

impl UpgradeUi {
    fn say(&mut self, text: String) {
        self.message = text;
        self.message_serial += 1;
        self.changes += 1;
    }
}

impl Stepper {
    /// Whether the latest snapshot says the upgrade screen is open.
    #[must_use]
    pub fn upgrade_screen_open(&self) -> bool {
        matches!(self.current.control.context, PlayContext::UpgradeScreen)
    }

    /// Counts screens opened so far (0 before the first): a panel shows
    /// itself fresh (selection reset) when it changes.
    #[must_use]
    pub fn upgrade_screen_serial(&self) -> u64 {
        self.upgrades.openings
    }

    /// Counts everything that can change what the panel shows: an opening, an
    /// install or removal, an item move, an equip or unequip, a message.
    #[must_use]
    pub fn upgrade_change_serial(&self) -> u64 {
        self.upgrades.changes
    }

    /// The panel's message (empty after an opening or a close).
    #[must_use]
    pub fn upgrade_message(&self) -> &str {
        &self.upgrades.message
    }

    /// Counts changes of [`Stepper::upgrade_message`].
    #[must_use]
    pub fn upgrade_message_serial(&self) -> u64 {
        self.upgrades.message_serial
    }

    /// The open screen, from the core's pure [`Query::UpgradeScreen`].
    #[must_use]
    pub fn upgrade_screen_view(&self) -> Option<UpgradeScreenView> {
        self.world
            .query(&[Query::UpgradeScreen])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::UpgradeScreen(view) => view,
                _ => None,
            })
    }

    /// (v44, ADR-0065) The item creation side of the open screen, from the
    /// core's pure [`Query::CraftScreen`]; `None` while no screen is open and
    /// in a game without crafting (KotOR I).
    #[must_use]
    pub fn craft_screen_view(&self) -> Option<CraftScreenView> {
        self.world
            .query(&[Query::CraftScreen])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::CraftScreen(view) => view,
                _ => None,
            })
    }

    /// What a screen shows for skill `row`: the talk table's name for its
    /// `skills.2da` `name`, else the row's label; `None` when the table has
    /// no such row.
    #[must_use]
    pub fn skill_name(&self, row: i32) -> Option<String> {
        let skill = cotoroid_rules::SkillId(u32::try_from(row).ok()?);
        let r = self.world.rules()?.skills.get(skill)?;
        self.help_text(r.name_strref).or_else(|| r.label.clone())
    }

    /// One item's slots, from the core's pure [`Query::UpgradeItem`].
    #[must_use]
    pub fn upgrade_item_view(&self, item: ItemId) -> Option<UpgradeItemView> {
        self.world
            .query(&[Query::UpgradeItem { item }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::UpgradeItem(view) => view,
                _ => None,
            })
    }

    /// (ADR-0030 amendment 16) The card `host` would have with `upgrade`
    /// installed in `slot`, or with the slot emptied (`None`).
    #[must_use]
    pub fn upgrade_preview_card(
        &self,
        host: ItemId,
        slot: u8,
        upgrade: Option<ItemId>,
    ) -> Option<cotoroid_core::items::card::ItemCard> {
        self.world.upgrade_preview_card(host, slot, upgrade)
    }

    /// The name of the benched companion wearing `item`, if any.
    #[must_use]
    pub fn benched_wearer_name(&self, item: ItemId) -> Option<String> {
        self.world.benched_wearer_name(item)
    }

    /// The name a player reads for creature `id` (the player's own name, a
    /// companion's first and last name).
    #[must_use]
    pub fn creature_display_name(&self, id: EntityId) -> Option<String> {
        self.world.creature_display_name(id)
    }

    /// The icon of the upgrade of row `row` installed in `host`, if any.
    #[must_use]
    pub fn installed_upgrade_icon_resref(&self, host: ItemId, row: u16) -> Option<String> {
        self.world.installed_upgrade_icon_resref(host, row)
    }

    /// The icon of the colour crystal saber `host` holds now, if any.
    #[must_use]
    pub fn colour_crystal_icon_resref(&self, host: ItemId) -> Option<String> {
        self.world.colour_crystal_icon_resref(host)
    }

    fn upgrade_actor(&self) -> Result<EntityId, UpgradeUiError> {
        self.leader().ok_or(UpgradeUiError::NoLeader)
    }

    /// Queues `InstallUpgrade` of the pack item `upgrade` into slot `slot` of
    /// `host` for the leader. The core validates it.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn install_upgrade(
        &mut self,
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
    ) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::InstallUpgrade {
            actor,
            host,
            slot,
            upgrade,
        });
        self.upgrades.waiting.push((id, "install"));
        Ok(id)
    }

    /// (v45) Queues `InstallUpgradeUnequipping`: `InstallUpgrade` that also
    /// takes a worn host off its wearer, sent after the player confirmed the
    /// `would_unequip` refusal.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn install_upgrade_unequipping(
        &mut self,
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
    ) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::InstallUpgradeUnequipping {
            actor,
            host,
            slot,
            upgrade,
        });
        self.upgrades.waiting.push((id, "install"));
        Ok(id)
    }

    /// Queues `RemoveUpgrade` of slot `slot` of `host` for the leader.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn remove_upgrade(&mut self, host: ItemId, slot: u8) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::RemoveUpgrade { actor, host, slot });
        self.upgrades.waiting.push((id, "remove"));
        Ok(id)
    }

    /// (v44) Queues `CraftItem` of recipe `recipe` for the leader. The core
    /// validates it.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn craft_item(&mut self, recipe: u16) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::CraftItem { actor, recipe });
        self.upgrades.waiting.push((id, "craft"));
        Ok(id)
    }

    /// (v44) Queues `BreakDownItem` of the pack item `item` for the leader.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn break_down_item(&mut self, item: ItemId) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::BreakDownItem { actor, item });
        self.upgrades.waiting.push((id, "break down"));
        Ok(id)
    }

    /// Queues `CloseUpgradeScreen` for the leader.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn close_upgrade_screen(&mut self) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        let id = self.queue(CoreCommand::CloseUpgradeScreen { actor });
        self.upgrades.waiting.push((id, "close"));
        Ok(id)
    }

    /// Schedules `InstallUpgrade` at core tick `tick` (verification scripts).
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn schedule_install_upgrade(
        &mut self,
        tick: u64,
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
    ) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::InstallUpgrade {
                actor,
                host,
                slot,
                upgrade,
            },
        ))
    }

    /// Schedules `RemoveUpgrade` at core tick `tick` (verification scripts).
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn schedule_remove_upgrade(
        &mut self,
        tick: u64,
        host: ItemId,
        slot: u8,
    ) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        Ok(self.schedule_command(tick, CoreCommand::RemoveUpgrade { actor, host, slot }))
    }

    /// Schedules `CloseUpgradeScreen` at core tick `tick` (verification scripts).
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn schedule_close_upgrade_screen(
        &mut self,
        tick: u64,
    ) -> Result<CommandId, UpgradeUiError> {
        let actor = self.upgrade_actor()?;
        Ok(self.schedule_command(tick, CoreCommand::CloseUpgradeScreen { actor }))
    }

    /// Reads the upgrade events of a tick: an opening or closing resets the
    /// message, an install or removal says what happened, any item change
    /// (`ItemsChanged`) marks the panel stale, and a refused upgrade command
    /// becomes the panel's message.
    pub(super) fn note_upgrade_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::UpgradeScreenOpened { .. } => {
                    self.upgrades.openings += 1;
                    self.upgrades.message.clear();
                    self.upgrades.message_serial += 1;
                    self.upgrades.changes += 1;
                }
                CoreEvent::UpgradeScreenClosed { .. } => {
                    self.upgrades.message.clear();
                    self.upgrades.message_serial += 1;
                    self.upgrades.changes += 1;
                }
                CoreEvent::UpgradeInstalled {
                    slot, row, host, ..
                } => self.upgrades.say(format!(
                    "installed upgrade row {row} in slot {slot} of item {}",
                    host.0
                )),
                CoreEvent::UpgradeRemoved {
                    slot, row, host, ..
                } => self.upgrades.say(format!(
                    "removed upgrade row {row} from slot {slot} of item {}",
                    host.0
                )),
                CoreEvent::ItemCrafted { recipe, spent, .. } => self
                    .upgrades
                    .say(format!("crafted recipe {recipe} for {spent} pieces")),
                CoreEvent::ItemBrokenDown { item, gained, .. } => self
                    .upgrades
                    .say(format!("broke down item {} into {gained} pieces", item.0)),
                CoreEvent::ItemsChanged { .. } => self.upgrades.changes += 1,
                _ => {}
            }
        }
        self.settle_upgrade_commands();
    }

    /// Turns the results of the commands the panel sent into its message: a
    /// refusal says why; an accepted one needs no words of its own (the
    /// events above speak).
    fn settle_upgrade_commands(&mut self) {
        let waiting = std::mem::take(&mut self.upgrades.waiting);
        for (id, kind) in waiting {
            match self.results.get(&id).map(|(_, o)| *o) {
                Some(CommandOutcome::Rejected(reason)) => {
                    self.upgrades
                        .say(format!("{kind} refused: {}", reject_name(reason)));
                }
                Some(_) => {}
                None => self.upgrades.waiting.push((id, kind)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{RejectReason, Tick, UpgradeRefusal};

    use super::super::{StepperConfig, party_screen::holds_clock};
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn module_stepper() -> Stepper {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        let loaded =
            cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
                .unwrap();
        Stepper::with_world(
            loaded.world,
            StepperConfig {
                record: true,
                ..StepperConfig::new(0)
            },
        )
    }

    /// A stepper whose latest snapshot says the screen is open. The synthetic
    /// world has no screen (only a script opens one), so the core refuses the
    /// commands; that is what these tests look at. The real screen is in the
    /// core's `tests/upgrades.rs`.
    fn screen_stepper(hold: bool) -> Stepper {
        let mut s = module_stepper();
        s.set_hold_clock_for_screens(hold);
        s.current.control.context = PlayContext::UpgradeScreen;
        s
    }

    #[test]
    fn the_hold_needs_the_flag_and_the_screen() {
        assert!(!holds_clock(false, &PlayContext::UpgradeScreen, false));
        assert!(holds_clock(true, &PlayContext::UpgradeScreen, false));
        assert!(!holds_clock(true, &PlayContext::World, false));
    }

    #[test]
    fn the_screen_is_closed_by_default() {
        let s = module_stepper();
        assert!(!s.upgrade_screen_open());
        assert_eq!(s.upgrade_screen_serial(), 0);
        assert_eq!(s.upgrade_screen_view(), None);
        assert_eq!(s.upgrade_item_view(ItemId(1)), None);
    }

    #[test]
    fn the_refusals_have_readable_names() {
        assert_eq!(
            reject_name(RejectReason::NoUpgradeScreen),
            "no_upgrade_screen"
        );
        for (r, name) in [
            (UpgradeRefusal::NoSuchItem, "no_such_item"),
            (UpgradeRefusal::NotPossessed, "not_possessed"),
            (UpgradeRefusal::NoSlots, "no_slots"),
            (UpgradeRefusal::NoSuchSlot, "no_such_slot"),
            (UpgradeRefusal::NotAnUpgrade, "not_an_upgrade"),
            (UpgradeRefusal::WrongType, "wrong_type"),
            (UpgradeRefusal::SlotFilled, "slot_filled"),
            (UpgradeRefusal::SlotEmpty, "slot_empty"),
            (UpgradeRefusal::AlreadyInstalled, "already_installed"),
            (UpgradeRefusal::CannotEmpty, "cannot_empty"),
            (UpgradeRefusal::LevelTooHigh, "level_too_high"),
            (UpgradeRefusal::WouldUnequip, "would_unequip"),
        ] {
            assert_eq!(
                reject_name(RejectReason::CannotUpgrade(r)),
                format!("cannot_upgrade:{name}")
            );
        }
    }

    #[test]
    fn events_count_openings_and_say_what_happened() {
        let mut s = module_stepper();
        s.note_upgrade_events(&[CoreEvent::UpgradeScreenOpened {
            tick: Tick(1),
            selected: None,
            station: cotoroid_protocol::CraftStation::Workbench,
            creation_disabled: false,
            upgrade_disabled: false,
        }]);
        assert_eq!(s.upgrade_screen_serial(), 1);
        let before = s.upgrade_change_serial();
        s.note_upgrade_events(&[CoreEvent::UpgradeInstalled {
            tick: Tick(2),
            actor: EntityId::new(0, 0),
            host: ItemId(4),
            slot: 1,
            upgrade_type: 2,
            row: 7,
            base_item: 9,
        }]);
        assert!(s.upgrade_change_serial() > before);
        assert!(s.upgrade_message().starts_with("installed upgrade row 7"));
        s.note_upgrade_events(&[CoreEvent::UpgradeScreenClosed { tick: Tick(3) }]);
        assert_eq!(s.upgrade_message(), "");
        assert_eq!(s.upgrade_screen_serial(), 1);
    }

    #[test]
    fn a_held_screen_applies_the_commands_at_the_current_tick_and_the_core_decides() {
        let mut s = screen_stepper(true);
        assert!(s.upgrade_screen_open() && s.clock_is_held());
        let before = s.tick();
        let install = s.install_upgrade(ItemId(1), 0, ItemId(2)).unwrap();
        let remove = s.remove_upgrade(ItemId(1), 0).unwrap();
        let close = s.close_upgrade_screen().unwrap();
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 0);
        assert_eq!(s.tick(), before, "the answers are applied, not stepped");
        assert!(s.pending_commands().is_empty());
        // No real screen is open in this world: the core refuses all three.
        for id in [install, remove, close] {
            assert_eq!(
                s.result(id),
                Some((
                    before,
                    CommandOutcome::Rejected(RejectReason::NoUpgradeScreen)
                ))
            );
        }
        assert_eq!(s.upgrade_message(), "close refused: no_upgrade_screen");
        assert_eq!(s.command_log().len(), 1, "one tick's batch");
        assert_eq!(s.command_log()[0].1.len(), 3);
    }

    #[test]
    fn the_commands_are_queued_with_the_leader_in_call_order() {
        let mut s = module_stepper();
        let leader = s.leader().unwrap();
        let a = s.install_upgrade(ItemId(3), 1, ItemId(5)).unwrap();
        let b = s.remove_upgrade(ItemId(3), 1).unwrap();
        let c = s.close_upgrade_screen().unwrap();
        assert_eq!((a.0, b.0, c.0), (1, 2, 3));
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::InstallUpgrade {
                    actor: leader,
                    host: ItemId(3),
                    slot: 1,
                    upgrade: ItemId(5)
                },
                CoreCommand::RemoveUpgrade {
                    actor: leader,
                    host: ItemId(3),
                    slot: 1
                },
                CoreCommand::CloseUpgradeScreen { actor: leader },
            ]
        );
        let d = s
            .schedule_install_upgrade(9, ItemId(1), 0, ItemId(2))
            .unwrap();
        let e = s.schedule_remove_upgrade(10, ItemId(1), 0).unwrap();
        let f = s.schedule_close_upgrade_screen(11).unwrap();
        assert_eq!((d.0, e.0, f.0), (4, 5, 6));
    }

    #[test]
    fn the_crafting_commands_are_queued_and_the_refusals_have_names() {
        use cotoroid_protocol::CraftRefusal;
        let mut s = module_stepper();
        let leader = s.leader().unwrap();
        // The synthetic profile has no crafting and no screen.
        assert_eq!(s.craft_screen_view(), None);
        let a = s.craft_item(7).unwrap();
        let b = s.break_down_item(ItemId(3)).unwrap();
        assert_eq!((a.0, b.0), (1, 2));
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::CraftItem {
                    actor: leader,
                    recipe: 7
                },
                CoreCommand::BreakDownItem {
                    actor: leader,
                    item: ItemId(3)
                },
            ]
        );
        assert_eq!(
            reject_name(RejectReason::CannotCraft(CraftRefusal::SkillTooLow)),
            "cannot_craft:skill_too_low"
        );
        s.note_upgrade_events(&[CoreEvent::ItemCrafted {
            tick: Tick(1),
            actor: leader,
            station: cotoroid_protocol::CraftStation::Workbench,
            recipe: 7,
            item: ItemId(9),
            piece: cotoroid_protocol::CraftPiece::Components,
            spent: 4,
        }]);
        assert_eq!(s.upgrade_message(), "crafted recipe 7 for 4 pieces");
        s.note_upgrade_events(&[CoreEvent::ItemBrokenDown {
            tick: Tick(2),
            actor: leader,
            station: cotoroid_protocol::CraftStation::Workbench,
            item: ItemId(3),
            base_item: 5,
            piece: cotoroid_protocol::CraftPiece::Components,
            gained: 6,
        }]);
        assert_eq!(s.upgrade_message(), "broke down item 3 into 6 pieces");
    }
}

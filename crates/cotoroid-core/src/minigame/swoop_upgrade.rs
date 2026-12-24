// SPDX-License-Identifier: GPL-3.0-or-later

//! The swoop upgrades (`specs/minigame.md` `SWU-`): the rows of
//! `swoopupgrade.2da`, the three rows the party has equipped (`PT_SWOOP1..3`),
//! `SWMG_GetSwoopUpgrade(nSlot)`, which answers the `level` column of the
//! equipped row of slot `nSlot`, and (v46, ADR-0066) the screen that equips
//! parts, which `ShowSwoopUpgradeScreen` asks for.
//!
//! * **The screen** mirrors the upgrade screen (`items::upgrades`): a request
//!   (saved) waits for the world context, opens as
//!   [`PlayContext::SwoopUpgradeScreen`], stops the leader's steering and
//!   sends [`CoreEvent::SwoopUpgradeScreenOpened`]; a command or a module
//!   change closes it ([`CoreEvent::SwoopUpgradeScreenClosed`]).
//! * **What it lists**: the stock part (row 0),
//!   every other row with a non-zero `level`, and the rows equipped now. A
//!   part whose `template` item the party lacks is listed too, not `held`
//!   (v48): the frontend greys it and fitting it is refused. A part fits the
//!   slot of its `group`; the stock part fits any (it is how
//!   a slot is cleared).
//! * **Equipping consumes**: one held template item is taken
//!   (a stack loses one); the part that leaves the slot (swapped out or
//!   cleared with the stock part) returns to the pack. Both are counted
//!   (`swoop:part_consumed`, `swoop:part_returned`).
//!
//! The levels act through content; the race routines are in
//! `play/session.rs`.
//!
//! Nothing here names a row, module or script of the game.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CoreCommand, CoreEvent, PlayContext, RejectReason, SteerStopReason, SwoopPartRefusal,
    SwoopPartView, SwoopSlotView, SwoopUpgradeScreenView,
};
use serde::{Deserialize, Serialize};

use crate::items::{Item, ItemLocation};
use crate::world::World;

/// The number of equipped swoop parts: engine, accelerator, frame.
pub const SWOOP_SLOTS: usize = 3;

/// One row of `swoopupgrade.2da` (content, not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwoopRow {
    /// The `label` column.
    pub label: String,
    /// The `template` column (lowercase; empty when the row has none).
    pub template: String,
    /// The `group` column: the slot the part fits.
    pub group: i32,
    /// The `level` column.
    pub level: i32,
    /// The `desc_strref` column, when it names a string.
    pub desc_strref: Option<i32>,
}

/// `swoopupgrade.2da`: the rows (content, read again at load; not saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwoopUpgradeTable {
    rows: Vec<SwoopRow>,
}

impl SwoopUpgradeTable {
    /// The table of a parsed 2DA; a cell that is not a number reads 0.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let number = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .and_then(|v| v.trim().parse::<i32>().ok())
        };
        let rows = (0..table.row_count())
            .map(|row| SwoopRow {
                label: table
                    .cell_by_name(row, "label")
                    .map(|v| v.trim().to_owned())
                    .unwrap_or_default(),
                template: table
                    .cell_by_name(row, "template")
                    .map(|v| v.trim().to_ascii_lowercase())
                    .unwrap_or_default(),
                group: number(row, "group").unwrap_or(0),
                level: number(row, "level").unwrap_or(0),
                desc_strref: number(row, "desc_strref").filter(|s| *s >= 0),
            })
            .collect();
        Self { rows }
    }

    /// A table of known levels (tests).
    #[must_use]
    pub fn from_levels(levels: Vec<i32>) -> Self {
        Self {
            rows: levels
                .into_iter()
                .map(|level| SwoopRow {
                    level,
                    ..SwoopRow::default()
                })
                .collect(),
        }
    }

    /// The rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// No rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// One row; `None` for a row the table does not have.
    #[must_use]
    pub fn row(&self, row: i32) -> Option<&SwoopRow> {
        usize::try_from(row).ok().and_then(|r| self.rows.get(r))
    }

    /// The templates of the rows with a non-zero level: the parts the screen
    /// names and an unequip returns, read at module load.
    pub fn templates(&self) -> impl Iterator<Item = &str> {
        self.rows
            .iter()
            .filter(|r| r.level != 0 && !r.template.is_empty())
            .map(|r| r.template.as_str())
    }

    /// The `level` of `row`; 0 for a row the table does not have.
    #[must_use]
    pub fn level_of(&self, row: i32) -> i32 {
        self.row(row).map_or(0, |r| r.level)
    }
}

/// The `swoopupgrade.2da` row equipped in each slot (`PT_SWOOP1..3`); row 0
/// is the stock part. Saved with the party, left out while all stock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwoopEquipped(pub [i32; SWOOP_SLOTS]);

impl SwoopEquipped {
    /// Every slot holds the stock part.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.0 == [0; SWOOP_SLOTS]
    }
}

/// (v46, ADR-0066) The swoop upgrade screen, when one is asked for or open.
/// Saved like the upgrade screen's request, left out while none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SwoopScreenState {
    /// Whether the screen is open (false: waiting for the world context).
    pub(crate) open: bool,
}

/// Whether `body` is one of the two swoop screen commands.
#[must_use]
pub(crate) fn is_swoop_command(body: &CoreCommand) -> bool {
    matches!(
        body,
        CoreCommand::EquipSwoopPart { .. } | CoreCommand::CloseSwoopUpgradeScreen
    )
}

/// A stable name of a refusal (counters).
#[must_use]
pub(crate) const fn swoop_refusal_name(r: SwoopPartRefusal) -> &'static str {
    match r {
        SwoopPartRefusal::NoSuchSlot => "no_such_slot",
        SwoopPartRefusal::NotListed => "not_listed",
        SwoopPartRefusal::WrongSlot => "wrong_slot",
        SwoopPartRefusal::NotHeld => "not_held",
        _ => "other",
    }
}

impl World {
    /// The rows equipped in the three slots.
    #[must_use]
    pub fn swoop_equipped(&self) -> [i32; SWOOP_SLOTS] {
        self.party.swoop_equipped.0
    }

    /// Equips `row` of `swoopupgrade.2da` in `slot` (`0..=2`). `false` for a
    /// slot out of range or a negative row.
    pub fn set_swoop_equipped(&mut self, slot: i32, row: i32) -> bool {
        let Some(cell) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.party.swoop_equipped.0.get_mut(s))
        else {
            return false;
        };
        if row < 0 {
            return false;
        }
        *cell = row;
        true
    }

    /// Whether `row` is a row of `swoopupgrade.2da` (row 0, the stock part,
    /// always is).
    #[must_use]
    pub fn swoop_row_exists(&self, row: i32) -> bool {
        row == 0
            || usize::try_from(row).is_ok_and(|r| {
                self.minigame
                    .swoop_upgrades
                    .as_deref()
                    .is_some_and(|t| r < t.rows.len())
            })
    }

    /// `SWMG_GetSwoopUpgrade(nSlot)`: the `level` of the row equipped in
    /// `slot`; 0 for a slot out of range and for a row or table that is
    /// missing.
    #[must_use]
    pub fn swoop_upgrade_level(&self, slot: i32) -> i32 {
        let Some(row) = usize::try_from(slot)
            .ok()
            .and_then(|s| self.party.swoop_equipped.0.get(s))
        else {
            return 0;
        };
        self.minigame
            .swoop_upgrades
            .as_deref()
            .map_or(0, |t| t.level_of(*row))
    }

    // ---- the screen (v46, ADR-0066) ------------------------------------------

    fn count_swoop(&mut self, key: String) {
        *self.items.stats.unmodelled.entry(key).or_insert(0) += 1;
    }

    /// Whether the swoop upgrade screen is open.
    #[must_use]
    pub fn swoop_screen_open(&self) -> bool {
        self.swoop_screen.is_some_and(|s| s.open)
    }

    /// `ShowSwoopUpgradeScreen()`: asks for the screen. A call while it is
    /// open is refused (`false`, counted); one while a request waits changes
    /// nothing.
    pub(crate) fn swoop_request_screen(&mut self) -> bool {
        if self.swoop_screen_open() {
            self.count_swoop("swoop:request_busy".to_owned());
            return false;
        }
        self.swoop_screen = Some(SwoopScreenState { open: false });
        self.count_swoop("swoop:requested".to_owned());
        true
    }

    /// Asks for the swoop upgrade screen as `ShowSwoopUpgradeScreen` does
    /// (tests and tools).
    #[doc(hidden)]
    pub fn test_show_swoop_screen(&mut self) -> bool {
        self.swoop_request_screen()
    }

    /// The swoop screen part of the tick: a waiting request opens when the
    /// context is the world.
    pub(crate) fn swoop_phase(&mut self) {
        let Some(screen) = self.swoop_screen else {
            return;
        };
        if screen.open || !matches!(self.control.context(), PlayContext::World) {
            return;
        }
        self.swoop_screen = Some(SwoopScreenState { open: true });
        self.control.open_screen(PlayContext::SwoopUpgradeScreen);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::SwoopUpgradeScreen);
        }
        self.count_swoop("swoop:opened".to_owned());
        let tick = self.tick;
        self.out.push(CoreEvent::SwoopUpgradeScreenOpened { tick });
    }

    fn close_swoop_screen(&mut self) {
        let was_open = self.swoop_screen_open();
        self.swoop_screen = None;
        if was_open {
            self.control.close_screen();
            self.renotice_after_scene();
            let tick = self.tick;
            self.out.push(CoreEvent::SwoopUpgradeScreenClosed { tick });
            self.count_swoop("swoop:closed".to_owned());
        }
    }

    /// Called when a module is left: an open screen is closed (its event
    /// travels with the old world's events); a waiting request is dropped.
    pub(crate) fn close_swoop_for_transition(&mut self) {
        if self.swoop_screen_open() {
            let tick = self.tick;
            self.out.push(CoreEvent::SwoopUpgradeScreenClosed { tick });
        }
        self.swoop_screen = None;
    }

    // ---- what is listed ---------------------------------------------------------

    /// The first item of the party's packs made from `template`.
    fn party_held_template(&self, template: &str) -> Option<cotoroid_protocol::ItemId> {
        self.party_pack_items().into_iter().find(|id| {
            self.items
                .store
                .get(*id)
                .and_then(|i| i.template.as_deref())
                .is_some_and(|t| t.eq_ignore_ascii_case(template))
        })
    }

    /// The part's name: the name of the template item the party holds, else
    /// the template's own when the world has read it, else the row's label.
    fn swoop_part_name(&self, template: &str, label: &str) -> String {
        let held = self
            .party_held_template(template)
            .and_then(|id| self.item_text(id).name);
        let read = || {
            let uti = self.items.stat.templates.get(template)?;
            let owner = self.module_view().map(|v| v.player)?;
            let mut item = Item::from_uti(uti, ItemLocation::Inventory(owner));
            item.template = Some(template.to_owned());
            self.text_of_item(&item).name
        };
        held.or_else(read)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| label.to_owned())
    }

    /// The held template item `row` would be made from: a part with a
    /// non-zero level whose template the party holds in its packs.
    fn swoop_row_held_item(&self, row: i32) -> Option<cotoroid_protocol::ItemId> {
        let r = self
            .minigame
            .swoop_upgrades
            .as_deref()
            .and_then(|t| t.row(row))?;
        if r.level == 0 || r.template.is_empty() {
            return None;
        }
        self.party_held_template(&r.template)
    }

    /// Whether `row` is listed on the screen: the stock part, an equipped
    /// row, or a part with a non-zero level, held or not.
    fn swoop_row_listed(&self, row: i32) -> bool {
        if row == 0 {
            return true;
        }
        self.minigame
            .swoop_upgrades
            .as_deref()
            .and_then(|t| t.row(row))
            .is_some_and(|r| r.level != 0 || self.party.swoop_equipped.0.contains(&row))
    }

    /// Takes one unit of a held part item out of the pack: a stack is
    /// decremented, a single item is destroyed.
    fn swoop_consume_item(&mut self, id: cotoroid_protocol::ItemId) {
        let stacked = self.items.store.get_mut(id).is_some_and(|it| {
            if it.stack_size > 1 {
                it.stack_size -= 1;
                true
            } else {
                false
            }
        });
        if !stacked {
            self.destroy_item(id);
        }
        self.count_swoop("swoop:part_consumed".to_owned());
    }

    /// Puts the template item of `row` back in the party's pack (
    /// unequipping or swapping returns the part). A row with no template, or
    /// a template the world does not have, returns nothing (counted).
    fn swoop_return_part(&mut self, row: i32) {
        if row == 0 {
            return;
        }
        let template = self
            .minigame
            .swoop_upgrades
            .as_deref()
            .and_then(|t| t.row(row))
            .map(|r| r.template.clone())
            .unwrap_or_default();
        let holder = self.module_view().map(|v| v.player);
        let made = match (template.is_empty(), holder) {
            (false, Some(holder)) => self.create_item_on(&template, holder, 1).is_ok(),
            _ => false,
        };
        self.count_swoop(
            if made {
                "swoop:part_returned"
            } else {
                "swoop:part_not_returned"
            }
            .to_owned(),
        );
    }

    /// `Query::SwoopUpgradeScreen`: the slots and the parts listed; `None`
    /// unless the screen is open.
    #[must_use]
    pub fn swoop_upgrade_screen_view(&self) -> Option<SwoopUpgradeScreenView> {
        if !self.swoop_screen_open() {
            return None;
        }
        let equipped = self.party.swoop_equipped.0;
        let slots = (0..SWOOP_SLOTS)
            .map(|s| {
                let slot = i32::try_from(s).unwrap_or(0);
                SwoopSlotView {
                    slot,
                    equipped: equipped[s],
                    level: self.swoop_upgrade_level(slot),
                }
            })
            .collect();
        let table = self.minigame.swoop_upgrades.as_deref();
        let talk = self.talk.as_deref();
        let parts = table
            .map(|t| {
                (0..t.len())
                    .filter_map(|i| i32::try_from(i).ok())
                    .filter(|row| self.swoop_row_listed(*row))
                    .filter_map(|row| {
                        let r = t.row(row)?;
                        let description = r
                            .desc_strref
                            .and_then(|s| u32::try_from(s).ok())
                            .and_then(|s| talk.and_then(|t| t.text(s)))
                            .unwrap_or_default();
                        let equipped_in = equipped
                            .iter()
                            .position(|e| *e == row)
                            .and_then(|s| i32::try_from(s).ok());
                        Some(SwoopPartView {
                            row,
                            group: r.group,
                            level: r.level,
                            name: self.swoop_part_name(&r.template, &r.label),
                            description,
                            equipped_in,
                            held: row == 0 || self.swoop_row_held_item(row).is_some(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(SwoopUpgradeScreenView { slots, parts })
    }

    // ---- commands ---------------------------------------------------------------

    /// Validates and applies one swoop screen command. A refused command
    /// changes nothing.
    ///
    /// # Errors
    ///
    /// `NoSwoopUpgradeScreen` unless the screen is open;
    /// `CannotEquipSwoopPart` for an equip that does not fit.
    pub(crate) fn run_swoop_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let (name, result) = match *body {
            CoreCommand::EquipSwoopPart { slot, row } => {
                ("equip", self.command_equip_swoop(slot, row))
            }
            CoreCommand::CloseSwoopUpgradeScreen => ("close", self.command_swoop_close()),
            _ => ("other", Err(RejectReason::UnsupportedCommand)),
        };
        let key = match &result {
            Ok(()) => format!("swoop:{name}:accepted"),
            Err(RejectReason::CannotEquipSwoopPart(why)) => {
                format!("swoop:{name}:rejected:{}", swoop_refusal_name(*why))
            }
            Err(_) => format!("swoop:{name}:rejected:no_screen"),
        };
        self.count_swoop(key);
        result
    }

    fn command_swoop_close(&mut self) -> Result<(), RejectReason> {
        if !self.swoop_screen_open() {
            return Err(RejectReason::NoSwoopUpgradeScreen);
        }
        self.close_swoop_screen();
        Ok(())
    }

    /// `EquipSwoopPart` (provisional): slot 0 to 2; the row listed;
    /// the stock part fits any slot, another part the slot of its `group`.
    fn command_equip_swoop(&mut self, slot: i32, row: i32) -> Result<(), RejectReason> {
        use RejectReason::CannotEquipSwoopPart as No;
        if !self.swoop_screen_open() {
            return Err(RejectReason::NoSwoopUpgradeScreen);
        }
        if !(0..i32::try_from(SWOOP_SLOTS).unwrap_or(3)).contains(&slot) {
            return Err(No(SwoopPartRefusal::NoSuchSlot));
        }
        if !self.swoop_row_listed(row) {
            return Err(No(SwoopPartRefusal::NotListed));
        }
        let group = self
            .minigame
            .swoop_upgrades
            .as_deref()
            .and_then(|t| t.row(row))
            .map_or(0, |r| r.group);
        if row != 0 && group != slot {
            return Err(No(SwoopPartRefusal::WrongSlot));
        }
        let slot_index = usize::try_from(slot).unwrap_or(0);
        let old = self.party.swoop_equipped.0[slot_index];
        if old == row {
            return Ok(());
        }
        // A part is taken from the pack; the stock part (unequipping)
        // takes nothing. A part the party lacks, or that only sits in
        // another slot, is listed but refused.
        if row != 0 {
            let Some(item) = self.swoop_row_held_item(row) else {
                return Err(No(SwoopPartRefusal::NotHeld));
            };
            self.swoop_consume_item(item);
        }
        self.swoop_return_part(old);
        self.set_swoop_equipped(slot, row);
        Ok(())
    }
}

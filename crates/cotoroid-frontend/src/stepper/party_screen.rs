// SPDX-License-Identifier: GPL-3.0-or-later

//! The party selection screen in the stepper (protocol v11, ADR-0027
//! amendment 1). Engine-free, like the rest of the stepper;
//! `world/party_screen_api.rs` forwards these calls to GDScript.
//!
//! * The screen is the core's: [`PlayContext::PartySelection`] in the control
//!   view while it is open, its slots from [`Query::PartySelection`], and two
//!   commands that end it ([`CoreCommand::ChooseParty`],
//!   [`CoreCommand::CancelPartySelection`]). The core validates both; nothing
//!   here decides an outcome.
//! * **Holding the clock** (ADR-0013 decision 6, "tactical pause"): a person
//!   fiddling with the panel must not let time pass. With
//!   [`Stepper::set_hold_clock_for_screens`] on, [`Stepper::advance`] runs no
//!   tick while the screen is open and hands the queued commands to
//!   [`World::apply`] instead of [`World::step`], so the answer is applied at
//!   the current tick. The flag is off by default: a headless run has nobody
//!   to answer the screen and must stay equal to the CLI's hash, and the
//!   command log records a held command under the tick whose step would have
//!   received it, which replays to the same state (`apply(a)` then `step(b)`
//!   equals `step(a ++ b)`).
//! * [`CoreEvent::NpcSpawned`]: a party NPC the core made from its template
//!   at run time. The core appends its descriptor to the [`ModuleView`]; the
//!   stepper appends the entity to its slot table so the new index works
//!   with every per-entity call (kind, tag, model, head, position, yaw).

use std::collections::BTreeSet;

use cotoroid_core::dialogue::text::substitute_name;
use cotoroid_protocol::{
    CommandId, CoreCommand, CoreEvent, DialogueText, EntityId, ItemId, ModuleView,
    PartySelectionView, PlayContext, Query, QueryResult,
};

use super::Stepper;

/// The screen state of a stepper.
#[derive(Debug, Default)]
pub(super) struct ScreenUi {
    /// Hold the clock while a screen (party selection, galaxy map) is open
    /// (windowed scenes only).
    pub(super) hold_clock: bool,
    /// The player's tactical pause (Space): holds the clock like a screen does.
    pub(super) tactical_pause: bool,
    /// The frontend is not ready for the voice of a line that has just begun.
    pub(super) awaits_voice: bool,
    /// Counts screens opened (0 before the first).
    pub(super) serial: u64,
    /// Counts galaxy maps opened (0 before the first; `stepper/galaxy_map.rs`).
    pub(super) galaxy_serial: u64,
}

/// Whether a stepper with the hold flag `flag` stands still in `context` (the
/// party selection screen, the galaxy map or the upgrade screen) or with `inventory_open`.
#[must_use]
pub fn holds_clock(flag: bool, context: &PlayContext, inventory_open: bool) -> bool {
    flag && (matches!(
        context,
        PlayContext::PartySelection
            | PlayContext::GalaxyMap
            | PlayContext::UpgradeScreen
            | PlayContext::SwoopUpgradeScreen
    ) || inventory_open)
}

/// Appends to `slots` the entities `view` lists that the table does not have
/// yet (the descriptors the core added at run time), in order. Returns how
/// many were added. An entity made by `CreateObject` may already have an
/// index between them (`stepper/created.rs`), so the check is by handle, not
/// by position.
pub(super) fn extend_slots(slots: &mut Vec<EntityId>, view: &ModuleView) -> usize {
    let before = slots.len();
    let known: BTreeSet<EntityId> = slots.iter().copied().collect();
    slots.extend(
        view.entities
            .iter()
            .map(|d| d.id)
            .filter(|id| !known.contains(id)),
    );
    slots.len() - before
}

impl Stepper {
    /// Turns the hold on or off (see the module docs). Off by default.
    pub fn set_hold_clock_for_screens(&mut self, hold: bool) {
        self.screen.hold_clock = hold;
    }

    /// Whether the hold is on.
    #[must_use]
    pub fn hold_clock_for_screens(&self) -> bool {
        self.screen.hold_clock
    }

    /// Whether [`Stepper::advance`] stands still now: a voice is
    /// [waited for](Self::await_voice), or the hold is on and either
    /// the party selection screen, the inventory panel, a store panel or the
    /// tactical pause is open. A store opened by a line of a conversation that
    /// is still running does not hold: the panel waits for the conversation to
    /// end (`store_panel.gd`), and a hold would stop the line from ever ending.
    #[must_use]
    pub fn clock_is_held(&self) -> bool {
        // A recorded run knows no screens: its time went on.
        if self.recorded_run.is_some() {
            return false;
        }
        let store_held = self.store.shown.is_some() && !self.dialogue_active();
        holds_clock(
            self.screen.hold_clock,
            &self.current.control.context,
            self.items.inventory_open,
        ) || (self.screen.hold_clock && (store_held || self.screen.tactical_pause))
            || self.movies.holds()
            || self.screen.awaits_voice
    }

    /// Lets the world stand still for the moment that a frontend still needs before the voice of a line may be heard
    /// (ADR-0071 amendment 1). The frontend has to end it.
    pub fn await_voice(&mut self, awaits: bool) {
        self.screen.awaits_voice = awaits;
    }

    /// Whether the world stands still only until a line can be [spoken](Self::await_voice).
    #[must_use]
    pub fn awaits_voice(&self) -> bool {
        self.screen.awaits_voice
    }

    /// Whether the latest snapshot says the party selection screen is open.
    #[must_use]
    pub fn party_screen_open(&self) -> bool {
        matches!(self.current.control.context, PlayContext::PartySelection)
    }

    /// Turns the player's tactical pause on or off (Space): while
    /// it is on and the hold flag is on, [`Stepper::advance`] stands still as for an
    /// open screen and applies the queued commands at the current tick
    /// (ADR-0013 decision 6). It is the frontend's choice and not core state; a
    /// stepper made by a later `load_module*` or restore starts with it off.
    pub fn set_tactical_pause(&mut self, pause: bool) {
        self.screen.tactical_pause = pause;
    }

    /// Whether the tactical pause is on (whether or not the hold flag lets it
    /// hold the clock).
    #[must_use]
    pub fn tactical_pause(&self) -> bool {
        self.screen.tactical_pause
    }

    /// Counts screens opened so far; a panel that sees it change rebuilds its
    /// rows.
    #[must_use]
    pub fn party_screen_serial(&self) -> u64 {
        self.screen.serial
    }

    /// The open screen, from the core's pure [`Query::PartySelection`].
    #[must_use]
    pub fn party_screen_view(&self) -> Option<PartySelectionView> {
        self.world
            .query(&[Query::PartySelection])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::PartySelection(view) => view,
                _ => None,
            })
    }

    /// The attached talk table's text for `strref`, trimmed; `None` when it
    /// has none or the text is blank.
    #[must_use]
    pub fn talk_text(&self, strref: u32) -> Option<String> {
        self.world
            .talk_table()?
            .text(strref)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    /// What a voice says with an entry's text, for `speech::Speech`: of a line of the conversation if it is the node
    /// being spoken. `None` when the talk table is not in English, the only language that is understood.
    #[must_use]
    pub fn voice_text(&self, text: DialogueText) -> Option<String> {
        const ENGLISH: u32 = 0;
        if self.world.talk_table()?.language_id() != ENGLISH {
            return None;
        }
        let own = text.strref.and_then(|strref| self.talk_text(strref));
        own.or_else(|| self.dialogue_text().filter(|_| text.embedded)?.entry)
    }

    /// A resource's own text for display: as [`Self::talk_text`], without the
    /// writers' notes this game keeps in braces.
    #[must_use]
    pub fn own_text(&self, text: &str) -> String {
        cotoroid_core::dialogue::text::own_text(self.world.talk_table(), text)
            .trim()
            .to_owned()
    }

    /// [`Self::talk_text`] with the player's name in place of its tokens.
    #[must_use]
    pub fn named_text(&self, strref: u32) -> Option<String> {
        let name = self
            .world
            .player()
            .and_then(|p| self.world.sheet(p))
            .and_then(|s| s.name.as_ref());
        Some(substitute_name(&self.talk_text(strref)?, name))
    }

    /// The name and the description a datapad shows (`DisplayDatapad`): the
    /// references its event carried, else the item's own text, which has no
    /// reference when its template carries the words itself. Blank text is
    /// `None`.
    #[must_use]
    pub fn datapad_text(
        &self,
        item: Option<ItemId>,
        name_ref: Option<u32>,
        description_ref: Option<u32>,
    ) -> (Option<String>, Option<String>) {
        let own = item.map(|i| self.world.item_text(i)).unwrap_or_default();
        let text = |strref: Option<u32>, own: Option<String>| {
            strref
                .and_then(|r| self.named_text(r))
                .or_else(|| own.map(|t| t.trim().to_owned()))
                .filter(|t| !t.is_empty())
        };
        (
            text(name_ref, own.name),
            text(description_ref, own.description),
        )
    }

    /// Queues `ChooseParty` with the NPC ids `members`. The core validates
    /// it (an open screen, selectable NPCs, the forced ones, at most two).
    pub fn choose_party(&mut self, members: Vec<i32>) -> CommandId {
        self.queue(CoreCommand::ChooseParty { members })
    }

    /// Queues `CancelPartySelection`; the core refuses it while an NPC is
    /// forced.
    pub fn cancel_party_selection(&mut self) -> CommandId {
        self.queue(CoreCommand::CancelPartySelection)
    }

    /// Schedules `ChooseParty` at core tick `tick` (verification scripts;
    /// same meaning as `cotoroid-cli module run --party-select TICK:SLOTS`).
    /// Ids continue in call order.
    pub fn schedule_choose_party(&mut self, tick: u64, members: Vec<i32>) -> CommandId {
        self.schedule_command(tick, CoreCommand::ChooseParty { members })
    }

    /// One call of [`Stepper::advance`] while the clock is held: no time
    /// passes; queued commands (the panel's answer) are applied at the
    /// current tick.
    pub(super) fn advance_held(&mut self) -> super::StepBatch {
        let mut batch = super::StepBatch::default();
        // A movie shows: nothing advances and the commands stay queued.
        if self.movies.holds() {
            return batch;
        }
        if !self.pending.is_empty() {
            self.run_one_tick(&mut batch);
        }
        batch
    }

    /// Reads the screen events of a tick: a screen opening counts, and an NPC
    /// the core made at run time gets an entity index.
    pub(super) fn note_party_screen_events(&mut self, events: &[CoreEvent]) {
        let mut spawned = false;
        for event in events {
            match event {
                CoreEvent::PartySelectionOpened { .. } => self.screen.serial += 1,
                CoreEvent::NpcSpawned { .. } => spawned = true,
                _ => {}
            }
        }
        if spawned && let Some(view) = self.world.module_view() {
            extend_slots(&mut self.slots, view);
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{CommandOutcome, EntityKind, RejectReason, Tick};

    use super::super::StepperConfig;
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

    /// A stepper whose latest snapshot says the screen is open. The real
    /// world has no screen (only a script opens one), so the core refuses
    /// the screen commands; that is what these tests look at.
    fn screen_stepper(hold: bool) -> Stepper {
        let mut s = module_stepper();
        s.set_hold_clock_for_screens(hold);
        s.current.control.context = PlayContext::PartySelection;
        s
    }

    #[test]
    fn the_hold_needs_the_flag_and_the_screen() {
        assert!(!holds_clock(false, &PlayContext::PartySelection, false));
        assert!(!holds_clock(true, &PlayContext::World, false));
        assert!(holds_clock(true, &PlayContext::PartySelection, false));
        assert!(holds_clock(true, &PlayContext::GalaxyMap, false));
        assert!(holds_clock(true, &PlayContext::World, true));
        assert!(!holds_clock(false, &PlayContext::World, true));
    }

    #[test]
    fn the_world_stands_still_while_a_voice_is_awaited() {
        let mut s = module_stepper();
        s.await_voice(true);
        assert!(s.clock_is_held(), "without the hold flag too");
        assert_eq!(s.advance(1.0).ticks, 0);
        s.await_voice(false);
        assert!(s.advance(DT).ticks > 0);
    }

    #[test]
    fn the_tactical_pause_holds_the_clock_only_with_the_hold_flag() {
        // Space. A windowed scene sets the flag; a headless run does not.
        let mut s = module_stepper();
        s.set_tactical_pause(true);
        assert!(s.tactical_pause());
        assert!(
            !s.clock_is_held(),
            "no hold flag: a headless run never pauses"
        );
        s.set_hold_clock_for_screens(true);
        assert!(s.clock_is_held());
        let before = s.tick();
        let batch = s.advance(DT * 5.0);
        assert_eq!((batch.ticks, s.tick()), (0, before));
        s.set_tactical_pause(false);
        assert!(!s.clock_is_held());
        assert!(s.advance(DT * 5.0).ticks > 0, "time runs again");
    }

    #[test]
    fn the_screen_refusals_have_readable_names() {
        use cotoroid_protocol::{CommandClass, PartyChoiceRefusal};
        assert_eq!(
            super::super::reject_name(RejectReason::NoPartySelection),
            "no_party_selection"
        );
        assert_eq!(
            super::super::reject_name(RejectReason::CannotChooseParty(
                PartyChoiceRefusal::ForcedCannotCancel
            )),
            "cannot_choose_party:forced_cannot_cancel"
        );
        assert_eq!(super::super::class_name(CommandClass::Party), "party");
    }

    #[test]
    fn the_hold_is_off_by_default() {
        let s = module_stepper();
        assert!(!s.hold_clock_for_screens());
        assert!(!s.clock_is_held());
        assert!(!s.party_screen_open());
        assert_eq!(s.party_screen_serial(), 0);
        assert_eq!(s.party_screen_view(), None);
    }

    #[test]
    fn a_held_screen_runs_no_tick_and_applies_the_answer_at_the_current_tick() {
        let mut s = screen_stepper(true);
        assert!(s.party_screen_open() && s.clock_is_held());
        let before = s.tick();
        let batch = s.advance(DT * 5.0);
        assert_eq!((batch.ticks, batch.events.len()), (0, 0));
        assert_eq!(s.tick(), before, "no time passes while the screen is open");

        let id = s.choose_party(vec![0]);
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 0);
        assert_eq!(s.tick(), before, "the answer is applied, not stepped");
        assert!(s.pending_commands().is_empty());
        // The core decided (no real screen is open in this world).
        assert_eq!(
            s.result(id),
            Some((
                before,
                CommandOutcome::Rejected(RejectReason::NoPartySelection)
            ))
        );
        // Logged under the tick whose step would have received it.
        assert_eq!(s.command_log().len(), 1);
        assert_eq!(s.command_log()[0].0, Tick(before.0 + 1));
    }

    #[test]
    fn a_held_screen_keeps_scheduled_commands_for_their_tick() {
        let mut s = screen_stepper(true);
        let id = s.schedule_choose_party(1, vec![0]);
        s.advance(DT * 3.0);
        assert_eq!(s.result(id), None, "a scheduled command waits for its tick");
        assert_eq!(s.tick(), Tick(0));
    }

    #[test]
    fn without_the_flag_the_clock_runs_with_the_screen_open() {
        let mut s = screen_stepper(false);
        assert!(s.party_screen_open() && !s.clock_is_held());
        let id = s.choose_party(vec![0]);
        let batch = s.advance(DT);
        assert_eq!(batch.ticks, 1);
        assert_eq!(s.tick(), Tick(1));
        assert!(s.result(id).is_some());
        assert_eq!(s.command_log()[0].0, Tick(1));
    }

    #[test]
    fn a_held_screen_refuses_what_is_not_admissible_while_paused() {
        let mut s = screen_stepper(true);
        let player = s.player_index().unwrap();
        let id = s
            .steer(
                player,
                cotoroid_protocol::Facing(0),
                cotoroid_protocol::Gait::Run,
            )
            .unwrap();
        s.advance(DT);
        assert_eq!(s.tick(), Tick(0));
        assert_eq!(
            s.result(id).map(|(_, o)| o),
            Some(CommandOutcome::Rejected(RejectReason::NotWhilePaused))
        );
    }

    #[test]
    fn the_party_screen_commands_are_queued_in_call_order() {
        let mut s = module_stepper();
        let a = s.choose_party(vec![1, 2]);
        let b = s.cancel_party_selection();
        let c = s.schedule_choose_party(9, vec![]);
        assert_eq!((a.0, b.0, c.0), (1, 2, 3));
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::ChooseParty {
                    members: vec![1, 2]
                },
                CoreCommand::CancelPartySelection,
            ]
        );
    }

    #[test]
    fn a_descriptor_the_core_adds_gets_the_next_index() {
        let s = module_stepper();
        let mut view = s.module_view().unwrap().clone();
        let mut slots: Vec<EntityId> = view.entities.iter().map(|d| d.id).collect();
        let count = slots.len();
        // Nothing new: nothing added.
        assert_eq!(extend_slots(&mut slots, &view), 0);
        let mut new = view.entities[0].clone();
        new.id = EntityId::new(9_000, 3);
        new.kind = EntityKind::Creature;
        new.tag = Some("spawned".into());
        view.entities.push(new.clone());
        assert_eq!(extend_slots(&mut slots, &view), 1);
        assert_eq!(slots.len(), count + 1);
        assert_eq!(slots[count], new.id, "at the end, the old indices stay");
        // Idempotent.
        assert_eq!(extend_slots(&mut slots, &view), 0);
    }

    #[test]
    fn events_without_a_spawn_leave_the_table_alone_and_an_opening_is_counted() {
        let mut s = module_stepper();
        let count = s.entity_count();
        s.note_party_screen_events(&[CoreEvent::PartySelectionOpened {
            tick: Tick(1),
            exit_script: String::new(),
            forced: vec![],
        }]);
        assert_eq!(s.party_screen_serial(), 1);
        assert_eq!(s.entity_count(), count);
        // A spawn event the module view does not back adds nothing.
        let descriptor = s.module_view().unwrap().entities[0].clone();
        s.note_party_screen_events(&[CoreEvent::NpcSpawned {
            tick: Tick(1),
            entity: descriptor.id,
            npc: 0,
            position: cotoroid_protocol::Position::new(0, 0, 0),
            facing: cotoroid_protocol::Facing(0),
            descriptor,
        }]);
        assert_eq!(s.entity_count(), count);
    }
}

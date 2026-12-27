// SPDX-License-Identifier: GPL-3.0-or-later

//! The store panel in the stepper (protocol v19, ADR-0037, `specs/stores.md`).
//! Engine-free, like the rest of the stepper; `world/store_api.rs` forwards
//! these calls to GDScript.
//!
//! * A script's `OpenStore` makes the core report [`CoreEvent::StoreOpened`].
//!   The stepper then holds what the panel shows: the store's stock with the
//!   price of one unit, what the store pays for each item of the leader's pack
//!   and the party's credits, all read from the core's pure [`Query::Store`].
//!   The core is asked again whenever a purchase, a sale, a credit change or
//!   an item move happens, so the panel never works out a price or a balance
//!   itself. [`CoreEvent::StoreClosed`] (a command, a script or a module
//!   change) takes the panel away.
//! * The panel sends [`CoreCommand::Buy`], [`CoreCommand::Sell`] and
//!   [`CoreCommand::CloseStore`] for the leader. The core validates every one
//!   and answers with a `CommandResult`; a refusal reaches the panel as
//!   [`Stepper::store_message`] (`buy refused: cannot_trade:not_enough_credits`)
//!   and, like every refusal, the HUD's last result.
//! * **Holding the clock.** The core's open store does not pause the party.
//!   A windowed scene that wants the pause a person expects from a shop
//!   turns the same hold on as for the inventory
//!   ([`Stepper::set_hold_clock_for_screens`]): [`Stepper::clock_is_held`] is
//!   then true while a store is shown, and the three commands are applied at
//!   the current tick (they are admissible while paused). The flag is off by
//!   default, so a headless run never pauses.
//! * A world restored with a store open ([`Stepper::with_world`]) shows it at
//!   once: the stepper reads the open session from the world.

use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, EntityId, ItemId, Query, QueryResult,
    StoreView,
};

use super::{Stepper, reject_name};

/// The open store as the panel shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreShown {
    /// Counts openings (1, 2, ...) so a frontend sees a store opened again
    /// as new.
    pub serial: u64,
    /// The store entity.
    pub store: EntityId,
    /// Who it opened for.
    pub customer: EntityId,
    /// The core's view of the store: flags, credits, stock with prices, and
    /// what the store pays for the leader's pack. Refreshed from the core.
    pub view: StoreView,
}

/// Why a store command could not be queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreUiError {
    /// No store is shown.
    #[error("no store is open")]
    NoStore,
    /// No entity at that index.
    #[error("no entity at that index")]
    UnknownEntity,
    /// The latest snapshot names no party leader.
    #[error("no party leader")]
    NoLeader,
}

/// The store state of a stepper.
#[derive(Debug, Default)]
pub(super) struct StoreUi {
    /// Stores opened so far.
    pub(super) openings: u64,
    /// The store the panel shows.
    pub(super) shown: Option<StoreShown>,
    /// Commands the panel sent that have no result yet, with their kind.
    waiting: Vec<(CommandId, &'static str)>,
    /// The panel's one-line message: the last trade or the last refusal.
    message: String,
    /// Counts message changes.
    message_serial: u64,
}

impl StoreUi {
    fn say(&mut self, text: String) {
        self.message = text;
        self.message_serial += 1;
    }
}

impl Stepper {
    /// The store the panel shows, if one was opened and not closed.
    #[must_use]
    pub fn store_shown(&self) -> Option<&StoreShown> {
        self.store.shown.as_ref()
    }

    /// Counts store openings (0 before the first): a panel shows itself
    /// again when it changes.
    #[must_use]
    pub fn store_serial(&self) -> u64 {
        self.store.openings
    }

    /// The panel's message: `bought ...`, `sold ...` or `buy refused: ...`
    /// (empty after an opening or a close).
    #[must_use]
    pub fn store_message(&self) -> &str {
        &self.store.message
    }

    /// Counts changes of [`Stepper::store_message`].
    #[must_use]
    pub fn store_message_serial(&self) -> u64 {
        self.store.message_serial
    }

    /// The core's pure [`Query::Store`] for `store`.
    #[must_use]
    pub fn store_view(&self, store: EntityId) -> Option<StoreView> {
        self.world
            .query(&[Query::Store { store }])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Store(view) => view,
                _ => None,
            })
    }

    /// The party's credits, from the core's pure [`Query::Credits`].
    #[must_use]
    pub fn credits(&self) -> u32 {
        self.world
            .query(&[Query::Credits])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Credits(c) => Some(c),
                _ => None,
            })
            .unwrap_or(0)
    }

    fn shown_store(&self) -> Result<EntityId, StoreUiError> {
        self.store
            .shown
            .as_ref()
            .map(|s| s.store)
            .ok_or(StoreUiError::NoStore)
    }

    fn trade_actor(&self) -> Result<EntityId, StoreUiError> {
        self.leader().ok_or(StoreUiError::NoLeader)
    }

    /// Queues `Buy` of `count` units of the stock item `item` from the shown
    /// store for the leader. The core validates it (credits, stock, flags).
    ///
    /// # Errors
    ///
    /// No store shown, or no leader.
    pub fn buy(&mut self, item: ItemId, count: u32) -> Result<CommandId, StoreUiError> {
        let store = self.shown_store()?;
        let actor = self.trade_actor()?;
        let id = self.queue(CoreCommand::Buy {
            actor,
            store,
            item,
            count,
        });
        self.store.waiting.push((id, "buy"));
        Ok(id)
    }

    /// Queues `Sell` of `count` units of the pack item `item` to the shown
    /// store for the leader. The core validates it.
    ///
    /// # Errors
    ///
    /// No store shown, or no leader.
    pub fn sell(&mut self, item: ItemId, count: u32) -> Result<CommandId, StoreUiError> {
        let store = self.shown_store()?;
        let actor = self.trade_actor()?;
        let id = self.queue(CoreCommand::Sell {
            actor,
            store,
            item,
            count,
        });
        self.store.waiting.push((id, "sell"));
        Ok(id)
    }

    /// Queues `CloseStore` for the leader. The core accepts it whether or not
    /// a store is open.
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn close_store(&mut self) -> Result<CommandId, StoreUiError> {
        let actor = self.trade_actor()?;
        let id = self.queue(CoreCommand::CloseStore { actor });
        self.store.waiting.push((id, "close"));
        Ok(id)
    }

    /// Schedules `Buy` of the leader from the store at entity index
    /// `store_index` at core tick `tick` (verification scripts; same meaning
    /// as `cotoroid-cli module run --buy TICK:STORE:ITEM[:COUNT]`). Ids
    /// continue in call order.
    ///
    /// # Errors
    ///
    /// No entity at `store_index`, or no leader.
    pub fn schedule_buy(
        &mut self,
        tick: u64,
        store_index: usize,
        item: ItemId,
        count: u32,
    ) -> Result<CommandId, StoreUiError> {
        let store = *self
            .slots
            .get(store_index)
            .ok_or(StoreUiError::UnknownEntity)?;
        let actor = self.trade_actor()?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::Buy {
                actor,
                store,
                item,
                count,
            },
        ))
    }

    /// Schedules `Sell` of the leader to the store at entity index
    /// `store_index` at core tick `tick` (same meaning as `--sell
    /// TICK:STORE:ITEM[:COUNT]`).
    ///
    /// # Errors
    ///
    /// No entity at `store_index`, or no leader.
    pub fn schedule_sell(
        &mut self,
        tick: u64,
        store_index: usize,
        item: ItemId,
        count: u32,
    ) -> Result<CommandId, StoreUiError> {
        let store = *self
            .slots
            .get(store_index)
            .ok_or(StoreUiError::UnknownEntity)?;
        let actor = self.trade_actor()?;
        Ok(self.schedule_command(
            tick,
            CoreCommand::Sell {
                actor,
                store,
                item,
                count,
            },
        ))
    }

    /// Schedules `CloseStore` of the leader at core tick `tick` (same meaning
    /// as `--close-store TICK`).
    ///
    /// # Errors
    ///
    /// No leader.
    pub fn schedule_close_store(&mut self, tick: u64) -> Result<CommandId, StoreUiError> {
        let actor = self.trade_actor()?;
        Ok(self.schedule_command(tick, CoreCommand::CloseStore { actor }))
    }

    /// Shows the store a restored world has open, if any. Called when a
    /// stepper is made around a world.
    pub(super) fn hydrate_store(&mut self) {
        let Some(session) = self.world.open_store_session() else {
            return;
        };
        let (store, customer) = (session.store, session.customer);
        if let Some(view) = self.store_view(store) {
            self.store.openings += 1;
            self.store.shown = Some(StoreShown {
                serial: self.store.openings,
                store,
                customer,
                view,
            });
        }
    }

    /// Reads the store events of a tick: an opening shows the panel, a close
    /// removes it, a trade or an item or credit change refreshes it, and a
    /// refused store command becomes the panel's message.
    pub(super) fn note_store_events(&mut self, events: &[CoreEvent]) {
        let mut refresh = false;
        for event in events {
            match event {
                CoreEvent::StoreOpened {
                    store,
                    customer,
                    credits,
                    buys,
                    sells,
                    stock,
                    ..
                } => {
                    self.store.openings += 1;
                    self.store.message.clear();
                    self.store.message_serial += 1;
                    // The event has everything but the pack offers; the
                    // refresh below asks the core for the whole view.
                    self.store.shown = Some(StoreShown {
                        serial: self.store.openings,
                        store: *store,
                        customer: *customer,
                        view: StoreView {
                            store: *store,
                            open: true,
                            buys: *buys,
                            sells: *sells,
                            credits: *credits,
                            stock: stock.clone(),
                            pack: Vec::new(),
                        },
                    });
                    refresh = true;
                }
                CoreEvent::StoreClosed { store, .. } => {
                    if self.store.shown.as_ref().is_some_and(|s| s.store == *store) {
                        self.store.shown = None;
                        self.store.message.clear();
                        self.store.message_serial += 1;
                    }
                }
                CoreEvent::ItemBought {
                    units,
                    price,
                    base_item,
                    ..
                } => {
                    self.store
                        .say(format!("bought {units} of base {base_item} for {price}"));
                    refresh = true;
                }
                CoreEvent::ItemSold {
                    units,
                    price,
                    base_item,
                    ..
                } => {
                    self.store
                        .say(format!("sold {units} of base {base_item} for {price}"));
                    refresh = true;
                }
                CoreEvent::CreditsChanged { .. } | CoreEvent::ItemsChanged { .. } => {
                    refresh = true;
                }
                _ => {}
            }
        }
        if refresh
            && let Some(store) = self.store.shown.as_ref().map(|s| s.store)
            && let Some(view) = self.store_view(store)
            && let Some(shown) = self.store.shown.as_mut()
        {
            shown.view = view;
        }
        self.settle_store_commands();
    }

    /// Turns the results of the commands the panel sent into its message:
    /// a refusal says why; an accepted one needs no words of its own (the
    /// trade events above speak).
    fn settle_store_commands(&mut self) {
        let waiting = std::mem::take(&mut self.store.waiting);
        for (id, kind) in waiting {
            match self.results.get(&id).map(|(_, o)| *o) {
                Some(CommandOutcome::Rejected(reason)) => {
                    self.store
                        .say(format!("{kind} refused: {}", reject_name(reason)));
                }
                Some(_) => {}
                None => self.store.waiting.push((id, kind)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::{PlayContext, RejectReason, ScriptObject, Tick, TradeRefusal};

    use super::super::StepperConfig;
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn world() -> cotoroid_core::World {
        let manager = cotoroid_core::synthetic::manager().unwrap();
        cotoroid_core::load_module(&manager, cotoroid_core::synthetic::SYNTHETIC_MODULE, 0)
            .unwrap()
            .world
    }

    fn stepper_from(world: cotoroid_core::World) -> Stepper {
        Stepper::with_world(
            world,
            StepperConfig {
                record: true,
                ..StepperConfig::new(0)
            },
        )
    }

    fn opened() -> Stepper {
        let mut w = world();
        let store = w.store_entities()[0];
        assert!(w.open_store(store, None, 0, 0));
        stepper_from(w)
    }

    #[test]
    fn nothing_is_shown_until_the_core_opens_a_store() {
        let mut s = stepper_from(world());
        assert!(s.store_shown().is_none());
        assert_eq!((s.store_serial(), s.store_message_serial()), (0, 0));
        assert_eq!(s.credits(), 0);
        s.advance(DT * 3.0);
        assert!(s.store_shown().is_none());
        // Without a shown store there is nothing to buy from or sell to.
        assert_eq!(s.buy(ItemId(1), 1), Err(StoreUiError::NoStore));
        assert_eq!(s.sell(ItemId(1), 1), Err(StoreUiError::NoStore));
        // CloseStore needs only a leader, and the core accepts it either way.
        let id = s.close_store().unwrap();
        s.advance(DT);
        assert_eq!(
            s.result(id).map(|r| r.1),
            Some(CommandOutcome::Accepted { action: None })
        );
    }

    #[test]
    fn an_opening_shows_the_store_and_a_close_removes_it() {
        let w = world();
        let store = w.store_entities()[0];
        let mut s = stepper_from(w);
        assert!(s.store_shown().is_none());
        // The script's `OpenStore` (the core queues the event inside a step, so
        // the event is fed by hand here; the integration test uses a real stock).
        assert!(s.world.open_store(store, None, 0, 0));
        let customer = s.leader().unwrap();
        let credits = s.credits();
        s.note_store_events(&[CoreEvent::StoreOpened {
            tick: Tick(1),
            store,
            customer,
            credits,
            buys: true,
            sells: true,
            stock: Vec::new(),
        }]);
        let shown = s.store_shown().expect("shown").clone();
        assert_eq!((shown.serial, shown.store), (1, store));
        assert_eq!(Some(shown.customer), s.leader());
        assert!(shown.view.open);
        assert_eq!(s.store_serial(), 1);

        let id = s.close_store().unwrap();
        s.advance(DT);
        assert_eq!(
            s.result(id).map(|r| r.1),
            Some(CommandOutcome::Accepted { action: None })
        );
        assert!(s.store_shown().is_none());
        assert_eq!(s.store_serial(), 1, "the count of openings stays");
    }

    #[test]
    fn a_world_restored_with_a_store_open_shows_it_at_once() {
        let s = opened();
        let shown = s.store_shown().expect("shown by the hydrate");
        assert_eq!(shown.serial, 1);
        assert_eq!(s.store_serial(), 1);
        assert_eq!(Some(shown.view.store), s.store_shown().map(|x| x.store));
    }

    #[test]
    fn a_refused_trade_becomes_the_panels_message() {
        let mut s = opened();
        // The synthetic store has no stock: the core says so.
        let id = s.buy(ItemId(4242), 1).unwrap();
        s.advance(DT);
        let Some((_, CommandOutcome::Rejected(reason))) = s.result(id) else {
            panic!("{:?}", s.result(id))
        };
        assert!(matches!(
            reason,
            RejectReason::CannotTrade(TradeRefusal::NoSuchItem | TradeRefusal::StoreDoesNotSell)
        ));
        assert!(
            s.store_message().starts_with("buy refused: cannot_trade:"),
            "{}",
            s.store_message()
        );
        assert_eq!(s.store_message_serial(), 1);
        // A refusal does not close the store.
        assert!(s.store_shown().is_some());
        // The sale of something the leader does not have is refused as well.
        let id = s.sell(ItemId(4242), 1).unwrap();
        s.advance(DT);
        assert!(matches!(
            s.result(id).map(|r| r.1),
            Some(CommandOutcome::Rejected(RejectReason::CannotTrade(_)))
        ));
        assert!(s.store_message().starts_with("sell refused: cannot_trade:"));
    }

    #[test]
    fn a_shown_store_holds_the_clock_only_with_the_flag() {
        let mut s = opened();
        assert!(!s.clock_is_held(), "the flag is off by default");
        let before = s.tick();
        assert_eq!(s.advance(DT).ticks, 1);
        s.set_hold_clock_for_screens(true);
        assert!(s.clock_is_held());
        let batch = s.advance(DT * 5.0);
        assert_eq!((batch.ticks, batch.events.len()), (0, 0));
        assert_eq!(s.tick(), Tick(before.0 + 1), "no time passes");
        // A command that is admissible while paused is applied at once.
        let id = s.close_store().unwrap();
        s.advance(DT);
        assert_eq!(s.tick(), Tick(before.0 + 1));
        assert_eq!(
            s.result(id).map(|r| r.1),
            Some(CommandOutcome::Accepted { action: None })
        );
        // The close ended the hold.
        assert!(s.store_shown().is_none() && !s.clock_is_held());
        assert_eq!(s.advance(DT).ticks, 1);
    }

    #[test]
    fn a_store_opened_during_a_conversation_holds_the_clock_only_after_it() {
        // A merchant's line opens the store while the conversation still runs
        // (the panel waits for its end): holding the clock then would keep the
        // line from ever ending, and the game would stand still for good.
        let mut s = opened();
        s.set_hold_clock_for_screens(true);
        let owner = s.leader().unwrap();
        s.current.control.context = PlayContext::Conversation {
            owner: ScriptObject::Entity(owner),
            speaker: Some(owner),
        };
        assert!(s.dialogue_active() && s.store_shown().is_some());
        assert!(!s.clock_is_held(), "the conversation keeps running");
        // Once the conversation is over the shown store holds as usual.
        s.current.control.context = PlayContext::World;
        assert!(!s.dialogue_active());
        assert!(s.clock_is_held());
    }

    #[test]
    fn the_trade_refusals_have_readable_names() {
        assert_eq!(
            reject_name(RejectReason::CannotTrade(TradeRefusal::NotEnoughCredits)),
            "cannot_trade:not_enough_credits"
        );
        assert_eq!(
            reject_name(RejectReason::CannotTrade(TradeRefusal::PlotItem)),
            "cannot_trade:plot_item"
        );
    }

    #[test]
    fn scheduled_store_words_are_numbered_in_call_order() {
        let mut s = opened();
        let store_index = s.index_of(s.store_shown().unwrap().store).unwrap();
        let a = s.schedule_buy(50, store_index, ItemId(1), 2).unwrap();
        let b = s.schedule_sell(60, store_index, ItemId(2), 1).unwrap();
        let c = s.schedule_close_store(70).unwrap();
        assert_eq!((a.0, b.0, c.0), (1, 2, 3));
        assert_eq!(
            s.schedule_buy(1, 9_999, ItemId(1), 1),
            Err(StoreUiError::UnknownEntity)
        );
    }
}

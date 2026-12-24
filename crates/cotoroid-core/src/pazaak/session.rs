// SPDX-License-Identifier: GPL-3.0-or-later

//! The Pazaak session: the request `PlayPazaak` makes, the opening of the
//! modal context, the player's commands, the opponent's turns, the end of a
//! set and of the match, and the view a frontend draws (ADR-0043).
//!
//! Flow of a match:
//!
//! 1. `PlayPazaak` stores a request ([`World::pazaak_request`]).
//! 2. In the first Pazaak phase in which the play context is the world the
//!    match **opens**: `PlayContext::Pazaak`, the leader's steer ends,
//!    `PazaakOpened`. When the call allows a stake and the party has
//!    credits the match waits in the wager stage for `PazaakWager`; else it
//!    starts at once with a stake of 0.
//! 3. Starting deals the hands (4 cards each from the side decks), then a set
//!    begins: the first side draws a main-deck card.
//! 4. The player acts at once (`PazaakPlayCard`, `PazaakEndTurn`,
//!    `PazaakStand`, `PazaakQuit`); the opponent acts in the Pazaak phase,
//!    one action every [`OPPONENT_DELAY_TICKS`] ticks.
//! 5. Three sets win. The stake is paid to or from the party's credits,
//!    `GetLastPazaakResult` answers 1 for a win and 0 otherwise, the context
//!    returns to the world and the end script runs with the leader as owner.

use cotoroid_protocol::{
    CoreCommand, CoreEvent, PazaakCard, PazaakHandCard, PazaakMatchEnd, PazaakRefusal,
    PazaakSetOutcome, PazaakSide, PazaakStage, PazaakTableCard, PazaakTableView, PazaakView,
    PlayContext, RejectReason, ScriptObject, ScriptSource, SteerStopReason,
};
use cotoroid_resources::PazaakTraits;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::SeedableRng;

use super::ai::{self, Action};
use super::cards::{CARD_BASE_ITEM_LABEL, DeckTable, card_of_tag};
use super::{
    BUST_LIMIT, CardChoice, HAND_SIZE, HandSlot, MAIN_DECK_COPIES, MAIN_DECK_MAX, Match,
    OPPONENT_DELAY_TICKS, PAZAAK_STREAM, PazaakState, SET_PAUSE_TICKS, SETS_TO_WIN, SIDE_DECK_SIZE,
    Side, judge, lay, other,
};
use crate::script::EventData;
use crate::world::World;

fn no_match() -> RejectReason {
    RejectReason::NoPazaakMatch
}

fn refuse(r: PazaakRefusal) -> RejectReason {
    RejectReason::CannotPlayPazaak(r)
}

impl World {
    /// The Pazaak state.
    #[must_use]
    pub fn pazaak(&self) -> &PazaakState {
        &self.pazaak
    }

    /// Whether a Pazaak match is open now.
    #[must_use]
    pub fn pazaak_open(&self) -> bool {
        self.pazaak.current.as_ref().is_some_and(|m| m.open)
    }

    /// The game's Pazaak rules.
    fn pazaak_rules(&self) -> &'static PazaakTraits {
        &self.game.traits().pazaak
    }

    /// Attaches the opponents' decks (`pazaakdecks.2da`); the module load
    /// and a restore do this from the profile, tests call it directly.
    pub fn attach_pazaak_decks(&mut self, table: &cotoroid_formats::twoda::TwoDa) {
        self.pazaak_decks = Some(std::sync::Arc::new(DeckTable::from_twoda(
            table,
            self.pazaak_rules().special_cards,
        )));
    }

    /// Stores the player's chosen side deck (at most ten cards); `None` plays
    /// the default from the cards held. The implementation of
    /// [`CoreCommand::PazaakSideDeck`], which validates first.
    pub(crate) fn set_pazaak_side_deck(&mut self, deck: Option<Vec<PazaakCard>>) {
        self.pazaak.side_deck = deck.map(|mut d| {
            d.truncate(SIDE_DECK_SIZE);
            d
        });
    }

    /// **Test-only.** Stores a side deck with no check of the cards held
    /// (the command validates; a test may play cards no synthetic pack has).
    #[doc(hidden)]
    pub fn force_pazaak_side_deck(&mut self, deck: Option<Vec<PazaakCard>>) {
        self.set_pazaak_side_deck(deck);
    }

    /// **Test-only.** Faces for the next Pazaak draws (hand picks and
    /// main-deck cards, in the order they are drawn).
    #[doc(hidden)]
    pub fn force_pazaak_draws(&mut self, faces: impl IntoIterator<Item = u32>) {
        self.pazaak.forced.extend(faces);
    }

    /// One draw of `1..=sides` from the Pazaak stream at the saved counter.
    fn pazaak_roll(&mut self, sides: u32) -> u32 {
        if let Some(face) = self.pazaak.forced.pop_front() {
            return face.clamp(1, sides.max(1));
        }
        let mut rng = ChaCha8Rng::from_seed(self.combat.dice.seed());
        rng.set_stream(PAZAAK_STREAM);
        rng.set_word_pos(u128::from(self.pazaak.draws) * 16);
        self.pazaak.draws = self.pazaak.draws.saturating_add(1);
        use cotoroid_rules::Dice;
        cotoroid_rules::SeededDice::from_generator(rng)
            .roll_die(sides)
            .unwrap_or(1)
    }

    /// The next card of the main deck, shuffling a new one when it is empty.
    fn pazaak_main_draw(&mut self, m: &mut Match) -> i8 {
        if let Some(face) = self.pazaak.forced.pop_front() {
            return i8::try_from(face.clamp(1, MAIN_DECK_MAX)).unwrap_or(1);
        }
        if m.deck.is_empty() {
            let mut deck: Vec<i8> = (1..=10)
                .flat_map(|v| std::iter::repeat_n(v, MAIN_DECK_COPIES))
                .collect();
            for i in (1..deck.len()).rev() {
                let n = u32::try_from(i + 1).unwrap_or(1);
                let j = usize::try_from(self.pazaak_roll(n) - 1).unwrap_or(0);
                deck.swap(i, j);
            }
            m.deck = deck;
        }
        m.deck.pop().unwrap_or(1)
    }

    /// The default side deck: the card items in the packs of the party (the
    /// leader first), a stack counting once per unit, the first ten.
    pub fn pazaak_default_side_deck(&self) -> Vec<PazaakCard> {
        self.pazaak_cards_limited(SIDE_DECK_SIZE)
    }

    /// Every Pazaak card in the packs of the party, a stack once per unit.
    #[must_use]
    pub fn pazaak_cards_held(&self) -> Vec<PazaakCard> {
        self.pazaak_cards_limited(usize::MAX)
    }

    fn pazaak_cards_limited(&self, limit: usize) -> Vec<PazaakCard> {
        let special = self.pazaak_rules().special_cards;
        let mut out = Vec::new();
        for member in self.party_pack_holders() {
            for id in self.inventory_of(member) {
                let is_card = self
                    .base_item_of(*id)
                    .is_some_and(|b| b.label == CARD_BASE_ITEM_LABEL);
                if !is_card {
                    continue;
                }
                let Some(item) = self.item(*id) else { continue };
                if let Some(card) = card_of_tag(&item.tag, special) {
                    for _ in 0..item.stack_size.max(1) {
                        if out.len() < limit {
                            out.push(card);
                        }
                    }
                }
            }
        }
        out
    }

    /// `PlayPazaak`: asks for a match. Refused (`false`, counted) while one
    /// is asked for or open.
    pub(crate) fn pazaak_request(
        &mut self,
        deck_row: i32,
        end_script: &str,
        max_wager: i32,
        tutorial: bool,
        opponent: Option<cotoroid_protocol::EntityId>,
    ) -> bool {
        if self.pazaak.current.is_some() {
            self.pazaak.stats.busy += 1;
            return false;
        }
        self.pazaak.stats.requested += 1;
        self.pazaak.current = Some(Match {
            open: false,
            stage: PazaakStage::Wager,
            set: 0,
            deck_row,
            opponent,
            tutorial,
            max_wager: u32::try_from(max_wager).unwrap_or(0),
            wager: 0,
            end_script: end_script.trim().to_ascii_lowercase(),
            player: Side::default(),
            foe: Side::default(),
            turn: PazaakSide::Player,
            card_played: false,
            delay: 0,
            last_set: None,
            deck: Vec::new(),
        });
        true
    }

    /// The Pazaak part of the tick: an end script that waits runs, a request
    /// opens when the context is the world, the opponent acts, a finished
    /// set gives way to the next.
    pub(crate) fn pazaak_phase(&mut self) {
        self.pazaak_run_end_script();
        if let Some(mut m) = self.pazaak.current.take() {
            let mut ended = None;
            if m.open {
                match m.stage {
                    PazaakStage::OpponentTurn => {
                        if m.delay > 0 {
                            m.delay -= 1;
                        } else {
                            ended = self.pazaak_opponent_acts(&mut m);
                        }
                    }
                    PazaakStage::SetOver => {
                        if m.delay > 0 {
                            m.delay -= 1;
                        } else {
                            ended = self.pazaak_start_set(&mut m);
                        }
                    }
                    _ => {}
                }
            } else if matches!(self.control.context(), PlayContext::World) {
                m.open = true;
                self.pazaak_open_match(&mut m);
            }
            match ended {
                Some(end) => self.pazaak_close(m, end),
                None => self.pazaak.current = Some(m),
            }
        }
        self.pazaak_run_end_script();
    }

    fn pazaak_run_end_script(&mut self) {
        let Some(name) = self.pazaak.script_pending.take() else {
            return;
        };
        let program = self
            .script
            .as_deref()
            .and_then(|s| s.engine.program(&name).cloned());
        let Some(program) = program else {
            self.pazaak.stats.scripts_missing += 1;
            return;
        };
        self.pazaak.stats.scripts_run += 1;
        let owner = self
            .control
            .leader()
            .map_or(ScriptObject::Module, ScriptObject::Entity);
        let _ = self.run_program(
            &program,
            None,
            owner,
            ScriptSource::Pazaak,
            EventData::default(),
        );
    }

    fn pazaak_open_match(&mut self, m: &mut Match) {
        self.control.open_screen(PlayContext::Pazaak);
        if let Some(leader) = self.control.leader() {
            self.stop_steer(leader, SteerStopReason::Pazaak);
        }
        self.pazaak.stats.opened += 1;
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakOpened {
            tick,
            opponent_deck: m.deck_row,
            max_wager: m.max_wager,
            tutorial: m.tutorial,
        });
        // Every match waits here, a free one too: the side deck is chosen before
        // the first card.
        m.stage = PazaakStage::Wager;
    }

    fn pazaak_hand(&mut self, mut deck: Vec<PazaakCard>) -> Vec<HandSlot> {
        let mut hand = Vec::new();
        while hand.len() < HAND_SIZE && !deck.is_empty() {
            let n = u32::try_from(deck.len()).unwrap_or(1);
            let i = usize::try_from(self.pazaak_roll(n) - 1).unwrap_or(0);
            hand.push(HandSlot {
                card: deck.remove(i),
                used: false,
            });
        }
        hand
    }

    fn pazaak_start_match(&mut self, m: &mut Match, wager: u32) -> Option<PazaakMatchEnd> {
        m.wager = wager;
        // A negative selector picks one of the first rows at random, row 0
        // included (KotOR II: any row).
        if m.deck_row < 0
            && let Some(rows) = self.pazaak_decks.as_deref().map(|t| t.len())
            && rows > 0
        {
            let rows = rows.min(self.pazaak_rules().random_deck_rows.unwrap_or(rows));
            let n = u32::try_from(rows).unwrap_or(1);
            m.deck_row = i32::try_from(self.pazaak_roll(n) - 1).unwrap_or(0);
        }
        let own = self
            .pazaak
            .side_deck
            .clone()
            .unwrap_or_else(|| self.pazaak_default_side_deck());
        m.player.hand = self.pazaak_hand(own);
        let theirs = match self
            .pazaak_decks
            .as_deref()
            .and_then(|t| t.deck(m.deck_row))
        {
            Some(d) => d.to_vec(),
            None => {
                self.pazaak.stats.unknown_decks += 1;
                Vec::new()
            }
        };
        m.foe.hand = self.pazaak_hand(theirs);
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakStarted { tick, wager });
        self.pazaak_start_set(m)
    }

    fn pazaak_start_set(&mut self, m: &mut Match) -> Option<PazaakMatchEnd> {
        if m.set == 0 || m.last_set != Some(PazaakSetOutcome::Tie) {
            m.set = m.set.saturating_add(1);
        }
        m.player.table.clear();
        m.player.standing = false;
        m.foe.table.clear();
        m.foe.standing = false;
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakSetStarted {
            tick,
            set: m.set,
            first: PazaakSide::Player,
        });
        self.pazaak_begin_turn(m, PazaakSide::Player)
    }

    /// A total of 20 or a full table stands by itself; in KotOR II the player
    /// also does when ahead of a standing opponent, both below 20.
    fn pazaak_stand_if_forced(
        &mut self,
        m: &mut Match,
        side: PazaakSide,
    ) -> Option<PazaakMatchEnd> {
        let s = side_ref(m, side);
        let ahead = self.pazaak_rules().player_stands_when_ahead
            && side == PazaakSide::Player
            && m.foe.standing
            && m.foe.total() < s.total()
            && s.total() < BUST_LIMIT;
        if s.total() == BUST_LIMIT || s.full() || ahead {
            self.pazaak_stand(m, side)
        } else {
            None
        }
    }

    fn pazaak_begin_turn(&mut self, m: &mut Match, side: PazaakSide) -> Option<PazaakMatchEnd> {
        m.turn = side;
        m.card_played = false;
        m.stage = if side == PazaakSide::Player {
            PazaakStage::PlayerTurn
        } else {
            PazaakStage::OpponentTurn
        };
        let value = self.pazaak_main_draw(m);
        let s = side_mut(m, side);
        s.table.push(PazaakTableCard {
            value,
            from_hand: None,
        });
        let total = s.total();
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakCardDealt {
            tick,
            side,
            value,
            total,
        });
        if side == PazaakSide::Opponent {
            m.delay = OPPONENT_DELAY_TICKS;
        }
        self.pazaak_stand_if_forced(m, side)
    }

    fn pazaak_play_card(
        &mut self,
        m: &mut Match,
        side: PazaakSide,
        index: usize,
        choice: CardChoice,
    ) -> Option<PazaakMatchEnd> {
        let s = side_mut(m, side);
        let card = s.hand[index].card;
        s.hand[index].used = true;
        let value = lay(&mut s.table, card, choice);
        let total = s.total();
        m.card_played = true;
        if side == PazaakSide::Opponent {
            m.delay = OPPONENT_DELAY_TICKS;
        }
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakCardPlayed {
            tick,
            side,
            card,
            value,
            total,
        });
        self.pazaak_stand_if_forced(m, side)
    }

    /// Ends `side`'s turn, then judges.
    fn pazaak_end_turn(&mut self, m: &mut Match, side: PazaakSide) -> Option<PazaakMatchEnd> {
        let total = side_mut(m, side).total();
        let tick = self.tick;
        self.out
            .push(CoreEvent::PazaakTurnEnded { tick, side, total });
        self.pazaak_after_action(m, side)
    }

    fn pazaak_stand(&mut self, m: &mut Match, side: PazaakSide) -> Option<PazaakMatchEnd> {
        let s = side_mut(m, side);
        s.standing = true;
        let total = s.total();
        let tick = self.tick;
        self.out.push(CoreEvent::PazaakStood { tick, side, total });
        self.pazaak_after_action(m, side)
    }

    fn pazaak_after_action(&mut self, m: &mut Match, side: PazaakSide) -> Option<PazaakMatchEnd> {
        if let Some((outcome, reason)) = judge(&m.player, &m.foe, side, self.pazaak_rules()) {
            match outcome {
                PazaakSetOutcome::Player => m.player.sets += 1,
                PazaakSetOutcome::Opponent => m.foe.sets += 1,
                _ => {}
            }
            m.last_set = Some(outcome);
            *self
                .pazaak
                .stats
                .sets
                .entry(format!("{outcome:?}").to_ascii_lowercase())
                .or_insert(0) += 1;
            let tick = self.tick;
            self.out.push(CoreEvent::PazaakSetEnded {
                tick,
                outcome,
                reason,
                player_sets: m.player.sets,
                opponent_sets: m.foe.sets,
            });
            if m.player.sets >= SETS_TO_WIN {
                return Some(PazaakMatchEnd::Won);
            }
            if m.foe.sets >= SETS_TO_WIN {
                return Some(PazaakMatchEnd::Lost);
            }
            m.stage = PazaakStage::SetOver;
            m.delay = SET_PAUSE_TICKS;
            return None;
        }
        let next = other(side);
        let next = if side_ref(m, next).standing {
            side
        } else {
            next
        };
        self.pazaak_begin_turn(m, next)
    }

    fn pazaak_opponent_acts(&mut self, m: &mut Match) -> Option<PazaakMatchEnd> {
        match ai::decide(m) {
            Action::Play { index, choice } => {
                self.pazaak_play_card(m, PazaakSide::Opponent, index, choice)
            }
            Action::EndTurn => self.pazaak_end_turn(m, PazaakSide::Opponent),
            Action::Stand => self.pazaak_stand(m, PazaakSide::Opponent),
        }
    }

    /// Pays the stake, sets the result, closes the context and queues the end
    /// script.
    fn pazaak_close(&mut self, m: Match, end: PazaakMatchEnd) {
        let before = self.credits();
        let (after, name) = match end {
            PazaakMatchEnd::Won => {
                self.pazaak.stats.credits_won += u64::from(m.wager);
                (before.saturating_add(m.wager), "won")
            }
            PazaakMatchEnd::Lost => (before.saturating_sub(m.wager), "lost"),
            _ => (before.saturating_sub(m.wager), "quit"),
        };
        if end != PazaakMatchEnd::Won {
            self.pazaak.stats.credits_lost += u64::from(before - after);
        }
        *self.pazaak.stats.ended.entry(name.to_owned()).or_insert(0) += 1;
        let tick = self.tick;
        if after != before {
            self.set_credits(after);
            self.out.push(CoreEvent::CreditsChanged {
                tick,
                credits: after,
                delta: i64::from(after) - i64::from(before),
            });
        }
        self.pazaak.last_result = i32::from(end == PazaakMatchEnd::Won);
        self.out.push(CoreEvent::PazaakClosed {
            tick,
            end,
            wager: m.wager,
            credits: after,
        });
        self.control.close_screen();
        self.renotice_after_scene();
        if !m.end_script.is_empty() {
            self.pazaak.script_pending = Some(m.end_script);
        }
    }

    /// Runs one `Pazaak*` command (validated and applied at once).
    pub(crate) fn run_pazaak_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        let result = self.pazaak_command(body);
        let name = match body {
            CoreCommand::PazaakSideDeck { .. } => "side_deck",
            CoreCommand::PazaakWager { .. } => "wager",
            CoreCommand::PazaakPlayCard { .. } => "play_card",
            CoreCommand::PazaakEndTurn => "end_turn",
            CoreCommand::PazaakStand => "stand",
            _ => "quit",
        };
        let key = match result {
            Ok(()) => format!("{name}:accepted"),
            Err(RejectReason::CannotPlayPazaak(r)) => {
                format!("{name}:rejected:{}", super::refusal_name(r))
            }
            Err(_) => format!("{name}:rejected:no_match"),
        };
        *self.pazaak.stats.commands.entry(key).or_insert(0) += 1;
        result
    }

    fn pazaak_command(&mut self, body: &CoreCommand) -> Result<(), RejectReason> {
        if let CoreCommand::PazaakSideDeck { cards } = body {
            return self.pazaak_side_deck_command(cards.as_deref());
        }
        if !self.pazaak_open() {
            return Err(no_match());
        }
        let credits = self.credits();
        let Some(mut m) = self.pazaak.current.take() else {
            return Err(no_match());
        };
        let player_turn = m.stage == PazaakStage::PlayerTurn;
        let mut ended = None;
        let result = match body {
            CoreCommand::PazaakWager { amount } => {
                if m.stage != PazaakStage::Wager {
                    Err(refuse(PazaakRefusal::WrongStage))
                } else if *amount > m.max_wager {
                    Err(refuse(PazaakRefusal::WagerTooHigh))
                } else if *amount > credits {
                    Err(refuse(PazaakRefusal::NotEnoughCredits))
                } else if *amount == 0 && m.max_wager.min(credits) > 0 {
                    Err(refuse(PazaakRefusal::WagerTooLow))
                } else {
                    ended = self.pazaak_start_match(&mut m, *amount);
                    Ok(())
                }
            }
            CoreCommand::PazaakPlayCard {
                hand_index,
                minus,
                two,
            } => {
                let i = usize::from(*hand_index);
                if !player_turn {
                    Err(refuse(PazaakRefusal::WrongStage))
                } else if m.card_played {
                    Err(refuse(PazaakRefusal::CardAlreadyPlayed))
                } else if i >= m.player.hand.len() {
                    Err(refuse(PazaakRefusal::NoSuchCard))
                } else if m.player.hand[i].used {
                    Err(refuse(PazaakRefusal::CardUsed))
                } else {
                    let choice = CardChoice {
                        minus: *minus,
                        two: *two,
                    };
                    ended = self.pazaak_play_card(&mut m, PazaakSide::Player, i, choice);
                    Ok(())
                }
            }
            CoreCommand::PazaakEndTurn => {
                if player_turn {
                    ended = self.pazaak_end_turn(&mut m, PazaakSide::Player);
                    Ok(())
                } else {
                    Err(refuse(PazaakRefusal::WrongStage))
                }
            }
            CoreCommand::PazaakStand => {
                if player_turn {
                    ended = self.pazaak_stand(&mut m, PazaakSide::Player);
                    Ok(())
                } else {
                    Err(refuse(PazaakRefusal::WrongStage))
                }
            }
            CoreCommand::PazaakQuit => {
                ended = Some(PazaakMatchEnd::Quit);
                Ok(())
            }
            _ => Err(RejectReason::UnsupportedCommand),
        };
        match ended {
            Some(end) => self.pazaak_close(m, end),
            None => self.pazaak.current = Some(m),
        }
        result
    }

    /// `PazaakSideDeck`: validates and stores the choice. Accepted while no
    /// match is open and in the wager stage; the hands are dealt from it when
    /// the match starts.
    fn pazaak_side_deck_command(
        &mut self,
        cards: Option<&[PazaakCard]>,
    ) -> Result<(), RejectReason> {
        let waiting = self
            .pazaak
            .current
            .as_ref()
            .is_none_or(|m| !m.open || m.stage == PazaakStage::Wager);
        if !waiting {
            return Err(refuse(PazaakRefusal::WrongStage));
        }
        let Some(cards) = cards else {
            self.pazaak.side_deck = None;
            return Ok(());
        };
        if cards.is_empty() || cards.len() > SIDE_DECK_SIZE {
            return Err(refuse(PazaakRefusal::SideDeckSize));
        }
        let mut left: std::collections::BTreeMap<PazaakCard, usize> =
            std::collections::BTreeMap::new();
        for c in self.pazaak_cards_held() {
            *left.entry(c).or_insert(0) += 1;
        }
        for c in cards {
            match left.get_mut(c) {
                Some(n) if *n > 0 => *n -= 1,
                _ => return Err(refuse(PazaakRefusal::CardNotHeld)),
            }
        }
        self.set_pazaak_side_deck(Some(cards.to_vec()));
        Ok(())
    }

    /// The open match as a frontend shows it (`Query::Pazaak`).
    #[must_use]
    pub fn pazaak_view(&self) -> Option<PazaakView> {
        let m = self.pazaak.current.as_ref().filter(|m| m.open)?;
        let credits = self.credits();
        let table = |s: &Side| PazaakTableView {
            cards: s.table.clone(),
            total: s.total(),
            standing: s.standing,
            sets_won: s.sets,
        };
        let player_turn = m.stage == PazaakStage::PlayerTurn;
        Some(PazaakView {
            stage: m.stage,
            set: m.set,
            opponent_deck: m.deck_row,
            opponent: m.opponent,
            tutorial: m.tutorial,
            max_wager: m.max_wager,
            max_bet: m.max_wager.min(credits),
            wager: m.wager,
            credits,
            player: table(&m.player),
            opponent_table: table(&m.foe),
            hand: m
                .player
                .hand
                .iter()
                .map(|h| PazaakHandCard {
                    card: h.card,
                    used: h.used,
                })
                .collect(),
            opponent_hand_left: u8::try_from(m.foe.hand_left()).unwrap_or(u8::MAX),
            card_played_this_turn: m.card_played,
            last_set: m.last_set,
            can_play_card: player_turn && !m.card_played && m.player.hand_left() > 0,
            can_end_turn: player_turn,
            can_stand: player_turn,
            card_warning_below: self
                .pazaak_rules()
                .tutorial_card_below
                .filter(|_| m.tutorial),
        })
    }
}

fn side_mut(m: &mut Match, side: PazaakSide) -> &mut Side {
    if side == PazaakSide::Player {
        &mut m.player
    } else {
        &mut m.foe
    }
}

fn side_ref(m: &Match, side: PazaakSide) -> &Side {
    if side == PazaakSide::Player {
        &m.player
    } else {
        &m.foe
    }
}

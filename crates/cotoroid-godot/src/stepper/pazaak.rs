// SPDX-License-Identifier: GPL-3.0-or-later

//! The Pazaak screen in the stepper (protocol v30, ADR-0043,
//! `specs/pazaak.md`). Engine-free, like the rest of the stepper;
//! `world/pazaak_api.rs` forwards these calls to GDScript.
//!
//! * The match is the core's: [`PlayContext::Pazaak`] in the control view
//!   while it is open, its tables from [`Query::Pazaak`], and five commands
//!   ([`CoreCommand::PazaakWager`], [`CoreCommand::PazaakPlayCard`],
//!   [`CoreCommand::PazaakEndTurn`], [`CoreCommand::PazaakStand`],
//!   [`CoreCommand::PazaakQuit`]). The core validates every one; nothing here
//!   decides an outcome.
//! * **The clock is never held.** The opponent plays inside the core's step
//!   (one action every 45 ticks), so the context is not among the ones
//!   [`holds_clock`](super::holds_clock) stands still for.
//! * [`CoreEvent::PazaakOpened`] counts in [`Stepper::pazaak_serial`] so a
//!   panel rebuilds; the match's events become short narration lines
//!   ([`Stepper::pazaak_log`]) and [`CoreEvent::PazaakClosed`] is kept as
//!   [`Stepper::pazaak_last_end`].
//! * **The side deck.** The player's side deck is chosen before the hand is
//!   dealt (the stake command starts the match, or the match opens at once when
//!   the call allows no stake, so a choice may come before the match opens). [`Stepper::pazaak_cards_held`]
//!   lists the card items in the party's packs the way the core's default deck
//!   does (the party in order, a stack once per unit) but without the limit of
//!   ten, and [`Stepper::set_pazaak_side_deck`] queues it as
//!   [`CoreCommand::PazaakSideDeck`] (ADR-0043 amendment 1), so a recording
//!   and a remote frontend carry the choice.

use std::collections::VecDeque;

use cotoroid_protocol::{
    CommandId, CommandOutcome, CoreCommand, CoreEvent, PazaakCard, PazaakCardKind, PazaakMatchEnd,
    PazaakRefusal, PazaakSetOutcome, PazaakSetReason, PazaakSide, PazaakTableCard, PazaakView,
    PlayContext, Query, QueryResult, RejectReason,
};

use super::Stepper;

/// Narration lines kept for the panel.
const LOG_LINES: usize = 40;
/// Most cards a side deck holds (`pazaak::SIDE_DECK_SIZE`).
pub const SIDE_DECK_SIZE: usize = 10;

/// How the last match ended, from [`CoreEvent::PazaakClosed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PazaakEnded {
    /// Won, lost or quit.
    pub end: PazaakMatchEnd,
    /// The credits staked.
    pub wager: u32,
    /// The party's credits afterwards.
    pub credits: u32,
}

/// The screen's bookkeeping. Presentation only.
#[derive(Debug, Default)]
pub(super) struct PazaakUi {
    /// Matches opened so far.
    serial: u64,
    /// Narration of the match, newest last.
    log: VecDeque<String>,
    /// How the last match ended.
    last_end: Option<PazaakEnded>,
}

/// What became of a `Pazaak*` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PazaakOutcome {
    /// No tick has decided it yet.
    Pending,
    /// The core accepted it.
    Accepted,
    /// The core refused it.
    Refused(RejectReason),
    /// A later command replaced it.
    Superseded,
}

impl PazaakOutcome {
    /// `pending`, `accepted`, `refused` or `superseded`.
    #[must_use]
    pub fn state(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Refused(_) => "refused",
            Self::Superseded => "superseded",
        }
    }

    /// The core's name of the refusal (`cannot_play_pazaak:card_used`), empty
    /// unless refused.
    #[must_use]
    pub fn reason(self) -> String {
        match self {
            Self::Refused(r) => super::reject_name(r),
            _ => String::new(),
        }
    }

    /// A sentence for a refusal (empty otherwise). Presentation text only.
    #[must_use]
    pub fn sentence(self) -> String {
        match self {
            Self::Refused(RejectReason::NoPazaakMatch) => "No Pazaak match is open.".to_owned(),
            Self::Refused(RejectReason::CannotPlayPazaak(r)) => match r {
                PazaakRefusal::WrongStage => "You cannot do that now.".to_owned(),
                PazaakRefusal::WagerTooLow => "The stake must be at least 1.".to_owned(),
                PazaakRefusal::WagerTooHigh => "That stake is above the limit.".to_owned(),
                PazaakRefusal::NotEnoughCredits => "You do not have the credits.".to_owned(),
                PazaakRefusal::NoSuchCard => "There is no such card.".to_owned(),
                PazaakRefusal::CardUsed => "That card was played already.".to_owned(),
                PazaakRefusal::CardAlreadyPlayed => {
                    "You played a card this turn already.".to_owned()
                }
                _ => format!("Refused ({}).", self.reason()),
            },
            Self::Refused(_) => format!("Refused ({}).", self.reason()),
            _ => String::new(),
        }
    }
}

/// A card as text: `+3`, `-3`, `+/-3` (a flip card); KotOR II's special cards
/// `+/-1T`, `x2`, `2&4`, `3&6` and `+/-1/2`.
#[must_use]
pub fn card_text(card: PazaakCard) -> String {
    match card.kind {
        PazaakCardKind::Plus => format!("+{}", card.value),
        PazaakCardKind::Minus => format!("-{}", card.value),
        PazaakCardKind::Flip => format!("+/-{}", card.value),
        PazaakCardKind::Tiebreaker => "+/-1T".to_owned(),
        PazaakCardKind::Double => "x2".to_owned(),
        PazaakCardKind::FlipTwoFour => "2&4".to_owned(),
        PazaakCardKind::FlipThreeSix => "3&6".to_owned(),
        PazaakCardKind::Variable => "+/-1/2".to_owned(),
        _ => format!("?{}", card.value),
    }
}

/// `plus`, `minus`, `flip`, `tiebreaker`, `double`, `flip_two_four`,
/// `flip_three_six` or `variable`.
#[must_use]
pub fn card_kind_name(card: PazaakCard) -> &'static str {
    match card.kind {
        PazaakCardKind::Plus => "plus",
        PazaakCardKind::Minus => "minus",
        PazaakCardKind::Flip => "flip",
        PazaakCardKind::Tiebreaker => "tiebreaker",
        PazaakCardKind::Double => "double",
        PazaakCardKind::FlipTwoFour => "flip_two_four",
        PazaakCardKind::FlipThreeSix => "flip_three_six",
        PazaakCardKind::Variable => "variable",
        _ => "other",
    }
}

/// What a special card does, in our words; empty for a plus, minus or flip
/// card. Presentation text only.
#[must_use]
pub fn card_help(card: PazaakCard) -> &'static str {
    match card.kind {
        PazaakCardKind::Tiebreaker => {
            "Tiebreaker: plus or minus 1. If both sides stand on the same total, it wins you the set."
        }
        PazaakCardKind::Double => "Double: counts the same as the card before it on your table.",
        PazaakCardKind::FlipTwoFour => {
            "Flip 2 and 4: changes the sign of every 2 and 4 on your table, then counts 1."
        }
        PazaakCardKind::FlipThreeSix => {
            "Flip 3 and 6: changes the sign of every 3 and 6 on your table, then counts 1."
        }
        PazaakCardKind::Variable => "Variable: plus or minus, 1 or 2. Your pick.",
        _ => "",
    }
}

/// A table card as text: its value, a card played from the hand with its sign
/// and a star, a tiebreaker marked `T`.
#[must_use]
pub fn table_card_text(card: &PazaakTableCard) -> String {
    match card.from_hand.map(|h| h.kind) {
        Some(PazaakCardKind::Tiebreaker) => format!("{:+}T*", card.value),
        Some(_) => format!("{:+}*", card.value),
        None => card.value.to_string(),
    }
}

fn side_name(side: PazaakSide) -> &'static str {
    match side {
        PazaakSide::Player => "You",
        _ => "Opponent",
    }
}

fn signed(v: i8) -> String {
    if v < 0 {
        v.to_string()
    } else {
        format!("+{v}")
    }
}

/// The narration line of a Pazaak event, `None` for the other events.
fn narrate(event: &CoreEvent) -> Option<String> {
    Some(match event {
        CoreEvent::PazaakStarted { wager, .. } => format!("The match begins (stake {wager})."),
        CoreEvent::PazaakSetStarted { set, first, .. } => {
            format!("Set {set}: {} lead.", side_name(*first).to_lowercase())
        }
        CoreEvent::PazaakCardDealt {
            side, value, total, ..
        } => format!("{} draw {value} (total {total}).", side_name(*side)),
        CoreEvent::PazaakCardPlayed {
            side,
            card,
            value,
            total,
            ..
        } => format!(
            "{} play {} as {} (total {total}).",
            side_name(*side),
            card_text(*card),
            signed(*value)
        ),
        CoreEvent::PazaakTurnEnded { side, total, .. } => {
            format!("{} end the turn on {total}.", side_name(*side))
        }
        CoreEvent::PazaakStood { side, total, .. } => {
            format!("{} stand on {total}.", side_name(*side))
        }
        CoreEvent::PazaakSetEnded {
            outcome,
            reason,
            player_sets,
            opponent_sets,
            ..
        } => {
            let who = match outcome {
                PazaakSetOutcome::Player => "You win the set",
                PazaakSetOutcome::Opponent => "The opponent wins the set",
                _ => "The set is a tie",
            };
            let why = match reason {
                PazaakSetReason::Bust => "a bust",
                PazaakSetReason::Higher => "the higher total",
                PazaakSetReason::Equal => "equal totals",
                PazaakSetReason::NineCards => "nine cards on the table",
                PazaakSetReason::Tiebreaker => "equal totals and the tiebreaker",
                _ => "the rules",
            };
            format!("{who} ({why}). Sets {player_sets} to {opponent_sets}.")
        }
        CoreEvent::PazaakClosed {
            end,
            wager,
            credits,
            ..
        } => {
            let how = match end {
                PazaakMatchEnd::Won => "You won the match",
                PazaakMatchEnd::Lost => "You lost the match",
                _ => "You gave the match up",
            };
            format!("{how} (stake {wager}, credits {credits}).")
        }
        _ => return None,
    })
}

impl Stepper {
    /// Whether the latest snapshot says a Pazaak match is open.
    #[must_use]
    pub fn pazaak_open(&self) -> bool {
        matches!(self.current.control.context, PlayContext::Pazaak)
    }

    /// Counts matches opened so far; a panel that sees it change starts afresh.
    #[must_use]
    pub fn pazaak_serial(&self) -> u64 {
        self.pazaak_ui.serial
    }

    /// The open match, from the core's pure [`Query::Pazaak`].
    #[must_use]
    pub fn pazaak_view(&self) -> Option<PazaakView> {
        self.world
            .query(&[Query::Pazaak])
            .into_iter()
            .find_map(|r| match r {
                QueryResult::Pazaak(view) => view,
                _ => None,
            })
    }

    /// Narration of the match so far, oldest first.
    #[must_use]
    pub fn pazaak_log(&self) -> Vec<String> {
        self.pazaak_ui.log.iter().cloned().collect()
    }

    /// How the last match ended (`None` before any).
    #[must_use]
    pub fn pazaak_last_end(&self) -> Option<PazaakEnded> {
        self.pazaak_ui.last_end
    }

    /// Queues `PazaakWager`. The core validates it (the wager stage, the
    /// limit, the credits).
    pub fn pazaak_wager(&mut self, amount: u32) -> CommandId {
        self.queue(CoreCommand::PazaakWager { amount })
    }

    /// Queues `PazaakPlayCard` for hand slot `hand_index`; `minus` is for a
    /// card that has a choice of sign.
    pub fn pazaak_play_card(&mut self, hand_index: u8, minus: bool) -> CommandId {
        self.pazaak_play_card_as(hand_index, minus, false)
    }

    /// Queues `PazaakPlayCard` with the size of a variable card too: 2 when
    /// `two`, else 1.
    pub fn pazaak_play_card_as(&mut self, hand_index: u8, minus: bool, two: bool) -> CommandId {
        self.queue(CoreCommand::PazaakPlayCard {
            hand_index,
            minus,
            two,
        })
    }

    /// Queues `PazaakEndTurn`.
    pub fn pazaak_end_turn(&mut self) -> CommandId {
        self.queue(CoreCommand::PazaakEndTurn)
    }

    /// Queues `PazaakStand`.
    pub fn pazaak_stand(&mut self) -> CommandId {
        self.queue(CoreCommand::PazaakStand)
    }

    /// Queues `PazaakQuit`.
    pub fn pazaak_quit(&mut self) -> CommandId {
        self.queue(CoreCommand::PazaakQuit)
    }

    /// The result of the Pazaak command `id`.
    #[must_use]
    pub fn pazaak_outcome(&self, id: CommandId) -> PazaakOutcome {
        match self.result(id) {
            None => PazaakOutcome::Pending,
            Some((_, CommandOutcome::Accepted { .. })) => PazaakOutcome::Accepted,
            Some((_, CommandOutcome::Rejected(r))) => PazaakOutcome::Refused(r),
            Some((_, _)) => PazaakOutcome::Superseded,
        }
    }

    /// Every Pazaak card in the packs of the party, in the core's
    /// default-deck order (the pack holders in order, each pack in order, a stack once
    /// per unit), without the limit of ten. What the side-deck chooser lists.
    #[must_use]
    pub fn pazaak_cards_held(&self) -> Vec<PazaakCard> {
        self.world.pazaak_cards_held()
    }

    /// The side deck the next match will use: the chosen one, else the core's
    /// default from the cards held.
    #[must_use]
    pub fn pazaak_side_deck(&self) -> Vec<PazaakCard> {
        self.world
            .pazaak()
            .side_deck()
            .map_or_else(|| self.world.pazaak_default_side_deck(), <[_]>::to_vec)
    }

    /// Whether a side deck was chosen (otherwise the default plays).
    #[must_use]
    pub fn pazaak_side_deck_chosen(&self) -> bool {
        self.world.pazaak().side_deck().is_some()
    }

    /// Queues `PazaakSideDeck` with the player's chosen side deck (one to ten
    /// cards the party holds, else the core refuses it), or `None` for the
    /// default. Takes effect when the next hand is dealt.
    pub fn set_pazaak_side_deck(&mut self, deck: Option<Vec<PazaakCard>>) -> CommandId {
        self.queue(CoreCommand::PazaakSideDeck { cards: deck })
    }

    /// Reads the Pazaak events of a tick.
    pub(super) fn note_pazaak_events(&mut self, events: &[CoreEvent]) {
        for event in events {
            match event {
                CoreEvent::PazaakOpened { .. } => {
                    self.pazaak_ui.serial += 1;
                    self.pazaak_ui.log.clear();
                    self.pazaak_ui.last_end = None;
                }
                CoreEvent::PazaakClosed {
                    end,
                    wager,
                    credits,
                    ..
                } => {
                    self.pazaak_ui.last_end = Some(PazaakEnded {
                        end: *end,
                        wager: *wager,
                        credits: *credits,
                    });
                }
                _ => {}
            }
            if let Some(line) = narrate(event) {
                self.pazaak_ui.log.push_back(line);
                while self.pazaak_ui.log.len() > LOG_LINES {
                    self.pazaak_ui.log.pop_front();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cotoroid_protocol::Tick;

    use super::super::{StepperConfig, holds_clock};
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

    fn card(kind: PazaakCardKind, value: u8) -> PazaakCard {
        PazaakCard { kind, value }
    }

    #[test]
    fn the_clock_is_never_held_for_a_match() {
        // The opponent plays inside the core's step.
        assert!(!holds_clock(true, &PlayContext::Pazaak, false));
        let mut s = module_stepper();
        s.set_hold_clock_for_screens(true);
        s.current.control.context = PlayContext::Pazaak;
        assert!(s.pazaak_open() && !s.clock_is_held());
        assert!(s.advance(DT * 3.0).ticks > 0);
    }

    #[test]
    fn no_match_is_open_by_default() {
        let s = module_stepper();
        assert!(!s.pazaak_open());
        assert_eq!(s.pazaak_serial(), 0);
        assert_eq!(s.pazaak_view(), None);
        assert_eq!(s.pazaak_last_end(), None);
        assert!(s.pazaak_log().is_empty());
        assert!(s.pazaak_cards_held().is_empty());
        assert!(!s.pazaak_side_deck_chosen());
    }

    #[test]
    fn the_core_refuses_the_commands_without_a_match_and_the_refusals_have_names() {
        let mut s = module_stepper();
        let ids = [
            s.pazaak_wager(5),
            s.pazaak_play_card(0, false),
            s.pazaak_end_turn(),
            s.pazaak_stand(),
            s.pazaak_quit(),
        ];
        s.advance(DT);
        for id in ids {
            let o = s.pazaak_outcome(id);
            assert_eq!(o, PazaakOutcome::Refused(RejectReason::NoPazaakMatch));
            assert_eq!(o.state(), "refused");
            assert_eq!(o.reason(), "no_pazaak_match");
            assert!(!o.sentence().is_empty());
        }
        for (r, name) in [
            (PazaakRefusal::WrongStage, "wrong_stage"),
            (PazaakRefusal::WagerTooHigh, "wager_too_high"),
            (PazaakRefusal::WagerTooLow, "wager_too_low"),
            (PazaakRefusal::NotEnoughCredits, "not_enough_credits"),
            (PazaakRefusal::NoSuchCard, "no_such_card"),
            (PazaakRefusal::CardUsed, "card_used"),
            (PazaakRefusal::CardAlreadyPlayed, "card_already_played"),
        ] {
            let o = PazaakOutcome::Refused(RejectReason::CannotPlayPazaak(r));
            assert_eq!(o.reason(), format!("cannot_play_pazaak:{name}"));
            assert!(!o.sentence().is_empty() && !o.sentence().contains("Refused ("));
        }
        assert_eq!(PazaakOutcome::Pending.state(), "pending");
        assert_eq!(PazaakOutcome::Accepted.sentence(), "");
        assert_eq!(PazaakOutcome::Superseded.state(), "superseded");
    }

    #[test]
    fn the_commands_are_queued_in_call_order() {
        let mut s = module_stepper();
        let ids: Vec<u64> = [
            s.pazaak_wager(7),
            s.pazaak_play_card(2, true),
            s.pazaak_end_turn(),
            s.pazaak_stand(),
            s.pazaak_quit(),
        ]
        .iter()
        .map(|c| c.0)
        .collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::PazaakWager { amount: 7 },
                CoreCommand::PazaakPlayCard {
                    hand_index: 2,
                    minus: true,
                    two: false,
                },
                CoreCommand::PazaakEndTurn,
                CoreCommand::PazaakStand,
                CoreCommand::PazaakQuit,
            ]
        );
    }

    #[test]
    fn an_opening_is_counted_and_clears_the_last_match() {
        let mut s = module_stepper();
        s.note_pazaak_events(&[
            CoreEvent::PazaakStarted {
                tick: Tick(1),
                wager: 0,
            },
            CoreEvent::PazaakClosed {
                tick: Tick(2),
                end: PazaakMatchEnd::Won,
                wager: 5,
                credits: 105,
            },
        ]);
        assert_eq!(s.pazaak_serial(), 0);
        assert_eq!(
            s.pazaak_last_end(),
            Some(PazaakEnded {
                end: PazaakMatchEnd::Won,
                wager: 5,
                credits: 105
            })
        );
        assert_eq!(s.pazaak_log().len(), 2);
        s.note_pazaak_events(&[CoreEvent::PazaakOpened {
            tick: Tick(3),
            opponent_deck: 1,
            max_wager: 10,
            tutorial: false,
        }]);
        assert_eq!(s.pazaak_serial(), 1);
        assert_eq!(s.pazaak_last_end(), None);
        assert!(s.pazaak_log().is_empty());
    }

    #[test]
    fn the_narration_is_kept_to_a_limit_and_names_each_event() {
        let mut s = module_stepper();
        let events: Vec<CoreEvent> = (0..60)
            .map(|i| CoreEvent::PazaakCardDealt {
                tick: Tick(i),
                side: PazaakSide::Opponent,
                value: 4,
                total: 4,
            })
            .collect();
        s.note_pazaak_events(&events);
        assert_eq!(s.pazaak_log().len(), LOG_LINES);
        let line = narrate(&CoreEvent::PazaakCardPlayed {
            tick: Tick(1),
            side: PazaakSide::Player,
            card: card(PazaakCardKind::Flip, 3),
            value: -3,
            total: 12,
        })
        .unwrap();
        assert_eq!(line, "You play +/-3 as -3 (total 12).");
        assert!(
            narrate(&CoreEvent::PazaakSetEnded {
                tick: Tick(1),
                outcome: PazaakSetOutcome::Tie,
                reason: PazaakSetReason::Equal,
                player_sets: 1,
                opponent_sets: 2,
            })
            .unwrap()
            .contains("Sets 1 to 2")
        );
        assert_eq!(
            narrate(&CoreEvent::GalaxyMapClosed {
                tick: Tick(1),
                reason: cotoroid_protocol::GalaxyMapEnd::Cancelled
            }),
            None
        );
    }

    #[test]
    fn cards_have_text_and_kind_names() {
        assert_eq!(card_text(card(PazaakCardKind::Plus, 4)), "+4");
        assert_eq!(card_text(card(PazaakCardKind::Minus, 2)), "-2");
        assert_eq!(card_text(card(PazaakCardKind::Flip, 6)), "+/-6");
        assert_eq!(card_kind_name(card(PazaakCardKind::Flip, 1)), "flip");
        assert_eq!(card_kind_name(card(PazaakCardKind::Plus, 1)), "plus");
        assert_eq!(card_kind_name(card(PazaakCardKind::Minus, 1)), "minus");
    }

    #[test]
    fn a_chosen_side_deck_is_queued_as_a_command_and_the_core_validates_it() {
        let mut s = module_stepper();
        let deck = vec![card(PazaakCardKind::Plus, 6), card(PazaakCardKind::Flip, 2)];
        let id = s.set_pazaak_side_deck(Some(deck.clone()));
        let clear = s.set_pazaak_side_deck(None);
        assert_eq!(
            s.queued_commands()
                .iter()
                .map(|c| c.body.clone())
                .collect::<Vec<_>>(),
            vec![
                CoreCommand::PazaakSideDeck { cards: Some(deck) },
                CoreCommand::PazaakSideDeck { cards: None },
            ]
        );
        s.advance(1.0 / 20.0);
        // The synthetic module holds no Pazaak cards: the choice is refused,
        // the default (none) stays; clearing is always fine.
        assert_eq!(
            s.pazaak_outcome(id),
            PazaakOutcome::Refused(RejectReason::CannotPlayPazaak(PazaakRefusal::CardNotHeld))
        );
        assert_eq!(s.pazaak_outcome(clear), PazaakOutcome::Accepted);
        assert!(!s.pazaak_side_deck_chosen());
    }

    #[test]
    fn the_special_cards_have_their_own_text_names_and_help() {
        let kinds = [
            PazaakCardKind::Tiebreaker,
            PazaakCardKind::Double,
            PazaakCardKind::FlipTwoFour,
            PazaakCardKind::FlipThreeSix,
            PazaakCardKind::Variable,
        ];
        let mut texts = std::collections::BTreeSet::new();
        for kind in kinds {
            let c = cotoroid_core::pazaak::cards::special_card(kind);
            assert!(!card_text(c).starts_with('?') && card_kind_name(c) != "other");
            assert!(!card_help(c).is_empty());
            texts.insert(card_text(c));
        }
        assert_eq!(texts.len(), kinds.len());
        assert_eq!(card_help(card(PazaakCardKind::Flip, 1)), "");
        let on_table = |value, from_hand| table_card_text(&PazaakTableCard { value, from_hand });
        assert_eq!(on_table(7, None), "7");
        assert_eq!(on_table(-4, None), "-4");
        assert_eq!(on_table(3, Some(card(PazaakCardKind::Plus, 3))), "+3*");
        assert_eq!(
            on_table(-1, Some(card(PazaakCardKind::Tiebreaker, 1))),
            "-1T*"
        );
    }
}

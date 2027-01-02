// SPDX-License-Identifier: GPL-3.0-or-later

//! Pazaak in the core (ADR-0043, `specs/pazaak.md`): the rules, the match
//! state and the modal play context `PlayPazaak` opens.
//!
//! * **State** ([`PazaakState`]): the match in progress (or asked for), the
//!   result `GetLastPazaakResult` answers, the draw counter of the random
//!   stream, an end script waiting to run and the player's chosen side deck.
//!   It is saved by Cotoroid saves (ADR-0031 amendment 21) and skipped while
//!   default, so a world that never met Pazaak writes the bytes it wrote
//!   before.
//! * **Rules** (this file): a card of the shared main deck (four
//!   each of 1 to 10, shuffled, rebuilt when empty, kept across the sets of a
//!   match) is laid face up at the start of every turn; the active side may
//!   then play one hand card, and ends the turn or stands. A total of 20 or a
//!   full table of nine stands by itself. A total over 20 at the end of a turn
//!   is a bust and loses the set; when both stand the higher total wins and
//!   equal totals are a tie that does not count. The player leads every set.
//!   Three sets win the match. The hand is four cards drawn from a side deck
//!   of ten, each usable once per match.
//! * **KotOR II** (`GameTraits::pazaak`, amendment 4) adds five special side
//!   cards ([`lay`]), a set won by filling the table, a tiebreaker for equal
//!   totals and a player who stands by itself when ahead.
//! * **Opponent** ([`ai`]): a deterministic rule-based policy.
//! * **Random stream**: [`PAZAAK_STREAM`] of the world's seed, a pure draw at
//!   a position given by the saved draw counter.
//! * **Session** ([`session`]): `PlayPazaak` asks for the screen, the match
//!   opens when the play context is the world, the player acts through
//!   `Pazaak*` commands, the opponent plays over the next ticks, and the end
//!   pays the stake, sets the result and runs the end script.
//!
//! Nothing here names a module, script, tag or global of the game. The card
//! items are recognised by the base item row's label and decoded from their
//! tag (`cards.rs`); the opponents' decks are `pazaakdecks.2da`.

pub mod ai;
pub mod cards;
pub mod policy;
pub mod session;

use cotoroid_protocol::{
    EntityId, PazaakCard, PazaakCardKind, PazaakSetOutcome, PazaakSetReason, PazaakSide,
    PazaakStage, PazaakTableCard,
};
use cotoroid_resources::PazaakTraits;
use serde::{Deserialize, Serialize};

/// The random stream of the world's seed Pazaak draws from (1 script, 2
/// combat, 3 variants, 4 initiative and walking, 7 traps).
pub const PAZAAK_STREAM: u64 = 11;
/// Sets that win a match.
pub const SETS_TO_WIN: u8 = 3;
/// A total above this is a bust.
pub const BUST_LIMIT: i32 = 20;
/// Places on a table; a full one stands its side.
pub const TABLE_SIZE: usize = 9;
/// Cards in a hand.
pub const HAND_SIZE: usize = 4;
/// Cards in a side deck.
pub const SIDE_DECK_SIZE: usize = 10;
/// The highest main-deck card.
pub const MAIN_DECK_MAX: u32 = 10;
/// Copies of each value in the main deck.
pub const MAIN_DECK_COPIES: usize = 4;
/// Ticks the opponent waits before each action (pacing for the frontend).
pub const OPPONENT_DELAY_TICKS: u32 = 45;
/// Ticks between a finished set and the next.
pub const SET_PAUSE_TICKS: u32 = 90;

/// A hand slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandSlot {
    /// The card.
    pub card: PazaakCard,
    /// Played already this match.
    pub used: bool,
}

/// One side of a match.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    /// The cards on the table.
    pub table: Vec<PazaakTableCard>,
    /// Standing this set.
    pub standing: bool,
    /// Sets won.
    pub sets: u8,
    /// The hand.
    pub hand: Vec<HandSlot>,
}

impl Side {
    /// The table's total.
    #[must_use]
    pub fn total(&self) -> i32 {
        self.table.iter().map(|c| i32::from(c.value)).sum()
    }

    /// Every place of the table is taken.
    #[must_use]
    pub fn full(&self) -> bool {
        self.table.len() >= TABLE_SIZE
    }

    /// A tiebreaker card lies on the table.
    #[must_use]
    pub fn has_tiebreaker(&self) -> bool {
        self.table.iter().any(|c| {
            c.from_hand
                .is_some_and(|h| h.kind == PazaakCardKind::Tiebreaker)
        })
    }

    /// Unused hand cards.
    #[must_use]
    pub fn hand_left(&self) -> usize {
        self.hand.iter().filter(|h| !h.used).count()
    }
}

/// How the holder of a card plays it: its sign and, for a variable card, its
/// size. A kind that leaves nothing to choose ignores it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CardChoice {
    /// Counts minus.
    pub minus: bool,
    /// A variable card counts 2.
    pub two: bool,
}

/// The ways a card of `kind` can be played, minus before plus and 1 before 2
/// (the order the opponent weighs them in).
#[must_use]
pub const fn choices(kind: PazaakCardKind) -> &'static [CardChoice] {
    match kind {
        PazaakCardKind::Flip | PazaakCardKind::Tiebreaker => SIGNS,
        PazaakCardKind::Variable => SIGNS_AND_SIZES,
        _ => PLAIN_CHOICE,
    }
}

const PLAIN_CHOICE: &[CardChoice] = &[CardChoice {
    minus: false,
    two: false,
}];

const SIGNS: &[CardChoice] = &[
    CardChoice {
        minus: true,
        two: false,
    },
    CardChoice {
        minus: false,
        two: false,
    },
];

const SIGNS_AND_SIZES: &[CardChoice] = &[
    CardChoice {
        minus: true,
        two: false,
    },
    CardChoice {
        minus: false,
        two: false,
    },
    CardChoice {
        minus: true,
        two: true,
    },
    CardChoice {
        minus: false,
        two: true,
    },
];

/// Lays a hand card on `table` and returns what it counts. A double counts what
/// the card before it counts; a sign turner makes every card on the table that
/// counts plus one of its two numbers count minus, leaves those that already
/// count minus, and counts nothing itself.
pub fn lay(table: &mut Vec<PazaakTableCard>, card: PazaakCard, choice: CardChoice) -> i8 {
    let signed = |v: i8| if choice.minus { -v } else { v };
    let mut turn = |numbers: [u8; 2]| {
        for c in table.iter_mut() {
            if u8::try_from(c.value).is_ok_and(|v| numbers.contains(&v)) {
                c.value = c.value.saturating_neg();
            }
        }
        0
    };
    let value = match card.kind {
        PazaakCardKind::Tiebreaker => signed(1),
        PazaakCardKind::Variable => signed(if choice.two { 2 } else { 1 }),
        PazaakCardKind::FlipTwoFour => turn([2, 4]),
        PazaakCardKind::FlipThreeSix => turn([3, 6]),
        PazaakCardKind::Double => table.last().map_or(0, |c| c.value),
        _ => card_delta(card, choice.minus),
    };
    table.push(PazaakTableCard {
        value,
        from_hand: Some(card),
    });
    value
}

/// The total of `table` with `card` laid on it as `choice`.
#[must_use]
pub fn total_with(table: &[PazaakTableCard], card: PazaakCard, choice: CardChoice) -> i32 {
    let mut table = table.to_vec();
    lay(&mut table, card, choice);
    table.iter().map(|c| i32::from(c.value)).sum()
}

/// What a plus, minus or flip card counts when played (`minus` chooses a flip
/// card's sign).
#[must_use]
pub fn card_delta(card: PazaakCard, minus: bool) -> i8 {
    let v = i8::try_from(card.value).unwrap_or(0);
    match card.kind {
        PazaakCardKind::Plus => v,
        PazaakCardKind::Minus => -v,
        _ => {
            if minus {
                -v
            } else {
                v
            }
        }
    }
}

/// The other side.
#[must_use]
pub const fn other(side: PazaakSide) -> PazaakSide {
    match side {
        PazaakSide::Opponent => PazaakSide::Player,
        _ => PazaakSide::Opponent,
    }
}

const fn winner(side: PazaakSide) -> PazaakSetOutcome {
    match side {
        PazaakSide::Player => PazaakSetOutcome::Player,
        _ => PazaakSetOutcome::Opponent,
    }
}

/// How the tables stand, if the set is decided: `None` while it goes on.
/// `active` is the side that just ended its turn or stood; it is judged
/// first. `rules` is the game's ([`cotoroid_resources::GameTraits::pazaak`]).
#[must_use]
pub fn judge(
    player: &Side,
    opponent: &Side,
    active: PazaakSide,
    rules: &PazaakTraits,
) -> Option<(PazaakSetOutcome, PazaakSetReason)> {
    let of = |s: PazaakSide| {
        if s == PazaakSide::Player {
            player
        } else {
            opponent
        }
    };
    // Both over 20 at once is a tie. The flow cannot
    // reach it: the first bust ends the set. It is kept for a state a save or a
    // test builds.
    if player.total() > BUST_LIMIT && opponent.total() > BUST_LIMIT {
        return Some((PazaakSetOutcome::Tie, PazaakSetReason::Equal));
    }
    let order = [active, other(active)];
    for s in order {
        if of(s).total() > BUST_LIMIT {
            return Some((winner(other(s)), PazaakSetReason::Bust));
        }
    }
    if player.standing && opponent.standing {
        if rules.full_table_wins && player.full() != opponent.full() {
            let filled = if player.full() {
                PazaakSide::Player
            } else {
                PazaakSide::Opponent
            };
            return Some((winner(filled), PazaakSetReason::NineCards));
        }
        let (p, o) = (player.total(), opponent.total());
        return Some(match p.cmp(&o) {
            std::cmp::Ordering::Greater => (PazaakSetOutcome::Player, PazaakSetReason::Higher),
            std::cmp::Ordering::Less => (PazaakSetOutcome::Opponent, PazaakSetReason::Higher),
            std::cmp::Ordering::Equal => {
                match (player.has_tiebreaker(), opponent.has_tiebreaker()) {
                    (true, false) => (PazaakSetOutcome::Player, PazaakSetReason::Tiebreaker),
                    (false, true) => (PazaakSetOutcome::Opponent, PazaakSetReason::Tiebreaker),
                    _ => (PazaakSetOutcome::Tie, PazaakSetReason::Equal),
                }
            }
        });
    }
    None
}

/// A match, asked for or in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    /// The screen is open (otherwise the request waits for the world context).
    pub open: bool,
    /// Where the match is.
    pub stage: PazaakStage,
    /// The set being played, from 1.
    pub set: u8,
    /// The `pazaakdecks.2da` row.
    pub deck_row: i32,
    /// The opponent creature of the call.
    pub opponent: Option<EntityId>,
    /// The call asked for the tutorial.
    pub tutorial: bool,
    /// The largest stake the call allows.
    pub max_wager: u32,
    /// The stake.
    pub wager: u32,
    /// The end script (lowercase; empty when none).
    pub end_script: String,
    /// The player.
    pub player: Side,
    /// The opponent.
    pub foe: Side,
    /// The side whose turn it is.
    pub turn: PazaakSide,
    /// A hand card was played this turn.
    pub card_played: bool,
    /// Ticks before the opponent acts or the next set begins.
    pub delay: u32,
    /// How the last set came out.
    pub last_set: Option<PazaakSetOutcome>,
    /// The main deck's cards still to draw, the next one last; empty before
    /// the first draw and when it runs out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck: Vec<i8>,
}

/// Tooling counters (not saved, not hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PazaakStats {
    /// `PlayPazaak` calls accepted.
    pub requested: u64,
    /// Calls refused because a match was asked for or open.
    pub busy: u64,
    /// Matches opened.
    pub opened: u64,
    /// Matches by end: won, lost, quit.
    pub ended: std::collections::BTreeMap<String, u64>,
    /// Sets by outcome.
    pub sets: std::collections::BTreeMap<String, u64>,
    /// Commands by outcome.
    pub commands: std::collections::BTreeMap<String, u64>,
    /// End scripts run.
    pub scripts_run: u64,
    /// End scripts the engine did not hold.
    pub scripts_missing: u64,
    /// Opponent decks that were not a row of the table.
    pub unknown_decks: u64,
    /// `GetLastPazaakResult` calls.
    pub result_reads: u64,
    /// Credits the player won.
    pub credits_won: u64,
    /// Credits the player lost.
    pub credits_lost: u64,
}

/// The saved Pazaak state of a world (module docs).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PazaakState {
    /// The match asked for or in progress.
    pub(crate) current: Option<Match>,
    /// `GetLastPazaakResult`: 1 a win, 0 anything else (also before any match).
    pub(crate) last_result: i32,
    /// Draws taken from the stream.
    pub(crate) draws: u64,
    /// An end script to run in the next Pazaak phase.
    pub(crate) script_pending: Option<String>,
    /// The player's chosen side deck (68c's chooser); `None` plays the
    /// default from the cards held.
    pub(crate) side_deck: Option<Vec<PazaakCard>>,
    /// Faces the next draws take instead of the stream (tests only).
    #[serde(skip)]
    pub(crate) forced: std::collections::VecDeque<u32>,
    #[serde(skip)]
    pub(crate) stats: PazaakStats,
}

impl PartialEq for PazaakState {
    fn eq(&self, other: &Self) -> bool {
        self.current == other.current
            && self.last_result == other.last_result
            && self.draws == other.draws
            && self.script_pending == other.script_pending
            && self.side_deck == other.side_deck
    }
}

impl Eq for PazaakState {}

impl PazaakState {
    /// Whether nothing was ever stored here (the counters are not state).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The match, when one is asked for or open.
    #[must_use]
    pub fn current(&self) -> Option<&Match> {
        self.current.as_ref()
    }

    /// `GetLastPazaakResult`.
    #[must_use]
    pub fn last_result(&self) -> i32 {
        self.last_result
    }

    /// The player's chosen side deck.
    #[must_use]
    pub fn side_deck(&self) -> Option<&[PazaakCard]> {
        self.side_deck.as_deref()
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> &PazaakStats {
        &self.stats
    }

    /// Carried into the world of the next module.
    pub(crate) fn carry_from(&mut self, old: &Self) {
        *self = old.clone();
    }
}

/// A stable name of a refusal (counters, CLI).
#[must_use]
pub const fn refusal_name(r: cotoroid_protocol::PazaakRefusal) -> &'static str {
    use cotoroid_protocol::PazaakRefusal as P;
    match r {
        P::WrongStage => "wrong_stage",
        P::WagerTooHigh => "wager_too_high",
        P::WagerTooLow => "wager_too_low",
        P::NotEnoughCredits => "not_enough_credits",
        P::NoSuchCard => "no_such_card",
        P::CardUsed => "card_used",
        P::CardAlreadyPlayed => "card_already_played",
        P::SideDeckSize => "side_deck_size",
        P::CardNotHeld => "card_not_held",
        #[allow(unreachable_patterns)]
        _ => "other",
    }
}

/// Whether `body` is a Pazaak command.
pub(crate) fn is_pazaak_command(body: &cotoroid_protocol::CoreCommand) -> bool {
    use cotoroid_protocol::CoreCommand as C;
    matches!(
        body,
        C::PazaakSideDeck { .. }
            | C::PazaakWager { .. }
            | C::PazaakPlayCard { .. }
            | C::PazaakEndTurn
            | C::PazaakStand
            | C::PazaakQuit
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::GameId;

    const K1: &PazaakTraits = &GameId::K1.traits().pazaak;
    const K2: &PazaakTraits = &GameId::K2.traits().pazaak;

    fn side(values: &[i8], standing: bool) -> Side {
        Side {
            table: values
                .iter()
                .map(|v| PazaakTableCard {
                    value: *v,
                    from_hand: None,
                })
                .collect(),
            standing,
            ..Side::default()
        }
    }

    #[test]
    fn a_bust_loses_whoever_is_active() {
        let bust = side(&[10, 10, 5], false);
        let fine = side(&[10, 5], false);
        for active in [PazaakSide::Player, PazaakSide::Opponent] {
            assert_eq!(
                judge(&bust, &fine, active, K1),
                Some((PazaakSetOutcome::Opponent, PazaakSetReason::Bust))
            );
            assert_eq!(
                judge(&fine, &bust, active, K1),
                Some((PazaakSetOutcome::Player, PazaakSetReason::Bust))
            );
        }
    }

    #[test]
    fn both_sides_over_twenty_is_a_tie() {
        let p = side(&[10, 10, 5], false);
        let o = side(&[10, 10, 6], false);
        for active in [PazaakSide::Player, PazaakSide::Opponent] {
            assert_eq!(
                judge(&p, &o, active, K1),
                Some((PazaakSetOutcome::Tie, PazaakSetReason::Equal))
            );
        }
    }

    #[test]
    fn a_full_table_is_judged_by_totals_higher_wins_and_a_tie_does_not_count() {
        // Nine cards decide nothing by themselves.
        let p = side(&[1; 9], true);
        let o = side(&[10], false);
        assert_eq!(judge(&p, &o, PazaakSide::Player, K1), None);
        let o = side(&[10, 9], true);
        assert_eq!(
            judge(&p, &o, PazaakSide::Player, K1),
            Some((PazaakSetOutcome::Opponent, PazaakSetReason::Higher))
        );
        let a = side(&[10, 8], true);
        let b = side(&[9, 9], true);
        assert_eq!(
            judge(&a, &b, PazaakSide::Player, K1),
            Some((PazaakSetOutcome::Tie, PazaakSetReason::Equal))
        );
        let c = side(&[10, 9], true);
        assert_eq!(
            judge(&c, &b, PazaakSide::Player, K1),
            Some((PazaakSetOutcome::Player, PazaakSetReason::Higher))
        );
        assert_eq!(judge(&c, &side(&[3], false), PazaakSide::Player, K1), None);
    }

    #[test]
    fn card_deltas() {
        let c = |kind, value| PazaakCard { kind, value };
        assert_eq!(card_delta(c(PazaakCardKind::Plus, 3), true), 3);
        assert_eq!(card_delta(c(PazaakCardKind::Minus, 3), false), -3);
        assert_eq!(card_delta(c(PazaakCardKind::Flip, 4), true), -4);
        assert_eq!(card_delta(c(PazaakCardKind::Flip, 4), false), 4);
    }

    fn table_of(values: &[i8]) -> Vec<PazaakTableCard> {
        side(values, false).table
    }

    fn card(kind: PazaakCardKind) -> PazaakCard {
        PazaakCard { kind, value: 1 }
    }

    const MINUS: CardChoice = CardChoice {
        minus: true,
        two: false,
    };
    const PLUS: CardChoice = CardChoice {
        minus: false,
        two: false,
    };

    fn values(table: &[PazaakTableCard]) -> Vec<i8> {
        table.iter().map(|c| c.value).collect()
    }

    #[test]
    fn a_sign_turner_makes_its_two_plus_numbers_minus_and_counts_nothing() {
        let mut t = table_of(&[2, 4, 3, 6, 5]);
        lay(
            &mut t,
            PazaakCard {
                kind: PazaakCardKind::Minus,
                value: 4,
            },
            PLUS,
        );
        assert_eq!(lay(&mut t, card(PazaakCardKind::FlipTwoFour), MINUS), 0);
        assert_eq!(values(&t), [-2, -4, 3, 6, 5, -4, 0]);
        // The other pair leaves the twos and fours, and turning twice changes
        // nothing more.
        lay(&mut t, card(PazaakCardKind::FlipThreeSix), PLUS);
        assert_eq!(values(&t), [-2, -4, -3, -6, 5, -4, 0, 0]);
        lay(&mut t, card(PazaakCardKind::FlipThreeSix), PLUS);
        assert_eq!(values(&t), [-2, -4, -3, -6, 5, -4, 0, 0, 0]);
        // A card from the hand is turned like any other: a variable 2.
        let mut t = table_of(&[10]);
        lay(
            &mut t,
            card(PazaakCardKind::Variable),
            CardChoice {
                minus: false,
                two: true,
            },
        );
        lay(&mut t, card(PazaakCardKind::FlipTwoFour), PLUS);
        assert_eq!(values(&t), [10, -2, 0]);
    }

    #[test]
    fn a_double_counts_what_the_card_before_it_counts_now() {
        let mut t = table_of(&[7]);
        assert_eq!(lay(&mut t, card(PazaakCardKind::Double), PLUS), 7);
        // A turned card is doubled with its new sign.
        let mut t = vec![PazaakTableCard {
            value: -4,
            from_hand: None,
        }];
        assert_eq!(lay(&mut t, card(PazaakCardKind::Double), PLUS), -4);
        // After a sign turner it doubles the turner's nothing.
        lay(&mut t, card(PazaakCardKind::FlipTwoFour), PLUS);
        assert_eq!(values(&t), [-4, -4, 0]);
        assert_eq!(lay(&mut t, card(PazaakCardKind::Double), PLUS), 0);
        // Nothing before it, and a value no table holds: no panic.
        assert_eq!(lay(&mut Vec::new(), card(PazaakCardKind::Double), PLUS), 0);
        let mut t = table_of(&[i8::MIN]);
        assert_eq!(lay(&mut t, card(PazaakCardKind::Double), PLUS), i8::MIN);
    }

    #[test]
    fn a_tiebreaker_and_a_variable_card_count_what_their_holder_chooses() {
        for (kind, want) in [
            (PazaakCardKind::Tiebreaker, &[-1, 1][..]),
            (PazaakCardKind::Variable, &[-1, 1, -2, 2][..]),
        ] {
            let got: Vec<i32> = choices(kind)
                .iter()
                .map(|c| total_with(&table_of(&[10]), card(kind), *c) - 10)
                .collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn a_full_table_wins_once_both_stand_in_the_second_game_only() {
        let full = side(&[1; 9], true);
        let far = side(&[10, 9], true);
        for (p, o, who) in [
            (&full, &far, PazaakSetOutcome::Player),
            (&far, &full, PazaakSetOutcome::Opponent),
        ] {
            for active in [PazaakSide::Player, PazaakSide::Opponent] {
                assert_eq!(
                    judge(p, o, active, K2),
                    Some((who, PazaakSetReason::NineCards))
                );
                assert_eq!(
                    judge(p, o, active, K1).map(|j| j.1),
                    Some(PazaakSetReason::Higher)
                );
            }
        }
        // The other side plays on until it stands.
        assert_eq!(
            judge(&full, &side(&[10], false), PazaakSide::Player, K2),
            None
        );
        // Over 20 a full table is a bust; two full tables compare totals.
        let bust = side(&[3; 9], true);
        assert_eq!(
            judge(&bust, &far, PazaakSide::Player, K2),
            Some((PazaakSetOutcome::Opponent, PazaakSetReason::Bust))
        );
        assert_eq!(
            judge(&full, &side(&[2; 9], true), PazaakSide::Player, K2),
            Some((PazaakSetOutcome::Opponent, PazaakSetReason::Higher))
        );
    }

    #[test]
    fn a_tiebreaker_decides_equal_totals_when_one_side_alone_has_it() {
        let plain = side(&[10, 9], true);
        let mut with = side(&[10, 8], true);
        lay(&mut with.table, card(PazaakCardKind::Tiebreaker), PLUS);
        let won = |who| Some((who, PazaakSetReason::Tiebreaker));
        let tie = Some((PazaakSetOutcome::Tie, PazaakSetReason::Equal));
        let on = PazaakSide::Player;
        assert_eq!(judge(&with, &plain, on, K2), won(PazaakSetOutcome::Player));
        assert_eq!(
            judge(&plain, &with, on, K2),
            won(PazaakSetOutcome::Opponent)
        );
        assert_eq!(judge(&with, &with, on, K2), tie);
        assert_eq!(judge(&plain, &plain, on, K2), tie);
        // It decides nothing else: a higher total still wins.
        assert_eq!(
            judge(&with, &side(&[10, 10], true), on, K2),
            Some((PazaakSetOutcome::Opponent, PazaakSetReason::Higher))
        );
    }
}

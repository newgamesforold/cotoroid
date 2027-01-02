// SPDX-License-Identifier: GPL-3.0-or-later

//! The opponent's play (ADR-0043 decision 4 and amendment 2;
//! provisional).
//!
//! A pure function of the tables, the opponent's hand, its sets won and
//! whether it has played a card this turn; it draws no random number. The
//! draw at the start of the turn and the automatic stand at 20 or on the ninth
//! table card are the session's; an opponent that already stands never
//! reaches this function. In order:
//!
//! 1. **Early stand:** the player stands, and the opponent's total beats the
//!    player's without a bust: stand.
//! 2. **Evaluation:** two passes over the unused hand cards (a flip card tried
//!    as minus, then plus), one looking for the lowest total that is not a
//!    bust (`S_min`), one for the highest (`S_max`, and the card that gives
//!    it). On a tie a flip card already chosen gives way to the later card, so
//!    fixed cards are spent before flip cards. KotOR II's special cards are
//!    weighed by the total they leave, with every sign and size, and are kept on
//!    a tie like fixed ones (amendment 4).
//! 3. **Proactive play:** `S_max` at least 18 and not below the player's total
//!    and one of: 20 or more; 19 or more with `S_min` at least 12; `S_min` at
//!    least 14. Play the card.
//! 4. **Over 20:** with fewer than two sets won, the player at 18 or more and
//!    no card reaching the player's total, end the turn and give the set away;
//!    otherwise play the `S_max` card, if there is one.
//! 5. **Stand or end:** a card played this turn skips steps 1 to 4. A player
//!    who stands and a higher total than the opponent's: end the turn. Below
//!    18, end the turn unless every card at best leaves 16 or more; else stand.

use cotoroid_protocol::{PazaakCardKind, PazaakSide, PazaakTableCard};

use super::{BUST_LIMIT, CardChoice, HandSlot, Match, choices, total_with};

/// The stand threshold the player's simple policy uses (`policy.rs`).
pub const STAND_AT: i32 = 17;

/// The value of a total over 20 when two totals are compared.
const BUST_SCORE: i32 = -1_000_000;

/// What the opponent does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Play hand slot `index` as `choice`.
    Play {
        /// The slot.
        index: usize,
        /// The sign and size.
        choice: CardChoice,
    },
    /// End the turn.
    EndTurn,
    /// Stand.
    Stand,
}

/// The result of one evaluation pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    /// The best total reached (the baseline when no card beats it).
    pub value: i32,
    /// The slot that gives it, `None` for the baseline.
    pub slot: Option<usize>,
    /// How it is played.
    pub choice: CardChoice,
}

/// A total as the comparisons see it: a bust is far below everything.
const fn effective(total: i32) -> i32 {
    if total > BUST_LIMIT {
        BUST_SCORE
    } else {
        total
    }
}

/// One pass over the unused cards (module docs, step 2): the lowest
/// non-bust total (`maximize` false) or the highest (`maximize` true),
/// starting from the table's own total. A card is weighed by the total it
/// leaves, a special card too: nothing is added for a tiebreaker.
#[must_use]
pub fn evaluate(table: &[PazaakTableCard], hand: &[HandSlot], maximize: bool) -> Pick {
    let raw = table.iter().map(|c| i32::from(c.value)).sum();
    let mut pick = Pick {
        value: effective(raw),
        slot: None,
        choice: CardChoice::default(),
    };
    let mut reversible = false;
    for (i, h) in hand.iter().enumerate() {
        if h.used {
            continue;
        }
        for &choice in choices(h.card.kind) {
            let c = effective(total_with(table, h.card, choice));
            let better = if maximize {
                c > pick.value
            } else {
                c > BUST_SCORE && c < pick.value
            };
            if better || (c == pick.value && reversible) {
                pick = Pick {
                    value: c,
                    slot: Some(i),
                    choice,
                };
                reversible = h.card.kind == PazaakCardKind::Flip;
            }
        }
    }
    pick
}

/// The opponent's next action in match `m`.
#[must_use]
pub fn decide(m: &Match) -> Action {
    let me = &m.foe;
    let raw = me.total();
    let p_eff = effective(m.player.total());
    if !m.card_played {
        if m.player.standing && p_eff < raw && raw <= BUST_LIMIT {
            return Action::Stand;
        }
        let low = evaluate(&me.table, &me.hand, false);
        let high = evaluate(&me.table, &me.hand, true);
        let play = high.slot.map(|index| Action::Play {
            index,
            choice: high.choice,
        });
        if let Some(a) = play
            && high.value >= 18
            && high.value >= p_eff
            && (high.value >= 20 || (high.value >= 19 && low.value >= 12) || low.value >= 14)
        {
            return a;
        }
        if raw > BUST_LIMIT {
            if me.sets < 2 && p_eff >= 18 && high.value < p_eff {
                return Action::EndTurn;
            }
            if let Some(a) = play {
                return a;
            }
        }
    }
    let eff = effective(raw);
    if m.player.standing && eff < p_eff {
        return Action::EndTurn;
    }
    if eff < 18 && evaluate(&me.table, &me.hand, false).value < 16 {
        return Action::EndTurn;
    }
    Action::Stand
}

/// The side the AI plays.
pub const SIDE: PazaakSide = PazaakSide::Opponent;

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{PazaakCard, PazaakStage};

    use crate::pazaak::Side;

    /// [`super::evaluate`] over a table that totals `raw`.
    fn evaluate(raw: i8, hand: &[HandSlot], maximize: bool) -> Pick {
        super::evaluate(&table(&[raw]), hand, maximize)
    }

    fn special(kind: PazaakCardKind) -> HandSlot {
        card(kind, 1)
    }

    fn table(values: &[i8]) -> Vec<PazaakTableCard> {
        values
            .iter()
            .map(|v| PazaakTableCard {
                value: *v,
                from_hand: None,
            })
            .collect()
    }

    fn card(kind: PazaakCardKind, value: u8) -> HandSlot {
        HandSlot {
            card: PazaakCard { kind, value },
            used: false,
        }
    }

    fn plus(v: u8) -> HandSlot {
        card(PazaakCardKind::Plus, v)
    }

    fn minus(v: u8) -> HandSlot {
        card(PazaakCardKind::Minus, v)
    }

    fn flip(v: u8) -> HandSlot {
        card(PazaakCardKind::Flip, v)
    }

    fn m(foe: &[i8], hand: Vec<HandSlot>, you: &[i8], you_standing: bool) -> Match {
        Match {
            open: true,
            stage: PazaakStage::OpponentTurn,
            set: 1,
            deck_row: 1,
            opponent: None,
            tutorial: false,
            max_wager: 0,
            wager: 0,
            end_script: String::new(),
            player: Side {
                table: table(you),
                standing: you_standing,
                ..Side::default()
            },
            foe: Side {
                table: table(foe),
                hand,
                ..Side::default()
            },
            turn: PazaakSide::Opponent,
            card_played: false,
            delay: 0,
            last_set: None,
            deck: Vec::new(),
        }
    }

    fn play(index: usize, minus: bool) -> Action {
        Action::Play {
            index,
            choice: CardChoice { minus, two: false },
        }
    }

    #[test]
    fn step_1_stands_at_once_when_it_beats_a_standing_player() {
        // The player stands on 18; 19 and 20 beat it, even with a card that
        // could do more.
        assert_eq!(
            decide(&m(&[10, 9], vec![plus(1)], &[10, 8], true)),
            Action::Stand
        );
        assert_eq!(decide(&m(&[10, 10], vec![], &[10, 8], true)), Action::Stand);
        // A tie is not a win: it goes on (here to the stand step, 18 stands).
        let a = decide(&m(&[10, 8], vec![], &[10, 8], true));
        assert_eq!(a, Action::Stand);
        // A tie below 18 does not stand early; it ends the turn at 14 vs 14.
        assert_eq!(decide(&m(&[7, 7], vec![], &[7, 7], true)), Action::EndTurn);
        // A bust counts as far below any total (the set is over anyway).
        assert_eq!(
            decide(&m(&[7, 7], vec![], &[10, 10, 5], true)),
            Action::Stand
        );
    }

    #[test]
    fn step_2_the_minimum_pass_keeps_the_lowest_non_bust_total() {
        // 14 with a minus 3 (11) and a plus 5 (19): the lowest is 11.
        let hand = [minus(3), plus(5)];
        let p = evaluate(14, &hand, false);
        assert_eq!((p.value, p.slot), (11, Some(0)));
        // No card goes below the table's own total: baseline, no slot.
        let p = evaluate(14, &[plus(1)], false);
        assert_eq!((p.value, p.slot), (14, None));
        // Over 20 the minimum finds nothing (the baseline is a bust).
        let p = evaluate(25, &[minus(6)], false);
        assert_eq!((p.value, p.slot), (BUST_SCORE, None));
        // A used card is not a candidate.
        let mut used = minus(3);
        used.used = true;
        assert_eq!(evaluate(14, &[used], false).slot, None);
    }

    #[test]
    fn step_2_the_maximum_pass_tries_minus_then_plus_and_skips_busts() {
        let p = evaluate(14, &[flip(5), plus(7 - 1)], true);
        // flip: 9 or 19 -> 19 as plus; plus 6: 20.
        assert_eq!((p.value, p.slot, p.choice.minus), (20, Some(1), false));
        let p = evaluate(14, &[flip(5)], true);
        assert_eq!((p.value, p.slot, p.choice.minus), (19, Some(0), false));
        // Every candidate a bust: nothing beats the baseline.
        let p = evaluate(19, &[plus(5)], true);
        assert_eq!((p.value, p.slot), (19, None));
        // Over 20 a minus card that comes back under is picked as the best.
        let p = evaluate(24, &[minus(5), minus(2)], true);
        assert_eq!((p.value, p.slot), (19, Some(0)));
    }

    #[test]
    fn step_2_a_tie_replaces_a_flip_card_but_keeps_a_fixed_one() {
        // Maximum: the flip card is chosen first (17), a later plus 3 ties and
        // replaces it.
        let p = evaluate(14, &[flip(3), plus(3)], true);
        assert_eq!((p.value, p.slot, p.choice.minus), (17, Some(1), false));
        // A fixed card first stays against a later flip card.
        let p = evaluate(14, &[plus(3), flip(3)], true);
        assert_eq!((p.value, p.slot), (17, Some(0)));
        // Minimum: the same rule.
        let p = evaluate(14, &[flip(3), minus(3)], false);
        assert_eq!((p.value, p.slot), (11, Some(1)));
        let p = evaluate(14, &[minus(3), flip(3)], false);
        assert_eq!((p.value, p.slot), (11, Some(0)));
    }

    #[test]
    fn step_3_plays_a_card_that_makes_twenty() {
        // 14 with plus 6 and minus 6: S_max 20 is enough by itself.
        assert_eq!(
            decide(&m(&[7, 7], vec![plus(6), minus(6)], &[2], false)),
            play(0, false)
        );
        // Over 20, a minus card that makes exactly 20 is played too.
        assert_eq!(
            decide(&m(&[10, 10, 6], vec![minus(6)], &[2], false)),
            play(0, false)
        );
    }

    #[test]
    fn step_3_nineteen_needs_a_minimum_of_twelve() {
        // 13 with plus 6: S_max 19, S_min 13: play.
        assert_eq!(
            decide(&m(&[7, 6], vec![plus(6)], &[2], false)),
            play(0, false)
        );
        // With a minus 3 too, S_min is 10: not enough, the turn ends instead.
        assert_eq!(
            decide(&m(&[7, 6], vec![plus(6), minus(3)], &[2], false)),
            Action::EndTurn
        );
    }

    #[test]
    fn step_3_eighteen_needs_a_minimum_of_fourteen() {
        assert_eq!(
            decide(&m(&[7, 7], vec![plus(4)], &[2], false)),
            play(0, false)
        );
        // 12 with plus 6: 18 but S_min is 12.
        assert_eq!(
            decide(&m(&[6, 6], vec![plus(6)], &[2], false)),
            Action::EndTurn
        );
    }

    #[test]
    fn step_3_does_not_play_below_the_players_total() {
        // The player stands on 19; plus 4 reaches only 18.
        assert_eq!(
            decide(&m(&[7, 7], vec![plus(4)], &[10, 9], true)),
            Action::EndTurn
        );
        // The player stands on 18; 18 is not below it, play.
        assert_eq!(
            decide(&m(&[7, 7], vec![plus(4)], &[10, 8], true)),
            play(0, false)
        );
        // Below 18 nothing is played whatever the player has.
        assert_eq!(
            decide(&m(&[7, 7], vec![plus(3)], &[10, 8], true)),
            Action::EndTurn
        );
    }

    #[test]
    fn step_3_chooses_the_sign_of_a_flip_card() {
        // Over 20: 24 with a flip 5 gives 19 as minus (bust recovery).
        assert_eq!(
            decide(&m(&[10, 10, 4], vec![flip(5)], &[2], false)),
            play(0, true)
        );
        // 25 with a flip 5 as minus gives 20.
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![flip(5)], &[2], false)),
            play(0, true)
        );
        // 15 with a flip 5 as plus gives 20.
        assert_eq!(
            decide(&m(&[10, 5], vec![flip(5)], &[2], false)),
            play(0, false)
        );
    }

    #[test]
    fn step_4_concedes_a_bust_to_a_strong_player_to_save_the_cards() {
        // Over 20, the player on 20, a minus 6 only reaches 19, fewer than two
        // sets won: end the turn and keep the card.
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![minus(6)], &[10, 10], true)),
            Action::EndTurn
        );
        // The same with the player still drawing on 20.
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![minus(6)], &[10, 10], false)),
            Action::EndTurn
        );
    }

    #[test]
    fn step_4_plays_when_two_sets_are_won() {
        let mut x = m(&[10, 10, 5], vec![minus(6)], &[10, 10], true);
        x.foe.sets = 2;
        assert_eq!(decide(&x), play(0, false));
    }

    #[test]
    fn step_4_plays_when_the_player_is_weak_or_the_card_reaches() {
        // The player on 17: below the concession threshold, play the minus 6.
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![minus(6)], &[10, 7], true)),
            play(0, false)
        );
        // The player on 18 and the card reaches 19 (not below it): play.
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![minus(6)], &[10, 8], true)),
            play(0, false)
        );
    }

    #[test]
    fn step_4_ends_the_turn_over_20_with_no_card_that_helps() {
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![plus(1)], &[2], false)),
            Action::EndTurn
        );
        assert_eq!(
            decide(&m(&[10, 10, 5], vec![], &[2], false)),
            Action::EndTurn
        );
    }

    #[test]
    fn step_5_a_card_played_this_turn_skips_to_the_stand_decision() {
        let mut x = m(&[7, 7], vec![plus(4)], &[2], false);
        assert_eq!(decide(&x), play(0, false));
        // After a play the same table only ends the turn: 14, the best
        // minimum is 14.
        x.card_played = true;
        assert_eq!(decide(&x), Action::EndTurn);
        // A bust after a play ends the turn (the set is lost).
        let mut y = m(&[10, 10, 5], vec![minus(6)], &[10, 9], true);
        y.card_played = true;
        assert_eq!(decide(&y), Action::EndTurn);
        // A standing player is not "beaten early" after a play either.
        let mut z = m(&[10, 9], vec![], &[10, 8], true);
        z.card_played = true;
        assert_eq!(decide(&z), Action::Stand);
    }

    #[test]
    fn step_5_ends_the_turn_while_below_a_standing_player() {
        // The player stands on 17; 16 is below it. Without the rule a minimum
        // of 16 would stand.
        assert_eq!(decide(&m(&[8, 8], vec![], &[10, 7], true)), Action::EndTurn);
        // Level with the player: the stand test applies, 16 stands.
        assert_eq!(decide(&m(&[8, 8], vec![], &[10, 6], true)), Action::Stand);
    }

    #[test]
    fn step_5_stands_at_eighteen_or_on_a_minimum_of_sixteen() {
        assert_eq!(decide(&m(&[10, 8], vec![], &[2], false)), Action::Stand);
        assert_eq!(
            decide(&m(&[10, 8], vec![minus(5)], &[2], false)),
            Action::Stand
        );
        assert_eq!(decide(&m(&[9, 7], vec![], &[2], false)), Action::Stand);
        // A minus card that takes the total under 16 keeps it drawing.
        assert_eq!(
            decide(&m(&[9, 7], vec![minus(2)], &[2], false)),
            Action::EndTurn
        );
        assert_eq!(decide(&m(&[9, 6], vec![], &[2], false)), Action::EndTurn);
    }

    #[test]
    fn the_decision_is_pure() {
        let x = m(&[7, 7], vec![plus(4), flip(2)], &[10, 3], false);
        assert_eq!(decide(&x), decide(&x));
    }

    #[test]
    fn a_variable_card_is_weighed_in_all_four_ways() {
        let hand = [special(PazaakCardKind::Variable)];
        let two = |minus| CardChoice { minus, two: true };
        let high = evaluate(18, &hand, true);
        assert_eq!((high.value, high.choice), (20, two(false)));
        let low = evaluate(18, &hand, false);
        assert_eq!((low.value, low.choice), (16, two(true)));
        // Two over is a bust: one is the best it can do.
        let high = evaluate(19, &hand, true);
        assert_eq!((high.value, high.choice), (20, CardChoice::default()));
    }

    #[test]
    fn a_double_and_a_sign_turner_are_weighed_by_the_table_they_leave() {
        let double = [special(PazaakCardKind::Double)];
        let high = super::evaluate(&table(&[4, 8]), &double, true);
        assert_eq!((high.value, high.slot), (20, Some(0)));
        // Doubling a ten goes over 20 and is no candidate.
        let high = super::evaluate(&table(&[4, 10]), &double, true);
        assert_eq!((high.value, high.slot), (14, None));
        // 10 + 9 + 4 is over; turning the 4 leaves 15 and the card adds nothing.
        let turn = [special(PazaakCardKind::FlipTwoFour)];
        let high = super::evaluate(&table(&[10, 9, 4]), &turn, true);
        assert_eq!((high.value, high.slot), (15, Some(0)));
        let other = [special(PazaakCardKind::FlipThreeSix)];
        let high = super::evaluate(&table(&[10, 9, 4]), &other, true);
        assert_eq!((high.value, high.slot), (BUST_SCORE, None));
        // The lowest total is sought the same way.
        let low = super::evaluate(&table(&[10, 4]), &turn, false);
        assert_eq!((low.value, low.slot), (6, Some(0)));
    }

    #[test]
    fn a_tie_spends_a_special_card_before_a_flip_card_and_keeps_it_against_later_ones() {
        let breaker = special(PazaakCardKind::Tiebreaker);
        // Both reach 15; the flip card gives way, the tiebreaker does not.
        let p = evaluate(14, &[flip(1), breaker], true);
        assert_eq!((p.value, p.slot), (15, Some(1)));
        for later in [flip(1), plus(1)] {
            let p = evaluate(14, &[breaker, later], true);
            assert_eq!((p.value, p.slot), (15, Some(0)));
        }
        // No extra worth for what it does to a tie.
        let p = evaluate(14, &[plus(1), breaker], true);
        assert_eq!((p.value, p.slot), (15, Some(0)));
    }

    #[test]
    fn the_opponent_plays_a_special_card_when_it_makes_twenty() {
        let hand = vec![special(PazaakCardKind::Double)];
        assert_eq!(decide(&m(&[4, 8], hand, &[2], false)), play(0, false));
        // Over 20 a sign turner that brings it back is played.
        let hand = vec![special(PazaakCardKind::FlipTwoFour)];
        assert_eq!(decide(&m(&[10, 9, 2], hand, &[2], false)), play(0, false));
    }
}

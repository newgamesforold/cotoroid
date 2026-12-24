// SPDX-License-Identifier: GPL-3.0-or-later

//! A simple policy for the player's side (ADR-0043 decision 7): what the CLI's
//! `--pazaak play` and a test bot send. A pure function of the match view,
//! built from the same rules as the opponent's but reading only what a
//! frontend sees.
//!
//! * wager stage: stake the most the call and the credits allow;
//! * over 20: play the hand card that brings the total to the highest value at
//!   or under 20, else end the turn;
//! * the opponent stands at `O` (not over 20): stand when above it; otherwise
//!   play the card that lifts the total into `O + 1 ..= 20` (the lowest), else
//!   stand on 20, else end the turn;
//! * otherwise stand at 17 or more; below, play a card that reaches 19 or 20,
//!   else end the turn.

use cotoroid_protocol::{CoreCommand, PazaakStage, PazaakView};

use super::{BUST_LIMIT, CardChoice, ai::STAND_AT, choices, total_with};

/// The player's next command, or `None` when it is not the player's move.
#[must_use]
pub fn simple_policy(view: &PazaakView) -> Option<CoreCommand> {
    match view.stage {
        PazaakStage::Wager => Some(CoreCommand::PazaakWager {
            amount: view.max_bet,
        }),
        PazaakStage::PlayerTurn => Some(turn(view)),
        _ => None,
    }
}

fn turn(view: &PazaakView) -> CoreCommand {
    let t = view.player.total;
    let mut options: Vec<(u8, CardChoice, i32)> = Vec::new();
    if view.can_play_card {
        for (i, h) in view.hand.iter().enumerate() {
            if h.used {
                continue;
            }
            let Ok(i) = u8::try_from(i) else { continue };
            for &choice in choices(h.card.kind) {
                let total = total_with(&view.player.cards, h.card, choice);
                options.push((i, choice, total));
            }
        }
    }
    let play = |o: Option<(u8, CardChoice, i32)>| {
        o.map(|(hand_index, choice, _)| CoreCommand::PazaakPlayCard {
            hand_index,
            minus: choice.minus,
            two: choice.two,
        })
    };
    if t > BUST_LIMIT {
        let best = options
            .iter()
            .filter(|o| o.2 <= BUST_LIMIT)
            .max_by_key(|o| (o.2, std::cmp::Reverse((o.0, o.1))))
            .copied();
        return play(best).unwrap_or(CoreCommand::PazaakEndTurn);
    }
    let o = view.opponent_table.total;
    if view.opponent_table.standing && o <= BUST_LIMIT {
        if t > o {
            return CoreCommand::PazaakStand;
        }
        let lift = options
            .iter()
            .filter(|c| c.2 > o && c.2 <= BUST_LIMIT)
            .min_by_key(|c| (c.2, c.0, c.1))
            .copied();
        return play(lift).unwrap_or(if t == BUST_LIMIT {
            CoreCommand::PazaakStand
        } else {
            CoreCommand::PazaakEndTurn
        });
    }
    if t >= STAND_AT {
        return CoreCommand::PazaakStand;
    }
    let reach = options
        .iter()
        .filter(|c| c.2 >= BUST_LIMIT - 1 && c.2 <= BUST_LIMIT)
        .max_by_key(|c| (c.2, std::cmp::Reverse((c.0, c.1))))
        .copied();
    play(reach).unwrap_or(CoreCommand::PazaakEndTurn)
}

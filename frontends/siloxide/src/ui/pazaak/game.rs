// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables of a match of pazaak, one's hand, and what can be done.

use cotoroid_frontend::stepper::card_help;
use cotoroid_protocol::{
    PazaakCard, PazaakCardKind, PazaakSetOutcome, PazaakStage, PazaakTableView, PazaakView,
};
use siloxide::prelude::*;

use super::cards::{Face, deck, gauge, lamp, place, sign_text, wins};
use super::{Deed, TARGET, want};
use crate::ui::kit::Ink;
use crate::ui::kit::u;
use crate::ui::section_title;
use crate::ui::theme::{CYAN, ERROR, FP, TEXT, WARN, between};

const PLACES: usize = 9;
const SETS: u8 = 3;
/// The widths of the cards on the table, in the hand, and of the backs of the other side's.
const ON_TABLE: f32 = 3.7;
const IN_HAND: f32 = 4.6;
const BACK: f32 = 1.6;
/// How many lines of what happened are shown.
const LINES: usize = 4;

/// What is going on, in words.
fn state(view: &PazaakView) -> String {
    match view.stage {
        PazaakStage::PlayerTurn => "Your turn".to_owned(),
        PazaakStage::OpponentTurn => "The opponent is playing...".to_owned(),
        PazaakStage::SetOver => {
            let how = match view.last_set {
                Some(PazaakSetOutcome::Player) => "you won it",
                Some(PazaakSetOutcome::Opponent) => "the opponent won it",
                Some(PazaakSetOutcome::Tie) => "a tie, it is played again",
                _ => "no result",
            };
            format!("The set is over: {how}.")
        }
        _ => String::new(),
    }
}

pub fn game(view: &PazaakView, log: &[String]) -> Element<Column> {
    let tables = row()
        .gap(u(1.0))
        .expand()
        .child(table(
            "You",
            &view.player,
            None,
            view.stage == PazaakStage::PlayerTurn,
        ))
        .child(middle(view, log))
        .child(table(
            "Opponent",
            &view.opponent_table,
            Some(view.opponent_hand_left),
            view.stage == PazaakStage::OpponentTurn,
        ));
    column()
        .gap(u(0.8))
        .expand()
        .child(scroll_down().expand().child(tables))
        .child(panel().style("Card").expand_x().child(hand(view)))
}

/// Whose turn it is, the deck, and what happened last.
fn middle(view: &PazaakView, log: &[String]) -> Element<Column> {
    let line = |text: &str| {
        label(text)
            .wrap(Wrap::WordSmart)
            .text_align(Align::Center)
            .expand_x()
    };
    let last = &log[log.len().saturating_sub(LINES)..];
    let newest = last.len().saturating_sub(1);
    let lines = last.iter().enumerate().map(|(place, text)| {
        let line = line(text);
        if place == newest {
            line.style("Faint").ink(TEXT)
        } else {
            line.style("Faint")
        }
    });
    column()
        .gap(u(0.6))
        .min_size(u(9.0), 0.0)
        .align_y(Align::Center)
        .child(line(&state(view)).style("Name").ink(CYAN))
        .child(center().child(deck(ON_TABLE)))
        .child(line("Main deck").uppercase().style("Caption"))
        .children(lines)
}

fn table(
    whose: &str,
    table: &PazaakTableView,
    hand: Option<u8>,
    is_active: bool,
) -> Element<Panel> {
    let mut head = row()
        .gap(u(0.6))
        .expand_x()
        .child(lamp(is_active))
        .child(label(whose).style("Name").align_y(Align::Center))
        .child(wins(table.sets_won, SETS));
    if table.standing {
        head = head.child(section_title("Stands").ink(WARN).align_y(Align::Center));
    }
    head = head.child(spacer());
    if let Some(count) = hand {
        head = head
            .child(
                label("Hand")
                    .uppercase()
                    .style("Caption")
                    .align_y(Align::Center),
            )
            .children((0..count).map(|_| Face::back().show(BACK)));
    }
    let newest = table.cards.len().saturating_sub(1);
    let mut cards: Vec<Child> = Vec::new();
    for (place, card) in table.cards.iter().enumerate() {
        let mut face = Face::on_table(card);
        face.is_new = is_active && place == newest && card.from_hand.is_none();
        cards.push(face.show(ON_TABLE).into());
    }
    while cards.len() < PLACES {
        cards.push(place(ON_TABLE).into());
    }
    let board = grid(3)
        .gap(u(0.45), u(0.45))
        .align_y(Align::Center)
        .children(cards);
    let content = column().gap(u(0.6)).expand().child(head).child(
        row()
            .gap(u(1.0))
            .expand()
            .child(board)
            .child(gauge(table.total)),
    );
    panel()
        .style(if is_active { "TableOn" } else { "Table2" })
        .name(whose)
        .expand()
        .child(content)
}

/// Whether to stay is the better choice: at the target, or when it is won already.
fn stands_first(view: &PazaakView) -> bool {
    let (mine, theirs) = (&view.player, &view.opponent_table);
    view.can_stand
        && (mine.total == TARGET
            || (theirs.standing && mine.total > theirs.total && mine.total <= TARGET))
}

fn hand(view: &PazaakView) -> Element<Row> {
    let cards: Vec<_> = view
        .hand
        .iter()
        .zip(0_u8..)
        .map(|(held, place)| in_hand(held.card, place, view.can_play_card && !held.used))
        .collect();
    let mut own = column().gap(u(0.3)).child(section_title("Your hand"));
    own = if cards.is_empty() {
        own.child(label("No side-deck cards").style("Faint"))
    } else {
        own.child(row().gap(u(0.6)).children(cards))
    };
    let (stand, end) = if stands_first(view) {
        ("Primary", "Choice")
    } else {
        ("Choice", "Primary")
    };
    let deeds = column()
        .gap(u(0.5))
        .align_y(Align::End)
        .child(
            button("End turn")
                .style(end)
                .min_size(u(9.0), u(2.4))
                .disabled(!view.can_end_turn)
                .on_press(|tree, _| want(tree, Deed::EndTurn)),
        )
        .child(
            button("Stand")
                .style(stand)
                .min_size(u(9.0), u(2.4))
                .disabled(!view.can_stand)
                .on_press(|tree, _| want(tree, Deed::Stand)),
        );
    let quit = button("Forfeit...")
        .style("Choice")
        .min_size(u(6.0), u(2.4))
        .align_y(Align::End)
        .on_press(|tree, _| want(tree, Deed::Quit));
    row()
        .gap(u(1.0))
        .expand_x()
        .child(own)
        .child(spacer())
        .child(deeds)
        .child(quit)
}

/// The ways to play a card that can be played in more than one: minus or plus, and as two or as one.
fn ways(card: PazaakCard) -> Vec<Vec<(i8, bool, bool)>> {
    let value = i8::try_from(card.value).unwrap_or(i8::MAX);
    match card.kind {
        PazaakCardKind::Flip | PazaakCardKind::Tiebreaker => {
            vec![vec![(value, false, false), (-value, true, false)]]
        }
        PazaakCardKind::Variable => vec![
            vec![(1, false, false), (-1, true, false)],
            vec![(2, false, true), (-2, true, true)],
        ],
        _ => Vec::new(),
    }
}

fn in_hand(held: PazaakCard, place: u8, can: bool) -> Element<Column> {
    let all = column()
        .gap(u(0.2))
        .align_y(Align::Start)
        .name(&format!("card {place}"));
    let ways = ways(held);
    let mut face = Face::of(held);
    if ways.is_empty() {
        let minus = held.kind == PazaakCardKind::Minus;
        let card = face
            .button(IN_HAND)
            .disabled(!can)
            .tooltip(card_help(held))
            .on_press(move |tree, _| {
                want(
                    tree,
                    Deed::Card {
                        place,
                        minus,
                        two: false,
                    },
                );
            });
        return all.child(card);
    }
    face.is_faint = !can;
    let rows = ways.into_iter().map(|ways| {
        row().gap(u(0.15)).children(ways.into_iter().map(|way| {
            let (value, minus, two) = way;
            let color = if minus {
                between(ERROR, TEXT, 0.4)
            } else {
                between(FP, TEXT, 0.45)
            };
            button(&sign_text(&format!("{value:+}")))
                .style("SmallButton")
                .tint(color)
                .expand_x()
                .disabled(!can)
                .tooltip(card_help(held))
                .on_press(move |tree, _| want(tree, Deed::Card { place, minus, two }))
        }))
    });
    all.child(face.show(IN_HAND)).children(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flip_card_goes_both_ways() {
        let card = |kind, value| PazaakCard { kind, value };
        assert_eq!(
            ways(card(PazaakCardKind::Flip, 3)),
            [[(3, false, false), (-3, true, false)]]
        );
        assert_eq!(ways(card(PazaakCardKind::Variable, 1)).len(), 2);
        assert!(ways(card(PazaakCardKind::Plus, 3)).is_empty());
    }
}

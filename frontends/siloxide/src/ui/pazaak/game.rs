// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables of a match of pazaak, one's hand, and what can be done.

use cotoroid_frontend::stepper::card_help;
use cotoroid_protocol::{
    PazaakCard, PazaakCardKind, PazaakSetOutcome, PazaakStage, PazaakTableView, PazaakView,
};
use siloxide::prelude::*;

use super::cards::{ASPECT, Face, deck, gauge, lamp, place, sign_text, wins};
use super::{Deed, TARGET, middle, sides, want};
use crate::ui::bay::{self, Around, Put, Spot, around};
use crate::ui::kit::Ink;
use crate::ui::kit::u;
use crate::ui::section_title;
use crate::ui::theme::COLORS;

const PLACES: usize = 9;
const SETS: u8 = 3;
/// The widths of the cards on the table, in the hand, and of the backs of the other side's.
const ON_TABLE: f32 = 3.4;
const IN_HAND: f32 = 4.4;
const BACK: f32 = 1.6;
/// How many lines of what happened are shown.
const LINES: usize = 4;
/// How high the panel with the hand is, in units, with what is between it and the tables.
const HAND: [f32; 2] = [13.0, 9.2];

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

/// Both tables, mirrored beside the bay, what goes on between them, and below one's hand.
pub(super) fn game(view: &PazaakView, log: &[String], is_tight: bool) -> Element<Around> {
    let high = HAND[usize::from(is_tight)];
    let under = high + bay::GAP;
    let [left, right] = sides(under, false);
    let between = middle(under);
    let below = Spot::straight(move |frame| Rect {
        min: Vec2::new(frame.left + frame.margin(), frame.foot() - u(high)),
        max: Vec2::new(frame.right - frame.margin(), frame.foot()),
    })
    .broad([false, false, true, true]);
    let pad = u(if is_tight { 0.5 } else { 0.9 });
    let mine = table(
        "You",
        &view.player,
        None,
        view.stage == PazaakStage::PlayerTurn,
        is_tight,
    );
    let theirs = table(
        "Opponent",
        &view.opponent_table,
        Some(view.opponent_hand_left),
        view.stage == PazaakStage::OpponentTurn,
        is_tight,
    );
    around()
        .put(&left, left.panel("Sheet", pad, mine).name("You"))
        .put(&between, centre(view, log, is_tight))
        .put(&right, right.panel("Sheet", pad, theirs).name("Opponent"))
        .put(&below, below.panel("Sheet", pad, hand(view, is_tight)))
}

/// Whose turn it is, the deck, and what happened last.
fn centre(view: &PazaakView, log: &[String], is_tight: bool) -> Element<Column> {
    let line = |text: &str| {
        label(text)
            .wrap(Wrap::WordSmart)
            .text_align(Align::Center)
            .expand_x()
    };
    let lines = if is_tight { 2 } else { LINES };
    let last = &log[log.len().saturating_sub(lines)..];
    let newest = last.len().saturating_sub(1);
    let lines = last.iter().enumerate().map(|(place, text)| {
        let line = line(text);
        if place == newest {
            line.style("Faint").ink(COLORS.text)
        } else {
            line.style("Faint")
        }
    });
    let width = if is_tight { 2.3 } else { ON_TABLE };
    column()
        .gap(u(0.6))
        .child(spacer())
        .child(line(&state(view)).style(if is_tight { "Name" } else { "Heading" }))
        .child(center().child(deck(width)))
        .child(line("Main deck").style("Caption"))
        .children(lines)
        .child(spacer())
}

/// One side: who, how near to 20, and the cards that lie there. The other side is its mirror image.
fn table(
    whose: &str,
    table: &PazaakTableView,
    hand: Option<u8>,
    is_active: bool,
    is_tight: bool,
) -> Element<Column> {
    let mirrored = hand.is_some();
    let mut parts: Vec<Child> = vec![
        lamp(is_active).into(),
        label(whose)
            .style("Name")
            .ink(if is_active {
                COLORS.highlight
            } else {
                COLORS.text
            })
            .align_y(Align::Center)
            .into(),
        wins(table.sets_won, SETS).into(),
    ];
    if table.standing {
        parts.push(
            label("Stands")
                .style("Warning")
                .align_y(Align::Center)
                .into(),
        );
    }
    if mirrored {
        parts.reverse();
    }
    let side = if mirrored { Align::End } else { Align::Start };
    let head = row().gap(u(0.6)).align_x(side).children(parts);
    // The backs of the other side's cards. Their line is there on both sides, so that the tables are level.
    let mut backs = row()
        .gap(u(0.3))
        .align_x(side)
        .min_size(0.0, u(BACK * ASPECT));
    if let Some(count) = hand {
        let cards = label(&format!("Cards in hand: {count}")).style("Caption");
        if is_tight {
            backs = backs.child(cards);
        } else {
            backs = backs.children((0..count).map(|_| Face::back().show(BACK)));
        }
    }
    let width = if is_tight { 2.3 } else { ON_TABLE };
    let newest = table.cards.len().saturating_sub(1);
    let mut cards: Vec<Child> = Vec::new();
    for (place, card) in table.cards.iter().enumerate() {
        let mut face = Face::on_table(card);
        face.is_new = is_active && place == newest && card.from_hand.is_none();
        cards.push(face.show(width).into());
    }
    while cards.len() < PLACES {
        cards.push(place(width).into());
    }
    let board = center().child(grid(3).gap(u(0.4), u(0.4)).children(cards));
    let gap = u(if is_tight { 0.2 } else { 0.4 });
    let mut all = column().gap(gap).expand().child(head);
    if !is_tight {
        all = all.child(backs);
    }
    all.child(gauge(table.total, is_tight))
        .child(scroll_down().expand().child(board.expand_x()))
}

/// Whether to stay is the better choice: at the target, or when it is won already.
fn stands_first(view: &PazaakView) -> bool {
    let (mine, theirs) = (&view.player, &view.opponent_table);
    view.can_stand
        && (mine.total == TARGET
            || (theirs.standing && mine.total > theirs.total && mine.total <= TARGET))
}

fn hand(view: &PazaakView, is_tight: bool) -> Element<Row> {
    let width = if is_tight { 2.7 } else { IN_HAND };
    let cards: Vec<_> = view
        .hand
        .iter()
        .zip(0_u8..)
        .map(|(held, place)| in_hand(held.card, place, view.can_play_card && !held.used, width))
        .collect();
    let mut own = column().gap(u(0.3)).child(section_title("Your hand"));
    own = if cards.is_empty() {
        own.child(label("No side-deck cards").style("Faint"))
    } else {
        own.child(row().gap(u(0.8)).children(cards))
    };
    let (stand, end) = if stands_first(view) {
        ("Primary", "Choice")
    } else {
        ("Choice", "Primary")
    };
    let deeds = column()
        .gap(u(0.5))
        .align_y(Align::Center)
        .child(
            button("End turn")
                .style(end)
                .min_size(u(11.0), u(2.6))
                .disabled(!view.can_end_turn)
                .on_press(|tree, _| want(tree, Deed::EndTurn)),
        )
        .child(
            button("Stand")
                .style(stand)
                .min_size(u(11.0), u(2.6))
                .disabled(!view.can_stand)
                .on_press(|tree, _| want(tree, Deed::Stand)),
        );
    let quit = button("Forfeit...")
        .style("Choice")
        .align_y(Align::End)
        .on_press(|tree, _| want(tree, Deed::Quit));
    row()
        .gap(u(1.0))
        .expand()
        .child(own)
        .child(spacer())
        .child(quit)
        .child(deeds)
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

fn in_hand(held: PazaakCard, place: u8, can: bool, width: f32) -> Element<Column> {
    let all = column()
        .gap(u(0.2))
        .align_y(Align::Start)
        .name(&format!("card {place}"));
    let ways = ways(held);
    let mut face = Face::of(held);
    if ways.is_empty() {
        let minus = held.kind == PazaakCardKind::Minus;
        let card = face
            .button(width)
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
                COLORS.worse.mix(COLORS.text, 0.4)
            } else {
                COLORS.force.mix(COLORS.text, 0.45)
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
    all.child(face.show(width)).children(rows)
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

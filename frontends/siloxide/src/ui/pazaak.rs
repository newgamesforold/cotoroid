// SPDX-License-Identifier: GPL-3.0-or-later
//! A match of pazaak. The core deals, counts, plays the other side and says what can be done; the side deck and the
//! stake are chosen here first.

use std::collections::BTreeSet;

use cotoroid_frontend::stepper::{SIDE_DECK_SIZE, card_help, card_text, table_card_text};
use cotoroid_protocol::{
    CommandId, PazaakCard, PazaakCardKind, PazaakMatchEnd, PazaakSetOutcome, PazaakStage,
    PazaakTableView, PazaakView,
};
use siloxide::prelude::*;

use super::{Screens, ask, hud, section_title, with_play, workspace};
use crate::play::Play;

/// The total nobody may go beyond.
const TARGET: i32 = 20;

/// What is chosen so far.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Choices {
    /// Which match it is for.
    serial: u64,
    /// Places in the list of cards that the party holds.
    deck: BTreeSet<usize>,
    stake: u32,
    /// The player wants to give up, and is asked once more.
    is_leaving: bool,
    /// The end of this match was not told yet.
    is_open: bool,
}

fn choices(tree: &mut Tree) -> Option<&mut Choices> {
    tree.resource_mut::<Screens>()
        .map(|screens| &mut screens.pazaak)
}

/// Which of the cards one holds are those of the deck. A card that is held twice counts twice.
fn places(held: &[PazaakCard], deck: &[PazaakCard]) -> BTreeSet<usize> {
    let mut places = BTreeSet::new();
    for card in deck {
        let place = (0..held.len()).find(|place| held[*place] == *card && !places.contains(place));
        places.extend(place);
    }
    places
}

/// Notice that a match began or ended.
pub fn watch(tree: &mut Tree) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let stepper = &play.stepper;
    let (is_open, serial) = (stepper.pazaak_open(), stepper.pazaak_serial());
    let end = stepper.pazaak_last_end();
    let begun = is_open.then(|| {
        let deck = places(&stepper.pazaak_cards_held(), &stepper.pazaak_side_deck());
        let most = stepper.pazaak_view().map_or(0, |view| view.max_bet);
        (deck, most)
    });
    let Some(choices) = choices(tree) else {
        return;
    };
    if let Some((deck, most)) = begun {
        if !choices.is_open || choices.serial != serial {
            *choices = Choices {
                serial,
                deck,
                stake: most.min(1),
                is_leaving: false,
                is_open: true,
            };
        }
        return;
    }
    let was_open = std::mem::take(&mut choices.is_open);
    if let Some(end) = end.filter(|_| was_open) {
        let words = match end.end {
            PazaakMatchEnd::Won => "You won the match.",
            PazaakMatchEnd::Lost => "You lost the match.",
            PazaakMatchEnd::Quit => "You forfeited the match.",
            _ => "The match is over.",
        };
        let words = if end.wager > 0 {
            format!("{words} Stake {}, credits now {}.", end.wager, end.credits)
        } else {
            words.to_owned()
        };
        hud::tell(tree, &words);
    }
}

pub fn screen() -> Element<Panel> {
    let watch = |tree: &Tree| {
        let view = tree
            .resource::<Play>()
            .and_then(|play| play.stepper.pazaak_view());
        let choices = tree
            .resource::<Screens>()
            .map(|screens| screens.pazaak.clone());
        (view, choices)
    };
    let content = follow(watch, |tree, (view, choices)| {
        let (Some(view), Some(choices)) = (view, choices) else {
            return Child::from(plain());
        };
        if choices.is_leaving {
            leaving(view).into()
        } else if view.stage == PazaakStage::Wager {
            let held = tree
                .resource::<Play>()
                .map(|play| play.stepper.pazaak_cards_held())
                .unwrap_or_default();
            beginning(view, choices, &held).into()
        } else {
            game(view).into()
        }
    });
    let leave = button("Forfeit")
        .style("Choice")
        .on_press(|tree, _| set_leaving(tree, true));
    let head = row().expand_x().child(spacer()).child(leave);
    workspace("Pazaak", head, content.expand()).name("pazaak")
}

fn set_leaving(tree: &mut Tree, is_leaving: bool) {
    if let Some(choices) = choices(tree) {
        choices.is_leaving = is_leaving;
    }
}

fn leaving(view: &PazaakView) -> Element<Column> {
    let words = if view.wager > 0 {
        format!(
            "Forfeiting counts as a loss: you lose the match and the stake of {} credits.",
            view.wager
        )
    } else {
        "Forfeiting counts as a loss: you lose the match.".to_owned()
    };
    let deeds = row()
        .gap(8.0)
        .child(
            button("Give up")
                .style("Choice")
                .on_press(|tree, _| send(tree, |play| play.stepper.pazaak_quit())),
        )
        .child(
            button("Play on")
                .style("Primary")
                .on_press(|tree, _| set_leaving(tree, false)),
        );
    column().gap(12.0).child(label(&words)).child(deeds)
}

/// The side deck and the stake.
fn beginning(view: &PazaakView, choices: &Choices, held: &[PazaakCard]) -> Element<Column> {
    let needed = SIDE_DECK_SIZE.min(held.len());
    let is_full = choices.deck.len() >= SIDE_DECK_SIZE;
    let cards = held.iter().enumerate().map(|(place, held)| {
        let is_chosen = choices.deck.contains(&place);
        card(&card_text(*held))
            .toggle()
            .on_if(is_chosen)
            .disabled(is_full && !is_chosen)
            .tooltip(card_help(*held))
            .on_press(move |tree, _| {
                if let Some(choices) = self::choices(tree)
                    && !choices.deck.remove(&place)
                {
                    choices.deck.insert(place);
                }
            })
    });
    let cards: Vec<_> = cards.collect();
    let explain = if held.is_empty() {
        "You hold no pazaak cards: you play without a side deck."
    } else {
        "Four of these are dealt to you at random. Each is played once in the whole match."
    };
    let (stake, most) = (choices.stake, view.max_bet);
    let step = |name: &str, to: u32| {
        button(name)
            .style("Slot")
            .disabled(to == stake)
            .on_press(move |tree, _| {
                if let Some(choices) = self::choices(tree) {
                    choices.stake = to;
                }
            })
    };
    // The core wants at least one credit, unless nothing can be staked at all.
    let least = most.min(1);
    let stakes = row()
        .gap(6.0)
        .child(step("−10", stake.saturating_sub(10).max(least)))
        .child(step("−1", stake.saturating_sub(1).max(least)))
        .child(
            label(&format!("{stake} of at most {most}"))
                .style("Gold")
                .name("stake")
                .align_y(Align::Center),
        )
        .child(step("+1", (stake + 1).min(most)))
        .child(step("+10", stake.saturating_add(10).min(most)))
        .child(step("Most", most))
        .child(
            label(&format!("You have {}.", view.credits))
                .style("Faint")
                .align_y(Align::Center),
        );
    let title = format!("Side deck: {} of {needed}", choices.deck.len());
    column()
        .gap(12.0)
        .expand()
        .child(section_title(&title))
        .child(label(explain).style("Faint"))
        .child(
            scroll_down()
                .expand()
                .child(flow().gap(8.0, 8.0).expand_x().children(cards)),
        )
        .child(section_title("Stake"))
        .child(stakes)
        .child(
            row().child(spacer()).child(
                button("Start the match")
                    .style("Primary")
                    .disabled(choices.deck.len() != needed)
                    .on_press(|tree, _| start(tree)),
            ),
        )
}

fn start(tree: &mut Tree) {
    let Some(choices) = choices(tree).map(|choices| choices.clone()) else {
        return;
    };
    send(tree, |play| {
        let held = play.stepper.pazaak_cards_held();
        let deck: Vec<_> = choices
            .deck
            .iter()
            .filter_map(|place| held.get(*place).copied())
            .collect();
        if !deck.is_empty() {
            _ = play.stepper.set_pazaak_side_deck(Some(deck));
        }
        play.stepper.pazaak_wager(choices.stake)
    });
}

fn send(tree: &mut Tree, deed: impl FnOnce(&mut Play) -> CommandId) {
    let id = with_play(tree, |play| Some(deed(play)));
    ask(tree, id, |stepper, id| {
        stepper.pazaak_outcome(id).sentence()
    });
}

fn game(view: &PazaakView) -> Element<Column> {
    let state = match view.stage {
        PazaakStage::PlayerTurn => "Your turn",
        PazaakStage::OpponentTurn => "The other side plays",
        PazaakStage::SetOver => match view.last_set {
            Some(PazaakSetOutcome::Player) => "You won the set",
            Some(PazaakSetOutcome::Opponent) => "The other side won the set",
            Some(PazaakSetOutcome::Tie) => "A tie: the set is played again",
            _ => "The set is over",
        },
        _ => "",
    };
    let head = row()
        .child(label(state).style("Name").expand_x())
        .child(label(&format!("Set {} · stake {}", view.set, view.wager)).style("Gold"));
    let tables = row()
        .gap(24.0)
        .expand()
        .child(table("You", &view.player))
        .child(table("The other side", &view.opponent_table));
    let hand: Vec<_> = view
        .hand
        .iter()
        .zip(0_u8..)
        .filter(|(held, _)| !held.used)
        .map(|(held, place)| in_hand(held.card, place, view.can_play_card))
        .collect();
    // Staying is the better choice at the target, or when it is won already.
    let (mine, theirs) = (&view.player, &view.opponent_table);
    let stands = mine.total == TARGET
        || (theirs.standing && mine.total > theirs.total && mine.total <= TARGET);
    let (stand, end) = if stands {
        ("Primary", "Choice")
    } else {
        ("Choice", "Primary")
    };
    let deeds = row()
        .gap(8.0)
        .child(
            label(&format!("They hold {} cards.", view.opponent_hand_left))
                .style("Faint")
                .align_y(Align::Center)
                .expand_x(),
        )
        .child(
            button("Stand")
                .style(stand)
                .disabled(!view.can_stand)
                .on_press(|tree, _| send(tree, |play| play.stepper.pazaak_stand())),
        )
        .child(
            button("End turn")
                .style(end)
                .disabled(!view.can_end_turn)
                .on_press(|tree, _| send(tree, |play| play.stepper.pazaak_end_turn())),
        );
    column()
        .gap(12.0)
        .expand()
        .child(head)
        .child(tables)
        .child(section_title("Your hand"))
        .child(row().gap(12.0).min_height(110.0).children(hand))
        .child(deeds)
}

fn table(whose: &str, table: &PazaakTableView) -> Element<Column> {
    let cards = table.cards.iter().map(|one| {
        label(&table_card_text(one))
            .style(if one.from_hand.is_some() {
                "Gold"
            } else {
                "Name"
            })
            .align_x(Align::Center)
            .align_y(Align::Center)
    });
    let cards: Vec<_> = cards
        .map(|text| {
            panel()
                .style("Card")
                .min_size(56.0, 72.0)
                .child(center().child(text))
        })
        .collect();
    let mut head = row()
        .gap(12.0)
        .child(section_title(whose).expand_x().align_y(Align::Center))
        .child(label(&format!("Sets won: {}", table.sets_won)).align_y(Align::Center));
    if table.standing {
        head = head.child(label("Stands").style("Good").align_y(Align::Center));
    }
    let total = label(&table.total.to_string())
        .name("total")
        .style(if table.total > TARGET {
            "Error"
        } else {
            "Heading"
        });
    column()
        .gap(8.0)
        .name(whose)
        .expand()
        .child(head)
        .child(total)
        .child(flow().gap(8.0, 8.0).expand_x().children(cards))
}

/// A card that can be played, with a button for each way to play it.
fn in_hand(held: PazaakCard, place: u8, can: bool) -> Element<Column> {
    let play = |name: &str, minus: bool, two: bool| {
        button(name)
            .style("Slot")
            .expand_x()
            .disabled(!can)
            .on_press(move |tree, _| {
                send(tree, |play| {
                    play.stepper.pazaak_play_card_as(place, minus, two)
                });
            })
    };
    let value = held.value;
    let ways = match held.kind {
        PazaakCardKind::Flip | PazaakCardKind::Tiebreaker => vec![
            play(&format!("+{value}"), false, false),
            play(&format!("−{value}"), true, false),
        ],
        PazaakCardKind::Variable => vec![
            play("+1", false, false),
            play("−1", true, false),
            play("+2", false, true),
            play("−2", true, true),
        ],
        _ => vec![play("Play", held.kind == PazaakCardKind::Minus, false)],
    };
    column()
        .gap(4.0)
        .name(&format!("card {place}"))
        .child(
            card(&card_text(held))
                .disabled(true)
                .tooltip(card_help(held)),
        )
        .child(row().gap(4.0).children(ways))
}

fn card(text: &str) -> Element<ButtonBox> {
    let face = center().child(label(text).style("Name"));
    button_box(face.min_size(64.0, 64.0))
        .style("Choice")
        .label(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_held_twice_is_chosen_twice() {
        let card = |value| PazaakCard {
            kind: PazaakCardKind::Plus,
            value,
        };
        let held = [card(1), card(2), card(1), card(1)];
        let chosen = places(&held, &[card(1), card(1), card(2), card(5)]);
        assert_eq!(chosen, BTreeSet::from([0, 1, 2]));
    }
}

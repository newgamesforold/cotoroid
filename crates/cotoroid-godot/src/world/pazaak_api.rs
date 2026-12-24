// SPDX-License-Identifier: GPL-3.0-or-later

//! The Pazaak screen's part of the `CotoroidWorld` node (protocol v30,
//! ADR-0043): the panel reads the match the core reports and sends the five
//! `Pazaak*` commands. Glue only: the stepper holds the logic
//! (`stepper/pazaak.rs`) and the core validates every command and plays the
//! opponent. The clock is never held for a match.

use cotoroid_protocol::{
    PazaakCard, PazaakMatchEnd, PazaakSetOutcome, PazaakStage, PazaakTableView,
};
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};
use crate::stepper::{
    PazaakOutcome, Stepper, card_help, card_kind_name, card_text, table_card_text,
};

/// No total is below this.
const NO_CARD_WARNING: i32 = -1000;

fn gs(s: &str) -> Variant {
    GString::from(s).to_variant()
}

fn card_dict(card: PazaakCard) -> VarDictionary {
    let mut d = VarDictionary::new();
    d.set("kind", &gs(card_kind_name(card)));
    d.set("value", i64::from(card.value));
    d.set("text", &gs(&card_text(card)));
    d.set("help", &gs(card_help(card)));
    d
}

fn table_dict(t: &PazaakTableView) -> VarDictionary {
    let mut cards: Array<VarDictionary> = Array::new();
    for c in &t.cards {
        let mut d = VarDictionary::new();
        d.set("value", i64::from(c.value));
        d.set("from_hand", c.from_hand.is_some());
        d.set(
            "text",
            // A hand card is marked with a star and shows its sign.
            &gs(&table_card_text(c)),
        );
        cards.push(&d);
    }
    let mut d = VarDictionary::new();
    d.set("cards", &cards.to_variant());
    d.set("total", i64::from(t.total));
    d.set("standing", t.standing);
    d.set("sets_won", i64::from(t.sets_won));
    d
}

fn stage_name(stage: PazaakStage) -> &'static str {
    match stage {
        PazaakStage::Wager => "wager",
        PazaakStage::PlayerTurn => "player_turn",
        PazaakStage::OpponentTurn => "opponent_turn",
        PazaakStage::SetOver => "set_over",
        _ => "other",
    }
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// True while the core's play context is a Pazaak match.
    #[func]
    fn pazaak_open(&self) -> bool {
        self.stepper.as_ref().is_some_and(Stepper::pazaak_open)
    }

    /// Counts matches opened (0 before the first): a panel starts afresh when
    /// it changes.
    #[func]
    fn pazaak_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.pazaak_serial()))
    }

    /// The open match as a dictionary, empty without one: `stage` (`wager`,
    /// `player_turn`, `opponent_turn`, `set_over`), `set`, `opponent_deck`,
    /// `tutorial`, `max_wager`, `max_bet`, `wager`, `credits`, `player` and
    /// `opponent` (tables: `cards` of `{value, from_hand, text}`, `total`,
    /// `standing`, `sets_won`), `hand` (`{kind, value, text, help, used}`),
    /// `opponent_hand_left`, `card_played_this_turn`, `last_set` (`player`,
    /// `opponent`, `tie` or empty), `can_play_card`, `can_end_turn`,
    /// `can_stand`, `card_warning_below` (in a tutorial match, ask before a card
    /// is played on a total below this; -1000 when nothing is to be asked).
    #[func]
    fn pazaak_view(&self) -> VarDictionary {
        let mut out = VarDictionary::new();
        let Some(v) = self.stepper.as_ref().and_then(Stepper::pazaak_view) else {
            return out;
        };
        let mut hand: Array<VarDictionary> = Array::new();
        for h in &v.hand {
            let mut d = card_dict(h.card);
            d.set("used", h.used);
            hand.push(&d);
        }
        out.set("stage", &gs(stage_name(v.stage)));
        out.set("set", i64::from(v.set));
        out.set("opponent_deck", i64::from(v.opponent_deck));
        out.set("tutorial", v.tutorial);
        out.set("max_wager", i64::from(v.max_wager));
        out.set("max_bet", i64::from(v.max_bet));
        out.set("wager", i64::from(v.wager));
        out.set("credits", i64::from(v.credits));
        out.set("player", &table_dict(&v.player).to_variant());
        out.set("opponent", &table_dict(&v.opponent_table).to_variant());
        out.set("hand", &hand.to_variant());
        out.set("opponent_hand_left", i64::from(v.opponent_hand_left));
        out.set("card_played_this_turn", v.card_played_this_turn);
        out.set(
            "last_set",
            &gs(match v.last_set {
                Some(PazaakSetOutcome::Player) => "player",
                Some(PazaakSetOutcome::Opponent) => "opponent",
                Some(_) => "tie",
                None => "",
            }),
        );
        out.set("can_play_card", v.can_play_card);
        out.set("can_end_turn", v.can_end_turn);
        out.set("can_stand", v.can_stand);
        out.set(
            "card_warning_below",
            i64::from(v.card_warning_below.unwrap_or(NO_CARD_WARNING)),
        );
        out
    }

    /// The narration of the match so far, oldest first.
    #[func]
    fn pazaak_log(&self) -> PackedStringArray {
        self.stepper
            .as_ref()
            .map(|s| {
                s.pazaak_log()
                    .iter()
                    .map(|l| GString::from(l.as_str()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// How the last match ended: `end` (`won`, `lost`, `quit`), `wager` and
    /// `credits`; empty before any match and while one is open.
    #[func]
    fn pazaak_last_end(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(e) = self.stepper.as_ref().and_then(Stepper::pazaak_last_end) {
            d.set(
                "end",
                &gs(match e.end {
                    PazaakMatchEnd::Won => "won",
                    PazaakMatchEnd::Lost => "lost",
                    _ => "quit",
                }),
            );
            d.set("wager", i64::from(e.wager));
            d.set("credits", i64::from(e.credits));
        }
        d
    }

    /// Queues `PazaakWager`. Returns the command's id (read the answer with
    /// `pazaak_result`), or -1 when no module is loaded. The core validates it.
    #[func]
    fn pazaak_wager(&mut self, amount: i64) -> i64 {
        let (Some(stepper), Ok(amount)) = (self.stepper.as_mut(), u32::try_from(amount)) else {
            return -1;
        };
        saturating_i64(stepper.pazaak_wager(amount).0)
    }

    /// Queues `PazaakPlayCard` for hand slot `hand_index` (`minus` for a flip
    /// card). Returns the command's id, or -1.
    #[func]
    fn pazaak_play_card(&mut self, hand_index: i64, minus: bool) -> i64 {
        let (Some(stepper), Ok(slot)) = (self.stepper.as_mut(), u8::try_from(hand_index)) else {
            return -1;
        };
        saturating_i64(stepper.pazaak_play_card(slot, minus).0)
    }

    /// Queues `PazaakPlayCard` as `pazaak_play_card` does, a variable card
    /// counting 2 when `two`. Returns the command's id, or -1.
    #[func]
    fn pazaak_play_card_as(&mut self, hand_index: i64, minus: bool, two: bool) -> i64 {
        let (Some(stepper), Ok(slot)) = (self.stepper.as_mut(), u8::try_from(hand_index)) else {
            return -1;
        };
        saturating_i64(stepper.pazaak_play_card_as(slot, minus, two).0)
    }

    /// Queues `PazaakEndTurn`. Returns the command's id, or -1.
    #[func]
    fn pazaak_end_turn(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.pazaak_end_turn().0))
    }

    /// Queues `PazaakStand`. Returns the command's id, or -1.
    #[func]
    fn pazaak_stand(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.pazaak_stand().0))
    }

    /// Queues `PazaakQuit`. Returns the command's id, or -1.
    #[func]
    fn pazaak_quit(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.pazaak_quit().0))
    }

    /// The answer to Pazaak command `id`: `state` (`pending`, `accepted`,
    /// `refused` or `superseded`), `reason` (the core's name of the refusal,
    /// for example `cannot_play_pazaak:card_used`; empty unless refused) and
    /// `text` (a sentence, empty unless refused).
    #[func]
    fn pazaak_result(&self, id: i64) -> VarDictionary {
        let outcome = match (self.stepper.as_ref(), u64::try_from(id)) {
            (Some(stepper), Ok(raw)) => stepper.pazaak_outcome(cotoroid_protocol::CommandId(raw)),
            _ => PazaakOutcome::Pending,
        };
        let mut d = VarDictionary::new();
        d.set("state", &gs(outcome.state()));
        d.set("reason", &gs(&outcome.reason()));
        d.set("text", &gs(&outcome.sentence()));
        d
    }

    /// The Pazaak cards in the party's packs, the core's order, a stack once
    /// per unit, as `{kind, value, text}` (the side-deck chooser lists them).
    #[func]
    fn pazaak_cards_held(&self) -> Array<VarDictionary> {
        let mut out: Array<VarDictionary> = Array::new();
        if let Some(s) = self.stepper.as_ref() {
            for c in s.pazaak_cards_held() {
                out.push(&card_dict(c));
            }
        }
        out
    }

    /// The side deck the next match plays, as `{kind, value, text}` (the
    /// chosen one, else the core's default of the first ten held).
    #[func]
    fn pazaak_side_deck(&self) -> Array<VarDictionary> {
        let mut out: Array<VarDictionary> = Array::new();
        if let Some(s) = self.stepper.as_ref() {
            for c in s.pazaak_side_deck() {
                out.push(&card_dict(c));
            }
        }
        out
    }

    /// Whether a side deck was chosen (otherwise the default plays).
    #[func]
    fn pazaak_side_deck_chosen(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(Stepper::pazaak_side_deck_chosen)
    }

    /// Chooses the side deck from the cards held: `indices` are positions in
    /// `pazaak_cards_held()` (out-of-range and repeated ones are skipped; at
    /// most ten kept). Queues `PazaakSideDeck`; it takes effect when the next
    /// hand is dealt, so call it before the stake (the wager's command follows
    /// in the same batch). Returns the command's id (read the answer with
    /// `pazaak_result`; the core refuses a card the party does not hold), or
    /// -1 without a module.
    #[func]
    fn pazaak_choose_side_deck(&mut self, indices: PackedInt32Array) -> i64 {
        let Some(stepper) = self.stepper.as_mut() else {
            return -1;
        };
        let held = stepper.pazaak_cards_held();
        let mut seen = std::collections::BTreeSet::new();
        let mut deck = Vec::new();
        for i in indices.as_slice() {
            let Ok(i) = usize::try_from(*i) else { continue };
            if let Some(card) = held.get(i)
                && seen.insert(i)
                && deck.len() < crate::stepper::SIDE_DECK_SIZE
            {
                deck.push(*card);
            }
        }
        saturating_i64(stepper.set_pazaak_side_deck(Some(deck)).0)
    }

    /// Queues `PazaakSideDeck` with `None`: back to the default side deck (the
    /// first ten cards held). Returns the command's id, or -1.
    #[func]
    fn pazaak_clear_side_deck(&mut self) -> i64 {
        self.stepper
            .as_mut()
            .map_or(-1, |s| saturating_i64(s.set_pazaak_side_deck(None).0))
    }
}

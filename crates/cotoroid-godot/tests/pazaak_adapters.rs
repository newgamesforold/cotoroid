// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The adapters behind the Pazaak panel (protocol v30, ADR-0043), without a
//! Godot process, on the synthetic module whose load script puts fourteen cards
//! in the pack and asks for a match (`pazaak_fixture`): the opening counted,
//! the view the panel draws, the clock never held, the core's refusals by name
//! and applying nothing, the side-deck chooser's cards held and the chosen deck
//! the hand is dealt from, a whole match by the core's simple policy sent
//! through the adapter's commands, the narration and the result, and the
//! recorded commands replaying to the live hash (with the default deck: the
//! chosen deck is an in-process call that a recording does not carry). The
//! core decides every outcome. No game content.

// The core's synthetic script module and statement compiler (test-only,
// hand-built; no game content).
// The synthetic module shared with the headless Godot smoke (`godot_smoke.rs`).
use crate::pazaak_fixture;

use cotoroid_core::World;
use cotoroid_core::pazaak::policy::simple_policy;
use cotoroid_core::script::ScriptMode;
use cotoroid_godot::stepper::{
    PazaakOutcome, SIDE_DECK_SIZE, Stepper, StepperConfig, card_text, replay_command_log,
};
use cotoroid_protocol::{
    CommandId, CoreCommand, CoreEvent, PazaakCard, PazaakCardKind, PazaakMatchEnd, PazaakRefusal,
    PazaakStage, PlayContext, RejectReason,
};

const DT: f64 = 1.0 / 60.0;

fn world() -> World {
    pazaak_fixture::module().load(ScriptMode::Strict).world
}

fn config() -> StepperConfig {
    StepperConfig {
        record: true,
        ..StepperConfig::new(0)
    }
}

/// A stepper on the world with the match asked for and open in the wager
/// stage (a few ticks in).
fn open_stepper(hold_flag: bool) -> Stepper {
    let mut s = Stepper::with_world(world(), config());
    s.set_hold_clock_for_screens(hold_flag);
    for _ in 0..4 {
        s.advance(DT);
    }
    s
}

fn card(kind: PazaakCardKind, value: u8) -> PazaakCard {
    PazaakCard { kind, value }
}

fn refusal(r: PazaakRefusal) -> PazaakOutcome {
    PazaakOutcome::Refused(RejectReason::CannotPlayPazaak(r))
}

/// Sends the command the core's policy chose through the adapter's methods.
fn send(s: &mut Stepper, cmd: &CoreCommand) -> CommandId {
    match cmd {
        CoreCommand::PazaakWager { amount } => s.pazaak_wager(*amount),
        CoreCommand::PazaakPlayCard {
            hand_index,
            minus,
            two,
        } => s.pazaak_play_card_as(*hand_index, *minus, *two),
        CoreCommand::PazaakEndTurn => s.pazaak_end_turn(),
        CoreCommand::PazaakStand => s.pazaak_stand(),
        other => panic!("not a policy command: {other:?}"),
    }
}

/// Plays the open match with the policy until it closes; returns the events.
fn play_out(s: &mut Stepper) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for _ in 0..40_000 {
        if !s.pazaak_open() {
            return events;
        }
        if let Some(cmd) = s.pazaak_view().as_ref().and_then(simple_policy) {
            send(s, &cmd);
        }
        events.extend(s.advance(DT).events);
    }
    panic!("the match did not end");
}

#[test]
fn the_load_script_opens_the_match_and_the_opening_is_counted() {
    let s = open_stepper(false);
    assert!(s.pazaak_open());
    assert_eq!(s.pazaak_serial(), 1);
    assert_eq!(s.pazaak_last_end(), None);
    assert!(!s.galaxy_map_open() && !s.party_screen_open());
}

#[test]
fn the_view_has_what_the_panel_draws() {
    let s = open_stepper(false);
    let v = s.pazaak_view().expect("an open match");
    assert_eq!(v.stage, PazaakStage::Wager);
    assert_eq!(v.opponent_deck, pazaak_fixture::DECK);
    assert_eq!(v.max_wager, pazaak_fixture::MAX_WAGER as u32);
    assert_eq!(v.credits, pazaak_fixture::GOLD as u32);
    assert_eq!(v.max_bet, v.max_wager.min(v.credits));
    assert!(v.hand.is_empty(), "no hand before the stake");
    assert!(!v.can_play_card && !v.can_end_turn && !v.can_stand);
    assert_eq!(v.player.total, 0);
    assert!(v.player.cards.is_empty() && v.opponent_table.cards.is_empty());
}

#[test]
fn the_clock_is_never_held_for_a_match() {
    let mut s = open_stepper(true);
    assert!(s.pazaak_open());
    assert!(!s.clock_is_held(), "the opponent plays inside the step");
    let before = s.tick();
    assert!(s.advance(DT * 5.0).ticks > 0);
    assert!(s.tick() > before);
}

#[test]
fn the_cards_held_are_listed_and_the_default_deck_is_the_first_ten() {
    let s = open_stepper(false);
    let held = s.pazaak_cards_held();
    assert_eq!(held.len(), pazaak_fixture::CARDS_HELD);
    // Tags 1 to 12: plus 1 to 6, then minus 1 to 6.
    assert_eq!(held[0], card(PazaakCardKind::Plus, 1));
    assert_eq!(held[5], card(PazaakCardKind::Plus, 6));
    assert_eq!(held[6], card(PazaakCardKind::Minus, 1));
    assert_eq!(held[11], card(PazaakCardKind::Minus, 6));
    assert!(!s.pazaak_side_deck_chosen());
    assert_eq!(s.pazaak_side_deck(), held[..SIDE_DECK_SIZE].to_vec());
    assert_eq!(card_text(held[11]), "-6");
}

#[test]
fn every_refusal_has_the_cores_name_and_leaves_the_match_as_it_was() {
    let mut s = open_stepper(false);
    let before = s.pazaak_view();
    let too_high = s.pazaak_wager(pazaak_fixture::MAX_WAGER as u32 + 1);
    let card_now = s.pazaak_play_card(0, false);
    let end = s.pazaak_end_turn();
    let stand = s.pazaak_stand();
    s.advance(DT);
    assert_eq!(
        s.pazaak_outcome(too_high),
        refusal(PazaakRefusal::WagerTooHigh)
    );
    assert_eq!(
        s.pazaak_outcome(too_high).reason(),
        "cannot_play_pazaak:wager_too_high"
    );
    for id in [card_now, end, stand] {
        assert_eq!(s.pazaak_outcome(id), refusal(PazaakRefusal::WrongStage));
        assert!(!s.pazaak_outcome(id).sentence().is_empty());
    }
    assert!(s.pazaak_open());
    assert_eq!(s.pazaak_view(), before, "a refusal changes nothing");
}

#[test]
fn the_chosen_side_deck_is_the_one_the_hand_is_dealt_from() {
    let mut s = open_stepper(false);
    let held = s.pazaak_cards_held();
    // Four cards picked from the pack, out of order, the last of them beyond
    // the default ten.
    let picks = [11_usize, 5, 0, 7];
    let deck: Vec<PazaakCard> = picks.iter().map(|i| held[*i]).collect();
    let set = s.set_pazaak_side_deck(Some(deck.clone()));
    s.advance(DT);
    assert_eq!(s.pazaak_outcome(set), PazaakOutcome::Accepted);
    assert!(s.pazaak_side_deck_chosen());
    assert_eq!(s.pazaak_side_deck(), deck);

    let id = s.pazaak_wager(20);
    s.advance(DT);
    assert_eq!(s.pazaak_outcome(id), PazaakOutcome::Accepted);
    let v = s.pazaak_view().expect("under way");
    assert_ne!(v.stage, PazaakStage::Wager);
    assert_eq!(v.wager, 20);
    let mut hand: Vec<PazaakCard> = v.hand.iter().map(|h| h.card).collect();
    let mut want = deck;
    hand.sort();
    want.sort();
    assert_eq!(hand, want, "all four cards of the chosen deck are dealt");
    // The hands are dealt: the deck cannot change until the match is over.
    let clear = s.set_pazaak_side_deck(None);
    s.advance(DT);
    assert_eq!(s.pazaak_outcome(clear), refusal(PazaakRefusal::WrongStage));
    assert!(s.pazaak_side_deck_chosen());
    play_out(&mut s);
    // With no match open the choice is taken: back to the default.
    let clear = s.set_pazaak_side_deck(None);
    s.advance(DT);
    assert_eq!(s.pazaak_outcome(clear), PazaakOutcome::Accepted);
    assert!(!s.pazaak_side_deck_chosen());
}

#[test]
fn a_whole_match_through_the_adapter_ends_with_the_context_back_and_the_stake_paid() {
    let mut s = open_stepper(false);
    let events = play_out(&mut s);
    assert!(!s.pazaak_open());
    assert_eq!(s.snapshot().control.context, PlayContext::World);
    let end = s.pazaak_last_end().expect("the match closed");
    let gold = pazaak_fixture::GOLD as u32;
    // The policy stakes the most the call allows.
    assert_eq!(end.wager, pazaak_fixture::MAX_WAGER as u32);
    match end.end {
        PazaakMatchEnd::Won => assert_eq!(end.credits, gold + end.wager),
        _ => assert_eq!(end.credits, gold - end.wager),
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PazaakSetEnded { .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PazaakClosed { .. }))
    );
    // The narration reached the panel (kept to the latest lines): the sets and the end.
    let log = s.pazaak_log();
    assert!(!log.is_empty() && log.len() <= 40);
    assert!(log.iter().any(|l| l.contains("the set")));
    assert!(log.last().is_some_and(|l| l.contains("match")));
    assert_eq!(s.pazaak_view(), None);
}

#[test]
fn quitting_is_a_loss_and_the_core_takes_the_stake() {
    let mut s = open_stepper(false);
    s.pazaak_wager(30);
    s.advance(DT);
    let q = s.pazaak_quit();
    s.advance(DT);
    assert_eq!(s.pazaak_outcome(q), PazaakOutcome::Accepted);
    assert!(!s.pazaak_open());
    let end = s.pazaak_last_end().expect("closed");
    assert_eq!(end.end, PazaakMatchEnd::Quit);
    assert_eq!(end.wager, 30);
    assert_eq!(end.credits, pazaak_fixture::GOLD as u32 - 30);
    // A late command is refused for want of a match.
    let late = s.pazaak_stand();
    s.advance(DT);
    assert_eq!(
        s.pazaak_outcome(late),
        PazaakOutcome::Refused(RejectReason::NoPazaakMatch)
    );
}

#[test]
fn the_recorded_commands_replay_to_the_live_hash() {
    // The default deck: a chosen deck is an in-process call that a recording
    // does not carry (a remote frontend would need a command for it).
    let mut s = open_stepper(false);
    play_out(&mut s);
    for _ in 0..200 {
        s.advance(DT);
    }
    let hash = s.determinism_hash().unwrap().expect("recorded");
    let log = s.command_log().to_vec();
    assert_eq!(replay_command_log(world(), &log, s.tick().0).unwrap(), hash);
}

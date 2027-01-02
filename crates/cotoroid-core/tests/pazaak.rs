// SPDX-License-Identifier: GPL-3.0-or-later

//! Pazaak in the core (ADR-0043, `specs/pazaak.md`) on the synthetic module:
//! the two routines, the modal context, each rule, the stake and the result,
//! the opponent's determinism, a whole match by the simple policy, the
//! default side deck from cards held, and save and restore in the middle of
//! a match. Tests that pin a provisional choice say so. Nothing here comes from game content.

use crate::party_common;
use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::pazaak::cards::special_card;
use cotoroid_core::pazaak::policy::simple_policy;
use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::world_save::without_debug;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_core::{World, determinism_hash};
use cotoroid_formats::gff::{FileType, Gff, ResRef, Value};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{
    CommandOutcome, CoreCommand, CoreEvent, PazaakCard, PazaakCardKind, PazaakMatchEnd,
    PazaakRefusal, PazaakSetOutcome, PazaakSetReason, PazaakSide, PazaakStage, PazaakView,
    PlayContext, Query, QueryResult, RejectReason, ScriptSource,
};
use cotoroid_resources::{GameId, ResourceManager};
use cotoroid_save::native::NativeSave;

use party_common::{cmd, load, outcome, pa, record, run};
use scripts_common::{E, St, TestModule, call, d, s};

const END_SCRIPT: &str = "pz_end";

fn plus(value: u8) -> PazaakCard {
    PazaakCard {
        kind: PazaakCardKind::Plus,
        value,
    }
}

fn minus(value: u8) -> PazaakCard {
    PazaakCard {
        kind: PazaakCardKind::Minus,
        value,
    }
}

fn flip(value: u8) -> PazaakCard {
    PazaakCard {
        kind: PazaakCardKind::Flip,
        value,
    }
}

/// `pazaakdecks.2da`: row 0 is a deck of ten, row 1 is "all plus ones".
fn decks() -> Vec<u8> {
    let mut cols: Vec<String> = (0..10).map(|i| format!("card{i}")).collect();
    cols.push("deckname".into());
    let mut t = TwoDa::new(cols);
    let row0 = ["+1", "+2", "-2", "*3", "+4", "-4", "*5", "+5", "-3", "+3"];
    let mut r: Vec<Option<String>> = row0.iter().map(|c| Some((*c).to_owned())).collect();
    r.push(Some("Row0".into()));
    t.push_row(r);
    let mut r: Vec<Option<String>> = (0..10).map(|_| Some("+1".to_owned())).collect();
    r.push(Some("Row1".into()));
    t.push_row(r);
    t.to_binary().expect("2da")
}

/// What the end script records: the result (slot 1), whether `OBJECT_SELF`
/// is the player (2), the stake credits left (3).
fn end_script() -> Vec<St> {
    vec![
        record(1, call("GetLastPazaakResult", vec![])),
        record(2, call("GetIsPC", vec![E::SelfObj])),
        record(3, call("GetGold", vec![call("GetFirstPC", vec![])])),
    ]
}

/// The request script: gold, then the match.
fn request(deck: i32, max_wager: i32, gold: i32) -> Vec<St> {
    let mut body = Vec::new();
    if gold > 0 {
        body.push(d(
            "GiveGoldToCreature",
            vec![call("GetFirstPC", vec![]), E::I(gold)],
        ));
    }
    body.push(d(
        "PlayPazaak",
        vec![
            E::I(deck),
            s(END_SCRIPT),
            E::I(max_wager),
            E::I(0),
            E::SelfObj,
        ],
    ));
    body
}

fn module(body: Vec<St>) -> TestModule {
    let mut m = party_common::module();
    m.file("pazaakdecks.2da", decks());
    m.script(END_SCRIPT, end_script());
    m.script("pz_load", body).on_module_load("pz_load");
    m
}

/// A world with the request made; `faces` are forced first; two ticks run, so
/// the match is open. A match with nothing to stake is started with 0 (every
/// match waits in the wager stage for its side deck).
fn open(deck: i32, max_wager: i32, gold: i32, side_deck: Vec<PazaakCard>, faces: &[u32]) -> World {
    let m = module(request(deck, max_wager, gold));
    let mut w = load(&m);
    w.force_pazaak_side_deck(Some(side_deck));
    w.force_pazaak_draws(faces.iter().copied());
    run(&mut w, 2);
    if view(&w).is_some_and(|x| x.stage == PazaakStage::Wager && x.max_bet == 0) {
        assert_eq!(
            send(&mut w, 899, CoreCommand::PazaakWager { amount: 0 }).1,
            None
        );
    }
    w
}

fn view(w: &World) -> Option<PazaakView> {
    match w.query(&[Query::Pazaak]).remove(0) {
        QueryResult::Pazaak(v) => v,
        other => panic!("not a Pazaak answer: {other:?}"),
    }
}

fn v(w: &World) -> PazaakView {
    view(w).expect("a match is open")
}

fn send(w: &mut World, id: u64, body: CoreCommand) -> (Vec<CoreEvent>, Option<RejectReason>) {
    let (events, _) = w.step(&[cmd(id, body)]);
    let rejected = match outcome(&events, id) {
        Some(CommandOutcome::Rejected(r)) => Some(r),
        _ => None,
    };
    (events, rejected)
}

fn refused(w: &mut World, body: CoreCommand) -> RejectReason {
    send(w, 900, body).1.expect("refused")
}

/// Steps until the player is to move or the match is gone.
fn to_player_turn(w: &mut World, events: &mut Vec<CoreEvent>) {
    for _ in 0..5_000 {
        match view(w) {
            Some(x) if x.stage == PazaakStage::PlayerTurn => return,
            None => return,
            _ => events.extend(w.step(&[]).0),
        }
    }
    panic!("no player turn");
}

/// Plays the player's turns with `moves` (one per turn) until they run out,
/// returning every event.
fn play(w: &mut World, moves: &[CoreCommand]) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    for (i, mv) in moves.iter().enumerate() {
        to_player_turn(w, &mut events);
        if view(w).is_none() {
            break;
        }
        events.extend(send(w, 100 + i as u64, mv.clone()).0);
    }
    events
}

fn set_ends(events: &[CoreEvent]) -> Vec<(PazaakSetOutcome, PazaakSetReason, u8, u8)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PazaakSetEnded {
                outcome,
                reason,
                player_sets,
                opponent_sets,
                ..
            } => Some((*outcome, *reason, *player_sets, *opponent_sets)),
            _ => None,
        })
        .collect()
}

fn end_turn() -> CoreCommand {
    CoreCommand::PazaakEndTurn
}

fn stand() -> CoreCommand {
    CoreCommand::PazaakStand
}

// ---- the routines and the context ----------------------------------------------------

#[test]
fn the_call_opens_a_modal_context_and_the_world_keeps_running() {
    let m = module(request(9, 0, 0));
    let mut w = load(&m);
    let events = run(&mut w, 2);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakOpened { tick, opponent_deck: 9, max_wager: 0, tutorial: false }
            if tick.0 == 2
    )));
    assert!(w.pazaak_open());
    assert_eq!(w.control().context(), PlayContext::Pazaak);
    assert!(w.control().screen_open());
    // No stake is allowed, but the match still waits for the side deck and a
    // start.
    assert_eq!(v(&w).stage, PazaakStage::Wager);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::PazaakStarted { .. }))
    );
    let before = w.tick();
    run(&mut w, 3);
    assert_eq!(
        w.tick().0,
        before.0 + 3,
        "the core does not freeze the world"
    );
    assert_eq!(
        send(&mut w, 1, CoreCommand::PazaakWager { amount: 0 }).1,
        None
    );
    assert_eq!(w.pazaak().stats().unknown_decks, 1, "deck 9 is not a row");
}

#[test]
fn the_view_is_pure_and_has_everything_a_frontend_draws() {
    let mut w = open(
        0,
        0,
        0,
        vec![plus(3), minus(2), flip(4), plus(1)],
        &[1, 1, 1, 1, 1, 1, 1, 1, 7],
    );
    let before = determinism_hash(&[], &w.snapshot()).expect("hash");
    let x = v(&w);
    for _ in 0..3 {
        assert_eq!(view(&w).as_ref(), Some(&x));
    }
    assert_eq!(determinism_hash(&[], &w.snapshot()).expect("hash"), before);
    assert_eq!((x.stage, x.set), (PazaakStage::PlayerTurn, 1));
    assert_eq!(x.player.cards.len(), 1, "the first card is dealt face up");
    assert_eq!(x.player.total, 7);
    assert_eq!(x.hand.len(), 4);
    assert_eq!(x.hand[0].card, plus(3));
    assert!(x.hand.iter().all(|h| !h.used));
    // The opponent's row 0 hand is dealt too, and hidden.
    assert_eq!(x.opponent_hand_left, 4);
    assert!(x.can_play_card && x.can_end_turn && x.can_stand);
    assert_eq!((x.player.sets_won, x.opponent_table.sets_won), (0, 0));
    w.step(&[cmd(1, CoreCommand::PazaakQuit)]);
    assert_eq!(view(&w), None, "a closed match has no view");
}

#[test]
fn the_context_refuses_world_commands_and_pazaak_commands_need_a_match() {
    let m = module(vec![]);
    let mut w = load(&m);
    run(&mut w, 2);
    for body in [
        CoreCommand::PazaakEndTurn,
        CoreCommand::PazaakStand,
        CoreCommand::PazaakQuit,
        CoreCommand::PazaakWager { amount: 1 },
        CoreCommand::PazaakPlayCard {
            hand_index: 0,
            minus: false,
            two: false,
        },
    ] {
        assert_eq!(refused(&mut w, body), RejectReason::NoPazaakMatch);
    }
    let mut w = open(0, 0, 0, vec![], &[]);
    assert_eq!(
        refused(
            &mut w,
            CoreCommand::MoveIntent {
                entity: party_common::player(),
                target: cotoroid_protocol::Position::new(2_000, 2_000, 0),
            }
        ),
        RejectReason::WrongContext
    );
}

#[test]
fn a_second_call_while_a_match_is_open_is_refused_and_counted() {
    let mut body = request(0, 0, 0);
    body.push(d(
        "DelayCommand",
        vec![
            E::F(1.0),
            scripts_common::act(vec![d(
                "PlayPazaak",
                vec![E::I(1), s(END_SCRIPT), E::I(0), E::I(0), E::SelfObj],
            )]),
        ],
    ));
    let m = module(body);
    let mut w = load(&m);
    run(&mut w, 100);
    assert_eq!(w.pazaak().stats().requested, 1);
    assert_eq!(w.pazaak().stats().busy, 1);
}

// ---- the rules -----------------------------------------------------------------------

#[test]
fn a_turn_draws_one_card_and_a_bust_at_the_end_of_it_loses_the_set() {
    // Player 9, opponent 1, player 9 (18), opponent 1, player 9 (27).
    let mut w = open(9, 0, 0, vec![], &[9, 1, 9, 1, 9]);
    let events = play(&mut w, &[end_turn(), end_turn(), end_turn()]);
    assert_eq!(
        set_ends(&events),
        vec![(PazaakSetOutcome::Opponent, PazaakSetReason::Bust, 0, 1)]
    );
    // The card that busted was laid face up and judged at the end of the turn.
    let dealt: Vec<(PazaakSide, i8, i32)> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PazaakCardDealt {
                side, value, total, ..
            } => Some((*side, *value, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(dealt[0], (PazaakSide::Opponent, 1, 1));
    assert_eq!(dealt.last(), Some(&(PazaakSide::Player, 9, 27)));
    let x = v(&w);
    assert_eq!(x.stage, PazaakStage::SetOver);
    assert_eq!(x.last_set, Some(PazaakSetOutcome::Opponent));
    assert_eq!(x.opponent_table.sets_won, 1);
}

#[test]
fn a_card_that_pulls_the_total_back_under_twenty_saves_the_turn() {
    let side = vec![plus(3), minus(2), flip(4), plus(1)];
    // 9, opponent 1, 9 (18), opponent 1, 9 (27): play the minus 2 card... 25
    // is still over, so the flip card as minus 4 (23) is not enough either;
    // the cards of one turn are limited to one, so the set is lost. Then the
    // same with a minus 6 card in hand saves it.
    let mut w = open(9, 0, 0, side.clone(), &[1, 1, 1, 1, 9, 1, 9, 1, 8]);
    let events = play(
        &mut w,
        &[
            end_turn(),
            end_turn(),
            CoreCommand::PazaakPlayCard {
                hand_index: 2,
                minus: true,
                two: false,
            },
            end_turn(),
        ],
    );
    // 9, 9, 8 = 26; the flip as minus 4 makes 22: over 20, so the end of the
    // turn busts.
    assert_eq!(
        set_ends(&events),
        vec![(PazaakSetOutcome::Opponent, PazaakSetReason::Bust, 0, 1)]
    );
    let mut w = open(9, 0, 0, vec![minus(6), minus(6)], &[1, 1, 9, 1, 9, 1, 5]);
    let events = play(
        &mut w,
        &[
            end_turn(),
            end_turn(),
            CoreCommand::PazaakPlayCard {
                hand_index: 0,
                minus: false,
                two: false,
            },
            stand(),
        ],
    );
    // 9 + 9 + 5 = 23, minus 6 = 17: the set goes on and the player stands.
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::PazaakStood {
                side: PazaakSide::Player,
                total: 17,
                ..
            }
        )),
        "{events:?}"
    );
    assert!(
        set_ends(&events)
            .iter()
            .all(|e| e.1 != PazaakSetReason::Bust || e.0 != PazaakSetOutcome::Opponent)
    );
}

#[test]
fn one_hand_card_per_turn_each_card_once_and_a_flip_card_chooses_its_sign() {
    let mut w = open(
        9,
        0,
        0,
        vec![plus(3), minus(2), flip(4), plus(1)],
        &[1, 1, 1, 1, 7, 2, 3],
    );
    let play0 = |i: u8, minus: bool| CoreCommand::PazaakPlayCard {
        hand_index: i,
        minus,
        two: false,
    };
    assert_eq!(
        refused(&mut w, play0(9, false)),
        RejectReason::CannotPlayPazaak(PazaakRefusal::NoSuchCard)
    );
    let (events, rejected) = send(&mut w, 1, play0(2, true));
    assert_eq!(rejected, None);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakCardPlayed {
            side: PazaakSide::Player,
            value: -4,
            total: 3,
            ..
        }
    )));
    let x = v(&w);
    assert!(x.hand[2].used && !x.hand[0].used);
    assert_eq!(x.player.cards[1].from_hand, Some(flip(4)));
    assert!(!x.can_play_card, "one card per turn");
    assert_eq!(
        refused(&mut w, play0(0, false)),
        RejectReason::CannotPlayPazaak(PazaakRefusal::CardAlreadyPlayed)
    );
    send(&mut w, 2, end_turn());
    // The opponent's turn: nothing the player sends is accepted.
    assert_eq!(
        v(&w).stage,
        PazaakStage::OpponentTurn,
        "the turn passed to the opponent"
    );
    assert_eq!(
        refused(&mut w, end_turn()),
        RejectReason::CannotPlayPazaak(PazaakRefusal::WrongStage)
    );
    let mut ev = Vec::new();
    to_player_turn(&mut w, &mut ev);
    // The next turn: the used card cannot be played again, an unused one can.
    assert_eq!(
        refused(&mut w, play0(2, false)),
        RejectReason::CannotPlayPazaak(PazaakRefusal::CardUsed)
    );
    let (_, rejected) = send(&mut w, 3, play0(0, false));
    assert_eq!(rejected, None);
    assert_eq!(v(&w).player.cards.last().map(|c| c.value), Some(3));
}

#[test]
fn a_full_table_stands_by_itself_and_is_judged_by_its_total() {
    // The ninth card stands the side; it wins nothing by itself.
    // Both sides fill nine places at 9: a tie.
    let mut w = open(9, 0, 0, vec![], &[1; 18]);
    let moves = vec![end_turn(); 8];
    let mut events = play(&mut w, &moves);
    for _ in 0..200 {
        events.extend(w.step(&[]).0);
    }
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakStood {
            side: PazaakSide::Player,
            total: 9,
            ..
        }
    )));
    assert_eq!(
        set_ends(&events).first(),
        Some(&(PazaakSetOutcome::Tie, PazaakSetReason::Equal, 0, 0))
    );
}

#[test]
fn twenty_stands_by_itself_and_equal_totals_are_a_tie_that_does_not_count() {
    // Player 10, opponent 10, player 10 (20: stands at the draw, with no card
    // to play), opponent 10 (20: stands too).
    let mut w = open(9, 0, 0, vec![], &[10, 10, 10, 10]);
    let mut ev = play(&mut w, &[end_turn()]);
    for _ in 0..400 {
        ev.extend(w.step(&[]).0);
    }
    assert_eq!(
        set_ends(&ev),
        vec![(PazaakSetOutcome::Tie, PazaakSetReason::Equal, 0, 0)]
    );
    // The set is played again under the same number, and the player leads it
    // as every set.
    let starts: Vec<(u8, PazaakSide)> = ev
        .iter()
        .filter_map(|e| match e {
            CoreEvent::PazaakSetStarted { set, first, .. } => Some((*set, *first)),
            _ => None,
        })
        .collect();
    assert_eq!(starts, vec![(1, PazaakSide::Player)]);
}

#[test]
fn the_higher_total_wins_when_both_stand() {
    // Player 10, opponent 5, player 9 (19) stands; the opponent keeps
    // drawing 4, 4, 4, 4 (5, 9, 13, 17, 21) and busts: the player wins.
    let mut w = open(9, 0, 0, vec![], &[10, 5, 9, 4, 4, 4, 4]);
    let events = play(&mut w, &[end_turn(), stand()]);
    let mut more = Vec::new();
    for _ in 0..600 {
        more.extend(w.step(&[]).0);
    }
    let all: Vec<CoreEvent> = events.into_iter().chain(more).collect();
    assert_eq!(
        set_ends(&all).first(),
        Some(&(PazaakSetOutcome::Player, PazaakSetReason::Bust, 1, 0))
    );
    // And a higher total: player 10, opponent 5, player 8 (18) stands;
    // the opponent draws 4 (9) and 10 (19) and stands above 18.
    let mut w = open(9, 0, 0, vec![], &[10, 5, 8, 4, 10]);
    let mut events = play(&mut w, &[end_turn(), stand()]);
    for _ in 0..600 {
        events.extend(w.step(&[]).0);
    }
    assert_eq!(
        set_ends(&events).first(),
        Some(&(PazaakSetOutcome::Opponent, PazaakSetReason::Higher, 0, 1))
    );
}

#[test]
fn three_sets_win_the_match_and_quitting_loses_it() {
    // Each set (the player first): 10, opponent 9, player 10 stands on 20 at
    // the draw, the opponent draws 10 (19) and 10 (29) and busts.
    let faces = [10, 9, 10, 10, 10, 10, 9, 10, 10, 10, 10, 9, 10, 10, 10];
    let mut w = open(9, 0, 0, vec![], &faces);
    let mut events = Vec::new();
    for _ in 0..30 {
        let mut ev = Vec::new();
        to_player_turn(&mut w, &mut ev);
        events.extend(ev);
        if view(&w).is_none() {
            break;
        }
        events.extend(send(&mut w, 100, end_turn()).0);
    }
    assert_eq!(
        set_ends(&events),
        vec![
            (PazaakSetOutcome::Player, PazaakSetReason::Bust, 1, 0),
            (PazaakSetOutcome::Player, PazaakSetReason::Bust, 2, 0),
            (PazaakSetOutcome::Player, PazaakSetReason::Bust, 3, 0),
        ]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakClosed {
            end: PazaakMatchEnd::Won,
            wager: 0,
            ..
        }
    )));
    run(&mut w, 2);
    assert_eq!(pa(&w, 1), Some(1), "GetLastPazaakResult after a win");
    assert_eq!(w.control().context(), PlayContext::World);
    // Whatever the faces gave, a quit is a loss and sets the result to 0.
    let mut w = open(9, 0, 0, vec![], &[]);
    let (events, rejected) = send(&mut w, 1, CoreCommand::PazaakQuit);
    assert_eq!(rejected, None);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakClosed {
            end: PazaakMatchEnd::Quit,
            wager: 0,
            ..
        }
    )));
    assert_eq!(w.control().context(), PlayContext::World);
    assert!(!w.control().screen_open());
    run(&mut w, 2);
    assert_eq!(pa(&w, 1), Some(0), "GetLastPazaakResult after a quit");
}

#[test]
fn the_main_deck_is_four_of_each_value_and_is_kept_across_sets() {
    // A shuffled deck of forty, drawn without replacement; a
    // new set goes on from where the last stopped.
    let mut w = open(9, 0, 0, vec![], &[]);
    let m = w.pazaak().current().expect("a match");
    let mut all = m.deck.clone();
    all.extend(m.player.table.iter().map(|c| c.value));
    all.sort_unstable();
    let want: Vec<i8> = (1..=10).flat_map(|v| [v; 4]).collect();
    assert_eq!(all, want);
    // Stand at once and let the opponent finish the set and the next begin.
    let mut events = send(&mut w, 1, stand()).0;
    for _ in 0..600 {
        events.extend(w.step(&[]).0);
        if set_ends(&events).len() == 1
            && events
                .iter()
                .any(|e| matches!(e, CoreEvent::PazaakSetStarted { .. }))
        {
            break;
        }
    }
    assert_eq!(set_ends(&events).len(), 1, "{events:?}");
    let dealt = 1 + events
        .iter()
        .filter(|e| matches!(e, CoreEvent::PazaakCardDealt { .. }))
        .count();
    let m = w.pazaak().current().expect("a match");
    assert!(dealt < 40, "no rebuild in this test");
    assert_eq!(
        m.deck.len() + dealt,
        40,
        "the second set draws on from the first"
    );
}

#[test]
fn a_hand_card_that_reaches_twenty_stands_at_once() {
    // The first face is the one-card hand's draw; then player 10, opponent 1,
    // player 7 (17); plus 3 makes 20 and the player stands with no end turn.
    let mut w = open(9, 0, 0, vec![plus(3)], &[1, 10, 1, 7]);
    let mut ev = Vec::new();
    ev.extend(send(&mut w, 1, end_turn()).0);
    to_player_turn(&mut w, &mut ev);
    assert_eq!(v(&w).player.total, 17);
    let (events, rejected) = send(
        &mut w,
        2,
        CoreCommand::PazaakPlayCard {
            hand_index: 0,
            minus: false,
            two: false,
        },
    );
    assert_eq!(rejected, None);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakStood {
            side: PazaakSide::Player,
            total: 20,
            ..
        }
    )));
    assert_eq!(v(&w).stage, PazaakStage::OpponentTurn);
}

#[test]
fn a_negative_deck_selector_picks_a_profile_of_rows_zero_to_three() {
    // Uniform over the profiles 0..3, row 0 included.
    // The test table has two rows, so the roll covers rows 0 and 1.
    let w = open(-1, 0, 0, vec![], &[1]);
    let x = v(&w);
    assert_eq!(x.opponent_deck, 0);
    assert_eq!(x.opponent_hand_left, 4);
    assert_eq!(w.pazaak().stats().unknown_decks, 0);
    let w = open(-1, 0, 0, vec![], &[2]);
    assert_eq!(v(&w).opponent_deck, 1);
}

#[test]
fn quitting_from_the_wager_stage_settles_nothing_and_the_result_is_zero() {
    // No stake is deducted, the result query answers 0
    // and the end script runs.
    let mut w = open(0, 100, 500, vec![plus(1)], &[]);
    assert_eq!(v(&w).stage, PazaakStage::Wager);
    let (events, rejected) = send(&mut w, 1, CoreCommand::PazaakQuit);
    assert_eq!(rejected, None);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakClosed {
            end: PazaakMatchEnd::Quit,
            wager: 0,
            credits: 500,
            ..
        }
    )));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, CoreEvent::CreditsChanged { .. }))
    );
    run(&mut w, 2);
    assert_eq!(pa(&w, 1), Some(0), "GetLastPazaakResult");
    assert_eq!(w.credits(), 500, "credits unchanged");
    assert_eq!(w.control().context(), PlayContext::World);
}

// ---- the stake and the result ----------------------------------------------------------

#[test]
fn the_stake_is_set_in_the_wager_stage_and_paid_at_the_end() {
    let mut w = open(0, 100, 500, vec![plus(1)], &[]);
    let x = v(&w);
    assert_eq!(x.stage, PazaakStage::Wager);
    assert_eq!((x.max_wager, x.max_bet, x.credits), (100, 100, 500));
    assert!(x.hand.is_empty() && x.player.cards.is_empty());
    // Nothing but the stake is accepted yet.
    assert_eq!(
        refused(&mut w, end_turn()),
        RejectReason::CannotPlayPazaak(PazaakRefusal::WrongStage)
    );
    assert_eq!(
        refused(&mut w, CoreCommand::PazaakWager { amount: 101 }),
        RejectReason::CannotPlayPazaak(PazaakRefusal::WagerTooHigh)
    );
    // A stake is offered, so it is at least 1.
    assert_eq!(
        refused(&mut w, CoreCommand::PazaakWager { amount: 0 }),
        RejectReason::CannotPlayPazaak(PazaakRefusal::WagerTooLow)
    );
    let (events, rejected) = send(&mut w, 1, CoreCommand::PazaakWager { amount: 60 });
    assert_eq!(rejected, None);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::PazaakStarted { wager: 60, .. }))
    );
    assert_eq!(v(&w).wager, 60);
    assert_eq!(
        refused(&mut w, CoreCommand::PazaakWager { amount: 1 }),
        RejectReason::CannotPlayPazaak(PazaakRefusal::WrongStage)
    );
    // Give up: the stake is lost, the result is 0, the credits follow.
    let (events, _) = send(&mut w, 2, CoreCommand::PazaakQuit);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::PazaakClosed {
            end: PazaakMatchEnd::Quit,
            wager: 60,
            credits: 440,
            ..
        }
    )));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::CreditsChanged {
            credits: 440,
            delta: -60,
            ..
        }
    )));
    assert_eq!(w.credits(), 440);
    run(&mut w, 2);
    // The end script ran with the leader as owner and read the result.
    assert_eq!(pa(&w, 1), Some(0));
    assert_eq!(pa(&w, 2), Some(1));
    assert_eq!(w.pazaak().stats().scripts_run, 1);
}

#[test]
fn a_stake_above_the_credits_is_refused() {
    let mut w = open(0, 500, 50, vec![], &[]);
    let x = v(&w);
    assert_eq!((x.max_wager, x.max_bet), (500, 50));
    assert_eq!(
        refused(&mut w, CoreCommand::PazaakWager { amount: 400 }),
        RejectReason::CannotPlayPazaak(PazaakRefusal::NotEnoughCredits)
    );
}

#[test]
fn a_whole_match_by_the_policy_pays_the_stake_and_the_script_reads_the_result() {
    let mut won = 0;
    let mut lost = 0;
    for seed in 0..6_u64 {
        let m = module(request(0, 100, 500));
        let mut w = m
            .load_seeded(
                cotoroid_core::script::ScriptConfig {
                    mode: cotoroid_core::script::ScriptMode::Strict,
                    ..Default::default()
                },
                seed,
            )
            .world;
        w.force_pazaak_side_deck(Some(vec![
            plus(1),
            plus(2),
            minus(2),
            flip(3),
            plus(4),
            minus(4),
            flip(5),
            plus(5),
            minus(3),
            plus(3),
        ]));
        let mut events = Vec::new();
        for n in 0..20_000_u64 {
            if let Some(x) = view(&w)
                && let Some(c) = simple_policy(&x)
            {
                events.extend(w.step(&[cmd(1_000 + n, c)]).0);
            } else {
                events.extend(w.step(&[]).0);
            }
            if w.pazaak().stats().ended.values().sum::<u64>() > 0 && pa(&w, 1).is_some() {
                break;
            }
        }
        let closed = events.iter().find_map(|e| match e {
            CoreEvent::PazaakClosed {
                end,
                wager,
                credits,
                ..
            } => Some((*end, *wager, *credits)),
            _ => None,
        });
        let (end, wager, credits) = closed.expect("the match ended");
        assert_eq!(wager, 100, "the policy stakes the most it can");
        match end {
            PazaakMatchEnd::Won => {
                won += 1;
                assert_eq!((credits, pa(&w, 1)), (600, Some(1)));
            }
            PazaakMatchEnd::Lost => {
                lost += 1;
                assert_eq!((credits, pa(&w, 1)), (400, Some(0)));
            }
            other => panic!("the policy does not quit: {other:?}"),
        }
        assert_eq!(w.credits(), credits);
        assert_eq!(pa(&w, 2), Some(1), "the end script's owner is the leader");
        assert_eq!(w.control().context(), PlayContext::World);
        // Three sets decided it.
        let sets = set_ends(&events);
        let (p, o) = sets.last().map(|s| (s.2, s.3)).expect("sets");
        assert!(p == 3 || o == 3, "{sets:?}");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, CoreEvent::PazaakSetStarted { .. }))
        );
    }
    assert_eq!(won + lost, 6);
}

#[test]
fn the_opponent_s_choices_are_deterministic() {
    let run_match = || {
        let m = module(request(0, 0, 0));
        let mut w = load(&m);
        w.force_pazaak_side_deck(Some(vec![plus(1), plus(2), minus(2), flip(3)]));
        let mut events = Vec::new();
        for n in 0..20_000_u64 {
            let cmds: Vec<_> = view(&w)
                .and_then(|x| simple_policy(&x))
                .map(|c| vec![cmd(1_000 + n, c)])
                .unwrap_or_default();
            events.extend(w.step(&cmds).0);
            if !w.pazaak().stats().ended.is_empty() {
                break;
            }
        }
        events
    };
    let (a, b) = (run_match(), run_match());
    assert_eq!(a, b, "the same world and commands give the same match");
    assert!(
        a.iter().any(|e| matches!(
            e,
            CoreEvent::PazaakCardPlayed {
                side: PazaakSide::Opponent,
                ..
            }
        )) || a.iter().any(|e| matches!(
            e,
            CoreEvent::PazaakStood {
                side: PazaakSide::Opponent,
                ..
            }
        ))
    );
}

// ---- the side deck -----------------------------------------------------------------------

/// A `baseitems.2da` whose row 0 is the card row, and three card templates
/// whose tags end in 1, 7 and 13 (a plus 1, a minus 1 and a flip 1 card).
fn card_module(body: Vec<St>) -> TestModule {
    let mut m = module(body);
    let mut t = TwoDa::new(vec!["label".into(), "stacking".into()]);
    t.push_row(vec![Some("Pazaak_Card".into()), Some("99".into())]);
    m.file("baseitems.2da", t.to_binary().expect("2da"));
    for (name, n) in [("pz_c1", 1), ("pz_c7", 7), ("pz_c13", 13)] {
        let mut g = Gff::new(FileType(*b"UTI "));
        g.root
            .push("TemplateResRef", Value::ResRef(ResRef::new(name)));
        g.root.push("BaseItem", Value::Int(0));
        g.root
            .push("Tag", Value::ExoString(format!("G_I_PAZCARD_{n:03}")));
        m.file(&format!("{name}.uti"), g.to_bytes().expect("uti"));
    }
    m
}

#[test]
fn the_default_side_deck_is_the_cards_held_and_a_chosen_deck_replaces_it() {
    let pc = || call("GetFirstPC", vec![]);
    let mut body = Vec::new();
    for (tpl, n) in [("pz_c1", 2), ("pz_c7", 1), ("pz_c13", 1)] {
        body.push(d("CreateItemOnObject", vec![s(tpl), pc(), E::I(n)]));
    }
    body.extend(request(9, 0, 0));
    let m = card_module(body);
    let mut w = load(&m);
    let held = w.pazaak_default_side_deck();
    assert_eq!(held.len(), 0, "nothing is held before the script ran");
    run(&mut w, 2);
    let held = w.pazaak_default_side_deck();
    // A stack of two counts twice: plus 1, plus 1, minus 1, flip 1.
    let mut want = vec![plus(1), plus(1), minus(1), flip(1)];
    let mut got = held.clone();
    want.sort();
    got.sort();
    assert_eq!(got, want, "{held:?}");
    // The hand is dealt from them when the match starts: all four.
    assert_eq!(
        send(&mut w, 1, CoreCommand::PazaakWager { amount: 0 }).1,
        None
    );
    let x = v(&w);
    let mut hand: Vec<PazaakCard> = x.hand.iter().map(|h| h.card).collect();
    hand.sort();
    assert_eq!(hand, want);
    // A chosen deck replaces the default (68c's chooser).
    w.force_pazaak_side_deck(Some(vec![plus(6)]));
    assert_eq!(w.pazaak().side_deck(), Some(&[plus(6)][..]));
}

/// A card module whose script gives the party `stacks` (template, count) and
/// asks for a match.
fn held_module(stacks: &[(&str, i32)], max_wager: i32, gold: i32) -> TestModule {
    let pc = || call("GetFirstPC", vec![]);
    let mut body = Vec::new();
    for (tpl, n) in stacks {
        body.push(d("CreateItemOnObject", vec![s(tpl), pc(), E::I(*n)]));
    }
    body.extend(request(0, max_wager, gold));
    card_module(body)
}

fn side_deck(cards: Option<Vec<PazaakCard>>) -> CoreCommand {
    CoreCommand::PazaakSideDeck { cards }
}

fn refusal_of(w: &mut World, id: u64, body: CoreCommand) -> Option<PazaakRefusal> {
    match send(w, id, body).1 {
        Some(RejectReason::CannotPlayPazaak(r)) => Some(r),
        Some(other) => panic!("another refusal: {other:?}"),
        None => None,
    }
}

#[test]
fn the_side_deck_command_checks_the_count_and_the_cards_held_and_stays_in_the_wager_stage() {
    // Held: plus 1 x3, minus 1 x2, flip 1 x1.
    let m = held_module(&[("pz_c1", 3), ("pz_c7", 2), ("pz_c13", 1)], 100, 500);
    let mut w = load(&m);
    run(&mut w, 2);
    assert_eq!(v(&w).stage, PazaakStage::Wager);
    let before = w.pazaak().clone();
    // No cards, or more than ten.
    assert_eq!(
        refusal_of(&mut w, 1, side_deck(Some(vec![]))),
        Some(PazaakRefusal::SideDeckSize)
    );
    assert_eq!(
        refusal_of(&mut w, 2, side_deck(Some(vec![plus(1); 11]))),
        Some(PazaakRefusal::SideDeckSize)
    );
    // A card not held, and more of one than is held.
    assert_eq!(
        refusal_of(&mut w, 3, side_deck(Some(vec![plus(6)]))),
        Some(PazaakRefusal::CardNotHeld)
    );
    assert_eq!(
        refusal_of(&mut w, 4, side_deck(Some(vec![flip(1), flip(1)]))),
        Some(PazaakRefusal::CardNotHeld)
    );
    assert_eq!(
        refusal_of(
            &mut w,
            5,
            side_deck(Some(vec![plus(1), plus(1), plus(1), plus(1)]))
        ),
        Some(PazaakRefusal::CardNotHeld)
    );
    assert_eq!(
        w.pazaak().side_deck(),
        None,
        "a refusal changes nothing: {before:?}"
    );
    assert_eq!(
        w.pazaak().stats().commands["side_deck:rejected:card_not_held"],
        3
    );
    // A fine deck is taken in the wager stage; the hand is dealt from it.
    let deck = vec![flip(1), minus(1), plus(1)];
    assert_eq!(refusal_of(&mut w, 6, side_deck(Some(deck.clone()))), None);
    assert_eq!(w.pazaak().side_deck(), Some(&deck[..]));
    // `None` goes back to the default, and a ten-card deck is the limit.
    assert_eq!(refusal_of(&mut w, 7, side_deck(None)), None);
    assert_eq!(w.pazaak().side_deck(), None);
    assert_eq!(refusal_of(&mut w, 8, side_deck(Some(deck.clone()))), None);
    assert_eq!(
        refusal_of(&mut w, 9, CoreCommand::PazaakWager { amount: 10 }),
        None
    );
    let mut hand: Vec<PazaakCard> = v(&w).hand.iter().map(|h| h.card).collect();
    let mut want = deck.clone();
    hand.sort();
    want.sort();
    assert_eq!(hand, want);
    // Once the hands are dealt the deck cannot change.
    assert_eq!(
        refusal_of(&mut w, 10, side_deck(Some(vec![plus(1)]))),
        Some(PazaakRefusal::WrongStage)
    );
    assert_eq!(
        refusal_of(&mut w, 11, side_deck(None)),
        Some(PazaakRefusal::WrongStage)
    );
    assert_eq!(w.pazaak().side_deck(), Some(&deck[..]));
}

#[test]
fn the_side_deck_command_works_with_no_match_and_overrides_the_default_of_a_free_match() {
    // The end script asks for a second free match, so a request waits that
    // has not opened yet when the command arrives.
    let mut m = held_module(&[("pz_c1", 3), ("pz_c7", 2), ("pz_c13", 1)], 0, 0);
    m.script(END_SCRIPT, request(0, 0, 0));
    let mut w = load(&m);
    run(&mut w, 2);
    assert_eq!(
        send(&mut w, 50, CoreCommand::PazaakWager { amount: 0 }).1,
        None
    );
    // The first free match played the default: all six cards, four dealt.
    assert_eq!(v(&w).stage, PazaakStage::PlayerTurn);
    assert_eq!(v(&w).hand.len(), 4);
    assert_eq!(
        refusal_of(&mut w, 1, side_deck(Some(vec![plus(1)]))),
        Some(PazaakRefusal::WrongStage)
    );
    // Quit, then the choice in the same batch: with no match open it is
    // taken; the end script asks for another free match in the same step,
    // and it is dealt from the choice, not the default.
    let deck = vec![flip(1), minus(1)];
    let (events, _) = w.step(&[
        cmd(2, CoreCommand::PazaakQuit),
        cmd(3, side_deck(Some(deck.clone()))),
    ]);
    for id in [2, 3] {
        assert!(
            matches!(outcome(&events, id), Some(CommandOutcome::Accepted { .. })),
            "{events:?}"
        );
    }
    assert_eq!(v(&w).stage, PazaakStage::Wager);
    assert_eq!(
        send(&mut w, 51, CoreCommand::PazaakWager { amount: 0 }).1,
        None
    );
    let x = v(&w);
    let mut hand: Vec<PazaakCard> = x.hand.iter().map(|h| h.card).collect();
    hand.sort();
    assert_eq!(
        hand,
        vec![minus(1), flip(1)],
        "the free match dealt the chosen deck"
    );
    assert_eq!(
        w.pazaak().side_deck(),
        Some(&deck[..]),
        "the choice stays for later matches"
    );
}

#[test]
fn a_recorded_run_with_a_chosen_side_deck_replays_to_the_same_hashes() {
    let build = || {
        load(&held_module(
            &[("pz_c1", 3), ("pz_c7", 2), ("pz_c13", 1)],
            100,
            500,
        ))
    };
    let deck = vec![flip(1), minus(1), plus(1)];
    // The live run: the command in the wager stage, then the policy plays;
    // every batch is recorded.
    let live = |choose: bool| {
        let mut w = build();
        let mut log: Vec<Vec<cotoroid_protocol::Command>> = Vec::new();
        let mut hashes = Vec::new();
        let mut hand = Vec::new();
        for n in 0..3_000_u64 {
            let mut batch = Vec::new();
            if choose && n == 2 {
                batch.push(cmd(10_000, side_deck(Some(deck.clone()))));
            }
            if let Some(x) = view(&w)
                && let Some(c) = simple_policy(&x)
            {
                if hand.is_empty() && !x.hand.is_empty() {
                    hand = x.hand.iter().map(|h| h.card).collect();
                }
                batch.push(cmd(20_000 + n, c));
            }
            let (events, snapshot) = w.step(&batch);
            hashes.push(determinism_hash(&events, &snapshot).expect("hash"));
            log.push(batch);
            if w.pazaak().stats().ended.values().sum::<u64>() > 0 {
                break;
            }
        }
        (log, hashes, hand)
    };
    let (log, hashes, hand) = live(true);
    assert!(hashes.len() > 10, "a match was played");
    let mut sorted = hand.clone();
    sorted.sort();
    let mut want = deck.clone();
    want.sort();
    assert_eq!(sorted, want, "the chosen deck was dealt");
    // Replay the recorded batches into a fresh world.
    let mut w = build();
    let mut replayed = Vec::new();
    for batch in &log {
        let (events, snapshot) = w.step(batch);
        replayed.push(determinism_hash(&events, &snapshot).expect("hash"));
    }
    assert_eq!(
        replayed, hashes,
        "the replay matches the live run tick for tick"
    );
    // Without the command another deck is dealt, so the run differs.
    let (_, other, other_hand) = live(false);
    assert_ne!(other_hand, hand);
    assert_ne!(other, hashes);
}

// ---- save and restore -----------------------------------------------------------------------

const PROFILE: &str = "synthetic";

fn info() -> SaveInfo {
    SaveInfo {
        profile: PROFILE.into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    }
}

fn save_bytes(w: &World) -> Vec<u8> {
    save_world(w, &info())
        .expect("saves")
        .to_bytes()
        .expect("writes")
}

fn restore(bytes: &[u8], m: &TestModule) -> World {
    restore_as(GameId::K1, bytes, m)
}

fn restore_as(game: GameId, bytes: &[u8], m: &TestModule) -> World {
    let save = NativeSave::parse(bytes).expect("parses");
    let mut manager: ResourceManager = m.manager();
    manager.set_game_for_test(game);
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: PROFILE,
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}

#[test]
fn a_save_in_the_middle_of_a_match_resumes_exactly() {
    let m = module(request(0, 100, 500));
    let side = vec![plus(1), plus(2), minus(2), flip(3), plus(4)];
    let policy_step = |w: &mut World, n: u64| {
        let cmds: Vec<_> = view(w)
            .and_then(|x| simple_policy(&x))
            .map(|c| vec![cmd(1_000 + n, c)])
            .unwrap_or_default();
        w.step(&cmds)
    };
    let mut world = load(&m);
    world.force_pazaak_side_deck(Some(side));
    let end = 1_500_u64;
    let mut hashes = BTreeMap::new();
    let mut at: BTreeMap<u64, World> = BTreeMap::new();
    let saves = [0_u64, 1, 2, 3, 30, 47, 48, 90, 200, 400, 700];
    for t in 1..=end {
        if saves.contains(&(t - 1)) {
            at.insert(t - 1, world.clone());
        }
        let (events, snapshot) = policy_step(&mut world, t);
        hashes.insert(t, determinism_hash(&events, &snapshot).expect("hash"));
    }
    assert!(world.pazaak().last_result() <= 1);
    let mut mid_match = 0;
    for (n, saved) in at {
        if saved.pazaak_open() {
            mid_match += 1;
        }
        let bytes = save_bytes(&saved);
        let mut restored = restore(&bytes, &m);
        assert_eq!(restored.tick().0, n);
        assert_eq!(restored.pazaak_open(), saved.pazaak_open());
        assert_eq!(restored.pazaak(), saved.pazaak());
        assert_eq!(view(&restored), view(&saved));
        assert_eq!(restored.control().context(), saved.control().context());
        // The restore re-encodes to the very payload it read.
        assert_eq!(
            without_debug(&save_bytes(&restored)),
            without_debug(&bytes),
            "save at {n}"
        );
        for t in n + 1..=end {
            let (events, snapshot) = policy_step(&mut restored, t);
            assert_eq!(
                Some(&determinism_hash(&events, &snapshot).expect("hash")),
                hashes.get(&t),
                "save at {n}, tick {t}"
            );
        }
    }
    assert!(
        mid_match >= 5,
        "the saves were made in the middle of a match"
    );
}

#[test]
fn a_world_that_never_met_pazaak_saves_no_pazaak_state() {
    let m = module(vec![]);
    let mut w = load(&m);
    run(&mut w, 5);
    assert!(w.pazaak().is_default());
    let bytes = NativeSave::parse(&save_bytes(&w)).expect("parses").payload;
    let needle = b"last_result";
    assert!(
        !bytes.windows(needle.len()).any(|x| x == needle),
        "a default world's payload holds no pazaak field"
    );
    let m = module(request(9, 0, 0));
    let mut w = load(&m);
    run(&mut w, 5);
    let bytes = NativeSave::parse(&save_bytes(&w)).expect("parses").payload;
    assert!(
        bytes.windows(needle.len()).any(|x| x == needle),
        "a world in a match saves its state"
    );
}

#[test]
fn the_end_script_is_run_from_the_pazaak_source() {
    let m = module(request(9, 0, 0));
    let mut w = load(&m);
    run(&mut w, 2);
    let (events, _) = w.step(&[cmd(1, CoreCommand::PazaakQuit)]);
    assert!(
        events.iter().any(|e| matches!(
            e,
            CoreEvent::ScriptRan {
                source: ScriptSource::Pazaak,
                ..
            }
        )),
        "{events:?}"
    );
}

// ---- KotOR II's cards and rules (amendment 4) ---------------------------------------------

/// `pazaakdecks.2da` with one row per entry, each ten times that cell.
fn decks_of(cells: &[&str]) -> Vec<u8> {
    let mut t = TwoDa::new((0..10).map(|i| format!("card{i}")).collect());
    for c in cells {
        t.push_row(vec![Some((*c).to_owned()); 10]);
    }
    t.to_binary().expect("2da")
}

fn load_as(game: GameId, m: &TestModule) -> World {
    let mut manager = m.manager();
    manager.set_game_for_test(game);
    cotoroid_core::load_module_with(
        &manager,
        cotoroid_core::synthetic::SYNTHETIC_MODULE,
        0,
        &cotoroid_core::LoadOptions {
            scripts: ScriptConfig {
                mode: ScriptMode::Strict,
                ..ScriptConfig::default()
            },
        },
    )
    .expect("loads")
    .world
}

/// [`open`] in `game`, for a free match against row `deck` of `cells`.
fn open_as(game: GameId, cells: &[&str], deck: i32, side: Vec<PazaakCard>, faces: &[u32]) -> World {
    let mut m = module(request(deck, 0, 0));
    m.file("pazaakdecks.2da", decks_of(cells));
    let mut w = load_as(game, &m);
    w.force_pazaak_side_deck(Some(side));
    w.force_pazaak_draws(faces.iter().copied());
    run(&mut w, 2);
    assert_eq!(
        send(&mut w, 899, CoreCommand::PazaakWager { amount: 0 }).1,
        None
    );
    w
}

fn lay(hand_index: u8, minus: bool, two: bool) -> CoreCommand {
    CoreCommand::PazaakPlayCard {
        hand_index,
        minus,
        two,
    }
}

/// The table of the player as the values its cards count.
fn values(w: &World) -> Vec<i8> {
    v(w).player.cards.iter().map(|c| c.value).collect()
}

/// Steps until a set has ended, or fails.
fn until_set_end(w: &mut World, events: &mut Vec<CoreEvent>) {
    for _ in 0..3_000 {
        if !set_ends(events).is_empty() {
            return;
        }
        events.extend(w.step(&[]).0);
    }
    panic!("no set ended");
}

#[test]
fn the_player_plays_each_special_card_with_the_sign_and_size_chosen() {
    let side = [
        PazaakCardKind::Variable,
        PazaakCardKind::FlipTwoFour,
        PazaakCardKind::Double,
        PazaakCardKind::Tiebreaker,
    ]
    .map(special_card);
    // Four faces deal the hand in order, then the player draws 4, 3, 5, 3 and
    // the opponent 1 each time.
    let faces = [1, 1, 1, 1, 4, 1, 3, 1, 5, 1, 3, 1];
    let mut w = open_as(GameId::K2, &["+1"], 9, side.to_vec(), &faces);
    assert_eq!(v(&w).hand.len(), 4);
    let mut ev = Vec::new();
    let mut turn = |w: &mut World, body: CoreCommand| {
        to_player_turn(w, &mut ev);
        assert_eq!(send(w, 1, body).1, None);
        let table = values(w);
        send(w, 2, end_turn());
        table
    };
    assert_eq!(turn(&mut w, lay(0, true, true)), [4, -2]);
    // The 4 turns, the minus 2 and the 3 stay, the card itself counts 0.
    assert_eq!(turn(&mut w, lay(1, false, false)), [-4, -2, 3, 0]);
    assert_eq!(turn(&mut w, lay(2, false, false)), [-4, -2, 3, 0, 5, 5]);
    let table = turn(&mut w, lay(3, true, false));
    assert_eq!(table, [-4, -2, 3, 0, 5, 5, 3, -1]);
}

#[test]
fn nine_cards_win_the_set_once_both_stand_in_the_second_game() {
    // Ones all round: the player's ninth card comes first, and the opponent
    // plays on to its own, which leaves equal totals.
    for game in [GameId::K2, GameId::K1] {
        let mut w = open_as(game, &["+1"], 9, vec![], &[1; 18]);
        let mut events = play(&mut w, &vec![end_turn(); 8]);
        until_set_end(&mut w, &mut events);
        let tie = (PazaakSetOutcome::Tie, PazaakSetReason::Equal, 0, 0);
        assert_eq!(set_ends(&events), [tie], "{game:?}");
    }
    // The opponent stands on 20 and the player fills its table with ones.
    for (game, want) in [
        (
            GameId::K2,
            (PazaakSetOutcome::Player, PazaakSetReason::NineCards, 1, 0),
        ),
        (
            GameId::K1,
            (PazaakSetOutcome::Opponent, PazaakSetReason::Higher, 0, 1),
        ),
    ] {
        let faces = [1, 10, 1, 10, 1, 1, 1, 1, 1, 1, 1];
        let mut w = open_as(game, &["+1"], 9, vec![], &faces);
        let mut events = play(&mut w, &vec![end_turn(); 8]);
        until_set_end(&mut w, &mut events);
        assert_eq!(set_ends(&events), [want], "{game:?}");
    }
    // The player stands on 19 and the opponent fills its table with ones.
    let faces = [10, 1, 9, 1, 1, 1, 1, 1, 1, 1, 1];
    for (game, want) in [
        (
            GameId::K2,
            (PazaakSetOutcome::Opponent, PazaakSetReason::NineCards, 0, 1),
        ),
        (
            GameId::K1,
            (PazaakSetOutcome::Player, PazaakSetReason::Higher, 1, 0),
        ),
    ] {
        let mut w = open_as(game, &["+1"], 9, vec![], &faces);
        let mut events = play(&mut w, &[end_turn(), stand()]);
        until_set_end(&mut w, &mut events);
        assert_eq!(set_ends(&events), [want], "{game:?}");
    }
}

#[test]
fn a_tiebreaker_on_one_table_alone_wins_equal_totals() {
    let breaker = special_card(PazaakCardKind::Tiebreaker);
    // The player makes 19 with its card, the opponent draws to 19.
    let set = |card: PazaakCard| {
        let mut w = open_as(GameId::K2, &["+1"], 9, vec![card], &[1, 10, 10, 8, 9]);
        let moves = [end_turn(), lay(0, false, false), stand()];
        let mut events = play(&mut w, &moves);
        until_set_end(&mut w, &mut events);
        set_ends(&events)
    };
    assert_eq!(
        set(breaker),
        [(PazaakSetOutcome::Player, PazaakSetReason::Tiebreaker, 1, 0)]
    );
    assert_eq!(
        set(plus(1)),
        [(PazaakSetOutcome::Tie, PazaakSetReason::Equal, 0, 0)]
    );
    // The opponent lifts its 18 to the player's 19 with its own.
    let faces = [1, 1, 1, 1, 10, 10, 9, 8];
    let mut w = open_as(GameId::K2, &["TT"], 0, vec![], &faces);
    let mut events = play(&mut w, &[end_turn(), stand()]);
    until_set_end(&mut w, &mut events);
    assert_eq!(
        set_ends(&events),
        [(
            PazaakSetOutcome::Opponent,
            PazaakSetReason::Tiebreaker,
            0,
            1
        )]
    );
    // Both have one: a tie.
    let faces = [1, 1, 1, 1, 1, 10, 10, 8, 8];
    let mut w = open_as(GameId::K2, &["TT"], 0, vec![breaker], &faces);
    let moves = [end_turn(), lay(0, false, false), stand()];
    let mut events = play(&mut w, &moves);
    until_set_end(&mut w, &mut events);
    assert_eq!(
        set_ends(&events),
        [(PazaakSetOutcome::Tie, PazaakSetReason::Equal, 0, 0)]
    );
}

#[test]
fn the_player_stands_by_itself_when_ahead_of_a_standing_opponent_in_the_second_game() {
    let higher = (PazaakSetOutcome::Player, PazaakSetReason::Higher, 1, 0);
    // The opponent stands on 18; the player's third draw makes 19.
    let drawn = [5, 10, 5, 8, 9];
    let mut w = open_as(GameId::K2, &["+1"], 9, vec![], &drawn);
    let mut events = play(&mut w, &[end_turn(), end_turn()]);
    until_set_end(&mut w, &mut events);
    assert_eq!(set_ends(&events), [higher]);
    let mut w = open_as(GameId::K1, &["+1"], 9, vec![], &drawn);
    let mut events = play(&mut w, &[end_turn(), end_turn()]);
    to_player_turn(&mut w, &mut events);
    assert_eq!(
        (v(&w).stage, v(&w).player.total),
        (PazaakStage::PlayerTurn, 19)
    );
    // Level with the opponent the player keeps the turn, and a card that goes
    // ahead stands.
    let mut w = open_as(GameId::K2, &["+1"], 9, vec![plus(1)], &[1, 5, 10, 5, 8, 8]);
    let mut events = play(&mut w, &[end_turn(), end_turn()]);
    to_player_turn(&mut w, &mut events);
    assert_eq!(
        (v(&w).stage, v(&w).player.total),
        (PazaakStage::PlayerTurn, 18)
    );
    events.extend(send(&mut w, 1, lay(0, false, false)).0);
    assert_eq!(set_ends(&events), [higher]);
}

#[test]
fn a_negative_deck_selector_picks_any_row_in_the_second_game() {
    let cells = ["+1", "+2", "+3", "+4", "+5", "+6"];
    for (game, row) in [(GameId::K2, 5), (GameId::K1, 3)] {
        // The highest face of the roll is the last row it can pick.
        let w = open_as(game, &cells, -1, vec![], &[99]);
        assert_eq!(v(&w).opponent_deck, row, "{game:?}");
    }
}

#[test]
fn a_tutorial_match_of_the_second_game_asks_before_a_card_on_a_low_total() {
    for (game, tutorial, want) in [
        (GameId::K2, 1, Some(13)),
        (GameId::K2, 0, None),
        (GameId::K1, 1, None),
    ] {
        let m = module(vec![d(
            "PlayPazaak",
            vec![E::I(0), s(END_SCRIPT), E::I(0), E::I(tutorial), E::SelfObj],
        )]);
        let mut w = load_as(game, &m);
        run(&mut w, 2);
        assert_eq!(v(&w).card_warning_below, want, "{game:?} {tutorial}");
    }
}

#[test]
fn the_special_card_items_join_the_side_deck_in_the_second_game_only() {
    // Cards 19 to 23, and three items of the card row that are no card.
    let tags = [
        ("pz_s19", "card_019"),
        ("pz_s20", "card_020"),
        ("pz_s21", "card_021"),
        ("pz_s22", "card_022"),
        ("pz_s23", "card_023"),
        ("pz_x1", "card_024"),
        ("pz_x2", "card"),
        ("pz_x3", "card_99999999999999999999"),
    ];
    let pc = || call("GetFirstPC", vec![]);
    let mut body: Vec<St> = tags
        .iter()
        .map(|(tpl, _)| d("CreateItemOnObject", vec![s(tpl), pc(), E::I(1)]))
        .collect();
    body.push(d("CreateItemOnObject", vec![s("pz_c1"), pc(), E::I(1)]));
    body.extend(request(0, 0, 0));
    let mut m = card_module(body);
    for (name, tag) in tags {
        let mut g = Gff::new(FileType(*b"UTI "));
        g.root
            .push("TemplateResRef", Value::ResRef(ResRef::new(name)));
        g.root.push("BaseItem", Value::Int(0));
        g.root.push("Tag", Value::ExoString(tag.to_owned()));
        m.file(&format!("{name}.uti"), g.to_bytes().expect("uti"));
    }
    let deck: Vec<PazaakCard> = [
        PazaakCardKind::Tiebreaker,
        PazaakCardKind::Double,
        PazaakCardKind::FlipTwoFour,
        PazaakCardKind::FlipThreeSix,
        PazaakCardKind::Variable,
    ]
    .map(special_card)
    .to_vec();
    let mut w = load_as(GameId::K2, &m);
    run(&mut w, 2);
    let mut held = w.pazaak_cards_held();
    held.sort();
    let mut want = deck.clone();
    want.push(plus(1));
    want.sort();
    assert_eq!(held, want);
    assert_eq!(refusal_of(&mut w, 1, side_deck(Some(deck.clone()))), None);
    assert_eq!(w.pazaak().side_deck(), Some(&deck[..]));
    let twice = vec![deck[0], deck[0]];
    assert_eq!(
        refusal_of(&mut w, 2, side_deck(Some(twice))),
        Some(PazaakRefusal::CardNotHeld)
    );
    // In the first game the same items are no cards.
    let mut w = load_as(GameId::K1, &m);
    run(&mut w, 2);
    assert_eq!(w.pazaak_cards_held(), [plus(1)]);
    assert_eq!(
        refusal_of(&mut w, 1, side_deck(Some(deck))),
        Some(PazaakRefusal::CardNotHeld)
    );
}

#[test]
fn a_match_with_special_cards_plays_out_and_a_save_in_the_middle_resumes_it() {
    let mut m = module(request(0, 0, 0));
    let mut t = TwoDa::new((0..10).map(|i| format!("card{i}")).collect());
    let row = ["TT", "$$", "F1", "F2", "VV", "TT", "$$", "F1", "F2", "VV"];
    t.push_row(row.iter().map(|c| Some((*c).to_owned())).collect());
    m.file("pazaakdecks.2da", t.to_binary().expect("2da"));
    let mut w = load_as(GameId::K2, &m);
    let side = [
        PazaakCardKind::Tiebreaker,
        PazaakCardKind::Double,
        PazaakCardKind::FlipTwoFour,
        PazaakCardKind::FlipThreeSix,
        PazaakCardKind::Variable,
    ]
    .map(special_card);
    w.force_pazaak_side_deck(Some(side.to_vec()));
    let step = |w: &mut World, n: u64| {
        let cmds: Vec<_> = view(w)
            .and_then(|x| simple_policy(&x))
            .map(|c| vec![cmd(1_000 + n, c)])
            .unwrap_or_default();
        w.step(&cmds)
    };
    let mut restored: Option<World> = None;
    let mut specials = 0;
    for n in 0..30_000_u64 {
        let (events, snapshot) = step(&mut w, n);
        if let Some(r) = restored.as_mut() {
            let (e, s) = step(r, n);
            assert_eq!(
                determinism_hash(&e, &s).expect("hash"),
                determinism_hash(&events, &snapshot).expect("hash")
            );
        }
        let played = events
            .iter()
            .any(|e| matches!(e, CoreEvent::PazaakCardPlayed { .. }));
        specials += u32::from(played);
        if played && restored.is_none() && w.pazaak_open() {
            let bytes = save_bytes(&w);
            let r = restore_as(GameId::K2, &bytes, &m);
            assert_eq!(r.pazaak(), w.pazaak());
            assert_eq!(view(&r), view(&w));
            assert_eq!(without_debug(&save_bytes(&r)), without_debug(&bytes));
            restored = Some(r);
        }
        if !w.pazaak().stats().ended.is_empty() {
            break;
        }
    }
    assert!(
        restored.is_some() && specials > 1,
        "{specials} cards played"
    );
    assert_eq!(w.pazaak().stats().ended.values().sum::<u64>(), 1);
    assert!(!w.pazaak_open());
}

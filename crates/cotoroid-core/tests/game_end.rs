// SPDX-License-Identifier: GPL-3.0-or-later

//! How the game ends (ADR-0050): `EndGame` after a script started the credit
//! sequence is the campaign's end; any other `EndGame` is a loss. Synthetic
//! scripts only: nothing here comes from game content, and nothing in the
//! engine names a module, script or global of the game.

use crate::combat_common;
use crate::scripts_common;

use cotoroid_core::World;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{CoreEvent, GameEndKind};

use combat_common::*;
use scripts_common::{E, St, TestModule, act, d, s};

fn with_load(body: Vec<St>) -> TestModule {
    let mut m = module();
    let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
    cat.push_row(vec![Some("n0".into()), Some("Number".into())]);
    m.file("globalcat.2da", cat.to_binary().expect("2da"));
    m.script("syn_load", body);
    m.on_module_load("syn_load");
    m
}

fn run(body: Vec<St>, ticks: u64) -> (World, Vec<CoreEvent>) {
    let mut world = load(&with_load(body), 0);
    let events = idle(&mut world, ticks);
    (world, events)
}

fn ended(events: &[CoreEvent]) -> Vec<(bool, GameEndKind)> {
    events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::GameEnded { show_gui, kind, .. } => Some((*show_gui, *kind)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_end_game_with_no_credit_sequence_is_a_loss_whatever_it_is_passed() {
    for arg in [0, 1] {
        let (world, events) = run(vec![d("EndGame", vec![E::I(arg)])], 3);
        assert_eq!(
            ended(&events),
            vec![(arg != 0, GameEndKind::Over)],
            "EndGame({arg})"
        );
        assert!(world.game_ended().is_some());
        assert_eq!(world.game_end_kind(), Some(GameEndKind::Over));
        assert_eq!(world.credits_started(), None);
    }
}

#[test]
fn an_end_game_after_the_credit_sequence_started_is_the_campaigns_end() {
    // The argument is no part of the answer: the ending passes 0, a loss
    // passes 0 or 1 in the content, so both are tried after the credits.
    for arg in [0, 1] {
        let (world, events) = run(
            vec![
                d("StartCreditSequence", vec![E::I(0)]),
                d("EndGame", vec![E::I(arg)]),
            ],
            3,
        );
        assert_eq!(
            ended(&events),
            vec![(arg != 0, GameEndKind::Credits)],
            "EndGame({arg})"
        );
        assert_eq!(world.game_end_kind(), Some(GameEndKind::Credits));
        assert!(world.credits_started().is_some());
    }
}

#[test]
fn the_end_may_come_later_than_the_credit_sequence_and_is_told_once() {
    // As the content does it: the credits start, a later run sees the end.
    let (world, events) = run(
        vec![
            d("StartCreditSequence", vec![E::I(1)]),
            d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    act(vec![
                        d("EndGame", vec![E::I(0)]),
                        d("EndGame", vec![E::I(1)]),
                    ]),
                ],
            ),
        ],
        120,
    );
    assert_eq!(ended(&events), vec![(false, GameEndKind::Credits)]);
    let started = world.credits_started().expect("started").0;
    let at = world.game_ended().expect("ended").0;
    assert!(at > started, "the credits started at {started}, ended {at}");
}

#[test]
fn a_credit_sequence_alone_does_not_end_the_game() {
    let (world, events) = run(vec![d("StartCreditSequence", vec![E::I(1)])], 120);
    assert!(ended(&events).is_empty());
    assert_eq!(world.game_ended(), None);
    assert_eq!(world.game_end_kind(), None);
    assert!(world.credits_started().is_some());
}

/// (ADR-0050 amendment 1) No script of KotOR II starts a credit sequence: its
/// credits are a film, and `EndGame(0)` asks for no end-game screen.
#[test]
fn where_the_credits_are_a_film_an_end_without_the_screen_is_the_campaigns_end() {
    for (arg, kind) in [(0, GameEndKind::Credits), (1, GameEndKind::Over)] {
        let mut world = load(&with_load(vec![d("EndGame", vec![E::I(arg)])]), 0);
        world.set_game_for_test(cotoroid_resources::GameId::K2);
        let events = idle(&mut world, 3);
        assert_eq!(ended(&events), vec![(arg != 0, kind)], "EndGame({arg})");
        assert_eq!(world.game_end_kind(), Some(kind));
        assert_eq!(world.credits_started(), None);
    }
}

#[test]
fn a_game_that_goes_on_has_no_end_kind() {
    let (world, events) = run(vec![d("SetGlobalNumber", vec![s("n0"), E::I(1)])], 3);
    assert!(ended(&events).is_empty());
    assert_eq!(world.game_end_kind(), None);
    assert_eq!(world.credits_started(), None);
}

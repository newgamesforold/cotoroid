// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Stealth state across a module transition: an
//! observer countdown of a module left is frozen with its clock, like the
//! module's effects (`effects_transitions.rs`), and resumes with the time it
//! had left. Only the kept module's own state is covered; whether the
//! player's stealth survives a change is research question STEALTH 1. No
//! game content.

use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::stealth::DETECTION_COUNTDOWN_TICKS;
use cotoroid_protocol::EntityId;

use transition_common::*;

fn creature() -> EntityId {
    EntityId::new(scripts_common::h::CREATURE, 0)
}

#[test]
fn a_kept_modules_countdown_is_frozen_while_the_player_is_away() {
    let a = module_a();
    let b = module_b();
    let mut w = world_with_player(&a, &b);
    run(&mut w, 10);
    w.test_arm_stealth_countdown(creature());
    let left_with = w.test_stealth_countdown_ends(creature()).expect("armed");
    assert_eq!(left_with, w.tick().0 + DETECTION_COUNTDOWN_TICKS);
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    // Away for longer than the countdown.
    run(&mut w, DETECTION_COUNTDOWN_TICKS + 100);
    let away = w.tick().0;
    w.force_transition(MOD_A, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert!(
        !w.stealth_countdowns_empty(),
        "the countdown must not run out while the module was not running"
    );
    let ends = w.test_stealth_countdown_ends(creature()).expect("running");
    assert!(ends > w.tick().0, "{ends} after {}", w.tick().0);
    // It resumes with most of the time it had left (A ran a few ticks after
    // the sighting and before the change).
    assert!(ends - w.tick().0 > DETECTION_COUNTDOWN_TICKS / 2);
    assert!(away > left_with, "the module was away past the old end");
}

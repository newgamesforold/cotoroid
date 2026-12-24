// SPDX-License-Identifier: GPL-3.0-or-later

//! A creature that turns hostile while its target is already in view is told
//! about the target again, and the nearest-enemy
//! search leaves corpses out. The perception phase reports
//! only changes of what is seen, and the generic combat AI starts a fight
//! only from the perception, attacked and damaged hooks, so without the
//! re-announcement a "friendly" group that is turned hostile by a script
//! never engages. Synthetic content only.

use crate::perception_common;
use crate::scripts_common;

use cotoroid_core::perception::PerceptionKind;
use cotoroid_core::perception::RENOTICE_DELAY_TICKS;
use cotoroid_core::perception::renotice_due;
use cotoroid_protocol::ScriptObject;

use perception_common::*;
use scripts_common::{E, act, call, d};

/// One second of ticks. The perception pass runs every 12 ticks now,
/// so the script delays and run lengths below are written
/// in seconds, not in passes.
const SECOND: u64 = 60;

/// `SYN_C2` (faction 2, friendly to the player) with an `OnPerception`
/// script, and a module-load script that runs `change` two seconds in.
fn module_with(change: Vec<scripts_common::St>) -> scripts_common::TestModule {
    let mut m = module();
    add_creature(&mut m, "syn_c2", "SYN_C2", (1.5, 3.5, 0.0), 2, None);
    notice_script(&mut m, "syn_notice", &["syn_c2.utc"]);
    m.script(
        "t_flip",
        vec![d("DelayCommand", vec![E::F(2.0), act(change)])],
    );
    m.on_module_load("t_flip");
    m
}

fn change_faction(tag: &str, faction: i32) -> scripts_common::St {
    d("ChangeToStandardFaction", vec![obj(tag), E::I(faction)])
}

/// `(tick, caller)` runs of `OnPerception` for `id`, after tick `from`.
fn runs_after(
    events: &[cotoroid_protocol::CoreEvent],
    id: cotoroid_protocol::EntityId,
    from: u64,
) -> usize {
    notice_runs(events)
        .into_iter()
        .filter(|(t, c)| *c == id && *t > from)
        .count()
}

#[test]
fn turning_hostile_in_view_of_the_target_raises_a_seen_event_again() {
    let mut loaded = load(&module_with(vec![change_faction("SYN_C2", 1)]));
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    // It saw the player from the first pass on and held it friendly.
    assert!(loaded.world.object_seen(c2, PLAYER));
    let before: Vec<_> = trace(&loaded.world)
        .into_iter()
        .filter(|(t, o, x, k)| *o == c2 && *x == PLAYER && *k == "seen" && *t <= 2 * SECOND)
        .collect();
    assert_eq!(before.len(), 1, "one Seen from the first pass");
    // The flip at tick 120 queued one more Seen for the same pair.
    let after: Vec<_> = trace(&loaded.world)
        .into_iter()
        .filter(|(t, o, x, k)| *o == c2 && *x == PLAYER && *k == "seen" && *t > 2 * SECOND - 1)
        .collect();
    assert_eq!(after.len(), 1, "re-announced once: {after:?}");
    // The flip runs a tick or so after the 2 s mark.
    assert!(
        (4 * SECOND..=4 * SECOND + 2).contains(&after[0].0),
        "two seconds after the flip (ADR-0024 amendment 5): {after:?}"
    );
    // The hook ran for it, with the player as the perceived object.
    assert_eq!(runs_after(&events, c2, 2 * SECOND - 1), 1);
    let p = loaded.world.perceiver(c2).expect("perceiver");
    let last = p.last.expect("a last event");
    assert_eq!(last.kind, PerceptionKind::Seen);
    assert_eq!(last.object, ScriptObject::Entity(PLAYER));
    assert!(local_flag(&loaded.world, c2, flags::PERCEIVED_PC));
}

#[test]
fn a_change_that_does_not_make_the_target_hostile_raises_nothing() {
    // Faction 3 feels neutral to the player: not hostile.
    let mut loaded = load(&module_with(vec![change_faction("SYN_C2", 3)]));
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    assert_eq!(runs_after(&events, c2, 2 * SECOND - 1), 0);
    // And a creature that was already hostile is not told again.
    let mut m = module_with(vec![change_faction("SYN_C2", 1)]);
    set_creature(
        &mut m,
        "syn_c2",
        "FactionID",
        cotoroid_formats::gff::Value::Word(1),
    );
    let mut loaded = load(&m);
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    assert_eq!(
        runs_after(&events, c2, 2 * SECOND - 1),
        0,
        "already hostile"
    );
}

#[test]
fn adjusting_a_reputation_down_to_hostile_raises_a_seen_event_again() {
    // AdjustReputation(PC, SYN_C2, -100): how faction 2 feels about the
    // player drops from 100 to 0.
    let adjust = d("AdjustReputation", vec![pc(), obj("SYN_C2"), E::I(-100)]);
    let mut loaded = load(&module_with(vec![adjust]));
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    assert_eq!(runs_after(&events, c2, 2 * SECOND - 1), 1);
}

#[test]
fn the_dead_are_not_told_again() {
    // The only creature SYN_C2 sees that the flip would make hostile is
    // dead: nothing is raised for it. Faction 1 feels hostile to faction 2
    // and the other way round; a dead SYN_C3 (faction 1) in view of SYN_C2
    // is skipped, the living player is not.
    let mut m = module_with(vec![change_faction("SYN_C2", 1)]);
    add_creature(&mut m, "syn_c3", "SYN_C3", (2.5, 3.5, 0.0), 2, None);
    set_creature(
        &mut m,
        "syn_c3",
        "MaxHitPoints",
        cotoroid_formats::gff::Value::Short(10),
    );
    set_creature(
        &mut m,
        "syn_c3",
        "CurrentHitPoints",
        cotoroid_formats::gff::Value::Short(0),
    );
    let mut loaded = load(&m);
    let (c2, c3) = (
        by_tag(&loaded.world, "SYN_C2"),
        by_tag(&loaded.world, "SYN_C3"),
    );
    run(&mut loaded.world, 6 * SECOND);
    assert!(loaded.world.object_seen(c2, c3), "the corpse is in view");
    let again: Vec<_> = trace(&loaded.world)
        .into_iter()
        .filter(|(t, o, _, k)| *o == c2 && *k == "seen" && *t > 2 * SECOND - 1)
        .collect();
    assert_eq!(again.len(), 1, "only the player: {again:?}");
    assert_eq!(again[0].2, PLAYER);
}

#[test]
fn only_targets_in_view_are_announced_when_the_observer_turns_hostile() {
    // SYN_C2 turns to faction 3, which feels hostile to faction 2. SYN_C5
    // (faction 2) stands in the open and is announced; SYN_C4 (faction 2)
    // stands behind the wall, out of SYN_C2's sight, and is not.
    let mut m = module_with(vec![change_faction("SYN_C2", 3)]);
    add_creature(&mut m, "syn_c4", "SYN_C4", (5.5, 1.5, 0.0), 2, None);
    add_creature(&mut m, "syn_c5", "SYN_C5", (2.5, 3.5, 0.0), 2, None);
    let mut loaded = load(&m);
    let (c2, c4, c5) = (
        by_tag(&loaded.world, "SYN_C2"),
        by_tag(&loaded.world, "SYN_C4"),
        by_tag(&loaded.world, "SYN_C5"),
    );
    run(&mut loaded.world, 6 * SECOND);
    assert!(loaded.world.object_seen(c2, c5));
    assert!(!loaded.world.object_seen(c2, c4));
    let again: Vec<_> = trace(&loaded.world)
        .into_iter()
        .filter(|(t, o, _, k)| *o == c2 && *k == "seen" && *t > 2 * SECOND - 1)
        .collect();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].2, c5);
}

#[test]
fn the_announcement_comes_two_seconds_after_the_change() {
    // Whatever the phase of the change in the pass cycle (ADR-0024
    // amendment 5).
    for now in 0..(3 * SECOND) {
        assert_eq!(renotice_due(now), now + RENOTICE_DELAY_TICKS);
    }
    assert_eq!(RENOTICE_DELAY_TICKS, 120, "two seconds");
    assert_eq!(renotice_due(120), 240);
    assert_eq!(renotice_due(179), 299);
}

#[test]
fn nothing_is_announced_in_the_first_second_after_the_change() {
    let mut loaded = load(&module_with(vec![change_faction("SYN_C2", 1)]));
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    let ticks: Vec<u64> = notice_runs(&events)
        .into_iter()
        .filter(|(t, c)| *c == c2 && *t > 2 * SECOND - 1)
        .map(|(t, _)| t)
        .collect();
    assert_eq!(ticks.len(), 1, "{ticks:?}");
    assert!(
        ticks[0] > 3 * SECOND && ticks[0] <= 4 * SECOND + 1,
        "{ticks:?}: not before a full second has passed"
    );
}

#[test]
fn an_order_given_within_a_second_of_the_change_is_heard_before_the_announcement() {
    // The staging idiom of the content: flip the sides now, give the order
    // one second later. The creature must already hold the order when the
    // announcement reaches its OnPerception script, so the generic AI sees
    // it engaged and leaves the order alone (the street scene
    // of `tar_m02aa`).
    let mut m = module();
    add_creature(&mut m, "syn_c2", "SYN_C2", (1.5, 3.5, 0.0), 2, None);
    // OnPerception: record whether the creature has an attack target.
    m.script(
        "syn_notice",
        vec![d(
            "SetLocalBoolean",
            vec![
                E::SelfObj,
                E::I(30),
                call(
                    "GetIsObjectValid",
                    vec![call("GetAttemptedAttackTarget", vec![])],
                ),
            ],
        )],
    );
    m.hook("syn_c2.utc", "ScriptOnNotice", "syn_notice");
    let order = d(
        "AssignCommand",
        vec![
            obj("SYN_C2"),
            act(vec![d("ActionAttack", vec![pc(), E::I(0)])]),
        ],
    );
    m.script(
        "t_flip",
        vec![d(
            "DelayCommand",
            vec![
                E::F(2.0),
                act(vec![
                    change_faction("SYN_C2", 1),
                    d("DelayCommand", vec![E::F(1.0), act(vec![order])]),
                ]),
            ],
        )],
    );
    m.on_module_load("t_flip");
    let mut loaded = load(&m);
    let c2 = by_tag(&loaded.world, "SYN_C2");
    let events = run(&mut loaded.world, 6 * SECOND);
    assert!(runs_after(&events, c2, 2 * SECOND - 1) >= 1);
    assert!(
        local_flag(&loaded.world, c2, 30),
        "the order was queued before the announcement ran"
    );
}

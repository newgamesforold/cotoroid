// SPDX-License-Identifier: GPL-3.0-or-later

//! Effects across a module transition (ADR-0026 decision 2, ADR-0023): the
//! player's effects travel with the player and keep their expiry ticks; the
//! effects of a module left keep their deadline on the run's clock and
//! end on the first pass back when it ran out meanwhile. No game content.

use crate::scripts_common;
use crate::transition_common;

use cotoroid_core::EffectKind;
use cotoroid_protocol::{CoreEvent, EffectDuration, EffectEnd, EntityId};

use transition_common::*;

fn creature() -> EntityId {
    EntityId::new(scripts_common::h::CREATURE, 0)
}

#[test]
fn the_players_effects_travel_and_the_module_left_keeps_its_own_on_the_run_clock() {
    let a = module_a();
    let b = module_b();
    let mut w = world_with_player(&a, &b);
    run(&mut w, 10);
    let strength = EffectKind::AbilityIncrease {
        ability: 0,
        amount: 2,
    };
    w.test_apply_effect(player(), strength, EffectDuration::Permanent, 0, None)
        .expect("kept");
    w.test_apply_effect(player(), strength, EffectDuration::Temporary, 100, None)
        .expect("kept");
    let attack = EffectKind::AttackIncrease {
        amount: 1,
        modifier_type: 0,
    };
    w.test_apply_effect(creature(), attack, EffectDuration::Temporary, 50, None)
        .expect("kept");
    w.force_transition(MOD_B, "");
    run(&mut w, 1);
    assert_eq!(w.module_name(), Some(MOD_B));
    let carried: Vec<Option<u64>> = w.effects_of(player()).iter().map(|e| e.expires).collect();
    assert_eq!(carried, vec![None, Some(110)]);
    assert_eq!(
        w.derived(player()).expect("sheet").values.abilities.str,
        18 + 4
    );
    let events = run(&mut w, 150);
    let expired: Vec<u64> = events
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick,
                reason: EffectEnd::Expired,
                ..
            } => Some(tick.0),
            _ => None,
        })
        .collect();
    assert_eq!(expired, vec![110], "only the player's, in B");
    // Back to A: the creature's effect ran out while the player was away
    // (it was due at tick 60), so it ends on the first pass back;
    // the player's own came back.
    w.force_transition(MOD_A, "");
    let back = run(&mut w, 2);
    assert_eq!(w.module_name(), Some(MOD_A));
    assert!(w.effects_of(creature()).is_empty(), "ran out while away");
    assert!(back.iter().any(|e| matches!(
        e,
        CoreEvent::EffectRemoved {
            reason: EffectEnd::Expired,
            ..
        }
    )));
    assert_eq!(
        w.effects_of(player()).len(),
        1,
        "the player's own came back"
    );
}

/// A timed effect of a kept module keeps its deadline on
/// the run's clock: one that ran out while away ends on the first pass back,
/// one still to run ends when it was due, not later by the time away.
#[test]
fn an_effect_that_ran_out_while_away_ends_on_return() {
    let a = module_a();
    let b = module_b();
    let mut w = world_with_player(&a, &b);
    run(&mut w, 10);
    let attack = EffectKind::AttackIncrease {
        amount: 1,
        modifier_type: 0,
    };
    w.test_apply_effect(creature(), attack, EffectDuration::Temporary, 50, None)
        .expect("short");
    w.test_apply_effect(creature(), attack, EffectDuration::Temporary, 600, None)
        .expect("long");
    let long_due = w
        .effects_of(creature())
        .iter()
        .filter_map(|e| e.expires)
        .max()
        .expect("timed");
    w.force_transition(MOD_B, "");
    run(&mut w, 150);
    w.force_transition(MOD_A, "");
    let back = run(&mut w, 2);
    assert_eq!(w.module_name(), Some(MOD_A));
    let left = w.effects_of(creature());
    assert_eq!(left.len(), 1, "the short one ended on return");
    assert_eq!(
        left[0].expires,
        Some(long_due),
        "the long one keeps its deadline"
    );
    assert_eq!(
        back.iter()
            .filter(|e| matches!(
                e,
                CoreEvent::EffectRemoved {
                    reason: EffectEnd::Expired,
                    ..
                }
            ))
            .count(),
        1
    );
    let rest = run(&mut w, 600);
    let ended: Vec<u64> = rest
        .iter()
        .filter_map(|e| match e {
            CoreEvent::EffectRemoved {
                tick,
                reason: EffectEnd::Expired,
                ..
            } => Some(tick.0),
            _ => None,
        })
        .collect();
    assert_eq!(ended, vec![long_due], "ends when it was due");
}

/// In KotOR I the main character's poison is gone after
/// an area change, with what is linked to it; nothing else is. In KotOR II it
/// is not known, and it stays.
#[test]
fn the_main_characters_poison_ends_on_an_area_change_in_kotor_one() {
    use cotoroid_resources::GameId;
    for (game, left) in [(GameId::K1, 1), (GameId::K2, 2)] {
        let a = module_a();
        let b = module_b();
        let mut w = world_with_player(&a, &b);
        w.set_game_for_test(game);
        run(&mut w, 10);
        w.test_apply_effect(
            player(),
            EffectKind::AttackIncrease {
                amount: 1,
                modifier_type: 0,
            },
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("kept");
        w.test_apply_effect(
            player(),
            EffectKind::Poison { poison_type: 0 },
            EffectDuration::Permanent,
            0,
            None,
        )
        .expect("poisoned");
        assert_eq!(w.effects_of(player()).len(), 2);
        w.force_transition(MOD_B, "");
        run(&mut w, 1);
        assert_eq!(w.module_name(), Some(MOD_B));
        assert_eq!(w.effects_of(player()).len(), left, "{game:?}");
    }
}

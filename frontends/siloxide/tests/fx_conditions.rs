// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone looks like who is stunned, poisoned or the like.

mod common;
mod fx_stage;

use cotoroid_core::EffectKind;
use cotoroid_core::effects::StateKind;
use cotoroid_protocol::EffectDuration;
use fx_stage::Stage;
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

fn look(name: &str, kinds: &[EffectKind]) -> Checked {
    let mut stage = Stage::new()?;
    let [player, other] = stage.pair();
    for (index, kind) in [player, other].into_iter().zip(kinds.iter().cycle()) {
        let id = stage.id(index);
        let duration = EffectDuration::Temporary;
        stage
            .play_mut()
            .stepper
            .world
            .test_apply_effect(id, *kind, duration, 90, None);
    }
    stage.robot.wait(0.8)?;
    stage.picture(name)?;
    assert_eq!(stage.effects().conditions.count(), 2, "{kinds:?}");
    stage.robot.wait(1.6)?;
    assert_eq!(stage.effects().conditions.count(), 0, "{kinds:?} stays");
    assert_eq!(
        stage.effects().count(),
        [0, 0],
        "{kinds:?} leaves something"
    );
    Ok(())
}

#[test]
fn ice_covers_and_stars_circle() -> Checked {
    look(
        "stasis_confused",
        &[EffectKind::State(StateKind::Paralyze), EffectKind::Confused],
    )
}

#[test]
fn poison_runs_and_threads_hold() -> Checked {
    look(
        "poison_rooted",
        &[EffectKind::Poison { poison_type: 0 }, EffectKind::Entangle],
    )
}

#[test]
fn fear_darkens_and_a_stun_sparks() -> Checked {
    look(
        "fear_stun",
        &[
            EffectKind::State(StateKind::Horrified),
            EffectKind::State(StateKind::Stunned),
        ],
    )
}

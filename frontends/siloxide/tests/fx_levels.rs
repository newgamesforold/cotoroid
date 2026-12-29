// SPDX-License-Identifier: GPL-3.0-or-later
//! How much is shown, by the player's setting, and that nothing holds the game up when it is first needed.

use crate::fx_stage::{Stage, effect, power};
use cotoroid_protocol::{ActionId, CoreEvent, Position, PresentationChange, Tick};
use cotoroid_siloxide::area::tiers::{Level, Tiers};
use siloxide::prelude::*;
use siloxide::world::{Particles3d, Trail3d};

type Checked = Result<(), BoxError>;

fn throw(stage: &mut Stage, name: &str) {
    stage.present(PresentationChange::VisualEffectAtLocation {
        effect: effect(name),
        position: Position {
            x_mm: 3900,
            y_mm: 2700,
            z_mm: 0,
        },
        permanent: false,
        ticks: 0,
        spell: None,
        creator: None,
    });
}

fn push(stage: &mut Stage) {
    let [player, other] = stage.pair();
    let (caster, target) = (stage.id(other), stage.id(player));
    stage.show(|now| CoreEvent::CastStarted {
        tick: now,
        action: ActionId(100),
        caster,
        spell: power("FORCE_PUSH"),
        target: Some(target),
        location: None,
        cost: 10,
        impact_tick: Tick(now.0 + 30),
        end_tick: Tick(now.0 + 150),
        fake: false,
    });
}

fn particles(stage: &mut Stage) -> usize {
    stage.robot.tree().iter::<Particles3d>().count()
}

#[test]
fn without_modern_effects_only_models_of_the_content_are_shown() -> Checked {
    let mut stage = Stage::at(Level::Off)?;
    push(&mut stage);
    let [player, _] = stage.pair();
    let entity = stage.id(player);
    stage.present(PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_IMP_THING"),
        entity,
        permanent: false,
        ticks: 60,
        kept: None,
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.4)?;
    let effects = stage.effects();
    assert_eq!(effects.powers.count(), [0, 0]);
    assert_eq!(effects.visuals.count()[0], 1);
    // The setting counts from the next power on.
    stage.robot.tree().insert_resource(Tiers::default());
    stage.robot.wait(0.1)?;
    push(&mut stage);
    stage.robot.wait(0.4)?;
    assert_eq!(stage.effects().powers.count()[0], 1);
    Ok(())
}

#[test]
fn a_slow_computer_shows_no_particles_and_no_streaks() -> Checked {
    let mut stage = Stage::at(Level::Low)?;
    // The blade that someone holds has none. The ribbons of powers stay.
    assert_eq!(stage.robot.tree().iter::<Trail3d>().count(), 0);
    let before = particles(&mut stage);
    throw(&mut stage, "VFX_FNF_GRENADE_THERMAL");
    push(&mut stage);
    stage.robot.wait(0.3)?;
    stage.picture("level_low")?;
    assert!(stage.effects().count()[0] > 0);
    assert_eq!(particles(&mut stage), before);
    Ok(())
}

#[test]
fn all_shaders_are_ready_before_the_first_explosion() -> Checked {
    let mut stage = Stage::new()?;
    // The engine makes those for rarer cases in the background once the area is there. None may be missing after that.
    stage.robot.wait_until_loaded()?;
    throw(&mut stage, "VFX_FNF_GRENADE_THERMAL");
    throw(&mut stage, "VFX_FNF_GRENADE_CRYOBAN");
    push(&mut stage);
    let mut late = 0;
    for _ in 0..12 {
        stage.robot.wait(1.0 / 30.0)?;
        late += stage.robot.tree().renderer()?.statistics().late_pipelines;
    }
    assert!(particles(&mut stage) > 0);
    assert_eq!(late, 0, "shaders had to be waited for");
    Ok(())
}

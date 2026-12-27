// SPDX-License-Identifier: GPL-3.0-or-later
//! The blade of a lightsaber.

mod common;
mod fx_stage;

use fx_stage::Stage;
use siloxide::prelude::*;
use siloxide::world::Trail3d;

type Checked = Result<(), BoxError>;

#[test]
fn a_blade_comes_out_and_leaves_a_streak() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    let effects = stage.effects();
    let color = effects.blades.color(other, 0).expect("a lightsaber");
    // It has the colour of its picture.
    assert!(color.z > 0.9 && color.x < 0.3, "{color}");
    assert_eq!(effects.blades.lit(), 0);
    let streaks = |stage: &mut Stage| {
        let tree = stage.robot.tree();
        tree.iter::<Trail3d>()
            .filter(|(_, trail)| trail.emitting)
            .count()
    };
    assert_eq!(streaks(&mut stage), 0);

    let entity = stage.id(other);
    stage.play_mut().stepper.world.force_in_combat(entity);
    stage.robot.wait(0.2)?;
    stage.picture("blade_half")?;
    stage.robot.pass(0.4)?;
    assert_eq!(stage.effects().blades.lit(), 1);
    assert_eq!(streaks(&mut stage), 1);
    stage.picture("blade")?;
    Ok(())
}

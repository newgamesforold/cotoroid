// SPDX-License-Identifier: GPL-3.0-or-later
//! The blade of a lightsaber.

use crate::common::hall;
use crate::fx_stage::{Stage, content};
use crate::look_support::add_file;
use crate::people_stage::table;
use cotoroid_core::effects::EffectKind;
use cotoroid_protocol::EffectDuration;
use cotoroid_siloxide::area::cast::Cast;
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

#[test]
fn a_blade_goes_with_the_body_that_held_it() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    assert!(stage.effects().blades.color(other, 0).is_some());
    let entity = stage.id(other);
    // Whoever was dead leaves a body behind that goes slowly.
    let world = &mut stage.play_mut().stepper.world;
    world.test_set_max_hit_points(entity, 10);
    assert!(world.set_test_hit_points(entity, -20));
    stage.robot.wait(0.2)?;
    stage.play_mut().stepper.world.destroy_entity(entity);
    let is_there = |stage: &mut Stage| {
        let tree = stage.robot.tree();
        tree.find_anywhere(tree.root(), "what is left").is_some()
    };
    stage.robot.wait(0.3)?;
    assert!(is_there(&mut stage), "the body vanished at once");
    stage.robot.wait(2.0)?;
    assert!(!is_there(&mut stage), "the body is still there");
    assert!(stage.effects().blades.color(other, 0).is_none());
    Ok(())
}

#[test]
fn a_weapon_is_not_left_hanging_on_a_body_without_hands() -> Checked {
    let content = content::content()?;
    add_file(
        &content,
        "appearance.2da",
        &table(
            &["label", "modeltype", "race", "modela", "normalhead"],
            &[
                &["syn", "B", "****", "syn_mc", "0"],
                &["person", "B", "****", hall::BODY, "0"],
                // A whole body that has no hands to hold anything.
                &["bare", "F", hall::HEAD, "****", "****"],
            ],
        ),
    )?;
    let mut stage = Stage::with(content)?;
    let [_, other] = stage.pair();
    let entity = stage.id(other);
    let holds = |stage: &mut Stage| {
        let cast = stage.robot.tree().resource::<Cast>().expect("a cast");
        cast.members[other].hands[0].is_some()
    };
    assert!(holds(&mut stage));
    let disguise = EffectKind::Disguise { appearance: 2 };
    let world = &mut stage.play_mut().stepper.world;
    let kept = world.test_apply_effect(entity, disguise, EffectDuration::Permanent, 0, None);
    assert!(kept.is_some());
    stage.robot.wait(0.3)?;
    assert!(!holds(&mut stage));
    Ok(())
}

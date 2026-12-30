// SPDX-License-Identifier: GPL-3.0-or-later
//! The shells of the table of visual effects: a body drawn again in a texture of light.

use crate::fx_stage::{Stage, effect};
use cotoroid_protocol::{CoreEvent, EffectEnd, EffectKind, PresentationChange};
use cotoroid_siloxide::area::cast::Cast;
use siloxide::prelude::*;

type Checked = Result<(), BoxError>;

/// How red the picture is around someone's chest.
fn redness(stage: &mut Stage, index: usize) -> Result<f32, BoxError> {
    let picture = stage.robot.picture()?;
    let size = Vec2::new(picture.width as f32, picture.height as f32);
    let tree = stage.robot.tree();
    let cast = tree.resource::<Cast>().ok_or("no cast")?;
    let (camera, holder) = (cast.camera, cast.members[index].holder);
    let chest = Vec3::from(tree.global_transform(holder).translation) + Vec3::Y;
    let mut own = tree.get::<Camera3d>(camera).ok_or("no camera")?.0;
    own.transform = tree.global_transform(camera);
    let middle = own.project(chest, size).ok_or("not ahead")?;
    let around = (-8..=8).flat_map(|y| (-4..=4).map(move |x| Vec2::new(x as f32, y as f32)));
    let red = around.map(|step| {
        let at = (middle + step).clamp(Vec2::ZERO, size - 1.0);
        let [r, _, b, _] = picture.pixel(at.x as u32, at.y as u32);
        f32::from(r) - f32::from(b)
    });
    Ok(red.sum())
}

#[test]
fn a_shell_covers_the_body_for_as_long_as_the_effect_lasts() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    let entity = stage.id(other);
    let before = redness(&mut stage, other)?;
    stage.present(PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_DUR_SHELL"),
        entity,
        permanent: true,
        ticks: 0,
        kept: Some(71),
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.5)?;
    stage.picture("shell")?;
    assert_eq!(stage.effects().shells(), 1);
    let during = redness(&mut stage, other)?;
    assert!(
        during > before + 1000.0,
        "it is not seen: {before} {during}"
    );
    stage.show(|now| CoreEvent::EffectRemoved {
        tick: now,
        target: entity,
        effect: 71,
        kind: EffectKind::Invisibility,
        reason: EffectEnd::Expired,
    });
    stage.robot.wait(0.2)?;
    assert_eq!(stage.effects().shells(), 0);
    let after = redness(&mut stage, other)?;
    assert!(after < before + 500.0, "it stays: {before} {after}");
    Ok(())
}

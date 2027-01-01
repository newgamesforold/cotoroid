// SPDX-License-Identifier: GPL-3.0-or-later
//! The shells of the table of visual effects: a body drawn again in a texture of light.

use crate::fx_stage::{Stage, effect};
use cotoroid_protocol::{CoreEvent, EffectDuration, EffectEnd, EffectKind, PresentationChange};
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

/// How many shells each mesh at and below a node is drawn with.
fn worn(tree: &Tree, node: NodeId) -> Vec<usize> {
    let mut found = Vec::new();
    let mut left = vec![node];
    while let Some(node) = left.pop() {
        if let Some(mesh) = tree.get::<Mesh3d>(node) {
            found.push(mesh.instance.overlays.len());
        }
        left.extend_from_slice(tree.children(node));
    }
    found
}

#[test]
fn a_shell_covers_head_and_mask_once_and_leaves_what_is_held() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    let entity = stage.id(other);
    let tree = stage.robot.tree();
    let member = tree.resource::<Cast>().ok_or("no cast")?.members[other].clone();
    let body = member.body.ok_or("no body")?.node;
    let head = member.head.ok_or("no head")?.node;
    let [Some(weapon), _] = member.hands else {
        return Err("nothing is held".into());
    };
    // Something that is worn on the head, as a mask is.
    let mut left = vec![head];
    let (mesh, material) = loop {
        let node = left.pop().ok_or("the head has no mesh")?;
        if let Some(mesh) = tree.get::<Mesh3d>(node) {
            break (mesh.instance.mesh, mesh.instance.material);
        }
        left.extend_from_slice(tree.children(node));
    };
    let mask = tree.spawn_3d(head, "mask", siloxide::asset::Transform::default());
    tree.insert(mask, Mesh3d::new(mesh, material));
    stage.present(PresentationChange::VisualEffectOnObject {
        effect: effect("VFX_DUR_SHELL"),
        entity,
        permanent: true,
        ticks: 0,
        kept: Some(72),
        spell: None,
        creator: None,
    });
    stage.robot.wait(0.5)?;
    let tree = stage.robot.tree();
    let held = worn(tree, weapon.node);
    assert!(
        !held.is_empty() && held.iter().all(|count| *count == 0),
        "{held:?}"
    );
    assert_eq!(worn(tree, mask), [1], "the mask");
    let on_head = worn(tree, head);
    assert!(on_head.iter().all(|count| *count == 1), "{on_head:?}");
    let all = worn(tree, body);
    assert_eq!(
        all.iter().filter(|count| **count == 0).count(),
        held.len(),
        "{all:?}"
    );
    assert!(all.iter().all(|count| *count <= 1), "{all:?}");
    stage.show(|now| CoreEvent::EffectRemoved {
        tick: now,
        target: entity,
        effect: 72,
        kind: EffectKind::Invisibility,
        reason: EffectEnd::Expired,
    });
    stage.robot.wait(0.2)?;
    let after = worn(stage.robot.tree(), body);
    assert!(after.iter().all(|count| *count == 0), "{after:?}");
    Ok(())
}

#[test]
fn a_shield_and_the_coat_of_a_power_leave_what_is_held() -> Checked {
    let mut stage = Stage::new()?;
    let [_, other] = stage.pair();
    let entity = stage.id(other);
    let tree = stage.robot.tree();
    let member = tree.resource::<Cast>().ok_or("no cast")?.members[other].clone();
    let body = member.body.ok_or("no body")?.node;
    let [Some(weapon), _] = member.hands else {
        return Err("nothing is held".into());
    };
    stage.show(|now| CoreEvent::EffectApplied {
        tick: now,
        target: entity,
        effect: 73,
        kind: EffectKind::ForceShield,
        values: vec![0, 0, 20],
        creator: Some(entity),
        spell: -1,
        duration: EffectDuration::Permanent,
        expires: None,
    });
    for (name, kept) in [("VFX_IMP_THING", 73), ("VFX_DUR_KNIGHTS_SPEED", 74)] {
        stage.present(PresentationChange::VisualEffectOnObject {
            effect: effect(name),
            entity,
            permanent: true,
            ticks: 0,
            kept: Some(kept),
            spell: None,
            creator: None,
        });
    }
    stage.robot.wait(0.5)?;
    assert!(stage.effects().skins() > 0, "no coat");
    let tree = stage.robot.tree();
    let held = worn(tree, weapon.node);
    assert!(
        !held.is_empty() && held.iter().all(|count| *count == 0),
        "{held:?}"
    );
    let all = worn(tree, body);
    assert!(all.iter().any(|count| *count > 1), "{all:?}");
    Ok(())
}

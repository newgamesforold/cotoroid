// SPDX-License-Identifier: GPL-3.0-or-later
//! Effects that meet the world: the ripples of a force field that is struck, and rings that follow the ground.

use crate::fx_stage::{Stage, content, power};
use crate::look_support::{add_panel, cast, edit, mesh};
use cotoroid_protocol::{ActionId, CoreEvent, EffectDuration, EffectKind, Tick};
use cotoroid_siloxide::area::tiers::Level;
use glam::Vec4;
use serde_json::{Value, json};
use siloxide::prelude::*;
use siloxide::world::Mesh3d;

type Checked = Result<(), BoxError>;

/// The hall with a force field just before its far wall.
fn walled(level: Level) -> Result<(Stage, NodeId), BoxError> {
    let content = content()?;
    edit(&content, "syn_r0", |document| {
        let field = json!({
            "alphaMode": "BLEND",
            "extras": { "kotor": { "blending": "additive", "surface": { "procedure": "water" } } },
        });
        let place = ("field", [0.0, 0.0, 0.03], 1.0);
        add_panel(document, "far wall", place, field, &json!({}));
    })?;
    let mut stage = Stage::with_at(content, level)?;
    stage.robot.wait_until_loaded()?;
    let room = cast(&mut stage.robot).rooms[0].model.clone();
    let field = mesh(&mut stage.robot, &room.ok_or("there is no room")?, "field");
    Ok((stage, field))
}

/// A place on the field, in the world.
fn spot(stage: &mut Stage, field: NodeId, x: f32, y: f32) -> Vec3 {
    let tree = stage.robot.tree();
    let place = tree.global_transform(field);
    place.transform_point3(Vec3::new(x, y, -2.0))
}

/// What the mesh is told of its two ripples.
fn told(stage: &mut Stage, field: NodeId) -> [Option<Vec4>; 2] {
    let tree = stage.robot.tree();
    let mesh = tree.get::<Mesh3d>(field).expect("a mesh");
    ["hit_a", "hit_b"].map(|name| match mesh.value(name) {
        Some(siloxide::render::Value::Vec4(value)) => Some(*value),
        _ => None,
    })
}

fn strike(stage: &mut Stage, at: Vec3) -> Checked {
    stage.effects_mut().strike_field(at);
    stage.robot.wait(1.0 / 30.0)?;
    Ok(())
}

#[test]
fn a_struck_field_ripples_from_the_spot_for_a_moment() -> Checked {
    let (mut stage, field) = walled(Level::Full)?;
    let at = spot(&mut stage, field, 3.0, 1.4);
    stage.picture("ripple_before")?;
    strike(&mut stage, at)?;
    assert_eq!(stage.effects().ripples(), 1);
    let [first, _] = told(&mut stage, field);
    let first = first.ok_or("the mesh is not told")?;
    assert!(first.truncate().distance(at) < 1e-4 && first.w >= 0.0);
    stage.robot.wait(0.1)?;
    stage.picture("ripple_young")?;
    stage.robot.wait(0.3)?;
    stage.picture("ripple_old")?;
    let older = told(&mut stage, field)[0].ok_or("it is gone")?;
    assert!(older.w > first.w + 0.3, "it gets older: {older}");
    stage.robot.wait(1.0)?;
    assert_eq!(stage.effects().ripples(), 0, "it ends by itself");
    assert!(told(&mut stage, field)[0].is_some_and(|value| value.w < 0.0));
    Ok(())
}

#[test]
fn a_field_has_two_ripples_at_most() -> Checked {
    let (mut stage, field) = walled(Level::Full)?;
    let places = [1.5, 3.0, 4.5].map(|x| spot(&mut stage, field, x, 1.4));
    for place in places {
        strike(&mut stage, place)?;
        stage.robot.wait(0.1)?;
    }
    assert_eq!(stage.effects().ripples(), 2);
    let spots = told(&mut stage, field).map(|value| value.map(Vec4::truncate));
    // The third took the place of the first.
    assert!(spots[0].is_some_and(|own| own.distance(places[2]) < 1e-4));
    assert!(spots[1].is_some_and(|own| own.distance(places[1]) < 1e-4));
    Ok(())
}

#[test]
fn ripples_stand_still_with_the_clock() -> Checked {
    let (mut stage, field) = walled(Level::Full)?;
    let at = spot(&mut stage, field, 3.0, 1.4);
    strike(&mut stage, at)?;
    stage.robot.wait(0.2)?;
    stage.play_mut().stepper.set_tactical_pause(true);
    stage.robot.wait(0.1)?;
    let before = told(&mut stage, field);
    stage.robot.wait(2.0)?;
    assert_eq!(told(&mut stage, field), before);
    assert_eq!(stage.effects().ripples(), 1);
    stage.play_mut().stepper.set_tactical_pause(false);
    stage.robot.wait(1.4)?;
    assert_eq!(stage.effects().ripples(), 0);
    Ok(())
}

#[test]
fn nothing_ripples_away_from_a_field_or_without_modern_effects() -> Checked {
    let (mut stage, field) = walled(Level::Full)?;
    let at = spot(&mut stage, field, 3.0, 1.4);
    // Before the wall by more than a shot reaches.
    let before = stage
        .robot
        .tree()
        .global_transform(field)
        .transform_vector3(Vec3::Z);
    strike(&mut stage, at + before * 2.0)?;
    assert_eq!(stage.effects().ripples(), 0);
    let (mut stage, field) = walled(Level::Off)?;
    let at = spot(&mut stage, field, 3.0, 1.4);
    strike(&mut stage, at)?;
    assert_eq!(stage.effects().ripples(), 0);
    assert_eq!(told(&mut stage, field), [None, None]);
    Ok(())
}

/// How far up the floor of the next test goes for each metre.
const SLOPE: f32 = 0.14;

/// The hall with a sloped floor over its level one. The game still walks on the level one.
fn sloped() -> Result<(Stage, NodeId), BoxError> {
    let content = content()?;
    edit(&content, "syn_r0", |document| {
        let place = ("ramp", [0.0, 0.0, 0.0], 1.0);
        add_panel(document, "floor", place, json!({}), &json!({}));
        let nodes = document["nodes"].as_array_mut().expect("it has nodes");
        if let Some(Value::Object(node)) = nodes.last_mut() {
            let half = (SLOPE.atan() / 2.0).sin_cos();
            node.insert("rotation".to_owned(), json!([0.0, 0.0, half.0, half.1]));
        }
    })?;
    let mut stage = Stage::with(content)?;
    stage.robot.wait_until_loaded()?;
    let room = cast(&mut stage.robot).rooms[0].model.clone();
    let ramp = mesh(&mut stage.robot, &room.ok_or("there is no room")?, "ramp");
    Ok((stage, ramp))
}

/// How blue the picture is at places on the ramp round someone, as the camera sees them.
fn round(stage: &mut Stage, ramp: NodeId, middle: Vec3, radius: f32) -> Result<Vec<f32>, BoxError> {
    let picture = stage.robot.picture()?;
    let size = Vec2::new(picture.width as f32, picture.height as f32);
    let tree = stage.robot.tree();
    let (node, camera) = tree.iter::<Camera3d>().next().ok_or("no camera")?;
    let mut camera = camera.0;
    camera.transform = tree.global_transform(node);
    let place = tree.global_transform(ramp);
    let origin = place.transform_point3(Vec3::ZERO);
    let along = place.transform_vector3(Vec3::X);
    let looks = (0..24).map(|step| {
        let turn = step as f32 / 24.0 * std::f32::consts::TAU;
        let at = middle + Vec3::new(turn.cos(), 0.0, turn.sin()) * radius;
        let up = origin.y + (at.x - origin.x) / along.x * along.y;
        let seen = camera.project(Vec3::new(at.x, up, at.z), size);
        seen.filter(|seen| seen.cmpge(Vec2::ZERO).all() && seen.cmplt(size).all())
            .map_or(0.0, |seen| {
                let [r, _, b, _] = picture.pixel(seen.x as u32, seen.y as u32);
                f32::from(b) - f32::from(r)
            })
    });
    Ok(looks.collect())
}

#[test]
fn a_ring_on_the_ground_follows_a_slope() -> Checked {
    let (mut stage, ramp) = sloped()?;
    let [player, other] = stage.pair();
    let middle = stage.play().position(player);
    let before = round(&mut stage, ramp, middle, 0.6)?;
    let (caster, target) = (stage.id(other), stage.id(player));
    let spell = power("SLOW");
    stage.show(|now| CoreEvent::CastStarted {
        tick: now,
        action: ActionId(100),
        caster,
        spell,
        target: Some(target),
        location: None,
        cost: 10,
        impact_tick: Tick(now.0 + 6),
        end_tick: Tick(now.0 + 60),
        fake: false,
    });
    stage.robot.wait(0.2)?;
    stage.show(|now| CoreEvent::EffectApplied {
        tick: now,
        target,
        effect: 100,
        kind: EffectKind::Slow,
        values: Vec::new(),
        creator: Some(caster),
        spell,
        duration: EffectDuration::Temporary,
        expires: Some(Tick(now.0 + 6000)),
    });
    stage.robot.wait(1.5)?;
    stage.picture("ring_on_a_slope")?;
    let after = round(&mut stage, ramp, middle, 0.6)?;
    let lit = before.iter().zip(&after).filter(|(a, b)| **b - **a > 6.0);
    let lit = lit.count();
    // The body hides some of it. A flat ring would be under the slope, and none of it seen.
    assert!(
        lit >= 12,
        "{lit} of 24 places are lit: {before:?} {after:?}"
    );
    Ok(())
}

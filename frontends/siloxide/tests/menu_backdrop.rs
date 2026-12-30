// SPDX-License-Identifier: GPL-3.0-or-later
//! What is behind the menu: the scene of the game, whatever was saved.

use crate::common::Content;
use crate::common::Loads;
use crate::common::hall;
use crate::common::install::Install;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::saving;
use siloxide::prelude::*;
use siloxide::render::LightKind;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// How much of the left part of the window, where nothing of the menu is, is not black.
fn seen(robot: &mut Robot, name: &str) -> Result<f32, BoxError> {
    let picture = robot.picture()?;
    if let Ok(folder) = std::env::var("COTOROID_PICTURES") {
        robot.save_picture(std::path::Path::new(&folder).join(name))?;
    }
    let (width, height) = (picture.width * 2 / 5, picture.height * 4 / 5);
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let lit = places.filter(|(x, y)| {
        let pixel = picture.pixel(*x, *y);
        pixel[..3].iter().any(|part| *part > 24)
    });
    Ok(lit.count() as f32 / (width * height) as f32)
}

fn at_title(robot: &mut Robot) -> Result<&mut Robot, BoxError> {
    robot.expect("New Game")?;
    Ok(robot.wait_for_load("something behind the menu", |robot| {
        let tree = robot.tree();
        tree.resource::<cotoroid_siloxide::menu::title::Title>()
            .is_some_and(|title| title.has_world())
    })?)
}

#[test]
fn the_scene_of_the_menu_is_behind_it() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.wait(1.0)?;
    let share = seen(&mut robot, "backdrop_scene.png")?;
    assert!((0.02..0.5).contains(&share), "{share}");
    Ok(())
}

#[test]
fn a_save_does_not_change_what_is_behind_the_menu() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    robot.click("New Game")?;
    robot.wait_for_load("the game", |robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    })?;
    saving::save(robot.tree(), "one")?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.expect("Continue")?.wait(1.0)?;
    let share = seen(&mut robot, "backdrop_saved.png")?;
    assert!((0.02..0.5).contains(&share), "{share}");
    Ok(())
}

#[test]
fn smoke_and_motes_are_in_the_scene_of_the_menu() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.wait(1.0)?;
    let tree = robot.tree();
    for name in [hall::SMOKE, "motes"] {
        let node = tree.find_anywhere(tree.root(), name);
        let shown = node.and_then(|node| tree.get::<Particles3d>(node));
        let shown = shown.ok_or_else(|| format!("{name} shows nothing"))?;
        assert!(shown.particles.living().count() >= 10, "{name}");
        // Its own colour hardly shows in front of black.
        let brightest = shown
            .particles
            .living()
            .map(|particle| particle.color.truncate().max_element())
            .fold(0.0, f32::max);
        assert!(brightest > 0.3, "{name}: {brightest}");
    }
    Ok(())
}

/// How bright the brightest place at the top left of the window is, where nothing of the menu is.
fn brightest(robot: &mut Robot) -> Result<u8, BoxError> {
    let picture = robot.picture()?;
    let places =
        (0..picture.height * 2 / 5).flat_map(|y| (0..picture.width * 2 / 5).map(move |x| (x, y)));
    let lights = places.map(|(x, y)| picture.pixel(x, y)[..3].iter().copied().min());
    Ok(lights.flatten().max().unwrap_or_default())
}

#[test]
fn one_light_behind_the_menu_comes_from_behind_and_signs_glow_without_any() -> Checked {
    let install = Install::of(Content::hall()?)?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.wait(1.0)?;
    let tree = robot.tree();
    let lights = tree.iter::<Light3d>();
    let suns = lights.filter(|(_, light)| matches!(light.0.kind, LightKind::Directional { .. }));
    let suns: Vec<NodeId> = suns.map(|(node, _)| node).collect();
    let mut ways: Vec<f32> = suns
        .iter()
        .map(|sun| {
            let place = tree.global_transform(*sun);
            place.transform_vector3(Vec3::NEG_Z).z
        })
        .collect();
    ways.sort_by(f32::total_cmp);
    let [away, towards] = ways[..] else {
        return Err(format!("there are {} lights", ways.len()).into());
    };
    // The camera looks along -Z.
    assert!(away < -0.5 && towards > 0.5, "{ways:?}");

    for sun in suns {
        tree.free(sun);
    }
    for name in [hall::SMOKE, "motes"] {
        let node = tree.find_anywhere(tree.root(), name);
        tree.set_visible(node.ok_or(name)?, false);
    }
    robot.wait(0.2)?;
    let glow = brightest(&mut robot)?;
    assert!(glow > 90, "the sign is dark: {glow}");
    Ok(())
}

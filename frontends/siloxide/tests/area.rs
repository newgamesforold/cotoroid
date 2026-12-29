// SPDX-License-Identifier: GPL-3.0-or-later
//! A small area that this repository makes itself, played without a window.

use crate::common;
use crate::common::Loads;
use std::time::Duration;

use cotoroid_core::synthetic::{ROOM_MODELS, module_files};
use cotoroid_protocol::{Position, Tick};
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::area::models::{Asked, Models};
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::shaders::ShaderFile;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn place(robot: &mut Robot) -> Position {
    let play = robot
        .tree()
        .resource::<Play>()
        .expect("a game is being played");
    let player = play.stepper.player_index().expect("there is a player");
    play.stepper
        .entity_view(player)
        .expect("the player is there")
        .position
}

#[test]
fn the_player_walks_with_the_keys() -> Checked {
    let content = common::Content::new()?;
    let mut robot = content.robot()?;
    let before = place(&mut robot);
    robot.hold(Key::KeyW, true)?;
    robot.wait(1.0)?;
    robot.hold(Key::KeyW, false)?;
    robot.wait(0.2)?;
    let after = place(&mut robot);
    // The camera is behind the player, who faces +Y of the core.
    assert!(
        after.y_mm > before.y_mm + 1000,
        "from {before:?} to {after:?}"
    );
    assert!(
        (after.x_mm - before.x_mm).abs() < 50,
        "from {before:?} to {after:?}"
    );
    robot.wait(0.5)?;
    assert_eq!(place(&mut robot), after, "nobody holds a key any more");
    Ok(())
}

#[test]
fn nothing_happens_while_the_area_loads() -> Checked {
    let content = common::Content::new()?;
    let mut robot = Robot::with(content.game()?)?;
    robot.patience = Duration::from_secs(20);
    assert!(
        !robot
            .tree()
            .resource::<View>()
            .is_some_and(|view| view.ready)
    );
    assert_eq!(
        robot
            .tree()
            .resource::<Play>()
            .expect("a game")
            .stepper
            .tick(),
        Tick(0)
    );
    robot.wait_for_load("the area", |robot| {
        robot
            .tree()
            .resource::<View>()
            .is_some_and(|view| view.ready)
    })?;
    robot.wait(0.5)?;
    assert!(
        robot
            .tree()
            .resource::<Play>()
            .expect("a game")
            .stepper
            .tick()
            > Tick(20)
    );
    Ok(())
}

/// Someone who has just come there may be gone with the area before their model is read. Nobody asks for it any more then.
#[test]
fn the_next_area_does_not_wait_for_a_model_of_the_last_one() -> Checked {
    let spare = common::hall::models().into_iter().next();
    let mut spare = spare.ok_or("there is no model")?;
    spare.name = "syn_spare".to_owned();
    let (mdl, mdx) = spare.build();
    let files = [("syn_spare.mdl", mdl), ("syn_spare.mdx", mdx)];
    let files = files.map(|(name, bytes)| (name.to_owned(), bytes));
    let files = module_files().into_iter().chain(files).collect();
    let content = common::Content::furnished(files, None, &[])?;
    let mut robot = content.robot()?;
    let asked = robot
        .tree()
        .with_resource::<Models, _>(|models, tree| models.ask(tree, "syn_spare"));
    assert!(matches!(asked, Some(Asked::Wait)), "{asked:?}");
    let session = content.options().open()?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.replace(session);
    robot.frame()?;
    robot.patience = Duration::from_secs(20);
    robot.wait_until("the next area", |robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.ready)
    })?;
    Ok(())
}

/// A program that is ended from outside does not have to prepare them all again.
#[test]
fn shaders_are_kept_as_soon_as_the_area_is_there() -> Checked {
    let content = common::Content::new()?;
    let folder = tempfile::tempdir()?;
    let file = folder.path().join("cache/shaders.bin");
    let kept = ShaderFile(file.clone());
    let mut robot = content.robot_covered(|tree| _ = tree.insert_resource(kept))?;
    robot.wait_until("the file", |_| file.exists())?;
    assert!(file.metadata()?.len() > 1000);
    Ok(())
}

#[test]
fn the_world_does_not_depend_on_how_it_is_shown() -> Checked {
    let content = common::Content::new()?;
    let hash = |slow: bool| -> Result<String, BoxError> {
        let mut game = content.game()?;
        game.delta = if slow { 1.0 / 30.0 } else { 1.0 / 60.0 };
        let mut robot = Robot::with(game)?;
        robot.patience = Duration::from_secs(20);
        robot.wait_for_load("the area", |robot| {
            robot
                .tree()
                .resource::<Play>()
                .is_some_and(|play| play.stepper.tick() >= Tick(120))
        })?;
        let play = robot.tree().resource::<Play>().ok_or("no game")?;
        assert_eq!(play.stepper.tick(), Tick(120));
        Ok(play
            .stepper
            .determinism_hash()?
            .ok_or("nothing was recorded")?)
    };
    assert_eq!(hash(false)?, hash(true)?);
    Ok(())
}

/// Not a check, but a way to look at the area: `COTOROID_PICTURE=file.png cargo test --test integration area:: -- --ignored`.
#[test]
#[ignore = "it writes a file for someone to look at"]
fn picture() -> Checked {
    let path = std::env::var("COTOROID_PICTURE")?;
    let mut game = common::Content::hall()?.robot()?;
    game.wait(0.5)?.save_picture(path)?;
    Ok(())
}

#[test]
fn a_room_without_a_model_is_in_the_log() -> Checked {
    let mut content = common::Content::new()?;
    content.allowed.push("has no model");
    content.lose(ROOM_MODELS[0])?;
    let wanted = format!("the room {} has no model", ROOM_MODELS[0]);
    let heard = content.robot()?.logged()?;
    let heard: Vec<String> = heard.iter().map(ToString::to_string).collect();
    assert!(heard.iter().any(|line| line.contains(&wanted)), "{heard:?}");
    // One room is not to be seen, so it is not missing.
    assert!(!heard.iter().any(|line| line.contains("****")), "{heard:?}");
    Ok(())
}

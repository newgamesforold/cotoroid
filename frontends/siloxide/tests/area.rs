// SPDX-License-Identifier: GPL-3.0-or-later
//! A small area that this repository makes itself, played without a window.

use crate::common;
use crate::common::Loads;
use std::time::Duration;

use crate::scripts_common::{E, TestModule, act, d, s};
use crate::transition_common;
use cotoroid_core::script::ScriptMode;
use cotoroid_core::synthetic::{ROOM_MODELS, module_files};
use cotoroid_frontend::stepper::facing_to_yaw;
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

#[test]
fn a_camera_order_of_the_script_that_runs_on_arrival_is_obeyed() -> Checked {
    let mut module = TestModule::new();
    let go = d("StartNewModule", vec![s(transition_common::MOD_B), s("")]);
    let later = d("DelayCommand", vec![E::F(1.0), act(vec![go])]);
    module.script("syn_start", vec![later]);
    module.on_module_load("syn_start");
    let mut next = transition_common::module_b();
    next.script("syn_turn", vec![d("SetCameraFacing", vec![E::F(200.0)])]);
    next.on_module_load("syn_turn");
    let content = common::Content::of(module.files(), None)?;
    let mut robot = content.robot()?;
    let source = transition_common::source(&module, &next, ScriptMode::Strict);
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.world.attach_module_source(source);
    // Several ticks a frame: the order is given in the frame in which the module changes.
    robot.game().delta = 8.0 / 60.0;
    let serial = |robot: &mut Robot| {
        let play = robot.tree().resource::<Play>();
        play.map(|play| play.stepper.module_serial())
    };
    let first = serial(&mut robot);
    robot.wait_until("the module anew", |robot| serial(robot) != first)?;
    robot.wait_until("the area", |robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.ready)
    })?;
    robot.wait(0.5)?;
    let camera = robot.tree().resource::<View>().ok_or("no view")?.camera;
    let ahead = camera.transform.matrix3 * glam::Vec3A::NEG_Z;
    let yaw = (-ahead.x).atan2(-ahead.z);
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let told = play.stepper.snapshot().presentation.camera.facing;
    let wanted = facing_to_yaw(told.ok_or("no order")?) as f32;
    let off = (yaw - wanted).sin().atan2((yaw - wanted).cos());
    assert!(off.abs() < 0.1, "the camera looks {off} rad off");
    Ok(())
}

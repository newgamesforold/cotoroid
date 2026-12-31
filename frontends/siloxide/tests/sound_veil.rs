// SPDX-License-Identifier: GPL-3.0-or-later
//! What is heard of an area waits while the loading screen still covers it.

use crate::common::Content;
use crate::look_support::add_file;
use crate::people_stage::{beep, table, unseen};
use cotoroid_formats::gff::{Struct, Value};
use cotoroid_siloxide::menu::loading;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn loudest(robot: &mut Robot, seconds: f32) -> Result<f32, BoxError> {
    robot.record_sound().wait(seconds)?;
    let sound = robot.recorded_sound();
    Ok(sound.iter().flatten().fold(0.0, |a: f32, b| a.max(b.abs())))
}

#[test]
fn the_music_of_an_area_begins_when_the_loading_screen_goes() -> Checked {
    let content = unseen(Content::new()?);
    add_file(
        &content,
        "ambientmusic.2da",
        &table(&["resource"], &[&["syn_music"]]),
    )?;
    add_file(&content, "syn_music.wav", &beep(200))?;
    content.change("syn_area.git", |area| {
        let mut properties = Struct::new(100);
        properties.push("MusicDay", Value::Int(0));
        area.push("AreaProperties", Value::Struct(Box::new(properties)));
    })?;
    let mut robot = content.robot_covered(|_| {})?;
    assert!(loading::is_covering(robot.tree()));
    assert_eq!(loudest(&mut robot, 0.2)?, 0.0, "under the loading screen");
    robot.wait_until("the screen to go", |robot| {
        !loading::is_covering(robot.tree())
    })?;
    assert!(loudest(&mut robot, 0.3)? > 0.01, "there is no music");
    Ok(())
}

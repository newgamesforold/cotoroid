// SPDX-License-Identifier: GPL-3.0-or-later
//! What is heard of an area waits while the loading screen still covers it.

use crate::common::Content;
use crate::dialogue_common::{self, DLG, two_step};
use crate::look_support::add_file;
use crate::people_stage::{beep, table, unseen};
use crate::scripts_common::{E, TestModule, act, d, s};
use crate::transition_common;
use cotoroid_core::script::ScriptMode;
use cotoroid_formats::gff::{ResRef, Struct, Value};
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::play::Play;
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

/// The script that runs as a module is entered can start a conversation in the same frame in which the module changes.
#[test]
fn a_conversation_that_begins_on_arrival_brings_its_music() -> Checked {
    let mut dlg = two_step();
    dlg.header.ambient_track = Some(ResRef::new("syn_talk"));
    let mut module = TestModule::new();
    let go = d("StartNewModule", vec![s(transition_common::MOD_B), s("")]);
    module.script(
        "syn_start",
        vec![d("DelayCommand", vec![E::F(1.0), act(vec![go])])],
    );
    module.on_module_load("syn_start");
    module.file(&format!("{DLG}.dlg"), dialogue_common::bytes(&dlg));
    module.file("syn_talk.wav", beep(2000));
    let mut next = transition_common::module_b();
    next.file(&format!("{DLG}.dlg"), dialogue_common::bytes(&dlg));
    next.script("syn_talks", dialogue_common::start_from_creature(DLG));
    next.on_module_load("syn_talks");
    let content = unseen(Content::of(module.files(), None)?);
    let mut robot = content.robot()?;
    let source = transition_common::source(&module, &next, ScriptMode::Strict);
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.world.attach_module_source(source);
    // Several ticks a frame.
    robot.game().delta = 8.0 / 60.0;
    robot.wait_until("the talk", |robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_active())
    })?;
    // Until the loading screen of the new module has come and gone.
    robot.game().delta = 1.0 / 60.0;
    robot.wait(1.0)?;
    robot.wait_until("the screen to go", |robot| {
        !loading::is_covering(robot.tree())
    })?;
    assert!(loudest(&mut robot, 0.3)? > 0.01, "there is no music");
    Ok(())
}

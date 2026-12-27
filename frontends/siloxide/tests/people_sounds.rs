// SPDX-License-Identifier: GPL-3.0-or-later
//! What people are heard to do: steps, blows, cries, and what they say in passing. All sounds are made here.

#[path = "../../../crates/cotoroid-core/tests/combat_common/mod.rs"]
mod combat_common;
mod common;
#[path = "../../../crates/cotoroid-core/tests/dialogue_common/mod.rs"]
mod dialogue_common;
#[path = "../../../crates/cotoroid-core/tests/interact_common/mod.rs"]
mod interact_common;
mod people_stage;
#[path = "../../../crates/cotoroid-core/tests/scripts_common/mod.rs"]
mod scripts_common;

use common::{Content, NO_NAMES};
use cotoroid_formats::gff::{Gff, Struct, Value};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::ssf::Ssf;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::QueueMode;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::sound::{Hush, Spoken, Volumes};
use people_stage::{RATE, beep, dress, table, unseen};
use scripts_common::{E, TestModule, act, call, d, tag};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

/// How loud each hundredth of a second is, for some seconds from now on.
fn listen(robot: &mut Robot, seconds: f32) -> Result<Vec<f32>, BoxError> {
    robot.record_sound().wait(seconds)?;
    let sound = robot.recorded_sound();
    let parts = sound.chunks(RATE as usize / 100);
    let loudest = |part: &[[f32; 2]]| part.iter().flatten().fold(0.0, |a: f32, b| a.max(b.abs()));
    Ok(parts.map(loudest).collect())
}

/// How many sounds are heard that have silence between them.
fn count(heard: &[f32]) -> usize {
    let mut before = 0.0;
    let mut sounds = 0;
    for now in heard {
        if *now > 0.01 && before <= 0.01 {
            sounds += 1;
        }
        before = *now;
    }
    sounds
}

fn loudest(heard: &[f32]) -> f32 {
    heard.iter().copied().fold(0.0, f32::max)
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

#[test]
fn steps_are_heard_while_someone_walks() -> Checked {
    let mut module = TestModule::new();
    dress(&mut module);
    module.file(
        "footstepsounds.2da",
        table(
            &["label", "pitchoffset", "stone0", "stone1"],
            &[&["boot", "0.0", "syn_step", "syn_step2"]],
        ),
    );
    module.file("syn_step.wav", beep(30));
    module.file("syn_step2.wav", beep(40));
    let content = unseen(Content::dressed(module.files(), "1")?);
    let mut robot = content.robot()?;
    assert_eq!(count(&listen(&mut robot, 0.5)?), 0, "nobody walks yet");
    robot.hold(Key::KeyW, true)?;
    let heard = listen(&mut robot, 1.5)?;
    robot.hold(Key::KeyW, false)?;
    let steps = count(&heard);
    // They run into the wall in less than a second.
    assert!((2..=4).contains(&steps), "{steps} steps in {heard:?}");
    robot.wait(0.3)?;
    assert_eq!(count(&listen(&mut robot, 0.5)?), 0, "they stand");
    Ok(())
}

/// The module of the core's own tests in which two fight, with sounds for their fists.
fn fight(blow: &str) -> TestModule {
    let mut module = combat_common::module();
    let hands = ["leather0", "swingshort0"];
    module.file(
        "weaponsounds.2da",
        table(
            &["label", hands[0], hands[1]],
            &[&[
                "fist",
                if blow == "hit" { "syn_blow" } else { "****" },
                if blow == "swing" { "syn_blow" } else { "****" },
            ]],
        ),
    );
    module.file("syn_blow.wav", beep(30));
    module
}

fn attack(robot: &mut Robot) -> Checked {
    let play = play(robot)?;
    let command = combat_common::attack(combat_common::creature(), QueueMode::Replace);
    play.stepper.queue(command);
    Ok(())
}

#[test]
fn a_blow_is_heard_in_the_air_before_it_hits() -> Checked {
    let first = |blow: &str| -> Result<Option<usize>, BoxError> {
        let content = unseen(Content::of(fight(blow).files(), None)?);
        let mut robot = content.robot()?;
        attack(&mut robot)?;
        let heard = listen(&mut robot, 6.0)?;
        Ok(heard.iter().position(|now| *now > 0.01))
    };
    let (swing, hit) = (first("swing")?, first("hit")?);
    let (Some(swing), Some(hit)) = (swing, hit) else {
        return Err(format!("the swing at {swing:?}, the hit at {hit:?}").into());
    };
    // The first blow can miss. One that hits is at least a fifth of a second after its swing.
    assert!(hit >= swing + 15, "the swing at {swing}, the hit at {hit}");
    Ok(())
}

/// Give the creature of a module lines of its own, all with the same sound.
fn voice(module: &mut TestModule, slots: &[usize]) -> Checked {
    let mut talk = Tlk::new(0);
    let words = TlkRecord::with_text("Ouch.")?;
    talk.push(words.clone().with_sound(ResRef16::new("syn_cry")?));
    module.file("dialog.tlk", talk.to_bytes()?);
    let mut lines = Ssf {
        slots: vec![u32::MAX; 28],
        ..Ssf::default()
    };
    for slot in slots {
        lines.slots[*slot] = 0;
    }
    module.file("syn_ss.ssf", lines.to_bytes()?);
    module.file(
        "soundset.2da",
        table(&["label", "resref"], &[&["syn", "syn_ss"]]),
    );
    module.file("syn_cry.wav", beep(500));
    Ok(())
}

#[test]
fn someone_who_is_hurt_cries_out() -> Checked {
    let mut module = combat_common::module();
    // The two lines for pain.
    voice(&mut module, &[12, 13])?;
    module.set("syn_c.utc", "SoundSetFile", Value::Word(0));
    module.set("syn_c.utc", "HitPoints", Value::Short(200));
    module.set("syn_c.utc", "MaxHitPoints", Value::Short(200));
    module.set("syn_c.utc", "CurrentHitPoints", Value::Short(200));
    let content = unseen(Content::of(module.files(), None)?);
    let mut robot = content.robot()?;
    assert_eq!(loudest(&listen(&mut robot, 0.3)?), 0.0);
    attack(&mut robot)?;
    let heard = listen(&mut robot, 12.0)?;
    assert!(count(&heard) > 0, "nothing is heard");
    Ok(())
}

/// The faction of those who like the player, in the table of the core's own tests.
const FRIENDLY: u16 = 2;

/// The camera is behind the leader, but a cry is as loud as it is for the leader.
#[test]
fn a_cry_fades_with_the_way_to_the_leader() -> Checked {
    let cry = |metres: f32| -> Result<f32, BoxError> {
        let mut module = combat_common::module();
        voice(&mut module, &[12, 13])?;
        module.set("syn_c.utc", "SoundSetFile", Value::Word(0));
        // The player is at the same height.
        interact_common::move_object(&mut module, "Creature List", 0, 0.5 + metres, 0.5);
        // They stay where they are, and do not come to fight.
        module.set("syn_c.utc", "FactionID", Value::Word(FRIENDLY));
        let hurt = d(
            "ApplyEffectToObject",
            vec![
                E::I(0),
                call("EffectDamage", vec![E::I(1)]),
                tag("SYN_CREATURE"),
                E::F(0.0),
            ],
        );
        module.script(
            "syn_begin",
            vec![d("DelayCommand", vec![E::F(1.0), act(vec![hurt])])],
        );
        module.hook("syn_area.are", "OnEnter", "syn_begin");
        let content = unseen(Content::of(module.files(), None)?);
        let mut robot = content.robot_covered(|_| {})?;
        robot.record_sound().wait(2.0)?;
        let sound = robot.recorded_sound();
        // The power of both ears, so that the side it comes from makes no difference, and hardly that it is duller far away.
        let power: f32 = sound.iter().flatten().map(|now| now * now).sum();
        Ok((power / sound.len() as f32).sqrt())
    };
    // Someone of this size is heard fully up to 15 metres, and not at all from 25 on.
    let (near, middle, far) = (cry(10.0)?, cry(20.0)?, cry(24.9)?);
    assert!(near > 0.05, "it is not heard: {near}");
    let share = middle / near;
    assert!((share - 0.5).abs() < 0.05, "{middle} of {near}");
    assert!(far < near * 0.03, "{far} of {near}");
    Ok(())
}

#[test]
fn a_remark_in_passing_is_heard_and_told_to_others() -> Checked {
    let mut module = TestModule::new();
    voice(&mut module, &[])?;
    module.script(
        "syn_begin",
        vec![d("BarkString", vec![tag("SYN_CREATURE"), E::I(0)])],
    );
    module.hook("syn_area.are", "OnEnter", "syn_begin");
    let content = unseen(Content::of(module.files(), None)?);
    let mut robot = content.robot_covered(|_| {})?;
    let heard = listen(&mut robot, 0.3)?;
    assert!(loudest(&heard) > 0.01, "nothing is heard");
    let spoken = robot.tree().resource::<Spoken>().ok_or("no resource")?;
    let (_, line) = spoken.bark.clone().ok_or("nobody speaks")?;
    assert_eq!((line.name.as_str(), line.node), ("syn_cry", None));
    assert!((line.length - 0.5).abs() < 0.01 && line.position > 0.1);
    robot.wait(0.8)?;
    let spoken = robot.tree().resource::<Spoken>().ok_or("no resource")?;
    assert_eq!(spoken.bark, None);
    Ok(())
}

#[test]
fn the_player_sets_how_loud_things_are_and_films_silence_them() -> Checked {
    let content = unseen(Content::talk()?);
    let mut robot = content.robot()?;
    let full = loudest(&listen(&mut robot, 0.3)?);
    let set = |robot: &mut Robot, effects: f32| {
        robot.tree().insert_resource(Volumes {
            effects,
            ..Volumes::default()
        });
    };
    set(&mut robot, 0.5);
    robot.wait(0.2)?;
    let half = loudest(&listen(&mut robot, 0.3)?);
    assert!((half / full - 0.5).abs() < 0.05, "{half} of {full}");
    set(&mut robot, 1.0);
    robot.tree().insert_resource(Hush(true));
    robot.wait(0.2)?;
    assert_eq!(loudest(&listen(&mut robot, 0.3)?), 0.0);
    robot.tree().insert_resource(Hush(false));
    robot.wait(0.2)?;
    assert!(loudest(&listen(&mut robot, 0.3)?) > full * 0.9);
    Ok(())
}

#[test]
fn pages_and_buttons_have_the_sounds_of_the_game() -> Checked {
    let mut module = TestModule::new();
    module.file(
        "guisounds.2da",
        table(
            &["label", "soundresref"],
            &[
                &["Clicked_Default", "syn_click"],
                &["Fullscreen_Panel_Added", "syn_open"],
            ],
        ),
    );
    module.file("syn_click.wav", beep(30));
    module.file("syn_open.wav", beep(30));
    let mut content = Content::of(module.files(), None)?;
    content.allowed.push(NO_NAMES);
    let mut robot = content.robot()?;
    robot.record_sound().press("Escape")?.expect("#pause")?;
    robot.wait(0.3)?;
    let opened = robot
        .recorded_sound()
        .iter()
        .flatten()
        .any(|now| *now > 0.1);
    assert!(opened, "the page opens in silence");
    robot.record_sound().click("Save")?.wait(0.3)?;
    let clicked = robot
        .recorded_sound()
        .iter()
        .flatten()
        .any(|now| *now > 0.1);
    assert!(clicked, "the button is pressed in silence");
    Ok(())
}

#[test]
fn a_hall_echoes() -> Checked {
    let after = |kind: Option<i32>| -> Result<f32, BoxError> {
        let mut module = TestModule::new();
        dress(&mut module);
        module.file(
            "footstepsounds.2da",
            table(&["label", "stone0"], &[&["boot", "syn_step"]]),
        );
        module.file("syn_step.wav", beep(30));
        if let Some(kind) = kind {
            let file = scripts_common::are_file();
            let mut area = Gff::parse(&module.current(&file).ok_or("no area")?)?;
            let mut room = Struct::default();
            room.push("RoomName", Value::ExoString("syn_r0".to_owned()));
            room.push("EnvAudio", Value::Int(kind));
            area.root.push("Rooms", Value::List(vec![room]));
            module.file(&file, area.to_bytes()?);
        }
        let content = unseen(Content::dressed(module.files(), "1")?);
        let mut robot = content.robot()?;
        robot.wait(1.5)?.hold(Key::KeyW, true)?;
        robot.wait(1.0)?.hold(Key::KeyW, false)?;
        robot.wait(0.3)?;
        Ok(loudest(&listen(&mut robot, 0.3)?))
    };
    assert_eq!(after(None)?, 0.0);
    // A hangar.
    let echo = after(Some(10))?;
    assert!(echo > 0.0005, "the echo is only {echo}");
    Ok(())
}

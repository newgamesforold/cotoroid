// SPDX-License-Identifier: GPL-3.0-or-later
//! What people do with their bodies while they talk: lips, heads, and the clips of scenes.

use crate::common;
use crate::common::Content;
use crate::dialogue_common::{
    conversation, creature, embedded, entry, link, module_with, player, two_step,
};
use crate::interact_common;
use crate::people_stage::{ARM, OPENS, PALM, actor, beep, dress, handshake, unseen};
use crate::scripts_common::TestModule;
use cotoroid_formats::dlg::{Dlg, DlgAnim, DlgStunt};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_formats::lip::{Lip, LipKeyframe};
use cotoroid_frontend::stepper::VoicesAhead;
use cotoroid_protocol::EntityId;
use cotoroid_siloxide::area::cast::{Cast, Member};
use cotoroid_siloxide::people::OnStage;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::sound::Hush;
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::Robot;
use siloxide::world::Rig;

type Checked = Result<(), BoxError>;

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration people_talk::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.save_picture(file)?;
    }
    Ok(())
}

/// The two who talk have faces, and stand beside each other.
fn stage(dlg: &Dlg) -> TestModule {
    let mut module = module_with(dlg);
    dress(&mut module);
    module.set("syn_c.utc", "Appearance_Type", Value::Word(1));
    interact_common::move_object(&mut module, "Creature List", 0, 2.0, 1.0);
    module
}

fn robot(module: &TestModule) -> Result<(Content, Robot), BoxError> {
    let mut content = Content::dressed(module.files(), "1")?;
    if std::env::var_os("COTOROID_PICTURES").is_none() {
        content = unseen(content);
    }
    let robot = content.robot_covered(|_| {})?;
    Ok((content, robot))
}

fn member(robot: &mut Robot, who: EntityId) -> Result<Member, BoxError> {
    let cast = robot.tree().resource::<Cast>().ok_or("no cast")?;
    Ok(cast.find(who).ok_or("they are not there")?.clone())
}

/// How far the jaw of someone is down, in metres.
fn jaw(robot: &mut Robot, who: EntityId) -> Result<f32, BoxError> {
    let head = member(robot, who)?.head.ok_or("no head")?;
    let rig = robot.tree().get::<Rig>(head.node).ok_or("no rig")?;
    let bone = rig.pose.skeleton().bone("jaw").ok_or("no jaw")?;
    let at = rig.pose.local(bone).translation - rig.pose.skeleton().rest(bone).translation;
    Ok(-at.y)
}

/// A line of two seconds: the mouth is wide open at first, and nearly closed from the middle on.
fn spoken(dlg: &mut Dlg) -> Result<Vec<u8>, BoxError> {
    dlg.entries[0].vo_resref = Some(ResRef::new("syn_line"));
    let lip = Lip {
        length: 2.0,
        keyframes: vec![
            LipKeyframe::new(0.0, 15),
            LipKeyframe::new(1.0, 0),
            LipKeyframe::new(2.0, 0),
        ],
        trailing: Vec::new(),
    };
    Ok(lip.to_bytes()?)
}

#[test]
fn lips_follow_what_is_said() -> Checked {
    let mut dlg = two_step();
    let lips = spoken(&mut dlg)?;
    let mut module = stage(&dlg);
    module.file("syn_line.wav", beep(2000));
    module.file("syn_line.lip", lips);
    let (_content, mut robot) = robot(&module)?;
    // A beep says no words, and the file is played by its own times only in this style.
    robot.tree().set_setting("dialogue.lip_sync", "original");
    robot.wait_until("a word", |robot| {
        jaw(robot, creature()).is_ok_and(|open| open > OPENS)
    })?;
    look(&mut robot, "lips")?;
    let wide = jaw(&mut robot, creature())?;
    assert!(wide > OPENS * 12.0, "{wide}");
    assert_eq!(jaw(&mut robot, player())?, 0.0);
    // Half way between two shapes is half way between their poses.
    robot.wait(0.5)?;
    let half = jaw(&mut robot, creature())?;
    assert!((half - OPENS * 8.0).abs() < OPENS * 2.0, "{half}");
    robot.wait(0.8)?;
    assert!((jaw(&mut robot, creature())? - OPENS).abs() < 1e-4);
    robot.wait(1.5)?;
    assert_eq!(jaw(&mut robot, creature())?, 0.0);
    Ok(())
}

/// A voice that does not say its words, such as alien speech, moves the mouth by the file.
#[test]
fn a_beep_is_no_speech_and_the_file_moves_the_mouth() -> Checked {
    let mut dlg = two_step();
    let lips = spoken(&mut dlg)?;
    let mut module = stage(&dlg);
    module.file("syn_line.wav", beep(2000));
    module.file("syn_line.lip", lips);
    let (_content, mut robot) = robot(&module)?;
    // The voice is listened to by the clock on the wall, which these frames run ahead of.
    let opened = (0..90).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        robot.wait(0.02).is_ok() && jaw(&mut robot, creature()).is_ok_and(|open| open > OPENS)
    });
    assert!(opened);
    Ok(())
}

#[test]
fn a_voice_that_may_come_next_is_named_once() -> Checked {
    let mut dlg = two_step();
    dlg.entries[1].vo_resref = Some(ResRef::new("syn_next"));
    let (_content, mut robot) = robot(&stage(&dlg))?;
    robot.wait_until("the talk", |robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_active())
    })?;
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    let mut ahead = VoicesAhead::default();
    let line = ahead.next(&play.stepper).ok_or("no line")?;
    assert_eq!((&*line.voice, line.speaker), ("syn_next", creature()));
    assert_eq!(ahead.next(&play.stepper), None);
    Ok(())
}

#[test]
fn a_line_that_is_cut_short_closes_the_mouth() -> Checked {
    let mut dlg = two_step();
    let lips = spoken(&mut dlg)?;
    let mut module = stage(&dlg);
    module.file("syn_line.wav", beep(2000));
    module.file("syn_line.lip", lips);
    let (_content, mut robot) = robot(&module)?;
    // A beep says no words, and the file is played by its own times only in this style.
    robot.tree().set_setting("dialogue.lip_sync", "original");
    robot.wait_until("a word", |robot| {
        jaw(robot, creature()).is_ok_and(|open| open > OPENS)
    })?;
    // The mouth waits when the voice does, such as while a film is shown.
    robot.tree().insert_resource(Hush(true));
    robot.wait(0.2)?;
    let before = jaw(&mut robot, creature())?;
    robot.wait(0.5)?;
    assert_eq!(jaw(&mut robot, creature())?, before);
    robot.tree().insert_resource(Hush(false));
    robot.wait(0.1)?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper
        .skip_node()
        .map_err(|error| format!("{error:?}"))?;
    robot.wait(0.1)?;
    let still = jaw(&mut robot, creature())?;
    assert!(
        still > OPENS * 8.0,
        "it holds on for a blend, but is {still}"
    );
    robot.wait(0.4)?;
    assert_eq!(jaw(&mut robot, creature())?, 0.0);
    Ok(())
}

/// How far off someone's nose is from someone else's head, in degrees, and the same for the body.
fn off(robot: &mut Robot, who: EntityId, whom: EntityId) -> Result<[f32; 2], BoxError> {
    let (own, other) = (member(robot, who)?, member(robot, whom)?);
    let tree = robot.tree();
    let mut bone = |member: &Member| -> Result<_, BoxError> {
        let head = member.head.as_ref().ok_or("no head")?;
        let node = head.bone(tree, "head_g").ok_or("no such bone")?;
        Ok(tree.global_transform(node))
    };
    let (head, there) = (bone(&own)?, bone(&other)?);
    let body = tree.global_transform(own.holder);
    let way = Vec3::from(there.translation - head.translation);
    let angle = |ahead: Vec3| ahead.angle_between(way).to_degrees();
    Ok([
        angle(head.transform_vector3(Vec3::NEG_Z)),
        angle(body.transform_vector3(Vec3::NEG_Z)),
    ])
}

#[test]
fn heads_turn_to_whoever_speaks() -> Checked {
    let (_content, mut robot) = robot(&stage(&two_step()))?;
    robot.wait(2.5)?;
    look(&mut robot, "heads")?;
    let [head, body] = off(&mut robot, player(), creature())?;
    assert!(head < 3.0, "the head is off by {head}");
    // It does not turn all the way, because the head can do the rest.
    assert!((10.0..41.0).contains(&body), "the body is off by {body}");
    let [head, _] = off(&mut robot, creature(), player())?;
    assert!(head < 3.0, "the head is off by {head}");
    Ok(())
}

/// Where a bone of someone's body is, as the games count.
fn bone(robot: &mut Robot, who: EntityId, name: &str) -> Result<Vec3, BoxError> {
    let body = member(robot, who)?.body.ok_or("no body")?;
    let tree = robot.tree();
    let node = body.bone(tree, name).ok_or("no such bone")?;
    let at = tree.global_transform(node).translation;
    Ok(Vec3::new(at.x, -at.z, at.y))
}

#[test]
fn a_scene_places_its_actors_and_their_hands_meet() -> Checked {
    hands_meet(true)
}

/// The asset cache does not have the clips of the scene for these two bodies yet.
#[test]
fn a_scene_begins_with_its_actors_also_if_their_clips_have_to_be_converted() -> Checked {
    hands_meet(false)
}

fn hands_meet(is_converted: bool) -> Checked {
    let mut line = entry(embedded("Well met."), vec![]);
    let cast = [("owner", 1200, "syn_sa"), ("PLAYER", 1201, "syn_sb")];
    line.anims = cast
        .iter()
        .map(|(who, clip, _)| DlgAnim {
            participant: Some((*who).to_owned()),
            animation: Some(*clip),
            ..DlgAnim::default()
        })
        .collect();
    let mut dlg = conversation(vec![line], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = cast
        .iter()
        .map(|(who, _, scene)| DlgStunt {
            participant: Some((*who).to_owned()),
            stunt_model: Some(ResRef::new(scene)),
            ..DlgStunt::default()
        })
        .collect();
    let mut module = stage(&dlg);
    // The scene is made for shorter arms than those that the two have.
    let mut file = |model: cotoroid_formats::mdl::synthetic::SyntheticModel| {
        let (mdl, mdx) = model.build();
        module.file(&format!("{}.mdl", model.name), mdl);
        module.file(&format!("{}.mdx", model.name), mdx);
    };
    file(actor(common::hall::BODY, ARM + 0.05));
    let places = [[1.0, 1.0, 0.9], [1.5, 1.0 + 2.0 * (2.0 * ARM + PALM), 0.9]];
    for (index, (_, clip, scene)) in cast.iter().enumerate() {
        let mut model = actor(scene, ARM);
        let clip = format!("cut{:03}w", clip - 1199);
        model.animations = vec![handshake(&clip, scene, places[index], index == 1)];
        file(model);
    }
    let mut content = Content::dressed(module.files(), "1")?;
    if is_converted {
        for (_, _, scene) in cast {
            content.stage(common::hall::BODY, scene)?;
        }
    } else {
        content.convert_later()?;
    }
    if std::env::var_os("COTOROID_PICTURES").is_none() {
        content = unseen(content);
    }
    let mut robot = content.robot()?;
    robot.wait_until("the scene", |robot| {
        let stage = robot.tree().resource::<OnStage>();
        stage.is_some_and(|stage| stage.0.len() == 2)
    })?;
    robot.wait(0.5)?;
    look(&mut robot, "scene")?;
    for (who, place) in [creature(), player()].into_iter().zip(places) {
        let hips = bone(&mut robot, who, "hips")?;
        assert!(hips.distance(Vec3::from(place)) < 0.01, "{hips}");
    }
    let hands = [
        bone(&mut robot, creature(), "rhand")?,
        bone(&mut robot, player(), "rhand")?,
    ];
    assert!(hands[0].distance(hands[1]) < 0.02, "{hands:?}");
    // The other hands are nowhere near each other, and hang down.
    let left = bone(&mut robot, creature(), "lhand")?;
    assert!((left.z - (0.9 + 0.55 - 2.0 * (ARM + 0.05) - PALM)).abs() < 0.01);

    robot.wait_until("the end of the scene", |robot| {
        let stage = robot.tree().resource::<OnStage>();
        stage.is_some_and(|stage| stage.0.is_empty())
    })?;
    robot.wait(0.2)?;
    let hips = bone(&mut robot, creature(), "hips")?;
    assert!(hips.distance(Vec3::new(2.0, 1.0, 0.9)) < 0.01, "{hips}");
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What people do with their bodies while they talk: lips, heads, and the clips of scenes.

use crate::common;
use crate::common::Content;
use crate::dialogue_common::{
    conversation, creature, embedded, entry, link, module_with, player, start_from_creature,
    two_step,
};
use crate::interact_common;
use crate::look_support::add_file;
use crate::party_common;
use crate::people_stage::{ARM, OPENS, PALM, actor, beep, dress, handshake, unseen};
use crate::scripts_common::{E, TestModule, act, call, d, s};
use cotoroid_formats::dlg::{Dlg, DlgAnim, DlgStunt};
use cotoroid_formats::gff::{ResRef, Value};
use cotoroid_formats::lip::{Lip, LipKeyframe};
use cotoroid_formats::mdl::synthetic::{SynController, SynNode};
use cotoroid_frontend::stepper::VoicesAhead;
use cotoroid_protocol::EntityId;
use cotoroid_siloxide::area::View;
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

#[test]
fn whoever_speaks_without_a_model_is_framed_where_they_stand() -> Checked {
    let mut module = stage(&two_step());
    // A speaker shot, close on the one who talks.
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(1);
    module.file(
        &format!("{}.dlg", crate::dialogue_common::DLG),
        crate::dialogue_common::bytes(&dlg),
    );
    let mut content = unseen(Content::dressed(module.files(), "1")?);
    content.lose(common::hall::BODY)?;
    content.allowed.push("has no model");
    let mut robot = content.robot_covered(|_| {})?;
    robot.wait_until("the talk", |robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_active())
    })?;
    robot.wait(0.3)?;
    let cast = robot.tree().resource::<Cast>().ok_or("no cast")?.clone();
    let speaker = cast.find(creature()).ok_or("no speaker")?.clone();
    assert!(speaker.body.is_none());
    let tree = robot.tree();
    let at = Vec3::from(tree.global_transform(speaker.holder).translation);
    let eye = Vec3::from(tree.global_transform(cast.camera).translation);
    // Half a metre before a point just above where they stand.
    let away = eye.distance(at + Vec3::Y * 0.1);
    assert!(away < 0.8, "{away} m away");
    Ok(())
}

#[test]
fn after_a_scene_in_which_the_lead_changes_the_camera_goes_behind_the_new_leader() -> Checked {
    let mut dlg = two_step();
    dlg.entries[1].script = Some(ResRef::new("syn_lead"));
    let mut module = stage(&dlg);
    party_common::add_creature(&mut module, "syn_friend", [0.6, 0.0, 0.0]);
    module.script("syn_lead", vec![d("SetPartyLeader", vec![E::I(2)])]);
    let friend = call("GetObjectByTag", vec![s("syn_friend")]);
    let mut begin = vec![d("AddPartyMember", vec![E::I(2), friend])];
    // The player looks another way than their character before the talk.
    let later = |seconds, what| d("DelayCommand", vec![E::F(seconds), act(what)]);
    begin.push(later(0.5, vec![d("SetCameraFacing", vec![E::F(200.0)])]));
    begin.push(later(1.0, start_from_creature(crate::dialogue_common::DLG)));
    module.script("syn_start", begin);
    let (_content, mut robot) = robot(&module)?;
    let ahead = |robot: &mut Robot| -> Result<Vec3, BoxError> {
        let tree = robot.tree();
        let camera = tree.resource::<Cast>().ok_or("no cast")?.camera;
        let (_, turn, _) = tree
            .global_transform(camera)
            .to_scale_rotation_translation();
        let ahead = turn * Vec3::NEG_Z;
        Ok(Vec3::new(ahead.x, 0.0, ahead.z).normalize_or_zero())
    };
    let play = |robot: &mut Robot| {
        robot
            .tree()
            .resource::<Play>()
            .map(|play| play.stepper.dialogue_active())
    };
    robot.wait(0.8)?;
    let before = ahead(&mut robot)?;
    robot.wait_until("the talk", |robot| play(robot) == Some(true))?;
    robot.wait_until("the replies", |robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot.wait(0.5)?;
    robot.press("Digit1")?;
    robot.wait_until("the end of it", |robot| {
        if let Some(play) = robot.tree().resource_mut::<Play>() {
            _ = play.stepper.skip_node();
        }
        play(robot) == Some(false)
    })?;
    robot.wait(0.3)?;
    let leads = &robot.tree().resource::<Play>().ok_or("no game")?.stepper;
    assert_ne!(leads.leader_id(), leads.player_id());
    let after = ahead(&mut robot)?;
    let turned = before.angle_between(after).to_degrees();
    assert!(turned > 20.0, "only {turned} degrees");
    Ok(())
}

/// Whether the head of the creature has the layer of a scene.
fn head_is_staged(robot: &mut Robot) -> Option<bool> {
    let head = member(robot, creature()).ok()?.head?;
    let rig = robot.tree().get::<Rig>(head.node)?;
    Some(rig.player.layers().any(|layer| layer == "scene"))
}

/// The scene of [`scene_of_two_lines`], once its second line is there.
fn second_line_without_a_clip(of: &str) -> Result<(Content, Robot), BoxError> {
    let (content, mut robot) = scene_of_two_lines(of)?;
    robot.wait_until("the scene", |robot| {
        let stage = robot.tree().resource::<OnStage>();
        stage.is_some_and(|stage| !stage.0.is_empty())
    })?;
    robot.wait_until("the head in the scene", |robot| {
        head_is_staged(robot) == Some(true)
    })?;
    // The view of the creature's clip changes with the second line.
    let mut frames = 0;
    while staged_clip(&mut robot).as_deref() != Some("cut002w") {
        robot.frame()?;
        frames += 1;
        assert!(frames < 2000, "the second line never comes");
    }
    Ok((content, robot))
}

/// The clip that the scene has for the creature now.
fn staged_clip(robot: &mut Robot) -> Option<String> {
    let play = robot.tree().resource::<Play>()?;
    let index = play.stepper.index_of(creature())?;
    play.stepper.entity_staged_view(index)?.clip.clone()
}

/// Nobody knows before the talk begins whose clips it needs.
#[test]
fn whoever_talks_is_in_the_scene_from_its_first_frame() -> Checked {
    let (_content, mut robot) = scene_of_two_lines("neither")?;
    assert!(staged_clip(&mut robot).is_none(), "it has begun already");
    let mut frames = 0;
    while staged_clip(&mut robot).is_none() {
        robot.frame()?;
        frames += 1;
        assert!(frames < 2000, "the scene never comes");
    }
    let stage = robot.tree().resource::<OnStage>().ok_or("no stage")?;
    assert!(!stage.0.is_empty());
    Ok(())
}

const STILL: &str = "still";

/// A scene of two lines for the creature alone, whose second line names a second clip. The file with its clips for one
/// of the models has only the first. With [`STILL`] in place of a model, the second moves nothing but the jaw and an arm.
fn scene_of_two_lines(of: &str) -> Result<(Content, Robot), BoxError> {
    directed_scene_of_two_lines(of, false)
}

/// The same. `is_directed` if a clip moves the camera as well.
fn directed_scene_of_two_lines(of: &str, is_directed: bool) -> Result<(Content, Robot), BoxError> {
    let lines = [1200, 1201].map(|clip| {
        let mut line = entry(embedded("Well met."), vec![]);
        line.anims = vec![DlgAnim {
            participant: Some("SYN_CREATURE".to_owned()),
            animation: Some(clip),
            ..DlgAnim::default()
        }];
        if is_directed {
            (line.camera_angle, line.camera_animation) = (Some(4), Some(clip));
        }
        line
    });
    let [mut first, second] = lines;
    first.reply_links = Some(vec![link(0)]);
    let mut dlg = conversation(
        vec![first, second],
        vec![crate::dialogue_common::reply(None, vec![link(1)])],
        vec![link(0)],
    );
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        participant: Some("SYN_CREATURE".to_owned()),
        stunt_model: Some(ResRef::new("syn_sa")),
        ..DlgStunt::default()
    }];
    if is_directed {
        dlg.header.camera_model = Some(ResRef::new("syn_sa"));
    }
    let mut module = stage(&dlg);
    // The area is there before the talk begins.
    let talk = act(start_from_creature(crate::dialogue_common::DLG));
    module.script("syn_start", vec![d("DelayCommand", vec![E::F(1.5), talk])]);
    let scene = |clips: &[&str]| {
        let mut model = actor("syn_sa", ARM);
        let place = [1.0, 3.0, 0.9];
        // The scene moves the jaw too, which is on the head.
        model.add(SynNode::dummy("jaw", Some(0)));
        model.add(SynNode::dummy("rarm", Some(1)));
        model.animations = clips
            .iter()
            .map(|clip| {
                let is_still = of == STILL && *clip == "cut002w";
                let mut clip = handshake(clip, "syn_sa", place, false);
                let turned = SynController {
                    type_id: 20,
                    column_count: 4,
                    times: vec![0.0],
                    values: vec![0.0, 0.0, 0.0, 1.0],
                };
                if is_still {
                    // Of the body, only an arm. The hips have its place.
                    for node in clip.nodes.iter_mut().filter(|node| node.0 == "hips") {
                        node.2.clear();
                    }
                    let arm = vec![turned.clone()];
                    clip.nodes.push(("rarm".to_owned(), Some(1), arm));
                }
                clip.nodes.push(("jaw".to_owned(), Some(0), vec![turned]));
                clip
            })
            .collect();
        model.build()
    };
    let (mdl, mdx) = scene(&["cut001w", "cut002w"]);
    module.file("syn_sa.mdl", mdl.clone());
    module.file("syn_sa.mdx", mdx.clone());
    let content = unseen(Content::dressed(module.files(), "1")?);
    let (short_mdl, short_mdx) = scene(&["cut001w"]);
    for model in [common::hall::BODY, common::hall::HEAD] {
        let short = model == of;
        add_file(
            &content,
            "syn_sa.mdl",
            if short { &short_mdl } else { &mdl },
        )?;
        add_file(
            &content,
            "syn_sa.mdx",
            if short { &short_mdx } else { &mdx },
        )?;
        content.stage(model, "syn_sa")?;
    }
    add_file(&content, "syn_sa.mdl", &mdl)?;
    add_file(&content, "syn_sa.mdx", &mdx)?;
    let robot = content.robot()?;
    Ok((content, robot))
}

/// For how many seconds the last picture stands after the scene of two lines, in which the creature is elsewhere than in the
/// area. Nothing of it may move meanwhile.
fn lingers_for(is_directed: bool) -> Result<f32, BoxError> {
    let (_content, mut robot) = directed_scene_of_two_lines("neither", is_directed)?;
    let talks = |robot: &mut Robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_active())
    };
    robot.wait_until("the talk", talks)?;
    let eye = |robot: &mut Robot| {
        let view = robot.tree().resource::<View>();
        view.map(|view| view.camera.transform.translation)
    };
    let mut last = None;
    while talks(&mut robot) {
        last = Some((bone(&mut robot, creature(), "hips")?, eye(&mut robot)));
        robot.frame()?;
    }
    let (hips, seen_from) = last.ok_or("no scene")?;
    let is_standing = |robot: &mut Robot| {
        let view = robot.tree().resource::<View>();
        view.is_some_and(|view| view.lingers)
    };
    let mut frames = 0;
    while is_standing(&mut robot) {
        assert!(bone(&mut robot, creature(), "hips")?.distance(hips) < 0.01);
        assert_eq!(eye(&mut robot), seen_from);
        frames += 1;
        assert!(frames < 200, "it stands for ever");
        robot.frame()?;
    }
    robot.wait(0.1)?;
    // Where they are in the area.
    let after = bone(&mut robot, creature(), "hips")?;
    assert!(after.distance(Vec3::new(2.0, 1.0, 0.9)) < 0.01, "{after}");
    assert_ne!(eye(&mut robot), seen_from);
    Ok(frames as f32 / 60.0)
}

#[test]
fn the_last_picture_of_a_directed_scene_stands_for_a_moment() -> Checked {
    let seconds = lingers_for(true)?;
    assert!((0.12..0.35).contains(&seconds), "{seconds} s");
    Ok(())
}

#[test]
fn after_any_other_conversation_the_player_goes_on_at_once() -> Checked {
    assert_eq!(lingers_for(false)?, 0.0);
    Ok(())
}

#[test]
fn someone_without_the_next_clip_of_a_scene_is_never_seen_at_the_origin() -> Checked {
    let (_content, mut robot) = second_line_without_a_clip(common::hall::BODY)?;
    let stage = robot.tree().resource::<OnStage>().ok_or("no stage")?;
    assert!(stage.0.is_empty());
    let holder = member(&mut robot, creature())?.holder;
    let at = Vec3::from(robot.tree().global_transform(holder).translation);
    assert!(at.length() > 1.0, "{at}");
    Ok(())
}

/// Some clips of the games name nobody's place, because nobody moves.
#[test]
fn whoever_a_clip_of_a_scene_leaves_alone_stays_where_the_clip_before_had_them() -> Checked {
    let (_content, mut robot) = second_line_without_a_clip(STILL)?;
    let place = Vec3::new(1.0, 3.0, 0.9);
    for _ in 0..30 {
        robot.frame()?;
        assert_eq!(staged_clip(&mut robot).as_deref(), Some("cut002w"));
        let hips = bone(&mut robot, creature(), "hips")?;
        assert!(hips.distance(place) < 0.1, "{hips}");
    }
    Ok(())
}

#[test]
fn a_head_without_the_next_clip_of_a_scene_is_let_go() -> Checked {
    let (_content, mut robot) = second_line_without_a_clip(common::hall::HEAD)?;
    robot.frame()?;
    assert_eq!(head_is_staged(&mut robot), Some(false));
    Ok(())
}

/// Whoever dies in a scene and is taken away leaves a body behind that fades where it was.
#[test]
fn a_body_that_goes_in_the_middle_of_a_scene_stays_where_the_scene_had_it() -> Checked {
    let (_content, mut robot) = second_line_without_a_clip("neither")?;
    robot.frame()?;
    let body = member(&mut robot, creature())?.body.ok_or("no body")?;
    let hips = |robot: &mut Robot| {
        let tree = robot.tree();
        let node = body.bone(tree, "hips")?;
        Some(Vec3::from(tree.global_transform(node).translation))
    };
    let before = hips(&mut robot).ok_or("no hips")?;
    assert!(before.distance(Vec3::new(1.0, 0.9, -3.0)) < 0.1, "{before}");
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.world.test_set_max_hit_points(creature(), 10);
    assert!(play.stepper.world.set_test_hit_points(creature(), -20));
    robot.wait(0.1)?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.world.destroy_entity(creature());
    robot.wait(0.3)?;
    let after = hips(&mut robot).ok_or("the body is gone")?;
    assert!(after.distance(before) < 0.1, "from {before} to {after}");
    Ok(())
}

/// A shot of those who talk is chosen from where they are, which a scene says only with the clips of the same frame.
#[test]
fn a_shot_of_speakers_in_a_scene_never_frames_where_they_stood_before_it() -> Checked {
    let mut line = entry(embedded("Well met."), vec![]);
    line.camera_angle = Some(1);
    line.anims = vec![DlgAnim {
        participant: Some("SYN_CREATURE".to_owned()),
        animation: Some(1200),
        ..DlgAnim::default()
    }];
    let mut dlg = conversation(vec![line], vec![], vec![link(0)]);
    dlg.header.animated_cut = Some(1);
    dlg.stunts = vec![DlgStunt {
        participant: Some("SYN_CREATURE".to_owned()),
        stunt_model: Some(ResRef::new("syn_sa")),
        ..DlgStunt::default()
    }];
    let mut module = stage(&dlg);
    // The conversation begins once everything is there.
    module.script(
        "syn_start",
        vec![d(
            "DelayCommand",
            vec![
                E::F(1.0),
                act(start_from_creature(crate::dialogue_common::DLG)),
            ],
        )],
    );
    // Far from where the creature stands.
    let place = [9.0, 9.0, 0.9];
    let mut model = actor("syn_sa", ARM);
    model.animations = vec![handshake("cut001w", "syn_sa", place, false)];
    let (mdl, mdx) = model.build();
    module.file("syn_sa.mdl", mdl);
    module.file("syn_sa.mdx", mdx);
    let content = unseen(Content::dressed(module.files(), "1")?);
    content.stage(common::hall::BODY, "syn_sa")?;
    let mut robot = content.robot()?;
    let eye = |robot: &mut Robot| {
        let tree = robot.tree();
        let camera = tree.resource::<Cast>().map(|cast| cast.camera);
        camera.map(|camera| Vec3::from(tree.global_transform(camera).translation))
    };
    let before = eye(&mut robot).ok_or("no camera")?;
    let mark = Vec3::new(9.0, 0.9, -9.0);
    let mut arrived = false;
    for _ in 0..300 {
        robot.frame()?;
        let now = eye(&mut robot).ok_or("no camera")?;
        let there = now.distance(mark) < 3.0;
        arrived |= there;
        assert!(
            there || now.distance(before) < 0.1,
            "the camera is at {now}, which frames neither"
        );
        if arrived {
            break;
        }
    }
    assert!(arrived, "the scene is never shown");
    Ok(())
}

#[test]
fn the_camera_stays_when_one_of_those_who_talk_has_been_taken_away() -> Checked {
    let mut dlg = two_step();
    dlg.entries[0].camera_angle = Some(1);
    // Someone other than the one whose conversation it is says the line.
    dlg.entries[0].speaker = Some("SYN_FRIEND".to_owned());
    let mut module = stage(&dlg);
    party_common::add_creature(&mut module, "syn_friend", [2.0, 3.0, 0.0]);
    let (_content, mut robot) = robot(&module)?;
    robot.wait_until("the replies", |robot| {
        let play = robot.tree().resource::<Play>();
        play.is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot.wait(0.3)?;
    let eye = |robot: &mut Robot| {
        let tree = robot.tree();
        let camera = tree.resource::<Cast>().map(|cast| cast.camera);
        camera.map(|camera| Vec3::from(tree.global_transform(camera).translation))
    };
    let before = eye(&mut robot).ok_or("no camera")?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let speaker = play
        .stepper
        .dialogue()
        .and_then(|talk| talk.speaker)
        .ok_or("nobody speaks")?;
    assert_ne!(speaker, creature());
    // Whoever dies and is taken away leaves the body to fade, and is nowhere.
    play.stepper.world.test_set_max_hit_points(speaker, 10);
    assert!(play.stepper.world.set_test_hit_points(speaker, -20));
    robot.wait(0.1)?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    play.stepper.world.destroy_entity(speaker);
    robot.wait(0.3)?;
    let after = eye(&mut robot).ok_or("no camera")?;
    assert!(after.distance(before) < 0.1, "from {before} to {after}");
    Ok(())
}

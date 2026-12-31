// SPDX-License-Identifier: GPL-3.0-or-later
//! What is written and drawn over the world by itself: lines said in passing, what a companion thinks of an attack, the
//! hint about the controls, the way to a level, quick loading, the frame counter and the looks of conditions.

use crate::common::install::Install;
use crate::common::{self, Content, Loads};
use crate::fx_stage::Stage;
use crate::interact_common;
use crate::party_common;
use crate::people_stage::{beep, unseen};
use crate::screens_fixture;
use crate::scripts_common::{E, TestModule, call, d, s, tag};
use crate::use_common;
use cotoroid_core::EffectKind;
use cotoroid_core::effects::StateKind;
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_formats::gff::Value;
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_protocol::{EffectDuration, EntityKind};
use cotoroid_siloxide::menu::{aim, loading};
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, member, shown};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// Speak to the one who is there.
fn address(robot: &mut Robot) -> Checked {
    let play = play(robot)?;
    let all = 0..play.stepper.entity_count();
    let mut people =
        all.filter(|index| play.stepper.entity_kind(*index) == Some(EntityKind::Creature));
    let someone = people.next().ok_or("nobody is there")?;
    play.stepper
        .interact(someone)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn a_conversation_of_one_line_is_written_while_it_runs() -> Checked {
    let mut conversation = common::conversation();
    // Nothing to answer, and nothing after it.
    conversation.starting[0].index = Some(1);
    // Far longer than the line takes to read.
    conversation.entries[1].delay = Some(8);
    if let Some(text) = &mut conversation.replies[1].text {
        text.substrings[0].text.clear();
    }
    let content = Content::talk_of(&conversation)?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    robot.wait(0.5)?.expect("#bark > Then come closer.")?;
    robot.wait(4.0)?.expect("#bark > Then come closer.")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    robot.wait(5.0)?.expect_gone("#bark")?;
    Ok(())
}

#[test]
fn a_call_stays_as_long_as_its_voice() -> Checked {
    let mut module = TestModule::new();
    let mut talk = Tlk::new(0);
    let words = TlkRecord::with_text("Ouch.")?;
    talk.push(words.with_sound(ResRef16::new("syn_cry")?));
    module.file("dialog.tlk", talk.to_bytes()?);
    // Far longer than five letters take to read.
    module.file("syn_cry.wav", beep(4000));
    module.script(
        "syn_begin",
        vec![d("BarkString", vec![tag("SYN_CREATURE"), E::I(0)])],
    );
    module.hook("syn_area.are", "OnEnter", "syn_begin");
    // Near enough to be heard out.
    interact_common::move_object(&mut module, "Creature List", 0, 2.0, 1.0);
    let content = unseen(Content::of(module.files(), None)?);
    let mut robot = content.robot()?;
    robot.wait(0.2)?.expect("#bark > Ouch.")?;
    robot.wait(2.5)?.expect("#bark > Ouch.")?;
    robot.wait(2.5)?.expect_gone("#bark")?;
    Ok(())
}

/// A companion who fights an enemy that no blow can hurt.
fn wasted_attack() -> Result<(Content, Robot), BoxError> {
    let mut module = use_common::module();
    module.set("syn_c.utc", "MaxHitPoints", Value::Short(400));
    module.set("syn_c.utc", "CurrentHitPoints", Value::Short(400));
    module.set("syn_c.utc", "HitPoints", Value::Short(400));
    party_common::add_creature(&mut module, "syn_friend", [1.0, 1.0, 0.0]);
    let friend = call("GetObjectByTag", vec![s("syn_friend")]);
    let joins = d("AddPartyMember", vec![E::I(2), friend]);
    module.script("syn_begin", vec![joins]);
    module.on_module_load("syn_begin");
    let content = unseen(Content::of(module.files(), Some("beta:2"))?);
    let mut robot = content.robot()?;
    robot.wait(0.3)?;
    let play = crate::hud_overlay::play(&mut robot)?;
    let party = play.stepper.party_members();
    let all = 0..play.stepper.entity_count();
    let enemy = all
        .into_iter()
        .find(|index| {
            let id = play.stepper.entity_id(*index);
            play.stepper.is_attackable(*index)
                && !party.iter().any(|member| Some(member.actor) == id)
        })
        .ok_or("no enemy")?;
    let id = play.stepper.entity_id(enemy).ok_or("no enemy")?;
    // Bludgeoning, piercing and slashing.
    for damage_type in [1, 2, 4] {
        let immune = EffectKind::DamageImmunityIncrease {
            damage_type,
            percent: 100,
        };
        play.stepper
            .world
            .test_apply_effect(id, immune, EffectDuration::Permanent, 0, None);
    }
    // The companion is sent to the enemy while it leads, and keeps at it afterwards.
    let player = play.stepper.leader_index().ok_or("nobody leads")?;
    let friend = party
        .iter()
        .map(|member| member.index)
        .find(|index| *index != Some(player))
        .flatten()
        .ok_or("no companion")?;
    play.stepper
        .set_leader(friend)
        .map_err(|error| format!("{error:?}"))?;
    robot.wait(0.3)?;
    let stepper = &mut crate::hud_overlay::play(&mut robot)?.stepper;
    stepper
        .interact(enemy)
        .map_err(|error| format!("{error:?}"))?;
    robot.wait(0.3)?;
    crate::hud_overlay::play(&mut robot)?
        .stepper
        .set_leader(player)
        .map_err(|error| format!("{error:?}"))?;
    Ok((content, robot))
}

#[test]
fn a_companion_says_when_an_attack_is_wasted() -> Checked {
    let (_content, mut robot) = wasted_attack()?;
    robot.wait_until("it is said", |robot| robot.sees("#saying > immune"))?;
    let (_content, mut robot) = wasted_attack()?;
    robot.tree().set_setting("combat.hints", false);
    robot.wait(4.0)?.expect_gone("#saying")?;
    Ok(())
}

#[test]
fn the_controls_are_explained_for_a_while() -> Checked {
    let content = unseen(Content::talk()?);
    let mut robot = content.robot()?;
    robot.wait(0.3)?.expect_gone("#control hint")?;
    aim::allow(robot.tree(), true);
    robot
        .wait(0.3)?
        .expect("#control hint > Plan attacks")?
        .expect("#control hint > Show cursor")?;
    robot.press("Space")?.wait(0.3)?;
    robot.expect("#control hint > Click an attack to queue it")?;
    robot.press("Space")?.wait(7.0)?;
    robot.expect_gone("#control hint")?;
    Ok(())
}

#[test]
fn the_mark_of_a_level_opens_the_page_of_its_owner() -> Checked {
    // Only the companion has a level waiting.
    let mut module = screens_fixture::module(0);
    let friend = tag(screens_fixture::MEMBER_TAG);
    module.script(
        "syn_learns",
        vec![d("GiveXPToCreature", vec![friend, E::I(1000)])],
    );
    module.hook("syn_area.are", "OnEnter", "syn_learns");
    let content = unseen(Content::of(module.files(), Some("beta:1"))?);
    let mut robot = content.robot()?;
    robot.wait_until("a level waits", |robot| robot.sees("Level up"))?;
    robot.click("Level up")?.expect("#character")?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Character));
    let of = member(robot.tree());
    assert!(of.is_some());
    assert_ne!(
        of,
        play(&mut robot)?.stepper.leader_id(),
        "the leader's page"
    );
    Ok(())
}

#[test]
fn the_last_quick_save_can_be_asked_for_while_someone_talks() -> Checked {
    let install = Install::new()?;
    let options = Options {
        module: SYNTHETIC_MODULE.to_owned(),
        ..install.options()
    };
    let mut robot = install.robot_with(options)?;
    let is_playing = |robot: &mut Robot| {
        let tree = robot.tree();
        tree.resource::<Play>().is_some() && !loading::is_covering(tree)
    };
    robot.wait_for_load("the module", is_playing)?;
    robot.press("F5")?;
    address(&mut robot)?;
    robot.wait_until("the conversation", |robot| {
        shown(robot.tree()) == Shown::Talk
    })?;
    robot.press("F9")?;
    robot.wait_for_load("the save", |robot| {
        is_playing(robot) && shown(robot.tree()) == Shown::World
    })?;
    assert!(play(&mut robot)?.stepper.dialogue().is_none());
    Ok(())
}

#[test]
fn frames_are_counted_while_the_settings_ask_for_it() -> Checked {
    let content = unseen(Content::talk()?);
    let mut robot = content.robot()?;
    robot.wait(0.5)?.expect_gone("#fps")?;
    robot.tree().set_setting("graphics.show_fps", true);
    robot.wait(0.5)?.expect("#fps > FPS")?;
    // Over a page as well.
    robot.press("KeyC")?.wait(0.2)?.expect("#fps")?;
    robot.tree().set_setting("graphics.show_fps", false);
    robot.wait(0.2)?.expect_gone("#fps")?;
    Ok(())
}

#[test]
fn conditions_are_only_shown_while_the_settings_ask_for_it() -> Checked {
    let mut stage = Stage::new()?;
    let [player, _] = stage.pair();
    let id = stage.id(player);
    let stunned = EffectKind::State(StateKind::Stunned);
    let world = &mut stage.play_mut().stepper.world;
    world.test_apply_effect(id, stunned, EffectDuration::Permanent, 0, None);
    stage.robot.wait(0.5)?;
    assert_eq!(stage.effects().conditions.count(), 1);
    stage
        .robot
        .tree()
        .set_setting("display.status_looks", false);
    stage.robot.wait(0.5)?;
    assert_eq!(stage.effects().conditions.count(), 0);
    stage.robot.tree().set_setting("display.status_looks", true);
    stage.robot.wait(0.5)?;
    assert_eq!(stage.effects().conditions.count(), 1);
    Ok(())
}

#[test]
fn a_faded_scene_covers_the_interface_but_not_what_is_told() -> Checked {
    let mut module = TestModule::new();
    // Black for four seconds, and clear again half a second later.
    let times = [4.0, 0.5, 0.0, 0.0, 0.0];
    let fade = d("SetGlobalFadeIn", times.map(E::F).to_vec());
    module.script("syn_begin", vec![fade]);
    module.on_module_load("syn_begin");
    let content = unseen(Content::of(module.files(), None)?);
    let mut robot = content.robot()?;
    let cover = |robot: &mut Robot| -> Result<u16, BoxError> {
        let snapshot = play(robot)?.stepper.snapshot();
        Ok(snapshot.presentation.fade.alpha_permille)
    };
    let is_black = |robot: &mut Robot| -> Result<bool, BoxError> {
        let picture = robot.picture()?;
        let mut pixels = picture.rgba.as_chunks::<4>().0.iter();
        Ok(pixels.all(|pixel| pixel[..3] == [0, 0, 0]))
    };
    robot.wait(0.5)?;
    assert_eq!(shown(robot.tree()), Shown::World);
    assert_eq!(cover(&mut robot)?, 1000);
    assert!(is_black(&mut robot)?, "something is over the black");
    // This says what it did.
    robot.press("F11")?.wait(0.2)?.expect("Cursor controls")?;
    assert_eq!(cover(&mut robot)?, 1000);
    assert!(!is_black(&mut robot)?, "what is told is covered");
    robot
        .press("Space")?
        .wait(0.2)?
        .expect("#paused over a fade")?;
    robot
        .press("Space")?
        .wait(0.2)?
        .expect_gone("#paused over a fade")?;
    robot.wait(5.0)?;
    assert_eq!(cover(&mut robot)?, 0);
    assert!(!is_black(&mut robot)?, "it stays black");
    Ok(())
}

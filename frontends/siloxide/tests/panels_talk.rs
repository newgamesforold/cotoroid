// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations and the screens of computers in detail: checks, what was said before, and text that appears letter by
//! letter.

mod common;

use cotoroid_formats::dlg::Dlg;
use cotoroid_protocol::EntityKind;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Shown, shown};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn talk(conversation: &Dlg) -> Result<(common::Content, Robot), BoxError> {
    let mut content = common::Content::talk_of(conversation)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    let play = play(&mut robot)?;
    let all = 0..play.stepper.entity_count();
    let mut people =
        all.filter(|index| play.stepper.entity_kind(*index) == Some(EntityKind::Creature));
    let someone = people.next().ok_or("nobody is there")?;
    play.stepper
        .interact(someone)
        .map_err(|error| format!("{error:?}"))?;
    Ok((content, robot))
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test panels_talk`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

fn say(text: &mut Option<cotoroid_formats::gff::LocString>, words: &str) {
    if let Some(text) = text {
        text.substrings[0].text = words.to_owned();
    }
}

fn wait_for_answers(robot: &mut Robot) -> Checked {
    robot.wait_until("an answer is awaited", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    // No answer is taken at once.
    robot.wait(0.5)?;
    Ok(())
}

#[test]
fn a_check_is_a_tag_and_what_was_said_is_kept() -> Checked {
    let mut conversation = common::conversation();
    say(
        &mut conversation.replies[0].text,
        "[Persuade] I am a friend.",
    );
    let (_content, mut robot) = talk(&conversation)?;
    robot
        .expect("#line > Is anyone there?")?
        .expect("#reply 1 > PERSUADE")?
        .expect("#reply 1 > I am a friend.")?
        .expect_gone("[Persuade] I am a friend.")?;
    wait_for_answers(&mut robot)?;
    look(&mut robot, "talk")?;
    robot
        .press("Digit1")?
        .expect("#line > Then come closer.")?
        .press("KeyH")?
        .expect("#history > Is anyone there?")?
        .expect("YOU \u{2014} [PERSUADE] I am a friend.")?;
    look(&mut robot, "talk history")?;
    // Escape closes only what was said before.
    robot.press("Escape")?.expect_gone("#history")?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    Ok(())
}

#[test]
fn a_computer_writes_its_text_and_then_asks() -> Checked {
    let mut conversation = common::conversation();
    conversation.header.conversation_type = Some(1);
    let long = "The door to the east is shut. ".repeat(12);
    say(&mut conversation.entries[0].text, &long);
    let (_content, mut robot) = talk(&conversation)?;
    robot
        .expect("#terminal")?
        // Whoever is a droid is repaired.
        .expect("#hint > any key or click: show all")?
        .expect("Parts 0")?;
    assert!(!robot.sees("#reply 1"));
    // The first key shows the whole text, and does not answer.
    robot
        .press("Digit1")?
        .expect_gone("any key or click: show all")?
        .expect("Space: skip line")?;
    assert!(!play(&mut robot)?.stepper.dialogue_awaiting_reply());
    // The next one ends the time that the line is given to be read.
    robot.press("Space")?;
    wait_for_answers(&mut robot)?;
    robot.expect("#reply 1")?.expect("#reply 2")?;
    look(&mut robot, "terminal")?;
    robot
        .press("Digit2")?
        .expect_gone("#terminal")?
        .wait_until("the world is back", |robot| {
            shown(robot.tree()) == Shown::World
        })?;
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations and the screens of computers in detail: checks, what was said before, and text that appears letter by
//! letter.

use crate::common;
use crate::common::{connect, tap};
use cotoroid_formats::dlg::Dlg;
use cotoroid_protocol::{DialogueKind, EntityKind};
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, shown};
use siloxide::input::PadButton;
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn talk(conversation: &Dlg) -> Result<(common::Content, Robot), BoxError> {
    let mut content = common::Content::talk_of(conversation)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let mut robot = content.robot()?;
    address(&mut robot)?;
    Ok((content, robot))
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

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration panels_talk::`.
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
        .expect("#reply 1 > Persuade")?
        .expect("#reply 1 > I am a friend.")?
        .expect_gone("[Persuade] I am a friend.")?;
    wait_for_answers(&mut robot)?;
    look(&mut robot, "talk")?;
    robot
        .press("Digit1")?
        .expect("#line > Then come closer.")?
        .press("KeyH")?
        .expect("#history > Is anyone there?")?
        .expect("[Persuade] I am a friend.")?;
    look(&mut robot, "talk history")?;
    // Escape closes only what was said before.
    robot.press("Escape")?.expect_gone("#history")?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    Ok(())
}

/// Two clicks: one for the end of the line, and one for the only answer to it, which waits for that.
fn click_to_the_end(robot: &mut Robot, wanted: &str) -> Checked {
    robot.click(wanted)?;
    wait_for_answers(robot)?;
    robot
        .click(wanted)?
        .wait_until("it is over", |robot| shown(robot.tree()) != Shown::Talk)?;
    Ok(())
}

#[test]
fn what_nobody_says_is_told_apart_from_speech() -> Checked {
    const DEED: &str = "The lock is old, and it takes a while until it gives way.";
    const HELP: &str = "Press the key of an answer to give that answer.";
    let mut conversation = common::conversation();
    say(
        &mut conversation.replies[0].text,
        &format!("I am a friend. [{HELP}]"),
    );
    say(&mut conversation.entries[1].text, &format!("[{DEED}]"));
    let (_content, mut robot) = talk(&conversation)?;
    wait_for_answers(&mut robot)?;
    // The instruction stays with its answer.
    robot.expect(&format!("#reply 1 > {HELP}"))?;
    look(&mut robot, "talk instruction")?;
    robot
        .press("Digit1")?
        .expect(&format!("#told > {DEED}"))?
        .expect_gone(&format!("[{DEED}]"))?;
    look(&mut robot, "talk told")?;
    click_to_the_end(&mut robot, "#told")?;
    Ok(())
}

#[test]
fn a_click_on_what_is_said_goes_on() -> Checked {
    let (_content, mut robot) = talk(&common::conversation())?;
    wait_for_answers(&mut robot)?;
    robot.press("Digit1")?.expect("#line > Then come closer.")?;
    click_to_the_end(&mut robot, "#line")?;
    Ok(())
}

/// What has the focus, by its name.
fn marked(robot: &mut Robot) -> Option<String> {
    let tree = robot.tree();
    tree.focused().map(|node| tree.name(node).to_owned())
}

#[test]
fn with_a_gamepad_the_first_answer_is_marked_and_buttons_are_named() -> Checked {
    let (_content, mut robot) = talk(&common::conversation())?;
    wait_for_answers(&mut robot)?;
    robot.expect("What was said")?;
    assert_eq!(marked(&mut robot), None, "with the mouse nothing is");
    connect(&mut robot)?;
    // Any button, so that it is what was used last.
    tap(&mut robot, PadButton::RightStick)?;
    robot
        .wait(0.2)?
        .expect("Choose")?
        .expect_gone("What was said")?;
    assert_eq!(marked(&mut robot).as_deref(), Some("reply 1"));
    look(&mut robot, "talk gamepad")?;
    tap(&mut robot, PadButton::South)?;
    robot.expect("#line > Then come closer.")?;
    Ok(())
}

#[test]
fn the_action_bar_makes_room_for_a_conversation() -> Checked {
    let content = common::Content::talk_of(&common::conversation())?;
    let mut robot = content.robot()?;
    // It stays on the screen while the weapons are drawn.
    robot.press("KeyX")?.expect("Edit the action bar")?;
    address(&mut robot)?;
    robot
        .expect("#line > Is anyone there?")?
        .expect_gone("Edit the action bar")?;
    Ok(())
}

#[test]
fn a_shot_without_words_has_no_panel() -> Checked {
    // A blank text is no text either.
    for words in ["", "  "] {
        let mut conversation = common::conversation();
        say(&mut conversation.entries[0].text, words);
        // The shot lasts as long as the content says.
        conversation.entries[0].delay = Some(2);
        conversation.entries[0]
            .reply_links
            .as_mut()
            .ok_or("no answers")?
            .truncate(1);
        say(&mut conversation.replies[0].text, "");
        let (_content, mut robot) = talk(&conversation)?;
        robot.wait_until("the silent shot", |robot| {
            shown(robot.tree()) == Shown::Talk
        })?;
        robot.wait(0.2)?;
        let play = play(&mut robot)?;
        let node = play.stepper.dialogue().ok_or("it is over")?.entry;
        assert_eq!(node, 0, "the silent shot is over already");
        assert!(!robot.sees("#hint"), "there is an empty panel");
        robot.expect("#line > Then come closer.")?.expect("#hint")?;
    }
    Ok(())
}

/// What someone says in passing takes neither the screen nor the keys.
#[test]
fn one_walks_on_while_someone_says_a_line_in_passing() -> Checked {
    let mut conversation = common::conversation();
    // Nothing to answer, and nothing after it.
    conversation.starting[0].index = Some(1);
    conversation.entries[1].delay = Some(20);
    say(&mut conversation.replies[1].text, "");
    let (_content, mut robot) = talk(&conversation)?;
    robot.wait_until("the line", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue().is_some())
    })?;
    robot.wait(0.2)?;
    let place = |robot: &mut Robot| -> Result<Vec3, BoxError> {
        let play = play(robot)?;
        let leader = play.stepper.leader_index().ok_or("nobody leads")?;
        Ok(play.position(leader))
    };
    let before = place(&mut robot)?;
    robot
        .hold(Key::KeyW, true)?
        .wait(1.0)?
        .hold(Key::KeyW, false)?;
    let after = place(&mut robot)?;
    let talk = play(&mut robot)?.stepper.dialogue();
    let kind = talk.map(|talk| talk.kind);
    assert_eq!(kind, Some(DialogueKind::Bark), "nobody speaks any more");
    assert_eq!(shown(robot.tree()), Shown::World);
    assert!(before.distance(after) > 0.5, "from {before} to {after}");
    Ok(())
}

#[test]
fn a_page_opens_at_once_when_a_conversation_has_ended() -> Checked {
    let (_content, mut robot) = talk(&common::conversation())?;
    wait_for_answers(&mut robot)?;
    robot.press("1")?;
    for _ in 0..2000 {
        if shown(robot.tree()) == Shown::World {
            break;
        }
        if play(&mut robot)?.stepper.dialogue_awaiting_reply() {
            robot.press("1")?;
        } else {
            robot.frame()?;
        }
    }
    assert_eq!(shown(robot.tree()), Shown::World);
    // In the very next frame.
    robot.press("KeyC")?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Character));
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
        .expect("Space: skip")?;
    assert!(!play(&mut robot)?.stepper.dialogue_awaiting_reply());
    // The next one ends the time that the line is given to be read.
    robot.press("Space")?;
    wait_for_answers(&mut robot)?;
    robot.expect("#reply 1")?.expect("#reply 2")?;
    look(&mut robot, "terminal")?;
    // The console is round the screen, and nothing of the area is seen beside it.
    let picture = robot.wait(0.3)?.picture()?;
    let (wide, high) = (picture.width, picture.height);
    let at = |x: f32, y: f32| picture.pixel((x * wide as f32) as u32, (y * high as f32) as u32);
    for (x, y) in [(0.01, 0.01), (0.99, 0.01), (0.01, 0.99), (0.99, 0.99)] {
        let corner = at(x, y);
        assert!(corner[..3].iter().all(|part| *part < 30), "{corner:?}");
    }
    let [red, _, blue, _] = at(0.19, 0.5);
    assert!(blue > 60 && blue > red, "the frame is pale steel");
    robot
        .press("Digit2")?
        .expect_gone("#terminal")?
        .wait_until("the world is back", |robot| {
            shown(robot.tree()) == Shown::World
        })?;
    Ok(())
}

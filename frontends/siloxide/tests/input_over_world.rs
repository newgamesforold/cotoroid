// SPDX-License-Identifier: GPL-3.0-or-later
//! What the keys and the pointer mean while something lies over the world, and whom of the party they look through.

use crate::common;
use crate::common::{Loads, tap};
use crate::minigame::made;
use crate::panels_hud::{doing, fighting};
use crate::party_common;
use crate::scripts_common::{E, St, TestModule, call, compile, d, s};
use cotoroid_formats::gff::ResRef;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::GameId;
use cotoroid_siloxide::area::cast::Cast;
use cotoroid_siloxide::area::{View, looked_through, party_covers};
use cotoroid_siloxide::menu::aim;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::story::{self, Part};
use cotoroid_siloxide::ui::hud::fight::Fight;
use cotoroid_siloxide::ui::{Page, Shown, shown};
use siloxide::app::MouseMode;
use siloxide::input::{MouseButton, PadButton};
use siloxide::prelude::*;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    let play = robot.tree().resource_mut::<Play>();
    play.ok_or_else(|| "there is no game".into())
}

/// The first creature that is there.
fn someone(robot: &mut Robot) -> Result<usize, BoxError> {
    let stepper = &play(robot)?.stepper;
    (0..stepper.entity_count())
        .find(|index| stepper.entity_kind(*index) == Some(EntityKind::Creature))
        .ok_or_else(|| "nobody is there".into())
}

fn address(robot: &mut Robot) -> Checked {
    let person = someone(robot)?;
    let error = |error| format!("{error:?}");
    play(robot)?.stepper.interact(person).map_err(error)?;
    Ok(())
}

fn wait_for_answers(robot: &mut Robot) -> Checked {
    robot.wait_until("an answer is awaited", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    // No answer is taken at once.
    robot.wait(0.5)?;
    Ok(())
}

fn talk() -> Result<(common::Content, Robot), BoxError> {
    let content = common::Content::talk_of(&common::conversation())?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    Ok((content, robot))
}

#[test]
fn escape_at_the_answers_opens_the_menu_and_leads_back() -> Checked {
    let (_content, mut robot) = talk()?;
    wait_for_answers(&mut robot)?;
    let node = play(&mut robot)?.stepper.dialogue().ok_or("over")?.node;
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Pause));
    let tick = play(&mut robot)?.stepper.tick();
    robot.wait(0.3)?;
    assert_eq!(play(&mut robot)?.stepper.tick(), tick, "the world goes on");
    robot.press("Escape")?.wait(0.3)?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    let now = play(&mut robot)?.stepper.dialogue().ok_or("over")?.node;
    assert_eq!(now, node);
    // What was said is still known.
    robot.press("KeyH")?.expect("#history > Is anyone there?")?;
    Ok(())
}

#[test]
fn going_back_on_the_gamepad_opens_no_menu_at_the_answers() -> Checked {
    let (_content, mut robot) = talk()?;
    wait_for_answers(&mut robot)?;
    tap(&mut robot, PadButton::East)?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    tap(&mut robot, PadButton::Start)?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Pause));
    Ok(())
}

#[test]
fn escape_that_closes_what_was_said_asks_nothing_about_skipping() -> Checked {
    let content = common::Content::scene()?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    robot.wait_until("a line", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue_can_skip())
    })?;
    robot.wait(0.1)?.press("KeyH")?.expect("#history")?;
    robot.press("Escape")?.wait(0.2)?;
    robot.expect_gone("#history")?;
    // The question would stay for a moment: waiting for it to go would tell nothing.
    assert!(!robot.sees("#skip"), "skipping was asked about");
    assert_eq!(shown(robot.tree()), Shown::Talk);
    Ok(())
}

#[test]
fn what_was_said_begins_anew_with_a_conversation_that_follows_at_once() -> Checked {
    let mut conversation = common::conversation();
    conversation.replies[1].script = Some(ResRef::new("syn_again"));
    let content = common::Content::talk_of(&conversation)?;
    let player = call("GetFirstPC", vec![]);
    let again = d("ActionStartConversation", vec![player, s("syn_dlg")]);
    content.add("syn_again.ncs", &compile(&[again]))?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    wait_for_answers(&mut robot)?;
    let first = play(&mut robot)?
        .stepper
        .dialogue()
        .ok_or("over")?
        .conversation;
    // "Farewell." ends it, and the script starts the next one.
    robot.press("2")?;
    robot.wait_until("another conversation", |robot| {
        let now = play(robot).ok().and_then(|play| play.stepper.dialogue());
        now.is_some_and(|now| now.conversation != first)
    })?;
    wait_for_answers(&mut robot)?;
    robot.press("KeyH")?.expect("#history > Is anyone there?")?;
    assert!(
        !robot.sees("Farewell."),
        "the last conversation is still told"
    );
    Ok(())
}

#[test]
fn a_call_is_written_over_a_conversation() -> Checked {
    let mut conversation = common::conversation();
    conversation.entries[1].script = Some(ResRef::new("syn_bark"));
    let content = common::Content::talk_of(&conversation)?;
    let mut texts = Tlk::new(0);
    texts.push(TlkRecord::with_text("Over here.")?);
    content.add("dialog.tlk", &texts.to_bytes()?)?;
    let player = call("GetFirstPC", vec![]);
    let bark = d("BarkString", vec![player, E::I(0)]);
    content.add("syn_bark.ncs", &compile(&[bark]))?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    wait_for_answers(&mut robot)?;
    robot.press("1")?;
    robot.wait(0.3)?.expect("#bark > Over here.")?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    Ok(())
}

#[test]
fn the_keys_of_the_world_do_nothing_while_a_page_is_open() -> Checked {
    let (_content, mut robot) = fighting(with_friend)?;
    robot.wait(0.3)?;
    let leader = play(&mut robot)?.stepper.leader_id();
    robot.press("KeyI")?.expect("#inventory")?;
    robot.press("Space")?.wait(0.1)?.press("Tab")?.wait(0.1)?;
    robot
        .press("Escape")?
        .expect_gone("#inventory")?
        .wait(0.2)?;
    let stepper = &play(&mut robot)?.stepper;
    assert!(!stepper.tactical_pause(), "Space paused the game");
    assert_eq!(stepper.leader_id(), leader, "Tab changed the leader");
    // In the world they work again.
    robot.press("Space")?.wait(0.2)?;
    assert!(play(&mut robot)?.stepper.tactical_pause());
    Ok(())
}

fn with_friend(module: &mut TestModule) {
    party_common::add_creature(module, "syn_friend", [4.0, 1.0, 0.0]);
    let friend = call("GetObjectByTag", vec![s("syn_friend")]);
    let joins = d("AddPartyMember", vec![E::I(2), friend]);
    module.script("syn_begin", vec![joins]);
}

/// Files of a module, by their names.
type Files = Vec<(&'static str, Vec<u8>)>;

/// A script that opens a lesson, and the files that it reads.
fn lesson() -> Result<(St, Files), BoxError> {
    let traits = GameId::K1.traits().tutorial;
    let (window, row) = traits.windows.ok_or("no lessons")?[0];
    let mut texts = Tlk::new(0);
    for text in ["", "Read this."] {
        texts.push(TlkRecord::with_text(text)?);
    }
    let column = format!("{}0", traits.message_column);
    let mut table = TwoDa::new(vec!["label".into(), column]);
    table.push_row(vec![Some(row.into()), Some("1".into())]);
    let files = vec![
        ("dialog.tlk", texts.to_bytes()?),
        ("tutorial.2da", table.to_binary()?),
    ];
    Ok((d("ShowTutorialWindow", vec![E::I(window)]), files))
}

#[test]
fn a_key_that_closes_a_window_does_not_pause_the_game() -> Checked {
    let (opens, files) = lesson()?;
    let mut module = TestModule::new();
    for (name, bytes) in files {
        module.file(name, bytes);
    }
    module.script("syn_begin", vec![opens]);
    module.on_module_load("syn_begin");
    let content = common::Content::of(module.files(), None)?;
    let mut robot = content.robot()?;
    robot.expect("#message")?;
    robot.wait(0.2)?.press("Space")?.expect_gone("#message")?;
    robot.wait(0.3)?;
    assert!(!play(&mut robot)?.stepper.tactical_pause());
    Ok(())
}

/// Turns the wheel in a corner and in the middle of the window. Returns how far that moved the camera, in metres.
fn zoomed(robot: &mut Robot, size: Vec2, lines: f32) -> Result<f32, BoxError> {
    fn eye(robot: &mut Robot) -> Result<Vec3, BoxError> {
        robot.wait(0.3)?;
        let view = robot.tree().resource::<View>().ok_or("no view")?;
        Ok(Vec3::from(view.camera.transform.translation))
    }
    let before = eye(robot)?;
    for at in [Vec2::splat(3.0), size / 2.0] {
        robot.game().wheel(at, Vec2::new(0.0, lines));
    }
    Ok(before.distance(eye(robot)?))
}

#[test]
fn the_wheel_moves_the_camera_only_while_nothing_is_open() -> Checked {
    // A room in which no wall holds the camera where it is.
    let content = common::Content::of(TestModule::new().files(), None)?;
    let mut robot = content.robot()?;
    robot.wait(1.0)?;
    for (key, page) in [
        ("KeyI", Page::Inventory),
        ("KeyJ", Page::Journal),
        ("KeyM", Page::Map),
        ("Escape", Page::Pause),
    ] {
        robot.press(key)?.wait(0.3)?;
        assert_eq!(shown(robot.tree()), Shown::Page(page));
        let moved = zoomed(&mut robot, content.size, -3.0)?;
        assert!(moved < 0.01, "{page:?}: the camera moved {moved} m");
        robot.press("Escape")?.wait(0.3)?;
        assert_eq!(shown(robot.tree()), Shown::World);
    }
    let moved = zoomed(&mut robot, content.size, -3.0)?;
    assert!(moved > 0.1, "the wheel does nothing in the world: {moved}");
    Ok(())
}

#[test]
fn a_window_at_the_start_of_a_race_holds_it_until_it_is_closed() -> Checked {
    let (opens, files) = lesson()?;
    let content = made::race_that(vec![opens], &files)?;
    let mut robot = content.robot()?;
    robot.wait_for_load("the race", |robot| {
        robot.sees("#hull") && story::tells(robot.tree(), Part::Window)
    })?;
    let tick = play(&mut robot)?.stepper.tick();
    robot.wait(0.5)?;
    assert_eq!(play(&mut robot)?.stepper.tick(), tick, "the race goes on");
    robot.click("Continue")?.wait(0.5)?;
    assert!(play(&mut robot)?.stepper.tick() > tick, "the race stands");
    Ok(())
}

/// Whether the companion is looked through, and how far they are before or behind the leader, along the view.
fn companion(robot: &mut Robot) -> Result<(bool, f32), BoxError> {
    let tree = robot.tree();
    let play = tree.resource::<Play>().ok_or("no game")?;
    let cast = tree.resource::<Cast>().ok_or("no cast")?;
    let stepper = &play.stepper;
    let leader = stepper.leader_id().ok_or("nobody leads")?;
    let mut party = stepper.control().party.clone();
    party.retain(|id| *id != leader);
    let friend = *party.first().ok_or("nobody follows")?;
    let camera = tree.global_transform(cast.camera);
    let (_, turn, eye) = camera.to_scale_rotation_translation();
    let depth = |id| -> Option<f32> {
        let holder = cast.members.get(stepper.index_of(id)?)?.holder;
        let feet = Vec3::from(tree.global_transform(holder).translation);
        Some((feet - eye).dot(turn * Vec3::NEG_Z))
    };
    let nearer = depth(leader).ok_or("no leader")? - depth(friend).ok_or("no friend")?;
    Ok((looked_through(tree, stepper).contains(&friend), nearer))
}

#[test]
fn a_companion_who_walks_before_the_leader_is_looked_through() -> Checked {
    let (_content, mut robot) = fighting(|module| {
        crate::interact_common::move_object(module, "Creature List", 0, 40.0, 40.0);
        with_friend(module);
    })?;
    robot.wait(0.5)?;
    let mut seen = [false; 2];
    for _ in 0..40 {
        let (through, nearer) = companion(&mut robot)?;
        // The height above the feet adds a little to the depth of both alike.
        if (nearer - 0.5).abs() > 0.05 {
            assert_eq!(through, nearer > 0.5, "{nearer} m before the leader");
            seen[usize::from(through)] = true;
        }
        robot.hold(Key::KeyE, true)?.wait(0.2)?;
        robot.hold(Key::KeyE, false)?.wait(0.05)?;
    }
    assert_eq!(seen, [true; 2], "the camera did not get to both sides");
    Ok(())
}

#[test]
fn the_party_is_looked_through_in_a_fight() -> Checked {
    let (_content, mut robot) = fighting(with_friend)?;
    robot.wait(0.3)?;
    // A use of the enemy is an attack.
    address(&mut robot)?;
    robot.wait_until("a fight", |robot| {
        let fight = robot.tree().resource::<Fight>();
        fight.is_some_and(|fight| fight.rows.iter().any(|row| row.in_combat))
    })?;
    let tree = robot.tree();
    let stepper = &tree.resource::<Play>().ok_or("no game")?.stepper;
    let party = stepper.control().party.clone();
    assert_eq!(looked_through(tree, stepper), party);
    Ok(())
}

#[test]
fn a_click_while_planning_with_mouse_look_only_chooses_the_enemy() -> Checked {
    let (content, mut robot) = fighting(|_| ())?;
    robot.wait(0.3)?;
    aim::allow(robot.tree(), true);
    robot.wait_until("the mouse looks", |robot| {
        robot.game().window().mouse_mode() == MouseMode::Captured
    })?;
    robot
        .press("Space")?
        .wait_until("the pointer is there", |robot| {
            robot.game().window().mouse_mode() == MouseMode::Free
        })?;
    let enemy = someone(&mut robot)?;
    let place = play(&mut robot)?.position(enemy) + Vec3::Y;
    let camera = robot.tree().resource::<View>().ok_or("no view")?.camera;
    let at = camera.project(place, content.size).ok_or("not seen")?;
    robot.hover_at(at)?.wait(0.1)?;
    let hovered = robot
        .tree()
        .resource::<View>()
        .and_then(|view| view.hovered);
    assert_eq!(
        hovered,
        play(&mut robot)?.stepper.entity_id(enemy),
        "at {at}"
    );
    robot.click_at(MouseButton::Left, at)?.wait(0.2)?;
    let id = play(&mut robot)?.stepper.entity_id(enemy);
    let chosen = robot.tree().resource::<View>().ok_or("no view")?.selected;
    assert_eq!(chosen, id);
    assert!(doing(&mut robot)?.is_empty(), "an order was given");
    Ok(())
}

#[test]
fn a_menu_of_a_computer_that_was_answered_is_answered_at_once() -> Checked {
    let mut conversation = common::conversation();
    conversation.header.conversation_type = Some(1);
    // The first answer leads back to where one was.
    let links = conversation.replies[0].entry_links.as_mut();
    links.ok_or("no way on")?[0].index = Some(0);
    let content = common::Content::talk_of(&conversation)?;
    let mut robot = content.robot()?;
    address(&mut robot)?;
    let node = |robot: &mut Robot| play(robot).ok()?.stepper.dialogue().map(|view| view.node);
    let is_asking = |robot: &mut Robot| {
        robot.sees("#reply 1")
            && play(robot).is_ok_and(|play| play.stepper.dialogue_awaiting_reply())
    };
    robot.wait_until("the menu", is_asking)?;
    robot.wait(1.0)?;
    let first = node(&mut robot).ok_or("over")?;
    robot.press("1")?;
    robot.wait_until("the menu again", |robot| {
        node(robot).is_some_and(|now| now != first) && is_asking(robot)
    })?;
    // Sooner than a line that was never seen can be answered.
    robot.frame()?;
    let second = node(&mut robot).ok_or("over")?;
    robot.press("1")?.wait(0.1)?;
    assert_ne!(
        node(&mut robot).ok_or("over")?,
        second,
        "the answer was not taken"
    );
    Ok(())
}

#[test]
fn the_bars_of_a_scene_slide_in() -> Checked {
    let (_content, mut robot) = talk()?;
    robot.wait_until("the conversation", |robot| {
        shown(robot.tree()) == Shown::Talk
    })?;
    let bars = |robot: &mut Robot| {
        robot
            .tree()
            .resource::<Fight>()
            .map_or(0.0, |fight| fight.letterbox)
    };
    robot.frame()?;
    let early = bars(&mut robot);
    assert!(
        early > 0.0 && early < 1.0,
        "they are there at once: {early}"
    );
    robot.wait(0.6)?;
    assert!((bars(&mut robot) - 1.0).abs() < 0.001);
    Ok(())
}

/// The interface is laid out in whole units, which seldom fill a window to its last pixel.
#[test]
fn the_bars_of_a_scene_reach_the_edges_at_every_interface_scale() -> Checked {
    let (_content, mut robot) = talk()?;
    robot.wait_until("the conversation", |robot| {
        shown(robot.tree()) == Shown::Talk
    })?;
    robot.wait(0.6)?;
    // What is behind them is dark itself.
    let root = robot.tree().root();
    let light = color_area(Color::WHITE)
        .at(0.0, 0.0, 9000.0, 9000.0)
        .untouchable();
    let light = robot.tree().add(root, light);
    robot.tree().move_child(light, 0);
    let mut bare = Vec::new();
    for size in [Vec2::new(1366.0, 768.0), Vec2::new(2560.0, 1440.0)] {
        robot.game().window().set_size(size);
        for percent in [75, 85, 100, 115, 130, 150] {
            robot.tree().set_ui_scale(percent as f32 / 100.0);
            robot.wait(0.1)?;
            let picture = robot.picture()?;
            let (width, height) = (picture.width, picture.height);
            let is_black = |x: u32, y: u32| picture.pixel(x, y)[..3] == [0, 0, 0];
            assert!(!is_black(width / 2, height / 2), "the light is not seen");
            let rows = (height - 4..height).filter(|y| !is_black(width / 2, *y));
            let columns = (width - 4..width).filter(|x| !is_black(*x, 1));
            let (rows, columns) = (rows.count(), columns.count());
            if rows + columns > 0 {
                bare.push((height, percent, rows, columns));
            }
        }
    }
    assert!(
        bare.is_empty(),
        "not covered, as (height, scale, rows, columns): {bare:?}"
    );
    Ok(())
}

#[test]
fn the_aim_does_not_mean_what_a_body_of_the_party_hides() -> Checked {
    let (_content, mut robot) = fighting(|module| {
        crate::interact_common::move_object(module, "Creature List", 0, 40.0, 40.0);
    })?;
    robot.wait(0.5)?;
    let tree = &*robot.tree();
    let play = tree.resource::<Play>().ok_or("no game")?;
    let cast = tree.resource::<Cast>().ok_or("no cast")?;
    let leader = play.stepper.leader_index().ok_or("nobody leads")?;
    let camera = tree.global_transform(cast.camera);
    let eye = Vec3::from(camera.translation);
    let body = play.position(leader) + Vec3::Y;
    let behind = body + (body - eye).normalize() * 2.0;
    let none = usize::MAX;
    assert!(party_covers(tree, &play.stepper, &[], none, behind));
    let beside = behind + camera.to_scale_rotation_translation().1 * Vec3::X * 4.0;
    assert!(!party_covers(tree, &play.stepper, &[], none, beside));
    // Their own point is not hidden by them, and a body that is looked through hides nothing.
    assert!(!party_covers(tree, &play.stepper, &[], leader, behind));
    let through = play.stepper.control().party.clone();
    assert!(!party_covers(tree, &play.stepper, &through, none, behind));
    Ok(())
}

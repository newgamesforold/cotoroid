// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game tells between the scenes. The module is that of the core's own tests, with a script for what is to happen.

use crate::common;
use crate::people_stage::beep;
use crate::scripts_common::{E, St, TestModule, d, s};
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::GameId;
use cotoroid_siloxide::menu::loading;
use cotoroid_siloxide::menu::title::Title;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::story::{self, Part, film, seen};
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common::install::Install;

type Checked = Result<(), BoxError>;

/// A module whose first script does this, and the texts of the game.
fn module(body: Vec<St>, texts: &[&str]) -> Result<TestModule, BoxError> {
    let mut module = TestModule::new();
    let mut talk = Tlk::new(0);
    for text in texts {
        talk.push(TlkRecord::with_text(text)?);
    }
    module.file("dialog.tlk", talk.to_bytes()?);
    module.script("syn_begin", body);
    module.on_module_load("syn_begin");
    Ok(module)
}

fn content(module: &TestModule) -> Result<common::Content, BoxError> {
    let mut content = common::Content::of(module.files(), None)?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(480.0, 270.0);
    }
    Ok(content)
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration story::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.1)?.save_picture(file)?;
    }
    Ok(())
}

fn play(robot: &mut Robot) -> Result<&mut Play, BoxError> {
    robot
        .tree()
        .resource_mut::<Play>()
        .ok_or_else(|| "there is no game".into())
}

/// Whether a part of the story is over everything within a moment.
fn wait_for(robot: &mut Robot, part: Part) -> Checked {
    robot.wait_until("a part of the story", |robot| {
        story::tells(robot.tree(), part)
    })?;
    Ok(())
}

#[test]
fn lessons_and_messages_come_one_after_the_other_while_the_world_waits() -> Checked {
    let traits = GameId::K1.traits().tutorial;
    let (window, row) = traits.windows.ok_or("no lessons")?[0];
    let mut module = module(
        vec![d("ShowTutorialWindow", vec![E::I(window)])],
        &["", "Press <ActionUp> to walk.", "Then look around."],
    )?;
    let pages = [0, 1].map(|page| format!("{}{page}", traits.message_column));
    let mut table = TwoDa::new(vec!["label".into(), pages[0].clone(), pages[1].clone()]);
    table.push_row(vec![Some(row.into()), Some("1".into()), Some("2".into())]);
    module.file("tutorial.2da", table.to_binary()?);
    let content = content(&module)?;
    let mut robot = content.robot()?;

    robot
        .expect("#message > Tutorial")?
        .expect("Press W to walk.")?
        .expect("Then look around.")?;
    look(&mut robot, "lesson")?;
    let tick = play(&mut robot)?.stepper.tick();
    // The key that closes it does nothing else, and neither does any other key.
    robot.press("KeyI")?.wait(0.3)?.expect("#message")?;
    assert_eq!(play(&mut robot)?.stepper.tick(), tick);
    robot.press("Escape")?.expect_gone("#message")?.wait(0.3)?;
    assert!(!robot.sees("Paused") && !robot.sees("#inventory"));
    assert!(play(&mut robot)?.stepper.tick() > tick);
    assert!(!story::holds_keys(robot.tree()));
    Ok(())
}

#[test]
fn a_film_is_shown_before_what_comes_with_it_and_is_remembered() -> Checked {
    let module = module(vec![d("PlayMovie", vec![s("Syn_Film")])], &[])?;
    let mut content = content(&module)?;
    content.add_film("syn_film", &common::film::film(100))?;
    content.allowed.push("the film nothing cannot be shown");
    // The loading screen stays behind the film, so the film is the first thing there is to wait for.
    let mut robot = content.robot_covered(|_| {})?;
    wait_for(&mut robot, Part::Film)?;
    // Another thread reads its pictures, for as long as that takes.
    robot.wait_until("the film's first picture", |robot| {
        robot
            .picture()
            .is_ok_and(|picture| picture.pixel(picture.width / 2, picture.height / 5)[1] > 100)
    })?;
    look(&mut robot, "film")?;
    let picture = robot.picture()?;
    let (width, height) = (picture.width, picture.height);
    let light =
        |x: f32, y: f32| picture.pixel((width as f32 * x) as u32, (height as f32 * y) as u32)[1];
    // The film is square, so there is black beside it.
    assert!(light(0.5, 0.2) > 100, "the upper half is light");
    assert!(light(0.5, 0.8) < 20 && light(0.1, 0.2) < 20);
    let tick = play(&mut robot)?.stepper.tick();
    robot.press("Escape")?.wait(0.3)?;
    assert!(!story::holds_keys(robot.tree()) && !robot.sees("Paused"));
    assert!(play(&mut robot)?.stepper.tick() > tick);
    let list = |robot: &mut Robot| {
        let seen = robot.tree().resource::<seen::Seen>();
        seen.map(|seen| seen.list("k1").to_vec())
    };
    assert_eq!(list(&mut robot), Some(vec!["syn_film".to_owned()]));

    // Once more, as from the title. One that is not there is left out.
    film::show(robot.tree(), &["nothing", "syn_film"], true);
    assert!(film::is_showing(robot.tree()));
    wait_for(&mut robot, Part::Film)?;
    robot.press("Space")?.wait(0.2)?;
    assert!(!film::is_showing(robot.tree()));
    Ok(())
}

#[test]
fn the_loading_screen_waits_for_the_first_picture_after_a_film_not_under_it() -> Checked {
    let module = module(vec![d("PlayMovie", vec![s("syn_film")])], &[])?;
    let content = content(&module)?;
    content.add_film("syn_film", &common::film::film(100))?;
    let mut robot = content.robot_covered(|_| {})?;
    wait_for(&mut robot, Part::Film)?;
    // Longer than the first picture is waited for.
    robot.wait(3.0)?;
    assert!(film::is_showing(robot.tree()));
    assert!(loading::is_covering(robot.tree()));
    robot.press("Escape")?;
    // The page does not flash up between the film and the first picture.
    let mut frames = 0;
    while loading::is_covering(robot.tree()) {
        if !film::is_showing(robot.tree()) {
            assert!(loading::is_black(robot.tree()) && !robot.sees("Loading"));
            frames += 1;
        }
        robot.frame()?;
        assert!(frames < 2000, "the screen never goes");
    }
    assert!(frames > 0, "the screen went with the film");
    Ok(())
}

#[test]
fn the_title_comes_after_its_films_and_shows_them_again() -> Checked {
    let mut install = Install::new()?;
    // The others are not there, and are left out.
    install.allow("no such movie");
    let films = install.folder().join("game/movies");
    std::fs::create_dir_all(&films)?;
    for name in ["legal", "leclogo"] {
        std::fs::write(films.join(format!("{name}.bik")), common::film::film(600))?;
    }
    let is_ready = |robot: &mut Robot| {
        robot
            .tree()
            .resource::<Title>()
            .is_some_and(|title| title.can_be_used())
    };
    let mut robot = install.robot()?;
    wait_for(&mut robot, Part::Film)?;
    // Longer than the title takes to come.
    robot.wait(1.0)?;
    assert!(!is_ready(&mut robot));
    let screen = |robot: &mut Robot| {
        let tree = robot.tree();
        tree.find_anywhere(tree.root(), "film")
    };
    let first = screen(&mut robot);
    robot.press("Escape")?.wait(0.2)?;
    let second = screen(&mut robot);
    assert!(second.is_some() && second != first, "there are two");
    robot.press("Space")?;
    robot.wait_until("the title", is_ready)?;
    assert!(!film::is_showing(robot.tree()));
    let tree = robot.tree();
    let focused = tree.focused().map(|node| tree.name(node).to_owned());
    assert_eq!(focused.as_deref(), Some("New Game"));
    robot.click("Movies")?.expect("LucasArts")?;
    look(&mut robot, "films")?;
    robot.click("Legal notice")?;
    wait_for(&mut robot, Part::Film)?;
    robot
        .press("Escape")?
        .wait(0.3)?
        .expect("#films page")?
        .press("Escape")?
        .expect_gone("#films page")?;
    drop(robot);

    // Once is enough, unless the player wants them every time.
    let mut robot = install.robot()?;
    robot.wait_until("the title", is_ready)?;
    robot.click("Movies")?.expect("Legal notice")?;
    Ok(())
}

#[test]
fn a_film_that_is_missing_does_not_hold_the_world_up() -> Checked {
    let module = module(vec![d("PlayMovie", vec![s("syn_gone")])], &[])?;
    let mut content = content(&module)?;
    content.allowed.push("the film syn_gone cannot be shown");
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    assert!(play(&mut robot)?.stepper.tick().0 > 10);
    Ok(())
}

#[test]
fn the_names_go_up_at_the_end_and_then_one_can_leave() -> Checked {
    let body = vec![
        d("StartCreditSequence", vec![E::I(0)]),
        d("EndGame", vec![E::I(0)]),
    ];
    let mut module = module(body, &["", "Someone", "Someone else"])?;
    let mut table = TwoDa::new(vec!["name".into()]);
    for row in ["1", "2"] {
        table.push_row(vec![Some(row.into())]);
    }
    module.file("credits.2da", table.to_binary()?);
    let mut content = content(&module)?;
    // The title comes afterwards, and there is no installed game that could be begun there.
    content
        .allowed
        .extend([common::NO_NAMES, common::NO_MUSIC, "no game can be begun"]);
    let mut robot = content.robot()?;
    wait_for(&mut robot, Part::Ending)?;
    robot.wait_until("the names", |robot| robot.sees("Someone else"))?;
    robot.wait(6.0)?;
    look(&mut robot, "credits")?;
    // Any key will do.
    robot
        .press("A")?
        .expect("The end.")?
        .expect("Main menu")?
        .expect("Quit to desktop")?
        .expect_gone("Someone else")?;
    look(&mut robot, "the_end")?;
    robot.press("Escape")?.wait(0.2)?.expect("The end.")?;
    robot.click("Main menu")?;
    robot.wait_until("the title", |robot| {
        robot.tree().resource::<Title>().is_some()
    })?;
    assert!(!story::holds_keys(robot.tree()));
    Ok(())
}

#[test]
fn escape_twice_skips_a_scene_up_to_the_next_question() -> Checked {
    let content = common::Content::scene()?;
    let mut robot = content.robot()?;
    let stepper = &mut play(&mut robot)?.stepper;
    let person = (0..stepper.entity_count())
        .find(|index| stepper.entity_kind(*index) == Some(cotoroid_protocol::EntityKind::Creature))
        .ok_or("nobody is there")?;
    stepper
        .interact(person)
        .map_err(|error| format!("{error:?}"))?;
    robot.wait_until("a line", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue_can_skip())
    })?;
    // The keys of a conversation work from the next frame on.
    robot
        .wait(0.1)?
        .press("Escape")?
        .expect("Press Escape again to skip")?;
    look(&mut robot, "skip")?;
    robot.wait(2.2)?.expect_gone("#skip")?;
    robot.press("Escape")?.expect("#skip")?.press("Escape")?;
    robot.wait_until("the question", |robot| {
        play(robot).is_ok_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot
        .wait(0.2)?
        .expect_gone("#skip")?
        .expect("Is anyone there?")?;
    assert!(!story::holds_keys(robot.tree()));
    Ok(())
}

#[test]
fn the_music_of_the_title_waits_while_a_film_is_shown() -> Checked {
    let mut install = Install::new()?;
    install.allow("no such movie");
    let films = install.folder().join("game/movies");
    std::fs::create_dir_all(&films)?;
    std::fs::write(films.join("legal.bik"), common::film::film(600))?;
    let music = install.folder().join("game/Override/mus_theme_cult.wav");
    std::fs::write(music, beep(3000))?;
    let mut robot = install.robot()?;
    wait_for(&mut robot, Part::Film)?;
    let loudest = |robot: &mut Robot| -> Result<f32, BoxError> {
        robot.record_sound().wait(1.0)?;
        let sound = robot.recorded_sound();
        Ok(sound.iter().flatten().fold(0.0, |a: f32, b| a.max(b.abs())))
    };
    assert_eq!(loudest(&mut robot)?, 0.0, "under the film");
    robot.press("Escape")?;
    robot.wait_until("the title", |robot| {
        let title = robot.tree().resource::<Title>();
        title.is_some_and(Title::can_be_used)
    })?;
    assert!(loudest(&mut robot)? > 0.01, "there is no music");

    // The same for a film that is seen again.
    film::show(robot.tree(), &["legal"], true);
    wait_for(&mut robot, Part::Film)?;
    assert_eq!(loudest(&mut robot)?, 0.0, "under the film");
    robot.press("Escape")?.wait(0.2)?;
    assert!(loudest(&mut robot)? > 0.01, "the music does not come back");
    Ok(())
}

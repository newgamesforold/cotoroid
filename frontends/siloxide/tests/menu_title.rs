// SPDX-License-Identifier: GPL-3.0-or-later
//! The title, the way into a game and back, played by a robot.

use crate::common;
use crate::common::Loads;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::menu::loading::Veiled;
use cotoroid_siloxide::menu::title::Title;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::theme::COLORS;
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common::install::Install;

type Checked = Result<(), BoxError>;

fn is_playing(robot: &mut Robot) -> bool {
    let tree = robot.tree();
    tree.resource::<View>().is_some_and(|view| view.ready)
        && tree
            .find_anywhere(tree.root(), "loading")
            .is_some_and(|cover| !tree.visible(cover))
}

/// Wait until the title takes what is typed.
fn at_title(robot: &mut Robot) -> Result<&mut Robot, BoxError> {
    Ok(robot.wait_for_title()?)
}

#[test]
fn a_game_begins_at_the_title_and_leads_back_to_it() -> Checked {
    let install = Install::new()?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?
        .expect("KNIGHTS OF THE OLD REPUBLIC")?
        .expect_gone("Continue")?
        .expect("No saves yet")?
        .click("New Game")?;
    robot.wait_for_load("the game", is_playing)?;
    assert!(robot.tree().resource::<Title>().is_none());
    robot
        .press("Escape")?
        .click("Save")?
        .fill("#name", "first")?
        .click("#save")?
        .expect_gone("#save page")?;
    robot.press("Escape")?.click("Quit")?.click("Main menu")?;
    at_title(&mut robot)?;
    assert!(robot.tree().resource::<Play>().is_none());
    assert!(robot.tree().resource::<View>().is_none());

    // What was saved is offered at once.
    robot
        .click("Load")?
        .expect("#load page")?
        .expect_gone("No picture")?
        .press("Escape")?
        .expect_gone("#load page")?;
    robot.expect("Continue")?.click("Continue")?;
    robot.wait_for_load("the saved game", is_playing)?;
    let play = robot.tree().resource::<Play>().ok_or("no game")?;
    assert!(play.save_origin.run.is_some());
    Ok(())
}

#[test]
fn the_loading_screen_is_black_with_a_bar_in_the_colour_of_the_pages() -> Checked {
    let install = Install::new()?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.click("New Game")?;
    robot.wait_until("the loading screen", |robot| {
        robot.tree().resource::<Veiled>() == Some(&Veiled(true)) && robot.sees("Loading")
    })?;
    // The game is read by the clock on the wall, which these frames run ahead of.
    robot.wait_for_load("something of the bar", |robot| {
        let tree = robot.tree();
        let cover = tree.find_anywhere(tree.root(), "loading");
        cover
            .and_then(|cover| tree.find_anywhere(cover, "bar"))
            .and_then(|bar| tree.get::<Progress>(bar))
            .is_some_and(|bar| bar.range.value > 0.1)
    })?;
    assert_eq!(robot.tree().resource::<Veiled>(), Some(&Veiled(true)));
    let picture = robot.picture()?;
    let (width, height) = (picture.width, picture.height);
    for (x, y) in [
        (2, 2),
        (width - 3, 2),
        (2, height - 3),
        (width / 2, height / 4),
    ] {
        assert_eq!(picture.pixel(x, y)[..3], [0, 0, 0], "at {x}, {y}");
    }
    let own = COLORS.lit[0];
    let is_bar = |x, y| {
        let seen = picture.pixel(x, y);
        let wanted = [own.r, own.g, own.b];
        (0..3).all(|at| seen[at].abs_diff(wanted[at]) <= 3)
    };
    assert!((0..height).any(|y| (0..width).any(|x| is_bar(x, y))));
    Ok(())
}

#[test]
fn the_menu_is_used_with_the_keys_alone() -> Checked {
    let install = Install::new()?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?;
    let focused = |robot: &mut Robot| {
        let tree = robot.tree();
        tree.focused().map(|node| tree.name(node).to_owned())
    };
    assert_eq!(focused(&mut robot).as_deref(), Some("New Game"));
    // Nothing can be loaded, so that line is left out. After the last comes the first.
    robot.press("ArrowDown")?;
    assert_eq!(focused(&mut robot).as_deref(), Some("Settings"));
    for _ in ["Movies", "Mods", "Quit", "New Game"] {
        robot.press("ArrowDown")?;
    }
    assert_eq!(focused(&mut robot).as_deref(), Some("New Game"));
    robot.press("ArrowUp")?;
    assert_eq!(focused(&mut robot).as_deref(), Some("Quit"));
    robot
        .press("ArrowUp")?
        .press("ArrowUp")?
        .press("ArrowUp")?
        .press("Enter")?
        .expect("#settings")?
        .press("Escape")?
        .expect_gone("#settings")?
        .wait(0.1)?;
    assert_eq!(focused(&mut robot).as_deref(), Some("Settings"));
    Ok(())
}

#[test]
fn what_cannot_be_played_is_said() -> Checked {
    let mut install = Install::new()?;
    install.allow("required resource container missing: chitin.key");
    std::fs::remove_file(install.folder().join("game/chitin.key"))?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?;
    let title = robot.tree().resource::<Title>().ok_or("no title")?;
    assert!(!title.problem().is_empty());
    let problem = title.problem().to_owned();
    robot.expect(&problem)?;

    // A module that is not there leads to the title as well.
    let mut install = Install::new()?;
    install.allow("module `nowhere`");
    let options = Options {
        module: "nowhere".to_owned(),
        ..install.options()
    };
    let mut robot = install.robot_with(options)?;
    at_title(&mut robot)?;
    let title = robot.tree().resource::<Title>().ok_or("no title")?;
    assert!(title.notice().contains("nowhere"), "{}", title.notice());
    Ok(())
}

#[test]
fn a_save_can_be_named_on_the_command_line() -> Checked {
    let install = Install::new()?;
    let options = Options {
        module: cotoroid_core::synthetic::SYNTHETIC_MODULE.to_owned(),
        ..install.options()
    };
    let mut robot = install.robot_with(options)?;
    robot.wait_for_load("the module", is_playing)?;
    robot.press("F5")?;
    let saves = cotoroid_siloxide::saving::list(robot.tree())?;
    assert_eq!(saves.len(), 1);
    drop(robot);
    let options = Options {
        load: Some(saves[0].file.clone()),
        ..install.options()
    };
    let mut robot = install.robot_with(options)?;
    robot.wait_for_load("the save", is_playing)?;
    Ok(())
}

/// Not a check, but a way to look at the pages: `COTOROID_PICTURES=folder cargo test --test integration menu_title:: -- --ignored`.
#[test]
#[ignore = "it writes files for someone to look at"]
fn pictures() -> Checked {
    let folder = std::path::PathBuf::from(std::env::var("COTOROID_PICTURES")?);
    let mut content = common::Content::hall()?;
    content.size = Vec2::new(1280.0, 720.0);
    let install = Install::of(content)?;
    let mut robot = install.robot()?;
    at_title(&mut robot)?.save_picture(folder.join("title.png"))?;
    robot
        .click("Settings")?
        .expect("#settings")?
        .wait(0.2)?
        .save_picture(folder.join("title_settings.png"))?
        .click("Keys")?
        .wait(0.2)?
        .save_picture(folder.join("title_keys.png"))?;
    robot.press("Escape")?.wait(0.2)?.click("New Game")?;
    robot
        .wait(0.7)?
        .save_picture(folder.join("title_loading.png"))?;
    robot.wait_for_load("the game", is_playing)?;
    robot.press("F5")?.press("Escape")?;
    robot.click("Save")?.wait(0.2)?;
    robot.save_picture(folder.join("save.png"))?;
    robot
        .fill("#name", "before the duel")?
        .click("#save")?
        .press("Escape")?
        .wait(0.2)?
        .save_picture(folder.join("pause.png"))?
        .click("Quit")?
        .wait(0.2)?
        .save_picture(folder.join("quit.png"))?
        .click("Main menu")?;
    at_title(&mut robot)?
        .save_picture(folder.join("title_again.png"))?
        .click("Load")?
        .wait(0.2)?
        .save_picture(folder.join("title_load.png"))?;
    Ok(())
}

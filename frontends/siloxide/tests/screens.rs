// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn over the world, used the way a player does.

use crate::common;
use crate::common::Loads;
use cotoroid_frontend::session_save::{SaveListing, list_saves};
use cotoroid_protocol::EntityKind;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, open, shown};
use siloxide::input::MouseButton;
use siloxide::prelude::*;
use siloxide::render::Projection;
use siloxide::settings::{SettingValue, SettingsTree};
use siloxide::testing::Robot;
use siloxide::ui::{Control, FocusMode, Scroll};

type Checked = Result<(), BoxError>;

#[test]
fn each_page_opens_and_closes_with_its_key_and_the_world_waits() -> Checked {
    let content = common::Content::new()?;
    let mut robot = content.robot()?;
    let pages = [
        ("KeyI", Page::Inventory, "#inventory"),
        ("KeyC", Page::Character, "#character"),
        ("KeyJ", Page::Journal, "#journal"),
        ("KeyK", Page::Abilities, "#abilities"),
        ("KeyL", Page::Log, "#log"),
        ("KeyM", Page::Map, "#map"),
        ("Escape", Page::Pause, "#pause"),
    ];
    for (key, page, name) in pages {
        assert_eq!(shown(robot.tree()), Shown::World);
        robot.press(key)?.expect(name)?;
        assert_eq!(shown(robot.tree()), Shown::Page(page));
        let tick = |tree: &Tree| tree.resource::<Play>().map(|play| play.stepper.tick());
        let before = tick(robot.tree());
        robot.wait(0.3)?;
        assert_eq!(
            tick(robot.tree()),
            before,
            "the world goes on behind {name}"
        );
        robot.press(key)?.expect_gone(name)?;
        robot.wait(0.3)?;
        assert!(
            tick(robot.tree()) > before,
            "the world does not go on after {name}"
        );
    }
    Ok(())
}

/// What the player can use and only sees in part or not at all, though nothing scrolls there.
fn cut_off(tree: &Tree) -> Vec<String> {
    let all = tree.iter::<Control>().filter(|(node, control)| {
        let takes = control.focus == FocusMode::All && !control.disabled;
        let scrolls = || {
            let mut above = tree.ancestors(*node);
            above.any(|above| tree.get::<Scroll>(above).is_some())
        };
        takes && tree.can_reach(*node) && !scrolls()
    });
    let mut found = Vec::new();
    for (node, _) in all {
        let Some(whole) = tree.window_rect(node).map(|rect| rect.size()) else {
            continue;
        };
        let seen = tree.visible_rect(node);
        let seen = seen.map_or(Vec2::ZERO, |rect| rect.size());
        if (whole - seen).max_element() > 2.0 {
            let name = tree.label_of(node).unwrap_or_default();
            found.push(format!("{name:?}: {seen} of {whole}"));
        }
    }
    found
}

#[test]
fn everything_can_be_reached_with_the_largest_interface() -> Checked {
    let mut content = common::Content::new()?;
    content.size = Vec2::new(640.0, 360.0);
    content.allowed.push(common::NO_NAMES);
    let mut robot = content.robot()?;
    robot.press("F5")?.expect("Game saved")?;
    robot
        .tree()
        .set_setting("graphics.ui_scale", SettingValue::Choice("150".to_owned()));
    robot.wait(0.3)?;
    let mut wrong = Vec::new();
    for page in [
        Page::Pause,
        Page::Save,
        Page::Load,
        Page::Inventory,
        Page::Character,
        Page::Abilities,
        Page::Journal,
        Page::Log,
        Page::Map,
        Page::Settings,
        Page::Party,
        Page::Bar,
        Page::Forms,
        Page::Report,
    ] {
        open(robot.tree(), Some(page));
        robot.wait(0.3)?;
        assert_eq!(shown(robot.tree()), Shown::Page(page));
        if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
            let file = std::path::Path::new(&folder).join(format!("largest {page:?}.png"));
            robot.save_picture(file)?;
        }
        let own = cut_off(robot.tree());
        wrong.extend(own.into_iter().map(|one| format!("{page:?}: {one}")));
    }
    assert!(wrong.is_empty(), "cut off:\n{}", wrong.join("\n"));
    Ok(())
}

fn talk_to_someone(robot: &mut Robot) -> Checked {
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let someone = play
        .stepper
        .module_view()
        .ok_or("no module")?
        .entities
        .iter();
    let someone = someone
        .filter(|one| one.kind == EntityKind::Creature)
        .map(|one| one.id)
        .next();
    let someone = someone
        .and_then(|one| play.stepper.index_of(one))
        .ok_or("nobody is there")?;
    play.stepper
        .interact(someone)
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn a_conversation_is_read_and_answered() -> Checked {
    let content = common::Content::talk()?;
    let mut robot = content.robot()?;
    talk_to_someone(&mut robot)?;
    robot
        .expect("Is anyone there?")?
        .expect("#reply 1 > I am.")?
        .expect("#reply 2 > Farewell.")?;
    assert_eq!(shown(robot.tree()), Shown::Talk);
    // Once the answers can be given, they stay shut for a moment more.
    robot.wait_until("an answer is awaited", |robot| {
        robot
            .tree()
            .resource::<Play>()
            .is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot
        .press("Digit1")?
        .wait(0.5)?
        .expect("Is anyone there?")?;
    robot.press("Digit1")?.expect("Then come closer.")?;
    robot
        .press("KeyH")?
        .expect("#history > Is anyone there?")?
        .expect("YOU \u{2014} I am.")?
        .press("KeyH")?
        .expect_gone("Is anyone there?")?;
    robot.wait_until("an answer is awaited", |robot| {
        robot
            .tree()
            .resource::<Play>()
            .is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot
        .wait(0.5)?
        .click("#reply 1")?
        .expect_gone("#talk > Farewell.")?;
    robot.wait_until("the world is back", |robot| {
        shown(robot.tree()) == Shown::World
    })?;
    Ok(())
}

/// The angle of view in degrees, and how near the camera shows things.
fn lens(robot: &mut Robot) -> Result<(f32, f32), BoxError> {
    let view = robot.tree().resource::<View>().ok_or("there is no view")?;
    match view.camera.projection {
        Projection::Perspective { fov_y } => Ok((fov_y.to_degrees().round(), view.camera.near)),
        Projection::Orthographic { .. } => Err("the picture has no depth".into()),
    }
}

#[test]
fn the_story_sees_past_what_its_camera_stands_in() -> Checked {
    let content = common::Content::talk()?;
    let mut robot = content.robot()?;
    let own = lens(&mut robot)?;
    assert_eq!(own, (55.0, 0.1));
    talk_to_someone(&mut robot)?;
    robot.expect("Is anyone there?")?.wait(0.2)?;
    // A placed camera can stand inside a console, whose rim must not be in the picture.
    assert_eq!(lens(&mut robot)?.1, 0.25);
    robot.wait_until("an answer is awaited", |robot| {
        robot
            .tree()
            .resource::<Play>()
            .is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot.wait(0.5)?.press("Digit2")?;
    robot.wait_until("the player has the camera again", |robot| {
        lens(robot).is_ok_and(|lens| lens == own)
    })?;
    Ok(())
}

fn loudness(robot: &mut Robot) -> Result<f32, BoxError> {
    // What is still under way is not what is asked for.
    robot.wait(0.1)?.record_sound().wait(0.2)?;
    Ok(robot
        .recorded_sound()
        .iter()
        .flatten()
        .fold(0.0, |most, sample| sample.abs().max(most)))
}

#[test]
fn something_that_hums_is_heard_and_waits_with_the_world() -> Checked {
    let content = common::Content::talk()?;
    let mut robot = content.robot()?;
    assert!(loudness(&mut robot)? > 0.1, "nothing is heard");
    robot.press("KeyI")?.expect("#inventory")?;
    assert_eq!(
        loudness(&mut robot)?,
        0.0,
        "it goes on while the world stands still"
    );
    robot.press("KeyI")?.expect_gone("#inventory")?;
    assert!(loudness(&mut robot)? > 0.1, "it does not come back");
    Ok(())
}

#[test]
fn a_game_is_saved_listed_and_only_replaced_when_asked() -> Checked {
    let mut content = common::Content::new()?;
    // One of the names is refused.
    content
        .allowed
        .extend([common::NO_NAMES, "cannot be in a save name"]);
    let mut robot = content.robot()?;
    let saved = |robot: &mut Robot| -> Result<Vec<(String, Option<String>)>, BoxError> {
        let config = cotoroid_siloxide::saving::place(robot.tree())?;
        let hash = |save: &SaveListing| Some(save.header.as_ref()?.payload_sha256.clone());
        Ok(list_saves(&config.cotoroid_saves, "")
            .iter()
            .map(|save| (save.name.clone(), hash(save)))
            .collect())
    };
    assert_eq!(saved(&mut robot)?, []);
    robot.press("Escape")?.click("Save")?.expect("#save page")?;
    robot
        .fill("#name", "../out")?
        .click("#save")?
        .expect("#save page")?;
    assert_eq!(saved(&mut robot)?, [], "a name that is a path was taken");
    robot
        .fill("#name", "first")?
        .click("#save")?
        .expect_gone("#save page")?;
    let first = saved(&mut robot)?;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].0, "first");
    assert!(content.saves().is_dir());

    robot
        .wait(0.3)?
        .press("Escape")?
        .click("Save")?
        .fill("#name", "first")?
        .click("#save")?;
    robot
        .expect("Overwrite save?")?
        .click("Cancel")?
        .expect_gone("Overwrite save?")?;
    assert_eq!(
        saved(&mut robot)?,
        first,
        "it was replaced without being asked to"
    );
    robot
        .click("#save")?
        .click("Overwrite")?
        .expect_gone("#save page")?;
    let second = saved(&mut robot)?;
    assert_eq!(second.len(), 1);
    assert_ne!(second, first, "it was not replaced");

    // The module is not of an installed game, so its save cannot be read again. The player is told.
    robot
        .press("Escape")?
        .click("Load")?
        .expect("#load page")?
        .expect("first")?;
    Ok(())
}

#[test]
fn a_game_that_was_loaded_takes_the_place_of_the_other() -> Checked {
    let content = common::Content::new()?;
    let mut robot = content.robot()?;
    robot.wait(0.5)?;
    let session = content.options().open()?;
    let play = robot.tree().resource_mut::<Play>().ok_or("no game")?;
    let before = play.stepper.tick().0;
    play.replace(session);
    robot.frame()?;
    robot.wait_for_load("the area is there again", |robot| {
        robot
            .tree()
            .resource::<View>()
            .is_some_and(|view| view.ready)
    })?;
    assert!(
        robot
            .tree()
            .resource::<Play>()
            .is_some_and(|play| play.stepper.tick().0 < before && play.game == 1)
    );
    robot.press("KeyI")?.expect("#inventory")?;
    Ok(())
}

/// Not a check, but a way to look at the pages: `COTOROID_PICTURES=folder cargo test --test integration screens::pictures -- --ignored`.
#[test]
#[ignore = "it writes files for someone to look at"]
fn pictures() -> Checked {
    let folder = std::path::PathBuf::from(std::env::var("COTOROID_PICTURES")?);
    let mut content = common::Content::hall()?;
    content.size = Vec2::new(1280.0, 720.0);
    let mut robot = content.robot()?;
    robot.wait(0.3)?.save_picture(folder.join("world.png"))?;
    for (key, name) in [
        ("KeyI", "inventory"),
        ("KeyC", "character"),
        ("KeyJ", "journal"),
        ("KeyK", "abilities"),
        ("KeyL", "log"),
        ("KeyM", "map"),
        ("Escape", "pause"),
    ] {
        robot
            .press(key)?
            .expect(&format!("#{name}"))?
            .save_picture(folder.join(format!("{name}.png")))?;
        robot.press(key)?.expect_gone(&format!("#{name}"))?;
    }
    robot
        .press("Escape")?
        .click("Save")?
        .expect("#save page")?
        .save_picture(folder.join("save.png"))?;
    robot
        .fill("#name", "First steps")?
        .click("#save")?
        .expect_gone("#save page")?;
    robot
        .press("Escape")?
        .click("Load")?
        .expect("#load page")?
        .save_picture(folder.join("load.png"))?;

    let mut content = common::Content::talk()?;
    content.size = Vec2::new(1280.0, 720.0);
    let mut robot = content.robot()?;
    talk_to_someone(&mut robot)?;
    robot.expect("Is anyone there?")?;
    robot.wait_until("an answer is awaited", |robot| {
        robot
            .tree()
            .resource::<Play>()
            .is_some_and(|play| play.stepper.dialogue_awaiting_reply())
    })?;
    robot.frame()?.save_picture(folder.join("talk.png"))?;
    Ok(())
}

#[test]
fn the_setting_under_the_mouse_is_explained_in_one_place() -> Checked {
    let content = common::Content::new()?;
    let mut robot = content.robot()?;
    open(robot.tree(), Some(Page::Settings));
    robot.expect("#settings")?.wait(0.3)?;
    let node = robot.node("#gameplay.difficulty")?;
    let place = robot.tree().rect(node).ok_or("no line")?;
    // Nowhere else is it written.
    robot.expect_gone("Changes the damage your party takes")?;
    let at = place.center() * robot.tree().ui_scale();
    robot.hover_at(at)?.wait(0.2)?;
    robot.expect("#explanation > Changes the damage your party takes. Easy halves it; Difficult adds half again.")?;
    Ok(())
}

/// The rule of `workspace_rect` in `ui_kit.gd`: a wide window has room at the sides of a page, and no stretched page.
#[test]
fn a_page_is_no_wider_than_16_to_9_and_in_the_middle_of_a_wide_window() -> Checked {
    let pages = [
        (Page::Settings, "#settings"),
        (Page::Inventory, "#inventory"),
        (Page::Character, "#character"),
        (Page::Journal, "#journal"),
        (Page::Map, "#map"),
    ];
    let mut content = common::Content::new()?;
    content.size = Vec2::new(2560.0, 720.0);
    let mut robot = content.robot()?;
    let check = |robot: &mut Robot, name: &str, is_wide: bool| -> Checked {
        let node = robot.expect(name)?.node("#top strip")?;
        let tree = robot.tree();
        let (page, window) = (tree.rect(node).ok_or("no page")?, tree.ui_size());
        let size = page.size();
        assert_eq!(is_wide, window.x > window.y * 3.0, "{name} in {window}");
        assert!(size.x <= window.y * 16.0 / 9.0, "{name} is {size}");
        let sides = [page.min.x, window.x - page.max.x];
        assert!((sides[0] - sides[1]).abs() <= 1.0, "{name} has {sides:?}");
        assert!(size.x > window.y * 1.6, "{name} is narrow: {size}");
        Ok(())
    };
    for (page, name) in pages {
        open(robot.tree(), Some(page));
        check(&mut robot, name, true)?;
        // The lit display is beside it, and not the world, which is brown here. A click there does nothing.
        let picture = robot.picture()?;
        for x in [100, picture.width - 100] {
            let [r, _, b, _] = picture.pixel(x, 360);
            assert!(b > 60 && b > 2 * r, "{name} has {r} {b} beside it");
        }
        robot.click_at(MouseButton::Left, Vec2::new(100.0, 360.0))?;
        assert_eq!(shown(robot.tree()), Shown::Page(page));
        if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
            let file = std::path::Path::new(&folder).join(format!("wide_{}.png", &name[1..]));
            robot.wait(0.2)?.save_picture(file)?;
        }
    }
    // It follows the window while it is open.
    robot.game().window().set_size(Vec2::new(1280.0, 720.0));
    robot.wait(0.1)?;
    check(&mut robot, "#map", false)
}

/// The lines of the races and turrets have four places for keys, so a narrow window has to break them.
#[test]
fn every_line_of_the_keys_page_ends_within_the_window() -> Checked {
    for size in [
        Vec2::new(960.0, 540.0),
        Vec2::new(1440.0, 1080.0),
        Vec2::new(1920.0, 1080.0),
    ] {
        let mut content = common::Content::new()?;
        content.size = size;
        content.allowed.push(common::NO_NAMES);
        let mut robot = content.robot()?;
        open(robot.tree(), Some(Page::Settings));
        robot.wait(0.3)?.click("#section keys")?.wait(0.5)?;
        let tree = robot.tree();
        let window = tree.ui_size().x;
        let mut nodes = vec![tree.root()];
        let mut lines = 0;
        while let Some(node) = nodes.pop() {
            nodes.extend(tree.children(node).iter().copied());
            let name = tree.name(node);
            if !name.starts_with(cotoroid_siloxide::settings::keys::PREFIX) {
                continue;
            }
            lines += 1;
            let line = tree.rect(node).ok_or("no line")?;
            assert!(
                line.max.x <= window,
                "{name} ends at {} in {size}",
                line.max.x
            );
        }
        assert!(lines > 20, "{lines} lines in {size}");
    }
    Ok(())
}

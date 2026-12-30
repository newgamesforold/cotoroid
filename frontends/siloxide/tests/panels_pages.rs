// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages about the party, with bodies to look at.

use crate::common;
use cotoroid_protocol::PartyStance;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, icons, shown};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;
use siloxide::testing::Robot;

type Checked = Result<(), BoxError>;

fn hall() -> Result<(common::Content, Robot), BoxError> {
    let mut content = common::Content::hall()?;
    if std::env::var_os("COTOROID_PICTURES").is_some() {
        content.size = Vec2::new(1280.0, 720.0);
    }
    let robot = content.robot()?;
    Ok((content, robot))
}

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test integration panels_pages::`.
fn look(robot: &mut Robot, name: &str) -> Checked {
    if let Some(folder) = std::env::var_os("COTOROID_PICTURES") {
        let file = std::path::Path::new(&folder).join(format!("{name}.png"));
        robot.wait(0.3)?.save_picture(file)?;
    }
    Ok(())
}

#[test]
fn the_party_stands_there_and_each_of_them_has_a_stance() -> Checked {
    let (_content, mut robot) = hall()?;
    robot.press("KeyP")?.expect("#party")?.wait(0.5)?;
    look(&mut robot, "party now")?;
    let stance = |robot: &mut Robot| {
        let play = robot.tree().resource::<Play>()?;
        Some(play.stepper.party_stance(play.stepper.leader_id()?))
    };
    // They are smart unless the player wants it otherwise.
    robot
        .expect("Aggressive")?
        .expect_gone("Stances need Party tactics set to Smart (Settings).")?
        .tree()
        .set_setting("gameplay.party_tactics", "classic");
    robot
        .expect("Stances need Party tactics set to Smart (Settings).")?
        .tree()
        .set_setting("gameplay.party_tactics", "smart");
    robot
        .expect_gone("Stances need Party tactics set to Smart (Settings).")?
        .click("Aggressive")?;
    robot.wait_until("the stance is taken", |robot| {
        stance(robot) == Some(PartyStance::Aggressive)
    })?;
    // The sheet of whoever is clicked.
    robot.press("KeyC")?.expect("#character")?;
    look(&mut robot, "sheet with a figure")?;
    robot.press("KeyC")?.expect_gone("#character")?;
    assert_eq!(shown(robot.tree()), Shown::World);
    robot.press("KeyI")?.expect("#inventory")?;
    assert_eq!(shown(robot.tree()), Shown::Page(Page::Inventory));
    look(&mut robot, "inventory with a figure")?;
    Ok(())
}

#[test]
fn pictures_of_the_game_are_read_in_the_background() -> Checked {
    let files = vec![(
        "syn_face.tga".to_owned(),
        common::plain_tga(16, [200, 40, 40]),
    )];
    let content = common::Content::of_module_with(files)?;
    let mut robot = content.robot()?;
    assert!(icons::known(robot.tree(), Some("SYN_FACE")).is_some());
    assert!(icons::known(robot.tree(), Some("syn_nobody")).is_none());
    // Nothing waits for it: it is not there yet when it is first asked for.
    assert!(icons::texture(robot.tree(), "syn_face").is_none());
    robot.wait_until("the picture was read", |robot| {
        icons::texture(robot.tree(), "syn_face").is_some()
    })?;
    assert!(icons::texture(robot.tree(), "syn_nobody").is_none());
    Ok(())
}

#[test]
fn clear_pixels_of_a_picture_do_not_show_their_colour() -> Checked {
    let files = [("syn_clear", 0), ("syn_half", 128), ("syn_full", 255)].map(|(name, alpha)| {
        let picture = common::plain_tga_with(16, [200, 40, 40], alpha);
        (format!("{name}.tga"), picture)
    });
    let content = common::Content::of_module_with(files.into())?;
    let mut robot = content.robot()?;
    let tree = robot.tree();
    let root = tree.root();
    let mut names = Vec::new();
    for (place, name) in ["syn_clear", "syn_half", "syn_full"].iter().enumerate() {
        let icon = icons::icon(tree, Some(name), 40.0).ok_or("there is no such picture")?;
        let left = 10.0 + 50.0 * place as f32;
        tree.add(root, color_area(Color::BLACK).at(left, 10.0, 40.0, 40.0));
        tree.add(root, icon.at(left, 10.0, 40.0, 40.0));
        names.push((*name).to_owned());
    }
    robot.wait_until("the pictures were read", |robot| {
        names
            .iter()
            .all(|name| icons::texture(robot.tree(), name).is_some())
    })?;
    look(&mut robot, "clear pixels")?;
    let picture = robot.wait(0.2)?.picture()?;
    let scale = robot.tree().pixels_per_unit();
    let seen = |x: f32| {
        let [red, green, blue, _] = picture.pixel((x * scale) as u32, (30.0 * scale) as u32);
        [red, green, blue]
    };
    let is_near = |seen: [u8; 3], wanted: [u8; 3]| {
        seen.iter()
            .zip(wanted)
            .all(|(seen, wanted)| seen.abs_diff(wanted) <= 3)
    };
    let all = [seen(30.0), seen(80.0), seen(130.0)];
    assert!(is_near(all[0], [0, 0, 0]), "{all:?}");
    assert!(is_near(all[1], [100, 20, 20]), "{all:?}");
    assert!(is_near(all[2], [200, 40, 40]), "{all:?}");
    Ok(())
}

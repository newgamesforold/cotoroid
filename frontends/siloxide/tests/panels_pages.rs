// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages about the party, with bodies to look at.

mod common;

use cotoroid_protocol::PartyStance;
use cotoroid_siloxide::play::Play;
use cotoroid_siloxide::ui::{Page, Shown, icons, shown};
use siloxide::app::LogLevel;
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

/// Keep a picture of what is shown, if someone wants to look: `COTOROID_PICTURES=folder cargo test --test panels_pages`.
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
    // When a page with a figure is built again, the engine shows the figure's last picture once more, although it is gone, and says so.
    robot.keep_quiet(LogLevel::Error)?;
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

/// A picture in which every point has one colour, as the game's own files have it.
fn plain_tga(side: u8, [red, green, blue]: [u8; 3]) -> Vec<u8> {
    let mut file = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, side, 0, side, 0, 32, 8];
    for _ in 0..usize::from(side) * usize::from(side) {
        file.extend([blue, green, red, 255]);
    }
    file
}

#[test]
fn pictures_of_the_game_are_read_in_the_background() -> Checked {
    let files = vec![("syn_face.tga".to_owned(), plain_tga(16, [200, 40, 40]))];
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

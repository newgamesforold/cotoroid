// SPDX-License-Identifier: GPL-3.0-or-later
//! Cotoroid on the Siloxide engine.
//!
//! The rules of the game are in `cotoroid-core`, and what every frontend needs in `cotoroid-frontend`. This crate shows it:
//! see ADR-0070, and `docs/SILOXIDE_PORT.md` for how far it has come.

pub mod area;
pub mod fx;
pub mod keys;
pub mod menu;
pub mod minigame;
pub mod options;
pub mod people;
pub mod play;
pub mod saving;
pub mod settings;
pub mod sound;
pub mod story;
pub mod ui;

use siloxide::prelude::*;

use play::Play;

/// The window that the game has at first.
#[must_use]
pub fn config() -> Config {
    Config {
        title: "Cotoroid".to_owned(),
        size: Vec2::new(1280.0, 720.0),
        min_size: Some(Vec2::new(960.0, 540.0)),
        ..Config::default()
    }
}

/// Put a game that is being played on the screen.
pub fn start(tree: &mut Tree, fonts: &mut Fonts, play: Play) -> Result<(), BoxError> {
    if let Some(input) = tree.resource_mut::<Input>() {
        keys::install(&mut input.actions);
        input.actions.use_sets(&[keys::WORLD]);
    }
    settings::install(tree)?;
    tree.insert_resource(play);
    let root = tree.root();
    settings::spawn(tree, root);
    // Each moves on after those before it, so everything else sees where the area put everyone in this frame.
    area::spawn(tree, root)?;
    people::spawn(tree, root)?;
    fx::spawn(tree, root)?;
    sound::spawn(tree, root)?;
    ui::install(tree, fonts, root)?;
    minigame::spawn(tree, root)?;
    story::spawn(tree, root)?;
    Ok(())
}

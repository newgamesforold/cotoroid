// SPDX-License-Identifier: GPL-3.0-or-later
//! Cotoroid on the Siloxide engine.
//!
//! The rules of the game are in `cotoroid-core`, and what every frontend needs in `cotoroid-frontend`. This crate shows it:
//! see ADR-0070, and `docs/SILOXIDE_PORT.md` for how far it has come.

pub mod area;
pub mod bench;
pub mod files;
pub mod fx;
pub mod keys;
pub mod menu;
pub mod minigame;
pub mod options;
pub mod people;
pub mod play;
pub mod saved;
pub mod saving;
pub mod settings;
pub mod shaders;
pub mod sound;
pub mod story;
pub mod traps;
pub mod ui;

use siloxide::prelude::*;

use menu::Program;
use options::Options;
use play::Play;

/// The game's icon, which both frontends share.
const ICON: &[u8] = include_bytes!("../../godot/brand/icon.png");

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

/// The same with a window, which shows the game's icon in its title bar and in the task bar. Prepared shaders are kept in a
/// file: a graphics driver may forget its own with every new version of the program, and to make them all again takes many
/// seconds.
#[must_use]
pub fn windowed() -> Config {
    Config {
        icon: siloxide::app::read_png(ICON).ok(),
        pipeline_cache: shaders::file_of_user(),
        ..config()
    }
}

/// Prepare what every screen needs, once for as long as the program runs.
fn prepare(tree: &mut Tree, fonts: &mut Fonts, options: Options) -> Result<(), BoxError> {
    if let Some(input) = tree.resource_mut::<Input>() {
        keys::install(&mut input.actions, keys::Layout::Modern);
        input.actions.use_sets(&[keys::WORLD]);
    }
    settings::install(tree)?;
    // A measurement sets the window itself, and the player's settings are not for it to change.
    let remembers_window = options.bench_out.is_none();
    ui::look(tree, fonts)?;
    fx::prepare(tree, fonts)?;
    let may_hold_mouse = options.mouse_look.unwrap_or(true);
    tree.insert_resource(Program::new(options));
    let root = tree.root();
    menu::loading::spawn(tree, root);
    story::prepare(tree, root);
    menu::aim::spawn(tree, root, may_hold_mouse);
    menu::pad::spawn(tree, root);
    ui::hud::fps::spawn(tree, root);
    if remembers_window {
        settings::remember_window(tree, root);
    }
    Ok(())
}

/// Start the program: at its title, or in a game if the options name one.
pub fn launch(tree: &mut Tree, fonts: &mut Fonts, options: Options) -> Result<(), BoxError> {
    options.choose_files();
    let begins_at_once = options.begins_at_once();
    let save = options.load.clone();
    let own = options.clone();
    prepare(tree, fonts, options)?;
    bench::spawn(tree, &own)?;
    match save {
        Some(save) => menu::loading::load(tree, &save),
        None if begins_at_once => menu::new_game(tree, None),
        None => {
            let is_needed = menu::first_run::is_needed(tree);
            menu::title::show(tree, "");
            if is_needed {
                menu::first_run::begin(tree);
            }
        }
    }
    Ok(())
}

/// Start with a game that has been read already.
pub fn start(tree: &mut Tree, fonts: &mut Fonts, play: Play) -> Result<(), BoxError> {
    let options = Options {
        config: play.config_file.clone(),
        autosave: Some(false),
        mouse_look: Some(false),
        ..Options::default()
    };
    prepare(tree, fonts, options)?;
    play_game(tree, play)
}

/// Put a game that is being played on the screen.
pub(crate) fn play_game(tree: &mut Tree, mut play: Play) -> Result<(), BoxError> {
    leave_game(tree);
    saving::keep_commands(&mut play);
    ui::theme::wear(tree, play.audio.manager.game().into());
    tree.insert_resource(play);
    let root = tree.root();
    let game = tree.spawn(root, "game");
    if let Some(program) = tree.resource_mut::<Program>() {
        program.game = Some(game);
    }
    settings::spawn(tree, game);
    // Each moves on after those before it, so everything else sees where the area put everyone in this frame.
    area::spawn(tree, game)?;
    people::spawn(tree, game)?;
    fx::spawn(tree, game)?;
    sound::spawn(tree, game)?;
    settings::connect_sound(tree);
    story::video::spawn(tree, game)?;
    traps::spawn(tree, game);
    ui::spawn(tree, game);
    minigame::spawn(tree, game)?;
    story::spawn(tree, game);
    saving::spawn(tree, game);
    Ok(())
}

/// Take the game that is being played off the screen, and forget it.
pub(crate) fn leave_game(tree: &mut Tree) {
    let game = tree
        .resource_mut::<Program>()
        .and_then(|program| program.game.take());
    if let Some(game) = game {
        tree.free(game);
    }
    tree.remove_resource::<Play>();
    tree.remove_resource::<ui::Screens>();
    tree.remove_resource::<area::View>();
    story::forget(tree);
    if let Some(input) = tree.resource_mut::<Input>() {
        input.actions.use_sets(&[keys::WORLD]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_keeps_its_shaders_and_a_test_does_not() {
        assert_eq!(config().pipeline_cache, None);
        // A user without a home folder has nowhere to keep them.
        let folders = siloxide::app::Folders::of_user("Cotoroid");
        let wanted = folders.map(|folders| folders.cache.join("shaders.bin"));
        assert_eq!(windowed().pipeline_cache, wanted);
    }

    #[test]
    fn a_window_has_the_icon_of_the_game() {
        let icon = windowed().icon.expect("the icon can be read");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert!(
            icon.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 255)
        );
    }
}

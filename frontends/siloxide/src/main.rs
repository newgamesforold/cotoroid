// SPDX-License-Identifier: GPL-3.0-or-later
//! The program: `cotoroid --help` says what it takes.

use std::path::Path;

use clap::Parser;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::{
    area::View, config, launch, menu::report::LogFile, menu::title::Title, shaders::ShaderFile,
    windowed,
};
use siloxide::app::{Folders, start_logging, write_png};
use siloxide::prelude::*;

/// Longer than this no area takes to load, in frames.
const LONGEST_LOAD: u32 = 100_000;

/// Write a log next to the other files of the player, and return where it is.
fn start_log() -> Option<LogFile> {
    let folder = Folders::of_user(&config().title)?.data.join("logs");
    match start_logging(folder, "cotoroid", log::LevelFilter::Info) {
        Ok(path) => Some(LogFile(path)),
        Err(error) => {
            eprintln!("there is no log: {error}");
            None
        }
    }
}

fn main() -> Result<(), BoxError> {
    let options = Options::parse();
    let log = start_log();
    // A picture is drawn without a window, and leaves the player's files alone.
    let kept = options
        .picture
        .is_none()
        .then(ShaderFile::of_user)
        .flatten();
    let launch = move |tree: &mut Tree, fonts: &mut Fonts, options| {
        if let Some(log) = log {
            tree.insert_resource(log);
        }
        if let Some(file) = kept.clone() {
            tree.insert_resource(file);
        }
        launch(tree, fonts, options)
    };
    match options.picture.clone() {
        Some(path) => draw(options, &path),
        None if options.mute => Ok(siloxide::app::run(windowed(), |context| {
            Game::new(context, Audio::silent(), |tree, fonts| {
                launch(tree, fonts, options)
            })
        })?),
        None => Ok(siloxide::run(windowed(), |tree, fonts| {
            launch(tree, fonts, options)
        })?),
    }
}

/// Run for some seconds without a window, and write what is seen then into a file.
fn draw(options: Options, path: &Path) -> Result<(), BoxError> {
    let (seconds, is_game) = (options.after, options.begins_at_once());
    let mut game = Headless::new(config(), |context| {
        Game::new(context, Audio::silent(), |tree, fonts| {
            launch(tree, fonts, options)
        })
    })?;
    let mut frames = 0;
    let is_ready = |tree: &Tree| tree.resource::<View>().is_some_and(|view| view.ready);
    while is_game && !is_ready(&game.app().tree) {
        // What cannot be read leads to the title, which says why.
        if let Some(title) = game.app().tree.resource::<Title>() {
            return Err(match title.notice() {
                "" => {
                    "the title asks something first, such as whether to bring a save forward".into()
                }
                why => why.to_owned().into(),
            });
        }
        game.step()?;
        frames += 1;
        if frames > LONGEST_LOAD {
            return Err("the area did not finish loading".into());
        }
    }
    game.run((seconds * 60.0) as u32)?;
    write_png(path, &game.picture()?)?;
    Ok(())
}

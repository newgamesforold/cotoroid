// SPDX-License-Identifier: GPL-3.0-or-later
//! The program: `cotoroid --help` says what it takes.

use std::path::Path;

use clap::Parser;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use cotoroid_siloxide::{area::View, config, start};
use siloxide::app::write_png;
use siloxide::prelude::*;

/// Longer than this no area takes to load, in frames.
const LONGEST_LOAD: u32 = 100_000;

fn main() -> Result<(), BoxError> {
    let options = Options::parse();
    let mut play = Play::new(
        options.open()?,
        PlayConfig {
            seed: options.seed,
            tick_limit: options.ticks,
            hold_clock: !options.no_hold_clock,
            record: false,
        },
    );
    play.config_file.clone_from(&options.config);
    match &options.picture {
        Some(path) => draw(play, path, options.after),
        None if options.mute => Ok(siloxide::app::run(config(), |context| {
            Game::new(context, Audio::silent(), |tree, fonts| {
                start(tree, fonts, play)
            })
        })?),
        None => Ok(siloxide::run(config(), |tree, fonts| {
            start(tree, fonts, play)
        })?),
    }
}

/// Play for some seconds without a window, and write what is seen then into a file.
fn draw(play: Play, path: &Path, seconds: f32) -> Result<(), BoxError> {
    let mut game = Headless::new(config(), |context| {
        Game::new(context, Audio::silent(), |tree, fonts| {
            start(tree, fonts, play)
        })
    })?;
    let mut frames = 0;
    while !game
        .app()
        .tree
        .resource::<View>()
        .is_some_and(|view| view.ready)
    {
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

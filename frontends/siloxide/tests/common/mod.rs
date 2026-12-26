// SPDX-License-Identifier: GPL-3.0-or-later
//! The synthetic module as a game on this frontend.

pub mod hall;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use cotoroid_assets::fixture::rgba8_dds;
use cotoroid_assets::model::{ModelOptions, convert_model};
use cotoroid_core::synthetic::{SYNTHETIC_MODULE, module_files};
use cotoroid_formats::mdl::Mdl;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use cotoroid_siloxide::{config, start};
use siloxide::prelude::*;
use siloxide::testing::Robot;
use tempfile::TempDir;

/// The files of the module and their asset cache, in a folder that goes away with it.
pub struct Content {
    dir: TempDir,
    /// The player's row of `appearance.2da`.
    looks: &'static str,
}

impl Content {
    /// The module as the core's own tests use it. Its models have no surfaces, so there is nothing to see.
    pub fn new() -> Result<Self, BoxError> {
        Self::with(module_files().into_iter().collect(), &[], "")
    }

    /// The module with things to look at. The player has a body, a head and a companion of the same looks.
    pub fn hall() -> Result<Self, BoxError> {
        let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
        for model in hall::models() {
            let (mdl, mdx) = model.build();
            files.insert(format!("{}.mdl", model.name), mdl);
            files.insert(format!("{}.mdx", model.name), mdx);
        }
        let mut table = |name: &str, columns: &[&str], rows: &[&[&str]]| {
            let mut table = TwoDa::new(columns.iter().map(|column| (*column).to_owned()).collect());
            for row in rows {
                table.push_row(
                    row.iter()
                        .map(|cell| (*cell != "****").then(|| (*cell).to_owned()))
                        .collect(),
                );
            }
            files.insert(format!("{name}.2da"), table.to_binary()?);
            Ok::<_, BoxError>(())
        };
        table(
            "appearance",
            &[
                "label",
                "modeltype",
                "race",
                "modela",
                "normalhead",
                "walkdist",
                "rundist",
            ],
            &[
                &["syn", "F", "syn_mc", "****", "****", "1.6", "4.0"],
                &["person", "B", "****", hall::BODY, "0", "1.6", "4.0"],
            ],
        )?;
        table("heads", &["label", "head"], &[&["0", hall::HEAD]])?;
        Self::with(files, &hall::pictures(), "1")
    }

    fn with(
        files: BTreeMap<String, Vec<u8>>,
        pictures: &[(&str, Vec<u8>)],
        looks: &'static str,
    ) -> Result<Self, BoxError> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path().join("cache");
        let (content, models, textures) = (
            dir.path().join("content"),
            cache.join("models"),
            cache.join("textures"),
        );
        for folder in [&content, &models, &textures] {
            fs::create_dir_all(folder)?;
        }
        let (mut known, mut seen) = (serde_json::Map::new(), serde_json::Map::new());
        for (name, pixels) in pictures {
            fs::write(
                textures.join(format!("{name}.dds")),
                rgba8_dds(32, 32, pixels)?,
            )?;
            seen.insert(
                (*name).to_owned(),
                serde_json::json!({ "files": [format!("textures/{name}.dds")] }),
            );
        }
        for (file, bytes) in &files {
            fs::write(content.join(file), bytes)?;
            let Some(name) = file.strip_suffix(".mdl") else {
                continue;
            };
            let mdl = Mdl::parse(bytes, &files[&format!("{name}.mdx")])?;
            fs::write(
                models.join(format!("{name}.glb")),
                convert_model(&mdl, &ModelOptions::default())?.glb,
            )?;
            known.insert(
                name.to_owned(),
                serde_json::json!({ "file": format!("models/{name}.glb") }),
            );
        }
        let format = "cotoroid-asset-cache-index/1";
        let index = serde_json::json!({ "format": format, "models": known, "textures": seen });
        fs::write(cache.join("index.json"), serde_json::to_vec(&index)?)?;
        Ok(Self { dir, looks })
    }

    pub fn options(&self) -> Options {
        let folder = |name: &str| -> Option<PathBuf> { Some(self.dir.path().join(name)) };
        Options {
            module: SYNTHETIC_MODULE.to_owned(),
            pc_appearance: self.looks.to_owned(),
            content: folder("content"),
            cache: folder("cache"),
            ..Options::default()
        }
    }

    /// The game before its first frame.
    pub fn game(&self) -> Result<Headless<Game>, BoxError> {
        let play = PlayConfig {
            seed: 1,
            tick_limit: Some(120),
            hold_clock: true,
            record: true,
        };
        self.game_with(play)
    }

    pub fn game_with(&self, config_of_play: PlayConfig) -> Result<Headless<Game>, BoxError> {
        let play = Play::new(self.options().open()?, config_of_play);
        // Drawn by the processor, a small picture saves most of the time.
        let config = Config {
            size: Vec2::new(480.0, 270.0),
            min_size: None,
            ..config()
        };
        Ok(Headless::new(config, |context| {
            Game::new(context, Audio::silent(), |tree, _| start(tree, play))
        })?)
    }

    /// Someone who plays the game, once it has loaded.
    pub fn robot(&self) -> Result<Robot, BoxError> {
        let play = PlayConfig {
            seed: 1,
            tick_limit: None,
            hold_clock: true,
            record: false,
        };
        let mut robot = Robot::with(self.game_with(play)?)?;
        robot.patience = std::time::Duration::from_secs(20);
        robot.wait_until("the area", |robot| {
            robot
                .tree()
                .resource::<View>()
                .is_some_and(|view| view.ready)
        })?;
        Ok(robot)
    }
}

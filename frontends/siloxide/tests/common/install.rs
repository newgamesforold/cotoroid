// SPDX-License-Identifier: GPL-3.0-or-later
//! The synthetic module as if it were an installed game, with a configuration that names it.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_assets::dds::Dds;
use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::resref::ResRef16;
use cotoroid_formats::rim::Rim;
use cotoroid_formats::tlk::{Tlk, TlkRecord};
use cotoroid_resources::ResourceType;
use cotoroid_siloxide::launch;
use cotoroid_siloxide::options::Options;
use siloxide::app::LogLevel;
use siloxide::prelude::*;
use siloxide::testing::Robot;

use super::{Content, NO_CLASSES, NO_FILMS, NO_MUSIC, config};

/// A picture as the games have it.
fn tga(dds: &[u8]) -> Result<Vec<u8>, BoxError> {
    let picture = Dds::read(dds)?;
    let mut pixels = picture.decode_rgba8(0, 0).ok_or("it has no pixels")?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut file = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    file.extend(u16::try_from(picture.width)?.to_le_bytes());
    file.extend(u16::try_from(picture.height)?.to_le_bytes());
    // Four bytes for each pixel, the first of which is at the top left.
    file.extend([32, 0x28]);
    file.extend(pixels);
    Ok(file)
}

/// A game with one module, and where its saves go.
pub struct Install {
    content: Content,
}

impl Install {
    pub fn new() -> Result<Self, BoxError> {
        Self::of(Content::talk()?)
    }

    pub fn of(content: Content) -> Result<Self, BoxError> {
        let install = Self { content };
        install.write()?;
        Ok(install)
    }

    pub fn folder(&self) -> &Path {
        self.content.dir.path()
    }

    pub fn saves(&self) -> PathBuf {
        self.content.saves()
    }

    fn game(&self) -> PathBuf {
        self.folder().join("game")
    }

    fn write(&self) -> Result<(), BoxError> {
        let (root, game) = (self.folder(), self.game());
        for folder in ["data", "modules", "Override", "streamwaves", "streamsounds"] {
            fs::create_dir_all(game.join(folder))?;
        }
        // The rest is in the only module.
        let for_every_module = [
            "2da", "nss", "ltr", "uti", "tga", "tpc", "txi", "mdl", "mdx",
        ];
        let (mut module, mut all) = (Rim::default(), Vec::new());
        let mut files: Vec<_> = fs::read_dir(root.join("content"))?
            .map(|file| file.map(|file| file.path()))
            .collect::<Result<_, _>>()?;
        files.sort();
        for file in files {
            let part = |of: Option<&std::ffi::OsStr>| {
                of.and_then(|part| part.to_str())
                    .unwrap_or_default()
                    .to_owned()
            };
            let (name, kind) = (part(file.file_stem()), part(file.extension()));
            let kind_id = ResourceType::from_extension(&kind)
                .ok_or_else(|| format!("no kind of file: {kind}"))?
                .id();
            let bytes = fs::read(&file)?;
            if for_every_module.contains(&kind.as_str()) {
                all.push((ResRef16::new(&name)?, kind_id, bytes));
            } else {
                module.push(ResRef16::new(&name)?, kind_id, bytes);
            }
        }
        // The rest of the content has its pictures only as an asset cache would.
        for file in fs::read_dir(root.join("cache/textures"))? {
            let file = file?.path();
            let name = file.file_stem().and_then(|name| name.to_str());
            let name = ResRef16::new(name.unwrap_or_default())?;
            all.push((name, ResourceType::Tga.id(), tga(&fs::read(&file)?)?));
        }
        let file = format!("modules/{SYNTHETIC_MODULE}.rim");
        fs::write(game.join(file), module.to_bytes()?)?;
        let resources = all.iter().enumerate().map(|(place, (name, kind, _))| {
            Ok(KeyEntry {
                resref: *name,
                res_type: *kind,
                resource_id: KeyEntry::make_id(0, u32::try_from(place)?),
            })
        });
        let resources: Vec<KeyEntry> = resources.collect::<Result<_, BoxError>>()?;
        let bif = Bif {
            resources: all
                .into_iter()
                .map(|(_, kind, data)| BifResource {
                    res_type: u32::from(kind),
                    data,
                })
                .collect(),
        };
        let bytes = bif.to_bytes_as(0)?;
        fs::write(game.join("data/a.bif"), &bytes)?;
        let key = KeyFile {
            bifs: vec![KeyBifEntry {
                file_size: u32::try_from(bytes.len())?,
                name: "data\\a.bif".into(),
                drives: 1,
            }],
            resources,
            ..KeyFile::default()
        };
        fs::write(game.join("chitin.key"), key.to_bytes()?)?;
        let mut talk = Tlk::new(0);
        for text in &self.content.texts {
            talk.push(TlkRecord::with_text(text)?);
        }
        fs::write(game.join("dialog.tlk"), talk.to_bytes()?)?;

        let folder = |name: &str| serde_json::json!(root.join(name));
        let paths = [
            format!("lab_root = {}", folder("lab")),
            format!("private_root = {}", folder("private")),
            format!("cotoroid_saves = {}", folder("saves")),
            format!("vanilla_reference = {}", folder("game")),
            format!("vanilla_source = {}", folder("game")),
            format!("cache_root = {}", folder("caches")),
            // Without this it would be the list of the checkout that the tests run in.
            format!("mod_list = {}", folder("mods.toml")),
            "content_profile = \"k1-vanilla\"".to_owned(),
            format!("new_game_module = \"{SYNTHETIC_MODULE}\""),
        ];
        fs::write(root.join("paths.toml"), paths.join("\n"))?;
        Ok(())
    }

    pub fn options(&self) -> Options {
        Options {
            config: Some(self.folder().join("paths.toml")),
            setup_root: Some(self.folder().join("setup")),
            seed: 1,
            mouse_look: Some(false),
            ..Options::default()
        }
    }

    /// Let warnings with these words pass, because the game lacks something on purpose.
    pub fn allow(&mut self, what: &'static str) {
        self.content.allowed.push(what);
    }

    /// Someone who starts the program with these options.
    pub fn robot_with(&self, options: Options) -> Result<Robot, BoxError> {
        let config = Config {
            size: self.content.size,
            min_size: None,
            ..config()
        };
        let is_new = options.first_run;
        let mut robot = Robot::new(config, |tree, fonts| launch(tree, fonts, options))?;
        robot.patience = std::time::Duration::from_secs(20);
        robot
            .allow_logged(NO_MUSIC)
            .allow_logged(NO_FILMS)
            .allow_logged(NO_CLASSES);
        if is_new {
            robot.allow_logged("no game is set up");
        }
        for what in &self.content.allowed {
            robot.allow_logged(what);
        }
        robot.keep_quiet(LogLevel::Warn)?;
        Ok(robot)
    }

    /// Someone who starts the program as most do.
    pub fn robot(&self) -> Result<Robot, BoxError> {
        self.robot_with(self.options())
    }
}

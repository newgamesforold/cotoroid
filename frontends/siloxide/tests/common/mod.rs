// SPDX-License-Identifier: GPL-3.0-or-later
//! The synthetic module as a game on this frontend.

// Each file of tests uses some of it.
#![allow(dead_code)]

pub mod film;
pub mod hall;
pub mod install;
pub mod people;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Once;
use std::time::Duration;

use cotoroid_assets::CONVERTER_VERSION;
use cotoroid_assets::cache::{ContentDigest, Fingerprint, Index, ModelEntry, SourceInfo};
use cotoroid_assets::fixture::rgba8_dds;
use cotoroid_assets::model::{ModelOptions, ModelReport, convert_model};
use cotoroid_core::synthetic::{SYNTHETIC_MODULE, module_files};
use cotoroid_formats::dlg::{Dlg, DlgLink, DlgNode};
use cotoroid_formats::gff::{FileType, Gff, LocString, LocSubstring, ResRef, Struct, Value};
use cotoroid_formats::mdl::Mdl;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_formats::walkmesh::Walkmesh;
use cotoroid_siloxide::area::View;
use cotoroid_siloxide::area::tiers::{Level, Tiers};
use cotoroid_siloxide::menu::title::Title;
use cotoroid_siloxide::options::Options;
use cotoroid_siloxide::play::{Play, PlayConfig};
use cotoroid_siloxide::start;
use siloxide::app::{Context, LogLevel};
use siloxide::input::{PadButton, PadId};
use siloxide::prelude::*;
use siloxide::testing::{Robot, RobotError};
use tempfile::TempDir;

/// The names of areas in the list of saves are only in an installed game, and most tests have none.
pub const NO_NAMES: &str = "the areas of the saves have no names";
/// Nor is there any music in the installed game of the tests, and no films.
pub const NO_MUSIC: &str = "the title has no music";
pub const NO_FILMS: &str = "install has no movies folder";
/// Only the tests of character creation bring what that needs.
pub const NO_CLASSES: &str = "no character can be made: the profile has no classes.2da";

/// The longest that loading may take. The graphics driver prepares every shader anew after a change to one of them or to the
/// driver itself, while the other tests ask the same of it. That takes half a minute and more, and a busy computer longer.
const LOADING: Duration = Duration::from_secs(240);

/// Connect a gamepad that nobody has touched yet. The robot connects one by itself only when it uses it.
pub fn connect(robot: &mut Robot) -> Result<(), BoxError> {
    let (pad, name) = (PadId(0), "a gamepad".to_owned());
    robot.game().event(InputEvent::PadConnected { pad, name });
    robot.frame()?;
    Ok(())
}

/// Press a button of the gamepad, and wait for what is pressed for it, which arrives a little later.
pub fn tap(robot: &mut Robot, button: PadButton) -> Result<(), BoxError> {
    robot.pad_press(button)?.wait(0.1)?;
    Ok(())
}

/// Waiting for what has to be loaded first.
pub trait Loads {
    /// As `wait_until`, but as patient as loading needs. Everything else keeps the patience that the robot has, so that what
    /// is really missing is told soon.
    fn wait_for_load(
        &mut self,
        what: &str,
        is_true: impl FnMut(&mut Robot) -> bool,
    ) -> Result<&mut Self, RobotError>;

    /// Until the title takes keys and clicks. It is in the tree before that: it waits for its films, which another thread
    /// looks for, and then fades in. How long that takes is not to be guessed.
    fn wait_for_title(&mut self) -> Result<&mut Self, RobotError>;
}

/// The first game of a program with tests, until its area is there. The others begin after it, and then find its shaders with
/// the graphics driver. When all ask at once, the driver prepares the same ones again for each: that took five times as long on
/// an integrated card.
static FIRST_LOAD: Once = Once::new();

/// Wait as long as loading may take.
fn wait_long(
    robot: &mut Robot,
    what: &str,
    is_true: impl FnMut(&mut Robot) -> bool,
) -> Result<(), RobotError> {
    let patience = std::mem::replace(&mut robot.patience, LOADING);
    let result = robot.wait_until(what, is_true).map(|_| ());
    robot.patience = patience;
    result
}

impl Loads for Robot {
    fn wait_for_load(
        &mut self,
        what: &str,
        is_true: impl FnMut(&mut Robot) -> bool,
    ) -> Result<&mut Self, RobotError> {
        wait_long(self, what, is_true)?;
        Ok(self)
    }

    fn wait_for_title(&mut self) -> Result<&mut Self, RobotError> {
        wait_long(self, "the title", |robot| {
            let title = robot.tree().resource::<Title>();
            title.is_some_and(Title::can_be_used)
        })?;
        Ok(self)
    }
}

/// The program's own configuration, with a file of prepared shaders that all tests share, also those of the next run. Without it
/// each test has every shader made again. A file by another version or driver is ignored and written anew.
/// `COTOROID_TEST_SHADERS=none` goes without, as at the first start of the game.
pub fn config() -> Config {
    let without = std::env::var("COTOROID_TEST_SHADERS").is_ok_and(|kept| kept == "none");
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("shaders.bin");
    Config {
        pipeline_cache: (!without).then_some(file),
        ..cotoroid_siloxide::config()
    }
}

/// How fast the sound is, in samples a second.
const RATE: u32 = 48_000;
/// What scripts can call, as the core's own tests have it.
const NSS: &[u8] =
    include_bytes!("../../../../crates/cotoroid-core/tests/fixtures/synthetic_world.nss");

/// The files of the module and their asset cache, in a folder that goes away with it.
pub struct Content {
    dir: TempDir,
    /// The player's row of `appearance.2da`.
    looks: &'static str,
    class: Option<String>,
    /// The texts that tables and models name by their numbers.
    texts: Vec<String>,
    /// The rows of the Force powers that the player has.
    pub powers: Vec<String>,
    /// The skills that the player has: a row of `skills.2da` and the ranks in it.
    pub skills: Vec<String>,
    /// How large the picture is. Drawn by the processor, a small one saves most of the time.
    pub size: Vec2,
    /// A test fails at the first warning or error in the log, but for those by these modules or with these words, because the game
    /// lacks something on purpose.
    pub allowed: Vec<&'static str>,
}

impl Content {
    /// The module as the core's own tests use it. Its models have no surfaces, so there is nothing to see.
    pub fn new() -> Result<Self, BoxError> {
        Self::with(module_files().into_iter().collect(), &[], "")
    }

    /// The module with someone who talks, beside the player, and with something that hums.
    pub fn talk() -> Result<Self, BoxError> {
        Self::talk_of(&conversation())
    }

    /// The same, where two lines that take their time come before the first question.
    pub fn scene() -> Result<Self, BoxError> {
        let mut talk = conversation();
        let words = |node: &DlgNode, words: &str, next: u32| {
            let mut node = node.clone();
            node.text
                .iter_mut()
                .for_each(|text| words.clone_into(&mut text.substrings[0].text));
            for links in [&mut node.entry_links, &mut node.reply_links]
                .into_iter()
                .flatten()
            {
                *links = vec![DlgLink {
                    index: Some(next),
                    ..DlgLink::default()
                }];
            }
            node
        };
        // The answers without words go on by themselves.
        for (line, next) in [("Long ago.", 3), ("And far away.", 0)] {
            let reply = talk.replies.len() as u32;
            talk.replies.push(words(&talk.replies[0], "", next));
            let entry = words(&talk.entries[0], line, reply);
            talk.entries.push(DlgNode {
                delay: Some(20),
                ..entry
            });
        }
        talk.starting[0].index = Some(2);
        Self::talk_of(&talk)
    }

    /// The same with another conversation.
    pub fn talk_of(talk: &Dlg) -> Result<Self, BoxError> {
        let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
        let mut place = Gff::parse(files.get("syn_area.git").ok_or("there is no .git")?)?;
        let creatures = field(&mut place.root, "Creature List");
        let Some(Value::List(creatures)) = creatures else {
            return Err("nobody is there".into());
        };
        for (name, value) in [("XPosition", 2.0), ("YPosition", 1.0), ("ZPosition", 0.0)] {
            *field(&mut creatures[0], name).ok_or("a creature is nowhere")? = Value::Float(value);
        }
        files.insert("syn_area.git".to_owned(), place.to_bytes()?);

        let mut person = Gff::parse(files.get("syn_c.utc").ok_or("there is no .utc")?)?;
        person
            .root
            .push("Conversation", Value::ResRef(ResRef::new("syn_dlg")));
        files.insert("syn_c.utc".to_owned(), person.to_bytes()?);
        // Nobody can do anything with anything in a module without a list of what scripts can call.
        files.insert("nwscript.nss".to_owned(), NSS.to_vec());
        files.insert("syn_dlg.dlg".to_owned(), talk.to_bytes()?);

        let mut hum = Gff::new(FileType(*b"UTS "));
        hum.root
            .push("TemplateResRef", Value::ResRef(ResRef::new("syn_s")));
        for field in ["Active", "Continuous", "Looping"] {
            hum.root.push(field, Value::Byte(1));
        }
        hum.root.push("Volume", Value::Byte(127));
        let mut sound = Struct::default();
        sound.push("Sound", Value::ResRef(ResRef::new("syn_hum")));
        hum.root.push("Sounds", Value::List(vec![sound]));
        files.insert("syn_s.uts".to_owned(), hum.to_bytes()?);
        let hum: Vec<_> = (0..RATE / 4)
            .map(|place| [if place / 50 % 2 == 0 { 0.5 } else { -0.5 }; 2])
            .collect();
        files.insert("syn_hum.wav".to_owned(), Sound::to_wav(RATE, &hum));
        Self::with(files, &[], "")
    }

    /// Files with the models and pictures of the hall, for someone who looks like a row of the table of looks.
    pub fn dressed(
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
        looks: &'static str,
    ) -> Result<Self, BoxError> {
        Self::with(files.into_iter().collect(), &hall::pictures(), looks)
    }

    /// Convert the clips of a scene for a body, as the asset builder does for each that a module needs.
    pub fn stage(&self, body: &str, scene: &str) -> Result<(), BoxError> {
        let content = self.dir.path().join("content");
        let read = |name: &str| fs::read(content.join(name));
        let mdl = Mdl::parse(
            &read(&format!("{body}.mdl"))?,
            &read(&format!("{body}.mdx"))?,
        )?;
        let (_, stunt_animations) = Mdl::parse_animations(&read(&format!("{scene}.mdl"))?)?;
        let options = ModelOptions {
            stunt_animations,
            ..ModelOptions::default()
        };
        let cache = self.dir.path().join("cache");
        let file = format!("models/{body}__{scene}.glb");
        fs::write(cache.join(&file), convert_model(&mdl, &options)?.glb)?;
        let path = cache.join("index.json");
        let mut index: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        index["stunts"][format!("{body}__{scene}")] =
            serde_json::json!({ "file": file, "body": body, "stunt": scene });
        fs::write(path, serde_json::to_vec(&index)?)?;
        Ok(())
    }

    /// Let the asset cache take what is still to be converted, as one that the converter made does.
    pub fn convert_later(&mut self) -> Result<(), BoxError> {
        let cache = self.dir.path().join("cache");
        let name = cache.file_name().and_then(|name| name.to_str());
        let made_of = Fingerprint {
            id: name.ok_or("it has no name")?.to_owned(),
            content: ContentDigest::Stat {
                files: 0,
                sha256: String::new(),
            },
            converter_version: CONVERTER_VERSION,
            profile: "k1-patched".to_owned(),
            texture_quality: "high".to_owned(),
        };
        let path = cache.join("index.json");
        let own: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        let mut index = Index::new(&made_of);
        let files = own["models"].as_object().into_iter().flatten();
        for (model, entry) in files {
            let source = SourceInfo {
                key: format!("{model}.mdl"),
                layer: String::new(),
                provider: String::new(),
                size: 0,
                sha256: String::new(),
                shadowed: Vec::new(),
            };
            let entry = ModelEntry {
                file: entry["file"].as_str().unwrap_or_default().to_owned(),
                bytes: 0,
                sha256: String::new(),
                source,
                mdx: None,
                textures: Vec::new(),
                supermodel: None,
                supermodel_chain: Vec::new(),
                supermodel_sources: Vec::new(),
                supermodel_error: None,
                unavailable_textures: Vec::new(),
                report: ModelReport::default(),
            };
            index.models.insert(model.clone(), entry);
        }
        // The converter knows more of each picture than these tests do, so its list has none.
        self.allowed.push("there is no picture");
        fs::write(path, serde_json::to_vec(&index)?)?;
        Ok(fs::write(
            cache.join("stamp.json"),
            serde_json::to_vec(&made_of)?,
        )?)
    }

    /// The module with things to look at. The player has a body, a head and a companion of the same looks.
    pub fn hall() -> Result<Self, BoxError> {
        let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
        for model in hall::models() {
            let (mut mdl, mdx) = model.build();
            hall::without_pieces(&mut mdl);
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

    /// Add a film to the game.
    pub fn add_film(&self, name: &str, bytes: &[u8]) -> Result<(), BoxError> {
        let install = "lab/private/installs/k1cp-reference/movies";
        let folder = self.dir.path().join(install);
        fs::create_dir_all(&folder)?;
        Ok(fs::write(folder.join(format!("{name}.bik")), bytes)?)
    }

    /// Let scripts run, and what only is there with them, such as mines.
    pub fn run_scripts(&self) -> Result<(), BoxError> {
        let file = self.dir.path().join("content/nwscript.nss");
        Ok(fs::write(file, NSS)?)
    }

    /// Change one of the files of the module, such as `syn_t.utt`.
    pub fn change(&self, name: &str, change: impl FnOnce(&mut Struct)) -> Result<(), BoxError> {
        let file = self.dir.path().join("content").join(name);
        let mut content = Gff::parse(&fs::read(&file)?)?;
        change(&mut content.root);
        Ok(fs::write(file, content.to_bytes()?)?)
    }

    /// Add one more file to the module, or put another in its place.
    pub fn add(&self, name: &str, bytes: &[u8]) -> Result<(), BoxError> {
        Ok(fs::write(
            self.dir.path().join("content").join(name),
            bytes,
        )?)
    }

    /// Change the walkmesh of a room, such as `syn_r0.wok`. Nothing else is drawn for it.
    pub fn change_floor(
        &self,
        name: &str,
        change: impl FnOnce(&mut Walkmesh),
    ) -> Result<(), BoxError> {
        let file = self.dir.path().join("content").join(name);
        let mut floor = Walkmesh::parse(&fs::read(&file)?)?;
        change(&mut floor);
        Ok(fs::write(file, floor.to_bytes()?)?)
    }

    /// The module with things to look at, and all that making a character needs.
    pub fn people() -> Result<Self, BoxError> {
        let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
        for model in hall::models().into_iter().chain(people::models()) {
            let (mdl, mdx) = model.build();
            files.insert(format!("{}.mdl", model.name), mdl);
            files.insert(format!("{}.mdx", model.name), mdx);
        }
        files.extend(people::files()?);
        Ok(Self {
            texts: people::texts(),
            ..Self::with(files, &hall::pictures(), "")?
        })
    }

    /// Where the saves go.
    pub fn saves(&self) -> PathBuf {
        self.dir.path().join("saves")
    }

    /// A module of the core's own tests, and what the player can do at first, such as `beta:1`.
    pub fn of(files: Vec<(String, Vec<u8>)>, class: Option<&str>) -> Result<Self, BoxError> {
        let content = Self::with(files.into_iter().collect(), &[], "")?;
        Ok(Self {
            class: class.map(str::to_owned),
            ..content
        })
    }

    /// Files of a module and the pictures of its models.
    pub fn seen(
        files: Vec<(String, Vec<u8>)>,
        pictures: &[(&str, Vec<u8>)],
    ) -> Result<Self, BoxError> {
        Self::with(files.into_iter().collect(), pictures, "")
    }

    /// The module with some more files.
    pub fn of_module_with(more: Vec<(String, Vec<u8>)>) -> Result<Self, BoxError> {
        Self::of(module_files().into_iter().chain(more).collect(), None)
    }

    /// A module of the core's own tests with models that can be seen, and with pictures of its own.
    pub fn furnished(
        files: Vec<(String, Vec<u8>)>,
        class: Option<&str>,
        own: &[(&str, Vec<u8>)],
    ) -> Result<Self, BoxError> {
        let mut files: BTreeMap<String, Vec<u8>> = files.into_iter().collect();
        for model in hall::models() {
            let (mdl, mdx) = model.build();
            files.insert(format!("{}.mdl", model.name), mdl);
            files.insert(format!("{}.mdx", model.name), mdx);
        }
        let mut pictures = hall::pictures();
        pictures.extend(own.iter().cloned());
        let content = Self::with(files, &pictures, "0")?;
        Ok(Self {
            class: class.map(str::to_owned),
            ..content
        })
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
        // The area of the core's tests asks for grass, but no floor has any.
        let grass = ("syn_grass", vec![0; 32 * 32 * 4]);
        for (name, pixels) in pictures.iter().chain([&grass]) {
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
        let folder = |name: &str| serde_json::json!(dir.path().join(name));
        let paths = format!(
            "lab_root = {}\ncotoroid_saves = {}\n",
            folder("lab"),
            folder("saves")
        );
        fs::write(dir.path().join("paths.toml"), paths)?;
        let index = serde_json::json!({ "format": format, "models": known, "textures": seen });
        fs::write(cache.join("index.json"), serde_json::to_vec(&index)?)?;
        Ok(Self {
            dir,
            looks,
            class: None,
            texts: vec!["one".to_owned()],
            powers: Vec::new(),
            skills: Vec::new(),
            size: Vec2::new(480.0, 270.0),
            allowed: Vec::new(),
        })
    }

    /// Take a model out of the cache.
    pub fn lose(&self, model: &str) -> Result<(), BoxError> {
        let file = self.dir.path().join("cache/index.json");
        let mut index: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        let models = index["models"].as_object_mut().ok_or("no models")?;
        models.remove(model).ok_or("there is no such model")?;
        Ok(fs::write(file, serde_json::to_vec(&index)?)?)
    }

    pub fn options(&self) -> Options {
        let folder = |name: &str| -> Option<PathBuf> { Some(self.dir.path().join(name)) };
        Options {
            module: SYNTHETIC_MODULE.to_owned(),
            pc_appearance: self.looks.to_owned(),
            pc_class: self.class.iter().cloned().collect(),
            pc_power: self.powers.clone(),
            pc_skill: self.skills.clone(),
            pc_force_points: if self.powers.is_empty() { "" } else { "40" }.to_owned(),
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
        let config = self.config();
        Ok(Headless::new(config, |context| {
            self.game_with(play, context, Audio::silent())
        })?)
    }

    fn game_with(
        &self,
        config_of_play: PlayConfig,
        context: &mut Context<'_>,
        audio: Audio,
    ) -> Result<Game, BoxError> {
        let mut play = Play::new(self.options().open()?, config_of_play);
        play.config_file = Some(self.dir.path().join("paths.toml"));
        Game::new(context, audio, |tree, fonts| start(tree, fonts, play))
    }

    fn config(&self) -> Config {
        Config {
            size: self.size,
            min_size: None,
            ..config()
        }
    }

    /// Someone who plays the game, once it has loaded.
    pub fn robot(&self) -> Result<Robot, BoxError> {
        self.robot_after(|_| {})
    }

    /// The same, where something is done before the first frame.
    pub fn robot_after(&self, first: impl FnOnce(&mut Tree)) -> Result<Robot, BoxError> {
        let mut robot = self.robot_covered(first)?;
        robot.wait_for_load("the first picture", |robot| {
            let tree = robot.tree();
            let cover = tree.find(tree.root(), "loading");
            cover.is_none_or(|cover| !tree.is_shown(cover))
        })?;
        Ok(robot)
    }

    /// The same as soon as the game goes on, while the cover still fades: for what is heard or said in its first moments.
    pub fn robot_covered(&self, first: impl FnOnce(&mut Tree)) -> Result<Robot, BoxError> {
        let (mut first, mut made) = (Some(first), None);
        let mut load = || first.take().map(|first| self.load(first));
        // The first frame asks for shaders already, so making the robot is a part of it. If it panics, its own test tells.
        FIRST_LOAD.call_once_force(|_| made = load());
        made.or_else(load).ok_or("nothing was loaded")?
    }

    fn load(&self, first: impl FnOnce(&mut Tree)) -> Result<Robot, BoxError> {
        let play = PlayConfig {
            seed: 1,
            tick_limit: None,
            hold_clock: true,
            record: false,
        };
        let mut robot = Robot::new_with(self.config(), |context, audio| {
            self.game_with(play, context, audio)
        })?;
        robot.patience = Duration::from_secs(20);
        // Much that goes wrong is only logged, such as a shader that the engine refuses.
        for what in &self.allowed {
            robot.allow_logged(what);
        }
        robot.keep_quiet(LogLevel::Warn)?;
        // The processor draws, and nobody looks at most of what it draws.
        robot.tree().insert_resource(Tiers {
            level: Level::Low,
            ..Tiers::default()
        });
        first(robot.tree());
        robot.wait_for_load("the area", |robot| {
            robot
                .tree()
                .resource::<View>()
                .is_some_and(|view| view.ready)
        })?;
        Ok(robot)
    }
}

fn field<'a>(of: &'a mut Struct, name: &str) -> Option<&'a mut Value> {
    of.fields
        .iter_mut()
        .find(|field| field.label == name)
        .map(|field| &mut field.value)
}

/// A picture in which every point has one colour, as the game's own files have it.
pub fn plain_tga(side: u8, color: [u8; 3]) -> Vec<u8> {
    plain_tga_with(side, color, 255)
}

/// The same with this alpha.
pub fn plain_tga_with(side: u8, [red, green, blue]: [u8; 3], alpha: u8) -> Vec<u8> {
    let mut file = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, side, 0, side, 0, 32, 8];
    for _ in 0..usize::from(side) * usize::from(side) {
        file.extend([blue, green, red, alpha]);
    }
    file
}

/// Someone asks something, and one can answer in two ways.
pub fn conversation() -> Dlg {
    let text = |text: &str| {
        let substrings = vec![LocSubstring {
            id: 0,
            text: text.to_owned(),
        }];
        Some(LocString {
            strref: None,
            substrings,
        })
    };
    let to = |index: u32| DlgLink {
        index: Some(index),
        ..DlgLink::default()
    };
    let entry = |words: &str, answers: &[u32]| DlgNode {
        text: text(words),
        reply_links: Some(answers.iter().map(|index| to(*index)).collect()),
        ..DlgNode::default()
    };
    let reply = |words: &str, next: &[u32]| DlgNode {
        text: text(words),
        entry_links: Some(next.iter().map(|index| to(*index)).collect()),
        ..DlgNode::default()
    };
    Dlg {
        entries: vec![
            entry("Is anyone there?", &[0, 1]),
            entry("Then come closer.", &[1]),
        ],
        replies: vec![reply("I am.", &[1]), reply("Farewell.", &[])],
        starting: vec![to(0)],
        ..Dlg::default()
    }
}

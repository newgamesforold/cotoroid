// SPDX-License-Identifier: GPL-3.0-or-later
// Throwaway demo of ADR-0071: one speaker three times with one voice. The first two play rows of mouth poses, as the game
// does; the third moves the jaw, the lips and the tongue each by itself (`../movement.py`, `moves.rs`).
// lipdemo <k1|k2> <work folder> [config]
// The work folder holds what the tools made from the game: <k1|k2>/tracks.tsv and <k1|k2>/movement.tsv.
// `lipdemo lips <k1|k2> <work folder> [config]`: the second face moves like the third, but by the original's file
// (<k1|k2>/movement-lip.tsv, `../from_lip.py`).
// `lipdemo blind <work folder> [config]` asks which of two mouths looks better, with both speakers: `blind.rs`.
// `lipdemo blind-lead <work folder> [config]` looks for how early the mouth moves best: `lead.rs`.
// LIPDEMO_PICTURES=<folder> takes pictures of the first line, a frame every 1/30 s, without a window or a sound.
mod bake;
mod blind;
mod check;
mod faces;
mod lead;
mod moves;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cotoroid_formats::lip::{AdmittedLip, Lip};
use cotoroid_frontend::lip_style::{LipStyle, follow, shut_in_pauses};
use cotoroid_frontend::session::{ProfileSession, open_profile_only};
use cotoroid_siloxide::area::actors::bone;
use cotoroid_siloxide::area::models::{AreaModel, Asked, Models};
use cotoroid_siloxide::people::lips;
use cotoroid_siloxide::{fx, ui};
use siloxide::asset::{LoopMode, Transform};
use siloxide::audio::Voice;
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::Rig;

use crate::moves::Moves;

const LAYER: &str = "mouth";
/// How early the third mouth moves, in seconds. Its curves already start towards a sound before it is heard, so this is
/// little: people take a picture slightly ahead of the voice for in time, and one behind it not.
const LEAD: f32 = 0.05;
/// How long before the middle of its sound a key of the original's files is.
const KEYS_EARLY: f32 = 0.125;
const IDEAS: [&str; 5] = [
    "",
    "separate parts",
    "priority of lips and teeth",
    "strength from the voice",
    "overlap",
];

struct Setup {
    profile: &'static str,
    module: &'static str,
    body: &'static str,
    head: &'static str,
    title: &'static str,
}

const K1: Setup = Setup {
    profile: "k1-patched",
    module: "tar_m02aa",
    body: "p_carthbb",
    head: "p_carthh",
    title: "KotOR I: Carth",
};
const K2: Setup = Setup {
    profile: "k2-patched",
    module: "101per",
    body: "p_attonbb",
    head: "p_attonh",
    title: "KotOR II: Atton",
};

struct Line {
    name: String,
    sound: Sound,
    lip: Arc<AdmittedLip>,
    calm: Arc<AdmittedLip>,
    silences: Vec<(f32, f32)>,
    moves: Moves,
    /// The same movement, made from the original's file.
    by_file: Moves,
}

/// A track made from a voice and its words: name, length, then time,shape pairs.
fn made_track(row: &str) -> Option<AdmittedLip> {
    let mut parts = row.split('\t').skip(1);
    let length = parts.next()?.parse().ok()?;
    let (times, shapes) = parts
        .next()?
        .split('|')
        .filter_map(|key| {
            let (time, shape) = key.split_once(',')?;
            Some((time.parse::<f32>().ok()?, shape.parse::<u8>().ok()?))
        })
        .unzip();
    Some(AdmittedLip {
        length,
        times,
        shapes,
    })
}

#[derive(Default)]
struct Person {
    parts: Vec<NodeId>,
    at: f32,
    rest: f32,
}

struct Demo {
    setup: &'static Setup,
    lines: Vec<Line>,
    line: usize,
    voice: Option<Voice>,
    gap: f32,
    /// Frame time since the voice began, which the first mouth goes by as the game does.
    clock: f32,
    /// Where the voice is.
    heard: f32,
    lead: f32,
    /// How far the third mouth moves, of what was meant.
    amount: f32,
    /// Which of the four ideas the third mouth does without. 0: none.
    without: usize,
    paused: bool,
    /// The second mouth plays our track, not the original's.
    is_ours: bool,
    /// The second mouth moves as the third does, by the original's file.
    compares: bool,
    people: [Person; 3],
    ready: bool,
    holders: [NodeId; 3],
    /// Takes pictures: goes on by itself without a voice.
    is_silent: bool,
}

fn stand(tree: &mut Tree, node: NodeId) {
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        for clip in ["tlknorm", "pause1"] {
            if rig.player.clip(clip).is_some() {
                _ = rig.player.set_looping(clip, LoopMode::Loop);
                _ = rig.player.play(clip);
                break;
            }
        }
    }
}

impl Demo {
    fn build(&mut self, tree: &mut Tree, models: &mut Models) -> bool {
        let mut get = |name: &str| -> Option<Arc<AreaModel>> {
            match models.ask(tree, name) {
                Asked::Here(model) => Some(model),
                Asked::Wait => None,
                Asked::Never => panic!("no model {name}"),
            }
        };
        let (body, head) = (get(self.setup.body), get(self.setup.head));
        let (Some(body), Some(head)) = (body, head) else {
            return false;
        };
        for (holder, person) in self.holders.into_iter().zip(&mut self.people) {
            let own = body.spawn(tree, holder, Transform::default());
            stand(tree, own);
            let hook = bone(tree, own, &body, "headhook").expect("a neck");
            let face = head.spawn(tree, hook, Transform::default());
            stand(tree, face);
            person.parts = vec![face, own];
        }
        true
    }

    fn begin(&mut self, tree: &mut Tree) {
        let audio = tree.resource::<Audio>().expect("sound").clone();
        if let Some(voice) = self.voice.take() {
            voice.stop();
        }
        self.voice = Some(audio.play(&self.lines[self.line].sound));
        (self.gap, self.clock, self.heard, self.paused) = (0.0, 0.0, 0.0, false);
        let line = &self.lines[self.line];
        let (times, shapes) = shut_in_pauses(&line.lip.times, &line.lip.shapes, &line.silences);
        let enhanced = if self.is_ours {
            Arc::clone(&line.calm)
        } else {
            Arc::new(AdmittedLip {
                length: line.lip.length,
                times,
                shapes,
            })
        };
        for (person, (lip, style)) in self.people.iter_mut().zip([
            (&line.lip, LipStyle::Original),
            (&enhanced, LipStyle::Enhanced),
        ]) {
            (person.at, person.rest) = (0.0, 1.0);
            for part in &person.parts {
                if let Some(rig) = tree.get_mut::<Rig>(*part) {
                    rig.player.remove_layer(LAYER);
                    if !(self.compares && style == LipStyle::Enhanced) {
                        lips::start(&mut rig.player, lip, style);
                    }
                }
            }
        }
        (self.people[2].at, self.people[2].rest) = (0.0, 1.0);
        self.pose(tree);
    }

    /// Gives the third mouth its curves, which can change in the middle of a line.
    fn pose(&self, tree: &mut Tree) {
        let line = &self.lines[self.line];
        let second = self.people[1].parts.iter().filter(|_| self.compares);
        let second = second.map(|part| (part, &line.by_file, usize::from(self.is_ours)));
        let third = self.people[2].parts.iter();
        for (part, moves, way) in second.chain(third.map(|part| (part, &line.moves, self.without)))
        {
            if let Some(rig) = tree.get_mut::<Rig>(*part) {
                rig.player.remove_layer(LAYER);
                if let Some(clip) = rig
                    .player
                    .clip("talk")
                    .and_then(|talk| moves.clip(talk, way, self.amount))
                {
                    rig.player.insert(Arc::new(clip));
                    _ = rig.player.layer(LAYER).play(moves::NAME);
                }
            }
        }
    }

    fn say(&self, tree: &mut Tree) {
        let line = &self.lines[self.line];
        let set = |tree: &mut Tree, name: &str, text: String| {
            let node = tree.find_anywhere(tree.root(), name);
            if let Some(label) = node.and_then(|node| tree.get_mut::<Label>(node)) {
                label.text = text;
            }
        };
        let without = if self.without == 0 {
            "all four ideas".to_owned()
        } else {
            format!("WITHOUT {}", IDEAS[self.without])
        };
        set(
            tree,
            "second",
            if self.compares && self.is_ours {
                "original file + loudness and pauses of the voice"
            } else if self.compares {
                "original file, new movement"
            } else if self.is_ours {
                "our track, artists' poses"
            } else {
                "the game's track, artists' poses"
            }
            .to_owned(),
        );
        set(tree, "third", without.clone());
        set(
            tree,
            "state",
            format!(
                "Right face: {without}, movement {:.0} %, {:.0} ms {}",
                self.amount * 100.0,
                self.lead.abs() * 1000.0,
                if self.lead >= 0.0 { "early" } else { "late" }
            ),
        );
        set(
            tree,
            "line",
            format!(
                "{}  -  line {} of {}  ({})",
                self.setup.title,
                self.line + 1,
                self.lines.len(),
                line.name
            ),
        );
    }

    fn change(&mut self, tree: &mut Tree, event: &InputEvent) -> bool {
        if event.is_press(Key::ArrowUp) {
            self.amount = (self.amount + 0.1).min(1.6);
        } else if event.is_press(Key::ArrowDown) {
            self.amount = (self.amount - 0.1).max(0.4);
        } else if let Some(idea) = [Key::Digit1, Key::Digit2, Key::Digit3, Key::Digit4]
            .into_iter()
            .position(|key| event.is_press(key))
        {
            self.without = if self.without == idea + 1 {
                0
            } else {
                idea + 1
            };
        } else if event.is_press(Key::Digit0) {
            (self.lead, self.amount, self.without) = (LEAD, 1.0, 0);
        } else {
            return false;
        }
        if self.ready && self.voice.is_some() {
            self.pose(tree);
        }
        true
    }
}

impl Behavior for Demo {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let count = self.lines.len();
        if self.change(tree, event) {
        } else if event.is_press(Key::ArrowLeft) {
            self.lead += 0.01;
        } else if event.is_press(Key::ArrowRight) {
            self.lead -= 0.01;
        } else if event.is_press(Key::KeyT) {
            self.is_ours = !self.is_ours;
            if self.ready {
                self.begin(tree);
            }
        } else if event.is_press(Key::KeyR) {
            if self.ready {
                self.begin(tree);
            }
        } else if event.is_press(Key::KeyN) {
            self.line = (self.line + 1) % count;
            if self.ready {
                self.begin(tree);
            }
        } else if event.is_press(Key::KeyB) {
            self.line = (self.line + count - 1) % count;
            if self.ready {
                self.begin(tree);
            }
        } else if event.is_press(Key::Space) {
            self.paused = !self.paused;
            if let Some(voice) = &self.voice {
                if self.paused {
                    voice.pause()
                } else {
                    voice.resume()
                }
            }
        } else if event.is_press(Key::Escape) {
            tree.exit();
        } else {
            return false;
        }
        self.say(tree);
        true
    }

    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        if !self.ready {
            self.ready = tree
                .with_resource::<Models, _>(|models, tree| {
                    models.begin_frame(false);
                    self.build(tree, models)
                })
                .unwrap_or(false);
            if self.ready {
                self.say(tree);
            }
            return;
        }
        tree.with_resource::<Models, _>(|models, _| models.begin_frame(true));
        let Some(voice) = &self.voice else {
            self.gap += delta;
            if self.gap > 1.0 {
                self.begin(tree);
            }
            return;
        };
        if self.paused {
            return;
        }
        let (finished, length) = (
            if self.is_silent {
                self.heard > self.lines[self.line].lip.length
            } else {
                voice.is_finished()
            },
            self.lines[self.line].lip.length,
        );
        // After its end the voice tells no more, so frame time goes on from there.
        self.heard = if finished || self.is_silent {
            self.heard + delta
        } else {
            follow(self.heard, delta, voice.audible_position() as f32)
        };
        self.clock += delta;
        if self.is_silent {
            tree.insert_resource(moves::At(self.heard));
        }
        let ats = [
            if self.compares {
                // As far ahead of the voice as the others, so that only the shapes and the movement differ.
                (self.heard + self.lead - KEYS_EARLY).max(0.0)
            } else if self.is_silent {
                self.heard
            } else {
                self.clock
            },
            self.heard + if self.compares { self.lead } else { 0.0 },
            self.heard + self.lead,
        ];
        for (person, at) in self.people.iter_mut().zip(ats) {
            person.at = at;
        }
        for person in &mut self.people {
            if person.at >= length {
                person.rest = (person.rest - delta / 0.5).max(0.0);
            }
            for part in &person.parts {
                if let Some(rig) = tree.get_mut::<Rig>(*part)
                    && rig.player.layers().any(|layer| layer == LAYER)
                {
                    let mut layer = rig.player.layer(LAYER);
                    layer.pause();
                    layer.seek(person.at.clamp(0.0, length));
                    layer.set_strength(person.rest, 0.0);
                }
            }
        }
        if finished && self.people.iter().all(|person| person.rest <= 0.0) {
            self.voice = None;
            self.gap = 0.0;
            self.line = (self.line + 1) % self.lines.len();
            self.say(tree);
        }
    }
}

fn lines(
    session: &mut ProfileSession,
    setup: &Setup,
    tracks: &str,
    mut moves: BTreeMap<String, Moves>,
    mut by_file: BTreeMap<String, Moves>,
) -> Vec<Line> {
    if let Err(error) = session.audio.set_module(setup.module) {
        eprintln!("module: {error}");
    }
    let mut found = Vec::new();
    for row in tracks.lines() {
        let name = row.split('\t').next().unwrap_or_default().to_owned();
        let Ok(Some((_, bytes))) = session.audio.resolve_lip(&name) else {
            continue;
        };
        let Ok(Some(lip)) = Lip::parse_optional(&bytes) else {
            continue;
        };
        let Ok(lip) = lip.admit() else { continue };
        // Any line that is long enough to judge, in the order of the tracks.
        if lip.length < 4.0 {
            continue;
        }
        let Ok(Some((provider, bytes))) = session.audio.resolve(&name) else {
            continue;
        };
        let Ok(asset) = session.audio_cache.prepare(&name, &provider, &bytes) else {
            continue;
        };
        let Ok(sound) = std::fs::read(asset.path)
            .map_err(|_| ())
            .and_then(|bytes| Sound::from_bytes(bytes).map_err(|_| ()))
        else {
            continue;
        };
        let silences = lips::pauses_of(&sound);
        if silences.is_empty() {
            continue;
        }
        let Some(calm) = made_track(row) else {
            continue;
        };
        let moves = moves.remove(&name).unwrap_or_default();
        found.push(Line {
            moves,
            by_file: by_file.remove(&name).unwrap_or_default(),
            name,
            sound,
            lip: Arc::new(lip),
            calm: Arc::new(calm),
            silences,
        });
        if found.len() == 12 {
            break;
        }
    }
    found
}

/// The lines of a speaker, and where the converted models of that game are.
fn open(
    setup: &Setup,
    work: &Path,
    config: Option<&str>,
) -> Result<(Vec<Line>, BTreeMap<String, PathBuf>), BoxError> {
    let tracks = std::fs::read_to_string(work.join(&setup.profile[..2]).join("tracks.tsv"))?;
    // The configuration named, else that of an installed copy, else the one found from here upward.
    let installed = std::env::var_os("LOCALAPPDATA")
        .map(|folder| PathBuf::from(folder).join("Cotoroid/config/paths.toml"));
    let file = config
        .map(PathBuf::from)
        .or(installed.filter(|file| file.is_file()));
    // The blind tests need no movement.
    let moves =
        Moves::read(&work.join(&setup.profile[..2]).join("movement.tsv")).unwrap_or_default();
    let mut session = open_profile_only(file.as_deref(), Path::new("."), setup.profile)?;
    let by_file =
        Moves::read(&work.join(&setup.profile[..2]).join("movement-lip.tsv")).unwrap_or_default();
    let lines = lines(&mut session, setup, &tracks, moves, by_file);
    println!("{}: {} lines", setup.title, lines.len());
    if lines.is_empty() {
        return Err(format!("{}: no lines", setup.title).into());
    }
    Ok((lines, session.models.clone()))
}

fn blind_test(test: blind::Test, work: PathBuf, config: Option<&str>) -> Result<(), BoxError> {
    let (mut speakers, mut paths) = (Vec::new(), BTreeMap::new());
    for setup in [&K1, &K2] {
        let (lines, mut models) = open(setup, &work, config)?;
        // Only the speaker's own: the games share names of models that differ.
        paths.extend(
            [setup.body, setup.head]
                .into_iter()
                .filter_map(|name| models.remove_entry(name)),
        );
        speakers.push(blind::Speaker { setup, lines });
    }
    blind::run(test, speakers, paths, work)
}

fn main() -> Result<(), BoxError> {
    let arguments: Vec<String> = std::env::args().collect();
    let config = arguments.get(3).map(String::as_str);
    let test = match arguments.get(1).map(String::as_str) {
        Some("blind") => Some(blind::Test::Poses),
        Some("blind-lead") => Some(blind::Test::Lead),
        _ => None,
    };
    if let Some(test) = test {
        return blind_test(
            test,
            PathBuf::from(
                arguments
                    .get(2)
                    .ok_or("usage: lipdemo <blind|blind-lead> <work folder> [config]")?,
            ),
            config,
        );
    }
    if arguments.get(1).is_some_and(|mode| mode == "bake") {
        let folder = arguments
            .get(2)
            .ok_or("usage: lipdemo bake <folder> [config ...] [--sounds <folder>]")?;
        return bake::run(Path::new(folder), &arguments[3..]);
    }
    if let Some(mode @ ("check" | "faces")) = arguments.get(1).map(String::as_str) {
        let (Some(game), Some(work)) = (arguments.get(2), arguments.get(3)) else {
            return Err("usage: lipdemo <check|faces> <k1|k2> <work folder> [config]".into());
        };
        let setup = if game == "k1" { &K1 } else { &K2 };
        let mut session = open_profile_only(
            arguments.get(4).map(Path::new),
            Path::new("."),
            setup.profile,
        )?;
        session.audio.set_module(setup.module)?;
        if mode == "faces" {
            return faces::run(
                session,
                setup,
                Path::new(work).join(game),
                arguments.get(5).map(String::as_str),
            );
        }
        return check::run(session, setup.head, &Path::new(work).join(game));
    }
    let compares = arguments.get(1).is_some_and(|mode| mode == "lips");
    let mut arguments = arguments;
    if compares {
        arguments.remove(1);
    }
    let config = arguments.get(3).map(String::as_str);
    let is_second = arguments.get(1).is_none_or(|game| game != "k1");
    let setup: &'static Setup = if is_second { &K2 } else { &K1 };
    let work = PathBuf::from(
        arguments
            .get(2)
            .ok_or("usage: lipdemo <k1|k2> <work folder> [config]")?,
    );
    let (lines, paths) = open(setup, &work, config)?;
    if lines.iter().any(|line| line.moves.is_empty()) {
        return Err("no movement.tsv for these lines: make it with make_movement.py".into());
    }
    if compares && lines.iter().any(|line| line.by_file.is_empty()) {
        return Err("no movement-lip.tsv for these lines: make it with from_lip.py".into());
    }
    let pictures = std::env::var_os("LIPDEMO_PICTURES").map(PathBuf::from);
    let (is_silent, length) = (pictures.is_some(), lines[0].lip.length);
    let config = Config {
        title: "Lip sync: a mouth of separate parts".to_owned(),
        size: Vec2::new(1280.0, 720.0),
        ..Config::default()
    };
    let start = move |tree: &mut Tree, fonts: &mut Fonts| {
        ui::look(tree, fonts)?;
        fx::prepare(tree, fonts)?;
        let models = Models::new(paths)?;
        tree.insert_resource(models);
        let root = tree.root();
        let world = tree.spawn_3d(root, "world", Transform::default());
        // Seen from the front, the left of the picture is +X.
        let holders = [0.27, 0.0, -0.27]
            .map(|x| tree.spawn_3d(world, "person", Transform::at(Vec3::new(x, 0.0, 0.0))));
        let eye = Vec3::new(0.0, 1.655, -2.3);
        let place = Transform {
            translation: eye,
            rotation: Quat::from_rotation_y(std::f32::consts::PI),
            scale: Vec3::ONE,
        };
        let camera = tree.spawn_3d(world, "camera", place);
        let mut view = Camera3d::default();
        view.0.projection = siloxide::render::Projection::Perspective {
            fov_y: 13.5f32.to_radians(),
        };
        view.0.near = 0.05;
        tree.insert(camera, view);
        for (at, energy) in [
            (Vec3::new(1.2, 2.4, -2.0), 1.9),
            (Vec3::new(-1.2, 2.2, -2.0), 1.4),
            (Vec3::new(0.0, 2.4, 1.5), 1.5),
        ] {
            let lamp = tree.spawn_3d(world, "lamp", Transform::at(at));
            tree.insert(
                lamp,
                Light3d(Light::omni(
                    Vec3::ZERO,
                    8.0,
                    Vec3::new(1.0, 0.96, 0.9),
                    energy,
                )),
            );
        }
        let mut screen = Screen3d::new(camera);
        screen.quality.samples = 4;
        screen.environment.background = Vec3::new(0.02, 0.025, 0.035);
        screen.environment.ambient = Vec3::splat(0.22);
        tree.insert(root, screen);
        let side = |title: &str, below: Element<Label>| {
            column().child(label(title).style("Title")).child(below)
        };
        tree.add(
            root,
            side(
                "Original",
                label(if compares {
                    "timed like the others"
                } else {
                    "as Cotoroid plays it now"
                }),
            )
            .place(Place::TopLeft, 32.0),
        );
        tree.add(
            root,
            side(
                if compares {
                    "File + new movement"
                } else {
                    "Enhanced"
                },
                label(" ").name("second"),
            )
            .place(Place::Top, 32.0),
        );
        tree.add(
            root,
            side(
                if compares {
                    "Full new version"
                } else {
                    "Separate parts"
                },
                label(" ").name("third"),
            )
            .place(Place::TopRight, 32.0),
        );
        tree.add(root, panel().child(column().child(label("").name("line")).child(label("").name("state")).child(label(
            "1 parts   2 priority   3 strength   4 overlap: off and on    Up / Down: more / less movement    Left / Right: earlier / later    0: reset",
        )).child(label("Space: pause    R: again    N / B: next / previous line    T: track of the middle face    Esc: close"))).place(Place::Bottom, 12.0));
        let demo = Demo {
            setup,
            lines,
            line: 0,
            voice: None,
            gap: 0.0,
            clock: 0.0,
            heard: 0.0,
            lead: LEAD,
            amount: 1.0,
            without: 0,
            paused: false,
            is_ours: false,
            compares,
            people: Default::default(),
            ready: false,
            holders,
            is_silent,
        };
        let node = tree.spawn(root, "demo");
        tree.attach(node, demo);
        Ok(())
    };
    match pictures {
        Some(folder) => moves::pictures(config, start, &folder, length),
        None => siloxide::run(config, start).map_err(Into::into),
    }
}

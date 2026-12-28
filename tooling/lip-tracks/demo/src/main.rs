// SPDX-License-Identifier: GPL-3.0-or-later
// Throwaway demo of ADR-0071: one speaker three times with one voice and one track, but three sets of mouth poses.
// lipdemo <k1|k2> <work folder> [config]
// The work folder holds what the tools made from the game: <k1|k2>/tracks.tsv and poses.tsv.
// LIPCHART=1 shows the sixteen shapes one after another; LIPDEMO_TRACE=1 writes the timing to trace.tsv.
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use cotoroid_formats::lip::{AdmittedLip, Lip};
use cotoroid_frontend::session::{ProfileSession, open_profile_only};
use cotoroid_siloxide::area::actors::bone;
use cotoroid_siloxide::area::models::{AreaModel, Asked, Models};
use cotoroid_siloxide::{fx, ui};
use siloxide::asset::{AnimationPlayer, Clip, LoopMode, Track, TrackValues, Transform};
use siloxide::audio::Voice;
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::Rig;

const LAYER: &str = "mouth";
const SHAPES: usize = 16;

struct Setup { profile: &'static str, module: &'static str, body: &'static str, head: &'static str, shift: f32, title: &'static str }

const K1: Setup = Setup { profile: "k1-patched", module: "danm13", body: "p_carthbb", head: "p_carthh", shift: 0.05, title: "KotOR I: Carth" };
const K2: Setup = Setup { profile: "k2-patched", module: "101per", body: "p_attonbb", head: "p_attonh", shift: 0.05, title: "KotOR II: Atton" };

struct Line { name: String, sound: Sound, lip: Arc<AdmittedLip>, calm: Arc<AdmittedLip>, silences: Vec<(f32, f32)> }

/// A track made from a voice and its words: name, length, then time,shape pairs.
fn made_track(row: &str) -> Option<AdmittedLip> {
    let mut parts = row.split('\t').skip(1);
    let length = parts.next()?.parse().ok()?;
    let (times, shapes) = parts.next()?.split('|').filter_map(|key| { let (time, shape) = key.split_once(',')?; Some((time.parse::<f32>().ok()?, shape.parse::<u8>().ok()?)) }).unzip();
    Some(AdmittedLip { length, times, shapes })
}

const RATE: u32 = 48_000;
/// A silence is at least this long, in seconds, and this much quieter than the loud parts of its line, in decibels.
const SHORTEST: f32 = 0.25;
const QUIET: f32 = -30.0;
/// The silences between the words of a line, as this engine plays it.
fn silences(sound: &Sound) -> Vec<(f32, f32)> {
    let (audio, mut out) = Audio::offline(RATE);
    let _voice = audio.play(sound);
    let step = RATE as usize / 100;
    let frames = out.render((sound.duration() * f64::from(RATE)) as usize);
    let loud: Vec<f32> = frames.chunks(step).map(|run| (run.iter().map(|frame| frame[0] * frame[0]).sum::<f32>() / run.len() as f32).sqrt()).collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f32::total_cmp);
    let limit = sorted[sorted.len() * 95 / 100] * 10f32.powf(QUIET / 20.0);
    let (mut found, mut since) = (Vec::new(), None);
    let mut has_spoken = false;
    for (at, level) in loud.iter().enumerate() {
        let now = at as f32 / 100.0;
        if *level > limit {
            if let Some(since) = since.take() && has_spoken && now - since >= SHORTEST { found.push((since, now)); }
            has_spoken = true;
        } else if since.is_none() { since = Some(now); }
    }
    found
}

#[derive(Default)]
struct Person { parts: Vec<NodeId>, at: f32, rest: f32 }

struct Demo {
    setup: &'static Setup,
    lines: Vec<Line>,
    line: usize,
    voice: Option<Voice>,
    /// Frames since the voice began.
    frames: u32,
    gap: f32,
    clock: f32,
    shift: f32,
    paused: bool,
    /// All three faces play the original's track, not ours.
    is_original: bool,
    /// Shows one shape after another, all three kinds of pose side by side.
    is_chart: bool,
    people: [Person; 3],
    ready: bool,
    holders: [NodeId; 3],
    camera: NodeId,
    trace: Option<Vec<String>>,
}

/// The poses as the artists keyed them: sixteen, a thirtieth of a second apart, the first at 0.
fn keyed(player: &mut AnimationPlayer, shape: usize) -> Option<String> {
    let name = format!("keyed mouth {shape}");
    if player.clip(&name).is_some() { return Some(name); }
    let talk = player.clip("talk")?;
    let time = (shape as f32 / 30.0).min(talk.duration);
    let tracks: Vec<Track> = talk.tracks.iter().filter_map(|track| {
        let mut place = Transform::default();
        track.apply(time, None, &mut place);
        let values = match &track.values {
            TrackValues::Translation(_) => TrackValues::Translation(vec![place.translation]),
            TrackValues::Rotation(_) => TrackValues::Rotation(vec![place.rotation]),
            _ => return None,
        };
        let mut still = track.clone();
        still.times = vec![0.0];
        still.values = values;
        Some(still)
    }).collect();
    if tracks.is_empty() { return None; }
    player.insert(Arc::new(Clip { name: name.clone(), tracks, ..Clip::default() }));
    Some(name)
}

/// Our own poses: game, shape, bone, what of it, and its value.
static POSES: OnceLock<String> = OnceLock::new();

fn made(player: &mut AnimationPlayer, game: &str, shape: usize) -> Option<String> {
    let name = format!("made mouth {shape}");
    if player.clip(&name).is_some() { return Some(name); }
    let talk = player.clip("talk")?;
    let mut tracks = Vec::new();
    for row in POSES.get()?.lines() {
        let part: Vec<&str> = row.split('\t').collect();
        if part[0] != game || part[1] != shape.to_string() { continue; }
        let v: Vec<f32> = part[4].split(',').filter_map(|own| own.parse().ok()).collect();
        let is_turn = part[3] == "rotation";
        let like = talk.tracks.iter().find(|track| (track.target == part[2] || track.target.ends_with(&format!("/{}", part[2]))) && matches!(track.values, TrackValues::Rotation(_)) == is_turn && matches!(track.values, TrackValues::Rotation(_) | TrackValues::Translation(_)));
        let Some(like) = like else { continue };
        let mut still = like.clone();
        still.times = vec![0.0];
        still.values = if is_turn { TrackValues::Rotation(vec![Quat::from_xyzw(v[0], v[1], v[2], v[3])]) } else { TrackValues::Translation(vec![Vec3::new(v[0], v[1], v[2])]) };
        tracks.push(still);
    }
    if tracks.len() < 6 { return None; }
    player.insert(Arc::new(Clip { name: name.clone(), tracks, ..Clip::default() }));
    Some(name)
}

#[derive(Clone, Copy, PartialEq)]
enum Poses { Now, Keyed, Made }

/// As in `people/lips.rs`.
fn shape(player: &mut AnimationPlayer, shape: usize) -> Option<String> {
    let name = format!("mouth {shape}");
    if player.clip(&name).is_some() { return Some(name); }
    let baked = player.clip(&format!("__cotoroid_lip_pose_{shape:02}"));
    let mut tracks = baked.map_or(Vec::new(), |clip| clip.tracks.clone());
    if let Some(talk) = player.clip("talk") {
        let time = talk.duration * (shape + 1) as f32 / SHAPES as f32;
        tracks.extend(talk.tracks.iter().filter_map(|track| {
            let is_glow = matches!(&track.values, TrackValues::Property(name, _) if name == "illum");
            let now = is_glow.then(|| track.amount(time, None))??;
            Some(Track::property(&track.target, "illum", [(0.0, now)]))
        }));
    }
    if tracks.is_empty() { return None; }
    player.insert(Arc::new(Clip { name: name.clone(), tracks, ..Clip::default() }));
    Some(name)
}

fn start(player: &mut AnimationPlayer, lip: &AdmittedLip, poses: Poses, game: &str) -> bool {
    let shapes: Option<Vec<_>> = (0..SHAPES).map(|own| match poses { Poses::Now => shape(player, own), Poses::Keyed => keyed(player, own), Poses::Made => made(player, game, own).or_else(|| keyed(player, own)) }).collect();
    let Some(shapes) = shapes else { return false };
    let row: Vec<_> = lip.times.iter().zip(&lip.shapes)
        .map(|(time, shape)| (*time, shapes[usize::from(*shape).min(SHAPES - 1)].as_str())).collect();
    player.layer(LAYER).set_release(None);
    player.play_shapes(LAYER, &row, 0.0).is_ok()
}

fn stand(tree: &mut Tree, node: NodeId) {
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        for clip in if std::env::var_os("LIPCHART").is_some() { ["", ""] } else { ["tlknorm", "pause1"] } {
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
            match models.ask(tree, name) { Asked::Here(model) => Some(model), Asked::Wait => None, Asked::Never => panic!("no model {name}") }
        };
        let (body, head) = (get(self.setup.body), get(self.setup.head));
        let (Some(body), Some(head)) = (body, head) else { return false };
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
        if let Some(voice) = self.voice.take() { voice.stop(); }
        self.voice = Some(audio.play(&self.lines[self.line].sound));
        (self.frames, self.gap, self.clock) = (0, 0.0, 0.0);
        let lips = std::array::from_fn::<_, 3, _>(|_| Arc::clone(if self.is_original { &self.lines[self.line].lip } else { &self.lines[self.line].calm }));
        for (index, (person, lip)) in self.people.iter_mut().zip(&lips).enumerate() {
            (person.at, person.rest) = (0.0, 1.0);
            for part in &person.parts {
                if let Some(rig) = tree.get_mut::<Rig>(*part) {
                    rig.player.remove_layer(LAYER);
                    start(&mut rig.player, lip, [Poses::Now, Poses::Keyed, Poses::Made][index], &self.setup.profile[..2]);
                }
            }
        }
    }

    fn say(&self, tree: &mut Tree) {
        let line = &self.lines[self.line];
        let set = |tree: &mut Tree, name: &str, text: String| {
            let node = tree.find_anywhere(tree.root(), name);
            if let Some(label) = node.and_then(|node| tree.get_mut::<Label>(node)) { label.text = text; }
        };
        set(tree, "shift", if self.shift.abs() < 0.001 { format!("{}, no offset", if self.is_original { "Original track" } else { "Our in-between track" }) } else { format!("{}, mouth {:.0} ms {}", if self.is_original { "Original track" } else { "Our in-between track" }, self.shift.abs() * 1000.0, if self.shift > 0.0 { "earlier" } else { "later" }) });
        set(tree, "line", format!("{}  -  line {} of {}  ({})", self.setup.title, self.line + 1, self.lines.len(), line.name));
    }
}

impl Behavior for Demo {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        let count = self.lines.len();
        if event.is_press(Key::ArrowLeft) { self.shift += 0.01; }
        else if event.is_press(Key::ArrowRight) { self.shift -= 0.01; }
        else if event.is_press(Key::Digit0) { self.shift = self.setup.shift; }
        else if event.is_press(Key::KeyT) { self.is_original = !self.is_original; if self.ready { self.begin(tree); } }
        else if event.is_press(Key::KeyR) { if self.ready { self.begin(tree); } }
        else if event.is_press(Key::KeyN) { self.line = (self.line + 1) % count; if self.ready { self.begin(tree); } }
        else if event.is_press(Key::KeyB) { self.line = (self.line + count - 1) % count; if self.ready { self.begin(tree); } }
        else if event.is_press(Key::Space) {
            self.paused = !self.paused;
            if let Some(voice) = &self.voice { if self.paused { voice.pause() } else { voice.resume() } }
        }
        else if event.is_press(Key::Escape) { tree.exit(); }
        else { return false; }
        self.say(tree);
        true
    }

    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        if !self.ready {
            self.ready = tree.with_resource::<Models, _>(|models, tree| { models.begin_frame(false); self.build(tree, models) }).unwrap_or(false);
            if self.ready { self.say(tree); }
            return;
        }
        tree.with_resource::<Models, _>(|models, _| models.begin_frame(true));
        if self.is_chart {
            let at = (self.gap / 0.4) as usize;
            let is_new = self.frames != at as u32 + 1;
            self.gap += delta;
            if is_new && at < SHAPES {
                self.frames = at as u32 + 1;
                let still = AdmittedLip { length: 1.0, times: vec![0.0, 1.0], shapes: vec![at as u8, at as u8] };
                for (index, person) in self.people.iter().enumerate() {
                    for part in &person.parts {
                        if let Some(rig) = tree.get_mut::<Rig>(*part) {
                            rig.player.remove_layer(LAYER);
                            if start(&mut rig.player, &still, [Poses::Now, Poses::Keyed, Poses::Made][index], &self.setup.profile[..2]) {
                                let mut layer = rig.player.layer(LAYER);
                                layer.pause();
                                layer.seek(0.5);
                                layer.set_strength(1.0, 0.0);
                            }
                        }
                    }
                }
                let sign = tree.find_anywhere(tree.root(), "silence");
                if let Some(label) = sign.and_then(|node| tree.get_mut::<Label>(node)) { label.text = format!("shape {at}."); }
            }
            return;
        }
        let Some(voice) = &self.voice else {
            self.gap += delta;
            if self.gap > 1.0 { self.begin(tree); }
            return;
        };
        if self.paused { return; }
        // Today: the lips see the voice one frame after it began, and count frame time from the next one on.
        self.frames += 1;
        if self.frames > 1 { self.clock += delta; }
        let heard = voice.audible_position() as f32;
        let finished = voice.is_finished();
        let length = self.lines[self.line].lip.length;
        // After the end the voice tells no more, so frame time goes on from there.
        let is_silent = self.lines[self.line].silences.iter().any(|(from, to)| (*from..*to).contains(&heard));
        let sign = tree.find_anywhere(tree.root(), "silence");
        if let Some(label) = sign.and_then(|node| tree.get_mut::<Label>(node)) { label.text = if is_silent { "silence" } else { " " }.to_owned(); }
        let shown = &mut self.people;
        shown[0].at = self.clock + self.shift;
        shown[1].at = self.clock + self.shift;
        shown[2].at = self.clock + self.shift;
        if let Some(trace) = &mut self.trace && self.frames % 6 == 0 {
            trace.push(format!("{}\t{:.3}\t{heard:.3}\t{:.3}\t{:.3}", self.lines[self.line].name, self.clock, shown[0].at, shown[1].at));
        }
        for person in &mut self.people {
            if person.at >= length { person.rest = (person.rest - delta / 0.5).max(0.0); }
            for part in &person.parts {
                if let Some(rig) = tree.get_mut::<Rig>(*part) && rig.player.layers().any(|layer| layer == LAYER) {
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
            if let Some(trace) = &self.trace { _ = std::fs::write("trace.tsv", trace.join("\n")); }
        }
        let _ = self.camera;
    }
}

fn lines(session: &mut ProfileSession, setup: &Setup, tracks: &str) -> Vec<Line> {
    if let Err(error) = session.audio.set_module(setup.module) { eprintln!("module: {error}"); }
    let mut found = Vec::new();
    for row in tracks.lines() {
        let name = row.split('\t').next().unwrap_or_default().to_owned();
        let Ok(Some((_, bytes))) = session.audio.resolve_lip(&name) else { continue };
        let Ok(Some(lip)) = Lip::parse_optional(&bytes) else { continue };
        let Ok(lip) = lip.admit() else { continue };
        // Any line that is long enough to judge, in the order of the tracks.
        if lip.length < 4.0 { continue; }
        let Ok(Some((provider, bytes))) = session.audio.resolve(&name) else { continue };
        let Ok(asset) = session.audio_cache.prepare(&name, &provider, &bytes) else { continue };
        let Ok(sound) = std::fs::read(asset.path).map_err(|_| ()).and_then(|bytes| Sound::from_bytes(bytes).map_err(|_| ())) else { continue };
        let silences = silences(&sound);
        if silences.is_empty() { continue; }
        let Some(calm) = made_track(row) else { continue };
        found.push(Line { name, sound, lip: Arc::new(lip), calm: Arc::new(calm), silences });
        if found.len() == 12 { break; }
    }
    found
}

fn main() -> Result<(), BoxError> {
    let arguments: Vec<String> = std::env::args().collect();
    let is_second = arguments.get(1).is_none_or(|game| game != "k1");
    let setup: &'static Setup = if is_second { &K2 } else { &K1 };
    let work = PathBuf::from(arguments.get(2).ok_or("usage: lipdemo <k1|k2> <work folder> [config]")?);
    let tracks = std::fs::read_to_string(work.join(&setup.profile[..2]).join("tracks.tsv"))?;
    _ = POSES.set(std::fs::read_to_string(work.join("poses.tsv"))?);
    // The configuration named, else that of an installed copy, else the one found from here upward.
    let installed = std::env::var_os("LOCALAPPDATA").map(|folder| PathBuf::from(folder).join("Cotoroid/config/paths.toml"));
    let file = arguments.get(3).map(PathBuf::from).or(installed.filter(|file| file.is_file()));
    let mut session = open_profile_only(file.as_deref(), Path::new("."), setup.profile)?;
    let lines = lines(&mut session, setup, &tracks);
    println!("{}: {} lines", setup.title, lines.len());
    if lines.is_empty() { return Err("no lines".into()); }
    let paths = session.models.clone();
    let config = Config { title: "Lip sync: the poses".to_owned(), size: Vec2::new(1280.0, 720.0), ..Config::default() };
    siloxide::run(config, move |tree, fonts| {
        ui::look(tree, fonts)?;
        fx::prepare(tree, fonts)?;
        let models = Models::new(paths)?;
        tree.insert_resource(models);
        let root = tree.root();
        let world = tree.spawn_3d(root, "world", Transform::default());
        // Seen from the front, the left of the picture is +X.
        let holders = [0.27, 0.0, -0.27].map(|x| tree.spawn_3d(world, "person", Transform::at(Vec3::new(x, 0.0, 0.0))));
        let eye = Vec3::new(0.0, 1.655, -2.3);
        let place = Transform { translation: eye, rotation: Quat::from_rotation_y(std::f32::consts::PI), scale: Vec3::ONE };
        let camera = tree.spawn_3d(world, "camera", place);
        let mut view = Camera3d::default();
        view.0.projection = siloxide::render::Projection::Perspective { fov_y: 13.5f32.to_radians() };
        view.0.near = 0.05;
        tree.insert(camera, view);
        for (at, energy) in [(Vec3::new(1.2, 2.4, -2.0), 1.9), (Vec3::new(-1.2, 2.2, -2.0), 1.4), (Vec3::new(0.0, 2.4, 1.5), 1.5)] {
            let lamp = tree.spawn_3d(world, "lamp", Transform::at(at));
            tree.insert(lamp, Light3d(Light::omni(Vec3::ZERO, 8.0, Vec3::new(1.0, 0.96, 0.9), energy)));
        }
        let mut screen = Screen3d::new(camera);
        screen.quality.samples = 4;
        screen.environment.background = Vec3::new(0.02, 0.025, 0.035);
        screen.environment.ambient = Vec3::splat(0.22);
        tree.insert(root, screen);
        let side = |title: &str, below: Element<Label>| column().child(label(title).style("Title")).child(below);
        tree.add(root, side("Cotoroid now", label("poses read between the keys")).place(Place::TopLeft, 32.0));
        tree.add(root, side("Artists' poses", label("read as they were keyed")).place(Place::Top, 32.0));
        tree.add(root, side("Our poses", label("made for each sound")).place(Place::TopRight, 32.0));
        tree.add(root, label(" ").name("silence").style("Title").place(Place::Bottom, 112.0));
        tree.add(root, panel().child(column().child(label("").name("line")).child(label("").name("shift")).child(label(
            "Left / Right: mouth earlier / later    0: back to 50 ms earlier    T: track    Space: pause    R: again    N / B: next / previous line    Esc: close",
        ))).place(Place::Bottom, 12.0));
        let trace = std::env::var_os("LIPDEMO_TRACE").map(|_| Vec::new());
        let demo = Demo { setup, lines, line: 0, voice: None, frames: 0, gap: 0.0, clock: 0.0, shift: setup.shift, paused: false, is_original: false, is_chart: std::env::var_os("LIPCHART").is_some(), people: Default::default(), ready: false, holders, camera, trace };
        let node = tree.spawn(root, "demo");
        tree.attach(node, demo);
        Ok(())
    })?;
    Ok(())
}

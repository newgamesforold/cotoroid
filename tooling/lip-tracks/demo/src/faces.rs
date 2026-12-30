// SPDX-License-Identifier: GPL-3.0-or-later
// Many heads that say the same line, as the game would have them: `cotoroid_frontend::speech` on each.
// lipdemo faces <k1|k2> <work folder> [config] [head,head,...]
use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_frontend::lip_style::follow;
use cotoroid_frontend::session::ProfileSession;
use cotoroid_frontend::speech::{Head, Speech, head};
use cotoroid_siloxide::area::actors::bone;
use cotoroid_siloxide::area::models::{Asked, Models};
use cotoroid_siloxide::people::lips;
use cotoroid_siloxide::{fx, ui};
use siloxide::asset::Transform;
use siloxide::audio::Voice;
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::Rig;

use crate::{LAYER, Setup, moves};

const RATE: u32 = 24_000;
const ACROSS: usize = 5;

struct Faces {
    names: Vec<String>,
    heads: Vec<Option<Arc<Head>>>,
    lines: Vec<(Sound, Speech)>,
    line: usize,
    holders: Vec<NodeId>,
    nodes: Vec<NodeId>,
    voice: Option<Voice>,
    at: f32,
    is_silent: bool,
}

impl Faces {
    fn begin(&mut self, tree: &mut Tree) {
        let audio = tree.resource::<Audio>().expect("sound").clone();
        if let Some(voice) = self.voice.replace(audio.play(&self.lines[self.line].0)) {
            voice.stop();
        }
        self.at = 0.0;
        for (node, head) in self.nodes.iter().zip(&self.heads) {
            if let (Some(rig), Some(head)) = (tree.get_mut::<Rig>(*node), head) {
                rig.player.remove_layer(LAYER);
                if !lips::say(&mut rig.player, &self.lines[self.line].1, head) {
                    eprintln!("a head without talk");
                }
            }
        }
    }
}

impl Behavior for Faces {
    fn input(&mut self, tree: &mut Tree, _: NodeId, event: &InputEvent) -> bool {
        if event.is_press(Key::Escape) {
            tree.exit();
        } else if event.is_press(Key::KeyN) {
            self.line = (self.line + 1) % self.lines.len();
            self.begin(tree);
        } else if event.is_press(Key::KeyR) {
            self.begin(tree);
        } else {
            return false;
        }
        true
    }

    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        if self.nodes.is_empty() {
            let models: Option<Vec<_>> = tree
                .with_resource::<Models, _>(|models, tree| {
                    models.begin_frame(false);
                    let all: Vec<_> = self
                        .names
                        .iter()
                        .map(|name| models.ask(tree, name))
                        .collect();
                    all.into_iter()
                        .map(|asked| match asked {
                            Asked::Here(model) => Some(model),
                            Asked::Wait => None,
                            Asked::Never => panic!("no such model"),
                        })
                        .collect()
                })
                .flatten();
            let Some(models) = models else { return };
            for (holder, model) in self.holders.iter().zip(&models) {
                let node = model.spawn(tree, *holder, Transform::default());
                self.nodes.push(node);
                // The mouth of each in the middle of its place, whatever the model stands on.
                let (goal, lip) = (
                    tree.global_transform(*holder).translation,
                    bone(tree, node, model, "f_um_g"),
                );
                if let Some(lip) = lip {
                    let mut to = tree.global_transform(node);
                    to.translation = 2.0 * goal - tree.global_transform(lip).translation;
                    tree.set_global_transform(node, to);
                }
            }
            self.begin(tree);
            return;
        }
        tree.with_resource::<Models, _>(|models, _| models.begin_frame(true));
        let Some(voice) = &self.voice else { return };
        let is_over = self.is_silent || voice.is_finished();
        self.at = if is_over {
            self.at + delta
        } else {
            follow(self.at, delta, voice.audible_position() as f32)
        };
        if self.is_silent {
            tree.insert_resource(moves::At(self.at));
        }
        for node in &self.nodes {
            if let Some(rig) = tree.get_mut::<Rig>(*node)
                && rig.player.layers().any(|layer| layer == LAYER)
            {
                let mut layer = rig.player.layer(LAYER);
                layer.pause();
                layer.seek(self.at.min(self.lines[self.line].1.length()));
                layer.set_strength(1.0, 0.0);
            }
        }
        if self.at > self.lines[self.line].1.length() + 1.0 && !self.is_silent {
            self.line = (self.line + 1) % self.lines.len();
            self.begin(tree);
        }
    }
}

pub fn run(
    session: ProfileSession,
    setup: &Setup,
    work: PathBuf,
    names: Option<&str>,
) -> Result<(), BoxError> {
    let texts = std::fs::read_to_string(work.join("texts.tsv"))?;
    let mut lines = Vec::new();
    for row in texts.lines() {
        let parts: Vec<&str> = row.splitn(3, '\t').collect();
        let [name, "own", text] = parts[..] else {
            continue;
        };
        let Some((provider, bytes)) = session.audio.resolve(name)? else {
            continue;
        };
        let sound = Sound::from_bytes(std::fs::read(
            session.audio_cache.prepare(name, &provider, &bytes)?.path,
        )?)?;
        let (audio, mut out) = Audio::offline(RATE);
        let _voice = audio.play(&sound);
        let samples: Vec<f32> = out
            .render((sound.duration() * f64::from(RATE)) as usize)
            .iter()
            .map(|frame| f32::midpoint(frame[0], frame[1]))
            .collect();
        if let Some(speech) = Speech::new(text, &samples, RATE)
            && speech.length() > 3.0
        {
            lines.push((sound, speech));
        }
    }
    if lines.is_empty() {
        return Err("no lines".into());
    }
    let names: Vec<String> = names
        .unwrap_or(setup.head)
        .split(',')
        .map(str::to_owned)
        .collect();
    let heads: Vec<_> = names
        .iter()
        .map(|name| head(session.models.get(name)?))
        .collect();
    for (name, head) in names.iter().zip(&heads) {
        if head.is_none() {
            println!("{name}: no mouth that can be moved");
        }
    }
    let paths = session.models.clone();
    let pictures = std::env::var_os("LIPDEMO_PICTURES").map(PathBuf::from);
    let (is_silent, length) = (pictures.is_some(), lines[0].1.length().min(3.5));
    let config = Config {
        title: "Lip sync: many faces".to_owned(),
        size: Vec2::new(1500.0, 900.0),
        ..Config::default()
    };
    let start = move |tree: &mut Tree, fonts: &mut Fonts| {
        ui::look(tree, fonts)?;
        fx::prepare(tree, fonts)?;
        tree.insert_resource(Models::new(paths)?);
        let root = tree.root();
        let world = tree.spawn_3d(root, "world", Transform::default());
        let rows = names.len().div_ceil(ACROSS);
        let holders = (0..names.len())
            .map(|at| {
                let (column, row) = (at % ACROSS, at / ACROSS);
                let place = Vec3::new(
                    (ACROSS as f32 / 2.0 - 0.5 - column as f32) * 0.2,
                    (rows as f32 / 2.0 - 0.5 - row as f32) * 0.2 - 0.03,
                    0.0,
                );
                tree.spawn_3d(world, "head", Transform::at(place))
            })
            .collect();
        let place = Transform {
            translation: Vec3::new(0.0, 0.0, -4.0),
            rotation: Quat::from_rotation_y(std::f32::consts::PI),
            scale: Vec3::ONE,
        };
        let camera = tree.spawn_3d(world, "camera", place);
        let mut view = Camera3d::default();
        view.0.projection = siloxide::render::Projection::Perspective {
            fov_y: 8.6f32.to_radians(),
        };
        view.0.near = 0.05;
        tree.insert(camera, view);
        for (at, energy) in [
            (Vec3::new(1.5, 1.0, -2.5), 2.6),
            (Vec3::new(-1.5, 0.6, -2.5), 2.0),
        ] {
            let lamp = tree.spawn_3d(world, "lamp", Transform::at(at));
            tree.insert(
                lamp,
                Light3d(Light::omni(
                    Vec3::ZERO,
                    9.0,
                    Vec3::new(1.0, 0.96, 0.9),
                    energy,
                )),
            );
        }
        let mut screen = Screen3d::new(camera);
        screen.quality.samples = 4;
        screen.environment.background = Vec3::new(0.02, 0.025, 0.035);
        screen.environment.ambient = Vec3::splat(0.35);
        tree.insert(root, screen);
        let node = tree.spawn(root, "faces");
        tree.attach(
            node,
            Faces {
                names,
                heads,
                lines,
                line: 0,
                holders,
                nodes: Vec::new(),
                voice: None,
                at: 0.0,
                is_silent,
            },
        );
        Ok(())
    };
    match pictures {
        Some(folder) => moves::pictures(config, start, &folder, length),
        None => siloxide::run(config, start).map_err(Into::into),
    }
}

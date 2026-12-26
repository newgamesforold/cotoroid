// SPDX-License-Identifier: GPL-3.0-or-later
//! The room that the character stands in, and the character itself: with the body that its face and class have, in the
//! clothes that the game begins with.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_frontend::session::texture_file;
use siloxide::asset::{LoopMode, Transform};
use siloxide::gpu::{CanvasMaterial, CanvasShader, Gpu};
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::{Rig, Screen3d};
use siloxide::{ModelView, ModelViewElement, model_view};

use super::{Creation, Step, Title, get, icon};
use crate::area::actors::bone;
use crate::area::models::{AreaModel, Asked, AskedPicture, Models};
use crate::ui::theme::{CYAN, SIZE};

/// The clips in which someone only stands. The first that a model has is used.
const IDLE: [&str; 4] = ["pause1", "cpause1", "stand", "pause"];
/// How often the haze in the room is drawn again, in seconds.
const DRIFT: f64 = 1.0 / 30.0;

/// What the stage needs while it is there.
#[derive(Debug)]
pub struct Stage {
    models: Option<Models>,
    shader: Option<CanvasShader>,
    /// The portrait of each one that cannot be shown, and why. The present character has no class here.
    absent: BTreeMap<Option<i32>, (String, String)>,
    /// Where the lights in the floor are in the window: the middle, how wide and how strong.
    pub lamps: [[f32; 4]; 4],
}

impl Stage {
    pub fn new(tree: &Tree, models: Option<Models>) -> Self {
        let shader = tree.resource::<Gpu>().and_then(|gpu| {
            CanvasShader::new(gpu, "stage", include_str!("backdrop.wgsl"))
                .inspect_err(|error| log::warn!("the stage stays dark: {error}"))
                .ok()
        });
        Self {
            models,
            shader,
            absent: BTreeMap::new(),
            lamps: [[0.0; 4]; 4],
        }
    }
}

/// The room, which covers the title.
pub fn backdrop() -> Element<Plain> {
    plain()
        .fill()
        .mouse(MouseFilter::Ignore)
        .draw(|tree, _, painter| {
            let everything = painter.rect();
            let stage = tree
                .resource::<Creation>()
                .and_then(|creation| Some((&creation.stage, creation.stage.shader.as_ref()?)));
            let Some((stage, shader)) = stage else {
                painter.canvas.fill_rect(everything, Color::BLACK);
                return;
            };
            let [red, green, blue] = [CYAN.r, CYAN.g, CYAN.b].map(|part| f32::from(part) / 255.0);
            let size = everything.size();
            let mut params = [[0.0; 4]; 6];
            // The time only moves the haze, and stays small enough to be exact.
            params[0] = [red, green, blue, (painter.time() % 3600.0) as f32];
            params[1] = [size.x, size.y, 0.0, 0.0];
            params[2..].copy_from_slice(&stage.lamps);
            let material = CanvasMaterial::new(shader).with_params(&params);
            painter.canvas.set_material(Some(&material));
            painter.canvas.fill_rect(everything, Color::WHITE);
            painter.canvas.set_material(None);
            painter.redraw_in(DRIFT);
        })
}

/// Who stands there: the body of a class with the face that was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Worn {
    /// The body in clothes and the one without, by the names of their models.
    bodies: [String; 2],
    cloth: Option<PathBuf>,
    head: String,
    portrait: String,
}

fn worn(tree: &Tree, class: i32) -> Option<Worn> {
    let creation = tree.resource::<Creation>()?;
    let view = super::view::View::of(creation.build.data(), &creation.as_class(class));
    let wanted = creation.build.portrait()?.row;
    let mut all = view.portraits.iter();
    let portrait = all
        .clone()
        .find(|portrait| portrait.row == wanted)
        .or_else(|| all.next())?;
    let body = creation.build.data().body(portrait.appearance);
    let profile = tree.resource::<Title>()?.profile.as_ref()?;
    let texture = Some(body.texture).filter(|name| !name.is_empty());
    let bodies = if body.ok {
        [body.model, body.fallback_model].map(|name| name.to_ascii_lowercase())
    } else {
        Default::default()
    };
    Some(Worn {
        bodies,
        cloth: texture.and_then(|name| texture_file(&profile.cache_dir, &name)),
        head: body.head,
        portrait: portrait.picture.clone(),
    })
}

/// Why nobody stands there.
fn why_absent(tree: &Tree, worn: &Worn) -> String {
    if worn.bodies.iter().all(String::is_empty) {
        return "No body for this portrait.".to_owned();
    }
    let title = tree.resource::<Title>();
    let profile = title.and_then(|title| title.profile.as_ref());
    format!(
        "Not in the asset cache: run cotoroid-cli --profile {} assets build",
        profile.map_or("", |profile| &profile.profile)
    )
}

/// Someone of a class, or the present one, to be turned and looked at. In place of someone who cannot be shown is the
/// portrait, with the reason.
pub fn figure(class: Option<i32>) -> Element<Plain> {
    let body = model_view(move |tree, world| {
        let holder = tree.spawn_3d(world, "figure", Transform::default());
        let person = Person {
            class,
            changes: None,
            wanted: None,
            shown: None,
        };
        tree.attach(holder, person);
        if let Some(camera) = tree.find(world, "camera") {
            tree.attach(camera, Lights::new());
        }
    })
    .close_up("headhook", 0.42)
    .model_view(move |view| {
        // The models of the game look the other way.
        view.yaw = std::f32::consts::PI;
        view.pitch = 0.05;
        view.pitches = [-0.2, 0.5];
        view.has_lights = false;
        view.can_turn = class.is_none();
        view.can_zoom = class.is_none();
    })
    .fill();
    let body = if class.is_some() {
        body.untouchable()
    } else {
        body
    };
    let instead = follow(
        move |tree| {
            let creation = tree.resource::<Creation>()?;
            creation.stage.absent.get(&class).cloned()
        },
        |tree, missing| -> Child {
            let Some((portrait, why)) = missing else {
                return plain().into();
            };
            let mut all = column()
                .align_x(Align::Center)
                .align_y(Align::Center)
                .gap(0.5 * SIZE);
            if let Some((texture, size)) = icon(tree, portrait) {
                let side = 9.0 * SIZE;
                all = all.child(
                    picture(texture, size)
                        .fit(PictureFit::Contain)
                        .min_size(side, side),
                );
            }
            let why = label(why).style("Faint").wrap(Wrap::WordSmart);
            let why = why.text_align(Align::Center).min_width(13.0 * SIZE);
            center().child(all.child(why)).into()
        },
    );
    plain()
        .mouse(MouseFilter::Ignore)
        .child(body)
        .child(instead.fill().untouchable())
}

/// Puts someone together, and again when something else was chosen.
#[derive(Debug)]
struct Person {
    class: Option<i32>,
    changes: Option<u64>,
    wanted: Option<Worn>,
    /// What is there now, with its body.
    shown: Option<(Worn, Option<NodeId>)>,
}

impl Behavior for Person {
    fn process(&mut self, tree: &mut Tree, holder: NodeId, _: f32) {
        let now = tree
            .resource::<Creation>()
            .map(|creation| (creation.changes, creation.build.class()));
        let Some((changes, own_class)) = now else {
            return;
        };
        if self.changes != Some(changes) {
            self.changes = Some(changes);
            self.wanted = worn(tree, self.class.unwrap_or(own_class));
        }
        let Some(wanted) = &self.wanted else { return };
        if self.shown.as_ref().is_some_and(|(worn, _)| worn == wanted) {
            return;
        }
        // The models are taken out meanwhile, because showing one changes the tree.
        let taken = tree
            .resource_mut::<Creation>()
            .and_then(|creation| creation.stage.models.take());
        let Some(mut models) = taken else { return };
        models.begin_frame(true);
        let old = self.shown.as_ref().and_then(|(_, body)| *body);
        let dressed = dress(tree, &mut models, holder, wanted, old);
        if let Some(creation) = tree.resource_mut::<Creation>() {
            creation.stage.models = Some(models);
        }
        if let Some(body) = dressed {
            let absent =
                (body.is_none()).then(|| (wanted.portrait.clone(), why_absent(tree, wanted)));
            if let Some(creation) = tree.resource_mut::<Creation>() {
                let all = &mut creation.stage.absent;
                match absent {
                    Some(absent) => all.insert(self.class, absent),
                    None => all.remove(&self.class),
                };
            }
            self.shown = Some((wanted.clone(), body));
            let view = tree.parent(holder).and_then(|world| tree.parent(world));
            if let Some(view) = view.and_then(|view| tree.get_mut::<ModelView>(view)) {
                view.refit();
            }
        }
    }
}

/// Take the old body away and put the new one there, once all of it has been read. Returns it, if
/// there is one.
fn dress(
    tree: &mut Tree,
    models: &mut Models,
    holder: NodeId,
    worn: &Worn,
    old: Option<NodeId>,
) -> Option<Option<NodeId>> {
    let mut found = None;
    for (place, name) in worn.bodies.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        match models.ask(tree, name) {
            Asked::Wait => return None,
            Asked::Here(model) => {
                found = Some((model, place == 0));
                break;
            }
            Asked::Never => {}
        }
    }
    let head = match models.ask(tree, &worn.head) {
        _ if worn.head.is_empty() => None,
        Asked::Wait => return None,
        Asked::Here(head) => Some(head),
        Asked::Never => None,
    };
    let cloth = match &worn.cloth {
        None => None,
        Some(file) => match models.ask_picture(tree, file) {
            AskedPicture::Wait => return None,
            AskedPicture::Here(cloth) => Some(cloth),
            AskedPicture::Never => None,
        },
    };
    if let Some(old) = old {
        tree.free(old);
    }
    let Some((model, is_dressed)) = found else {
        return Some(None);
    };
    let body = spawn(tree, holder, &model);
    if is_dressed && cloth.is_some() {
        for own in &model.cloth {
            tree.change_picture(body, *own, cloth.as_ref());
        }
    }
    let hook = bone(tree, body, &model, "headhook");
    if let Some((hook, head)) = hook.zip(head) {
        spawn(tree, hook, &head);
    }
    Some(Some(body))
}

/// Put a model there, standing as people do who have nothing to do.
fn spawn(tree: &mut Tree, on: NodeId, model: &Arc<AreaModel>) -> NodeId {
    let node = tree.spawn_model(on, &model.model, Transform::default());
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        let clip = IDLE.iter().find(|clip| rig.player.clip(clip).is_some());
        if let Some(clip) = clip {
            // It is there, so this cannot fail.
            _ = rig.player.set_looping(clip, LoopMode::Loop);
            _ = rig.player.play(clip);
        }
    }
    node
}

/// A light by its colour as it is drawn, how strong it is, and how far it is turned down and around, in degrees.
type Beam = ([f32; 3], f32, [f32; 2]);

/// The light of everything around, the first lamp and the second. On the stage a warm one comes from the front and a cool
/// one from the side. For looking at a face both are white, so that its colours are true.
const ON_STAGE: ([f32; 3], f32, [Beam; 2]) = (
    [0.5, 0.62, 0.8],
    0.75,
    [
        ([1.0, 0.93, 0.82], 1.35, [-32.0, -35.0]),
        ([0.6, 0.82, 1.0], 1.1, [-5.0, 100.0]),
    ],
);
const NEUTRAL: ([f32; 3], f32, [Beam; 2]) = (
    [1.0; 3],
    0.55,
    [
        ([1.0; 3], 0.8, [-28.0, -28.0]),
        ([1.0; 3], 0.45, [-12.0, 38.0]),
    ],
);

/// The two lamps of a view, which stay where they are when the figure is turned.
#[derive(Debug)]
struct Lights {
    is_neutral: Option<bool>,
}

impl Lights {
    fn new() -> Self {
        Self { is_neutral: None }
    }
}

impl Behavior for Lights {
    fn process(&mut self, tree: &mut Tree, camera: NodeId, _: f32) {
        let wanted = get(tree, |creation| {
            creation.step == Step::Editor && creation.is_neutral()
        });
        if self.is_neutral == Some(wanted) {
            return;
        }
        self.is_neutral = Some(wanted);
        let (around, share, beams) = if wanted { NEUTRAL } else { ON_STAGE };
        let old: Vec<NodeId> = tree.children(camera).to_vec();
        for light in old {
            tree.free(light);
        }
        for (color, energy, [down, turn]) in beams {
            let turned =
                Quat::from_rotation_y(turn.to_radians()) * Quat::from_rotation_x(down.to_radians());
            let light = tree.spawn_3d(camera, "light", Transform::default());
            let beam = Light::directional(turned * Vec3::NEG_Z, linear(color), energy);
            tree.insert(light, Light3d(beam));
        }
        let view = tree.parent(camera).and_then(|world| tree.parent(world));
        if let Some(screen) = view.and_then(|view| tree.get_mut::<Screen3d>(view)) {
            screen.environment.ambient = linear(around) * share;
        }
    }
}

fn linear(color: [f32; 3]) -> Vec3 {
    Vec3::from(color.map(|part| part.powf(2.2)))
}

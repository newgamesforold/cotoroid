// SPDX-License-Identifier: GPL-3.0-or-later
//! The character who stands in the bay: with the body that its face and class have, in the clothes that the game begins
//! with.

use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_frontend::session::texture_file;
use siloxide::asset::{LoopMode, Transform};
use siloxide::prelude::*;
use siloxide::render::Light;
use siloxide::world::{Rig, Screen3d};
use siloxide::{ModelView, ModelViewElement, model_view};

use super::{Creation, Step, Title, get, icon};
use crate::area::actors::bone;
use crate::area::light::turned;
use crate::area::models::{AreaModel, Asked, AskedPicture, Models};
use crate::ui::theme::SIZE;

/// The clips in which someone only stands. The first that a model has is used.
const IDLE: [&str; 4] = ["pause1", "cpause1", "stand", "pause"];
/// What the stage needs while it is there.
#[derive(Debug)]
pub struct Stage {
    models: Option<Models>,
    /// The portrait of whoever cannot be shown, and why.
    absent: Option<(String, String)>,
}

impl Stage {
    pub fn new(models: Option<Models>) -> Self {
        Self {
            models,
            absent: None,
        }
    }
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
fn why_absent(worn: &Worn) -> String {
    if worn.bodies.iter().all(String::is_empty) {
        return "No body for this portrait.".to_owned();
    }
    "The game has no model for this portrait.".to_owned()
}

/// Whoever is being made, or on the way to a class the one who shows it, to be turned and looked at. In place of someone
/// who cannot be shown is the portrait, with the reason. `below` is the share of the height that is left free under the feet.
pub fn figure(below: f32) -> Element<Plain> {
    let body = model_view(move |tree, world| {
        let holder = tree.spawn_3d(world, "figure", Transform::default());
        let person = Person {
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
        view.margins[3] = below;
    })
    .fill();
    let instead = follow(
        |tree| tree.resource::<Creation>()?.stage.absent.clone(),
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
    changes: Option<u64>,
    wanted: Option<Worn>,
    /// What is there now, with its body.
    shown: Option<(Worn, Option<NodeId>)>,
}

impl Behavior for Person {
    fn process(&mut self, tree: &mut Tree, holder: NodeId, _: f32) {
        let now = tree
            .resource::<Creation>()
            .map(|creation| (creation.changes, creation.shown_class()));
        let Some((changes, class)) = now else {
            return;
        };
        if self.changes != Some(changes) {
            self.changes = Some(changes);
            self.wanted = worn(tree, class);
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
            let absent = (body.is_none()).then(|| (wanted.portrait.clone(), why_absent(wanted)));
            if let Some(creation) = tree.resource_mut::<Creation>() {
                creation.stage.absent = absent;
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
    model.tell_looks(tree, node);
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
            let light = tree.spawn_3d(camera, "light", turned(down, turn));
            let beam = Light::directional(Vec3::NEG_Z, linear(color), energy);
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

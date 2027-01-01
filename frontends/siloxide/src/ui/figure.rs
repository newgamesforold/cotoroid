// SPDX-License-Identifier: GPL-3.0-or-later
//! Someone of the party in a small world of their own, to be turned and looked at closely (`inv_model_view.gd`), with what
//! they wear or would wear.

use std::path::PathBuf;
use std::sync::Arc;

use cotoroid_core::items::slots;
use cotoroid_frontend::creation::PreviewBody;
use cotoroid_protocol::{EntityId, ItemId};
use siloxide::asset::{LoopMode, Transform};
use siloxide::prelude::*;
use siloxide::render::MaterialId;
use siloxide::world::Rig;
use siloxide::{ModelView, ModelViewElement, model_view};

use crate::area::actors::{bone, cloth_file};
use crate::area::light::ACTORS;
use crate::area::models::{AreaModel, Asked, AskedPicture, Models};
use crate::area::sprites;
use crate::fx::blades;
use crate::play::Play;

/// The clips in which someone only stands. The first that the model has is used.
const IDLE: [&str; 4] = ["pause1", "cpause1", "stand", "pause"];
/// How long the models of someone who is no longer shown are kept, in seconds.
const KEPT: f32 = 20.0;

/// What someone looks like. The names are those of models.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub body: String,
    /// The picture on the body, if it is not its own.
    pub cloth: Option<PathBuf>,
    pub head: Option<String>,
    /// The face that goes with what its owner did, in place of the head's own.
    pub face: Option<PathBuf>,
    /// What hangs before the eyes.
    pub mask: Option<String>,
    pub right: Option<String>,
    pub left: Option<String>,
}

/// A thing that is tried on, and the slot it would go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trial {
    pub item: ItemId,
    pub slot: u8,
    pub takes_both_hands: bool,
}

/// What a member of the party looks like, or would with `trial`. The core says how things look on whom.
#[must_use]
pub fn look_of(play: &Play, id: EntityId, trial: Option<Trial>) -> Option<Look> {
    let stepper = &play.stepper;
    let index = stepper.index_of(id)?;
    let own = stepper.entity_descriptor(index)?;
    let on = |slot: u8| trial.filter(|trial| trial.slot == slot);
    let (body, cloth, hides_head) = match on(slots::BODY) {
        Some(trial) => {
            let there = stepper.member_body_preview(id, Some(trial.item));
            let hides = stepper.member_preview_hides_head(id, Some(trial.item));
            let (body, cloth) = there.map(|there| (there.model, there.texture)).unzip();
            (body, cloth.flatten(), hides)
        }
        None => (
            stepper.entity_body_model(index),
            stepper.entity_body_texture(index),
            stepper.entity_head_hidden(index),
        ),
    };
    let body = body.filter(|name| play.models.contains_key(&name.to_ascii_lowercase()));
    let named = |name: Option<&str>| {
        name.filter(|name| !name.is_empty())
            .map(str::to_ascii_lowercase)
    };
    let head = named(own.head.as_deref()).filter(|_| !hides_head);
    let mask = match on(slots::HEAD) {
        Some(trial) => stepper.member_head_gear_preview(id, Some(trial.item)),
        None => stepper.entity_head_gear_model(index),
    };
    let tried = |slot| on(slot).and_then(|trial| stepper.member_held_preview(id, trial.item));
    let mut right = named(stepper.entity_right_weapon_model(index));
    let mut left = named(stepper.entity_left_weapon_model(index));
    if let Some(held) = tried(slots::RIGHT_WEAPON) {
        right = Some(held);
        if trial.is_some_and(|trial| trial.takes_both_hands) {
            left = None;
        }
    } else if let Some(held) = tried(slots::LEFT_WEAPON) {
        left = Some(held);
    }
    let stage = stepper.dark_stage(index);
    let face = head.as_deref().filter(|_| stage > 0).and_then(|head| {
        let looks = play.audio.dark_looks();
        let face = looks.head_texture(stepper.sheet_appearance(index)?, head, stage)?;
        cloth_file(&play.cache_dir, face)
    });
    Some(Look {
        body: body.or_else(|| own.model.clone())?,
        cloth: cloth.and_then(|name| cloth_file(&play.cache_dir, &name)),
        mask: mask.filter(|_| head.is_some()),
        head,
        face,
        right,
        left,
    })
}

/// What someone who is not in the area looks like, by the name of their models. Nobody of them holds anything.
#[must_use]
pub fn look_of_body(play: &Play, body: &PreviewBody) -> Look {
    let has = |name: &String| play.models.contains_key(&name.to_ascii_lowercase());
    let some = |name: &String| (!name.is_empty()).then(|| name.to_ascii_lowercase());
    let own = if has(&body.model) || body.fallback_model.is_empty() {
        &body.model
    } else {
        &body.fallback_model
    };
    Look {
        body: own.to_ascii_lowercase(),
        cloth: some(&body.texture).and_then(|name| cloth_file(&play.cache_dir, &name)),
        head: some(&body.head),
        ..Look::default()
    }
}

/// Whether everything that someone looks like can be shown in the same frame. What cannot is being read from now on.
pub fn is_ready(tree: &mut Tree, look: &Look) -> bool {
    let parts = [
        Some(&look.body),
        look.head.as_ref(),
        look.mask.as_ref(),
        look.right.as_ref(),
        look.left.as_ref(),
    ];
    let pictures = [look.cloth.as_ref(), look.face.as_ref()];
    // Nobody waits for what can never come.
    with_models(tree, |models, tree| {
        let mut is_ready = true;
        for name in parts.into_iter().flatten() {
            is_ready &= !matches!(models.ask(tree, name), Asked::Wait);
        }
        for path in pictures.into_iter().flatten() {
            is_ready &= !matches!(models.ask_picture(tree, path), AskedPicture::Wait);
        }
        is_ready
    })
    .unwrap_or(true)
}

/// The models of those who are shown in pages. A resource of the tree, there once one was looked at.
#[derive(Debug)]
struct Wardrobe {
    models: Models,
    /// The game that the models belong to.
    game: u64,
    unused: f32,
    /// What the blades that are shown are drawn with, by the weapon that they are on. It goes when the weapon does.
    blades: Vec<(NodeId, Vec<MaterialId>)>,
}

/// Work with the models of those who are shown in pages. `None` if there can be none.
pub fn with_models<R>(tree: &mut Tree, act: impl FnOnce(&mut Models, &mut Tree) -> R) -> Option<R> {
    if tree.resource::<Wardrobe>().is_none() {
        let play = tree.resource::<Play>()?;
        let (game, paths) = (play.game, play.models.clone());
        let models = Models::new(paths)
            .inspect_err(|error| log::warn!("nobody can be shown: {error}"))
            .ok()?;
        _ = tree.insert_resource(Wardrobe {
            models,
            game,
            unused: 0.0,
            blades: Vec::new(),
        });
    }
    tree.with_resource::<Wardrobe, _>(|wardrobe, tree| act(&mut wardrobe.models, tree))
}

/// Keeps the models only as long as someone is shown now and then.
pub fn update(tree: &mut Tree, delta: f32) {
    let game = tree.resource::<Play>().map(|play| play.game);
    let is_seen = tree.iter::<ModelView>().next().is_some();
    let Some(wardrobe) = tree.resource_mut::<Wardrobe>() else {
        return;
    };
    wardrobe.unused = if is_seen {
        0.0
    } else {
        wardrobe.unused + delta
    };
    wardrobe.models.begin_frame(true);
    let is_done = wardrobe.unused > KEPT || game != Some(wardrobe.game);
    let mut lit = std::mem::take(&mut wardrobe.blades);
    lit.retain(|(weapon, materials)| {
        let is_there = !is_done && tree.contains(*weapon);
        if !is_there {
            blades::drop_materials(tree, materials);
        }
        is_there
    });
    if is_done {
        tree.remove_resource::<Wardrobe>();
    } else if let Some(wardrobe) = tree.resource_mut::<Wardrobe>() {
        wardrobe.blades = lit;
    }
}

/// A part of someone, by the name of its model.
#[derive(Debug, Default)]
struct Part {
    name: Option<String>,
    node: Option<NodeId>,
}

/// Puts someone together in the world of a view, and again when they look different.
struct Figure<W> {
    watch: W,
    look: Option<Look>,
    body: Option<(NodeId, Arc<AreaModel>)>,
    head: Option<Arc<AreaModel>>,
    /// The head, the mask and the two hands.
    parts: [Part; 4],
    /// Blades that were lit just now, for the wardrobe to look after.
    lit: Vec<(NodeId, Vec<MaterialId>)>,
}

impl<W> std::fmt::Debug for Figure<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Figure")
            .field("look", &self.look)
            .finish_non_exhaustive()
    }
}

/// Shows whoever `watch` says, from head to toe. The wheel goes closer to the head.
#[must_use]
pub fn figure(watch: impl Fn(&Tree) -> Option<Look> + Clone + 'static) -> Element<View> {
    model_view(move |tree, world| {
        let holder = tree.spawn_3d(world, "figure", Transform::default());
        tree.attach(
            holder,
            Figure {
                watch: watch.clone(),
                look: None,
                body: None,
                head: None,
                parts: Default::default(),
                lit: Vec::new(),
            },
        );
    })
    .close_up("headhook", 0.5)
    .model_view(|view| {
        // Those of the game look the other way.
        view.yaw = std::f32::consts::PI;
        view.pitches = [-0.2, 0.5];
    })
}

/// The same in a panel of its own.
#[must_use]
pub fn framed(watch: impl Fn(&Tree) -> Option<Look> + Clone + 'static) -> Element<Panel> {
    let who = figure(watch).name("figure").expand();
    panel().style("Bay").child(who)
}

/// Put a model that is read already into the world of a view, with its blade lit if it has one.
pub fn hang(tree: &mut Tree, holder: NodeId, model: &Arc<AreaModel>) -> NodeId {
    let node = tree.spawn_model(holder, &model.model, Transform::default());
    model.tell_looks(tree, node);
    sprites::attach(tree, node, model, ACTORS);
    play_rest(tree, node, model);
    let materials = blades::show_lit(tree, node, model);
    if !materials.is_empty()
        && let Some(wardrobe) = tree.resource_mut::<Wardrobe>()
    {
        wardrobe.blades.push((node, materials));
    }
    node
}

impl<W: Fn(&Tree) -> Option<Look> + 'static> Behavior for Figure<W> {
    fn process(&mut self, tree: &mut Tree, holder: NodeId, _: f32) {
        let Some(look) = (self.watch)(tree) else {
            return;
        };
        let is_whole = self.look.as_ref() == Some(&look);
        if is_whole {
            return;
        }
        let done = with_models(tree, |models, tree| self.dress(tree, models, holder, &look));
        if let Some(wardrobe) = tree.resource_mut::<Wardrobe>() {
            wardrobe.blades.append(&mut self.lit);
        }
        if done != Some(false) {
            self.look = Some(look);
        }
    }
}

impl<W> Figure<W> {
    /// Returns whether all of it is there.
    fn dress(&mut self, tree: &mut Tree, models: &mut Models, holder: NodeId, look: &Look) -> bool {
        let model = match models.ask(tree, &look.body) {
            Asked::Wait => return false,
            Asked::Never => return true,
            Asked::Here(model) => model,
        };
        let cloth = match &look.cloth {
            None => None,
            Some(path) => match models.ask_picture(tree, path) {
                AskedPicture::Wait => return false,
                AskedPicture::Here(cloth) => Some(cloth),
                AskedPicture::Never => None,
            },
        };
        // Nobody is shown without the head they have.
        let head = look.head.as_ref().map(|head| models.ask(tree, head));
        if matches!(head, Some(Asked::Wait)) {
            return false;
        }
        let is_other = self
            .body
            .as_ref()
            .is_none_or(|(_, worn)| !Arc::ptr_eq(worn, &model));
        if is_other {
            // Everything hangs on it.
            if let Some((body, _)) = self.body.take() {
                tree.free(body);
            }
            self.parts = Default::default();
            self.head = None;
            let body = tree.spawn_model(holder, &model.model, Transform::default());
            model.tell_looks(tree, body);
            sprites::attach(tree, body, &model, ACTORS);
            stand(tree, body);
            play_rest(tree, body, &model);
            self.body = Some((body, Arc::clone(&model)));
        }
        let Some((body, model)) = self.body.clone() else {
            return true;
        };
        for own in &model.cloth {
            tree.change_picture(body, *own, cloth.as_ref());
        }
        let [head, mask, right, left] = &mut self.parts;
        let mut is_whole = true;
        let on_body = Some((body, Arc::clone(&model)));
        let had = head.node;
        if let Some(own) = put(
            tree,
            models,
            head,
            on_body.clone(),
            "headhook",
            look.head.as_deref(),
            &mut is_whole,
        ) {
            if let Some(node) = head.node {
                stand(tree, node);
                play_rest(tree, node, &own);
            }
            self.head = Some(own);
        }
        let worn_face = head
            .node
            .zip(self.head.as_ref().and_then(|own| own.main_picture));
        if let Some((node, own)) = worn_face {
            match look
                .face
                .as_ref()
                .map(|path| models.ask_picture(tree, path))
            {
                Some(AskedPicture::Wait) => is_whole = false,
                Some(AskedPicture::Here(face)) => {
                    tree.change_picture(node, own, Some(&face));
                }
                Some(AskedPicture::Never) | None => {
                    tree.change_picture(node, own, None);
                }
            }
        }
        if had != head.node {
            // It went with the head that it was on.
            *mask = Part::default();
        }
        let on_head = head.node.zip(self.head.clone());
        put(
            tree,
            models,
            mask,
            on_head,
            "gogglehook",
            look.mask.as_deref(),
            &mut is_whole,
        );
        for (part, hook, name) in [(right, "rhand", &look.right), (left, "lhand", &look.left)] {
            let on = on_body.clone();
            let own = put(tree, models, part, on, hook, name.as_deref(), &mut is_whole);
            if let Some((node, own)) = part.node.zip(own) {
                play_rest(tree, node, &own);
                let materials = blades::show_lit(tree, node, &own);
                if !materials.is_empty() {
                    self.lit.push((node, materials));
                }
            }
        }
        is_whole
    }
}

/// Hang a model on a bone, or take it off. Returns the model if it was put there now.
fn put(
    tree: &mut Tree,
    models: &mut Models,
    part: &mut Part,
    on: Option<(NodeId, Arc<AreaModel>)>,
    hook: &str,
    name: Option<&str>,
    is_whole: &mut bool,
) -> Option<Arc<AreaModel>> {
    if part.name.as_deref() == name {
        return None;
    }
    let own = match name.map(|name| models.ask(tree, name)) {
        Some(Asked::Wait) => {
            *is_whole = false;
            return None;
        }
        Some(Asked::Here(own)) => Some(own),
        Some(Asked::Never) | None => None,
    };
    if let Some(node) = part.node.take() {
        tree.free(node);
    }
    part.name = name.map(str::to_owned);
    let (on, model) = on?;
    let own = own?;
    let bone = bone(tree, on, &model, hook)?;
    let node = tree.spawn_model(bone, &own.model, Transform::default());
    own.tell_looks(tree, node);
    sprites::attach(tree, node, &own, ACTORS);
    part.node = Some(node);
    Some(own)
}

/// Keep the emitters of a model going beside its clip.
fn play_rest(tree: &mut Tree, node: NodeId, model: &AreaModel) {
    if let Some(rig) = tree.get_mut::<Rig>(node) {
        sprites::play_rest(rig, model);
    }
}

/// Have a model stand as people do who have nothing to do.
fn stand(tree: &mut Tree, node: NodeId) {
    let Some(rig) = tree.get_mut::<Rig>(node) else {
        return;
    };
    let clip = IDLE.iter().find(|clip| rig.player.clip(clip).is_some());
    if let Some(clip) = clip {
        // It is there, so this cannot fail.
        _ = rig.player.set_looping(clip, LoopMode::Loop);
        _ = rig.player.play(clip);
    }
}

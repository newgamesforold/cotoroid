// SPDX-License-Identifier: GPL-3.0-or-later
//! The model of a thing in its tile: what the original keeps for things that lie on the floor or are held. Nobody turns it.

use std::sync::Arc;

use cotoroid_core::items::slots;
use cotoroid_protocol::EntityId;
use glam::{Mat3, Quat};
use siloxide::asset::Transform;
use siloxide::prelude::*;
use siloxide::{ModelView, ModelViewElement, model_view};

use super::bay::Frame;
use super::figure::{self, Look, Trial, look_of, with_models};
use super::goods::Class;
use super::icons;
use super::inventory::Thing;
use super::kit::u;
use crate::area::models::{AreaModel, Asked};
use crate::play::Play;

/// What a tile shows of a thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Model {
    /// It lies level, with its long side across.
    Held(String),
    /// A thing by itself, seen from a little above.
    Loose(String),
    /// Clothes and armour are only there on someone.
    Worn(Look),
}

/// What shows a thing, if there is a model for it.
#[must_use]
pub fn of(play: &Play, member: EntityId, slot: u8, thing: &Thing) -> Option<Model> {
    let is_known = |name: &String| play.models.contains_key(name);
    if slot == slots::BODY {
        let look = look_of(play, member, None)?;
        return Some(Model::Worn(bare(look)));
    }
    // The picture of a thing has the name of its model with an "i" before it.
    let own = thing.icon.as_deref()?.strip_prefix('i')?.to_owned();
    if [slots::RIGHT_WEAPON, slots::LEFT_WEAPON].contains(&slot) {
        let held = play.stepper.member_held_preview(member, thing.good.id);
        let held = held.map(|name| name.to_ascii_lowercase());
        return held.or(Some(own)).filter(is_known).map(Model::Held);
    }
    Some(own).filter(is_known).map(Model::Loose)
}

/// What shows a thing that nobody wears yet. Armour is seen on whoever would wear it, or else on someone of the party whom it
/// would dress.
#[must_use]
pub fn tried(play: &Play, member: EntityId, thing: &Thing, slot: Option<u8>) -> Option<Model> {
    match thing.good.class() {
        // By itself it is only a box on the floor.
        Class::Armour => {
            let party = play.stepper.party_members();
            let others = party.into_iter().map(|one| one.actor);
            let mut all = std::iter::once(member).chain(others.filter(|one| *one != member));
            let on = all.find(|one| {
                let with = |item| play.stepper.member_body_preview(*one, item);
                let dressed = with(Some(thing.good.id));
                dressed.is_some() && dressed != with(None)
            })?;
            let trial = Trial {
                item: thing.good.id,
                slot: slots::BODY,
                takes_both_hands: false,
            };
            Some(Model::Worn(bare(look_of(play, on, Some(trial))?)))
        }
        Class::Weapon => of(play, member, slot.unwrap_or(slots::RIGHT_WEAPON), thing),
        _ => of(play, member, slot.unwrap_or(slots::BELT), thing),
    }
}

/// Only the clothes, without what else is on someone.
fn bare(look: Look) -> Look {
    Look {
        head: None,
        mask: None,
        face: None,
        right: None,
        left: None,
        ..look
    }
}

/// How wide the picture is beside the words of a card, and the same where the page is not wide.
const PICTURE: f32 = 11.0;
const SMALL_PICTURE: f32 = 6.0;

/// The picture of a thing for the left end of a card: its model, or else its icon.
#[must_use]
pub fn picture(tree: &Tree, model: Option<&Model>, icon: Option<&str>) -> Option<Child> {
    let is_narrow = Frame::of(tree.ui_size()).is_narrow();
    let wide = u(if is_narrow { SMALL_PICTURE } else { PICTURE });
    if let Some(model) = model {
        return Some(view(model).min_size(wide, 0.0).into());
    }
    let icon = icons::icon(tree, icon, u(4.6))?;
    Some(center().min_size(wide, 0.0).child(icon).into())
}

/// The model in a view of its own, which fills the room it gets.
#[must_use]
pub fn view(model: &Model) -> Element<View> {
    let element = match model {
        Model::Worn(look) => {
            let look = look.clone();
            // Only as far as it can be told apart from others: without the legs.
            figure::figure(move |_| Some(look.clone())).model_view(|view| {
                view.yaw += 0.35;
                view.margins = [0.0, -0.05, 0.0, -0.75];
            })
        }
        Model::Held(name) | Model::Loose(name) => {
            let is_held = matches!(model, Model::Held(_));
            let name = name.clone();
            model_view(move |tree, world| {
                let holder = tree.spawn_3d(world, "thing", Transform::default());
                tree.attach(
                    holder,
                    Lying {
                        name: name.clone(),
                        is_held,
                        there: None,
                        is_done: false,
                    },
                );
            })
            .model_view(move |view| {
                (view.yaw, view.pitch) = if is_held {
                    (0.0, 0.0)
                } else {
                    (std::f32::consts::PI + 0.54, 0.4)
                };
            })
        }
    };
    element
        .model_view(|view| (view.can_turn, view.can_zoom) = (false, false))
        .untouchable()
}

/// Puts a model there once it has been read, and turns it so that it is seen best.
#[derive(Debug)]
struct Lying {
    name: String,
    is_held: bool,
    there: Option<(NodeId, Arc<AreaModel>)>,
    is_done: bool,
}

/// The turn that brings the longest side of a box across the view and its shortest one along it.
fn level(size: Vec3) -> Quat {
    let mut axes = [(size.x, Vec3::X), (size.y, Vec3::Y), (size.z, Vec3::Z)];
    axes.sort_by(|one, other| other.0.total_cmp(&one.0));
    let [across, up] = [axes[0].1, axes[1].1];
    // From the sides of the box to those of the view. The third follows, so that nothing is mirrored.
    Quat::from_mat3(&Mat3::from_cols(across, up, across.cross(up)).transpose())
}

impl Behavior for Lying {
    fn process(&mut self, tree: &mut Tree, holder: NodeId, _: f32) {
        if self.is_done {
            return;
        }
        let Some((node, _)) = &self.there else {
            let asked = with_models(tree, |models, tree| models.ask(tree, &self.name));
            match asked {
                Some(Asked::Here(model)) => {
                    let node = figure::hang(tree, holder, &model);
                    self.there = Some((node, model));
                }
                Some(Asked::Wait) => {}
                Some(Asked::Never) | None => self.is_done = true,
            }
            return;
        };
        let node = *node;
        // Its size is known a frame after it has come.
        let Some(bounds) = tree.model_bounds(node) else {
            return;
        };
        self.is_done = true;
        if self.is_held
            && let Some(spatial) = tree.get_mut::<siloxide::world::Spatial>(node)
        {
            spatial.local.rotation = level(bounds.max - bounds.min);
            let world = tree.parent(holder);
            let is_its = |(_, view): &(NodeId, &ModelView)| view.world() == world;
            let view = tree.iter::<ModelView>().find(is_its);
            let view = view.map(|(node, _)| node);
            if let Some(view) = view.and_then(|view| tree.get_mut::<ModelView>(view)) {
                view.refit();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_thing_lies_level() {
        let turn = level(Vec3::new(0.1, 0.2, 1.0));
        assert!((turn * Vec3::Z).abs_diff_eq(Vec3::X, 1e-5));
        assert!((turn * Vec3::Y).abs_diff_eq(Vec3::Y, 1e-5));
        // Thin things are seen from their broad side.
        assert!((turn * Vec3::X).z.abs() > 0.99);
    }
}

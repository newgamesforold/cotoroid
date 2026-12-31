// SPDX-License-Identifier: GPL-3.0-or-later
//! The party at the top left: a picture, health, the Force, what everyone does, their orders and effects.

use cotoroid_frontend::stepper::ActionRow;
use siloxide::prelude::*;

use super::fight::{self, Fight};
use super::{effects, fight::with_fight, portrait};
use crate::play::Play;
use crate::ui::choices::Choices;
use crate::ui::kit::Ink;
use crate::ui::theme::{self, COLORS, SIZE, draw_box};
use crate::ui::{Page, Screens, icons, kit, open, with_play};

/// How wide a frame is without and with a picture.
const WIDE: f32 = 12.5 * SIZE;
const FACE: f32 = 3.2 * SIZE;
/// How many effects are shown below a name.
const EFFECTS: usize = 6;
/// The side of an order's picture.
const ORDER: f32 = 1.5 * SIZE;

/// What a frame shows, but for what moves all the time.
#[derive(Debug, Clone, PartialEq)]
struct Frame {
    index: Option<usize>,
    name: String,
    portrait: Option<String>,
    is_leader: bool,
    is_alive: bool,
    health: [i32; 2],
    force: [i32; 2],
    /// What they do now, and what they mean to do.
    doing: String,
    intent: String,
    /// The pictures and the names of their orders.
    orders: Vec<(Option<String>, String)>,
    /// The Force form, whether it does anything, and what it is called.
    form: Option<(String, bool)>,
    effects: Vec<effects::Look>,
    levels_up: bool,
}

pub fn party() -> Element<Follow> {
    follow(watch, |tree, frames| {
        let frames: Vec<_> = frames.iter().map(|frame| build(tree, frame)).collect();
        column().gap(SIZE * 0.35).children(frames)
    })
}

fn watch(tree: &Tree) -> Vec<Frame> {
    let (Some(play), Some(fight)) = (tree.resource::<Play>(), tree.resource::<Fight>()) else {
        return Vec::new();
    };
    let stepper = &play.stepper;
    let waiting: Vec<_> = stepper
        .party_members()
        .into_iter()
        .filter(|one| one.pending_level.is_some())
        .map(|one| one.index)
        .collect();
    let shows_effects = tree
        .resource::<Choices>()
        .is_none_or(|choices| choices.shows_party_effects);
    let rows = fight.rows.iter();
    rows.map(|row| {
        let id = row.entity.and_then(|index| stepper.entity_id(index));
        let intends = row.in_combat && !row.leader && row.alive;
        let intent = id
            .filter(|_| intends)
            .and_then(|id| stepper.party_intent_row(id));
        let form = id
            .filter(|_| row.leader)
            .and_then(|id| stepper.forms_of(id));
        let effects = row.entity.and_then(|index| fight.effects.get(&index));
        Frame {
            index: row.entity,
            portrait: row.entity.and_then(|index| portrait(play, index)),
            is_leader: row.leader,
            is_alive: row.alive,
            health: [row.hp, row.max_hp],
            force: [row.fp, row.max_fp],
            doing: row
                .current
                .as_ref()
                .map(|now| super::line_of(play, now))
                .unwrap_or_default(),
            intent: intent.map(|intent| intent.line).unwrap_or_default(),
            orders: row
                .orders
                .iter()
                .map(|order| look_of(play, order))
                .collect(),
            form: form.map(|forms| {
                let now = forms
                    .known
                    .iter()
                    .find(|form| Some(form.id) == forms.current);
                let name = now.map_or_else(|| "None".to_owned(), |form| form.name.clone());
                (name, now.is_none() || forms.active)
            }),
            effects: effects
                .filter(|_| shows_effects)
                .map(|groups| effects::looks(groups))
                .unwrap_or_default(),
            levels_up: waiting.contains(&row.entity),
            name: if row.name.trim().is_empty() {
                "Unnamed".to_owned()
            } else {
                row.name.clone()
            },
        }
    })
    .collect()
}

fn look_of(play: &Play, order: &ActionRow) -> (Option<String>, String) {
    (
        super::icon_of(&play.stepper, order),
        super::line_of(play, order),
    )
}

fn build(tree: &Tree, frame: &Frame) -> Element<Column> {
    let mut words = column().gap(SIZE * 0.12).expand_x();
    words = words.child(
        row()
            .child(label(&frame.name).style("HudName").ellipsis().expand_x())
            .child(label(&format!("{}/{}", frame.health[0], frame.health[1])).style("HudNumber")),
    );
    let share = kit::share(frame.health[0], frame.health[1]);
    words = words.child(kit::meter(share, COLORS.vitality, SIZE * 0.28));
    if frame.force[1] > 0 {
        let text = format!("Force {}/{}", frame.force[0], frame.force[1]);
        words = words.child(label(&text).style("HudTiny").ink(COLORS.force));
        let share = kit::share(frame.force[0], frame.force[1]);
        words = words.child(kit::meter(share, COLORS.force, SIZE * 0.28));
    }
    if !frame.doing.is_empty() {
        words = words.child(label(&frame.doing).style("HudSmall").ellipsis());
    }
    if !frame.intent.is_empty() {
        words = words.child(label(&frame.intent).style("HudTiny").ellipsis());
    }
    if !frame.orders.is_empty() {
        let orders = frame
            .orders
            .iter()
            .enumerate()
            .map(|(place, order)| order_chip(tree, place, order));
        words = words.child(row().gap(3.0).children(orders));
    }
    let mut line = row().gap(SIZE * 0.45);
    if let Some(face) = icons::icon(tree, frame.portrait.as_deref(), FACE) {
        line = line.child(face.align_y(Align::Start));
    }
    let color = if frame.is_leader {
        COLORS.highlight
    } else {
        COLORS.line
    };
    let width = if frame.is_leader { 1.5 } else { 1.0 };
    let index = frame.index;
    let is_leader = frame.is_leader;
    let body = button_box(margin(SIZE * 0.4).untouchable().child(line.child(words)))
        .style("Bare")
        .focus(FocusMode::None)
        .name(&frame.name)
        .label(&frame.name)
        .min_width(WIDE + frame.portrait.as_ref().map_or(0.0, |_| FACE))
        .max_width(WIDE + FACE)
        .draw(move |_, _, painter| {
            let line = if painter.is_hovered() && !is_leader {
                theme::COLORS.label
            } else {
                color
            };
            let mut style = theme::box_style(SIZE * 0.45, COLORS.cell, line);
            style = style.with_border(width, line);
            painter.canvas.styled_box(painter.rect(), &style);
        })
        .on_press(move |tree, _| {
            let Some(index) = index else { return };
            if !fight::give(tree, index) {
                // Someone who cannot lead stays where they are.
                with_play(tree, |play| _ = play.stepper.set_leader(index));
            }
        });
    let body = if frame.is_alive {
        body
    } else {
        body.tint(Color::WHITE.with_alpha(115))
    };
    let mut whole = column().gap(3.0).child(body);
    let mut below = row().gap(3.0);
    if let Some((name, is_active)) = &frame.form {
        below = below.child(form_chip(name, *is_active));
    }
    if let Some(index) = index {
        for (place, look) in frame.effects.iter().take(EFFECTS).enumerate() {
            below = below.child(effects::icon(tree, index, place, look));
        }
        if frame.effects.len() > EFFECTS {
            let more = format!("+{}", frame.effects.len() - EFFECTS);
            below = below.child(label(&more).style("HudSmall").align_y(Align::Center));
        }
    }
    if frame.levels_up {
        below = below.child(
            button("Level up")
                .style("SmallButton")
                .focus(FocusMode::None)
                .on_press(move |tree, _| {
                    // The page of this one, not of whoever was looked at last.
                    let id = tree
                        .resource::<Play>()
                        .and_then(|play| play.stepper.entity_id(index?));
                    if let Some(screens) = tree.resource_mut::<Screens>() {
                        screens.member = id;
                    }
                    open(tree, Some(Page::Character));
                }),
        );
    }
    whole = whole.child(below);
    whole
}

/// The picture of an order with its place.
fn order_chip(
    tree: &Tree,
    place: usize,
    (icon, name): &(Option<String>, String),
) -> Element<Plain> {
    let picture = icons::icon(tree, icon.as_deref(), ORDER - 4.0);
    let has_picture = picture.is_some();
    let letter = name.chars().next().map(String::from).unwrap_or_default();
    let chip = plain()
        .min_size(ORDER, ORDER)
        .tooltip(name)
        .mouse(MouseFilter::Pass)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            draw_box(painter.canvas, room, 3.0, COLORS.cell, COLORS.line);
            let mut style = kit::letters(painter, "HudKey");
            if !has_picture {
                painter.text_in(room, &letter, style, Align::Center);
            }
            style.size = SIZE * 0.5;
            style.color = theme::COLORS.label;
            let corner = Rect {
                min: room.max - Vec2::splat(SIZE * 0.55),
                max: room.max,
            };
            painter.text_in(corner, &(place + 2).to_string(), style, Align::Center);
        });
    match picture {
        Some(picture) => chip.child(picture.place(Place::Center, 0.0)),
        None => chip,
    }
}

/// The first letters of a name, for where there is little room.
#[must_use]
pub fn initials(name: &str) -> String {
    let letters = name
        .split([' ', '-'])
        .filter_map(|word| word.chars().next());
    letters.take(3).flat_map(char::to_uppercase).collect()
}

fn form_chip(name: &str, is_active: bool) -> Element<Button> {
    let note = if is_active {
        ""
    } else {
        " Not active: needs a lightsaber."
    };
    button(&initials(name))
        .style("SmallButton")
        .focus(FocusMode::None)
        .name("force form")
        .label(&format!("Force form: {name}"))
        .tint(if is_active {
            Color::WHITE
        } else {
            Color::WHITE.with_alpha(140)
        })
        .tooltip(&format!("Force form: {name}.{note} Click to change."))
        .on_press(|tree, _| {
            with_fight(tree, |fight, _, _| fight.wake());
            super::forms::open(tree);
        })
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn a_long_name_is_three_letters() {
        assert_eq!(initials("Force Affinity"), "FA");
        assert_eq!(initials("a b c d"), "ABC");
        assert_eq!(initials(""), "");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The map of the area (`map_panel.gd`): what has been explored, the notes on it, where the party is, and the way back to
//! the ship.

use cotoroid_frontend::stepper::TransitOutcome;
use cotoroid_protocol::CommandId;
use siloxide::input::{Key, PadAxis};
use siloxide::prelude::*;

use super::chart::Chart;
use super::theme::{COLORS, SIZE, draw_box};
use super::{Page, close_button, hud, open, section_title, with_play, workspace};
use crate::play::Play;

/// What the game calls yes and no there.
const YES: (u32, &str) = (1580, "OK");
const NO: (u32, &str) = (1581, "Cancel");

/// What was asked of the core with the map, until it has answered. A resource of the tree.
#[derive(Debug, Default)]
pub struct Journey {
    /// The script that runs when the map is opened, which may change the button.
    opening: Option<CommandId>,
    /// The way back.
    leaving: Option<CommandId>,
    /// The note that the player picked.
    note: Option<usize>,
}

/// Look at the map, unless a script has turned it off.
pub fn visit(tree: &mut Tree) {
    if with_play(tree, |play| play.stepper.map_disabled()) {
        return;
    }
    tree.with_resource::<Chart, _>(|chart, tree| {
        tree.with_resource::<Play, _>(|play, tree| chart.update(tree, play, 0.0, true));
    });
    open(tree, Some(Page::Map));
    let opening = with_play(tree, |play| Some(play.stepper.map_opened()));
    tree.insert_resource(Journey {
        opening,
        ..Journey::default()
    });
}

/// Listen for what the core says.
pub fn finish(tree: &mut Tree) {
    let Some(journey) = tree.resource::<Journey>() else {
        return;
    };
    let (opening, leaving) = (journey.opening, journey.leaving);
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let outcome = |id: Option<CommandId>| id.map(|id| play.stepper.transit_outcome(id));
    let is_answered = |outcome: Option<TransitOutcome>| {
        outcome.is_some_and(|outcome| outcome != TransitOutcome::Pending)
    };
    let (opened, left) = (outcome(opening), outcome(leaving));
    if let Some(journey) = tree.resource_mut::<Journey>() {
        if is_answered(opened) {
            journey.opening = None;
        }
        if is_answered(left) {
            journey.leaving = None;
        }
    }
    let refusal = left.map(TransitOutcome::sentence).unwrap_or_default();
    if !refusal.is_empty() {
        hud::tell(tree, &refusal);
    }
}

fn words(play: &Play, (text, otherwise): (u32, &str)) -> String {
    let known = play.stepper.named_text(text);
    known.unwrap_or_else(|| otherwise.to_owned())
}

/// The way back, where there is one. It is not there until the script has said what it says.
fn way_back() -> Element<Follow> {
    follow(
        |tree| {
            let is_known = tree
                .resource::<Journey>()
                .is_none_or(|journey| journey.opening.is_none());
            let play = tree.resource::<Play>().filter(|_| is_known)?;
            let back = play.stepper.return_button();
            Some((back, words(play, YES), words(play, NO)))
        },
        |_, shown| {
            let Some((back, yes, no)) = shown else {
                return Child::from(plain().untouchable());
            };
            let name = if back.label.is_empty() {
                "Return"
            } else {
                &back.label
            };
            let faint = if back.enabled { 255 } else { 128 };
            let (back, yes, no) = (back.clone(), yes.clone(), no.clone());
            let title = name.to_owned();
            button(name)
                .style("Choice")
                .tint(Color::WHITE.with_alpha(faint))
                .on_press(move |tree, _| {
                    if !back.enabled {
                        dialog(&title)
                            .text(&back.refusal_text)
                            .confirm(&yes)
                            .open(tree);
                        return;
                    }
                    let sure = dialog(&title).text(&back.query).confirm(&yes).cancel(&no);
                    sure.on_confirm(|tree, _| {
                        open(tree, None);
                        let leaving = with_play(tree, |play| Some(play.stepper.rapid_transit()));
                        if let Some(journey) = tree.resource_mut::<Journey>() {
                            journey.leaving = leaving;
                        }
                    })
                    .open(tree);
                })
                .into()
        },
    )
}

pub fn screen(tree: &mut Tree) -> Element<Plain> {
    let beside = row()
        .gap(12.0)
        .expand_x()
        .child(spacer())
        .child(way_back())
        .child(close_button());
    let there = tree.resource::<Chart>().and_then(|chart| {
        let play = tree.resource::<Play>()?;
        Some((chart.domain()?, chart.view(chart.marks(play, 1.0, None))?))
    });
    let Some((domain, view)) = there else {
        let nothing = label("This area has no map.").style("Faint");
        return workspace("Map", beside, nothing).name("map");
    };
    let frame = margin(1.0)
        .expand()
        .draw(|_, _, painter| {
            let room = painter.rect();
            draw_box(
                painter.canvas,
                room,
                0.0,
                COLORS.cell.with_alpha(255),
                COLORS.line,
            );
        })
        .child(view.name("area map").expand().behavior(Marks));
    let content = row()
        .gap(SIZE)
        .expand()
        .child(aspect(domain.x / domain.y).expand().child(frame))
        .child(notes(tree));
    workspace("Map", beside, content).name("map")
}

/// The name of the area and what is noted on its map.
fn notes(tree: &Tree) -> Element<Panel> {
    let chart = tree.resource::<Chart>();
    let name = chart.map(|chart| chart.name.clone()).unwrap_or_default();
    let list = follow(
        |tree| {
            let notes = tree.resource::<Chart>().map(|chart| &chart.notes);
            let chosen = tree.resource::<Journey>().and_then(|journey| journey.note);
            (notes.cloned().unwrap_or_default(), chosen)
        },
        |_, (notes, chosen)| {
            if notes.is_empty() {
                let nothing = label("No notes on the ground explored so far.");
                return Child::from(nothing.style("Faint").wrap(Wrap::WordSmart).expand_x());
            }
            let rows = notes.iter().enumerate().map(|(place, note)| {
                button(&note.text)
                    .style("Line")
                    .toggle()
                    .on_if(*chosen == Some(place))
                    .ellipsis()
                    .tooltip(&note.text)
                    .name(&note.text)
                    .on_press(move |tree, _| {
                        if let Some(journey) = tree.resource_mut::<Journey>() {
                            journey.note = Some(place);
                        }
                    })
            });
            column().gap(SIZE * 0.25).expand_x().children(rows).into()
        },
    );
    let mut words = column().gap(SIZE * 0.5).expand_y();
    if !name.is_empty() {
        words = words.child(label(&name).style("Name").wrap(Wrap::WordSmart));
    }
    words = words
        .child(section_title("Map notes"))
        .child(scroll_down().expand().child(list.expand_x()));
    panel()
        .style("Card")
        .min_width(SIZE * 18.0)
        .expand_y()
        .child(words)
}

/// So much closer is one with a press of a key, and with a trigger held for a second.
const STEP: f32 = 1.25;
const TRIGGERS: f32 = 6.0;

/// Keeps the marks on the map as they are now.
#[derive(Debug)]
struct Marks;

/// Closer to the map, or further from it: so many times. All of the map is as far as it goes, and eight times that as close,
/// which are the limits of the wheel too.
fn zoom(tree: &mut Tree, node: NodeId, by: f32) {
    let Some(room) = tree.rect(node).map(|rect| rect.size()) else {
        return;
    };
    let Some(old) = tree.get::<MapView>(node) else {
        return;
    };
    let Some(size) = old.image.map(|image| image.size) else {
        return;
    };
    // How much of the widget one of the map takes now, also while all of it is just fitted in.
    let apart = old.place_at(room / 2.0 + Vec2::X, room) - old.place_at(room / 2.0, room);
    let whole = (room / size).min_element().max(1e-6);
    let zoom = (by / apart.x.max(1e-6)).clamp(whole, whole * 8.0);
    // A view that is not told to fit all of it in keeps what it is told here.
    let mut new = MapView::default();
    new.image = old.image;
    new.filter = old.filter;
    new.marks.clone_from(&old.marks);
    new.fog = old.fog;
    new.zoom = zoom;
    new.center = if zoom <= whole {
        size / 2.0
    } else {
        old.center.clamp(Vec2::ZERO, size)
    };
    if let Some(map) = tree.get_mut::<MapView>(node) {
        *map = new;
    }
    tree.redraw(node);
}

impl Behavior for Marks {
    fn input(&mut self, tree: &mut Tree, node: NodeId, event: &InputEvent) -> bool {
        // The triggers are followed here alone. A view that has the focus would follow only what it was told while it had it,
        // and the focus can come while a trigger is held.
        if let InputEvent::PadAxis { axis, .. } = event
            && matches!(axis, PadAxis::LeftTrigger | PadAxis::RightTrigger)
        {
            return !tree.is_modal();
        }
        let by = match event {
            InputEvent::Key {
                key, pressed: true, ..
            } => match key {
                Key::PageUp => STEP,
                Key::PageDown => 1.0 / STEP,
                _ => return false,
            },
            _ => return false,
        };
        if tree.is_modal() {
            return false;
        }
        zoom(tree, node, by);
        true
    }

    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let pulled = tree.resource::<Input>().and_then(|input| {
            let (pad, _) = input.pads().next()?;
            let [out, closer] = [PadAxis::LeftTrigger, PadAxis::RightTrigger];
            Some(input.pad_axis(pad, closer) - input.pad_axis(pad, out))
        });
        if let Some(way) = pulled.filter(|way| way.abs() > 0.15 && !tree.is_modal()) {
            zoom(tree, node, TRIGGERS.powf(way * delta));
        }
        let chosen = tree.resource::<Journey>().and_then(|journey| journey.note);
        let marks = tree
            .resource::<Chart>()
            .zip(tree.resource::<Play>())
            .map(|(chart, play)| chart.marks(play, 1.0, chosen))
            .unwrap_or_default();
        if tree
            .get::<MapView>(node)
            .is_none_or(|map| map.marks == marks)
        {
            return;
        }
        if let Some(map) = tree.get_mut::<MapView>(node) {
            map.marks = marks;
        }
        tree.redraw(node);
    }
}

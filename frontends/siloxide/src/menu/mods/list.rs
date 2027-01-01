// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of the mods, in the order in which they are applied. A row is dragged to another place, or moved with its
//! buttons.

use std::cell::Cell;
use std::rc::Rc;

use siloxide::prelude::*;
use siloxide::ui::{Drag, Style};

use super::model::{Badge, Mod, Unpacker};
use super::page::small;
use super::{Doing, Mods, act};
use crate::ui::kit::{Looks, u};
use crate::ui::theme::{COLORS, SIZE};

/// The name of the mod that is dragged.
#[derive(Debug)]
struct Dragged(String);

/// Where a mod would come: which row the mouse is over, and whether below it.
type Place = Rc<Cell<Option<(usize, bool)>>>;

pub fn list(mods: &Mods, above: impl Into<Child>) -> Element<Scroll> {
    let model = mods.model.clone().unwrap_or_default();
    let is_looking = matches!(mods.doing, Some(Doing::Looking | Doing::Choosing));
    let mut all = column().gap(0.25 * SIZE).expand_x().child(above);
    if model.mods.is_empty() {
        let text = if mods.model.is_none() || is_looking {
            "Looking at your mods...".to_owned()
        } else {
            let folder = model.folder.clone().unwrap_or_default();
            format!(
                "Your mods folder is empty - put mod archives (.zip, .7z, .rar) in {folder}, then press Refresh."
            )
        };
        all = all.child(
            label(&text)
                .wrap(Wrap::WordSmart)
                .look(Style::new().text(COLORS.text_2)),
        );
    }
    all = all.children(model.unpacker.as_ref().map(unpacker));
    let place = Place::default();
    let count = model.mods.len();
    let rows = model.mods.iter().enumerate();
    let rows = rows.map(|(at, own)| line(own, at, count, mods, &place));
    let ignored = (!model.ignored.is_empty()).then(|| {
        small(
            &format!("Not mods, left alone: {}", model.ignored.join(", ")),
            COLORS.text_2,
        )
    });
    let changes = (!model.changes.is_empty()).then(|| {
        // One change to a line.
        small(
            &format!("Since last time:\n{}", model.changes.join("\n")),
            COLORS.text_2,
        )
    });
    let problem = (!model.problem.is_empty()).then(|| small(&model.problem, COLORS.worse));
    let all = all
        .children(rows)
        .children(ignored)
        .children(changes)
        .children(problem);
    let mut beside_bar = margin(0.0).expand_x();
    beside_bar = beside_bar.with(|margin| margin.0.right = u(0.6));
    scroll_down().name("mods").child(beside_bar.child(all))
}

/// How to get the tool without which some mods cannot be read.
fn unpacker(advice: &Unpacker) -> Element<Panel> {
    let command = advice.command.clone().map(|command| {
        row()
            .gap(0.5 * SIZE)
            .child(
                label(&command)
                    .style("Mono")
                    .wrap(Wrap::WordSmart)
                    .expand_x(),
            )
            .child(
                button("Copy command")
                    .style("Choice")
                    .on_press(move |tree, _| {
                        let system = tree.resource::<siloxide::app::System>();
                        let copied = system.map(|system| system.clipboard().set_text(&command));
                        act(tree, |mods| match copied {
                            Some(Err(error)) => mods.say(error.to_string(), COLORS.worse),
                            _ => mods.say("Copied.", COLORS.better),
                        });
                    }),
            )
    });
    panel().style("Table2").child(
        column()
            .gap(0.4 * SIZE)
            .child(small(&advice.text, COLORS.worse))
            .children(command),
    )
}

fn badge(badge: &Badge) -> Element<Label> {
    let color = match badge.badge.as_str() {
        "New" => COLORS.better,
        "Updated" => COLORS.label,
        _ => COLORS.worse,
    };
    let own = label(&badge.badge)
        .style("Caption")
        .look(Style::new().text(color))
        .align_y(Align::Center);
    if badge.detail.is_empty() {
        own
    } else {
        own.mouse(MouseFilter::Pass).tooltip(&badge.detail)
    }
}

fn line(own: &Mod, at: usize, count: usize, mods: &Mods, place: &Place) -> Element<Panel> {
    let is_locked = mods.is_locked();
    let name = &own.name;
    let grip = label("::")
        .look(Style::new().text(COLORS.text_2))
        .align_y(Align::Center)
        .mouse(MouseFilter::Pass)
        .tooltip("Drag to change the order");
    let enabled = own.enabled;
    let named = name.clone();
    let tick = check_box("")
        .label(&format!("Use {name}"))
        .name(&format!("use {name}"))
        .tooltip("Use this mod when applying")
        .align_y(Align::Center)
        .on_if(enabled)
        .disabled(is_locked || !own.can_be_enabled())
        .on_press(move |tree, _| {
            act(tree, |mods| {
                let answer = mods.manager.set_enabled(&named, !enabled);
                mods.edited(answer);
            });
        });
    let named = name.clone();
    let is_chosen = *name == mods.selected;
    let color = if is_chosen {
        COLORS.highlight
    } else {
        COLORS.text
    };
    // A button's own words are not cut off, so a label of its own has them.
    let words = label(name)
        .style("Strong")
        .look(Style::new().text(color))
        .ellipsis()
        .expand_x()
        .align_y(Align::Center)
        .untouchable();
    let open = button_box(words)
        .style("Bare")
        .name(&format!("mod {name}"))
        .label(name)
        .tooltip(name)
        .expand_x()
        .min_height(u(2.0))
        .draw(|_, _, painter| {
            let room = painter.rect();
            Looks::focus(painter, room);
        })
        .on_press(move |tree, _| act(tree, |mods| mods.select(&named)));
    let step = |text: &str, down: bool, is_off: bool| {
        let named = name.clone();
        button(text)
            .style("SmallButton")
            .align_y(Align::Center)
            .name(&format!("{} {name}", text.to_lowercase()))
            .label(&format!("{text}: {name}"))
            .disabled(is_locked || is_off)
            .on_press(move |tree, _| act(tree, |mods| mods.step(&named, down)))
    };
    let content = row()
        .gap(0.5 * SIZE)
        .child(grip)
        .child(tick)
        .child(open)
        .child(label(own.kind()).style("Faint").align_y(Align::Center))
        .children(own.badges.iter().map(badge))
        .child(step("Up", false, at == 0))
        .child(step("Down", true, at + 1 == count));

    let style = if is_chosen { "Chosen" } else { "Entry" };
    let (dragged, target) = (name.clone(), name.clone());
    let (over, shown, taken) = (Rc::clone(place), Rc::clone(place), Rc::clone(place));
    let own_name = name.clone();
    panel()
        .style(style)
        .expand_x()
        .child(content)
        .drag(move |tree, _, _| {
            let is_free = tree
                .resource::<Mods>()
                .is_some_and(|mods| !mods.is_locked());
            let preview = label(&dragged).look(Style::new().text(COLORS.text));
            is_free.then(|| Drag::new(Dragged(dragged.clone())).preview(preview))
        })
        .drop_target::<Dragged>(
            move |tree, node, dragged, point| {
                let is_other = dragged.0 != own_name;
                let is_below = is_lower_half(tree, node, point);
                over.set(is_other.then_some((at, is_below)));
                is_other
            },
            move |tree, node, dragged, point| {
                taken.set(None);
                let is_below = is_lower_half(tree, node, point);
                act(tree, |mods| mods.move_mod(&dragged.0, &target, is_below));
            },
        )
        .behavior(Hint {
            at,
            place: shown,
            line: None,
        })
}

fn is_lower_half(tree: &Tree, node: NodeId, point: Vec2) -> bool {
    let height = tree.rect(node).map_or(0.0, |rect| rect.size().y);
    point.y > height * 0.5
}

/// Shows with a line where the dragged mod would come.
#[derive(Debug)]
struct Hint {
    at: usize,
    place: Place,
    line: Option<NodeId>,
}

impl Behavior for Hint {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        // The line belongs to the drag, so it goes with the button.
        let is_held = tree
            .resource::<Input>()
            .is_some_and(|input| input.button_down(siloxide::input::MouseButton::Left));
        if !is_held {
            self.place.set(None);
        }
        let own = self.place.get().filter(|(at, _)| *at == self.at);
        if own.is_some() == self.line.is_some() {
            return;
        }
        if let Some(line) = self.line.take() {
            tree.free_later(line);
        }
        if own.is_some() {
            let place = Rc::clone(&self.place);
            let line = plain()
                .fill()
                .untouchable()
                .layer(1)
                .draw(move |_, _, painter| {
                    let size = painter.size();
                    let y = match place.get() {
                        Some((_, true)) => size.y - 1.0,
                        _ => 1.0,
                    };
                    let (from, to) = (Vec2::new(0.0, y), Vec2::new(size.x, y));
                    painter.canvas.line(from, to, 3.0, COLORS.text);
                })
                .behavior(Redraw);
            self.line = Some(tree.add(node, line));
        }
    }
}

/// Draws again in every frame.
#[derive(Debug)]
struct Redraw;

impl Behavior for Redraw {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        tree.redraw(node);
    }
}

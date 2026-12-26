// SPDX-License-Identifier: GPL-3.0-or-later
//! The end of the story: the names of those who made the game go up over black, and then one can leave. The rules are those of
//! `frontends/godot/scripts/ending_screen.gd`. A game that is lost has a page of its own (`ui::saves::over`).

use siloxide::prelude::*;
use siloxide::ui::Canceled;

use super::{Part, Telling, black};
use crate::play::Play;
use crate::ui::theme::{HEIGHT, SIZE};

/// How fast the names go up, in units a second.
const SPEED: f32 = 2.4 * SIZE;
const WIDTH: f32 = 30.0 * SIZE;
const GAP: f32 = 1.6 * SIZE;

/// How to get to the title from a game. A resource of the tree; without it, one can only quit.
#[derive(Debug, Clone, Copy)]
pub struct ToTitle(pub fn(&mut Tree));

/// Shows the end when it has come.
#[derive(Debug, Default)]
struct Ending {
    /// What is shown, and of which game it is the end.
    page: Option<(NodeId, u64)>,
    /// The names that go up, how far they are, and how far they go.
    roll: Option<(NodeId, f32, f32)>,
}

/// Add the end of the game that is being played.
pub fn spawn(tree: &mut Tree, root: NodeId) {
    let node = tree.add(
        root,
        plain().name("ending").fill().mouse(MouseFilter::Ignore),
    );
    tree.attach(node, Ending::default());
}

impl Behavior for Ending {
    fn process(&mut self, tree: &mut Tree, node: NodeId, delta: f32) {
        let Some(play) = tree.resource_mut::<Play>() else {
            return;
        };
        let game = play.game;
        // The last film comes before the names.
        let is_over =
            play.stepper.game_end_kind() == "credits" && play.stepper.movie_current().is_none();
        if self.page.is_some_and(|(_, of)| of != game || !is_over) {
            self.clear(tree);
        }
        if is_over && self.page.is_none() {
            let lines = with_end(tree);
            if lines.is_empty() {
                self.close(tree, node, game);
            } else {
                self.begin(tree, node, game, &lines);
            }
        }
        if let Some((roll, at, end)) = &mut self.roll {
            *at += SPEED * delta;
            if let Some(scroll) = tree.get_mut::<Scroll>(*roll) {
                scroll.offset.y = *at;
            }
            tree.redraw(*roll);
            if *at >= *end {
                self.close(tree, node, game);
            } else if let Some(height) = names_height(tree, *roll) {
                *end = HEIGHT + height + 2.0 * SIZE;
            }
        }
        let is_there = self.page.is_some();
        Telling::set(tree, Part::Ending, is_there);
    }
}

/// The names, for the world that stands still from now on.
fn with_end(tree: &mut Tree) -> Vec<String> {
    let Some(play) = tree.resource_mut::<Play>() else {
        return Vec::new();
    };
    play.controller.release_all();
    play.stepper.set_inventory_open(true);
    play.stepper.credit_lines()
}

/// How high the names are, once they have been laid out.
fn names_height(tree: &Tree, roll: NodeId) -> Option<f32> {
    let all = tree.children(roll).first()?;
    let names = tree.children(*all).get(1)?;
    let height = tree.rect(*names)?.size().y;
    (height > 0.0).then_some(height)
}

impl Ending {
    fn clear(&mut self, tree: &mut Tree) {
        if let Some((page, _)) = self.page.take() {
            tree.close_popup(page);
            tree.free_later(page);
        }
        self.roll = None;
    }

    fn begin(&mut self, tree: &mut Tree, node: NodeId, game: u64, lines: &[String]) {
        let room = || plain().min_height(HEIGHT);
        let names = column().gap(GAP).children(lines.iter().map(|line| {
            label(line)
                .wrap(Wrap::WordSmart)
                .text_align(Align::Center)
                .min_width(WIDTH)
        }));
        let roll = scroll_down()
            .with(|scroll| scroll.modes = [ScrollMode::Never, ScrollMode::Hidden])
            .fill()
            .untouchable()
            .child(
                column()
                    .gap(0.0)
                    .expand_x()
                    .child(room())
                    .child(names.name("credits").align_x(Align::Center))
                    .child(room()),
            );
        let page = tree.add(node, black());
        let roll = tree.add(page, roll);
        // Enter and the like press this, as nothing else is there.
        let skip = button("")
            .name("skip credits")
            .tint(Color::TRANSPARENT)
            .mouse(MouseFilter::Ignore)
            .at(0.0, 0.0, 1.0, 1.0)
            .press_tells(node, move |ending: &mut Self, tree| {
                ending.close(tree, node, game);
            });
        let skip = tree.add(page, skip);
        tree.on(page, move |tree, _, _: &Canceled| {
            tree.tell_later(node, move |ending: &mut Self, tree| {
                ending.close(tree, node, game);
            });
        });
        tree.open_modal(page, true);
        tree.grab_focus(skip);
        self.page = Some((page, game));
        self.roll = Some((roll, 0.0, f32::INFINITY));
    }

    /// The last page.
    fn close(&mut self, tree: &mut Tree, node: NodeId, game: u64) {
        self.clear(tree);
        let title = tree.resource::<ToTitle>().copied();
        let mut choices = column()
            .gap(8.0)
            .min_width(28.0 * SIZE)
            .child(label("The end.").style("Heading"))
            .child(separator(Axis::X));
        if let Some(ToTitle(leave)) = title {
            choices = choices.child(
                button("Main menu")
                    .style("Primary")
                    .on_press(move |tree, _| leave(tree)),
            );
        }
        choices = choices.child(
            button("Quit to desktop")
                .style("Choice")
                .on_press(|tree, _| tree.exit()),
        );
        let page = black().child(
            panel()
                .style("Frame")
                .name("the end")
                .place(Place::Center, 0.0)
                .child(choices),
        );
        let page = tree.add(node, page);
        tree.open_modal(page, false);
        self.page = Some((page, game));
    }
}

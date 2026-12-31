// SPDX-License-Identifier: GPL-3.0-or-later
//! Long work of the setup: converting the game's files, applying a patch, bringing saves over. Only one of these goes on
//! at a time, on a thread of the setup, and whoever began it is told once when it has ended.

use siloxide::prelude::*;

use super::model::{self, Progress};
use crate::ui::theme::SIZE;

/// Who is told what came of it.
pub type Ended = fn(&mut Tree, &Progress);

/// The work that goes on. A resource of the tree.
#[derive(Debug)]
struct Work {
    heading: String,
    about: String,
    progress: Progress,
    ended: Ended,
    is_cancelled: bool,
    /// How long it has gone on, for a bar that only moves.
    seconds: f32,
}

/// Watch what was just begun.
pub fn begin(tree: &mut Tree, heading: &str, about: &str, ended: Ended) {
    tree.insert_resource(Work {
        heading: heading.to_owned(),
        about: about.to_owned(),
        progress: Progress::default(),
        ended,
        is_cancelled: false,
        seconds: 0.0,
    });
}

#[must_use]
pub fn goes_on(tree: &Tree) -> bool {
    tree.resource::<Work>().is_some()
}

/// Ask it to stop. It ends when it can.
pub fn cancel(tree: &mut Tree) {
    if let Some(work) = tree.resource_mut::<Work>() {
        work.is_cancelled = true;
        super::with(tree, |setup| setup.cancel());
    }
}

/// Look how far it is. Once in every frame.
pub fn watch(tree: &mut Tree, delta: f32) {
    if !goes_on(tree) {
        return;
    }
    let progress: Progress = model::read(super::with(tree, |setup| setup.poll()));
    let is_running = progress.state == "running";
    // Nothing is said until it has begun.
    let is_waiting = progress.state.is_empty() || progress.state == "idle";
    if let Some(work) = tree.resource_mut::<Work>() {
        work.seconds += delta;
        if is_running {
            work.progress = progress.clone();
        }
        if is_running || is_waiting {
            return;
        }
    }
    if let Some(work) = tree.remove_resource::<Work>() {
        (work.ended)(tree, &progress);
    }
}

/// What it is, how far it is, and a button to stop it.
pub fn page() -> Element<Column> {
    let heads = follow(
        |tree| {
            let work = tree.resource::<Work>();
            work.map(|work| (work.heading.clone(), work.about.clone()))
        },
        |_, texts| {
            let (heading, about) = texts.clone().unwrap_or_default();
            column()
                .gap(0.5 * SIZE)
                .child(label(&heading).style("Heading").name("job"))
                .child(label(&about).style("Faint").wrap(Wrap::WordSmart))
        },
    );
    let steps = follow(
        |tree| {
            let work = tree.resource::<Work>();
            work.map(|work| (work.progress.step.clone(), work.progress.detail.clone()))
        },
        |_, texts| {
            let (step, detail) = texts.clone().unwrap_or_default();
            column()
                .gap(0.2 * SIZE)
                .child(label(&step).style("Subheading").wrap(Wrap::WordSmart))
                .child(label(&detail).style("Faint").ellipsis())
        },
    );
    column()
        .gap(0.6 * SIZE)
        .expand_x()
        .child(heads)
        .child(separator(Axis::X))
        .child(steps)
        .child(
            progress(0.0)
                .style("LoadBar")
                .expand_x()
                .min_size(4.0 * SIZE, 0.45 * SIZE)
                .behavior(Bar),
        )
        .child(
            button("Cancel")
                .style("Choice")
                .name("cancel")
                .align_x(Align::Center)
                .on_press(|tree, node| {
                    cancel(tree);
                    if let Some(control) = tree.control(node) {
                        control.disabled = true;
                    }
                })
                .then(|tree, node| tree.defer(move |tree| tree.grab_focus(node))),
        )
}

/// Fills the bar. As long as nobody knows how much there is to do, it only moves.
#[derive(Debug)]
struct Bar;

impl Behavior for Bar {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let share = tree.resource::<Work>().map(|work| {
            let known = work.progress.fraction as f32;
            if work.progress.step.is_empty() || known < 0.0 {
                (work.seconds * 0.35).fract()
            } else {
                known
            }
        });
        if let (Some(share), Some(bar)) = (share, tree.get_mut::<siloxide::ui::Progress>(node)) {
            bar.range.value = f64::from(share);
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What the game tells between the scenes: films, messages, lessons and the end.

pub mod ending;
pub mod film;
pub mod seen;
pub mod shelf;
pub mod skip;
pub mod video;
pub mod windows;

use siloxide::prelude::*;

/// A black screen over everything. A popup is as large as it has to be, but never larger than the window.
fn black() -> Element<Plain> {
    let more_than_any_window = 100_000.0;
    plain()
        .min_size(more_than_any_window, more_than_any_window)
        .mouse(MouseFilter::Stop)
        .draw(|_, _, painter| {
            let everything = painter.rect();
            painter.canvas.fill_rect(everything, Color::BLACK);
        })
}

/// Something of the story that lies over everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Film,
    Window,
    /// The lines of a scene are being passed over.
    Skipping,
    Ending,
}

/// Which parts of the story are over everything now. A resource of the tree.
///
/// Whatever asks for keys by their names has to look here first ([`holds_keys`]): names do not know what is on top. Each part
/// takes itself out at the end of a frame, so that the key that closed it does nothing else.
#[derive(Debug, Clone, Default)]
pub struct Telling(Vec<Part>);

impl Telling {
    fn set(tree: &mut Tree, part: Part, is_there: bool) {
        let Some(telling) = tree.resource_mut::<Self>() else {
            return;
        };
        telling.0.retain(|other| *other != part);
        if is_there {
            telling.0.push(part);
        }
    }
}

/// Whether a film, a message or the end of the game has all keys to itself.
#[must_use]
pub fn holds_keys(tree: &Tree) -> bool {
    tree.resource::<Telling>()
        .is_some_and(|telling| !telling.0.is_empty())
}

/// Whether a part of the story is over everything now.
#[must_use]
pub fn tells(tree: &Tree, part: Part) -> bool {
    tree.resource::<Telling>()
        .is_some_and(|telling| telling.0.contains(&part))
}

/// Add what tells something without a game too, for as long as the program runs.
pub fn prepare(tree: &mut Tree, root: NodeId) {
    tree.insert_resource(Telling::default());
    film::spawn(tree, root);
}

/// Forget what the game that has gone was telling.
pub fn forget(tree: &mut Tree) {
    for part in [Part::Window, Part::Skipping, Part::Ending] {
        Telling::set(tree, part, false);
    }
}

/// Show what the game that is being played tells.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    seen::open(tree);
    let root = tree.add(
        parent,
        plain().name("story").fill().mouse(MouseFilter::Ignore),
    );
    skip::spawn(tree, root);
    windows::spawn(tree, root);
    ending::spawn(tree, root);
}

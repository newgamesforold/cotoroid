// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows that a script opens with something to read: a lesson, a message, a datapad. The rules are those of
//! `frontends/godot/scripts/tutorial_window.gd`: the game waits while one is open, and several come one after the other.

use std::collections::VecDeque;

use cotoroid_formats::twoda::TwoDa;
use cotoroid_frontend::cues::{tutorial_row, tutorial_strrefs};
use cotoroid_protocol::{CoreEvent, PresentationChange};
use cotoroid_resources::ResourceType;
use siloxide::prelude::*;
use siloxide::ui::Canceled;

use super::{Part, Telling, tells};
use crate::play::Play;
use crate::ui::theme::SIZE;
use crate::ui::{self, icons};

const WIDTH: f32 = 28.0 * SIZE;
/// The side of the picture beside a message.
const PICTURE: f32 = 5.0 * SIZE;
/// What the title, the button and the edges take of the height.
const AROUND: f32 = 10.0 * SIZE;

/// The words for keys that the games' own texts have, named after rows of the original's key map: the action here, and what
/// does the same on a gamepad.
const TEXT_KEYS: [(&str, &str, &str); 6] = [
    ("actionup", "move_forward", "L Stick up"),
    ("actiondown", "move_back", "L Stick down"),
    ("actionleft", "strafe_left", "L Stick left"),
    ("actionright", "strafe_right", "L Stick right"),
    ("mgactionleft", "minigame_steer_left", "L Stick left"),
    ("mgactionright", "minigame_steer_right", "L Stick right"),
];

/// Something to read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Message {
    pub title: String,
    pub pages: Vec<String>,
    /// The name of a picture beside the text.
    pub icon: Option<String>,
}

/// `text` with each word such as `<ActionUp>` replaced by what `name` gives for the action and the gamepad's words. One that is
/// not known stays as it is.
#[must_use]
pub fn fill_keys(text: &str, name: impl Fn(&str, &str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(begin) = rest.find('<') {
        let (before, from) = rest.split_at(begin);
        out.push_str(before);
        let word = from[1..].split_once('>').map(|(word, _)| word);
        let word = word.filter(|word| {
            !word.is_empty() && word.bytes().all(|letter| letter.is_ascii_alphabetic())
        });
        let Some(word) = word else {
            out.push('<');
            rest = &from[1..];
            continue;
        };
        let known = TEXT_KEYS
            .iter()
            .find(|(placeholder, _, _)| placeholder.eq_ignore_ascii_case(word));
        match known {
            Some((_, action, pad)) => out.push_str(&name(action, pad)),
            None => {
                log::warn!("no key is known for <{word}> in a text");
                out.push_str(&from[..word.len() + 2]);
            }
        }
        rest = &from[word.len() + 2..];
    }
    out.push_str(rest);
    out
}

fn is_icon(name: &str) -> bool {
    !name.is_empty() && name != "****" && name.len() <= 16
}

/// What an event asks to be read, if it does.
fn message(play: &Play, change: &PresentationChange) -> Option<Message> {
    let stepper = &play.stepper;
    let named = |text: i32| {
        u32::try_from(text)
            .ok()
            .and_then(|text| stepper.named_text(text))
    };
    let (message, what) = match change {
        PresentationChange::TutorialWindow { window } => (
            Message {
                title: "Tutorial".to_owned(),
                pages: lesson(play, *window),
                icon: None,
            },
            format!("the lesson {window}"),
        ),
        PresentationChange::MessageBox { strref, icon } => (
            Message {
                title: String::new(),
                pages: named(*strref).into_iter().collect(),
                icon: Some(icon.trim().to_ascii_lowercase()).filter(|icon| is_icon(icon)),
            },
            format!("the message {strref}"),
        ),
        PresentationChange::Datapad { item, text } => {
            // The item's name is not shown.
            let (_, description) =
                stepper.datapad_text(Some(*item), text.name_ref, text.description_ref);
            (
                Message {
                    title: String::new(),
                    pages: description.into_iter().collect(),
                    icon: None,
                },
                format!("the datapad {}", item.0),
            )
        }
        _ => return None,
    };
    if message.pages.is_empty() {
        log::warn!("{what} has no text");
        return None;
    }
    Some(message)
}

/// The texts of a lesson, as the game's table has them.
fn lesson(play: &Play, window: i32) -> Vec<String> {
    let table = play.audio.read("tutorial", ResourceType::TwoDa);
    let Some(table) = table
        .ok()
        .flatten()
        .and_then(|bytes| TwoDa::parse(&bytes).ok())
    else {
        return Vec::new();
    };
    let game = play.audio.manager.game().traits().tutorial;
    let Some(row) = tutorial_row(&table, window, &game) else {
        return Vec::new();
    };
    let texts = tutorial_strrefs(&table, row, &game).into_iter();
    texts
        .filter_map(|text| play.stepper.named_text(text))
        .collect()
}

/// Opens the windows, one after the other.
#[derive(Debug, Default)]
struct Windows {
    waiting: VecDeque<Message>,
    open: Option<NodeId>,
    game: u64,
}

/// Add the windows of the game that is being played.
pub fn spawn(tree: &mut Tree, root: NodeId) {
    let node = tree.add(
        root,
        plain().name("messages").fill().mouse(MouseFilter::Ignore),
    );
    tree.attach(node, Windows::default());
}

impl Behavior for Windows {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        if self.game != play.game {
            // What a game that is no longer played had to say does not matter to the next one.
            self.game = play.game;
            self.waiting.clear();
            if let Some(open) = self.open.take() {
                tree.free(open);
            }
        }
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        let new = play.events.iter().filter_map(|event| match event {
            CoreEvent::Presentation { change, .. } => message(play, change),
            _ => None,
        });
        self.waiting.extend(new);
        // A film that began with the same tick comes first.
        let is_free = self.open.is_none() && play.stepper.movie_current().is_none();
        if is_free && let Some(message) = self.waiting.pop_front() {
            if !tells(tree, Part::Window)
                && let Some(play) = tree.resource_mut::<Play>()
            {
                play.stepper.set_inventory_open(true);
                play.controller.release_all();
            }
            let window = tree.add(node, window(tree, node, &message));
            tree.open_modal(window, true);
            self.open = Some(window);
        }
        let is_telling = self.open.is_some() || !self.waiting.is_empty();
        // A page or a race that is being read holds the game for itself, and lets it go itself.
        if !is_telling
            && tells(tree, Part::Window)
            && ui::page(tree).is_none()
            && !crate::minigame::is_loading(tree)
            && let Some(play) = tree.resource_mut::<Play>()
        {
            play.stepper.set_inventory_open(false);
        }
        Telling::set(tree, Part::Window, is_telling);
    }
}

impl Windows {
    /// Close the one that is open. The next one opens by itself.
    fn close(&mut self, tree: &mut Tree) {
        if let Some(open) = self.open.take() {
            tree.close_popup(open);
            tree.free_later(open);
        }
    }
}

fn window(tree: &Tree, windows: NodeId, message: &Message) -> Element<Panel> {
    let is_pad = tree
        .resource::<Input>()
        .is_some_and(|input| input.last_used().is_pad());
    let name = |action: &str, pad: &str| match tree.resource::<Input>() {
        Some(input) if !is_pad => input.label(action),
        _ => pad.to_owned(),
    };
    let mut content = column().gap(12.0).min_width(WIDTH);
    if !message.title.is_empty() {
        content = content
            .child(
                label(&message.title)
                    .style("Heading")
                    .wrap(Wrap::WordSmart)
                    .name("title"),
            )
            .child(separator(Axis::X));
    }
    let pages = message.pages.iter().map(|page| {
        label(&fill_keys(page, name))
            .wrap(Wrap::WordSmart)
            .expand_x()
            .name("text")
    });
    let pages = column().gap(6.0).expand_x().children(pages);
    let most = tree.ui_size().y * 0.92 - AROUND;
    let pages = scroll_down().fit().max_height(most).expand_x().child(pages);
    let picture = icons::icon(tree, message.icon.as_deref(), PICTURE);
    content = match picture {
        Some(picture) => content.child(
            // A message's picture stands over its text, in the middle.
            column()
                .gap(SIZE)
                .expand_x()
                .child(picture.align_x(Align::Center))
                .child(pages),
        ),
        None => content.child(pages),
    };
    let content = content.child(
        button("Continue")
            .style("Primary")
            .press_tells(windows, |windows: &mut Windows, tree| windows.close(tree)),
    );
    panel()
        .style("Frame")
        .name("message")
        .child(content)
        .on(move |tree, _, _: &Canceled| {
            tree.tell_later(windows, |windows: &mut Windows, tree| windows.close(tree));
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_for_keys_are_replaced_and_others_stay() {
        let name = |action: &str, pad: &str| format!("[{action}/{pad}]");
        assert_eq!(
            fill_keys("Hold <ActionUp> now, a < b, <who> and <", name),
            "Hold [move_forward/L Stick up] now, a < b, <who> and <"
        );
        assert_eq!(fill_keys("nothing", name), "nothing");
    }
}

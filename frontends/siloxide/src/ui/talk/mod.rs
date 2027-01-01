// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations: who speaks, what they say, and what one can answer. The core decides which line is spoken, for how long,
//! and what an answer does.

mod carried;
pub mod console;
mod line;
mod spoken;
mod terminal;

use std::collections::BTreeSet;

use siloxide::prelude::*;

use self::carried::Carried;
use self::line::{Line, line};
use self::spoken::Reading;
use super::bay::Frame;
use super::choices::Choices;
use super::kit::u;
use super::with_play;
use crate::keys;
use crate::menu::pad::uses_pad;
use crate::play::Play;
use crate::sound::Spoken;

/// How much of what was said before is kept.
const HISTORY: usize = 200;
/// The panel appears in so many seconds.
const APPEARS: f32 = 0.16;

/// Something that was said, by the player if there is no name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Said {
    who: Option<String>,
    text: String,
}

/// What was heard in the conversation that goes on. A resource of the tree, so that it outlasts the panel, which goes while a
/// page is over it.
#[derive(Debug, Default)]
struct Memory {
    /// The panel that is there now.
    panel: Option<NodeId>,
    /// The game and the conversation of all this.
    serial: (u64, u64),
    /// The lines that were shown before.
    seen: BTreeSet<u64>,
    /// The screens of a computer that were answered, by their words and answers: each visit is a line of its own.
    screens: BTreeSet<String>,
    history: Vec<Said>,
}

/// Whether Escape puts something away in the conversation itself: what was said, or the rest of a text that is being typed.
#[must_use]
pub fn takes_escape(tree: &Tree) -> bool {
    let panel = tree.resource::<Memory>().and_then(|memory| memory.panel);
    let talk = panel.and_then(|panel| tree.behavior::<Talk>(panel));
    talk.is_some_and(|talk| talk.used_escape || talk.shows_history || talk.is_typing())
}

/// Listens to the keys while someone talks.
#[derive(Debug, Default)]
struct Talk {
    /// How long it has been there.
    age: f32,
    /// How long the lamps of a computer have been going. They go on from one line to the next.
    lit: f32,
    /// How long the answers have been there.
    waited: f32,
    node: Option<u64>,
    /// This line was shown before. Then no key can be meant for another one.
    is_known: bool,
    shows_history: bool,
    /// Escape has put something away in this frame.
    used_escape: bool,
    /// The first frame of the panel is over. A key that was pressed then has closed what was over the conversation.
    has_listened: bool,
    /// The text that appears letter by letter, how many letters it has, and how many are shown.
    typed_on: Option<NodeId>,
    letters: usize,
    typed: f32,
    speed: f32,
    /// The words of a voice that goes on under lines without any.
    carried: Carried,
}

impl Behavior for Talk {
    fn process(&mut self, tree: &mut Tree, own: NodeId, delta: f32) {
        self.appear(tree, own, delta);
        self.used_escape = false;
        if !super::moves_less(tree) {
            self.lit += delta;
        }
        let Some(line) = tree.resource::<Play>().and_then(line) else {
            return;
        };
        self.waited = if line.awaits_reply && !self.is_typing() {
            self.waited + delta
        } else {
            0.0
        };
        if self.node != Some(line.node) {
            self.begin(tree, &line);
        }
        self.carry(tree, &line);
        self.type_on(tree, delta);
        if !std::mem::replace(&mut self.has_listened, true) || crate::story::holds_keys(tree) {
            return;
        }
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        let pressed = |name: &str| input.actions.pressed(name);
        let number = (0..9).find(|place| pressed(&keys::reply(*place)));
        let (goes_on, aborts, asks) = (
            pressed("dialogue_continue"),
            pressed("skip_cutscene"),
            pressed("dialogue_history"),
        );
        let looks_back = input.wheel().y < 0.0;
        if asks && !line.is_terminal {
            self.shows_history = !self.shows_history;
        } else if aborts && self.shows_history {
            self.shows_history = false;
            self.used_escape = true;
        } else if looks_back && !line.is_terminal && !self.shows_history {
            self.shows_history = true;
        } else if self.is_typing() && (goes_on || aborts || number.is_some()) {
            self.used_escape = aborts;
            self.show_all(tree);
        } else if let Some(place) = number.filter(|_| !self.shows_history) {
            self.answer(tree, place);
        } else if goes_on {
            self.go_on(tree);
        }
    }
}

impl Talk {
    fn appear(&mut self, tree: &mut Tree, own: NodeId, delta: f32) {
        if self.age >= APPEARS {
            return;
        }
        self.age += delta;
        let share = (self.age / APPEARS).min(1.0);
        if let Some(control) = tree.control(own) {
            control.tint = Color::WHITE.with_alpha((share * 255.0) as u8);
        }
    }

    /// Another line is spoken.
    fn begin(&mut self, tree: &mut Tree, line: &Line) {
        self.node = Some(line.node);
        let serial = tree.resource::<Play>().map_or(0, |play| play.game);
        let serial = (serial, line.conversation);
        let screen = line.is_terminal.then(|| {
            let replies = line.replies.iter().map(|reply| reply.text.as_str());
            std::iter::once(line.text.as_str())
                .chain(replies)
                .collect::<Vec<_>>()
                .join("\n")
        });
        if let Some(memory) = tree.resource_mut::<Memory>() {
            if memory.serial != serial {
                (memory.serial, memory.history) = (serial, Vec::new());
                (memory.seen, memory.screens) = Default::default();
            }
            let is_new = memory.seen.insert(line.node);
            self.is_known = !is_new
                || screen
                    .as_ref()
                    .is_some_and(|screen| memory.screens.contains(screen));
            // A line that the panel has shown before a page covered it is not said a second time.
            if is_new && !line.text.is_empty() {
                remember(tree, Some(line.speaker.clone()), line.text.clone());
            }
        }
        let types = tree
            .resource::<Choices>()
            .is_none_or(|choices| choices.typewriter);
        self.letters = if line.is_terminal && types {
            line.text.chars().count()
        } else {
            0
        };
        self.typed = 0.0;
        self.speed = terminal::speed(self.letters, line.awaits_reply);
    }

    /// Follow the voice of an earlier line.
    fn carry(&mut self, tree: &mut Tree, line: &Line) {
        let spoken = tree
            .resource::<Spoken>()
            .and_then(|spoken| spoken.line.as_ref());
        let voice = spoken.and_then(|voice| Some((voice.node?.0, voice.position, voice.length)));
        let texts = (&*line.speaker, &*line.whole, &*line.text);
        if let Some((who, text)) = self.carried.update(voice, line.node, texts) {
            remember(tree, Some(who), text);
        }
    }

    fn is_typing(&self) -> bool {
        self.typed < self.letters as f32
    }

    fn type_on(&mut self, tree: &mut Tree, delta: f32) {
        if self.is_typing() {
            self.typed += self.speed * delta;
            self.show_typed(tree);
        }
    }

    fn show_all(&mut self, tree: &mut Tree) {
        self.typed = self.letters as f32;
        self.show_typed(tree);
    }

    fn show_typed(&self, tree: &mut Tree) {
        let shown = self.is_typing().then_some(self.typed as usize);
        if let Some(node) = self.typed_on
            && let Some(text) = tree.get_mut::<RichText>(node)
        {
            text.visible = shown;
        }
    }

    /// What the key to go on does, and a click on the panel.
    fn go_on(&mut self, tree: &mut Tree) {
        if self.shows_history {
            self.shows_history = false;
            return;
        }
        if self.is_typing() {
            self.show_all(tree);
            return;
        }
        let Some(line) = tree.resource::<Play>().and_then(line) else {
            return;
        };
        if line.can_skip && !line.awaits_reply {
            with_play(tree, |play| _ = play.stepper.skip_node());
        } else if line.replies.len() == 1 {
            self.answer(tree, 0);
        }
    }

    fn answer(&mut self, tree: &mut Tree, place: usize) {
        let shut = tree
            .resource::<Choices>()
            .map_or(0.0, |choices| choices.input_lock);
        let Some(line) = tree.resource::<Play>().and_then(line) else {
            return;
        };
        let is_shut = !self.is_known && self.waited < shut;
        if !line.awaits_reply || self.is_typing() || is_shut || self.waited <= 0.0 {
            return;
        }
        let Some(reply) = line.replies.get(place) else {
            return;
        };
        if line.is_terminal
            && let Some(memory) = tree.resource_mut::<Memory>()
        {
            let replies = line.replies.iter().map(|reply| reply.text.as_str());
            let words = std::iter::once(line.text.as_str()).chain(replies);
            memory.screens.insert(words.collect::<Vec<_>>().join("\n"));
        }
        if !reply.is_wordless {
            let tag = reply.tag.as_ref();
            let tag = tag.map_or_else(String::new, |tag| format!("[{}] ", tag.name));
            remember(tree, None, tag + &reply.text);
        }
        self.waited = 0.0;
        let sent = with_play(tree, |play| Some(play.stepper.select_reply(place as u32)));
        if let Some(Err(error)) = sent {
            log::warn!("the answer could not be given: {error:?}");
        }
    }
}

fn remember(tree: &mut Tree, who: Option<String>, text: String) {
    if let Some(memory) = tree.resource_mut::<Memory>() {
        if memory.history.len() == HISTORY {
            memory.history.remove(0);
        }
        memory.history.push(Said { who, text });
    }
}

/// The panel of a conversation.
pub fn panel() -> Element<Plain> {
    plain()
        .name("talk")
        .fill()
        .mouse(MouseFilter::Ignore)
        .then(|tree, talk| {
            tree.attach(talk, Talk::default());
            if tree.resource::<Memory>().is_none() {
                tree.insert_resource(Memory::default());
            }
            if let Some(memory) = tree.resource_mut::<Memory>() {
                memory.panel = Some(talk);
            }
            let watch = move |tree: &Tree| {
                let mut line = tree.resource::<Play>().and_then(line).unwrap_or_default();
                let own = tree.behavior::<Talk>(talk);
                if line.text.is_empty()
                    && let Some((who, text)) = own.and_then(|own| own.carried.shown())
                {
                    line.speaker.clone_from(who);
                    line.text.clone_from(text);
                }
                // The behaviour hears of a new line in the next frame.
                let is_new = own.is_some_and(|own| own.node != Some(line.node));
                let is_typing = line.is_terminal && (is_new || own.is_some_and(Talk::is_typing));
                (line, is_typing, Reading::of(tree), uses_pad(tree))
            };
            let shown = follow(watch, move |tree, (line, is_typing, reading, is_pad)| {
                if line.is_terminal {
                    Child::from(terminal::terminal(
                        talk,
                        line,
                        reading.window,
                        (*is_typing, *is_pad),
                        tree,
                    ))
                } else {
                    shown(talk, line, *reading, *is_pad).into()
                }
            });
            tree.add(talk, shown.fill().mouse(MouseFilter::Ignore));
        })
}

/// What is said at the lower edge, with the answers below it and the keys beside them. What was said before takes its place if that
/// is wanted.
fn shown(talk: NodeId, line: &Line, reading: Reading, is_pad: bool) -> Element<Follow> {
    let watch = move |tree: &Tree| {
        let talk = tree.behavior::<Talk>(talk)?;
        let memory = tree.resource::<Memory>()?;
        talk.shows_history.then(|| memory.history.clone())
    };
    let line = line.clone();
    follow(watch, move |_, said| {
        let shown = plain().mouse(MouseFilter::Ignore);
        let below = spoken::below();
        let frame = Frame::of(reading.window);
        let side = frame.left + frame.margin();
        let keys = spoken::keys(&line, is_pad, said.is_some()).at(
            side,
            reading.window.y - below - u(2.0),
            reading.window.x - 2.0 * side,
            u(2.0),
        );
        if let Some(said) = said {
            let record = spoken::beside(said, reading);
            return shown.child(record.fill()).child(keys);
        }
        let mut all = column().gap(u(0.6)).place(Place::Bottom, below);
        if !line.text.is_empty() {
            all = all.child(spoken::subtitle(talk, &line, reading));
        }
        if line.has_words && line.awaits_reply && !line.replies.is_empty() {
            all = all.child(spoken::answers(talk, &line, reading));
        }
        // What stands in a container cannot choose its place.
        let shown = shown.child(all);
        // A line without words can still show the rest of the voice before it.
        if line.has_words {
            shown.child(keys)
        } else {
            shown
        }
    })
}

/// The key that goes on or answers, and what it does.
fn hint(line: &Line, is_pad: bool) -> Option<(String, &'static str)> {
    let key = |pad: &str, own: &str| if is_pad { pad } else { own }.to_owned();
    match line.replies.len() {
        0 | 1 if line.awaits_reply => Some((key("A", "1"), "Answer")),
        count if line.awaits_reply => Some((key("A", &format!("1–{}", count.min(9))), "Choose")),
        _ if line.can_skip => Some((key("A", "Space"), "Skip")),
        _ => None,
    }
}

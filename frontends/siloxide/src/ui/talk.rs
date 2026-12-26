// SPDX-License-Identifier: GPL-3.0-or-later
//! Conversations: who speaks, what they say, and what one can answer. The core decides which line is spoken, for how long,
//! and what an answer does.

use cotoroid_frontend::stepper::{
    CONTINUE_REPLY, reply_display_text, spoken_line, subtitle_first_page,
};
use cotoroid_protocol::DialogueKind;
use siloxide::prelude::*;

use super::theme::CYAN;
use super::{hud, with_play};
use crate::keys;
use crate::play::Play;

/// For so long after the answers appeared none is taken, because a key that was meant to skip the line would pick one.
const SAFE_TIME: f32 = 0.35;
/// How much of what was said before is kept.
const HISTORY: usize = 200;

/// A line and its answers, as they are shown.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Line {
    is_terminal: bool,
    /// Bars above and below the picture leave less room.
    is_cinematic: bool,
    speaker: String,
    text: String,
    /// The answers, and whether each was given before.
    replies: Vec<(String, bool)>,
    awaits_reply: bool,
    can_skip: bool,
    node: u64,
}

/// What is said now, if it is a conversation that takes the screen.
fn line(play: &Play) -> Option<Line> {
    let stepper = &play.stepper;
    let view = stepper.dialogue()?;
    let texts = stepper.dialogue_text();
    let entry = texts.as_ref().and_then(|texts| texts.entry.clone());
    let mut answers = texts
        .map(|texts| texts.replies)
        .unwrap_or_default()
        .into_iter();
    let replies = view.replies.iter().map(|reply| {
        let resolved = answers.next().flatten();
        let text = if reply.text.is_empty() {
            CONTINUE_REPLY.to_owned()
        } else {
            reply_display_text(resolved, reply.text.strref)
        };
        (text, reply.exhausted)
    });
    let speaker = view
        .speaker
        .and_then(|id| stepper.character_sheet(id))
        .and_then(|sheet| sheet.name);
    Some(Line {
        is_terminal: view.kind == DialogueKind::Computer,
        is_cinematic: view.kind == DialogueKind::Cinematic,
        speaker: speaker.unwrap_or_default(),
        text: subtitle_first_page(&spoken_line(entry)),
        replies: replies.collect(),
        awaits_reply: stepper.dialogue_awaiting_reply(),
        can_skip: stepper.dialogue_can_skip(),
        node: view.node.0,
    })
}

/// Listens to the keys while someone talks, and remembers what was said.
#[derive(Debug, Default)]
struct Talk {
    /// How long the answers have been there.
    waited: f32,
    node: Option<u64>,
    /// Who said what.
    history: Vec<(String, String)>,
    shows_history: bool,
}

impl Behavior for Talk {
    fn process(&mut self, tree: &mut Tree, _: NodeId, delta: f32) {
        let Some(line) = tree.resource::<Play>().and_then(line) else {
            return;
        };
        self.waited = if line.awaits_reply {
            self.waited + delta
        } else {
            0.0
        };
        if self.node != Some(line.node) {
            self.node = Some(line.node);
            if !line.text.is_empty() {
                self.remember(line.speaker.clone(), line.text.clone());
            }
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
        if asks {
            self.shows_history = !self.shows_history;
        } else if let Some(place) = number {
            self.answer(tree, &line, place);
        } else if goes_on && line.awaits_reply && line.replies.len() == 1 {
            self.answer(tree, &line, 0);
        } else if (goes_on || aborts) && line.can_skip && !line.awaits_reply {
            with_play(tree, |play| _ = play.stepper.skip_node());
        }
    }
}

impl Talk {
    fn answer(&mut self, tree: &mut Tree, line: &Line, place: usize) {
        if !line.awaits_reply || self.waited < SAFE_TIME {
            return;
        }
        let Some((text, _)) = line.replies.get(place) else {
            return;
        };
        self.remember("You".to_owned(), text.clone());
        self.waited = 0.0;
        let sent = with_play(tree, |play| Some(play.stepper.select_reply(place as u32)));
        if let Some(Err(error)) = sent {
            log::warn!("the answer could not be given: {error:?}");
        }
    }

    fn remember(&mut self, who: String, text: String) {
        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push((who, text));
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
            tree.add(talk, history(talk));
            tree.add(
                talk,
                follow(
                    |tree| tree.resource::<Play>().and_then(line).unwrap_or_default(),
                    move |_, line| {
                        if line.is_terminal {
                            terminal(talk, line)
                        } else {
                            spoken(talk, line)
                        }
                    },
                )
                .fill()
                .mouse(MouseFilter::Ignore),
            );
        })
}

fn spoken(talk: NodeId, line: &Line) -> Element<Margin> {
    let mut words = column().gap(8.0);
    if !line.speaker.is_empty() {
        words = words.child(label(&line.speaker).uppercase().style("Section"));
    }
    if !line.text.is_empty() {
        words = words.child(
            label(&line.text)
                .wrap(Wrap::WordSmart)
                .style("Spoken")
                .name("line")
                .expand_x(),
        );
    }
    if !line.replies.is_empty() {
        words = words.child(separator(Axis::X)).child(replies(talk, line));
    }
    words = words.child(label(&hint(line)).style("Faint"));
    let above = if line.is_cinematic { hud::BAR } else { 0.0 } * super::theme::HEIGHT + 10.0;
    margin(above).fill().mouse(MouseFilter::Ignore).child(
        siloxide::ui::panel()
            .style("Frame")
            .min_width(875.0)
            .max_width(875.0)
            .align_x(Align::Center)
            .align_y(Align::End)
            .child(words),
    )
}

/// The screen of a computer, which is talked to in the same way.
fn terminal(talk: NodeId, line: &Line) -> Element<Margin> {
    let words = column()
        .gap(14.0)
        .child(
            label(&line.text)
                .wrap(Wrap::WordSmart)
                .style("Mono")
                .name("line")
                .expand_x(),
        )
        .child(separator(Axis::X))
        .child(replies(talk, line))
        .child(label(&hint(line)).style("Faint"));
    margin(0.0)
        .fill()
        .child(super::modal("Terminal", 980.0, words))
}

fn replies(talk: NodeId, line: &Line) -> Element<Column> {
    let is_ready = line.awaits_reply;
    column().gap(3.0).children(
        line.replies
            .iter()
            .enumerate()
            .map(|(place, (text, is_spent))| {
                let row = button(&format!("{}   {text}", place + 1))
                    .style("Row")
                    .name(&format!("reply {}", place + 1))
                    .wrap(Wrap::WordSmart)
                    .text_align(Align::Start)
                    .expand_x()
                    .disabled(!is_ready)
                    .press_tells(talk, move |talk: &mut Talk, tree| {
                        if let Some(line) = tree.resource::<Play>().and_then(self::line) {
                            talk.answer(tree, &line, place);
                        }
                    });
                if *is_spent {
                    row.tint(Color::WHITE.with_alpha(140))
                } else {
                    row
                }
            }),
    )
}

fn hint(line: &Line) -> String {
    let mut parts = Vec::new();
    if line.awaits_reply {
        parts.push("1–9 or click: answer");
    } else if line.can_skip {
        parts.push("Space: skip line");
    }
    parts.push("H: history");
    parts.join(" · ")
}

/// What was said before.
fn history(talk: NodeId) -> Element<Follow> {
    let watch = move |tree: &Tree| {
        let talk = tree.behavior::<Talk>(talk)?;
        talk.shows_history.then(|| talk.history.clone())
    };
    follow(watch, |_, said| {
        let Some(said) = said else {
            return Child::from(plain().untouchable());
        };
        let lines = said.iter().flat_map(|(who, text)| {
            let who = label(who).uppercase().style("Caption").tint(CYAN);
            [who, label(text).wrap(Wrap::WordSmart).expand_x()]
        });
        siloxide::ui::panel()
            .style("Card")
            .name("history")
            .min_size(875.0, 330.0)
            .child(
                scroll_down()
                    .expand()
                    .child(column().gap(4.0).expand_x().children(lines)),
            )
            .into()
    })
    .place(Place::Top, 110.0)
}

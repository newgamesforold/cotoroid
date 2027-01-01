// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone calls out in passing, or says in a conversation of one line, beside the party (`bark_bubble.gd`): one line
//! at a time. A call stays for as long as it takes to read or to hear it, a conversation's line while the conversation runs.

use cotoroid_frontend::stepper::{Stepper, spoken_line, subtitle_first_page};
use cotoroid_protocol::{CoreEvent, DialogueKind, EntityId, PresentationChange};
use siloxide::prelude::*;

use super::place::Room;
use super::{BAR, name_at};
use crate::play::Play;
use crate::sound::Spoken;
use crate::ui::bay::{Put, Spot, around};
use crate::ui::theme::SIZE;
use crate::ui::{Shown, shown};

/// It stays for this long, and longer for each letter.
const SECONDS: (f32, f32) = (1.0, 0.11);
/// It is gone when the leader is this far from who said it, in metres.
const REACH: f32 = 6.0;
const WIDE: f32 = 22.0 * SIZE;

/// A line that is called out. A resource of the tree.
#[derive(Debug, Clone, Default)]
pub struct Bark {
    line: Option<Line>,
    /// The node of the one-line conversation that was taken up already.
    node: Option<u64>,
    /// The game and the area of all this: speakers and nodes of another mean nothing.
    serial: (u64, u64),
}

#[derive(Debug, Clone, PartialEq)]
struct Line {
    speaker: Option<EntityId>,
    who: Option<String>,
    text: String,
    left: f32,
    /// Of a one-line conversation.
    is_talk: bool,
    /// That conversation is still running.
    is_held: bool,
}

/// Listen to what is said, and forget it after a while.
pub fn update(tree: &mut Tree, delta: f32) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let stepper = &play.stepper;
    let serial = (play.game, stepper.module_serial());
    let mut bark = tree.resource::<Bark>().cloned().unwrap_or_default();
    if bark.serial != serial {
        bark = Bark {
            serial,
            ..Bark::default()
        };
    }
    let called = play.events.iter().rev().find_map(|event| match event {
        CoreEvent::Presentation {
            change: PresentationChange::Bark { entity, strref },
            ..
        } => {
            let text = u32::try_from(*strref).ok();
            let text = text.and_then(|text| stepper.named_text(text))?;
            Some(line(stepper, Some(*entity), text, false))
        }
        _ => None,
    });
    bark.line = called.or(bark.line);
    follow_talk(stepper, &mut bark);
    // Behind a page it waits to be read.
    let delta = if is_seen(shown(tree)) { delta } else { 0.0 };
    let spoken = tree.resource::<Spoken>().and_then(|all| all.bark.as_ref());
    bark.line = bark.line.and_then(|mut line| {
        line.left -= delta;
        // A call stays as long as its voice runs.
        if let Some((who, voice)) = spoken
            && !line.is_talk
            && line.speaker == Some(*who)
        {
            line.left = line.left.max((voice.length - voice.position) as f32);
        }
        if line.is_held {
            return Some(line);
        }
        let speaker = line.speaker.and_then(|id| stepper.index_of(id));
        let near = speaker
            .zip(play.focus())
            .is_none_or(|(one, other)| play.position(one).distance(play.position(other)) < REACH);
        (line.left > 0.0 && near).then_some(line)
    });
    tree.insert_resource(bark);
}

/// A conversation of one line has no screen of its own, so its line is shown here.
fn follow_talk(stepper: &Stepper, bark: &mut Bark) {
    let view = stepper.dialogue();
    let Some(view) = view.filter(|view| view.kind == DialogueKind::Bark) else {
        bark.node = None;
        // A conversation with a screen takes the line's place.
        if view.is_some() {
            bark.line.take_if(|line| line.is_talk);
        }
        if let Some(line) = &mut bark.line {
            line.is_held = false;
        }
        return;
    };
    if bark.node.replace(view.node.0) == Some(view.node.0) {
        return;
    }
    let entry = stepper.dialogue_text().and_then(|texts| texts.entry);
    let text = subtitle_first_page(&spoken_line(entry));
    // A node without words leaves what shows.
    if !text.trim().is_empty() {
        bark.line = Some(line(stepper, view.speaker, text, true));
    }
}

fn line(stepper: &Stepper, speaker: Option<EntityId>, text: String, is_talk: bool) -> Line {
    let index = speaker.and_then(|id| stepper.index_of(id));
    Line {
        speaker,
        who: index.and_then(|index| name_at(stepper, index)),
        left: seconds(&text),
        text,
        is_talk,
        is_held: is_talk,
    }
}

fn seconds(text: &str) -> f32 {
    SECONDS.0 + SECONDS.1 * text.chars().count() as f32
}

/// Whether the line can be seen with this on the screen: in play, and over a conversation or a scene.
fn is_seen(shown: Shown) -> bool {
    matches!(shown, Shown::World | Shown::Talk)
}

pub fn bubble() -> Element<Follow> {
    follow(
        |tree| {
            let now = shown(tree);
            let line = tree.resource::<Bark>()?.line.as_ref();
            let line = line.filter(|_| is_seen(now))?;
            let room = Room::of(tree.ui_size());
            Some((
                line.who.clone(),
                line.text.clone(),
                room,
                now == Shown::Talk,
            ))
        },
        |_, line| {
            let Some((who, text, room, is_talk)) = line else {
                return Child::from(plain().untouchable());
            };
            let mut words = column().gap(2.0);
            if let Some(who) = who {
                words = words.child(label(who).style("Subheading"));
            }
            let words = words.child(
                label(text)
                    .wrap(Wrap::WordSmart)
                    .min_width(WIDE - SIZE * 2.0),
            );
            let bubble = panel()
                .style("Chip")
                .name("bark")
                .untouchable()
                .align_x(Align::Start)
                .max_width(WIDE)
                .child(words);
            // Over the party and what works on them. A conversation has its words there, so it goes to the top.
            let party = room.over_party();
            let is_talk = *is_talk;
            let spot = Spot::straight(move |frame| {
                let below = party.place(frame.window);
                let (top, bottom) = if is_talk {
                    (frame.window.y * BAR + SIZE * 0.4, frame.window.y)
                } else {
                    (0.0, below.min.y - SIZE * 0.4)
                };
                Rect {
                    min: Vec2::new(below.min.x, top),
                    max: Vec2::new(below.min.x + WIDE, bottom),
                }
            });
            let whole = column().untouchable();
            let whole = if is_talk {
                whole.child(bubble).child(spacer())
            } else {
                whole.child(spacer()).child(bubble)
            };
            around().put(&spot, whole).into()
        },
    )
    .untouchable()
}

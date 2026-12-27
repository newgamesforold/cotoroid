// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone calls out in passing, beside the party (`bark_bubble.gd`): one line at a time, for as long as it takes to
//! read or to hear it.

use cotoroid_protocol::{CoreEvent, EntityId, PresentationChange};
use siloxide::prelude::*;

use super::fight::Fight;
use super::name_at;
use crate::play::Play;
use crate::ui::theme::SIZE;

/// It stays for this long, and longer for each letter.
const SECONDS: (f32, f32) = (1.0, 0.11);
/// It is gone when the leader is this far from who said it, in metres.
const REACH: f32 = 6.0;
const WIDE: f32 = 22.0 * SIZE;

/// A line that is called out. A resource of the tree.
#[derive(Debug, Clone, Default)]
pub struct Bark {
    line: Option<Line>,
}

#[derive(Debug, Clone, PartialEq)]
struct Line {
    speaker: Option<EntityId>,
    who: Option<String>,
    text: String,
    left: f32,
}

/// Listen to what is said, and forget it after a while.
pub fn update(tree: &mut Tree, delta: f32) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let stepper = &play.stepper;
    let said = play.events.iter().rev().find_map(|event| match event {
        CoreEvent::Presentation {
            change: PresentationChange::Bark { entity, strref },
            ..
        } => {
            let text = u32::try_from(*strref).ok();
            let text = text.and_then(|text| stepper.named_text(text))?;
            let index = stepper.index_of(*entity);
            Some(Line {
                speaker: Some(*entity),
                who: index.and_then(|index| name_at(stepper, index)),
                left: seconds(&text),
                text,
            })
        }
        _ => None,
    });
    let now = tree.resource::<Bark>().and_then(|bark| bark.line.clone());
    let line = said.or(now).map(|line| Line {
        left: line.left - delta,
        ..line
    });
    let line = line.filter(|line| {
        let speaker = line.speaker.and_then(|id| stepper.index_of(id));
        let near = speaker
            .zip(play.focus())
            .is_none_or(|(one, other)| play.position(one).distance(play.position(other)) < REACH);
        line.left > 0.0 && near
    });
    tree.insert_resource(Bark { line });
}

fn seconds(text: &str) -> f32 {
    SECONDS.0 + SECONDS.1 * text.chars().count() as f32
}

pub fn bubble() -> Element<Follow> {
    follow(
        |tree| {
            let is_played = tree
                .resource::<Fight>()
                .is_some_and(|fight| fight.is_played);
            let line = tree.resource::<Bark>()?.line.as_ref();
            line.filter(|_| is_played)
                .map(|line| (line.who.clone(), line.text.clone()))
        },
        |_, line| {
            let Some((who, text)) = line else {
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
            panel()
                .style("Chip")
                .name("bark")
                .untouchable()
                .max_width(WIDE)
                .child(words)
                .into()
        },
    )
    .untouchable()
}

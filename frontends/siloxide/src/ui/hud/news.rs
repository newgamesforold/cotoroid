// SPDX-License-Identifier: GPL-3.0-or-later
//! What the party has got or lost, for a few seconds (`item_notices.gd`), and what else the player is told in passing.

use std::collections::VecDeque;

use cotoroid_frontend::stepper::ItemNoticeKind;
use siloxide::prelude::*;

use super::fight::Fight;
use crate::ui::kit::{Ink, u};
use crate::ui::theme::COLORS;
use crate::ui::{Shown, shown, with_play};

/// How long each line stays, the last part of which it fades.
const SECONDS: f32 = 4.0;
const FADE: f32 = 0.6;
/// How many letters are read in a second: a long line stays longer.
const READ: f32 = 14.0;
const MOST: usize = 4;
/// How far the lines go down when the display closes in, in units.
const CLOSED: f32 = 5.0;

#[derive(Debug, Clone, PartialEq)]
struct Line {
    number: u64,
    text: String,
    color: Color,
    left: f32,
}

/// The lines that are shown, and those that wait. A resource of the tree.
#[derive(Debug, Default)]
pub struct News {
    lines: VecDeque<Line>,
    count: u64,
}

impl News {
    fn add(&mut self, text: &str, color: Color) {
        self.count += 1;
        self.lines.push_back(Line {
            number: self.count,
            text: text.to_owned(),
            color,
            left: SECONDS.max(text.chars().count() as f32 / READ) + FADE,
        });
        while self.lines.len() > MOST {
            self.lines.pop_front();
        }
    }

    fn pass_time(&mut self, delta: f32) {
        for line in &mut self.lines {
            line.left -= delta;
        }
        self.lines.retain(|line| line.left > 0.0);
    }
}

/// What is lost has another colour, and a word for it.
fn color_of(kind: ItemNoticeKind) -> Color {
    match kind {
        ItemNoticeKind::Lost
        | ItemNoticeKind::LostMany
        | ItemNoticeKind::CreditsLost
        | ItemNoticeKind::InfluenceLost
        | ItemNoticeKind::BonusForcePointsLost => COLORS.worse,
        _ => COLORS.text,
    }
}

/// Tell the player something in passing.
pub fn tell(tree: &mut Tree, text: &str) {
    if let Some(news) = tree.resource_mut::<News>() {
        news.add(text, COLORS.text);
    }
}

/// Hear what is new. While a page covers the world it waits.
pub fn update(tree: &mut Tree, delta: f32) {
    if shown(tree) != Shown::World {
        return;
    }
    let (items, others) = with_play(tree, |play| {
        let items: Vec<_> = play
            .stepper
            .take_item_notices()
            .iter()
            .map(|notice| (notice.line(), color_of(notice.kind)))
            .collect();
        let mut others: Vec<String> = play.failure.take().into_iter().collect();
        others.extend(Some(std::mem::take(&mut play.content_note)).filter(|note| !note.is_empty()));
        (items, others)
    });
    let Some(news) = tree.resource_mut::<News>() else {
        return;
    };
    for (text, color) in items {
        news.add(&text, color);
    }
    for text in others {
        news.add(&text, COLORS.text);
    }
    news.pass_time(delta);
}

pub fn lines() -> Element<Follow> {
    follow(
        |tree| {
            let is_world = shown(tree) == Shown::World;
            let news = tree.resource::<News>().filter(|_| is_world);
            let lines = news.map(|news| news.lines.iter());
            let lines = lines.into_iter().flatten();
            lines
                .map(|line| (line.number, line.text.clone(), line.color))
                .collect::<Vec<_>>()
        },
        |tree, lines| {
            let most = tree.ui_size().x * 0.6;
            let chips = lines.iter().map(|(number, text, color)| {
                let mut words = label(text).style("Strong").ink(*color).name("news");
                if text.chars().count() as f32 * 9.0 > most {
                    words = words.wrap(Wrap::WordSmart).min_width(most);
                }
                panel()
                    .style("Chip")
                    .untouchable()
                    .align_x(Align::Center)
                    .behavior(Fading(*number))
                    .child(words)
            });
            column().gap(4.0).children(chips.collect::<Vec<_>>())
        },
    )
    .untouchable()
}

/// Lets a line fade at its end.
#[derive(Debug)]
struct Fading(u64);

impl Behavior for Fading {
    fn process(&mut self, tree: &mut Tree, node: NodeId, _: f32) {
        let news = tree.resource::<News>();
        let line = news.and_then(|news| news.lines.iter().find(|line| line.number == self.0));
        let share = line.map_or(0.0, |line| (line.left / FADE).clamp(0.0, 1.0));
        let tint = Color::WHITE.with_alpha((share * 255.0) as u8);
        // Below what the display shows at the top while the game stands still.
        let closed = tree.resource::<Fight>().map_or(0.0, |fight| fight.closed);
        tree.shift(node, Vec2::Y * u(CLOSED * closed), tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_lines_are_kept_and_they_go() {
        let mut news = News::default();
        for text in ["a", "b", "c", "d", "e"] {
            news.add(text, COLORS.text);
        }
        assert_eq!(news.lines.len(), MOST);
        assert_eq!(news.lines[0].text, "b");
        news.pass_time(SECONDS);
        assert_eq!(news.lines.len(), MOST);
        news.pass_time(FADE);
        assert!(news.lines.is_empty());
        news.add(&"long ".repeat(28), COLORS.text);
        news.pass_time(SECONDS * 2.0);
        assert_eq!(news.lines.len(), 1);
        assert_eq!(color_of(ItemNoticeKind::CreditsLost), COLORS.worse);
    }
}

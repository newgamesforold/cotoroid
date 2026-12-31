// SPDX-License-Identifier: GPL-3.0-or-later
//! Whom the player looks at, at the top: their health, and how an attack on them would go.

use cotoroid_frontend::stepper::{PreviewRow, TermRow};
use siloxide::canvas::{Outline, Sides, Turn};
use siloxide::prelude::*;

use super::fight::{Fight, Odds, Target};
use super::place::Room;
use super::slots::hint_text;
use super::strip::capital;
use crate::ui::kit::{self, Ink, u};
use crate::ui::theme::{COLORS, THIN};

/// How far the lower edge rises in the middle.
const RISE: f32 = 0.75;

/// What the panel shows: whom, how an attack would go, the key for more about that, and how much room there is.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    target: Target,
    odds: Odds,
    key: String,
    wide: f32,
    /// Whether the chance and the damage each need a line.
    is_tight: bool,
}

pub fn panel_of() -> Element<Follow> {
    follow(watch, |_, shown| match shown {
        Some(shown) => build(shown).into(),
        None => Child::from(plain().untouchable()),
    })
    .on::<MouseEntered>(|tree, _, _| ask(tree, true))
    .on::<MouseExited>(|tree, _, _| ask(tree, false))
}

/// While the mouse is on it, the sum behind the chance is shown.
fn ask(tree: &mut Tree, is_asked: bool) {
    if let Some(fight) = tree.resource_mut::<Fight>() {
        fight.is_asked = is_asked;
    }
}

fn watch(tree: &Tree) -> Option<Shown> {
    let fight = tree
        .resource::<Fight>()
        .filter(|fight| fight.presence > 0.0)?;
    let target = fight.target.clone()?;
    let odds = if target.is_enemy {
        fight.odds.clone()
    } else {
        Odds::default()
    };
    let room = Room::of(tree.ui_size());
    Some(Shown {
        target,
        odds,
        key: hint_text(tree, "show_hit_terms"),
        wide: room.target(),
        is_tight: room.is_tight,
    })
}

/// It hangs from the upper edge of the window, and its lower edge follows a large circle.
fn hanging(place: Rect, _: Vec2) -> Outline {
    let Rect { min, max } = place;
    let (corner, rise) = (u(1.3), u(RISE));
    let half = place.size().x / 2.0 - corner * 1.5;
    let radius = (half * half + rise * rise) / (2.0 * rise);
    Outline::new(Vec2::new(min.x, min.y - THIN * 2.0))
        .line_to(Vec2::new(max.x, min.y - THIN * 2.0))
        .corner(max, corner)
        .line_to(Vec2::new(max.x - corner * 1.5, max.y))
        .arc_to(
            Vec2::new(min.x + corner * 1.5, max.y),
            radius,
            Turn::Counterclockwise,
        )
        .corner(Vec2::new(min.x, max.y), corner)
}

fn build(shown: &Shown) -> Element<Panel> {
    let (target, odds) = (&shown.target, &shown.odds);
    let name = label(&target.name).name("target").style("Item").ellipsis();
    let mut head = row().gap(u(0.6)).child(name.expand_x());
    if let Some([now, most]) = target.health {
        let text = format!("{now} of {most}");
        head = head.child(label(&text).style("HudName").align_y(Align::Center));
    }
    let mut words = column().gap(u(0.1)).expand_x().child(head);
    if let Some([now, most]) = target.health {
        let share = kit::share(now, most);
        let bar = plain().min_height(u(1.35)).expand_x().untouchable();
        words = words.child(bar.draw(move |_, _, painter| {
            let thick = u(0.52);
            let mut place = painter.rect().inset(thick / 2.0);
            place.max.y = place.min.y + u(0.75);
            kit::arch(painter.canvas, place, share, thick, COLORS.track_hud);
        }));
    }
    if let Some(preview) = &odds.preview {
        let view = &preview.view;
        let figure = |text: String| label(&text).style("Name").align_y(Align::Center);
        let word = |text: &str| label(text).style("HudSmall").align_y(Align::Center);
        let chance = row()
            .gap(u(0.45))
            .name("odds")
            .child(figure(format!("{}%", view.hit_percent)))
            .child(word("to hit"));
        let damage = |line: Element<Row>| {
            line.child(figure(format!("{}–{}", view.damage.min, view.damage.max)))
                .child(word(&format!("damage{}", times(view.attacks))))
        };
        let ask = |line: Element<Row>| {
            let line = line.child(spacer());
            if shown.key.is_empty() {
                line
            } else {
                line.child(kit::key_hint(&shown.key, "Why"))
            }
        };
        if shown.is_tight {
            words = words.child(ask(chance));
            words = words.child(damage(row().gap(u(0.45))));
        } else {
            let apart = plain().min_width(u(0.5)).untouchable();
            words = words.child(ask(damage(chance.child(apart))));
        }
    } else if !odds.refusal.is_empty() {
        let text = format!("Cannot attack: {}", odds.refusal);
        words = words.child(label(&text).name("odds").style("HudOdds").ink(COLORS.worse));
    }
    if !odds.hint.is_empty() {
        let color = if odds.is_wasted {
            COLORS.worse
        } else {
            COLORS.text
        };
        words = words.child(
            label(&odds.hint)
                .name("hint")
                .style("HudName")
                .wrap(Wrap::WordSmart)
                .ink(color),
        );
    }
    let pad = Sides {
        left: u(1.3),
        top: u(0.5),
        right: u(1.3),
        bottom: u(RISE + 0.45),
    };
    let around = margin(0.0).with(|margin| margin.0 = pad).untouchable();
    panel()
        .style("HudSheet")
        .shape(hanging)
        .mouse(MouseFilter::Stop)
        .min_width(shown.wide)
        .max_width(shown.wide)
        .child(around.child(words))
}

/// How often an attack is made in a round, after its damage.
fn times(count: u32) -> String {
    match count {
        0 | 1 => String::new(),
        2 => ", twice".to_owned(),
        _ => format!(", {count} times"),
    }
}

/// What it takes to hit, in words.
#[must_use]
pub fn needed(preview: &PreviewRow) -> String {
    let view = &preview.view;
    if view.assured {
        return "Every hit lands.".to_owned();
    }
    if view.deflected {
        return "The attack is deflected.".to_owned();
    }
    let mut text = match view.needed_roll {
        ..=2 => "Any roll but a 1 hits.".to_owned(),
        20.. => "Only a roll of 20 hits.".to_owned(),
        roll => format!("A roll of {roll} or more hits."),
    };
    if view.miss_percent > 0 {
        text += &format!(" {}% of hits still miss.", view.miss_percent);
    }
    text
}

/// How often a hit does more, as the sentence after that.
#[must_use]
pub fn critical(preview: &PreviewRow) -> String {
    match preview.view.critical_percent {
        0 => String::new(),
        percent => format!(" {percent}% are critical."),
    }
}

/// The sum of the terms of a kind.
#[must_use]
pub fn sum(preview: &PreviewRow, kind: &str) -> i32 {
    let own = preview.terms.iter().filter(|term| term.kind == kind);
    own.map(|term| term.value).sum()
}

/// What the chance is made of: what, how much, and whether it is the sum of those below it.
pub fn terms(preview: &PreviewRow) -> Vec<(String, String, bool)> {
    const PARTS: [(&str, &str); 4] = [
        ("attack", "Your attack"),
        ("defence", "Their defence"),
        ("deflection", "Their deflection roll"),
        ("miss", "Miss chance"),
    ];
    let mut lines = Vec::new();
    for (kind, title) in PARTS {
        let own: Vec<&TermRow> = preview
            .terms
            .iter()
            .filter(|one| one.kind == kind)
            .collect();
        if own.is_empty() {
            continue;
        }
        let sum: i32 = own.iter().map(|term| term.value).sum();
        let unit = if kind == "miss" { "%" } else { "" };
        lines.push((title.to_owned(), format!("{sum:+}{unit}"), true));
        let own = own.iter().filter(|term| term.value != 0);
        lines.extend(own.map(|term| {
            let value = format!("{:+}{unit}", term.value);
            (capital(&term.source), value, false)
        }));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_protocol::{AttackPreviewView, DamageRange, EntityId};

    #[test]
    fn the_chance_is_told_in_words_and_as_a_sum() {
        let damage = DamageRange { min: 6, max: 14 };
        let view = AttackPreviewView {
            actor: EntityId::new(1, 0),
            target: EntityId::new(2, 0),
            mode: None,
            ranged: false,
            hit_percent: 78,
            attack_bonus: 5,
            defence: 10,
            needed_roll: 5,
            miss_percent: 0,
            assured: false,
            deflected: false,
            damage,
            threat_from: 20,
            critical_multiplier: 2,
            critical_damage: damage,
            critical_percent: 0,
            attacks: 1,
            terms: Vec::new(),
        };
        let term = |kind, source: &str, value| TermRow {
            kind,
            source: source.to_owned(),
            value,
        };
        let mut preview = PreviewRow {
            view,
            terms: vec![
                term("attack", "Base attack", 3),
                term("attack", "Strength", 2),
                term("attack", "Nothing", 0),
                term("defence", "Base", 10),
            ],
        };
        assert_eq!(needed(&preview), "A roll of 5 or more hits.");
        preview.view.needed_roll = 1;
        preview.view.critical_percent = 10;
        assert_eq!(needed(&preview), "Any roll but a 1 hits.");
        assert_eq!(critical(&preview), " 10% are critical.");
        assert_eq!(times(1), "");
        assert_eq!(times(2), ", twice");
        assert_eq!(times(3), ", 3 times");
        assert_eq!(sum(&preview, "attack"), 5);
        let lines = terms(&preview).into_iter();
        let lines: Vec<_> = lines
            .map(|(what, sum, _)| format!("{what} {sum}"))
            .collect();
        assert_eq!(
            lines,
            [
                "Your attack +5",
                "Base attack +3",
                "Strength +2",
                "Their defence +10",
                "Base +10"
            ]
        );
    }
}

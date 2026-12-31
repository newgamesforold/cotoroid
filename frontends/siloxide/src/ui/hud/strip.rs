// SPDX-License-Identifier: GPL-3.0-or-later
//! What the leader does and will do, above the bar: the round as a ring, the present action and the orders after it.

use std::f32::consts::{FRAC_PI_2, TAU};

use cotoroid_frontend::stepper::ActionRow;
use siloxide::prelude::*;

use super::fight::{Fight, clear_order};
use super::{icon_of, line_of, plan};
use crate::play::Play;
use crate::ui::kit::Ink;
use crate::ui::theme::{COLORS, SIZE};
use crate::ui::{icons, kit};

const NOW: f32 = 3.4 * SIZE;
const NEXT: f32 = 2.6 * SIZE;

/// An action as a disc shows it.
#[derive(Debug, Clone, PartialEq)]
struct Disc {
    number: usize,
    icon: Option<String>,
    line: String,
    action: ActionRow,
    is_order: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Strip {
    discs: Vec<Disc>,
    then: Option<Disc>,
    room: usize,
    failures: Vec<String>,
}

pub fn strip() -> Element<Follow> {
    follow(watch, |tree, strip| match strip {
        Some(strip) => build(tree, strip).into(),
        None => Child::from(plain().untouchable()),
    })
}

fn watch(tree: &Tree) -> Option<Strip> {
    let (fight, play) = (tree.resource::<Fight>()?, tree.resource::<Play>()?);
    if fight.presence <= 0.0 {
        return None;
    }
    let disc = |number, action: &ActionRow, is_order| Disc {
        number,
        icon: icon_of(&play.stepper, action),
        line: line_of(play, action),
        action: *action,
        is_order,
    };
    let sequence = &fight.sequence;
    let steps = sequence.steps.iter();
    let orders = sequence.steps.iter().filter(|step| step.is_order).count();
    Some(Strip {
        discs: steps
            .map(|step| disc(step.number, &step.action, step.is_order))
            .collect(),
        then: sequence.then.as_ref().map(|then| disc(0, then, false)),
        room: plan::MOST.saturating_sub(orders),
        failures: fight
            .failures
            .iter()
            .map(|failure| failure.reason.clone())
            .collect(),
    })
}

fn build(tree: &Tree, strip: &Strip) -> Element<Row> {
    let mut line = row().gap(SIZE * 0.4).align_x(Align::Center);
    line = line.child(round());
    let has_now = strip.discs.first().is_some_and(|disc| disc.number == 1);
    if !has_now {
        let idle = plain()
            .min_size(NOW, NOW)
            .align_y(Align::Center)
            .untouchable();
        line = line.child(idle.draw(|_, _, painter| {
            let room = painter.rect();
            let middle = room.center();
            painter.canvas.fill_circle(middle, NOW / 2.0, COLORS.cell);
            painter
                .canvas
                .stroke_circle(middle, NOW / 2.0 - 1.0, 1.0, COLORS.line);
            let style = kit::letters(painter, "HudSmall");
            painter.text_in(room, "Idle", style, Align::Center);
        }));
    }
    for disc in &strip.discs {
        if disc.number > 1 {
            line = line.child(label(">").style("Faint").align_y(Align::Center));
        }
        line = line.child(disc_of(tree, disc));
    }
    for _ in 0..strip.room {
        let empty = plain()
            .min_size(NEXT, NEXT)
            .align_y(Align::Center)
            .untouchable();
        line = line.child(empty.draw(|_, _, painter| {
            let middle = painter.rect().center();
            let color = COLORS.label.with_alpha(110);
            painter
                .canvas
                .stroke_circle(middle, NEXT / 2.0 - 1.0, 1.0, color);
        }));
    }
    if let Some(then) = &strip.then {
        let words = label("Then").style("HudSmall");
        line = line
            .child(words.align_y(Align::Center))
            .child(disc_of(tree, then));
    }
    for reason in &strip.failures {
        let words = label(&format!("x {reason}"))
            .style("HudName")
            .ink(COLORS.worse);
        let chip = panel().style("Chip").untouchable().child(words);
        line = line.child(chip.align_y(Align::Center));
    }
    line
}

/// How much of the round has passed, as a ring.
fn round() -> Element<Plain> {
    plain()
        .min_size(NEXT, NEXT)
        .align_y(Align::Center)
        .untouchable()
        .draw(|tree, _, painter| {
            painter.redraw_in(0.0);
            let (middle, far) = (painter.rect().center(), NEXT / 2.0 - 2.0);
            painter.canvas.stroke_circle(middle, far, 2.0, COLORS.line);
            let leader = tree
                .resource::<Fight>()
                .and_then(|fight| fight.leader.as_ref());
            let share = leader.and_then(|row| {
                let round = row.round?;
                let whole = round.end.saturating_sub(round.start) + 1;
                Some(row.tick.saturating_sub(round.start) as f32 / whole as f32)
            });
            if let Some(share) = share {
                let from = -FRAC_PI_2;
                let to = from + share.clamp(0.0, 1.0) * TAU;
                painter.canvas.arc(middle, far, from, to, 3.0, COLORS.label);
            }
        })
}

fn disc_of(tree: &Tree, disc: &Disc) -> Element<ButtonBox> {
    let side = if disc.number == 1 { NOW } else { NEXT };
    let color = match disc.number {
        0 => COLORS.label,
        1 => COLORS.highlight,
        _ => COLORS.label,
    };
    let picture = icons::icon(tree, disc.icon.as_deref(), side * 0.62);
    let letter = disc.line.chars().next().filter(|_| picture.is_none());
    let letter = letter.map(String::from).unwrap_or_default();
    let (number, is_order) = (disc.number, disc.is_order);
    let mut content = center().min_size(side, side).untouchable();
    if let Some(picture) = picture {
        content = content.child(picture);
    }
    let tip = if is_order {
        format!("{} (click to take back)", disc.line)
    } else {
        disc.line.clone()
    };
    let action = disc.action;
    button_box(content)
        .style("Bare")
        .focus(FocusMode::None)
        .name(&format!("step {number}"))
        .label(&disc.line)
        .tooltip(&tip)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let (middle, far) = (room.center(), side / 2.0 - 1.0);
            let is_hot = is_order && painter.is_hovered();
            let line = if is_hot { COLORS.worse } else { color };
            painter.canvas.fill_circle(middle, far, COLORS.cell);
            painter.canvas.stroke_circle(middle, far, 1.5, line);
            let mut style = kit::letters(painter, "HudKey");
            painter.text_in(room, &letter, style, Align::Center);
            let cap = |at: Vec2| Rect::from_center(at, Vec2::splat(SIZE));
            if number > 0 {
                style.color = line;
                let place = cap(middle + Vec2::new(-far, -far) * 0.72);
                painter
                    .canvas
                    .fill_circle(place.center(), SIZE * 0.5, COLORS.cell);
                painter.text_in(place, &number.to_string(), style, Align::Center);
            }
            if is_order {
                style.color = COLORS.worse;
                let place = cap(middle + Vec2::new(far, -far) * 0.72);
                painter
                    .canvas
                    .fill_circle(place.center(), SIZE * 0.5, COLORS.cell);
                painter.text_in(place, "x", style, Align::Center);
            }
        })
        .on_press(move |tree, _| {
            if is_order {
                clear_order(tree, Some(&action), false);
            }
        })
        .align_y(Align::Center)
}

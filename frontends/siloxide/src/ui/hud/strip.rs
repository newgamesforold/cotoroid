// SPDX-License-Identifier: GPL-3.0-or-later
//! The plan, over the actions: whether the game runs, what the leader does with the round running round it, and the orders after it.

use std::f32::consts::{FRAC_PI_2, TAU};

use cotoroid_frontend::stepper::ActionRow;
use siloxide::prelude::*;

use super::fight::{Fight, clear_order};
use super::place::{Room, beside};
use super::slots::{self, hint_text};
use super::{icon_of, line_of, plan};
use crate::play::Play;
use crate::ui::bay::{Put, around};
use crate::ui::kit::{Ink, u};
use crate::ui::theme::{self, COLORS};
use crate::ui::{icons, kit, with_play};

/// The most that a disc is wide, without the round about the first one.
const DISC: f32 = 2.7;
/// How thick the round is.
const RING: f32 = 0.36;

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
    room: Room,
    is_paused: bool,
    /// The keys that stop the game and change the bar.
    keys: [String; 2],
    discs: Vec<Disc>,
    /// How many more orders there can be.
    empty: usize,
    /// What comes next, or what went wrong.
    note: String,
    is_bad: bool,
}

/// The plan and the actions, which are there in a fight.
pub fn middle() -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>()?;
            (fight.presence > 0.0).then(|| Room::of(tree.ui_size()))
        },
        |_, room| {
            let Some(room) = *room else {
                return Child::from(plain().untouchable());
            };
            let (plan, actions) = (room.plan(), room.actions());
            let strip = beside(room.pad, strip().align_y(Align::Center));
            let bar = slots::bar(room).align_x(Align::Center);
            let bar = bar.align_y(Align::Center);
            around()
                .put(&plan, plan.panel("HudSheet", 0.0, strip))
                .put(
                    &actions,
                    actions.shape(panel().style("HudSheet")).child(bar),
                )
                .into()
        },
    )
}

fn strip() -> Element<Follow> {
    follow(watch, |tree, strip| match strip {
        Some(strip) => build(tree, strip).into(),
        None => Child::from(plain().untouchable()),
    })
}

fn watch(tree: &Tree) -> Option<Strip> {
    let (fight, play) = (tree.resource::<Fight>()?, tree.resource::<Play>()?);
    let disc = |number, action: &ActionRow, is_order| Disc {
        number,
        icon: icon_of(&play.stepper, action),
        line: line_of(play, action),
        action: *action,
        is_order,
    };
    let sequence = &fight.sequence;
    let orders = sequence.steps.iter().filter(|step| step.is_order).count();
    let failure = fight.failures.last().map(|failure| &failure.reason);
    let next = sequence.steps.iter().find(|step| step.number == 2);
    let note = match (failure, next, &fight.leader) {
        (Some(reason), ..) => capital(reason),
        (None, Some(next), _) => format!("Next: {}", line_of(play, &next.action)),
        (None, None, Some(leader)) => match &leader.current {
            Some(now) if now.kind == "attack" => "No orders. Keeps attacking.".to_owned(),
            Some(_) => "No orders.".to_owned(),
            None => "No orders. Does nothing.".to_owned(),
        },
        _ => String::new(),
    };
    let steps = sequence.steps.iter();
    Some(Strip {
        room: Room::of(tree.ui_size()),
        is_paused: play.stepper.tactical_pause(),
        keys: ["tactical_pause", "open_bar_picker"].map(|action| hint_text(tree, action)),
        discs: steps
            .map(|step| disc(step.number, &step.action, step.is_order))
            .collect(),
        empty: plan::MOST.saturating_sub(orders),
        is_bad: failure.is_some(),
        note,
    })
}

/// With a large first letter.
pub fn capital(text: &str) -> String {
    let mut text = text.to_owned();
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

fn build(tree: &Tree, strip: &Strip) -> Element<Row> {
    let room = &strip.room;
    let side = (room.slot.x * 0.92).min(u(DISC));
    let mut line = row().gap(u(if room.is_tight { 0.4 } else { 0.7 }));
    line = line.child(state(strip).align_y(Align::Center));
    let mut discs = row().gap(u(0.45)).align_y(Align::Center);
    if strip.discs.first().is_none_or(|disc| disc.number != 1) {
        discs = discs.child(empty(side, 1, true));
    }
    for disc in &strip.discs {
        discs = discs.child(disc_of(tree, disc, side));
    }
    // There is room for no more than the plan can have, whatever the leader goes back to between the orders.
    let last = strip.discs.last().map_or(1, |disc| disc.number.max(1));
    let shown = last.max(1);
    for more in 1..=strip.empty.min((plan::MOST + 1).saturating_sub(shown)) {
        discs = discs.child(empty(side, last + more, false));
    }
    line = line.child(discs);
    if room.is_tight {
        line = line.align_x(Align::Center);
    } else {
        let color = if strip.is_bad {
            COLORS.worse
        } else {
            COLORS.text_2
        };
        let note = label(&strip.note)
            .style("HudSmall")
            .ink(color)
            .name("plan note")
            .wrap(Wrap::WordSmart)
            .max_lines(2);
        line = line.child(note.expand_x().align_y(Align::Center));
    }
    let edit = button("Edit")
        .hint(&strip.keys[1])
        .style("SmallButton")
        .focus(FocusMode::None)
        .label("Edit the action bar")
        .tooltip("Choose what is on the bar")
        .align_y(Align::Center)
        .on_press(|tree, _| super::picker::open(tree));
    line = line.child(edit);
    line
}

/// Whether the game runs, and the key that changes it.
fn state(strip: &Strip) -> Element<ButtonBox> {
    let (word, name, color) = if strip.is_paused {
        ("Paused", "paused", COLORS.highlight)
    } else {
        ("Running", "running", COLORS.text)
    };
    let mut content = row().gap(u(0.5)).untouchable();
    let key = &strip.keys[0];
    if !key.is_empty() {
        let cap = panel().style("KeyCap").min_width(u(1.45));
        let cap = cap.child(label(key).style("Mark").text_align(Align::Center));
        content = content.child(cap.align_y(Align::Center));
    }
    let word = label(word).style("Item").ink(color).name(name);
    // The two words take the same room, so that nothing moves.
    let word = word.min_width(u(4.6)).align_y(Align::Center);
    button_box(content.child(word))
        .style("Bare")
        .focus(FocusMode::None)
        .label(if strip.is_paused { "Go on" } else { "Pause" })
        .on_press(|tree, _| {
            with_play(tree, |play| {
                let is_paused = play.stepper.tactical_pause();
                play.stepper.set_tactical_pause(!is_paused);
            });
        })
}

/// The place of an order that is not given yet.
fn empty(side: f32, number: usize, is_now: bool) -> Element<Plain> {
    plain()
        .min_size(side, side)
        .align_y(Align::Center)
        .untouchable()
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let color = COLORS.line.with_alpha(if is_now { 255 } else { 130 });
            let far = side / 2.0 - theme::THIN;
            painter
                .canvas
                .stroke_circle(room.center(), far, theme::THIN, color);
            let mut style = kit::letters(painter, "HudSmall");
            style.color = COLORS.text_2;
            painter.text_in(room, &number.to_string(), style, Align::Center);
        })
}

/// How much of the round has passed.
fn passed(tree: &Tree) -> Option<f32> {
    let row = tree.resource::<Fight>()?.leader.as_ref()?;
    let round = row.round?;
    let whole = round.end.saturating_sub(round.start) + 1;
    Some((row.tick.saturating_sub(round.start) as f32 / whole as f32).clamp(0.0, 1.0))
}

fn disc_of(tree: &Tree, disc: &Disc, side: f32) -> Element<ButtonBox> {
    let picture = icons::icon(tree, disc.icon.as_deref(), side * 0.72);
    let letter = disc.line.chars().next().filter(|_| picture.is_none());
    let letter = letter.map(String::from).unwrap_or_default();
    let is_bare = super::is_bare(&disc.action, disc.icon.as_deref());
    let (number, is_order) = (disc.number, disc.is_order);
    let mut content = plain().min_size(side, side).untouchable();
    if let Some(picture) = picture {
        content = content.child(picture.place(Place::Center, 0.0));
    }
    let badge = plain().fill().untouchable().draw(move |_, _, painter| {
        let at = painter.rect().max - Vec2::splat(side * 0.12);
        kit::number(painter, at, &number.to_string(), number == 1);
    });
    let content = content.child(badge);
    let tip = if is_order {
        format!("{}\nClick to take it back", disc.line)
    } else {
        disc.line.clone()
    };
    let (action, target) = (disc.action, disc.action.target);
    button_box(content)
        .style("Bare")
        .focus(FocusMode::None)
        .name(&format!("step {number}"))
        .label(&disc.line)
        .tooltip(&tip)
        .tooltip_place(TooltipPlace::Above)
        .on::<MouseEntered>(move |tree, _, _| point_at(tree, target))
        .on::<MouseExited>(|tree, _, _| point_at(tree, None))
        .draw(move |tree, _, painter| {
            let room = painter.rect();
            let middle = room.center();
            let is_now = number == 1;
            let far = side / 2.0 - theme::THIN;
            let is_hot = is_order && painter.is_hovered();
            let fill = if is_hot { COLORS.over } else { COLORS.cell };
            painter.canvas.fill_circle(middle, far, fill);
            if is_now {
                painter.redraw_in(0.0);
                let far = far + u(RING) / 2.0;
                painter
                    .canvas
                    .stroke_circle(middle, far, u(RING), COLORS.track_hud);
                let share = passed(tree).unwrap_or(0.0);
                let end = share * TAU - FRAC_PI_2;
                let color = COLORS.highlight;
                painter
                    .canvas
                    .arc(middle, far, -FRAC_PI_2, end, u(RING), color);
            } else {
                let line = if is_hot { COLORS.text } else { COLORS.line };
                painter.canvas.stroke_circle(middle, far, theme::THIN, line);
            }
            if is_bare {
                super::draw_hands(painter.canvas, middle, side * 0.6, COLORS.text);
            } else {
                let style = kit::letters(painter, "Item");
                painter.text_in(room, &letter, style, Align::Center);
            }
        })
        .on_press(move |tree, _| {
            if is_order {
                point_at(tree, None);
                clear_order(tree, Some(&action), false);
            }
        })
        .align_y(Align::Center)
}

/// Light up whom an action is aimed at.
fn point_at(tree: &mut Tree, target: Option<usize>) {
    if let Some(fight) = tree.resource_mut::<Fight>() {
        fight.lit = target;
    }
}

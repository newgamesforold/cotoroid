// SPDX-License-Identifier: GPL-3.0-or-later
//! The party at the bottom left: a face each with the curves of their vitality and Force, what everyone does, and over them their
//! effects and what waits for them.

use siloxide::prelude::*;

use super::fight::{self, Fight};
use super::place::{Room, beside};
use super::{effects, fight::with_fight, portrait};
use crate::play::Play;
use crate::ui::bay::{Put, around};
use crate::ui::choices::Choices;
use crate::ui::kit::{Ink, u};
use crate::ui::theme::{self, COLORS};
use crate::ui::{Page, Screens, kit, open, with_play};

/// The largest circle of a face, with the curves round it.
const FACE: f32 = 6.2;

/// What a frame shows, but for what moves all the time.
#[derive(Debug, Clone, PartialEq)]
struct Frame {
    index: Option<usize>,
    name: String,
    portrait: Option<String>,
    is_leader: bool,
    is_alive: bool,
    health: [i32; 2],
    force: [i32; 2],
    /// What they do now, and what they mean to do. The first is short enough for below a face.
    does: String,
    doing: String,
    intent: String,
    /// What they were told to do after that.
    orders: Vec<String>,
    /// The Force form, whether it does anything, and what it is called.
    form: Option<(String, bool)>,
    effects: Vec<effects::Look>,
    levels_up: bool,
}

impl Frame {
    /// The one thing about what they do that there is room for.
    fn does(&self) -> &str {
        if self.does.is_empty() {
            &self.intent
        } else {
            &self.does
        }
    }
}

pub fn party() -> Element<Follow> {
    follow(
        |tree| (watch(tree), Room::of(tree.ui_size())),
        |tree, (frames, room)| {
            if frames.is_empty() {
                return Child::from(plain().untouchable());
            }
            let room = &room.of_party(frames.len());
            let spot = room.party(frames.len());
            let mut faces = row().gap(0.0);
            let mut over = row().gap(0.0).mouse(MouseFilter::Ignore);
            // If one of them does something, the faces of all make room for it.
            let has_lines = frames.iter().any(|frame| !frame.does().is_empty());
            for frame in frames {
                faces = faces.child(member(tree, frame, room, has_lines));
                over = over.child(above(tree, frame, room));
            }
            let faces = spot.panel("HudSheet", 0.0, beside(room.pad, faces));
            around()
                .put(&spot, faces)
                .put(&room.over_party(), over)
                .into()
        },
    )
}

fn watch(tree: &Tree) -> Vec<Frame> {
    let (Some(play), Some(fight)) = (tree.resource::<Play>(), tree.resource::<Fight>()) else {
        return Vec::new();
    };
    let stepper = &play.stepper;
    let waiting: Vec<_> = stepper
        .party_members()
        .into_iter()
        .filter(|one| one.pending_level.is_some())
        .map(|one| one.index)
        .collect();
    let shows_effects = tree
        .resource::<Choices>()
        .is_none_or(|choices| choices.shows_party_effects);
    let rows = fight.rows.iter();
    rows.map(|row| {
        let id = row.entity.and_then(|index| stepper.entity_id(index));
        let intends = row.in_combat && !row.leader && row.alive;
        let intent = id
            .filter(|_| intends)
            .and_then(|id| stepper.party_intent_row(id));
        let form = id
            .filter(|_| row.leader)
            .and_then(|id| stepper.forms_of(id));
        let effects = row.entity.and_then(|index| fight.effects.get(&index));
        Frame {
            index: row.entity,
            portrait: row.entity.and_then(|index| portrait(play, index)),
            is_leader: row.leader,
            is_alive: row.alive,
            health: [row.hp, row.max_hp],
            force: [row.fp, row.max_fp],
            does: row
                .current
                .as_ref()
                .filter(|now| now.kind != "other")
                .map(|now| super::deed_of(stepper, now))
                .unwrap_or_default(),
            doing: row
                .current
                .as_ref()
                // Of something else there is nothing to tell.
                .filter(|now| now.kind != "other")
                .map(|now| super::line_of(play, now))
                .unwrap_or_default(),
            intent: intent.map(|intent| intent.line).unwrap_or_default(),
            orders: row
                .orders
                .iter()
                .map(|order| super::line_of(play, order))
                .collect(),
            form: form.map(|forms| {
                let now = forms
                    .known
                    .iter()
                    .find(|form| Some(form.id) == forms.current);
                let name = now.map_or_else(|| "None".to_owned(), |form| form.name.clone());
                (name, now.is_none() || forms.active)
            }),
            effects: effects
                .filter(|_| shows_effects)
                .map(|groups| effects::looks(groups))
                .unwrap_or_default(),
            levels_up: waiting.contains(&row.entity),
            name: if row.name.trim().is_empty() {
                "Unnamed".to_owned()
            } else {
                row.name.clone()
            },
        }
    })
    .collect()
}

/// All that is known of someone, for who points at them.
fn tip(frame: &Frame) -> String {
    let [now, most] = frame.health;
    let mut lines = vec![frame.name.clone(), format!("Vitality {now} of {most}")];
    if frame.force[1] > 0 {
        lines.push(format!("Force {} of {}", frame.force[0], frame.force[1]));
    }
    let does = [&frame.doing, &frame.intent];
    lines.extend(does.into_iter().filter(|line| !line.is_empty()).cloned());
    lines.extend(frame.orders.iter().map(|order| format!("Then {order}")));
    lines.join("\n")
}

/// Someone's face, their name with their vitality, and what they do.
fn member(tree: &Tree, frame: &Frame, room: &Room, has_lines: bool) -> Element<ButtonBox> {
    let high = room.foot - room.top;
    let lines = if room.is_tight { 1.35 } else { 2.7 };
    let side = (high - u(lines + 0.7)).min(room.member).min(u(FACE));
    let curves = kit::Curves {
        vitality: kit::share(frame.health[0], frame.health[1]),
        force: (frame.force[1] > 0).then(|| kit::share(frame.force[0], frame.force[1])),
    };
    let own = frame.portrait.as_deref();
    let face = kit::face(tree, &frame.name, own, side, Some(curves), frame.is_leader);
    let color = if frame.is_leader {
        COLORS.highlight
    } else {
        COLORS.text
    };
    let first = frame.name.split_whitespace().next().unwrap_or_default();
    let health = frame.health[0].to_string();
    // Where there is little room, only the number stays: the face says who it is.
    let mut words = row().gap(u(0.25)).align_x(Align::Center);
    if !room.is_tight {
        // A long name is written smaller before it is cut.
        let letters = (first.chars().count() + health.len()) as f32;
        let is_long = u(0.56 * letters + 0.65) > room.member;
        let style = if is_long { "HudCaption" } else { "HudNumber" };
        let name = label(first).style(style).ink(color).ellipsis();
        words = words.child(name.max_width(room.member - u(0.4 + 0.6 * health.len() as f32)));
    }
    words = words.child(label(&health).style("HudNumber"));
    let mut all = column()
        .gap(0.0)
        .align_y(Align::Center)
        .child(face.align_x(Align::Center))
        .child(words);
    if !room.is_tight && has_lines {
        let line = label(frame.does()).style("HudSmall").ellipsis();
        let line = line.text_align(Align::Center);
        all = all.child(line.max_width(room.member - u(0.4)).align_x(Align::Center));
    }
    let index = frame.index;
    let body = button_box(all.untouchable())
        .style("Bare")
        .focus(FocusMode::None)
        .name(&frame.name)
        .label(&frame.name)
        .tooltip(&tip(frame))
        .tooltip_place(TooltipPlace::Above)
        .min_size(room.member, high)
        .draw(|_, _, painter| {
            if painter.is_hovered() {
                let place = painter.rect().inset(u(0.3));
                theme::draw_box(
                    painter.canvas,
                    place,
                    u(1.0),
                    COLORS.over,
                    Color::TRANSPARENT,
                );
            }
        })
        .on_press(move |tree, _| {
            let Some(index) = index else { return };
            if !fight::give(tree, index) {
                // Someone who cannot lead stays where they are.
                with_play(tree, |play| _ = play.stepper.set_leader(index));
            }
        });
    if frame.is_alive {
        body
    } else {
        body.tint(Color::WHITE.with_alpha(115))
    }
}

/// What works on someone, and what waits for them, over their face.
fn above(tree: &Tree, frame: &Frame, room: &Room) -> Element<Column> {
    let index = frame.index;
    let mut all = column()
        .gap(u(0.3))
        .mouse(MouseFilter::Ignore)
        .min_width(room.member)
        .align_y(Align::End);
    if frame.levels_up {
        let button = button("Level up")
            .style("SmallButton")
            .focus(FocusMode::None)
            .align_x(Align::Center)
            .on_press(move |tree, _| {
                // The page of this one, not of whoever was looked at last.
                let id = tree
                    .resource::<Play>()
                    .and_then(|play| play.stepper.entity_id(index?));
                if let Some(screens) = tree.resource_mut::<Screens>() {
                    screens.member = id;
                }
                open(tree, Some(Page::Character));
            });
        all = all.child(button);
    }
    let mut line = row()
        .gap(u(0.2))
        .mouse(MouseFilter::Ignore)
        .align_x(Align::Center);
    let mut left = ((room.member - u(0.4)) / (effects::SLOT + u(0.2))) as usize;
    if let Some((name, is_active)) = &frame.form {
        line = line.child(form_chip(name, *is_active));
        left = left.saturating_sub(1);
    }
    if let Some(index) = index {
        let count = frame.effects.len();
        let shown = if count > left {
            left.saturating_sub(1)
        } else {
            count
        };
        for (place, look) in frame.effects.iter().take(shown).enumerate() {
            line = line.child(effects::icon(tree, index, place, look));
        }
        if count > shown {
            let more = format!("+{}", count - shown);
            line = line.child(label(&more).style("HudSmall").align_y(Align::Center));
        }
    }
    all.child(line)
}

/// The first letters of a name, for where there is little room.
#[must_use]
pub fn initials(name: &str) -> String {
    let letters = name
        .split([' ', '-'])
        .filter_map(|word| word.chars().next());
    letters.take(3).flat_map(char::to_uppercase).collect()
}

fn form_chip(name: &str, is_active: bool) -> Element<Button> {
    let note = if is_active {
        ""
    } else {
        " Not active: needs a lightsaber."
    };
    button(&initials(name))
        .style("SmallButton")
        .focus(FocusMode::None)
        .name("force form")
        .label(&format!("Force form: {name}"))
        .tint(if is_active {
            Color::WHITE
        } else {
            Color::WHITE.with_alpha(140)
        })
        .tooltip(&format!("Force form: {name}.{note} Click to change."))
        .on_press(|tree, _| {
            with_fight(tree, |fight, _, _| fight.wake());
            super::forms::open(tree);
        })
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn a_long_name_is_three_letters() {
        assert_eq!(initials("Force Affinity"), "FA");
        assert_eq!(initials("a b c d"), "ABC");
        assert_eq!(initials(""), "");
    }
}

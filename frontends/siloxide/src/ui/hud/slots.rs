// SPDX-License-Identifier: GPL-3.0-or-later
//! The action bar and the things that are quickly at hand (`combat_hud.gd`). The other powers of a line, and the other
//! things of a kind, are shown above a slot while the mouse is on it.

use cotoroid_frontend::stepper::ActionRow;
use siloxide::canvas::{BoxStyle, Corners};
use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::bar::{Bars, Deed, Slot};
use super::commands::Use;
use super::fight::{self, Fight, stealth_refusal, with_fight};
use super::place::{Room, beside};
use super::quick::{self, Kind, Thing};
use crate::keys;
use crate::menu::pad;
use crate::play::Play;
use crate::ui::bay::{Put, around};
use crate::ui::kit::u;
use crate::ui::theme::{self, COLORS};
use crate::ui::tips::Tip;
use crate::ui::{icons, kit};

/// How a slot is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Of the bar, rounder below.
    Slot,
    /// For a thing, round above and below.
    Capsule,
}

/// How a slot looks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Face {
    pub name: String,
    pub caption: String,
    pub icon: Option<String>,
    /// The key that does the same.
    pub key: String,
    pub is_usable: bool,
    /// It is what is used, or what goes on.
    pub is_on: bool,
    /// An attack without a weapon.
    pub is_bare: bool,
}

impl Face {
    /// A slot of this size with nothing that it does yet.
    #[must_use]
    pub fn element(&self, tree: &Tree, size: Vec2, shape: Shape) -> Element<ButtonBox> {
        let face = self.clone();
        let is_capsule = shape == Shape::Capsule;
        // Below the picture are the key and, for a thing, how many there are.
        let line = u(1.2);
        let lines = f32::from(u8::from(!face.key.is_empty())) + f32::from(u8::from(is_capsule));
        let above = if is_capsule { size.x * 0.14 } else { u(0.2) };
        let free = size.y - above - lines * line - u(if is_capsule { 0.5 } else { 0.1 });
        let icon = free.min(size.x * if is_capsule { 0.68 } else { 0.84 });
        let picture = icons::icon(tree, face.icon.as_deref(), icon);
        let initial = face.name.chars().next().filter(|_| picture.is_none());
        let initial = initial.map(String::from).unwrap_or_default();
        let mut content = plain().min_size(size.x, size.y).untouchable();
        let top = above + (free - icon) / 2.0;
        if let Some(picture) = picture {
            let faint = Color::WHITE.with_alpha(if face.is_usable { 255 } else { 102 });
            let left = (size.x - icon) / 2.0;
            content = content.child(picture.tint(faint).at(left, top, icon, icon));
        }
        button_box(content)
            .style("Bare")
            .focus(FocusMode::None)
            .name(&face.name)
            .label(&face.name)
            .min_size(size.x, size.y)
            .draw(move |_, _, painter| {
                let room = painter.rect();
                let is_hot = painter.is_hovered() && face.is_usable;
                let (fill, line_color, thick) = match (face.is_on, is_hot) {
                    (true, _) => (COLORS.chosen, COLORS.highlight, theme::THICK),
                    (false, true) => (COLORS.over, COLORS.line, theme::THIN),
                    (false, false) => (COLORS.cell, COLORS.line, theme::THIN),
                };
                let mut style = BoxStyle::new(fill).with_border(thick, line_color);
                style.radius = if is_capsule {
                    Corners::all(room.size().x / 2.0)
                } else {
                    Corners {
                        top_left: u(0.4),
                        top_right: u(0.4),
                        bottom_right: u(0.85),
                        bottom_left: u(0.85),
                    }
                };
                painter.canvas.styled_box(room, &style);
                let alpha = if face.is_usable { 255 } else { 130 };
                if face.is_bare && !initial.is_empty() {
                    let middle = Vec2::new(room.center().x, room.min.y + top + icon / 2.0);
                    let color = COLORS.text.with_alpha(alpha);
                    super::draw_hands(painter.canvas, middle, icon * 0.8, color);
                } else if !initial.is_empty() {
                    let mut style = kit::letters(painter, "Name");
                    style.color = COLORS.label.with_alpha(alpha);
                    let place = Rect {
                        min: Vec2::new(room.min.x, room.min.y + top),
                        max: Vec2::new(room.max.x, room.min.y + top + icon),
                    };
                    painter.text_in(place, &initial, style, Align::Center);
                }
                let mut foot = room.max.y - u(if is_capsule { 0.5 } else { 0.1 });
                let mut write = |painter: &mut Painter<'_>, text: &str, name: &str| {
                    let mut style = kit::letters(painter, name);
                    style.color.a = alpha;
                    let place = Rect {
                        min: Vec2::new(room.min.x + 2.0, foot - line),
                        max: Vec2::new(room.max.x - 2.0, foot),
                    };
                    // Two buttons at once are more than a narrow one has room for.
                    let need = kit::lay(painter, text, style).size().x;
                    style.size *= (place.size().x / need.max(1.0)).clamp(0.7, 1.0);
                    kit::write(painter, place, text, style, Align::Center);
                    foot -= line;
                };
                if !face.key.is_empty() {
                    write(painter, &face.key, "HudKey");
                }
                if is_capsule {
                    write(painter, &face.caption, "HudName");
                }
            })
    }
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    slots: Vec<Slot>,
    keys: Vec<String>,
    armed: Option<Use>,
    /// What the leader does now.
    now: Option<Use>,
}

/// How a key is written on its cap.
#[must_use]
pub fn key_text(tree: &Tree, action: &str) -> String {
    tree.resource::<Input>()
        .map(|input| input.label(action))
        .unwrap_or_default()
}

/// The key for something, or the button if a gamepad was used last.
#[must_use]
pub fn hint_text(tree: &Tree, action: &str) -> String {
    pad::button_text(tree, action).unwrap_or_else(|| key_text(tree, action))
}

/// The actions of the bar, in the room that there is.
pub fn bar(room: Room) -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>()?;
            (fight.presence > 0.0).then(|| Shown {
                keys: pad::slot_texts(tree).unwrap_or_else(|| {
                    (0..fight.slots.len())
                        .map(|place| key_text(tree, &keys::slot(place)))
                        .collect()
                }),
                slots: fight.slots.clone(),
                armed: fight.armed.as_ref().map(|armed| armed.what),
                now: fight
                    .leader
                    .as_ref()
                    .and_then(|row| now_of(row.current.as_ref()?)),
            })
        },
        move |tree, shown| {
            let Some(shown) = shown else {
                return Child::from(plain().untouchable());
            };
            let mut line = row().gap(room.between);
            for (place, slot) in shown.slots.iter().enumerate() {
                line = line.child(slot_of(tree, place, slot, shown, room.slot));
            }
            line.into()
        },
    )
}

/// The action of the bar that someone does.
fn now_of(now: &ActionRow) -> Option<Use> {
    match (now.power, now.mode, now.item) {
        (Some(power), ..) => Some(Use::Power(power)),
        (None, Some(mode), _) => Some(Use::Mode(mode)),
        (None, None, None) if now.kind == "attack" => Some(Use::Attack),
        _ => None,
    }
}

/// What a slot would do with the present choice of its powers.
fn use_of(slot: &Slot) -> Option<Use> {
    Some(match slot.deed? {
        Deed::Attack => Use::Attack,
        Deed::Mode(mode) => Use::Mode(mode),
        Deed::Power(line) => Use::Power(slot.spell.unwrap_or(line)),
    })
}

fn slot_of(
    tree: &mut Tree,
    place: usize,
    slot: &Slot,
    shown: &Shown,
    size: Vec2,
) -> Element<Plain> {
    let own = use_of(slot);
    let face = Face {
        name: slot.label.clone(),
        caption: slot.label.clone(),
        icon: slot.icon.clone(),
        key: shown.keys.get(place).cloned().unwrap_or_default(),
        is_usable: slot.is_usable,
        is_on: own.is_some() && own == shown.armed.or(shown.now),
        is_bare: own == Some(Use::Attack),
    };
    let (pressed, tip) = (slot.clone(), slot.clone());
    let button = face
        .element(tree, size, Shape::Slot)
        .fill()
        .on_click(move |tree, _, click| {
            if click.button == MouseButton::Left {
                fight::press(tree, &pressed, click.modifiers.shift);
            }
        })
        .tooltip_place(TooltipPlace::Above)
        .tooltip_with(move |tree, node| {
            let stepper = tree.resource::<Play>().map(|play| &play.stepper);
            if let Some(tip) = stepper.and_then(|stepper| Tip::slot(stepper, &tip)) {
                tip.add(tree, node);
            }
        });
    let name = format!("slot {place}");
    let has_more = slot.tiers.len() > 1;
    let entered = name.clone();
    let left = name.clone();
    let whole = plain()
        .min_size(size.x, size.y)
        .mouse(MouseFilter::Pass)
        .on::<MouseEntered>(move |tree, _, _| {
            with_fight(tree, |fight, _, _| {
                fight.looked_at = own;
                if has_more {
                    fight.unfold(&entered, true);
                }
            });
        })
        .on::<MouseExited>(move |tree, _, _| {
            with_fight(tree, |fight, _, _| {
                fight.looked_at = None;
                fight.unfold(&left, false);
            });
        })
        .child(button);
    if !has_more {
        return whole;
    }
    let tiers = slot.clone();
    whole.child(above(name, move |tree| {
        let mut column = column().gap(3.0);
        // The weakest is the nearest to the slot.
        for power in tiers.tiers.iter().rev() {
            let spell = power.spell;
            let face = Face {
                name: power.label.clone(),
                caption: power.label.clone(),
                icon: power.icon.clone(),
                key: String::new(),
                is_usable: power.is_usable(),
                is_on: Some(spell) == tiers.spell,
                is_bare: false,
            };
            let line = power.line;
            column = column.child(
                face.element(tree, Vec2::splat(size.x.max(u(2.6))), Shape::Slot)
                    .tooltip_place(TooltipPlace::Above)
                    .tooltip_with(move |tree, node| {
                        if let Some(tip) = Tip::known_power(tree, spell) {
                            tip.add(tree, node);
                        }
                    })
                    .on_press(move |tree, _| {
                        let who = tree.resource::<Fight>().map(|fight| fight.who.clone());
                        if let (Some(who), Some(bars)) = (who, tree.resource_mut::<Bars>()) {
                            bars.choose_power(&who, line, spell);
                        }
                    }),
            );
        }
        column
    }))
}

/// More choices above a slot, there while the mouse is on them or on the slot.
fn above<C: Into<Child> + 'static>(
    slot: String,
    build: impl Fn(&mut Tree) -> C + 'static,
) -> Element<Follow> {
    let (watched, entered, left) = (slot.clone(), slot.clone(), slot);
    follow(
        move |tree| {
            let fight = tree.resource::<Fight>();
            let unfolded = fight.and_then(|fight| fight.unfolded.as_ref());
            unfolded.is_some_and(|unfolded| unfolded.slot == watched)
        },
        move |tree, is_open| {
            if *is_open {
                // A little room at the bottom belongs to it, so that the mouse finds its way.
                panel().style("Fold").child(build(tree)).into()
            } else {
                Child::from(plain().untouchable())
            }
        },
    )
    .control(|control| {
        control.anchors = Rect {
            min: Vec2::new(0.5, 0.0),
            max: Vec2::new(0.5, 0.0),
        };
        control.grow = [Grow::Both, Grow::Start];
    })
    .layer(20)
    .on::<MouseEntered>(move |tree, _, _| {
        with_fight(tree, |fight, _, _| fight.unfold(&entered, true));
    })
    .on::<MouseExited>(move |tree, _, _| {
        with_fight(tree, |fight, _, _| fight.unfold(&left, false));
    })
}

/// What the row of things shows.
#[derive(Debug, Clone, PartialEq)]
struct Things {
    room: Room,
    kinds: Vec<Kind>,
    keys: Vec<String>,
    armed: Option<Use>,
    stealth: Option<(bool, &'static str)>,
    stealth_key: String,
}

/// The things that are quickly at hand, and whether to sneak.
pub fn things() -> Element<Follow> {
    follow(
        |tree| {
            let fight = tree.resource::<Fight>()?;
            // Sneaking takes a stealth field generator.
            let stealth = fight.stealth.filter(|(is_on, can, _)| *is_on || *can);
            Some(Things {
                room: Room::of(tree.ui_size()),
                keys: fight
                    .kinds
                    .iter()
                    .map(|kind| kind.key.map(|key| hint_text(tree, key)).unwrap_or_default())
                    .collect(),
                kinds: fight.kinds.clone(),
                armed: fight.armed.as_ref().map(|armed| armed.what),
                stealth: stealth.map(|(is_on, _, why)| (is_on, if is_on { "" } else { why })),
                stealth_key: hint_text(tree, "toggle_stealth"),
            })
        },
        |tree, shown| {
            let Some(shown) = shown else {
                return Child::from(plain().untouchable());
            };
            let count = shown.kinds.len() + usize::from(shown.stealth.is_some());
            if count == 0 {
                return Child::from(plain().untouchable());
            }
            // More kinds than usual are narrower.
            let mut room = shown.room;
            let wide = room.capsule * 4.0 + room.between * 3.0;
            let each = (wide + room.between) / count.max(4) as f32 - room.between;
            room.capsule = room.capsule.min(each);
            let high = (room.foot - room.top - u(1.0)).min(u(7.6));
            let size = Vec2::new(room.capsule, high.min(room.capsule * 2.3));
            let mut line = row().gap(room.between).align_y(Align::Center);
            line = line.align_x(Align::End);
            if let Some((is_on, why)) = shown.stealth {
                line = line.child(stealth(tree, is_on, why, &shown.stealth_key, size));
            }
            for (kind, key) in shown.kinds.iter().zip(&shown.keys) {
                line = line.child(kind_of(tree, kind, key, shown.armed, size));
            }
            let spot = room.things(count);
            let panel = spot.panel("HudSheet", 0.0, beside(room.pad, line));
            around().put(&spot, panel).into()
        },
    )
}

fn stealth(
    tree: &Tree,
    is_on: bool,
    why: &'static str,
    key: &str,
    size: Vec2,
) -> Element<ButtonBox> {
    let face = Face {
        name: "Stealth".to_owned(),
        caption: if is_on { "On" } else { "Off" }.to_owned(),
        icon: tree
            .resource::<Play>()
            .and_then(|play| play.stepper.skill_icon_resref(fight::STEALTH)),
        key: key.to_owned(),
        is_usable: why.is_empty(),
        is_on,
        is_bare: false,
    };
    let tip = match (is_on, why.is_empty()) {
        (true, _) => "Leave stealth",
        (false, true) => "Enter stealth",
        (false, false) => stealth_refusal(why),
    };
    face.element(tree, size, Shape::Capsule)
        .tooltip(tip)
        .tooltip_place(TooltipPlace::Above)
        .on_press(|tree, _| fight::toggle_stealth(tree))
}

fn is_armed(thing: &Thing, armed: Option<Use>) -> bool {
    matches!(armed, Some(Use::Throw(item, _) | Use::Give(item)) if item == thing.item)
}

fn face_of(kind: &Kind, thing: &Thing, key: &str, is_on: bool) -> Face {
    Face {
        name: thing.name.clone(),
        caption: thing.count.to_string(),
        icon: thing.icon.clone(),
        key: key.to_owned(),
        is_usable: thing.count > 0 && !kind.things.is_empty(),
        is_on,
        is_bare: false,
    }
}

fn kind_of(tree: &Tree, kind: &Kind, key: &str, armed: Option<Use>, size: Vec2) -> Element<Plain> {
    let thing = &kind.thing;
    let mut tip = vec![thing.name.clone()];
    if thing.count != kind.total {
        tip.push(format!("{} of {} such things", thing.count, kind.total));
    }
    if thing.is_mine() {
        tip.push("Click to lay it where you stand".to_owned());
    } else if thing.is_hostile {
        tip.push("Click to aim".to_owned());
    } else if !thing.is_self_only {
        tip.push("Right click to give it to someone in the party".to_owned());
    }
    let own = kind.clone();
    let button = face_of(kind, thing, key, is_armed(thing, armed))
        .element(tree, size, Shape::Capsule)
        .fill()
        .tooltip(&tip.join("\n"))
        .tooltip_place(TooltipPlace::Above)
        .on_click(move |tree, _, click| {
            let gives = click.button == MouseButton::Right || click.modifiers.shift;
            fight::use_thing(tree, &own, None, gives);
        });
    let name = format!("things {}", kind.word);
    let (entered, left) = (name.clone(), name.clone());
    let aims = thing
        .is_hostile
        .then_some(Use::Throw(thing.item, thing.power));
    let has_more = kind.things.len() > 1;
    let whole = plain()
        .min_size(size.x, size.y)
        .mouse(MouseFilter::Pass)
        .on::<MouseEntered>(move |tree, _, _| {
            with_fight(tree, |fight, _, _| {
                fight.looked_at = aims;
                if has_more {
                    fight.unfold(&entered, true);
                }
            });
        })
        .on::<MouseExited>(move |tree, _, _| {
            with_fight(tree, |fight, _, _| {
                fight.looked_at = None;
                fight.unfold(&left, false);
            });
        })
        .child(button);
    if !has_more {
        return whole;
    }
    let kind = kind.clone();
    whole.child(above(name, move |tree| {
        let mut line = column().gap(3.0);
        for thing in kind.things.iter().rev() {
            let face = Face {
                ..face_of(&kind, thing, "", thing.key == kind.thing.key)
            };
            let (word, chosen) = (kind.word, thing.clone());
            line = line.child(
                face.element(tree, Vec2::new(size.x, size.x * 1.4), Shape::Capsule)
                    .tooltip(&thing.name)
                    .on_press(move |tree, _| {
                        if let Some(bars) = tree.resource_mut::<Bars>() {
                            quick::choose(bars, word, &chosen);
                        }
                    }),
            );
        }
        line
    }))
}

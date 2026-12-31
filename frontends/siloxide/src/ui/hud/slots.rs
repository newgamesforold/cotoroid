// SPDX-License-Identifier: GPL-3.0-or-later
//! The action bar and the things that are quickly at hand (`combat_hud.gd`). The other powers of a line, and the other
//! things of a kind, are shown above a slot while the mouse is on it.

use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::bar::{Bars, Deed, Slot};
use super::commands::Use;
use super::fight::{self, Fight, stealth_refusal, with_fight};
use super::quick::{self, Kind, Thing};
use crate::keys;
use crate::menu::pad;
use crate::play::Play;
use crate::ui::theme::{self, COLORS, SIZE, draw_box};
use crate::ui::tips::Tip;
use crate::ui::{icons, kit};

/// The size of a slot and of the picture on it.
pub const SLOT: Vec2 = Vec2::new(3.6 * SIZE, 4.6 * SIZE);
const ICON: f32 = 2.2 * SIZE;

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
    pub is_hostile: bool,
}

impl Face {
    /// A slot of this size with nothing that it does yet.
    #[must_use]
    pub fn element(&self, tree: &Tree, size: Vec2, icon: f32) -> Element<ButtonBox> {
        let face = self.clone();
        let picture = icons::icon(tree, face.icon.as_deref(), icon);
        let initial = face.name.chars().next().filter(|_| picture.is_none());
        let initial = initial.map(String::from).unwrap_or_default();
        let mut content = plain().min_size(size.x, size.y).untouchable();
        if let Some(picture) = picture {
            let faint = Color::WHITE.with_alpha(if face.is_usable { 255 } else { 102 });
            let left = (size.x - icon) / 2.0;
            content = content.child(picture.tint(faint).at(left, SIZE * 0.55, icon, icon));
        }
        if !face.key.is_empty() {
            // Over the picture, which a button with its trigger reaches into.
            let key = face.key.clone();
            let cap = plain().untouchable().draw(move |_, _, painter| {
                let corner = painter.rect().min + Vec2::splat(SIZE * 0.15);
                kit::key_cap(painter, corner, &key);
            });
            content = content.child(cap.at(0.0, 0.0, size.x, size.y));
        }
        button_box(content)
            .style("Bare")
            .focus(FocusMode::None)
            .name(&face.name)
            .label(&face.name)
            .draw(move |_, _, painter| {
                let room = painter.rect();
                let is_hot = painter.is_hovered() && face.is_usable;
                let (fill, line) = match (face.is_on, is_hot) {
                    (true, _) => (theme::COLORS.chosen, COLORS.highlight),
                    (false, true) => (theme::COLORS.over, COLORS.label),
                    (false, false) => (COLORS.cell, COLORS.line),
                };
                draw_box(painter.canvas, room, SIZE * 0.35, fill, line);
                let alpha = if face.is_usable { 255 } else { 102 };
                if !initial.is_empty() {
                    let mut style = kit::letters(painter, "Name");
                    style.color = COLORS.label.with_alpha(alpha);
                    let mut place = room;
                    place.max.y -= SIZE * 1.2;
                    painter.text_in(place, &initial, style, Align::Center);
                }
                let mut style = kit::letters(painter, "HudCaption");
                style.color.a = alpha;
                caption(painter, room, &face.caption, style);
                if face.is_hostile {
                    let from = Vec2::new(room.max.x - SIZE * 0.55, room.min.y + 1.0);
                    let to = Vec2::new(room.max.x - 1.0, room.min.y + SIZE * 0.55);
                    let color = COLORS.worse.with_alpha(alpha);
                    painter.canvas.line(from, to, 2.0, color);
                }
            })
    }
}

/// Up to two lines of small letters at the bottom.
fn caption(painter: &mut Painter<'_>, room: Rect, text: &str, style: siloxide::canvas::TextStyle) {
    let width = room.size().x - 4.0;
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let last = lines.last_mut().filter(|line| !line.is_empty());
        let longer = last.map(|line| format!("{line} {word}"));
        let fits = longer
            .as_ref()
            .is_some_and(|line| kit::lay(painter, line, style).size().x <= width);
        match longer {
            Some(longer) if fits || lines.len() == 2 => {
                if let Some(line) = lines.last_mut() {
                    *line = longer;
                }
            }
            Some(_) => lines.push(word.to_owned()),
            None => word.clone_into(&mut lines[0]),
        }
    }
    let high = SIZE * 0.75;
    let count = lines.len() as f32;
    for (place, line) in lines.iter().enumerate() {
        let top = room.max.y - 2.0 - high * (count - place as f32);
        let line_room = Rect {
            min: Vec2::new(room.min.x + 2.0, top),
            max: Vec2::new(room.max.x - 2.0, top + high),
        };
        kit::write(painter, line_room, line, style, Align::Center);
    }
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    slots: Vec<Slot>,
    keys: Vec<String>,
    edit: String,
    armed: Option<Use>,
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

pub fn bar() -> Element<Follow> {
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
                edit: hint_text(tree, "open_bar_picker"),
                armed: fight.armed.as_ref().map(|armed| armed.what),
            })
        },
        |tree, shown| {
            let Some(shown) = shown else {
                return Child::from(plain().untouchable());
            };
            let mut line = row().gap(SIZE * 0.25);
            let mut before = None;
            for (place, slot) in shown.slots.iter().enumerate() {
                let kind = slot.deed.map(|deed| std::mem::discriminant(&deed));
                if before.is_some_and(|before| before != kind) {
                    line = line.child(plain().min_width(SIZE * 0.25).untouchable());
                }
                before = Some(kind);
                line = line.child(slot_of(tree, place, slot, shown));
            }
            line.child(
                button("Edit")
                    .hint(&shown.edit)
                    .style("SmallButton")
                    .focus(FocusMode::None)
                    .label("Edit the action bar")
                    .on_press(|tree, _| super::picker::open(tree)),
            )
            .into()
        },
    )
}

/// What a slot would do with the present choice of its powers.
fn use_of(slot: &Slot) -> Option<Use> {
    Some(match slot.deed? {
        Deed::Attack => Use::Attack,
        Deed::Mode(mode) => Use::Mode(mode),
        Deed::Power(line) => Use::Power(slot.spell.unwrap_or(line)),
    })
}

fn slot_of(tree: &mut Tree, place: usize, slot: &Slot, shown: &Shown) -> Element<Plain> {
    let own = use_of(slot);
    let face = Face {
        name: slot.label.clone(),
        caption: slot.label.clone(),
        icon: slot.icon.clone(),
        key: shown.keys.get(place).cloned().unwrap_or_default(),
        is_usable: slot.is_usable,
        is_on: own.is_some() && own == shown.armed,
        is_hostile: slot.deed.is_some_and(|deed| matches!(deed, Deed::Power(_))) && slot.is_hostile,
    };
    let (pressed, tip) = (slot.clone(), slot.clone());
    let button = face
        .element(tree, SLOT, ICON)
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
        .min_size(SLOT.x, SLOT.y)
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
                is_hostile: false,
            };
            let line = power.line;
            column = column.child(
                face.element(tree, SLOT, ICON)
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
            let mut line = row().gap(SIZE * 0.25);
            if let Some((is_on, why)) = shown.stealth {
                line = line.child(stealth(tree, is_on, why, &shown.stealth_key));
            }
            for (kind, key) in shown.kinds.iter().zip(&shown.keys) {
                line = line.child(kind_of(tree, kind, key, shown.armed));
            }
            line.into()
        },
    )
}

fn stealth(tree: &Tree, is_on: bool, why: &'static str, key: &str) -> Element<ButtonBox> {
    let face = Face {
        name: "Stealth".to_owned(),
        caption: "Stealth".to_owned(),
        icon: None,
        key: key.to_owned(),
        is_usable: why.is_empty(),
        is_on,
        is_hostile: false,
    };
    let tip = match (is_on, why.is_empty()) {
        (true, _) => "Leave stealth",
        (false, true) => "Enter stealth",
        (false, false) => stealth_refusal(why),
    };
    face.element(tree, SLOT, ICON)
        .tooltip(tip)
        .tooltip_place(TooltipPlace::Above)
        .on_press(|tree, _| fight::toggle_stealth(tree))
}

fn is_armed(thing: &Thing, armed: Option<Use>) -> bool {
    matches!(armed, Some(Use::Throw(item, _) | Use::Give(item)) if item == thing.item)
}

fn face_of(kind: &Kind, thing: &Thing, key: &str, is_on: bool) -> Face {
    let count = if thing.count == kind.total {
        format!("×{}", thing.count)
    } else {
        format!("×{} / {}", thing.count, kind.total)
    };
    Face {
        name: thing.name.clone(),
        caption: count,
        icon: thing.icon.clone(),
        key: key.to_owned(),
        is_usable: thing.count > 0 && !kind.things.is_empty(),
        is_on,
        is_hostile: thing.is_hostile,
    }
}

fn kind_of(tree: &Tree, kind: &Kind, key: &str, armed: Option<Use>) -> Element<Plain> {
    let thing = &kind.thing;
    let mut tip = vec![thing.name.clone()];
    if thing.is_mine() {
        tip.push("Click to lay it where you stand".to_owned());
    } else if thing.is_hostile {
        tip.push("Click to aim".to_owned());
    } else if !thing.is_self_only {
        tip.push("Right click to give it to someone in the party".to_owned());
    }
    let own = kind.clone();
    let button = face_of(kind, thing, key, is_armed(thing, armed))
        .element(tree, SLOT, ICON)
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
        .min_size(SLOT.x, SLOT.y)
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
                caption: format!("×{}", thing.count),
                ..face_of(&kind, thing, "", thing.key == kind.thing.key)
            };
            let (word, chosen) = (kind.word, thing.clone());
            line = line.child(
                face.element(tree, SLOT, ICON)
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

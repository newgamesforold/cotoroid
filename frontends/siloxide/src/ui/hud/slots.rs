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

/// How a slot looks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Face {
    pub name: String,
    /// What it is for, in a word, where there is room for one.
    pub what: String,
    /// How many there are.
    pub count: String,
    pub icon: Option<String>,
    /// The key that does the same.
    pub key: String,
    pub is_usable: bool,
    /// It is what is used, or what goes on.
    pub is_on: bool,
    /// An attack without a weapon.
    pub is_bare: bool,
}

/// Write a line in the middle of a place. Two buttons at once are more than a narrow one has room for, so its letters get smaller.
fn write(painter: &mut Painter<'_>, place: Rect, text: &str, style: &str, alpha: u8) {
    let mut style = kit::letters(painter, style);
    style.color.a = alpha;
    let need = kit::lay(painter, text, style).size().x;
    if need > place.size().x {
        // Letters are of whole sizes, so a little less than what would just fit.
        style.size *= (place.size().x * 0.95 / need).max(0.6);
    }
    kit::write(painter, place, text, style, Align::Center);
}

impl Face {
    fn alpha(&self) -> u8 {
        if self.is_usable { 255 } else { 130 }
    }

    /// The picture, at a place in the slot. Without one there is the first letter of the name.
    fn picture(&self, tree: &Tree, place: Rect) -> (Element<Plain>, String) {
        let icon = place.size().x;
        let content = plain().untouchable();
        match icons::icon(tree, self.icon.as_deref(), icon) {
            Some(picture) => {
                let faint = Color::WHITE.with_alpha(if self.is_usable { 255 } else { 102 });
                let picture = picture.tint(faint);
                let picture = picture.at(place.min.x, place.min.y, icon, icon);
                (content.child(picture), String::new())
            }
            None => (content, self.name.chars().take(1).collect()),
        }
    }

    fn initial(&self, painter: &mut Painter<'_>, place: Rect, initial: &str) {
        let place = Rect {
            min: painter.rect().min + place.min,
            max: painter.rect().min + place.max,
        };
        if initial.is_empty() {
            return;
        }
        if self.is_bare {
            let color = COLORS.text.with_alpha(self.alpha());
            let side = place.size().x * 0.8;
            super::draw_hands(painter.canvas, place.center(), side, color);
            return;
        }
        let mut style = kit::letters(painter, "Name");
        style.color = COLORS.label.with_alpha(self.alpha());
        painter.text_in(place, initial, style, Align::Center);
    }

    fn body(&self, painter: &mut Painter<'_>, room: Rect, radius: Corners<f32>) {
        let is_hot = painter.is_hovered() && self.is_usable;
        let (fill, line, thick) = match (self.is_on, is_hot) {
            (true, _) => (COLORS.chosen, COLORS.highlight, theme::THICK),
            (false, true) => (COLORS.over, COLORS.line, theme::THIN),
            (false, false) => (COLORS.cell, COLORS.line, theme::THIN),
        };
        let mut style = BoxStyle::new(fill).with_border(thick, line);
        style.radius = radius;
        painter.canvas.styled_box(room, &style);
    }

    fn button(&self, content: Element<Plain>, size: Vec2) -> Element<ButtonBox> {
        button_box(content.min_size(size.x, size.y))
            .style("Bare")
            .focus(FocusMode::None)
            .name(&self.name)
            .label(&self.name)
            .min_size(size.x, size.y)
    }

    /// A slot of the bar of this size, with nothing that it does yet: the picture, and the key below it.
    #[must_use]
    pub fn element(&self, tree: &Tree, size: Vec2) -> Element<ButtonBox> {
        self.under(tree, size, 0.0)
    }

    /// The same under so much room, in which is what it is for. How many there are stands over the picture.
    #[must_use]
    pub fn under(&self, tree: &Tree, size: Vec2, head: f32) -> Element<ButtonBox> {
        let face = self.clone();
        // The line of the key is free where others beside it have one.
        let line = if face.key.is_empty() && head == 0.0 {
            0.0
        } else {
            u(1.2)
        };
        let number = if face.count.is_empty() { 0.0 } else { u(1.3) };
        let free = size.y - line - number - u(0.3);
        let icon = free.min(size.x * 0.84);
        let down = u(0.2) + number + (free - icon) / 2.0;
        let from = Vec2::new((size.x - icon) / 2.0, head + down);
        let place = Rect {
            min: from,
            max: from + icon,
        };
        let (content, initial) = face.picture(tree, place);
        let whole = Vec2::new(size.x, size.y + head);
        self.button(content, whole).draw(move |_, _, painter| {
            let radius = Corners {
                top_left: u(0.4),
                top_right: u(0.4),
                bottom_right: u(0.85),
                bottom_left: u(0.85),
            };
            let mut room = painter.rect();
            if head > 0.0 {
                let over = Rect {
                    min: Vec2::new(room.min.x - u(0.1), room.min.y + head - u(1.75)),
                    max: Vec2::new(room.max.x + u(0.1), room.min.y + head - u(0.35)),
                };
                write(painter, over, &face.what, "HudNumber", face.alpha());
            }
            room.min.y += head;
            face.body(painter, room, radius);
            face.initial(painter, place, &initial);
            if number > 0.0 {
                let place = Rect {
                    min: Vec2::new(room.min.x + 2.0, room.min.y + u(0.25)),
                    max: Vec2::new(room.max.x - 2.0, room.min.y + u(0.25) + number),
                };
                write(painter, place, &face.count, "HudName", face.alpha());
            }
            let foot = room.max.y - u(0.1);
            let place = Rect {
                min: Vec2::new(room.min.x + 2.0, foot - line),
                max: Vec2::new(room.max.x - 2.0, foot),
            };
            if !face.key.is_empty() {
                write(painter, place, &face.key, "HudKey", face.alpha());
            }
        })
    }

    /// One for a thing: the picture beside how many there are and the key, and below them what it is for.
    #[must_use]
    pub fn tile(&self, tree: &Tree, size: Vec2) -> Element<ButtonBox> {
        let face = self.clone();
        // In a small window there is room for the picture and the number only.
        let has_word = size.x >= u(3.4) && !face.what.is_empty();
        let word = if has_word { u(1.35) } else { u(0.1) };
        let upper = size.y - word;
        let icon = (upper - u(0.5)).min(size.x * 0.48);
        let from = Vec2::new(size.x * 0.26 - icon / 2.0, (upper - icon) / 2.0 + u(0.1));
        let place = Rect {
            min: from,
            max: from + icon,
        };
        let (content, initial) = face.picture(tree, place);
        self.button(content, size).draw(move |_, _, painter| {
            let room = painter.rect();
            face.body(painter, room, Corners::all(u(0.4)));
            face.initial(painter, place, &initial);
            let (left, right) = (room.min.x + size.x * 0.5, room.max.x - u(0.1));
            let (count, key) = (u(1.3), if face.key.is_empty() { 0.0 } else { u(1.1) });
            // As high as the picture is, both in the middle.
            let mut top = room.min.y + place.center().y - (count + key) / 2.0;
            for (text, high, style) in
                [(&face.count, count, "HudName"), (&face.key, key, "HudTiny")]
            {
                let place = Rect {
                    min: Vec2::new(left, top),
                    max: Vec2::new(right, top + high),
                };
                if high > 0.0 {
                    write(painter, place, text, style, face.alpha());
                }
                top += high;
            }
            if has_word {
                let place = Rect {
                    min: Vec2::new(room.min.x + 2.0, room.max.y - word),
                    max: Vec2::new(room.max.x - 2.0, room.max.y - u(0.15)),
                };
                write(painter, place, &face.what, "HudCaption", face.alpha());
            }
        })
    }

    /// One of several things of a kind, with all of its name.
    fn line(&self, tree: &Tree) -> Element<ButtonBox> {
        let face = self.clone();
        let size = Vec2::new(u(14.0), u(2.6));
        let place = Rect {
            min: Vec2::splat(u(0.3)),
            max: Vec2::splat(u(2.3)),
        };
        let (content, initial) = face.picture(tree, place);
        self.button(content, size).draw(move |_, _, painter| {
            let room = painter.rect();
            face.body(painter, room, Corners::all(u(0.4)));
            face.initial(painter, place, &initial);
            let words = |from: f32, to: f32| Rect {
                min: Vec2::new(room.min.x + from, room.min.y),
                max: Vec2::new(room.min.x + to, room.max.y),
            };
            let mut style = kit::letters(painter, "HudSmall");
            style.color = COLORS.text.with_alpha(face.alpha());
            kit::write(
                painter,
                words(u(2.7), u(11.8)),
                &face.name,
                style,
                Align::Start,
            );
            write(
                painter,
                words(u(12.0), u(13.8)),
                &face.count,
                "HudName",
                face.alpha(),
            );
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
            let mut line = row().gap(room.between_actions());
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
        what: String::new(),
        count: String::new(),
        icon: slot.icon.clone(),
        key: shown.keys.get(place).cloned().unwrap_or_default(),
        is_usable: slot.is_usable,
        is_on: own.is_some() && own == shown.armed.or(shown.now),
        is_bare: own == Some(Use::Attack),
    };
    let (pressed, tip) = (slot.clone(), slot.clone());
    let button = face
        .element(tree, size)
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
                what: String::new(),
                count: String::new(),
                icon: power.icon.clone(),
                key: String::new(),
                is_usable: power.is_usable(),
                is_on: Some(spell) == tiers.spell,
                is_bare: false,
            };
            let line = power.line;
            column = column.child(
                face.element(tree, Vec2::splat(size.x.max(u(2.6))))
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
                room: Room::now(tree),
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
            let room = shown.room;
            let inner = room.inner();
            let most = (inner + room.between) / count as f32 - room.between;
            if most > u(LEAST) {
                // They end where the slots of the actions do. Each has its word over it, and a number more in it.
                let high = room.foot - room.top - u(1.0);
                let wide = (most - u(0.3)).clamp(u(LEAST), u(MOST));
                let slot = Vec2::new(wide, (high - u(1.75)).min(wide * 1.6));
                let head = high - slot.y;
                let whole = Vec2::new(slot.x, slot.y + head);
                let gap = room.spread(inner, count, slot.x);
                return in_panel(tree, shown, (count, whole, gap), move |face, tree| {
                    face.under(tree, slot, head)
                });
            }
            // In a small window there is no room for that, and more than four are in two rows.
            let rows = if count > 4 { 2 } else { 1 };
            let columns = count.div_ceil(rows);
            let wide = (inner + room.between) / columns.max(3) as f32 - room.between;
            let high =
                (room.foot - room.top - u(1.0) - room.between * (rows - 1) as f32) / rows as f32;
            let size = Vec2::new(wide.min(u(6.2)), high.min(u(5.2)));
            in_panel(
                tree,
                shown,
                (columns, size, room.between),
                move |face, tree| face.tile(tree, size),
            )
        },
    )
}

/// The narrowest slot that has its words over it.
const LEAST: f32 = 2.1;
/// The widest slot of a thing.
const MOST: f32 = 4.0;

/// The panel with everything that is at hand, each as `draw` has it. So many of them are beside each other, so large, and with so
/// much between them.
fn in_panel(
    tree: &Tree,
    shown: &Things,
    (columns, size, gap): (usize, Vec2, f32),
    draw: impl Fn(&Face, &Tree) -> Element<ButtonBox>,
) -> Child {
    let room = shown.room;
    let mut table = grid(columns)
        .gap(gap, room.between)
        .align_x(Align::Center)
        .align_y(Align::Center);
    for (kind, key) in shown.kinds.iter().zip(&shown.keys) {
        table = table.child(kind_of(tree, kind, key, shown.armed, size, &draw));
    }
    if let Some((is_on, why)) = shown.stealth {
        table = table.child(stealth(tree, is_on, why, &shown.stealth_key, &draw));
    }
    let spot = room.things();
    let panel = spot.panel("HudSheet", 0.0, beside(room.pad, table));
    around().put(&spot, panel).into()
}

fn stealth(
    tree: &Tree,
    is_on: bool,
    why: &'static str,
    key: &str,
    draw: impl Fn(&Face, &Tree) -> Element<ButtonBox>,
) -> Element<ButtonBox> {
    let face = Face {
        name: "Stealth".to_owned(),
        what: "Stealth".to_owned(),
        count: if is_on { "On" } else { "Off" }.to_owned(),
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
    draw(&face, tree)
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
        what: kind.does().to_owned(),
        count: thing.count.to_string(),
        icon: thing.icon.clone(),
        key: key.to_owned(),
        is_usable: thing.count > 0 && !kind.things.is_empty(),
        is_on,
        is_bare: false,
    }
}

fn kind_of(
    tree: &Tree,
    kind: &Kind,
    key: &str,
    armed: Option<Use>,
    size: Vec2,
    draw: impl Fn(&Face, &Tree) -> Element<ButtonBox>,
) -> Element<Plain> {
    let thing = &kind.thing;
    let mut tip = vec![thing.name.clone()];
    if thing.count != kind.total {
        tip.push(format!("{} of {} such things", thing.count, kind.total));
    }
    if thing.is_hostile {
        tip.push("Click to aim".to_owned());
    } else if !thing.is_self_only {
        tip.push("Right click to give it to someone in the party".to_owned());
    }
    let own = kind.clone();
    let face = face_of(kind, thing, key, is_armed(thing, armed));
    let button = draw(&face, tree)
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
            let face = face_of(&kind, thing, "", thing.key == kind.thing.key);
            let (word, chosen) = (kind.word, thing.clone());
            line = line.child(
                face.line(tree)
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

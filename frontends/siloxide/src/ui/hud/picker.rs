// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands on the action bar, to change it (`bar_picker.gd`): with a click on a card and one on a slot, by dragging,
//! or with the key of a slot while the mouse is on a card.

use siloxide::input::MouseButton;
use siloxide::prelude::*;

use super::bar::{Bars, Deed, Known, SLOTS, Section, Slot, mode_label};
use super::fight::{Fight, with_fight};
use super::slots::key_text;
use crate::keys;
use crate::play::Play;
use crate::ui::theme::{self, COLORS, SIZE, draw_box};
use crate::ui::tips::Tip;
use crate::ui::{Page, Screens, icons, kit, modal_of_panels, open as open_page, section_title};

const WIDE: f32 = 58.0 * SIZE;
/// The slots stand in two rows, so that there is room for all of a name.
const SLOT: Vec2 = Vec2::new(10.7 * SIZE, 3.6 * SIZE);
const IN_A_ROW: usize = 5;
const CARD: Vec2 = Vec2::new(18.0 * SIZE, 3.5 * SIZE);
const HINT: &str = "Point at an action and press the key it should have, or drag it onto a slot. \
    Right-click a slot to clear it.";
/// What is over and under the list, and the least and the most that is left for the list.
const BESIDE: f32 = 30.6 * SIZE;
const LIST: [f32; 2] = [6.0 * SIZE, 23.0 * SIZE];
const SECTIONS: [(Section, &str); 3] = [
    (Section::Attack, "Attacks"),
    (Section::Hostile, "Force: against enemies"),
    (Section::Support, "Force: support"),
];

/// What the player has picked up. A resource of the tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picking {
    card: Option<Deed>,
    slot: Option<usize>,
    /// The card that the mouse is on.
    hovered: Option<Deed>,
}

/// What is dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    Card(Deed),
    Slot(usize, Deed),
}

pub fn open(tree: &mut Tree) {
    let has_leader = tree
        .resource::<Fight>()
        .is_some_and(|fight| fight.leader.is_some());
    if has_leader {
        tree.insert_resource(Picking::default());
        open_page(tree, Some(Page::Bar));
    }
}

/// Escape first puts down what was picked up. Returns whether there was anything.
pub fn put_down(tree: &mut Tree) -> bool {
    let picking = tree.resource_mut::<Picking>();
    picking.is_some_and(|picking| picking.card.take().is_some() | picking.slot.take().is_some())
}

/// Change the bar of the leader.
fn change(tree: &mut Tree, act: impl FnOnce(&mut Bars, &str, &Known, bool)) {
    tree.with_resource::<Bars, _>(|bars, tree| {
        with_fight(tree, |fight, play, _| {
            let known = Known::of(&play.stepper);
            act(bars, &fight.who, &known, fight.is_fighting);
            fight.wake();
        });
    });
    tree.insert_resource(Picking::default());
}

fn assign(tree: &mut Tree, slot: usize, deed: Deed) {
    change(tree, |bars, who, known, in_fight| {
        bars.assign(who, known, in_fight, slot, deed);
    });
}

/// The key of a slot puts the card there that the mouse is on.
pub fn press_digit(tree: &mut Tree, slot: usize) {
    let hovered = tree
        .resource::<Picking>()
        .and_then(|picking| picking.hovered);
    if let Some(deed) = hovered {
        assign(tree, slot, deed);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    window: Vec2,
    name: String,
    slots: Vec<Slot>,
    cards: Vec<Slot>,
    keys: Vec<String>,
    is_own: bool,
    card: Option<Deed>,
    slot: Option<usize>,
}

fn watch(tree: &Tree) -> Option<Shown> {
    let (fight, play) = (tree.resource::<Fight>()?, tree.resource::<Play>()?);
    let (bars, picking) = (tree.resource::<Bars>()?, tree.resource::<Picking>()?);
    let row = fight.leader.as_ref()?;
    let known = Known::of(&play.stepper);
    let name = match (row.name.is_empty(), row.player) {
        (false, _) => row.name.clone(),
        (true, true) => "Unnamed".to_owned(),
        (true, false) => String::new(),
    };
    Some(Shown {
        window: tree.ui_size(),
        name,
        slots: bars
            .clone()
            .slots(&fight.who, &known, fight.is_fighting, true),
        cards: bars.all(&fight.who, &known),
        keys: (0..SLOTS)
            .map(|place| key_text(tree, &keys::slot(place)))
            .collect(),
        is_own: bars.is_own(&fight.who),
        card: picking.card,
        slot: picking.slot,
    })
}

pub fn screen() -> Element<Center> {
    let content = follow(watch, |tree, shown| match shown {
        Some(shown) => build(tree, shown),
        None => column(),
    });
    modal_of_panels(WIDE, column().child(content.expand_x()))
        .name("bar picker")
        .drop_target::<Held>(
            |_, _, held, _| matches!(held, Held::Slot(..)),
            |tree, _, held, _| {
                if let Held::Slot(slot, _) = *held {
                    change(tree, |bars, who, known, in_fight| {
                        bars.clear(who, known, in_fight, slot);
                    });
                }
            },
        )
}

fn name_of(shown: &Shown, deed: Deed) -> String {
    let all = shown.slots.iter().chain(&shown.cards);
    let known = all
        .filter(|slot| slot.deed == Some(deed))
        .map(|slot| &slot.label);
    known.into_iter().next().cloned().unwrap_or_default()
}

fn status(shown: &Shown) -> String {
    match (shown.card, shown.slot) {
        (Some(card), _) => {
            let name = name_of(shown, card);
            format!("{name} picked up: click a slot, or press its key.")
        }
        (None, Some(slot)) => {
            let key = shown.keys.get(slot).cloned().unwrap_or_default();
            format!("Slot {key} picked: click a card, or another slot to swap.")
        }
        (None, None) => HINT.to_owned(),
    }
}

fn build(tree: &Tree, shown: &Shown) -> Element<Column> {
    let head = row()
        .gap(SIZE * 0.8)
        .child(label("Action bar").style("Heading"))
        .child(label(&shown.name).style("Name").align_y(Align::Center));
    let slots = shown
        .slots
        .iter()
        .enumerate()
        .map(|(place, slot)| slot_of(tree, place, slot, shown));
    let slots = grid(IN_A_ROW)
        .gap(SIZE * 0.35, SIZE * 0.35)
        .align_x(Align::Center)
        .children(slots.collect::<Vec<_>>());
    let mut list = column().gap(SIZE * 0.35).expand_x();
    for (section, title) in SECTIONS {
        let cards: Vec<_> = shown
            .cards
            .iter()
            .filter(|card| card.section == section)
            .map(|card| card_of(tree, card, shown))
            .collect();
        if !cards.is_empty() {
            list = list
                .child(section_title(title))
                .child(grid(3).gap(SIZE * 0.35, SIZE * 0.35).children(cards));
        }
    }
    let foot = row()
        .gap(SIZE * 0.5)
        .child(
            button("Reset to automatic")
                .style("Choice")
                .disabled(!shown.is_own)
                .on_press(|tree, _| change(tree, |bars, who, _, _| bars.reset(who))),
        )
        .child(spacer())
        .child(
            button("Close")
                .style("Choice")
                .on_press(|tree, _| open_page(tree, None)),
        );
    let is_held = shown.card.is_some() || shown.slot.is_some();
    // What is on the bar, what there is to choose from, and what can be done, each on a panel of its own.
    let now = column()
        .gap(SIZE * 0.55)
        .expand_x()
        .child(head)
        .child(slots)
        .child(
            label(&status(shown))
                .style(if is_held { "Strong" } else { "Faint" })
                .wrap(Wrap::WordSmart)
                .name("status"),
        );
    let all = scroll_down()
        .min_size(0.0, (shown.window.y - BESIDE).clamp(LIST[0], LIST[1]))
        .child(list);
    column()
        .gap(SIZE * 0.6)
        .expand_x()
        .child(panel().style("Frame").expand_x().child(now))
        .child(panel().style("Frame").expand_x().child(all))
        .child(panel().style("Frame").expand_x().child(foot))
}

fn preview(name: &str) -> Element<Panel> {
    panel().style("Chip").child(label(name).style("Gold"))
}

fn slot_of(tree: &Tree, place: usize, slot: &Slot, shown: &Shown) -> Element<ButtonBox> {
    let icon = icons::icon(tree, slot.icon.as_deref(), 2.6 * SIZE);
    let mut content = plain().min_size(SLOT.x, SLOT.y).untouchable();
    if let Some(icon) = icon {
        let side = 2.6 * SIZE;
        content = content.child(icon.at(SIZE * 1.5, (SLOT.y - side) / 2.0, side, side));
    }
    let from = SIZE * 4.3;
    let words = label(&slot.label)
        .style("HudNumber")
        .balanced()
        .shrink_to(0.8)
        .max_lines(2)
        .ellipsis();
    let words = column()
        .child(spacer())
        .child(words.expand_x())
        .child(spacer());
    content = content.child(words.at(from, 0.0, SLOT.x - from - SIZE * 0.4, SLOT.y));
    let is_picked = shown.slot == Some(place);
    let key = shown.keys.get(place).cloned().unwrap_or_default();
    let (caption, deed) = (slot.label.clone(), slot.deed);
    let name = slot.label.clone();
    let shown_name = format!("slot {}", place + 1);
    let mut button = button_box(content)
        .style("Bare")
        .name(&shown_name)
        .label(&format!("{shown_name}: {caption}"))
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let is_hot = painter.is_hovered() || painter.is_focused();
            let (fill, line) = match (is_picked, is_hot) {
                (true, _) => (theme::COLORS.chosen, COLORS.highlight),
                (false, true) => (theme::COLORS.over, COLORS.label),
                (false, false) => (COLORS.cell, COLORS.line),
            };
            draw_box(painter.canvas, room, SIZE * 0.45, fill, line);
            let style = kit::letters(painter, "HudKey");
            let corner = Rect {
                min: room.min + Vec2::new(SIZE * 0.45, 0.0),
                max: Vec2::new(room.min.x + SIZE * 1.6, room.max.y),
            };
            painter.text_in(corner, &key, style, Align::Start);
        })
        .on_click(move |tree, _, click| {
            let picking = tree.resource::<Picking>().cloned().unwrap_or_default();
            if click.button == MouseButton::Right {
                if deed.is_some() {
                    change(tree, |bars, who, known, in_fight| {
                        bars.clear(who, known, in_fight, place);
                    });
                }
                return;
            }
            match (picking.card, picking.slot) {
                (Some(card), _) => assign(tree, place, card),
                (None, Some(other)) if other == place => _ = put_down(tree),
                (None, Some(other)) => change(tree, |bars, who, known, in_fight| {
                    bars.swap(who, known, in_fight, other, place);
                }),
                (None, None) => {
                    if let Some(picking) = tree.resource_mut::<Picking>() {
                        picking.slot = Some(place);
                    }
                }
            }
        })
        .drop_target::<Held>(
            move |_, _, held, _| !matches!(held, Held::Slot(from, _) if *from == place),
            move |tree, _, held, _| match *held {
                Held::Card(deed) => assign(tree, place, deed),
                Held::Slot(from, _) => change(tree, |bars, who, known, in_fight| {
                    bars.swap(who, known, in_fight, from, place);
                }),
            },
        );
    if let Some(deed) = deed {
        button = button
            .drag(move |_, _, _| Some(Drag::new(Held::Slot(place, deed)).preview(preview(&name))));
    }
    button
}

/// What is said below the name on a card.
fn note(card: &Slot) -> String {
    match card.deed {
        Some(Deed::Attack) => "Weapon attack".to_owned(),
        Some(Deed::Mode(_)) if card.is_usable => "Attack mode".to_owned(),
        Some(Deed::Mode(_)) => "Not with this weapon".to_owned(),
        Some(Deed::Power(_)) => {
            let cost = card.power().map_or(0, |power| power.cost);
            format!("Costs {cost} Force")
        }
        None => String::new(),
    }
}

fn card_of(tree: &Tree, card: &Slot, shown: &Shown) -> Element<ButtonBox> {
    let deed = card.deed.unwrap_or(Deed::Attack);
    let title = match deed {
        Deed::Mode(mode) if card.label.is_empty() => mode_label(mode).to_owned(),
        _ => card.label.clone(),
    };
    let place = shown.slots.iter().position(|slot| slot.deed == Some(deed));
    let place = place.and_then(|place| shown.keys.get(place));
    let on_bar = place.map(|key| format!("Key {key}")).unwrap_or_default();
    let icon = icons::icon(tree, card.icon.as_deref(), 2.3 * SIZE);
    let mut content = plain().min_size(CARD.x, CARD.y).untouchable();
    if let Some(icon) = icon {
        let side = 2.3 * SIZE;
        content = content.child(icon.at(SIZE * 0.5, (CARD.y - side) / 2.0, side, side));
    }
    let is_picked = shown.card == Some(deed);
    let (name, sub, tip) = (title.clone(), note(card), card.clone());
    let dragged = title.clone();
    button_box(content)
        .style("Bare")
        .name(&title)
        .label(&title)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            let is_hot = painter.is_hovered() || painter.is_focused();
            let (fill, line) = match (is_picked, is_hot) {
                (true, _) => (theme::COLORS.chosen, COLORS.highlight),
                (false, true) => (theme::COLORS.over, COLORS.label),
                (false, false) => (theme::COLORS.cell, COLORS.line),
            };
            draw_box(painter.canvas, room, SIZE * 0.45, fill, line);
            let left = room.min.x + SIZE * 3.2;
            let (top, middle) = (room.min.y + SIZE * 0.45, room.center().y);
            let style = kit::letters(painter, "Strong");
            let upper = Rect {
                min: Vec2::new(left, top),
                max: Vec2::new(room.max.x - 4.0, middle),
            };
            kit::write(painter, upper, &name, style, Align::Start);
            let mut style = kit::letters(painter, "HudSmall");
            style.color = COLORS.text_2;
            let lower = Rect {
                min: Vec2::new(left, middle + 2.0),
                max: Vec2::new(room.max.x - 6.0, room.max.y - SIZE * 0.4),
            };
            let taken = kit::lay(painter, &on_bar, style).size().x;
            let mut first = lower;
            first.max.x -= taken + SIZE * 0.4;
            kit::write(painter, first, &sub, style, Align::Start);
            style.color = COLORS.label;
            kit::write(painter, lower, &on_bar, style, Align::End);
        })
        .tooltip_with(move |tree, node| {
            let stepper = tree.resource::<Play>().map(|play| &play.stepper);
            if let Some(tip) = stepper.and_then(|stepper| Tip::slot(stepper, &tip)) {
                tip.add(tree, node);
            }
        })
        .on::<MouseEntered>(move |tree, _, _| {
            if let Some(picking) = tree.resource_mut::<Picking>() {
                picking.hovered = Some(deed);
            }
        })
        .on::<MouseExited>(move |tree, _, _| {
            let picking = tree.resource_mut::<Picking>();
            if let Some(picking) = picking.filter(|picking| picking.hovered == Some(deed)) {
                picking.hovered = None;
            }
        })
        .drag(move |_, _, _| Some(Drag::new(Held::Card(deed)).preview(preview(&dragged))))
        .on_press(move |tree, _| {
            let picking = tree.resource::<Picking>().cloned().unwrap_or_default();
            if let Some(slot) = picking.slot {
                assign(tree, slot, deed);
            } else if let Some(now) = tree.resource_mut::<Picking>() {
                now.card = (picking.card != Some(deed)).then_some(deed);
            }
        })
}

/// Whether it is open.
#[must_use]
pub fn is_open(tree: &Tree) -> bool {
    let page = tree.resource::<Screens>().and_then(Screens::page);
    page == Some(Page::Bar)
}

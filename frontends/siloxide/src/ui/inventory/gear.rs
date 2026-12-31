// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone wears, on both sides of them: their weapons and the party on the left, the rest on the right.

use cotoroid_core::items::slots;
use cotoroid_frontend::stepper::OffHandState;
use siloxide::prelude::*;

use super::{Shelf, Thing, change, look_for, slot_title};
use crate::play::Play;
use crate::ui::bay::{Around, Frame, GAP, Put, RAIL, Side, Spot, around};
use crate::ui::item_tip::About;
use crate::ui::kit::{Curves, face, share, u};
use crate::ui::theme::{COLORS, THICK, THIN};
use crate::ui::thing_model::{self, Model};
use crate::ui::{Screens, glyphs, hud, icons, member};

/// How the left side is shared out: who it is, the two weapons and the party.
const LEFT: [f32; 4] = [7.4, 12.2, 12.2, 10.4];
const LEFT_TIGHT: [f32; 4] = [9.6, 9.6, 9.6, 12.0];
/// What is on the right, row by row.
const RIGHT: [[Option<u8>; 2]; 4] = [
    [Some(slots::HEAD), Some(slots::IMPLANT)],
    [Some(slots::BODY), Some(slots::HANDS)],
    [Some(slots::LEFT_ARM), Some(slots::RIGHT_ARM)],
    [Some(slots::BELT), None],
];
/// The most of a page's width that the outer tiles have.
const OUTER: f32 = 0.12;
/// The same where there is little room, and none for the pictures if a name has two lines.
const TIGHT: f32 = 0.155;

/// The outline that is shown in an empty slot.
fn glyph(slot: u8) -> &'static str {
    match slot {
        slots::HEAD => "head",
        slots::IMPLANT => "implant",
        slots::BODY => "body",
        slots::HANDS => "hands",
        slots::LEFT_ARM => "leftarm",
        slots::RIGHT_ARM => "rightarm",
        slots::BELT => "belt",
        slots::LEFT_WEAPON => "leftweapon",
        _ => "rightweapon",
    }
}

fn left(at: usize) -> Spot {
    let last = LEFT.len() - 1;
    Spot::beside(Side::Left, move |frame| {
        let [top, bottom] = frame.part(if frame.is_tight() { &LEFT_TIGHT } else { &LEFT }, at);
        Rect {
            min: Vec2::new(frame.left + frame.margin(), top),
            max: Vec2::new(0.0, bottom),
        }
    })
    .broad([at == 0, false, false, at == last])
}

fn outer_share(frame: &Frame) -> f32 {
    let is_narrow = (frame.right - frame.left) / frame.height() < 1.7;
    if is_narrow || frame.is_tight() {
        TIGHT
    } else {
        OUTER
    }
}

/// Where the tile of a row and a column is.
fn right(row: usize, is_outer: bool) -> Spot {
    let range = move |frame: &Frame| {
        let [top, bottom] = frame.part(&[1.0; 4], row);
        let outer = frame.right - frame.margin();
        let split = outer - (frame.right - frame.left) * outer_share(frame);
        let [from, to] = if is_outer {
            [split, outer]
        } else {
            [0.0, split - u(GAP)]
        };
        Rect {
            min: Vec2::new(from, top),
            max: Vec2::new(to, bottom),
        }
    };
    if is_outer {
        Spot::straight(range).broad([false, row == 0, row == 3, false])
    } else {
        Spot::beside(Side::Right, range)
    }
}

/// What is in one of the slots.
#[derive(Debug, Clone, PartialEq)]
struct Worn {
    thing: Option<Thing>,
    model: Option<Model>,
    /// Why there is nothing, if that has a reason.
    note: &'static str,
}

fn worn(tree: &Tree, slot: u8) -> Option<Worn> {
    let (shelf, play) = (tree.resource::<Shelf>()?, tree.resource::<Play>()?);
    let member = shelf.member?;
    let thing = shelf.worn_in(slot).cloned();
    let model = thing
        .as_ref()
        .and_then(|thing| thing_model::of(play, member, slot, thing));
    let is_double = slot == slots::LEFT_WEAPON
        && play.stepper.off_hand_of(member) == OffHandState::DoubleWeapon;
    Some(Worn {
        note: if is_double && thing.is_none() {
            "Held by the double weapon"
        } else {
            ""
        },
        thing,
        model,
    })
}

pub fn gear() -> Element<Around> {
    let mut all = around()
        .put(&left(0), left(0).panel("Sheet", u(0.7), who()))
        .put(&bars(), vitals())
        .put(&left(1), slot_at(&left(1), slots::RIGHT_WEAPON))
        .put(&left(2), slot_at(&left(2), slots::LEFT_WEAPON));
    for (row, own) in RIGHT.iter().enumerate() {
        for (column, slot) in own.iter().enumerate() {
            let spot = right(row, column == 1);
            all = match slot {
                Some(slot) => all.put(&spot, slot_at(&spot, *slot)),
                None => all.put(&spot, to_pack(&spot)),
            };
        }
    }
    all.put(&left(3), left(3).panel("Sheet", u(0.5), party()))
}

/// Who it is.
fn who() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let member = member(tree)?;
            let sheet = play.stepper.character_sheet(member);
            let level = sheet.map(|sheet| {
                let class = sheet
                    .classes
                    .last()
                    .map(|class| cotoroid_frontend::stepper::row_display(&class.class));
                format!("Level {}, {}", sheet.level, class.unwrap_or_default())
            });
            Some((hud::name_of(play, member), level.unwrap_or_default()))
        },
        |_, who| {
            let (name, level) = who.clone().unwrap_or_default();
            column()
                .gap(u(0.1))
                .align_y(Align::Center)
                .child(label(&name).style("Person").ellipsis().name("person"))
                .child(label(&level).style("Second").ellipsis())
        },
    )
}

/// Over the shoulders of whoever stands in the bay.
fn bars() -> Spot {
    Spot::straight(|frame| {
        let top = frame.top() + u(1.0);
        let middle = frame.middle().x;
        // Inside the bars, which come together towards the top.
        let half = frame.right_at(RAIL, 0.0, top + u(0.6)) - middle - u(1.1);
        Rect {
            min: Vec2::new(middle - half, top),
            max: Vec2::new(middle + half, top + u(4.0)),
        }
    })
}

/// How much vitality and Force they have, in figures. The curves beside them show the same.
fn vitals() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let sheet = play.stepper.character_sheet(member(tree)?)?;
            Some([
                (sheet.hit_points, sheet.max_hit_points),
                (sheet.force_points, sheet.max_force_points),
            ])
        },
        |_, vitals| {
            let [vitality, force] = vitals.unwrap_or_default();
            let part = |name: &str, (now, most): (i32, i32), align: Align| {
                column()
                    .child(label(name).style("Caption").align_x(align))
                    .child(
                        row()
                            .gap(u(0.35))
                            .align_x(align)
                            .child(label(&now.to_string()).style("Value"))
                            .child(
                                label(&format!("/ {most}"))
                                    .style("Second")
                                    .align_y(Align::End),
                            ),
                    )
            };
            let mut line = row()
                .untouchable()
                .child(part("Vitality", vitality, Align::Start))
                .child(spacer());
            if force.1 > 0 {
                line = line.child(part("Force", force, Align::End));
            }
            line
        },
    )
}

/// Words of no more lines than these.
fn short(words: Element<Label>, lines: usize) -> Element<Label> {
    if lines == 1 {
        words
    } else {
        words.balanced().max_lines(lines)
    }
}

fn is_tight(tree: &Tree) -> bool {
    Frame::of(tree.ui_size()).is_tight()
}

/// A slot with what is in it. Pressing it leads to what else could be.
fn slot_at(spot: &Spot, slot: u8) -> Element<Follow> {
    let spot = spot.clone();
    follow(
        move |tree| (worn(tree, slot), is_tight(tree)),
        move |tree, (worn, _)| {
            let lines = if is_tight(tree) { 1 } else { 2 };
            let is_weapon = [slots::RIGHT_WEAPON, slots::LEFT_WEAPON].contains(&slot);
            let thing = worn.as_ref().and_then(|worn| worn.thing.clone());
            let model = worn.as_ref().and_then(|worn| worn.model.clone());
            let note = worn.as_ref().map_or("", |worn| worn.note);
            let name = thing.as_ref().map(|thing| thing.good.name.clone());

            // The thing itself, or what goes there.
            let icon = thing.as_ref().and_then(|thing| thing.icon.as_deref());
            let picture: Child = match (&model, &thing) {
                (Some(model), _) => thing_model::view(model).expand().into(),
                (None, Some(_)) => match icons::known(tree, icon) {
                    Some(icon) => named_picture(&icon, u(3.0), u(3.0)).expand().into(),
                    None => plain().expand().into(),
                },
                (None, None) => plain()
                    .expand()
                    .untouchable()
                    .draw(move |_, _, painter| {
                        let room = painter.rect();
                        let side = room.size().min_element().min(u(4.4));
                        let place = Rect::from_center(room.center(), Vec2::splat(side));
                        let faint = COLORS.label.with_alpha(150);
                        glyphs::draw(painter.canvas, glyph(slot), place, faint);
                    })
                    .into(),
            };
            let words = match (&name, note) {
                (Some(name), _) => short(label(name).style("Item"), lines),
                (None, "") => label("Empty").style("Second"),
                (None, note) => short(label(note).style("Second"), lines),
            };
            let words = words.ellipsis().expand_x();
            let below: Child = match &thing {
                Some(thing) if is_weapon && !thing.worth.is_empty() => row()
                    .gap(u(0.8))
                    .child(words)
                    .child(
                        label(&format!("{} damage", thing.worth))
                            .style("Second")
                            .align_y(Align::End),
                    )
                    .into(),
                _ => words.into(),
            };
            let content = column()
                .gap(u(0.2))
                .child(
                    // The picture has the room beside the small words as well.
                    margin(0.0).expand().child(picture).child(
                        label(slot_title(slot))
                            .style("Caption")
                            .align_y(Align::Start),
                    ),
                )
                .child(below);
            let tile = button_box(spot.inside(u(0.75), content))
                .style("Cell")
                .name(slot_title(slot))
                .label(&format!(
                    "{}: {}",
                    slot_title(slot),
                    name.as_deref().unwrap_or("Empty")
                ))
                .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot)));
            let tile = spot.shape(tile);
            match thing {
                Some(thing) => tell(tile, thing, slot),
                None => tile,
            }
        },
    )
}

/// Tell more of what is worn when the mouse rests on it.
fn tell<W: Widget>(tile: Element<W>, thing: Thing, slot: u8) -> Element<W> {
    tile.tooltip_with(move |tree, tip| {
        let member = member(tree);
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        let about = About::thing(play, member, &thing, Some(slot), None);
        about.element().add(tree, tip);
    })
}

fn to_pack(spot: &Spot) -> Element<ButtonBox> {
    let count = follow(
        |tree| {
            let shelf = tree.resource::<Shelf>();
            shelf.map_or(0, |shelf| shelf.pack.len())
        },
        |_, count| {
            let ink = Style::default().text(COLORS.on_highlight);
            let things = if *count == 1 { "item" } else { "items" };
            label(&format!("{count} {things}"))
                .style("Faint")
                .look(ink)
                .text_align(Align::Center)
        },
    );
    let ink = Style::default().text(COLORS.on_highlight);
    let words = column()
        .align_y(Align::Center)
        .child(
            label("Open the pack")
                .style("Item")
                .look(ink)
                .balanced()
                .text_align(Align::Center),
        )
        .child(count);
    let tile = button_box(spot.inside(u(0.7), words))
        .style("MainCell")
        .name("to the pack")
        .label("Open the pack")
        .on_press(|tree, _| change(tree, |shelf| shelf.is_pack = true));
    spot.shape(tile)
}

/// Everyone in the party, to look at the things of another one.
fn party() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let chosen = member(tree);
            let party = play.stepper.party_members().into_iter().map(|one| {
                let sheet = play.stepper.character_sheet(one.actor);
                let curves = sheet.map(|sheet| Curves {
                    vitality: share(sheet.hit_points, sheet.max_hit_points),
                    force: (sheet.max_force_points > 0)
                        .then(|| share(sheet.force_points, sheet.max_force_points)),
                });
                (
                    one.actor,
                    hud::name_of(play, one.actor),
                    one.index.and_then(|index| hud::portrait(play, index)),
                    curves.unwrap_or_default(),
                    chosen == Some(one.actor),
                )
            });
            Some((party.collect::<Vec<_>>(), is_tight(tree)))
        },
        |tree, party| {
            let party = party.as_ref().map(|(party, _)| party);
            let faces = party
                .into_iter()
                .flatten()
                .map(|(id, name, portrait, curves, is_on)| {
                    let (id, is_on) = (*id, *is_on);
                    let first = name.split_whitespace().next().unwrap_or(name);
                    let style = if is_on { "GoldStrong" } else { "Strong" };
                    let content = column()
                        .untouchable()
                        .align_y(Align::Center)
                        .child(center().expand_y().child(face(
                            tree,
                            name,
                            portrait.as_deref(),
                            u(if is_tight(tree) { 5.0 } else { 6.6 }),
                            Some(*curves),
                            is_on,
                        )))
                        .child(
                            label(first)
                                .style(style)
                                .ellipsis()
                                .text_align(Align::Center),
                        );
                    button_box(content)
                        .style("Bare")
                        .name(name)
                        .label(name)
                        .expand_x()
                        .draw(|_, _, painter| {
                            let room = painter.rect();
                            if painter.is_hovered() {
                                painter.canvas.fill_rect(room, COLORS.over);
                            }
                            let _ = (THICK, THIN);
                            crate::ui::kit::Looks::focus(painter, room);
                        })
                        .on_press(move |tree, _| {
                            if let Some(screens) = tree.resource_mut::<Screens>() {
                                screens.member = Some(id);
                            }
                        })
                });
            row().gap(u(0.2)).children(faces)
        },
    )
}

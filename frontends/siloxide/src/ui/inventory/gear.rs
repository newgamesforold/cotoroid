// SPDX-License-Identifier: GPL-3.0-or-later
//! What someone wears, on both sides of their figure.

use siloxide::prelude::*;

use super::{Shelf, Thing, change, look_for, slot_title, use_up};
use crate::play::Play;
use crate::ui::item_tip::About;
use crate::ui::kit::Ink;
use crate::ui::kit::{self, Tile, WideTile, u};
use crate::ui::theme::DIM;
use crate::ui::{member, section_title};
use cotoroid_core::items::slots;
use cotoroid_frontend::stepper::OffHandState;

/// How large a tile is.
const TILE: f32 = 4.4;
/// How many things to use are shown.
const QUICK: usize = 6;

/// The other slots, by where they are on the body.
const GROUPS: [(&str, &[u8]); 4] = [
    ("Head", &[slots::HEAD, slots::IMPLANT]),
    ("Body", &[slots::BODY]),
    (
        "Hands & arms",
        &[slots::HANDS, slots::LEFT_ARM, slots::RIGHT_ARM],
    ),
    ("Belt", &[slots::BELT]),
];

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

/// Tell what is worn when the mouse rests on it.
fn tell<W: Widget>(
    tile: Element<W>,
    thing: &Thing,
    slot: Option<u8>,
    note: &'static str,
) -> Element<W> {
    let thing = thing.clone();
    tile.tooltip_with(move |tree, tip| {
        let member = member(tree);
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        let mut about = About::thing(play, member, &thing, slot, None);
        about.note = note.to_owned();
        about.element().add(tree, tip);
    })
}

/// The weapons, what the member can do with all of it, and the way to the pack.
pub fn left(_: &mut Tree) -> Child {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>()?;
        let play = tree.resource::<Play>()?;
        let hands = [slots::RIGHT_WEAPON, slots::LEFT_WEAPON];
        let hands = hands.map(|slot| (slot, shelf.worn_in(slot).cloned()));
        let is_double = shelf
            .member
            .is_some_and(|member| play.stepper.off_hand_of(member) == OffHandState::DoubleWeapon);
        let numbers = shelf.member.and_then(|member| {
            let sheet = play.stepper.character_sheet(member)?;
            Some([
                ("Defence", sheet.defence.to_string()),
                ("Level", sheet.level.to_string()),
                ("Melee attack", format!("{:+}", sheet.melee_attack_bonus)),
                ("Ranged attack", format!("{:+}", sheet.ranged_attack_bonus)),
                (
                    "Vitality",
                    format!("{}/{}", sheet.hit_points, sheet.max_hit_points),
                ),
                (
                    "Force",
                    format!("{}/{}", sheet.force_points, sheet.max_force_points),
                ),
            ])
        });
        Some((hands, is_double, numbers, shelf.pack.len()))
    };
    follow(watch, |tree, shown| {
        let Some((hands, is_double, numbers, count)) = shown else {
            return column();
        };
        let mut all = column()
            .gap(u(0.5))
            .expand()
            .child(section_title("Weapons"));
        for (slot, thing) in hands {
            let slot = *slot;
            let below = match thing {
                Some(thing) => thing.good.kind(),
                None if slot == slots::LEFT_WEAPON && *is_double => {
                    "The other end of the double weapon".to_owned()
                }
                None => String::new(),
            };
            let tile = WideTile {
                caption: slot_title(slot).to_owned(),
                name: thing.as_ref().map(|thing| thing.good.name.clone()),
                below,
                icon: thing.as_ref().and_then(|thing| thing.icon.clone()),
                glyph: glyph(slot),
                ..WideTile::default()
            };
            let tile = tile
                .element(tree, u(TILE * 1.3))
                .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot)));
            all = all.child(match thing {
                Some(thing) => tell(tile, thing, Some(slot), ""),
                None => tile,
            });
        }
        let mut table = grid(2).gap(u(1.1), u(0.4));
        for (name, value) in numbers.iter().flatten() {
            table = table.child(
                column()
                    .expand_x()
                    .child(label(value).style("Value"))
                    .child(label(name).uppercase().style("Caption")),
            );
        }
        // Where there is no room for all of it, it scrolls, and the way to the pack stays in sight.
        let all = all.child(section_title("Stats")).child(table);
        column()
            .gap(u(0.5))
            .expand()
            .child(scroll_down().expand().child(all))
            .child(
                button(&format!("Pack     {count}"))
                    .style("Primary")
                    .name("to the pack")
                    .min_height(u(3.1))
                    .expand_x()
                    .on_press(|tree, _| change(tree, |shelf| shelf.is_pack = true)),
            )
    })
    .expand()
    .into()
}

/// The rest of what is worn, and what can be used at once.
pub fn right(_: &mut Tree) -> Child {
    let watch = |tree: &Tree| {
        let shelf = tree.resource::<Shelf>()?;
        let usable = shelf.pack.iter().filter(|thing| thing.good.is_usable);
        let usable: Vec<Thing> = usable.cloned().collect();
        Some((shelf.worn.clone(), usable))
    };
    follow(watch, |tree, shown| {
        let (worn, usable) = shown.clone().unwrap_or_default();
        let mut all = column().gap(u(0.5)).expand();
        for (title, own) in GROUPS {
            let tiles = own.iter().map(|slot| {
                let slot = *slot;
                let thing = worn.iter().find(|worn| worn.0 == slot).map(|worn| &worn.1);
                let title = slot_title(slot)
                    .replace(" arm", "")
                    .replace("Left", "L arm");
                let tile = Tile {
                    name: slot_title(slot).to_owned(),
                    icon: thing.and_then(|thing| thing.icon.clone()),
                    caption: title.replace("Right", "R arm"),
                    glyph: Some(glyph(slot)),
                    ..Tile::default()
                };
                let tile = tile
                    .element(tree, u(TILE))
                    .on_press(move |tree, _| change(tree, |shelf| look_for(shelf, slot)));
                match thing {
                    Some(thing) => tell(tile, thing, Some(slot), ""),
                    None => tile.tooltip(&format!("{}: empty", slot_title(slot))),
                }
            });
            let tiles: Vec<_> = tiles.collect();
            all = all
                .child(section_title(title).align_x(Align::Center))
                .child(row().gap(u(0.5)).align_x(Align::Center).children(tiles));
        }
        let mut quick = flow().gap(u(0.4), u(0.4));
        for thing in usable.iter().take(QUICK) {
            let id = thing.good.id;
            let tile = Tile {
                name: thing.good.name.clone(),
                icon: thing.icon.clone(),
                badge: kit::badge_text(thing.good.count, thing.good.charges),
                ..Tile::default()
            };
            let tile = tile
                .element(tree, u(TILE * 0.85))
                .on_press(move |tree, _| use_up(tree, id));
            quick = quick.child(tell(tile, thing, None, "Click to use"));
        }
        if usable.len() > QUICK {
            let more = format!("+{}", usable.len() - QUICK);
            quick = quick.child(label(&more).ink(DIM).align_y(Align::Center));
        }
        if usable.is_empty() {
            quick = quick.child(label("Nothing usable in the pack").style("Faint"));
        }
        column()
            .gap(u(0.5))
            .expand()
            .child(scroll_down().expand().child(all))
            .child(section_title("Quick access").align_x(Align::Center))
            .child(quick.name("quick access").expand_x())
    })
    .expand()
    .into()
}

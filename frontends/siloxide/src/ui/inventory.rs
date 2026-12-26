// SPDX-License-Identifier: GPL-3.0-or-later
//! Things: what the party carries and wears, and what is in a box. The core owns them; the buttons ask it to move them.

use cotoroid_core::items::slots;
use cotoroid_protocol::{EntityId, ItemId, ItemView, QueueMode};
use siloxide::prelude::*;

use super::{
    close_button, complain, hud, icons, member, members, modal, section_title, with_play, workspace,
};
use crate::play::Play;

/// What can be worn, in the order of the page.
pub const WORN: [(u8, &str); 9] = [
    (slots::HEAD, "Head"),
    (slots::IMPLANT, "Implant"),
    (slots::BODY, "Body"),
    (slots::HANDS, "Hands"),
    (slots::LEFT_ARM, "Left arm"),
    (slots::RIGHT_ARM, "Right arm"),
    (slots::BELT, "Belt"),
    (slots::RIGHT_WEAPON, "Right hand"),
    (slots::LEFT_WEAPON, "Left hand"),
];

/// A thing as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thing {
    pub id: ItemId,
    pub name: String,
    pub icon: Option<String>,
    pub count: u32,
    pub about: String,
}

/// What a thing is called.
#[must_use]
pub fn name_of(item: &ItemView) -> String {
    item.text
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| item.tag.clone())
}

#[must_use]
pub fn thing(play: &Play, item: &ItemView) -> Thing {
    Thing {
        id: item.item,
        name: name_of(item),
        icon: play.stepper.item_icon_resref(item.item),
        count: item.stack,
        about: item.text.description.clone().unwrap_or_default(),
    }
}

/// A thing in a list, with what else belongs in its line.
pub fn line_of(tree: &Tree, thing: &Thing, beside: impl Into<Child>) -> Element<ButtonBox> {
    let mut line = row().gap(8.0).expand_x();
    if let Some((picture, _)) = icons::find(tree, thing.icon.as_deref()) {
        line = line.child(picture_of(siloxide::canvas::InlineImage::new(
            picture,
            Vec2::splat(30.0),
        )));
    }
    let count = if thing.count > 1 {
        format!("  ×{}", thing.count)
    } else {
        String::new()
    };
    let name = label(&format!("{}{count}", thing.name))
        .ellipsis()
        .expand_x()
        .align_y(Align::Center);
    let (item, text) = (thing.id, thing.about.clone());
    button_box(line.child(name).child(beside))
        .style("Row")
        .name(&thing.name)
        .label(&thing.name)
        .expand_x()
        .tooltip_with(move |tree, tip| about(tree, tip, item, &text))
}

/// What a thing does and what it is, once someone asks.
fn about(tree: &mut Tree, tip: NodeId, item: ItemId, text: &str) {
    // This tries the thing out on a copy of the world, so it is not done for all things at once.
    let does = tree
        .resource::<Play>()
        .map(|play| play.stepper.item_effects(item))
        .unwrap_or_default();
    let mut words = column().gap(6.0);
    for line in &does {
        words = words.child(label(line).style("Good"));
    }
    if !text.is_empty() {
        words = words.child(label(text).wrap(Wrap::WordSmart).min_width(360.0));
    }
    tree.add(tip, words);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Carried {
    thing: Thing,
    /// Where the member can wear it, and whether it can be used up.
    slots: Vec<u8>,
    is_usable: bool,
}

/// What the page shows about one of the party.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Belongings {
    member: EntityId,
    is_leader: bool,
    health: [i32; 2],
    defence: i32,
    worn: Vec<(u8, Thing)>,
    pack: Vec<Carried>,
    credits: u32,
}

fn belongings(tree: &Tree) -> Option<Belongings> {
    let play = tree.resource::<Play>()?;
    let member = member(tree)?;
    let stepper = &play.stepper;
    let sheet = stepper.character_sheet(member);
    let worn = stepper.equipment(member);
    let mut pack: Vec<Carried> = stepper
        .party_pack()
        .iter()
        .map(|(_, item)| {
            let options = stepper.item_options(member, item.item);
            let slots = options.map(|options| options.equipment).unwrap_or_default();
            Carried {
                thing: thing(play, item),
                slots: slots
                    .iter()
                    .filter(|slot| slot.legal)
                    .map(|slot| slot.slot)
                    .collect(),
                is_usable: item.usable,
            }
        })
        .collect();
    pack.sort_by_key(|carried| {
        (
            carried.slots.is_empty(),
            !carried.is_usable,
            carried.thing.name.clone(),
        )
    });
    Some(Belongings {
        member,
        is_leader: stepper.leader_id() == Some(member),
        health: sheet
            .as_ref()
            .map_or([0, 0], |sheet| [sheet.hit_points, sheet.max_hit_points]),
        defence: sheet.as_ref().map_or(0, |sheet| sheet.defence),
        worn: worn
            .iter()
            .map(|worn| (worn.slot, thing(play, &worn.item)))
            .collect(),
        pack,
        credits: stepper.credits(),
    })
}

/// The page with what the party has.
pub fn screen() -> Element<Panel> {
    let credits = follow(
        |tree| {
            tree.resource::<Play>()
                .map_or(0, |play| play.stepper.credits())
        },
        |_, credits| {
            label(&format!("{credits} credits"))
                .style("Gold")
                .name("credits")
        },
    );
    let beside = row()
        .gap(12.0)
        .expand_x()
        .child(members())
        .child(spacer())
        .child(credits)
        .child(close_button());
    // Only what the core moves changes any of this.
    let watch = |tree: &Tree| {
        let stepper = &tree.resource::<Play>()?.stepper;
        Some((stepper.item_serial(), member(tree)?, stepper.leader_id()))
    };
    let content = follow(watch, |tree, _| match &belongings(tree) {
        Some(belongings) => Child::from(
            row()
                .gap(16.0)
                .expand()
                .child(gear(tree, belongings))
                .child(pack(tree, belongings)),
        ),
        None => label("Nobody is here.").into(),
    });
    workspace("Inventory", beside, content.expand()).name("inventory")
}

fn gear(tree: &Tree, belongings: &Belongings) -> Element<Column> {
    let member = belongings.member;
    let rows = WORN.map(|(slot, title)| {
        let worn = belongings
            .worn
            .iter()
            .find(|worn| worn.0 == slot)
            .map(|worn| &worn.1);
        let content: Child = match worn {
            Some(thing) => {
                let item = thing.id;
                line_of(
                    tree,
                    thing,
                    label("Take off").style("Faint").align_y(Align::Center),
                )
                .on_press(move |tree, _| {
                    with_play(tree, |play| _ = play.stepper.unequip_for(member, item))
                })
                .into()
            }
            None => label("Nothing")
                .style("Faint")
                .expand_x()
                .align_y(Align::Center)
                .into(),
        };
        row()
            .gap(8.0)
            .min_height(38.0)
            .child(
                label(title)
                    .min_width(90.0)
                    .style("Faint")
                    .align_y(Align::Center),
            )
            .child(content)
    });
    let [now, most] = belongings.health;
    column()
        .gap(6.0)
        .min_width(460.0)
        .expand_y()
        .child(section_title("Worn"))
        .children(rows)
        .child(spacer())
        .child(super::fact("Vitality", &format!("{now} / {most}")))
        .child(hud::health_bar(now, most))
        .child(super::fact("Defence", &belongings.defence.to_string()))
}

fn pack(tree: &Tree, belongings: &Belongings) -> Element<Column> {
    let member = belongings.member;
    let rows: Vec<_> = belongings
        .pack
        .iter()
        .map(|carried| {
            let item = carried.thing.id;
            let mut deeds = row().gap(4.0);
            for slot in &carried.slots {
                let slot = *slot;
                let title = WORN
                    .iter()
                    .find(|worn| worn.0 == slot)
                    .map_or("Wear", |worn| worn.1);
                deeds = deeds.child(button(title).style("Slot").on_press(move |tree, _| {
                    with_play(tree, |play| _ = play.stepper.equip_for(member, item, slot))
                }));
            }
            // Only whoever leads can use something.
            if carried.is_usable && belongings.is_leader {
                deeds = deeds.child(
                    button("Use")
                        .style("Slot")
                        .on_press(move |tree, _| use_up(tree, item)),
                );
            }
            line_of(tree, &carried.thing, deeds)
        })
        .collect();
    let list = if rows.is_empty() {
        column().child(label("The pack is empty.").style("Faint"))
    } else {
        column().gap(3.0).expand_x().children(rows)
    };
    column()
        .gap(6.0)
        .expand()
        .child(section_title("Pack"))
        .child(scroll_down().name("pack").expand().child(list))
}

fn use_up(tree: &mut Tree, item: ItemId) {
    let used = with_play(tree, |play| {
        if play.stepper.item_needs_target(item) {
            return Some(Err(
                "That is thrown or aimed: use it from the bar while you look at someone."
                    .to_owned(),
            ));
        }
        let result = play.stepper.use_item_queued(item, None, QueueMode::Free);
        Some(result.map(|_| ()).map_err(|error| format!("{error:?}")))
    });
    if let Some(Err(why)) = used {
        complain(tree, why);
    }
}

/// What a box holds, to take it out or to put something in.
pub fn container() -> Element<Center> {
    let watch = |tree: &Tree| {
        let play = tree.resource::<Play>()?;
        let shown = play.stepper.container_shown()?;
        let name = play.stepper.placeable_name(shown.container);
        let name =
            name.or_else(|| hud::name_at(&play.stepper, play.stepper.index_of(shown.container)?));
        let things = shown.items.iter().map(|item| thing(play, item));
        Some((
            name.unwrap_or_else(|| "Container".to_owned()),
            things.collect::<Vec<_>>(),
        ))
    };
    let content = follow(watch, |tree, shown| {
        let Some((name, things)) = shown else {
            return Child::from(plain());
        };
        let rows: Vec<_> = things
            .iter()
            .map(|thing| {
                let item = thing.id;
                line_of(tree, thing, plain()).on_press(move |tree, _| {
                    let taken = with_play(tree, |play| Some(play.stepper.take_item(item)));
                    if let Some(Err(error)) = taken {
                        complain(tree, format!("{error:?}"));
                    }
                })
            })
            .collect();
        let list = if rows.is_empty() {
            column().child(label("Empty").style("Faint"))
        } else {
            column().gap(3.0).expand_x().children(rows)
        };
        let deeds =
            row()
                .gap(8.0)
                .child(spacer())
                .child(
                    button("Take all")
                        .style("Primary")
                        .disabled(things.is_empty())
                        .on_press(|tree, _| with_play(tree, |play| _ = play.stepper.take_all())),
                )
                .child(button("Close").style("Choice").on_press(|tree, _| {
                    with_play(tree, |play| _ = play.stepper.close_container())
                }));
        let list = scroll_down().min_height(300.0).expand_x().child(list);
        column()
            .gap(12.0)
            .expand()
            .child(label(name).style("Name"))
            .child(list)
            .child(deeds)
            .into()
    });
    modal("Frame", 460.0, column().child(content.expand_x())).name("container")
}

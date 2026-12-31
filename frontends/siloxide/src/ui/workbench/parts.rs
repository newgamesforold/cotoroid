// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of weapons and armour (`upgrade_panel.gd`): the things that have slots, the slots of the chosen one, and
//! what goes into the chosen slot with what that changes.

use cotoroid_core::items::slots;
use cotoroid_protocol::{
    InstalledUpgradeView, ItemId, UpgradeHostView, UpgradeSlotKind, UpgradeSlotView,
};
use siloxide::prelude::*;

use super::{Bench, Deed, Shop, act, bench, send, shop};
use crate::play::Play;
use crate::ui::bay::{self, Around, Frame, Put, Side, Spot, around};
use crate::ui::figures::{Figures, changes};
use crate::ui::inventory::{Thing, thing};
use crate::ui::item_tip::About;
use crate::ui::kit::{row_box, u};
use crate::ui::{container, icons, section_title, thing_model};

/// The items with slots at the left, the chosen one in the bay with its slots round it, and at the right what goes into
/// the chosen slot.
pub(super) fn panes(is_tight: bool) -> Element<Around> {
    let side = |at: Side, broad: [bool; 4]| {
        Spot::beside(at, move |frame| {
            let [left, right] = match at {
                Side::Left => [frame.left + frame.margin(), 0.0],
                Side::Right => [0.0, frame.right - frame.margin()],
            };
            Rect {
                min: Vec2::new(left, frame.top()),
                max: Vec2::new(right, frame.foot()),
            }
        })
        .broad(broad)
    };
    let hosts_spot = side(Side::Left, [true, false, false, true]);
    let detail_spot = side(Side::Right, [false, true, true, false]);
    let pad = u(if is_tight { 0.5 } else { 0.9 });
    let hosts = follow(shop, |tree, shop| hosts(tree, shop.as_ref()));
    let detail = follow(shop, |tree, shop| detail(tree, shop.as_ref()));
    around()
        .put(&hosts_spot, hosts_spot.panel("Sheet", pad, hosts.expand()))
        .put(&middle(), subject(is_tight))
        .put(
            &detail_spot,
            detail_spot.panel("Sheet", pad, detail.expand()),
        )
}

/// The room inside the bay: as wide as the bay is at its foot, where it is narrowest.
fn room(frame: &Frame) -> Rect {
    let low = frame.foot() - u(1.0);
    Rect {
        min: Vec2::new(
            frame.left_at(bay::EDGE, 0.0, low) + u(0.8),
            frame.top() + u(0.4),
        ),
        max: Vec2::new(frame.right_at(bay::EDGE, 0.0, low) - u(0.8), low),
    }
}

fn middle() -> Spot {
    Spot::straight(room)
}

/// As many slots in a line as the bay is wide at its foot. Four go two by two, and where two would break their words
/// apart, a few stand under each other.
fn columns_of(width: f32, count: usize, is_tight: bool) -> usize {
    if is_tight && count <= 3 && width < u(20.0) {
        1
    } else if is_tight || count == 4 {
        count.clamp(1, 2)
    } else {
        count.clamp(1, 3)
    }
}

/// How wide each of `columns` tiles may be: no wider than `wanted`, and all of them inside `width`.
fn tile_width(width: f32, columns: usize, gap: f32, wanted: f32) -> f32 {
    let columns = columns.max(1) as f32;
    ((width - gap * (columns - 1.0)) / columns).min(wanted)
}

/// The chosen item: its name, its model, and its slots.
fn subject(is_tight: bool) -> Element<Column> {
    let size = if is_tight { "Name" } else { "Heading" };
    let name = follow(shop, move |tree, shop| {
        let item = shop.as_ref().and_then(|shop| shop.item.as_ref());
        let (Some(item), Some(play)) = (item, tree.resource::<Play>()) else {
            return column().child(plain());
        };
        let screen = shop.as_ref().map(|shop| &shop.screen);
        let thing = thing(play, &item.item);
        let host = screen.and_then(|screen| {
            let mut hosts = screen.hosts.iter();
            hosts.find(|host| host.item.item == thing.good.id)
        });
        let place = host.map(|host| place(play, host)).unwrap_or_default();
        let mut letters = place.chars();
        let first = letters.next().map(|first| first.to_lowercase().to_string());
        let place = first.unwrap_or_default() + letters.as_str();
        let kind = format!("{}, {place}", thing.good.kind());
        let centred = |words: &str, style: &str| {
            label(words)
                .style(style)
                .wrap(Wrap::WordSmart)
                .text_align(Align::Center)
                .expand_x()
        };
        column()
            .gap(u(0.2))
            .child(
                centred(&thing.good.text(), size)
                    .name("title")
                    .max_lines(3)
                    .shrink_to(0.7),
            )
            .child(centred(&kind, "Faint").max_lines(3))
    });
    let model = follow(
        |tree| {
            let shop = shop(tree)?;
            let play = tree.resource::<Play>()?;
            Some(thing(play, &shop.item?.item))
        },
        |tree, subject| match subject {
            Some(subject) => model(tree, subject),
            None => margin(0.0),
        },
    );
    // Also by the window, which says how wide a tile may be.
    let slots = follow(
        |tree| (shop(tree), tree.ui_size()),
        move |tree, (shop, _)| slot_tiles(tree, shop.as_ref(), is_tight),
    );
    column()
        .gap(u(0.5))
        .child(name)
        .child(model.expand())
        .child(slots)
}

/// What shows a thing: its model, or else its picture.
pub(super) fn model(tree: &Tree, thing: &Thing) -> Element<Margin> {
    let play = tree.resource::<Play>();
    let slot = if thing.good.slots & (1 << slots::BODY) != 0 {
        slots::BODY
    } else if thing.good.class() == crate::ui::goods::Class::Weapon {
        slots::RIGHT_WEAPON
    } else {
        thing.good.slots.trailing_zeros() as u8
    };
    let found = play.and_then(|play| {
        let leader = play.stepper.leader_id()?;
        thing_model::of(play, leader, slot, thing)
    });
    let all = margin(0.0).expand();
    match (found, icons::icon(tree, thing.icon.as_deref(), u(8.0))) {
        (Some(found), _) => all.child(thing_model::view(&found).expand()),
        (None, Some(icon)) => all.child(center().child(icon)),
        (None, None) => all,
    }
}

/// The slots, round the foot of the item.
fn slot_tiles(tree: &Tree, shop: Option<&Shop>, is_tight: bool) -> Element<Center> {
    let item = shop.and_then(|shop| shop.item.as_ref());
    let (Some(item), Some(shop), Some(play)) = (item, shop, tree.resource::<Play>()) else {
        return center();
    };
    let chosen = slot_of(&item.slots, shop.bench.slot);
    let host = item.item.item;
    let count = item.slots.len();
    let inside = room(&Frame::of(tree.ui_size()));
    let width = inside.max.x - inside.min.x;
    let columns = columns_of(width, count, is_tight);
    let wanted = u(match (is_tight, columns) {
        (true, 1) => 14.0,
        (true, _) => 9.2,
        _ => 9.6,
    });
    let wide = tile_width(width, columns, u(0.4), wanted);
    let tiles = item.slots.iter().map(|one| {
        let is_chosen = chosen.is_some_and(|slot| slot.slot == one.slot);
        slot_tile(tree, play, host, one, is_chosen, wide, is_tight)
    });
    center().child(
        grid(columns)
            .gap(u(0.4), u(0.4))
            .children(tiles.collect::<Vec<_>>()),
    )
}

fn hosts(tree: &Tree, shop: Option<&Shop>) -> Element<Column> {
    let all = column()
        .gap(u(0.6))
        .expand()
        .name("Items with upgrade slots")
        .child(section_title("Items with upgrade slots"));
    let (Some(shop), Some(play)) = (shop, tree.resource::<Play>()) else {
        return all;
    };
    if shop.screen.hosts.is_empty() {
        return all.child(
            label("Nothing can be upgraded.")
                .style("Second")
                .wrap(Wrap::WordSmart)
                .expand_x(),
        );
    }
    let chosen = shop.item.as_ref().map(|item| item.item.item);
    let mut lines = column().gap(u(0.25)).expand_x();
    let mut last = String::new();
    for host in &shop.screen.hosts {
        let place = place(play, host);
        if place != last {
            lines = lines.child(label(&place).style("Caption").ellipsis().expand_x());
            last = place;
        }
        let item = host.item.item;
        let side = format!("{} / {}", host.filled, host.slot_count);
        lines = lines.child(
            line(tree, &thing(play, &host.item), &side)
                .chosen(chosen == Some(item))
                .on_press(move |tree, _| {
                    choose(tree, |bench| {
                        (bench.item, bench.slot, bench.fit) = (Some(item), None, None);
                    });
                }),
        );
    }
    all.child(scroll_down().expand().child(lines))
}

/// A line that can be the chosen one.
trait Choice {
    fn chosen(self, is_chosen: bool) -> Self;
}

impl Choice for Element<ButtonBox> {
    fn chosen(self, is_chosen: bool) -> Self {
        self.toggle().on_if(is_chosen)
    }
}

/// The slot that was chosen, else the first empty one, else the first.
fn slot_of(slots: &[UpgradeSlotView], chosen: Option<u8>) -> Option<&UpgradeSlotView> {
    let kept = slots.iter().find(|slot| Some(slot.slot) == chosen);
    kept.or_else(|| slots.iter().find(|slot| slot.installed.is_none()))
        .or(slots.first())
}

/// Who wears it, or that nobody does.
fn place(play: &Play, host: &UpgradeHostView) -> String {
    if let Some(name) = play.stepper.benched_wearer_name(host.item.item) {
        return format!("Worn by {name} (not in the party)");
    }
    match host.equipped_by {
        Some(id) => {
            let name = play.stepper.creature_display_name(id);
            let name = name.filter(|name| !name.is_empty());
            format!("Worn by {}", name.as_deref().unwrap_or("a party member"))
        }
        None => "In the pack".to_owned(),
    }
}

fn choose(tree: &mut Tree, change: impl FnOnce(&mut Bench)) {
    if let Some(bench) = bench(tree) {
        change(bench);
    }
}

fn line(tree: &Tree, thing: &Thing, side: &str) -> Element<ButtonBox> {
    container::line_of(tree, thing, side)
}

/// A picture and a name.
fn head(tree: &Tree, name: &str, icon: Option<&str>) -> Element<Row> {
    let mut head = row().gap(u(0.8)).expand_x();
    if let Some(icon) = icons::icon(tree, icon, u(4.5)) {
        head = head.child(icon);
    }
    let name = label(name).style("Name").wrap(Wrap::WordSmart);
    head.child(name.expand_x().align_y(Align::Center))
}

fn text(words: &str) -> Element<Label> {
    label(words).wrap(Wrap::WordSmart).expand_x()
}

fn card_of(play: &Play, item: ItemId) -> Option<Figures> {
    let card = play.stepper.item_card(item)?;
    Some(Figures { card, total: None })
}

/// What the chosen thing is and does as it is now.
fn about(play: &Play, thing: &Thing) -> Element<Column> {
    let mut all = column()
        .gap(u(0.4))
        .expand_x()
        .child(label("This item").style("Caption"));
    if let Some(own) = card_of(play, thing.good.id) {
        let mut about = About::default();
        about.compare(&own, None, None);
        // There is nothing that it is compared with here.
        about.facts.iter_mut().for_each(|fact| fact.change.clear());
        all = all.child(about.numbers_in_a_panel());
    }
    if !thing.about.is_empty() {
        all = all.child(text(&thing.about).style("Second"));
    }
    all
}

fn name_of(installed: &InstalledUpgradeView) -> String {
    let name = installed.text.name.clone().filter(|name| !name.is_empty());
    let tag = || (!installed.tag.is_empty()).then(|| installed.tag.clone());
    name.or_else(tag)
        .unwrap_or_else(|| format!("upgrade row {}", installed.row))
}

fn icon_of(play: &Play, host: ItemId, slot: &UpgradeSlotView) -> Option<String> {
    if slot.kind == UpgradeSlotKind::Colour {
        return play.stepper.colour_crystal_icon_resref(host);
    }
    let row = slot.installed.as_ref()?.row;
    play.stepper.installed_upgrade_icon_resref(host, row)
}

/// A slot with what is in it.
fn slot_tile(
    tree: &Tree,
    play: &Play,
    host: ItemId,
    slot: &UpgradeSlotView,
    is_chosen: bool,
    wide: f32,
    is_tight: bool,
) -> Element<ButtonBox> {
    let is_colour = slot.kind == UpgradeSlotKind::Colour;
    let (side, tip) = if is_colour {
        ("Colour".to_owned(), "Lightsaber colour crystal".to_owned())
    } else {
        (
            format!("Slot {}", slot.slot + 1),
            format!("Upgrade type {}", slot.upgrade_type),
        )
    };
    let name = slot.installed.as_ref().map(name_of);
    let picture = icon_of(play, host, slot);
    let picture = icons::icon(tree, picture.as_deref(), u(2.6));
    let mut words = column().gap(u(0.15)).untouchable().child(
        label(&side)
            .style(if is_chosen { "SmallGold" } else { "Caption" })
            .text_align(Align::Center),
    );
    if !is_tight {
        let picture: Child = match picture {
            Some(picture) => picture.into(),
            None => plain().min_size(u(2.6), u(2.6)).untouchable().into(),
        };
        words = words.child(center().child(picture));
    }
    // A tight window has narrow tiles, where only small words are not broken.
    let size = match (is_tight, name.is_some()) {
        (true, _) => "Caption",
        (false, true) => "Strong",
        (false, false) => "Second",
    };
    let words = words.child(
        label(name.as_deref().unwrap_or("Empty"))
            .style(size)
            .wrap(Wrap::WordSmart)
            .max_lines(3)
            .shrink_to(0.7)
            .text_align(Align::Center)
            .expand_x(),
    );
    let high = if is_tight { 3.6 } else { 8.4 };
    let number = slot.slot;
    row_box(
        margin(u(if is_tight { 0.1 } else { 0.3 })).child(words),
        is_chosen,
        false,
    )
    .toggle()
    .on_if(is_chosen)
    .name(&side)
    .label(&side)
    .tooltip(&tip)
    .min_size(wide, u(high))
    .max_width(wide)
    .on_press(move |tree, _| {
        choose(tree, |bench| (bench.slot, bench.fit) = (Some(number), None));
    })
}

/// What would be different with `upgrade` in the slot, or with nothing in it.
fn preview(
    play: &Play,
    host: ItemId,
    slot: u8,
    upgrade: Option<ItemId>,
) -> Option<Element<Column>> {
    let card = play.stepper.upgrade_preview_card(host, slot, upgrade)?;
    let after = Figures { card, total: None };
    let (facts, properties) = changes(&after, &card_of(play, host)?);
    let title = if upgrade.is_some() {
        "With this upgrade"
    } else {
        "Without it"
    };
    let all = column()
        .gap(u(0.25))
        .expand_x()
        .name("preview")
        .child(label(title).style("Caption"));
    if facts.is_empty() && properties.is_empty() {
        return Some(all.child(label("No change to its figures").style("Faint")));
    }
    let about = About {
        facts,
        properties,
        ..About::default()
    };
    Some(all.child(about.numbers_in_a_panel()))
}

/// What goes into the chosen slot, what that changes, and the button that does it.
fn detail(tree: &Tree, shop: Option<&Shop>) -> Element<Column> {
    let all = column().gap(u(0.6)).expand().name("Upgrade");
    let (Some(shop), Some(play)) = (shop, tree.resource::<Play>()) else {
        return all;
    };
    let Some(item) = shop.item.as_ref() else {
        return all.child(section_title("Upgrade"));
    };
    let host = item.item.item;
    let chosen = thing(play, &item.item);
    let (words, deed) = match slot_of(&item.slots, shop.bench.slot) {
        Some(slot) => slot_detail(tree, play, &shop.bench, host, slot),
        None => (
            column().child(label("This item has no slots.").style("Second")),
            None,
        ),
    };
    let words = words
        .child(separator(Axis::X))
        .child(about(play, &chosen))
        .expand_x();
    let all = all.child(scroll_down().expand().child(words));
    match deed {
        Some(deed) => all.child(deed.expand_x().min_size(0.0, u(2.8))),
        None => all,
    }
}

fn slot_detail(
    tree: &Tree,
    play: &Play,
    bench: &Bench,
    host: ItemId,
    slot: &UpgradeSlotView,
) -> (Element<Column>, Option<Element<Button>>) {
    let number = slot.slot;
    let is_colour = slot.kind == UpgradeSlotKind::Colour;
    let title = match (is_colour, slot.installed.is_some()) {
        (true, _) => "Colour crystal".to_owned(),
        (_, true) => format!("In slot {}", number + 1),
        _ => format!("Fits slot {}", number + 1),
    };
    let mut all = column().gap(u(0.5)).child(section_title(&title));
    if let Some(installed) = &slot.installed {
        let icon = icon_of(play, host, slot);
        all = all.child(head(tree, &name_of(installed), icon.as_deref()));
        let words = installed.text.description.as_deref().unwrap_or_default();
        if !words.is_empty() {
            all = all.child(text(words).style("Second"));
        }
        // A blade always has a colour: another one is put in its place.
        if !is_colour {
            let remove =
                button("Remove")
                    .style("Choice")
                    .name("Remove")
                    .on_press(move |tree, _| {
                        send(tree, None, |play| play.stepper.remove_upgrade(host, number));
                    });
            return (all.maybe(preview(play, host, number, None)), Some(remove));
        }
    }
    let Some(first) = slot.fits.first() else {
        let none = if is_colour {
            "No other colour crystal in the packs."
        } else {
            "Nothing in the packs fits."
        };
        return (all.child(text(none).style("Second")), None);
    };
    if is_colour {
        all = all.child(label("Swap for").style("Caption"));
    }
    let chosen = slot
        .fits
        .iter()
        .find(|fit| Some(fit.item.item) == bench.fit);
    let chosen = &chosen.unwrap_or(first).item;
    let fits = column().gap(u(0.25)).expand_x();
    all = all.child(fits.children(slot.fits.iter().map(|fit| {
        let item = fit.item.item;
        line(tree, &thing(play, &fit.item), "")
            .chosen(item == chosen.item)
            .on_press(move |tree, _| choose(tree, |bench| bench.fit = Some(item)))
    })));
    let part = thing(play, chosen);
    let mut card = column().gap(u(0.4)).expand_x().name("part");
    if !part.about.is_empty() {
        card = card.child(text(&part.about).style("Second"));
    }
    if !is_colour {
        card = card.maybe(preview(play, host, number, Some(chosen.item)));
    }
    let deed = Deed::Install {
        host,
        slot: number,
        upgrade: chosen.item,
    };
    let name = if is_colour { "Swap" } else { "Install" };
    let install = button(name)
        .style("Primary")
        .name(name)
        .on_press(move |tree, _| act(tree, deed, false));
    (all.child(card), Some(install))
}

/// A child that may be missing.
trait Maybe {
    fn maybe(self, child: Option<Element<Column>>) -> Self;
}

impl Maybe for Element<Column> {
    fn maybe(self, child: Option<Element<Column>>) -> Self {
        match child {
            Some(child) => self.child(child),
            None => self,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{columns_of, tile_width, u};

    #[test]
    fn slot_tiles_stay_inside_the_bay() {
        assert_eq!(tile_width(1000.0, 3, 10.0, 100.0), 100.0);
        assert_eq!(tile_width(210.0, 2, 10.0, 150.0), 100.0);
        assert_eq!(tile_width(90.0, 0, 10.0, 150.0), 90.0);
    }

    #[test]
    fn a_few_slots_of_a_tight_narrow_bay_stand_under_each_other() {
        assert_eq!(columns_of(u(18.0), 2, true), 1);
        assert_eq!(columns_of(u(18.0), 6, true), 2);
        assert_eq!(columns_of(u(30.0), 4, false), 2);
        assert_eq!(columns_of(u(30.0), 3, false), 3);
    }
}

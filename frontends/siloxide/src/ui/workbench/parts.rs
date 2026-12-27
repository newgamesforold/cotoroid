// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts of weapons and armour (`upgrade_panel.gd`): the things that have slots, the slots of the chosen one, and
//! what goes into the chosen slot with what that changes.

use cotoroid_protocol::{
    InstalledUpgradeView, ItemId, UpgradeHostView, UpgradeSlotKind, UpgradeSlotView,
};
use siloxide::prelude::*;

use super::{Bench, Deed, Shop, act, bench, send};
use crate::play::Play;
use crate::ui::figures::{Figures, changes};
use crate::ui::inventory::{Thing, thing};
use crate::ui::item_tip::About;
use crate::ui::kit::{Line, u};
use crate::ui::{icons, section_title};

/// How high a line of a list is.
const LINE: f32 = 2.6;

pub(super) fn panes(tree: &Tree, shop: &Shop) -> Element<Row> {
    let Some(play) = tree.resource::<Play>() else {
        return row();
    };
    let chosen = shop.item.as_ref();
    let hosts = hosts(tree, play, shop, chosen.map(|item| item.item.item));
    let all = row().gap(u(1.0)).expand();
    let Some(item) = chosen else {
        let none = label("Nothing can be upgraded").style("Faint");
        return all.child(pane("Items with upgrade slots", 0.9, column().child(none)));
    };
    let slot = slot_of(&item.slots, shop.bench.slot);
    let host = item.item.item;
    let mut slots = column().gap(u(0.4)).expand_x().child(about(
        tree,
        play,
        &shop.screen.hosts,
        &thing(play, &item.item),
    ));
    slots = slots.children(item.slots.iter().map(|one| {
        let is_chosen = slot.is_some_and(|slot| slot.slot == one.slot);
        slot_line(tree, play, host, one).chosen(is_chosen)
    }));
    let detail = slot.map_or_else(
        || column().child(label("This item has no slots").style("Faint")),
        |slot| detail(tree, play, &shop.bench, host, slot),
    );
    all.child(pane("Items with upgrade slots", 0.9, hosts))
        .child(pane("Item and its slots", 1.0, slots))
        .child(pane("Upgrade", 1.1, detail))
}

fn pane(title: &str, stretch: f32, content: Element<Column>) -> Element<Column> {
    let inner = scroll_down().expand().child(content.expand_x());
    column()
        .gap(u(0.25))
        .expand()
        .stretch(stretch)
        .name(title)
        .child(section_title(title))
        .child(panel().style("Card").expand().child(inner))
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

fn hosts(tree: &Tree, play: &Play, shop: &Shop, chosen: Option<ItemId>) -> Element<Column> {
    let mut all = column().gap(u(0.2));
    let mut last = String::new();
    for host in &shop.screen.hosts {
        let place = place(play, host);
        if place != last {
            all = all.child(section_title(&place));
            last = place;
        }
        let item = host.item.item;
        let side = format!("{} / {}", host.filled, host.slot_count);
        all = all.child(
            line(tree, &thing(play, &host.item), &side)
                .chosen(chosen == Some(item))
                .on_press(move |tree, _| {
                    choose(tree, |bench| {
                        (bench.item, bench.slot, bench.fit) = (Some(item), None, None);
                    });
                }),
        );
    }
    all
}

fn choose(tree: &mut Tree, change: impl FnOnce(&mut Bench)) {
    if let Some(bench) = bench(tree) {
        change(bench);
    }
}

fn line(tree: &Tree, thing: &Thing, side: &str) -> Element<ButtonBox> {
    crate::ui::container::line_of(tree, thing, side)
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

/// The chosen thing as it is.
fn about(tree: &Tree, play: &Play, hosts: &[UpgradeHostView], thing: &Thing) -> Element<Column> {
    let host = hosts.iter().find(|host| host.item.item == thing.good.id);
    let place = host.map(|host| place(play, host)).unwrap_or_default();
    let kind = format!("{}  /  {place}", thing.good.kind());
    let mut all = column()
        .gap(u(0.4))
        .expand_x()
        .child(head(tree, &thing.good.text(), thing.icon.as_deref()))
        .child(text(&kind).style("Faint"));
    if !thing.about.is_empty() {
        all = all.child(text(&thing.about));
    }
    if let Some(own) = card_of(play, thing.good.id) {
        let mut about = About::default();
        about.compare(&own, None, None);
        all = all.child(about.numbers());
    }
    all.child(separator(Axis::X))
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

fn slot_line(tree: &Tree, play: &Play, host: ItemId, slot: &UpgradeSlotView) -> Element<ButtonBox> {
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
    let line = Line {
        name: name.unwrap_or_else(|| "Empty".to_owned()),
        icon: icon_of(play, host, slot),
        side: side.clone(),
        ..Line::default()
    };
    let number = slot.slot;
    line.element(tree, u(LINE))
        .name(&side)
        .expand_x()
        .tooltip(&tip)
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
        .child(section_title(title));
    if facts.is_empty() && properties.is_empty() {
        return Some(all.child(label("No change to its figures").style("Faint")));
    }
    let about = About {
        facts,
        properties,
        ..About::default()
    };
    Some(all.child(about.numbers()))
}

fn detail(
    tree: &Tree,
    play: &Play,
    bench: &Bench,
    host: ItemId,
    slot: &UpgradeSlotView,
) -> Element<Column> {
    let number = slot.slot;
    let is_colour = slot.kind == UpgradeSlotKind::Colour;
    let title = match (is_colour, slot.installed.is_some()) {
        (true, _) => "Colour crystal".to_owned(),
        (_, true) => format!("Installed in slot {}", number + 1),
        _ => format!("Fits slot {}", number + 1),
    };
    let mut all = column().gap(u(0.4)).child(section_title(&title));
    if let Some(installed) = &slot.installed {
        let icon = icon_of(play, host, slot);
        all = all.child(head(tree, &name_of(installed), icon.as_deref()));
        let words = installed.text.description.as_deref().unwrap_or_default();
        if !words.is_empty() {
            all = all.child(text(words));
        }
        // A blade always has a colour: another one is put in its place.
        if !is_colour {
            let remove = button("Remove").style("Choice").on_press(move |tree, _| {
                send(tree, None, |play| play.stepper.remove_upgrade(host, number));
            });
            return all
                .maybe(preview(play, host, number, None))
                .child(remove.min_width(u(8.0)).align_x(Align::Start));
        }
    }
    let Some(first) = slot.fits.first() else {
        let none = if is_colour {
            "No other colour crystal in the packs"
        } else {
            "Nothing in the packs fits"
        };
        return all.child(label(none).style("Faint"));
    };
    if is_colour {
        all = all.child(section_title("Swap for"));
    }
    let chosen = slot
        .fits
        .iter()
        .find(|fit| Some(fit.item.item) == bench.fit);
    let chosen = &chosen.unwrap_or(first).item;
    all = all.children(slot.fits.iter().map(|fit| {
        let item = fit.item.item;
        line(tree, &thing(play, &fit.item), "")
            .chosen(item == chosen.item)
            .on_press(move |tree, _| choose(tree, |bench| bench.fit = Some(item)))
    }));
    let part = thing(play, chosen);
    let mut card = column().gap(u(0.4)).expand_x().name("part").child(head(
        tree,
        &part.good.name,
        part.icon.as_deref(),
    ));
    if !part.about.is_empty() {
        card = card.child(text(&part.about));
    }
    if !is_colour {
        card = card.maybe(preview(play, host, number, Some(chosen.item)));
    }
    let deed = Deed::Install {
        host,
        slot: number,
        upgrade: chosen.item,
    };
    let install = button(if is_colour { "Swap" } else { "Install" })
        .style("Primary")
        .on_press(move |tree, _| act(tree, deed, false));
    all.child(separator(Axis::X))
        .child(card.child(install.min_width(u(8.0)).align_x(Align::Start)))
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

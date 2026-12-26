// SPDX-License-Identifier: GPL-3.0-or-later
//! The workbench: what can be put into weapons and armour, and in KotOR II what can be made and taken apart.

use cotoroid_frontend::stepper::{UpgradeUiError, reject_name};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CraftPiece, CraftScreenView, ItemId, RejectReason, UpgradeItemView,
    UpgradeRefusal, UpgradeScreenView, UpgradeSlotKind, UpgradeSlotView,
};
use siloxide::prelude::*;

use super::container::line_with;
use super::inventory::thing;
use super::store::sentence;
use super::{Screens, complain, section_title, with_play, workspace};
use crate::play::Play;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Upgrade,
    Create,
    BreakDown,
}

/// What the player wants to be done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Install {
        host: ItemId,
        slot: u8,
        upgrade: ItemId,
    },
    Create(u16),
    BreakDown(ItemId),
}

/// What is chosen.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Bench {
    /// Which opening of the bench it is for.
    serial: u64,
    tab: Tab,
    item: Option<ItemId>,
    /// This is only done if the player says so again, and why.
    sure: Option<(Deed, String)>,
    sent: Option<(CommandId, Option<Deed>)>,
}

fn bench(tree: &mut Tree) -> Option<&mut Bench> {
    tree.resource_mut::<Screens>()
        .map(|screens| &mut screens.bench)
}

/// Read what became of what was asked for.
pub fn finish(tree: &mut Tree) {
    let Some(play) = tree.resource::<Play>() else {
        return;
    };
    let serial = play.stepper.upgrade_screen_serial();
    let sent = tree
        .resource::<Screens>()
        .and_then(|screens| screens.bench.sent);
    let answer = sent.and_then(|(id, deed)| Some((play.stepper.result(id)?.1, deed)));
    let Some(bench) = bench(tree) else {
        return;
    };
    if bench.serial != serial {
        *bench = Bench {
            serial,
            ..Bench::default()
        };
        return;
    }
    let Some((outcome, deed)) = answer else {
        return;
    };
    bench.sent = None;
    let CommandOutcome::Rejected(reason) = outcome else {
        return;
    };
    if reason == RejectReason::CannotUpgrade(UpgradeRefusal::WouldUnequip)
        && let Some(deed) = deed
    {
        let why = "With this in it, who wears it can no longer do so. It goes back to the pack.";
        bench.sure = Some((deed, why.to_owned()));
        return;
    }
    let name = reject_name(reason);
    let name = name.split_once(':').map_or(name.as_str(), |(_, why)| why);
    complain(tree, sentence(name));
}

#[derive(Debug, Clone, PartialEq)]
struct Shop {
    bench: Bench,
    screen: UpgradeScreenView,
    item: Option<UpgradeItemView>,
    craft: Option<CraftScreenView>,
}

impl Shop {
    fn tabs(&self) -> Vec<(Tab, &'static str)> {
        let mut tabs = Vec::new();
        if !self.screen.upgrade_disabled {
            tabs.push((Tab::Upgrade, "Upgrade"));
        }
        if self.craft.is_some() && !self.screen.creation_disabled {
            tabs.extend([(Tab::Create, "Create"), (Tab::BreakDown, "Break down")]);
        }
        tabs
    }

    /// The one that was chosen, or the first there is.
    fn tab(&self) -> Option<Tab> {
        let tabs = self.tabs();
        let chosen = tabs.iter().find(|(tab, _)| *tab == self.bench.tab);
        chosen.or(tabs.first()).map(|(tab, _)| *tab)
    }
}

fn shop(tree: &Tree) -> Option<Shop> {
    let stepper = &tree.resource::<Play>()?.stepper;
    let bench = tree.resource::<Screens>()?.bench.clone();
    let screen = stepper.upgrade_screen_view()?;
    let hosts = || screen.hosts.iter().map(|host| host.item.item);
    let item = bench
        .item
        .or(screen.selected)
        .filter(|item| hosts().any(|host| host == *item))
        .or_else(|| hosts().next())
        .and_then(|item| stepper.upgrade_item_view(item));
    Some(Shop {
        craft: stepper.craft_screen_view(),
        bench,
        screen,
        item,
    })
}

pub fn screen() -> Element<Panel> {
    let head = follow(
        |tree| {
            shop(tree).map(|shop| {
                let tabs = shop.tabs();
                (shop.tab(), tabs)
            })
        },
        |_, shown| {
            let (chosen, tabs) = shown.clone().unwrap_or_default();
            // One alone is nothing to choose from.
            let tabs = if tabs.len() > 1 { tabs } else { Vec::new() };
            row().gap(6.0).children(tabs.into_iter().map(|(tab, name)| {
                button(name)
                    .style("Row")
                    .toggle()
                    .on_if(chosen == Some(tab))
                    .on_press(move |tree, _| {
                        if let Some(bench) = bench(tree) {
                            (bench.tab, bench.sure) = (tab, None);
                        }
                    })
            }))
        },
    );
    let content = follow(shop, |tree, shop| {
        let Some(shop) = shop else {
            return Child::from(plain());
        };
        if let Some((deed, why)) = &shop.bench.sure {
            return doubt(*deed, why).into();
        }
        match (shop.tab(), &shop.craft) {
            (Some(Tab::Upgrade), _) => upgrades(tree, shop).into(),
            (Some(Tab::Create), Some(craft)) => recipes(tree, craft).into(),
            (Some(Tab::BreakDown), Some(craft)) => breakdown(tree, craft).into(),
            _ => label("Nothing can be done here.").style("Faint").into(),
        }
    });
    let head = row()
        .gap(12.0)
        .expand_x()
        .child(head)
        .child(spacer())
        .child(
            button("Close")
                .style("Choice")
                .on_press(|tree, _| close(tree)),
        );
    workspace("Workbench", head, content.expand()).name("workbench")
}

pub fn close(tree: &mut Tree) {
    send(tree, None, |play| play.stepper.close_upgrade_screen());
}

fn send(
    tree: &mut Tree,
    deed: Option<Deed>,
    command: impl FnOnce(&mut Play) -> Result<CommandId, UpgradeUiError>,
) {
    let result = with_play(tree, |play| Some(command(play)));
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.message.clear();
        screens.bench.sure = None;
    }
    match result {
        Some(Ok(id)) => {
            if let Some(bench) = bench(tree) {
                bench.sent = Some((id, deed));
            }
        }
        Some(Err(UpgradeUiError::NoLeader)) => complain(tree, "Nobody is there to do it."),
        None => {}
    }
}

/// Do it. `is_sure` if the player was asked already.
fn act(tree: &mut Tree, deed: Deed, is_sure: bool) {
    send(tree, Some(deed), |play| {
        let stepper = &mut play.stepper;
        match deed {
            Deed::Install {
                host,
                slot,
                upgrade,
            } if is_sure => stepper.install_upgrade_unequipping(host, slot, upgrade),
            Deed::Install {
                host,
                slot,
                upgrade,
            } => stepper.install_upgrade(host, slot, upgrade),
            Deed::Create(recipe) => stepper.craft_item(recipe),
            Deed::BreakDown(item) => stepper.break_down_item(item),
        }
    });
}

/// Do it now, or after asking whether it is really meant.
fn wish(tree: &mut Tree, deed: Deed, doubt: Option<String>) {
    match (doubt, bench(tree)) {
        (Some(why), Some(bench)) => bench.sure = Some((deed, why)),
        _ => act(tree, deed, false),
    }
}

fn doubt(deed: Deed, why: &str) -> Element<Column> {
    let deeds = row()
        .gap(8.0)
        .child(
            button("Go ahead")
                .style("Primary")
                .on_press(move |tree, _| act(tree, deed, true)),
        )
        .child(button("Go back").style("Choice").on_press(|tree, _| {
            if let Some(bench) = bench(tree) {
                bench.sure = None;
            }
        }));
    column().gap(12.0).child(label(why)).child(deeds)
}

fn upgrades(tree: &Tree, shop: &Shop) -> Element<Row> {
    let Some(play) = tree.resource::<Play>() else {
        return row();
    };
    let chosen = shop.item.as_ref().map(|item| item.item.item);
    let hosts: Vec<_> = shop
        .screen
        .hosts
        .iter()
        .map(|host| {
            let item = host.item.item;
            let wearer = host
                .equipped_by
                .and_then(|id| play.stepper.creature_display_name(id))
                .or_else(|| play.stepper.benched_wearer_name(item));
            let mut beside = row().gap(10.0);
            if let Some(wearer) = wearer {
                beside = beside.child(label(&wearer).style("Faint").align_y(Align::Center));
            }
            let filled = label(&format!("{} / {}", host.filled, host.slot_count));
            line_with(
                tree,
                &thing(play, &host.item),
                beside.child(filled.align_y(Align::Center)),
            )
            .toggle()
            .on_if(chosen == Some(item))
            .on_press(move |tree, _| {
                if let Some(bench) = bench(tree) {
                    bench.item = Some(item);
                }
            })
        })
        .collect();
    let hosts = list("Items", "Nothing here can be upgraded.", hosts);
    let slots = shop.item.iter().flat_map(|item| {
        item.slots
            .iter()
            .map(|slot| slot_of(tree, play, item.item.item, slot))
    });
    let slots = column().gap(14.0).expand_x().children(slots);
    row()
        .gap(16.0)
        .expand()
        .child(hosts)
        .child(scroll_down().name("slots").expand().child(slots))
}

fn slot_of(tree: &Tree, play: &Play, host: ItemId, slot: &UpgradeSlotView) -> Element<Column> {
    let is_colour = slot.kind == UpgradeSlotKind::Colour;
    let title = if is_colour {
        "Colour".to_owned()
    } else {
        format!("Slot {}", slot.slot + 1)
    };
    let number = slot.slot;
    let mut part = column()
        .gap(4.0)
        .expand_x()
        .name(&title)
        .child(section_title(&title));
    if let Some(installed) = &slot.installed {
        let name = installed.text.name.clone().filter(|name| !name.is_empty());
        let mut line = row()
            .gap(10.0)
            .child(label(&name.unwrap_or_else(|| installed.tag.clone())).expand_x());
        // A blade always has a colour: another one is put in its place.
        if !is_colour {
            line = line.child(button("Take out").style("Slot").on_press(move |tree, _| {
                send(tree, None, |play| play.stepper.remove_upgrade(host, number));
            }));
        }
        part = part.child(line);
        if !is_colour {
            return part;
        }
    }
    if slot.fits.is_empty() {
        return part.child(label("Nothing in the pack fits.").style("Faint"));
    }
    let fits = slot.fits.iter().map(|fit| {
        let deed = Deed::Install {
            host,
            slot: number,
            upgrade: fit.item.item,
        };
        let install = button("Put in")
            .style("Slot")
            .on_press(move |tree, _| wish(tree, deed, None));
        line_with(tree, &thing(play, &fit.item), install)
    });
    part.children(fits)
}

fn pieces(craft: &CraftScreenView) -> &'static str {
    match craft.piece {
        CraftPiece::Components => "components",
        CraftPiece::Chemicals => "chemicals",
    }
}

fn recipes(tree: &Tree, craft: &CraftScreenView) -> Element<Column> {
    let Some(play) = tree.resource::<Play>() else {
        return column();
    };
    let kind = pieces(craft);
    let rows = craft.recipes.iter().filter(|recipe| recipe.template_known);
    let rows: Vec<_> = rows
        .map(|recipe| {
            let name = recipe.text.name.clone().filter(|name| !name.is_empty());
            let name = name.unwrap_or_else(|| recipe.template.clone());
            let skill = play.stepper.skill_name(recipe.skill).unwrap_or_default();
            let style = |is_met: bool| if is_met { "Faint" } else { "Error" };
            let deed = Deed::Create(recipe.recipe);
            let doubt = recipe
                .needs_confirm
                .then(|| format!("This takes {} {kind}. Make it?", recipe.cost));
            let create = button("Create")
                .style("Slot")
                .disabled(!recipe.skill_met || !recipe.affordable)
                .on_press(move |tree, _| wish(tree, deed, doubt.clone()));
            let line = row()
                .gap(12.0)
                .expand_x()
                .child(label(&name).ellipsis().expand_x().align_y(Align::Center))
                .child(
                    label(&format!("{skill} {}", recipe.rank))
                        .style(style(recipe.skill_met))
                        .align_y(Align::Center),
                )
                .child(
                    label(&format!("{} {kind}", recipe.cost))
                        .style(style(recipe.affordable))
                        .align_y(Align::Center),
                )
                .child(create);
            button_box(line)
                .style("Row")
                .name(&name)
                .label(&name)
                .expand_x()
                .tooltip(recipe.text.description.as_deref().unwrap_or_default())
        })
        .collect();
    let title = format!("You have {} {kind}", craft.pieces);
    list(&title, "There is nothing to make here.", rows)
}

fn breakdown(tree: &Tree, craft: &CraftScreenView) -> Element<Column> {
    let Some(play) = tree.resource::<Play>() else {
        return column();
    };
    let kind = pieces(craft);
    let rows = craft.breakdown.iter().map(|one| {
        let deed = Deed::BreakDown(one.item.item);
        let doubt = one
            .needs_confirm
            .then(|| format!("It is gone for good and gives {} {kind}. Do it?", one.gives));
        let beside = row()
            .gap(10.0)
            .child(
                label(&format!("+{} {kind}", one.gives))
                    .style("Gold")
                    .align_y(Align::Center),
            )
            .child(
                button("Break down")
                    .style("Slot")
                    .on_press(move |tree, _| wish(tree, deed, doubt.clone())),
            );
        line_with(tree, &thing(play, &one.item), beside)
    });
    let title = format!("You have {} {kind}", craft.pieces);
    list(
        &title,
        "Nothing in the pack can be taken apart.",
        rows.collect(),
    )
}

fn list(title: &str, none: &str, rows: Vec<Element<ButtonBox>>) -> Element<Column> {
    let rows = if rows.is_empty() {
        column().child(label(none).style("Faint"))
    } else {
        column().gap(3.0).expand_x().children(rows)
    };
    column()
        .gap(6.0)
        .expand()
        .child(section_title(title))
        .child(scroll_down().name(title).expand().child(rows))
}

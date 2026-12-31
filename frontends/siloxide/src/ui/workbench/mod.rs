// SPDX-License-Identifier: GPL-3.0-or-later
//! The workbench: what can be put into weapons and armour, and in KotOR II what can be made and taken apart.

use cotoroid_frontend::stepper::{UpgradeUiError, reject_name};
use cotoroid_protocol::{
    CommandId, CommandOutcome, CraftPiece, CraftRecipeView, CraftScreenView, CraftStation, ItemId,
    RejectReason, UpgradeItemView, UpgradeRefusal, UpgradeScreenView,
};
use siloxide::prelude::*;

mod make;
mod parts;

use super::backdrop::{self, Bay};
use super::bay::{Around, Frame, Put, Spot, around};
use super::kit::u;
use super::store::sentence;
use super::{Screens, complain, modal, page, praise, with_play};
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
    slot: Option<u8>,
    /// What would go into the slot.
    fit: Option<ItemId>,
    /// This is only done if the player says so again, and why.
    sure: Option<(Deed, String)>,
    sent: Option<(CommandId, Option<Deed>)>,
    /// What is said once it has been done.
    done: Option<String>,
    /// What is looked at among the things that can be made or taken apart.
    look: Option<make::Look>,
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
    let done = bench.done.take();
    let CommandOutcome::Rejected(reason) = outcome else {
        if let Some(done) = done {
            praise(tree, done);
        }
        return;
    };
    if reason == RejectReason::CannotUpgrade(UpgradeRefusal::WouldUnequip)
        && let Some(deed) = deed
    {
        let why =
            "This item needs something its wearer lacks, so it will be taken off. Install anyway?";
        bench.sure = Some((deed, why.to_owned()));
        return;
    }
    let name = reject_name(reason);
    let name = name.split_once(':').map_or(name.as_str(), |(_, why)| why);
    let kind = tree
        .resource::<Play>()
        .and_then(|play| play.stepper.craft_screen_view())
        .map_or("components", |craft| pieces(&craft));
    complain(tree, refusal(name, kind));
}

/// What the core's reason means to the player. `kind` is what things are made of.
fn refusal(name: &str, kind: &str) -> String {
    let words = match name {
        "level_too_high" => "That upgrade is too advanced for this item.",
        "skill_too_low" => "Your skill is too low to make that.",
        "not_enough_pieces" => return format!("There are not enough {kind}."),
        "creation_disabled" => "Nothing can be made or broken down here.",
        "no_crafting" => "Nothing can be made here.",
        "wrong_station" => "That cannot be made here.",
        "template_unavailable" | "no_such_recipe" => "That cannot be made.",
        "no_such_item" | "not_possessed" => "That item is not in the packs.",
        "wrong_item_station" => "That is broken down at the other station.",
        "plot_item" => "That item cannot be broken down.",
        "is_piece" => "These are the parts themselves.",
        "has_upgrades" => "Take its upgrades out first.",
        "nothing_to_gain" => "That would give nothing.",
        other => return sentence(other),
    };
    words.to_owned()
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

/// What the page is called: after the station, and after what can be done there.
fn title(tree: &Tree) -> &'static str {
    let play = tree.resource::<Play>();
    let screen = play.and_then(|play| play.stepper.upgrade_screen_view());
    if screen.is_some_and(|screen| screen.station == CraftStation::LabStation) {
        "Lab station"
    } else if play.is_some_and(|play| play.stepper.craft_screen_view().is_some()) {
        "Workbench"
    } else {
        "Upgrade items"
    }
}

pub fn screen(tree: &Tree) -> Element<Plain> {
    let tabs = follow(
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
            row()
                .gap(u(0.3))
                .children(tabs.into_iter().map(|(tab, name)| {
                    button(name)
                        .style("Tab")
                        .toggle()
                        .on_if(chosen == Some(tab))
                        .on_press(move |tree, _| {
                            if let Some(bench) = bench(tree) {
                                (bench.tab, bench.sure, bench.look) = (tab, None, None);
                            }
                        })
                }))
        },
    );
    let beside = row()
        .gap(u(1.0))
        .expand_x()
        .align_y(Align::Center)
        .child(tabs)
        .child(spacer())
        .child(
            button("Close")
                .style("Choice")
                .on_press(|tree, _| close(tree)),
        );
    // The item of an upgrade is in the middle. For a list of things to make, the bay moves out of its way.
    let behind = backdrop::with_bay(|tree| Bay {
        shift: if shop(tree).and_then(|shop| shop.tab()) == Some(Tab::Upgrade) {
            0.0
        } else {
            Frame::of(tree.ui_size()).aside()
        },
        vitality: None,
        force: None,
    });
    let whole = Spot::straight(|frame| Rect {
        min: Vec2::ZERO,
        max: frame.window,
    });
    let body = around().put(
        &whole,
        follow(
            |tree| {
                let tab = shop(tree).and_then(|shop| shop.tab());
                (tab, Frame::of(tree.ui_size()).is_tight())
            },
            |_, (tab, is_tight)| body(*tab, *is_tight),
        ),
    );
    let asked = follow(
        |tree| tree.resource::<Screens>()?.bench.sure.clone(),
        |_, sure| match sure {
            Some((deed, why)) => {
                Child::from(plain().mouse(MouseFilter::Ignore).child(doubt(*deed, why)))
            }
            None => plain().untouchable().into(),
        },
    );
    plain()
        .fill()
        .name("workbench")
        .child(page::page(title(tree), beside, behind, body))
        .child(asked.fill().mouse(MouseFilter::Ignore))
}

/// What is between the strips, for one of the tabs.
fn body(tab: Option<Tab>, is_tight: bool) -> Element<Around> {
    match tab {
        Some(Tab::Upgrade) => parts::panes(is_tight),
        Some(tab) => make::panes(tab, is_tight),
        None => {
            let spot = page::between().broad([true; 4]);
            let words = label("Nothing can be done here.").style("Second");
            around().put(&spot, spot.panel("Sheet", u(1.2), words))
        }
    }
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
        screens.bench.done = None;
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
    // Said from how things are now: what is broken down is gone afterwards.
    let done = words_for(tree, deed);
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
    if let Some(bench) = bench(tree) {
        bench.done = done;
    }
}

/// What the player is told when `deed` has been done. A part that is put in is seen in its slot.
fn words_for(tree: &Tree, deed: Deed) -> Option<String> {
    let craft = tree.resource::<Play>()?.stepper.craft_screen_view()?;
    match deed {
        Deed::Install { .. } => None,
        Deed::Create(recipe) => {
            let made = craft.recipes.iter().find(|one| one.recipe == recipe)?;
            Some(format!("Made {}.", name_of(made)))
        }
        Deed::BreakDown(item) => {
            let gone = craft.breakdown.iter().find(|one| one.item.item == item)?;
            let kind = pieces(&craft);
            Some(format!("Broken down into {} {kind}.", gone.gives))
        }
    }
}

fn name_of(recipe: &CraftRecipeView) -> String {
    let name = recipe.text.name.clone().filter(|name| !name.is_empty());
    name.unwrap_or_else(|| recipe.template.clone())
}

/// Do it now, or after asking whether it is really meant.
fn wish(tree: &mut Tree, deed: Deed, doubt: Option<String>) {
    match (doubt, bench(tree)) {
        (Some(why), Some(bench)) => bench.sure = Some((deed, why)),
        _ => act(tree, deed, false),
    }
}

/// The question whether it is really meant.
fn doubt(deed: Deed, why: &str) -> Element<Center> {
    let deeds = row()
        .gap(u(0.6))
        .align_x(Align::End)
        .child(button("Go back").style("Choice").on_press(|tree, _| {
            if let Some(bench) = bench(tree) {
                bench.sure = None;
            }
        }))
        .child(
            button("Go ahead")
                .style("Primary")
                .on_press(move |tree, _| act(tree, deed, true)),
        );
    let content = column()
        .gap(u(0.8))
        .child(label(why).wrap(Wrap::WordSmart).expand_x())
        .child(deeds);
    modal("Frame", u(30.0), content)
}

fn pieces(craft: &CraftScreenView) -> &'static str {
    match craft.piece {
        CraftPiece::Components => "components",
        CraftPiece::Chemicals => "chemicals",
    }
}

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn a_refusal_is_told_in_words() {
        let told = |name| refusal(name, "chemicals");
        assert_eq!(told("not_enough_pieces"), "There are not enough chemicals.");
        assert_eq!(told("has_upgrades"), "Take its upgrades out first.");
        // One that has no words of its own is still told.
        assert_eq!(told("slot_filled"), "Slot filled.");
    }
}

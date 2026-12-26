// SPDX-License-Identifier: GPL-3.0-or-later
//! Who comes along: the core asks for a party, and says who can be chosen.

use std::collections::BTreeSet;

use cotoroid_protocol::PartySelectionView;
use siloxide::prelude::*;

use super::{Screens, icons, section_title, with_play, workspace};
use crate::play::Play;

/// Who is chosen so far.
#[derive(Debug, Default)]
pub struct Picks {
    /// Which of the core's questions this is the answer to.
    serial: u64,
    chosen: BTreeSet<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Companion {
    npc: i32,
    name: String,
    portrait: Option<String>,
    is_forced: bool,
    can: bool,
    is_chosen: bool,
}

fn companions(tree: &Tree) -> Option<(Vec<Companion>, PartySelectionView)> {
    let (play, screens) = (tree.resource::<Play>()?, tree.resource::<Screens>()?);
    let view = play.stepper.party_screen_view()?;
    let companions = view.slots.iter().map(|slot| {
        let face = slot
            .template
            .as_deref()
            .and_then(|template| play.audio.template_face(template));
        let name = play.stepper.companion_first_name(slot.npc);
        Companion {
            npc: slot.npc,
            name: name.unwrap_or_else(|| format!("Companion {}", slot.npc + 1)),
            portrait: face.and_then(|face| face.portrait),
            is_forced: slot.forced,
            can: slot.selectable && !slot.forced,
            is_chosen: slot.forced || screens.picks.chosen.contains(&slot.npc),
        }
    });
    Some((companions.collect(), view))
}

pub fn screen(tree: &mut Tree) -> Element<Panel> {
    let asked = tree.resource::<Play>().map(|play| {
        (
            play.stepper.party_screen_serial(),
            play.stepper.party_screen_view(),
        )
    });
    if let (Some((serial, Some(view))), Some(screens)) = (asked, tree.resource_mut::<Screens>())
        && screens.picks.serial != serial
    {
        let chosen = view.slots.iter().filter(|slot| slot.chosen && !slot.forced);
        screens.picks = Picks {
            serial,
            chosen: chosen.map(|slot| slot.npc).collect(),
        };
    }
    let watch = |tree: &Tree| {
        let picks = tree
            .resource::<Screens>()
            .map(|screens| screens.picks.chosen.clone());
        let serial = tree
            .resource::<Play>()
            .map(|play| play.stepper.party_screen_serial());
        (picks, serial)
    };
    let content = follow(watch, |tree, _| {
        let Some((companions, view)) = companions(tree) else {
            return Child::from(plain());
        };
        let count = companions.iter().filter(|one| one.is_chosen).count();
        let is_full = count >= view.max_picks as usize;
        let cards: Vec<_> = companions
            .iter()
            .map(|one| card(tree, one, is_full))
            .collect();
        let mut deeds = row()
            .gap(8.0)
            .child(label(&format!("{count} of {} chosen", view.max_picks)).expand_x());
        if view.forced.is_empty() {
            let cancel = button("Cancel").style("Choice");
            deeds = deeds.child(cancel.on_press(|tree, _| {
                with_play(tree, |play| _ = play.stepper.cancel_party_selection())
            }));
        }
        let deeds = deeds.child(
            button("Confirm")
                .style("Primary")
                .on_press(|tree, _| confirm(tree)),
        );
        column()
            .gap(12.0)
            .expand()
            .child(section_title("Who comes along?"))
            .child(
                scroll_down()
                    .expand()
                    .child(flow().gap(10.0, 10.0).expand_x().children(cards)),
            )
            .child(deeds)
            .into()
    });
    workspace("Party", spacer(), content.expand()).name("party selection")
}

fn card(tree: &Tree, one: &Companion, is_full: bool) -> Element<ButtonBox> {
    let mut words = column().gap(6.0).min_size(130.0, 170.0);
    words = match icons::find(tree, one.portrait.as_deref()) {
        Some((picture, _)) => {
            words.child(siloxide::ui::picture(picture, Vec2::splat(110.0)).align_x(Align::Center))
        }
        None => words.child(plain().min_height(110.0)),
    };
    let words = words.child(label(&one.name).align_x(Align::Center));
    let words = if one.is_forced {
        words.child(label("Must come").style("Warning").align_x(Align::Center))
    } else {
        words
    };
    let npc = one.npc;
    button_box(words)
        .style("Choice")
        .name(&one.name)
        .label(&one.name)
        .toggle()
        .on_if(one.is_chosen)
        .disabled(!one.can || (is_full && !one.is_chosen))
        .on_press(move |tree, _| {
            if let Some(screens) = tree.resource_mut::<Screens>()
                && !screens.picks.chosen.remove(&npc)
            {
                screens.picks.chosen.insert(npc);
            }
        })
}

fn confirm(tree: &mut Tree) {
    let Some((companions, _)) = companions(tree) else {
        return;
    };
    let chosen = companions
        .iter()
        .filter(|one| one.is_chosen)
        .map(|one| one.npc)
        .collect();
    with_play(tree, |play| _ = play.stepper.choose_party(chosen));
}

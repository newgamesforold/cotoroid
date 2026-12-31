// SPDX-License-Identifier: GPL-3.0-or-later
//! The cards beside the menu: that the game's files have changed, that a patch of the community is missing, or that the
//! second game was found. They stay as long as there is something to say.

use siloxide::prelude::*;

use super::{Page, Title, is_armed, look, open, say};
use crate::menu::setup::model::{self, FoundGame, PatchStatus};
use crate::menu::{first_run, patch_page, setup};
use crate::ui::theme::SIZE;

const WIDTH: f32 = 22.0 * SIZE;

/// What is known that the player may have to do something about.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cards {
    pub status: PatchStatus,
    /// A second game that is there and not set up.
    second: FoundGame,
}

impl Cards {
    /// Ask the setup.
    pub fn read(tree: &mut Tree) -> Self {
        let program = tree.resource::<crate::menu::Program>();
        let profile = program.map_or_else(String::new, |program| program.asked_profile.clone());
        let (status, second) = setup::with(tree, |setup| {
            let status = match setup.patch_status() {
                Ok(status) => status,
                Err(error) => {
                    log::info!("the community patches are not checked: {error}");
                    serde_json::Value::Null
                }
            };
            (status, setup.k2_found())
        });
        let mut status: PatchStatus = if status.is_null() {
            PatchStatus::default()
        } else {
            model::read(status)
        };
        // A profile named at the start may be one of the other game, which is not the setup's concern.
        if !profile.is_empty() && setup::game_of(&profile) != status.game {
            status = PatchStatus::default();
        }
        let second: FoundGame = model::read(second);
        if let Some(reason) = second.reason.as_deref().filter(|_| !second.offer) {
            log::info!("KotOR II is not offered: {reason}");
        }
        Self { status, second }
    }
}

/// Look again.
pub fn refresh(tree: &mut Tree) {
    let cards = Cards::read(tree);
    if let Some(title) = tree.resource_mut::<Title>() {
        title.cards = cards;
    }
}

/// What the cards depend on.
#[derive(Debug, PartialEq)]
pub struct Seen {
    cards: Cards,
    size: Vec2,
    is_behind: bool,
}

pub fn seen(tree: &Tree) -> Option<Seen> {
    let title = tree.resource::<Title>()?;
    Some(Seen {
        cards: title.cards.clone(),
        size: tree.ui_size(),
        is_behind: title.page != Page::Menu,
    })
}

/// All cards, from the foot of the free part beside the menu upwards.
pub fn screen(tree: &Tree) -> Element<Plain> {
    let all = plain().mouse(MouseFilter::Ignore);
    let Some(seen) = seen(tree).filter(|seen| !seen.is_behind) else {
        return all;
    };
    let cards: Vec<_> = patches(&seen.cards).into_iter().collect();
    if cards.is_empty() {
        return all;
    }
    let (size, edge) = (seen.size, seen.size.x * 0.025);
    let room = look::column(size)[0] - edge - 1.5 * SIZE;
    all.child(
        column()
            .name("cards")
            .mouse(MouseFilter::Ignore)
            .gap(0.5 * SIZE)
            .at(edge, 0.0, WIDTH.min(room), size.y * 0.93)
            .child(plain().expand_y().mouse(MouseFilter::Ignore))
            .children(cards),
    )
}

fn card<const N: usize>(
    heading: &str,
    text: &str,
    buttons: [Option<Element<Button>>; N],
) -> Element<Panel> {
    let buttons = buttons.into_iter().flatten();
    panel().style("Frame").child(
        column()
            .gap(0.5 * SIZE)
            .child(label(heading).style("Item").wrap(Wrap::WordSmart))
            .child(label(text).style("Second").wrap(Wrap::WordSmart))
            .child(flow().gap(0.5 * SIZE, 0.4 * SIZE).children(buttons)),
    )
}

/// A button that only works while the title is there.
fn does(text: &str, style: &str, act: impl Fn(&mut Tree) + 'static) -> Option<Element<Button>> {
    let button = button(text).style(style).on_press(move |tree, _| {
        if is_armed(tree) {
            act(tree);
        }
    });
    Some(button)
}

fn patches(cards: &Cards) -> Option<Element<Panel>> {
    let open_page = |tree: &mut Tree| open(tree, Page::Patches);
    if cards.status.unbuilt && cards.status.rebuild {
        let text = "Cotoroid has to build its game data once before you can play.";
        let build = does("Build now", "Primary", |tree| {
            open(tree, Page::Patches);
            patch_page::build(tree);
        });
        return Some(card("Game data not built yet", text, [build]));
    }
    if cards.status.rebuild {
        let text = "Cotoroid has to update its game data before you play.";
        let update = does("Update game data", "Primary", open_page);
        return Some(card("Your game files changed", text, [update]));
    }
    if let Some(notice) = &cards.status.notice {
        let off = (!notice.key.is_empty())
            .then(|| does("Don't show again", "Choice", dismiss))
            .flatten();
        let open = does(&notice.label, "Primary", open_page);
        return Some(card(&notice.heading, &notice.short, [open, off]));
    }
    cards.second.offer.then(|| {
        let text = "Knights of the Old Republic II is installed on this computer. Add it to play both games from Cotoroid.";
        let add = does("Add KotOR II", "Primary", add_second);
        let off = does("Don't show again", "Choice", |tree| {
            match setup::with(tree, |setup| setup.dismiss_k2_found()) {
                Ok(_) => refresh(tree),
                Err(error) => say(tree, &error),
            }
        });
        card("KotOR II found", text, [add, off])
    })
}

/// Set the second game up too, if that is possible.
pub fn add_second(tree: &mut Tree) {
    if setup::with(tree, |setup| setup.k2_addable()) {
        first_run::add_second(tree);
    }
}

/// Never say this about the patches again.
pub fn dismiss(tree: &mut Tree) {
    let title = tree.resource::<Title>();
    let notice = title.and_then(|title| title.cards.status.notice.clone());
    let key = notice.unwrap_or_default().key;
    match setup::with(tree, |setup| setup.dismiss_patch_notice(&key)) {
        Ok(_) => refresh(tree),
        Err(error) => say(tree, &error),
    }
}

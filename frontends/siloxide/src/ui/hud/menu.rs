// SPDX-License-Identifier: GPL-3.0-or-later
//! The small menus over the world (`actions_panel.gd`): what can be done with something that is locked, how to attack
//! someone, and what to do with a mine that was found.

use cotoroid_frontend::stepper::{TrapAction, TrapMarker};
use cotoroid_protocol::{EntityKind, ExtraAction, ObjectAction};
use siloxide::prelude::*;
use siloxide::ui::MenuItem;

use super::bar::mode_label;
use super::commands::{Kind as Watch, Use};
use super::fight::{seen_floor_at, with_fight};
use super::{in_units, name_at};
use crate::area::View;
use crate::play::{Play, metres};
use crate::traps::shape::is_meant;

/// The number of the skill in the rules.
pub(crate) const COMPUTER_USE: i32 = 0;

/// What an entry of a menu does.
#[derive(Debug, Clone, Copy)]
enum Deed {
    Nothing,
    Interact(usize),
    Lock(ObjectAction, usize),
    Attack(Use, usize),
    Skill(i32, usize),
    Trap(TrapAction, usize),
}

/// A menu that is about to be opened.
#[derive(Debug, Default)]
struct Menu {
    title: String,
    entries: Vec<(MenuItem, Deed)>,
}

impl Menu {
    fn new(title: String) -> Self {
        Self {
            title,
            entries: Vec::new(),
        }
    }

    fn add(&mut self, text: &str, tooltip: &str, is_there: bool, deed: Deed) {
        let item = MenuItem::new(text, self.entries.len() as i32)
            .tooltip(tooltip)
            .disabled(!is_there);
        self.entries.push((item, deed));
    }

    fn open(mut self, tree: &mut Tree, owner: NodeId, at: Vec2) {
        self.add("Cancel", "", true, Deed::Nothing);
        let mut title = MenuItem::separator();
        title.text = self.title;
        let mut items = vec![title];
        let (entries, deeds): (Vec<_>, Vec<_>) = self.entries.into_iter().unzip();
        items.extend(entries);
        let menu = tree.open_menu_with(owner, items, PopupAt::Point(at), move |tree, id| {
            let deed = usize::try_from(id).ok().and_then(|id| deeds.get(id));
            if let Some(deed) = deed {
                act(tree, *deed);
            }
        });
        tree.insert_resource(Opened(menu));
    }
}

/// The last of these menus. A resource of the tree.
#[derive(Debug, Clone, Copy)]
struct Opened(NodeId);

/// Whether one of these menus has been closed since this was asked last.
pub fn take_closed(tree: &mut Tree) -> bool {
    !is_open(tree) && tree.remove_resource::<Opened>().is_some()
}

/// Whether one of these menus is open. The mouse and the gamepad are for it then, and not for the world.
#[must_use]
pub fn is_open(tree: &Tree) -> bool {
    let menu = tree.resource::<Opened>();
    menu.is_some_and(|Opened(menu)| tree.contains(*menu) && tree.is_shown(*menu))
}

/// Close the menu that is open, if one is. Whatever it was about may not be there any more.
pub fn close(tree: &mut Tree) {
    if is_open(tree)
        && let Some(&Opened(menu)) = tree.resource::<Opened>()
    {
        tree.close_popup(menu);
    }
}

fn act(tree: &mut Tree, deed: Deed) {
    with_fight(tree, |fight, play, _| {
        let stepper = &mut play.stepper;
        match deed {
            Deed::Nothing => {}
            Deed::Interact(index) => {
                if let Err(error) = stepper.interact(index) {
                    log::info!("nothing is done: {error}");
                }
            }
            Deed::Lock(action, index) => {
                let sent = stepper.lock_action(action, index);
                fight.sent(sent, Watch::Lock);
            }
            Deed::Attack(what, index) => {
                fight.wake();
                fight.send(stepper, what, Some(index), false);
            }
            Deed::Skill(skill, index) => {
                let sent = stepper.use_skill(skill, Some(index));
                fight.sent(sent, Watch::Fight);
            }
            Deed::Trap(action, index) => {
                let sent = stepper.trap_action(action, index);
                fight.sent(sent, Watch::Lock);
            }
        }
    });
}

fn locked(play: &Play, index: usize) -> Option<Menu> {
    let stepper = &play.stepper;
    let extras = stepper.object_actions(index);
    if extras.is_empty() {
        return None;
    }
    let shown = stepper
        .entity_id(index)
        .and_then(|id| stepper.placeable_name(id))
        .filter(|name| !name.is_empty());
    let name = shown.unwrap_or_else(|| {
        let is_door = stepper.entity_kind(index) == Some(EntityKind::Door);
        if is_door { "The door" } else { "It" }.to_owned()
    });
    let mut menu = Menu::new(format!("{name} is locked"));
    menu.add("Try to open", "", true, Deed::Interact(index));
    for extra in extras {
        let ExtraAction {
            action,
            unavailable,
        } = extra;
        let text = match action {
            ObjectAction::Security => "Security".to_owned(),
            ObjectAction::Bash => "Bash".to_owned(),
            ObjectAction::AttachMine { item, opens } => mine_text(&stepper.mine_name(item), opens),
            // The core may learn others.
            _ => continue,
        };
        let deed = Deed::Lock(action, index);
        menu.add(&text, "", unavailable.is_none(), deed);
    }
    Some(menu)
}

fn mine_text(name: &str, opens: bool) -> String {
    let name = if name.is_empty() { "a mine" } else { name };
    let weak = if opens { "" } else { " (too weak)" };
    format!("Blast with {name}{weak}")
}

/// Offer what can be done with something that is locked. Returns whether it is.
pub fn offer_locked(tree: &mut Tree, owner: NodeId, index: usize, at: Vec2) -> bool {
    let menu = tree.resource::<Play>().and_then(|play| locked(play, index));
    let is_locked = menu.is_some();
    if let Some(menu) = menu {
        menu.open(tree, owner, at);
    }
    is_locked
}

/// Offer the ways to attack someone. Returns whether one can.
pub fn offer_attack(tree: &mut Tree, owner: NodeId, index: usize, at: Vec2) -> bool {
    let menu = tree
        .resource::<Play>()
        .filter(|play| play.stepper.is_attackable(index))
        .map(|play| {
            let stepper = &play.stepper;
            let name = name_at(stepper, index).unwrap_or_else(|| "Target".to_owned());
            let mut menu = Menu::new(name);
            menu.add("Attack", "", true, Deed::Interact(index));
            for mode in stepper.attack_modes().iter().filter(|mode| mode.fits) {
                let text = format!("{} (rank {})", mode_label(mode.mode), mode.rank);
                let tip = stepper.feat_description(mode.feat).unwrap_or_default();
                let deed = Deed::Attack(Use::Mode(mode.mode), index);
                menu.add(&text, &tip, true, deed);
            }
            let tip = stepper.skill_description(COMPUTER_USE).unwrap_or_default();
            let deed = Deed::Skill(COMPUTER_USE, index);
            menu.add("Computer Use", &tip, true, deed);
            menu
        });
    let is_enemy = menu.is_some();
    if let Some(menu) = menu {
        menu.open(tree, owner, at);
    }
    is_enemy
}

/// The mine at a point of the window that the party has found: the one that glows and has its name there.
fn trap_at(tree: &Tree, play: &Play, at: Vec2) -> Option<TrapMarker> {
    let traps = play.stepper.detected_traps();
    if traps.is_empty() {
        return None;
    }
    let point = seen_floor_at(tree, &play.stepper, at)?;
    let far = |trap: &TrapMarker| {
        let corners: Vec<Vec3> = trap.polygon.iter().map(|corner| metres(*corner)).collect();
        is_meant(point, metres(trap.center), &corners)
    };
    let meant = traps
        .into_iter()
        .filter_map(|trap| Some((far(&trap)?, trap)));
    meant
        .min_by(|(one, _), (other, _)| one.total_cmp(other))
        .map(|(_, trap)| trap)
}

/// Whether a point of the window is on a mine that the party has found.
#[must_use]
pub fn is_on_trap(tree: &Tree, play: &Play, at: Vec2) -> bool {
    trap_at(tree, play, at).is_some()
}

/// Offer what can be done with a mine that was found, at a place in pixels. Returns whether there is one.
pub fn offer_trap(tree: &mut Tree, owner: NodeId, at: Vec2) -> bool {
    let found = tree
        .resource::<Play>()
        .and_then(|play| trap_at(tree, play, at));
    let is_trained = tree
        .resource::<Play>()
        .is_some_and(|play| play.stepper.leader_works_on_mines());
    let Some((trap, index)) = found.and_then(|trap| Some((trap.clone(), trap.slot?))) else {
        return false;
    };
    let name = if trap.name.is_empty() {
        "Mine".to_owned()
    } else {
        trap.name.clone()
    };
    let mut menu = Menu::new(name);
    let disarm = Deed::Trap(TrapAction::Disarm, index);
    let can = trap.disarmable && is_trained;
    menu.add("Disarm", "", can, disarm);
    if trap.recoverable {
        let recover = Deed::Trap(TrapAction::Recover, index);
        menu.add("Recover", "", can, recover);
    }
    let place = in_units(tree, at);
    menu.open(tree, owner, place);
    true
}

/// What the mouse is on.
#[must_use]
pub fn hovered(tree: &Tree) -> Option<usize> {
    let (play, view) = (tree.resource::<Play>()?, tree.resource::<View>()?);
    play.stepper.index_of(view.hovered?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mine_that_is_too_weak_says_so() {
        assert_eq!(mine_text("", true), "Blast with a mine");
        assert_eq!(mine_text("Frag", false), "Blast with Frag (too weak)");
    }
}

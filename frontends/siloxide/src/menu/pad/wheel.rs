// SPDX-License-Identifier: GPL-3.0-or-later
//! The wheel of powers, open while the left trigger is held: the rules of `force_wheel.gd` with the engine's wheel. The right
//! stick chooses a line of powers, up and down on the cross choose which power of it, and letting go of the trigger casts it.
//! After the powers comes stealth, for whoever has what it takes: no button is left for it. The wheel opens for that alone too.

use cotoroid_protocol::{PowerView, QueueMode};
use siloxide::input::PadButton;
use siloxide::prelude::*;
use siloxide::ui::{Wheel, WheelChoice, wheel};

use super::Pad;
use crate::area::View;
use crate::play::Play;
use crate::settings;
use crate::ui::hud::fight::STEALTH;
use crate::ui::hud::{self, soft};
use crate::ui::{icons, with_play};

/// How far the stick has to be pushed to open it.
pub const PUSH: f32 = 0.5;
/// The most room that the picture of a power gets. The style of the wheel may give it less.
const ICON: f32 = 64.0;
/// Whether the clock is held while it is open.
const PAUSES: &str = "combat.pause_wheel";

/// The powers of a line, the weakest first, and the place of the one that is cast.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    line: i32,
    powers: Vec<PowerView>,
    chosen: usize,
}

impl Line {
    fn power(&self) -> Option<&PowerView> {
        self.powers.get(self.chosen)
    }
}

/// The wheel that is open.
#[derive(Debug)]
pub struct Open {
    node: NodeId,
    /// Whose powers they are, as their choices are kept.
    who: String,
    lines: Vec<Line>,
    /// Stealth comes after the lines.
    has_stealth: bool,
    /// Whether the clock was held before, if it is held for this.
    was_paused: Option<bool>,
}

/// The powers by their lines, in the order in which the lines came. The strongest of a line is cast unless the player has
/// chosen another one. Those that only conversations check for are left out.
fn lines(powers: Vec<PowerView>, chosen: impl Fn(i32) -> Option<i32>) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for power in powers.into_iter().filter(|power| !power.conversation) {
        match lines.iter_mut().find(|line| line.line == power.line) {
            Some(line) => line.powers.push(power),
            None => lines.push(Line {
                line: power.line,
                powers: vec![power],
                chosen: 0,
            }),
        }
    }
    for line in &mut lines {
        line.powers.sort_by_key(|power| (power.tier, power.spell));
        let own = chosen(line.line);
        let own = line
            .powers
            .iter()
            .position(|power| Some(power.spell) == own);
        line.chosen = own.unwrap_or(line.powers.len() - 1);
    }
    lines
}

fn is_usable(power: &PowerView) -> bool {
    power.affordable && power.blocked.is_none()
}

fn hint(line: &Line) -> String {
    let Some(power) = line.power() else {
        return String::new();
    };
    let cost = format!("Costs {} Force", power.cost);
    let cost = match line.powers.len() {
        1 => cost,
        count => format!("Tier {}/{count}  -  {cost}", line.chosen + 1),
    };
    if is_usable(power) {
        cost
    } else {
        format!("{cost}  (not now)")
    }
}

fn choice(tree: &Tree, line: &Line) -> WheelChoice {
    let Some((play, power)) = tree.resource::<Play>().zip(line.power()) else {
        return WheelChoice::default();
    };
    let name = play.stepper.power_name(power.spell);
    let choice = WheelChoice::new(name.as_deref().unwrap_or(&power.label)).hint(&hint(line));
    let icon = play.stepper.power_icon_resref(power.spell);
    match icons::known(tree, icon.as_deref()) {
        Some(name) => choice.named_icon(&name, ICON, ICON),
        None => choice,
    }
}

/// Whether the leader sneaks, and why they cannot, if they have what it takes to.
fn stealth(tree: &Tree) -> Option<(bool, &'static str)> {
    let (is_on, can, why) = tree.resource::<Play>()?.stepper.leader_stealth()?;
    (is_on || can).then_some((is_on, why))
}

fn stealth_choice(tree: &Tree, (is_on, why): (bool, &str)) -> WheelChoice {
    let name = if is_on { "Leave stealth" } else { "Stealth" };
    let hint = if is_on || why.is_empty() {
        "Skill"
    } else {
        "Skill  (not now)"
    };
    let choice = WheelChoice::new(name).hint(hint);
    let play = tree.resource::<Play>();
    let icon = play.and_then(|play| play.stepper.skill_icon_resref(STEALTH));
    match icons::known(tree, icon.as_deref()) {
        Some(name) => choice.named_icon(&name, ICON, ICON),
        None => choice,
    }
}

/// Whether there is anything to choose on it.
pub fn has_choices(tree: &Tree) -> bool {
    let knows_powers = tree.resource::<Play>().is_some_and(|play| {
        let leader = play.stepper.leader_id();
        leader.is_some_and(|leader| {
            let mut powers = play.stepper.powers(leader).into_iter();
            powers.any(|power| !power.conversation)
        })
    });
    knows_powers || stealth(tree).is_some()
}

/// Open it, if there is anything on it and it is not open yet.
pub fn open(tree: &mut Tree) {
    let Some((play, pad)) = tree.resource::<Play>().zip(tree.resource::<Pad>()) else {
        return;
    };
    let Some(leader) = play.stepper.leader_id().filter(|_| pad.wheel.is_none()) else {
        return;
    };
    let who = hud::name_of(play, leader);
    let own = |line| pad.tiers.get(&(who.clone(), line)).copied();
    let lines = lines(play.stepper.powers(leader), own);
    let stealth = stealth(tree);
    let choices = lines.iter().map(|line| choice(tree, line));
    let choices = choices.chain(stealth.map(|state| stealth_choice(tree, state)));
    let choices: Vec<_> = choices.collect();
    if choices.is_empty() {
        return;
    }
    let was_paused = settings::is_on(tree, PAUSES).then(|| {
        with_play(tree, |play| {
            let was = play.stepper.tactical_pause();
            play.stepper.set_tactical_pause(true);
            was
        })
    });
    let shown = wheel(choices)
        .name("powers")
        .on(|tree, _, input: &GuiInput| {
            if let InputEvent::PadButton {
                button,
                pressed: true,
                ..
            } = input.event
                && let Some(by) = steps(tree, button)
            {
                input.accept();
                step(tree, by);
            }
        })
        .on_choose(chosen);
    let node = tree.open_wheel(shown);
    if let Some(pad) = tree.resource_mut::<Pad>() {
        pad.wheel = Some(Open {
            node,
            who,
            lines,
            has_stealth: stealth.is_some(),
            was_paused,
        });
    }
}

/// Which way a button goes along a line. The shoulder buttons do so too, unless they turn pages.
fn steps(tree: &Tree, button: PadButton) -> Option<isize> {
    let node = tree.resource::<Pad>()?.wheel.as_ref()?.node;
    let has_pages = tree.get::<Wheel>(node)?.pages() > 1;
    match button {
        PadButton::DpadUp => Some(1),
        PadButton::DpadDown => Some(-1),
        PadButton::RightShoulder if !has_pages => Some(1),
        PadButton::LeftShoulder if !has_pages => Some(-1),
        _ => None,
    }
}

/// Take a stronger or a weaker power of the line that the stick is at, now and from now on.
fn step(tree: &mut Tree, by: isize) {
    let at = tree.resource::<Pad>().and_then(|pad| {
        let node = pad.wheel.as_ref()?.node;
        Some((node, tree.get::<Wheel>(node)?.chosen()?))
    });
    let Some((node, at)) = at else { return };
    let line = tree.resource_mut::<Pad>().and_then(|pad| {
        let open = pad.wheel.as_mut()?;
        let line = open.lines.get_mut(at)?;
        let last = line.powers.len() - 1;
        line.chosen = line.chosen.saturating_add_signed(by).min(last);
        let spell = line.power()?.spell;
        pad.tiers.insert((open.who.clone(), line.line), spell);
        Some(line.clone())
    });
    let Some(line) = line else { return };
    let new = choice(tree, &line);
    if let Some(wheel) = tree.get_mut::<Wheel>(node) {
        wheel.choices[at] = new;
    }
    tree.redraw(node);
}

/// The trigger came up: take what the stick is at.
pub fn let_go(tree: &mut Tree) {
    let node = tree
        .resource::<Pad>()
        .and_then(|pad| Some(pad.wheel.as_ref()?.node));
    if let Some(node) = node {
        tree.close_wheel(node);
    }
}

fn chosen(tree: &mut Tree, chosen: Option<usize>) {
    let open = tree.resource_mut::<Pad>().and_then(|pad| pad.wheel.take());
    let Some(open) = open else { return };
    if let Some(was) = open.was_paused {
        with_play(tree, |play| play.stepper.set_tactical_pause(was));
    }
    if open.has_stealth && chosen == Some(open.lines.len()) {
        hud::fight::toggle_stealth(tree);
        return;
    }
    let line = chosen.and_then(|at| open.lines.get(at));
    let Some(power) = line.and_then(Line::power) else {
        return;
    };
    if !is_usable(power) {
        hud::tell(tree, "Not available now");
        return;
    }
    let target = if power.hostile {
        let Some(enemy) = enemy(tree) else {
            hud::tell(tree, "Pick a target");
            return;
        };
        Some(enemy)
    } else {
        None
    };
    let spell = power.spell;
    with_play(tree, |play| {
        let sent = play
            .stepper
            .cast_power_queued(spell, target, QueueMode::Order);
        if let Err(error) = sent {
            log::warn!("the power could not be cast: {error:?}");
        }
    });
}

/// The enemy that was chosen, or the one that the player looks at.
fn enemy(tree: &Tree) -> Option<usize> {
    let play = tree.resource::<Play>()?;
    let selected = tree.resource::<View>()?.selected;
    let selected = selected.and_then(|id| play.stepper.index_of(id));
    let is_enemy = |index: &usize| play.stepper.is_attackable(*index);
    selected
        .filter(is_enemy)
        .or_else(|| soft::target(tree, play, None).filter(is_enemy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn power(spell: i32, line: i32, tier: u32) -> PowerView {
        PowerView {
            spell,
            line,
            tier,
            cost: 10 * i32::try_from(tier).unwrap_or(0),
            affordable: true,
            label: String::new(),
            hostile: false,
            blocked: None,
            range_mm: None,
            vitality: 0,
            conversation: false,
        }
    }

    #[test]
    fn powers_are_in_lines() {
        let powers = vec![power(5, 1, 2), power(9, 2, 1), power(4, 1, 1)];
        let made = lines(powers.clone(), |_| None);
        let first: Vec<i32> = made[0].powers.iter().map(|power| power.spell).collect();
        assert_eq!((first, made[0].chosen), (vec![4, 5], 1));
        assert_eq!(hint(&made[0]), "Tier 2/2  -  Costs 20 Force");
        assert_eq!(hint(&made[1]), "Costs 10 Force");
        let made = lines(powers, |line| (line == 1).then_some(4));
        assert_eq!(made[0].chosen, 0);
        let talk = PowerView {
            conversation: true,
            ..power(6, 6, 0)
        };
        assert!(lines(vec![talk], |_| None).is_empty());
    }
}

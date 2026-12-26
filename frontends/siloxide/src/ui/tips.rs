// SPDX-License-Identifier: GPL-3.0-or-later
//! What is shown when the mouse rests on something that one can do (`action_tooltip.gd`): what it is called, what kind of
//! thing it is, what it does and why it cannot be done now.

use cotoroid_frontend::stepper::Stepper;
use siloxide::prelude::*;

use super::hud::bar::{Deed, Known, Power, Slot, mode_label};
use super::kit;
use super::theme::SIZE;
use crate::play::Play;
use crate::ui::kit::Ink;

/// The widest that such a text is.
const WIDE: f32 = 22.0 * SIZE;

/// The words about something one can do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tip {
    pub title: String,
    pub kind: String,
    pub text: String,
    /// Why it cannot be done.
    pub note: String,
}

impl Tip {
    #[must_use]
    pub fn element(&self) -> Element<Column> {
        let mut words = column()
            .gap(3.0)
            .child(label(&self.title).style("TipTitle"));
        if !self.kind.is_empty() {
            words = words.child(label(&self.kind).uppercase().style("TipKind"));
        }
        // Text that is wrapped asks for no width, so that of its longest line is worked out here.
        for (text, style) in [(&self.text, "TipText"), (&self.note, "TipNote")] {
            if !text.is_empty() {
                words = words.child(wrapped(text, style, WIDE));
            }
        }
        words
    }

    /// Show it as the tooltip of something.
    pub fn add(&self, tree: &mut Tree, node: NodeId) {
        self.element().add(tree, node);
    }

    #[must_use]
    pub fn attack() -> Self {
        Self {
            title: "Attack".to_owned(),
            kind: "Basic attack".to_owned(),
            text: "Attack the target with the weapon in hand. The hit chance and damage show in the target panel."
                .to_owned(),
            note: String::new(),
        }
    }

    #[must_use]
    pub fn mode(stepper: &Stepper, mode: cotoroid_protocol::AttackMode) -> Self {
        let known = stepper.attack_modes();
        let known = known.iter().find(|one| one.mode == mode);
        let is_ranged = matches!(
            mode,
            cotoroid_protocol::AttackMode::RapidShot
                | cotoroid_protocol::AttackMode::SniperShot
                | cotoroid_protocol::AttackMode::PowerBlast
        );
        let arms = if is_ranged { "ranged" } else { "melee" };
        let feat = known.and_then(|one| stepper.feat_description(one.feat));
        Self {
            title: mode_label(mode).to_owned(),
            kind: match known {
                Some(one) => format!("Attack mode · rank {} · {arms}", one.rank),
                None => format!("Attack mode · {arms}"),
            },
            text: feat.unwrap_or_default(),
            note: if known.is_some_and(|one| one.fits) {
                String::new()
            } else {
                format!("Needs a {arms} weapon in hand")
            },
        }
    }

    #[must_use]
    pub fn power(stepper: &Stepper, power: &Power) -> Self {
        let note = match power.blocked {
            Some(why) => why,
            None if !power.is_affordable => "Not enough Force points",
            None => "",
        };
        Self {
            title: power.label.clone(),
            kind: format!("Force power · {} FP", power.cost),
            text: stepper.power_description(power.spell).unwrap_or_default(),
            note: note.to_owned(),
        }
    }

    #[must_use]
    pub fn skill(stepper: &Stepper, skill: i32, name: &str) -> Self {
        Self {
            title: name.to_owned(),
            kind: "Skill".to_owned(),
            text: stepper.skill_description(skill).unwrap_or_default(),
            note: String::new(),
        }
    }

    /// The words for a slot of the bar.
    #[must_use]
    pub fn slot(stepper: &Stepper, slot: &Slot) -> Option<Self> {
        Some(match slot.deed? {
            Deed::Attack => Self::attack(),
            Deed::Mode(mode) => Self::mode(stepper, mode),
            Deed::Power(_) => match slot.power() {
                Some(power) => Self::power(stepper, power),
                None => Self {
                    title: slot.label.clone(),
                    note: "Not known by this character".to_owned(),
                    ..Self::default()
                },
            },
        })
    }

    /// The words for a power that the leader knows.
    #[must_use]
    pub fn known_power(tree: &Tree, spell: i32) -> Option<Self> {
        let stepper = &tree.resource::<Play>()?.stepper;
        let known = Known::of(stepper);
        let power = known.powers.iter().find(|power| power.spell == spell)?;
        Some(Self::power(stepper, power))
    }
}

/// Text in several lines that is as wide as it needs, and no wider than `most`.
#[must_use]
pub fn wrapped(text: &str, style: &str, most: f32) -> Element<Label> {
    let whole = text.to_owned();
    let name = style.to_owned();
    label(text)
        .wrap(Wrap::WordSmart)
        .style(style)
        .min_width(guess(&whole, &name, most))
}

/// About how wide a text is in one line. The fonts are not at hand where widgets are made.
fn guess(text: &str, style: &str, most: f32) -> f32 {
    let letter = if style == "Faint" { 0.46 } else { 0.52 } * SIZE;
    let longest = text.lines().map(|line| line.chars().count()).max();
    (longest.unwrap_or(0) as f32 * letter + SIZE).min(most)
}

/// How a description is told apart from the name, for whoever builds a tip of other things.
#[must_use]
pub fn stats(rows: &[(String, String)]) -> Element<Grid> {
    let mut table = grid(2).gap(SIZE, 2.0);
    for (name, value) in rows {
        table = table
            .child(label(name).style("Faint"))
            .child(label(value).ink(kit::text_color(true)));
    }
    table
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What is told about a thing (`item_tooltip.gd`): its numbers beside those of what is worn, its properties and what it is.

use cotoroid_core::items::slots;
use cotoroid_protocol::EntityId;
use siloxide::prelude::*;

use super::figures::{Effect, Fact, Figures, Turn, effects, facts};
use super::goods::destination;
use super::inventory::Thing;
use super::kit::u;
use super::theme::{COLORS, SIZE};
use super::tips::wrapped;
use crate::play::Play;
use crate::ui::kit::Ink;

/// The widest that such a text is.
const WIDE: f32 = 22.0 * SIZE;

/// All that is told about a thing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub title: String,
    pub kind: String,
    pub facts: Vec<Fact>,
    /// The same of what is worn, if it is of the same kind.
    pub now: Vec<Fact>,
    /// What it is compared with, if it is of the same kind.
    pub worn: Option<String>,
    pub effects: Vec<Effect>,
    /// The powers that it would keep its wearer from using.
    pub blocks: Vec<String>,
    /// Whether all of them are named at once, for who has no mouse to ask with.
    pub names_all: bool,
    pub text: String,
    pub note: String,
}

/// The numbers of a thing in a slot of someone.
#[must_use]
pub fn figures(play: &Play, member: Option<EntityId>, thing: &Thing, slot: u8) -> Option<Figures> {
    let stepper = &play.stepper;
    Some(Figures {
        card: stepper.item_card(thing.good.id)?,
        total: member.and_then(|member| stepper.weapon_total(member, thing.good.id, slot)),
    })
}

impl About {
    /// `worn` is what `member` wears in the slot that the thing would go to.
    #[must_use]
    pub fn thing(
        play: &Play,
        member: Option<EntityId>,
        thing: &Thing,
        slot: Option<u8>,
        worn: Option<&Thing>,
    ) -> Self {
        let slot = slot.unwrap_or(slots::RIGHT_WEAPON);
        let own = figures(play, member, thing, slot);
        let worn = worn.filter(|worn| worn.good.id != thing.good.id);
        let other = worn.and_then(|worn| figures(play, member, worn, slot));
        let blocked = member
            .map(|member| play.stepper.powers_blocked_by_armour(member, thing.base))
            .unwrap_or_default();
        let mut about = Self {
            title: thing.good.text(),
            kind: thing.good.kind(),
            blocks: blocked,
            text: thing.about.clone(),
            ..Self::default()
        };
        if let Some(own) = own {
            about.compare(
                &own,
                other.as_ref(),
                worn.map(|worn| worn.good.name.as_str()),
            );
        }
        about
    }

    /// The same beside what `member` wears where the thing would go, for lists that are about no slot.
    #[must_use]
    pub fn beside_worn(play: &Play, member: Option<EntityId>, thing: &Thing) -> Self {
        let slot = member.and_then(|member| {
            let options = play.stepper.item_options(member, thing.good.id)?;
            let fits = options.equipment;
            let legal: Vec<u8> = fits
                .iter()
                .filter(|fit| fit.legal)
                .map(|fit| fit.slot)
                .collect();
            let all: Vec<u8> = fits.iter().map(|fit| fit.slot).collect();
            destination(&legal, None, None).or_else(|| destination(&all, None, None))
        });
        let worn = member.zip(slot).and_then(|(member, slot)| {
            let worn = play.stepper.equipment(member);
            let worn = worn.iter().find(|worn| worn.slot == slot)?;
            Some(super::inventory::thing(play, &worn.item))
        });
        Self::thing(play, member, thing, slot, worn.as_ref())
    }

    /// Tell the numbers of something beside those of what is worn.
    pub fn compare(&mut self, own: &Figures, worn: Option<&Figures>, name: Option<&str>) {
        self.facts = facts(own, worn);
        let same = worn.filter(|worn| {
            own.card.dice.is_some() == worn.card.dice.is_some()
                && own.card.base_defence.is_some() == worn.card.base_defence.is_some()
        });
        self.worn = same.and(name).map(str::to_owned);
        self.now = same.map(|worn| facts(worn, None)).unwrap_or_default();
        self.effects = effects(&own.card, same.map(|worn| &worn.card));
    }

    /// The numbers and the properties only.
    #[must_use]
    pub fn numbers(&self) -> Element<Column> {
        self.lines(false)
    }

    /// The same for a panel: a long number goes on in the next line, so that the panel is never made wider.
    #[must_use]
    pub fn numbers_in_a_panel(&self) -> Element<Column> {
        self.lines(true)
    }

    fn lines(&self, wraps: bool) -> Element<Column> {
        let mut lines = column().gap(2.0);
        for fact in &self.facts {
            let mut parts: Vec<Child> = vec![
                label(fact.name).style("TipText").ink(COLORS.text_2).into(),
                label(&fact.text).style("TipText").ink(COLORS.text).into(),
            ];
            if !fact.change.is_empty() {
                let change = label(&fact.change).style("TipText").name("change");
                parts.push(change.ink(color(fact.turn)).into());
            }
            lines = if wraps {
                lines.child(flow().gap(u(0.6), 2.0).expand_x().children(parts))
            } else {
                lines.child(row().gap(u(0.6)).children(parts))
            };
        }
        if let Some(worn) = self.worn.as_ref().filter(|_| !self.facts.is_empty()) {
            let text = format!("compared with {worn} (worn)");
            lines = lines.child(label(&text).style("TipText").ink(COLORS.text_2));
        }
        for effect in &self.effects {
            let text = format!("-  {}", effect.text);
            let line = if wraps {
                label(&text)
                    .style("TipText")
                    .wrap(Wrap::WordSmart)
                    .expand_x()
            } else {
                wrapped(&text, "TipText", WIDE)
            };
            lines = lines.child(line.ink(color(effect.turn)));
        }
        lines
    }

    fn has_numbers(&self) -> bool {
        !self.facts.is_empty() || !self.effects.is_empty()
    }

    /// Everything, for a tooltip.
    #[must_use]
    pub fn element(&self) -> Element<Column> {
        let mut words = column()
            .gap(u(0.5))
            .child(wrapped(&self.title, "TipTitle", WIDE))
            .child(label(&self.kind).style("TipKind"));
        if self.has_numbers() {
            words = words.child(self.numbers());
        }
        // Here is room for all of them.
        let blocks = blocks(&self.blocks, true);
        for (text, style) in [
            (&blocks, "TipNote"),
            (&self.text, "TipText"),
            (&self.note, "TipNote"),
        ] {
            if !text.is_empty() {
                words = words.child(wrapped(text, style, WIDE));
            }
        }
        words
    }
}

fn color(turn: Turn) -> Color {
    match turn {
        Turn::Better => COLORS.better,
        Turn::Same => COLORS.text_2,
        Turn::Worse => COLORS.worse,
    }
}

/// The powers that armour keeps someone from using. Only how many, if there are too many to name and not `all` are wanted.
#[must_use]
pub fn blocks(names: &[String], all: bool) -> String {
    const MOST: usize = 70;
    if names.is_empty() {
        return String::new();
    }
    let text = format!("Blocks Force powers: {}", names.join(", "));
    if !all && text.chars().count() > MOST {
        return format!("Blocks {} Force powers", names.len());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::blocks;

    #[test]
    fn many_powers_are_only_counted() {
        let names = |count: usize| vec!["Force Wave".to_owned(); count];
        assert_eq!(blocks(&[], false), "");
        assert_eq!(
            blocks(&names(2), false),
            "Blocks Force powers: Force Wave, Force Wave"
        );
        assert_eq!(blocks(&names(9), false), "Blocks 9 Force powers");
        assert!(blocks(&names(9), true).ends_with("Force Wave, Force Wave"));
    }
}

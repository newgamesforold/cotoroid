// SPDX-License-Identifier: GPL-3.0-or-later
//! The things that are quickly at hand, by their kinds: the rules of `combat_bar.gd` for them.

use cotoroid_frontend::stepper::{QuickbarRow, Stepper};
use cotoroid_protocol::{ItemId, QuickGroup};

use super::bar::Bars;

/// A kind of things: what it is called in the file, and the action of its key.
type Sort = (QuickGroup, &'static str, Option<&'static str>);

/// The kinds in the order in which they stand beside each other: what helps the party, most needed first, then what is for its enemies.
/// Mines are laid from the pack.
const KINDS: [Sort; 5] = [
    (QuickGroup::Healing, "healing", Some("quick_item_1")),
    (QuickGroup::Shields, "shields", Some("quick_shield")),
    (QuickGroup::Stims, "stims", Some("quick_item_2")),
    (QuickGroup::Grenades, "grenades", Some("quick_throw")),
    // What is built into a droid, such as a flame thrower.
    (QuickGroup::Other, "other", None),
];

/// Some things of the same sort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thing {
    /// What the sort is called in the file.
    pub key: String,
    /// What belongs to the kind only loosely comes last.
    order: (bool, i32, i32),
    kind: QuickGroup,
    pub item: ItemId,
    pub power: i32,
    pub name: String,
    pub icon: Option<String>,
    /// How many of them the party has. A sort that was used up keeps its place.
    pub count: u32,
    pub is_hostile: bool,
    pub is_self_only: bool,
    /// Whether it is for droids, or for the living. `None` if for both.
    for_droids: Option<bool>,
}

impl Thing {
    fn of(row: QuickbarRow) -> Self {
        let entry = row.entry;
        // An antidote helps whoever takes it, as a medpac does.
        let is_remedy = entry.group == QuickGroup::Other && !entry.hostile;
        Self {
            key: format!("{}:{}", entry.base_item, entry.power),
            order: (is_remedy, entry.base_item, entry.power),
            kind: if is_remedy {
                QuickGroup::Healing
            } else {
                entry.group
            },
            item: entry.item,
            power: entry.power,
            name: row.name,
            icon: row.icon_resref,
            count: entry.count,
            is_hostile: entry.hostile,
            is_self_only: entry.self_only,
            for_droids: match row.body_fit {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            },
        }
    }
}

/// One of the kinds, with what its slot uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    pub word: &'static str,
    /// The action of its key.
    pub key: Option<&'static str>,
    pub thing: Thing,
    /// Everything of the kind that the leader can use. Nothing if all of it is for other bodies.
    pub things: Vec<Thing>,
    pub total: u32,
}

impl Kind {
    /// What it is for, in a word.
    #[must_use]
    pub fn does(&self) -> &'static str {
        match self.word {
            "healing" if self.thing.for_droids == Some(true) => "Repair",
            "healing" => "Heal",
            "stims" => "Stim",
            "grenades" => "Grenade",
            "shields" => "Shield",
            _ => "Built in",
        }
    }
}

/// What the party has had at hand since the game began.
#[derive(Debug, Default)]
pub struct AtHand {
    seen: Vec<Thing>,
}

impl AtHand {
    pub fn update(&mut self, stepper: &Stepper, bars: &Bars) -> Vec<Kind> {
        self.learn(stepper.quickbar().into_iter().map(Thing::of).collect());
        self.kinds(stepper.leader_is_droid(), bars)
    }

    fn learn(&mut self, now: Vec<Thing>) {
        for thing in &mut self.seen {
            thing.count = 0;
        }
        for thing in now {
            match self.seen.iter_mut().find(|old| old.key == thing.key) {
                Some(old) => *old = thing,
                None => self.seen.push(thing),
            }
        }
    }

    fn kinds(&self, is_droid: bool, bars: &Bars) -> Vec<Kind> {
        let kinds = KINDS.iter().filter_map(|(kind, word, key)| {
            let mut seen: Vec<_> = self.seen.iter().filter(|one| one.kind == *kind).collect();
            seen.sort_by_key(|thing| thing.order);
            let fits = |thing: &&&Thing| thing.for_droids.is_none_or(|droids| droids == is_droid);
            let things: Vec<Thing> = seen.iter().filter(fits).map(|one| (*one).clone()).collect();
            // Nobody else can use what is built into a droid.
            if *kind == QuickGroup::Other && things.is_empty() {
                return None;
            }
            let thing = match usual(word, is_droid, &things, bars) {
                Some(thing) => thing.clone(),
                // Shown all the same, so that one sees that there is something for others.
                None => Thing {
                    count: 0,
                    ..(*seen.first()?).clone()
                },
            };
            Some(Kind {
                word,
                key: *key,
                thing,
                total: things.iter().map(|thing| thing.count).sum(),
                things,
            })
        });
        kinds.collect()
    }
}

/// How a choice for a kind and a body is called in the file.
fn for_body(word: &str, is_droid: bool) -> String {
    format!("{word}/{}", if is_droid { "droid" } else { "living" })
}

/// What the player chose for this body, else what they chose at all, else the first that is left.
fn usual<'a>(word: &str, is_droid: bool, things: &'a [Thing], bars: &Bars) -> Option<&'a Thing> {
    let body = for_body(word, is_droid);
    let wanted = [bars.chosen_item(&body), bars.chosen_item(word)];
    let mut chosen = wanted
        .into_iter()
        .flatten()
        .filter_map(|key| things.iter().find(|thing| thing.key == key));
    let first = chosen.clone().next();
    chosen
        .find(|thing| thing.count > 0)
        .or_else(|| things.iter().find(|thing| thing.count > 0))
        .or(first)
        .or(things.first())
}

/// Have the slot of a kind use this from now on.
pub fn choose(bars: &mut Bars, word: &str, thing: &Thing) {
    match thing.for_droids {
        Some(is_droid) => bars.choose_item(&for_body(word, is_droid), &thing.key),
        None => bars.choose_item(word, &thing.key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(id: i32, count: u32, for_droids: Option<bool>) -> Thing {
        Thing {
            key: format!("{id}:1"),
            order: (false, id, 1),
            kind: QuickGroup::Healing,
            item: ItemId(id as u32),
            power: 1,
            name: format!("Thing {id}"),
            icon: None,
            count,
            is_hostile: false,
            is_self_only: false,
            for_droids,
        }
    }

    #[test]
    fn what_was_used_up_keeps_its_place_and_the_next_one_is_used() {
        let mut hand = AtHand::default();
        let mut bars = Bars::default();
        hand.learn(vec![thing(2, 3, None), thing(1, 1, None)]);
        let kinds = hand.kinds(false, &bars);
        assert_eq!((kinds.len(), kinds[0].total), (1, 4));
        assert_eq!(kinds[0].thing.name, "Thing 1");
        choose(&mut bars, "healing", &thing(2, 3, None));
        assert_eq!(hand.kinds(false, &bars)[0].thing.name, "Thing 2");
        hand.learn(vec![thing(1, 1, None)]);
        let kind = &hand.kinds(false, &bars)[0];
        assert_eq!(kind.thing.name, "Thing 1");
        assert_eq!(kind.things.len(), 2);
        hand.learn(Vec::new());
        assert_eq!(hand.kinds(false, &bars)[0].thing.name, "Thing 2");
    }

    #[test]
    fn a_droid_uses_other_things_than_the_living() {
        let mut hand = AtHand::default();
        let mut bars = Bars::default();
        hand.learn(vec![thing(1, 1, Some(false)), thing(2, 1, Some(true))]);
        assert_eq!(hand.kinds(false, &bars)[0].thing.name, "Thing 1");
        assert_eq!(hand.kinds(true, &bars)[0].thing.name, "Thing 2");
        // A choice for droids does not change what the others use.
        choose(&mut bars, "healing", &thing(2, 1, Some(true)));
        assert_eq!(hand.kinds(false, &bars)[0].thing.name, "Thing 1");
        let mut hand = AtHand::default();
        hand.learn(vec![thing(2, 1, Some(true))]);
        let kind = &hand.kinds(false, &bars)[0];
        assert!(kind.things.is_empty() && kind.total == 0 && kind.thing.count == 0);
    }

    #[test]
    fn what_is_built_into_a_droid_is_only_there_while_it_leads() {
        let mut hand = AtHand::default();
        let bars = Bars::default();
        let flames = Thing {
            kind: QuickGroup::Other,
            ..thing(5, 1, Some(true))
        };
        hand.learn(vec![thing(1, 1, None), flames]);
        let words = |is_droid| {
            let kinds = hand.kinds(is_droid, &bars).into_iter();
            kinds.map(|kind| kind.word).collect::<Vec<_>>()
        };
        assert_eq!(words(false), ["healing"]);
        assert_eq!(words(true), ["healing", "other"]);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How the things of the party are sorted, searched and put on (`inventory_logic.gd`). Nothing here asks or changes the
//! core.

use cotoroid_core::items::{WeaponFamily, slots};
use cotoroid_protocol::ItemId;
use siloxide::ui::{Rating, Search};

const HANDS: u32 = 1 << slots::RIGHT_WEAPON
    | 1 << slots::LEFT_WEAPON
    | 1 << slots::RIGHT_WEAPON_2
    | 1 << slots::LEFT_WEAPON_2;
const ARMOUR: u32 = 1 << slots::BODY;
const GEAR: u32 = 1 << slots::HEAD
    | 1 << slots::HANDS
    | 1 << slots::LEFT_ARM
    | 1 << slots::RIGHT_ARM
    | 1 << slots::IMPLANT
    | 1 << slots::BELT;

/// The things that fit to what was typed, in the order they have. Those with typing errors only count if nothing fits without.
pub fn found<T>(
    typed: &str,
    things: impl IntoIterator<Item = T>,
    rate: impl Fn(&Search, &T) -> Option<Rating>,
) -> Vec<T> {
    let things = things.into_iter().enumerate();
    let mut found = Search::new(typed).best_first(things, |search, (_, thing)| rate(search, thing));
    found.sort_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, thing)| thing).collect()
}

/// What sort of thing something is. It is of one only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Class {
    Weapon,
    Armour,
    Gear,
    Usable,
    Upgrade,
    Plot,
    #[default]
    Other,
}

/// A thing as far as its place in a list goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Good {
    pub id: ItemId,
    pub name: String,
    /// The places where it can be worn, one bit each.
    pub slots: u32,
    pub is_usable: bool,
    pub is_plot: bool,
    pub is_upgrade: bool,
    pub count: u32,
    pub charges: i32,
    /// The order in which the things came.
    pub arrived: i64,
    /// What a weapon or armour is worth in a fight, in tenths, and how much more that is than what is worn there.
    pub worth: Option<i32>,
    pub gain: Option<i32>,
    /// The family of a weapon.
    pub family: Option<WeaponFamily>,
}

impl Good {
    #[must_use]
    pub fn class(&self) -> Class {
        if self.is_upgrade {
            Class::Upgrade
        } else if self.slots & HANDS != 0 {
            Class::Weapon
        } else if self.slots & ARMOUR != 0 {
            Class::Armour
        } else if self.slots & GEAR != 0 {
            Class::Gear
        } else if self.is_usable {
            Class::Usable
        } else if self.is_plot {
            Class::Plot
        } else {
            Class::Other
        }
    }

    /// Its name, how many there are and how often it can still be used.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = self.name.clone();
        if self.count > 1 {
            text += &format!("  ×{}", self.count);
        }
        match self.charges {
            ..=0 => {}
            1 => text += "  (1 charge)",
            charges => text += &format!("  ({charges} charges)"),
        }
        text
    }

    /// What sort of thing it is, in words.
    #[must_use]
    pub fn kind(&self) -> String {
        let class = self.class();
        let mut text = match class {
            Class::Weapon => "Weapon",
            Class::Armour => "Armour",
            Class::Gear => "Gear",
            Class::Usable => "Usable",
            Class::Upgrade => "Upgrade",
            Class::Plot => "Plot item",
            Class::Other => "Item",
        }
        .to_owned();
        if self.is_usable && class != Class::Usable {
            text += ", usable";
        }
        if self.is_plot && class != Class::Plot {
            text += ", plot item";
        }
        text
    }

    /// Whether it is of the kind that goes into `slot`. Either hand takes every weapon: one for two hands then goes into
    /// the right one.
    #[must_use]
    pub fn fits(&self, slot: u8) -> bool {
        let mask = if is_hand(slot) { HANDS } else { bit(slot) };
        self.slots & mask != 0
    }
}

fn bit(slot: u8) -> u32 {
    1_u32.checked_shl(slot.into()).unwrap_or(0)
}

fn is_hand(slot: u8) -> bool {
    bit(slot) & HANDS != 0
}

/// A part of the pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    All,
    Weapons,
    Armour,
    Gear,
    Usable,
    Upgrades,
    Plot,
    Other,
}

pub const TABS: [(Tab, &str); 8] = [
    (Tab::All, "All"),
    (Tab::Weapons, "Weapons"),
    (Tab::Armour, "Armour"),
    (Tab::Gear, "Gear"),
    (Tab::Usable, "Usable"),
    (Tab::Upgrades, "Upgrades"),
    (Tab::Plot, "Plot"),
    (Tab::Other, "Other"),
];

/// The families of weapons, for a pack with many of them.
pub const FAMILIES: [(WeaponFamily, &str); 5] = [
    (WeaponFamily::Lightsaber, "Lightsabers"),
    (WeaponFamily::Melee, "Melee"),
    (WeaponFamily::Pistol, "Pistols"),
    (WeaponFamily::Rifle, "Rifles"),
    (WeaponFamily::Heavy, "Heavy"),
];

/// How many weapons there are of each family, without those of which there is nothing. Nothing if all are of one,
/// unless one is `chosen`: there must be a way back from it.
#[must_use]
pub fn families<'a>(
    goods: impl Iterator<Item = &'a Good> + Clone,
    chosen: Option<WeaponFamily>,
) -> Vec<(WeaponFamily, usize)> {
    let count = |family| {
        let goods = goods.clone();
        goods.filter(|good| good.family == Some(family)).count()
    };
    let counts = FAMILIES.map(|(family, _)| (family, count(family)));
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.retain(|(family, count)| *count > 0 || Some(*family) == chosen);
    if counts.len() < 2 && chosen.is_none() {
        counts.clear();
    }
    counts
}

impl Tab {
    #[must_use]
    pub fn holds(self, good: &Good) -> bool {
        let class = good.class();
        match self {
            Self::All => true,
            Self::Weapons => class == Class::Weapon,
            Self::Armour => class == Class::Armour,
            Self::Gear => class == Class::Gear,
            // Whatever else it can do.
            Self::Usable => good.is_usable,
            Self::Upgrades => class == Class::Upgrade,
            Self::Plot => good.is_plot,
            Self::Other => class == Class::Other,
        }
    }

    /// Where the things for a slot are.
    #[must_use]
    pub fn of(slot: u8) -> Self {
        let bit = bit(slot);
        if bit & HANDS != 0 {
            Self::Weapons
        } else if bit & ARMOUR != 0 {
            Self::Armour
        } else if bit & GEAR != 0 {
            Self::Gear
        } else {
            Self::All
        }
    }

    /// The one before or after it, in a circle.
    #[must_use]
    pub fn step(self, by: isize) -> Self {
        let place = TABS.iter().position(|(tab, _)| *tab == self).unwrap_or(0);
        let place = (place as isize + by).rem_euclid(TABS.len() as isize);
        TABS[place as usize].0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    #[default]
    Type,
    Name,
    /// The strongest first.
    Worth,
    /// What is most of a gain first.
    Gain,
    /// What came last is first.
    Recent,
    /// The dearest first. Only a store has prices, and sorts by them itself.
    Price,
}

/// Which things are listed, and how.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sieve {
    pub tab: Tab,
    pub words: String,
    /// A slot that was chosen first: only what goes there is listed.
    pub slot: Option<u8>,
    /// Only weapons of this family.
    pub family: Option<WeaponFamily>,
    pub order: Order,
    pub is_reversed: bool,
}

impl Sieve {
    /// Whether something is of the kind that is looked at, whatever is searched for.
    #[must_use]
    pub fn keeps(&self, good: &Good) -> bool {
        self.tab.holds(good)
            && self.slot.is_none_or(|slot| good.fits(slot))
            && self.family.is_none_or(|own| good.family == Some(own))
    }

    /// The things that are listed, in order.
    #[must_use]
    pub fn sift(&self, goods: &[Good]) -> Vec<Good> {
        let kept = goods.iter().filter(|good| self.keeps(good)).cloned();
        let mut kept = found(&self.words, kept, |search, good| search.rate(&[&good.name]));
        let name = |good: &Good| good.name.to_lowercase();
        // What came at the same time stays as the pack lists it.
        kept.sort_by_key(|good| good.arrived);
        match self.order {
            Order::Type => kept.sort_by_key(|good| (good.class(), name(good))),
            Order::Name => kept.sort_by_key(name),
            // What cannot be compared is last.
            Order::Worth => kept.sort_by_key(|good| std::cmp::Reverse(good.worth)),
            Order::Gain => kept.sort_by_key(|good| std::cmp::Reverse(good.gain)),
            Order::Recent => kept.reverse(),
            Order::Price => {}
        }
        if self.is_reversed {
            kept.reverse();
        }
        kept
    }

    /// Look at another part of the pack. A slot whose things are not there is no longer looked for.
    pub fn turn_to(&mut self, tab: Tab) {
        self.tab = tab;
        let has_worth = matches!(tab, Tab::Weapons | Tab::Armour);
        // An order by numbers is only for what has them, and is then the usual one.
        match self.order {
            Order::Type if has_worth => self.order = Order::Worth,
            Order::Worth | Order::Gain if !has_worth => self.order = Order::Type,
            _ => {}
        }
        self.slot = self.slot.filter(|slot| Tab::of(*slot) == tab);
        self.family = None;
    }
}

/// Where a thing goes among the slots that it may go to: where one wanted it first, then where one chose, then into the
/// right hand, and otherwise into the first.
#[must_use]
pub fn destination(legal: &[u8], first: Option<u8>, chosen: Option<u8>) -> Option<u8> {
    let wished = [first, chosen, Some(slots::RIGHT_WEAPON)];
    let wished = wished
        .into_iter()
        .flatten()
        .find(|slot| legal.contains(slot));
    wished.or_else(|| legal.first().copied())
}

/// The slots that become empty when something goes into `slot`.
#[must_use]
pub fn emptied(slot: u8, takes_both_hands: bool) -> Vec<u8> {
    let mut emptied = vec![slot];
    if slot == slots::RIGHT_WEAPON && takes_both_hands {
        emptied.push(slots::LEFT_WEAPON);
    }
    emptied
}

/// Why something cannot be worn, from the core's own words for it.
#[must_use]
pub fn refusal(reason: &str) -> &'static str {
    const TEXTS: [(&str, &str); 10] = [
        ("InCombat", "Armour cannot be changed during a fight."),
        ("NotProficient", "Not proficient with that."),
        ("WrongBody", "That cannot be worn by this character."),
        ("ClassLimit", "Not usable by this class."),
        ("FeatLimit", "A required feat is missing."),
        ("AlignmentLimit", "Not usable at this alignment."),
        ("AbilityLimit", "An ability score is too low for it."),
        ("OffHandBlocked", "Both hands are in use."),
        ("SlotNotAllowed", "It does not go there."),
        ("NonEquippable", "That cannot be equipped."),
    ];
    let found = TEXTS
        .iter()
        .find(|(name, _)| reason.contains(&format!("({name})")));
    found.map_or("Cannot equip that.", |(_, text)| text)
}

/// A sum with a comma between the thousands.
#[must_use]
pub fn grouped(sum: u32) -> String {
    let digits = sum.to_string();
    let mut text = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good(id: u32, name: &str, slots: u32) -> Good {
        Good {
            id: ItemId(id),
            name: name.to_owned(),
            slots,
            is_usable: false,
            is_plot: false,
            is_upgrade: false,
            count: 1,
            charges: 0,
            arrived: i64::from(id),
            worth: None,
            gain: None,
            family: None,
        }
    }

    fn pack() -> Vec<Good> {
        let sword = good(1, "Sword", 1 << slots::RIGHT_WEAPON);
        let robe = good(2, "robe", ARMOUR);
        let med = Good {
            is_usable: true,
            count: 3,
            charges: 2,
            ..good(3, "Medpac", 0)
        };
        let mask = Good {
            is_plot: true,
            ..good(4, "Mask", 1 << slots::HEAD)
        };
        vec![med, sword, mask, robe]
    }

    fn names(goods: &[Good]) -> Vec<&str> {
        goods.iter().map(|good| good.name.as_str()).collect()
    }

    #[test]
    fn the_pack_is_sorted_and_searched() {
        let mut sieve = Sieve::default();
        assert_eq!(
            names(&sieve.sift(&pack())),
            ["Sword", "robe", "Mask", "Medpac"]
        );
        sieve.order = Order::Name;
        assert_eq!(
            names(&sieve.sift(&pack())),
            ["Mask", "Medpac", "robe", "Sword"]
        );
        sieve.is_reversed = true;
        assert_eq!(
            names(&sieve.sift(&pack())),
            ["Sword", "robe", "Medpac", "Mask"]
        );
        let sieve = Sieve {
            order: Order::Recent,
            words: " M".to_owned(),
            ..Sieve::default()
        };
        assert_eq!(names(&sieve.sift(&pack())), ["Mask", "Medpac"]);
        let typed = |words: &str| {
            let words = words.to_owned();
            let sieve = Sieve {
                words,
                ..Sieve::default()
            };
            sieve.sift(&pack())
        };
        assert_eq!(names(&typed("medpca")), ["Medpac"], "a typing error");
        assert!(typed("blaster").is_empty());
    }

    #[test]
    fn a_slot_shows_only_what_goes_there_until_another_part_is_looked_at() {
        let mut sieve = Sieve {
            tab: Tab::of(slots::LEFT_WEAPON),
            slot: Some(slots::LEFT_WEAPON),
            ..Sieve::default()
        };
        // It goes into the right hand, but one looks for weapons.
        assert_eq!(names(&sieve.sift(&pack())), ["Sword"]);
        sieve.turn_to(Tab::Plot);
        assert_eq!(sieve.slot, None);
        assert_eq!(names(&sieve.sift(&pack())), ["Mask"]);
        assert_eq!(Tab::All.step(-1), Tab::Other);
        assert_eq!(Tab::Other.step(1), Tab::All);
    }

    #[test]
    fn weapons_can_be_cut_down_to_one_family() {
        let of = |id, name: &str, family| Good {
            family: Some(family),
            ..good(id, name, 1 << slots::RIGHT_WEAPON)
        };
        let pistol = of(1, "Blaster", WeaponFamily::Pistol);
        let sword = of(2, "Sword", WeaponFamily::Melee);
        let pack = [pistol, sword, good(3, "Robe", ARMOUR)];
        let counts = families(pack.iter(), None);
        assert_eq!(
            counts,
            [(WeaponFamily::Melee, 1), (WeaponFamily::Pistol, 1)]
        );
        assert!(
            families(pack[1..].iter(), None).is_empty(),
            "nothing to choose"
        );
        let left = families(pack[1..].iter(), Some(WeaponFamily::Pistol));
        assert_eq!(left, [(WeaponFamily::Melee, 1), (WeaponFamily::Pistol, 0)]);
        let mut sieve = Sieve {
            tab: Tab::Weapons,
            family: Some(WeaponFamily::Pistol),
            ..Sieve::default()
        };
        assert_eq!(names(&sieve.sift(&pack)), ["Blaster"]);
        // Another part of the pack has no families.
        sieve.turn_to(Tab::Armour);
        assert_eq!(names(&sieve.sift(&pack)), ["Robe"]);
    }

    #[test]
    fn a_thing_says_what_it_is() {
        let pack = pack();
        assert_eq!(pack[0].text(), "Medpac  ×3  (2 charges)");
        assert_eq!(pack[0].kind(), "Usable");
        assert_eq!(pack[2].kind(), "Gear, plot item");
    }

    #[test]
    fn a_weapon_goes_into_the_right_hand_unless_told_otherwise() {
        let hands = [slots::LEFT_WEAPON, slots::RIGHT_WEAPON];
        assert_eq!(destination(&hands, None, None), Some(slots::RIGHT_WEAPON));
        let left = Some(slots::LEFT_WEAPON);
        assert_eq!(destination(&hands, None, left), left);
        assert_eq!(destination(&hands, left, Some(slots::RIGHT_WEAPON)), left);
        assert_eq!(destination(&[slots::BELT], left, None), Some(slots::BELT));
        assert_eq!(destination(&[], left, left), None);
        assert_eq!(
            emptied(slots::RIGHT_WEAPON, true),
            [slots::RIGHT_WEAPON, slots::LEFT_WEAPON]
        );
        assert_eq!(emptied(slots::LEFT_WEAPON, true), [slots::LEFT_WEAPON]);
    }

    #[test]
    fn a_refusal_and_a_sum_are_told_in_words() {
        assert_eq!(
            refusal("CannotEquip(OffHandBlocked)"),
            "Both hands are in use."
        );
        assert_eq!(refusal("UnknownItem"), "Cannot equip that.");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(grouped(999), "999");
    }
}

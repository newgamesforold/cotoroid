// SPDX-License-Identifier: GPL-3.0-or-later

//! The K1 inventory slots (ADR-0025 decision 3).
//!
//! A slot is the number of an `INVENTORY_SLOT_*` constant of `nwscript.nss`;
//! its **flag** is `1 << slot`, the bit a `baseitems.2da` `equipableslots`
//! mask and the struct id of an `Equip_ItemList` entry use. The list below
//! is the K1 list; the module load checks every constant against the
//! profile's registry ([`crate::items::check_slot_constants`]) and counts
//! a mismatch instead of trusting this table silently.
//!
//! Nothing here names a module, tag or resref of the game.

/// `INVENTORY_SLOT_HEAD`.
pub const HEAD: u8 = 0;
/// `INVENTORY_SLOT_BODY`.
pub const BODY: u8 = 1;
/// `INVENTORY_SLOT_HANDS`.
pub const HANDS: u8 = 3;
/// `INVENTORY_SLOT_RIGHTWEAPON`: the main hand.
pub const RIGHT_WEAPON: u8 = 4;
/// `INVENTORY_SLOT_LEFTWEAPON`: the off hand.
pub const LEFT_WEAPON: u8 = 5;
/// `INVENTORY_SLOT_LEFTARM`.
pub const LEFT_ARM: u8 = 7;
/// `INVENTORY_SLOT_RIGHTARM`.
pub const RIGHT_ARM: u8 = 8;
/// `INVENTORY_SLOT_IMPLANT`.
pub const IMPLANT: u8 = 9;
/// `INVENTORY_SLOT_BELT`.
pub const BELT: u8 = 10;
/// `INVENTORY_SLOT_CWEAPON_L`: a creature's left natural weapon.
pub const CREATURE_LEFT: u8 = 14;
/// `INVENTORY_SLOT_CWEAPON_R`: a creature's right natural weapon.
pub const CREATURE_RIGHT: u8 = 15;
/// `INVENTORY_SLOT_CWEAPON_B`: a creature's bite or body weapon.
pub const CREATURE_BODY: u8 = 16;
/// `INVENTORY_SLOT_CARMOUR`: a creature's natural armour.
pub const CREATURE_ARMOUR: u8 = 17;
/// `INVENTORY_SLOT_RIGHTWEAPON2`: the second weapon set's main hand.
pub const RIGHT_WEAPON_2: u8 = 18;
/// `INVENTORY_SLOT_LEFTWEAPON2`: the second weapon set's off hand.
pub const LEFT_WEAPON_2: u8 = 19;

/// Every K1 slot: the `nwscript.nss` constant name and its number, in slot
/// order.
pub const K1_SLOTS: [(&str, u8); 15] = [
    ("INVENTORY_SLOT_HEAD", HEAD),
    ("INVENTORY_SLOT_BODY", BODY),
    ("INVENTORY_SLOT_HANDS", HANDS),
    ("INVENTORY_SLOT_RIGHTWEAPON", RIGHT_WEAPON),
    ("INVENTORY_SLOT_LEFTWEAPON", LEFT_WEAPON),
    ("INVENTORY_SLOT_LEFTARM", LEFT_ARM),
    ("INVENTORY_SLOT_RIGHTARM", RIGHT_ARM),
    ("INVENTORY_SLOT_IMPLANT", IMPLANT),
    ("INVENTORY_SLOT_BELT", BELT),
    ("INVENTORY_SLOT_CWEAPON_L", CREATURE_LEFT),
    ("INVENTORY_SLOT_CWEAPON_R", CREATURE_RIGHT),
    ("INVENTORY_SLOT_CWEAPON_B", CREATURE_BODY),
    ("INVENTORY_SLOT_CARMOUR", CREATURE_ARMOUR),
    ("INVENTORY_SLOT_RIGHTWEAPON2", RIGHT_WEAPON_2),
    ("INVENTORY_SLOT_LEFTWEAPON2", LEFT_WEAPON_2),
];

/// The natural-weapon slots [`crate::items::equipped_weapon`] falls back to,
/// in order (provisional).
pub const NATURAL_WEAPON_ORDER: [u8; 3] = [CREATURE_RIGHT, CREATURE_LEFT, CREATURE_BODY];

/// The highest slot number a mask can hold (`equipableslots` is 32 bits).
pub const MAX_SLOT: u8 = 31;

/// The flag of a slot (`1 << slot`); 0 for a number above [`MAX_SLOT`].
#[must_use]
pub const fn flag(slot: u8) -> u32 {
    if slot <= MAX_SLOT { 1 << slot } else { 0 }
}

/// The slot a one-bit flag names, or `None` for a mask with zero or several
/// bits (the struct id of an `Equip_ItemList` entry that is not a slot).
#[must_use]
pub fn slot_of_flag(flag: u32) -> Option<u8> {
    (flag.count_ones() == 1).then(|| u8::try_from(flag.trailing_zeros()).unwrap_or(0))
}

/// The lowest slot a mask allows, if any.
#[must_use]
pub fn first_slot(mask: u32) -> Option<u8> {
    (mask != 0).then(|| u8::try_from(mask.trailing_zeros()).unwrap_or(0))
}

/// A stable name of a slot (counters, the CLI): the constant without its
/// prefix, lowercase, or `slot<N>` for a number the K1 list does not have.
#[must_use]
pub fn slot_name(slot: u8) -> String {
    K1_SLOTS.iter().find(|(_, n)| *n == slot).map_or_else(
        || format!("slot{slot}"),
        |(name, _)| {
            name.trim_start_matches("INVENTORY_SLOT_")
                .to_ascii_lowercase()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_one_bit_and_round_trip() {
        for (_, slot) in K1_SLOTS {
            assert_eq!(slot_of_flag(flag(slot)), Some(slot));
            assert_eq!(first_slot(flag(slot)), Some(slot));
        }
        assert_eq!(flag(32), 0);
        assert_eq!(slot_of_flag(0), None);
        assert_eq!(slot_of_flag(0b11), None);
        assert_eq!(first_slot(0), None);
        assert_eq!(first_slot(0b1100), Some(2));
    }

    #[test]
    fn the_flags_are_the_known_equipment_masks() {
        // The struct ids of an `Equip_ItemList` entry (KotOR.js
        // `ModuleCreatureArmorSlot`).
        assert_eq!(flag(HEAD), 0x1);
        assert_eq!(flag(BODY), 0x2);
        assert_eq!(flag(HANDS), 0x8);
        assert_eq!(flag(RIGHT_WEAPON), 0x10);
        assert_eq!(flag(LEFT_WEAPON), 0x20);
        assert_eq!(flag(LEFT_ARM), 0x80);
        assert_eq!(flag(RIGHT_ARM), 0x100);
        assert_eq!(flag(IMPLANT), 0x200);
        assert_eq!(flag(BELT), 0x400);
        assert_eq!(flag(CREATURE_LEFT), 0x4000);
        assert_eq!(flag(CREATURE_RIGHT), 0x8000);
        assert_eq!(flag(CREATURE_BODY), 0x1_0000);
        assert_eq!(flag(CREATURE_ARMOUR), 0x2_0000);
        assert_eq!(flag(RIGHT_WEAPON_2), 0x4_0000);
        assert_eq!(flag(LEFT_WEAPON_2), 0x8_0000);
    }

    #[test]
    fn names_are_stable_and_numbers_distinct() {
        assert_eq!(slot_name(RIGHT_WEAPON), "rightweapon");
        assert_eq!(slot_name(CREATURE_BODY), "cweapon_b");
        assert_eq!(slot_name(30), "slot30");
        let mut seen = std::collections::BTreeSet::new();
        for (_, n) in K1_SLOTS {
            assert!(seen.insert(n), "distinct numbers");
        }
    }
}

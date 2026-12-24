// SPDX-License-Identifier: GPL-3.0-or-later

//! The `outfit=` order of the chain tools: dress every party member in the best gear the
//! party's packs hold (`--attack after:...:role=leader:outfit=report|act`).
//!
//! A planner, not a rule: it reads the core's item cards (`World::item_card`, the figures the
//! inventory screen shows) and asks the core whether each piece is legal for the member
//! (`World::check_equip`), so nothing here decides an outcome; the equip commands go through the
//! core like any other. The scores:
//!
//! * body: base defence plus the Dexterity the armour lets through plus the properties' defence.
//!   A member in a robe or clothing (a Force user's choice) is only offered robes and clothing,
//!   so the planner never moves a Jedi into armour the chain did not put them in.
//! * main hand: the expected damage of one attack against a middling defence, from the dice, the
//!   properties' attack and damage, and Strength (melee) or Dexterity (ranged). Only weapons of
//!   the same base item as the one held are offered (the score knows no weapon feats or attacks
//!   per round); an empty hand takes the same family: a lightsaber for a lightsaber, a ranged weapon for a ranged
//!   one, another melee weapon for a melee one; nothing two-handed while the off hand is held.
//! * head, hands, belt, implant (an empty slot only; a worn one is kept): the properties' attack, damage and defence plus one per good
//!   property and minus one per penalty.
//!
//! An item a later chain word sells or equips is left for that word (`reserved`).
//!
//! Members are dressed in party order, each piece going to the first member it improves, so no
//! item is planned twice. The energy shields on the arms are left to `fight=...,shield=`.

use cotoroid_core::items::{ItemId, slots};
use cotoroid_core::world::World;
use cotoroid_protocol::EntityId;

/// One planned change.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// The member who gets it.
    pub member: EntityId,
    /// The slot.
    pub slot: u8,
    /// The tag of what the slot holds now (`None`: empty).
    pub from: Option<String>,
    /// Its score.
    pub from_score: f64,
    /// The item to put on.
    pub item: ItemId,
    /// Its tag.
    pub to: String,
    /// Its score.
    pub to_score: f64,
}

/// The slots the planner fills, in order.
const SLOTS: [u8; 6] = [
    slots::BODY,
    slots::RIGHT_WEAPON,
    slots::HEAD,
    slots::HANDS,
    slots::BELT,
    slots::IMPLANT,
];

/// `baseitems.2da` rows: the robes and the clothing.
const ROBES: [i32; 4] = [35, 36, 37, 85];
/// `baseitems.2da` rows: the lightsabers.
const SABERS: [i32; 3] = [8, 9, 10];
/// Below this a change is not worth a command (scores are floats).
const MARGIN: f64 = 0.01;

/// The weapon families the main hand keeps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Saber,
    Ranged,
    Melee,
}

fn family(base_item: i32, ranged: bool) -> Family {
    if SABERS.contains(&base_item) {
        Family::Saber
    } else if ranged {
        Family::Ranged
    } else {
        Family::Melee
    }
}

/// The plan for the living party, in party order. Items whose tag is in `reserved` (named by a
/// chain word still to come: a sale, or an equip the chain chose itself) are not planned.
#[must_use]
pub fn plan(world: &World, reserved: &[String]) -> Vec<Change> {
    let party: Vec<EntityId> = world
        .control()
        .party()
        .iter()
        .copied()
        .filter(|m| !world.is_dead(*m))
        .collect();
    // Every pack item once, with its base item.
    let mut pool: Vec<(ItemId, i32, String)> = Vec::new();
    for m in &party {
        for it in world.inventory_view(*m) {
            let tag = it.tag.to_ascii_lowercase();
            if !pool.iter().any(|(id, ..)| *id == it.item) && !reserved.contains(&tag) {
                pool.push((it.item, it.base_item, tag));
            }
        }
    }
    let mut taken: Vec<ItemId> = Vec::new();
    let mut changes = Vec::new();
    for m in &party {
        let worn = world.equipment_view(*m);
        for slot in SLOTS {
            let current = worn.iter().find(|e| e.slot == slot);
            // The accessory score is a rough count, so a worn accessory is kept: only an
            // empty head, hands, belt or implant slot is filled.
            if current.is_some() && slot != slots::BODY && slot != slots::RIGHT_WEAPON {
                continue;
            }
            let current_score = current.map_or(0.0, |e| score(world, *m, slot, e.item.item));
            let robe_only =
                slot == slots::BODY && current.is_some_and(|e| ROBES.contains(&e.item.base_item));
            let current_family = (slot == slots::RIGHT_WEAPON)
                .then(|| {
                    current.map(|e| {
                        let ranged = world.item_card(e.item.item).is_some_and(|c| c.ranged);
                        family(e.item.base_item, ranged)
                    })
                })
                .flatten();
            let off_hand = worn.iter().any(|e| e.slot == slots::LEFT_WEAPON);
            let best = pool
                .iter()
                .filter(|(id, ..)| !taken.contains(id))
                .filter(|(_, base, _)| !robe_only || ROBES.contains(base))
                .filter(|(id, base, _)| {
                    if slot != slots::RIGHT_WEAPON {
                        return true;
                    }
                    let Some(card) = world.item_card(*id) else {
                        return false;
                    };
                    // The score knows neither weapon feats nor attacks per round, so a held
                    // weapon is only swapped for one of the same base item.
                    card.dice.is_some()
                        && current_family.is_none_or(|f| family(*base, card.ranged) == f)
                        && current.is_none_or(|e| e.item.base_item == *base)
                        && !(off_hand && world.check_equip(*m, *id, slots::LEFT_WEAPON).is_err())
                })
                .filter(|(id, ..)| world.check_equip(*m, *id, slot).is_ok())
                .map(|(id, _, tag)| (score(world, *m, slot, *id), *id, tag.clone()))
                .filter(|(s, ..)| *s > current_score + MARGIN)
                .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            if let Some((s, id, tag)) = best {
                taken.push(id);
                changes.push(Change {
                    member: *m,
                    slot,
                    from: current.map(|e| e.item.tag.to_ascii_lowercase()),
                    from_score: current_score,
                    item: id,
                    to: tag,
                    to_score: s,
                });
            }
        }
    }
    changes
}

/// The score of `item` in `slot` for `member` (higher is better).
fn score(world: &World, member: EntityId, slot: u8, item: ItemId) -> f64 {
    let Some(card) = world.item_card(item) else {
        return 0.0;
    };
    let v = world.derived(member).map(|d| d.values).unwrap_or_default();
    match slot {
        s if s == slots::BODY => {
            let dex = card
                .dex_cap
                .map_or(v.modifiers.dex, |cap| v.modifiers.dex.min(cap));
            f64::from(card.base_defence.unwrap_or(0) + dex + card.defence_bonus)
        }
        s if s == slots::RIGHT_WEAPON => {
            let Some((n, sides)) = card.dice else {
                return 0.0;
            };
            let ability = if card.ranged {
                v.modifiers.dex
            } else {
                v.modifiers.str
            };
            let avg = f64::from(n) * (f64::from(sides) + 1.0) / 2.0
                + f64::from(card.damage_bonus)
                + card
                    .damage_dice
                    .iter()
                    .map(|(n, sides)| f64::from(*n) * (f64::from(*sides) + 1.0) / 2.0)
                    .sum::<f64>()
                + f64::from(if card.ranged { 0 } else { ability });
            // Hit chance against a middling defence: 55 percent, 5 more per point of attack.
            let hit = (0.55 + 0.05 * f64::from(card.attack_bonus + ability)).clamp(0.05, 0.95);
            hit * avg
        }
        _ => {
            let signs: i32 = card.property_signs.iter().map(|s| i32::from(*s)).sum();
            f64::from(card.attack_bonus + card.damage_bonus + card.defence_bonus + signs)
        }
    }
}

/// One planned upgrade install at an open bench.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// The worn weapon or armour.
    pub host: ItemId,
    /// Its tag.
    pub host_tag: String,
    /// The slot, an index into its upgrade slots.
    pub slot: u8,
    /// The upgrade part, from a pack.
    pub upgrade: ItemId,
    /// Its tag.
    pub upgrade_tag: String,
}

/// The upgrade parts to fit while a bench is open: for each item a party member wears, each
/// empty ordinary slot takes the first part from the packs that fits it, one that switches a
/// property on before one that does not. Lightsabers (and so their crystals and pearls) are left
/// to the chain words that name them. Empty when no bench is open.
#[must_use]
pub fn upgrade_plan(world: &World) -> Vec<Install> {
    let Some(screen) = world.upgrade_screen_view() else {
        return Vec::new();
    };
    let mut used: Vec<ItemId> = Vec::new();
    let mut out = Vec::new();
    for host in screen
        .hosts
        .iter()
        .filter(|h| h.equipped_by.is_some() && !SABERS.contains(&h.item.base_item))
    {
        let Some(view) = world.upgrade_item_view(host.item.item) else {
            continue;
        };
        for s in view
            .slots
            .iter()
            .filter(|s| s.installed.is_none() && s.kind.is_upgrade())
        {
            let pick = s
                .fits
                .iter()
                .filter(|f| f.item.base_item != CRYSTAL && !used.contains(&f.item.item))
                .max_by_key(|f| (f.activates, std::cmp::Reverse(f.item.item)));
            if let Some(f) = pick {
                used.push(f.item.item);
                out.push(Install {
                    host: host.item.item,
                    host_tag: host.item.tag.to_ascii_lowercase(),
                    slot: s.slot,
                    upgrade: f.item.item,
                    upgrade_tag: f.item.tag.to_ascii_lowercase(),
                });
            }
        }
    }
    out
}

/// `baseitems.2da` row of the lightsaber crystals.
const CRYSTAL: i32 = 11;

/// One report line per install.
#[must_use]
pub fn render_installs(installs: &[Install]) -> Vec<String> {
    installs
        .iter()
        .map(|i| {
            format!(
                "outfit: install {} into {} slot {}",
                i.upgrade_tag, i.host_tag, i.slot
            )
        })
        .collect()
}

/// One report line per change.
#[must_use]
pub fn render(changes: &[Change]) -> Vec<String> {
    changes
        .iter()
        .map(|c| {
            format!(
                "outfit: #{} slot {}: {} ({:.2}) -> {} ({:.2})",
                c.member.index,
                c.slot,
                c.from.as_deref().unwrap_or("empty"),
                c.from_score,
                c.to,
                c.to_score
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_keep_sabers_ranged_and_melee_apart() {
        assert_eq!(family(8, false), Family::Saber);
        assert_eq!(family(9, false), Family::Saber);
        assert_eq!(family(12, true), Family::Ranged);
        assert_eq!(family(3, false), Family::Melee);
        // A lightsaber stays a lightsaber even if a row were marked ranged.
        assert_eq!(family(10, true), Family::Saber);
    }

    #[test]
    fn an_empty_world_plans_nothing() {
        let world = World::new(0);
        assert!(plan(&world, &[]).is_empty());
        assert!(render(&[]).is_empty());
        // No bench is open: nothing to fit.
        assert!(upgrade_plan(&world).is_empty());
        assert!(render_installs(&[]).is_empty());
    }
}

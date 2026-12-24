// SPDX-License-Identifier: GPL-3.0-or-later

//! Light-side and dark-side mastery (ADR-0052,
//! `specs/creature.md` section 9).
//!
//! The player holds mastery at exactly 100 or exactly 0 and with a Jedi class
//! on the class list. Everything but the Force points is read from the current
//! value whenever it is needed, so it ends with the endpoint and needs no
//! saved state: an ability, weapon dice, an immunity. Force points live on the
//! sheet, so [`CreatureSheet::mastery_force`] records what mastery added.
//!
//! The research leaves open what happens to current points on leaving and to
//! a second arrival. Here current points are cut to the new maximum,
//! and each arrival gives the 50 points again. In KotOR I mastery is limited to
//! the player; the research's maximum has no such limit, a difference that needs a
//! companion script-moved to exactly 0. KotOR II's companions hold it too
//! (observed in the original game), except that a raised Constitution adds nothing
//! to their maximum hit points: the original saves state none.
//!
//! [`CreatureSheet::mastery_force`]: crate::creature::CreatureSheet::mastery_force

use cotoroid_protocol::{AlignmentMastery, CoreEvent, EntityId};
use cotoroid_rules::{Ability, Bonus};

use crate::combat::resolve::ExtraDamage;
use crate::creature::MAX_GOOD_EVIL;
use crate::world::World;

/// What light mastery adds to the class's ability.
const LIGHT_ABILITY_BONUS: i32 = 3;
/// What dark mastery adds to a Jedi Consular's Force points.
const DARK_CONSULAR_FORCE: i32 = 50;
/// What dark mastery adds to a Jedi Guardian's weapon damage.
const DARK_GUARDIAN_DICE: ExtraDamage = ExtraDamage {
    count: 1,
    sides: 8,
    critical_only: false,
};

const ABILITIES: [Ability; 6] = [
    Ability::Str,
    Ability::Dex,
    Ability::Con,
    Ability::Int,
    Ability::Wis,
    Ability::Cha,
];

impl World {
    /// The mastery `creature` holds now, if any: the player, or a companion of
    /// KotOR II, at an end of the scale, with a Jedi class (the first on its list).
    #[must_use]
    pub fn mastery_of(&self, creature: EntityId) -> Option<AlignmentMastery> {
        if self.player() != Some(creature) && !self.companion_holds_mastery(creature) {
            return None;
        }
        let sheet = self.sheet(creature)?;
        let light = match sheet.good_evil {
            MAX_GOOD_EVIL => true,
            0 => false,
            _ => return None,
        };
        let guardian = self.script_constant("CLASS_TYPE_JEDIGUARDIAN", 3);
        let consular = self.script_constant("CLASS_TYPE_JEDICONSULAR", 4);
        let sentinel = self.script_constant("CLASS_TYPE_JEDISENTINEL", 5);
        sheet.classes.iter().find_map(|c| {
            Some(match (c.class, light) {
                (x, true) if x == guardian => AlignmentMastery::LightGuardian,
                (x, true) if x == consular => AlignmentMastery::LightConsular,
                (x, true) if x == sentinel => AlignmentMastery::LightSentinel,
                (x, false) if x == guardian => AlignmentMastery::DarkGuardian,
                (x, false) if x == consular => AlignmentMastery::DarkConsular,
                (x, false) if x == sentinel => AlignmentMastery::DarkSentinel,
                _ => return None,
            })
        })
    }

    /// Whether `creature` is a companion in a game whose companions hold
    /// mastery.
    fn companion_holds_mastery(&self, creature: EntityId) -> bool {
        self.game.traits().companions_hold_mastery
            && self.player() != Some(creature)
            && (self.control.in_party(creature) || self.party.npc_of(creature).is_some())
    }

    /// The Constitution a companion's mastery adds that its maximum hit
    /// points do not follow.
    pub(crate) fn mastery_constitution_without_hit_points(&self, creature: EntityId) -> i32 {
        if self.companion_holds_mastery(creature)
            && self.has_mastery(creature, AlignmentMastery::LightSentinel)
        {
            LIGHT_ABILITY_BONUS
        } else {
            0
        }
    }

    /// The masteries whose benefits `creature` has: [`Self::mastery_of`], and
    /// in a game with prestige families
    /// ([`cotoroid_resources::GameTraits::mastery_families`]) one for every
    /// family on its class list, each once.
    #[must_use]
    pub fn masteries_of(&self, creature: EntityId) -> Vec<AlignmentMastery> {
        let Some(first) = self.mastery_of(creature) else {
            return Vec::new();
        };
        let mut out = vec![first];
        let families = self.game.traits().mastery_families;
        let Some(sheet) = self.sheet(creature).filter(|_| !families.is_empty()) else {
            return out;
        };
        let light = sheet.good_evil == MAX_GOOD_EVIL;
        for held in &sheet.classes {
            let family = families
                .iter()
                .find(|(class, _)| *class == held.class)
                .map_or(held.class, |(_, family)| *family);
            let mastery = match (family, light) {
                (3, true) => AlignmentMastery::LightGuardian,
                (4, true) => AlignmentMastery::LightConsular,
                (5, true) => AlignmentMastery::LightSentinel,
                (3, false) => AlignmentMastery::DarkGuardian,
                (4, false) => AlignmentMastery::DarkConsular,
                (5, false) => AlignmentMastery::DarkSentinel,
                _ => continue,
            };
            if !out.contains(&mastery) {
                out.push(mastery);
            }
        }
        out
    }

    /// Whether `creature` has the benefit of `mastery`.
    pub(crate) fn has_mastery(&self, creature: EntityId, mastery: AlignmentMastery) -> bool {
        self.masteries_of(creature).contains(&mastery)
    }

    /// The dice dark mastery adds to `creature`'s weapon damage: once, or in
    /// a game with prestige families once for every class it has of the
    /// Guardian's.
    pub(crate) fn mastery_dice(&self, creature: EntityId) -> Vec<ExtraDamage> {
        if !self.has_mastery(creature, AlignmentMastery::DarkGuardian) {
            return Vec::new();
        }
        let guardian = self.script_constant("CLASS_TYPE_JEDIGUARDIAN", 3);
        let families = self.game.traits().mastery_families;
        let of_family = |class: i32| {
            class == guardian || families.iter().any(|(c, f)| *c == class && *f == guardian)
        };
        let held = match self.sheet(creature) {
            Some(s) if !families.is_empty() => {
                s.classes.iter().filter(|c| of_family(c.class)).count()
            }
            _ => 1,
        };
        vec![DARK_GUARDIAN_DICE; held.max(1)]
    }

    /// What `creature`'s masteries add to its abilities.
    pub(crate) fn mastery_bonuses(&self, creature: EntityId) -> Vec<Bonus> {
        let traits = self.game.traits();
        self.masteries_of(creature)
            .into_iter()
            .filter_map(|m| match m {
                AlignmentMastery::LightGuardian => Some((Ability::Str, LIGHT_ABILITY_BONUS)),
                AlignmentMastery::LightSentinel => Some((Ability::Con, LIGHT_ABILITY_BONUS)),
                AlignmentMastery::LightConsular => {
                    let i = usize::try_from(traits.light_consular_ability).ok()?;
                    Some((*ABILITIES.get(i)?, LIGHT_ABILITY_BONUS))
                }
                AlignmentMastery::DarkSentinel => {
                    Some((Ability::Dex, traits.dark_sentinel_dexterity))
                }
                _ => None,
            })
            .filter(|(_, value)| *value != 0)
            .map(|(ability, value)| Bonus::Ability { ability, value })
            .collect()
    }

    /// Puts `class` on the class list at level 0 (tests and tools only).
    #[doc(hidden)]
    pub fn test_add_class(&mut self, creature: EntityId, class: i32) {
        if let Some(s) = self.sheet_mut(creature) {
            s.insert_class(class);
        }
    }

    /// [`Self::set_alignment`] (tests and tools only).
    #[doc(hidden)]
    pub fn test_set_alignment(&mut self, creature: EntityId, to: i32) {
        self.set_alignment(creature, to);
    }

    /// Sets `creature`'s alignment (0 to 100): the one way scripts change it.
    pub(crate) fn set_alignment(&mut self, creature: EntityId, to: i32) {
        let before = self.mastery_of(creature);
        let Some(sheet) = self.sheet_mut(creature) else {
            return;
        };
        let change = to - sheet.good_evil;
        sheet.good_evil = to;
        self.mastery_changed(creature, before, change);
    }

    /// Brings the Force points in line after the alignment or the classes
    /// changed, and tells the frontend about the player.
    pub(crate) fn mastery_changed(
        &mut self,
        creature: EntityId,
        before: Option<AlignmentMastery>,
        change: i32,
    ) {
        let after = self.mastery_of(creature);
        let want = if self.has_mastery(creature, AlignmentMastery::DarkConsular) {
            DARK_CONSULAR_FORCE
        } else {
            0
        };
        let Some(s) = self.sheet_mut(creature) else {
            return;
        };
        let alignment = s.good_evil;
        let step = want - s.mastery_force;
        s.mastery_force = want;
        s.max_force_points = s.max_force_points.saturating_add(step).max(0);
        if step > 0 {
            s.force_points = s.force_points.saturating_add(step);
        }
        let max = self.max_force(creature);
        if step <= 0
            && let Some(s) = self.sheet_mut(creature)
        {
            s.force_points = s.force_points.min(max);
        }
        let moved = before != after;
        if self.player() == Some(creature) && (change != 0 || moved) {
            let tick = self.tick();
            self.out.push(CoreEvent::AlignmentChanged {
                tick,
                creature,
                alignment,
                change,
                mastery_gained: after.filter(|_| moved),
                mastery_lost: before.filter(|_| moved),
            });
        }
    }
}

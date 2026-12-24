// SPDX-License-Identifier: GPL-3.0-or-later

//! The derived view of a creature (ADR-0019 decision 6, ADR-0026 decision
//! 3): its effective ability scores and modifiers, attack bonus, defence,
//! saving throws and skill values, its maximum hit points and its movement.
//!
//! [`World::derived`] builds the input of `cotoroid-rules`'
//! [`RulesTables::derive`] from three things and nothing else:
//!
//! * the **sheet** (ADR-0019): class list, base abilities, and the
//!   progression of ADR-0026 (skill ranks, the template's save bonuses and
//!   natural armour);
//! * the **effect list** ([`crate::effects`]): each kept effect's bonus;
//! * the **equipment** (ADR-0025): the armour in the body slot, else the
//!   creature armour slot.
//!
//! It is computed on every read and never stored or saved, so it is the same
//! function of its inputs whenever it is asked for: an input that changes
//! (an effect arrives or leaves, armour is equipped, a level is gained) is
//! seen by the next read. Combat (ADR-0022) reads it for the attack bonus,
//! the defence and the damage modifiers; the sheet routines
//! (`GetAbilityScore`, `GetMaxHitPoints`) and the routines of ADR-0026 read
//! it for effective values.
//!
//! The constants a bonus is compared with (`SAVING_THROW_*`, `AC_DODGE_BONUS`,
//! `DAMAGE_BONUS_*`) come from the profile's registry by name. Nothing here
//! names a module, tag or resref of the game.

use cotoroid_protocol::EntityId;
use cotoroid_rules::{
    Ability, AbilityScores, BaseItemId, Bonus, ClassId, ClassLevel, DefenceKind, DeriveInput,
    DerivedValues, RulesTables, SaveSelector, Saves, SkillId,
};

use crate::creature::{AbilityScores as BaseScores, CreatureSheet};
use crate::effects::EffectKind;
use crate::items::slots;
use crate::world::World;

/// The derived view of one creature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Derived {
    /// What `cotoroid-rules` derived.
    pub values: DerivedValues,
    /// The maximum hit points: the sheet's, changed by the Constitution
    /// modifier's change times the hit dice, at least 1 when the sheet has
    /// any.
    pub max_hit_points: i32,
    /// The maximum Force points: the sheet's, changed by what the effective
    /// Wisdom and Charisma modifiers give against the base ones on every
    /// Jedi level.
    pub max_force_points: i32,
    /// Temporary hit points still held (part of the current hit points).
    pub temporary_hit_points: i32,
    /// The speed in percent of the creature's own.
    pub speed_percent: i64,
    /// A state effect holds it.
    pub helpless: bool,
    /// Feats on the sheet (the passive feats of `effects::rules` change the
    /// view; the rest are counted).
    pub feats: usize,
    /// The armour the defence reads (`baseitems.2da` row).
    pub armour: Option<i32>,
}

/// The constants the bonuses are compared with.
#[derive(Debug, Clone, Copy)]
struct Constants {
    save_all: i32,
    save_fort: i32,
    save_reflex: i32,
    save_will: i32,
    ac_dodge: i32,
}

impl Constants {
    fn of(world: &World) -> Self {
        Self {
            save_all: world.script_constant("SAVING_THROW_ALL", 0),
            save_fort: world.script_constant("SAVING_THROW_FORT", 1),
            save_reflex: world.script_constant("SAVING_THROW_REFLEX", 2),
            save_will: world.script_constant("SAVING_THROW_WILL", 3),
            ac_dodge: world.script_constant("AC_DODGE_BONUS", 0),
        }
    }

    fn save(self, value: i32) -> Option<SaveSelector> {
        if value == self.save_all {
            Some(SaveSelector::All)
        } else if value == self.save_fort {
            Some(SaveSelector::Fortitude)
        } else if value == self.save_reflex {
            Some(SaveSelector::Reflex)
        } else if value == self.save_will {
            Some(SaveSelector::Will)
        } else {
            None
        }
    }
}

/// The flat damage of a `DAMAGE_BONUS_*` value: `DAMAGE_BONUS_1` to
/// `DAMAGE_BONUS_5` (by name from the registry; 1 to 5 without scripts) are
/// that many points; a dice bonus (`DAMAGE_BONUS_1d4` and up) is `None`
/// (counted, not rolled).
#[must_use]
pub fn flat_damage_bonus(world: &World, value: i32) -> Option<i32> {
    (1..=5).find(|n| world.script_constant(&format!("DAMAGE_BONUS_{n}"), *n) == value)
}

const fn ability_of(index: i32) -> Option<Ability> {
    Some(match index {
        0 => Ability::Str,
        1 => Ability::Dex,
        2 => Ability::Con,
        3 => Ability::Int,
        4 => Ability::Wis,
        5 => Ability::Cha,
        _ => return None,
    })
}

/// The bonus one effect adds to the derived view, if any.
fn bonus_of(world: &World, c: Constants, kind: &EffectKind) -> Option<Bonus> {
    let neg = |v: i32| v.saturating_neg();
    Some(match *kind {
        EffectKind::AbilityIncrease { ability, amount } => Bonus::Ability {
            ability: ability_of(ability)?,
            value: amount,
        },
        EffectKind::AbilityDecrease { ability, amount } => Bonus::Ability {
            ability: ability_of(ability)?,
            value: neg(amount),
        },
        EffectKind::AttackIncrease { amount, .. } => Bonus::Attack { value: amount },
        EffectKind::AttackDecrease { amount, .. } => Bonus::Attack { value: neg(amount) },
        EffectKind::DefenceIncrease {
            amount,
            modify_type,
            ..
        } => Bonus::Defence {
            kind: if modify_type == c.ac_dodge {
                DefenceKind::Dodge
            } else {
                DefenceKind::Typed(modify_type)
            },
            value: amount,
        },
        EffectKind::DefenceDecrease {
            amount,
            modify_type,
            ..
        } => Bonus::Defence {
            kind: if modify_type == c.ac_dodge {
                DefenceKind::Dodge
            } else {
                DefenceKind::Typed(modify_type)
            },
            value: neg(amount.max(0)),
        },
        EffectKind::DamageIncrease { bonus, .. } => Bonus::Damage {
            value: flat_damage_bonus(world, bonus)?,
        },
        EffectKind::DamageDecrease { penalty, .. } => Bonus::Damage {
            value: neg(flat_damage_bonus(world, penalty)?),
        },
        EffectKind::SaveIncrease {
            save,
            amount,
            save_type,
        } => Bonus::Save {
            save: c.save(save)?,
            save_type,
            value: amount,
        },
        EffectKind::SaveDecrease {
            save,
            amount,
            save_type,
        } => Bonus::Save {
            save: c.save(save)?,
            save_type,
            value: neg(amount),
        },
        EffectKind::SkillIncrease { skill, amount } => Bonus::Skill {
            skill: SkillId(u32::try_from(skill).ok()?),
            value: amount,
        },
        EffectKind::SkillDecrease { skill, amount } => Bonus::Skill {
            skill: SkillId(u32::try_from(skill).ok()?),
            value: neg(amount),
        },
        _ => return None,
    })
}

impl World {
    /// The armour the derived view reads for `id`: the item in the
    /// body slot, else the creature armour slot, as its `baseitems.2da` row.
    #[must_use]
    pub fn armour_of(&self, id: EntityId) -> Option<i32> {
        let store = &self.items.store;
        [slots::BODY, slots::CREATURE_ARMOUR]
            .iter()
            .find_map(|slot| store.equipped(id, *slot))
            .and_then(|item| store.get(item))
            .map(|i| i.base_item)
    }

    /// The derived view of `id` (see the module docs); `None` for an object
    /// without a sheet.
    #[must_use]
    pub fn derived(&self, id: EntityId) -> Option<Derived> {
        self.derived_with(id, &[], &[])
    }

    /// [`Self::derived`] as it would be without the effects whose ids are in
    /// `without` and with the effects of `with` (an item screen's figures of
    /// an item that is not worn). Only what an effect gives as a bonus is
    /// swapped.
    pub(crate) fn derived_with(
        &self,
        id: EntityId,
        without: &[u64],
        with: &[EffectKind],
    ) -> Option<Derived> {
        let sheet = self.sheet(id)?;
        let constants = Constants::of(self);
        let effects = self.effects.of(id);
        let mut bonuses: Vec<Bonus> = effects
            .iter()
            .filter(|e| !without.contains(&e.id))
            .map(|e| &e.kind)
            .chain(with)
            .filter_map(|k| bonus_of(self, constants, k))
            .collect();
        // 67a: the passive feats and the effects whose rule is a bonus.
        bonuses.extend(self.rule_bonuses(id));
        let classes: Vec<ClassLevel> = sheet
            .classes
            .iter()
            .filter_map(|e| {
                Some(ClassLevel::new(
                    ClassId(u32::try_from(e.class).ok()?),
                    u32::try_from(e.level).ok()?,
                ))
            })
            .collect();
        let a = &sheet.abilities;
        let p = &sheet.progression;
        let armour = self.armour_of(id);
        let helpless = self.effects.helpless(id);
        let input = DeriveInput {
            classes: &classes,
            abilities: AbilityScores {
                str: a.strength,
                dex: a.dexterity,
                con: a.constitution,
                int: a.intelligence,
                wis: a.wisdom,
                cha: a.charisma,
            },
            save_bonuses: Saves {
                fortitude: p.save_bonuses[0],
                reflex: p.save_bonuses[1],
                will: p.save_bonuses[2],
            },
            natural_defence: p.natural_ac,
            skill_ranks: &p.skills,
            armour: armour.and_then(|b| u32::try_from(b).ok()).map(BaseItemId),
            armour_dex_bonus: self
                .items
                .store
                .equipped(id, crate::items::slots::BODY)
                .map_or(0, |item| self.armour_dex_bonus(item)),
            helpless,
            bonuses: &bonuses,
            balance: sheet.active_balance(),
        };
        let mut values = match self.rules.as_deref() {
            Some(rules) => rules.derive(&input),
            None => RulesTables::default().derive(&input),
        };
        let rules = self.rules.as_deref();
        // Every level follows the effective Constitution.
        // Not a companion's from its mastery: that part is left out.
        let unfollowed = self.mastery_constitution_without_hit_points(id);
        let hit_point_adjustment = if unfollowed == 0 {
            values.hit_point_adjustment
        } else {
            let m = cotoroid_rules::ability_modifier;
            let con = values.abilities.con;
            let levels: i32 = sheet
                .classes
                .iter()
                .map(|c| i32::from(c.level.max(0)))
                .sum();
            values
                .hit_point_adjustment
                .saturating_sub(levels.saturating_mul(m(con) - m(con.saturating_sub(unfollowed))))
        };
        let max_hit_points = if sheet.max_hit_points > 0 {
            sheet
                .max_hit_points
                .saturating_add(hit_point_adjustment)
                .saturating_add(self.feat_hit_points(id))
                .max(1)
        } else {
            sheet.max_hit_points
        };
        let survival = self.survival_bonus(id, sheet.hit_points, max_hit_points);
        if survival > 0 {
            values.raise_saves(survival);
        }
        // The Force points follow the effective Wisdom and
        // Charisma on every Jedi level, and Force Sensitive adds its 40.
        // A creature holding a Force-using class is not read
        // below its total character levels; one holding none keeps what it
        // has. A stored 0 is a creature with no Force pool recorded (a
        // fixture, a droid): it stays 0, as the level-up arithmetic of the
        // first Jedi level expects.
        // The bonus pool (signed) joins the sum before the
        // clamp: the maximum is at least 0, and at least the hit dice for a
        // creature holding a Force-using class.
        let bonus = sheet.bonus_force_points;
        let max_force_points = match rules {
            Some(r) => {
                let followed = if sheet.max_force_points > 0 {
                    let eff =
                        level_force_points(r, sheet, values.modifiers.wis, values.modifiers.cha);
                    let base = level_force_points(
                        r,
                        sheet,
                        cotoroid_rules::ability_modifier(sheet.abilities.wisdom),
                        cotoroid_rules::ability_modifier(sheet.abilities.charisma),
                    );
                    sheet
                        .max_force_points
                        .saturating_add(clamp_i32(eff.saturating_sub(base)))
                        .saturating_add(self.feat_force_points(id))
                        .saturating_add(bonus)
                        .max(0)
                } else {
                    sheet.max_force_points.saturating_add(bonus).max(0)
                };
                if sheet.max_force_points > 0 && holds_force_class(r, sheet) {
                    followed.max(sheet.effective_level())
                } else {
                    followed
                }
            }
            None => sheet.max_force_points.saturating_add(bonus).max(0),
        };
        Some(Derived {
            values,
            max_hit_points,
            max_force_points,
            temporary_hit_points: self.effects.temporary_hit_points(id),
            speed_percent: self.effects.speed_percent(id),
            helpless,
            feats: p.feats.len(),
            armour,
        })
    }
}

impl World {
    /// What KotOR II's Survival feat adds to every save of `id` (ADR-0026
    /// amendment 52): nothing from half of its vitality up, 1 below half and
    /// 1 more for each further tenth lost, 5 below a tenth.
    fn survival_bonus(&self, id: EntityId, hit_points: i32, max: i32) -> i32 {
        if !self.game.traits().survival_raises_saves
            || max <= 0
            || !self.has_feat(id, self.script_constant("FEAT_SURVIVAL", 199))
        {
            return 0;
        }
        let tenths = i64::from(hit_points.max(0)) * 10 / i64::from(max);
        i32::try_from((5 - tenths).max(0)).unwrap_or(0)
    }
}

/// The ability modifier an attack roll with a weapon adds: Dexterity for a
/// ranged one, Strength for a melee one (reone `Creature::getAttackBonus`).
/// The Dexterity is the one combat rolls with, at most 0 while helpless
/// (`DerivedValues::attack_dexterity`); every attack
/// figure outside the roll itself reads it here.
pub(crate) fn weapon_ability_modifier(values: &DerivedValues, ranged: bool) -> i32 {
    if ranged {
        values.attack_dexterity
    } else {
        values.modifiers.str
    }
}

fn clamp_i32(v: i64) -> i32 {
    i32::try_from(v.clamp(-1_000_000, 1_000_000)).unwrap_or(0)
}

/// The hit points the class levels of `sheet` give at a
/// Constitution modifier: per level the hit die plus the modifier.
pub(crate) fn level_hit_points(
    rules: &RulesTables,
    sheet: &CreatureSheet,
    con_modifier: i32,
) -> i64 {
    sheet
        .classes
        .iter()
        .filter_map(|e| {
            let row = rules.class(ClassId(u32::try_from(e.class).ok()?)).ok()?;
            let per = i64::from(row.hit_die) + i64::from(con_modifier);
            Some(per.saturating_mul(i64::from(e.level)))
        })
        .fold(0, i64::saturating_add)
}

/// Whether the game's maximum Force points follow Wisdom alone.
pub(crate) fn follows_wisdom(rules: &RulesTables) -> bool {
    rules
        .game_traits()
        .is_some_and(|t| t.force_points_follow_wisdom)
}

/// Whether `sheet` holds a level of a class with a Force die (a Force-using
/// class).
pub(crate) fn holds_force_class(rules: &RulesTables, sheet: &CreatureSheet) -> bool {
    sheet.classes.iter().any(|e| {
        e.level > 0
            && u32::try_from(e.class)
                .ok()
                .and_then(|c| rules.class(ClassId(c)).ok())
                .is_some_and(|row| row.force_die > 0)
    })
}

/// The Force points the Jedi levels of `sheet` give at a
/// Wisdom and a Charisma modifier: per level the Force die plus both
/// modifiers, at least 1. A class without a Force die (a droid's) gives none.
///
/// KotOR II ([`GameTraits::force_points_follow_wisdom`]): the Force
/// dice, plus the Wisdom modifier on every level of the character, Jedi or
/// not, at its effective level; Charisma adds nothing, and the main
/// character's first level neither its die nor its modifier. Nothing without
/// a Force class.
///
/// [`GameTraits::force_points_follow_wisdom`]: cotoroid_resources::GameTraits::force_points_follow_wisdom
pub(crate) fn level_force_points(
    rules: &RulesTables,
    sheet: &CreatureSheet,
    wis_modifier: i32,
    cha_modifier: i32,
) -> i64 {
    if follows_wisdom(rules) {
        if !holds_force_class(rules, sheet) {
            return 0;
        }
        let die = |class: i32| {
            u32::try_from(class)
                .ok()
                .and_then(|c| rules.class(ClassId(c)).ok())
                .map_or(0, |row| i64::from(row.force_die.max(0)))
        };
        let mut dice = sheet
            .classes
            .iter()
            .map(|e| die(e.class).saturating_mul(i64::from(e.level)))
            .fold(0i64, i64::saturating_add);
        let mut levels = i64::from(sheet.effective_level());
        if sheet.forceless_first_level
            && let Some(first) = sheet.classes.first()
        {
            dice -= die(first.class);
            levels -= 1;
        }
        return dice.saturating_add(levels.saturating_mul(i64::from(wis_modifier)));
    }
    sheet
        .classes
        .iter()
        .filter_map(|e| {
            let row = rules.class(ClassId(u32::try_from(e.class).ok()?)).ok()?;
            if row.force_die <= 0 {
                return None;
            }
            let per =
                (i64::from(row.force_die) + i64::from(wis_modifier) + i64::from(cha_modifier))
                    .max(1);
            Some(per.saturating_mul(i64::from(e.level)))
        })
        .fold(0, i64::saturating_add)
}

impl World {
    /// The maximum hit points and Force points of `id` as the game uses
    /// them: the derived ones (Constitution changes, Toughness, Force
    /// Sensitive and the like on top of the stored sheet figures), what
    /// healing stops at and what every display shows. The stored
    /// `CreatureSheet::max_hit_points` / `max_force_points` are only the base
    /// the derivation starts from. `None` for an object without a sheet.
    #[must_use]
    pub fn max_vitality(&self, id: EntityId) -> Option<(i32, i32)> {
        let sheet = self.sheet(id)?;
        Some(
            self.derived(id)
                .map_or((sheet.max_hit_points, sheet.max_force_points), |d| {
                    (d.max_hit_points, d.max_force_points)
                }),
        )
    }

    /// The maximum Force points of `id` now, what restoring Force stops at.
    pub(crate) fn max_force(&self, id: EntityId) -> i32 {
        self.derived(id).map_or(0, |d| d.max_force_points)
    }

    /// What the stored maximum hit points and Force
    /// points must change by because the base scores of `id` went from `old`
    /// to the sheet's own: the past levels follow the new modifiers.
    pub(crate) fn base_ability_steps(&self, id: EntityId, old: &BaseScores) -> (i32, i32) {
        let (Some(rules), Some(sheet)) = (self.rules.as_deref(), self.sheet(id)) else {
            return (0, 0);
        };
        let now = &sheet.abilities;
        let hp = if sheet.max_hit_points > 0 {
            level_hit_points(rules, sheet, now.constitution_modifier())
                - level_hit_points(rules, sheet, old.constitution_modifier())
        } else {
            0
        };
        let m = cotoroid_rules::ability_modifier;
        let fp = if sheet.max_force_points > 0 {
            level_force_points(rules, sheet, m(now.wisdom), m(now.charisma))
                - level_force_points(rules, sheet, m(old.wisdom), m(old.charisma))
        } else {
            0
        };
        (clamp_i32(hp), clamp_i32(fp))
    }

    /// Follows a change of the base scores of `id`
    /// from `old` (a script that sets a base ability): the stored maximums
    /// move for every past level, and the current hit points and Force
    /// points by the same amounts (a creature that would drop to 0 dies
    /// unless it is protected).
    pub(crate) fn follow_base_abilities(&mut self, id: EntityId, old: &BaseScores) {
        let (hp, fp) = self.base_ability_steps(id, old);
        if let Some(s) = self.sheet_mut(id) {
            s.max_hit_points = s.max_hit_points.saturating_add(hp);
            s.max_force_points = s.max_force_points.saturating_add(fp).max(0);
            if fp != 0 {
                s.force_points = s.force_points.saturating_add(fp).max(0);
            }
        }
        if fp != 0 {
            let max = self.max_force(id);
            if let Some(s) = self.sheet_mut(id) {
                s.force_points = s.force_points.min(max);
            }
        }
        self.shift_hit_points(id, hp);
    }

    /// Moves the current hit points of `id` by `delta`,
    /// the change of its maximum from a Constitution modifier. A creature
    /// that would be left with 0 or less dies, unless `min_one_hp` (or the
    /// plot flag) holds it at 1. A dead creature is left alone.
    pub(crate) fn shift_hit_points(&mut self, id: EntityId, delta: i32) {
        if delta == 0 {
            return;
        }
        let Some(s) = self.sheet_mut(id) else {
            return;
        };
        if s.max_hit_points <= 0 || s.is_dead() {
            return;
        }
        let next = s.hit_points.saturating_add(delta);
        if next > 0 {
            s.hit_points = next;
        } else if s.min_one_hp || s.plot {
            s.hit_points = 1;
        } else {
            s.hit_points = 0;
            self.kill(id, None, cotoroid_protocol::DeathCause::Effect);
        }
    }

    /// Sets the base scores of `id` and follows the change
    /// ([`Self::follow_base_abilities`]); tests and tools only.
    #[doc(hidden)]
    pub fn test_set_base_abilities(&mut self, id: EntityId, scores: BaseScores) {
        let Some(sheet) = self.sheet_mut(id) else {
            return;
        };
        let old = sheet.abilities;
        sheet.abilities = scores;
        self.follow_base_abilities(id, &old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_rules::testing::synthetic_source;

    fn sheet(classes: &[(i32, i16)]) -> CreatureSheet {
        let mut s = CreatureSheet::default();
        for (class, level) in classes {
            assert!(s.add_class_levels(*class, *level));
        }
        s
    }

    #[test]
    fn a_level_never_gives_less_than_one_when_floored() {
        let rules = RulesTables::load(&synthetic_source()).expect("tables");
        // Gamma (row 2) has hit die 6: at -8 each level would give -2.
        let s = sheet(&[(2, 3), (0, 1)]);
        assert_eq!(level_hit_points(&rules, &s, -8), 3 * -2 + 2);
        assert_eq!(level_hit_points(&rules, &s, 2), 3 * 8 + 12);
    }

    #[test]
    fn kotor_ii_force_points_follow_wisdom_on_every_level() {
        let mut rules = RulesTables::load(&synthetic_source()).expect("tables");
        rules.set_game_traits(cotoroid_resources::GameId::K2.traits());
        // Two Beta levels (Force die 6) after three Alpha ones (none).
        let mut s = sheet(&[(0, 3), (1, 2)]);
        assert_eq!(level_force_points(&rules, &s, 2, 5), 2 * 6 + 5 * 2);
        assert_eq!(level_force_points(&rules, &s, -3, 5), 12 - 15);
        // No Force class, nothing.
        assert_eq!(level_force_points(&rules, &sheet(&[(0, 3)]), 5, 5), 0);
        // The main character's first level gives neither die nor Wisdom.
        let mut exile = sheet(&[(1, 1)]);
        exile.forceless_first_level = true;
        assert_eq!(level_force_points(&rules, &exile, 2, 0), 0);
        assert!(exile.add_class_levels(1, 1));
        assert_eq!(level_force_points(&rules, &exile, 2, 0), 6 + 2);
        // A multiplier set raises the levels Wisdom counts for.
        s.balance = Some(crate::creature::CreatureBalance {
            set: 1,
            level: 6,
            suspended: false,
            gives: cotoroid_rules::Balance {
                vitality_factor: 1,
                attack: 0,
                defence: 0,
                saves: 0,
                damage_factor: 1,
                levels: 3,
            },
        });
        assert_eq!(level_force_points(&rules, &s, 2, 0), 12 + 8 * 2);
    }

    #[test]
    fn a_jedi_level_never_gives_less_than_one_force_point() {
        let rules = RulesTables::load(&synthetic_source()).expect("tables");
        // Beta (row 1) has Force die 6; alpha has none.
        let s = sheet(&[(1, 2), (0, 2)]);
        assert_eq!(level_force_points(&rules, &s, 2, 1), 2 * 9);
        assert_eq!(level_force_points(&rules, &s, -4, -4), 2);
        assert_eq!(level_force_points(&rules, &sheet(&[(0, 3)]), 5, 5), 0);
    }
}

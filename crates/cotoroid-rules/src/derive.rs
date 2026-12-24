// SPDX-License-Identifier: GPL-3.0-or-later

//! The derived view of a creature (ADR-0026, `specs/effects.md` section 4):
//! effective ability scores and modifiers, attack bonus, defence, saving
//! throws and skill ranks, computed from the base values of a sheet, the
//! bonuses of its effects and its armour, through the loaded tables.
//!
//! The calculation is a pure function, [`RulesTables::derive`]: the same
//! inputs always give the same values, nothing is cached and nothing here is
//! saved. The core calls it whenever it needs a value, so the view cannot go
//! stale when an input changes (ADR-0026 decision 3).
//!
//! # The rules
//!
//! * **Abilities.** The effective score is the base score plus the net of
//!   every ability bonus of that ability (increases and decreases sum, the
//!   net clamped to +-10 in KotOR I), floored at [`MIN_ABILITY_SCORE`]. The modifier is [`ability_modifier`] of the effective score.
//! * **Attack bonus.** The base attack bonus of the class list plus the sum
//!   of the attack bonuses. The ability term (Strength in melee, Dexterity at
//!   range) is the caller's (it depends on the weapon).
//! * **Defence.** 10, the Dexterity modifier (at most the armour's
//!   `dexbonus` when it has one; at most 0 while helpless), the class
//!   defence bonus of every class at its level (`acbonus`), the armour's
//!   `baseac`, the template's natural armour, and the defence bonuses. Of
//!   the bonuses, the dodge and natural kinds sum (no cap);
//!   every other kind (`AC_*_BONUS`) counts its highest bonus and its
//!   highest penalty. Helpless: a flat -4.
//! * **Saving throws.** The class tables' base save (no seed value),
//!   the ability modifier (Constitution, Dexterity, Wisdom), the template's
//!   bonus field, and the save bonuses that name the save or all saves.
//!   A bonus restricted to a save type counts only against that type.
//! * **Skills.** The ranks, the key ability's modifier (`skills.2da`
//!   `keyability`) and the skill bonuses.
//! * **Hit points.** A change of the Constitution modifier changes the
//!   maximum by the modifier's change times the hit dice.
//!
//! No column of `feat.2da` states a bonus, so the feats that change these
//! values are named by the caller, which passes their bonuses in
//! [`DeriveInput::bonuses`] (ADR-0026 amendment 6, `effects::rules` in
//! `cotoroid-core`).
//!
//! Integers only (ADR-0006); every sum saturates.

use cotoroid_resources::EffectCap;

use crate::calc::ability_modifier;
use crate::ids::{BaseItemId, ClassLevel, SkillId};
use crate::load::RulesTables;
use crate::tables::autobalance::Balance;
use crate::tables::classes::{Ability, AbilityScores, Saves};

/// The lowest score an ability decrease leaves (NWN's engine floor; a base
/// score that is already lower stays)..
pub const MIN_ABILITY_SCORE: i32 = 3;

/// The base defence.
pub const BASE_DEFENCE: i32 = 10;

/// Which saving throw a bonus applies to (`SAVING_THROW_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SaveSelector {
    /// `SAVING_THROW_ALL`.
    All,
    /// `SAVING_THROW_FORT`.
    Fortitude,
    /// `SAVING_THROW_REFLEX`.
    Reflex,
    /// `SAVING_THROW_WILL`.
    Will,
}

/// One of the three saving throws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Save {
    /// Fortitude (Constitution).
    Fortitude,
    /// Reflex (Dexterity).
    Reflex,
    /// Will (Wisdom).
    Will,
}

impl Save {
    /// The ability whose modifier the save adds.
    #[must_use]
    pub const fn ability(self) -> Ability {
        match self {
            Self::Fortitude => Ability::Con,
            Self::Reflex => Ability::Dex,
            Self::Will => Ability::Wis,
        }
    }

    /// Whether a bonus for `selector` applies to this save.
    #[must_use]
    pub const fn selected_by(self, selector: SaveSelector) -> bool {
        matches!(
            (selector, self),
            (SaveSelector::All, _)
                | (SaveSelector::Fortitude, Self::Fortitude)
                | (SaveSelector::Reflex, Self::Reflex)
                | (SaveSelector::Will, Self::Will)
        )
    }
}

/// The kind of a defence bonus (`AC_*_BONUS`): dodge and natural bonuses
/// stack, every other kind counts its highest bonus only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DefenceKind {
    /// `AC_DODGE_BONUS`.
    Dodge,
    /// Any other `AC_*_BONUS`, by its constant.
    Typed(i32),
}

/// The increases and the decreases of one number, kept apart until they are
/// capped (ADR-0026 amendment 52).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    /// The sum of the increases.
    pub raised: i32,
    /// The sum of the decreases, 0 or less.
    pub lowered: i32,
}

impl Sides {
    /// Adds one bonus or penalty.
    #[must_use]
    pub const fn with(self, value: i32) -> Self {
        Self {
            raised: self
                .raised
                .saturating_add(if value > 0 { value } else { 0 }),
            lowered: self
                .lowered
                .saturating_add(if value < 0 { value } else { 0 }),
        }
    }

    /// The net under `cap`: cut as a whole, or side by side.
    #[must_use]
    pub fn net(self, cap: EffectCap) -> i32 {
        let least = cap.penalty.saturating_neg();
        if cap.each_side {
            self.raised.min(cap.bonus) + self.lowered.max(least)
        } else {
            self.raised
                .saturating_add(self.lowered)
                .clamp(least, cap.bonus)
        }
    }
}

impl FromIterator<i32> for Sides {
    fn from_iter<I: IntoIterator<Item = i32>>(values: I) -> Self {
        values.into_iter().fold(Self::default(), Self::with)
    }
}

/// One bonus (or, negative, penalty) an effect adds to the derived view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bonus {
    /// To an ability score.
    Ability {
        /// The ability.
        ability: Ability,
        /// The change.
        value: i32,
    },
    /// To the attack bonus.
    Attack {
        /// The change.
        value: i32,
    },
    /// To the defence.
    Defence {
        /// Its kind.
        kind: DefenceKind,
        /// The change.
        value: i32,
    },
    /// To one or every saving throw.
    Save {
        /// Which save.
        save: SaveSelector,
        /// The save type it is restricted to (`SAVING_THROW_TYPE_*`; 0 is
        /// every type).
        save_type: i32,
        /// The change.
        value: i32,
    },
    /// To a skill.
    Skill {
        /// The skill.
        skill: SkillId,
        /// The change.
        value: i32,
    },
    /// To the damage of a hit.
    Damage {
        /// The change.
        value: i32,
    },
}

/// What the derivation reads.
#[derive(Debug, Clone, Copy)]
pub struct DeriveInput<'a> {
    /// The class list.
    pub classes: &'a [ClassLevel],
    /// The six base scores.
    pub abilities: AbilityScores,
    /// The template's save bonus fields (`fortbonus`, `refbonus`,
    /// `willbonus`).
    pub save_bonuses: Saves,
    /// The template's natural armour (`NaturalAC`).
    pub natural_defence: i32,
    /// Ranks per skill row (missing rows have 0).
    pub skill_ranks: &'a [i32],
    /// The base item of the armour worn in the body slot.
    pub armour: Option<BaseItemId>,
    /// What that armour's properties add to the Dexterity it lets through.
    pub armour_dex_bonus: i32,
    /// Helpless (paralysed, stunned, asleep): no positive Dexterity to the
    /// defence.
    pub helpless: bool,
    /// The bonuses of the creature's effects, in effect order.
    pub bonuses: &'a [Bonus],
    /// What the creature's multiplier set gives it (KotOR II): joins
    /// the base attack bonus, the class part of the defence, the base saves
    /// and the levels Constitution counts for.
    pub balance: Option<Balance>,
}

/// The parts of one saving throw.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveParts {
    /// The class tables' base save.
    pub base: i32,
    /// The ability modifier.
    pub ability: i32,
    /// The template's bonus field.
    pub template: i32,
    /// Save bonuses that apply to every save type.
    pub effects: i32,
    /// The uncapped sums behind `effects`, kept so a typed bonus joins them
    /// before the cap.
    pub untyped: Sides,
    /// The cap `effects` follows.
    pub cap: EffectCap,
    /// Save bonuses restricted to one save type: `(type, value)`, in effect
    /// order.
    pub typed: Vec<(i32, i32)>,
}

impl SaveParts {
    /// The save against an unspecified type (`SAVING_THROW_TYPE_NONE`).
    #[must_use]
    pub fn total(&self) -> i32 {
        self.base
            .saturating_add(self.ability)
            .saturating_add(self.template)
            .saturating_add(self.effects)
    }

    /// The effect part of the save against `save_type`: the net effect,
    /// typed bonuses included, clamped.
    #[must_use]
    pub fn effects_against(&self, save_type: i32) -> i32 {
        self.typed
            .iter()
            .filter(|(t, _)| save_type != 0 && *t == save_type)
            .fold(self.untyped, |s, (_, v)| s.with(*v))
            .net(self.cap)
    }

    /// Adds a bonus against every save type, under the same cap.
    fn add_untyped(&mut self, value: i32) {
        self.untyped = self.untyped.with(value);
        self.effects = self.untyped.net(self.cap);
    }

    /// The save against `save_type`.
    #[must_use]
    pub fn total_against(&self, save_type: i32) -> i32 {
        self.total()
            .saturating_sub(self.effects)
            .saturating_add(self.effects_against(save_type))
    }
}

/// The parts of the defence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DefenceParts {
    /// [`BASE_DEFENCE`].
    pub base: i32,
    /// The (capped) Dexterity modifier.
    pub dexterity: i32,
    /// The class defence bonus.
    pub class: i32,
    /// The armour's `baseac`.
    pub armour: i32,
    /// The template's natural armour.
    pub natural: i32,
    /// The defence bonuses of effects (stacking applied).
    pub effects: i32,
    /// The defence bonuses of effects a touch attack still meets (natural,
    /// armour and shield kinds left out; the helpless penalty kept).
    pub touch_effects: i32,
}

impl DefenceParts {
    /// The defence against a touch attack: armour, natural armour and the
    /// natural, armour and shield bonuses of effects are ignored. No attack in the core is a touch attack yet.
    #[must_use]
    pub fn touch_total(&self) -> i32 {
        [self.dexterity, self.class, self.touch_effects]
            .iter()
            .fold(self.base, |s, v| s.saturating_add(*v))
    }

    /// The defence.
    #[must_use]
    pub fn total(&self) -> i32 {
        [
            self.dexterity,
            self.class,
            self.armour,
            self.natural,
            self.effects,
        ]
        .iter()
        .fold(self.base, |s, v| s.saturating_add(*v))
    }
}

/// The derived view of one creature.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DerivedValues {
    /// Effective ability scores.
    pub abilities: AbilityScores,
    /// Their modifiers.
    pub modifiers: AbilityScores,
    /// The base attack bonus of the class list.
    pub base_attack_bonus: i32,
    /// The attack bonuses of effects.
    pub attack_effects: i32,
    /// The Dexterity modifier an attack roll may use: the modifier, at most
    /// 0 while helpless.
    pub attack_dexterity: i32,
    /// The defence.
    pub defence: DefenceParts,
    /// Fortitude.
    pub fortitude: SaveParts,
    /// Reflex.
    pub reflex: SaveParts,
    /// Will.
    pub will: SaveParts,
    /// Skill values per `skills.2da` row: ranks plus the key ability's
    /// modifier plus the skill bonuses.
    pub skills: Vec<i32>,
    /// The damage bonuses of effects.
    pub damage_effects: i32,
    /// The change of the maximum hit points: the change of the Constitution
    /// modifier times the hit dice.
    pub hit_point_adjustment: i32,
    /// A class or table lookup failed and 0 was used for it.
    pub incomplete: bool,
}

impl DerivedValues {
    /// The parts of `save`.
    #[must_use]
    pub const fn save(&self, save: Save) -> &SaveParts {
        match save {
            Save::Fortitude => &self.fortitude,
            Save::Reflex => &self.reflex,
            Save::Will => &self.will,
        }
    }

    /// Adds `value` to the effects on all three saves, under their cap (a
    /// bonus that depends on a number of this view, so it comes after it).
    pub fn raise_saves(&mut self, value: i32) {
        for parts in [&mut self.fortitude, &mut self.reflex, &mut self.will] {
            parts.add_untyped(value);
        }
    }
}

fn add_ability(scores: &mut AbilityScores, ability: Ability, value: i32) {
    let slot = match ability {
        Ability::Str => &mut scores.str,
        Ability::Dex => &mut scores.dex,
        Ability::Con => &mut scores.con,
        Ability::Int => &mut scores.int,
        Ability::Wis => &mut scores.wis,
        Ability::Cha => &mut scores.cha,
    };
    *slot = slot.saturating_add(value);
}

const ABILITIES: [Ability; 6] = [
    Ability::Str,
    Ability::Dex,
    Ability::Con,
    Ability::Int,
    Ability::Wis,
    Ability::Cha,
];

fn effective_abilities(base: AbilityScores, bonuses: &[Bonus], cap: EffectCap) -> AbilityScores {
    let mut out = AbilityScores::default();
    for a in ABILITIES {
        // The net effect is clamped, added to the base, and
        // the sum is floored at 3.
        let delta = bonuses
            .iter()
            .filter_map(|b| match b {
                Bonus::Ability { ability, value } if *ability == a => Some(*value),
                _ => None,
            })
            .collect::<Sides>()
            .net(cap);
        let value = base.get(a).saturating_add(delta).max(MIN_ABILITY_SCORE);
        add_ability(&mut out, a, value);
    }
    out
}

fn modifiers_of(scores: AbilityScores) -> AbilityScores {
    AbilityScores {
        str: ability_modifier(scores.str),
        dex: ability_modifier(scores.dex),
        con: ability_modifier(scores.con),
        int: ability_modifier(scores.int),
        wis: ability_modifier(scores.wis),
        cha: ability_modifier(scores.cha),
    }
}

/// The flat defence penalty of a helpless creature.
pub const HELPLESS_DEFENCE_PENALTY: i32 = 4;

/// `AC_NATURAL_BONUS`: its bonuses add up.
const NATURAL_KIND: i32 = 1;

/// `AC_NATURAL_BONUS`, `AC_ARMOUR_ENCHANTMENT_BONUS` and
/// `AC_SHIELD_ENCHANTMENT_BONUS`: the kinds a touch attack ignores.
const TOUCH_IGNORED_KINDS: [i32; 3] = [1, 2, 3];

fn stack_defence(bonuses: &[Bonus], skip: impl Fn(&DefenceKind) -> bool) -> i32 {
    let mut summed = 0i32;
    // Per typed kind: (highest bonus, lowest penalty).
    let mut best: std::collections::BTreeMap<i32, (i32, i32)> = std::collections::BTreeMap::new();
    for b in bonuses {
        if let Bonus::Defence { kind, value } = b {
            if skip(kind) {
                continue;
            }
            match kind {
                DefenceKind::Dodge | DefenceKind::Typed(NATURAL_KIND) => {
                    summed = summed.saturating_add(*value);
                }
                DefenceKind::Typed(t) => {
                    let slot = best.entry(*t).or_insert((0, 0));
                    slot.0 = slot.0.max(*value);
                    slot.1 = slot.1.min(*value);
                }
            }
        }
    }
    best.values().fold(summed, |s, (hi, lo)| {
        s.saturating_add(*hi).saturating_add(*lo)
    })
}

/// The defence bonuses with the stacking rule of the module docs: dodge and natural bonuses and penalties sum with no cap; any other
/// kind adds its highest bonus and its highest (lowest-valued) penalty.
#[must_use]
pub fn stacked_defence(bonuses: &[Bonus]) -> i32 {
    stack_defence(bonuses, |_| false)
}

/// The same stack without the kinds a touch attack ignores.
#[must_use]
pub fn stacked_touch_defence(bonuses: &[Bonus]) -> i32 {
    stack_defence(
        bonuses,
        |k| matches!(k, DefenceKind::Typed(t) if TOUCH_IGNORED_KINDS.contains(t)),
    )
}

impl RulesTables {
    /// The derived view of a creature (see the module docs). Never fails: a
    /// lookup that fails contributes 0 and sets
    /// [`DerivedValues::incomplete`].
    #[must_use]
    pub fn derive(&self, input: &DeriveInput<'_>) -> DerivedValues {
        let mut incomplete = false;
        let caps = self.traits_or_default().effect_caps;
        let abilities = effective_abilities(input.abilities, input.bonuses, caps.ability);
        let modifiers = modifiers_of(abilities);
        let has_classes = input.classes.iter().any(|c| c.levels > 0);

        let base_attack_bonus = if has_classes {
            self.base_attack_bonus(input.classes).unwrap_or_else(|_| {
                incomplete = true;
                0
            })
        } else {
            0
        }
        .saturating_add(input.balance.map_or(0, |b| b.attack));
        let sum = |pick: fn(&Bonus) -> Option<i32>| {
            input.bonuses.iter().filter_map(pick).collect::<Sides>()
        };
        let attack_effects = sum(|b| match b {
            Bonus::Attack { value } => Some(*value),
            _ => None,
        })
        .net(caps.attack);
        let damage_effects = sum(|b| match b {
            Bonus::Damage { value } => Some(*value),
            _ => None,
        });
        let damage_effects = caps.damage.map_or_else(
            || damage_effects.raised.saturating_add(damage_effects.lowered),
            |cap| damage_effects.net(cap),
        );

        // Defence.
        let mut class = input.balance.map_or(0, |b| b.defence);
        for c in input.classes.iter().filter(|c| c.levels > 0) {
            match self.defense_bonus(c.class, c.levels) {
                Ok(v) => class = class.saturating_add(v.unwrap_or(0)),
                Err(_) => incomplete = true,
            }
        }
        let armour_row = input.armour.and_then(|id| self.base_item(id));
        if input.armour.is_some() && armour_row.is_none() {
            incomplete = true;
        }
        let mut dexterity = modifiers.dex;
        if let Some(cap) = armour_row.and_then(|r| r.dex_cap()) {
            dexterity = dexterity.min(cap.saturating_add(input.armour_dex_bonus));
        }
        // Helpless drops a positive Dexterity and
        // costs a flat 4 (carried in `effects`, which the combat sheet reads).
        let helpless_penalty = if input.helpless {
            dexterity = dexterity.min(0);
            HELPLESS_DEFENCE_PENALTY
        } else {
            0
        };
        let defence = DefenceParts {
            base: BASE_DEFENCE,
            dexterity,
            class,
            armour: armour_row.and_then(|r| r.base_ac).unwrap_or(0),
            natural: input.natural_defence,
            effects: stacked_defence(input.bonuses).saturating_sub(helpless_penalty),
            touch_effects: stacked_touch_defence(input.bonuses).saturating_sub(helpless_penalty),
        };
        // A helpless creature's positive Dexterity does not
        // reach its attack rolls.
        let attack_dexterity = if input.helpless {
            modifiers.dex.min(0)
        } else {
            modifiers.dex
        };

        // Saves.
        let base_saves = if has_classes {
            self.saving_throws(input.classes).unwrap_or_else(|_| {
                incomplete = true;
                Saves::default()
            })
        } else {
            Saves::default()
        };
        let balanced = input.balance.map_or(0, |b| b.saves);
        let save_parts = |save: Save, base: i32, template: i32| {
            let base = base.saturating_add(balanced);
            let mut ability = modifiers.get(save.ability());
            // A helpless creature's positive Dexterity does
            // not reach its Reflex save.
            if input.helpless && save == Save::Reflex {
                ability = ability.min(0);
            }
            let mut parts = SaveParts {
                base,
                ability,
                template,
                cap: caps.save,
                ..SaveParts::default()
            };
            for b in input.bonuses {
                if let Bonus::Save {
                    save: selector,
                    save_type,
                    value,
                } = b
                    && save.selected_by(*selector)
                {
                    if *save_type == 0 {
                        parts.untyped = parts.untyped.with(*value);
                    } else {
                        parts.typed.push((*save_type, *value));
                    }
                }
            }
            parts.effects = parts.untyped.net(caps.save);
            parts
        };
        let fortitude = save_parts(
            Save::Fortitude,
            base_saves.fortitude,
            input.save_bonuses.fortitude,
        );
        let reflex = save_parts(Save::Reflex, base_saves.reflex, input.save_bonuses.reflex);
        let will = save_parts(Save::Will, base_saves.will, input.save_bonuses.will);

        // Skills: one value per table row (or per rank given, when the table
        // is empty).
        let rows = self.skills.len().max(input.skill_ranks.len());
        let mut skills = Vec::with_capacity(rows);
        for i in 0..rows {
            let rank = input.skill_ranks.get(i).copied().unwrap_or(0);
            let key = SkillId::from_index(i)
                .and_then(|id| self.skills.get(id))
                .and_then(|r| r.key_ability)
                .map_or(0, |a| modifiers.get(a));
            let bonus = input
                .bonuses
                .iter()
                .filter_map(|b| match b {
                    Bonus::Skill { skill, value } if skill.index() == i => Some(*value),
                    _ => None,
                })
                .collect::<Sides>()
                .net(caps.skill);
            skills.push(rank.saturating_add(key).saturating_add(bonus));
        }

        let hit_dice = input
            .classes
            .iter()
            .fold(0i64, |s, c| s.saturating_add(i64::from(c.levels)))
            .saturating_add(input.balance.map_or(0, |b| i64::from(b.levels)))
            .max(0);
        let con_change =
            i64::from(modifiers.con) - i64::from(ability_modifier(input.abilities.con));
        let hit_point_adjustment =
            i32::try_from((con_change.saturating_mul(hit_dice)).clamp(-1_000_000, 1_000_000))
                .unwrap_or(0);

        DerivedValues {
            abilities,
            modifiers,
            base_attack_bonus,
            attack_effects,
            attack_dexterity,
            defence,
            fortitude,
            reflex,
            will,
            skills,
            damage_effects,
            hit_point_adjustment,
            incomplete,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ClassId;
    use crate::testing::synthetic_source;

    fn synthetic_tables() -> RulesTables {
        RulesTables::load(&synthetic_source()).expect("the synthetic tables load")
    }

    fn scores(v: [i32; 6]) -> AbilityScores {
        AbilityScores {
            str: v[0],
            dex: v[1],
            con: v[2],
            int: v[3],
            wis: v[4],
            cha: v[5],
        }
    }

    fn input<'a>(classes: &'a [ClassLevel], bonuses: &'a [Bonus]) -> DeriveInput<'a> {
        DeriveInput {
            classes,
            abilities: scores([16, 14, 14, 10, 12, 10]),
            save_bonuses: Saves::default(),
            natural_defence: 0,
            skill_ranks: &[],
            armour: None,
            armour_dex_bonus: 0,
            helpless: false,
            bonuses,
            balance: None,
        }
    }

    #[test]
    fn without_effects_the_view_is_the_base_rules() {
        let t = synthetic_tables();
        // Alpha 3: BAB 3; saves 3/1/1; acbonus aa row 3 = 1.
        let classes = [ClassLevel::new(ClassId(0), 3)];
        let d = t.derive(&input(&classes, &[]));
        assert_eq!(d.abilities, scores([16, 14, 14, 10, 12, 10]));
        assert_eq!(
            (d.modifiers.str, d.modifiers.dex, d.modifiers.con),
            (3, 2, 2)
        );
        assert_eq!(d.base_attack_bonus, 3);
        assert_eq!(d.defence.total(), 10 + 2 + 1);
        assert_eq!(d.fortitude.total(), 3 + 2);
        assert_eq!(d.reflex.total(), 1 + 2);
        assert_eq!(d.will.total(), 1 + 1);
        assert_eq!(d.hit_point_adjustment, 0);
        assert!(!d.incomplete);
        // Three skills: SkillOne (Int +0), SkillTwo (Dex +2), SkillThree (Str +3).
        assert_eq!(d.skills, vec![0, 2, 3]);
    }

    #[test]
    fn ability_bonuses_sum_and_feed_every_dependent_value() {
        let t = synthetic_tables();
        let classes = [ClassLevel::new(ClassId(0), 2)];
        let bonuses = [
            Bonus::Ability {
                ability: Ability::Con,
                value: 2,
            },
            Bonus::Ability {
                ability: Ability::Con,
                value: 2,
            },
            Bonus::Ability {
                ability: Ability::Dex,
                value: -20,
            },
        ];
        let d = t.derive(&input(&classes, &bonuses));
        // Con 14 + 4 = 18: +4, was +2: two hit dice x 2.
        assert_eq!((d.abilities.con, d.modifiers.con), (18, 4));
        assert_eq!(d.hit_point_adjustment, 4);
        // Dex 14 - 20 clamps to -10: 4, -3.
        assert_eq!((d.abilities.dex, d.modifiers.dex), (4, -3));
        assert_eq!(d.defence.dexterity, -3);
        assert_eq!(d.fortitude.ability, 4);
        assert_eq!(d.reflex.ability, -3);
    }

    #[test]
    fn dodge_stacks_other_defence_kinds_take_the_highest_and_penalties_sum() {
        let b = [
            Bonus::Defence {
                kind: DefenceKind::Dodge,
                value: 2,
            },
            Bonus::Defence {
                kind: DefenceKind::Dodge,
                value: 1,
            },
            Bonus::Defence {
                kind: DefenceKind::Typed(4),
                value: 3,
            },
            Bonus::Defence {
                kind: DefenceKind::Typed(4),
                value: 2,
            },
            Bonus::Defence {
                kind: DefenceKind::Typed(1),
                value: 1,
            },
            Bonus::Defence {
                kind: DefenceKind::Typed(4),
                value: -1,
            },
            Bonus::Defence {
                kind: DefenceKind::Dodge,
                value: -2,
            },
        ];
        // Typed(4): +3 and -1 (highest each); Typed(1): +1; dodge 2+1-2.
        assert_eq!(stacked_defence(&b), 2 + 1 - 2 + 3 - 1 + 1);
    }

    fn def(kind: DefenceKind, value: i32) -> Bonus {
        Bonus::Defence { kind, value }
    }

    #[test]
    fn dodge_has_no_cap() {
        let b = [def(DefenceKind::Dodge, 7), def(DefenceKind::Dodge, 8)];
        assert_eq!(stacked_defence(&b), 15);
        let b = [def(DefenceKind::Dodge, -15), def(DefenceKind::Dodge, -6)];
        assert_eq!(stacked_defence(&b), -21);
        let b = [def(DefenceKind::Dodge, 14), def(DefenceKind::Dodge, -2)];
        assert_eq!(stacked_defence(&b), 12);
    }

    #[test]
    fn natural_armour_adds_up() {
        let b = [
            def(DefenceKind::Typed(1), 2),
            def(DefenceKind::Typed(1), 5),
            def(DefenceKind::Typed(1), -3),
        ];
        assert_eq!(stacked_defence(&b), 4);
        assert_eq!(stacked_touch_defence(&b), 0);
    }

    #[test]
    fn typed_defence_takes_highest_bonus_and_highest_penalty() {
        for kind in [2, 3, 4] {
            let b = [
                def(DefenceKind::Typed(kind), 2),
                def(DefenceKind::Typed(kind), 5),
                def(DefenceKind::Typed(kind), -1),
                def(DefenceKind::Typed(kind), -3),
            ];
            assert_eq!(stacked_defence(&b), 5 - 3);
        }
    }

    #[test]
    fn touch_defence_ignores_armour_shield_and_natural() {
        let b = [
            def(DefenceKind::Dodge, 2),
            def(DefenceKind::Typed(1), 3),
            def(DefenceKind::Typed(2), 4),
            def(DefenceKind::Typed(3), 5),
            def(DefenceKind::Typed(4), 6),
        ];
        assert_eq!(stacked_defence(&b), 20);
        assert_eq!(stacked_touch_defence(&b), 2 + 6);
        let t = synthetic_tables();
        let mut i = input(&[], &b);
        i.armour = Some(BaseItemId(2));
        i.natural_defence = 2;
        let d = t.derive(&i).defence;
        assert_eq!(d.touch_total(), 10 + d.dexterity + d.class + 8);
        assert_eq!(d.total(), d.touch_total() + 5 + 2 + 3 + 4 + 5);
    }

    #[test]
    fn helpless_costs_four_defence_and_positive_dexterity() {
        let t = synthetic_tables();
        let mut i = input(&[], &[]);
        let before = t.derive(&i);
        assert_eq!(before.attack_dexterity, 2);
        i.helpless = true;
        let d = t.derive(&i);
        assert_eq!(d.defence.dexterity, 0);
        assert_eq!(d.defence.total(), 10 - 4);
        assert_eq!(d.defence.touch_total(), 10 - 4);
        assert_eq!(d.attack_dexterity, 0);
        i.abilities.dex = 6; // -2 stays
        let d = t.derive(&i);
        assert_eq!((d.attack_dexterity, d.defence.dexterity), (-2, -2));
    }

    #[test]
    fn helpless_zeroes_positive_dexterity_to_reflex_only() {
        let t = synthetic_tables();
        let mut i = input(&[], &[]);
        assert_eq!(t.derive(&i).reflex.ability, 2);
        i.helpless = true;
        let d = t.derive(&i);
        assert_eq!(d.reflex.ability, 0);
        assert_eq!(d.fortitude.ability, 2);
        assert_eq!(d.will.ability, 1);
        i.abilities.dex = 6;
        assert_eq!(t.derive(&i).reflex.ability, -2);
    }

    #[test]
    fn ability_net_is_clamped_then_floored_at_three() {
        let t = synthetic_tables();
        let ab = |ability, value| Bonus::Ability { ability, value };
        let up = [ab(Ability::Str, 8), ab(Ability::Str, 8)];
        assert_eq!(t.derive(&input(&[], &up)).abilities.str, 16 + 10);
        let down = [ab(Ability::Str, -30)];
        assert_eq!(t.derive(&input(&[], &down)).abilities.str, 6);
        // The floor applies to a low base too, and to an increase.
        let mut i = input(&[], &down);
        i.abilities.str = 8;
        assert_eq!(t.derive(&i).abilities.str, 3);
        let up1 = [ab(Ability::Str, 1)];
        let mut i = input(&[], &up1);
        i.abilities.str = 1;
        assert_eq!(t.derive(&i).abilities.str, 3);
    }

    #[test]
    fn attack_save_and_skill_nets_are_clamped_damage_is_not() {
        let t = synthetic_tables();
        let bonuses = [
            Bonus::Attack { value: 15 },
            Bonus::Attack { value: 15 },
            Bonus::Damage { value: 40 },
            Bonus::Damage { value: 40 },
            Bonus::Save {
                save: SaveSelector::All,
                save_type: 0,
                value: -30,
            },
            Bonus::Save {
                save: SaveSelector::Will,
                save_type: 8,
                value: 30,
            },
            Bonus::Skill {
                skill: SkillId(1),
                value: 80,
            },
            Bonus::Skill {
                skill: SkillId(2),
                value: -80,
            },
        ];
        let mut i = input(&[], &bonuses);
        i.skill_ranks = &[0, 1, 0];
        let d = t.derive(&i);
        assert_eq!(d.attack_effects, 20);
        assert_eq!(d.damage_effects, 80);
        assert_eq!(d.fortitude.effects, -20);
        assert_eq!(d.will.effects, -20);
        // Typed +30 joins the untyped -30 before the clamp: net 0.
        assert_eq!(d.will.total_against(8), d.will.total() + 20);
        assert_eq!(d.skills, vec![0, 1 + 2 + 50, 3 - 50]);
    }

    #[test]
    fn kotor_two_cuts_each_side_at_a_higher_limit() {
        let mut t = synthetic_tables();
        t.set_game_traits(cotoroid_resources::GameId::K2.traits());
        let all = |value| Bonus::Save {
            save: SaveSelector::All,
            save_type: 0,
            value,
        };
        let skill = |value| Bonus::Skill {
            skill: SkillId(1),
            value,
        };
        let strength = |value| Bonus::Ability {
            ability: Ability::Str,
            value,
        };
        let bonuses = [
            Bonus::Attack { value: 80 },
            Bonus::Attack { value: -10 },
            Bonus::Damage { value: 120 },
            Bonus::Damage { value: -8 },
            all(30),
            Bonus::Save {
                save: SaveSelector::Will,
                save_type: 8,
                value: 50,
            },
            skill(100),
            skill(-20),
            strength(70),
            strength(-5),
        ];
        let d = t.derive(&input(&[], &bonuses));
        // The increases are cut before the decreases come off.
        assert_eq!(d.attack_effects, 60 - 10);
        assert_eq!(d.damage_effects, 108 - 8);
        assert_eq!(d.will.effects, 30);
        assert_eq!(d.will.effects_against(8), 60);
        assert_eq!(d.abilities.str, 16 + 60 - 5);
        assert_eq!(d.skills[1], d.modifiers.dex + 90 - 20);
        let lowered = [strength(-200)];
        assert_eq!(
            t.derive(&input(&[], &lowered)).abilities.str,
            MIN_ABILITY_SCORE
        );
        // A bonus that comes after the view stays under the same cap.
        let mut d = d;
        d.raise_saves(5);
        assert_eq!((d.will.effects, d.will.effects_against(8)), (35, 60));
    }

    #[test]
    fn armour_adds_its_defence_caps_dexterity_and_helplessness_drops_it() {
        let t = synthetic_tables();
        let mut i = input(&[], &[]);
        i.abilities.dex = 18; // +4
        i.armour = Some(BaseItemId(2)); // Plate: baseac 5, dexbonus 2
        i.natural_defence = 1;
        let d = t.derive(&i);
        assert_eq!(
            (d.defence.dexterity, d.defence.armour, d.defence.natural),
            (2, 5, 1)
        );
        assert_eq!(d.defence.total(), 10 + 2 + 5 + 1);
        i.helpless = true;
        assert_eq!(t.derive(&i).defence.dexterity, 0);
        assert_eq!(t.derive(&i).defence.effects, -4);
        i.abilities.dex = 6; // -2 stays
        assert_eq!(t.derive(&i).defence.dexterity, -2);
        i.armour = Some(BaseItemId(99));
        assert!(t.derive(&i).incomplete);
    }

    #[test]
    fn a_negative_dexbonus_is_no_cap() {
        let t = synthetic_tables();
        let mut i = input(&[], &[]);
        i.abilities.dex = 16; // +3
        i.armour = Some(BaseItemId(4)); // Clothes: baseac 0, dexbonus -1
        let d = t.derive(&i);
        assert_eq!((d.defence.dexterity, d.defence.armour), (3, 0));
        assert!(!d.incomplete);
    }

    #[test]
    fn save_bonuses_select_saves_and_types() {
        let t = synthetic_tables();
        let classes = [ClassLevel::new(ClassId(1), 1)]; // beta 1: 0/2/2
        let bonuses = [
            Bonus::Save {
                save: SaveSelector::All,
                save_type: 0,
                value: 1,
            },
            Bonus::Save {
                save: SaveSelector::Will,
                save_type: 0,
                value: 2,
            },
            Bonus::Save {
                save: SaveSelector::Reflex,
                save_type: 8,
                value: 4,
            },
        ];
        let mut i = input(&classes, &bonuses);
        i.save_bonuses = Saves {
            fortitude: 1,
            reflex: 0,
            will: 0,
        };
        let d = t.derive(&i);
        assert_eq!(d.fortitude.total(), 2 + 1 + 1);
        assert_eq!(d.will.total(), 2 + 1 + 1 + 2);
        assert_eq!(d.reflex.total(), 2 + 2 + 1);
        assert_eq!(d.reflex.total_against(8), 2 + 2 + 1 + 4);
        assert_eq!(d.reflex.total_against(3), 2 + 2 + 1);
        assert_eq!(d.reflex.effects_against(0), d.reflex.effects);
    }

    #[test]
    fn attack_damage_and_skill_bonuses_sum() {
        let t = synthetic_tables();
        let bonuses = [
            Bonus::Attack { value: 2 },
            Bonus::Attack { value: -1 },
            Bonus::Damage { value: 3 },
            Bonus::Skill {
                skill: SkillId(1),
                value: 5,
            },
        ];
        let mut i = input(&[], &bonuses);
        i.skill_ranks = &[4, 1];
        let d = t.derive(&i);
        assert_eq!((d.attack_effects, d.damage_effects), (1, 3));
        assert_eq!(d.skills, vec![4, 1 + 2 + 5, 3]);
    }

    #[test]
    fn an_unknown_class_is_incomplete_not_a_panic() {
        let t = synthetic_tables();
        let classes = [ClassLevel::new(ClassId(40), 2)];
        let d = t.derive(&input(&classes, &[]));
        assert!(d.incomplete);
        assert_eq!(d.base_attack_bonus, 0);
        let empty = RulesTables::default();
        let d = empty.derive(&input(&[], &[]));
        assert_eq!(d.skills, Vec::<i32>::new());
        assert_eq!(d.defence.total(), 12);
    }
}

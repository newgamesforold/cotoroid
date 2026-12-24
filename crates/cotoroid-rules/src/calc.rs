// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, table-driven D20 calculations that need no world. Every function is
//! deterministic integer arithmetic over the loaded tables (ADR-0006: no
//! floats at all).
//!
//! Formulas and their sources are in `specs/rules-data.md`. Where the sources
//! disagree or are silent the spec records an open item and these functions
//! implement the stated default.

use std::collections::BTreeMap;

use crate::error::CalcError;
use crate::ids::{BaseItemId, ClassId, ClassLevel, FeatId, SkillId};
use crate::load::{RulesTables, names};
use crate::tables::baseitems::BaseItemRow;
use crate::tables::classes::{ClassRow, Saves};
use crate::tables::feats::ClassFeatEntry;

/// The ability modifier of a score: `floor((score - 10) / 2)`, rounding toward
/// negative infinity (a score of 9 gives -1, 8 gives -1, 7 gives -2).
///
/// reone's C++ uses truncating division, which gives 0 for a score of 9; the
/// standard D20 rule is the floor (still open; `specs/rules-data.md`).
#[must_use]
pub fn ability_modifier(score: i32) -> i32 {
    // `div_euclid` with a positive divisor is the floor division. Widened so
    // that `i32::MIN - 10` cannot overflow.
    let value = (i64::from(score) - 10).div_euclid(2);
    i32::try_from(value).unwrap_or(i32::MIN)
}

/// Hit points of a list of `(hit die, levels)` at a constant Constitution
/// modifier: every level gives the full hit die plus the modifier, with no
/// floor. The rule [`RulesTables::hit_points`] applies; a
/// caller that has the hit dice but not the tables (the core's player
/// builder, ADR-0019 decision 5) calls this instead of keeping a copy.
#[must_use]
pub fn hit_points_from_dice(dice: &[(i32, u32)], con_modifier: i32) -> i32 {
    let mut total: i64 = 0;
    for (hit_die, levels) in dice {
        let per_level = i64::from(hit_die.saturating_add(con_modifier));
        total = total.saturating_add(per_level.saturating_mul(i64::from(*levels)));
    }
    i32::try_from(total.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}

/// Skill point cost of one rank: 1 for a class skill, 2 otherwise. Source:
/// reone `CharGenSkills::getPointCost` (single reference).
#[must_use]
pub fn skill_rank_cost(is_class_skill: bool) -> u32 {
    if is_class_skill { 1 } else { 2 }
}

/// Highest rank in a skill at a character level: class skills `level + 3`,
/// others half of that rounded down. Generalised from the level-1 values reone
/// uses (4 and 2) and the `level + 3` rule of the d20 system; still open.
#[must_use]
pub fn max_skill_rank(is_class_skill: bool, character_level: u32) -> u32 {
    let class_cap = character_level.saturating_add(3);
    if is_class_skill {
        class_cap
    } else {
        class_cap / 2
    }
}

/// Feat picks a class grants at one of its levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeatSlots {
    /// Regular feat picks (`<code>_reg`).
    pub regular: i32,
    /// Bonus feat picks (`<code>_bon`).
    pub bonus: i32,
}

fn merged(levels: &[ClassLevel]) -> BTreeMap<ClassId, u32> {
    let mut map: BTreeMap<ClassId, u32> = BTreeMap::new();
    for entry in levels {
        let slot = map.entry(entry.class).or_insert(0);
        *slot = slot.saturating_add(entry.levels);
    }
    map
}

impl RulesTables {
    /// The `classes` row of an id.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`].
    pub fn class(&self, id: ClassId) -> Result<&ClassRow, CalcError> {
        self.classes.get(id).ok_or(CalcError::UnknownClass(id.0))
    }

    /// Total character level of a class list (saturating).
    #[must_use]
    pub fn total_level(levels: &[ClassLevel]) -> u32 {
        levels
            .iter()
            .fold(0u32, |sum, entry| sum.saturating_add(entry.levels))
    }

    /// Base attack bonus of a class list: for each class, the `bab` of its
    /// attack table at the levels taken in it, summed. Entries for the same
    /// class are merged first. Ability modifiers are **not** included.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`], [`CalcError::NotLoaded`] when the class's
    /// table failed to load, [`CalcError::LevelOutOfRange`] when a class has
    /// more levels than its table covers.
    pub fn base_attack_bonus(&self, levels: &[ClassLevel]) -> Result<i32, CalcError> {
        let mut total: i32 = 0;
        for (class_id, taken) in merged(levels) {
            let class = self.class(class_id)?;
            if taken == 0 {
                continue;
            }
            let table = self
                .attack_tables
                .get(&class.attack_bonus_table)
                .ok_or_else(|| CalcError::NotLoaded {
                    class: class_id.0,
                    what: class.attack_bonus_table.clone(),
                })?;
            let index = (taken as usize)
                .checked_sub(1)
                .filter(|i| *i < table.bab.len())
                .ok_or_else(|| CalcError::LevelOutOfRange {
                    table: table.name.clone(),
                    level: taken,
                    max: table.max_level(),
                })?;
            total = total.saturating_add(table.bab[index]);
        }
        Ok(total)
    }

    /// Base saving throws of a class list: the sum, per save, of each class's
    /// saving throw table at the levels taken in it. No seed value is added
    /// (an open question: reone adds 1 to each).
    ///
    /// # Errors
    ///
    /// As [`RulesTables::base_attack_bonus`].
    pub fn saving_throws(&self, levels: &[ClassLevel]) -> Result<Saves, CalcError> {
        let mut total = Saves::default();
        for (class_id, taken) in merged(levels) {
            let class = self.class(class_id)?;
            if taken == 0 {
                continue;
            }
            let table = self
                .save_tables
                .get(&class.saving_throw_table)
                .ok_or_else(|| CalcError::NotLoaded {
                    class: class_id.0,
                    what: class.saving_throw_table.clone(),
                })?;
            let saves = table
                .at_level(taken)
                .ok_or_else(|| CalcError::LevelOutOfRange {
                    table: table.name.clone(),
                    level: taken,
                    max: table.max_level(),
                })?;
            total = total + saves;
        }
        Ok(total)
    }

    /// Hit points gained at one level of a class: the full hit die plus the
    /// Constitution modifier. The hit die is taken at its maximum, not rolled,
    /// and the first level has no special rule (both formulas the sources give
    /// are the same for every level; still open). The result can be below
    /// 1 for a very low Constitution; no floor is applied (still open).
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`].
    pub fn hit_points_per_level(
        &self,
        class: ClassId,
        con_modifier: i32,
    ) -> Result<i32, CalcError> {
        Ok(self.class(class)?.hit_die.saturating_add(con_modifier))
    }

    /// Hit points of a class list at a constant Constitution modifier: each
    /// level contributes [`RulesTables::hit_points_per_level`].
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`].
    pub fn hit_points(&self, levels: &[ClassLevel], con_modifier: i32) -> Result<i32, CalcError> {
        let mut dice = Vec::new();
        for (class_id, taken) in merged(levels) {
            dice.push((self.class(class_id)?.hit_die, taken));
        }
        Ok(hit_points_from_dice(&dice, con_modifier))
    }

    /// The Force die of a class (`forcedie`; 0 when the class has none). The
    /// sources do not state a Force point formula (still open), so only
    /// the table value is exposed.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`].
    pub fn force_die(&self, class: ClassId) -> Result<i32, CalcError> {
        Ok(self.class(class)?.force_die)
    }

    /// Skill points a class grants when a character takes a level in it.
    ///
    /// The first level of a new character: `max(1, skillpointbase / 2 +
    /// INT modifier) * 4` (a
    /// scout, base 6, and a scoundrel, base 8, at INT 14 start with 20 and 24
    /// points; ADR-0026 amendment 9). Every later
    /// level: `max(1, floor((skillpointbase + INT modifier) / 2))`
    /// (the division floors for a negative
    /// sum too).
    ///
    /// KotOR II does not halve (`GameTraits::skill_points_halved`, ADR-0026
    /// amendment 53): `max(1, skillpointbase + INT modifier)` a level, four
    /// times that at the first level of the character.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`].
    pub fn skill_points_for_level(
        &self,
        class: ClassId,
        int_modifier: i32,
        first_character_level: bool,
    ) -> Result<i32, CalcError> {
        let base = i64::from(self.class(class)?.skill_point_base);
        let int = i64::from(int_modifier);
        let halved = self.traits_or_default().skill_points_halved;
        let points = if !halved {
            (base + int).max(1) * if first_character_level { 4 } else { 1 }
        } else if first_character_level {
            (base / 2 + int).max(1) * 4
        } else {
            (base + int).div_euclid(2).max(1)
        };
        Ok(i32::try_from(points).unwrap_or(i32::MAX))
    }

    /// Whether `skill` is a class skill of `class`, from the `<code>_class`
    /// column of `skills`.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`] when `skills`
    /// failed to load, has no row `skill` or no column for the class.
    pub fn is_class_skill(&self, class: ClassId, skill: SkillId) -> Result<bool, CalcError> {
        let row = self.class(class)?;
        self.skills
            .is_class_skill(skill, &row.skills_table)
            .ok_or_else(|| CalcError::NotLoaded {
                class: class.0,
                what: format!("skills.{}_class row {}", row.skills_table, skill.0),
            })
    }

    /// Feats the class grants automatically **at exactly** `class_level`: the
    /// feats whose `<code>_list` is the auto-granted value and whose
    /// `<code>_granted` equals the level. In feat-table order.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`] when `feat` has
    /// no columns for the class.
    pub fn feats_granted_at(
        &self,
        class: ClassId,
        class_level: u32,
    ) -> Result<Vec<FeatId>, CalcError> {
        self.granted_feats(class, |granted| {
            i64::from(class_level) == i64::from(granted)
        })
    }

    /// The class level at which `class` grants `feat` automatically
    /// (`<code>_granted`), `None` when it never does or the class has no
    /// entry for the feat.
    #[must_use]
    pub fn feat_granted_level(&self, class: ClassId, feat: FeatId) -> Option<i32> {
        let row = self.class(class).ok()?;
        self.feats
            .get(feat)?
            .class_entries
            .get(&row.feats_table)?
            .granted
            .filter(|g| *g >= 0)
    }

    /// Feats the class has granted automatically by `class_level`
    /// (`<code>_granted` at most the level), in feat-table order.
    ///
    /// # Errors
    ///
    /// As [`RulesTables::feats_granted_at`].
    pub fn feats_granted_through(
        &self,
        class: ClassId,
        class_level: u32,
    ) -> Result<Vec<FeatId>, CalcError> {
        self.granted_feats(class, |granted| {
            granted >= 0 && i64::from(granted) <= i64::from(class_level)
        })
    }

    /// Feats the class grants the **main character** only, by `class_level`
    /// (`<code>_pc_granted`, KotOR II), in feat-table order. A feat the class
    /// cannot have (`<code>_list` 4) is not granted, whatever the column says
    /// (the saved Exiles of three classes). Empty without the column.
    #[must_use]
    pub fn main_character_feats_through(&self, class: ClassId, class_level: u32) -> Vec<FeatId> {
        let Ok(row) = self.class(class) else {
            return Vec::new();
        };
        self.feats
            .iter()
            .filter(|feat| {
                feat.class_entries.get(&row.feats_table).is_some_and(|e| {
                    e.list != Some(ClassFeatEntry::LIST_UNAVAILABLE)
                        && e.main_granted
                            .is_some_and(|g| g >= 0 && i64::from(g) <= i64::from(class_level))
                })
            })
            .map(|feat| feat.id)
            .collect()
    }

    fn granted_feats(
        &self,
        class: ClassId,
        wanted: impl Fn(i32) -> bool,
    ) -> Result<Vec<FeatId>, CalcError> {
        let row = self.class(class)?;
        if !self.feats.has_class_code(&row.feats_table) {
            return Err(CalcError::NotLoaded {
                class: class.0,
                what: format!("feat.{}_list", row.feats_table),
            });
        }
        let mut out = Vec::new();
        for feat in self.feats.iter() {
            let Some(entry) = feat.class_entries.get(&row.feats_table) else {
                continue;
            };
            if entry.is_auto_granted()
                && let Some(granted) = entry.granted
                && wanted(granted)
            {
                out.push(feat.id);
            }
        }
        Ok(out)
    }

    /// Feat picks the class grants at `class_level` (`featgain`: row
    /// `class_level - 1`, columns `<code>_reg` and `<code>_bon`). A blank cell
    /// counts as 0.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`] when `featgain`
    /// has no `<code>_reg` column for the class;
    /// [`CalcError::LevelOutOfRange`] for level 0 or past the last row.
    pub fn feat_slots_at(&self, class: ClassId, class_level: u32) -> Result<FeatSlots, CalcError> {
        let row = self.class(class)?;
        let regular_col = format!("{}_reg", row.feat_gain);
        if !self.feat_gain.has_column(&regular_col) {
            return Err(CalcError::NotLoaded {
                class: class.0,
                what: format!("{}.{regular_col}", names::FEAT_GAIN),
            });
        }
        let index = (class_level as usize)
            .checked_sub(1)
            .filter(|i| *i < self.feat_gain.rows())
            .ok_or_else(|| CalcError::LevelOutOfRange {
                table: names::FEAT_GAIN.to_owned(),
                level: class_level,
                max: u32::try_from(self.feat_gain.rows()).unwrap_or(u32::MAX),
            })?;
        Ok(FeatSlots {
            regular: self.feat_gain.value(&regular_col, index).unwrap_or(0),
            bonus: self
                .feat_gain
                .value(&format!("{}_bon", row.feat_gain), index)
                .unwrap_or(0),
        })
    }

    /// Force powers a class gains at `class_level` (`classpowergain`, row
    /// `class_level - 1`, column named by the class's `spellgaintable`).
    /// `Ok(None)` for a class that has no such column value (a non-Force
    /// class).
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`] when the class
    /// names a column the table lacks; [`CalcError::LevelOutOfRange`].
    pub fn powers_gained_at(
        &self,
        class: ClassId,
        class_level: u32,
    ) -> Result<Option<i32>, CalcError> {
        let row = self.class(class)?;
        let Some(column) = &row.spell_gain_table else {
            return Ok(None);
        };
        if !self.power_gain.has_column(column) {
            return Err(CalcError::NotLoaded {
                class: class.0,
                what: format!("{}.{column}", names::POWER_GAIN),
            });
        }
        let index = (class_level as usize)
            .checked_sub(1)
            .filter(|i| *i < self.power_gain.rows())
            .ok_or_else(|| CalcError::LevelOutOfRange {
                table: names::POWER_GAIN.to_owned(),
                level: class_level,
                max: u32::try_from(self.power_gain.rows()).unwrap_or(u32::MAX),
            })?;
        Ok(self.power_gain.value(column, index))
    }

    /// The class defence bonus at a class level (`acbonus`, row `level`,
    /// column named by the class's `armorclasscolumn`). `Ok(None)` for a class
    /// without such a column or a blank cell. Row = level follows KotOR.js
    /// (single reference; still open).
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`];
    /// [`CalcError::LevelOutOfRange`].
    pub fn defense_bonus(
        &self,
        class: ClassId,
        class_level: u32,
    ) -> Result<Option<i32>, CalcError> {
        let row = self.class(class)?;
        let Some(column) = &row.armor_class_column else {
            return Ok(None);
        };
        if !self.ac_bonus.has_column(column) {
            return Err(CalcError::NotLoaded {
                class: class.0,
                what: format!("{}.{column}", names::AC_BONUS),
            });
        }
        let index = class_level as usize;
        if index >= self.ac_bonus.rows() {
            return Err(CalcError::LevelOutOfRange {
                table: names::AC_BONUS.to_owned(),
                level: class_level,
                max: u32::try_from(self.ac_bonus.rows().saturating_sub(1)).unwrap_or(u32::MAX),
            });
        }
        Ok(self.ac_bonus.value(column, index))
    }

    /// Experience needed to reach `level` (`exptable`).
    ///
    /// # Errors
    ///
    /// [`CalcError::NoExperienceTable`] when the table is empty;
    /// [`CalcError::LevelOutOfRange`] when it has no row for the level.
    pub fn xp_for_level(&self, level: u32) -> Result<i64, CalcError> {
        if self.exp.entries().is_empty() {
            return Err(CalcError::NoExperienceTable);
        }
        self.exp
            .xp_for_level(level)
            .ok_or_else(|| CalcError::LevelOutOfRange {
                table: names::EXP.to_owned(),
                level,
                max: self.exp.last_level(),
            })
    }

    /// The level reached with `xp` experience: the highest level, up to
    /// [`RulesTables::level_cap`], whose threshold is at most `xp`; never below
    /// 1.
    ///
    /// # Errors
    ///
    /// [`CalcError::NoExperienceTable`].
    pub fn level_for_xp(&self, xp: i64) -> Result<u32, CalcError> {
        if self.exp.entries().is_empty() {
            return Err(CalcError::NoExperienceTable);
        }
        let cap = match self.level_cap() {
            0 => self.exp.last_level(),
            c => c,
        };
        Ok(self.exp.level_for_xp(xp, cap).unwrap_or(1))
    }

    /// The experience for killing a creature (ADR-0026
    /// amendment 5): the `xptable` cell at the row of the level that
    /// `experience` (the killer's total) reaches in `exptable` and the
    /// column of the creature's challenge rating, `challenge_centi` being
    /// the rating in hundredths (`ChallengeRating` 0.5 is 50). The column is
    /// the rating rounded down, so a rating below 1 uses the column of rating
    /// 0. `None` for a negative rating, a missing table or a
    /// blank cell.
    #[must_use]
    pub fn kill_experience(&self, experience: i64, challenge_centi: i32) -> Option<i32> {
        // A rating of 0 or below 1 (0.25, 0.5) pays at the column of rating 0; only a negative rating pays nothing.
        if challenge_centi < 0 {
            return None;
        }
        let level = self.level_for_xp(experience).ok()?;
        let column = u32::try_from(challenge_centi / 100).unwrap_or(0);
        self.xp_awards.award_clamped(level, column)
    }

    /// The `baseitems` row of an id.
    #[must_use]
    pub fn base_item(&self, id: BaseItemId) -> Option<&BaseItemRow> {
        self.base_items.get(id)
    }

    /// The feats a base item requires (its proficiency feats).
    #[must_use]
    pub fn proficiency_feats(&self, id: BaseItemId) -> Option<&[FeatId]> {
        self.base_items.get(id).map(|r| r.required_feats.as_slice())
    }
}

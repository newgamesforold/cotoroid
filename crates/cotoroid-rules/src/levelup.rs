// SPDX-License-Identifier: GPL-3.0-or-later

//! Level-up calculations (ADR-0026 amendment 1, `specs/creature.md`
//! section 8): what one more level in a class gives, which picks are
//! allowed, and the automatic policy that spends picks when nobody chooses.
//!
//! Everything is a pure function of the loaded tables and the numbers the
//! caller passes (the class levels, the held feats, the skill ranks); the
//! crate keeps no creature. Integer arithmetic only. The meaning of a row is
//! the table's (AGENTS.md rule 7); the few table conventions this module
//! reads beyond `calc.rs` are named constants with the evidence in
//! `specs/creature.md`:
//!
//! * a feat is selectable in a **regular** pick when its `<code>_list` is 0
//!   or 1 and in a **bonus** pick when it is 1 or 2 ([`FEAT_LIST_REGULAR`],
//!   [`FEAT_LIST_BONUS`]);
//! * a spell is a Force power when its `usertype` is
//!   [`FORCE_POWER_USER_TYPE`], is learnable from the character
//!   level in the column of `spells` that the class label ends with (a
//!   negative one: never), and needs every power of its `prerequisites` chain (joined
//!   by `_`, and the prerequisites of those in turn) known (the `masterspell` column is unused);
//! * a Force power whose `range` cell is blank is a **conversation power**
//!   (it has no target: the persuasion powers that conversations check),
//!   learnable by the player character only, since only the player speaks
//!   in a conversation.
//!
//! The automatic policy ([`RulesTables::auto_skill_picks`],
//! [`RulesTables::auto_feat_picks`], [`RulesTables::auto_power_picks`]) is
//! deterministic and documented; it is not a claim about the original's
//! recommended picks (the `_recom` and `_reco` columns are not read).

use std::collections::BTreeMap;

use crate::calc::{FeatSlots, hit_points_from_dice, max_skill_rank, skill_rank_cost};
use crate::error::CalcError;
use crate::ids::{ClassId, ClassLevel, FeatId, SkillId, SpellId};
use crate::load::RulesTables;
use crate::tables::classes::Saves;

/// `feat` `<code>_list` values a regular feat pick may take.
pub const FEAT_LIST_REGULAR: [i32; 2] = [0, 1];
/// `feat` `<code>_list` values a bonus feat pick may take.
pub const FEAT_LIST_BONUS: [i32; 2] = [1, 2];
/// `spells` `usertype` of a Force power.
pub const FORCE_POWER_USER_TYPE: i32 = 1;
/// The `spells` column whose blank cell marks a conversation power.
pub const POWER_RANGE_COLUMN: &str = "range";

/// The number of character levels between ability-score points: a level that
/// is a multiple of it grants one point. **No table carries this**
/// (`exptable`, `classes`, `featgain` and `classpowergain` have no such
/// column in either reference install); the original grants the point in its
/// engine and the reference engine that models it (KotOR.js
/// `ModuleCreature.autoLevelUp`) tests the total class level against 4. It is
/// a named convention in one place, read only through
/// [`RulesTables::ability_points_at`], so a table or a measured difference
/// replaces it by changing that method alone.
pub const ABILITY_POINT_INTERVAL: u32 = 4;

/// What one more level in a class gives (the table-driven part of a
/// level-up; the picks are separate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelGain {
    /// The class the level is taken in.
    pub class: ClassId,
    /// The levels in that class after this one.
    pub class_level: u32,
    /// The total level after this one.
    pub character_level: u32,
    /// The hit die plus the Constitution modifier, **without** a floor
    /// (the caller decides what to do with a value below 1).
    pub hit_points: i32,
    /// The Force die of the class (0 for a class without one).
    pub force_points: i32,
    /// The change of the base attack bonus.
    pub attack_bonus: i32,
    /// The change of the three base saves.
    pub saves: Saves,
    /// Feats the class grants automatically at exactly this class level,
    /// in feat-table order.
    pub granted_feats: Vec<FeatId>,
    /// Feat picks the class grants at this class level.
    pub feat_slots: FeatSlots,
    /// Skill points: `max(1, floor((skillpointbase + Intelligence modifier) / 2))`; for the first character level (a creature with no
    /// levels; ADR-0044) `max(1, skillpointbase / 2 + Intelligence modifier)`
    /// times 4. KotOR II does not halve
    /// ([`RulesTables::skill_points_for_level`]).
    pub skill_points: i32,
    /// Force power picks (`classpowergain`; 0 for a class without a column).
    pub power_picks: i32,
}

/// The state of a creature the pick checks read.
#[derive(Debug, Clone, Copy)]
pub struct PickState<'a> {
    /// The total level the creature will have after this level.
    pub character_level: u32,
    /// Held feats (`feat` rows), including the grants of this level.
    pub feats: &'a [i32],
    /// Skill ranks by skill row.
    pub ranks: &'a [i32],
    /// Known Force powers (`spells` rows).
    pub powers: &'a [i32],
    /// Whether the creature is the player character, the only one who may
    /// learn a conversation power ([`RulesTables::is_conversation_power`]).
    pub player: bool,
}

/// What a creature holds that decides which skills are class skills for it
/// when it advances a class.
#[derive(Debug, Clone, Copy, Default)]
pub struct Held<'a> {
    /// The classes it holds, the advanced one with them or not.
    pub classes: &'a [ClassId],
    /// The feats it held before the level (`feat` rows): a feat taken at a
    /// level does not yet count for that level's skills.
    pub feats: &'a [i32],
}

/// Why a pick is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickError {
    /// The skill row does not exist, the class cannot train it, or the rank
    /// would pass the cap.
    BadSkill,
    /// The skill picks cost more than the points available.
    NotEnoughSkillPoints,
    /// The feat is not selectable, is held, or its prerequisites are unmet,
    /// or there is no pick left.
    BadFeat,
    /// The power is not learnable now, is known, or there is no pick left.
    BadPower,
    /// An ability pick names an ability outside 0 to 5, or spends more
    /// points than the level grants.
    BadAbility,
}

/// Why a feat cannot be picked ([`RulesTables::feat_pick_refusal`]), with
/// what it needs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum FeatRefusal {
    /// No such row of `feat`.
    UnknownFeat,
    /// A placeholder row (blank label).
    Placeholder,
    /// Already held (granted or picked).
    Held,
    /// Not on the class's list for this kind of pick (`<code>_list`).
    NotOnList,
    /// Needs this character level (`mincharlevel`).
    NeedsLevel(i64),
    /// Needs this feat (`prereqfeat1`, `prereqfeat2`).
    NeedsFeat(FeatId),
    /// Needs one of these feats (`orreqfeat0..4`).
    NeedsOneOf(Vec<FeatId>),
    /// Needs a rank in this skill (`reqskill`).
    NeedsSkill(SkillId),
    /// Needs this ability score (`minstr` to `mincha`; ability 0 to 5).
    NeedsAbility {
        /// The ability, 0 (strength) to 5 (charisma).
        ability: u8,
        /// The score it needs.
        minimum: i32,
    },
    /// Needs this base attack bonus (`minattackbonus`).
    NeedsAttackBonus(i32),
}

/// The numbers of the build that a feat's ability and attack requirements
/// read; [`PickState`] carries the level, feats and ranks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildStats {
    /// Base ability scores in script order, strength to charisma.
    pub abilities: [i32; 6],
    /// The base attack bonus the creature will have after this level.
    pub attack_bonus: i32,
}

/// What a greyed feat still needs: the requirements that
/// grey a feat out, as opposed to the missing predecessor that hides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum FeatGap {
    /// Needs this character level (`mincharlevel`).
    Level(i64),
    /// Needs this ability score (`minstr` to `mincha`; ability 0 to 5).
    Ability {
        /// The ability, 0 (strength) to 5 (charisma).
        ability: u8,
        /// The score it needs.
        minimum: i32,
    },
    /// Needs this base attack bonus (`minattackbonus`).
    AttackBonus(i32),
    /// Needs a rank in this skill (`reqskill`).
    Skill(SkillId),
}

/// How the level-up screen shows a feat for one kind of pick
/// ([`RulesTables::feat_standing`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum FeatStanding {
    /// Not listed: not on the class's list for this pick, already held, a
    /// placeholder row, or its predecessor feat is not held.
    Hidden,
    /// Listed but greyed out; it cannot be picked.
    Greyed(FeatGap),
    /// Listed and pickable.
    Selectable,
}

/// The `feat` columns of the ability requirements, in script order.
const FEAT_ABILITY_COLUMNS: [&str; 6] =
    ["minstr", "mindex", "mincon", "minint", "minwis", "mincha"];
/// The `feat` column of the base attack bonus requirement.
const FEAT_ATTACK_COLUMN: &str = "minattackbonus";

fn rank_of(ranks: &[i32], skill: SkillId) -> i32 {
    ranks.get(skill.index()).copied().unwrap_or(0)
}

impl RulesTables {
    /// What one more level in `class` gives a creature that holds `levels`,
    /// with the base `con_modifier` and `int_modifier`.
    ///
    /// # Errors
    ///
    /// [`CalcError::UnknownClass`]; [`CalcError::NotLoaded`] or
    /// [`CalcError::LevelOutOfRange`] when the class's attack or saving
    /// throw table does not reach the new level. A feat gain table or a
    /// power gain column that is missing counts as no picks, not an error.
    pub fn level_gain(
        &self,
        levels: &[ClassLevel],
        class: ClassId,
        con_modifier: i32,
        int_modifier: i32,
    ) -> Result<LevelGain, CalcError> {
        let row = self.class(class)?;
        let held: u32 = levels
            .iter()
            .filter(|e| e.class == class)
            .fold(0u32, |s, e| s.saturating_add(e.levels));
        let class_level = held.saturating_add(1);
        let mut after: Vec<ClassLevel> = levels.to_vec();
        match after.iter_mut().find(|e| e.class == class) {
            Some(e) => e.levels = e.levels.saturating_add(1),
            None => after.push(ClassLevel::new(class, 1)),
        }
        let bab_before = self.base_attack_bonus(levels)?;
        let bab_after = self.base_attack_bonus(&after)?;
        let saves_before = self.saving_throws(levels)?;
        let saves_after = self.saving_throws(&after)?;
        Ok(LevelGain {
            class,
            class_level,
            character_level: Self::total_level(&after),
            hit_points: hit_points_from_dice(&[(row.hit_die, 1)], con_modifier),
            force_points: row.force_die.max(0),
            attack_bonus: bab_after.saturating_sub(bab_before),
            saves: Saves {
                fortitude: saves_after.fortitude.saturating_sub(saves_before.fortitude),
                reflex: saves_after.reflex.saturating_sub(saves_before.reflex),
                will: saves_after.will.saturating_sub(saves_before.will),
            },
            granted_feats: self.feats_granted_at(class, class_level)?,
            feat_slots: self.feat_slots_at(class, class_level).unwrap_or_default(),
            // A creature with no levels takes its first character level:
            // four times the points (character creation, ADR-0044).
            skill_points: self.skill_points_for_level(
                class,
                int_modifier,
                Self::total_level(levels) == 0,
            )?,
            power_picks: self
                .powers_gained_at(class, class_level)
                .ok()
                .flatten()
                .unwrap_or(0)
                .max(0),
        })
    }

    // ---- skills ---------------------------------------------------------------

    /// Whether `class` can train `skill`: it is a class skill, or the skill
    /// is usable by every class (`allclassescanuse`).
    #[must_use]
    pub fn skill_trainable(&self, class: ClassId, skill: SkillId) -> bool {
        self.skill_trainable_held(class, Held::default(), skill)
    }

    fn skill_trainable_held(&self, class: ClassId, held: Held<'_>, skill: SkillId) -> bool {
        let Some(row) = self.skills.get(skill) else {
            return false;
        };
        self.costs_as_class_skill(class, held, skill) || row.all_classes_can_use
    }

    /// Whether a rank of `skill` costs one point when a creature holding
    /// `held` advances `class`: a class skill of `class`, or in KotOR II one
    /// of any class held or of a feat that makes it a class skill
    /// (`GameTraits::class_skills_of_any_class`, `class_skill_feats`;
    /// ADR-0026 amendment 53).
    #[must_use]
    pub fn costs_as_class_skill(&self, class: ClassId, held: Held<'_>, skill: SkillId) -> bool {
        let traits = self.traits_or_default();
        self.is_class_skill(class, skill).unwrap_or(false)
            || (traits.class_skills_of_any_class && self.class_skill_of_any(held.classes, skill))
            || traits
                .class_skill_feats
                .iter()
                .any(|(feat, s)| i64::from(*s) == i64::from(skill.0) && held.feats.contains(feat))
    }

    fn class_skill_of_any(&self, classes: &[ClassId], skill: SkillId) -> bool {
        classes
            .iter()
            .any(|c| self.is_class_skill(*c, skill).unwrap_or(false))
    }

    /// The point cost and the rank cap of `skill` for `class` at
    /// `character_level`, for a creature that holds no other class; `None`
    /// for a skill the class cannot train. See [`Self::skill_terms_held`].
    #[must_use]
    pub fn skill_terms(
        &self,
        class: ClassId,
        skill: SkillId,
        character_level: u32,
    ) -> Option<(i32, i32)> {
        self.skill_terms_held(class, Held::default(), skill, character_level)
    }

    /// The point cost and the rank cap of `skill` when the creature advances
    /// `class` and holds `held`: the **cost**
    /// follows the class being advanced (1 for its class skill, else 2; KotOR
    /// II reads more, [`Self::costs_as_class_skill`]); the
    /// **cap** is `level + 3` when the skill costs 1 or is a class skill of
    /// any class in `held`, else half of it. `None` for a skill `class`
    /// cannot train. The one place the cost and the cap of a pick come from.
    #[must_use]
    pub fn skill_terms_held(
        &self,
        class: ClassId,
        held: Held<'_>,
        skill: SkillId,
        character_level: u32,
    ) -> Option<(i32, i32)> {
        if !self.skill_trainable_held(class, held, skill) {
            return None;
        }
        let is_class = self.costs_as_class_skill(class, held, skill);
        let class_skill_anywhere = is_class || self.class_skill_of_any(held.classes, skill);
        let cost = i32::try_from(skill_rank_cost(is_class)).unwrap_or(2);
        let cap = i32::try_from(max_skill_rank(class_skill_anywhere, character_level))
            .unwrap_or(i32::MAX);
        Some((cost, cap))
    }

    /// Checks skill picks `(skill, ranks)` against `points` available and
    /// returns the points they cost.
    ///
    /// # Errors
    ///
    /// [`PickError::BadSkill`] for an unknown or untrainable skill or a rank
    /// past the cap; [`PickError::NotEnoughSkillPoints`] when the cost is
    /// more than `points`.
    pub fn check_skill_picks(
        &self,
        class: ClassId,
        character_level: u32,
        ranks: &[i32],
        picks: &[(SkillId, u32)],
        points: i32,
    ) -> Result<i32, PickError> {
        self.check_skill_picks_held(
            class,
            Held::default(),
            character_level,
            ranks,
            picks,
            points,
        )
    }

    /// As [`Self::check_skill_picks`] for a creature that holds `held`
    /// besides `class` (the cap of [`Self::skill_terms_held`]).
    ///
    /// # Errors
    ///
    /// As [`Self::check_skill_picks`].
    pub fn check_skill_picks_held(
        &self,
        class: ClassId,
        held: Held<'_>,
        character_level: u32,
        ranks: &[i32],
        picks: &[(SkillId, u32)],
        points: i32,
    ) -> Result<i32, PickError> {
        let mut bought: BTreeMap<SkillId, i32> = BTreeMap::new();
        let mut cost_total: i64 = 0;
        for (skill, n) in picks {
            let (cost, cap) = self
                .skill_terms_held(class, held, *skill, character_level)
                .ok_or(PickError::BadSkill)?;
            let n = i32::try_from(*n).map_err(|_| PickError::BadSkill)?;
            let total = bought.entry(*skill).or_insert(0);
            *total = total.saturating_add(n);
            if rank_of(ranks, *skill).saturating_add(*total) > cap {
                return Err(PickError::BadSkill);
            }
            cost_total += i64::from(cost) * i64::from(n);
        }
        if cost_total > i64::from(points) {
            return Err(PickError::NotEnoughSkillPoints);
        }
        Ok(i32::try_from(cost_total).unwrap_or(i32::MAX))
    }

    /// The automatic skill policy: spend `points` one rank at a time, in
    /// passes over the class skills in table order (then, when no class
    /// skill can take another rank, over the other trainable skills in table
    /// order), each pass giving a skill at most one rank, until nothing can
    /// be bought. Skills are returned in table order with their totals.
    #[must_use]
    pub fn auto_skill_picks(
        &self,
        class: ClassId,
        character_level: u32,
        ranks: &[i32],
        points: i32,
    ) -> Vec<(SkillId, u32)> {
        self.auto_skill_picks_held(class, Held::default(), character_level, ranks, points)
    }

    /// As [`Self::auto_skill_picks`] for a creature that holds `held`
    /// besides `class` (the cap of [`Self::skill_terms_held`]).
    #[must_use]
    pub fn auto_skill_picks_held(
        &self,
        class: ClassId,
        held: Held<'_>,
        character_level: u32,
        ranks: &[i32],
        points: i32,
    ) -> Vec<(SkillId, u32)> {
        let mut left = points;
        let mut bought: BTreeMap<SkillId, u32> = BTreeMap::new();
        let stages: [bool; 2] = [true, false];
        for class_only in stages {
            loop {
                let mut any = false;
                for skill in self.skills.iter() {
                    let is_class = self.costs_as_class_skill(class, held, skill.id);
                    if is_class != class_only {
                        continue;
                    }
                    let Some((cost, cap)) =
                        self.skill_terms_held(class, held, skill.id, character_level)
                    else {
                        continue;
                    };
                    let have = rank_of(ranks, skill.id).saturating_add(
                        i32::try_from(*bought.get(&skill.id).unwrap_or(&0)).unwrap_or(0),
                    );
                    if cost <= left && have < cap {
                        left -= cost;
                        *bought.entry(skill.id).or_insert(0) += 1;
                        any = true;
                    }
                }
                if !any {
                    break;
                }
            }
        }
        bought.into_iter().collect()
    }

    // ---- feats ----------------------------------------------------------------

    /// Whether `feat` may be taken in a regular (`bonus` false) or bonus
    /// pick of `class` (the `<code>_list` values of [`FEAT_LIST_REGULAR`]
    /// and [`FEAT_LIST_BONUS`]).
    #[must_use]
    pub fn feat_selectable(&self, class: ClassId, feat: FeatId, bonus: bool) -> bool {
        let Ok(row) = self.class(class) else {
            return false;
        };
        let Some(entry) = self
            .feats
            .get(feat)
            .and_then(|f| f.class_entries.get(&row.feats_table))
        else {
            return false;
        };
        let wanted = if bonus {
            FEAT_LIST_BONUS
        } else {
            FEAT_LIST_REGULAR
        };
        entry.list.is_some_and(|l| wanted.contains(&l))
    }

    /// Whether the prerequisites of `feat` hold: the minimum character
    /// level, both prerequisite feats, one of the "or" feats when any is
    /// listed, and at least one rank in the required skill. A feat with a
    /// blank label (a placeholder row) is never allowed.
    #[must_use]
    pub fn feat_prerequisites_met(&self, feat: FeatId, state: &PickState<'_>) -> bool {
        let Some(row) = self.feats.get(feat) else {
            return false;
        };
        if row.label.is_none() {
            return false;
        }
        let holds = |f: FeatId| state.feats.contains(&i32::try_from(f.0).unwrap_or(-1));
        if row
            .min_char_level
            .is_some_and(|m| i64::from(m) > i64::from(state.character_level))
        {
            return false;
        }
        if row.prereq_feat1.is_some_and(|f| !holds(f))
            || row.prereq_feat2.is_some_and(|f| !holds(f))
        {
            return false;
        }
        if !row.or_required_feats.is_empty() && !row.or_required_feats.iter().any(|f| holds(*f)) {
            return false;
        }
        if row
            .required_skill
            .is_some_and(|s| rank_of(state.ranks, s) < 1)
        {
            return false;
        }
        true
    }

    /// Why `feat` cannot be taken in a regular (`bonus` false) or bonus pick
    /// of `class` at `state`, the first reason in check order; `None` when
    /// it can. The explained form of [`Self::check_feat_pick`] (character
    /// creation shows the reason beside a greyed feat, ADR-0044): `None`
    /// exactly when that check passes.
    #[must_use]
    pub fn feat_pick_refusal(
        &self,
        class: ClassId,
        feat: FeatId,
        bonus: bool,
        state: &PickState<'_>,
    ) -> Option<FeatRefusal> {
        let Some(row) = self.feats.get(feat) else {
            return Some(FeatRefusal::UnknownFeat);
        };
        if row.label.is_none() {
            return Some(FeatRefusal::Placeholder);
        }
        let holds = |f: FeatId| state.feats.contains(&i32::try_from(f.0).unwrap_or(-1));
        if holds(feat) {
            return Some(FeatRefusal::Held);
        }
        if !self.feat_selectable(class, feat, bonus) {
            return Some(FeatRefusal::NotOnList);
        }
        if let Some(m) = row.min_char_level
            && i64::from(m) > i64::from(state.character_level)
        {
            return Some(FeatRefusal::NeedsLevel(i64::from(m)));
        }
        for f in [row.prereq_feat1, row.prereq_feat2].into_iter().flatten() {
            if !holds(f) {
                return Some(FeatRefusal::NeedsFeat(f));
            }
        }
        if !row.or_required_feats.is_empty() && !row.or_required_feats.iter().any(|f| holds(*f)) {
            return Some(FeatRefusal::NeedsOneOf(row.or_required_feats.clone()));
        }
        if let Some(s) = row.required_skill
            && rank_of(state.ranks, s) < 1
        {
            return Some(FeatRefusal::NeedsSkill(s));
        }
        None
    }

    /// [`Self::feat_pick_refusal`] plus the ability and attack requirements
    /// of [`Self::feat_standing`]: `None` exactly when
    /// [`Self::check_feat_pick_stats`] passes.
    #[must_use]
    pub fn feat_pick_refusal_stats(
        &self,
        class: ClassId,
        feat: FeatId,
        bonus: bool,
        state: &PickState<'_>,
        stats: &BuildStats,
    ) -> Option<FeatRefusal> {
        if let Some(r) = self.feat_pick_refusal(class, feat, bonus, state) {
            return Some(r);
        }
        match self.feat_standing(class, feat, bonus, state, stats) {
            FeatStanding::Greyed(FeatGap::Ability { ability, minimum }) => {
                Some(FeatRefusal::NeedsAbility { ability, minimum })
            }
            FeatStanding::Greyed(FeatGap::AttackBonus(n)) => Some(FeatRefusal::NeedsAttackBonus(n)),
            _ => None,
        }
    }

    /// Checks one feat pick for `class`.
    ///
    /// # Errors
    ///
    /// [`PickError::BadFeat`].
    pub fn check_feat_pick(
        &self,
        class: ClassId,
        feat: FeatId,
        bonus: bool,
        state: &PickState<'_>,
    ) -> Result<(), PickError> {
        let held = state.feats.contains(&i32::try_from(feat.0).unwrap_or(-1));
        if !held
            && self.feat_selectable(class, feat, bonus)
            && self.feat_prerequisites_met(feat, state)
        {
            Ok(())
        } else {
            Err(PickError::BadFeat)
        }
    }

    /// How `feat` shows in a regular (`bonus` false) or bonus pick of `class`: hidden when it is not on the list for the pick,
    /// held, a placeholder, or a predecessor feat (`prereqfeat1`,
    /// `prereqfeat2`, or none of the `orreqfeat` feats) is not held; greyed,
    /// with the first gap, when the character level, an ability score
    /// (`minstr` to `mincha`), the base attack bonus (`minattackbonus`) or
    /// the required skill rank is short; else selectable. A column the table
    /// does not have asks for nothing.
    #[must_use]
    pub fn feat_standing(
        &self,
        class: ClassId,
        feat: FeatId,
        bonus: bool,
        state: &PickState<'_>,
        stats: &BuildStats,
    ) -> FeatStanding {
        let Some(row) = self.feats.get(feat) else {
            return FeatStanding::Hidden;
        };
        let holds = |f: FeatId| state.feats.contains(&i32::try_from(f.0).unwrap_or(-1));
        if row.label.is_none() || holds(feat) || !self.feat_selectable(class, feat, bonus) {
            return FeatStanding::Hidden;
        }
        if [row.prereq_feat1, row.prereq_feat2]
            .into_iter()
            .flatten()
            .any(|f| !holds(f))
            || (!row.or_required_feats.is_empty()
                && !row.or_required_feats.iter().any(|f| holds(*f)))
        {
            return FeatStanding::Hidden;
        }
        if let Some(m) = row.min_char_level
            && i64::from(m) > i64::from(state.character_level)
        {
            return FeatStanding::Greyed(FeatGap::Level(i64::from(m)));
        }
        let cell = |column: &str| {
            row.extra
                .get(column)
                .and_then(|c| c.as_deref())
                .and_then(crate::cell::parse_int)
                .and_then(|v| i32::try_from(v).ok())
        };
        for (i, column) in FEAT_ABILITY_COLUMNS.iter().enumerate() {
            if let Some(minimum) = cell(column)
                && minimum > stats.abilities.get(i).copied().unwrap_or(0)
            {
                return FeatStanding::Greyed(FeatGap::Ability {
                    ability: u8::try_from(i).unwrap_or(0),
                    minimum,
                });
            }
        }
        if let Some(minimum) = cell(FEAT_ATTACK_COLUMN)
            && minimum > stats.attack_bonus
        {
            return FeatStanding::Greyed(FeatGap::AttackBonus(minimum));
        }
        if let Some(s) = row.required_skill
            && rank_of(state.ranks, s) < 1
        {
            return FeatStanding::Greyed(FeatGap::Skill(s));
        }
        FeatStanding::Selectable
    }

    /// Checks one feat pick as the level-up screen allows it
    /// ([`Self::feat_standing`] is selectable): [`Self::check_feat_pick`]
    /// plus the ability and attack requirements.
    ///
    /// # Errors
    ///
    /// [`PickError::BadFeat`].
    pub fn check_feat_pick_stats(
        &self,
        class: ClassId,
        feat: FeatId,
        bonus: bool,
        state: &PickState<'_>,
        stats: &BuildStats,
    ) -> Result<(), PickError> {
        if self.feat_standing(class, feat, bonus, state, stats) == FeatStanding::Selectable {
            Ok(())
        } else {
            Err(PickError::BadFeat)
        }
    }

    /// Whether feat picks of this level are still unspent although a legal
    /// feat remains to take (every pick must be spent before
    /// the level is committed and nothing carries over, unless no legal feat
    /// is left). `left` is the regular and bonus picks not yet spent; a kind
    /// with a pick left counts when any feat is selectable for it.
    #[must_use]
    pub fn feat_picks_unspent(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        left: [i32; 2],
    ) -> bool {
        self.feat_picks_unspent_after(class, state, stats, left, &[])
    }

    /// [`Self::feat_picks_unspent`] for a level whose picks `taken` were
    /// already made: the state is the one before the level (so a taken feat opens nothing), and a taken feat is not left to take.
    #[must_use]
    pub fn feat_picks_unspent_after(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        left: [i32; 2],
        taken: &[i32],
    ) -> bool {
        [(0usize, false), (1usize, true)]
            .into_iter()
            .any(|(kind, bonus)| {
                left[kind] > 0
                    && self.feats.iter().any(|f| {
                        !taken.contains(&i32::try_from(f.id.0).unwrap_or(-1))
                            && self.feat_standing(class, f.id, bonus, state, stats)
                                == FeatStanding::Selectable
                    })
            })
    }

    /// The automatic feat policy of [`Self::auto_feat_picks`] with the
    /// ability and attack requirements of [`Self::check_feat_pick_stats`].
    #[must_use]
    pub fn auto_feat_picks_stats(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        self.auto_feat_picks_stats_in(class, state, stats, slots, true)
    }

    /// [`Self::auto_feat_picks_stats`] for a level-up: the
    /// requirements read `state`, the values before the level, so a feat
    /// picked in the level opens no later pick of it.
    #[must_use]
    pub fn auto_feat_picks_stats_level(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        self.auto_feat_picks_stats_in(class, state, stats, slots, false)
    }

    fn auto_feat_picks_stats_in(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
        chain: bool,
    ) -> Vec<(FeatId, bool)> {
        let mut held: Vec<i32> = state.feats.to_vec();
        let mut out: Vec<(FeatId, bool)> = Vec::new();
        for (count, bonus) in [(slots.regular, false), (slots.bonus, true)] {
            for _ in 0..count.max(0) {
                let now = if chain {
                    PickState {
                        feats: &held,
                        ..*state
                    }
                } else {
                    *state
                };
                let found = self
                    .feats
                    .iter()
                    .find(|f| {
                        (chain || !out.iter().any(|(p, _)| *p == f.id))
                            && self
                                .check_feat_pick_stats(class, f.id, bonus, &now, stats)
                                .is_ok()
                    })
                    .map(|f| f.id);
                let Some(feat) = found else {
                    break;
                };
                held.push(i32::try_from(feat.0).unwrap_or(-1));
                out.push((feat, bonus));
            }
        }
        out
    }

    /// The automatic feat policy: for each of `regular` regular picks and
    /// then `bonus` bonus picks, the first feat in table order that is
    /// selectable, not held and has its prerequisites met (a feat picked
    /// earlier counts as held for the later ones). Each feat comes with
    /// whether it took a bonus pick. Fewer feats are returned when the table
    /// runs out.
    #[must_use]
    pub fn auto_feat_picks(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        let mut held: Vec<i32> = state.feats.to_vec();
        let mut out = Vec::new();
        let kinds = [(slots.regular, false), (slots.bonus, true)];
        for (count, bonus) in kinds {
            for _ in 0..count.max(0) {
                let now = PickState {
                    feats: &held,
                    ..*state
                };
                let found = self
                    .feats
                    .iter()
                    .find(|f| self.check_feat_pick(class, f.id, bonus, &now).is_ok())
                    .map(|f| f.id);
                let Some(feat) = found else {
                    break;
                };
                held.push(i32::try_from(feat.0).unwrap_or(-1));
                out.push((feat, bonus));
            }
        }
        out
    }

    // ---- ability scores -------------------------------------------------------

    /// The ability-score points the level that brings a creature to
    /// `character_level` grants: one when the level is a multiple of
    /// [`ABILITY_POINT_INTERVAL`], else none.
    #[must_use]
    pub fn ability_points_at(&self, character_level: u32) -> i32 {
        i32::from(character_level > 0 && character_level.is_multiple_of(ABILITY_POINT_INTERVAL))
    }

    /// Checks ability picks `(ability, points)` against the `points`
    /// available and returns the points they spend.
    ///
    /// # Errors
    ///
    /// [`PickError::BadAbility`] for an ability outside 0 to 5 or more points
    /// than are available.
    pub fn check_ability_picks(&self, points: i32, picks: &[(u8, u32)]) -> Result<i32, PickError> {
        let mut spent: u64 = 0;
        for (ability, n) in picks {
            if *ability > 5 {
                return Err(PickError::BadAbility);
            }
            spent = spent.saturating_add(u64::from(*n));
        }
        if spent > u64::try_from(points.max(0)).unwrap_or(0) {
            return Err(PickError::BadAbility);
        }
        Ok(i32::try_from(spent).unwrap_or(i32::MAX))
    }

    /// Whether the ability point of a level is left unspent: `points`
    /// available and the `picks` made spend fewer (the
    /// point cannot be left unspent).
    #[must_use]
    pub fn ability_point_unspent(&self, points: i32, picks: &[(u8, u32)]) -> bool {
        let spent = picks
            .iter()
            .fold(0u64, |s, (_, n)| s.saturating_add(u64::from(*n)));
        u64::try_from(points.max(0)).unwrap_or(0) > spent
    }

    /// The automatic ability policy: every point left goes to the class's
    /// primary ability (`primaryabil`); nothing when the class names none.
    #[must_use]
    pub fn auto_ability_picks(&self, class: ClassId, points: i32) -> Vec<(u8, u32)> {
        let Some(ability) = self.class(class).ok().and_then(|c| c.primary_ability) else {
            return Vec::new();
        };
        match u32::try_from(points) {
            Ok(n) if n > 0 => vec![(ability.index(), n)],
            _ => Vec::new(),
        }
    }

    // ---- Force powers -----------------------------------------------------------

    /// The column of `spells` that holds the character level at which
    /// `class` can learn each power: the column (a non-empty name of at
    /// least four letters) that the lowercase class label ends with. `None` when no column matches (no level gate).
    fn power_level_column(&self, class: ClassId) -> Option<String> {
        let label = self.class(class).ok()?.label.to_ascii_lowercase();
        let first = self.spells.iter().next()?;
        // A class the game names a column for, when the
        // table has it.
        if let Some(traits) = self.game_traits()
            && let Some((_, name)) = traits
                .power_level_columns
                .iter()
                .find(|(row, _)| u32::try_from(*row).is_ok_and(|r| r == class.0))
            && first.extra.contains_key(*name)
        {
            return Some((*name).to_owned());
        }
        first
            .extra
            .keys()
            .find(|k| k.len() >= 4 && label.ends_with(k.as_str()))
            .cloned()
    }

    /// Whether a `spells` row with this `usertype` is a Force power a level-up
    /// offers: [`FORCE_POWER_USER_TYPE`], and the game's other types
    /// (KotOR II: 5).
    #[must_use]
    pub fn is_force_power_user_type(&self, user_type: Option<i32>) -> bool {
        let Some(user_type) = user_type else {
            return false;
        };
        match self.game_traits() {
            Some(traits) => traits.force_power_user_types.contains(&user_type),
            None => user_type == FORCE_POWER_USER_TYPE,
        }
    }

    /// Whether `spell` is a conversation power: a Force power
    /// whose `range` cell is blank, so it has no target to be cast at (the
    /// persuasion powers a conversation checks). A table without the column
    /// has none.
    #[must_use]
    pub fn is_conversation_power(&self, spell: SpellId) -> bool {
        self.spells.get(spell).is_some_and(|row| {
            self.is_force_power_user_type(row.user_type)
                && matches!(row.extra.get(POWER_RANGE_COLUMN), Some(None))
        })
    }

    /// Whether `class` can learn the power `spell` at `state` (a Force
    /// power, not known, at its level gate, with its prerequisites known;
    /// a conversation power only for the player character). A negative level
    /// means that the class cannot pick the power at any level: it comes from
    /// a class milestone, a script or a template, or not at all.
    #[must_use]
    pub fn power_learnable(&self, class: ClassId, spell: SpellId, state: &PickState<'_>) -> bool {
        let Some(row) = self.spells.get(spell) else {
            return false;
        };
        let known = |s: i32| state.powers.contains(&s);
        if !self.is_force_power_user_type(row.user_type)
            || known(i32::try_from(spell.0).unwrap_or(-1))
            || (!state.player && self.is_conversation_power(spell))
        {
            return false;
        }
        if let Some(column) = self.power_level_column(class)
            && let Some(Some(text)) = row.extra.get(&column)
            && let Some(level) = crate::cell::parse_int(text)
            && (level < 0 || level > i64::from(state.character_level))
        {
            return false;
        }
        // Every ancestor in the prerequisite chain must be known; `masterspell` is not read.
        self.power_ancestors(spell).iter().all(|a| known(*a))
    }

    /// The line `spell` belongs to and its tier in it, from the
    /// `prerequisites` chains only (ADR-0047 amendment 7): the line is the
    /// lowest-numbered power of the chain that names no prerequisite of its
    /// own (`spell` itself when it names none), and the tier is how many
    /// powers the chain holds below `spell` (0 for the first of a line).
    /// No row is named here.
    #[must_use]
    pub fn power_line(&self, spell: SpellId) -> (i32, u32) {
        let own = i32::try_from(spell.0).unwrap_or(-1);
        let ancestors = self.power_ancestors(spell);
        let names_none = |id: i32| -> bool {
            u32::try_from(id).map_or(true, |i| self.power_ancestors(SpellId(i)).is_empty())
        };
        let root = ancestors
            .iter()
            .copied()
            .find(|a| names_none(*a))
            .or_else(|| ancestors.first().copied())
            .unwrap_or(own);
        (root, u32::try_from(ancestors.len()).unwrap_or(u32::MAX))
    }

    /// The powers that the `prerequisites` column of `spell` names itself, for a screen that draws what leads to what. They are
    /// ascending, without `spell`.
    #[must_use]
    pub fn power_needs(&self, spell: SpellId) -> Vec<i32> {
        let own = i32::try_from(spell.0).unwrap_or(-1);
        let text = self
            .spells
            .get(spell)
            .and_then(|row| row.extra.get("prerequisites")?.as_deref());
        let mut needs: Vec<i32> = text
            .into_iter()
            .flat_map(|text| text.split('_'))
            .filter_map(|part| i32::try_from(crate::cell::parse_int(part.trim())?).ok())
            .filter(|need| *need >= 0 && *need != own)
            .collect();
        needs.sort_unstable();
        needs.dedup();
        needs
    }

    /// The character level at which `class` can learn `spell`, if the table names one.
    #[must_use]
    pub fn power_level(&self, class: ClassId, spell: SpellId) -> Option<i64> {
        let column = self.power_level_column(class)?;
        crate::cell::parse_int(self.spells.get(spell)?.extra.get(&column)?.as_deref()?)
    }

    /// The powers the `prerequisites` column of `spell` names, and those
    /// powers' own prerequisites, and so on (ascending, without `spell`
    /// itself; a cycle ends where it closes).
    fn power_ancestors(&self, spell: SpellId) -> Vec<i32> {
        let mut seen: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
        let mut open: Vec<i32> = vec![i32::try_from(spell.0).unwrap_or(-1)];
        let own = open[0];
        while let Some(id) = open.pop() {
            let Some(row) = u32::try_from(id)
                .ok()
                .and_then(|i| self.spells.get(SpellId(i)))
            else {
                continue;
            };
            let Some(Some(text)) = row.extra.get("prerequisites") else {
                continue;
            };
            for part in text.split('_') {
                if let Some(parent) = crate::cell::parse_int(part.trim())
                    .and_then(|v| i32::try_from(v).ok())
                    .filter(|v| *v >= 0 && *v != own)
                    && seen.insert(parent)
                {
                    open.push(parent);
                }
            }
        }
        seen.into_iter().collect()
    }

    /// The powers `class` can learn at `state`, in table order.
    #[must_use]
    pub fn power_candidates(&self, class: ClassId, state: &PickState<'_>) -> Vec<SpellId> {
        self.spells
            .iter()
            .filter(|s| self.power_learnable(class, s.id, state))
            .map(|s| s.id)
            .collect()
    }

    /// The automatic power policy: `picks` times, the first power in table
    /// order that is learnable (a power picked earlier counts as known for
    /// the later ones).
    #[must_use]
    pub fn auto_power_picks(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        picks: i32,
    ) -> Vec<SpellId> {
        let mut known: Vec<i32> = state.powers.to_vec();
        let mut out = Vec::new();
        for _ in 0..picks.max(0) {
            let now = PickState {
                powers: &known,
                ..*state
            };
            let Some(spell) = self.power_candidates(class, &now).into_iter().next() else {
                break;
            };
            known.push(i32::try_from(spell.0).unwrap_or(-1));
            out.push(spell);
        }
        out
    }
}

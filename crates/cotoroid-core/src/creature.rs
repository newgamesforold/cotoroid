// SPDX-License-Identifier: GPL-3.0-or-later

//! The creature sheet (ADR-0019, `specs/creature.md`): the statistics a
//! creature carries as core world state.
//!
//! One type, [`CreatureSheet`], is filled from every source:
//!
//! * a content template (UTC) and its GIT instance ([`CreatureSheet::from_utc`]);
//! * the player character built from a [`PlayerSpec`] and the profile's
//!   `classes.2da` ([`PlayerSpec::build`]);
//! * a class list read from an original save (`cotoroid-save`'s
//!   `ClassLevel` list maps field for field to [`ClassEntry`];
//!   [`CreatureSheet::from_class_list`]).
//!
//! The sheet holds **base** values only: the class list, the six base
//! ability scores, hit points, Force points, gender, race, subrace,
//! faction and appearance rows, and the plot and minimum-one-hit-point
//! flags. Values that depend on effects, feats or equipment come with the
//! Phase 3 rules and attach to the sheet as a separate layer (ADR-0019
//! decision 6); nothing here computes them.
//!
//! The core does not depend on `cotoroid-rules`. The few table reads the
//! sheet needs (the player class rows: hit die, Force die, default abilities)
//! are made at module load from the profile's `classes.2da`
//! ([`ClassTable`]), the way the dialogue and script tables are.
//!
//! Nothing here names a module, tag or resref of the game.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use cotoroid_formats::gff::Struct;
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityId;
use cotoroid_resources::{GameId, GameTraits};
use serde::{Deserialize, Serialize};

use crate::world::World;

/// The neutral good/evil value (`GetGoodEvilValue` runs from 0, evil, to 100,
/// good): the default of a sheet whose template does not say, and the point
/// `AdjustAlignment(ALIGNMENT_NEUTRAL)` shifts towards (ADR-0019 amendment 2).
pub const NEUTRAL_GOOD_EVIL: i32 = 50;

/// The highest good/evil value.
pub const MAX_GOOD_EVIL: i32 = 100;

fn is_zero_points(points: &i32) -> bool {
    *points == 0
}

fn is_neutral_alignment(v: &i32) -> bool {
    *v == NEUTRAL_GOOD_EVIL
}

/// The most classes a creature has: two (the 1.0.3
/// engine refuses a third; `GetClassByPosition` still answers positions 1 to 3).
pub const MAX_CLASSES: usize = 2;

/// Skill rows a player spec may name (the profile's `skills.2da` has 8).
pub const MAX_SKILL_ROWS: usize = 64;

/// The score of an ability a template does not give (the D20 baseline; a
/// tool default, counted in [`SheetReport::missing`]).
pub const DEFAULT_ABILITY_SCORE: i32 = 10;

/// The label of the `classes.2da` row that is the default player class of
/// KotOR I ([`GameTraits::default_player_class_label`] holds each game's;
/// [`ClassTable`] carries the one in play).
///
/// **Design decision:** the default player of a run
/// without `--pc-*` options is a female human scout. The row is found by
/// this label (ASCII case-insensitive), never by number, so a profile that
/// reorders the table still gives the scout. A tool default, not story
/// logic (ADR-0019 amendment 1). When no row has the label, the first player
/// class is used instead and `SheetReport::player_class_fallback` is set.
pub const DEFAULT_PLAYER_CLASS_LABEL: &str = "scout";

/// The gender of a player whose spec names none: `GENDER_FEMALE` of the
/// engine interface (row 1 of `gender.2da`). **Design decision.**
pub const DEFAULT_PLAYER_GENDER: i32 = 1;

/// The race of the player: `RACIAL_TYPE_HUMAN` of the engine interface (the
/// interface constants of both profiles were read when this was written).
/// **Design decision:** human.
pub const DEFAULT_PLAYER_RACE: i32 = 6;

/// The base ability score order of the engine interface (`ABILITY_*`).
pub const ABILITY_COUNT: i32 = 6;

/// A class and the levels held in it. The shape of `cotoroid-save`'s
/// `ClassLevel` (`Class`: the row of `classes.2da`; `ClassLevel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassEntry {
    /// The row in `classes.2da`.
    pub class: i32,
    /// The levels held (at least 1).
    pub level: i16,
}

/// The six base ability scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbilityScores {
    /// Strength (`ABILITY_STRENGTH`, 0).
    pub strength: i32,
    /// Dexterity (1).
    pub dexterity: i32,
    /// Constitution (2).
    pub constitution: i32,
    /// Intelligence (3).
    pub intelligence: i32,
    /// Wisdom (4).
    pub wisdom: i32,
    /// Charisma (5).
    pub charisma: i32,
}

impl Default for AbilityScores {
    fn default() -> Self {
        Self::uniform(DEFAULT_ABILITY_SCORE)
    }
}

impl AbilityScores {
    /// Six equal scores.
    #[must_use]
    pub const fn uniform(score: i32) -> Self {
        Self {
            strength: score,
            dexterity: score,
            constitution: score,
            intelligence: score,
            wisdom: score,
            charisma: score,
        }
    }

    /// The score of ability `index` (`ABILITY_*`: 0 to 5), `None` outside.
    #[must_use]
    pub const fn get(&self, index: i32) -> Option<i32> {
        Some(match index {
            0 => self.strength,
            1 => self.dexterity,
            2 => self.constitution,
            3 => self.intelligence,
            4 => self.wisdom,
            5 => self.charisma,
            _ => return None,
        })
    }

    /// The six scores in `ABILITY_*` order.
    #[must_use]
    pub const fn to_array(&self) -> [i32; 6] {
        [
            self.strength,
            self.dexterity,
            self.constitution,
            self.intelligence,
            self.wisdom,
            self.charisma,
        ]
    }

    /// The scores from `ABILITY_*` order.
    #[must_use]
    pub const fn from_array(a: [i32; 6]) -> Self {
        Self {
            strength: a[0],
            dexterity: a[1],
            constitution: a[2],
            intelligence: a[3],
            wisdom: a[4],
            charisma: a[5],
        }
    }

    /// The modifier of the Constitution score: `floor((score - 10) / 2)`,
    /// computed by `cotoroid-rules` (ADR-0022 decision 1 replaces the copy
    /// ADR-0019 decision 5 kept).
    #[must_use]
    pub fn constitution_modifier(&self) -> i32 {
        cotoroid_rules::ability_modifier(self.constitution)
    }
}

/// Where a sheet came from (saved with it).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
// The player variant holds its spec inline; a sheet is cloned, not moved
// about, and boxing it would change every match on the origin.
#[allow(clippy::large_enum_variant)]
pub enum SheetOrigin {
    /// A creature template and its GIT instance.
    #[default]
    Template,
    /// The player character, from this run parameter.
    Player(PlayerSpec),
    /// A class list read from an original save.
    Save,
}

/// The statistics of one creature (ADR-0019 decision 1). Base values only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CreatureSheet {
    /// Classes in position order (at most [`MAX_CLASSES`], one entry per
    /// class, every level at least 1).
    pub classes: Vec<ClassEntry>,
    /// The six base ability scores.
    pub abilities: AbilityScores,
    /// Current hit points.
    pub hit_points: i32,
    /// Maximum hit points.
    pub max_hit_points: i32,
    /// Current Force points.
    pub force_points: i32,
    /// Maximum Force points.
    pub max_force_points: i32,
    /// `Gender` (a row of `gender.2da`; `GENDER_*`).
    pub gender: i32,
    /// `Race` (a row of `racialtypes.2da`; `RACIAL_TYPE_*`).
    pub race: i32,
    /// `SubraceIndex` (`SUBRACE_*`).
    pub subrace: i32,
    /// `FactionID` (a row of `repute.2da`; `STANDARD_FACTION_*`).
    pub faction: i32,
    /// `Appearance_Type` (a row of `appearance.2da`).
    pub appearance: i32,
    /// A script gave the creature its appearance
    /// (`ChangeObjectAppearance`), so its body is the one of that row and not
    /// the one its template made. Left out of a save while false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub appearance_changed: bool,
    /// `Plot`: cannot be harmed.
    pub plot: bool,
    /// `Min1HP`: hit points do not fall below 1.
    pub min_one_hp: bool,
    /// `GoodEvil`: 0 (evil, the dark side) to 100 (good, the light side); 50
    /// is neutral. Not saved while neutral, so a sheet that never had it keeps
    /// the bytes it had (ADR-0019 amendment 2).
    #[serde(skip_serializing_if = "is_neutral_alignment")]
    pub good_evil: i32,
    /// The maximum Force points dark mastery is adding now (ADR-0052,
    /// `crate::mastery`), so that leaving it takes back what it gave. Not
    /// saved while 0.
    #[serde(default, skip_serializing_if = "is_zero_points")]
    pub mastery_force: i32,
    /// The companion's **base** alignment,
    /// which influence drift moves `good_evil` (the active alignment) from.
    /// Set from the active value the first time drift needs it, and by a
    /// script that sets a companion's alignment. `None` until then; left
    /// out of a save while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_good_evil: Option<i32>,
    /// (KotOR II) The bonus Force points of `SetBonusForcePoints` and
    /// `AddBonusForcePoints`, added to the calculated maximum before its
    /// clamp at 0 (`World::derived`). Signed. Not saved
    /// while 0.
    #[serde(default, skip_serializing_if = "is_zero_points")]
    pub bonus_force_points: i32,
    /// (KotOR II) The Force or lightsaber form the creature has set
    /// now (a `spells.2da` row, [`crate::powers::forms::is_form`]). `None` is the original's 0. Not saved while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_form: Option<i32>,
    /// (KotOR II) What the creature's multiplier set gave it when it
    /// was met, fixed from then on. `None` for a creature without a set, and
    /// in KotOR I always. Not saved while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<CreatureBalance>,
    /// (KotOR II) The main character's mark: its first level gives no
    /// Force points. Not saved while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forceless_first_level: bool,
    /// (KotOR II) The `ForcePoints` of a creature with no Force class
    /// yet, which join its maximum with its first Force-using level. Not saved
    /// while 0.
    #[serde(default, skip_serializing_if = "is_zero_points")]
    pub dormant_force: i32,
    /// (ADR-0044) The player's name, from its spec; `None` for every other
    /// creature and for a nameless player. Not saved while `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<PlayerName>,
    /// Where the sheet came from.
    pub origin: SheetOrigin,
    /// Feats, skills, experience and the template's save and defence bonus
    /// fields (ADR-0026).
    pub progression: crate::effects::progression::Progression,
    /// The template's `HitPoints`, kept until the creature
    /// enters a world ([`Self::settle_template_vitality`]). Never saved and
    /// never part of a digest, so a spawn kit digests as it was built.
    #[serde(skip)]
    pub template_hit_points: Option<i32>,
    /// The template's `ForcePoints`, kept the same way.
    #[serde(skip)]
    pub template_force_points: Option<i32>,
    /// How far the template's `CurrentHitPoints` is below its
    /// `HitPoints`, kept from [`Self::settle_template_vitality`] until the
    /// placed creature's derived maximum is known
    /// ([`World::settle_template_current`]). Never saved, never digested.
    #[serde(skip)]
    pub template_wound: Option<i32>,
    /// The multiplier set and the template's bases, kept until
    /// [`World::settle_balance`] knows the main character's level. Never
    /// saved, never digested.
    #[serde(skip)]
    pub pending_balance: Option<PendingBalance>,
    /// The template's `WillNotRender`: the creature is not drawn until a
    /// script draws it ([`World::set_object_rendered`]). Moves to the entity
    /// with the sheet ([`World::set_sheet`]). Never saved, never digested.
    #[serde(skip)]
    pub starts_undrawn: bool,
}

/// The balance a creature was given when it was met.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatureBalance {
    /// `MultiplierSet`: a row of `autobalance.2da`.
    pub set: i32,
    /// The level of the main character then (`PCLevelAtSpawn`).
    pub level: i32,
    /// What the row gives at that level.
    pub gives: cotoroid_rules::Balance,
    /// The creature is in the party: it has its
    /// template's values until it leaves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suspended: bool,
}

/// What [`World::settle_balance`] needs of a creature template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingBalance {
    /// `MultiplierSet`, above 0. `None`: the template has no such field, and
    /// the game says which set that is
    /// (`GameTraits::absent_multiplier_set`).
    pub set: Option<i32>,
    /// `PCLevelAtSpawn`, which only a creature of an original save has: it
    /// was balanced already, at this level (0: it never was).
    pub met_at: Option<i32>,
    /// The template's `HitPoints`.
    pub hit_points: Option<i32>,
    /// The template's `ForcePoints`.
    pub force_points: Option<i32>,
}

impl Default for CreatureSheet {
    fn default() -> Self {
        Self {
            classes: Vec::new(),
            abilities: AbilityScores::default(),
            hit_points: 0,
            max_hit_points: 0,
            force_points: 0,
            max_force_points: 0,
            gender: 0,
            race: 0,
            subrace: 0,
            faction: 0,
            appearance: 0,
            appearance_changed: false,
            plot: false,
            min_one_hp: false,
            good_evil: NEUTRAL_GOOD_EVIL,
            mastery_force: 0,
            base_good_evil: None,
            bonus_force_points: 0,
            current_form: None,
            balance: None,
            forceless_first_level: false,
            dormant_force: 0,
            name: None,
            origin: SheetOrigin::Template,
            progression: crate::effects::progression::Progression::default(),
            template_hit_points: None,
            template_force_points: None,
            template_wound: None,
            pending_balance: None,
            starts_undrawn: false,
        }
    }
}

impl CreatureSheet {
    /// Called when a creature built from a template enters
    /// a world: the stored maximum becomes the template base plus the base
    /// Constitution modifier on every level, without what a feat or worn gear
    /// adds (the derived view adds those). 1,795 of 1,818 distinct K1CP
    /// templates fit this reading; one without `HitPoints` keeps its
    /// `MaxHitPoints` as written. `CurrentHitPoints` counts no bonus,
    /// as `HitPoints` does: the creature starts at its maximum less what its
    /// current value is below its base (KotOR.js `getHP`, the rule ADR-0021
    /// decision 2 reads saved creatures by). Every K1CP template's current value is its base or
    /// its maximum, so a template creature starts at the derived maximum,
    /// which [`World::settle_template_current`] sets once the creature is
    /// placed. Nothing happens a second time.
    ///
    /// The Force points need the class table: with no rules
    /// they stay waiting, for [`World::settle_placed_force`].
    pub fn settle_template_vitality(&mut self, rules: Option<&cotoroid_rules::RulesTables>) {
        if let Some(base) = self.template_hit_points.take() {
            let written_max = self.max_hit_points;
            let wound = base.saturating_sub(self.hit_points).max(0);
            self.template_wound = Some(wound);
            // Until the world knows the derived maximum: the written one.
            self.hit_points = written_max.saturating_sub(wound);
            self.max_hit_points = base.saturating_add(
                self.hit_dice()
                    .saturating_mul(self.abilities.constitution_modifier()),
            );
        }
        if let Some(rules) = rules
            && let Some(base) = self.template_force_points.take()
        {
            self.settle_template_force(base, rules);
        }
    }

    /// `ForcePoints` plus the levels of the Force classes
    /// times both modifiers, at least the total level; a creature with no
    /// Force class has none. The current value moves with the maximum, as a
    /// saved companion's does (`CurrentForce` does not count the difference).
    fn settle_template_force(&mut self, base: i32, rules: &cotoroid_rules::RulesTables) {
        if crate::derived::follows_wisdom(rules) {
            self.settle_wisdom_force(base, rules);
            return;
        }
        let jedi_levels: i32 = self
            .classes
            .iter()
            .filter(|e| {
                u32::try_from(e.class)
                    .ok()
                    .and_then(|c| rules.class(cotoroid_rules::ClassId(c)).ok())
                    .is_some_and(|row| row.force_die > 0)
            })
            .map(|e| i32::from(e.level))
            .sum();
        if jedi_levels == 0 {
            self.max_force_points = 0;
            self.force_points = 0;
            return;
        }
        let m = cotoroid_rules::ability_modifier;
        let per_level = m(self.abilities.wisdom).saturating_add(m(self.abilities.charisma));
        let target = base
            .saturating_add(jedi_levels.saturating_mul(per_level))
            .max(self.hit_dice());
        let step = target.saturating_sub(self.max_force_points);
        self.max_force_points = target;
        self.force_points = self.force_points.saturating_add(step).max(0);
    }

    /// KotOR II: `ForcePoints` plus the base Wisdom modifier on
    /// every level, at least the level; a creature with no Force class has
    /// none yet and keeps the base for its first one.
    fn settle_wisdom_force(&mut self, base: i32, rules: &cotoroid_rules::RulesTables) {
        if !crate::derived::holds_force_class(rules, self) {
            self.max_force_points = 0;
            self.force_points = 0;
            self.dormant_force = base.max(0);
            return;
        }
        let wisdom = cotoroid_rules::ability_modifier(self.abilities.wisdom);
        let level = self.effective_level();
        let target = base
            .saturating_add(level.saturating_mul(wisdom))
            .max(level)
            .max(0);
        let step = target.saturating_sub(self.max_force_points);
        self.max_force_points = target;
        self.force_points = self.force_points.saturating_add(step).max(0);
    }

    /// Gives the sheet what its multiplier set gives at `level`. The
    /// template's hit points are multiplied unless the creature was met
    /// already (`fresh` false: a creature of an original save holds them
    /// multiplied); Constitution and Wisdom follow the effective level.
    fn balance_at(
        &mut self,
        pending: PendingBalance,
        set: i32,
        level: i32,
        fresh: bool,
        rules: &cotoroid_rules::RulesTables,
    ) {
        let Some(gives) = rules.auto_balance.at(set, level) else {
            return;
        };
        self.balance = Some(CreatureBalance {
            set,
            level,
            gives,
            suspended: false,
        });
        if let Some(base) = pending.hit_points {
            let factor = if fresh { gives.vitality_factor } else { 1 };
            let max = base.saturating_mul(factor).saturating_add(
                self.effective_level()
                    .saturating_mul(self.abilities.constitution_modifier()),
            );
            let step = max.saturating_sub(self.max_hit_points);
            self.max_hit_points = max;
            self.hit_points = self.hit_points.saturating_add(step);
        }
        if let Some(base) = pending.force_points {
            self.settle_template_force(base, rules);
        }
    }

    /// A sheet that has only a class list, as read from an original save
    /// (`PlayerSummary::classes`). Entries with a level below 1 are skipped,
    /// repeats of a class merge, entries past [`MAX_CLASSES`] are dropped;
    /// the number skipped or dropped is returned with the sheet.
    #[must_use]
    pub fn from_class_list(classes: impl IntoIterator<Item = (i32, i16)>) -> (Self, usize) {
        let mut sheet = Self {
            origin: SheetOrigin::Save,
            ..Self::default()
        };
        let mut skipped = 0;
        for (class, level) in classes {
            if level < 1 || !sheet.add_class_levels(class, level) {
                skipped += 1;
            }
        }
        (sheet, skipped)
    }

    /// Adds `level` levels of `class`: to the entry of that class if there
    /// is one, else as a new entry. `false` (nothing changed) when a new
    /// entry would exceed [`MAX_CLASSES`] or the level is below 1.
    pub fn add_class_levels(&mut self, class: i32, level: i16) -> bool {
        if level < 1 {
            return false;
        }
        if let Some(e) = self.classes.iter_mut().find(|e| e.class == class) {
            e.level = e.level.saturating_add(level);
            return true;
        }
        if self.classes.len() >= MAX_CLASSES {
            return false;
        }
        self.classes.push(ClassEntry { class, level });
        true
    }

    /// Adds `class` at class level 0 (`AddMultiClass`): it
    /// becomes the last class, which later levels go in. `false` (nothing
    /// changed) when it is already on the list or the list is full.
    pub fn insert_class(&mut self, class: i32) -> bool {
        if self.holds_class(class) || self.classes.len() >= MAX_CLASSES {
            return false;
        }
        self.classes.push(ClassEntry { class, level: 0 });
        true
    }

    /// Puts `class` at class level 0 in the last slot of a full class list,
    /// in place of what was there; the earlier slots stay (`AddMultiClass`
    /// on KotOR II). `false` (nothing changed) when the
    /// class is already on the list or the list is not full.
    pub fn overwrite_second_class(&mut self, class: i32) -> bool {
        if self.holds_class(class) || self.classes.len() < MAX_CLASSES {
            return false;
        }
        self.classes[MAX_CLASSES - 1] = ClassEntry { class, level: 0 };
        true
    }

    /// Whether `class` is on the class list, at any level.
    #[must_use]
    pub fn holds_class(&self, class: i32) -> bool {
        self.classes.iter().any(|e| e.class == class)
    }

    /// The levels held in `class` (0 if none).
    #[must_use]
    pub fn level_by_class(&self, class: i32) -> i32 {
        self.classes
            .iter()
            .find(|e| e.class == class)
            .map_or(0, |e| i32::from(e.level))
    }

    /// The class at 1-based `position`, `None` outside the class list.
    #[must_use]
    pub fn class_at(&self, position: i32) -> Option<i32> {
        let index = usize::try_from(position.checked_sub(1)?).ok()?;
        self.classes.get(index).map(|e| e.class)
    }

    /// The levels at 1-based `position`, 0 outside the class list.
    #[must_use]
    pub fn level_at(&self, position: i32) -> i32 {
        usize::try_from(position.saturating_sub(1))
            .ok()
            .and_then(|i| self.classes.get(i))
            .map_or(0, |e| i32::from(e.level))
    }

    /// The sum of the class levels (the hit dice).
    #[must_use]
    pub fn hit_dice(&self) -> i32 {
        self.classes.iter().map(|e| i32::from(e.level)).sum()
    }

    /// The level the rules count: the class levels and what the creature's
    /// multiplier set adds, at least 0. The class levels in KotOR I.
    #[must_use]
    pub fn effective_level(&self) -> i32 {
        self.hit_dice()
            .saturating_add(self.active_balance().map_or(0, |b| b.levels))
            .max(0)
    }

    /// What the multiplier set gives the creature now: nothing in the party.
    #[must_use]
    pub fn active_balance(&self) -> Option<cotoroid_rules::Balance> {
        self.balance.filter(|b| !b.suspended).map(|b| b.gives)
    }

    /// Joining the party (`on`) takes off what the multiplier set
    /// gave, leaving it gives that back, at the level the creature was met.
    /// A living creature stays alive.
    pub(crate) fn suspend_balance(&mut self, on: bool) {
        let Some(balance) = self.balance.filter(|b| b.suspended != on) else {
            return;
        };
        let constitution = self.abilities.constitution_modifier();
        let before = self.effective_level();
        let base = self
            .max_hit_points
            .saturating_sub(before.saturating_mul(constitution));
        if let Some(b) = self.balance.as_mut() {
            b.suspended = on;
        }
        let after = self.effective_level();
        let factor = balance.gives.vitality_factor.max(1);
        let base = if on {
            base / factor
        } else {
            base.saturating_mul(factor)
        };
        let max = base.saturating_add(after.saturating_mul(constitution));
        let alive = self.hit_points > 0;
        self.hit_points = self
            .hit_points
            .saturating_add(max.saturating_sub(self.max_hit_points));
        if alive {
            self.hit_points = self.hit_points.max(1);
        }
        self.max_hit_points = max;
        if self.max_force_points > 0 {
            let step = after
                .saturating_sub(before)
                .saturating_mul(cotoroid_rules::ability_modifier(self.abilities.wisdom));
            self.max_force_points = self.max_force_points.saturating_add(step).max(0);
            self.force_points = self
                .force_points
                .saturating_add(step)
                .clamp(0, self.max_force_points.max(self.force_points).max(0));
        }
    }

    /// Whether the creature counts as dead: it has hit-point data and none
    /// left (a sheet with no maximum is not dead; ADR-0019 decision 4).
    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.max_hit_points > 0 && self.hit_points <= 0
    }

    /// Reads a sheet from a creature template and its GIT instance (the
    /// instance's field wins, as in the reference engines' `GFF` loads);
    /// absent fields take the documented defaults and are counted in
    /// `report`. The fields are those `reone` (`Creature::loadUTC`) and
    /// `xoreos` (`kotorbase::Creature`) read: `ClassList` (`Class`,
    /// `ClassLevel`), `Str` to `Cha`, `HitPoints`, `CurrentHitPoints`,
    /// `MaxHitPoints`, `ForcePoints`, `CurrentForce`, `Gender`, `Race`,
    /// `SubraceIndex`, `FactionID`, `Appearance_Type`, `Plot`, `Min1HP`.
    pub fn from_utc(
        template: Option<&Struct>,
        instance: Option<&Struct>,
        report: &mut SheetReport,
    ) -> Self {
        report.sheets += 1;
        if template.is_some() {
            report.with_template += 1;
        } else {
            report.without_template += 1;
        }
        let track = template.is_some();
        let int = |label: &'static str, report: &mut SheetReport| -> Option<i32> {
            let v = instance
                .and_then(|s| s.get_integer(label))
                .or_else(|| template.and_then(|s| s.get_integer(label)))
                .and_then(|v| i32::try_from(v).ok());
            if v.is_none() && track {
                report.missing_field(label);
            }
            v
        };
        let mut sheet = Self::default();

        // Classes: the instance's list replaces the template's.
        let list = instance
            .and_then(|s| s.get_list("ClassList"))
            .or_else(|| template.and_then(|s| s.get_list("ClassList")));
        match list {
            Some(entries) => {
                for entry in entries {
                    let class = entry
                        .get_integer("Class")
                        .and_then(|v| i32::try_from(v).ok());
                    let level = entry
                        .get_integer("ClassLevel")
                        .and_then(|v| i16::try_from(v).ok())
                        .filter(|l| *l >= 1);
                    match (class, level) {
                        (Some(c), Some(l)) => {
                            if !sheet.add_class_levels(c, l) {
                                report.class_entries_dropped += 1;
                            }
                        }
                        _ => report.class_entries_unreadable += 1,
                    }
                }
                if sheet.classes.is_empty() && track {
                    report.no_classes += 1;
                }
            }
            None if track => report.missing_field("ClassList"),
            None => {}
        }

        let mut absent_abilities = false;
        let mut score = |label: &'static str, report: &mut SheetReport| {
            int(label, report).unwrap_or_else(|| {
                absent_abilities = true;
                DEFAULT_ABILITY_SCORE
            })
        };
        sheet.abilities = AbilityScores {
            strength: score("Str", report),
            dexterity: score("Dex", report),
            constitution: score("Con", report),
            intelligence: score("Int", report),
            wisdom: score("Wis", report),
            charisma: score("Cha", report),
        };
        if absent_abilities && track {
            report.sheets_with_default_abilities += 1;
        }

        // Hit points: the maximum is `MaxHitPoints`, else `HitPoints`, else
        // the current value; the current value defaults to the maximum
        // (`xoreos`).
        let max_hp = int("MaxHitPoints", report);
        let base_hp = int("HitPoints", report);
        let cur_hp = int("CurrentHitPoints", report);
        let known = max_hp.or(base_hp).or(cur_hp);
        sheet.max_hit_points = known.unwrap_or(0);
        sheet.hit_points = cur_hp.unwrap_or(sheet.max_hit_points);
        // Kept for `settle_template_vitality`, outside the
        // saved state and the digests.
        sheet.template_hit_points = base_hp.filter(|_| template.is_some() && max_hp.is_some());
        if known.is_none() && track {
            report.sheets_without_hit_points += 1;
        }
        // The three fields above each counted their own absence; the
        // creature-level fact is `sheets_without_hit_points`. A template that
        // gives some but not all of them is normal and not worth a count.
        if known.is_some() {
            report.unmiss(
                &["MaxHitPoints", "HitPoints", "CurrentHitPoints"],
                [max_hp, base_hp, cur_hp],
            );
        }
        let max_fp = int("ForcePoints", report);
        let cur_fp = int("CurrentForce", report);
        sheet.max_force_points = max_fp.or(cur_fp).unwrap_or(0);
        sheet.template_force_points = max_fp.filter(|_| template.is_some());
        sheet.force_points = cur_fp.unwrap_or(sheet.max_force_points);

        sheet.gender = int("Gender", report).unwrap_or(0);
        sheet.race = int("Race", report).unwrap_or(0);
        sheet.subrace = int("SubraceIndex", report).unwrap_or(0);
        sheet.faction = int("FactionID", report).unwrap_or(0);
        sheet.appearance = int("Appearance_Type", report).unwrap_or(0);
        let flag = |label: &str| {
            instance
                .and_then(|s| s.get_integer(label))
                .or_else(|| template.and_then(|s| s.get_integer(label)))
                .is_some_and(|v| v != 0)
        };
        sheet.plot = flag("Plot");
        sheet.min_one_hp = flag("Min1HP");
        sheet.starts_undrawn = flag("WillNotRender");
        // Not counted when absent: the player's own sheet and the templates of
        // objects that never get one have no such field.
        sheet.good_evil = instance
            .and_then(|s| s.get_integer("GoodEvil"))
            .or_else(|| template.and_then(|s| s.get_integer("GoodEvil")))
            .and_then(|v| i32::try_from(v).ok())
            .map_or(NEUTRAL_GOOD_EVIL, |v| v.clamp(0, MAX_GOOD_EVIL));
        sheet.progression = crate::effects::progression::Progression::from_utc(template, instance);
        // KotOR II's multiplier set; not counted when absent. A template
        // that says 0 is not balanced; one without the field may be, and
        // only the game's traits can tell (`World::settle_balance`).
        let plain = |label: &str| {
            instance
                .and_then(|s| s.get_integer(label))
                .or_else(|| template.and_then(|s| s.get_integer(label)))
                .and_then(|v| i32::try_from(v).ok())
        };
        let set = plain("MultiplierSet");
        let may_be_balanced = set.map_or(template.is_some(), |set| set > 0);
        sheet.pending_balance = may_be_balanced.then(|| PendingBalance {
            set,
            met_at: plain("PCLevelAtSpawn"),
            hit_points: sheet.template_hit_points,
            force_points: sheet.template_force_points,
        });
        sheet
    }
}

/// Counts of what the loader found when it built the sheets (ADR-0019
/// decision 2): never an error, never a panic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetReport {
    /// Creature sheets built from GIT objects (the player excluded).
    pub sheets: usize,
    /// Of those, with a readable template.
    pub with_template: usize,
    /// Of those, without one (the GIT instance alone, or nothing).
    pub without_template: usize,
    /// Template fields that were absent, by label (sheets with a template).
    /// `MaxHitPoints`, `HitPoints` and `CurrentHitPoints` are listed only
    /// when none of the three is present; see
    /// [`SheetReport::sheets_without_hit_points`].
    pub missing: BTreeMap<String, usize>,
    /// Sheets with a template but no class entry at all.
    pub no_classes: usize,
    /// `ClassList` entries without a readable `Class` or with a level
    /// below 1.
    pub class_entries_unreadable: usize,
    /// `ClassList` entries dropped because a fourth class would follow.
    pub class_entries_dropped: usize,
    /// Sheets with a template where at least one of the six abilities was
    /// absent (it took [`DEFAULT_ABILITY_SCORE`]).
    pub sheets_with_default_abilities: usize,
    /// Sheets with a template that give none of the three hit-point fields.
    pub sheets_without_hit_points: usize,
    /// `classes.2da` was not in the stack or did not parse.
    pub class_table_unavailable: bool,
    /// The player's spec named no class and the table has no player class:
    /// the player has an empty class list.
    pub player_without_class: bool,
    /// The player took its abilities from the baseline because the class
    /// row gives none.
    pub player_default_abilities: bool,
    /// The default player class ([`DEFAULT_PLAYER_CLASS_LABEL`]) is not a
    /// row of `classes.2da`, so the first player class was used instead
    /// (ADR-0019 amendment 1). Set only when the spec named no class.
    pub player_class_fallback: bool,
    /// The default player class label that was looked for (the game's
    /// trait); empty until a default player is built.
    pub default_class_label: String,
    /// `portraits.2da` was not in the stack or did not parse, so the player
    /// could not be given an appearance by gender and class.
    pub portrait_table_unavailable: bool,
    /// The table was read but no `forpc` row matches the player's gender
    /// (with a readable appearance cell for its class), so the player has
    /// no appearance and no model.
    pub player_appearance_unmatched: bool,
}

impl SheetReport {
    /// Lines for the run header that say when the default player is not the
    /// scout, because the profile's tables lack what it
    /// needs. Empty for a normal run. The CLI and the Godot frontend print
    /// the same lines after the player-spec line.
    #[must_use]
    pub fn header_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.player_class_fallback {
            let label = if self.default_class_label.is_empty() {
                DEFAULT_PLAYER_CLASS_LABEL
            } else {
                &self.default_class_label
            };
            notes.push(format!(
                "run header: note: no `{label}` row in classes.2da; the default player is the first player class"
            ));
        }
        if self.portrait_table_unavailable {
            notes.push(
                "run header: note: portraits.2da unavailable; the default player has no appearance"
                    .to_owned(),
            );
        } else if self.player_appearance_unmatched {
            notes.push(
                "run header: note: no player portrait row matches the gender and class; the player has no appearance"
                    .to_owned(),
            );
        }
        notes
    }

    fn missing_field(&mut self, label: &str) {
        *self.missing.entry(label.to_owned()).or_default() += 1;
    }

    /// Removes the counts of the hit-point fields when the creature has at
    /// least one of them.
    fn unmiss(&mut self, labels: &[&str; 3], present: [Option<i32>; 3]) {
        for (label, value) in labels.iter().zip(present) {
            if value.is_none()
                && let Some(n) = self.missing.get_mut(*label)
            {
                *n -= 1;
                if *n == 0 {
                    self.missing.remove(*label);
                }
            }
        }
    }
}

// ---- the profile's class table ------------------------------------------------

/// One row of `classes.2da`, as far as the sheet needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRow {
    /// The `label` column, lowercase.
    pub label: String,
    /// `hitdie`: sides of the hit die (0 when unreadable).
    pub hit_die: i32,
    /// `forcedie` (0 when absent).
    pub force_die: i32,
    /// `playerclass`.
    pub player_class: bool,
    /// `str`, `dex`, `con`, `int`, `wis`, `cha` when all six are readable.
    pub abilities: Option<AbilityScores>,
}

/// The rows of `classes.2da`, read at module load (ADR-0019 decision 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassTable {
    rows: Vec<ClassRow>,
    /// The labels the creation screen offers (the game's trait).
    creation_labels: &'static [&'static str],
    /// The default player class label (the game's trait).
    default_label: &'static str,
}

impl Default for ClassTable {
    /// An empty table with KotOR I's class traits.
    fn default() -> Self {
        Self::empty_for(GameId::K1.traits())
    }
}

impl ClassTable {
    /// An empty table with the class traits of `traits`' game.
    #[must_use]
    pub fn empty_for(traits: &GameTraits) -> Self {
        Self {
            rows: Vec::new(),
            creation_labels: traits.creation_class_labels,
            default_label: traits.default_player_class_label,
        }
    }

    /// Reads the table with KotOR I's class traits. Unreadable cells become
    /// 0, `false` or `None`.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        Self::from_twoda_for(table, GameId::K1.traits())
    }

    /// Reads the table; the creation classes and the default player class
    /// are those of `traits`' game ([`GameTraits::creation_class_labels`],
    /// [`GameTraits::default_player_class_label`]). Unreadable cells become
    /// 0, `false` or `None`.
    #[must_use]
    pub fn from_twoda_for(table: &TwoDa, traits: &GameTraits) -> Self {
        let cell = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
        };
        let int = |row: usize, column: &str| cell(row, column).and_then(|v| v.parse::<i32>().ok());
        let rows = (0..table.row_count())
            .map(|row| {
                let scores: Vec<Option<i32>> = ["str", "dex", "con", "int", "wis", "cha"]
                    .iter()
                    .map(|c| int(row, c))
                    .collect();
                let abilities = scores
                    .iter()
                    .copied()
                    .collect::<Option<Vec<i32>>>()
                    .and_then(|v| <[i32; 6]>::try_from(v).ok())
                    .map(AbilityScores::from_array);
                ClassRow {
                    label: cell(row, "label")
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default(),
                    hit_die: int(row, "hitdie").unwrap_or(0),
                    force_die: int(row, "forcedie").unwrap_or(0),
                    player_class: int(row, "playerclass").is_some_and(|v| v != 0),
                    abilities,
                }
            })
            .collect();
        Self {
            rows,
            ..Self::empty_for(traits)
        }
    }

    /// The label of the default player class (the game's trait).
    #[must_use]
    pub fn default_label(&self) -> &str {
        self.default_label
    }

    /// Whether `label` is one of the game's creation classes (matched
    /// ignoring ASCII case).
    #[must_use]
    pub fn is_creation_class_label(&self, label: &str) -> bool {
        self.creation_labels
            .iter()
            .any(|l| l.eq_ignore_ascii_case(label.trim()))
    }

    /// The row with this index.
    #[must_use]
    pub fn get(&self, class: i32) -> Option<&ClassRow> {
        usize::try_from(class).ok().and_then(|i| self.rows.get(i))
    }

    /// The index of the first row with this label (ASCII case-insensitive).
    #[must_use]
    pub fn index_of(&self, label: &str) -> Option<i32> {
        self.rows
            .iter()
            .position(|r| r.label.eq_ignore_ascii_case(label))
            .and_then(|i| i32::try_from(i).ok())
    }

    /// The index of the first row marked as a player class.
    #[must_use]
    pub fn first_player_class(&self) -> Option<i32> {
        self.rows
            .iter()
            .position(|r| r.player_class)
            .and_then(|i| i32::try_from(i).ok())
    }

    /// The row of the default player class: the one labelled
    /// [`DEFAULT_PLAYER_CLASS_LABEL`], else the first
    /// player class. The `bool` is true when the label was missing and the
    /// first player class stood in. `None` when neither exists.
    #[must_use]
    pub fn default_player_class(&self) -> Option<(i32, bool)> {
        match self.index_of(self.default_label) {
            Some(row) => Some((row, false)),
            None => self.first_player_class().map(|row| (row, true)),
        }
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

// ---- the profile's player portraits -------------------------------------------

/// Which appearance column of `portraits.2da` a player's body comes from.
/// The three columns hold the three body builds of one portrait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortraitColumn {
    /// `appearancenumber`.
    Number,
    /// `appearance_s`.
    Small,
    /// `appearance_l`.
    Large,
}

/// The class labels whose character-creation body is not the
/// `appearancenumber` build (reone `ClassSelection::getRandomCharacterAppearance`;
/// KotOR.js `CharGenClasses` lists the same three builds per class, see
/// `specs/creature.md` section 3). Every other class takes
/// [`PortraitColumn::Number`]. Labels are lowercase. This is a convention of
/// the original's character creation, which the 2DAs do not carry; it names
/// no story content.
const PLAYER_BODY_COLUMN_BY_CLASS: &[(&str, PortraitColumn)] = &[
    ("scoundrel", PortraitColumn::Small),
    ("jediconsular", PortraitColumn::Small),
    ("soldier", PortraitColumn::Large),
    ("jediguardian", PortraitColumn::Large),
];

impl PortraitColumn {
    /// The index of the column in [`PortraitRow::appearance`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Number => 0,
            Self::Small => 1,
            Self::Large => 2,
        }
    }

    /// The column of a class label (ASCII case-insensitive); an unknown
    /// label takes [`PortraitColumn::Number`].
    #[must_use]
    pub fn for_class_label(label: &str) -> Self {
        PLAYER_BODY_COLUMN_BY_CLASS
            .iter()
            .find(|(l, _)| l.eq_ignore_ascii_case(label))
            .map_or(Self::Number, |(_, c)| *c)
    }
}

/// One row of `portraits.2da`, as far as the player's appearance needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortraitRow {
    /// `forpc` nonzero: offered by character creation.
    pub for_pc: bool,
    /// `sex`: a `gender.2da` row (0 male, 1 female).
    pub sex: Option<i32>,
    /// `race`: a `racialtypes.2da` row (ADR-0044: creation offers the
    /// player race only).
    pub race: Option<i32>,
    /// `baseresref`: the portrait texture, lowercase.
    pub base_resref: Option<String>,
    /// `appearancenumber`, `appearance_s`, `appearance_l`.
    pub appearance: [Option<i32>; 3],
}

impl PortraitRow {
    /// The appearance row of one body column.
    #[must_use]
    pub fn appearance_in(&self, column: PortraitColumn) -> Option<i32> {
        self.appearance[column.index()]
    }
}

/// The rows of `portraits.2da`, read at module load.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortraitTable {
    rows: Vec<PortraitRow>,
}

impl PortraitTable {
    /// Reads the table. Unreadable cells become `None` or `false`.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let int = |row: usize, column: &str| {
            table
                .cell_by_name(row, column)
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != "****")
                .and_then(|v| v.parse::<i32>().ok())
        };
        let rows = (0..table.row_count())
            .map(|row| PortraitRow {
                for_pc: int(row, "forpc").is_some_and(|v| v != 0),
                sex: int(row, "sex"),
                race: int(row, "race"),
                base_resref: table
                    .cell_by_name(row, "baseresref")
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && *v != "****")
                    .map(str::to_ascii_lowercase),
                appearance: [
                    int(row, "appearancenumber"),
                    int(row, "appearance_s"),
                    int(row, "appearance_l"),
                ],
            })
            .collect();
        Self { rows }
    }

    /// The appearance row character creation offers a player of `gender`
    /// for the body `column`: the first `forpc` portrait of that sex, in
    /// table order, with a readable value in the column. `None` when no row
    /// matches. (The original shows these rows as portraits and picks one;
    /// reone picks at random, KotOR.js lists them in table order, and the
    /// first is the pick here.)
    #[must_use]
    pub fn player_appearance(&self, gender: i32, column: PortraitColumn) -> Option<i32> {
        self.rows
            .iter()
            .filter(|r| r.for_pc && r.sex == Some(gender))
            .find_map(|r| r.appearance_in(column))
    }

    /// The row with this index.
    #[must_use]
    pub fn get(&self, row: i32) -> Option<&PortraitRow> {
        usize::try_from(row).ok().and_then(|i| self.rows.get(i))
    }

    /// Every row with its index, in table order.
    pub fn rows(&self) -> impl Iterator<Item = (i32, &PortraitRow)> {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, r)| (i32::try_from(i).unwrap_or(i32::MAX), r))
    }

    /// Number of rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the table has no rows.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

// ---- the player character -----------------------------------------------------

/// A class named by row or by label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassRef {
    /// A row of `classes.2da`.
    Row(i32),
    /// A `label` of `classes.2da` (stored lowercase, matched ignoring case).
    Label(String),
}

/// One class of the player and its levels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerClass {
    /// The class.
    pub class: ClassRef,
    /// The levels (at least 1).
    pub level: i32,
}

/// Why a [`PlayerClass`] text does not parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PlayerClassParseError {
    /// The text names no class.
    #[error("a class (a row number or a label) is required")]
    Empty,
    /// The level is not a positive whole number.
    #[error("`{0}` is not a level (a whole number of at least 1)")]
    BadLevel(String),
    /// The label has characters other than letters, digits and `_`.
    #[error("`{0}` is not a class label")]
    BadLabel(String),
}

impl FromStr for PlayerClass {
    type Err = PlayerClassParseError;

    /// `<row|label>[:<level>]`; the level defaults to 1.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (name, level) = match text.rsplit_once(':') {
            Some((name, level)) => {
                let parsed = level
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .filter(|l| (1..=i32::from(i16::MAX)).contains(l))
                    .ok_or_else(|| PlayerClassParseError::BadLevel(level.trim().to_owned()))?;
                (name, parsed)
            }
            None => (text, 1),
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(PlayerClassParseError::Empty);
        }
        let class = match name.parse::<i32>() {
            Ok(row) => ClassRef::Row(row),
            Err(_) => {
                if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    return Err(PlayerClassParseError::BadLabel(name.to_owned()));
                }
                ClassRef::Label(name.to_ascii_lowercase())
            }
        };
        Ok(Self { class, level })
    }
}

impl fmt::Display for PlayerClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.class {
            ClassRef::Row(r) => write!(f, "{r}:{}", self.level),
            ClassRef::Label(l) => write!(f, "{l}:{}", self.level),
        }
    }
}

/// The run parameter that describes the player character (ADR-0019
/// decision 3). A simulation input in the content-and-rules dimension of
/// ADR-0017: it belongs in the replay header and in saved state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSpec {
    /// Classes and levels; empty means the default (the `scout` row of
    /// `classes.2da`, found by label, level 1).
    pub classes: Vec<PlayerClass>,
    /// `Gender`; `None` takes [`DEFAULT_PLAYER_GENDER`].
    pub gender: Option<i32>,
    /// A row of `appearance.2da`. `None` takes the row character creation
    /// offers for the player's gender and first class
    /// ([`PortraitTable::player_appearance`]).
    pub appearance: Option<i32>,
    /// Base ability scores; `None` takes the first class's defaults.
    pub abilities: Option<AbilityScores>,
    /// (ADR-0028) The player's Force powers and Force points; `None`: none
    /// and 0 (no Force-point formula exists). Left out of the run
    /// header when `None`, so a spec without it keeps its header line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<PlayerForce>,
    /// (ADR-0030) Skill ranks the player starts with, as `(row of
    /// `skills.2da`, ranks)`; empty: none. Left out of the run header when
    /// empty, so a spec without it keeps its header line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<(i32, i32)>,
    /// (ADR-0044) The player's first and last name; `None`: nameless (the
    /// name tokens of conversation text stay as written). Left out of the
    /// run header when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<PlayerName>,
    /// (ADR-0044) A row of `portraits.2da`. Without `appearance` it gives the
    /// body: the row's cell in the column of the first class
    /// ([`PortraitColumn::for_class_label`]). Left out of the run header
    /// when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait: Option<i32>,
    /// (ADR-0044) Feats the player picked (`feat.2da` rows), beside the ones
    /// its classes grant. Empty: the level-1 picks are filled by the
    /// recommended policy. Left out of the run
    /// header when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feats: Vec<i32>,
    /// (ADR-0044) The spec was made by character creation and passed
    /// [`PlayerSpec::check_creation`]. Written only when true.
    #[serde(default, skip_serializing_if = "is_false")]
    pub creation: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(v: &bool) -> bool {
    !*v
}

/// The player's name (ADR-0044): what `<FirstName>`, `<LastName>` and
/// `<FullName>` in conversation text and `GetName` of the player answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerName {
    /// The first name.
    pub first: String,
    /// The last name (may be empty).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last: String,
}

impl PlayerName {
    /// The full name: the first name, a space and the last name; one of
    /// them alone when the other is empty.
    #[must_use]
    pub fn full(&self) -> String {
        match (self.first.is_empty(), self.last.is_empty()) {
            (_, true) => self.first.clone(),
            (true, false) => self.last.clone(),
            (false, false) => format!("{} {}", self.first, self.last),
        }
    }

    /// The name with its first letter capitalised (the
    /// original capitalises the initial character of a typed name; the rest
    /// of the name and the last name are left as typed).
    #[must_use]
    pub fn capitalised(&self) -> Self {
        let mut chars = self.first.chars();
        let first = match chars.next() {
            Some(c) => c.to_uppercase().chain(chars).collect(),
            None => String::new(),
        };
        Self {
            first,
            last: self.last.clone(),
        }
    }

    /// Parses `First[:Last]` (`--pc-name`); each part is trimmed. `None`
    /// when the first name is empty.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (first, last) = text.split_once(':').unwrap_or((text, ""));
        let first = first.trim();
        (!first.is_empty()).then(|| Self {
            first: first.to_owned(),
            last: last.trim().to_owned(),
        })
    }
}

/// The Force part of a [`PlayerSpec`] (ADR-0028): what the player knows and
/// how many Force points it starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerForce {
    /// `spells.2da` rows the player knows.
    pub powers: Vec<i32>,
    /// Current and maximum Force points.
    pub points: i32,
}

/// A built player: its sheet and the appearance row that gives it a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltPlayer {
    /// The sheet; `sheet.appearance` is `appearance` when there is one.
    pub sheet: CreatureSheet,
    /// The `appearance.2da` row of the player's model: the spec's, else the
    /// portrait pick; `None` when neither exists (no model).
    pub appearance: Option<i32>,
}

/// Why a [`PlayerSpec`] cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PlayerSpecError {
    /// A class row beyond the table.
    #[error("class row {0} is not in classes.2da")]
    UnknownRow(i32),
    /// A class label that no row carries.
    #[error("class label `{0}` is not in classes.2da")]
    UnknownLabel(String),
    /// A label was given but the profile has no readable `classes.2da`.
    #[error("class label `{0}` cannot be resolved: classes.2da is not available")]
    NoClassTable(String),
    /// More distinct classes than a creature can hold.
    #[error("{0} classes given; a creature holds at most {MAX_CLASSES}")]
    TooManyClasses(usize),
    /// A level below 1 or above the stored range.
    #[error("level {0} is not between 1 and 32767")]
    BadLevel(i32),
}

/// Why the text form of a player option (`--pc-class`, `--pc-gender`,
/// `--pc-appearance`, `--pc-abilities`) does not parse. The messages name
/// the option the way the CLI and the Godot frontend spell it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PlayerArgsError {
    /// A `--pc-class` value.
    #[error("bad --pc-class `{text}`")]
    Class {
        /// The value as given.
        text: String,
        /// Why it does not parse.
        #[source]
        source: PlayerClassParseError,
    },
    /// A `--pc-gender` value that is neither `male`, `female` nor a number.
    #[error("bad --pc-gender `{text}`")]
    Gender {
        /// The value as given.
        text: String,
        /// Why it is not a number.
        #[source]
        source: std::num::ParseIntError,
    },
    /// A `--pc-appearance` value that is not a number.
    #[error("bad --pc-appearance `{text}`")]
    Appearance {
        /// The value as given.
        text: String,
        /// Why it is not a number.
        #[source]
        source: std::num::ParseIntError,
    },
    /// `--pc-abilities` with other than six numbers.
    #[error("--pc-abilities takes six numbers, got {0}")]
    AbilityCount(usize),
    /// (ADR-0044) A `--pc-portrait` value that is not a number.
    #[error("bad --pc-portrait `{text}`")]
    Portrait {
        /// The value as given.
        text: String,
        /// Why it is not a number.
        #[source]
        source: std::num::ParseIntError,
    },
    /// (ADR-0044) A `--pc-feat` value that is not a number.
    #[error("bad --pc-feat `{text}`")]
    Feat {
        /// The value as given.
        text: String,
        /// Why it is not a number.
        #[source]
        source: std::num::ParseIntError,
    },
    /// A `--pc-abilities` entry that is not a number.
    #[error("bad --pc-abilities number `{text}`")]
    Ability {
        /// The entry as given.
        text: String,
        /// Why it is not a number.
        #[source]
        source: std::num::ParseIntError,
    },
}

impl PlayerSpec {
    /// A canonical one-line form for the run header: JSON with a fixed field
    /// order. The same spec always gives the same line.
    #[must_use]
    pub fn header(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The run-header line for this spec, without the newline: the same text
    /// the CLI and the Godot frontend print at the start of a run, so logs
    /// can be compared.
    #[must_use]
    pub fn header_line(&self) -> String {
        format!("run header: player spec {}", self.header())
    }

    /// This spec with Force powers and Force points (ADR-0028; the CLI's
    /// `--pc-power` and `--pc-force-points`). No powers and 0 points leave
    /// the spec without a `force` part.
    #[must_use]
    pub fn with_force(mut self, powers: Vec<i32>, points: i32) -> Self {
        self.force = (!powers.is_empty() || points != 0).then_some(PlayerForce { powers, points });
        self
    }

    /// The spec that the text of the player options describes. The CLI
    /// (`module load|run --pc-*`) and the Godot frontend both call this, so
    /// they cannot drift.
    ///
    /// * `classes`: each `<row|label>[:<level>]` (see [`PlayerClass`]); empty
    ///   means the default class. The limit of [`MAX_CLASSES`] distinct
    ///   classes is checked by [`PlayerSpec::build`] at load, which also
    ///   resolves labels against `classes.2da` (an unknown label is a load
    ///   error, never a fallback).
    /// * `gender`: `male` (0), `female` (1), both ignoring case, or a number.
    /// * `appearance`: a row of `appearance.2da`.
    /// * `abilities`: six numbers `STR,DEX,CON,INT,WIS,CHA`, separated by
    ///   commas (spaces around a number are ignored).
    ///
    /// # Errors
    ///
    /// [`PlayerArgsError`] for a malformed class, gender or abilities text.
    pub fn from_args<S: AsRef<str>>(
        classes: &[S],
        gender: Option<&str>,
        appearance: Option<i32>,
        abilities: Option<&str>,
    ) -> Result<Self, PlayerArgsError> {
        let classes = classes
            .iter()
            .map(|t| {
                let t = t.as_ref();
                t.parse::<PlayerClass>()
                    .map_err(|source| PlayerArgsError::Class {
                        text: t.to_owned(),
                        source,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let gender = match gender.map(str::trim) {
            None => None,
            Some(t) if t.eq_ignore_ascii_case("male") => Some(0),
            Some(t) if t.eq_ignore_ascii_case("female") => Some(1),
            Some(t) => Some(t.parse::<i32>().map_err(|source| PlayerArgsError::Gender {
                text: t.to_owned(),
                source,
            })?),
        };
        let abilities = match abilities {
            None => None,
            Some(text) => {
                let numbers = text
                    .split(',')
                    .map(|n| {
                        n.trim()
                            .parse::<i32>()
                            .map_err(|source| PlayerArgsError::Ability {
                                text: n.trim().to_owned(),
                                source,
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let Ok(six) = <[i32; 6]>::try_from(numbers.as_slice()) else {
                    return Err(PlayerArgsError::AbilityCount(numbers.len()));
                };
                Some(AbilityScores::from_array(six))
            }
        };
        Ok(Self {
            classes,
            gender,
            appearance,
            abilities,
            ..Self::default()
        })
    }

    /// This spec with the creation options of the CLI and the Godot adapter
    /// (ADR-0044): `--pc-name=First[:Last]`, `--pc-portrait=<row>` and
    /// `--pc-feat=<row>` (repeatable). A blank text is an option not given;
    /// a blank name is no name.
    ///
    /// # Errors
    ///
    /// [`PlayerArgsError`] for a portrait or feat that is not a number.
    pub fn with_creation_args<S: AsRef<str>>(
        mut self,
        name: Option<&str>,
        portrait: Option<&str>,
        feats: &[S],
    ) -> Result<Self, PlayerArgsError> {
        if let Some(text) = name {
            self.name = PlayerName::parse(text);
        }
        if let Some(text) = portrait.map(str::trim).filter(|t| !t.is_empty()) {
            self.portrait =
                Some(
                    text.parse::<i32>()
                        .map_err(|source| PlayerArgsError::Portrait {
                            text: text.to_owned(),
                            source,
                        })?,
                );
        }
        for text in feats
            .iter()
            .map(|f| f.as_ref().trim())
            .filter(|t| !t.is_empty())
        {
            let row = text
                .parse::<i32>()
                .map_err(|source| PlayerArgsError::Feat {
                    text: text.to_owned(),
                    source,
                })?;
            if !self.feats.contains(&row) {
                self.feats.push(row);
            }
        }
        Ok(self)
    }

    /// [`PlayerSpec::from_args`] with the appearance as text too (for a
    /// frontend that passes every option as a string).
    ///
    /// # Errors
    ///
    /// As [`PlayerSpec::from_args`], plus a non-numeric `appearance`.
    pub fn from_text_args<S: AsRef<str>>(
        classes: &[S],
        gender: Option<&str>,
        appearance: Option<&str>,
        abilities: Option<&str>,
    ) -> Result<Self, PlayerArgsError> {
        let appearance = appearance
            .map(|t| {
                t.trim()
                    .parse::<i32>()
                    .map_err(|source| PlayerArgsError::Appearance {
                        text: t.trim().to_owned(),
                        source,
                    })
            })
            .transpose()?;
        Self::from_args(classes, gender, appearance, abilities)
    }

    /// Builds the player's sheet (see [`PlayerSpec::build_full`], which also
    /// returns the appearance row).
    ///
    /// # Errors
    ///
    /// As [`PlayerSpec::build_full`].
    pub fn build(
        &self,
        table: Option<&ClassTable>,
        report: &mut SheetReport,
    ) -> Result<CreatureSheet, PlayerSpecError> {
        self.build_full(table, None, report).map(|b| b.sheet)
    }

    /// Builds the player. With no class given the player is the class
    /// labelled [`DEFAULT_PLAYER_CLASS_LABEL`] at level 1, else the first
    /// player class of `table` (ADR-0019 amendment 1).
    /// The gender defaults to [`DEFAULT_PLAYER_GENDER`]. The appearance is
    /// the spec's, else the first matching row of `portraits`
    /// ([`PortraitTable::player_appearance`]) for the player's gender and
    /// first class. Hit points are the full hit die plus the Constitution
    /// modifier for every level, as `cotoroid-rules` does;
    /// there is no Force-point formula, so Force points are 0.
    ///
    /// # Errors
    ///
    /// [`PlayerSpecError`] when the spec names a class the table does not
    /// have, a level out of range, or too many classes.
    pub fn build_full(
        &self,
        table: Option<&ClassTable>,
        portraits: Option<&PortraitTable>,
        report: &mut SheetReport,
    ) -> Result<BuiltPlayer, PlayerSpecError> {
        let mut sheet = CreatureSheet {
            origin: SheetOrigin::Player(self.clone()),
            gender: self.gender.unwrap_or(DEFAULT_PLAYER_GENDER),
            race: DEFAULT_PLAYER_RACE,
            appearance: self.appearance.unwrap_or(0),
            name: self.name.clone(),
            ..CreatureSheet::default()
        };
        let table = table.filter(|t| !t.is_empty());
        let mut wanted: Vec<(i32, i32)> = Vec::new();
        if self.classes.is_empty() {
            match table.and_then(ClassTable::default_player_class) {
                Some((row, fallback)) => {
                    report.player_class_fallback = fallback;
                    if let Some(t) = table.filter(|_| fallback) {
                        t.default_label()
                            .clone_into(&mut report.default_class_label);
                    }
                    wanted.push((row, 1));
                }
                None => report.player_without_class = true,
            }
        }
        for c in &self.classes {
            if !(1..=i32::from(i16::MAX)).contains(&c.level) {
                return Err(PlayerSpecError::BadLevel(c.level));
            }
            let row = match &c.class {
                ClassRef::Row(r) => {
                    if table.is_some_and(|t| t.get(*r).is_none()) || *r < 0 {
                        return Err(PlayerSpecError::UnknownRow(*r));
                    }
                    *r
                }
                ClassRef::Label(l) => {
                    let t = table.ok_or_else(|| PlayerSpecError::NoClassTable(l.clone()))?;
                    t.index_of(l)
                        .ok_or_else(|| PlayerSpecError::UnknownLabel(l.clone()))?
                }
            };
            wanted.push((row, c.level));
        }
        for (row, level) in &wanted {
            // `level` is within i16 (checked above, or 1).
            let level = i16::try_from(*level).unwrap_or(i16::MAX);
            if !sheet.add_class_levels(*row, level) && sheet.classes.len() >= MAX_CLASSES {
                return Err(PlayerSpecError::TooManyClasses(wanted.len()));
            }
        }

        sheet.abilities = match (
            self.abilities,
            sheet
                .classes
                .first()
                .and_then(|e| table?.get(e.class)?.abilities),
        ) {
            (Some(given), _) => given,
            (None, Some(class_default)) => class_default,
            (None, None) => {
                report.player_default_abilities = true;
                AbilityScores::default()
            }
        };

        // The hit-point rule is `cotoroid-rules`' (ADR-0022 decision 1);
        // the hit dice come from the core's class table.
        let con = sheet.abilities.constitution_modifier();
        let dice: Vec<(i32, u32)> = sheet
            .classes
            .iter()
            .map(|e| {
                let die = table.and_then(|t| t.get(e.class)).map_or(0, |r| r.hit_die);
                (die, u32::try_from(e.level).unwrap_or(0))
            })
            .collect();
        sheet.max_hit_points = cotoroid_rules::hit_points_from_dice(&dice, con);
        sheet.hit_points = sheet.max_hit_points;
        // The spec's skill ranks (ADR-0030).
        for &(row, ranks) in &self.skills {
            if let Ok(i) = usize::try_from(row)
                && i < MAX_SKILL_ROWS
            {
                if sheet.progression.skills.len() <= i {
                    sheet.progression.skills.resize(i + 1, 0);
                }
                sheet.progression.skills[i] = ranks.max(0);
            }
        }
        // The spec's Force powers and points (ADR-0028); without them the
        // player knows none and has 0 points (no formula).
        if let Some(force) = &self.force {
            for p in &force.powers {
                if !sheet.progression.powers.contains(p) {
                    sheet.progression.powers.push(*p);
                }
            }
            sheet.max_force_points = force.points.max(0);
            sheet.force_points = sheet.max_force_points;
        }

        let appearance = match self.appearance {
            Some(row) => Some(row),
            None => {
                let column = sheet
                    .classes
                    .first()
                    .and_then(|e| table?.get(e.class))
                    .map_or(PortraitColumn::Number, |r| {
                        PortraitColumn::for_class_label(&r.label)
                    });
                match portraits.filter(|p| !p.is_empty()) {
                    None => {
                        report.portrait_table_unavailable = true;
                        None
                    }
                    Some(p) => {
                        // (ADR-0044) A named portrait gives the body of
                        // its row; otherwise the first matching row.
                        let pick = match self.portrait {
                            Some(row) => p.get(row).and_then(|r| r.appearance_in(column)),
                            None => p.player_appearance(sheet.gender, column),
                        };
                        report.player_appearance_unmatched = pick.is_none();
                        pick
                    }
                }
            }
        };
        if let Some(row) = appearance {
            sheet.appearance = row;
        }
        Ok(BuiltPlayer { sheet, appearance })
    }
}

// ---- the world's accessors ----------------------------------------------------

impl World {
    /// The sheet of an entity (creatures and the player; `None` for every
    /// other kind and for an unknown handle).
    #[must_use]
    pub fn sheet(&self, id: EntityId) -> Option<&CreatureSheet> {
        self.entities.get(&id)?.sheet.as_ref()
    }

    pub(crate) fn sheet_mut(&mut self, id: EntityId) -> Option<&mut CreatureSheet> {
        self.entities.get_mut(&id)?.sheet.as_mut()
    }

    /// Settles the Force points of the creatures placed
    /// before the rules were installed (module loading). Nothing happens
    /// without rules or to a sheet already settled.
    pub(crate) fn settle_placed_force(&mut self) {
        let Some(rules) = self.rules.clone() else {
            return;
        };
        for sheet in self.entities.values_mut().filter_map(|e| e.sheet.as_mut()) {
            sheet.settle_template_vitality(Some(&rules));
        }
    }

    /// The level creatures met now are balanced against: the one the
    /// main character's experience reaches, taken or not.
    pub(crate) fn balance_level(&self) -> i32 {
        let Some(sheet) = self.player().and_then(|p| self.sheet(p)) else {
            return 1;
        };
        let reached = self
            .rules
            .as_deref()
            .and_then(|r| r.level_for_xp(i64::from(sheet.progression.experience)).ok())
            .and_then(|l| i32::try_from(l).ok())
            .unwrap_or(0);
        reached.max(sheet.hit_dice()).max(1)
    }

    /// Balances `id` if it has a multiplier set, its own or the one its game
    /// gives a template without the field, and was not yet met:
    /// its sheet takes what the set gives at [`Self::balance_level`]. Nothing
    /// happens a second time, for the player, or in a game without creature
    /// balance.
    pub(crate) fn settle_balance(&mut self, id: EntityId) {
        let level = self.balance_level();
        let Some(rules) = self.rules.clone() else {
            return;
        };
        let traits = rules.game_traits().filter(|t| t.creature_balance);
        let player = self.player() == Some(id);
        let Some(sheet) = self.sheet_mut(id) else {
            return;
        };
        let Some(pending) = sheet.pending_balance.take().filter(|_| !player) else {
            return;
        };
        let Some(set) = traits.and_then(|t| pending.set.or(t.absent_multiplier_set)) else {
            return;
        };
        match pending.met_at {
            Some(0) => {}
            Some(then) => sheet.balance_at(pending, set, then, false, &rules),
            None => sheet.balance_at(pending, set, level, true, &rules),
        }
    }

    /// Takes a multiplier set off a creature that joins the party
    /// (`on`), or gives it back to one that leaves.
    pub(crate) fn suspend_balance_of(&mut self, id: EntityId, on: bool) {
        if let Some(sheet) = self.sheet_mut(id) {
            sheet.suspend_balance(on);
        }
    }

    /// [`Self::settle_balance`] for every placed creature (module loading,
    /// once the rules and the player's experience are known).
    pub(crate) fn settle_balances(&mut self) {
        let ids: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| {
                e.sheet
                    .as_ref()
                    .is_some_and(|s| s.pending_balance.is_some())
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.settle_balance(id);
        }
        let locks: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| e.interact.as_ref().is_some_and(|i| i.lock.is_some()))
            .map(|(id, _)| *id)
            .collect();
        for id in locks {
            self.settle_lock_level(id);
        }
    }

    /// A placed template creature starts at its derived maximum less
    /// the template's wound ([`CreatureSheet::template_wound`]).
    /// Nothing happens a second time or for a sheet with no wound recorded.
    pub(crate) fn settle_template_current(&mut self, id: EntityId) {
        let Some(wound) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.sheet.as_mut())
            .and_then(|s| s.template_wound.take())
        else {
            return;
        };
        let Some((max, _)) = self.max_vitality(id) else {
            return;
        };
        if let Some(s) = self.entities.get_mut(&id).and_then(|e| e.sheet.as_mut()) {
            s.hit_points = max.saturating_sub(wound);
        }
    }

    /// [`Self::settle_template_current`] for every placed creature (module
    /// loading, once the rules are read).
    pub(crate) fn settle_placed_current(&mut self) {
        let ids: Vec<EntityId> = self
            .entities
            .iter()
            .filter(|(_, e)| e.sheet.as_ref().is_some_and(|s| s.template_wound.is_some()))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.settle_template_current(id);
        }
    }

    /// Gives an entity a sheet (module loading; restoring a save). `false`
    /// when the entity does not exist. A creature whose template says so
    /// starts undrawn.
    pub(crate) fn set_sheet(&mut self, id: EntityId, mut sheet: CreatureSheet) -> bool {
        match self.entities.get_mut(&id) {
            Some(e) => {
                e.hidden |= std::mem::take(&mut sheet.starts_undrawn);
                e.sheet = Some(sheet);
                true
            }
            None => false,
        }
    }

    /// Every sheet in handle order: the creature part of the saved state
    /// (ADR-0019 decision 7).
    #[must_use]
    pub fn creature_sheets(&self) -> Vec<(EntityId, CreatureSheet)> {
        self.entities
            .iter()
            .filter_map(|(id, e)| Some((*id, e.sheet.clone()?)))
            .collect()
    }

    /// Restores sheets saved by [`World::creature_sheets`]. A sheet for an
    /// entity that does not exist is skipped; the count of those is
    /// returned.
    pub fn restore_sheets(
        &mut self,
        sheets: impl IntoIterator<Item = (EntityId, CreatureSheet)>,
    ) -> usize {
        let mut skipped = 0;
        for (id, sheet) in sheets {
            if !self.set_sheet(id, sheet) {
                skipped += 1;
            }
        }
        skipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn st(fields: Vec<(&str, Value)>) -> Struct {
        let mut s = Struct::new(0xFFFF_FFFF);
        for (label, value) in fields {
            s.push(label, value);
        }
        s
    }

    fn class_entry(class: i32, level: i16) -> Struct {
        st(vec![
            ("Class", Value::Int(class)),
            ("ClassLevel", Value::Short(level)),
        ])
    }

    fn full_template() -> Struct {
        st(vec![
            (
                "ClassList",
                Value::List(vec![class_entry(1, 3), class_entry(2, 2)]),
            ),
            ("Str", Value::Byte(12)),
            ("Dex", Value::Byte(14)),
            ("Con", Value::Byte(9)),
            ("Int", Value::Byte(8)),
            ("Wis", Value::Byte(13)),
            ("Cha", Value::Byte(15)),
            ("HitPoints", Value::Short(40)),
            ("CurrentHitPoints", Value::Short(35)),
            ("MaxHitPoints", Value::Short(45)),
            ("ForcePoints", Value::Short(20)),
            ("CurrentForce", Value::Short(11)),
            ("Gender", Value::Byte(1)),
            ("Race", Value::Byte(6)),
            ("SubraceIndex", Value::Byte(2)),
            ("FactionID", Value::Word(5)),
            ("Appearance_Type", Value::Word(31)),
            ("Plot", Value::Byte(1)),
            ("Min1HP", Value::Byte(0)),
        ])
    }

    #[test]
    fn a_full_template_fills_every_field() {
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(Some(&full_template()), None, &mut report);
        assert_eq!(
            s.classes,
            vec![
                ClassEntry { class: 1, level: 3 },
                ClassEntry { class: 2, level: 2 }
            ]
        );
        assert_eq!(s.abilities.to_array(), [12, 14, 9, 8, 13, 15]);
        assert_eq!((s.hit_points, s.max_hit_points), (35, 45));
        assert_eq!((s.force_points, s.max_force_points), (11, 20));
        assert_eq!((s.gender, s.race, s.subrace), (1, 6, 2));
        assert_eq!((s.faction, s.appearance), (5, 31));
        assert!(s.plot && !s.min_one_hp);
        assert_eq!(s.origin, SheetOrigin::Template);
        assert_eq!(s.hit_dice(), 5);
        assert_eq!(report.sheets, 1);
        assert_eq!(report.with_template, 1);
        assert!(report.missing.is_empty(), "{:?}", report.missing);
    }

    #[test]
    fn missing_fields_take_defaults_and_are_counted() {
        let t = st(vec![
            ("Str", Value::Byte(16)),
            ("MaxHitPoints", Value::Short(8)),
        ]);
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(Some(&t), None, &mut report);
        assert_eq!(s.abilities.strength, 16);
        assert_eq!(s.abilities.dexterity, DEFAULT_ABILITY_SCORE);
        // The current value defaults to the maximum.
        assert_eq!((s.hit_points, s.max_hit_points), (8, 8));
        assert!(s.classes.is_empty());
        assert_eq!(report.sheets_with_default_abilities, 1);
        assert_eq!(report.sheets_without_hit_points, 0);
        assert_eq!(report.missing.get("ClassList"), Some(&1));
        assert_eq!(report.missing.get("Dex"), Some(&1));
        assert_eq!(report.missing.get("Str"), None);
        // Some but not all hit-point fields is not a miss.
        assert_eq!(report.missing.get("HitPoints"), None);
        assert_eq!(report.missing.get("CurrentHitPoints"), None);
        assert_eq!(report.missing.get("Gender"), Some(&1));
    }

    #[test]
    fn a_template_without_any_hit_point_field_is_counted_once() {
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(Some(&st(vec![])), None, &mut report);
        assert_eq!((s.hit_points, s.max_hit_points), (0, 0));
        assert!(!s.is_dead(), "no hit-point data is not dead");
        assert_eq!(report.sheets_without_hit_points, 1);
        assert_eq!(report.no_classes, 0, "no ClassList is counted as missing");
        assert_eq!(report.missing.get("ClassList"), Some(&1));
    }

    #[test]
    fn the_instance_wins_over_the_template() {
        let t = full_template();
        let i = st(vec![
            ("CurrentHitPoints", Value::Short(1)),
            ("Min1HP", Value::Byte(1)),
            ("ClassList", Value::List(vec![class_entry(0, 7)])),
        ]);
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(Some(&t), Some(&i), &mut report);
        assert_eq!(s.hit_points, 1);
        assert_eq!(s.max_hit_points, 45);
        assert!(s.min_one_hp);
        assert_eq!(s.classes, vec![ClassEntry { class: 0, level: 7 }]);
        assert!(!s.is_dead());
    }

    #[test]
    fn no_template_is_counted_without_field_noise() {
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(None, None, &mut report);
        assert_eq!(s, CreatureSheet::default());
        assert_eq!(report.without_template, 1);
        assert!(report.missing.is_empty());
    }

    #[test]
    fn class_list_oddities_are_counted() {
        let list = Value::List(vec![
            class_entry(1, 2),
            class_entry(1, 3),
            st(vec![("Class", Value::Int(4))]),
            class_entry(2, 0),
            class_entry(2, 1),
            class_entry(3, 1),
            class_entry(5, 1),
        ]);
        let t = st(vec![("ClassList", list)]);
        let mut report = SheetReport::default();
        let s = CreatureSheet::from_utc(Some(&t), None, &mut report);
        // Class 1 merges (5 levels); 2 follows; a third and a fourth class
        // are dropped (two classes at most).
        assert_eq!(
            s.classes,
            vec![
                ClassEntry { class: 1, level: 5 },
                ClassEntry { class: 2, level: 1 }
            ]
        );
        assert_eq!(report.class_entries_unreadable, 2);
        assert_eq!(report.class_entries_dropped, 2);
    }

    #[test]
    fn positions_and_levels() {
        let (s, skipped) =
            CreatureSheet::from_class_list([(2, 4), (0, 1), (9, 0), (2, 1), (1, 1), (5, 1)]);
        assert_eq!(skipped, 3, "a level-0 entry, a third and a fourth class");
        assert_eq!(s.origin, SheetOrigin::Save);
        assert_eq!(s.level_by_class(2), 5);
        assert_eq!(s.level_by_class(7), 0);
        assert_eq!(s.class_at(1), Some(2));
        assert_eq!(s.class_at(2), Some(0));
        assert_eq!(
            (s.class_at(0), s.class_at(3), s.class_at(-1)),
            (None, None, None)
        );
        assert_eq!(s.level_at(2), 1);
        assert_eq!(
            (s.level_at(0), s.level_at(4), s.level_at(i32::MIN)),
            (0, 0, 0)
        );
        assert_eq!(s.class_at(i32::MIN), None);
        assert_eq!(s.hit_dice(), 6);
    }

    #[test]
    fn ability_get_covers_exactly_six_indices() {
        let a = AbilityScores::from_array([1, 2, 3, 4, 5, 6]);
        for i in 0..ABILITY_COUNT {
            assert_eq!(a.get(i), Some(i + 1));
        }
        assert_eq!((a.get(-1), a.get(6)), (None, None));
        assert_eq!(AbilityScores::uniform(9).constitution_modifier(), -1);
        assert_eq!(AbilityScores::uniform(10).constitution_modifier(), 0);
        assert_eq!(AbilityScores::uniform(15).constitution_modifier(), 2);
    }

    fn classes_2da() -> TwoDa {
        let mut t = TwoDa::new(
            [
                "label",
                "hitdie",
                "forcedie",
                "playerclass",
                "str",
                "dex",
                "con",
                "int",
                "wis",
                "cha",
            ]
            .map(String::from)
            .to_vec(),
        );
        let row = |cells: [&str; 10]| cells.map(|c| Some(c.to_owned())).to_vec();
        t.push_row(row([
            "Alpha", "10", "0", "0", "16", "14", "14", "10", "10", "8",
        ]));
        t.push_row(row([
            "Beta", "8", "0", "1", "12", "16", "13", "14", "10", "10",
        ]));
        t.push_row(row([
            "Gamma", "6", "4", "1", "10", "10", "9", "10", "14", "12",
        ]));
        t
    }

    #[test]
    fn the_class_table_is_read_from_a_2da() {
        let t = ClassTable::from_twoda(&classes_2da());
        assert_eq!(t.len(), 3);
        assert_eq!(t.first_player_class(), Some(1));
        assert_eq!(t.index_of("GAMMA"), Some(2));
        assert_eq!(t.index_of("nope"), None);
        assert_eq!(t.get(2).map(|r| r.force_die), Some(4));
        assert_eq!(t.get(0).map(|r| r.player_class), Some(false));
        assert_eq!(t.get(3), None);
        assert_eq!(t.get(-1), None);
        assert_eq!(
            t.get(1).and_then(|r| r.abilities).map(|a| a.to_array()),
            Some([12, 16, 13, 14, 10, 10])
        );
    }

    #[test]
    fn without_a_scout_label_the_default_player_is_the_first_player_class_at_level_one() {
        let table = ClassTable::from_twoda(&classes_2da());
        let mut report = SheetReport::default();
        let s = PlayerSpec::default()
            .build(Some(&table), &mut report)
            .unwrap();
        assert_eq!(s.classes, vec![ClassEntry { class: 1, level: 1 }]);
        // Beta: d8, Constitution 13 (modifier 1): 9 hit points.
        assert_eq!((s.hit_points, s.max_hit_points), (9, 9));
        assert_eq!(s.abilities.to_array(), [12, 16, 13, 14, 10, 10]);
        assert_eq!((s.force_points, s.max_force_points), (0, 0));
        assert_eq!(
            (s.gender, s.race),
            (DEFAULT_PLAYER_GENDER, DEFAULT_PLAYER_RACE)
        );
        assert!(matches!(s.origin, SheetOrigin::Player(_)));
        assert!(!report.player_without_class && !report.player_default_abilities);
    }

    #[test]
    fn a_spec_names_classes_by_row_or_label_and_overrides_the_rest() {
        let table = ClassTable::from_twoda(&classes_2da());
        let spec = PlayerSpec {
            classes: vec!["gamma:3".parse().unwrap(), "0:2".parse().unwrap()],
            gender: Some(1),
            appearance: Some(7),
            abilities: Some(AbilityScores::from_array([8, 9, 10, 11, 12, 13])),
            force: None,
            skills: Vec::new(),
            ..PlayerSpec::default()
        };
        let mut report = SheetReport::default();
        let s = spec.build(Some(&table), &mut report).unwrap();
        assert_eq!(
            s.classes,
            vec![
                ClassEntry { class: 2, level: 3 },
                ClassEntry { class: 0, level: 2 }
            ]
        );
        // Constitution 10 gives modifier 0: 3 * 6 + 2 * 10.
        assert_eq!(s.max_hit_points, 38);
        assert_eq!((s.gender, s.appearance), (1, 7));
        assert_eq!(s.abilities.to_array(), [8, 9, 10, 11, 12, 13]);
    }

    #[test]
    fn a_spec_that_cannot_be_built_is_an_error() {
        let table = ClassTable::from_twoda(&classes_2da());
        let mut r = SheetReport::default();
        let build = |classes: &[&str], t: Option<&ClassTable>, r: &mut SheetReport| {
            PlayerSpec {
                classes: classes.iter().map(|c| c.parse().unwrap()).collect(),
                ..PlayerSpec::default()
            }
            .build(t, r)
        };
        assert_eq!(
            build(&["9"], Some(&table), &mut r),
            Err(PlayerSpecError::UnknownRow(9))
        );
        assert_eq!(
            build(&["-3"], Some(&table), &mut r),
            Err(PlayerSpecError::UnknownRow(-3))
        );
        assert_eq!(
            build(&["nope"], Some(&table), &mut r),
            Err(PlayerSpecError::UnknownLabel("nope".into()))
        );
        assert_eq!(
            build(&["beta"], None, &mut r),
            Err(PlayerSpecError::NoClassTable("beta".into()))
        );
        assert_eq!(
            build(&["0", "1", "2", "9"], None, &mut r),
            Err(PlayerSpecError::TooManyClasses(4))
        );
        let bad = PlayerSpec {
            classes: vec![PlayerClass {
                class: ClassRef::Row(0),
                level: 0,
            }],
            ..PlayerSpec::default()
        };
        assert_eq!(
            bad.build(Some(&table), &mut r),
            Err(PlayerSpecError::BadLevel(0))
        );
    }

    #[test]
    fn a_row_spec_without_a_table_is_accepted_and_the_gaps_are_counted() {
        let mut r = SheetReport::default();
        let s = PlayerSpec {
            classes: vec!["4:2".parse().unwrap()],
            ..PlayerSpec::default()
        }
        .build(None, &mut r)
        .unwrap();
        assert_eq!(s.classes, vec![ClassEntry { class: 4, level: 2 }]);
        assert_eq!(s.max_hit_points, 0);
        assert!(r.player_default_abilities);
        let d = PlayerSpec::default().build(None, &mut r).unwrap();
        assert!(d.classes.is_empty());
        assert!(r.player_without_class);
    }

    #[test]
    fn class_text_parses_and_prints() {
        let c: PlayerClass = "Soldier:5".parse().unwrap();
        assert_eq!(c.class, ClassRef::Label("soldier".into()));
        assert_eq!(c.level, 5);
        assert_eq!(c.to_string(), "soldier:5");
        assert_eq!("3".parse::<PlayerClass>().unwrap().level, 1);
        assert_eq!("3:12".parse::<PlayerClass>().unwrap().to_string(), "3:12");
        assert_eq!("".parse::<PlayerClass>(), Err(PlayerClassParseError::Empty));
        assert_eq!(
            ":2".parse::<PlayerClass>(),
            Err(PlayerClassParseError::Empty)
        );
        assert_eq!(
            "a:0".parse::<PlayerClass>(),
            Err(PlayerClassParseError::BadLevel("0".into()))
        );
        assert_eq!(
            "a:x".parse::<PlayerClass>(),
            Err(PlayerClassParseError::BadLevel("x".into()))
        );
        assert_eq!(
            "a:99999".parse::<PlayerClass>(),
            Err(PlayerClassParseError::BadLevel("99999".into()))
        );
        assert!(matches!(
            "a b".parse::<PlayerClass>(),
            Err(PlayerClassParseError::BadLabel(_))
        ));
    }

    #[test]
    fn the_sheet_and_the_spec_round_trip_through_serde() {
        let table = ClassTable::from_twoda(&classes_2da());
        let spec = PlayerSpec {
            classes: vec!["beta:2".parse().unwrap()],
            gender: Some(1),
            appearance: None,
            abilities: None,
            force: None,
            skills: Vec::new(),
            ..PlayerSpec::default()
        };
        let sheet = spec
            .build(Some(&table), &mut SheetReport::default())
            .unwrap();
        let json = serde_json::to_string(&sheet).unwrap();
        let back: CreatureSheet = serde_json::from_str(&json).unwrap();
        assert_eq!(back, sheet);
        let spec_back: PlayerSpec = serde_json::from_str(&spec.header()).unwrap();
        assert_eq!(spec_back, spec);
        // A partly written sheet reads with defaults for the rest.
        let partial: CreatureSheet = serde_json::from_str(r#"{"gender":1}"#).unwrap();
        assert_eq!(partial.gender, 1);
        assert_eq!(partial.abilities, AbilityScores::default());
    }

    #[test]
    fn the_header_line_is_stable_and_distinguishes_specs() {
        let a = PlayerSpec::default();
        let b = PlayerSpec {
            classes: vec!["1:2".parse().unwrap()],
            ..PlayerSpec::default()
        };
        assert_eq!(a.header(), PlayerSpec::default().header());
        assert_ne!(a.header(), b.header());
    }

    // ---- the text form of the player options ----

    const NO_CLASSES: &[&str] = &[];

    #[test]
    fn no_options_is_the_default_spec() {
        assert_eq!(
            PlayerSpec::from_args(NO_CLASSES, None, None, None).unwrap(),
            PlayerSpec::default()
        );
        assert_eq!(
            PlayerSpec::from_text_args(NO_CLASSES, None, None, None).unwrap(),
            PlayerSpec::default()
        );
    }

    #[test]
    fn args_give_rows_labels_levels_and_a_multiclass() {
        let s = PlayerSpec::from_args(
            &["Soldier:2", "5", "scout:3"],
            Some("Female"),
            Some(12),
            Some("10,11,12,13,14,15"),
        )
        .unwrap();
        let printed: Vec<String> = s.classes.iter().map(ToString::to_string).collect();
        assert_eq!(printed, ["soldier:2", "5:1", "scout:3"]);
        assert_eq!((s.gender, s.appearance), (Some(1), Some(12)));
        assert_eq!(s.abilities.unwrap().to_array(), [10, 11, 12, 13, 14, 15]);
        // Owned strings work as well as `&str`.
        let owned = vec![String::from("beta:4")];
        let s = PlayerSpec::from_args(&owned, None, None, None).unwrap();
        assert_eq!(s.classes[0].to_string(), "beta:4");
    }

    #[test]
    fn gender_is_a_word_or_a_number() {
        let g = |t| {
            PlayerSpec::from_args(NO_CLASSES, Some(t), None, None)
                .map(|s| s.gender)
                .map_err(|e| e.to_string())
        };
        assert_eq!(g("male"), Ok(Some(0)));
        assert_eq!(g("MALE"), Ok(Some(0)));
        assert_eq!(g(" female "), Ok(Some(1)));
        assert_eq!(g("4"), Ok(Some(4)));
        assert_eq!(g("-1"), Ok(Some(-1)));
        assert_eq!(g("x"), Err("bad --pc-gender `x`".into()));
        assert_eq!(g(""), Err("bad --pc-gender ``".into()));
        assert_eq!(g("1.5"), Err("bad --pc-gender `1.5`".into()));
    }

    #[test]
    fn abilities_are_six_numbers() {
        let a = |t| PlayerSpec::from_args(NO_CLASSES, None, None, Some(t));
        assert_eq!(
            a(" 12, 16 ,12,14,12,10")
                .unwrap()
                .abilities
                .unwrap()
                .to_array(),
            [12, 16, 12, 14, 12, 10]
        );
        assert_eq!(a("1,2,3"), Err(PlayerArgsError::AbilityCount(3)));
        assert_eq!(
            a("1,2,3,4,5,6,7").unwrap_err().to_string(),
            "--pc-abilities takes six numbers, got 7"
        );
        assert_eq!(
            a("").unwrap_err().to_string(),
            "bad --pc-abilities number ``"
        );
        assert_eq!(
            a("1,2,3,4,5,x").unwrap_err().to_string(),
            "bad --pc-abilities number `x`"
        );
        assert!(a("1,2,3,4,5,6,").is_err());
    }

    #[test]
    fn a_bad_class_names_the_value_and_the_reason() {
        let e = PlayerSpec::from_args(&["ok", "a:0"], None, None, None).unwrap_err();
        assert_eq!(e.to_string(), "bad --pc-class `a:0`");
        assert_eq!(
            std::error::Error::source(&e).unwrap().to_string(),
            PlayerClassParseError::BadLevel("0".into()).to_string()
        );
        assert!(PlayerSpec::from_args(&[""], None, None, None).is_err());
        assert!(PlayerSpec::from_args(&["a b"], None, None, None).is_err());
    }

    #[test]
    fn text_appearance_is_a_number() {
        let s = PlayerSpec::from_text_args(NO_CLASSES, None, Some(" 7 "), None).unwrap();
        assert_eq!(s.appearance, Some(7));
        assert_eq!(
            PlayerSpec::from_text_args(NO_CLASSES, None, Some("x"), None)
                .unwrap_err()
                .to_string(),
            "bad --pc-appearance `x`"
        );
        assert!(PlayerSpec::from_text_args(NO_CLASSES, None, Some(""), None).is_err());
    }

    #[test]
    fn the_limit_of_two_classes_and_unknown_labels_fail_at_build() {
        let table = ClassTable::from_twoda(&classes_2da());
        let build = |classes: &[&str]| {
            PlayerSpec::from_args(classes, None, None, None)
                .unwrap()
                .build(Some(&table), &mut SheetReport::default())
        };
        // The text parses; the table decides.
        assert!(build(&["alpha:1", "beta:1"]).is_ok());
        // A repeated class merges and does not count twice.
        assert!(build(&["alpha:1", "beta:1", "alpha:2"]).is_ok());
        // Three distinct classes do not fit.
        assert_eq!(
            build(&["alpha:1", "beta:1", "gamma:1"]),
            Err(PlayerSpecError::TooManyClasses(3))
        );
        // Nor do three rows without a table (rows are taken as given).
        let three = PlayerSpec::from_args(&["0", "1", "2"], None, None, None).unwrap();
        assert_eq!(
            three.build(None, &mut SheetReport::default()),
            Err(PlayerSpecError::TooManyClasses(3))
        );
        assert_eq!(
            build(&["nope"]),
            Err(PlayerSpecError::UnknownLabel("nope".into()))
        );
    }
    // ---- the default player (ADR-0019 amendment 1) ------

    /// A `classes.2da` where the default label is not the first player class:
    /// row 0 is not a player class, rows 1 to 6 are.
    fn chargen_classes_2da() -> TwoDa {
        let mut t = TwoDa::new(
            [
                "label",
                "hitdie",
                "forcedie",
                "playerclass",
                "str",
                "dex",
                "con",
                "int",
                "wis",
                "cha",
            ]
            .map(String::from)
            .to_vec(),
        );
        let row = |cells: [&str; 10]| cells.map(|c| Some(c.to_owned())).to_vec();
        for cells in [
            ["Droid", "12", "0", "0", "10", "10", "10", "10", "10", "10"],
            ["Soldier", "10", "0", "1", "16", "14", "14", "10", "10", "8"],
            ["Scout", "8", "0", "1", "12", "16", "13", "14", "10", "10"],
            [
                "Scoundrel",
                "6",
                "0",
                "1",
                "10",
                "14",
                "10",
                "14",
                "10",
                "14",
            ],
            [
                "JediGuardian",
                "10",
                "4",
                "1",
                "14",
                "14",
                "14",
                "10",
                "12",
                "10",
            ],
            [
                "JediConsular",
                "6",
                "4",
                "1",
                "10",
                "10",
                "10",
                "12",
                "16",
                "14",
            ],
            [
                "Unlisted", "8", "0", "1", "10", "10", "10", "10", "10", "10",
            ],
        ] {
            t.push_row(row(cells));
        }
        t
    }

    const SCOUT_ROW: i32 = 2;

    /// A `portraits.2da`: row 0 is not for the player (a decoy that comes
    /// first), rows 1 to 4 are; row 2 has no readable large build.
    fn portraits_2da() -> TwoDa {
        let mut t = TwoDa::new(
            [
                "baseresref",
                "sex",
                "appearancenumber",
                "appearance_s",
                "appearance_l",
                "forpc",
            ]
            .map(String::from)
            .to_vec(),
        );
        let row = |cells: [&str; 6]| cells.map(|c| (c != "****").then(|| c.to_owned())).to_vec();
        for cells in [
            ["p0", "1", "900", "901", "902", "0"],
            ["p1", "0", "10", "11", "12", "1"],
            ["p2", "1", "20", "21", "****", "1"],
            ["p3", "1", "30", "31", "32", "1"],
            ["p4", "0", "40", "41", "42", "1"],
        ] {
            t.push_row(row(cells));
        }
        t
    }

    fn built(spec: &PlayerSpec) -> (BuiltPlayer, SheetReport) {
        let classes = ClassTable::from_twoda(&chargen_classes_2da());
        let portraits = PortraitTable::from_twoda(&portraits_2da());
        let mut report = SheetReport::default();
        let b = spec
            .build_full(Some(&classes), Some(&portraits), &mut report)
            .unwrap();
        (b, report)
    }

    #[test]
    fn the_default_player_is_the_scout_row_found_by_label() {
        let (b, report) = built(&PlayerSpec::default());
        // Row 2, not the first player class (row 1).
        assert_eq!(
            b.sheet.classes,
            vec![ClassEntry {
                class: SCOUT_ROW,
                level: 1
            }]
        );
        // d8 and Constitution 13 (modifier +1).
        assert_eq!((b.sheet.hit_points, b.sheet.max_hit_points), (9, 9));
        assert_eq!(b.sheet.abilities.to_array(), [12, 16, 13, 14, 10, 10]);
        assert_eq!((b.sheet.force_points, b.sheet.max_force_points), (0, 0));
        assert_eq!(b.sheet.race, DEFAULT_PLAYER_RACE);
        assert!(matches!(b.sheet.origin, SheetOrigin::Player(_)));
        assert_eq!(report, SheetReport::default(), "nothing to note");
        assert!(report.header_notes().is_empty());
    }

    #[test]
    fn the_default_player_is_female() {
        const GENDER_FEMALE: i32 = 1;
        assert_eq!(DEFAULT_PLAYER_GENDER, GENDER_FEMALE);
        let (b, _) = built(&PlayerSpec::default());
        assert_eq!(b.sheet.gender, GENDER_FEMALE);
        // The first female player portrait, in the number column.
        assert_eq!(b.appearance, Some(20));
        assert_eq!(b.sheet.appearance, 20);
        // A spec that sets only the class is still female.
        let (b, _) = built(&PlayerSpec::from_args(&["soldier"], None, None, None).unwrap());
        assert_eq!(b.sheet.gender, GENDER_FEMALE);
        // An explicit gender wins.
        let (b, _) = built(&PlayerSpec::from_args(NO_CLASSES, Some("male"), None, None).unwrap());
        assert_eq!(b.sheet.gender, 0);
        assert_eq!(b.appearance, Some(10));
    }

    #[test]
    fn the_default_label_is_matched_ignoring_case_and_never_by_row() {
        let mut t = chargen_classes_2da();
        // Moved to the end and renamed in upper case: still found.
        let scout = t.rows.remove(2);
        t.rows.push(scout);
        t.rows.last_mut().unwrap().cells[0] = Some("SCOUT".to_owned());
        let table = ClassTable::from_twoda(&t);
        assert_eq!(
            table.default_player_class(),
            Some((6, false)),
            "the last row, found by label"
        );
    }

    #[test]
    fn without_a_scout_row_the_default_is_the_first_player_class_and_is_noted() {
        let mut t = chargen_classes_2da();
        t.rows[2].cells[0] = Some("NotTheLabel".to_owned());
        let classes = ClassTable::from_twoda(&t);
        assert_eq!(classes.default_player_class(), Some((1, true)));
        let mut report = SheetReport::default();
        let b = PlayerSpec::default()
            .build_full(Some(&classes), None, &mut report)
            .unwrap();
        assert_eq!(b.sheet.classes, vec![ClassEntry { class: 1, level: 1 }]);
        assert!(report.player_class_fallback);
        assert!(!report.player_without_class);
        let notes = report.header_notes();
        assert_eq!(
            notes.len(),
            2,
            "the class fallback and the missing table: {notes:?}"
        );
        assert!(notes[0].contains("first player class"), "{notes:?}");
        // An explicit class does not use the default and does not note it.
        let mut report = SheetReport::default();
        PlayerSpec::from_args(&["soldier"], None, None, None)
            .unwrap()
            .build_full(Some(&classes), None, &mut report)
            .unwrap();
        assert!(!report.player_class_fallback);
        // No player class at all: an empty class list, as before.
        let mut none = chargen_classes_2da();
        for r in &mut none.rows {
            r.cells[3] = Some("0".to_owned());
        }
        none.rows[2].cells[0] = Some("Other".to_owned());
        let mut report = SheetReport::default();
        let b = PlayerSpec::default()
            .build_full(Some(&ClassTable::from_twoda(&none)), None, &mut report)
            .unwrap();
        assert!(b.sheet.classes.is_empty());
        assert!(report.player_without_class && !report.player_class_fallback);
    }

    /// Every class of the fixture and every gender: the column per class
    /// (scoundrel and consular small, soldier and guardian large, anything
    /// else the number column) and the first usable `forpc` row of the sex.
    #[test]
    fn the_appearance_pick_covers_every_class_and_gender() {
        // Female: row p2 (large unreadable, so the large build comes from
        // p3). Male: p1. Genders 2 and -1 have no row.
        let expected: [(&str, [Option<i32>; 4]); 6] = [
            // class label, [male, female, gender 2, gender -1]
            ("soldier", [Some(12), Some(32), None, None]),
            ("scout", [Some(10), Some(20), None, None]),
            ("scoundrel", [Some(11), Some(21), None, None]),
            ("jediguardian", [Some(12), Some(32), None, None]),
            ("jediconsular", [Some(11), Some(21), None, None]),
            ("unlisted", [Some(10), Some(20), None, None]),
        ];
        for (label, picks) in expected {
            for (gender, want) in [0, 1, 2, -1].into_iter().zip(picks) {
                let spec = PlayerSpec {
                    classes: vec![label.parse().unwrap()],
                    gender: Some(gender),
                    ..PlayerSpec::default()
                };
                let (b, report) = built(&spec);
                assert_eq!(b.appearance, want, "{label} gender {gender}");
                assert_eq!(report.player_appearance_unmatched, want.is_none());
                assert_eq!(b.sheet.appearance, want.unwrap_or(0));
            }
        }
        // Only the first class decides the body.
        let spec = PlayerSpec::from_args(&["soldier:1", "scout:1"], None, None, None).unwrap();
        assert_eq!(built(&spec).0.appearance, Some(32));
        // A player without a class (a profile with no player class) takes
        // the number column.
        let mut none = chargen_classes_2da();
        for r in &mut none.rows {
            r.cells[3] = Some("0".to_owned());
        }
        none.rows[2].cells[0] = Some("Other".to_owned());
        let classes = ClassTable::from_twoda(&none);
        let portraits = PortraitTable::from_twoda(&portraits_2da());
        let b = PlayerSpec::default()
            .build_full(
                Some(&classes),
                Some(&portraits),
                &mut SheetReport::default(),
            )
            .unwrap();
        assert!(b.sheet.classes.is_empty());
        assert_eq!(b.appearance, Some(20));
    }

    #[test]
    fn the_portrait_pick_skips_rows_not_for_the_player_and_takes_table_order() {
        let p = PortraitTable::from_twoda(&portraits_2da());
        assert_eq!(p.len(), 5);
        // Row 0 (not forpc, female) is skipped; row 2 comes before row 3.
        assert_eq!(p.player_appearance(1, PortraitColumn::Number), Some(20));
        assert_eq!(p.player_appearance(1, PortraitColumn::Small), Some(21));
        // Unreadable large build in row 2: the next row with one.
        assert_eq!(p.player_appearance(1, PortraitColumn::Large), Some(32));
        assert_eq!(p.player_appearance(0, PortraitColumn::Large), Some(12));
        assert_eq!(p.player_appearance(3, PortraitColumn::Number), None);
        assert_eq!(
            PortraitTable::default().player_appearance(1, PortraitColumn::Number),
            None
        );
        assert_eq!(
            PortraitColumn::for_class_label("SoLdIeR"),
            PortraitColumn::Large
        );
        assert_eq!(
            PortraitColumn::for_class_label("scout"),
            PortraitColumn::Number
        );
        assert_eq!(PortraitColumn::for_class_label(""), PortraitColumn::Number);
    }

    #[test]
    fn an_explicit_appearance_wins_over_the_pick() {
        let spec = PlayerSpec::from_args(&["soldier"], Some("male"), Some(7), None).unwrap();
        let (b, report) = built(&spec);
        assert_eq!(b.appearance, Some(7));
        assert_eq!(b.sheet.appearance, 7);
        assert!(!report.player_appearance_unmatched && !report.portrait_table_unavailable);
        // Row 0 is explicit too, not "unset".
        let spec = PlayerSpec::from_args(NO_CLASSES, None, Some(0), None).unwrap();
        assert_eq!(built(&spec).0.appearance, Some(0));
        // An explicit appearance needs no portraits table and does not note
        // its absence.
        let classes = ClassTable::from_twoda(&chargen_classes_2da());
        let mut report = SheetReport::default();
        let b = spec.build_full(Some(&classes), None, &mut report).unwrap();
        assert_eq!(b.appearance, Some(0));
        assert!(!report.portrait_table_unavailable);
    }

    #[test]
    fn without_a_portrait_table_the_player_has_no_appearance_and_it_is_noted() {
        let classes = ClassTable::from_twoda(&chargen_classes_2da());
        for table in [None, Some(PortraitTable::default())] {
            let mut report = SheetReport::default();
            let b = PlayerSpec::default()
                .build_full(Some(&classes), table.as_ref(), &mut report)
                .unwrap();
            assert_eq!(b.appearance, None);
            assert_eq!(b.sheet.appearance, 0);
            assert!(report.portrait_table_unavailable);
            assert!(report.header_notes()[0].contains("portraits.2da"));
        }
        // `build` is `build_full` without portraits.
        let mut report = SheetReport::default();
        let s = PlayerSpec::default()
            .build(Some(&classes), &mut report)
            .unwrap();
        assert_eq!(s.appearance, 0);
    }

    #[test]
    fn the_same_spec_builds_the_same_player_and_header() {
        let a = built(&PlayerSpec::default());
        let b = built(&PlayerSpec::default());
        assert_eq!(a, b);
        // The header carries only what was asked for: the derived class,
        // gender and appearance are in the sheet.
        assert_eq!(
            PlayerSpec::default().header(),
            r#"{"classes":[],"gender":null,"appearance":null,"abilities":null}"#
        );
    }
}

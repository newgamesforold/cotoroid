// SPDX-License-Identifier: GPL-3.0-or-later

//! Character creation in the core (ADR-0044): the opt-in
//! creation check of a player spec ([`PlayerSpec::check_creation`]) and the
//! pure creation query ([`creation_view`]). Neither needs a world: they read
//! the rules tables, the profile's `classes.2da` and `portraits.2da`, the
//! name filter and, for row names, an optional talk table.
//!
//! * **One builder with level-up.** The level 0 to 1 step of the query is
//!   [`LevelUpOptionsView`], built by the same function as
//!   [`crate::World::level_up_options`]
//!   (`player_screens::level_up_options_for`), so creation and level-up
//!   cannot disagree about skill points, costs, caps and feat picks.
//! * **One build with the module load.** The preview sheet is
//!   [`PlayerSpec::build_full`] followed by
//!   [`crate::effects::progression::fill_player_sheet`] with its level-1
//!   picks, exactly what the module load does with a fresh spec.
//! * **The rules** (provisional, ADR-0044): the point buy
//!   of `cotoroid_rules::creation`, the first level's skill budget, class
//!   skills at 1 a rank to 4 and cross-class skills at 2 a rank to 2, the
//!   level-1 feat picks of `featgain` from `<code>_list` 0 or 1 (regular) or
//!   1 or 2 (bonus), and the name rules of [`MAX_NAME_CHARS`] and
//!   [`NameFilter`].
//!
//! The creation classes are a named constant of class labels
//! ([`CREATION_CLASS_LABELS`]): data about the original's class screen,
//! beside the per-class portrait column rule
//! ([`crate::creature::PortraitColumn::for_class_label`]), not story.

use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::{EntityId, LevelUpOptionsView, RowText};
use cotoroid_rules::levelup::BuildStats;
use cotoroid_rules::{
    Bonus, ClassId, ClassLevel, DeriveInput, FeatId, FeatRefusal, POINT_BUY_MAX, POINT_BUY_MIN,
    POINT_BUY_POOL, PickState, RulesTables, Saves, SkillId, ability_modifier, ability_score_cost,
    ability_step_cost, point_buy_cost,
};
use serde::Serialize;

use crate::creature::{
    AbilityScores, ClassRef, ClassTable, CreatureSheet, DEFAULT_PLAYER_GENDER, DEFAULT_PLAYER_RACE,
    PlayerName, PlayerSpec, PortraitColumn, PortraitTable, SheetOrigin, SheetReport,
};
use crate::dialogue::TalkTable;
use crate::effects::progression::{fill_player_sheet, granted_feats};
use crate::effects::rules::{Passive, passives_held};
use crate::player_screens::{class_row_text, feat_row_text, level_up_options_for};

/// The `classes.2da` labels KotOR I's class screen offers (lowercase,
/// matched ignoring ASCII case; KotOR II's are in
/// [`cotoroid_resources::GameTraits::creation_class_labels`], read through [`ClassTable`]). `playerclass` alone is not enough: the
/// Jedi classes and a minion row carry it too (a mod's
/// extra class is possible).
pub const CREATION_CLASS_LABELS: &[&str] = &["soldier", "scout", "scoundrel"];

/// The longest full name accepted, in characters (xoreos says 18
/// "according to the original game").
pub const MAX_NAME_CHARS: usize = 18;

/// The entity id a creation view carries in its [`LevelUpOptionsView`]: the
/// query has no world, so no actor.
pub const CREATION_ACTOR: EntityId = EntityId::new(0, 0);

/// Whether a `classes.2da` label is one of [`CREATION_CLASS_LABELS`] (KotOR I's;
/// [`ClassTable::is_creation_class_label`] answers for the game in play).
#[must_use]
pub fn is_creation_class_label(label: &str) -> bool {
    CREATION_CLASS_LABELS
        .iter()
        .any(|l| l.eq_ignore_ascii_case(label.trim()))
}

// ---- the name filter ------------------------------------------------------------

/// The names character creation refuses (`namefilter.2da`): a list
/// of lowercase strings. A name is refused when its lowercase full name
/// **contains** an entry anywhere (a substring match, which also covers a
/// whole word). The substring rule is the stricter of the two the design
/// allowed; the original's rule is not yet confirmed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameFilter {
    entries: Vec<String>,
}

impl NameFilter {
    /// A filter of these entries (trimmed, lowercased; blanks dropped).
    #[must_use]
    pub fn new<S: AsRef<str>>(entries: &[S]) -> Self {
        let mut out: Vec<String> = Vec::new();
        for e in entries {
            let e = e.as_ref().trim().to_lowercase();
            if !e.is_empty() && !out.contains(&e) {
                out.push(e);
            }
        }
        Self { entries: out }
    }

    /// Reads `namefilter.2da`: every non-blank cell of every column, in row
    /// then column order.
    #[must_use]
    pub fn from_twoda(table: &TwoDa) -> Self {
        let mut cells = Vec::new();
        for row in 0..table.row_count() {
            for column in 0..table.columns.len() {
                if let Some(v) = table
                    .cell(row, column)
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && *v != "****")
                {
                    cells.push(v.to_owned());
                }
            }
        }
        Self::new(&cells)
    }

    /// The entries.
    #[must_use]
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// Whether `name` is refused.
    #[must_use]
    pub fn refuses(&self, name: &str) -> bool {
        let lower = name.to_lowercase();
        self.entries.iter().any(|e| lower.contains(e.as_str()))
    }
}

// ---- issues ---------------------------------------------------------------------

/// Why a spec is not a legal created character ([`PlayerSpec::check_creation`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[non_exhaustive]
pub enum CreationIssue {
    /// More than one class.
    #[error("creation gives one class, the spec names {0}")]
    MultipleClasses(usize),
    /// A level other than 1.
    #[error("creation gives level 1, the spec asks for level {0}")]
    NotLevelOne(i32),
    /// A class the tables do not have (or no default class).
    #[error("the class is not in classes.2da")]
    UnknownClass,
    /// A class that is not one of [`CREATION_CLASS_LABELS`].
    #[error("class row {0} is not a creation class")]
    NotACreationClass(i32),
    /// A gender other than male (0) or female (1).
    #[error("gender {0} is not male or female")]
    BadGender(i32),
    /// An ability score outside the point-buy range.
    #[error("ability {ability} is {score}, outside {POINT_BUY_MIN} to {POINT_BUY_MAX}")]
    AbilityOutOfRange {
        /// `ABILITY_*` index (0 strength to 5 charisma).
        ability: u8,
        /// The score.
        score: i32,
    },
    /// The scores cost more than the pool.
    #[error("the abilities cost {cost} points, {POINT_BUY_POOL} are available")]
    PointBuyOverBudget {
        /// What the scores cost.
        cost: i32,
    },
    /// A skill the class cannot train (or no such row).
    #[error("skill row {0} cannot be trained by the class")]
    SkillNotTrainable(i32),
    /// More ranks than the cap (or negative ranks).
    #[error("skill row {skill} has {ranks} ranks, the cap is {cap}")]
    SkillOverCap {
        /// The skill row.
        skill: i32,
        /// The ranks named.
        ranks: i32,
        /// The cap at level 1.
        cap: i32,
    },
    /// The skills cost more than the first level's points.
    #[error("the skills cost {cost} points, {points} are available")]
    SkillsOverBudget {
        /// What the ranks cost.
        cost: i32,
        /// The budget.
        points: i32,
    },
    /// More feats than the level-1 picks.
    #[error("{picked} feats named, the class has {picks} picks at level 1")]
    TooManyFeats {
        /// Feats named.
        picked: usize,
        /// Picks available (regular plus bonus).
        picks: i32,
    },
    /// A feat the pick cannot take, with the reason.
    #[error("feat row {feat} cannot be picked: {reason:?}")]
    FeatNotPickable {
        /// The feat row.
        feat: i32,
        /// The first reason.
        reason: FeatRefusal,
    },
    /// No such portrait row.
    #[error("portrait row {0} is not in portraits.2da")]
    PortraitUnknown(i32),
    /// A portrait not offered to the player (`forpc`).
    #[error("portrait row {0} is not offered to the player")]
    PortraitNotForPlayer(i32),
    /// A portrait of the other sex.
    #[error("portrait row {0} is for the other sex")]
    PortraitWrongSex(i32),
    /// A portrait whose race is not the player's (human).
    #[error("portrait row {0} is not human")]
    PortraitNotHuman(i32),
    /// A portrait with no body for the class's build column.
    #[error("portrait row {0} has no body for the class")]
    PortraitNoBody(i32),
    /// An explicit appearance row (creation picks the body by portrait).
    #[error("creation picks the body by portrait, not by appearance row")]
    AppearanceGiven,
    /// Force powers or points (creation gives none).
    #[error("creation gives no Force powers or points")]
    ForceGiven,
    /// No name.
    #[error("the character has no name")]
    NameMissing,
    /// An empty first name.
    #[error("the first name is empty")]
    NameEmpty,
    /// A part with spaces around it.
    #[error("the name has spaces before or after a part")]
    NameNotTrimmed,
    /// Control characters.
    #[error("the name has characters that cannot be printed")]
    NameNotPrintable,
    /// Too long.
    #[error("the name has {0} characters, at most {MAX_NAME_CHARS} are allowed")]
    NameTooLong(usize),
    /// Matched by `namefilter.2da`.
    #[error("the name is refused by the name filter")]
    NameFiltered,
}

/// The issues of a name ([`MAX_NAME_CHARS`], printable, trimmed, a first
/// name, not filtered); empty when it is accepted.
#[must_use]
pub fn name_issues(name: &PlayerName, filter: &NameFilter) -> Vec<CreationIssue> {
    let mut out = Vec::new();
    if name.first.trim().is_empty() {
        out.push(CreationIssue::NameEmpty);
    }
    if name.first.trim() != name.first || name.last.trim() != name.last {
        out.push(CreationIssue::NameNotTrimmed);
    }
    let full = name.full();
    if full.chars().any(char::is_control) {
        out.push(CreationIssue::NameNotPrintable);
    }
    let chars = full.chars().count();
    if chars > MAX_NAME_CHARS {
        out.push(CreationIssue::NameTooLong(chars));
    }
    if filter.refuses(&full) {
        out.push(CreationIssue::NameFiltered);
    }
    out
}

// ---- shared resolution ----------------------------------------------------------

/// The numbers the level-1 feat requirements read: the scores and the base
/// attack bonus of one level in `class`.
fn level_one_stats(rules: &RulesTables, class: ClassId, abilities: [i32; 6]) -> BuildStats {
    BuildStats {
        abilities,
        attack_bonus: rules
            .base_attack_bonus(&[ClassLevel::new(class, 1)])
            .unwrap_or(0),
    }
}

fn class_id(row: i32) -> Option<ClassId> {
    u32::try_from(row).ok().map(ClassId)
}

fn row_of(id: u32) -> i32 {
    i32::try_from(id).unwrap_or(i32::MAX)
}

/// The class a spec takes its level in, resolved against the rules tables:
/// the first class named (by row or label), else the default player class
/// (the game's default label, else the first player class).
fn spec_class(rules: &RulesTables, spec: &PlayerSpec, default_label: &str) -> Option<ClassId> {
    match spec.classes.first().map(|c| &c.class) {
        Some(ClassRef::Row(r)) => class_id(*r).filter(|c| rules.classes.get(*c).is_some()),
        Some(ClassRef::Label(l)) => rules
            .classes
            .iter()
            .find(|c| c.label.eq_ignore_ascii_case(l))
            .map(|c| c.id),
        None => rules
            .classes
            .iter()
            .find(|c| c.label.eq_ignore_ascii_case(default_label))
            .or_else(|| rules.classes.iter().find(|c| c.player_class))
            .map(|c| c.id),
    }
}

fn class_defaults(rules: &RulesTables, class: ClassId) -> Option<[i32; 6]> {
    let a = rules.classes.get(class)?.abilities;
    Some([a.str, a.dex, a.con, a.int, a.wis, a.cha])
}

/// The spec's abilities, else its class's defaults, else 10 each.
fn spec_abilities(rules: &RulesTables, spec: &PlayerSpec, class: Option<ClassId>) -> [i32; 6] {
    spec.abilities.map_or_else(
        || {
            class
                .and_then(|c| class_defaults(rules, c))
                .unwrap_or([crate::creature::DEFAULT_ABILITY_SCORE; 6])
        },
        |a| a.to_array(),
    )
}

/// The first level's skill budget at `abilities`.
fn skill_budget(rules: &RulesTables, class: ClassId, abilities: [i32; 6]) -> i32 {
    rules
        .skill_points_for_level(class, ability_modifier(abilities[3]), true)
        .unwrap_or(0)
}

fn set_ranks(ranks: &mut Vec<i32>, skill: usize, n: i32) {
    if ranks.len() <= skill {
        ranks.resize(skill + 1, 0);
    }
    ranks[skill] = ranks[skill].saturating_add(n);
}

/// The ranks the built player will hold: the spec's, else the template's.
fn level_one_ranks(
    rules: &RulesTables,
    spec: &PlayerSpec,
    class: ClassId,
    abilities: [i32; 6],
) -> Vec<i32> {
    let mut ranks = Vec::new();
    if spec.skills.is_empty() {
        let budget = skill_budget(rules, class, abilities);
        for (skill, n) in rules.auto_skill_picks_template(class, 1, &[], budget) {
            set_ranks(&mut ranks, skill.index(), i32::try_from(n).unwrap_or(0));
        }
    } else {
        for (row, n) in &spec.skills {
            if let Ok(i) = usize::try_from(*row)
                && i < crate::creature::MAX_SKILL_ROWS
            {
                set_ranks(&mut ranks, i, (*n).max(0));
            }
        }
    }
    ranks
}

fn granted_at_level_one(rules: &RulesTables, class: ClassId) -> Vec<i32> {
    granted_feats(rules, &[(row_of(class.0), 1)])
}

// ---- the check -------------------------------------------------------------------

impl PlayerSpec {
    /// Whether this spec is a legal created character (ADR-0044). **Opt-in:** a spec from the CLI stays a tool input
    /// (ADR-0019 decision 3); the creator calls this before Play and when a
    /// build code is pasted, and sets `creation` on a spec that passes.
    ///
    /// Checked: one class, level 1, a creation class; gender male or
    /// female; the point buy; the named skills against the first level's
    /// budget, cost and cap (an empty list takes the template, which is
    /// legal); the named feats against the level-1 picks and their
    /// prerequisites (granted feats held, the skills above counted); the
    /// portrait (`forpc`, the sex, human, a body in the class's column); no
    /// explicit appearance row and no Force; a name by [`name_issues`].
    ///
    /// # Errors
    ///
    /// Every issue found, in that order.
    pub fn check_creation(
        &self,
        rules: &RulesTables,
        portraits: &PortraitTable,
        name_filter: &NameFilter,
    ) -> Result<(), Vec<CreationIssue>> {
        self.check_creation_in(&ClassTable::default(), rules, portraits, name_filter)
    }

    /// [`PlayerSpec::check_creation`] for the game `classes` belongs to: its
    /// creation classes and default player class.
    ///
    /// # Errors
    ///
    /// Every issue found, in the order of `check_creation`.
    pub fn check_creation_in(
        &self,
        classes: &ClassTable,
        rules: &RulesTables,
        portraits: &PortraitTable,
        name_filter: &NameFilter,
    ) -> Result<(), Vec<CreationIssue>> {
        let mut issues = Vec::new();
        if self.classes.len() > 1 {
            issues.push(CreationIssue::MultipleClasses(self.classes.len()));
        }
        if let Some(c) = self.classes.first()
            && c.level != 1
        {
            issues.push(CreationIssue::NotLevelOne(c.level));
        }
        let class = spec_class(rules, self, classes.default_label());
        match class.and_then(|c| rules.classes.get(c)) {
            None => issues.push(CreationIssue::UnknownClass),
            Some(row) if !classes.is_creation_class_label(&row.label) => {
                issues.push(CreationIssue::NotACreationClass(row_of(row.id.0)));
            }
            Some(_) => {}
        }
        let gender = self.gender.unwrap_or(DEFAULT_PLAYER_GENDER);
        if gender != 0 && gender != 1 {
            issues.push(CreationIssue::BadGender(gender));
        }

        let abilities = spec_abilities(rules, self, class);
        let mut in_range = true;
        for (i, score) in abilities.iter().enumerate() {
            if !(POINT_BUY_MIN..=POINT_BUY_MAX).contains(score) {
                in_range = false;
                issues.push(CreationIssue::AbilityOutOfRange {
                    ability: u8::try_from(i).unwrap_or(0),
                    score: *score,
                });
            }
        }
        if in_range
            && let Some(cost) = point_buy_cost(abilities)
            && cost > POINT_BUY_POOL
        {
            issues.push(CreationIssue::PointBuyOverBudget { cost });
        }

        if let Some(class) = class {
            self.check_skills(rules, class, abilities, &mut issues);
            self.check_feats(rules, class, abilities, &mut issues);
        }

        if let Some(row) = self.portrait {
            let column = class
                .and_then(|c| rules.classes.get(c))
                .map_or(PortraitColumn::Number, |r| {
                    PortraitColumn::for_class_label(&r.label)
                });
            match portraits.get(row) {
                None => issues.push(CreationIssue::PortraitUnknown(row)),
                Some(p) => {
                    if !p.for_pc {
                        issues.push(CreationIssue::PortraitNotForPlayer(row));
                    }
                    if p.sex != Some(gender) {
                        issues.push(CreationIssue::PortraitWrongSex(row));
                    }
                    if p.race != Some(DEFAULT_PLAYER_RACE) {
                        issues.push(CreationIssue::PortraitNotHuman(row));
                    }
                    if p.appearance_in(column).is_none() {
                        issues.push(CreationIssue::PortraitNoBody(row));
                    }
                }
            }
        }
        if self.appearance.is_some() {
            issues.push(CreationIssue::AppearanceGiven);
        }
        if self.force.is_some() {
            issues.push(CreationIssue::ForceGiven);
        }
        match &self.name {
            None => issues.push(CreationIssue::NameMissing),
            Some(name) => issues.extend(name_issues(name, name_filter)),
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    fn check_skills(
        &self,
        rules: &RulesTables,
        class: ClassId,
        abilities: [i32; 6],
        issues: &mut Vec<CreationIssue>,
    ) {
        if self.skills.is_empty() {
            return;
        }
        let mut merged: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
        for (row, n) in &self.skills {
            *merged.entry(*row).or_insert(0) += i64::from(*n);
        }
        let mut cost: i64 = 0;
        for (row, n) in merged {
            let terms = u32::try_from(row)
                .ok()
                .and_then(|s| rules.skill_terms(class, SkillId(s), 1));
            let Some((c, cap)) = terms else {
                issues.push(CreationIssue::SkillNotTrainable(row));
                continue;
            };
            if n < 0 || n > i64::from(cap) {
                issues.push(CreationIssue::SkillOverCap {
                    skill: row,
                    ranks: i32::try_from(n).unwrap_or(i32::MAX),
                    cap,
                });
            }
            cost += i64::from(c) * n.max(0);
        }
        let points = skill_budget(rules, class, abilities);
        if cost > i64::from(points) {
            issues.push(CreationIssue::SkillsOverBudget {
                cost: i32::try_from(cost).unwrap_or(i32::MAX),
                points,
            });
        }
    }

    fn check_feats(
        &self,
        rules: &RulesTables,
        class: ClassId,
        abilities: [i32; 6],
        issues: &mut Vec<CreationIssue>,
    ) {
        if self.feats.is_empty() {
            return;
        }
        let slots = rules.feat_slots_at(class, 1).unwrap_or_default();
        let picks = slots.regular.max(0).saturating_add(slots.bonus.max(0));
        if i64::try_from(self.feats.len()).unwrap_or(i64::MAX) > i64::from(picks) {
            issues.push(CreationIssue::TooManyFeats {
                picked: self.feats.len(),
                picks,
            });
        }
        let ranks = level_one_ranks(rules, self, class, abilities);
        let stats = level_one_stats(rules, class, abilities);
        let mut held = granted_at_level_one(rules, class);
        let mut left = [slots.regular.max(0), slots.bonus.max(0)];
        for f in &self.feats {
            let Ok(id) = u32::try_from(*f).map(FeatId) else {
                issues.push(CreationIssue::FeatNotPickable {
                    feat: *f,
                    reason: FeatRefusal::UnknownFeat,
                });
                continue;
            };
            if left == [0, 0] {
                break;
            }
            let state = PickState {
                character_level: 1,
                feats: &held,
                ranks: &ranks,
                powers: &[],
                player: true,
            };
            let regular = (left[0] > 0)
                .then(|| rules.feat_pick_refusal_stats(class, id, false, &state, &stats))
                .flatten();
            let bonus = (left[1] > 0)
                .then(|| rules.feat_pick_refusal_stats(class, id, true, &state, &stats))
                .flatten();
            if left[0] > 0 && regular.is_none() {
                left[0] -= 1;
            } else if left[1] > 0 && bonus.is_none() {
                left[1] -= 1;
            } else {
                let reason = regular.or(bonus).unwrap_or(FeatRefusal::NotOnList);
                issues.push(CreationIssue::FeatNotPickable { feat: *f, reason });
                continue;
            }
            held.push(*f);
        }
    }
}

// ---- the query -------------------------------------------------------------------

/// What the creation query reads (no world).
#[derive(Debug, Clone, Copy)]
pub struct CreationTables<'a> {
    /// The rules tables.
    pub rules: &'a RulesTables,
    /// The profile's `classes.2da` as the module load reads it.
    pub classes: &'a ClassTable,
    /// The profile's `portraits.2da`.
    pub portraits: &'a PortraitTable,
    /// The profile's `namefilter.2da`.
    pub name_filter: &'a NameFilter,
    /// The talk table for row names; `None` leaves the names to the adapter
    /// (each row still carries its reference).
    pub talk: Option<&'a TalkTable>,
}

/// One creation class (step 1 of the creator).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreationClassView {
    /// The class row, label and name.
    pub class: RowText,
    /// The talk-table reference of its description.
    pub description_ref: Option<u32>,
    /// `hitdie`.
    pub hit_die: i32,
    /// The class's default abilities (`str`..`cha`).
    pub default_abilities: [i32; 6],
    /// The first level's skill points at the default Intelligence.
    pub skill_points: i32,
    /// The skill points of each later level at the default Intelligence.
    pub skill_points_per_level: i32,
    /// The feats the class grants at level 1.
    pub granted_feats: usize,
}

/// One portrait the draft's gender may take.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreationPortraitView {
    /// The `portraits.2da` row.
    pub row: i32,
    /// `baseresref`: the portrait texture.
    pub base_resref: Option<String>,
    /// The `appearance.2da` row of the body for the draft's class.
    pub appearance: i32,
}

/// One ability of the point buy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PointBuyAbility {
    /// The score.
    pub score: i32,
    /// Its modifier.
    pub modifier: i32,
    /// What the next point costs (`None` at the maximum).
    pub raise_cost: Option<i32>,
    /// Whether the points left buy the next point.
    pub can_raise: bool,
    /// Whether it can be lowered (above the minimum).
    pub can_lower: bool,
}

/// The point-buy state of the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PointBuyView {
    /// The pool.
    pub pool: i32,
    /// Points spent (`None` when a score is out of range).
    pub spent: Option<i32>,
    /// Points left (`None` when a score is out of range).
    pub left: Option<i32>,
    /// The six abilities in `ABILITY_*` order.
    pub abilities: [PointBuyAbility; 6],
}

/// The recommended build ("Recommended" in each section, and "Start as").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecommendedBuild {
    /// The class's default abilities.
    pub abilities: [i32; 6],
    /// The template skills (`(row, ranks)`, table order) at the draft's
    /// abilities.
    pub skills: Vec<(i32, i32)>,
    /// The recommended level-1 feat picks after those skills.
    pub feats: Vec<i32>,
}

/// One feat the level-1 picks may consider, with why it cannot be taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeatCandidateView {
    /// The feat row, label and name.
    pub feat: RowText,
    /// `None` when it can be picked; else the first reason.
    pub refusal: Option<FeatRefusal>,
}

/// One skill on the preview sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CreationSkillTotal {
    /// The `skills.2da` row.
    pub skill: i32,
    /// The ranks.
    pub ranks: i32,
    /// Ranks plus the key ability's modifier.
    pub total: i32,
}

/// The derived numbers of the preview sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreationSheetView {
    /// Maximum hit points.
    pub vitality: i32,
    /// Force points (0 at creation).
    pub force_points: i32,
    /// Defence.
    pub defence: i32,
    /// Base attack bonus.
    pub base_attack_bonus: i32,
    /// Melee attack: base plus Strength modifier.
    pub melee_attack_bonus: i32,
    /// Ranged attack: base plus Dexterity modifier.
    pub ranged_attack_bonus: i32,
    /// Fortitude, reflex, will.
    pub saves: [i32; 3],
    /// Every skill in table order.
    pub skills: Vec<CreationSkillTotal>,
    /// Skill points not spent.
    pub skill_points_left: i32,
    /// The feats held (granted, then picked).
    pub feats: Vec<i32>,
}

/// The answer of [`creation_view`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreationView {
    /// The creation classes, in table order.
    pub classes: Vec<CreationClassView>,
    /// The draft's class row (`None` when it does not resolve).
    pub class: Option<i32>,
    /// The draft's gender.
    pub gender: i32,
    /// The portraits for the draft's gender and class.
    pub portraits: Vec<CreationPortraitView>,
    /// The point buy.
    pub point_buy: PointBuyView,
    /// The level 0 to 1 step at the draft's abilities, from level-up's own
    /// builder, with the creation classes only. `None` without the tables
    /// it needs.
    pub options: Option<LevelUpOptionsView>,
    /// The recommended build for the draft's class.
    pub recommended: Option<RecommendedBuild>,
    /// The feats of the class's level-1 lists, each with its refusal (the
    /// granted ones are left out).
    pub feat_candidates: Vec<FeatCandidateView>,
    /// The player the draft builds (what the module load builds from the
    /// same spec); `None` when it does not build.
    pub sheet: Option<CreatureSheet>,
    /// The preview sheet's derived numbers.
    pub preview: Option<CreationSheetView>,
    /// The issues of [`PlayerSpec::check_creation`] (empty: legal).
    pub issues: Vec<CreationIssue>,
}

/// The player sheet a spec builds with its level-1 picks: what the module
/// load builds from the same spec (ADR-0044). `None` when the spec does not
/// build.
#[must_use]
pub fn build_player_sheet(tables: &CreationTables<'_>, spec: &PlayerSpec) -> Option<CreatureSheet> {
    let built = spec
        .build_full(
            Some(tables.classes),
            Some(tables.portraits),
            &mut SheetReport::default(),
        )
        .ok()?;
    let mut sheet = built.sheet;
    fill_player_sheet(tables.rules, &mut sheet, true);
    Some(sheet)
}

/// The derived numbers of a sheet with no world: no effects, no equipment;
/// the passive feats by their fallback rows (the world reads the rows by
/// the registry's constant names, which name the same rows in the profile).
#[must_use]
pub fn preview_sheet_view(rules: &RulesTables, sheet: &CreatureSheet) -> CreationSheetView {
    let classes: Vec<ClassLevel> = sheet
        .classes
        .iter()
        .filter_map(|e| {
            Some(ClassLevel::new(
                class_id(e.class)?,
                u32::try_from(e.level).ok()?,
            ))
        })
        .collect();
    let passives: Vec<Passive> = passives_held(rules.game_traits(), |_, row| {
        sheet.progression.has_feat(row)
    });
    let bonuses: Vec<Bonus> = crate::effects::rules::passive_save_bonuses(&passives);
    let a = &sheet.abilities;
    let p = &sheet.progression;
    let input = DeriveInput {
        classes: &classes,
        abilities: cotoroid_rules::AbilityScores {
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
        armour: None,
        armour_dex_bonus: 0,
        helpless: false,
        bonuses: &bonuses,
        balance: None,
    };
    let v = rules.derive(&input);
    let per_die = crate::effects::rules::passive_hit_points_per_die(&passives);
    let flat = crate::effects::rules::flat_hit_point_feats(rules.game_traits(), |f| {
        sheet.progression.has_feat(f)
    });
    let vitality = if sheet.max_hit_points > 0 {
        sheet
            .max_hit_points
            .saturating_add(flat)
            .saturating_add(v.hit_point_adjustment)
            .saturating_add(per_die.saturating_mul(sheet.hit_dice()))
            .max(1)
    } else {
        sheet.max_hit_points
    };
    let skills = rules
        .skills
        .iter()
        .map(|s| {
            let i = s.id.index();
            let ranks = p.skills.get(i).copied().unwrap_or(0);
            CreationSkillTotal {
                skill: i32::try_from(i).unwrap_or(i32::MAX),
                ranks,
                total: v.skills.get(i).copied().unwrap_or(ranks),
            }
        })
        .collect();
    CreationSheetView {
        vitality,
        force_points: sheet.max_force_points,
        defence: v.defence.total(),
        base_attack_bonus: v.base_attack_bonus,
        melee_attack_bonus: v.base_attack_bonus.saturating_add(v.modifiers.str),
        ranged_attack_bonus: v.base_attack_bonus.saturating_add(v.modifiers.dex),
        saves: [v.fortitude.total(), v.reflex.total(), v.will.total()],
        skills,
        skill_points_left: p.skill_points,
        feats: p.feats.clone(),
    }
}

fn point_buy_view(abilities: [i32; 6]) -> PointBuyView {
    let spent = point_buy_cost(abilities);
    let left = spent.map(|s| POINT_BUY_POOL - s);
    let abilities = abilities.map(|score| {
        let raise_cost = (POINT_BUY_MIN..POINT_BUY_MAX)
            .contains(&score)
            .then(|| ability_step_cost(score));
        PointBuyAbility {
            score,
            modifier: ability_modifier(score),
            raise_cost,
            can_raise: matches!((raise_cost, left), (Some(c), Some(l)) if c <= l),
            can_lower: ability_score_cost(score).is_some() && score > POINT_BUY_MIN,
        }
    });
    PointBuyView {
        pool: POINT_BUY_POOL,
        spent,
        left,
        abilities,
    }
}

/// The creation query (ADR-0044, design section 8.1 item 3): everything
/// the creator shows for `draft`, a pure function of the tables and the
/// draft. It never panics, whatever the draft holds.
#[must_use]
pub fn creation_view(tables: &CreationTables<'_>, draft: &PlayerSpec) -> CreationView {
    let rules = tables.rules;
    let talk = tables.talk;
    let class = spec_class(rules, draft, tables.classes.default_label());
    let class_row = class.and_then(|c| rules.classes.get(c));
    let gender = draft.gender.unwrap_or(DEFAULT_PLAYER_GENDER);
    let abilities = spec_abilities(rules, draft, class);

    let classes = rules
        .classes
        .iter()
        .filter(|c| tables.classes.is_creation_class_label(&c.label))
        .map(|c| {
            let defaults = class_defaults(rules, c.id).unwrap_or([0; 6]);
            CreationClassView {
                class: class_row_text(Some(rules), talk, row_of(c.id.0)),
                description_ref: c.description_strref.and_then(|s| u32::try_from(s).ok()),
                hit_die: c.hit_die,
                default_abilities: defaults,
                skill_points: skill_budget(rules, c.id, defaults),
                skill_points_per_level: rules
                    .skill_points_for_level(c.id, ability_modifier(defaults[3]), false)
                    .unwrap_or(0),
                granted_feats: granted_at_level_one(rules, c.id).len(),
            }
        })
        .collect();

    let column = class_row.map_or(PortraitColumn::Number, |r| {
        PortraitColumn::for_class_label(&r.label)
    });
    let portraits = tables
        .portraits
        .rows()
        .filter(|(_, p)| p.for_pc && p.sex == Some(gender) && p.race == Some(DEFAULT_PLAYER_RACE))
        .filter_map(|(row, p)| {
            Some(CreationPortraitView {
                row,
                base_resref: p.base_resref.clone(),
                appearance: p.appearance_in(column)?,
            })
        })
        .collect();

    // The level 0 to 1 step: a sheet with no class at the draft's
    // abilities, through level-up's own builder.
    let base = CreatureSheet {
        abilities: AbilityScores::from_array(abilities),
        gender,
        race: DEFAULT_PLAYER_RACE,
        origin: SheetOrigin::Player(draft.clone()),
        ..CreatureSheet::default()
    };
    let options = level_up_options_for(rules, talk, &base, CREATION_ACTOR, true)
        .ok()
        .map(|mut o| {
            o.classes
                .retain(|c| tables.classes.is_creation_class_label(&c.class.label));
            // A level grants what its class gives anyone. The main character
            // begins with more in KotOR II.
            for c in &mut o.classes {
                let Ok(class) = u32::try_from(c.class.row) else {
                    continue;
                };
                for feat in granted_at_level_one(rules, ClassId(class)) {
                    if c.granted_feats.iter().all(|f| f.row != feat) {
                        c.granted_feats.push(feat_row_text(Some(rules), talk, feat));
                    }
                }
            }
            o
        });

    let recommended = class.map(|c| {
        let defaults = class_defaults(rules, c).unwrap_or(abilities);
        let budget = skill_budget(rules, c, abilities);
        let skills: Vec<(i32, i32)> = rules
            .auto_skill_picks_template(c, 1, &[], budget)
            .into_iter()
            .map(|(s, n)| (row_of(s.0), i32::try_from(n).unwrap_or(0)))
            .collect();
        let mut ranks = Vec::new();
        for (s, n) in &skills {
            if let Ok(i) = usize::try_from(*s) {
                set_ranks(&mut ranks, i, *n);
            }
        }
        let held = granted_at_level_one(rules, c);
        let state = PickState {
            character_level: 1,
            feats: &held,
            ranks: &ranks,
            powers: &[],
            player: true,
        };
        let slots = rules.feat_slots_at(c, 1).unwrap_or_default();
        let feats = rules
            .auto_feat_picks_recommended_stats(
                c,
                &state,
                &level_one_stats(rules, c, defaults),
                slots,
            )
            .into_iter()
            .map(|(f, _)| row_of(f.0))
            .collect();
        RecommendedBuild {
            abilities: defaults,
            skills,
            feats,
        }
    });

    let feat_candidates = class.map_or_else(Vec::new, |c| {
        let held = granted_at_level_one(rules, c);
        let ranks = level_one_ranks(rules, draft, c, abilities);
        let state = PickState {
            character_level: 1,
            feats: &held,
            ranks: &ranks,
            powers: &[],
            player: true,
        };
        let slots = rules.feat_slots_at(c, 1).unwrap_or_default();
        let stats = level_one_stats(rules, c, abilities);
        rules
            .feats
            .iter()
            .filter(|f| {
                (rules.feat_selectable(c, f.id, false) || rules.feat_selectable(c, f.id, true))
                    && !held.contains(&row_of(f.id.0))
            })
            .map(|f| {
                let regular = rules.feat_pick_refusal_stats(c, f.id, false, &state, &stats);
                let bonus = rules.feat_pick_refusal_stats(c, f.id, true, &state, &stats);
                let refusal = match (slots.regular > 0, slots.bonus > 0) {
                    (true, true) if regular.is_none() || bonus.is_none() => None,
                    (true, _) => regular,
                    (false, true) => bonus,
                    (false, false) => regular.or(bonus).or(Some(FeatRefusal::NotOnList)),
                };
                FeatCandidateView {
                    feat: feat_row_text(Some(rules), talk, row_of(f.id.0)),
                    refusal,
                }
            })
            .collect()
    });

    let sheet = build_player_sheet(tables, draft);
    let preview = sheet.as_ref().map(|s| preview_sheet_view(rules, s));
    let issues = draft
        .check_creation_in(tables.classes, rules, tables.portraits, tables.name_filter)
        .err()
        .unwrap_or_default();

    CreationView {
        classes,
        class: class.map(|c| row_of(c.0)),
        gender,
        portraits,
        point_buy: point_buy_view(abilities),
        options,
        recommended,
        feat_candidates,
        sheet,
        preview,
        issues,
    }
}

/// The spec "Start as <class>" plays (design section 5.1): the class at
/// level 1, the gender, the class's default abilities, no named skills or
/// feats (so the level-1 fill gives the recommended ones), the first
/// portrait of the gender, and `name` with its first letter capitalised
/// (a nameless spec when `None`).
/// `creation` stays false: the spec is not checked here.
#[must_use]
pub fn start_as_spec(
    rules: &RulesTables,
    portraits: &PortraitTable,
    class: i32,
    gender: i32,
    name: Option<PlayerName>,
) -> PlayerSpec {
    let id = class_id(class);
    let portrait = portraits
        .rows()
        .find(|(_, p)| p.for_pc && p.sex == Some(gender) && p.race == Some(DEFAULT_PLAYER_RACE))
        .map(|(row, _)| row);
    PlayerSpec {
        classes: vec![crate::creature::PlayerClass {
            class: ClassRef::Row(class),
            level: 1,
        }],
        gender: Some(gender),
        abilities: id
            .and_then(|c| class_defaults(rules, c))
            .map(AbilityScores::from_array),
        portrait,
        name: name.map(|n| n.capitalised()),
        ..PlayerSpec::default()
    }
}

#[cfg(test)]
#[path = "creation_tests.rs"]
mod tests;

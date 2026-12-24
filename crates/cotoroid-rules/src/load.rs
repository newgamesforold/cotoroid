// SPDX-License-Identifier: GPL-3.0-or-later

//! Loading every rules table from a [`TableSource`], with provenance, and the
//! cross-reference checks of `rules check`.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Issue, IssueCode, RulesError, Severity};
use crate::sheet::{FetchedTable, Sheet, TableSource};
use crate::tables::autobalance::{self, AutoBalance};
use crate::tables::baseitems::{self, BaseItems};
use crate::tables::classes::{self, AttackBonusTable, Classes, SavingThrowTable};
use crate::tables::columns::{self, ColumnTable};
use crate::tables::creatures::{self, Appearances, CreatureSizes, RacialTypes};
use crate::tables::difficulty::{self, DifficultyOptions};
use crate::tables::exp::{self, ExpTable, XpAwardTable};
use crate::tables::feats::{self, Feats};
use crate::tables::skills::{self, Skills};
use crate::tables::spells::{self, Spells};

/// The names of the top-level rules tables (2DA resrefs). These are the data
/// files the engine reads, not game content.
pub mod names {
    /// `classes`.
    pub const CLASSES: &str = "classes";
    /// `exptable`.
    pub const EXP: &str = "exptable";
    /// `xptable`.
    pub const XP_AWARDS: &str = "xptable";
    /// `feat`.
    pub const FEAT: &str = "feat";
    /// `skills`.
    pub const SKILLS: &str = "skills";
    /// `baseitems`.
    pub const BASE_ITEMS: &str = "baseitems";
    /// `racialtypes`.
    pub const RACIAL_TYPES: &str = "racialtypes";
    /// `creaturesize`.
    pub const CREATURE_SIZE: &str = "creaturesize";
    /// `appearance`.
    pub const APPEARANCE: &str = "appearance";
    /// `featgain`.
    pub const FEAT_GAIN: &str = "featgain";
    /// `classpowergain`.
    pub const POWER_GAIN: &str = "classpowergain";
    /// `acbonus`.
    pub const AC_BONUS: &str = "acbonus";
    /// `spells`.
    pub const SPELLS: &str = "spells";
    /// `difficultyopt` (optional; not in [`ALL`]).
    pub const DIFFICULTY: &str = "difficultyopt";
    /// `autobalance` (KotOR II; optional; not in [`ALL`]).
    pub const AUTO_BALANCE: &str = "autobalance";

    /// Every top-level table the loader reads, in load order.
    pub const ALL: [&str; 13] = [
        CLASSES,
        EXP,
        XP_AWARDS,
        FEAT,
        SKILLS,
        BASE_ITEMS,
        RACIAL_TYPES,
        CREATURE_SIZE,
        APPEARANCE,
        FEAT_GAIN,
        POWER_GAIN,
        AC_BONUS,
        SPELLS,
    ];
}

/// Where a table came from and how big it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableMeta {
    /// Lowercase table name.
    pub name: String,
    /// The winning provider.
    pub provider: String,
    /// The winning provider's layer.
    pub layer: String,
    /// Providers that also held the table and lost.
    pub shadowed: Vec<String>,
    /// Row count.
    pub rows: usize,
    /// Column count.
    pub columns: usize,
}

/// The outcome of loading one table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableStatus {
    /// Lowercase table name.
    pub name: String,
    /// The class row that named it, for per-class sub-tables.
    pub needed_by: Option<String>,
    /// Provenance and size, when the table was found and parsed as a 2DA.
    pub meta: Option<TableMeta>,
    /// Why the table could not be used; `None` when it loaded.
    pub error: Option<RulesError>,
}

impl TableStatus {
    /// Whether the table loaded into typed rows.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.error.is_none()
    }
}

/// Everything `load_report` learned.
#[derive(Debug, Clone)]
pub struct LoadReport {
    /// The typed tables; a table that failed to load is empty.
    pub tables: RulesTables,
    /// One entry per table attempted, in load order.
    pub statuses: Vec<TableStatus>,
    /// Cross-reference and convention findings.
    pub issues: Vec<Issue>,
}

impl LoadReport {
    /// The first table-level error, if any.
    #[must_use]
    pub fn first_error(&self) -> Option<&RulesError> {
        self.statuses.iter().find_map(|s| s.error.as_ref())
    }
}

/// All rules tables of a profile, typed and validated.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RulesTables {
    /// `classes`.
    pub classes: Classes,
    /// `exptable`.
    pub exp: ExpTable,
    /// `xptable`.
    pub xp_awards: XpAwardTable,
    /// `feat`.
    pub feats: Feats,
    /// `skills`.
    pub skills: Skills,
    /// `baseitems`.
    pub base_items: BaseItems,
    /// `racialtypes`.
    pub racial_types: RacialTypes,
    /// `creaturesize`.
    pub creature_sizes: CreatureSizes,
    /// `appearance` (combat columns).
    pub appearances: Appearances,
    /// `featgain`: row `n` is class level `n + 1`.
    pub feat_gain: ColumnTable,
    /// `classpowergain`: row `n` is class level `n + 1`.
    pub power_gain: ColumnTable,
    /// `acbonus`: row `n` is class level `n`.
    pub ac_bonus: ColumnTable,
    /// `spells`.
    pub spells: Spells,
    /// `difficultyopt`: optional, read leniently, and left out of
    /// the serialised form (the content digest of saved worlds) so adding it
    /// changes no digest; a restore reads it again with the rest.
    #[serde(skip)]
    pub difficulty: DifficultyOptions,
    /// `autobalance` (KotOR II): optional, read leniently and left
    /// out of the serialised form, as `difficulty` is.
    #[serde(skip)]
    pub auto_balance: AutoBalance,
    /// The per-class attack bonus tables, keyed by lowercase table name.
    pub attack_tables: BTreeMap<String, AttackBonusTable>,
    /// The per-class saving throw tables, keyed by lowercase table name.
    pub save_tables: BTreeMap<String, SavingThrowTable>,
    /// The game's engine traits, for the few rules that differ by game
    /// (`usertype`s of a Force power, the level column of a prestige class). Not part of the tables' digest; `None` reads as KotOR I.
    #[serde(skip)]
    game_traits: Option<&'static cotoroid_resources::GameTraits>,
    loaded: BTreeSet<String>,
}

impl RulesTables {
    /// Loads every rules table, failing on the first table that is missing or
    /// malformed. Cross-reference findings do not fail the load; use
    /// [`RulesTables::load_report`] to see them.
    ///
    /// # Errors
    ///
    /// The first [`RulesError`] in load order.
    pub fn load(source: &dyn TableSource) -> Result<Self, RulesError> {
        let report = Self::load_report(source);
        match report.first_error() {
            Some(error) => Err(error.clone()),
            None => Ok(report.tables),
        }
    }

    /// Loads what can be loaded. A table that is missing or malformed is
    /// recorded in `statuses` and left empty; the rest still load. Then runs
    /// the cross-reference checks over the tables that did load.
    #[must_use]
    pub fn load_report(source: &dyn TableSource) -> LoadReport {
        let mut statuses = Vec::new();
        let mut tables = Self::default();

        if let Some(v) = load_one(source, names::CLASSES, None, &mut statuses, classes::load) {
            tables.classes = v;
            tables.loaded.insert(names::CLASSES.to_owned());
        }
        if let Some(v) = load_one(source, names::EXP, None, &mut statuses, exp::load_exp) {
            tables.exp = v;
            tables.loaded.insert(names::EXP.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::XP_AWARDS,
            None,
            &mut statuses,
            exp::load_xp_awards,
        ) {
            tables.xp_awards = v;
            tables.loaded.insert(names::XP_AWARDS.to_owned());
        }
        if let Some(v) = load_one(source, names::FEAT, None, &mut statuses, feats::load) {
            tables.feats = v;
            tables.loaded.insert(names::FEAT.to_owned());
        }
        if let Some(v) = load_one(source, names::SKILLS, None, &mut statuses, skills::load) {
            tables.skills = v;
            tables.loaded.insert(names::SKILLS.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::BASE_ITEMS,
            None,
            &mut statuses,
            baseitems::load,
        ) {
            tables.base_items = v;
            tables.loaded.insert(names::BASE_ITEMS.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::RACIAL_TYPES,
            None,
            &mut statuses,
            creatures::load_racial,
        ) {
            tables.racial_types = v;
            tables.loaded.insert(names::RACIAL_TYPES.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::CREATURE_SIZE,
            None,
            &mut statuses,
            creatures::load_sizes,
        ) {
            tables.creature_sizes = v;
            tables.loaded.insert(names::CREATURE_SIZE.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::APPEARANCE,
            None,
            &mut statuses,
            creatures::load_appearance,
        ) {
            tables.appearances = v;
            tables.loaded.insert(names::APPEARANCE.to_owned());
        }
        if let Some(v) = load_one(source, names::FEAT_GAIN, None, &mut statuses, columns::load) {
            tables.feat_gain = v;
            tables.loaded.insert(names::FEAT_GAIN.to_owned());
        }
        if let Some(v) = load_one(
            source,
            names::POWER_GAIN,
            None,
            &mut statuses,
            columns::load,
        ) {
            tables.power_gain = v;
            tables.loaded.insert(names::POWER_GAIN.to_owned());
        }
        if let Some(v) = load_one(source, names::AC_BONUS, None, &mut statuses, columns::load) {
            tables.ac_bonus = v;
            tables.loaded.insert(names::AC_BONUS.to_owned());
        }
        if let Some(v) = load_one(source, names::SPELLS, None, &mut statuses, spells::load) {
            tables.spells = v;
            tables.loaded.insert(names::SPELLS.to_owned());
        }

        // `difficultyopt` is optional: absent or unreadable leaves the neutral
        // default and records no status; it is not added to
        // `loaded`, which the serialised digest of the tables includes.
        if let Ok(Some(fetched)) = source.fetch(names::DIFFICULTY) {
            tables.difficulty = difficulty::load(&Sheet::new(names::DIFFICULTY, &fetched.table));
        }

        // `autobalance` is optional in the same way (KotOR I has none).
        if let Ok(Some(fetched)) = source.fetch(names::AUTO_BALANCE) {
            tables.auto_balance =
                autobalance::load(&Sheet::new(names::AUTO_BALANCE, &fetched.table));
        }

        // The per-class tables, named by `classes`. Each distinct name once;
        // the first class row that names it is recorded as the reason.
        let mut attack_names: BTreeMap<String, usize> = BTreeMap::new();
        let mut save_names: BTreeMap<String, usize> = BTreeMap::new();
        for class in tables.classes.iter() {
            attack_names
                .entry(class.attack_bonus_table.clone())
                .or_insert(class.id.index());
            save_names
                .entry(class.saving_throw_table.clone())
                .or_insert(class.id.index());
        }
        for (name, row) in &attack_names {
            let needed_by = format!("classes row {row} column attackbonustable");
            if let Some(v) = load_one(
                source,
                name,
                Some(needed_by),
                &mut statuses,
                classes::load_attack,
            ) {
                tables.attack_tables.insert(name.clone(), v);
                tables.loaded.insert(name.clone());
            }
        }
        for (name, row) in &save_names {
            let needed_by = format!("classes row {row} column savingthrowtable");
            if let Some(v) = load_one(
                source,
                name,
                Some(needed_by),
                &mut statuses,
                classes::load_saves,
            ) {
                tables.save_tables.insert(name.clone(), v);
                tables.loaded.insert(name.clone());
            }
        }

        let issues = tables.cross_check();
        LoadReport {
            tables,
            statuses,
            issues,
        }
    }

    /// Sets the game the tables belong to (the traits the rules that differ by
    /// game read). Tables built without it follow KotOR I.
    pub fn set_game_traits(&mut self, traits: &'static cotoroid_resources::GameTraits) {
        self.game_traits = Some(traits);
    }

    /// The game's traits, `None` for tables built without a game.
    #[must_use]
    pub fn game_traits(&self) -> Option<&'static cotoroid_resources::GameTraits> {
        self.game_traits
    }

    /// The traits of the tables' game, KotOR I's where none were set.
    pub(crate) fn traits_or_default(&self) -> &'static cotoroid_resources::GameTraits {
        self.game_traits
            .unwrap_or_else(|| cotoroid_resources::GameId::K1.traits())
    }

    /// Whether the named table loaded successfully.
    #[must_use]
    pub fn is_loaded(&self, table: &str) -> bool {
        self.loaded.contains(table)
    }

    /// Marks a table as loaded (for tables built by hand in tests).
    pub fn mark_loaded(&mut self, table: &str) {
        self.loaded.insert(table.to_owned());
    }

    /// The first experience threshold above `xp` that a level under the cap
    /// has, or `None` at the top.
    #[must_use]
    pub fn next_xp_threshold(&self, xp: i64) -> Option<i64> {
        self.exp.next_threshold(xp, self.level_cap())
    }

    /// The highest level every loaded progression table covers: the minimum
    /// of the experience table's last level and the length of every loaded
    /// attack and saving throw table. `0` when nothing is loaded. In the
    /// owner's tables this is the engine's level cap; it is derived, never a
    /// constant.
    #[must_use]
    pub fn level_cap(&self) -> u32 {
        let mut cap: Option<u32> = None;
        let mut take = |level: u32| {
            cap = Some(cap.map_or(level, |c| c.min(level)));
        };
        if self.exp.last_level() > 0 {
            take(self.exp.last_level());
        }
        for table in self.attack_tables.values() {
            take(table.max_level());
        }
        for table in self.save_tables.values() {
            take(table.max_level());
        }
        cap.unwrap_or(0)
    }

    /// Cross-reference and convention checks over the tables that loaded.
    /// A check is skipped when a table it needs did not load, so one missing
    /// table does not cascade into hundreds of findings.
    #[must_use]
    pub fn cross_check(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        let cap = self.level_cap();
        self.check_classes(cap, &mut issues);
        self.check_feats(cap, &mut issues);
        self.check_base_items(&mut issues);
        self.check_creatures(&mut issues);
        self.check_spells(&mut issues);
        self.check_experience(&mut issues);
        issues
    }

    fn check_classes(&self, cap: u32, issues: &mut Vec<Issue>) {
        if self.is_loaded(names::FEAT_GAIN)
            && !self.classes.is_empty()
            && u32::try_from(self.feat_gain.rows()).unwrap_or(u32::MAX) < cap
        {
            issues.push(Issue {
                severity: Severity::Warning,
                code: IssueCode::ClassTableShort,
                table: names::FEAT_GAIN.to_owned(),
                row: None,
                column: None,
                message: format!("has {} rows, the level cap is {cap}", self.feat_gain.rows()),
            });
        }
        for class in self.classes.iter() {
            let row = class.id.index();
            let missing_column = |table: &str, column: String| Issue {
                severity: Severity::Error,
                code: IssueCode::ClassColumnMissing,
                table: table.to_owned(),
                row: None,
                column: Some(column),
                message: format!("classes row {row} uses this column and the table has none"),
            };
            if let Some(table) = self.attack_tables.get(&class.attack_bonus_table)
                && table.max_level() < cap
            {
                issues.push(Issue {
                    severity: Severity::Warning,
                    code: IssueCode::ClassTableShort,
                    table: table.name.clone(),
                    row: None,
                    column: None,
                    message: format!(
                        "covers {} levels, the level cap is {cap} (classes row {row})",
                        table.max_level()
                    ),
                });
            }
            if let Some(table) = self.save_tables.get(&class.saving_throw_table) {
                if table.max_level() < cap {
                    issues.push(Issue {
                        severity: Severity::Warning,
                        code: IssueCode::ClassTableShort,
                        table: table.name.clone(),
                        row: None,
                        column: None,
                        message: format!(
                            "covers {} levels, the level cap is {cap} (classes row {row})",
                            table.max_level()
                        ),
                    });
                }
                if let Some(bad) = table
                    .levels
                    .iter()
                    .enumerate()
                    .find(|(i, l)| i32::try_from(*i + 1).ok() != Some(**l))
                {
                    issues.push(Issue {
                        severity: Severity::Warning,
                        code: IssueCode::LevelOrder,
                        table: table.name.clone(),
                        row: Some(bad.0),
                        column: Some("level".to_owned()),
                        message: "level column is not row index + 1".to_owned(),
                    });
                }
            }
            if self.is_loaded(names::FEAT) && !self.feats.has_class_code(&class.feats_table) {
                issues.push(missing_column(
                    names::FEAT,
                    format!("{}_list", class.feats_table),
                ));
            }
            if self.is_loaded(names::SKILLS) && !self.skills.has_class_code(&class.skills_table) {
                issues.push(missing_column(
                    names::SKILLS,
                    format!("{}_class", class.skills_table),
                ));
            }
            if self.is_loaded(names::FEAT_GAIN) {
                let regular = format!("{}_reg", class.feat_gain);
                let bonus = format!("{}_bon", class.feat_gain);
                if !self.feat_gain.has_column(&regular) {
                    issues.push(missing_column(names::FEAT_GAIN, regular));
                }
                if !self.feat_gain.has_column(&bonus) {
                    let mut issue = missing_column(names::FEAT_GAIN, bonus);
                    issue.severity = Severity::Warning;
                    issues.push(issue);
                }
            }
            if let Some(code) = &class.spell_gain_table
                && self.is_loaded(names::POWER_GAIN)
                && !self.power_gain.has_column(code)
            {
                issues.push(missing_column(names::POWER_GAIN, code.clone()));
            }
            if let Some(column) = &class.armor_class_column
                && self.is_loaded(names::AC_BONUS)
                && !self.ac_bonus.has_column(column)
            {
                issues.push(missing_column(names::AC_BONUS, column.clone()));
            }
        }
    }

    fn check_feats(&self, cap: u32, issues: &mut Vec<Issue>) {
        if !self.is_loaded(names::FEAT) {
            return;
        }
        let feat_count = self.feats.len();
        let skills_loaded = self.is_loaded(names::SKILLS);
        for feat in self.feats.iter() {
            let row = feat.id.index();
            let mut reference = |column: &str, target: Option<crate::ids::FeatId>| {
                let Some(target) = target else { return };
                if target.index() >= feat_count {
                    issues.push(unresolved(names::FEAT, row, column, feat_count));
                } else if target == feat.id {
                    issues.push(Issue {
                        severity: Severity::Warning,
                        code: IssueCode::SelfReference,
                        table: names::FEAT.to_owned(),
                        row: Some(row),
                        column: Some(column.to_owned()),
                        message: "refers to its own row".to_owned(),
                    });
                }
            };
            reference("prereqfeat1", feat.prereq_feat1);
            reference("prereqfeat2", feat.prereq_feat2);
            reference("successor", feat.successor);
            for (n, target) in feat
                .or_required_columns
                .iter()
                .zip(feat.or_required_feats.iter())
            {
                reference(&format!("orreqfeat{n}"), Some(*target));
            }
            if let Some(skill) = feat.required_skill
                && skills_loaded
                && skill.index() >= self.skills.len()
            {
                issues.push(unresolved(names::FEAT, row, "reqskill", self.skills.len()));
            }
            for (code, entry) in &feat.class_entries {
                if entry.is_auto_granted()
                    && let Some(level) = entry.granted
                    && cap > 0
                    && i64::from(level) > i64::from(cap)
                {
                    issues.push(Issue {
                        severity: Severity::Warning,
                        code: IssueCode::ValueRange,
                        table: names::FEAT.to_owned(),
                        row: Some(row),
                        column: Some(format!("{code}_granted")),
                        message: format!("granted at level {level}, above the level cap {cap}"),
                    });
                }
            }
        }
    }

    fn check_base_items(&self, issues: &mut Vec<Issue>) {
        if !self.is_loaded(names::BASE_ITEMS) || !self.is_loaded(names::FEAT) {
            return;
        }
        let feat_count = self.feats.len();
        for item in self.base_items.iter() {
            let row = item.id.index();
            for (n, feat) in item
                .required_feat_columns
                .iter()
                .zip(item.required_feats.iter())
            {
                if feat.index() >= feat_count {
                    issues.push(unresolved(
                        names::BASE_ITEMS,
                        row,
                        &format!("reqfeat{n}"),
                        feat_count,
                    ));
                }
            }
            for (column, feat) in [
                ("focfeat", item.focus_feat),
                ("specfeat", item.specialization_feat),
            ] {
                if let Some(feat) = feat
                    && feat.index() >= feat_count
                {
                    issues.push(unresolved(names::BASE_ITEMS, row, column, feat_count));
                }
            }
        }
    }

    fn check_creatures(&self, issues: &mut Vec<Issue>) {
        if self.is_loaded(names::RACIAL_TYPES) {
            for race in self.racial_types.iter() {
                let row = race.id.index();
                if let Some(appearance) = race.appearance
                    && self.is_loaded(names::APPEARANCE)
                    && appearance.index() >= self.appearances.len()
                {
                    issues.push(unresolved(
                        names::RACIAL_TYPES,
                        row,
                        "appearance",
                        self.appearances.len(),
                    ));
                }
                if let Some(class) = race.default_class
                    && self.is_loaded(names::CLASSES)
                    && class.index() >= self.classes.len()
                {
                    issues.push(unresolved(
                        names::RACIAL_TYPES,
                        row,
                        "toolsetdefaultclass",
                        self.classes.len(),
                    ));
                }
            }
        }
        if self.is_loaded(names::APPEARANCE) && self.is_loaded(names::CREATURE_SIZE) {
            for appearance in self.appearances.iter() {
                if let Some(size) = appearance.size_category
                    && size.index() >= self.creature_sizes.len()
                {
                    issues.push(unresolved(
                        names::APPEARANCE,
                        appearance.id.index(),
                        "sizecategory",
                        self.creature_sizes.len(),
                    ));
                }
            }
        }
    }

    fn check_spells(&self, issues: &mut Vec<Issue>) {
        if !self.is_loaded(names::SPELLS) {
            return;
        }
        for spell in self.spells.iter() {
            if let Some(master) = spell.master_spell
                && master.index() >= self.spells.len()
            {
                issues.push(unresolved(
                    names::SPELLS,
                    spell.id.index(),
                    "masterspell",
                    self.spells.len(),
                ));
            }
        }
    }

    fn check_experience(&self, issues: &mut Vec<Issue>) {
        if self.is_loaded(names::XP_AWARDS) && self.xp_awards.challenge_ratings.is_empty() {
            issues.push(Issue {
                severity: Severity::Warning,
                code: IssueCode::ValueRange,
                table: names::XP_AWARDS.to_owned(),
                row: None,
                column: None,
                message: "has no challenge-rating columns (`c<N>`)".to_owned(),
            });
        }
        if !self.is_loaded(names::EXP) {
            return;
        }
        let entries = self.exp.entries();
        for (i, pair) in entries.windows(2).enumerate() {
            if pair[1].xp <= pair[0].xp {
                issues.push(Issue {
                    severity: Severity::Error,
                    code: IssueCode::ExperienceOrder,
                    table: names::EXP.to_owned(),
                    row: Some(i + 1),
                    column: Some("xp".to_owned()),
                    message: "threshold is not above the previous row".to_owned(),
                });
            }
            if pair[1].level <= pair[0].level {
                issues.push(Issue {
                    severity: Severity::Warning,
                    code: IssueCode::LevelOrder,
                    table: names::EXP.to_owned(),
                    row: Some(i + 1),
                    column: Some("level".to_owned()),
                    message: "level is not above the previous row".to_owned(),
                });
            }
        }
    }
}

fn unresolved(table: &str, row: usize, column: &str, target_rows: usize) -> Issue {
    Issue {
        severity: Severity::Error,
        code: IssueCode::UnresolvedReference,
        table: table.to_owned(),
        row: Some(row),
        column: Some(column.to_owned()),
        message: format!("refers past the end of a table of {target_rows} rows"),
    }
}

/// Fetches one table, runs `parse` on it and records the outcome. Returns the
/// typed value only when everything succeeded.
fn load_one<T>(
    source: &dyn TableSource,
    name: &str,
    needed_by: Option<String>,
    statuses: &mut Vec<TableStatus>,
    parse: impl FnOnce(&Sheet<'_>) -> Result<T, RulesError>,
) -> Option<T> {
    let mut status = TableStatus {
        name: name.to_owned(),
        needed_by,
        meta: None,
        error: None,
    };
    let fetched: Option<FetchedTable> = match source.fetch(name) {
        Ok(f) => f,
        Err(e) => {
            status.error = Some(e);
            statuses.push(status);
            return None;
        }
    };
    let Some(fetched) = fetched else {
        status.error = Some(RulesError::MissingTable {
            table: name.to_owned(),
        });
        statuses.push(status);
        return None;
    };
    status.meta = Some(TableMeta {
        name: name.to_owned(),
        provider: fetched.provider.clone(),
        layer: fetched.layer.clone(),
        shadowed: fetched.shadowed.clone(),
        rows: fetched.table.row_count(),
        columns: fetched.table.column_count(),
    });
    let sheet = Sheet::new(name, &fetched.table);
    match parse(&sheet) {
        Ok(value) => {
            statuses.push(status);
            Some(value)
        }
        Err(e) => {
            status.error = Some(e);
            statuses.push(status);
            None
        }
    }
}

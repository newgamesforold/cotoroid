// SPDX-License-Identifier: GPL-3.0-or-later

//! Character creation for the title screen (ADR-0044, design section 8.2),
//! engine-free: the tables a profile gives creation, the draft a screen
//! sends, the creation view it draws, the readable issue texts, the run
//! arguments and header of a draft, the random names and the preview body.
//! The `CotoroidWorld` calls in `world/creation_api.rs` only convert [`Val`]
//! to Godot values and back, so everything here runs in a plain test.
//!
//! The core decides every number (`cotoroid_core::creation`); this file reads
//! the profile's resources once ([`CreationData::load`]), puts the core's
//! answer into the shape of the adapter contract and writes the texts the
//! core's issues stand for, naming the rule (an ability, a skill, a feat by
//! its talk-table name).

use cotoroid_assets::convert::PREVIEW_CLOTHES;
use cotoroid_core::creation::{
    CreationIssue, CreationTables, CreationView, MAX_NAME_CHARS, NameFilter, creation_view,
};
use cotoroid_core::creature::NEUTRAL_GOOD_EVIL;
use cotoroid_core::items::body_appearance_for;
use cotoroid_core::{
    AbilityScores, ClassRef, ClassTable, PlayerClass, PlayerName, PlayerSpec, PortraitTable,
    TalkTable,
};
use cotoroid_formats::gff::Gff;
use cotoroid_formats::ltr::{Ltr, generate};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_resources::{ResRef, ResourceKey, ResourceManager, ResourceType};
use cotoroid_rules::{
    Ability, FeatId, FeatRefusal, POINT_BUY_MAX, POINT_BUY_MIN, POINT_BUY_POOL, RulesTables,
    SkillId, TableSource,
};

use crate::session::SessionError;

/// The most letters of a generated first or last name.
pub const RANDOM_NAME_LETTERS: usize = 8;
/// How many seeds `random_name` tries before it gives up on the filter.
const RANDOM_NAME_TRIES: u64 = 8;
/// The offset of the last name's seed from the first name's, so the two
/// names do not draw the same stream.
const LAST_NAME_SEED_OFFSET: u64 = 0x9E37_79B9;

/// The names of the six abilities, in `ABILITY_*` order.
pub const ABILITY_NAMES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

// ---- a value the glue converts -----------------------------------------------------

/// A plain value tree: what the adapter functions answer, before the glue
/// turns it into Godot values. `IntMap` is a dictionary with integer keys.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<Val>),
    /// A dictionary with string keys, in insertion order.
    Map(Vec<(String, Val)>),
    /// A dictionary with integer keys, in insertion order.
    IntMap(Vec<(i64, Val)>),
}

impl Val {
    fn map<const N: usize>(entries: [(&str, Val); N]) -> Self {
        Self::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        )
    }

    fn text(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }

    fn int(n: impl Into<i64>) -> Self {
        Self::Int(n.into())
    }

    fn ints(values: &[i32]) -> Self {
        Self::Arr(values.iter().map(|v| Self::Int(i64::from(*v))).collect())
    }

    fn strings(values: impl IntoIterator<Item = String>) -> Self {
        Self::Arr(values.into_iter().map(Self::Str).collect())
    }

    /// The value of key `key` of a string-keyed dictionary.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Val> {
        match self {
            Self::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value of integer key `key` of an integer-keyed dictionary.
    #[must_use]
    pub fn get_int(&self, key: i64) -> Option<&Val> {
        match self {
            Self::IntMap(m) => m.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The integer, when this is one.
    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The boolean, when this is one.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The string, when this is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The items, when this is an array.
    #[must_use]
    pub fn as_arr(&self) -> Option<&[Val]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }
}

// ---- the draft ------------------------------------------------------------------

/// The draft a screen sends (adapter contract). Every field is optional;
/// the screen's defaults are the core's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// A `classes.2da` row; `None`: the default class.
    pub class: Option<i32>,
    /// 0 male, 1 female; `None`: the default player's.
    pub gender: Option<i32>,
    /// A `portraits.2da` row; `None`: the first for the gender.
    pub portrait: Option<i32>,
    /// The six scores; `None`: the class defaults.
    pub abilities: Option<[i32; 6]>,
    /// `(skill row, ranks)`; empty: the recommended template.
    pub skills: Vec<(i32, i32)>,
    /// The chosen feat rows; empty: the recommended pick.
    pub feats: Vec<i32>,
    /// The first name.
    pub first: String,
    /// The last name.
    pub last: String,
}

impl Draft {
    /// The spec the draft describes, marked as made by creation.
    #[must_use]
    pub fn spec(&self) -> PlayerSpec {
        let name = (!self.first.is_empty() || !self.last.is_empty()).then(|| PlayerName {
            first: self.first.clone(),
            last: self.last.clone(),
        });
        PlayerSpec {
            classes: self
                .class
                .map(|row| {
                    vec![PlayerClass {
                        class: ClassRef::Row(row),
                        level: 1,
                    }]
                })
                .unwrap_or_default(),
            gender: self.gender,
            abilities: self.abilities.map(AbilityScores::from_array),
            skills: self.skills.clone(),
            name,
            portrait: self.portrait,
            feats: self.feats.clone(),
            creation: true,
            ..PlayerSpec::default()
        }
    }

    /// The `pc_*` values `module.gd` sets on the world, as the strings the
    /// `--pc-*` options take. Values the draft does not set stay empty.
    #[must_use]
    pub fn args(&self) -> CreationArgs {
        let name = if self.first.is_empty() && self.last.is_empty() {
            String::new()
        } else if self.last.is_empty() {
            self.first.clone()
        } else {
            format!("{}:{}", self.first, self.last)
        };
        CreationArgs {
            pc_class: self.class.map(|c| c.to_string()).into_iter().collect(),
            pc_gender: self.gender.map(|g| g.to_string()).unwrap_or_default(),
            pc_portrait: self.portrait.map(|p| p.to_string()).unwrap_or_default(),
            pc_abilities: self
                .abilities
                .map(|a| a.map(|s| s.to_string()).join(","))
                .unwrap_or_default(),
            pc_skill: self
                .skills
                .iter()
                .map(|(row, ranks)| format!("{row}:{ranks}"))
                .collect(),
            pc_feat: self.feats.iter().map(ToString::to_string).collect(),
            pc_name: name,
            pc_creation: true,
        }
    }
}

/// The `pc_*` properties of a draft (see [`Draft::args`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreationArgs {
    /// `pc_class`: the row, or empty for the default class.
    pub pc_class: Vec<String>,
    /// `pc_gender`.
    pub pc_gender: String,
    /// `pc_portrait`.
    pub pc_portrait: String,
    /// `pc_abilities`: `a,b,c,d,e,f`.
    pub pc_abilities: String,
    /// `pc_skill`: `row:ranks` each.
    pub pc_skill: Vec<String>,
    /// `pc_feat`: one row each.
    pub pc_feat: Vec<String>,
    /// `pc_name`: `First[:Last]`.
    pub pc_name: String,
    /// `pc_creation`: always true.
    pub pc_creation: bool,
}

// ---- the preview body ---------------------------------------------------------------

/// The body and head of an `appearance.2da` row, as `player_body` answers
/// (the cached flags are the glue's: it holds the model index).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewBody {
    /// Whether the row is a split body the rule applies to.
    pub ok: bool,
    /// The body model resref, in the preview clothes' variant.
    pub model: String,
    /// The body texture resref (empty: the model's own).
    pub texture: String,
    /// The undressed body, `modela`.
    pub fallback_model: String,
    /// The head model resref (empty: none).
    pub head: String,
}

/// The head models of a profile (`heads`), by row.
#[must_use]
pub fn heads(manager: &ResourceManager) -> Vec<Option<String>> {
    let table = read(manager, "heads", ResourceType::TwoDa).and_then(|b| TwoDa::parse(&b).ok());
    table.map_or_else(Vec::new, |t| {
        (0..t.row_count())
            .map(|r| resref_cell(t.cell_by_name(r, "head")))
            .collect()
    })
}

fn split_body(
    rules: &RulesTables,
    heads: &[Option<String>],
    appearance: i32,
    armour: Option<(i32, u8)>,
    good_evil: i32,
) -> PreviewBody {
    let Some(body) = body_appearance_for(rules, appearance, armour, good_evil) else {
        return PreviewBody::default();
    };
    let row = u32::try_from(appearance)
        .ok()
        .and_then(|a| rules.appearances.get(cotoroid_rules::AppearanceId(a)));
    let extra = |key: &str| row.and_then(|r| r.extra.get(key)?.as_deref());
    let head = ["normalhead", "backuphead"]
        .iter()
        .filter_map(|c| extra(c)?.trim().parse::<usize>().ok())
        .find_map(|h| heads.get(h).cloned().flatten())
        .unwrap_or_default();
    PreviewBody {
        ok: true,
        model: body.model,
        texture: body.texture.unwrap_or_default(),
        fallback_model: resref_cell(extra("modela")).unwrap_or_default(),
        head,
    }
}

/// [`CreationData::template_body`] with the tables of a game that is played.
#[must_use]
pub fn template_body(
    rules: &RulesTables,
    heads: &[Option<String>],
    appearance: i32,
    armour: Option<(i32, u8)>,
    good_evil: i32,
) -> PreviewBody {
    let split = split_body(rules, heads, appearance, armour, good_evil);
    if split.ok {
        return split;
    }
    let row = u32::try_from(appearance)
        .ok()
        .and_then(|a| rules.appearances.get(cotoroid_rules::AppearanceId(a)));
    let extra = |key: &str| row.and_then(|r| r.extra.get(key)?.as_deref());
    let Some(model) = resref_cell(extra("race")) else {
        return PreviewBody::default();
    };
    PreviewBody {
        ok: true,
        model,
        texture: resref_cell(extra("racetex")).unwrap_or_default(),
        fallback_model: String::new(),
        head: String::new(),
    }
}

// ---- the data -------------------------------------------------------------------------

/// What creation reads from a profile, loaded once.
#[derive(Debug)]
pub struct CreationData {
    rules: RulesTables,
    classes: ClassTable,
    portraits: PortraitTable,
    filter: NameFilter,
    talk: Option<TalkTable>,
    /// `humanm`, `humanf`, `humanl`.
    ltr: [Option<Ltr>; 3],
    /// The `head` column of `heads.2da`, by row.
    heads: Vec<Option<String>>,
    /// The preview clothes' base item and texture variation.
    clothes: Option<(i32, u8)>,
}

fn read(manager: &ResourceManager, name: &str, ty: ResourceType) -> Option<Vec<u8>> {
    let key = ResourceKey::new(ResRef::new(name).ok()?, ty);
    manager.resolve(&key).ok().flatten().map(|r| r.bytes)
}

fn resref_cell(cell: Option<&str>) -> Option<String> {
    let v = cell?.trim();
    (!v.is_empty() && v != "****" && !v.eq_ignore_ascii_case("null"))
        .then(|| v.to_ascii_lowercase())
}

impl CreationData {
    /// Reads the tables creation needs through `manager`: the rules tables,
    /// `classes`, `portraits`, `namefilter`, `heads`, the LTR files
    /// `humanm`, `humanf`, `humanl` and the preview clothes. `talk` is the
    /// profile's `dialog.tlk` when it has one.
    ///
    /// # Errors
    ///
    /// The profile has no readable `classes.2da` (nothing to create).
    pub fn load(manager: &ResourceManager, talk: Option<TalkTable>) -> Result<Self, SessionError> {
        let two_da = |name: &str| {
            read(manager, name, ResourceType::TwoDa).and_then(|b| TwoDa::parse(&b).ok())
        };
        let report = RulesTables::load_report(manager as &dyn TableSource);
        let mut rules = report.tables;
        rules.set_game_traits(manager.game().traits());
        let classes = two_da("classes")
            .map(|t| ClassTable::from_twoda_for(&t, manager.game().traits()))
            .ok_or_else(|| SessionError("the profile has no classes.2da".into()))?;
        let portraits = two_da("portraits")
            .map(|t| PortraitTable::from_twoda(&t))
            .unwrap_or_default();
        let filter = two_da("namefilter")
            .map(|t| NameFilter::from_twoda(&t))
            .unwrap_or_default();
        let heads = heads(manager);
        let ltr = ["humanm", "humanf", "humanl"]
            .map(|n| read(manager, n, ResourceType::Ltr).and_then(|b| Ltr::parse(&b).ok()));
        let clothes = read(manager, PREVIEW_CLOTHES, ResourceType::Uti)
            .and_then(|b| Gff::parse(&b).ok())
            .and_then(|g| {
                let base = i32::try_from(g.root.get_integer("BaseItem")?).ok()?;
                let variation = g
                    .root
                    .get_integer("TextureVar")
                    .and_then(|v| u8::try_from(v).ok())
                    .unwrap_or(1);
                Some((base, variation))
            });
        Ok(Self {
            rules,
            classes,
            portraits,
            filter,
            talk,
            ltr,
            heads,
            clothes,
        })
    }

    fn tables(&self) -> CreationTables<'_> {
        CreationTables {
            rules: &self.rules,
            classes: &self.classes,
            portraits: &self.portraits,
            name_filter: &self.filter,
            talk: self.talk.as_ref(),
        }
    }

    /// The portraits table (the converter test and the probe read it).
    #[must_use]
    pub fn portraits(&self) -> &PortraitTable {
        &self.portraits
    }

    // ---- names ----

    fn talk_text(&self, strref: Option<i32>) -> Option<String> {
        let id = u32::try_from(strref?).ok()?;
        self.talk
            .as_ref()?
            .text(id)
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    fn skill_name(&self, row: i32) -> String {
        let r = u32::try_from(row)
            .ok()
            .and_then(|s| self.rules.skills.get(SkillId(s)));
        r.and_then(|r| self.talk_text(r.name_strref))
            .or_else(|| r.and_then(|r| r.label.clone()))
            .unwrap_or_else(|| format!("skill {row}"))
    }

    #[must_use]
    pub fn feat_name(&self, row: i32) -> String {
        let r = u32::try_from(row)
            .ok()
            .and_then(|f| self.rules.feats.get(FeatId(f)));
        r.and_then(|r| self.talk_text(r.name_strref))
            .or_else(|| r.and_then(|r| r.label.clone()))
            .unwrap_or_else(|| format!("feat {row}"))
    }

    fn class_name(&self, row: i32) -> String {
        let r = u32::try_from(row)
            .ok()
            .and_then(|c| self.rules.classes.get(cotoroid_rules::ClassId(c)));
        r.and_then(|r| self.talk_text(r.name_strref))
            .or_else(|| r.map(|r| r.label.clone()))
            .unwrap_or_else(|| format!("class {row}"))
    }

    // ---- the issues ----

    /// Every feat that class `class` can choose at some level, with what each needs, and the `known` ones, with their names and
    /// icons ([`crate::growth::feats`]).
    #[must_use]
    pub fn feat_growth(
        &self,
        class: i32,
        known: &[i32],
    ) -> Vec<(crate::growth::Growth, String, String)> {
        let all = crate::growth::feats(&self.rules, class, known);
        let named = all.into_iter().map(|one| {
            let id = u32::try_from(one.row).ok().map(FeatId);
            let icon = id.and_then(|id| self.rules.feats.get(id)?.icon.clone());
            let name = self.feat_name(one.row);
            (one, name, icon.unwrap_or_default())
        });
        named.collect()
    }

    /// The description of a feat.
    #[must_use]
    pub fn feat_description(&self, row: i32) -> Option<String> {
        let feat = self.rules.feats.get(FeatId(u32::try_from(row).ok()?))?;
        self.talk_text(feat.description_strref)
    }

    /// Why a feat cannot be picked, as a sentence fragment naming what it
    /// needs.
    #[must_use]
    pub fn refusal_text(&self, refusal: &FeatRefusal) -> String {
        match refusal {
            FeatRefusal::UnknownFeat => "there is no such feat".to_owned(),
            FeatRefusal::Placeholder => "it is not a feat".to_owned(),
            FeatRefusal::Held => "the character already has it".to_owned(),
            FeatRefusal::NotOnList => "the class cannot take it at level 1".to_owned(),
            FeatRefusal::NeedsLevel(n) => format!("needs character level {n}"),
            FeatRefusal::NeedsFeat(f) => {
                format!("needs {}", self.feat_name(i32::try_from(f.0).unwrap_or(-1)))
            }
            FeatRefusal::NeedsOneOf(fs) => format!(
                "needs one of {}",
                fs.iter()
                    .map(|f| self.feat_name(i32::try_from(f.0).unwrap_or(-1)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            FeatRefusal::NeedsSkill(s) => format!(
                "needs a rank in {}",
                self.skill_name(i32::try_from(s.0).unwrap_or(-1))
            ),
            FeatRefusal::NeedsAbility { ability, minimum } => format!(
                "needs {} {minimum}",
                ABILITY_NAMES
                    .get(usize::from(*ability))
                    .copied()
                    .unwrap_or("an ability score")
            ),
            FeatRefusal::NeedsAttackBonus(n) => format!("needs a base attack bonus of {n}"),
        }
    }

    /// An issue as a sentence that names the rule.
    #[must_use]
    pub fn issue_text(&self, issue: &CreationIssue) -> String {
        let ability = |i: u8| {
            ABILITY_NAMES
                .get(usize::from(i))
                .copied()
                .unwrap_or("Ability")
        };
        match issue {
            CreationIssue::MultipleClasses(n) => {
                format!("A new character has one class, {n} were chosen")
            }
            CreationIssue::NotLevelOne(l) => {
                format!("A new character starts at level 1, not level {l}")
            }
            CreationIssue::UnknownClass => "The class is not in the game's class table".to_owned(),
            CreationIssue::NotACreationClass(row) => {
                format!("{} cannot be chosen at creation", self.class_name(*row))
            }
            CreationIssue::BadGender(_) => "The gender must be male or female".to_owned(),
            CreationIssue::AbilityOutOfRange {
                ability: a, score, ..
            } => {
                if *score < POINT_BUY_MIN {
                    format!(
                        "{} {score} is below the minimum {POINT_BUY_MIN}",
                        ability(*a)
                    )
                } else {
                    format!(
                        "{} {score} is above the maximum {POINT_BUY_MAX}",
                        ability(*a)
                    )
                }
            }
            CreationIssue::PointBuyOverBudget { cost } => {
                format!("The abilities cost {cost} points, only {POINT_BUY_POOL} can be spent")
            }
            CreationIssue::SkillNotTrainable(row) => {
                format!("{} cannot be trained by this class", self.skill_name(*row))
            }
            CreationIssue::SkillOverCap { skill, ranks, cap } => {
                if *ranks < 0 {
                    format!("{} cannot have negative ranks", self.skill_name(*skill))
                } else {
                    format!(
                        "{} has {ranks} ranks, the most at level 1 is {cap}",
                        self.skill_name(*skill)
                    )
                }
            }
            CreationIssue::SkillsOverBudget { cost, points } => {
                format!("The skills cost {cost} points, only {points} can be spent")
            }
            CreationIssue::TooManyFeats { picked, picks } => {
                format!("{picked} feats are chosen, this class has {picks} at level 1")
            }
            CreationIssue::FeatNotPickable { feat, reason } => format!(
                "{} cannot be taken: {}",
                self.feat_name(*feat),
                self.refusal_text(reason)
            ),
            CreationIssue::PortraitUnknown(_) | CreationIssue::PortraitNotForPlayer(_) => {
                "That portrait is not offered to the player".to_owned()
            }
            CreationIssue::PortraitWrongSex(_) => {
                "That portrait is for the other gender".to_owned()
            }
            CreationIssue::PortraitNotHuman(_) => "That portrait is not human".to_owned(),
            CreationIssue::PortraitNoBody(_) => {
                "That portrait has no body for this class".to_owned()
            }
            CreationIssue::AppearanceGiven => {
                "The body comes from the portrait, not from an appearance row".to_owned()
            }
            CreationIssue::ForceGiven => "A new character has no Force powers".to_owned(),
            CreationIssue::NameMissing => "The character needs a name".to_owned(),
            CreationIssue::NameEmpty => "The first name is empty".to_owned(),
            CreationIssue::NameNotTrimmed => {
                "The name has spaces at the start or end of a part".to_owned()
            }
            CreationIssue::NameNotPrintable => {
                "The name has characters that cannot be shown".to_owned()
            }
            CreationIssue::NameTooLong(_) => {
                format!("Name is longer than {MAX_NAME_CHARS} characters")
            }
            CreationIssue::NameFiltered => "That name is not allowed".to_owned(),
            other => other.to_string(),
        }
    }

    /// The readable issues of a draft (`PlayerSpec::check_creation`); empty
    /// when it is legal.
    #[must_use]
    pub fn check(&self, spec: &PlayerSpec) -> Vec<String> {
        spec.check_creation_in(&self.classes, &self.rules, &self.portraits, &self.filter)
            .err()
            .unwrap_or_default()
            .iter()
            .map(|i| self.issue_text(i))
            .collect()
    }

    // ---- the view ----

    /// The creation view of a draft in the shape of the adapter contract.
    #[must_use]
    pub fn view(&self, draft: &Draft) -> Val {
        let spec = draft.spec();
        let v = creation_view(&self.tables(), &spec);
        self.view_val(&v)
    }

    fn view_val(&self, v: &CreationView) -> Val {
        let class_row = v.class;
        let options = v
            .options
            .as_ref()
            .and_then(|o| o.classes.iter().find(|c| Some(c.class.row) == class_row));
        let classes = Val::Arr(
            v.classes
                .iter()
                .map(|c| {
                    Val::map([
                        ("row", Val::int(c.class.row)),
                        ("label", Val::text(&c.class.label)),
                        (
                            "name",
                            Val::text(
                                c.class
                                    .name
                                    .clone()
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or_else(|| c.class.label.clone()),
                            ),
                        ),
                        (
                            "description",
                            Val::text(
                                self.talk_text(
                                    c.description_ref.and_then(|r| i32::try_from(r).ok()),
                                )
                                .unwrap_or_default(),
                            ),
                        ),
                        ("hit_die", Val::int(c.hit_die)),
                        ("default_abilities", Val::ints(&c.default_abilities)),
                        ("skill_points", Val::int(c.skill_points)),
                        ("skill_points_per_level", Val::int(c.skill_points_per_level)),
                        (
                            "granted_feats",
                            Val::int(i64::try_from(c.granted_feats).unwrap_or(0)),
                        ),
                    ])
                })
                .collect(),
        );
        let portraits = Val::Arr(
            v.portraits
                .iter()
                .map(|p| {
                    Val::map([
                        ("row", Val::int(p.row)),
                        (
                            "base_resref",
                            Val::text(p.base_resref.clone().unwrap_or_default()),
                        ),
                        ("appearance", Val::int(p.appearance)),
                    ])
                })
                .collect(),
        );
        let pb = &v.point_buy;
        let point_buy = Val::map([
            ("pool", Val::int(pb.pool)),
            ("spent", Val::int(pb.spent.unwrap_or(0))),
            ("left", Val::int(pb.left.unwrap_or(0))),
            ("in_range", Val::Bool(pb.spent.is_some())),
            (
                "abilities",
                Val::Arr(
                    pb.abilities
                        .iter()
                        .map(|a| {
                            Val::map([
                                ("score", Val::int(a.score)),
                                ("modifier", Val::int(a.modifier)),
                                ("raise_cost", Val::int(a.raise_cost.unwrap_or(-1))),
                                ("can_raise", Val::Bool(a.can_raise)),
                                ("can_lower", Val::Bool(a.can_lower)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ]);
        let recommended = v.recommended.as_ref().map_or_else(
            || {
                Val::map([
                    ("abilities", Val::Arr(Vec::new())),
                    ("skills", Val::IntMap(Vec::new())),
                    ("feats", Val::Arr(Vec::new())),
                ])
            },
            |r| {
                Val::map([
                    ("abilities", Val::ints(&r.abilities)),
                    (
                        "skills",
                        Val::IntMap(
                            r.skills
                                .iter()
                                .map(|(s, n)| (i64::from(*s), Val::int(*n)))
                                .collect(),
                        ),
                    ),
                    ("feats", Val::ints(&r.feats)),
                ])
            },
        );

        // Ranks and totals come from the preview sheet.
        let totals = |skill: i32| {
            v.preview
                .as_ref()
                .and_then(|p| p.skills.iter().find(|s| s.skill == skill))
                .map_or((0, 0), |s| (s.ranks, s.total))
        };
        let skill_rows: Vec<(i32, bool, i32, i32)> = options
            .map(|o| {
                o.skills
                    .iter()
                    .map(|s| (s.skill.row, s.class_skill, s.cost, s.max_rank))
                    .collect()
            })
            .unwrap_or_default();
        let key_of = |skill: i32| -> i64 {
            u32::try_from(skill)
                .ok()
                .and_then(|s| self.rules.skills.get(SkillId(s)))
                .and_then(|r| r.key_ability)
                .map_or(0, ability_index)
        };
        let skills = Val::Arr(
            skill_rows
                .iter()
                .map(|(row, class_skill, cost, max_rank)| {
                    let r = u32::try_from(*row)
                        .ok()
                        .and_then(|s| self.rules.skills.get(SkillId(s)));
                    let (ranks, total) = totals(*row);
                    Val::map([
                        ("row", Val::int(*row)),
                        ("name", Val::text(self.skill_name(*row))),
                        (
                            "description",
                            Val::text(
                                self.talk_text(r.and_then(|r| r.description_strref))
                                    .unwrap_or_default(),
                            ),
                        ),
                        (
                            "icon",
                            Val::text(r.and_then(|r| r.icon.clone()).unwrap_or_default()),
                        ),
                        ("class_skill", Val::Bool(*class_skill)),
                        ("cost", Val::int(*cost)),
                        ("max_rank", Val::int(*max_rank)),
                        ("ranks", Val::int(ranks)),
                        ("total", Val::int(total)),
                        ("key_ability", Val::Int(key_of(*row))),
                    ])
                })
                .collect(),
        );
        let mut used_by: Vec<Vec<String>> = vec![Vec::new(); 6];
        for (row, ..) in &skill_rows {
            if let Some(list) = used_by.get_mut(usize::try_from(key_of(*row)).unwrap_or(0)) {
                list.push(self.skill_name(*row));
            }
        }
        let feat_val = |row: i32, refusal: String| {
            let r = u32::try_from(row)
                .ok()
                .and_then(|f| self.rules.feats.get(FeatId(f)));
            Val::map([
                ("row", Val::int(row)),
                ("name", Val::text(self.feat_name(row))),
                (
                    "description",
                    Val::text(
                        self.talk_text(r.and_then(|r| r.description_strref))
                            .unwrap_or_default(),
                    ),
                ),
                (
                    "icon",
                    Val::text(r.and_then(|r| r.icon.clone()).unwrap_or_default()),
                ),
                ("refusal", Val::text(refusal)),
            ])
        };
        let granted: Vec<i32> = options
            .map(|o| o.granted_feats.iter().map(|f| f.row).collect())
            .unwrap_or_default();
        let granted_feats = Val::Arr(
            granted
                .iter()
                .map(|f| match feat_val(*f, String::new()) {
                    Val::Map(mut m) => {
                        m.retain(|(k, _)| k != "refusal");
                        Val::Map(m)
                    }
                    other => other,
                })
                .collect(),
        );
        let feats = Val::Arr(
            v.feat_candidates
                .iter()
                .map(|c| {
                    feat_val(
                        c.feat.row,
                        c.refusal
                            .as_ref()
                            .map(|r| self.refusal_text(r))
                            .unwrap_or_default(),
                    )
                })
                .collect(),
        );
        let chosen: Vec<i32> = v.preview.as_ref().map_or_else(Vec::new, |p| {
            p.feats
                .iter()
                .copied()
                .filter(|f| !granted.contains(f))
                .collect()
        });
        let sheet = v.preview.as_ref().map_or_else(
            || Val::Map(Vec::new()),
            |p| {
                Val::map([
                    ("vitality", Val::int(p.vitality)),
                    ("force_points", Val::int(p.force_points)),
                    ("defence", Val::int(p.defence)),
                    ("base_attack", Val::int(p.base_attack_bonus)),
                    ("melee_attack", Val::int(p.melee_attack_bonus)),
                    ("ranged_attack", Val::int(p.ranged_attack_bonus)),
                    ("saves", Val::ints(&p.saves)),
                ])
            },
        );
        Val::map([
            ("ok", Val::Bool(true)),
            ("error", Val::text("")),
            ("classes", classes),
            ("class", Val::int(class_row.unwrap_or(-1))),
            ("gender", Val::int(v.gender)),
            ("portraits", portraits),
            ("point_buy", point_buy),
            ("recommended", recommended),
            (
                "skill_points",
                Val::int(options.map_or(0, |o| o.skill_points)),
            ),
            (
                "skill_points_left",
                Val::int(v.preview.as_ref().map_or(0, |p| p.skill_points_left)),
            ),
            ("skills", skills),
            ("granted_feats", granted_feats),
            (
                "feat_picks",
                Val::int(options.map_or(0, |o| o.feat_picks[0])),
            ),
            (
                "feat_picks_bonus",
                Val::int(options.map_or(0, |o| o.feat_picks[1])),
            ),
            ("feats", feats),
            ("chosen_feats", Val::ints(&chosen)),
            ("sheet", sheet),
            (
                "issues",
                Val::strings(v.issues.iter().map(|i| self.issue_text(i))),
            ),
            (
                "ability_used_by",
                Val::Arr(used_by.into_iter().map(Val::strings).collect()),
            ),
        ])
    }

    // ---- names ----

    /// A random `(first, last)` name from the LTR files, each part at most
    /// [`RANDOM_NAME_LETTERS`] letters, retrying with the next seed while
    /// `namefilter.2da` refuses it. Both parts are empty when an LTR file is
    /// missing.
    #[must_use]
    pub fn random_name(&self, gender: i32, seed: i64) -> (String, String) {
        let first_ltr = if gender == 1 {
            &self.ltr[1]
        } else {
            &self.ltr[0]
        };
        let (Some(first_ltr), Some(last_ltr)) = (first_ltr.as_ref(), self.ltr[2].as_ref()) else {
            return (String::new(), String::new());
        };
        // The seed's bits, so a negative one is as good as any.
        let base = u64::from_le_bytes(seed.to_le_bytes());
        let mut name = (String::new(), String::new());
        for i in 0..RANDOM_NAME_TRIES {
            let s = base.wrapping_add(i);
            name = (
                generate(first_ltr, s, RANDOM_NAME_LETTERS),
                generate(
                    last_ltr,
                    s.wrapping_add(LAST_NAME_SEED_OFFSET),
                    RANDOM_NAME_LETTERS,
                ),
            );
            let full = PlayerName {
                first: name.0.clone(),
                last: name.1.clone(),
            }
            .full();
            if !self.filter.refuses(&full) {
                return name;
            }
        }
        name
    }

    // ---- the body ----

    /// The preview body of an `appearance.2da` row: the model and texture it
    /// shows in the preview clothes, the undressed body and the head.
    #[must_use]
    pub fn body(&self, appearance: i32) -> PreviewBody {
        self.body_wearing(appearance, self.clothes, NEUTRAL_GOOD_EVIL)
    }

    /// The same for a body wearing `armour` (base item and texture variation),
    /// or nothing, at the alignment `good_evil`.
    #[must_use]
    pub fn body_wearing(
        &self,
        appearance: i32,
        armour: Option<(i32, u8)>,
        good_evil: i32,
    ) -> PreviewBody {
        split_body(&self.rules, &self.heads, appearance, armour, good_evil)
    }

    /// The body a template of `appearance` shows wearing `armour`: a split
    /// body by [`CreationData::body_wearing`], else the row's whole model
    /// (`race`, with `racetex` as its texture and no separate head), as droids
    /// and other creatures of `modeltype` other than `B` have.
    #[must_use]
    pub fn template_body(
        &self,
        appearance: i32,
        armour: Option<(i32, u8)>,
        good_evil: i32,
    ) -> PreviewBody {
        template_body(&self.rules, &self.heads, appearance, armour, good_evil)
    }

    /// The `appearance.2da` rows of the bodies `portraits.2da` offers the
    /// player (the three builds of every `forpc` row), for the probe.
    #[must_use]
    pub fn player_appearance_rows(&self) -> Vec<i32> {
        let mut rows: Vec<i32> = self
            .portraits
            .rows()
            .filter(|(_, p)| p.for_pc)
            .flat_map(|(_, p)| p.appearance.into_iter().flatten())
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    /// (Effects board) Every `appearance.2da` row that gives a body
    /// ([`CreationData::template_body`] with no armour), in row order: its
    /// number, its `label` (empty for none), whether the player may take it
    /// ([`CreationData::player_appearance_rows`]) and its body.
    #[must_use]
    pub fn appearance_list(&self) -> Vec<AppearanceEntry> {
        let player = self.player_appearance_rows();
        self.rules
            .appearances
            .iter()
            .filter_map(|r| {
                let row = i32::try_from(r.id.0).ok()?;
                let body = self.template_body(row, None, NEUTRAL_GOOD_EVIL);
                body.ok.then(|| AppearanceEntry {
                    row,
                    label: r.label.clone().unwrap_or_default(),
                    player: player.binary_search(&row).is_ok(),
                    body,
                })
            })
            .collect()
    }
}

/// One row of [`CreationData::appearance_list`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceEntry {
    /// The `appearance.2da` row.
    pub row: i32,
    /// Its `label` (empty for none).
    pub label: String,
    /// Whether `portraits.2da` offers it to the player.
    pub player: bool,
    /// Its body with no armour.
    pub body: PreviewBody,
}

fn ability_index(a: Ability) -> i64 {
    match a {
        Ability::Str => 0,
        Ability::Dex => 1,
        Ability::Con => 2,
        Ability::Int => 3,
        Ability::Wis => 4,
        Ability::Cha => 5,
    }
}

/// Refuses a spec marked as made by creation that fails
/// `PlayerSpec::check_creation` against the tables `manager` serves: the
/// error text joins the readable issues. Used by `load_module*` when
/// `pc_creation` is set.
///
/// # Errors
///
/// The profile's tables cannot be read, or the spec has issues.
pub fn refuse_illegal(manager: &ResourceManager, spec: &PlayerSpec) -> Result<(), SessionError> {
    let data = CreationData::load(manager, None)?;
    let issues = data.check(spec);
    if issues.is_empty() {
        Ok(())
    } else {
        Err(SessionError(format!(
            "the character is not legal: {}",
            issues.join("; ")
        )))
    }
}

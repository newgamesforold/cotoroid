// SPDX-License-Identifier: GPL-3.0-or-later

//! The queries behind the player screens (ADR-0038, protocol v21): what one
//! pending level may take ([`World::level_up_options`]), the derived
//! character sheet ([`World::character_sheet_view`]) and the journal with
//! its texts ([`World::journal_text_view`]).
//!
//! All three are read-only: they run no script, draw no random number and
//! change nothing (ADR-0016), and none of them is hashed.
//!
//! * **Eligibility is the command's.** The options of a level are built from
//!   [`crate::levelup::level_base`], [`crate::levelup::feat_lists`],
//!   [`crate::levelup::power_pick_allowed`] and the rules crate's
//!   `skill_terms`, the functions `CoreCommand::LevelUp` validates with, so a
//!   pick offered is a pick the command accepts on its own, and a pick
//!   refused is not offered. (The command also checks that the actor is the
//!   player or a party member; the query answers for any creature with a
//!   sheet.)
//! * **References are state, strings are presentation.** Every named row
//!   carries its table row, its `label` and the talk-table reference of its
//!   name; the resolved name is filled from the talk table attached at the
//!   moment of the query (ADR-0025 amendment 2) and is `None` without one.
//! * **The journal text is content.** `global.jrl` is read when a module is
//!   loaded or a save is restored ([`JournalDefs`]), is never saved and
//!   never hashed. A quest or an entry the journal does not define is
//!   answered with `None` texts, never an error.
//!
//! Nothing here names a class, skill, feat, power or quest of the game.

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_formats::jrl::Jrl;
use cotoroid_protocol::{
    CharacterSheetView, EntityId, JournalTextView, LevelUpClassView, LevelUpFeatNeed,
    LevelUpFeatView, LevelUpOptionsView, LevelUpRefusal, LevelUpSkillView, RowText,
    SheetAbilityView, SheetClassView, SheetPowerView, SheetSkillView,
};
use cotoroid_rules::levelup::{FeatGap, FeatStanding};
use cotoroid_rules::{ClassId, FeatId, PickState, RulesTables};

use crate::creature::{CreatureSheet, MAX_CLASSES};
use crate::derived::weapon_ability_modifier;
use crate::dialogue::TalkTable;
use crate::items::text::LocText;
use crate::levelup::{LevelBase, level_base, power_pick_allowed};
use crate::world::World;

/// One quest of the journal: its name, its sort priority and its entries by
/// id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestText {
    /// The quest's name (`Name`).
    pub name: LocText,
    /// `Priority`.
    pub priority: Option<u32>,
    /// The entries by `ID`: the text and whether the entry completes the
    /// quest. The first entry of an id wins, as in
    /// [`cotoroid_formats::jrl::JrlCategory::entry`].
    pub entries: BTreeMap<u32, (LocText, bool)>,
    /// `PlotIndex`: the row of `plot.2da` the quest's experience comes from;
    /// absent or negative: the quest pays nothing.
    pub plot_index: Option<i32>,
    /// The `XP_Percentage` of the entries that have one, by `ID`, as the bits
    /// of the stored `f32`: the share of the plot row an entry pays when
    /// reached (ADR-0018 amendment 10).
    pub xp_shares: BTreeMap<u32, u32>,
}

/// The journal's texts, by lowercase quest tag (content: read from the
/// profile, never saved or hashed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalDefs {
    /// The quests by tag.
    pub quests: BTreeMap<String, QuestText>,
}

impl JournalDefs {
    /// The texts of a parsed journal. A category without a tag is left out;
    /// the first category of a tag wins.
    #[must_use]
    pub fn from_jrl(jrl: &Jrl) -> Self {
        let mut quests = BTreeMap::new();
        for category in &jrl.categories {
            let Some(tag) = category.tag.as_deref().map(str::to_ascii_lowercase) else {
                continue;
            };
            quests.entry(tag).or_insert_with(|| {
                let mut entries = BTreeMap::new();
                let mut xp_shares = BTreeMap::new();
                for e in &category.entries {
                    if let Some(id) = e.id {
                        if let Some(share) = e.xp_percentage {
                            xp_shares.entry(id).or_insert(share.to_bits());
                        }
                        entries.entry(id).or_insert_with(|| {
                            (
                                e.text.as_ref().map(LocText::from_loc).unwrap_or_default(),
                                e.is_end(),
                            )
                        });
                    }
                }
                QuestText {
                    name: category
                        .name
                        .as_ref()
                        .map(LocText::from_loc)
                        .unwrap_or_default(),
                    priority: category.priority,
                    entries,
                    plot_index: category.plot_index,
                    xp_shares,
                }
            });
        }
        Self { quests }
    }
}

fn index(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// A talk-table reference and its text: the reference when it is a
/// reference at all, the text when `talk` has some.
fn talk_text_of(talk: Option<&TalkTable>, strref: Option<i32>) -> (Option<u32>, Option<String>) {
    let reference = strref.and_then(|s| u32::try_from(s).ok());
    let text = reference
        .and_then(|s| talk.and_then(|t| t.text(s)))
        .filter(|t| !t.is_empty());
    (reference, text)
}

fn row_text(
    talk: Option<&TalkTable>,
    row: i32,
    label: Option<&str>,
    strref: Option<i32>,
) -> RowText {
    let (name_ref, name) = talk_text_of(talk, strref);
    RowText {
        row,
        label: label.unwrap_or_default().to_owned(),
        name_ref,
        name,
    }
}

/// A `classes.2da` row as text (its label and name).
pub(crate) fn class_row_text(
    rules: Option<&RulesTables>,
    talk: Option<&TalkTable>,
    class: i32,
) -> RowText {
    let row = u32::try_from(class)
        .ok()
        .and_then(|c| rules?.classes.get(ClassId(c)));
    row_text(
        talk,
        class,
        row.map(|r| r.label.as_str()),
        row.and_then(|r| r.name_strref),
    )
}

/// A `feat.2da` row as text.
pub(crate) fn feat_row_text(
    rules: Option<&RulesTables>,
    talk: Option<&TalkTable>,
    feat: i32,
) -> RowText {
    let row = u32::try_from(feat)
        .ok()
        .and_then(|f| rules?.feats.get(FeatId(f)));
    row_text(
        talk,
        feat,
        row.and_then(|r| r.label.as_deref()),
        row.and_then(|r| r.name_strref),
    )
}

/// A `skills.2da` row as text.
pub(crate) fn skill_row_text(
    rules: Option<&RulesTables>,
    talk: Option<&TalkTable>,
    skill: i32,
) -> RowText {
    let row = u32::try_from(skill)
        .ok()
        .and_then(|s| rules?.skills.get(cotoroid_rules::SkillId(s)));
    row_text(
        talk,
        skill,
        row.and_then(|r| r.label.as_deref()),
        row.and_then(|r| r.name_strref),
    )
}

/// A `spells.2da` row as text.
pub(crate) fn power_row_text(
    rules: Option<&RulesTables>,
    talk: Option<&TalkTable>,
    spell: i32,
) -> RowText {
    let row = u32::try_from(spell)
        .ok()
        .and_then(|s| rules?.spells.get(cotoroid_rules::SpellId(s)));
    let name_ref = row
        .and_then(|r| r.extra.get("name"))
        .and_then(|c| c.as_deref())
        .and_then(cotoroid_rules::cell::parse_int)
        .and_then(|v| i32::try_from(v).ok());
    row_text(talk, spell, row.and_then(|r| r.label.as_deref()), name_ref)
}

/// The options of one pending level of `sheet`: the one builder behind
/// [`World::level_up_options`] and character creation's level 0 to 1 step
/// ([`crate::creation::creation_view`], ADR-0044), so the two cannot
/// disagree. `actor` is copied into the view. A dead or missing creature is
/// the caller's business.
///
/// # Errors
///
/// The refusal of the command's level checks (the level cap, no pending
/// level, no class to take it in).
pub(crate) fn level_up_options_for(
    rules: &RulesTables,
    talk: Option<&TalkTable>,
    sheet: &CreatureSheet,
    actor: EntityId,
    player: bool,
) -> Result<LevelUpOptionsView, LevelUpRefusal> {
    // The classes the level may go in: the ones held, then the ones a
    // character can add (the command's own test, `level_base`).
    let mut candidates: Vec<i32> = sheet.classes.iter().map(|c| c.class).collect();
    if sheet.classes.len() > 1 {
        // Once a second class is on the list, levels go in the last class
        // only.
        candidates = crate::levelup::default_class(sheet).into_iter().collect();
    } else if sheet.classes.len() < MAX_CLASSES {
        candidates.extend(
            rules
                .classes
                .iter()
                .filter(|c| c.player_class)
                .map(|c| index(c.id.index()))
                .filter(|row| sheet.level_by_class(*row) == 0),
        );
    }
    let mut classes = Vec::new();
    let mut first_refusal = None;
    let mut level = (0, 0);
    for class_row in candidates {
        match level_base(rules, sheet, Some(class_row), player) {
            Ok(base) => {
                level = (base.level, base.new_level);
                classes.push(class_options(
                    rules,
                    talk,
                    sheet.level_by_class(class_row),
                    &base,
                ));
            }
            Err(e) => {
                first_refusal.get_or_insert(e);
            }
        }
    }
    if classes.is_empty() {
        return Err(first_refusal.unwrap_or(LevelUpRefusal::BadClass));
    }
    Ok(LevelUpOptionsView {
        actor,
        level: u32::try_from(level.0).unwrap_or(0),
        new_level: level.1,
        ability_points: u32::try_from(rules.ability_points_at(level.1)).unwrap_or(0),
        abilities: sheet.abilities.to_array(),
        classes,
    })
}

/// The protocol form of what a greyed feat needs.
fn feat_need(gap: FeatGap) -> LevelUpFeatNeed {
    match gap {
        FeatGap::Level(n) => LevelUpFeatNeed::Level(u32::try_from(n).unwrap_or(u32::MAX)),
        FeatGap::Ability { ability, minimum } => LevelUpFeatNeed::Ability { ability, minimum },
        FeatGap::AttackBonus(n) => LevelUpFeatNeed::AttackBonus(n),
        FeatGap::Skill(s) => LevelUpFeatNeed::Skill(index(s.index())),
    }
}

fn class_options(
    rules: &RulesTables,
    talk: Option<&TalkTable>,
    held_levels: i32,
    base: &LevelBase,
) -> LevelUpClassView {
    let class: ClassId = base.class;
    let state = PickState {
        character_level: base.new_level,
        feats: &base.held_feats,
        ranks: &base.ranks,
        powers: &base.powers,
        player: base.player,
    };
    let skills = rules
        .skills
        .iter()
        .filter_map(|s| {
            let (cost, max_rank) =
                rules.skill_terms_held(class, base.held(), s.id, base.new_level)?;
            Some(LevelUpSkillView {
                skill: skill_row_text(Some(rules), talk, index(s.id.index())),
                class_skill: rules.costs_as_class_skill(class, base.held(), s.id),
                ranks: base.ranks.get(s.id.index()).copied().unwrap_or(0),
                cost,
                max_rank,
            })
        })
        .collect();
    // A feat is listed when a pick that is left can take it
    // or would take it but for a number that is short (greyed, with the
    // first gap); a feat whose predecessor is not held is not listed.
    let stats = &base.stats;
    let feats = rules
        .feats
        .iter()
        .filter_map(|f| {
            let standing = |kind: usize, bonus: bool| {
                if base.feat_avail[kind] > 0 {
                    rules.feat_standing(class, f.id, bonus, &state, stats)
                } else {
                    FeatStanding::Hidden
                }
            };
            let (regular, bonus) = (standing(0, false), standing(1, true));
            let selectable = |s: FeatStanding| s == FeatStanding::Selectable;
            let gap = [regular, bonus].into_iter().find_map(|s| match s {
                FeatStanding::Greyed(g) => Some(g),
                _ => None,
            });
            if !selectable(regular) && !selectable(bonus) && gap.is_none() {
                return None;
            }
            Some(LevelUpFeatView {
                feat: feat_row_text(Some(rules), talk, index(f.id.index())),
                regular: selectable(regular),
                bonus: selectable(bonus),
                needs: if selectable(regular) || selectable(bonus) {
                    None
                } else {
                    gap.map(feat_need)
                },
            })
        })
        .collect();
    let powers = rules
        .spells
        .iter()
        .filter(|s| power_pick_allowed(rules, class, s.id, base.power_avail, &state))
        .map(|s| power_row_text(Some(rules), talk, index(s.id.index())))
        .collect();
    LevelUpClassView {
        class: class_row_text(Some(rules), talk, base.class_row),
        held_levels: u32::try_from(held_levels).unwrap_or(0),
        class_level: base.gain.class_level,
        hit_points: base.gain.hit_points.max(1),
        force_points: base.gain.force_points,
        attack_bonus: base.gain.attack_bonus,
        saves: [
            base.gain.saves.fortitude,
            base.gain.saves.reflex,
            base.gain.saves.will,
        ],
        skill_points: base.skill_avail,
        skills,
        granted_feats: base
            .granted
            .iter()
            .map(|f| feat_row_text(Some(rules), talk, *f))
            .collect(),
        feat_picks: base.feat_avail,
        feats,
        power_picks: base.power_avail,
        powers,
    }
}

impl World {
    /// Attaches the journal's texts from a parsed `global.jrl` (the module
    /// load and a restore do this from the profile; tests and tools call it
    /// directly). Replaces what was attached.
    pub fn attach_journal_text(&mut self, jrl: &Jrl) {
        self.journal_defs = Some(Arc::new(JournalDefs::from_jrl(jrl)));
    }

    /// The attached journal texts.
    #[must_use]
    pub fn journal_defs(&self) -> Option<&JournalDefs> {
        self.journal_defs.as_deref()
    }

    /// A talk-table reference and its text: the reference when it is a
    /// reference at all, the text when the attached table has some.
    pub(crate) fn talk_text(&self, strref: Option<i32>) -> (Option<u32>, Option<String>) {
        let reference = strref.and_then(|s| u32::try_from(s).ok());
        let text = reference
            .and_then(|s| self.talk.as_deref().and_then(|t| t.text(s)))
            .filter(|t| !t.is_empty());
        (reference, text)
    }

    fn skill_row_text(&self, rules: Option<&RulesTables>, skill: i32) -> RowText {
        skill_row_text(rules, self.talk.as_deref(), skill)
    }

    fn class_row_text(&self, rules: Option<&RulesTables>, class: i32) -> RowText {
        class_row_text(rules, self.talk.as_deref(), class)
    }

    fn feat_row_text(&self, rules: Option<&RulesTables>, feat: i32) -> RowText {
        feat_row_text(rules, self.talk.as_deref(), feat)
    }

    fn power_row_text(&self, rules: Option<&RulesTables>, spell: i32) -> RowText {
        power_row_text(rules, self.talk.as_deref(), spell)
    }

    /// `Query::LevelUpOptions`: what one pending level of `actor` may take.
    ///
    /// # Errors
    ///
    /// The refusal the command's level checks would give (a creature without
    /// a sheet, a dead one, a world without rules, the level cap, no pending
    /// level, no class to take it in), never a refusal of a pick.
    pub fn level_up_options(&self, actor: EntityId) -> Result<LevelUpOptionsView, LevelUpRefusal> {
        let sheet = self.sheet(actor).ok_or(LevelUpRefusal::NotACreature)?;
        if sheet.is_dead() {
            return Err(LevelUpRefusal::Dead);
        }
        let rules = self.rules.as_deref().ok_or(LevelUpRefusal::NoRules)?;
        level_up_options_for(
            rules,
            self.talk.as_deref(),
            sheet,
            actor,
            self.player() == Some(actor),
        )
    }

    /// `Query::CharacterSheet`: the derived sheet of `actor`, `None` for an
    /// entity without a creature sheet.
    #[must_use]
    pub fn character_sheet_view(&self, actor: EntityId) -> Option<CharacterSheetView> {
        let sheet = self.sheet(actor)?;
        let rules = self.rules.as_deref();
        let derived = self.derived(actor);
        let values = derived.as_ref().map(|d| &d.values);
        let (name_refs, name) = self.creature_name_text(actor);
        let level = sheet.hit_dice();
        let cap = rules.map_or(0, RulesTables::level_cap);
        let next_level_experience = rules.and_then(|r| {
            let next = u32::try_from(level).ok()?.checked_add(1)?;
            (cap == 0 || next <= cap)
                .then(|| r.xp_for_level(next).ok())
                .flatten()
        });
        let base = sheet.abilities.to_array();
        let abilities = std::array::from_fn(|i| {
            let (effective, modifier) = values.map_or_else(
                || (base[i], cotoroid_rules::ability_modifier(base[i])),
                |v| {
                    let eff = [
                        v.abilities.str,
                        v.abilities.dex,
                        v.abilities.con,
                        v.abilities.int,
                        v.abilities.wis,
                        v.abilities.cha,
                    ][i];
                    let modi = [
                        v.modifiers.str,
                        v.modifiers.dex,
                        v.modifiers.con,
                        v.modifiers.int,
                        v.modifiers.wis,
                        v.modifiers.cha,
                    ][i];
                    (eff, modi)
                },
            );
            SheetAbilityView {
                base: base[i],
                effective,
                modifier,
            }
        });
        let (bab, attack_effects, str_mod, dex_mod) = values.map_or((0, 0, 0, 0), |v| {
            (
                v.base_attack_bonus,
                v.attack_effects,
                weapon_ability_modifier(v, false),
                weapon_ability_modifier(v, true),
            )
        });
        let ranks = &sheet.progression.skills;
        let skills = rules
            .map(|r| {
                r.skills
                    .iter()
                    .map(|s| {
                        let i = s.id.index();
                        let held = ranks.get(i).copied().unwrap_or(0);
                        SheetSkillView {
                            skill: self.skill_row_text(rules, index(i)),
                            ranks: held,
                            value: values
                                .and_then(|v| v.skills.get(i).copied())
                                .unwrap_or(held),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(CharacterSheetView {
            actor,
            name_refs,
            name,
            classes: sheet
                .classes
                .iter()
                .filter(|c| c.level > 0)
                .map(|c| SheetClassView {
                    class: self.class_row_text(rules, c.class),
                    level: i32::from(c.level),
                })
                .collect(),
            level: u32::try_from(level).unwrap_or(0),
            experience: sheet.progression.experience,
            next_level_experience,
            pending_level: self.pending_level(actor),
            abilities,
            hit_points: sheet.hit_points,
            max_hit_points: derived
                .as_ref()
                .map_or(sheet.max_hit_points, |d| d.max_hit_points),
            force_points: sheet.force_points,
            max_force_points: derived
                .as_ref()
                .map_or(sheet.max_force_points, |d| d.max_force_points),
            defence: values.map_or(0, |v| v.defence.total()),
            base_attack_bonus: bab,
            melee_attack_bonus: bab.saturating_add(str_mod).saturating_add(attack_effects),
            ranged_attack_bonus: bab.saturating_add(dex_mod).saturating_add(attack_effects),
            saves: values.map_or([0; 3], |v| {
                [v.fortitude.total(), v.reflex.total(), v.will.total()]
            }),
            skills,
            feats: sheet
                .progression
                .feats
                .iter()
                .map(|f| self.feat_row_text(rules, *f))
                .collect(),
            powers: self
                .known_powers(actor)
                .into_iter()
                .map(|p| SheetPowerView {
                    spell: self.power_row_text(rules, p),
                    cost: self.power_cost_split(actor, p).force,
                })
                .collect(),
            alignment: sheet.good_evil,
            mastery: self.mastery_of(actor),
            forms: self.forms_view(actor),
        })
    }

    /// The name a player reads for a creature: the player's own name, a
    /// companion's first and last name (ADR-0030 amendment 16 uses it at the
    /// bench). `None` when it has none.
    #[must_use]
    pub fn creature_display_name(&self, actor: EntityId) -> Option<String> {
        self.creature_name_text(actor).1
    }

    /// A creature's name parts as references and the joined resolved name
    /// (the rule of `GetName`: the table's text, else the embedded text).
    fn creature_name_text(&self, actor: EntityId) -> ([Option<u32>; 2], Option<String>) {
        // (ADR-0044) A name on the sheet (the player's) is the name.
        if let Some(name) = self.sheet(actor).and_then(|s| s.name.as_ref()) {
            return ([None, None], Some(name.full()).filter(|n| !n.is_empty()));
        }
        let Some(name) = self.ai.names.get(&actor) else {
            return ([None, None], None);
        };
        (
            [name.first.strref, name.last.strref],
            self.name_parts_text(name),
        )
    }

    /// The text of a creature's first and last name (through the talk
    /// table), joined; `None` when both are empty.
    pub(crate) fn name_parts_text(&self, name: &crate::ai::CreatureName) -> Option<String> {
        let part = |p: &crate::ai::NamePart| {
            p.strref
                .and_then(|s| self.talk.as_deref().and_then(|t| t.text(s)))
                .filter(|t| !t.is_empty())
                .or_else(|| p.own_text(self.talk.as_deref()))
                .unwrap_or_default()
        };
        let (first, last) = (part(&name.first), part(&name.last));
        match (first.is_empty(), last.is_empty()) {
            (true, true) => None,
            (false, true) => Some(first),
            (true, false) => Some(last),
            (false, false) => Some(format!("{first} {last}")),
        }
    }

    /// `Query::JournalText`: the entries of `Query::Journal` with the
    /// quest's name and the text of the entry the state names.
    #[must_use]
    pub fn journal_text_view(&self) -> Vec<JournalTextView> {
        let talk = self.talk.as_deref();
        let defs = self.journal_defs.as_deref();
        self.journal_entries_view()
            .into_iter()
            .map(|entry| {
                let quest = defs.and_then(|d| d.quests.get(&entry.tag));
                let current = quest.and_then(|q| {
                    u32::try_from(entry.state)
                        .ok()
                        .and_then(|id| q.entries.get(&id))
                });
                JournalTextView {
                    priority: quest.and_then(|q| q.priority),
                    name_ref: quest.and_then(|q| q.name.strref),
                    name: quest.and_then(|q| q.name.resolve(talk)),
                    text_ref: current.and_then(|(t, _)| t.strref),
                    text: current.and_then(|(t, _)| t.resolve(talk)),
                    ends_quest: current.is_some_and(|(_, end)| *end),
                    tag: entry.tag,
                    state: entry.state,
                }
            })
            .collect()
    }
}

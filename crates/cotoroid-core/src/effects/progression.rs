// SPDX-License-Identifier: GPL-3.0-or-later

//! Feats, skills, experience and the template's bonus fields (ADR-0026
//! decisions 4 and 6): the base values of the sheet that the derived view
//! reads besides ADR-0019's.
//!
//! * From a **template** and its GIT instance (and from the creature structs
//!   of a save, which have the same labels): `FeatList` (`Feat`), `SkillList`
//!   (the list index is the skill row, `Rank` its ranks), `Experience`,
//!   `fortbonus`, `refbonus`, `willbonus` and `NaturalAC`. The instance's
//!   field wins over the template's (a list replaces the list), as for the
//!   rest of the sheet. Missing fields are 0 or empty, never an error.
//! * The **player** built from a spec (ADR-0019 decision 3) gets the feats
//!   its classes grant automatically by its levels (`feat.2da`
//!   `<code>_granted`, through the rules handle), the experience the
//!   experience table asks for its level, and, when built fresh, its level-1 skill and
//!   feat picks (ADR-0044; [`fill_level_one_picks`]).
//!
//! Nothing here names a module, tag or resref of the game.

use cotoroid_formats::gff::Struct;
use cotoroid_protocol::EntityId;
use cotoroid_rules::{ClassId, PickState, RulesTables};
use serde::{Deserialize, Serialize};

use crate::creature::{CreatureSheet, SheetOrigin};
use crate::world::World;

/// The largest `ChallengeRating` read, in hundredths: a field beyond it is
/// a damaged file and not a rating (the highest in real saves is 75).
const MAX_CHALLENGE_CENTI: i32 = 100_000;

/// The `ChallengeRating` of a creature (a `FLOAT` field; the instance's wins
/// over the template's) in hundredths, rounded to the nearest; 0 when the
/// field is absent, negative or not a number.
fn challenge_centi(template: Option<&Struct>, instance: Option<&Struct>) -> i32 {
    use cotoroid_formats::gff::Value;
    let value = |s: &Struct| match s.get("ChallengeRating")? {
        Value::Float(f) if f.is_finite() => Some(f64::from(*f)),
        Value::Double(d) if d.is_finite() => Some(*d),
        other => other.as_integer().map(|i| i as f64),
    };
    instance
        .and_then(value)
        .or_else(|| template.and_then(value))
        .map_or(0, |r| {
            (r * 100.0)
                .round()
                .clamp(0.0, f64::from(MAX_CHALLENGE_CENTI)) as i32
        })
}

/// Feats, skills, experience and bonus fields of one creature (base values,
/// saved with the sheet).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Progression {
    /// Feat rows, in the order the list gives them, without repeats.
    pub feats: Vec<i32>,
    /// Ranks per skill row (index = row of `skills.2da`).
    pub skills: Vec<i32>,
    /// `Experience`.
    pub experience: i32,
    /// `fortbonus`, `refbonus`, `willbonus`.
    pub save_bonuses: [i32; 3],
    /// `NaturalAC`.
    pub natural_ac: i32,
    /// Unspent skill points (`SkillPoints`; ADR-0026 amendment 1).
    pub skill_points: i32,
    /// Unspent feat picks: regular, bonus (a level-up that did not spend
    /// them leaves them here).
    pub feat_picks: [i32; 2],
    /// Unspent Force power picks.
    pub power_picks: i32,
    /// (ADR-0028) Force powers known (`spells.2da` rows, in list order,
    /// without repeats): the `Spell` entries of `KnownList0` to `KnownList9`
    /// in each `ClassList` entry, the powers of the player spec, and the
    /// powers taken at level-up (read and written through
    /// `World::known_powers` and `World::learn_power`).
    pub powers: Vec<i32>,
    /// `ChallengeRating` in hundredths (0.5 is 50; 0 when the creature has
    /// none): the column of `xptable` its death pays (ADR-0026
    /// amendment 5). Not saved while 0, so a sheet that never had it keeps
    /// the bytes it had (as `good_evil`, ADR-0019 amendment 2).
    #[serde(skip_serializing_if = "is_zero")]
    pub challenge_rating: i32,
    /// (ADR-0022 amendment 21) Special abilities
    /// (`spells.2da` rows, in list order, without repeats): the `Spell`
    /// entries of the template's `SpecAbilityList`. The first source of
    /// power talents, owned only by a creature with a class that is not a
    /// Jedi class. Not saved while empty, so older sheets keep their bytes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub special_abilities: Vec<i32>,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

impl Progression {
    /// Reads the fields from a template and its instance (see the module
    /// docs).
    #[must_use]
    pub fn from_utc(template: Option<&Struct>, instance: Option<&Struct>) -> Self {
        let int = |label: &str| {
            instance
                .and_then(|s| s.get_integer(label))
                .or_else(|| template.and_then(|s| s.get_integer(label)))
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0)
        };
        let list = |label: &str| {
            instance
                .and_then(|s| s.get_list(label))
                .or_else(|| template.and_then(|s| s.get_list(label)))
        };
        let mut feats = Vec::new();
        for entry in list("FeatList").unwrap_or(&[]) {
            if let Some(f) = entry
                .get_integer("Feat")
                .and_then(|v| i32::try_from(v).ok())
                && !feats.contains(&f)
            {
                feats.push(f);
            }
        }
        let skills = list("SkillList")
            .unwrap_or(&[])
            .iter()
            .map(|entry| {
                entry
                    .get_integer("Rank")
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0)
            })
            .collect();
        let mut powers = Vec::new();
        for class in list("ClassList").unwrap_or(&[]) {
            for n in 0..10 {
                let label = format!("KnownList{n}");
                for entry in class.get_list(&label).unwrap_or(&[]) {
                    if let Some(p) = entry
                        .get_integer("Spell")
                        .and_then(|v| i32::try_from(v).ok())
                        && !powers.contains(&p)
                    {
                        powers.push(p);
                    }
                }
            }
        }
        let mut special_abilities = Vec::new();
        for entry in list("SpecAbilityList").unwrap_or(&[]) {
            if let Some(p) = entry
                .get_integer("Spell")
                .and_then(|v| i32::try_from(v).ok())
                && !special_abilities.contains(&p)
            {
                special_abilities.push(p);
            }
        }
        Self {
            feats,
            skills,
            powers,
            special_abilities,
            experience: int("Experience").max(0),
            save_bonuses: [int("fortbonus"), int("refbonus"), int("willbonus")],
            natural_ac: int("NaturalAC"),
            skill_points: int("SkillPoints").max(0),
            feat_picks: [0, 0],
            power_picks: 0,
            challenge_rating: challenge_centi(template, instance),
        }
    }

    /// Whether the creature has `feat`.
    #[must_use]
    pub fn has_feat(&self, feat: i32) -> bool {
        self.feats.contains(&feat)
    }

    /// The ranks in `skill` (0 for a row the list does not reach).
    #[must_use]
    pub fn ranks(&self, skill: i32) -> i32 {
        usize::try_from(skill)
            .ok()
            .and_then(|i| self.skills.get(i))
            .copied()
            .unwrap_or(0)
    }
}

/// The feats a class list grants automatically by its levels, in class order
/// then table order, without repeats. Classes the tables do not know add
/// nothing.
#[must_use]
pub fn granted_feats(rules: &RulesTables, classes: &[(i32, i16)]) -> Vec<i32> {
    let mut out = Vec::new();
    for (class, level) in classes {
        let (Ok(c), Ok(l)) = (u32::try_from(*class), u32::try_from(*level)) else {
            continue;
        };
        for f in rules
            .feats_granted_through(ClassId(c), l)
            .unwrap_or_default()
        {
            if let Ok(v) = i32::try_from(f.0)
                && !out.contains(&v)
            {
                out.push(v);
            }
        }
        // KotOR II's main character is granted more than a companion
        // of the class.
        for f in rules.main_character_feats_through(ClassId(c), l) {
            if let Ok(v) = i32::try_from(f.0)
                && !out.contains(&v)
            {
                out.push(v);
            }
        }
    }
    for f in rules
        .game_traits()
        .map_or(&[][..], |t| t.main_character_feats)
    {
        if !out.contains(f) {
            out.push(*f);
        }
    }
    out
}

/// Fills the progression of a player sheet built from a spec, with no world
/// (the module load, and character creation's preview, ADR-0044):
///
/// * the feats its classes grant that it lacks, and its experience raised to
///   the table's threshold for its level (always; calling it again changes
///   nothing);
/// * when `fresh` (a sheet just built from its spec, not one carried across
///   a module change or restored from a save), its **level-1 picks** ([`fill_level_one_picks`]).
///
/// A sheet from a template or an original save is left alone.
pub fn fill_player_sheet(rules: &RulesTables, sheet: &mut CreatureSheet, fresh: bool) {
    if !matches!(sheet.origin, SheetOrigin::Player(_)) {
        return;
    }
    let classes: Vec<(i32, i16)> = sheet.classes.iter().map(|c| (c.class, c.level)).collect();
    let level = u32::try_from(sheet.hit_dice()).unwrap_or(0).max(1);
    for f in granted_feats(rules, &classes) {
        if !sheet.progression.feats.contains(&f) {
            sheet.progression.feats.push(f);
        }
    }
    let threshold = rules
        .xp_for_level(level)
        .ok()
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0)
        .max(0);
    sheet.progression.experience = sheet.progression.experience.max(threshold);
    sheet.forceless_first_level = crate::derived::follows_wisdom(rules);
    if fresh {
        fill_level_one_picks(rules, sheet);
    }
}

/// The level-1 picks of a player built from a spec (ADR-0044), the same picks character creation's "Start as ..." gives. The
/// first class is the class of the level; the picks are for character level
/// 1 (a spec with more levels takes no picks for its later levels).
///
/// * **Skills.** The budget is the first level's
///   (`max(1, skillpointbase / 2 + Int modifier) × 4`). A spec that names no
///   skills takes the class's template
///   ([`RulesTables::auto_skill_picks_template`]: `<code>_reco` order, each
///   skill to its cap). Named skills win and are charged at their class or
///   cross-class cost (2 for a skill the class cannot train). What is left
///   stays in `progression.skill_points`, as a level-up leaves it.
/// * **Feats.** The class's level-1 picks (`featgain`). A spec that names no
///   feats takes them by the recommended policy
///   ([`RulesTables::auto_feat_picks_recommended`]: `<code>_recom` order,
///   prerequisites met, not held), after the skills, so a skill a feat needs
///   counts. Named feats win and are added as given (a spec is a tool input;
///   [`crate::creature::PlayerSpec::check_creation`] is the legality check).
///   Picks not spent stay in `progression.feat_picks`.
///
/// The picks go into the sheet, never into the spec, so the run header still
/// holds what was asked for. Nothing for a sheet without a class or a class
/// the tables do not know.
pub fn fill_level_one_picks(rules: &RulesTables, sheet: &mut CreatureSheet) {
    let SheetOrigin::Player(spec) = &sheet.origin else {
        return;
    };
    let named_skills = spec.skills.clone();
    let named_feats = spec.feats.clone();
    let Some(class) = sheet
        .classes
        .first()
        .and_then(|c| u32::try_from(c.class).ok())
        .map(ClassId)
    else {
        return;
    };
    if rules.class(class).is_err() {
        return;
    }
    let int_modifier = cotoroid_rules::ability_modifier(sheet.abilities.intelligence);
    let budget = rules
        .skill_points_for_level(class, int_modifier, true)
        .unwrap_or(0);
    let p = &mut sheet.progression;
    let spent: i64 = if named_skills.is_empty() {
        let picks = rules.auto_skill_picks_template(class, 1, &p.skills, budget);
        let mut spent = 0i64;
        for (skill, n) in picks {
            let cost = rules.skill_terms(class, skill, 1).map_or(2, |(c, _)| c);
            spent += i64::from(cost) * i64::from(n);
            let i = skill.index();
            if p.skills.len() <= i {
                p.skills.resize(i + 1, 0);
            }
            p.skills[i] = p.skills[i].saturating_add(i32::try_from(n).unwrap_or(0));
        }
        spent
    } else {
        let mut merged: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
        for (row, ranks) in &named_skills {
            let total = merged.entry(*row).or_insert(0);
            *total = total.saturating_add((*ranks).max(0));
        }
        merged
            .iter()
            .map(|(row, ranks)| {
                let cost = u32::try_from(*row)
                    .ok()
                    .and_then(|s| rules.skill_terms(class, cotoroid_rules::SkillId(s), 1))
                    .map_or(2, |(c, _)| c);
                i64::from(cost) * i64::from(*ranks)
            })
            .sum()
    };
    p.skill_points = i32::try_from((i64::from(budget) - spent).max(0)).unwrap_or(0);

    let slots = rules.feat_slots_at(class, 1).unwrap_or_default();
    let mut left = [slots.regular.max(0), slots.bonus.max(0)];
    if named_feats.is_empty() {
        let state = PickState {
            character_level: 1,
            feats: &p.feats,
            ranks: &p.skills,
            powers: &p.powers,
            player: true,
        };
        let picks = rules.auto_feat_picks_recommended(class, &state, slots);
        for (feat, bonus) in picks {
            if let Ok(f) = i32::try_from(feat.0)
                && !p.feats.contains(&f)
            {
                p.feats.push(f);
                left[usize::from(bonus)] -= 1;
            }
        }
    } else {
        for f in named_feats {
            if !p.feats.contains(&f) {
                p.feats.push(f);
                if left[0] > 0 {
                    left[0] -= 1;
                } else if left[1] > 0 {
                    left[1] -= 1;
                }
            }
        }
    }
    p.feat_picks = [left[0].max(0), left[1].max(0)];
}

/// [`fill_player_sheet`] on the world's player, with the world's rules
/// handle (nothing without one).
pub(crate) fn fill_player(world: &mut World, player: EntityId, fresh: bool) {
    let Some(rules) = world.rules.clone() else {
        return;
    };
    if let Some(sheet) = world.sheet_mut(player) {
        fill_player_sheet(&rules, sheet, fresh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::gff::Value;

    fn feat(n: u16) -> Struct {
        let mut s = Struct::new(1);
        s.push("Feat", Value::Word(n));
        s
    }

    fn rank(n: u8) -> Struct {
        let mut s = Struct::new(0);
        s.push("Rank", Value::Byte(n));
        s
    }

    #[test]
    fn special_abilities_are_read_in_order_and_saved_only_when_present() {
        let entry = |n: u16| {
            let mut s = Struct::new(0);
            s.push("Spell", Value::Word(n));
            s
        };
        let mut t = Struct::new(0);
        t.push(
            "SpecAbilityList",
            Value::List(vec![entry(99), entry(69), entry(99)]),
        );
        let p = Progression::from_utc(Some(&t), None);
        assert_eq!(p.special_abilities, vec![99, 69]);
        let json = serde_json::to_string(&p).expect("json");
        assert!(json.contains("special_abilities"));
        let back: Progression = serde_json::from_str(&json).expect("back");
        assert_eq!(back, p);
        let none = serde_json::to_string(&Progression::default()).expect("json");
        assert!(
            !none.contains("special_abilities"),
            "a sheet without them keeps its bytes"
        );
    }

    #[test]
    fn the_instance_lists_replace_the_template_lists_and_repeats_merge() {
        let mut t = Struct::new(0);
        t.push("FeatList", Value::List(vec![feat(1), feat(2)]));
        t.push("SkillList", Value::List(vec![rank(1), rank(0), rank(4)]));
        t.push("Experience", Value::Dword(500));
        t.push("fortbonus", Value::Short(1));
        t.push("NaturalAC", Value::Byte(2));
        let p = Progression::from_utc(Some(&t), None);
        assert_eq!(p.feats, vec![1, 2]);
        assert_eq!(p.skills, vec![1, 0, 4]);
        assert_eq!(
            (p.experience, p.save_bonuses, p.natural_ac),
            (500, [1, 0, 0], 2)
        );
        assert!(p.has_feat(2) && !p.has_feat(3));
        assert_eq!((p.ranks(2), p.ranks(3), p.ranks(-1)), (4, 0, 0));
        let mut i = Struct::new(0);
        i.push("FeatList", Value::List(vec![feat(7), feat(7), feat(3)]));
        i.push("Experience", Value::Dword(900));
        let p = Progression::from_utc(Some(&t), Some(&i));
        assert_eq!(p.feats, vec![7, 3]);
        assert_eq!(p.skills, vec![1, 0, 4]);
        assert_eq!(p.experience, 900);
        assert_eq!(Progression::from_utc(None, None), Progression::default());
    }
}

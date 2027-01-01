// SPDX-License-Identifier: GPL-3.0-or-later
//! What the core says about a character that is being made. It answers with a tree of values, which this gives a shape.

use cotoroid_frontend::creation::{CreationData, Draft, Val};

/// A class to choose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Class {
    pub row: i32,
    /// Its name in the game's tables, which is the same in every language.
    pub label: String,
    pub name: String,
    pub description: String,
    pub hit_die: i32,
    pub skill_points: i32,
    pub skill_points_per_level: i32,
}

/// A face, and the body that belongs to it for the chosen class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Portrait {
    pub row: i32,
    pub picture: String,
    pub appearance: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ability {
    pub score: i32,
    pub modifier: i32,
    /// `None` if it is at its highest.
    pub raise_cost: Option<i32>,
    pub can_raise: bool,
    pub can_lower: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Skill {
    pub row: i32,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub is_of_class: bool,
    pub cost: i32,
    pub max_rank: i32,
    pub ranks: i32,
    pub total: i32,
    pub key_ability: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feat {
    pub row: i32,
    pub name: String,
    pub description: String,
    pub icon: String,
    /// Why it cannot be taken, or nothing.
    pub refusal: String,
}

/// The build that the core recommends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recommended {
    pub abilities: Vec<i32>,
    /// Skills and their ranks, in the order in which they are bought.
    pub skills: Vec<(i32, i32)>,
    pub feats: Vec<i32>,
}

/// The numbers of the finished character.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    pub vitality: i32,
    pub force_points: i32,
    pub defence: i32,
    pub melee_attack: i32,
    pub ranged_attack: i32,
    pub base_attack: i32,
    pub saves: [i32; 3],
}

/// Everything that can be chosen for a draft, and what came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct View {
    pub classes: Vec<Class>,
    pub class: i32,
    pub portraits: Vec<Portrait>,
    pub pool: i32,
    pub points_left: i32,
    pub abilities: Vec<Ability>,
    pub recommended: Recommended,
    pub skill_points: i32,
    pub skill_points_left: i32,
    pub skills: Vec<Skill>,
    pub granted_feats: Vec<Feat>,
    pub feat_picks: i32,
    pub feats: Vec<Feat>,
    pub chosen_feats: Vec<i32>,
    pub sheet: Sheet,
    /// Why the character cannot be played.
    pub issues: Vec<String>,
    /// The names of the skills that depend on each ability.
    pub used_by: Vec<Vec<String>>,
}

fn number(of: &Val, key: &str) -> i32 {
    int(of.get(key))
}

fn int(value: Option<&Val>) -> i32 {
    value
        .and_then(Val::as_int)
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or_default()
}

fn text(of: &Val, key: &str) -> String {
    of.get(key)
        .and_then(Val::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn is(of: &Val, key: &str) -> bool {
    of.get(key).and_then(Val::as_bool).unwrap_or_default()
}

fn list<T>(of: &Val, key: &str, one: impl Fn(&Val) -> T) -> Vec<T> {
    let all = of.get(key).and_then(Val::as_arr).unwrap_or_default();
    all.iter().map(one).collect()
}

fn ints(of: &Val, key: &str) -> Vec<i32> {
    list(of, key, |value| int(Some(value)))
}

fn texts(of: &Val) -> Vec<String> {
    let all = of.as_arr().unwrap_or_default();
    all.iter()
        .filter_map(Val::as_str)
        .map(str::to_owned)
        .collect()
}

fn feat(of: &Val) -> Feat {
    Feat {
        row: number(of, "row"),
        name: text(of, "name"),
        description: text(of, "description"),
        icon: text(of, "icon"),
        refusal: text(of, "refusal"),
    }
}

impl View {
    /// Ask the core about a draft.
    #[must_use]
    pub fn of(data: &CreationData, draft: &Draft) -> Self {
        let all = &data.view(draft);
        let nothing = Val::Map(Vec::new());
        let part = |key: &str| all.get(key).unwrap_or(&nothing);
        let (points, recommended, sheet) = (part("point_buy"), part("recommended"), part("sheet"));
        let saves = ints(sheet, "saves");
        let save = |at: usize| saves.get(at).copied().unwrap_or_default();
        Self {
            classes: list(all, "classes", |class| Class {
                row: number(class, "row"),
                label: text(class, "label"),
                name: text(class, "name"),
                description: text(class, "description"),
                hit_die: number(class, "hit_die"),
                skill_points: number(class, "skill_points"),
                skill_points_per_level: number(class, "skill_points_per_level"),
            }),
            class: number(all, "class"),
            portraits: list(all, "portraits", |portrait| Portrait {
                row: number(portrait, "row"),
                picture: text(portrait, "base_resref"),
                appearance: number(portrait, "appearance"),
            }),
            pool: number(points, "pool"),
            points_left: number(points, "left"),
            abilities: list(points, "abilities", |ability| {
                let cost = number(ability, "raise_cost");
                Ability {
                    score: number(ability, "score"),
                    modifier: number(ability, "modifier"),
                    raise_cost: (cost >= 0).then_some(cost),
                    can_raise: is(ability, "can_raise"),
                    can_lower: is(ability, "can_lower"),
                }
            }),
            recommended: Recommended {
                abilities: ints(recommended, "abilities"),
                skills: match recommended.get("skills") {
                    Some(Val::IntMap(skills)) => skills
                        .iter()
                        .filter_map(|(row, ranks)| {
                            Some((i32::try_from(*row).ok()?, int(Some(ranks))))
                        })
                        .collect(),
                    _ => Vec::new(),
                },
                feats: ints(recommended, "feats"),
            },
            skill_points: number(all, "skill_points"),
            skill_points_left: number(all, "skill_points_left"),
            skills: list(all, "skills", |skill| Skill {
                row: number(skill, "row"),
                name: text(skill, "name"),
                description: text(skill, "description"),
                icon: text(skill, "icon"),
                is_of_class: is(skill, "class_skill"),
                cost: number(skill, "cost"),
                max_rank: number(skill, "max_rank"),
                ranks: number(skill, "ranks"),
                total: number(skill, "total"),
                key_ability: usize::try_from(number(skill, "key_ability")).unwrap_or_default(),
            }),
            granted_feats: {
                // Those without a picture are the game's own means, and say nothing to a player.
                let mut feats = list(all, "granted_feats", feat);
                feats.retain(|feat| !feat.icon.is_empty());
                feats
            },
            feat_picks: number(all, "feat_picks"),
            feats: list(all, "feats", feat),
            chosen_feats: ints(all, "chosen_feats"),
            sheet: Sheet {
                vitality: number(sheet, "vitality"),
                force_points: number(sheet, "force_points"),
                defence: number(sheet, "defence"),
                melee_attack: number(sheet, "melee_attack"),
                ranged_attack: number(sheet, "ranged_attack"),
                base_attack: number(sheet, "base_attack"),
                saves: [save(0), save(1), save(2)],
            },
            issues: all.get("issues").map(texts).unwrap_or_default(),
            used_by: list(all, "ability_used_by", texts),
        }
    }

    #[must_use]
    pub fn class_of(&self, row: i32) -> Option<&Class> {
        self.classes.iter().find(|class| class.row == row)
    }

    #[must_use]
    pub fn skill(&self, row: i32) -> Option<&Skill> {
        self.skills.iter().find(|skill| skill.row == row)
    }

    #[must_use]
    pub fn feat(&self, row: i32) -> Option<&Feat> {
        self.feats.iter().find(|feat| feat.row == row)
    }
}

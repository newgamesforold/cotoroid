// SPDX-License-Identifier: GPL-3.0-or-later
//! What is chosen for a new level, and what may still be chosen (the `Draft` of `level_up_screen.gd`).

use std::collections::BTreeMap;

use cotoroid_frontend::stepper::row_display;
use cotoroid_protocol::{
    LevelUpChoices, LevelUpClassView, LevelUpFeatNeed, LevelUpFeatView, LevelUpOptionsView,
    LevelUpSkillView,
};

use super::ABILITIES;

/// The steps on the way to a level, of which only those are shown in which there is something to choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Class,
    Ability,
    Skills,
    Feats,
    Powers,
    Summary,
}

impl Step {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Class => "Class",
            Self::Ability => "Ability",
            Self::Skills => "Skills",
            Self::Feats => "Feats",
            Self::Powers => "Powers",
            Self::Summary => "Summary",
        }
    }
}

/// What has been chosen so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// Where one is, or at the first step.
    pub step: Option<Step>,
    pub class: Option<i32>,
    pub abilities: BTreeMap<u8, u32>,
    pub skills: BTreeMap<i32, u32>,
    pub feats: Vec<i32>,
    pub powers: Vec<i32>,
}

pub fn picks(class: &LevelUpClassView) -> usize {
    let [regular, bonus] = class.feat_picks;
    usize::try_from(regular + bonus).unwrap_or_default()
}

pub fn power_picks(class: &LevelUpClassView) -> usize {
    usize::try_from(class.power_picks).unwrap_or_default()
}

pub fn skill(class: &LevelUpClassView, row: i32) -> Option<&LevelUpSkillView> {
    class.skills.iter().find(|skill| skill.skill.row == row)
}

pub fn feat(class: &LevelUpClassView, row: i32) -> Option<&LevelUpFeatView> {
    class.feats.iter().find(|feat| feat.feat.row == row)
}

/// The classes that the player may choose from. The core's list also has those that a character could add, and it is not known whether
/// the original ever offers one here: the new classes of its stories come with a conversation.
pub fn offered(mut options: LevelUpOptionsView, offers_new: bool) -> LevelUpOptionsView {
    let has_own = options.classes.iter().any(|class| class.held_levels > 0);
    if has_own && !offers_new {
        options.classes.retain(|class| class.held_levels > 0);
    }
    options
}

/// The steps with something to choose, and the summary.
pub fn steps(options: &LevelUpOptionsView, class: &LevelUpClassView) -> Vec<Step> {
    let all = [
        (Step::Class, options.classes.len() > 1),
        (Step::Ability, options.ability_points > 0),
        (
            Step::Skills,
            class.skill_points > 0 && !class.skills.is_empty(),
        ),
        (Step::Feats, picks(class) > 0 && !class.feats.is_empty()),
        (
            Step::Powers,
            class.power_picks > 0 && !class.powers.is_empty(),
        ),
        (Step::Summary, true),
    ];
    all.into_iter()
        .filter_map(|(step, is_there)| is_there.then_some(step))
        .collect()
}

/// Why a feat cannot be had yet.
pub fn needs(class: &LevelUpClassView, feat: &LevelUpFeatView) -> Option<String> {
    Some(match feat.needs? {
        LevelUpFeatNeed::Level(level) => format!("needs character level {level}"),
        LevelUpFeatNeed::Ability { ability, minimum } => {
            let name = ABILITIES.get(usize::from(ability));
            format!("needs {} {minimum}", name.unwrap_or(&"an ability score"))
        }
        LevelUpFeatNeed::AttackBonus(bonus) => format!("needs base attack bonus {bonus}"),
        LevelUpFeatNeed::Skill(row) => {
            let name = skill(class, row).map(|skill| row_display(&skill.skill));
            format!(
                "needs a rank in {}",
                name.unwrap_or_else(|| "a skill".to_owned())
            )
        }
    })
}

fn count<K: Ord>(counts: &mut BTreeMap<K, u32>, key: K, up: bool) {
    let now = counts.get(&key).copied().unwrap_or_default();
    match if up { now + 1 } else { now.saturating_sub(1) } {
        0 => counts.remove(&key),
        count => counts.insert(key, count),
    };
}

impl Choices {
    pub fn class<'a>(&self, options: &'a LevelUpOptionsView) -> Option<&'a LevelUpClassView> {
        let chosen = options
            .classes
            .iter()
            .find(|class| Some(class.class.row) == self.class);
        chosen.or_else(|| options.classes.first())
    }

    /// Another class has other skills and feats, so what was chosen is forgotten.
    pub fn take_class(&mut self, row: i32) {
        if self.class != Some(row) {
            *self = Self {
                step: self.step,
                class: Some(row),
                ..Self::default()
            };
        }
    }

    pub fn ability(&self, ability: u8) -> u32 {
        self.abilities.get(&ability).copied().unwrap_or_default()
    }

    pub fn ability_points(&self, options: &LevelUpOptionsView) -> u32 {
        let spent: u32 = self.abilities.values().sum();
        options.ability_points.saturating_sub(spent)
    }

    pub fn change_ability(&mut self, ability: u8, up: bool) {
        count(&mut self.abilities, ability, up);
    }

    pub fn ranks(&self, row: i32) -> u32 {
        self.skills.get(&row).copied().unwrap_or_default()
    }

    /// How many points are left for skills.
    pub fn skill_points(&self, class: &LevelUpClassView) -> i32 {
        let cost = |row: &i32| skill(class, *row).map_or(0, |skill| skill.cost);
        let spent = self.skills.iter();
        class.skill_points
            - spent
                .map(|(row, ranks)| cost(row) * *ranks as i32)
                .sum::<i32>()
    }

    pub fn can_add_rank(&self, class: &LevelUpClassView, skill: &LevelUpSkillView) -> bool {
        let ranks = skill.ranks + self.ranks(skill.skill.row) as i32;
        ranks < skill.max_rank && self.skill_points(class) >= skill.cost
    }

    pub fn change_rank(&mut self, row: i32, up: bool) {
        count(&mut self.skills, row, up);
    }

    /// Whether all of these feats can be had together: some take only a regular pick, some only a bonus one.
    fn fits(class: &LevelUpClassView, feats: &[i32]) -> bool {
        let [regular, bonus] = class.feat_picks;
        let (mut only_regular, mut only_bonus) = (0, 0);
        for row in feats {
            match feat(class, *row).map(|feat| (feat.regular, feat.bonus)) {
                Some((true, false)) => only_regular += 1,
                Some((false, true)) => only_bonus += 1,
                Some((true, true)) => {}
                _ => return false,
            }
        }
        only_regular <= regular && only_bonus <= bonus && feats.len() <= picks(class)
    }

    pub fn can_take_feat(&self, class: &LevelUpClassView, row: i32) -> bool {
        let mut trial = self.feats.clone();
        trial.push(row);
        !self.feats.contains(&row) && Self::fits(class, &trial)
    }

    pub fn switch_feat(&mut self, class: &LevelUpClassView, row: i32) {
        if self.feats.contains(&row) {
            self.feats.retain(|own| *own != row);
        } else if self.can_take_feat(class, row) {
            self.feats.push(row);
        }
    }

    pub fn can_take_power(&self, class: &LevelUpClassView, row: i32) -> bool {
        !self.powers.contains(&row) && self.powers.len() < power_picks(class)
    }

    pub fn switch_power(&mut self, class: &LevelUpClassView, row: i32) {
        if self.powers.contains(&row) {
            self.powers.retain(|own| *own != row);
        } else if self.can_take_power(class, row) {
            self.powers.push(row);
        }
    }

    /// What has to be chosen before the level can be taken.
    pub fn unspent(
        &self,
        options: &LevelUpOptionsView,
        class: &LevelUpClassView,
    ) -> Option<&'static str> {
        if self.ability_points(options) > 0 {
            return Some("Spend the ability point before confirming.");
        }
        let mut feats = class.feats.iter();
        let is_open = self.feats.len() < picks(class)
            && feats.any(|feat| self.can_take_feat(class, feat.feat.row));
        is_open.then_some("Spend every feat pick before confirming.")
    }

    /// As the core wants it. `fills` lets it spend what is left.
    pub fn command(&self, class: &LevelUpClassView, fills: bool) -> LevelUpChoices {
        // The core spends the regular picks first, so what takes only one kind of pick has to come before the rest.
        let mut feats = self.feats.clone();
        feats.sort_by_key(
            |row| match feat(class, *row).map(|feat| (feat.regular, feat.bonus)) {
                Some((true, false)) => 0,
                Some((false, true)) => 1,
                _ => 2,
            },
        );
        LevelUpChoices {
            class: Some(class.class.row),
            skills: self
                .skills
                .iter()
                .map(|(row, ranks)| (*row, *ranks))
                .collect(),
            feats,
            powers: self.powers.clone(),
            fill_automatic: fills,
            abilities: self
                .abilities
                .iter()
                .map(|(ability, points)| (*ability, *points))
                .collect(),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use cotoroid_protocol::{EntityId, RowText};

    use super::*;

    fn row(row: i32) -> RowText {
        RowText {
            row,
            label: format!("row {row}"),
            name_ref: None,
            name: None,
        }
    }

    fn feat_of(place: i32, regular: bool, bonus: bool) -> LevelUpFeatView {
        LevelUpFeatView {
            feat: row(place),
            regular,
            bonus,
            needs: None,
        }
    }

    pub fn options() -> LevelUpOptionsView {
        let skill = |place, cost| LevelUpSkillView {
            skill: row(place),
            class_skill: cost == 1,
            ranks: 0,
            cost,
            max_rank: 2,
        };
        let class = LevelUpClassView {
            class: row(1),
            held_levels: 1,
            class_level: 2,
            hit_points: 5,
            force_points: 0,
            attack_bonus: 1,
            saves: [0; 3],
            skill_points: 4,
            skills: vec![skill(0, 1), skill(1, 2)],
            granted_feats: Vec::new(),
            feat_picks: [1, 1],
            feats: vec![
                feat_of(10, true, true),
                feat_of(11, true, false),
                feat_of(12, true, false),
                feat_of(13, false, true),
                feat_of(14, false, false),
            ],
            power_picks: 0,
            powers: Vec::new(),
        };
        LevelUpOptionsView {
            actor: EntityId::new(0, 0),
            level: 1,
            new_level: 2,
            ability_points: 1,
            abilities: [10, 11, 12, 13, 14, 15],
            classes: vec![class],
        }
    }

    #[test]
    fn only_steps_with_a_choice_are_there() {
        let mut options = options();
        let all = steps(&options, &options.classes[0]);
        assert_eq!(
            all,
            [Step::Ability, Step::Skills, Step::Feats, Step::Summary]
        );
        let mut other = options.classes[0].clone();
        other.class.row = 2;
        options.classes.push(other);
        assert_eq!(steps(&options, &options.classes[0])[0], Step::Class);
    }

    #[test]
    fn a_new_class_is_offered_only_on_request() {
        let mut options = options();
        let mut other = options.classes[0].clone();
        (other.class.row, other.held_levels) = (2, 0);
        options.classes.push(other);
        let usual = offered(options.clone(), false);
        assert_eq!(usual.classes.len(), 1);
        assert_ne!(steps(&usual, &usual.classes[0])[0], Step::Class);
        let asked = offered(options.clone(), true);
        assert_eq!(steps(&asked, &asked.classes[0])[0], Step::Class);
        // Whoever has none of them yet has to take one.
        options.classes.remove(0);
        assert_eq!(offered(options, false).classes.len(), 1);
    }

    #[test]
    fn skills_cost_what_the_class_says() {
        let options = options();
        let (class, mut own) = (&options.classes[0], Choices::default());
        own.change_rank(1, true);
        assert_eq!(own.skill_points(class), 2);
        own.change_rank(0, true);
        assert_eq!(own.skill_points(class), 1);
        assert!(!own.can_add_rank(class, &class.skills[1]));
        own.change_rank(0, true);
        assert!(!own.can_add_rank(class, &class.skills[0]));
        own.change_rank(1, false);
        assert_eq!(own.skills.len(), 1);
    }

    #[test]
    fn each_feat_takes_a_pick_that_it_can_take() {
        let options = options();
        let (class, mut own) = (&options.classes[0], Choices::default());
        own.switch_feat(class, 14);
        assert!(own.feats.is_empty());
        own.switch_feat(class, 11);
        assert!(!own.can_take_feat(class, 12));
        assert!(own.can_take_feat(class, 10));
        own.change_ability(0, true);
        assert_eq!(
            own.unspent(&options, class),
            Some("Spend every feat pick before confirming.")
        );
        own.feats.clear();
        own.switch_feat(class, 10);
        own.switch_feat(class, 13);
        assert_eq!(own.unspent(&options, class), None);
        // The bonus feat goes first, or the other would be left without a pick.
        assert_eq!(own.command(class, false).feats, [13, 10]);
    }
}

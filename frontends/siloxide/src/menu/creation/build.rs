// SPDX-License-Identifier: GPL-3.0-or-later
//! The character that is being made: which parts the player has changed, which of them chance must leave alone, and what
//! happens to the rest when one changes. The rules are those of `frontends/godot/scripts/creation_logic.gd`.
//!
//! What is allowed, and what it costs, says the core ([`View`]). A part that equals what the core recommends is kept
//! empty in the draft, so that a character nobody touched is the game's default one with a name.

use std::collections::BTreeMap;

use cotoroid_frontend::creation::{CreationData, Draft};
use cotoroid_frontend::growth::Growth;

use super::view::{Class, Portrait, View};

pub const MALE: i32 = 0;
pub const FEMALE: i32 = 1;
const INTELLIGENCE: usize = 3;
/// How many points chance moves from one ability to others. It begins with those of the class, so it stays close to them.
const MOVES: [u64; 2] = [2, 7];

/// A part of the character, in the order in which the editor has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Appearance,
    Abilities,
    Skills,
    Feats,
    Name,
    Summary,
}

impl Section {
    pub const ALL: [Self; 6] = [
        Self::Appearance,
        Self::Abilities,
        Self::Skills,
        Self::Feats,
        Self::Name,
        Self::Summary,
    ];
    /// Those that chance can change.
    pub const PARTS: [Self; 5] = [
        Self::Appearance,
        Self::Abilities,
        Self::Skills,
        Self::Feats,
        Self::Name,
    ];

    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Abilities => "Abilities",
            Self::Skills => "Skills",
            Self::Feats => "Feats",
            Self::Name => "Name",
            Self::Summary => "Summary",
        }
    }
}

/// Numbers by chance. Which ones does not matter to the game: it only gets the character that came of them.
#[derive(Debug)]
struct Chance(u64);

impl Chance {
    /// `splitmix64`, which is short and good enough for this.
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn one_of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        let count = u64::try_from(all.len()).ok().filter(|count| *count > 0)?;
        let at = usize::try_from(self.next() % count).ok()?;
        all.get(at).cloned()
    }
}

type Name = (String, String);

/// A character that is being made.
#[derive(Debug)]
pub struct Build {
    data: CreationData,
    chance: Chance,
    draft: Draft,
    view: View,
    locks: Vec<Section>,
    /// The skill of each rank that was bought, the last one at the end. They are taken back from there.
    bought: Vec<i32>,
    notes: Vec<String>,
    default_class: i32,
    /// For men and women: the portrait that was chosen, the name that was made up first, and the one that came last.
    portraits: BTreeMap<i32, Option<i32>>,
    first_names: BTreeMap<i32, Name>,
    last_names: BTreeMap<i32, Name>,
}

impl Build {
    /// The recommended character, with a name made up by chance.
    #[must_use]
    pub fn new(data: CreationData, seed: u64) -> Self {
        let draft = Draft {
            gender: Some(FEMALE),
            ..Draft::default()
        };
        let view = View::of(&data, &draft);
        let mut build = Self {
            data,
            chance: Chance(seed),
            draft,
            default_class: view.class,
            view,
            locks: Vec::new(),
            bought: Vec::new(),
            notes: Vec::new(),
            portraits: BTreeMap::new(),
            first_names: BTreeMap::new(),
            last_names: BTreeMap::new(),
        };
        let name = build.first_name(FEMALE);
        build.set_name(&name.0, &name.1);
        build
    }

    #[must_use]
    pub fn data(&self) -> &CreationData {
        &self.data
    }

    /// What the core says about it as it is now.
    #[must_use]
    pub fn view(&self) -> &View {
        &self.view
    }

    /// What the core is given: with its name tidied up.
    #[must_use]
    pub fn draft(&self) -> Draft {
        tidy(&self.draft)
    }

    /// Why it cannot be played.
    #[must_use]
    pub fn check(&self) -> Vec<String> {
        self.data.check(&self.draft().spec())
    }

    /// What the last changes did besides what was asked, once.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    fn changed(&mut self) {
        self.view = View::of(&self.data, &self.draft());
    }

    // The class, and whether it is a man or a woman.

    #[must_use]
    pub fn class(&self) -> i32 {
        self.view.class
    }

    #[must_use]
    pub fn default_class(&self) -> i32 {
        self.default_class
    }

    #[must_use]
    pub fn gender(&self) -> i32 {
        self.draft.gender.unwrap_or(FEMALE)
    }

    #[must_use]
    pub fn class_entry(&self) -> Option<&Class> {
        self.view.class_of(self.class())
    }

    #[must_use]
    pub fn class_name(&self) -> &str {
        self.class_entry().map_or("", |class| &class.name)
    }

    /// Choose another class. What was chosen stays as far as that class allows it.
    pub fn set_class(&mut self, row: i32) {
        if row == self.class() {
            return;
        }
        self.draft.class = (row != self.default_class).then_some(row);
        self.changed();
        self.recheck_skills(true);
        let what = format!("the {}", self.class_name());
        self.recheck_feats(&what);
    }

    /// Choose between man and woman. Each has a portrait and a name of their own, unless the player typed one.
    pub fn set_gender(&mut self, gender: i32) {
        let old = self.gender();
        if gender == old {
            return;
        }
        self.portraits.insert(old, self.draft.portrait);
        let is_typed = self.is_custom(Section::Name);
        if !is_typed {
            let name = (self.draft.first.clone(), self.draft.last.clone());
            self.last_names.insert(old, name);
        }
        self.draft.gender = Some(gender);
        self.draft.portrait = self.portraits.get(&gender).copied().flatten();
        if !is_typed {
            let first = self.first_name(gender);
            let name = self.last_names.get(&gender).cloned().unwrap_or(first);
            (self.draft.first, self.draft.last) = name;
        }
        self.changed();
    }

    // Appearance.

    /// The portrait that is shown: the chosen one, or the first.
    #[must_use]
    pub fn portrait(&self) -> Option<&Portrait> {
        let all = &self.view.portraits;
        match self.draft.portrait {
            Some(row) => all.iter().find(|portrait| portrait.row == row),
            None => all.first(),
        }
    }

    pub fn set_portrait(&mut self, row: i32) {
        let first = self.view.portraits.first().map(|portrait| portrait.row);
        let wanted = (Some(row) != first).then_some(row);
        if wanted != self.draft.portrait {
            self.draft.portrait = wanted;
            self.portraits.insert(self.gender(), wanted);
            self.changed();
        }
    }

    // Abilities.

    #[must_use]
    pub fn scores(&self) -> [i32; 6] {
        std::array::from_fn(|at| {
            let ability = self.view.abilities.get(at);
            ability.map_or(0, |ability| ability.score)
        })
    }

    /// Whether it could be raised, or lowered.
    #[must_use]
    pub fn can_move(&self, ability: usize, by: i32) -> bool {
        self.view.abilities.get(ability).is_some_and(|ability| {
            if by > 0 {
                ability.can_raise
            } else {
                ability.can_lower
            }
        })
    }

    /// Raise an ability by 1 or lower it. Returns whether that was possible.
    pub fn move_ability(&mut self, ability: usize, by: i32) -> bool {
        if !self.can_move(ability, by) {
            return false;
        }
        self.shift(ability, by);
        self.settle_abilities();
        true
    }

    fn shift(&mut self, ability: usize, by: i32) {
        let mut scores = self.draft.abilities.unwrap_or_else(|| self.scores());
        if let Some(score) = scores.get_mut(ability) {
            *score += by;
        }
        self.draft.abilities = Some(scores);
    }

    fn settle_abilities(&mut self) {
        let recommended = &self.view.recommended.abilities;
        if (self.draft.abilities).is_some_and(|scores| scores[..] == recommended[..]) {
            self.draft.abilities = None;
        }
        self.changed();
        self.recheck_skills(false);
        self.recheck_feats("these abilities");
    }

    /// What the character would be like with an ability changed by so much. The draft stays as it is.
    #[must_use]
    pub fn with_ability(&self, ability: usize, by: i32) -> View {
        let mut scores = self.scores();
        if let Some(score) = scores.get_mut(ability) {
            *score += by;
        }
        let draft = Draft {
            abilities: Some(scores),
            ..self.draft()
        };
        View::of(&self.data, &draft)
    }

    // Skills.

    #[must_use]
    pub fn can_add_rank(&self, row: i32) -> bool {
        self.view.skill(row).is_some_and(|skill| {
            skill.ranks < skill.max_rank && self.view.skill_points_left >= skill.cost
        })
    }

    #[must_use]
    pub fn can_remove_rank(&self, row: i32) -> bool {
        self.view.skill(row).is_some_and(|skill| skill.ranks > 0)
    }

    /// Buy a rank of a skill, or give one back. Returns whether that was possible.
    pub fn move_skill(&mut self, row: i32, by: i32) -> bool {
        let is_possible = if by > 0 {
            self.can_add_rank(row)
        } else {
            self.can_remove_rank(row)
        };
        if !is_possible {
            return false;
        }
        self.write_skills_out();
        if by > 0 {
            self.change_ranks(row, 1);
            self.bought.push(row);
        } else {
            self.change_ranks(row, -1);
            self.forget_rank(row);
        }
        self.changed();
        self.settle_skills();
        true
    }

    fn change_ranks(&mut self, row: i32, by: i32) {
        let skill = self.draft.skills.iter_mut().find(|skill| skill.0 == row);
        if let Some((_, ranks)) = skill {
            *ranks += by;
        } else {
            self.draft.skills.push((row, by));
        }
    }

    fn forget_rank(&mut self, row: i32) {
        if let Some(at) = self.bought.iter().rposition(|bought| *bought == row) {
            self.bought.remove(at);
        }
    }

    /// Put all skills into the draft, those without a rank too: none at all is not the same as the recommended ones.
    fn write_skills_out(&mut self) {
        if !self.draft.skills.is_empty() {
            return;
        }
        let ranks = |(row, ranks): &(i32, i32)| {
            std::iter::repeat_n(*row, usize::try_from(*ranks).unwrap_or_default())
        };
        // So that what is taken back first is what the core would have bought last.
        self.bought = (self.view.recommended.skills.iter())
            .flat_map(ranks)
            .collect();
        for skill in &self.view.skills {
            let had = self.bought.iter().filter(|row| **row == skill.row).count();
            let had = i32::try_from(had).unwrap_or_default();
            self.bought.extend(ranks(&(skill.row, skill.ranks - had)));
        }
        let all = self.view.skills.iter();
        self.draft.skills = all.map(|skill| (skill.row, skill.ranks)).collect();
    }

    fn settle_skills(&mut self) {
        if self.draft.skills.is_empty() {
            return;
        }
        let ranks = |of: &[(i32, i32)], row: i32| {
            let there = of.iter().find(|skill| skill.0 == row);
            there.map_or(0, |skill| skill.1)
        };
        let (own, recommended) = (&self.draft.skills, &self.view.recommended.skills);
        let is_same = (own.iter().chain(recommended))
            .all(|(row, _)| ranks(own, *row) == ranks(recommended, *row));
        if is_same {
            self.draft.skills.clear();
            self.bought.clear();
            self.changed();
        }
    }

    /// Take back what the class does not allow and the points are not enough for, and say so.
    fn recheck_skills(&mut self, is_other_class: bool) {
        if self.draft.skills.is_empty() {
            return;
        }
        let mut lost = Vec::new();
        let mut kept = Vec::new();
        for (row, mut ranks) in std::mem::take(&mut self.draft.skills) {
            let Some(skill) = self.view.skill(row) else {
                if ranks > 0 {
                    lost.push(format!("{row} (not a skill of this class)"));
                    self.bought.retain(|bought| *bought != row);
                }
                continue;
            };
            if ranks > skill.max_rank {
                lost.push(format!("{} capped at {}", skill.name, skill.max_rank));
            }
            while ranks > skill.max_rank {
                ranks -= 1;
                if let Some(at) = self.bought.iter().rposition(|bought| *bought == row) {
                    self.bought.remove(at);
                }
            }
            kept.push((row, ranks));
        }
        self.draft.skills = kept;
        self.changed();
        let mut trimmed: Vec<(i32, i32)> = Vec::new();
        // Each skill has few ranks, so this is always enough.
        for _ in 0..64 {
            if self.view.skill_points_left >= 0 {
                break;
            }
            let has_ranks = |row: i32| {
                let mut all = self.draft.skills.iter();
                all.any(|skill| skill.0 == row && skill.1 > 0)
            };
            let row = match self.bought.pop() {
                Some(row) if !has_ranks(row) => continue,
                Some(row) => Some(row),
                None => (self.draft.skills.iter())
                    .rfind(|skill| skill.1 > 0)
                    .map(|skill| skill.0),
            };
            let Some(row) = row else { break };
            self.change_ranks(row, -1);
            match trimmed.iter_mut().find(|skill| skill.0 == row) {
                Some(skill) => skill.1 += 1,
                None => trimmed.push((row, 1)),
            }
            self.changed();
        }
        if !trimmed.is_empty() {
            let name = |row| self.view.skill(row).map_or("", |skill| &skill.name);
            let parts = trimmed
                .iter()
                .map(|(row, ranks)| format!("{} -{ranks}", name(*row)));
            let parts: Vec<String> = parts.collect();
            let budget = self.view.skill_points;
            let why = if is_other_class {
                format!("The {} has {budget} skill points", self.class_name())
            } else {
                let score = self.scores()[INTELLIGENCE];
                format!("Intelligence {score} sets the skill budget to {budget} points")
            };
            let parts = parts.join(", ");
            let note = format!("{why}: {parts} (the last ranks bought go first).");
            self.notes.push(note);
        }
        if !lost.is_empty() {
            let (class, lost) = (self.class_name(), lost.join(", "));
            let note = format!("Skills changed for the {class}: {lost}.");
            self.notes.push(note);
        }
        self.settle_skills();
    }

    // Feats.

    #[must_use]
    pub fn has_feat(&self, row: i32) -> bool {
        self.view.chosen_feats.contains(&row)
    }

    /// Every feat that the class can have at some level, with what leads to it, its name and its picture.
    #[must_use]
    pub fn feat_growth(&self) -> Vec<(Growth, String, String)> {
        let own = self.view.granted_feats.iter().chain(&self.view.feats);
        let known: Vec<i32> = own.map(|feat| feat.row).collect();
        self.data.feat_growth(self.view.class, &known)
    }

    /// The name of a feat and what it does.
    #[must_use]
    pub fn about_feat(&self, row: i32) -> (String, String) {
        let text = self.data.feat_description(row).unwrap_or_default();
        (self.data.feat_name(row), text)
    }

    /// Take a feat. If there is only one to choose it replaces that. Otherwise it is taken or given back, and once all
    /// are chosen it replaces the last. Returns whether it can be taken.
    pub fn pick_feat(&mut self, row: i32) -> bool {
        if (self.view.feat(row)).is_none_or(|feat| !feat.refusal.is_empty()) {
            return false;
        }
        let mut now = if self.draft.feats.is_empty() {
            self.view.chosen_feats.clone()
        } else {
            self.draft.feats.clone()
        };
        let picks = usize::try_from(self.view.feat_picks).map_or(1, |picks| picks.max(1));
        if picks == 1 {
            now = vec![row];
        } else if now.contains(&row) {
            now.retain(|feat| *feat != row);
        } else {
            now.truncate(picks - 1);
            now.push(row);
        }
        self.draft.feats = now;
        self.settle_feats();
        true
    }

    fn settle_feats(&mut self) {
        if self.draft.feats == self.view.recommended.feats {
            self.draft.feats.clear();
        }
        self.changed();
    }

    /// Give back what can no longer be taken, and say so.
    fn recheck_feats(&mut self, what: &str) {
        let mut lost = Vec::new();
        let kept = |row: &i32| match self.view.feat(*row) {
            Some(feat) if feat.refusal.is_empty() => true,
            Some(feat) => {
                lost.push(feat.name.clone());
                false
            }
            None => {
                lost.push(format!("feat {row}"));
                false
            }
        };
        let kept: Vec<i32> = self.draft.feats.iter().copied().filter(kept).collect();
        if lost.is_empty() {
            return;
        }
        self.draft.feats = kept;
        self.settle_feats();
        let what_now = if self.draft.feats.is_empty() {
            "went back to the recommended one"
        } else {
            "was reduced"
        };
        let lost = lost.join(", ");
        let note = format!("With {what}, {lost} cannot be taken: the feat pick {what_now}.");
        self.notes.push(note);
    }

    // The name.

    /// First and last name as they were typed.
    #[must_use]
    pub fn name(&self) -> (&str, &str) {
        (&self.draft.first, &self.draft.last)
    }

    #[must_use]
    pub fn full_name(&self) -> String {
        let draft = self.draft();
        format!("{} {}", draft.first, draft.last).trim().to_owned()
    }

    pub fn set_name(&mut self, first: &str, last: &str) {
        first.clone_into(&mut self.draft.first);
        last.clone_into(&mut self.draft.last);
        self.changed();
    }

    /// Make up another first name, or another last one.
    pub fn roll_name(&mut self, is_last: bool) {
        let (first, last) = self.random_name(self.gender());
        if is_last {
            self.draft.last = last;
        } else {
            self.draft.first = first;
        }
        self.changed();
    }

    fn random_name(&mut self, gender: i32) -> Name {
        let seed = self.chance.next().cast_signed();
        self.data.random_name(gender, seed)
    }

    /// The name that was made up first for a man or a woman.
    fn first_name(&mut self, gender: i32) -> Name {
        if let Some(name) = self.first_names.get(&gender) {
            return name.clone();
        }
        let name = self.random_name(gender);
        self.first_names.insert(gender, name.clone());
        name
    }

    // The parts as a whole.

    /// Whether the player has changed a part.
    #[must_use]
    pub fn is_custom(&self, section: Section) -> bool {
        match section {
            Section::Appearance => self.draft.portrait.is_some(),
            Section::Abilities => self.draft.abilities.is_some(),
            Section::Skills => !self.draft.skills.is_empty(),
            Section::Feats => !self.draft.feats.is_empty(),
            Section::Name => {
                let name = (self.first_names.get(&self.gender()))
                    .map_or(("", ""), |name| (&name.0, &name.1));
                self.name() != name
            }
            Section::Summary => false,
        }
    }

    #[must_use]
    pub fn is_any_custom(&self) -> bool {
        Section::PARTS.iter().any(|part| self.is_custom(*part))
    }

    /// Whether something of a part is left to spend or to fill in. It may stay so, except for the name.
    #[must_use]
    pub fn is_incomplete(&self, section: Section) -> bool {
        let view = &self.view;
        match section {
            Section::Abilities => view.points_left > 0,
            Section::Skills => {
                view.skill_points_left > 0
                    && view.skills.iter().any(|skill| self.can_add_rank(skill.row))
            }
            Section::Feats => {
                let picks = usize::try_from(view.feat_picks).unwrap_or_default();
                let is_free = |row: i32| !self.has_feat(row);
                view.chosen_feats.len() < picks
                    && (view.feats.iter()).any(|feat| feat.refusal.is_empty() && is_free(feat.row))
            }
            Section::Name => self.full_name().is_empty(),
            Section::Appearance | Section::Summary => false,
        }
    }

    #[must_use]
    pub fn is_locked(&self, section: Section) -> bool {
        self.locks.contains(&section)
    }

    /// Have chance leave a part alone, or not.
    pub fn lock(&mut self, section: Section, is_locked: bool) {
        self.locks.retain(|locked| *locked != section);
        if is_locked && section != Section::Summary {
            self.locks.push(section);
        }
    }

    /// Put a part back to what the core recommends.
    pub fn recommend(&mut self, section: Section) {
        match section {
            Section::Appearance => {
                self.draft.portrait = None;
                self.portraits.insert(self.gender(), None);
                self.changed();
            }
            Section::Abilities => {
                self.draft.abilities = None;
                self.changed();
                self.recheck_skills(false);
                self.recheck_feats("these abilities");
            }
            Section::Skills => {
                self.draft.skills.clear();
                self.bought.clear();
                self.changed();
            }
            Section::Feats => {
                self.draft.feats.clear();
                self.changed();
            }
            Section::Name => {
                let name = self.first_name(self.gender());
                self.set_name(&name.0, &name.1);
            }
            Section::Summary => {}
        }
    }

    /// Leave it to chance: how the character looks and is called, and with `is_all` what it can do too.
    pub fn randomise(&mut self, is_all: bool) {
        if !self.is_locked(Section::Appearance) {
            let rows: Vec<i32> = self.view.portraits.iter().map(|p| p.row).collect();
            if let Some(row) = self.chance.one_of(&rows) {
                self.set_portrait(row);
            }
        }
        if !self.is_locked(Section::Name) {
            let name = self.random_name(self.gender());
            self.set_name(&name.0, &name.1);
        }
        if !is_all {
            return;
        }
        if !self.is_locked(Section::Abilities) {
            self.random_abilities();
        }
        if self.is_locked(Section::Skills) {
            self.recheck_skills(false);
        } else {
            self.recommend(Section::Skills);
        }
        if self.is_locked(Section::Feats) {
            self.recheck_feats("these abilities");
        } else {
            self.recommend(Section::Feats);
        }
    }

    fn random_abilities(&mut self) {
        self.draft.abilities = None;
        self.changed();
        let [least, most] = MOVES;
        for _ in 0..least + self.chance.next() % (most - least + 1) {
            let lower: Vec<usize> = (0..6).filter(|at| self.can_move(*at, -1)).collect();
            let Some(from) = self.chance.one_of(&lower) else {
                break;
            };
            self.shift(from, -1);
            self.changed();
            self.spend(Some(from));
        }
        self.spend(None);
        self.settle_abilities();
    }

    /// Spend what is left on any abilities but one.
    fn spend(&mut self, except: Option<usize>) {
        for _ in 0..40 {
            let left = self.view.points_left;
            if left <= 0 {
                return;
            }
            let is_affordable = |at: usize| {
                let ability = self.view.abilities.get(at);
                let cost = ability.and_then(|ability| ability.raise_cost);
                self.can_move(at, 1) && cost.is_some_and(|cost| cost > 0 && cost <= left)
            };
            let open: Vec<usize> = (0..6)
                .filter(|at| Some(*at) != except && is_affordable(*at))
                .collect();
            let Some(to) = self.chance.one_of(&open) else {
                return;
            };
            self.shift(to, 1);
            self.changed();
        }
    }

    /// Take the character of a code. If the core says that it cannot be, nothing changes, and this returns why.
    pub fn load(&mut self, draft: Draft) -> Result<(), Vec<String>> {
        let draft = Draft {
            gender: Some(if draft.gender == Some(MALE) {
                MALE
            } else {
                FEMALE
            }),
            ..draft
        };
        let issues = self.data.check(&tidy(&draft).spec());
        if !issues.is_empty() {
            return Err(issues);
        }
        self.draft = draft;
        self.draft.class = self.draft.class.filter(|row| *row != self.default_class);
        self.bought = (self.draft.skills.iter())
            .flat_map(|(row, ranks)| {
                std::iter::repeat_n(*row, usize::try_from(*ranks).unwrap_or_default())
            })
            .collect();
        self.portraits.insert(self.gender(), self.draft.portrait);
        self.changed();
        let recommended = &self.view.recommended.abilities;
        if (self.draft.abilities).is_some_and(|scores| scores[..] == recommended[..]) {
            self.draft.abilities = None;
        }
        self.settle_feats();
        self.settle_skills();
        Ok(())
    }
}

fn tidy(draft: &Draft) -> Draft {
    Draft {
        first: capitalised(draft.first.trim()),
        last: draft.last.trim().to_owned(),
        ..draft.clone()
    }
}

/// With a capital letter. The rest stays as it was typed.
#[must_use]
pub fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A new level: what may be chosen is what the core offers, and it decides whether the choice holds.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_frontend::stepper::{level_up_refusal_sentence, row_display};
use cotoroid_protocol::{EntityId, LevelUpChoices, LevelUpClassView, LevelUpOptionsView};
use siloxide::prelude::*;

use super::{
    Page, Screens, complain, fact, hud, member, open, section_title, with_play, workspace,
};
use crate::play::Play;

const ABILITIES: [&str; 6] = [
    "Strength",
    "Dexterity",
    "Constitution",
    "Intelligence",
    "Wisdom",
    "Charisma",
];

/// What has been chosen so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    class: Option<i32>,
    abilities: BTreeMap<u8, u32>,
    skills: BTreeMap<i32, u32>,
    feats: BTreeSet<i32>,
    powers: BTreeSet<i32>,
}

impl Choices {
    fn class<'a>(&self, options: &'a LevelUpOptionsView) -> Option<&'a LevelUpClassView> {
        let chosen = options
            .classes
            .iter()
            .find(|class| Some(class.class.row) == self.class);
        chosen.or_else(|| options.classes.first())
    }

    /// How many points are left for skills.
    fn skill_points(&self, class: &LevelUpClassView) -> i32 {
        let cost = |row: &i32| {
            class
                .skills
                .iter()
                .find(|skill| skill.skill.row == *row)
                .map_or(0, |skill| skill.cost)
        };
        class.skill_points
            - self
                .skills
                .iter()
                .map(|(row, ranks)| cost(row) * *ranks as i32)
                .sum::<i32>()
    }

    fn command(&self, class: &LevelUpClassView, fills: bool) -> LevelUpChoices {
        LevelUpChoices {
            class: Some(class.class.row),
            skills: self
                .skills
                .iter()
                .map(|(row, ranks)| (*row, *ranks))
                .collect(),
            feats: self.feats.iter().copied().collect(),
            powers: self.powers.iter().copied().collect(),
            fill_automatic: fills,
            abilities: self
                .abilities
                .iter()
                .map(|(ability, points)| (*ability, *points))
                .collect(),
        }
    }
}

type Offer = (EntityId, Result<LevelUpOptionsView, String>, Choices);

fn offer(tree: &Tree) -> Option<Offer> {
    let member = member(tree)?;
    let choices = tree.resource::<Screens>()?.level_up.clone();
    let options = tree.resource::<Play>()?.stepper.level_up_options(member);
    Some((
        member,
        options.map_err(|why| level_up_refusal_sentence(why).to_owned()),
        choices,
    ))
}

pub fn screen(tree: &mut Tree) -> Element<Panel> {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.level_up = Choices::default();
    }
    let content = follow(offer, |_, offer| match offer {
        Some((member, Ok(options), choices)) => match choices.class(options) {
            Some(class) => form(*member, options, class, choices).into(),
            None => Child::from(label("No class can be taken.").style("Error")),
        },
        Some((_, Err(why), _)) => label(why).style("Error").into(),
        None => label("Nobody is here.").into(),
    });
    let beside = row()
        .expand_x()
        .child(spacer())
        .child(hud::page_button("Later", Page::Character));
    workspace("Level up", beside, content.expand()).name("level up")
}

fn change(tree: &mut Tree, act: impl FnOnce(&mut Choices)) {
    if let Some(screens) = tree.resource_mut::<Screens>() {
        act(&mut screens.level_up);
    }
}

fn form(
    member: EntityId,
    options: &LevelUpOptionsView,
    class: &LevelUpClassView,
    choices: &Choices,
) -> Element<Column> {
    let mut left = column()
        .gap(5.0)
        .min_width(330.0)
        .expand_y()
        .child(section_title("Class"));
    for option in &options.classes {
        let row = option.class.row;
        let name = format!("{} {}", row_display(&option.class), option.class_level);
        left = left.child(
            button(&name)
                .style("Row")
                .toggle()
                .on_if(row == class.class.row)
                .on_press(move |tree, _| {
                    // The other class has other skills and feats.
                    change(tree, |choices| {
                        *choices = Choices {
                            class: Some(row),
                            ..Choices::default()
                        }
                    });
                }),
        );
    }
    left = left
        .child(section_title("This level gives"))
        .child(fact("Vitality", &format!("+{}", class.hit_points)))
        .child(fact("Force", &format!("+{}", class.force_points)))
        .child(fact("Attack", &format!("+{}", class.attack_bonus)))
        .children(
            class
                .granted_feats
                .iter()
                .map(|feat| label(&row_display(feat)).style("Good")),
        );
    if options.ability_points > 0 {
        let spent: u32 = choices.abilities.values().sum();
        let free = options.ability_points.saturating_sub(spent);
        left = left.child(section_title(&format!("Abilities: {free} left")));
        for ((place, name), base) in (0_u8..).zip(ABILITIES).zip(options.abilities) {
            let added = choices.abilities.get(&place).copied().unwrap_or_default();
            left = left.child(counter(
                name,
                base + added as i32,
                added > 0,
                free > 0,
                move |tree, up| {
                    change(tree, |choices| count(&mut choices.abilities, place, up));
                },
            ));
        }
    }

    let points = choices.skill_points(class);
    let mut skills = column().gap(3.0).expand_x();
    for skill in &class.skills {
        let row = skill.skill.row;
        let added = choices.skills.get(&row).copied().unwrap_or_default();
        let ranks = skill.ranks + added as i32;
        let can = points >= skill.cost && ranks < skill.max_rank;
        skills = skills.child(counter(
            &row_display(&skill.skill),
            ranks,
            added > 0,
            can,
            move |tree, up| {
                change(tree, |choices| count(&mut choices.skills, row, up));
            },
        ));
    }
    let middle = column()
        .gap(5.0)
        .expand()
        .child(section_title(&format!("Skills: {points} points left")))
        .child(scroll_down().expand().child(skills));

    let picks = class.feat_picks[0] + class.feat_picks[1];
    let mut right = column().gap(5.0).expand();
    if picks > 0 {
        let feats = class.feats.iter().filter(|feat| feat.needs.is_none());
        let feats = feats.map(|feat| (feat.feat.row, row_display(&feat.feat)));
        right = right.child(picker("Feats", picks, feats, &choices.feats, |choices| {
            &mut choices.feats
        }));
    }
    if class.power_picks > 0 {
        let powers = class
            .powers
            .iter()
            .map(|power| (power.row, row_display(power)));
        right = right.child(picker(
            "Powers",
            class.power_picks,
            powers,
            &choices.powers,
            |choices| &mut choices.powers,
        ));
    }

    let (command, filled) = (choices.command(class, false), choices.command(class, true));
    let deeds = row()
        .gap(8.0)
        .child(spacer())
        .child(
            button("Choose the rest for me")
                .style("Choice")
                .on_press(move |tree, _| take(tree, member, filled.clone())),
        )
        .child(
            button("Confirm")
                .style("Primary")
                .on_press(move |tree, _| take(tree, member, command.clone())),
        );
    let parts = row()
        .gap(18.0)
        .expand()
        .child(left)
        .child(middle)
        .child(right);
    column()
        .gap(10.0)
        .expand()
        .child(label(&format!("Level {}", options.new_level)).style("Name"))
        .child(parts)
        .child(deeds)
}

fn count<K: Ord>(counts: &mut BTreeMap<K, u32>, key: K, up: bool) {
    let now = counts.get(&key).copied().unwrap_or_default();
    match if up { now + 1 } else { now.saturating_sub(1) } {
        0 => counts.remove(&key),
        count => counts.insert(key, count),
    };
}

/// A number that can be raised and lowered again.
fn counter(
    name: &str,
    value: i32,
    can_lower: bool,
    can_raise: bool,
    act: impl Fn(&mut Tree, bool) + Copy + 'static,
) -> Element<Row> {
    let step = |sign: &str, can: bool, up: bool| {
        button(sign)
            .style("Slot")
            .label(&format!("{name} {sign}"))
            .min_width(26.0)
            .disabled(!can)
            .on_press(move |tree, _| act(tree, up))
    };
    row()
        .gap(6.0)
        .child(label(name).expand_x())
        .child(step("−", can_lower, false))
        .child(
            label(&value.to_string())
                .min_width(30.0)
                .text_align(Align::Center),
        )
        .child(step("+", can_raise, true))
}

/// A list of which some may be chosen.
fn picker(
    title: &str,
    most: i32,
    rows: impl Iterator<Item = (i32, String)>,
    chosen: &BTreeSet<i32>,
    of: fn(&mut Choices) -> &mut BTreeSet<i32>,
) -> Element<Column> {
    let left = most - chosen.len() as i32;
    let rows = rows.map(|(row, name)| {
        let is_chosen = chosen.contains(&row);
        button(&name)
            .style("Row")
            .text_align(Align::Start)
            .expand_x()
            .toggle()
            .on_if(is_chosen)
            .disabled(!is_chosen && left <= 0)
            .on_press(move |tree, _| {
                change(tree, |choices| {
                    let chosen = of(choices);
                    if !chosen.remove(&row) {
                        chosen.insert(row);
                    }
                });
            })
    });
    let list = column().gap(3.0).expand_x().children(rows);
    column()
        .gap(5.0)
        .expand()
        .child(section_title(&format!("{title}: {left} left")))
        .child(scroll_down().expand().child(list))
}

fn take(tree: &mut Tree, member: EntityId, choices: LevelUpChoices) {
    let id = with_play(tree, |play| Some(play.stepper.level_up(member, choices)));
    if let (Some(id), Some(screens)) = (id, tree.resource_mut::<Screens>()) {
        screens.level_up_sent = Some(id);
        screens.message.clear();
    }
}

/// See what became of the level that was asked for.
pub fn finish(tree: &mut Tree) {
    use cotoroid_frontend::stepper::LevelUpOutcome;
    let Some(id) = tree
        .resource::<Screens>()
        .and_then(|screens| screens.level_up_sent)
    else {
        return;
    };
    let outcome = tree
        .resource::<Play>()
        .map(|play| play.stepper.level_up_outcome(id));
    match outcome {
        None | Some(LevelUpOutcome::Pending) => return,
        Some(LevelUpOutcome::Taken) => open(tree, Some(Page::Character)),
        Some(other) => complain(tree, other.sentence()),
    }
    if let Some(screens) = tree.resource_mut::<Screens>() {
        screens.level_up_sent = None;
    }
}

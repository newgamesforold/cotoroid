// SPDX-License-Identifier: GPL-3.0-or-later
//! What the thing under the mouse does, on the way to a new level.

use cotoroid_frontend::stepper::{Stepper, row_display};
use cotoroid_protocol::{LevelUpClassView, LevelUpOptionsView};

use super::ABILITIES;
use super::draft::{Choices, feat, needs, skill};

/// What each point of an ability's modifier is good for.
const EFFECTS: [&str; 6] = [
    "Each modifier point adds 1 to melee attack and 1 to melee damage.",
    "Each modifier point adds 1 to ranged attack, Defense (armour may cap it), Reflex saves and initiative.",
    "Each modifier point adds 1 hit point per level, past levels included, and 1 to Fortitude saves.",
    "Each modifier point adds half a skill point per later level, rounded down, and 1 to the healing of Repair.",
    "Each modifier point adds 1 to Will saves, the DC of your Force powers and the healing of Treat Injury, and 1 Force \
     point per Jedi level.",
    "Each modifier point adds 1 Force point per Jedi level.",
];

/// Something that can be chosen, by its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    Class(i32),
    Ability(u8),
    Skill(i32),
    Feat(i32),
    Power(i32),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Help {
    pub title: String,
    pub body: String,
    pub lines: Vec<String>,
}

/// Without the empty lines that the texts of the game have.
fn tidy(text: Option<String>) -> String {
    let text = text.unwrap_or_default();
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// The short lines of a text beside each other, and every long one on its own.
pub fn packed(text: &str) -> String {
    /// A line with fewer letters is no sentence, but one of a list.
    const SHORT: usize = 44;
    let mut all: Vec<String> = Vec::new();
    let mut is_open = false;
    for line in text.lines() {
        let is_short = line.chars().count() < SHORT;
        match all.last_mut() {
            Some(last) if is_short && is_open => {
                last.push_str(if last.ends_with(':') { " " } else { ", " });
                last.push_str(line);
            }
            _ => all.push(line.to_owned()),
        }
        is_open = is_short;
    }
    all.join("\n")
}

const fn modifier(score: i32) -> i32 {
    (score - 10).div_euclid(2)
}

pub fn help(
    stepper: &Stepper,
    options: &LevelUpOptionsView,
    choices: &Choices,
    topic: Topic,
) -> Option<Help> {
    let class = choices.class(options)?;
    let mut lines = Vec::new();
    let (title, body) = match topic {
        Topic::Class(row) => {
            let mut classes = options.classes.iter();
            let class = classes.find(|class| class.class.row == row)?;
            lines.push(format!(
                "Class level {} after this level, {} held.",
                class.class_level, class.held_levels
            ));
            (
                row_display(&class.class),
                tidy(stepper.class_description(row)),
            )
        }
        Topic::Ability(ability) => return about_ability(stepper, options, class, choices, ability),
        Topic::Skill(row) => {
            let skill = skill(class, row)?;
            let key = stepper.skill_key_ability(row);
            let key = key.and_then(|key| ABILITIES.get(usize::try_from(key).ok()?));
            lines.extend(key.map(|key| format!("Key ability: {key}.")));
            let added = match choices.ranks(row) {
                0 => String::new(),
                added => format!(" +{added}"),
            };
            lines.push(format!(
                "Ranks: {}{added} of {}. Costs {} per rank.",
                skill.ranks, skill.max_rank, skill.cost
            ));
            (
                row_display(&skill.skill),
                tidy(stepper.skill_description(row)),
            )
        }
        Topic::Feat(row) => {
            let feat = feat(class, row);
            let requires = stepper.feat_requires(row);
            if !requires.is_empty() {
                lines.push(format!("Requires: {}.", requires.join(", ")));
            }
            let next = stepper.feat_successor(row);
            lines.extend(next.map(|next| format!("Leads to: {next}.")));
            if feat.is_some_and(|feat| feat.bonus && !feat.regular) {
                lines.push("Takes a bonus pick only.".to_owned());
            }
            let why = feat.and_then(|feat| needs(class, feat));
            lines.extend(why.map(|why| format!("Not yet: {why}.")));
            let name = feat.map(|feat| row_display(&feat.feat));
            (
                name.or_else(|| stepper.feat_name(row))?,
                tidy(stepper.feat_description(row)),
            )
        }
        Topic::Power(row) => {
            let cost = stepper.power_cost(row).filter(|cost| *cost >= 0);
            lines.extend(cost.map(|cost| format!("Force cost: {cost}.")));
            (
                stepper.power_name(row)?,
                tidy(stepper.power_description(row)),
            )
        }
    };
    Some(Help { title, body, lines })
}

fn about_ability(
    stepper: &Stepper,
    options: &LevelUpOptionsView,
    class: &LevelUpClassView,
    choices: &Choices,
    ability: u8,
) -> Option<Help> {
    let place = usize::from(ability);
    let (base, spent) = (options.abilities.get(place)?, choices.ability(ability));
    let now = base + spent as i32;
    let levels: u32 = options.classes.iter().map(|class| class.held_levels).sum();
    let mut lines = vec![format!("Score {now}, modifier {:+}.", modifier(now))];
    if spent > 0 {
        lines.push(change(
            "This level's point",
            *base,
            now,
            ability,
            levels + 1,
        ));
    }
    if choices.ability_points(options) > 0 {
        lines.push(change("Another point", now, now + 1, ability, levels + 1));
    }
    let skills = class.skills.iter().map(|skill| &skill.skill);
    let used: Vec<String> = skills
        .filter(|skill| stepper.skill_key_ability(skill.row) == Some(i32::from(ability)))
        .map(row_display)
        .collect();
    let used = if used.is_empty() {
        "no skill".to_owned()
    } else {
        used.join(", ")
    };
    lines.push(format!("Used by: {used}."));
    Some(Help {
        title: ABILITIES.get(place)?.to_string(),
        body: EFFECTS.get(place)?.to_string(),
        lines,
    })
}

/// What more points of an ability do. `levels` are those that the character will have.
fn change(what: &str, from: i32, to: i32, ability: u8, levels: u32) -> String {
    let gain = modifier(to) - modifier(from);
    if gain == 0 {
        return format!(
            "{what}: score {to}, no change yet. Score {} raises the modifier to {:+}.",
            to + 1,
            modifier(to + 1)
        );
    }
    let words = match ability {
        0 => format!("+{gain} melee attack, +{gain} melee damage"),
        1 => format!(
            "+{gain} ranged attack, +{gain} Defense (armour may cap it), +{gain} Reflex, +{gain} initiative"
        ),
        2 => format!("+{} hit points, +{gain} Fortitude", gain * levels as i32),
        3 => format!("more skill points from the next level, +{gain} to Repair healing"),
        4 => format!(
            "+{gain} Will, +{gain} to your Force power DCs, +{gain} to Treat Injury healing, +{gain} Force point per Jedi \
             level"
        ),
        _ => format!("+{gain} Force point per Jedi level"),
    };
    format!("{what}: score {to}, modifier {:+}: {words}.", modifier(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_that_changes_nothing_says_when_one_will() {
        assert_eq!(
            change("Another point", 10, 11, 0, 3),
            "Another point: score 11, no change yet. Score 12 raises the modifier to +1."
        );
        assert_eq!(
            change("Another point", 11, 12, 2, 3),
            "Another point: score 12, modifier +1: +3 hit points, +1 Fortitude."
        );
    }

    #[test]
    fn short_lines_are_put_beside_each_other() {
        let long = "This power does something that takes a whole sentence to tell.";
        let text = format!("Dark Side Power\nPrerequisites:\nLevel 9\n{long}\n{long}");
        let wanted = format!("Dark Side Power, Prerequisites: Level 9\n{long}\n{long}");
        assert_eq!(packed(&text), wanted);
    }

    #[test]
    fn low_scores_round_down() {
        assert_eq!([7, 8, 9, 10, 11].map(modifier), [-2, -1, -1, 0, 0]);
    }
}

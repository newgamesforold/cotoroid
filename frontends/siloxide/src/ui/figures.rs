// SPDX-License-Identifier: GPL-3.0-or-later
//! What a thing does in numbers, beside what is worn now (the figures of `inventory_logic.gd`). The core has every
//! number; here they are only laid out and subtracted.

use cotoroid_core::items::card::ItemCard;
use cotoroid_core::items::weapon_total::WeaponTotal;
use cotoroid_frontend::item_text::{damage_type_text, wielder_text};

/// A thing with its numbers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Figures {
    pub card: ItemCard,
    /// What a weapon does in the hand of whoever would hold it.
    pub total: Option<WeaponTotal>,
}

/// Whether a change is for the better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Turn {
    Better,
    #[default]
    Same,
    Worse,
}

/// One line of numbers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fact {
    pub name: &'static str,
    pub text: String,
    /// Only the number that matters.
    pub short: String,
    /// What a hit does on average, for damage. The difference is that of this number.
    pub average: Option<String>,
    /// The difference to what is worn, in words. Empty if there is none.
    pub change: String,
    pub turn: Turn,
}

/// A property of a thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    pub text: String,
    pub turn: Turn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Weapon,
    Armour,
    Other,
}

impl Figures {
    fn sort(&self) -> Sort {
        if self.card.dice.is_some() {
            Sort::Weapon
        } else if self.card.base_defence.is_some() {
            Sort::Armour
        } else {
            Sort::Other
        }
    }

    /// The least and the most that a hit does by the weapon alone.
    #[must_use]
    pub fn damage(&self) -> (i32, i32) {
        let dice = self.card.dice.iter().chain(&self.card.damage_dice);
        let whole = |number: u32| i32::try_from(number).unwrap_or(i32::MAX);
        let (least, most) = dice.fold((0, 0), |(least, most), (count, sides)| {
            (least + whole(*count), most + whole(count * sides))
        });
        let more = self.card.damage_bonus;
        (least + more, most + more)
    }

    #[must_use]
    pub fn defence(&self) -> i32 {
        self.card.base_defence.unwrap_or(0) + self.card.defence_bonus
    }
}

fn middle((least, most): (i32, i32)) -> f64 {
    f64::from(least + most) / 2.0
}

/// A number without a useless `.0`.
#[must_use]
pub fn number(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}

#[must_use]
pub fn signed(value: f64) -> String {
    let sign = if value > 0.0 { "+" } else { "" };
    format!("{sign}{}", number(value))
}

fn plain(name: &'static str, text: String) -> Fact {
    // What follows after two spaces says how it comes about.
    let short = text.split("  ").next().unwrap_or_default().to_owned();
    Fact {
        name,
        short,
        text,
        ..Fact::default()
    }
}

impl Fact {
    /// What it is called where there is no other damage beside it.
    #[must_use]
    pub fn brief(&self) -> &'static str {
        if self.name == TOTAL {
            "Damage"
        } else {
            self.name
        }
    }
}

/// The damage of a weapon with all that its wielder adds.
const TOTAL: &str = "Total damage";

/// The numbers for a table with little room. The dice of a weapon are left out if there is what they come to, and its type, which
/// [`dice_text`] tells.
pub fn brief(facts: &[Fact]) -> impl Iterator<Item = &Fact> {
    let has_total = facts.iter().any(|fact| fact.name == TOTAL);
    let is_told = move |fact: &&Fact| match fact.name {
        "Damage" => !has_total,
        "Type" => false,
        _ => true,
    };
    facts.iter().filter(is_told)
}

/// The dice and the type of a weapon's damage, such as "2d6 +1, energy, melee".
#[must_use]
pub fn dice_text(facts: &[Fact]) -> Option<String> {
    let of = |name| facts.iter().find(|fact| fact.name == name);
    let (dice, kind) = (of("Damage")?, of("Type")?);
    Some(format!("{}, {}", dice.short, kind.short.to_lowercase()))
}

/// A line whose number is compared; more of it is better.
fn compared(name: &'static str, text: String, value: f64, worn: Option<f64>) -> Fact {
    let by = worn.map_or(0.0, |worn| value - worn);
    if by.abs() < 0.05 {
        return plain(name, text);
    }
    Fact {
        change: signed(by),
        turn: if by > 0.0 { Turn::Better } else { Turn::Worse },
        ..plain(name, text)
    }
}

/// The numbers of a thing against those of what is `worn` where it would go. Weapons are compared with weapons, and
/// armour with armour or with nothing at all.
#[must_use]
pub fn facts(thing: &Figures, worn: Option<&Figures>) -> Vec<Fact> {
    let same = worn.filter(|worn| worn.sort() == thing.sort());
    let card = &thing.card;
    match thing.sort() {
        Sort::Weapon => weapon(thing, same),
        Sort::Armour => {
            let is_bare = worn.is_none();
            let mut text = thing.defence().to_string();
            if card.defence_bonus != 0 {
                let (base, more) = (card.base_defence.unwrap_or(0), card.defence_bonus);
                text += &format!("  (base {base}, {more:+} from properties)");
            }
            let before = if is_bare {
                Some(0.0)
            } else {
                same.map(|worn| f64::from(worn.defence()))
            };
            vec![
                compared("Defence", text, f64::from(thing.defence()), before),
                cap(card.dex_cap, same.map(|worn| worn.card.dex_cap)),
            ]
        }
        Sort::Other => [
            ("Attack", card.attack_bonus),
            ("Defence", card.defence_bonus),
        ]
        .into_iter()
        .filter(|(_, value)| *value != 0)
        .map(|(name, value)| plain(name, format!("{value:+}")))
        .collect(),
    }
}

fn weapon(thing: &Figures, worn: Option<&Figures>) -> Vec<Fact> {
    let card = &thing.card;
    let (count, sides) = card.dice.unwrap_or_default();
    let mut dice = format!("{count}d{sides}");
    if card.damage_bonus != 0 {
        dice += &format!(" {:+}", card.damage_bonus);
    }
    for (count, sides) in &card.damage_dice {
        dice += &format!(" +{count}d{sides}");
    }
    let usual = middle(thing.damage());
    let mut facts = vec![Fact {
        average: Some(number(usual)),
        ..compared(
            "Damage",
            format!("{dice}  (avg {})", number(usual)),
            usual,
            worn.map(|worn| middle(worn.damage())),
        )
    }];
    if let Some(total) = &thing.total {
        let (least, most) = total.damage;
        let mut text = format!("{least}–{most}  (avg {})", number(middle(total.damage)));
        let who = wielder_text(total);
        if !who.is_empty() {
            text += &format!("  with {who}");
        }
        let before = worn.and_then(|worn| worn.total.as_ref());
        let before = before.map(|total| middle(total.damage));
        facts.push(Fact {
            average: Some(number(middle(total.damage))),
            ..compared(TOTAL, text, middle(total.damage), before)
        });
    }
    let reach = if card.ranged { "ranged" } else { "melee" };
    let kind = damage_type_text(card.damage_flags);
    // A blade that burns as a bolt does is no blaster.
    let kind = if kind == "Blaster" && !card.ranged {
        "Energy"
    } else {
        kind
    };
    facts.push(plain(
        "Type",
        if kind.is_empty() {
            reach.to_owned()
        } else {
            format!("{kind}, {reach}")
        },
    ));
    let attack = f64::from(card.attack_bonus);
    let before = worn.map(|worn| f64::from(worn.card.attack_bonus));
    facts.push(compared("Attack", signed(attack), attack, before));
    let from = card.crit_from.unwrap_or(20);
    let from = if from < 20 {
        format!("{from}–20")
    } else {
        "20".to_owned()
    };
    let mut critical = format!("{from} ×{}", card.crit_multiplier.unwrap_or(2));
    if let Some(total) = &thing.total {
        critical += &format!("  ({}–{} damage)", total.critical.0, total.critical.1);
    }
    facts.push(plain("Critical", critical));
    facts
}

/// How much of the wearer's dexterity counts. Without a limit is better than any limit.
fn cap(cap: Option<i32>, worn: Option<Option<i32>>) -> Fact {
    let text = cap.map_or_else(|| "none".to_owned(), |cap| format!("+{cap}"));
    match (cap, worn) {
        (Some(cap), Some(Some(worn))) => {
            compared("Dexterity cap", text, f64::from(cap), Some(f64::from(worn)))
        }
        (None, Some(Some(_))) => Fact {
            change: "no cap".to_owned(),
            turn: Turn::Better,
            ..plain("Dexterity cap", text)
        },
        (Some(_), Some(None)) => Fact {
            change: "capped".to_owned(),
            turn: Turn::Worse,
            ..plain("Dexterity cap", text)
        },
        _ => plain("Dexterity cap", text),
    }
}

/// A line that ends with a number, as its words and that number.
fn split(line: &str) -> Option<(&str, i32)> {
    let line = line.trim_end();
    let digits = line.trim_end_matches(|letter: char| letter.is_ascii_digit());
    if digits.len() == line.len() {
        return None;
    }
    let words = digits.strip_suffix(['+', '-']).unwrap_or(digits);
    let value = line.get(words.len()..)?.parse().ok()?;
    Some((words, value))
}

/// The properties of a thing against those of what is worn: which are new, changed and lost. The core says of each
/// whether more of it is better.
#[must_use]
pub fn properties(card: &ItemCard, worn: &ItemCard) -> Vec<Property> {
    let sign = |card: &ItemCard, place: usize| card.property_signs.get(place).copied().unwrap_or(0);
    let mut left: Vec<usize> = (0..worn.properties.len()).collect();
    let mut found = Vec::new();
    for (place, text) in card.properties.iter().enumerate() {
        let is_bad = sign(card, place) < 0;
        if let Some(same) = left.iter().position(|one| worn.properties[*one] == *text) {
            left.remove(same);
            found.push(Property {
                text: text.clone(),
                turn: Turn::Same,
            });
            continue;
        }
        let own = split(text);
        let like = own.and_then(|(words, _)| {
            left.iter().position(|one| {
                split(&worn.properties[*one]).is_some_and(|(other, _)| other == words)
            })
        });
        let (Some((_, now)), Some(like)) = (own, like) else {
            found.push(Property {
                text: format!("{text}  (new)"),
                turn: if is_bad { Turn::Worse } else { Turn::Better },
            });
            continue;
        };
        let was = split(&worn.properties[left.remove(like)]).map_or(0, |(_, was)| was);
        let (more, less) = if is_bad {
            (was.abs(), now.abs())
        } else {
            (now, was)
        };
        found.push(Property {
            text: format!("{text}  (was {was})"),
            turn: match more.cmp(&less) {
                std::cmp::Ordering::Greater => Turn::Better,
                std::cmp::Ordering::Equal => Turn::Same,
                std::cmp::Ordering::Less => Turn::Worse,
            },
        });
    }
    found.extend(left.into_iter().map(|place| Property {
        text: format!("{}  (lost)", worn.properties[place]),
        turn: if sign(worn, place) < 0 {
            Turn::Better
        } else {
            Turn::Worse
        },
    }));
    found
}

/// Only what is different `after` from `before`, for a thing that is to be altered.
#[must_use]
pub fn changes(after: &Figures, before: &Figures) -> (Vec<Fact>, Vec<Property>) {
    let was = facts(before, None);
    let mut now = facts(after, Some(before));
    now.retain(|fact| {
        let same = was.iter().find(|was| was.name == fact.name);
        !fact.change.is_empty() || same.is_none_or(|was| was.text != fact.text)
    });
    let mut properties = properties(&after.card, &before.card);
    properties.retain(|property| property.turn != Turn::Same);
    (now, properties)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weapon(count: u32, attack: i32) -> Figures {
        Figures {
            card: ItemCard {
                dice: Some((count, 8)),
                attack_bonus: attack,
                ..ItemCard::default()
            },
            total: None,
        }
    }

    fn armour(defence: i32, cap: Option<i32>) -> Figures {
        Figures {
            card: ItemCard {
                base_defence: Some(defence),
                dex_cap: cap,
                ..ItemCard::default()
            },
            total: None,
        }
    }

    #[test]
    fn weapons_are_compared_by_what_a_hit_does_on_average() {
        let found = facts(&weapon(2, 1), Some(&weapon(1, 3)));
        assert_eq!(found[0].text, "2d8  (avg 9)");
        assert_eq!(
            (found[0].change.as_str(), found[0].turn),
            ("+4.5", Turn::Better)
        );
        let attack = found.iter().find(|fact| fact.name == "Attack");
        assert_eq!(attack.map(|fact| fact.change.as_str()), Some("-2"));
        // Armour in that place says nothing about a weapon.
        let found = facts(&weapon(2, 1), Some(&armour(4, None)));
        assert!(found.iter().all(|fact| fact.change.is_empty()));
    }

    #[test]
    fn all_of_an_armour_is_gain_for_someone_who_wears_none() {
        let found = facts(&armour(6, Some(2)), None);
        assert_eq!(
            (found[0].text.as_str(), found[0].change.as_str()),
            ("6", "+6")
        );
        assert_eq!(
            (found[1].text.as_str(), found[1].change.as_str()),
            ("+2", "")
        );
        let found = facts(&armour(4, None), Some(&armour(6, Some(2))));
        assert_eq!(found[0].turn, Turn::Worse);
        assert_eq!(found[1].change, "no cap");
    }

    #[test]
    fn properties_are_new_changed_or_lost() {
        let card = |lines: &[(&str, i8)]| ItemCard {
            properties: lines.iter().map(|(line, _)| (*line).to_owned()).collect(),
            property_signs: lines.iter().map(|(_, sign)| *sign).collect(),
            ..ItemCard::default()
        };
        let found = properties(
            &card(&[
                ("Strength +3", 1),
                ("Attack penalty -2", -1),
                ("Keen", 1),
                ("Same", 0),
            ]),
            &card(&[
                ("Strength +1", 1),
                ("Attack penalty -4", -1),
                ("Same", 0),
                ("Slow", -1),
            ]),
        );
        let lines: Vec<_> = found
            .iter()
            .map(|found| (found.text.as_str(), found.turn))
            .collect();
        assert_eq!(
            lines,
            [
                ("Strength +3  (was 1)", Turn::Better),
                ("Attack penalty -2  (was -4)", Turn::Better),
                ("Keen  (new)", Turn::Better),
                ("Same", Turn::Same),
                ("Slow  (lost)", Turn::Better),
            ]
        );
    }

    #[test]
    fn a_change_names_only_what_is_different() {
        let (facts, properties) = changes(&weapon(1, 2), &weapon(1, 1));
        let names: Vec<_> = facts.iter().map(|fact| fact.name).collect();
        assert_eq!(names, ["Attack"]);
        assert_eq!(properties, []);
    }
}

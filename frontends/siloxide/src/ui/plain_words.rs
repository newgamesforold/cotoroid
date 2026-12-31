// SPDX-License-Identifier: GPL-3.0-or-later
//! The lines of the message log in the player's words. They come from `cotoroid_frontend` with the number of the tick, the
//! tags of those they are about and the dice written short; the Godot frontend and the tests use that text, so it is only
//! rewritten here, where it is shown. A line that has another form stays as it is.

use std::collections::BTreeMap;

use cotoroid_frontend::stepper::Stepper;

use super::hud::name_at;

/// What the tags and the other words for someone or something stand for.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Names(BTreeMap<String, String>);

impl Names {
    /// The names of all that are in the area, and of the quests.
    #[must_use]
    pub fn of(stepper: &Stepper) -> Self {
        let mut names = BTreeMap::new();
        for index in 0..stepper.entity_count() {
            let Some(name) = name_at(stepper, index) else {
                continue;
            };
            let tag = stepper
                .entity_descriptor(index)
                .and_then(|entity| entity.tag.as_deref());
            match tag {
                Some(tag) => _ = names.insert(tag.to_owned(), name),
                None if stepper.player_index() == Some(index) => {
                    names.insert("player".to_owned(), name);
                }
                None => _ = names.insert(format!("#{index}"), name),
            }
        }
        for quest in stepper.journal_text() {
            if let Some(name) = quest.name {
                names.insert(format!("quest {}", quest.tag), name);
            }
        }
        Self(names)
    }

    /// Who a word of the log means. The one the player made may have no name of their own.
    fn who(&self, word: &str) -> String {
        match self.0.get(word) {
            Some(name) => name.clone(),
            None if word == "player" => "your character".to_owned(),
            None => word.to_owned(),
        }
    }

    /// A line without the tick that it happened in, and with plain words.
    #[must_use]
    pub fn line(&self, line: &str) -> String {
        let rest = line
            .strip_prefix('t')
            .and_then(|rest| rest.split_once(' '))
            .filter(|(tick, _)| !tick.is_empty() && tick.bytes().all(|byte| byte.is_ascii_digit()))
            .map_or(line, |(_, rest)| rest);
        let said = self
            .attack(rest)
            .or_else(|| self.damage(rest))
            .or_else(|| self.death(rest))
            .or_else(|| self.journal(rest))
            .or_else(|| self.lock(rest))
            .unwrap_or_else(|| self.first_word(rest));
        // A sentence begins with a capital, whoever it begins with.
        match said.strip_prefix("your character") {
            Some(rest) => format!("Your character{rest}"),
            None => said,
        }
    }

    /// `A attacks B: d20 5+6 vs 18 -> HIT for 4`
    fn attack(&self, line: &str) -> Option<String> {
        let (attacker, rest) = line.split_once(" attacks ")?;
        let (target, rest) = rest.split_once(": d20 ")?;
        let (roll, rest) = rest.split_once('+')?;
        let (bonus, rest) = rest.split_once(" vs ")?;
        let (defence, outcome) = rest.split_once(" -> ")?;
        let (attacker, target) = (self.who(attacker), self.who(target));
        let what = if outcome == "MISS" {
            format!("{attacker} misses {target}.")
        } else if let Some(damage) = outcome.strip_prefix("HIT CRIT for ") {
            format!("{attacker} hits {target} for {damage}, a critical hit.")
        } else {
            let damage = outcome.strip_prefix("HIT for ")?;
            format!("{attacker} hits {target} for {damage}.")
        };
        let bonus = signed(bonus);
        Some(format!("{what} Rolled {roll} {bonus} against {defence}."))
    }

    /// `A takes 5 damage (40/83)`
    fn damage(&self, line: &str) -> Option<String> {
        let (who, rest) = line.split_once(" takes ")?;
        let (damage, rest) = rest.split_once(" damage (")?;
        let (left, of) = rest.strip_suffix(')')?.split_once('/')?;
        let who = self.who(who);
        Some(format!(
            "{who} takes {damage} damage. Vitality {left} of {of}."
        ))
    }

    fn death(&self, line: &str) -> Option<String> {
        let who = line.strip_suffix(" dies")?;
        Some(format!("{} dies.", self.who(who)))
    }

    /// `journal tag added: state 10`
    fn journal(&self, line: &str) -> Option<String> {
        let (tag, rest) = line.strip_prefix("journal ")?.split_once(' ')?;
        let (what, _) = rest.split_once(": state ")?;
        let quest = self.0.get(&format!("quest {tag}"));
        Some(match quest {
            Some(name) => format!("Journal {what}: {name}."),
            None => format!("Journal {what}."),
        })
    }

    /// `A tries B: security d20 9+4 vs DC 20 -> fails`
    fn lock(&self, line: &str) -> Option<String> {
        let (who, rest) = line.split_once(" tries ")?;
        let (target, rest) = rest.split_once(": ")?;
        let (how, outcome) = rest.split_once(" -> ")?;
        let (who, target) = (self.who(who), self.who(target));
        let how = how.strip_prefix("security d20 ").map_or_else(
            || how.replace("vs DC", "against"),
            |dice| format!("Security, rolled {}", dice.replace("vs DC", "against")),
        );
        Some(format!("{who} tries {target}: it {outcome}. {how}."))
    }

    /// Any other line that begins with someone.
    fn first_word(&self, line: &str) -> String {
        match line.split_once(' ') {
            Some((word, rest)) if self.0.contains_key(word) || word == "player" => {
                format!("{} {rest}", self.who(word))
            }
            _ => line.to_owned(),
        }
    }
}

/// A bonus with the word for what it does to the roll.
fn signed(bonus: &str) -> String {
    match bonus.strip_prefix('-') {
        Some(less) => format!("- {less}"),
        None => format!("+ {bonus}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let pairs = [("Guard01", "Guard"), ("quest k_one", "A quest")];
        Names(
            pairs
                .map(|(tag, name)| (tag.to_owned(), name.to_owned()))
                .into(),
        )
    }

    #[test]
    fn a_line_says_who_did_what_in_plain_words() {
        let names = names();
        for (from, to) in [
            (
                "t12 Guard01 attacks player: d20 2+1 vs 19 -> MISS",
                "Guard misses your character. Rolled 2 + 1 against 19.",
            ),
            (
                "t13 player attacks Guard01: d20 20+-1 vs 12 -> HIT CRIT for 9",
                "Your character hits Guard for 9, a critical hit. Rolled 20 - 1 against 12.",
            ),
            (
                "t14 Guard01 takes 5 damage (40/83)",
                "Guard takes 5 damage. Vitality 40 of 83.",
            ),
            ("t15 Guard01 dies", "Guard dies."),
            (
                "t16 journal k_one added: state 10",
                "Journal added: A quest.",
            ),
            ("t17 Guard01 reaches level 2", "Guard reaches level 2"),
            ("Something else", "Something else"),
        ] {
            assert_eq!(names.line(from), to);
        }
    }
}

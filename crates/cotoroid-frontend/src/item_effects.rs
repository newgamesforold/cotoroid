// SPDX-License-Identifier: GPL-3.0-or-later

//! What the properties of an item do, in few words: the number first, such as "+2 Strength", and properties that say the same of
//! different things in one line. The names of skills, feats and types of damage are those of the game.

use cotoroid_core::items::card::{ItemCard, PropertyKind, PropertyParts};

/// How a property differs from those of the item in use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Difference {
    /// It is the same, or there is nothing to compare it with.
    #[default]
    None,
    New,
    Lost,
    /// The other item has another value.
    Was(String),
}

/// Whether a change is for the better.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Turn {
    Better,
    #[default]
    Same,
    Worse,
}

/// A line about what an item does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effect {
    pub text: String,
    pub turn: Turn,
}

/// One property on its way to a line.
#[derive(Debug, Clone)]
struct Own<'a> {
    parts: &'a PropertyParts,
    difference: Difference,
    turn: Turn,
}

/// Whether the figures of the item tell this already: the defence of armour, and how well a weapon hits.
fn is_counted(card: &ItemCard, kind: PropertyKind) -> bool {
    use PropertyKind::*;
    if card.dice.is_some() {
        matches!(kind, Attack | AttackPenalty | Enhancement | DamagePenalty)
    } else if card.base_defence.is_some() {
        matches!(kind, Defence | DefencePenalty | DexterityCap)
    } else {
        matches!(kind, Attack | AttackPenalty | Defence | DefencePenalty)
    }
}

/// Everything that an item does.
#[must_use]
pub fn effects(card: &ItemCard) -> Vec<Effect> {
    lines(alone(card).collect())
}

/// The same without what stands beside it in the figures of the item.
#[must_use]
pub fn effects_beside_figures(card: &ItemCard) -> Vec<Effect> {
    let own = alone(card).filter(|own| !is_counted(card, own.parts.kind));
    lines(own.collect())
}

fn alone(card: &ItemCard) -> impl Iterator<Item = Own<'_>> {
    card.property_parts.iter().map(|parts| Own {
        parts,
        difference: Difference::None,
        turn: Turn::Same,
    })
}

/// What an item does beside one of its kind that is in use: what is new, what has another value, and what would be lost. Without
/// what stands in the figures.
#[must_use]
pub fn compared(card: &ItemCard, worn: &ItemCard) -> Vec<Effect> {
    let mut left: Vec<&PropertyParts> = worn.property_parts.iter().collect();
    let is_same = |one: &PropertyParts, other: &PropertyParts| {
        (one.kind, one.subtype, &one.words.name) == (other.kind, other.subtype, &other.words.name)
    };
    let mut all = Vec::new();
    // What is quite the same goes first, so that two of a kind are not taken for each other.
    let mut kept = vec![false; card.property_parts.len()];
    for (place, parts) in card.property_parts.iter().enumerate() {
        if let Some(at) = left.iter().position(|one| *one == parts) {
            left.remove(at);
            kept[place] = true;
        }
    }
    for (parts, is_kept) in card.property_parts.iter().zip(kept) {
        let good = direction(parts.kind);
        let like = left.iter().position(|one| is_same(one, parts));
        let (difference, turn) = if is_kept {
            (Difference::None, Turn::Same)
        } else if let Some(at) = like {
            let was = left.remove(at);
            (
                Difference::Was(short(was)),
                turn(good * (size(parts) - size(was))),
            )
        } else {
            (Difference::New, turn(good))
        };
        all.push(Own {
            parts,
            difference,
            turn,
        });
    }
    all.extend(left.into_iter().map(|parts| Own {
        parts,
        difference: Difference::Lost,
        turn: turn(-direction(parts.kind)),
    }));
    all.retain(|own| !is_counted(card, own.parts.kind));
    lines(all)
}

fn turn(by: f64) -> Turn {
    if by > 0.0 {
        Turn::Better
    } else if by < 0.0 {
        Turn::Worse
    } else {
        Turn::Same
    }
}

/// Whether it says who can use the item.
fn is_limit(kind: PropertyKind) -> bool {
    use PropertyKind::*;
    matches!(
        kind,
        NeedsFeat
            | NeedsAlignment
            | NeedsClass
            | NeedsRace
            | NeedsGender
            | NeedsPerson
            | NeedsAbility
    )
}

/// 1 if it is good to have, -1 if it is not, and 0 for what is neither.
fn direction(kind: PropertyKind) -> f64 {
    use PropertyKind::*;
    match kind {
        AbilityPenalty | DefencePenalty | AttackPenalty | DamagePenalty | SaveAgainstPenalty
        | SavePenalty | SkillPenalty => -1.0,
        Use | Trap | Other => 0.0,
        _ if is_limit(kind) => 0.0,
        _ => 1.0,
    }
}

/// How much it is, with dice as what they come to on average.
fn size(parts: &PropertyParts) -> f64 {
    let label = parts.words.value.as_deref().unwrap_or_default();
    let dice = label.split_once('d').and_then(|(count, sides)| {
        let (count, sides): (f64, f64) = (count.parse().ok()?, sides.parse().ok()?);
        Some(count * (sides + 1.0) / 2.0)
    });
    dice.or_else(|| label.trim_end_matches('%').parse().ok())
        .or(parts.amount.map(f64::from))
        .map_or(0.0, f64::abs)
}

/// Put what says the same of different things into one line, where the first of them stands. Who can use the item comes last.
fn lines(mut all: Vec<Own<'_>>) -> Vec<Effect> {
    all.sort_by_key(|own| is_limit(own.parts.kind));
    let mut groups: Vec<(Own<'_>, Vec<&str>)> = Vec::new();
    for own in all {
        let of = own.parts.words.of.as_deref();
        let like = groups.iter_mut().find(|(first, _)| {
            joins(own.parts.kind)
                && first.parts.kind == own.parts.kind
                && first.parts.words.value == own.parts.words.value
                && first.parts.words.name == own.parts.words.name
                && first.difference == own.difference
                && first.turn == own.turn
        });
        match (like, of) {
            (Some((_, things)), Some(of)) => {
                if !things.contains(&of) {
                    things.push(of);
                }
            }
            (_, of) => groups.push((own, of.into_iter().collect())),
        }
    }
    let line = |(own, things): (Own<'_>, Vec<&str>)| {
        let mut text = phrase(own.parts, &things);
        match own.difference {
            Difference::None => {}
            Difference::New => text += "  (new)",
            Difference::Lost => text += "  (lost)",
            Difference::Was(was) => text += &format!("  (was {was})"),
        }
        Effect {
            text,
            turn: own.turn,
        }
    };
    groups.into_iter().map(line).collect()
}

/// Whether several of a kind can share a line.
fn joins(kind: PropertyKind) -> bool {
    use PropertyKind::*;
    !matches!(kind, Other | NeedsAbility | OnHit | Use | Trap)
}

/// Words with commas between them and "and" before the last one.
fn listed(things: &[&str]) -> String {
    match things {
        [] => String::new(),
        [only] => (*only).to_owned(),
        // Names that have commas themselves.
        _ if things.iter().any(|thing| thing.contains(',')) => things.join("; "),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Its value as it stands before a name: a number, or dice.
fn short(parts: &PropertyParts) -> String {
    let label = parts.words.value.as_deref().unwrap_or_default();
    let is_dice = label
        .split_once('d')
        .is_some_and(|(count, sides)| count.parse::<u32>().is_ok() && sides.parse::<u32>().is_ok());
    match parts.amount {
        _ if is_dice || label.ends_with('%') => label.to_owned(),
        Some(amount) => amount.to_string(),
        None => label.trim_start_matches(['+', '-']).to_owned(),
    }
}

fn phrase(parts: &PropertyParts, things: &[&str]) -> String {
    use PropertyKind::*;
    let value = short(parts);
    let of = listed(things);
    let small = of.to_lowercase();
    let whom = against(parts, &small);
    match parts.kind {
        AbilityBonus | Skill => format!("+{value} {of}"),
        AbilityPenalty | SkillPenalty => format!("-{value} {of}"),
        Defence => format!("+{value} defence"),
        DefencePenalty => format!("-{value} defence"),
        DefenceAgainstAlignment | DefenceAgainstRace => format!("+{value} defence against {whom}"),
        Enhancement => format!("+{value} to hit and damage"),
        Attack => format!("+{value} to hit"),
        AttackPenalty => format!("-{value} to hit"),
        AttackAgainstAlignment | AttackAgainstRace => format!("+{value} to hit against {whom}"),
        Damage => format!("+{value} {small} damage"),
        DamagePenalty => format!("-{value} damage"),
        DamageAgainstAlignment | DamageAgainstRace => format!("+{value} damage against {whom}"),
        DamageOnCritical => format!("+{value} damage on a critical hit"),
        DamageImmunity if value == "100%" => format!("Immune to {small} damage"),
        DamageImmunity => format!("{value} less {small} damage"),
        DamageResistance => format!("Resists {value} {small} damage"),
        Immunity => format!("Immune to {small}"),
        ForceResistance => format!("Resists Force powers, strength {value}"),
        SaveAgainst => format!("+{value} to saves against {small}"),
        SaveAgainstPenalty => format!("-{value} to saves against {small}"),
        // The first row stands for all three.
        Save if parts.subtype == 0 => format!("+{value} to all saves"),
        SavePenalty if parts.subtype == 0 => format!("-{value} to all saves"),
        Save => format!("+{value} to {of} saves"),
        SavePenalty => format!("-{value} to {of} saves"),
        BlasterDeflection => format!("+{value} to deflect blaster bolts"),
        Regeneration => format!("Regenerates {value} vitality"),
        ForceRegeneration => format!("Regenerates {value} Force"),
        Keen => "Critical hits more often".to_owned(),
        OnHit if value.is_empty() => format!("On a hit: {small}"),
        OnHit => format!("On a hit: {small} (DC {value})"),
        Feat if things.len() > 1 => format!("Feats: {}", things.join(", ")),
        Feat => format!("Feat: {of}"),
        NeedsFeat => format!("Needs {of}"),
        NeedsAbility => format!("Needs {of} {value}"),
        NeedsAlignment | NeedsRace => format!("Only for {whom}"),
        NeedsClass | NeedsPerson | NeedsGender if !of.is_empty() => {
            format!("Only for: {}", things.join(", "))
        }
        DexterityCap => format!("+{value} to the Dexterity cap"),
        Use if !of.is_empty() => match &parts.words.value {
            Some(often) => format!("{of} ({})", often.to_lowercase()),
            None => of,
        },
        Trap if !of.is_empty() => of,
        NeedsClass | NeedsPerson | NeedsGender | Use | Trap | Other => parts.words.line(),
    }
}

/// Whom a property is against or for. Only the kinds that the games use have words of their own.
fn against(parts: &PropertyParts, named: &str) -> String {
    use PropertyKind::*;
    let is_race = matches!(
        parts.kind,
        DefenceAgainstRace | AttackAgainstRace | DamageAgainstRace | NeedsRace
    );
    let own = match (is_race, named) {
        (true, "droid") => "droids",
        (true, "human") => "humans",
        (false, "light side") => "the light side",
        (false, "dark side") => "the dark side",
        _ => named,
    };
    own.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_core::items::propnames::PropertyWords;

    fn part(kind: PropertyKind, subtype: i32, of: &str, amount: i32, value: &str) -> PropertyParts {
        let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        PropertyParts {
            kind,
            subtype,
            amount: Some(amount),
            words: PropertyWords {
                name: format!("{kind:?}"),
                of: text(of),
                value: text(value),
            },
        }
    }

    fn card(parts: Vec<PropertyParts>) -> ItemCard {
        ItemCard {
            property_parts: parts,
            ..ItemCard::default()
        }
    }

    fn texts(all: &[Effect]) -> Vec<&str> {
        all.iter().map(|effect| &*effect.text).collect()
    }

    #[test]
    fn what_says_the_same_of_different_things_shares_a_line() {
        use PropertyKind::*;
        let all = effects(&card(vec![
            part(DamageResistance, 5, "Cold", 10, "Resist 10/-"),
            part(AbilityPenalty, 1, "Dexterity", 1, "-1"),
            part(DamageResistance, 8, "Fire", 10, "Resist 10/-"),
            part(DamageResistance, 10, "Sonic", 5, "Resist 5/-"),
            part(Immunity, 3, "Poison", 0, ""),
            part(Immunity, 7, "Paralysis", 0, ""),
        ]));
        assert_eq!(
            texts(&all),
            [
                "Resists 10 cold and fire damage",
                "-1 Dexterity",
                "Resists 5 sonic damage",
                "Immune to poison and paralysis",
            ]
        );
    }

    #[test]
    fn each_kind_says_what_it_does() {
        use PropertyKind::*;
        let all = effects(&card(vec![
            part(Damage, 8, "Fire", 7, "1d6"),
            part(DamageAgainstRace, 5, "Droid", 10, "2d6"),
            part(DamageImmunity, 12, "Energy", 25, "25%"),
            part(DamageImmunity, 8, "Fire", 100, "100%"),
            part(Save, 0, "All", 2, "2"),
            part(Save, 2, "Reflex", 1, "1"),
            part(OnHit, 1, "Stun", 14, "Bonus 14"),
            part(NeedsRace, 6, "Human", 0, ""),
            part(NeedsAbility, 2, "Constitution", 14, ">=14"),
            part(Other, 0, "Frag Mine, Minor", 0, ""),
        ]));
        assert_eq!(
            texts(&all),
            [
                "+1d6 fire damage",
                "+2d6 damage against droids",
                "25% less energy damage",
                "Immune to fire damage",
                "+2 to all saves",
                "+1 to Reflex saves",
                "On a hit: stun (DC 14)",
                "Other: Frag Mine, Minor",
                "Only for humans",
                "Needs Constitution 14",
            ]
        );
    }

    #[test]
    fn what_is_in_use_tells_what_is_new_changed_and_lost() {
        use PropertyKind::*;
        let new = card(vec![
            part(AbilityBonus, 0, "Strength", 3, "+3"),
            part(AttackPenalty, 0, "", 2, "-2"),
            part(SkillPenalty, 3, "Awareness", 1, "-1"),
            part(Keen, 0, "", 0, ""),
            part(Damage, 8, "Fire", 7, "1d6"),
            part(Skill, 1, "Demolitions", 2, "+2"),
        ]);
        let worn = card(vec![
            part(AbilityBonus, 0, "Strength", 1, "+1"),
            part(SkillPenalty, 3, "Awareness", 4, "-4"),
            part(Damage, 8, "Fire", 5, "5"),
            part(Skill, 1, "Demolitions", 2, "+2"),
            part(NeedsFeat, 4, "Heavy armour", 0, ""),
        ]);
        let all = compared(&new, &worn);
        let all: Vec<_> = all.iter().map(|one| (&*one.text, one.turn)).collect();
        assert_eq!(
            all,
            [
                ("+3 Strength  (was 1)", Turn::Better),
                ("-1 Awareness  (was 4)", Turn::Better),
                ("Critical hits more often  (new)", Turn::Better),
                ("+1d6 fire damage  (was 5)", Turn::Worse),
                ("+2 Demolitions", Turn::Same),
                ("Needs Heavy armour  (lost)", Turn::Same),
            ]
        );
    }

    #[test]
    fn figures_are_not_told_twice() {
        use PropertyKind::*;
        let parts = vec![part(Defence, 0, "", 2, "2"), part(Attack, 0, "", 1, "1")];
        let armour = ItemCard {
            base_defence: Some(6),
            ..card(parts.clone())
        };
        assert_eq!(texts(&effects_beside_figures(&armour)), ["+1 to hit"]);
        let weapon = ItemCard {
            dice: Some((1, 8)),
            ..card(parts)
        };
        assert_eq!(texts(&effects_beside_figures(&weapon)), ["+2 defence"]);
        assert_eq!(texts(&effects(&weapon)), ["+2 defence", "+1 to hit"]);
    }
}

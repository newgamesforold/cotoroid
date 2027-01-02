// SPDX-License-Identifier: GPL-3.0-or-later
//! What leads to what among the feats and the Force powers, for screens that draw it. The tables name what each of them
//! needs; this puts them into families, each with its first one at the left and what it leads to beside it.

use cotoroid_core::alignment::PowerSide;
use cotoroid_rules::{ClassId, FeatId, RulesTables, SpellId};

/// A feat or a power, and what the tables say it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Growth {
    pub row: i32,
    /// The ones that have to be there before it. Any one of them is enough if `is_any`.
    pub needs: Vec<i32>,
    pub is_any: bool,
    /// The character level from which it can be had.
    pub level: Option<i64>,
    /// The side of a power. A feat has none.
    pub side: PowerSide,
}

/// Where one of a family is: which line of it, and how many come before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Its place in the list that the families were made of.
    pub at: usize,
    pub line: usize,
    pub tier: usize,
    /// The place in the family of the one that leads to it.
    pub from: Option<usize>,
}

/// Those that lead to each other. The first one is the one that needs none of the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Family {
    pub placed: Vec<Placed>,
    pub lines: usize,
    pub tiers: usize,
}

fn number(row: u32) -> i32 {
    i32::try_from(row).unwrap_or(-1)
}

/// The feats that someone of a class can choose at some level, and the `known` ones: those that they have or are offered. What
/// has no picture is no feat for a player: the game keeps its own notes among them.
#[must_use]
pub fn feats(rules: &RulesTables, class: i32, known: &[i32]) -> Vec<Growth> {
    let Ok(class) = u32::try_from(class).map(ClassId) else {
        return Vec::new();
    };
    let all = rules.feats.iter().filter(|feat| {
        let has_picture = feat.icon.as_deref().is_some_and(|icon| !icon.is_empty());
        let can_choose = [false, true]
            .into_iter()
            .any(|bonus| rules.feat_selectable(class, feat.id, bonus));
        feat.label.is_some() && has_picture && (can_choose || known.contains(&number(feat.id.0)))
    });
    let rows = |feats: &[FeatId]| feats.iter().map(|feat| number(feat.0)).collect::<Vec<_>>();
    all.map(|feat| {
        let all_of: Vec<FeatId> = [feat.prereq_feat1, feat.prereq_feat2]
            .into_iter()
            .flatten()
            .collect();
        let is_any = all_of.is_empty() && !feat.or_required_feats.is_empty();
        Growth {
            row: number(feat.id.0),
            needs: rows(if is_any {
                &feat.or_required_feats
            } else {
                &all_of
            }),
            is_any,
            level: feat
                .min_char_level
                .map(i64::from)
                .filter(|level| *level > 1),
            side: PowerSide::Neutral,
        }
    })
    .collect()
}

/// The Force powers that someone of a class can learn at some level, and the `known` ones: those that they have or are offered.
#[must_use]
pub fn powers(rules: &RulesTables, class: i32, known: &[i32], is_player: bool) -> Vec<Growth> {
    /// No level is as high as what the tables give a power that the class never learns. Others have a negative one.
    const LEVELS: std::ops::Range<i64> = 0..90;
    let Ok(class) = u32::try_from(class).map(ClassId) else {
        return Vec::new();
    };
    let all = rules.spells.iter().filter(|spell| {
        let row = number(spell.id.0);
        let level = rules.power_level(class, spell.id);
        known.contains(&row)
            || rules.is_force_power_user_type(spell.user_type)
                && spell.label.is_some()
                && level.is_some_and(|level| LEVELS.contains(&level))
                && (is_player || !rules.is_conversation_power(spell.id))
    });
    all.map(|spell| {
        let side = spell.extra.get("goodevil").and_then(|cell| cell.as_deref());
        Growth {
            row: number(spell.id.0),
            needs: rules.power_needs(SpellId(spell.id.0)),
            is_any: false,
            level: rules
                .power_level(class, spell.id)
                .filter(|level| *level > 1),
            side: PowerSide::from_cell(side),
        }
    })
    .collect()
}

/// Put them into families. Each goes behind the one it needs that comes latest itself. The first that one leads to is in the
/// same line, and every other one in a line of its own below.
#[must_use]
pub fn families(all: &[Growth]) -> Vec<Family> {
    let place = |row: i32| all.iter().position(|one| one.row == row);
    // How many come before each. A circle in the tables ends where it closes.
    fn tier(all: &[Growth], at: usize, trail: &mut Vec<usize>) -> usize {
        if trail.contains(&at) {
            return 0;
        }
        trail.push(at);
        let needs = all[at].needs.iter();
        let before = needs.filter_map(|need| all.iter().position(|one| one.row == *need));
        let most = before.map(|one| tier(all, one, trail) + 1).max();
        trail.pop();
        most.unwrap_or(0)
    }
    let tiers: Vec<usize> = (0..all.len())
        .map(|at| tier(all, at, &mut Vec::new()))
        .collect();
    let parent = |at: usize| {
        let needs = all[at].needs.iter().filter_map(|need| place(*need));
        let before = needs.filter(|need| tiers[*need] < tiers[at]);
        // The first of several that come equally late.
        before.reduce(|best, one| if tiers[one] > tiers[best] { one } else { best })
    };
    let parents: Vec<Option<usize>> = (0..all.len()).map(parent).collect();
    fn put(
        family: &mut Family,
        parents: &[Option<usize>],
        at: usize,
        from: Option<usize>,
        line: usize,
        tier: usize,
    ) {
        let own = family.placed.len();
        family.placed.push(Placed {
            at,
            line,
            tier,
            from,
        });
        family.lines = family.lines.max(line + 1);
        family.tiers = family.tiers.max(tier + 1);
        let children = (0..parents.len()).filter(|one| parents[*one] == Some(at));
        for (nth, child) in children.enumerate() {
            let line = if nth == 0 { line } else { family.lines };
            put(family, parents, child, Some(own), line, tier + 1);
        }
    }
    let first = (0..all.len()).filter(|at| parents[*at].is_none());
    first
        .map(|at| {
            let mut family = Family::default();
            put(&mut family, &parents, at, None, 0, 0);
            family
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn growth(row: i32, needs: &[i32]) -> Growth {
        Growth {
            row,
            needs: needs.to_vec(),
            is_any: false,
            level: None,
            side: PowerSide::Neutral,
        }
    }

    #[test]
    fn what_leads_to_each_other_is_in_one_line() {
        // The third names both that come before it.
        let all = [
            growth(3, &[1, 2]),
            growth(1, &[]),
            growth(2, &[1]),
            growth(9, &[]),
        ];
        let families = families(&all);
        assert_eq!(families.len(), 2);
        let first = &families[0];
        assert_eq!((first.lines, first.tiers), (1, 3));
        let order: Vec<_> = first.placed.iter().map(|one| all[one.at].row).collect();
        assert_eq!(order, [1, 2, 3]);
        assert_eq!(first.placed[2].from, Some(1));
    }

    #[test]
    fn what_leads_to_several_has_a_line_for_each() {
        let all = [
            growth(1, &[]),
            growth(2, &[1]),
            growth(3, &[2]),
            growth(4, &[1]),
        ];
        let families = families(&all);
        let lines: Vec<_> = families[0].placed.iter().map(|one| one.line).collect();
        assert_eq!(lines, [0, 0, 0, 1]);
        assert_eq!(families[0].placed[3].from, Some(0));
    }

    #[test]
    fn a_circle_and_a_need_that_is_not_there_do_no_harm() {
        let all = [growth(1, &[2]), growth(2, &[1]), growth(3, &[77])];
        let families = families(&all);
        let count: usize = families.iter().map(|family| family.placed.len()).sum();
        assert!(count >= 1);
        assert!(
            families
                .iter()
                .any(|family| all[family.placed[0].at].row == 3)
        );
    }
}

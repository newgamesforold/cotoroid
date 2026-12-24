// SPDX-License-Identifier: GPL-3.0-or-later

//! The level-up grants that depend on the game's class set (`specs/creature.md`
//! section 11): milestone Force powers
//! by class level, the base Jedi classes' form grants at total Force-user
//! levels, and the feats that read total Force-user levels instead of one
//! class's. The numbers are [`GameTraits`] data (KotOR I has none); nothing
//! here names a row.

use cotoroid_resources::{GameId, GameTraits};
use cotoroid_rules::{ClassId, ClassLevel, FeatId, RulesTables};

/// The traits the rules tables were loaded for; KotOR I's for tables built
/// without a game.
#[must_use]
pub(crate) fn traits_of(rules: &RulesTables) -> &'static GameTraits {
    rules.game_traits().unwrap_or_else(|| GameId::K1.traits())
}

fn class_row(class: ClassId) -> i32 {
    i32::try_from(class.0).unwrap_or(i32::MAX)
}

/// The sum of the levels in the game's Force-user classes.
#[must_use]
pub(crate) fn force_user_levels(traits: &GameTraits, levels: &[ClassLevel]) -> i32 {
    levels
        .iter()
        .filter(|e| traits.force_user_classes.contains(&class_row(e.class)))
        .fold(0i32, |sum, e| {
            sum.saturating_add(i32::try_from(e.levels).unwrap_or(i32::MAX))
        })
}

/// The feats a level in `class` grants, given the ones
/// its class level grants (`by_class_level`, `feat.2da` `<code>_granted`)
/// and the classes held after the level. The feats of the game's
/// Force-user-level range are granted when their granted level equals the
/// total Force-user levels (in a Force-user class only) instead of the class
/// level. Ascending, without repeats.
#[must_use]
pub(crate) fn granted_feats(
    rules: &RulesTables,
    traits: &GameTraits,
    class: ClassId,
    by_class_level: &[FeatId],
    after: &[ClassLevel],
) -> Vec<i32> {
    let mut out: Vec<i32> = by_class_level
        .iter()
        .map(|f| i32::try_from(f.0).unwrap_or(i32::MAX))
        .collect();
    if let Some((first, last)) = traits.force_user_level_feats {
        out.retain(|f| !(first..=last).contains(f));
        if traits.force_user_classes.contains(&class_row(class)) {
            let total = force_user_levels(traits, after);
            for feat in first..=last {
                let id = FeatId(u32::try_from(feat).unwrap_or(u32::MAX));
                if rules.feat_granted_level(class, id) == Some(total) {
                    out.push(feat);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The Force powers a level in `class` grants outright,
/// not counting `known` ones: on a level of a spellcaster class, every class
/// held that has a milestone at its class level, and the forms of the base
/// classes at the total Force-user level. Ascending order of discovery, no
/// repeats; they cost no pick.
#[must_use]
pub(crate) fn milestone_powers(
    rules: &RulesTables,
    traits: &GameTraits,
    class: ClassId,
    after: &[ClassLevel],
    known: &[i32],
) -> Vec<i32> {
    if !rules.class(class).is_ok_and(|c| c.spellcaster) {
        return Vec::new();
    }
    let mut out: Vec<i32> = Vec::new();
    let mut add = |spell: i32| {
        if !known.contains(&spell) && !out.contains(&spell) {
            out.push(spell);
        }
    };
    for held in after {
        let row = class_row(held.class);
        let level = i32::try_from(held.levels).unwrap_or(i32::MAX);
        for g in traits.class_power_grants {
            if g.class == row && g.class_level == level {
                add(g.spell);
            }
        }
    }
    let has_form_class = after
        .iter()
        .any(|e| e.levels > 0 && traits.form_grant_classes.contains(&class_row(e.class)));
    if has_form_class {
        let total = force_user_levels(traits, after);
        for (level, spell) in traits.form_grants {
            if *level == total {
                add(*spell);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_resources::ClassPowerGrant;
    use cotoroid_rules::testing::synthetic_source;

    const ALPHA: ClassId = ClassId(0);
    const BETA: ClassId = ClassId(1);

    fn rules() -> RulesTables {
        RulesTables::load(&synthetic_source()).expect("synthetic tables")
    }

    /// Synthetic rows stand in for the game's: beta (spellcaster) and alpha
    /// are the Force-user classes, feat 4 is the Force-user-level feat, a
    /// milestone power at beta level 2, forms at total level 3.
    fn traits() -> &'static GameTraits {
        let mut t = GameId::K2.traits().clone();
        t.force_user_classes = &[0, 1];
        t.force_user_level_feats = Some((4, 4));
        t.class_power_grants = &[
            ClassPowerGrant {
                class: 1,
                class_level: 2,
                spell: 70,
            },
            ClassPowerGrant {
                class: 1,
                class_level: 4,
                spell: 71,
            },
        ];
        t.form_grant_classes = &[0];
        t.form_grants = &[(3, 80), (4, 81)];
        Box::leak(Box::new(t))
    }

    fn cl(class: ClassId, levels: u32) -> ClassLevel {
        ClassLevel::new(class, levels)
    }

    /// A milestone is granted when its class reaches the level, in
    /// a spellcaster class only, and never twice.
    #[test]
    fn a_milestone_power_is_granted_at_its_class_level() {
        let (r, t) = (rules(), traits());
        let at = |class: ClassId, after: &[ClassLevel], known: &[i32]| {
            milestone_powers(&r, t, class, after, known)
        };
        assert_eq!(at(BETA, &[cl(BETA, 1)], &[]), Vec::<i32>::new());
        assert_eq!(at(BETA, &[cl(BETA, 2)], &[]), [70]);
        assert_eq!(at(BETA, &[cl(BETA, 3)], &[]), Vec::<i32>::new());
        assert_eq!(at(BETA, &[cl(BETA, 4)], &[]), [71]);
        assert_eq!(at(BETA, &[cl(BETA, 2)], &[70]), Vec::<i32>::new(), "known");
        // The class held counts, not only the one levelled.
        assert_eq!(
            at(ALPHA, &[cl(BETA, 2), cl(ALPHA, 1)], &[]),
            Vec::<i32>::new()
        );
    }

    /// The forms come at the total Force-user level, when a form
    /// class is held.
    #[test]
    fn the_forms_come_at_the_total_force_user_level() {
        let (r, t) = (rules(), traits());
        // Alpha is the form class; beta's levels count in the total.
        let held = [cl(ALPHA, 1), cl(BETA, 1)];
        assert!(
            milestone_powers(&r, t, BETA, &held, &[]).is_empty(),
            "total 2"
        );
        let held = [cl(ALPHA, 1), cl(BETA, 2)];
        assert!(!milestone_powers(&r, t, BETA, &held, &[]).contains(&81));
        assert!(milestone_powers(&r, t, BETA, &held, &[]).contains(&80));
        let held = [cl(ALPHA, 1), cl(BETA, 3)];
        assert!(milestone_powers(&r, t, BETA, &held, &[]).contains(&81));
        // No form class held: none.
        let held = [cl(BETA, 3)];
        assert!(!milestone_powers(&r, t, BETA, &held, &[]).contains(&80));
        // Alpha is not a spellcaster: its level grants nothing.
        let held = [cl(ALPHA, 3)];
        assert!(milestone_powers(&r, t, ALPHA, &held, &[]).is_empty());
    }

    /// A Force-user-level feat compares its granted level with the
    /// total of the Force-user levels, not the class level; other feats keep
    /// the class level.
    #[test]
    fn the_unarmed_specialist_feats_read_total_force_user_levels() {
        let (r, t) = (rules(), traits());
        let feat4 = FeatId(4);
        // Beta grants feat 4 at beta level 2 (the table), alpha at 3.
        let by_class = [feat4];
        // Beta level 2 with alpha 1: class level matches, total (3) does not.
        let after = [cl(ALPHA, 1), cl(BETA, 2)];
        assert!(granted_feats(&r, t, BETA, &by_class, &after).is_empty());
        // Beta level 2 alone: total 2 equals the granted level.
        let after = [cl(BETA, 2)];
        assert_eq!(granted_feats(&r, t, BETA, &by_class, &after), [4]);
        // Alpha at level 2 with beta 1: alpha's granted level 3 is met by the
        // total although the class level is 2.
        let after = [cl(ALPHA, 2), cl(BETA, 1)];
        assert_eq!(granted_feats(&r, t, ALPHA, &[], &after), [4]);
        // Other feats keep the class level.
        assert_eq!(
            granted_feats(&r, t, ALPHA, &[FeatId(3)], &[cl(ALPHA, 1)]),
            [3]
        );
    }

    /// KotOR I has no schedule: the class level decides, nothing is granted.
    #[test]
    fn kotor_one_grants_by_class_level_only() {
        let r = rules();
        let t = GameId::K1.traits();
        let after = [cl(ALPHA, 1), cl(BETA, 2)];
        assert_eq!(granted_feats(&r, t, BETA, &[FeatId(4)], &after), [4]);
        assert!(milestone_powers(&r, t, BETA, &after, &[]).is_empty());
        assert_eq!(force_user_levels(t, &after), 0);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Cotoroid's **level-up advice** (ADR-0026 amendment 26): better pick orders
//! than the tables' recommendation columns, drawn from the community's
//! walkthroughs and play guides.
//!
//! The advice names feats, skills and Force powers by their script
//! constants (`FEAT_*`, `SKILL_*`, `FORCE_POWER_*`), which the tables carry
//! in their `constant` (feat, skills) and `label` (spells) columns, and
//! classes by their `featstable` code. It is advice, not rules: a listed
//! pick is still checked like any other, and a table whose names do not
//! match (a synthetic one, a droid class) keeps the recommendation columns.
//!
//! Feats: the listed feat that comes first and may be picked; when none
//! may, the columns' order picks among the rest, so a pick is never left
//! unspent while a legal feat remains. Skills: each skill
//! up to its cap in the listed order before the next. Powers: the listed
//! power that comes first and is learnable, then the columns' order.

use std::collections::BTreeMap;

use crate::calc::FeatSlots;
use crate::ids::{ClassId, FeatId, SkillId, SpellId};
use crate::levelup::{BuildStats, Held, PickState};
use crate::load::RulesTables;

/// One class's advice: its `featstable` code, its feats in pick order and
/// its skills in fill order (for the creatures that are not the player).
struct ClassAdvice {
    code: &'static str,
    feats: &'static [&'static str],
    skills: &'static [&'static str],
}

const POWER_ATTACK_LINE: [&str; 3] = [
    "FEAT_POWER_ATTACK",
    "FEAT_IMPROVED_POWER_ATTACK",
    "FEAT_MASTER_POWER_ATTACK",
];

const SOLDIER_FEATS: &[&str] = &[
    "FEAT_TWO_WEAPON_FIGHTING",
    "FEAT_TOUGHNESS",
    "FEAT_RAPID_SHOT",
    "FEAT_GREAT_FORTITUDE",
    "FEAT_IMPROVED_TOUGHNESS",
    "FEAT_TWO_WEAPON_ADVANCED",
    "FEAT_IMPROVED_RAPID_SHOT",
    "FEAT_IRON_WILL",
    "FEAT_WEAPON_FOCUS_BLASTER",
    "FEAT_CRITICAL_STRIKE",
    "FEAT_MASTER_TOUGHNESS",
    "FEAT_TWO_WEAPON_MASTERY",
    "FEAT_LIGHTNING_REFLEXES",
    "FEAT_MULTI_SHOT",
    "FEAT_WEAPON_SPECIALIZATION_BLASTER",
    POWER_ATTACK_LINE[0],
    "FEAT_IMPROVED_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[1],
    "FEAT_MASTER_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[2],
    "FEAT_WEAPON_FOCUS_MELEE_WEAPONS",
    "FEAT_WEAPON_SPECIALIZATION_MELEE_WEAPONS",
    "FEAT_FLURRY",
    "FEAT_IMPROVED_FLURRY",
    "FEAT_WHIRLWIND_ATTACK",
    "FEAT_SNIPER_SHOT",
    "FEAT_IMPROVED_SNIPER_SHOT",
    "FEAT_MASTER_SNIPER_SHOT",
    "FEAT_POWER_BLAST",
    "FEAT_IMPROVED_POWER_BLAST",
    "FEAT_MASTER_POWER_BLAST",
    "FEAT_WEAPON_FOCUS_BLASTER_RIFLE",
    "FEAT_WEAPON_SPECIALIZATION_BLASTER_RIFLE",
    "FEAT_WEAPON_FOCUS_HEAVY_WEAPONS",
    "FEAT_WEAPON_SPECIALIZATION_HEAVY_WEAPONS",
    "FEAT_DUELING",
    "FEAT_ADVANCED_DUELING",
    "FEAT_MASTER_DUELING",
];

const SCOUT_FEATS: &[&str] = &[
    "FEAT_IMPLANT_LEVEL_1",
    "FEAT_TOUGHNESS",
    "FEAT_TWO_WEAPON_FIGHTING",
    "FEAT_IMPLANT_LEVEL_2",
    "FEAT_GREAT_FORTITUDE",
    "FEAT_IMPROVED_TOUGHNESS",
    "FEAT_TWO_WEAPON_ADVANCED",
    "FEAT_FLURRY",
    "FEAT_IRON_WILL",
    "FEAT_IMPLANT_LEVEL_3",
    "FEAT_CRITICAL_STRIKE",
    "FEAT_MASTER_TOUGHNESS",
    "FEAT_TWO_WEAPON_MASTERY",
    "FEAT_LIGHTNING_REFLEXES",
    "FEAT_IMPROVED_FLURRY",
    POWER_ATTACK_LINE[0],
    "FEAT_IMPROVED_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[1],
    "FEAT_WHIRLWIND_ATTACK",
    "FEAT_MASTER_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[2],
    "FEAT_WEAPON_FOCUS_MELEE_WEAPONS",
    "FEAT_WEAPON_SPECIALIZATION_MELEE_WEAPONS",
    "FEAT_RAPID_SHOT",
    "FEAT_IMPROVED_RAPID_SHOT",
    "FEAT_MULTI_SHOT",
    "FEAT_WEAPON_FOCUS_BLASTER",
    "FEAT_WEAPON_SPECIALIZATION_BLASTER",
    "FEAT_DUELING",
    "FEAT_ADVANCED_DUELING",
    "FEAT_MASTER_DUELING",
    "FEAT_SNIPER_SHOT",
    "FEAT_IMPROVED_SNIPER_SHOT",
    "FEAT_MASTER_SNIPER_SHOT",
    "FEAT_POWER_BLAST",
    "FEAT_IMPROVED_POWER_BLAST",
    "FEAT_MASTER_POWER_BLAST",
];

const GUARDIAN_FEATS: &[&str] = &[
    "FEAT_TWO_WEAPON_FIGHTING",
    "FEAT_TOUGHNESS",
    "FEAT_WEAPON_FOCUS_LIGHTSABER",
    "FEAT_WEAPON_SPECIALIZATION_LIGHTSABER",
    "FEAT_GREAT_FORTITUDE",
    "FEAT_TWO_WEAPON_ADVANCED",
    "FEAT_IMPROVED_TOUGHNESS",
    "FEAT_CRITICAL_STRIKE",
    "FEAT_IRON_WILL",
    "FEAT_ADVANCED_JEDI_DEFENSE",
    "FEAT_TWO_WEAPON_MASTERY",
    "FEAT_MASTER_TOUGHNESS",
    "FEAT_IMPROVED_CRITICAL_STRIKE",
    "FEAT_LIGHTNING_REFLEXES",
    "FEAT_IMPLANT_LEVEL_1",
    "FEAT_IMPLANT_LEVEL_2",
    "FEAT_IMPLANT_LEVEL_3",
    "FEAT_MASTER_JEDI_DEFENSE",
    "FEAT_MASTER_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[0],
    POWER_ATTACK_LINE[1],
    POWER_ATTACK_LINE[2],
    "FEAT_FLURRY",
    "FEAT_IMPROVED_FLURRY",
    "FEAT_WHIRLWIND_ATTACK",
];

const CONSULAR_FEATS: &[&str] = &[
    "FEAT_TOUGHNESS",
    "FEAT_GREAT_FORTITUDE",
    "FEAT_TWO_WEAPON_FIGHTING",
    "FEAT_WEAPON_FOCUS_LIGHTSABER",
    "FEAT_IMPROVED_TOUGHNESS",
    "FEAT_IRON_WILL",
    "FEAT_IMPLANT_LEVEL_1",
    "FEAT_ADVANCED_JEDI_DEFENSE",
    "FEAT_LIGHTNING_REFLEXES",
    "FEAT_MASTER_TOUGHNESS",
    "FEAT_TWO_WEAPON_ADVANCED",
    "FEAT_IMPLANT_LEVEL_2",
    "FEAT_CRITICAL_STRIKE",
    "FEAT_IMPROVED_CRITICAL_STRIKE",
    "FEAT_MASTER_JEDI_DEFENSE",
    "FEAT_IMPLANT_LEVEL_3",
    "FEAT_TWO_WEAPON_MASTERY",
    "FEAT_MASTER_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[0],
    POWER_ATTACK_LINE[1],
    POWER_ATTACK_LINE[2],
    "FEAT_FLURRY",
    "FEAT_IMPROVED_FLURRY",
];

const SENTINEL_FEATS: &[&str] = &[
    "FEAT_TWO_WEAPON_FIGHTING",
    "FEAT_TOUGHNESS",
    "FEAT_WEAPON_FOCUS_LIGHTSABER",
    "FEAT_GREAT_FORTITUDE",
    "FEAT_TWO_WEAPON_ADVANCED",
    "FEAT_IMPROVED_TOUGHNESS",
    "FEAT_ADVANCED_JEDI_DEFENSE",
    "FEAT_IRON_WILL",
    "FEAT_CRITICAL_STRIKE",
    "FEAT_TWO_WEAPON_MASTERY",
    "FEAT_MASTER_TOUGHNESS",
    "FEAT_LIGHTNING_REFLEXES",
    "FEAT_IMPROVED_CRITICAL_STRIKE",
    "FEAT_MASTER_JEDI_DEFENSE",
    "FEAT_IMPLANT_LEVEL_1",
    "FEAT_IMPLANT_LEVEL_2",
    "FEAT_IMPLANT_LEVEL_3",
    "FEAT_MASTER_CRITICAL_STRIKE",
    POWER_ATTACK_LINE[0],
    POWER_ATTACK_LINE[1],
    POWER_ATTACK_LINE[2],
    "FEAT_FLURRY",
    "FEAT_IMPROVED_FLURRY",
];

/// The six advised classes. The Scoundrel shares the Scout's feats; its
/// own class feats (Scoundrel's Luck, Sneak Attack) are granted, not picked.
const CLASSES: [ClassAdvice; 6] = [
    ClassAdvice {
        code: "sol",
        feats: SOLDIER_FEATS,
        skills: &[
            "SKILL_TREAT_INJURY",
            "SKILL_REPAIR",
            "SKILL_DEMOLITIONS",
            "SKILL_AWARENESS",
            "SKILL_COMPUTER_USE",
            "SKILL_SECURITY",
            "SKILL_STEALTH",
            "SKILL_PERSUADE",
        ],
    },
    ClassAdvice {
        code: "sct",
        feats: SCOUT_FEATS,
        skills: &[
            "SKILL_REPAIR",
            "SKILL_COMPUTER_USE",
            "SKILL_TREAT_INJURY",
            "SKILL_AWARENESS",
            "SKILL_DEMOLITIONS",
            "SKILL_SECURITY",
            "SKILL_STEALTH",
            "SKILL_PERSUADE",
        ],
    },
    ClassAdvice {
        code: "scd",
        feats: SCOUT_FEATS,
        skills: &[
            "SKILL_SECURITY",
            "SKILL_STEALTH",
            "SKILL_COMPUTER_USE",
            "SKILL_DEMOLITIONS",
            "SKILL_AWARENESS",
            "SKILL_TREAT_INJURY",
            "SKILL_REPAIR",
            "SKILL_PERSUADE",
        ],
    },
    ClassAdvice {
        code: "jgd",
        feats: GUARDIAN_FEATS,
        skills: &[
            "SKILL_TREAT_INJURY",
            "SKILL_REPAIR",
            "SKILL_AWARENESS",
            "SKILL_COMPUTER_USE",
            "SKILL_DEMOLITIONS",
            "SKILL_SECURITY",
            "SKILL_STEALTH",
            "SKILL_PERSUADE",
        ],
    },
    ClassAdvice {
        code: "jcn",
        feats: CONSULAR_FEATS,
        skills: &[
            "SKILL_TREAT_INJURY",
            "SKILL_REPAIR",
            "SKILL_COMPUTER_USE",
            "SKILL_AWARENESS",
            "SKILL_DEMOLITIONS",
            "SKILL_SECURITY",
            "SKILL_STEALTH",
            "SKILL_PERSUADE",
        ],
    },
    ClassAdvice {
        code: "jsn",
        feats: SENTINEL_FEATS,
        skills: &[
            "SKILL_AWARENESS",
            "SKILL_TREAT_INJURY",
            "SKILL_REPAIR",
            "SKILL_COMPUTER_USE",
            "SKILL_SECURITY",
            "SKILL_DEMOLITIONS",
            "SKILL_STEALTH",
            "SKILL_PERSUADE",
        ],
    },
];

/// The player's skills, any advised class: Persuade first (no companion
/// can take the player's conversation checks), then Repair (the droid
/// repair checks read the leader's rank: the Taris sewer droid, HK-47),
/// Treat Injury and Awareness. Security and Computer Use come last: the party carries them
/// (Mission, T3-M4), so the player does not need to be good at everything.
const PLAYER_SKILLS: &[&str] = &[
    "SKILL_PERSUADE",
    "SKILL_REPAIR",
    "SKILL_TREAT_INJURY",
    "SKILL_AWARENESS",
    "SKILL_DEMOLITIONS",
    "SKILL_STEALTH",
    "SKILL_COMPUTER_USE",
    "SKILL_SECURITY",
];

const LIGHT_POWERS: &[&str] = &[
    "FORCE_POWER_FORCE_VALOR",
    "FORCE_POWER_SPEED_BURST",
    "FORCE_POWER_CURE",
    "FORCE_POWER_RESIST_ENERGY_1",
    "FORCE_POWER_AFFECT_MIND",
    "FORCE_POWER_FORCE_PUSH",
    "FORCE_POWER_STUN",
    "FORCE_POWER_KNIGHT_SPEED",
    "FORCE_POWER_KNIGHT_VALOR",
    "FORCE_POWER_FORCE_WHIRLWIND",
    "FORCE_POWER_DOMINATE",
    "FORCE_POWER_STASIS",
    "FORCE_POWER_HEAL",
    "FORCE_POWER_RESIST_ENERGY_2",
    "FORCE_POWER_FORCE_WAVE",
    "FORCE_POWER_SPEED_MASTERY",
    "FORCE_POWER_MASTER_VALOR",
    "FORCE_POWER_FORCE_AURA",
    "FORCE_POWER_FORCE_SHIELD",
    "FORCE_POWER_SUPRESS_FORCE",
    "FORCE_POWER_FORCE_BREACH",
    "FORCE_POWER_RESIST_FORCE",
    "FORCE_POWER_FORCE_IMMUNITY",
    "FORCE_POWER_MASS_STASIS",
    "FORCE_POWER_FORCE_ARMOR",
    "FORCE_POWER_LIGHT_SABER_THROW",
    "FORCE_POWER_LIGHT_SABER_THROW_ADVANCED",
    "FORCE_POWER_DROID_STUN",
    "FORCE_POWER_DROID_DISABLE",
    "FORCE_POWER_DROID_DESTROY",
];

const DARK_POWERS: &[&str] = &[
    "FORCE_POWER_FORCE_VALOR",
    "FORCE_POWER_SPEED_BURST",
    "FORCE_POWER_RESIST_ENERGY_1",
    "FORCE_POWER_AFFECT_MIND",
    "FORCE_POWER_SLOW",
    "FORCE_POWER_WOUND",
    "FORCE_POWER_SHOCK",
    "FORCE_POWER_KNIGHT_SPEED",
    "FORCE_POWER_KNIGHT_VALOR",
    "FORCE_POWER_CHOKE",
    "FORCE_POWER_LIGHTNING",
    "FORCE_POWER_DRAIN_LIFE",
    "FORCE_POWER_AFFLICTION",
    "FORCE_POWER_DOMINATE",
    "FORCE_POWER_FEAR",
    "FORCE_POWER_KILL",
    "FORCE_POWER_FORCE_STORM",
    "FORCE_POWER_PLAGUE",
    "FORCE_POWER_RESIST_ENERGY_2",
    "FORCE_POWER_SPEED_MASTERY",
    "FORCE_POWER_MASTER_VALOR",
    "FORCE_POWER_DEATH_FIELD",
    "FORCE_POWER_FORCE_PUSH",
    "FORCE_POWER_FORCE_WHIRLWIND",
    "FORCE_POWER_FORCE_WAVE",
    "FORCE_POWER_HORROR",
    "FORCE_POWER_INSANITY",
    "FORCE_POWER_SUPRESS_FORCE",
    "FORCE_POWER_FORCE_BREACH",
    "FORCE_POWER_RESIST_FORCE",
    "FORCE_POWER_FORCE_IMMUNITY",
    "FORCE_POWER_LIGHT_SABER_THROW",
    "FORCE_POWER_LIGHT_SABER_THROW_ADVANCED",
    "FORCE_POWER_DROID_STUN",
    "FORCE_POWER_DROID_DISABLE",
    "FORCE_POWER_DROID_DESTROY",
];

/// Position of `name` in `list` (ASCII case ignored).
fn position(list: &[&str], name: Option<&str>) -> Option<usize> {
    let name = name?;
    list.iter().position(|n| n.eq_ignore_ascii_case(name))
}

/// Sort key: listed entries by their place, the others after them by the
/// columns' key.
fn advised_key(place: Option<usize>, column: (u8, i32, usize)) -> (u8, usize, (u8, i32, usize)) {
    match place {
        Some(p) => (0, p, (0, 0, column.2)),
        None => (1, 0, column),
    }
}

/// The columns' sort key (as `recommended.rs`).
fn column_key(rank: Option<i32>, row: usize) -> (u8, i32, usize) {
    match rank {
        Some(r) if r >= 0 => (0, r, row),
        _ => (1, 0, row),
    }
}

impl RulesTables {
    /// The advice for `class`, when the class is one of the six and the
    /// tables carry at least one of its feat names.
    fn class_advice(&self, class: ClassId) -> Option<&'static ClassAdvice> {
        let code = &self.class(class).ok()?.feats_table;
        let advice = CLASSES.iter().find(|a| a.code.eq_ignore_ascii_case(code))?;
        let known = self
            .feats
            .iter()
            .any(|f| position(advice.feats, f.constant.as_deref()).is_some());
        known.then_some(advice)
    }

    /// Whether `class` is advised (ADR-0026 amendment 26): the level-up
    /// then follows the advice, else the recommendation columns.
    #[must_use]
    pub fn has_advice(&self, class: ClassId) -> bool {
        self.class_advice(class).is_some()
    }

    /// The advised skills (ADR-0026 amendment 26): the trainable skills in
    /// the advice's order (the player's order when `player`), each bought
    /// up to its cap at its class or cross-class cost before the next;
    /// skills the advice does not name come after, in the columns' order.
    /// `None` for a class with no advice. Skills come back in table order
    /// with their totals.
    #[must_use]
    pub fn auto_skill_picks_advised(
        &self,
        class: ClassId,
        held: Held<'_>,
        character_level: u32,
        ranks: &[i32],
        points: i32,
        player: bool,
    ) -> Option<Vec<(SkillId, u32)>> {
        let advice = self.class_advice(class)?;
        let list = if player { PLAYER_SKILLS } else { advice.skills };
        let code = &self.class(class).ok()?.skills_table;
        let mut order = Vec::new();
        for skill in self.skills.iter() {
            let Some((cost, cap)) = self.skill_terms_held(class, held, skill.id, character_level)
            else {
                continue;
            };
            let column = skill.class_entries.get(code).and_then(|e| e.recommended);
            let key = advised_key(
                position(list, skill.constant.as_deref()),
                column_key(column, skill.id.index()),
            );
            order.push((key, skill.id, cost, cap));
        }
        order.sort_by_key(|t| t.0);
        let mut left = points;
        let mut bought: BTreeMap<SkillId, u32> = BTreeMap::new();
        for (_, skill, cost, cap) in order {
            if cost <= 0 {
                continue;
            }
            let have = ranks.get(skill.index()).copied().unwrap_or(0);
            let n = cap.saturating_sub(have).max(0).min((left / cost).max(0));
            if n > 0 {
                left -= n * cost;
                bought.insert(skill, u32::try_from(n).unwrap_or(0));
            }
        }
        Some(bought.into_iter().collect())
    }

    /// The advised feats for a level-up (ADR-0026 amendment 26), checked as
    /// [`Self::auto_feat_picks_recommended_stats_level`] checks them: for
    /// each regular pick, then each bonus pick, the first listed feat the
    /// pick may take, else the rest in the columns' order. `None` for a
    /// class with no advice.
    #[must_use]
    pub fn auto_feat_picks_advised_level(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
    ) -> Option<Vec<(FeatId, bool)>> {
        let advice = self.class_advice(class)?;
        let code = &self.class(class).ok()?.feats_table;
        let key = |f: FeatId| {
            let row = self.feats.get(f);
            let column = row
                .and_then(|r| r.class_entries.get(code))
                .and_then(|e| e.recommended);
            advised_key(
                position(advice.feats, row.and_then(|r| r.constant.as_deref())),
                column_key(column, f.index()),
            )
        };
        let mut out: Vec<(FeatId, bool)> = Vec::new();
        for (count, bonus) in [(slots.regular, false), (slots.bonus, true)] {
            for _ in 0..count.max(0) {
                let found = self
                    .feats
                    .iter()
                    .filter(|f| !out.iter().any(|(p, _)| *p == f.id))
                    .filter(|f| {
                        self.check_feat_pick_stats(class, f.id, bonus, state, stats)
                            .is_ok()
                    })
                    .min_by_key(|f| key(f.id))
                    .map(|f| f.id);
                let Some(feat) = found else {
                    break;
                };
                out.push((feat, bonus));
            }
        }
        Some(out)
    }

    /// The advised Force powers (ADR-0026 amendment 26): `picks` times, the
    /// learnable power that comes first in the light-side or dark-side
    /// list, the others after it in the columns' order (a power picked
    /// earlier counts as known for the later ones). `None` for a class with
    /// no advice.
    #[must_use]
    pub fn auto_power_picks_advised(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        picks: i32,
        light_side: bool,
    ) -> Option<Vec<SpellId>> {
        self.class_advice(class)?;
        let (list, column) = if light_side {
            (LIGHT_POWERS, "light_recom")
        } else {
            (DARK_POWERS, "dark_recom")
        };
        let key = |s: SpellId| {
            let row = self.spells.get(s);
            let rank = row
                .and_then(|r| r.extra.get(column))
                .and_then(|t| t.as_deref())
                .and_then(crate::cell::parse_int)
                .and_then(|n| i32::try_from(n).ok());
            advised_key(
                position(list, row.and_then(|r| r.label.as_deref())),
                column_key(rank, s.index()),
            )
        };
        let mut known: Vec<i32> = state.powers.to_vec();
        let mut out = Vec::new();
        for _ in 0..picks.max(0) {
            let now = PickState {
                powers: &known,
                ..*state
            };
            let Some(spell) = self
                .power_candidates(class, &now)
                .into_iter()
                .min_by_key(|s| key(*s))
            else {
                break;
            };
            known.push(i32::try_from(spell.0).unwrap_or(-1));
            out.push(spell);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every advised name is a script constant of its kind, and no list
    /// names one twice.
    #[test]
    fn advice_lists_are_well_formed() {
        let mut lists: Vec<(&[&str], &str)> = vec![
            (PLAYER_SKILLS, "SKILL_"),
            (LIGHT_POWERS, "FORCE_POWER_"),
            (DARK_POWERS, "FORCE_POWER_"),
        ];
        for c in &CLASSES {
            lists.push((c.feats, "FEAT_"));
            lists.push((c.skills, "SKILL_"));
        }
        for (list, prefix) in lists {
            for (i, name) in list.iter().enumerate() {
                assert!(name.starts_with(prefix), "{name}");
                assert!(!list[..i].contains(name), "{name} twice");
            }
        }
        for c in &CLASSES {
            assert_eq!(c.skills.len(), PLAYER_SKILLS.len(), "{}", c.code);
            for s in c.skills {
                assert!(PLAYER_SKILLS.contains(s), "{s}");
            }
        }
    }

    /// The advice never lists the feats the guides warn against.
    #[test]
    fn advice_leaves_out_the_weak_feats() {
        for c in &CLASSES {
            for bad in [
                "FEAT_CAUTIOUS",
                "FEAT_GEAR_HEAD",
                "FEAT_EMPATHY",
                "FEAT_ARMOUR_PROFICIENCY_HEAVY",
            ] {
                assert!(!c.feats.contains(&bad), "{} lists {bad}", c.code);
            }
        }
        for c in CLASSES.iter().filter(|c| c.code.starts_with('j')) {
            assert!(!c.feats.contains(&"FEAT_MASTER_POWER_BLAST"), "{}", c.code);
        }
    }
}

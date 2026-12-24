// SPDX-License-Identifier: GPL-3.0-or-later

//! The **recommended** automatic level-up (ADR-0027 amendment 4, register
//! rows `CP-4` to `CP-7`): the picks a party member takes when the engine
//! levels it, ordered by the tables' recommendation columns.
//!
//! The owner's original saves show a member's level-ups following the
//! `<code>_recom` column of `feat` (the feat with the lowest rank that the
//! class may take and whose prerequisites hold, then feats with no rank),
//! the `<code>_reco` column of `skills` (the lowest ranks first, one rank a
//! pass, class skills at their cost) and the `light_recom`/`dark_recom`
//! columns of `spells` for Force powers; ability points go to the member's
//! highest base ability. The plain policy of [`crate::levelup`] (table
//! order) is for the player's automatic runs and stays as it was; this one
//! is for creatures the engine levels by itself.
//!
//! Everything is a pure, deterministic function of the tables and the
//! numbers the caller passes. Nothing here names a class, skill, feat or
//! power of the game.

use std::collections::BTreeMap;

use crate::calc::FeatSlots;
use crate::ids::{ClassId, FeatId, SkillId, SpellId};
use crate::levelup::{BuildStats, Held, PickState};
use crate::load::RulesTables;

fn rank_of(ranks: &[i32], skill: SkillId) -> i32 {
    ranks.get(skill.index()).copied().unwrap_or(0)
}

/// Sort key of a recommendation rank: ranked entries first by rank, the
/// others after them; the table row breaks ties.
fn rank_key(rank: Option<i32>, row: usize) -> (u8, i32, usize) {
    match rank {
        Some(r) if r >= 0 => (0, r, row),
        _ => (1, 0, row),
    }
}

impl RulesTables {
    /// `<code>_reco` of `skill` for `class`.
    fn skill_recommended(&self, class: ClassId, skill: SkillId) -> Option<i32> {
        let code = &self.class(class).ok()?.skills_table;
        self.skills.get(skill)?.class_entries.get(code)?.recommended
    }

    /// `<code>_recom` of `feat` for `class`.
    fn feat_recommended(&self, class: ClassId, feat: FeatId) -> Option<i32> {
        let code = &self.class(class).ok()?.feats_table;
        self.feats.get(feat)?.class_entries.get(code)?.recommended
    }

    /// The recommended skill policy: spend `points` one rank at a time, in
    /// passes over the trainable skills in recommendation order (the
    /// lowest `<code>_reco` first, skills with no rank after them, table
    /// order breaking ties), each pass giving a skill at most one rank and
    /// charging its class or cross-class cost, until nothing can be bought.
    /// Skills are returned in table order with their totals.
    #[must_use]
    pub fn auto_skill_picks_recommended(
        &self,
        class: ClassId,
        character_level: u32,
        ranks: &[i32],
        points: i32,
    ) -> Vec<(SkillId, u32)> {
        self.auto_skill_picks_recommended_held(
            class,
            Held::default(),
            character_level,
            ranks,
            points,
        )
    }

    /// As [`Self::auto_skill_picks_recommended`] for a creature that holds
    /// `held` besides `class` (the cost and rank cap of
    /// [`Self::skill_terms_held`]).
    #[must_use]
    pub fn auto_skill_picks_recommended_held(
        &self,
        class: ClassId,
        held: Held<'_>,
        character_level: u32,
        ranks: &[i32],
        points: i32,
    ) -> Vec<(SkillId, u32)> {
        struct Trainable {
            skill: SkillId,
            key: (u8, i32, usize),
            cost: i32,
            cap: i32,
        }
        let mut order: Vec<Trainable> = Vec::new();
        for skill in self.skills.iter() {
            let Some((cost, cap)) = self.skill_terms_held(class, held, skill.id, character_level)
            else {
                continue;
            };
            order.push(Trainable {
                skill: skill.id,
                key: rank_key(self.skill_recommended(class, skill.id), skill.id.index()),
                cost,
                cap,
            });
        }
        order.sort_by_key(|t| t.key);
        let mut left = points;
        let mut bought: BTreeMap<SkillId, u32> = BTreeMap::new();
        loop {
            let mut any = false;
            for t in &order {
                let have = rank_of(ranks, t.skill).saturating_add(
                    i32::try_from(*bought.get(&t.skill).unwrap_or(&0)).unwrap_or(0),
                );
                if t.cost <= left && have < t.cap {
                    left -= t.cost;
                    *bought.entry(t.skill).or_insert(0) += 1;
                    any = true;
                }
            }
            if !any {
                break;
            }
        }
        bought.into_iter().collect()
    }

    /// The creation **template** skill policy (ADR-0044): the
    /// trainable skills in recommendation order (the lowest `<code>_reco`
    /// first, skills with no rank after them, table order breaking ties),
    /// each bought **up to its cap** at its class or cross-class cost before
    /// the next one is looked at. When the points run short a skill takes as
    /// many ranks as they still buy; points no skill can use are left
    /// unspent (the caller keeps them). Skills are returned in table order
    /// with their totals.
    ///
    /// Quick characters of the original show this fill: each
    /// skill to its cap in `_reco` order. It differs from
    /// [`Self::auto_skill_picks_recommended`] (one rank a pass, the engine's
    /// own level-ups of party members), and both stay because the evidence
    /// differs.
    #[must_use]
    pub fn auto_skill_picks_template(
        &self,
        class: ClassId,
        character_level: u32,
        ranks: &[i32],
        points: i32,
    ) -> Vec<(SkillId, u32)> {
        // (sort key, skill, cost, cap)
        type Entry = ((u8, i32, usize), SkillId, i32, i32);
        let mut order: Vec<Entry> = Vec::new();
        for skill in self.skills.iter() {
            let Some((cost, cap)) = self.skill_terms(class, skill.id, character_level) else {
                continue;
            };
            let key = rank_key(self.skill_recommended(class, skill.id), skill.id.index());
            order.push((key, skill.id, cost, cap));
        }
        order.sort_by_key(|t| t.0);
        let mut left = points;
        let mut bought: BTreeMap<SkillId, u32> = BTreeMap::new();
        for (_, skill, cost, cap) in order {
            if cost <= 0 {
                continue;
            }
            let room = cap.saturating_sub(rank_of(ranks, skill)).max(0);
            let affordable = (left / cost).max(0);
            let n = room.min(affordable);
            if n > 0 {
                left -= n * cost;
                bought.insert(skill, u32::try_from(n).unwrap_or(0));
            }
        }
        bought.into_iter().collect()
    }

    /// The recommended feat policy: for each regular pick, then each bonus
    /// pick, the feat with the lowest `<code>_recom` that the pick may take
    /// (list, prerequisites, not held; a feat picked earlier counts as
    /// held), else the first allowed feat with no rank, in table order.
    /// Each feat comes with whether it took a bonus pick.
    #[must_use]
    pub fn auto_feat_picks_recommended(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        self.recommended_feats(class, state, None, slots, true)
    }

    /// As [`Self::auto_feat_picks_recommended`] with the ability and attack
    /// requirements of [`Self::check_feat_pick_stats`].
    #[must_use]
    pub fn auto_feat_picks_recommended_stats(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        self.recommended_feats(class, state, Some(stats), slots, true)
    }

    /// [`Self::auto_feat_picks_recommended_stats`] for a level-up: the requirements read `state`, the values before the level.
    #[must_use]
    pub fn auto_feat_picks_recommended_stats_level(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: &BuildStats,
        slots: FeatSlots,
    ) -> Vec<(FeatId, bool)> {
        self.recommended_feats(class, state, Some(stats), slots, false)
    }

    fn recommended_feats(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        stats: Option<&BuildStats>,
        slots: FeatSlots,
        chain: bool,
    ) -> Vec<(FeatId, bool)> {
        let mut held: Vec<i32> = state.feats.to_vec();
        let mut out: Vec<(FeatId, bool)> = Vec::new();
        for (count, bonus) in [(slots.regular, false), (slots.bonus, true)] {
            for _ in 0..count.max(0) {
                let now = if chain {
                    PickState {
                        feats: &held,
                        ..*state
                    }
                } else {
                    *state
                };
                let found = self
                    .feats
                    .iter()
                    .filter(|f| chain || !out.iter().any(|(p, _)| *p == f.id))
                    .filter(|f| match stats {
                        Some(st) => self
                            .check_feat_pick_stats(class, f.id, bonus, &now, st)
                            .is_ok(),
                        None => self.check_feat_pick(class, f.id, bonus, &now).is_ok(),
                    })
                    .min_by_key(|f| rank_key(self.feat_recommended(class, f.id), f.id.index()))
                    .map(|f| f.id);
                let Some(feat) = found else {
                    break;
                };
                held.push(i32::try_from(feat.0).unwrap_or(-1));
                out.push((feat, bonus));
            }
        }
        out
    }

    /// The recommended power policy: `picks` times, the learnable power with
    /// the lowest `light_recom` (`light_side`) or `dark_recom` (else), the
    /// ones with no rank after them in table order (a power picked earlier
    /// counts as known for the later ones). A table with neither column
    /// gives the plain policy's picks.
    #[must_use]
    pub fn auto_power_picks_recommended(
        &self,
        class: ClassId,
        state: &PickState<'_>,
        picks: i32,
        light_side: bool,
    ) -> Vec<SpellId> {
        let column = if light_side {
            "light_recom"
        } else {
            "dark_recom"
        };
        let mut known: Vec<i32> = state.powers.to_vec();
        let mut out = Vec::new();
        for _ in 0..picks.max(0) {
            let now = PickState {
                powers: &known,
                ..*state
            };
            let rank = |s: SpellId| -> Option<i32> {
                let text = self.spells.get(s)?.extra.get(column)?.as_deref()?;
                i32::try_from(crate::cell::parse_int(text)?).ok()
            };
            let found = self
                .power_candidates(class, &now)
                .into_iter()
                .min_by_key(|s| rank_key(rank(*s), s.index()));
            let Some(spell) = found else {
                break;
            };
            known.push(i32::try_from(spell.0).unwrap_or(-1));
            out.push(spell);
        }
        out
    }
}

/// The recommended ability policy: every point goes to the highest base
/// ability (`scores` in script order, strength to charisma; the first
/// highest on a tie). Nothing when there are no points.
#[must_use]
pub fn auto_ability_picks_highest(points: i32, scores: [i32; 6]) -> Vec<(u8, u32)> {
    let Ok(n) = u32::try_from(points) else {
        return Vec::new();
    };
    if n == 0 {
        return Vec::new();
    }
    let mut best = 0usize;
    for (i, s) in scores.iter().enumerate() {
        if *s > scores[best] {
            best = i;
        }
    }
    vec![(u8::try_from(best).unwrap_or(0), n)]
}

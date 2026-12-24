// SPDX-License-Identifier: GPL-3.0-or-later

//! `why.txt`: why a run ended, on one page.
//!
//! The recordings of a run are thousands of lines, and the questions asked of
//! them are nearly always the same: who fought whom and how it went, what the
//! run spent its time on, whether it went round in circles, and where its
//! experience came from. The runner keeps that tally as it goes and writes it
//! when the run ends, so a stopped run is read without a replay.
//!
//! The digest only reads: it changes neither the run nor its checkpoints, and
//! `why.txt` is not part of what a replay verifies.

use std::collections::{BTreeMap, VecDeque};

use cotoroid_protocol::{CoreEvent, EntityDescriptor, EntityId, EntityKind};

use crate::evidence::FinalEvidence;

/// A fight is over when the party has struck and been struck at by nobody for
/// this many ticks; the next blow starts a new one.
const FIGHT_GAP_TICKS: u64 = 900;

/// How far back the list of what the run was doing reaches.
const RECENT_TICKS: u64 = 18_000;

/// Foes named in the summary of a fight; the rest are counted.
const FOES_SHOWN: usize = 8;

/// Ticks in a second of play.
const TICKS_PER_SECOND: u64 = 60;

/// The longest line written.
const LINE_CHARS: usize = 220;

/// What one creature did and suffered in the fight.
#[derive(Debug, Clone, Default)]
struct Part {
    attacks: u32,
    hits: u32,
    bonus: i32,
    defence: i32,
    dealt: i64,
    taken: i64,
    hp: Option<i32>,
    dead: bool,
}

#[derive(Debug, Clone, Default)]
struct Fight {
    from: u64,
    to: u64,
    parts: BTreeMap<EntityId, Part>,
    /// Who died, in order, and by whom.
    deaths: Vec<(u64, EntityId, Option<EntityId>)>,
    /// Powers cast by the party by `spells.2da` row: done, refused or cut.
    casts: BTreeMap<i32, (u32, u32)>,
    /// Items used by the party by `spells.2da` row.
    items: BTreeMap<i32, u32>,
}

/// The tally of a run.
#[derive(Debug, Clone, Default)]
pub struct RunDigest {
    names: BTreeMap<EntityId, String>,
    party: Vec<EntityId>,
    module: String,
    fight: Option<Fight>,
    fights: u32,
    /// Experience by module, in the order first earned: awards and points.
    xp: Vec<(String, u32, i64)>,
    items_used: BTreeMap<i32, u32>,
    /// What the run was doing: since when, and the goal.
    doing: VecDeque<(u64, String)>,
}

impl RunDigest {
    /// A module is entered: its creatures get their names, and the fight of
    /// the module before is forgotten with its entity handles.
    pub fn enter(&mut self, module: &str, entities: &[EntityDescriptor]) {
        self.module = module.to_string();
        self.names.clear();
        self.fight = None;
        for e in entities {
            self.name(e);
        }
    }

    /// Learns a creature's tag (its template when it has none).
    pub fn name(&mut self, e: &EntityDescriptor) {
        if e.kind == EntityKind::Creature
            && let Some(name) = [&e.tag, &e.template]
                .into_iter()
                .flatten()
                .find(|n| !n.is_empty())
        {
            self.names.insert(e.id, name.to_ascii_lowercase());
        }
    }

    /// What the run turns to.
    pub fn note_goal(&mut self, tick: u64, goal: &str) {
        let goal = plain(goal);
        if self.doing.back().is_none_or(|(_, last)| *last != goal) {
            self.doing.push_back((tick, goal));
        }
        while self
            .doing
            .get(1)
            .is_some_and(|(t, _)| t.saturating_add(RECENT_TICKS) < tick)
        {
            self.doing.pop_front();
        }
    }

    /// The events of one step, with the party as it stands after it.
    pub fn note_step(
        &mut self,
        tick: u64,
        events: &[CoreEvent],
        party: &[EntityId],
        player: Option<EntityId>,
    ) {
        if self.party != party {
            self.party = party.to_vec();
        }
        for event in events {
            match event {
                CoreEvent::ObjectCreated { descriptor, .. }
                | CoreEvent::NpcSpawned { descriptor, .. } => self.name(descriptor),
                CoreEvent::AttackResolved {
                    attacker,
                    target,
                    bonus,
                    defence,
                    hit,
                    ..
                } => {
                    let Some(fight) = self.fight_of(tick, *attacker, *target) else {
                        continue;
                    };
                    let a = fight.parts.entry(*attacker).or_default();
                    a.attacks += 1;
                    a.hits += u32::from(*hit);
                    a.bonus = *bonus;
                    fight.parts.entry(*target).or_default().defence = *defence;
                }
                CoreEvent::Damaged {
                    target,
                    source,
                    applied,
                    hit_points,
                    ..
                } => {
                    let by = source.unwrap_or(*target);
                    let Some(fight) = self.fight_of(tick, by, *target) else {
                        continue;
                    };
                    let t = fight.parts.entry(*target).or_default();
                    t.taken += i64::from(*applied);
                    t.hp = Some(*hit_points);
                    if by != *target {
                        fight.parts.entry(by).or_default().dealt += i64::from(*applied);
                    }
                }
                CoreEvent::Died { entity, killer, .. } => {
                    if let Some(fight) = self.fight.as_mut() {
                        fight.deaths.push((tick, *entity, *killer));
                        fight.parts.entry(*entity).or_default().dead = true;
                    }
                }
                CoreEvent::CastCompleted { caster, spell, .. } if self.party.contains(caster) => {
                    if let Some(fight) = self.fight.as_mut() {
                        fight.casts.entry(*spell).or_default().0 += 1;
                    }
                }
                CoreEvent::CastFailed { caster, spell, .. } if self.party.contains(caster) => {
                    if let Some(fight) = self.fight.as_mut() {
                        fight.casts.entry(*spell).or_default().1 += 1;
                    }
                }
                CoreEvent::ItemUsed { actor, spell, .. } if self.party.contains(actor) => {
                    *self.items_used.entry(*spell).or_default() += 1;
                    if let Some(fight) = self.fight.as_mut() {
                        *fight.items.entry(*spell).or_default() += 1;
                    }
                }
                CoreEvent::ExperienceChanged {
                    creature, change, ..
                } if Some(*creature) == player && *change > 0 => self.earn(*change),
                _ => {}
            }
        }
    }

    fn earn(&mut self, points: i32) {
        let module = &self.module;
        match self.xp.iter_mut().find(|(m, _, _)| m == module) {
            Some(row) => {
                row.1 += 1;
                row.2 += i64::from(points);
            }
            None => self.xp.push((module.clone(), 1, i64::from(points))),
        }
    }

    /// The fight a blow belongs to. One the party has no part in belongs to
    /// the party's fight while that lasts, and starts none.
    fn fight_of(&mut self, tick: u64, a: EntityId, b: EntityId) -> Option<&mut Fight> {
        let ours = self.party.contains(&a) || self.party.contains(&b);
        let stands = self
            .fight
            .as_ref()
            .is_some_and(|f| tick <= f.to.saturating_add(FIGHT_GAP_TICKS));
        if !stands {
            if !ours {
                return None;
            }
            self.fights += 1;
            self.fight = Some(Fight {
                from: tick,
                ..Fight::default()
            });
        }
        let fight = self.fight.as_mut()?;
        if ours || !stands {
            fight.to = tick;
        }
        Some(fight)
    }

    fn who(&self, id: EntityId) -> String {
        match self.names.get(&id) {
            Some(n) => format!("{n}#{}", id.index),
            None if self.party.first() == Some(&id) => format!("leader#{}", id.index),
            None => format!("#{}", id.index),
        }
    }

    /// The page: where the run stands, its last fight, what it was doing, and
    /// where its experience came from.
    #[must_use]
    pub fn render(&self, end: &FinalEvidence, diagnostics: &[String]) -> String {
        let mut out = vec![format!(
            "{} at tick {} ({} min) in {}{}",
            end.outcome,
            end.tick,
            end.tick / TICKS_PER_SECOND / 60,
            end.module,
            end.goals
                .as_ref()
                .and_then(|g| g.working_on.as_deref())
                .map_or_else(String::new, |g| format!(", working on {g}")),
        )];
        out.extend(end.player().map(|p| {
            let s = &p.sheet;
            let n = |v: Option<i32>| v.map_or_else(|| "?".to_string(), |v| v.to_string());
            format!(
                "player: level {}, {} XP, {}/{} HP, {}/{} FP, {} credits, {} healing units; party of {}",
                s.level.map_or_else(|| "?".to_string(), |v| v.to_string()),
                n(s.xp),
                n(s.hp),
                n(s.max_hp),
                n(s.fp),
                n(s.max_fp),
                end.credits.unwrap_or(0),
                end.healing_units.unwrap_or(0),
                end.party.len(),
            )
        }));
        out.extend(
            diagnostics
                .iter()
                .filter(|d| !d.starts_with("stall closed_door") && !d.starts_with("modules"))
                .take(4)
                .cloned(),
        );
        self.render_fight(end.tick, &mut out);
        self.render_doing(end.tick, &mut out);
        if !self.xp.is_empty() {
            let rows: Vec<String> = self
                .xp
                .iter()
                .map(|(m, n, p)| format!("{m} +{p} ({n})"))
                .collect();
            out.push(format!("XP by module (awards): {}", rows.join(", ")));
        }
        if !self.items_used.is_empty() {
            out.push(format!(
                "items used in the run, by power row: {}",
                counts(&self.items_used)
            ));
        }
        let mut text = out
            .iter()
            .map(|l| l.chars().take(LINE_CHARS).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        text.push('\n');
        text
    }

    fn render_fight(&self, end: u64, out: &mut Vec<String>) {
        let Some(fight) = &self.fight else {
            return;
        };
        out.push(format!(
            "last of {} fights: ticks {}..{}, {} s, {} s before the end",
            self.fights,
            fight.from,
            fight.to,
            (fight.to - fight.from) / TICKS_PER_SECOND,
            end.saturating_sub(fight.to) / TICKS_PER_SECOND,
        ));
        let line = |id: &EntityId, p: &Part| {
            format!(
                "{}: {} of {} blows hit (+{}), dealt {}, took {}, defence {}{}",
                self.who(*id),
                p.hits,
                p.attacks,
                p.bonus,
                p.dealt,
                p.taken,
                p.defence,
                match (p.dead, p.hp) {
                    (true, _) => ", dead".to_string(),
                    (false, Some(hp)) => format!(", {hp} HP left"),
                    (false, None) => String::new(),
                }
            )
        };
        let (ours, mut others): (Vec<_>, Vec<_>) = fight
            .parts
            .iter()
            .partition(|(id, _)| self.party.contains(id));
        out.extend(
            ours.iter()
                .map(|(id, p)| format!("  ours   {}", line(id, p))),
        );
        others.sort_by_key(|(id, p)| (std::cmp::Reverse(p.dealt), **id));
        out.extend(
            others
                .iter()
                .take(FOES_SHOWN)
                .map(|(id, p)| format!("  others {}", line(id, p))),
        );
        if others.len() > FOES_SHOWN {
            let rest = &others[FOES_SHOWN..];
            out.push(format!(
                "  others {} more, {} of them dead",
                rest.len(),
                rest.iter().filter(|(_, p)| p.dead).count()
            ));
        }
        if !fight.deaths.is_empty() {
            let rows: Vec<String> = fight
                .deaths
                .iter()
                .map(|(t, e, k)| {
                    format!(
                        "{} at {t}{}",
                        self.who(*e),
                        k.map_or_else(String::new, |k| format!(" by {}", self.who(k)))
                    )
                })
                .collect();
            out.push(format!("  deaths: {}", rows.join(", ")));
        }
        if !fight.casts.is_empty() {
            let rows: Vec<String> = fight
                .casts
                .iter()
                .map(|(s, (done, failed))| format!("{s} x{done} ({failed} failed)"))
                .collect();
            out.push(format!("  our powers by row: {}", rows.join(", ")));
        }
        if !fight.items.is_empty() {
            out.push(format!(
                "  our items by power row: {}",
                counts(&fight.items)
            ));
        }
    }

    /// The goals the last part of the run went to, the longest first. One
    /// turned to many times is a run going round in circles.
    fn render_doing(&self, end: u64, out: &mut Vec<String>) {
        let mut spent: BTreeMap<&str, (u64, u32)> = BTreeMap::new();
        for (i, (from, goal)) in self.doing.iter().enumerate() {
            let to = self.doing.get(i + 1).map_or(end, |(t, _)| *t);
            let row = spent.entry(goal).or_default();
            row.0 += to.saturating_sub(*from);
            row.1 += 1;
        }
        if spent.is_empty() {
            return;
        }
        let mut rows: Vec<_> = spent.into_iter().collect();
        rows.sort_by_key(|(goal, (ticks, _))| (std::cmp::Reverse(*ticks), *goal));
        out.push("last 5 minutes of play went to:".to_string());
        out.extend(rows.iter().take(5).map(|(goal, (ticks, times))| {
            format!("  {} s in {times} turns: {goal}", ticks / TICKS_PER_SECOND)
        }));
    }
}

fn counts(map: &BTreeMap<i32, u32>) -> String {
    map.iter()
        .map(|(k, n)| format!("{k} x{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A goal without its entity handles' generations, so that the same goal for
/// the same thing reads the same and stays short.
fn plain(goal: &str) -> String {
    goal.replace("EntityId { index: ", "#")
        .replace(", generation: 0 }", "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{MemberFinal, MemberSheet};
    use cotoroid_protocol::{DeathCause, Tick};

    fn creature(index: u32, tag: &str) -> EntityDescriptor {
        EntityDescriptor {
            id: EntityId::new(index, 0),
            kind: EntityKind::Creature,
            tag: Some(tag.to_string()),
            template: None,
            model: None,
            head: None,
            git_index: None,
            sound_audio: None,
        }
    }

    fn damaged(target: u32, source: u32, applied: i32, hit_points: i32) -> CoreEvent {
        serde_json::from_value(serde_json::json!({"Damaged": {
            "tick": 1, "target": {"index": target, "generation": 0},
            "source": {"index": source, "generation": 0}, "cause": {"Attack": 1},
            "amount": applied, "damage_type": 4, "applied": applied,
            "prevented": null, "hit_points": hit_points
        }}))
        .expect("test value")
    }

    fn died(entity: u32, killer: u32) -> CoreEvent {
        CoreEvent::Died {
            tick: Tick(1),
            entity: EntityId::new(entity, 0),
            killer: Some(EntityId::new(killer, 0)),
            cause: DeathCause::Damage,
        }
    }

    fn end(tick: u64) -> FinalEvidence {
        FinalEvidence {
            outcome: "PartyDown".to_string(),
            tick,
            module: "syn_m02".to_string(),
            furthest_module: "syn_m02".to_string(),
            module_entries: Vec::new(),
            journal_updates: 0,
            credits: Some(12),
            healing_units: Some(3),
            party: vec![MemberFinal {
                sheet: MemberSheet {
                    level: Some(4),
                    xp: Some(900),
                    ..MemberSheet::default()
                },
                pack: Vec::new(),
                worn: Vec::new(),
                alive: false,
            }],
            goals: None,
        }
    }

    const PLAYER: EntityId = EntityId::new(0, 0);

    #[test]
    fn the_last_fight_is_told_by_name_and_an_older_one_is_not() {
        let mut d = RunDigest::default();
        d.enter(
            "syn_m02",
            &[creature(5, "Syn_Guard"), creature(6, "syn_beast")],
        );
        let party = [PLAYER];
        d.note_step(10, &[damaged(5, 0, 7, 3)], &party, Some(PLAYER));
        // Two others' fight starts none of ours.
        d.note_step(5_000, &[damaged(6, 5, 9, 1)], &party, Some(PLAYER));
        d.note_step(9_000, &[damaged(0, 6, 40, 2)], &party, Some(PLAYER));
        d.note_step(
            9_060,
            &[damaged(0, 6, 2, 0), died(0, 6)],
            &party,
            Some(PLAYER),
        );
        let text = d.render(&end(9_060), &["the party is down".to_string()]);
        assert!(text.starts_with("PartyDown at tick 9060"), "{text}");
        assert!(
            text.contains("last of 2 fights: ticks 9000..9060, 1 s"),
            "{text}"
        );
        assert!(
            text.contains("syn_beast#6: 0 of 0 blows hit (+0), dealt 42"),
            "{text}"
        );
        assert!(
            text.contains("deaths: leader#0 at 9060 by syn_beast#6"),
            "{text}"
        );
        assert!(!text.contains("syn_guard"), "{text}");
    }

    #[test]
    fn a_goal_turned_to_again_and_again_shows_as_turns() {
        let mut d = RunDigest::default();
        for i in 0..20 {
            d.note_goal(i * 100, "approach EntityId { index: 7, generation: 0 }");
            d.note_goal(i * 100 + 40, "talk");
        }
        let text = d.render(&end(2_000), &[]);
        assert!(text.contains("13 s in 20 turns: approach #7"), "{text}");
        assert!(text.contains("20 s in 20 turns: talk"), "{text}");
    }

    #[test]
    fn experience_is_counted_by_module_for_the_player_only() {
        let gain = |who: u32, change: i32| CoreEvent::ExperienceChanged {
            tick: Tick(1),
            creature: EntityId::new(who, 0),
            experience: 0,
            change,
            level_pending: false,
        };
        let party = [PLAYER, EntityId::new(1, 0)];
        let mut d = RunDigest::default();
        d.enter("syn_m01", &[]);
        d.note_step(1, &[gain(0, 100), gain(1, 80)], &party, Some(PLAYER));
        d.enter("syn_m02", &[]);
        d.note_step(2, &[gain(0, 30)], &party, Some(PLAYER));
        d.note_step(3, &[gain(0, 20)], &party, Some(PLAYER));
        let text = d.render(&end(3), &[]);
        assert!(
            text.contains("XP by module (awards): syn_m01 +100 (1), syn_m02 +50 (2)"),
            "{text}"
        );
    }
}

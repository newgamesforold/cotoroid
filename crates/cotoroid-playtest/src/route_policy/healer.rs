// SPDX-License-Identifier: GPL-3.0-or-later
//! Going back to a healer (route-v26). A creature whose conversation runs a
//! script that heals (`EffectHeal`, read from content by the plot graph) is a
//! healer. When the party is hurt and no fight is on, the leader goes back to
//! the nearest one in this module, or walks toward a module that holds one a
//! door or two away, and the conversation takes the replies nearest the heal.
//! A healer visited twice while the party stays hurt is left alone until the
//! party is whole again.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{CoreCommand, CoreEvent, DefaultAction, EntityId, EntityKind, QueueMode};

use super::graph::compute_seek_hops;
use super::{
    ActiveIntent, Decision, DecisionReason, Fight, Frame, GoalInfo, HEALER_FAILED_VISITS,
    HEALER_HOSTILE_CLEAR_MM, HEALER_HP_PERCENT, HEALER_MAX_HOPS, HEALER_TRIP_BUDGET,
    HEALER_TRIP_HP_PERCENT, RoutePolicy,
};

impl RoutePolicy {
    /// The party's hit points as a percentage of its maximum, living members
    /// only, from the statuses read this tick; `None` before any were read.
    pub(super) fn party_hp_percent(f: &Frame<'_>) -> Option<i32> {
        let (cur, max) = f
            .obs
            .snapshot
            .control
            .party
            .iter()
            .filter_map(|m| f.member_statuses.get(m))
            .filter(|s| s.alive)
            .fold((0, 0), |(c, m), s| (c + s.current_hp, m + s.max_hp));
        (max > 0).then(|| cur * 100 / max)
    }

    /// Notes heals from a conversation partner: a healer that healed is
    /// trusted again, and the conversation stops looking for the heal.
    pub(super) fn observe_healer_events(&mut self, events: &[CoreEvent], party: &[EntityId]) {
        for ev in events {
            if let CoreEvent::EffectApplied {
                target,
                kind: cotoroid_protocol::EffectKind::Heal,
                creator: Some(creator),
                ..
            } = ev
                && party.contains(target)
                && !party.contains(creator)
            {
                self.healed_in_talk = true;
            }
        }
    }

    /// Whether the conversation should take the replies nearest a heal: the
    /// leader went to a healer for it and has not been healed yet.
    pub(super) fn wants_heal_reply(&self) -> bool {
        self.healer_visit.is_some() && !self.healed_in_talk
    }

    /// The healers of this module, as living, non-hostile creatures.
    fn healer_entities(&mut self, f: &Frame<'_>) -> Vec<EntityId> {
        let obs = f.obs;
        let mut out = Vec::new();
        for &node in &self.healers {
            for ent in self.binder.resolve_node(obs.graph, node, obs.module) {
                let alive = obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == ent && !e.dead && e.kind == EntityKind::Creature);
                let hostile = self.hostile_ids.contains(&ent);
                if alive
                    && !hostile
                    && !obs.snapshot.control.party.contains(&ent)
                    && self.healer_failed.get(&ent).copied().unwrap_or(0) < HEALER_FAILED_VISITS
                {
                    out.push(ent);
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Priority 7x: back to a healer while the party is hurt and no fight is
    /// on (route-v26).
    pub(super) fn rule_visit_healer(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        // (route-v47) A hostile far off and out of the fight does not keep
        // the party from a healer: in a hostile base (the Vulkar base) one
        // always stood somewhere, and parties walked into the next fight at
        // 1 hit point.
        if fight.in_combat
            || fight.under_fire
            || !fight.in_sight.is_empty()
            || fight
                .hostiles
                .iter()
                .any(|h| h.distance_mm <= HEALER_HOSTILE_CLEAR_MM)
        {
            return None;
        }
        let hp = Self::party_hp_percent(f)?;
        if hp >= HEALER_HP_PERCENT {
            // Whole again: every healer may be visited again next time. A
            // heal that leaves the party below the mark does not count as
            // one: a creature that heals a little (a duel organiser) was
            // visited for ever.
            self.healer_failed.clear();
            self.healer_visit = None;
            return None;
        }
        let leader = f.leader;
        let healers = self.healer_entities(f);
        // The nearest healer the leader can talk to.
        let near = f
            .leader_affordances
            .iter()
            .filter(|a| healers.contains(&a.target))
            .filter(|a| a.action == Some(DefaultAction::Talk) && a.unavailable.is_none())
            .min_by_key(|a| (a.distance_mm, a.target))
            .map(|a| a.target);
        if let Some(healer) = near {
            if f.interacting_with(healer) {
                return Some(Self::healer_decision(
                    Vec::new(),
                    "healer_approach_committed",
                    format!("walking to healer {healer:?}"),
                    healer,
                ));
            }
            *self.healer_failed.entry(healer).or_default() += 1;
            self.healer_visit = Some(healer);
            self.healed_in_talk = false;
            self.active_intent = Some(ActiveIntent {
                target: healer,
                command_name: "talk".to_string(),
                ticks: 0,
            });
            return Some(Self::healer_decision(
                vec![CoreCommand::Interact {
                    actor: leader,
                    target: healer,
                    queue: QueueMode::Replace,
                }],
                "visit_healer",
                format!("the party is at {hp}% of its hit points; going to healer {healer:?}"),
                healer,
            ));
        }
        // A module with a healer where none can be talked to (gone, hostile,
        // or two visits that healed nobody) is no goal for a trip any more:
        // two such modules side by side sent the leader back and forth.
        let module = f.obs.module.module.to_ascii_lowercase();
        if self
            .healer_module_set
            .as_ref()
            .is_some_and(|s| s.contains(&module))
        {
            self.healer_modules_spent.insert(module);
        }
        if !healers.is_empty() || hp >= HEALER_TRIP_HP_PERCENT {
            return None;
        }
        self.healer_trip(f, hp)
    }

    /// A door toward the nearest module with a healer, at most
    /// [`HEALER_MAX_HOPS`] doors away, once per module entry.
    fn healer_trip(&mut self, f: &Frame<'_>, hp: i32) -> Option<Decision> {
        if self.healer_trip_taken || self.healer_trips >= HEALER_TRIP_BUDGET {
            return None;
        }
        let module = f.obs.module.module.to_ascii_lowercase();
        let wanted: BTreeSet<String> = self
            .healer_module_set
            .iter()
            .flatten()
            .filter(|m| **m != module && !self.healer_modules_spent.contains(*m))
            .cloned()
            .collect();
        if wanted.is_empty() {
            return None;
        }
        let mut links = self.module_links.clone();
        for (from, to) in self.closed_links() {
            if let Some(tos) = links.get_mut(from) {
                tos.remove(to);
            }
        }
        let hops: BTreeMap<String, u32> = compute_seek_hops(&links, &wanted);
        let here = hops
            .get(&module)
            .copied()
            .filter(|d| *d <= HEALER_MAX_HOPS)?;
        self.ensure_door_targets(f.obs);
        let doors: Vec<(u64, EntityId)> = self
            .door_targets
            .iter()
            .flatten()
            .filter(|(_, target)| hops.get(*target).is_some_and(|d| *d < here))
            .filter_map(|(ent, _)| {
                f.leader_affordances
                    .iter()
                    .find(|a| a.target == *ent && a.unavailable.is_none())
                    .map(|a| (a.distance_mm, *ent))
            })
            .collect();
        let (_, door) = doors.into_iter().min()?;
        self.healer_trip_taken = true;
        self.healer_trips += 1;
        self.active_intent = Some(ActiveIntent {
            target: door,
            command_name: "interact".to_string(),
            ticks: 0,
        });
        Some(Self::healer_decision(
            vec![CoreCommand::Interact {
                actor: f.leader,
                target: door,
                queue: QueueMode::Replace,
            }],
            "healer_trip",
            format!("the party is at {hp}% of its hit points; a healer is {here} door(s) away"),
            door,
        ))
    }

    fn healer_decision(
        commands: Vec<CoreCommand>,
        code: &str,
        explanation: String,
        target: EntityId,
    ) -> Decision {
        Decision {
            commands,
            reasons: vec![DecisionReason {
                code: code.to_string(),
                explanation,
            }],
            goal: Some(GoalInfo {
                kind: "heal".to_string(),
                target_node: None,
                entity_id: Some(target),
                summary: "going to a healer".to_string(),
            }),
            ..Decision::default()
        }
    }
}

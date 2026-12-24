// SPDX-License-Identifier: GPL-3.0-or-later

//! Looting bodies and containers.

use super::*;

/// (route-v69) How many placeables in a row may prove out of reach before the
/// containers of the module wait.
const LOOT_MISSES: u32 = 5;

impl RoutePolicy {
    /// (route-v159) Closes the container that was just emptied. The game runs
    /// what it has to run then (an ambush at seven corpses on Korriban, a
    /// journal entry, a hint); without it none of that ever came.
    pub(super) fn rule_close_container(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
    ) -> Option<Decision> {
        let container = self.close_due.take()?;
        // One that went away when it was emptied has nothing to close.
        obs.snapshot.entities.iter().find(|e| e.id == container)?;
        Some(Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::CloseContainer {
                actor: leader,
                container,
            }],
            reasons: vec![DecisionReason {
                code: "close_container".to_string(),
                explanation: format!("closing container {container:?}"),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: Some(GoalInfo {
                kind: "loot".to_string(),
                target_node: None,
                entity_id: Some(container),
                summary: format!("close {container:?}"),
            }),
        })
    }

    pub(super) fn rule_loot_bodies(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let leader_affordances = &f.leader_affordances;
        // (route-v49) Nor while a creature that hit the party lately is
        // alive: the Sith governor dropped out of the hostile list for a
        // moment and the leader went for a container mid-fight. (The
        // leader's own combat flag outlasts the fight: holding the loot on it
        // let the bodies fade.)
        let under_fire = fight.under_fire || self.hit_by_living(f.obs);
        // Priority 7b (policy v10): loot the bodies of the dead before they
        // fade (ADR-0025 amendments 4 and 6). A body that still holds a pack
        // affords `OpenContainer`; the affordance carries no open state for a
        // creature, so the policy remembers the bodies it sent an `Interact`
        // to and takes everything once it stands beside one. Bodies come
        // before placeables: they are gone 30 s after the death animation.
        // Policy v14: nothing is looted while a hostile is still in the fight
        // (its combat flag is up). A body opened under fire costs the
        // leader (seed 14: the player died opening a body with a trooper
        // shooting); the hunt (8d) takes the hostile first.
        let mut bodies: Vec<&&Affordance> = leader_affordances
            .iter()
            .filter(|aff| {
                aff.kind == EntityKind::Creature
                    && aff.action == Some(DefaultAction::OpenContainer)
                    && !under_fire
                    && aff.unavailable.is_none()
                    && !self.visited_interacts.contains(&aff.target)
                    && self
                        .take_refused
                        .get(&aff.target)
                        .is_none_or(|(due, _)| obs.snapshot.tick.0 >= *due)
                    && self
                        .opened_bodies
                        .get(&aff.target)
                        .is_none_or(|n| *n < BODY_TRIES || aff.in_range)
                    && (aff.line_of_sight == Some(true) || aff.distance_mm < 10000)
            })
            .collect();
        if !bodies.is_empty() {
            bodies.sort_by_key(|aff| (aff.distance_mm, aff.target));
            let body = bodies[0];
            let goal = |summary: String| GoalInfo {
                kind: "loot".to_string(),
                target_node: None,
                entity_id: Some(body.target),
                summary,
            };
            let reason = |code: &str, explanation: String| DecisionReason {
                code: code.to_string(),
                explanation,
            };
            if body.in_range && self.opened_bodies.contains_key(&body.target) {
                self.visited_interacts.insert(body.target);
                self.pending_take = Some(body.target);
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::TakeAll {
                        actor: leader,
                        container: body.target,
                    }],
                    reasons: vec![reason(
                        "loot_body",
                        format!("taking the pack of body {:?}", body.target),
                    )],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(goal(format!("loot body {:?}", body.target))),
                });
            }
            if f.interacting_with(body.target) {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![reason(
                        "open_body_committed",
                        format!("opening body {:?}", body.target),
                    )],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(goal(format!("opening body {:?}", body.target))),
                });
            }
            // A committed round is kept to its end, and an order given meanwhile
            // shows no action yet: it is not given again, and it is no try of
            // the body (three such ticks used to spend all its tries, and the
            // body of the creature that carried what the route needs was left).
            let round_runs = f
                .leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| a.phase == ActionPhase::Committed);
            if round_runs {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![reason(
                        "open_body_waits",
                        format!("a committed round ends before body {:?}", body.target),
                    )],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(goal(format!("opening body {:?}", body.target))),
                });
            }
            *self.opened_bodies.entry(body.target).or_insert(0) += 1;
            self.active_intent = Some(ActiveIntent {
                target: body.target,
                command_name: "interact".to_string(),
                ticks: 0,
            });
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Interact {
                    actor: leader,
                    target: body.target,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![reason(
                    "open_body",
                    format!("opening body {:?}", body.target),
                )],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(goal(format!("opening body {:?}", body.target))),
            });
        }
        None
    }

    /// (route-v45) Where a container stands, as the looted set remembers it
    /// across visits of a module (entity handles change on a return).
    pub(super) fn container_spot(
        obs: &Observation<'_>,
        target: EntityId,
    ) -> Option<(String, i64, i64)> {
        obs.snapshot
            .entities
            .iter()
            .find(|e| e.id == target)
            .map(|e| {
                (
                    obs.module.module.clone(),
                    e.position.x_mm / SPOT_MM,
                    e.position.y_mm / SPOT_MM,
                )
            })
    }

    /// (route-v45) Whether the sweep of the module may still go anywhere in it:
    /// the owner loots every container of an area; the bot does so for at most
    /// [`SWEEP_BUDGET_TICKS`] of each visit.
    fn sweep_open(&mut self, obs: &Observation<'_>) -> bool {
        let now = obs.snapshot.tick.0;
        match &self.sweep_start {
            Some((m, _)) if *m == obs.module.module => {}
            _ => self.sweep_start = Some((obs.module.module.clone(), now)),
        }
        self.sweep_start
            .as_ref()
            .is_some_and(|(_, t)| now.saturating_sub(*t) < SWEEP_BUDGET_TICKS)
    }

    /// (route-v45) Priority 7w: every container of the module, at any distance,
    /// before the goal's hints take the party on.
    pub(super) fn rule_sweep_containers(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let module = &f.obs.module.module;
        let passes_by =
            self.goal_direct(module) && !self.goals.as_ref().is_some_and(|g| g.plan.sweeps(module));
        if fight.in_combat || passes_by || !self.sweep_open(f.obs) {
            return None;
        }
        if self.goal_shops_here(&f.obs.module.module) {
            return None;
        }
        self.loot_containers(f, fight, true, None)
    }

    /// (route-v71) The containers a `@loot` hint of the milestone worked on
    /// names, at any distance and on any road.
    pub(super) fn rule_goal_loot(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        // (route-v75) The combat flag alone outlasts a fight, as for the
        // plan's other steps.
        if !fight.engaged.is_empty() || fight.under_fire {
            return None;
        }
        let named = self.goal_loot_targets(f.obs);
        if named.is_empty() {
            return None;
        }
        self.loot_containers(f, fight, true, Some(&named))
    }

    pub(super) fn rule_loot_containers(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        self.loot_containers(f, fight, false, None)
    }

    /// (route-v107) The container the leader has just opened is emptied before
    /// the plan sends the party on: the bag of KotOR II's dead cannok was
    /// opened, the next one hunted, and the part it held never taken.
    pub(super) fn rule_take_opened(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if !fight.engaged.is_empty() || fight.under_fire {
            return None;
        }
        let opened = self.last_completed?;
        if !f.leader_affordances.iter().any(|a| {
            a.target == opened
                && a.kind == EntityKind::Placeable
                && a.open == Some(true)
                && a.in_range
        }) {
            return None;
        }
        let only = BTreeSet::from([opened]);
        self.loot_containers(f, fight, true, Some(&only))
    }

    fn loot_containers(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
        anywhere: bool,
        only: Option<&BTreeSet<EntityId>>,
    ) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let sig = &f.sig;
        let leader_affordances = &f.leader_affordances;
        let member_affordances = &f.member_affordances;
        let member_statuses = &f.member_statuses;
        // (route-v49) Nor while a creature that hit the party lately is
        // alive: the Sith governor dropped out of the hostile list for a
        // moment and the leader went for a container mid-fight. (The
        // leader's own combat flag outlasts the fight: holding the loot on it
        // let the bodies fade.)
        let under_fire = fight.under_fire || self.hit_by_living(f.obs);
        // (route-v58) A container proved out of reach in this world state
        // (the core found no path: a shut door between) first has the nearest
        // shut door near the leader tried, once per world state and
        // door; not one that leads to another module. One after another the
        // containers had each cost the approach timeout (KotOR II's Peragus
        // dormitories, entered by the airlock with its inner door shut).
        if let Some(dec) = self.door_before_loot(f) {
            return Some(dec);
        }
        // (route-v69) Cut off from this module's containers: each one more
        // costs the approach timeout, and a dozen the run. They wait until a
        // door opens or something is reached.
        if self.loot_misses >= LOOT_MISSES {
            return None;
        }
        // (route-v45) A far container guarded by a living hostile is left to
        // the fight: the sweep is not a way into one (the rancor stands by
        // its pile).
        // (route-v90) One the plan names is fetched all the same: the enemy
        // may stand on a gallery above it.
        let hostiles_at: Vec<Position> = if anywhere && only.is_none() {
            leader_affordances
                .iter()
                .filter(|a| a.hostile == Some(true))
                .filter_map(|a| {
                    obs.snapshot
                        .entities
                        .iter()
                        .find(|e| e.id == a.target && !e.dead)
                        .map(|e| e.position)
                })
                .collect()
        } else {
            Vec::new()
        };
        let guarded = |target: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == target)
                .is_some_and(|c| {
                    hostiles_at.iter().any(|h| {
                        let (dx, dy) = (h.x_mm - c.position.x_mm, h.y_mm - c.position.y_mm);
                        dx * dx + dy * dy < SWEEP_GUARD_MM * SWEEP_GUARD_MM
                    })
                })
        };
        // (route-v46) Nor is the sweep a way to a creature whose talk can end
        // in a fight it would win: its own triggers start that talk when the
        // party walks by (a bounty hunter behind a locked door).
        let risky_at: Vec<Position> = {
            let fighters = self.fight_opener_entities(obs);
            let party_hp = Self::party_max_hp(obs, member_statuses);
            let mut out = Vec::new();
            for who in &fighters {
                // A hostile is the guard rule's; a member is no stranger.
                if self.hostile_ids.contains(who) || obs.snapshot.control.party.contains(who) {
                    continue;
                }
                let Some(e) = obs
                    .snapshot
                    .entities
                    .iter()
                    .find(|e| e.id == *who && !e.dead)
                else {
                    continue;
                };
                if self.talk_waits(*who, &fighters, party_hp) {
                    out.push(e.position);
                }
            }
            out
        };
        let near_risky = |target: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == target)
                .is_some_and(|c| {
                    risky_at.iter().any(|h| {
                        let (dx, dy) = (h.x_mm - c.position.x_mm, h.y_mm - c.position.y_mm);
                        dx * dx + dy * dy < SWEEP_GUARD_MM * SWEEP_GUARD_MM
                    })
                })
        };
        // Priority 8: Loot accessible containers in line of sight or nearby
        let mut containers: Vec<&&Affordance> = leader_affordances
            .iter()
            .filter(|aff| {
                aff.kind == EntityKind::Placeable
                    && only.is_none_or(|o| o.contains(&aff.target))
                    && !under_fire
                    && !self.visited_interacts.contains(&aff.target)
                    // (route-v102) Nor one a script keeps the leader from.
                    && !self.door_kept_off(aff.target)
                    // (route-v51) One the leader found no path to waits for
                    // the world to change (a door opening).
                    && !self.pathless_targets.contains(&(sig.clone(), aff.target))
                    // (route-v113) Nor one it found none to time after time:
                    // each world state opened them all again, and the walks
                    // across KotOR II's Ravager cost a run its time.
                    && (only.is_some()
                        || self
                            .pathless_tries
                            .get(&aff.target)
                            .is_none_or(|n| *n < PATHLESS_TRIES))
                    && !self
                        .unreached_placeables
                        .contains(&(sig.open_doors.clone(), aff.target))
                    // (route-v52) Not beside a living creature that bursts.
                    && !obs
                        .snapshot
                        .entities
                        .iter()
                        .find(|e| e.id == aff.target)
                        .is_some_and(|c| self.near_living_burst(obs, c.position, LOOT_BURST_EXTRA_MM))
                    && aff.unavailable.is_none()
                    && !self.goal_put_target(obs, aff.target)
                    && (aff.action == Some(DefaultAction::Open)
                        || aff.action == Some(DefaultAction::OpenContainer)
                        || aff.action == Some(DefaultAction::Close)
                        || aff.open == Some(true))
                    && (anywhere || aff.line_of_sight == Some(true) || aff.distance_mm < 10000)
                    && Self::container_spot(obs, aff.target)
                        .is_none_or(|s| !self.looted_spots.contains(&s))
                    && !(anywhere
                        && aff.line_of_sight != Some(true)
                        && aff.distance_mm >= 10000
                        && guarded(aff.target))
                    && !(aff.line_of_sight != Some(true) && near_risky(aff.target))
            })
            .collect();

        if !containers.is_empty() {
            containers.sort_by_key(|aff| (aff.distance_mm, aff.target));
            let cont = containers[0];

            if cont.open == Some(true) {
                if cont.in_range {
                    self.visited_interacts.insert(cont.target);
                    self.pending_take = Some(cont.target);
                    self.close_due = Some(cont.target);
                    if let Some(s) = Self::container_spot(obs, cont.target) {
                        self.looted_spots.insert(s);
                    }
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::TakeAll {
                            actor: leader,
                            container: cont.target,
                        }],
                        reasons: vec![DecisionReason {
                            code: "loot_container".to_string(),
                            explanation: format!("looting container {:?}", cont.target),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "loot".to_string(),
                            target_node: None,
                            entity_id: Some(cont.target),
                            summary: format!("loot {:?}", cont.target),
                        }),
                    });
                } else if f.interacting_with(cont.target) {
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: Vec::new(),
                        reasons: vec![DecisionReason {
                            code: "approach_container_committed".to_string(),
                            explanation: format!("approaching container {:?}", cont.target),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "loot".to_string(),
                            target_node: None,
                            entity_id: Some(cont.target),
                            summary: format!("approaching container {:?}", cont.target),
                        }),
                    });
                } else {
                    self.active_intent = Some(ActiveIntent {
                        target: cont.target,
                        command_name: "interact".to_string(),
                        ticks: 0,
                    });
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::Interact {
                            actor: leader,
                            target: cont.target,
                            queue: QueueMode::Replace,
                        }],
                        reasons: vec![DecisionReason {
                            code: "approach_container".to_string(),
                            explanation: format!("approaching container {:?}", cont.target),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "loot".to_string(),
                            target_node: None,
                            entity_id: Some(cont.target),
                            summary: format!("approaching container {:?}", cont.target),
                        }),
                    });
                }
            } else if cont.locked == Some(true) {
                let ctx = LockEvaluationContext {
                    leader,
                    target: cont.target,
                    affordances: leader_affordances,
                    member_statuses,
                    member_affordances,
                };
                if let Some(dec) = self.handle_locked_object(obs, sig, ctx) {
                    return Some(dec);
                }
            } else if f.interacting_with(cont.target) {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "open_container_committed".to_string(),
                        explanation: format!("opening container {:?}", cont.target),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "loot".to_string(),
                        target_node: None,
                        entity_id: Some(cont.target),
                        summary: format!("opening container {:?}", cont.target),
                    }),
                });
            } else {
                self.active_intent = Some(ActiveIntent {
                    target: cont.target,
                    command_name: "interact".to_string(),
                    ticks: 0,
                });
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Interact {
                        actor: leader,
                        target: cont.target,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "open_container".to_string(),
                        explanation: format!("opening container {:?}", cont.target),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "loot".to_string(),
                        target_node: None,
                        entity_id: Some(cont.target),
                        summary: format!("opening container {:?}", cont.target),
                    }),
                });
            }
        }
        None
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Graph-directed goals, exploration, the hunt for what is left, and the idle wait.

use super::*;

impl RoutePolicy {
    pub(super) fn evaluate_graph_candidates(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        sig: &ProgressSignature,
        affordances: &[&Affordance],
        member_statuses: &BTreeMap<EntityId, &CharacterStatusView>,
        member_affordances: &BTreeMap<EntityId, Vec<&Affordance>>,
    ) -> Option<Decision> {
        let leader_pos = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == leader)
            .map(|e| e.position)
            .unwrap_or_else(|| Position::new(0, 0, 0));

        let mut candidates: Vec<(u32, u32, u64, NodeId, EntityId, String)> = Vec::new();
        let mark = (!self.idle_visit_marks.is_empty())
            .then(|| self.progress_mark(&obs.snapshot.control.party));
        let plot = self.plot_mark(&obs.snapshot.control.party);
        let shut_openers = self.shut_door_openers(obs, affordances);
        self.update_gate_writers(obs, &shut_openers);
        let way_on = self.update_way_on(obs, &plot);
        // (route-v69) A way on is there but shut: each unused placeable that
        // opens a closed door of the module by script gets one try before
        // the leader goes back the way it came.
        let way_on_shut = !way_on && self.has_tried_way_on(obs);
        let openers = if way_on_shut {
            self.closed_door_openers(obs)
        } else {
            BTreeSet::new()
        };
        let mut unused: BTreeSet<EntityId> = BTreeSet::new();
        let mut ways_back: BTreeSet<EntityId> = BTreeSet::new();
        self.ensure_door_targets(obs);
        let mut wanted_carriers: BTreeSet<NodeId> = self
            .item_holders
            .iter()
            .filter(|(tag, _)| !self.held_tags.contains(*tag) && !self.ever_held.contains(*tag))
            .flat_map(|(_, holders)| holders.iter().copied())
            .collect();
        // A merchant is a goal while the pack holds few healing units and the
        // party has credits (policy v15).
        if self.wants_store() {
            wanted_carriers.extend(self.store_openers.iter().copied());
        }

        // A trip to another module (policy v17): with no carrier of a wanted
        // item and no merchant in this module, a door that leads nearer to a
        // module that has one is a goal, for at most SEEK_CHANGE_BUDGET module
        // changes in the run.
        self.seek_active = false;
        // (route-v71) Nor anything else on a road the plan calls open, but
        // what opens a door that is shut.
        let direct = self.goal_direct(&obs.module.module);
        if direct {
            wanted_carriers.clear();
        }
        // (route-v87) On such a road the door or trigger that leads nearer by
        // the fewest links is the goal, before the module's plot triggers and
        // also when it is the way the party came.
        let road = direct.then(|| self.road_plan(&obs.module.module)).flatten();
        let seek = if road.is_some() {
            road
        } else if wanted_carriers.is_empty() && !direct {
            self.seek_plan(&obs.module.module)
        } else {
            None
        };

        // (route-v153) A module to finish is not left while it is the goal.
        let ways_out = if self.goal_stays(&obs.module.module) {
            self.ways_out(obs)
        } else {
            BTreeSet::new()
        };
        let chain_here = self.chain_site_here(obs);
        let mut seek_door_seen = false;
        // (route-v65) Why a candidate is a goal of this module, for the record.
        let mut why: BTreeMap<NodeId, &'static str> = BTreeMap::new();
        // (route-v46) A creature off the route whose talk can end in a fight
        // it would win waits, as a side talk does.
        let fighters = self.fight_opener_entities(obs);
        let party_hp = Self::party_max_hp(obs, member_statuses);
        // (route-v80) How often each door of this module was gone through.
        let here = format!("transition:{}/", obs.module.module);
        let mut taken: BTreeMap<EntityId, u32> = BTreeMap::new();
        for (node, n) in &self.ways_taken {
            if obs.graph.name(*node).starts_with(&here) {
                for ent in self.binder.resolve_node(obs.graph, *node, obs.module) {
                    let count = taken.entry(ent).or_default();
                    *count = (*count).max(*n);
                }
            }
        }
        for node_id in self.module_nodes.clone() {
            let name = obs.graph.name(node_id);
            // The map has been answered: a console is no goal any more.
            if self.galaxy_answered && self.galaxy_consoles.contains(&node_id) {
                continue;
            }

            // What carries an item the route's scripts read from a slot, and
            // that the leader does not hold, comes before the rest (v13).
            // (route-v65) Not by a failed route or a blocked way in.
            let seeks_door = seek.as_ref().is_some_and(|(hops, here)| {
                name.starts_with("transition:")
                    && !self.is_failed_route(node_id)
                    && self
                        .transition_targets
                        .get(&node_id)
                        .and_then(|t| hops.get(t))
                        .is_some_and(|d| d < here)
            });
            seek_door_seen |= seeks_door && !direct;
            // (route-v62) A condition-chain site comes before every other
            // goal of the module (a door that leads on included; see below).
            let reason = if self.chain_sites.contains(&node_id) {
                Some("chain site")
            } else if wanted_carriers.contains(&node_id) {
                Some("wanted carrier")
            } else if seeks_door {
                Some(if direct { "direct road" } else { "seek trip" })
            } else if shut_openers.contains(&node_id) {
                Some("shut-door opener")
            } else if self.pending_gate_writers.contains(&node_id) && !direct {
                Some("gate writer")
            } else {
                None
            };
            if let Some(r) = reason {
                why.insert(node_id, r);
            }
            let dist_to_dest = if reason.is_some() {
                0
            } else {
                self.destination_distances
                    .get(&node_id)
                    .copied()
                    .unwrap_or(u32::MAX)
            };
            // (route-v63) A failed route or a blocked way in is no goal for
            // any reason; the distances already leave it out.
            let dist_to_dest = if name.starts_with("transition:") && self.is_failed_route(node_id) {
                u32::MAX
            } else {
                dist_to_dest
            };
            // (route-v66) The way back to the module just left waits, for a
            // trip too, while a way on is untried: the graph may think the way
            // back is shorter, but the leader has just come from there.
            let dist_to_dest = if way_on
                && !(direct && seeks_door)
                && dist_to_dest != u32::MAX
                && name.starts_with("transition:")
                && self.transition_targets.get(&node_id) == Some(&self.previous_module)
            {
                u32::MAX - 1
            } else {
                dist_to_dest
            };
            // (route-v64) A plot trigger is crossed before the module is left:
            // after the goals of the module, before its ways out.
            let dist_to_dest =
                if self.plot_triggers.contains(&node_id) && !self.plot_exits.contains(&node_id) {
                    dist_to_dest.min(1)
                } else {
                    dist_to_dest
                };
            let dist_to_dest = if chain_here && !self.chain_sites.contains(&node_id) {
                dist_to_dest.max(1)
            } else {
                dist_to_dest
            };
            let handles = self.binder.resolve_node(obs.graph, node_id, obs.module);

            for ent in handles {
                if ways_out.contains(&ent) {
                    continue;
                }
                let ent_view = obs.snapshot.entities.iter().find(|e| e.id == ent);
                let is_open = ent_view.is_some_and(|e| e.open == Some(true));
                let is_dead = ent_view.is_some_and(|e| e.dead);
                let is_interactable_kind = ent_view.is_some_and(|e| {
                    matches!(
                        e.kind,
                        EntityKind::Door | EntityKind::Placeable | EntityKind::Creature
                    )
                });

                let is_door = ent_view.is_some_and(|e| e.kind == EntityKind::Door);
                let is_transition = name.starts_with("transition:");
                // (route-v52) A transition trigger is a candidate too: the
                // leader walks into it, up to TRIGGER_WALKS times a visit.
                let is_trigger = ent_view.is_some_and(|e| e.kind == EntityKind::Trigger);
                // (route-v64) So is a trigger that opens a door still shut
                // (a creature it spawns opens the door when it dies).
                let opener_trigger = shut_openers.contains(&node_id);
                let plot_trigger = self.plot_triggers.contains(&node_id);
                // (route-v68) And a trigger whose script leaves the module,
                // when that is the way to the destination.
                let exit_trigger = self.exit_triggers.contains(&node_id);
                let walks = self.walked_triggers.get(&ent).copied().unwrap_or(0);
                if is_trigger
                    && ((!is_transition && !opener_trigger && !plot_trigger && !exit_trigger)
                        || dist_to_dest == u32::MAX
                        || walks >= TRIGGER_WALKS
                        || (plot_trigger
                            && !opener_trigger
                            && !exit_trigger
                            && walks >= PLOT_TRIGGER_WALKS)
                        // (route-v77) Nor one walked into on an earlier
                        // visit with the plot as it is, a way out or not.
                        || (plot_trigger
                            && !opener_trigger
                            && walks == 0
                            && (self.plot_walks.get(&node_id) == Some(&plot)
                                || (!exit_trigger && self.plot_exits.contains(&node_id)))))
                {
                    continue;
                }
                // (route-v29) In the module it is heading for, the explorer
                // does not leave by an object it found to be an exit (a lift
                // door on arrival would ride straight back).
                if obs.module.module == self.destination_module && self.obj_exits.contains(name) {
                    continue;
                }
                if self.goal_holds_back(obs, ent) {
                    continue;
                }
                let already_talked = self.visited_talks.iter().any(|(_, t)| t == &ent);
                if !(is_interactable_kind || is_trigger)
                    || (!is_transition && is_open)
                    || is_dead
                    // (route-v55) A placeable whose conversation is held
                    // again (a console mid-puzzle) is used again.
                    || (!is_door
                        && self.visited_interacts.contains(&ent)
                        && !(self.retalk.contains_key(&ent)
                            && ent_view.is_some_and(|e| e.kind == EntityKind::Placeable)))
                    || (already_talked && ent_view.is_some_and(|e| e.kind == EntityKind::Creature))
                    || (ent_view.is_some_and(|e| e.kind == EntityKind::Creature)
                        && self.talk_is_spent(obs, ent))
                    || self.unreachable_targets.contains(&(sig.clone(), ent))
                {
                    continue;
                }
                if dist_to_dest == u32::MAX
                    && ent_view.is_some_and(|e| e.kind == EntityKind::Creature)
                    && self.talk_waits(ent, &fighters, party_hp)
                {
                    continue;
                }

                let mut attempts = self
                    .attempts_per_signature
                    .get(&(sig.clone(), name.to_string()))
                    .copied()
                    .unwrap_or(0);
                // A door into a module whose last visit changed nothing, with
                // nothing changed since, goes behind every other goal (v12).
                let mut dist_to_dest = dist_to_dest;
                // (route-v51) The door's own object node too, not only its
                // transition: the loop went out by the object.
                let door_target = if is_transition {
                    self.transition_targets.get(&node_id).cloned()
                } else {
                    self.door_targets
                        .as_ref()
                        .and_then(|m| m.get(&ent).cloned())
                };
                if way_on_shut {
                    if door_target.as_ref() == Some(&self.previous_module) {
                        ways_back.insert(ent);
                    } else if openers.contains(&node_id)
                        && ent_view.is_some_and(|e| e.kind == EntityKind::Placeable)
                        && !self.placeable_uses.contains_key(&ent)
                    {
                        unused.insert(ent);
                    }
                }
                if let Some(target) = door_target
                    && ((self.idle_visit_marks.get(&target) == mark.as_ref() && mark.is_some())
                        || self.loop_spent(&target, &plot))
                {
                    dist_to_dest = u32::MAX;
                    // (route-v80) Of two doors into it, the one gone through
                    // less often: the other may lead to another part of the
                    // module (a depot's upper and lower floor).
                    attempts += 1000 + taken.get(&ent).copied().unwrap_or(0);
                }

                let ent_pos = obs
                    .snapshot
                    .entities
                    .iter()
                    .find(|e| e.id == ent)
                    .map(|e| e.position)
                    .unwrap_or(leader_pos);

                let dx = leader_pos.x_mm - ent_pos.x_mm;
                let dy = leader_pos.y_mm - ent_pos.y_mm;
                let dist_from_leader =
                    u64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(u64::MAX);

                candidates.push((
                    dist_to_dest,
                    attempts,
                    dist_from_leader,
                    node_id,
                    ent,
                    name.to_string(),
                ));
            }
        }

        for (dist, .., ent, _) in &mut candidates {
            if unused.contains(ent) {
                *dist = (*dist).min(u32::MAX - 2);
            } else if !unused.is_empty() && ways_back.contains(ent) {
                *dist = (*dist).max(u32::MAX - 1);
            }
        }

        self.seek_active = seek_door_seen;
        if candidates.is_empty() {
            return None;
        }

        candidates.sort();
        // The nearest candidate that can still be acted on (policy v11): a
        // locked one whose every way open is spent (a guard that wants an
        // item, a door only a script opens) is skipped, and the next goal
        // takes its turn instead of the bot waiting at it for ever.
        for (_best_dist, _best_attempts, _dist_from_leader, node_id, best_ent, best_name) in
            candidates.clone()
        {
            // If already interacting with candidate, wait
            let is_already_interacting = member_statuses
                .get(&leader)
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| {
                    a.kind == ActionKind::Interact
                        && a.target == Some(ActionTargetView::Entity(best_ent))
                });

            if is_already_interacting {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "approach_candidate_committed".to_string(),
                        explanation: format!("approaching candidate `{best_name}`"),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: Some(format!("{:?}", node_id)),
                        entity_id: Some(best_ent),
                        summary: "approaching candidate".to_string(),
                    }),
                });
            }

            // Check if locked
            let is_locked = affordances
                .iter()
                .any(|a| a.target == best_ent && a.locked == Some(true));
            if is_locked {
                let ctx = LockEvaluationContext {
                    leader,
                    target: best_ent,
                    affordances,
                    member_statuses,
                    member_affordances,
                };
                if let Some(decision) = self.handle_locked_object(obs, sig, ctx) {
                    return Some(decision);
                }
                // Every way open is spent: a trip does not plan through this
                // door until the world has changed.
                if let Some(target) = self.transition_targets.get(&node_id) {
                    self.shut_links.insert(
                        (obs.module.module.clone(), target.clone()),
                        self.world_epoch,
                    );
                    // (route-v61) And the route through it failed.
                    let known = self.is_failed_route(node_id);
                    self.mark_dead_route(node_id);
                    // (route-v69) The order was made while this was a way
                    // on: with it shut, what opens a door comes before the
                    // way back. (Once: the mark is there the next time.)
                    if !known
                        && self.is_failed_route(node_id)
                        && (!self.closed_door_openers(obs).is_empty()
                            || self.untried_door(obs, leader).is_some())
                    {
                        return self.evaluate_graph_candidates(
                            obs,
                            leader,
                            sig,
                            affordances,
                            member_statuses,
                            member_affordances,
                        );
                    }
                }
                continue;
            }

            // (route-v85) Nor back the way the party came while a shut door
            // here was never tried: the door rules see only those near the
            // leader or in sight, and the looting had led it away from one.
            if way_on_shut
                && ways_back.contains(&best_ent)
                && let Some(door) = self.untried_door(obs, leader)
            {
                self.doors_before_back.insert(door);
                self.active_intent = Some(ActiveIntent {
                    target: door,
                    command_name: "door".to_string(),
                    ticks: 0,
                });
                return Some(Decision {
                    commands: vec![CoreCommand::Interact {
                        actor: leader,
                        target: door,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "door_before_back".to_string(),
                        explanation: format!(
                            "the way on is shut and {door:?} was never tried: before going back"
                        ),
                    }],
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: None,
                        entity_id: Some(door),
                        summary: format!("open door {door:?}"),
                    }),
                    ..Decision::default()
                });
            }

            // (route-v75) Not out while the plan has steps left here.
            if best_name.starts_with("transition:") && self.renew_plan_steps(obs) {
                return Some(Decision {
                    reasons: vec![DecisionReason {
                        code: "plan_steps_left".to_string(),
                        explanation: "the plan has steps left in this module; trying them again"
                            .to_string(),
                    }],
                    ..Decision::default()
                });
            }

            // (route-v52) A transition trigger is walked into.
            if let Some(poly) = obs.module.polygons.iter().find(|p| p.entity == best_ent) {
                *self.walked_triggers.entry(best_ent).or_default() += 1;
                // (route-v61) A trigger walked into as often as allowed
                // without leaving is a route that failed.
                if best_name.starts_with("transition:")
                    && self.walked_triggers.get(&best_ent).copied().unwrap_or(0) >= TRIGGER_WALKS
                {
                    self.mark_dead_route(node_id);
                }
                let Some(target) = trigger_stand_point(&poly.points, &obs.module.walkmesh) else {
                    continue;
                };
                self.explore_walk = Some((target, obs.snapshot.tick.0));
                self.transition_walk = true;
                self.walk_try = Some((best_ent, node_id));
                if self.plot_triggers.contains(&node_id) {
                    self.plot_walks.insert(node_id, plot.clone());
                    self.last_plot_walk = Some((node_id, obs.snapshot.tick.0));
                }
                self.walk_reissues = 0;
                return Some(Decision {
                    commands: vec![CoreCommand::MoveIntent {
                        entity: leader,
                        target,
                    }],
                    reasons: vec![DecisionReason {
                        code: "walk_transition_trigger".to_string(),
                        explanation: format!("walking into the trigger `{best_name}`"),
                    }],
                    goal: Some(GoalInfo {
                        kind: "explore".to_string(),
                        target_node: Some(best_name),
                        entity_id: Some(best_ent),
                        summary: "walking into a transition trigger".to_string(),
                    }),
                    ..Decision::default()
                });
            }

            let is_creature = obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == best_ent && e.kind == EntityKind::Creature);
            if is_creature {
                self.visited_interacts.insert(best_ent);
            }
            let is_placeable = obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == best_ent && e.kind == EntityKind::Placeable);
            if is_placeable
                && let Some(best) = self.console_lead(obs, leader, member_statuses, best_ent)
            {
                return Some(Decision {
                    commands: vec![CoreCommand::SetLeader { actor: best }],
                    reasons: vec![DecisionReason {
                        code: "console_lead".to_string(),
                        explanation: format!("{best:?} is better at what `{best_name}` checks"),
                    }],
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: Some(best_name),
                        entity_id: Some(best_ent),
                        summary: "the best at the skill leads".to_string(),
                    }),
                    ..Decision::default()
                });
            }
            if is_placeable {
                // (route-v79) Leave to use it again is for one use, as with a
                // talk: a vehicle that only barks was used for ever.
                self.retalk.remove(&best_ent);
                let uses = self.placeable_uses.entry(best_ent).or_default();
                *uses += 1;
                if *uses >= MAX_PLACEABLE_USES {
                    self.visited_interacts.insert(best_ent);
                }
            }

            if self.pending_gate_writers.contains(&node_id) {
                self.writers_ordered.insert(node_id);
            }

            self.active_intent = Some(ActiveIntent {
                target: best_ent,
                command_name: "interact".to_string(),
                ticks: 0,
            });
            self.last_candidate = Some((best_ent, best_name.clone()));
            // (route-v61) A transition ordered again and again without
            // leaving is a route that failed.
            if best_name.starts_with("transition:") {
                self.last_transition = Some(node_id);
            } else if let Some(way) = self.module_nodes.iter().copied().find(|n| {
                // (route-v80) A door's own object node is the same way out.
                obs.graph.name(*n).starts_with("transition:")
                    && self
                        .binder
                        .resolve_node(obs.graph, *n, obs.module)
                        .contains(&best_ent)
            }) {
                self.last_transition = Some(way);
            }
            if best_name.starts_with("transition:") {
                let orders = self.transition_orders.entry(node_id).or_default();
                *orders += 1;
                if *orders >= TRANSITION_GIVE_UP_ORDERS {
                    self.mark_dead_route(node_id);
                }
            }

            // Normal interaction
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Interact {
                    actor: leader,
                    target: best_ent,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![DecisionReason {
                    code: "interact_candidate".to_string(),
                    explanation: format!("interacting with candidate `{best_name}`"),
                }],
                candidates: candidates
                    .iter()
                    .take(5)
                    .map(|(d, att, dist_lead, node, ent, name)| CandidateScore {
                        target: name.clone(),
                        entity_id: Some(*ent),
                        score: i64::from(*d),
                        detail: match why.get(node) {
                            Some(w) => format!("attempts={att}, dist_leader={dist_lead}mm, {w}"),
                            None => format!("attempts={att}, dist_leader={dist_lead}mm"),
                        },
                    })
                    .collect(),
                chosen_action: Some(ChosenAction {
                    name: "interact".to_string(),
                    target_node: Some(best_name),
                    entity_id: Some(best_ent),
                    command: None,
                }),
                goal: Some(GoalInfo {
                    kind: "interact".to_string(),
                    target_node: Some(format!("{:?}", node_id)),
                    entity_id: Some(best_ent),
                    summary: "interact with candidate".to_string(),
                }),
            });
        }
        None
    }

    /// (route-v52) Holds a walk into a transition trigger out of combat, as an
    /// in-flight interaction holds (door clicks and barks cut it short).
    pub(super) fn rule_transition_walk(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if !self.transition_walk {
            return None;
        }
        // A fight with a foe in reach comes first; the combat flag alone
        // (it outlasts a fight) does not stop the walk.
        if fight.in_combat && !fight.engaged.is_empty() {
            return None;
        }
        let hold = self.explore_walk_on(f.obs, f.leader);
        if hold.is_none() {
            self.transition_walk = false;
        }
        hold
    }

    /// (route-v76) A fight cuts the walk to a trigger short: it was no try.
    /// Three fights on the way to the only exit had made it a failed route.
    pub(super) fn walk_cut_short(&mut self) {
        let Some((trigger, route)) = self.walk_try.take() else {
            return;
        };
        self.plot_walks.remove(&route);
        self.last_plot_walk = None;
        if let Some(n) = self.walked_triggers.get_mut(&trigger) {
            *n = n.saturating_sub(1);
        }
        if self.dead_routes.remove(&route) {
            self.dead_dirty = true;
        }
    }

    /// (route-v85) So does a conversation on the way to another module, up to
    /// [`TALK_CUTS`] times a visit: a terminal that started its talk again
    /// each time the leader left it had made the only way on a failed route.
    pub(super) fn walk_talked_short(&mut self) {
        let Some((trigger, route)) = self.walk_try else {
            return;
        };
        if self.explore_walk.is_none()
            || self.plot_triggers.contains(&route)
            || self.exit_triggers.contains(&route)
        {
            return;
        }
        let cuts = self.talk_cuts.entry(trigger).or_default();
        *cuts += 1;
        if *cuts <= TALK_CUTS {
            self.walk_cut_short();
        }
    }

    /// (route-v84) A door a script opens may have shut the way to an exit given
    /// up after [`TRIGGER_WALKS`] walks: that exit is tried again, once for
    /// each such door in a visit. KotOR II's fuel depot: the bot walked at the
    /// hangar exit while a force field shut it, and after the console had
    /// opened the field it went back the way it came. A door the party opens
    /// by hand does not count: those are opened all the time while exploring,
    /// and an exit the story keeps shut was walked at again after each.
    pub(super) fn renew_exits_given_up(&mut self, obs: &Observation<'_>, door: EntityId) {
        let is_door = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == door && e.kind == EntityKind::Door);
        if !is_door || !self.doors_renewed.insert(door) {
            return;
        }
        let spent: Vec<EntityId> = self
            .walked_triggers
            .iter()
            .filter(|(_, walks)| **walks >= TRIGGER_WALKS)
            .map(|(trigger, _)| *trigger)
            .collect();
        if spent.is_empty() {
            return;
        }
        let exits: Vec<NodeId> = self
            .module_nodes
            .iter()
            .copied()
            .filter(|n| obs.graph.name(*n).starts_with("transition:"))
            .collect();
        for node in exits {
            for trigger in self.binder.resolve_node(obs.graph, node, obs.module) {
                if spent.contains(&trigger) {
                    self.walked_triggers.remove(&trigger);
                    if self.dead_routes.remove(&node) {
                        self.dead_dirty = true;
                    }
                }
            }
        }
    }

    /// (route-v85) The nearest shut door of the module that leads to no other
    /// module and that nobody clicked on this visit.
    fn untried_door(&self, obs: &Observation<'_>, leader: EntityId) -> Option<EntityId> {
        let here = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == leader)?
            .position;
        let leads = self.door_targets.as_ref();
        obs.snapshot
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Door && !e.dead && e.open != Some(true))
            .filter(|e| leads.is_none_or(|m| !m.contains_key(&e.id)))
            .filter(|e| !self.doors_before_back.contains(&e.id))
            .filter(|e| !self.lock_tries.keys().any(|(_, t)| *t == e.id))
            .filter(|e| !self.goal_holds_back(obs, e.id))
            .min_by_key(|e| {
                let (dx, dy) = (e.position.x_mm - here.x_mm, e.position.y_mm - here.y_mm);
                (dx * dx + dy * dy, e.id)
            })
            .map(|e| e.id)
    }

    /// Goes on walking to the trigger last chosen, until the leader is there or
    /// the time is up. A rule that fired in between has not cancelled the walk
    /// for good: the order is given again if the leader stands idle.
    fn explore_walk_on(&mut self, obs: &Observation<'_>, leader: EntityId) -> Option<Decision> {
        let (target, since) = self.explore_walk?;
        let now = obs.snapshot.tick.0;
        let view = obs.snapshot.entities.iter().find(|e| e.id == leader)?;
        let (dx, dy) = (
            view.position.x_mm - target.x_mm,
            view.position.y_mm - target.y_mm,
        );
        // (route-v52) A trigger fires only inside its shape: its walk ends at
        // the stand point itself. (route-v67) That holds for every trigger,
        // and every walk may cross a level.
        let near = dx * dx + dy * dy <= TRIGGER_NEAR_MM * TRIGGER_NEAR_MM;
        if near || now >= since + TRIGGER_WALK_TICKS {
            self.explore_walk = None;
            return None;
        }
        let (ordered, from) = match self.walk_order {
            Some((walk, at, from)) if walk == since => (at, from),
            _ => (since, view.position),
        };
        self.walk_order = Some((since, ordered, from));
        let commands = if view.target.is_none() {
            // (route-v52) An order that does not take (no path: the way is
            // shut) is given a few times, then the walk ends. (route-v85) One
            // that ran out of time without getting the leader on is not given
            // again: the way is blocked, and each order takes three seconds
            // to find that out (ADR-0015 amendment 27).
            // Against a shut door the leader slides a few metres to and fro, so what
            // counts is whether the order came nearer to its end.
            let (mx, my) = (
                view.position.x_mm - from.x_mm,
                view.position.y_mm - from.y_mm,
            );
            let away = |p: Position| {
                let (x, y) = (p.x_mm - target.x_mm, p.y_mm - target.y_mm);
                (x * x + y * y).isqrt()
            };
            let blocked = now >= ordered + WALK_BLOCKED_TICKS
                && mx * mx + my * my <= WALK_SLIDE_MM * WALK_SLIDE_MM
                && away(view.position) + TRIGGER_NEAR_MM > away(from);
            self.walk_order = Some((since, now, view.position));
            self.walk_reissues += 1;
            if blocked || self.walk_reissues > WALK_REISSUES {
                self.explore_walk = None;
                self.transition_walk = false;
                return None;
            }
            vec![CoreCommand::MoveIntent {
                entity: leader,
                target,
            }]
        } else {
            Vec::new()
        };
        Some(Decision {
            commands,
            reasons: vec![DecisionReason {
                code: "explore_walk".to_string(),
                explanation: "walking to the trigger chosen".to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "explore".to_string(),
                target_node: None,
                entity_id: None,
                summary: "walking to a trigger".to_string(),
            }),
            ..Decision::default()
        })
    }

    pub(super) fn evaluate_exploration(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
    ) -> Option<Decision> {
        if let Some(hold) = self.explore_walk_on(obs, leader) {
            return Some(hold);
        }
        // (route-v153) Every zone of a module to finish but the ways out.
        let ways_out = if self.goal_stays(&obs.module.module) {
            self.ways_out(obs)
        } else {
            BTreeSet::new()
        };
        for poly in &obs.module.polygons {
            if self.visited_triggers.contains(&poly.entity) || ways_out.contains(&poly.entity) {
                continue;
            }
            if poly.points.is_empty() {
                continue;
            }
            // A trap the party has detected is not walked into (policy v9),
            // nor (route-v56) a trigger whose scripts hurt (a steam vent).
            if obs.snapshot.traps.iter().any(|t| t.entity == poly.entity)
                || self.hazard_triggers.contains(&poly.entity)
            {
                self.visited_triggers.insert(poly.entity);
                continue;
            }

            self.visited_triggers.insert(poly.entity);
            let Some(target) = trigger_stand_point(&poly.points, &obs.module.walkmesh) else {
                continue;
            };
            self.explore_walk = Some((target, obs.snapshot.tick.0));
            self.walk_reissues = 0;
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::MoveIntent {
                    entity: leader,
                    target,
                }],
                reasons: vec![DecisionReason {
                    code: "explore_trigger".to_string(),
                    explanation: format!("exploring trigger {:?}", poly.entity),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "explore".to_string(),
                    target_node: None,
                    entity_id: Some(poly.entity),
                    summary: "explore trigger centroid".to_string(),
                }),
            });
        }

        None
    }

    pub(super) fn rule_hunt_engaged(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        let leader_status = f.leader_status;
        let engaged = &fight.engaged;
        // Priority 8d: Hunt the hostiles that are left. Content counts kills
        // (and gates doors on them), so a hostile out of sight is still the
        // bot's business once nothing nearer asks for it.
        if let Some(target) = self.pick_hostile(engaged) {
            return Some(self.attack_decision(
                f.obs,
                leader,
                target,
                leader_status,
                "hunt_hostile",
            ));
        }
        None
    }

    /// (route-v43) How long nothing has changed: with a goal plan, none of its
    /// facts and not the milestone worked on; without one, no journal entry,
    /// party change, death or experience. Item moves never count (taking from
    /// containers again and again is no progress).
    pub(super) fn stalled_for(&mut self, f: &Frame<'_>) -> u64 {
        let now = f.obs.snapshot.tick.0;
        if self
            .stall_checked
            .is_none_or(|t| now >= t.saturating_add(STALL_CHECK_TICKS))
        {
            // With a plan, its facts (journal, modules first entered, party)
            // are the measure: experience from creatures that come back each
            // visit (the Undercity's rakghouls) is no progress.
            let mark = match self.goals.as_ref() {
                Some(g) => format!("plan {} {:?}", g.progress.facts.size(), g.current),
                None => format!(
                    "{:?}|{}|{}|{}",
                    self.journal_entries,
                    f.obs.snapshot.control.party.len(),
                    self.change_counts[0],
                    self.change_counts[2]
                ),
            };
            if self.stall_mark.as_ref() != Some(&mark) {
                self.stall_mark = Some(mark);
                self.stall_since = now;
            }
            self.stall_checked = Some(now);
        }
        now.saturating_sub(self.stall_since)
    }

    /// (route-v43) Priority 8e: with nothing changed for [`STALL_HUNT_TICKS`],
    /// the hostiles left are hunted before the graph and the explorer.
    pub(super) fn rule_hunt_when_stalled(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        if self.stalled_for(f) < STALL_HUNT_TICKS {
            return None;
        }
        // (route-v77) A way on that was not tried comes before the hunt: on a
        // planet the creatures left stand hundreds of metres away.
        let plot = self.plot_mark(&f.obs.snapshot.control.party);
        if self.has_untried_way_on(f.obs, &plot) {
            return None;
        }
        // (route-v51) Not a creature that bursts, unless the attack is ranged.
        let hostiles: Vec<&Affordance> = fight
            .hostiles
            .iter()
            .copied()
            .filter(|a| self.may_attack(f.obs, f.leader, a.target))
            .collect();
        let target = self.pick_hostile(&hostiles)?;
        Some(self.attack_decision(
            f.obs,
            f.leader,
            target,
            f.leader_status,
            "hunt_when_stalled",
        ))
    }

    pub(super) fn rule_hunt_leftover(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let leader = f.leader;
        let leader_status = f.leader_status;
        let hostiles: Vec<&Affordance> = fight
            .hostiles
            .iter()
            .copied()
            .filter(|a| self.may_attack(f.obs, leader, a.target))
            .collect();
        let hostiles = &hostiles;
        // Priority 10b: the tough hostiles that stayed where they were are
        // hunted last, once the chain has nothing else to offer.
        if let Some(target) = self.pick_hostile(hostiles) {
            return Some(self.attack_decision(
                f.obs,
                leader,
                target,
                leader_status,
                "hunt_hostile",
            ));
        }
        None
    }

    /// Nothing is left to do and something has changed since the module's goals
    /// were last looked at (policy v20): what was spent is looked at once more.
    /// A creature whose last conversation saw the world as it is stays spent.
    pub(super) fn rule_look_again(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let mark = self.progress_mark(&f.obs.snapshot.control.party);
        if self.look_again_mark.as_ref() == Some(&mark) {
            return None;
        }
        self.look_again_mark = Some(mark);
        self.visited_interacts.clear();
        self.visited_talks.clear();
        self.visited_triggers.clear();
        self.unreachable_targets.clear();
        self.pathless_targets.clear();
        Some(Decision {
            reasons: vec![DecisionReason {
                code: "look_again".to_string(),
                explanation: "nothing left to do; looking at this module again".to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "explore".to_string(),
                target_node: None,
                entity_id: None,
                summary: "look at the module again".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// Nothing to do.
    pub(super) fn idle_wait() -> Decision {
        Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::Wait],
            reasons: vec![DecisionReason {
                code: "idle_wait".to_string(),
                explanation: "no active candidates; waiting".to_string(),
            }],
            candidates: Vec::new(),
            chosen_action: None,
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: None,
                summary: "waiting".to_string(),
            }),
        }
    }

    /// Priority 9: Graph-directed candidates
    pub(super) fn rule_graph_candidates(&mut self, f: &Frame<'_>) -> Option<Decision> {
        self.evaluate_graph_candidates(
            f.obs,
            f.leader,
            &f.sig,
            &f.leader_affordances,
            &f.member_statuses,
            &f.member_affordances,
        )
    }

    /// Priority 10: Unvisited reachable exploration
    pub(super) fn rule_explore(&mut self, f: &Frame<'_>) -> Option<Decision> {
        self.evaluate_exploration(f.obs, f.leader)
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Doors: clicking a watched door again and opening the closed ones.

use super::travel::line_crosses;
use super::*;

impl RoutePolicy {
    pub(super) fn rule_door_retry(&mut self, f: &Frame<'_>, fight: &Fight<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let leader_status = f.leader_status;
        let in_combat = fight.in_combat;
        // Priority 8b2: Click a watched door again. Its fail-to-open script
        // tests the world and changes it (a conversation, a counter, the
        // door's own state); when the world changed since the last click, or
        // the script behaved differently, the answer may be different now.
        let leader_busy = leader_status.is_some_and(|s| s.current_action.is_some());
        if !in_combat && !leader_busy {
            let now = obs.snapshot.tick.0;
            // A door into a module whose last visit changed nothing waits with
            // the rest (policy v20): clicked again, it took the party back and
            // forth between two modules.
            let mut spent = self.spent_doors(obs);
            spent.extend(self.failed_route_doors(obs));
            let due: Option<EntityId> = self
                .hook_watch
                .keys()
                .copied()
                .filter(|door| {
                    !spent.contains(door)
                        && !self.goal_holds_back(obs, *door)
                        && obs.snapshot.entities.iter().any(|e| {
                            e.id == *door && e.kind == EntityKind::Door && e.open != Some(true)
                        })
                        && self.hook_retry_due(*door, now)
                })
                .min();
            if let Some(door) = due {
                if f.interacting_with(door) {
                    return Some(Decision {
                        queries: Vec::new(),
                        commands: Vec::new(),
                        reasons: vec![DecisionReason {
                            code: "door_retry_committed".to_string(),
                            explanation: format!("approaching door {door:?} to click it again"),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "interact".to_string(),
                            target_node: None,
                            entity_id: Some(door),
                            summary: format!("approaching door {door:?}"),
                        }),
                    });
                }
                let (epoch, talk) = (self.world_epoch, self.talk_epoch);
                if let Some(watch) = self.hook_watch.get_mut(&door) {
                    watch.issued_tick = Some(now);
                    watch.epoch_at_issue = epoch;
                    watch.talk_at_issue = talk;
                    watch.instructions_changed = false;
                }
                self.active_intent = Some(ActiveIntent {
                    target: door,
                    command_name: "door".to_string(),
                    ticks: 0,
                });
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Interact {
                        actor: leader,
                        target: door,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "door_retry".to_string(),
                        explanation: format!(
                            "the world changed since the last click on {door:?}; clicking it again"
                        ),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: None,
                        entity_id: Some(door),
                        summary: format!("click door {door:?} again"),
                    }),
                });
            }
        }
        None
    }

    /// The closed doors near the leader the door rules may click: in line of
    /// sight or within 10 m, not spent, not unreachable since the world last
    /// changed (unless locked) and not held back by the goal.
    pub(super) fn closed_doors_to_try<'a>(&mut self, f: &Frame<'a>) -> Vec<&'a Affordance> {
        let obs = f.obs;
        let sig = &f.sig;
        let never_opens = RejectReason::CannotInteract(cotoroid_protocol::Unavailable::NotUseable);
        let mut closed_doors: Vec<&'a Affordance> = f
            .leader_affordances
            .iter()
            .copied()
            .filter(|aff| {
                aff.kind == EntityKind::Door
                    && aff.open != Some(true)
                    && (aff.line_of_sight == Some(true) || aff.distance_mm < 10000)
                    && (aff.locked == Some(true) || aff.unavailable.is_none())
                    // (route-v193) A door that is only part of the wall never
                    // opens. Its lock drew the bot off the walk to a lift it
                    // had just been told to take.
                    && aff.unavailable != Some(never_opens)
            })
            .collect();
        let spent = self.spent_doors(obs);
        closed_doors.retain(|aff| !spent.contains(&aff.target));
        // (route-v50) An unlocked door the core called unreachable is left
        // until the world changes (a locked one goes on to the lock rules): the
        // order was given again every tick, each refused at once (KotOR II's
        // Peragus, a door across a gap).
        closed_doors.retain(|aff| {
            aff.locked == Some(true) || !self.pathless_targets.contains(&(sig.clone(), aff.target))
        });
        closed_doors.retain(|aff| !self.goal_holds_back(obs, aff.target));
        closed_doors.retain(|aff| !self.door_kept_off(aff.target));
        closed_doors
    }

    /// (route-v98) A script called the leader's walk to this door off: a
    /// trigger before it throws the party back (KotOR II's kath hounds at
    /// Vogga's). Counted anew once the world changes.
    pub(super) fn note_door_cut(&mut self, door: EntityId) {
        let cuts = self.door_cuts.entry(door).or_insert((self.world_epoch, 0));
        if cuts.0 != self.world_epoch {
            *cuts = (self.world_epoch, 0);
        }
        cuts.1 += 1;
    }

    /// (route-v98) Whether the door is left alone until the world changes.
    pub(super) fn door_kept_off(&self, door: EntityId) -> bool {
        self.door_cuts
            .get(&door)
            .is_some_and(|(epoch, n)| *epoch == self.world_epoch && *n >= MAX_DOOR_CUTS)
    }

    /// (route-v186) The core planned the leader's walk to a door the plan's
    /// hints opened (`goal_go_door`, `goal_hint_door`): noted when that walk
    /// crosses an exit leading no nearer to the module the plan heads for. A
    /// door is picked by its distance alone, and the only one within reach may
    /// lie behind the way back (the academy of KotOR II's Malachor: the bot
    /// ended up two planets away).
    pub(super) fn note_door_walk(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        corners: &[Position],
    ) {
        self.door_walk_leaves = None;
        let Some(door) = self.active_intent.as_ref().map(|i| i.target) else {
            return;
        };
        let picked = |g: &goals::GoalState| g.doors_opened.contains(&door);
        if !self.goals.as_ref().is_some_and(picked) {
            return;
        }
        let Some(start) = obs.snapshot.entities.iter().find(|e| e.id == leader) else {
            return;
        };
        self.ensure_door_targets(obs);
        let hops = |m: &str| self.module_hops.get(m).copied().unwrap_or(u32::MAX);
        let here = hops(&obs.module.module);
        let targets = self.door_targets.as_ref();
        let unwanted = |id: EntityId| {
            targets
                .and_then(|t| t.get(&id))
                .is_some_and(|to| *to != obs.module.module && hops(to) >= here)
        };
        let leaves = obs
            .module
            .polygons
            .iter()
            .filter(|p| unwanted(p.entity))
            .any(|p| {
                let mut from = start.position;
                corners.iter().any(|&to| {
                    let crosses = line_crosses(&p.points, from, to);
                    from = to;
                    crosses
                })
            });
        if leaves {
            self.door_walk_leaves = Some(door);
        }
    }

    /// (route-v186) Stops such a walk where the leader stands. The door counts
    /// as tried, so the next one follows.
    pub(super) fn rule_door_walk_leaves(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let door = self.door_walk_leaves.take()?;
        if !f.interacting_with(door) {
            return None;
        }
        let at = f.obs.snapshot.entities.iter().find(|e| e.id == f.leader)?;
        self.active_intent = None;
        Some(Decision {
            commands: vec![CoreCommand::MoveIntent {
                entity: f.leader,
                target: at.position,
            }],
            reasons: vec![DecisionReason {
                code: "door_walk_leaves".to_string(),
                explanation: format!("the walk to door {door:?} leads out of the module"),
            }],
            goal: Some(GoalInfo {
                kind: "approach".to_string(),
                target_node: None,
                entity_id: Some(door),
                summary: "stopping before a way out".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v98) The doors within [`DOOR_BEFORE_TRIGGER_MM`] of the outline
    /// of a trigger that leads back to the module the party came from, and
    /// (route-v100) those behind it: the straight walk there crosses it.
    fn doors_before_back_trigger(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        if self.previous_module.is_empty() {
            return BTreeSet::new();
        }
        self.ensure_door_targets(obs);
        let targets = self.door_targets.iter().flatten();
        let ways_back: BTreeSet<EntityId> = targets
            .filter(|(_, module)| **module == self.previous_module)
            .map(|(id, _)| *id)
            .collect();
        let outlines: Vec<&[Position]> = obs
            .module
            .polygons
            .iter()
            .filter(|p| ways_back.contains(&p.entity))
            .map(|p| p.points.as_slice())
            .collect();
        let stands = obs.snapshot.control.leader.and_then(|l| {
            let view = obs.snapshot.entities.iter().find(|e| e.id == l)?;
            Some(view.position)
        });
        obs.snapshot
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Door)
            .filter(|e| {
                outlines.iter().any(|points| {
                    let near = points.iter().any(|p| {
                        let (dx, dy) = (e.position.x_mm - p.x_mm, e.position.y_mm - p.y_mm);
                        dx * dx + dy * dy <= DOOR_BEFORE_TRIGGER_MM * DOOR_BEFORE_TRIGGER_MM
                    });
                    near || stands.is_some_and(|from| line_crosses(points, from, e.position))
                })
            })
            .map(|e| e.id)
            .collect()
    }

    /// (route-v58) The click on a shut door that comes before more looting:
    /// [`LOOT_DOOR_AFTER`] containers proved out of reach in this world state
    /// and the leader reached nothing in it (shut in, as in an airlock),
    /// and a shut door (a locked one too: its fail-to-open script may open
    /// it) within 10 m or in sight, that leads nowhere else, lies toward such
    /// a container and is not tried yet in this state. The nearest such door.
    pub(super) fn door_before_loot(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let sig = &f.sig;
        let pos = |id: EntityId| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.position)
        };
        let out_of_reach: Vec<Position> = self
            .pathless_targets
            .iter()
            .filter(|(s, _)| s == sig)
            .filter_map(|(_, t)| {
                obs.snapshot
                    .entities
                    .iter()
                    .find(|e| e.id == *t && e.kind == EntityKind::Placeable)
                    .map(|e| e.position)
            })
            .collect();
        // (route-v85) The click found it locked: the lock is picked or broken
        // now. Left at the click, an easy lock kept the party out of the rest
        // of KotOR II's Harbinger, which it left again.
        // Before the test below: the click itself reached something.
        let locked: Vec<EntityId> = self
            .closed_doors_to_try(f)
            .into_iter()
            .filter(|a| a.locked == Some(true))
            .map(|a| a.target)
            .filter(|d| self.loot_doors_tried.contains(&(sig.clone(), *d)))
            .collect();
        for target in locked {
            let ctx = LockEvaluationContext {
                leader: f.leader,
                target,
                affordances: &f.leader_affordances,
                member_statuses: &f.member_statuses,
                member_affordances: &f.member_affordances,
            };
            if let Some(dec) = self.handle_locked_object(obs, sig, ctx) {
                return Some(dec);
            }
        }
        if out_of_reach.len() < LOOT_DOOR_AFTER || self.reached_states.contains(sig) {
            return None;
        }
        let here = pos(f.leader)?;
        // A door toward one of them: nearer than it, and within 45 degrees
        // of the line to it.
        let toward = |door: Position| {
            let (dx, dy) = (
                (door.x_mm - here.x_mm) as f64,
                (door.y_mm - here.y_mm) as f64,
            );
            let dd = (dx * dx + dy * dy).sqrt();
            out_of_reach.iter().any(|c| {
                let (cx, cy) = ((c.x_mm - here.x_mm) as f64, (c.y_mm - here.y_mm) as f64);
                let cd = (cx * cx + cy * cy).sqrt();
                dd < cd
                    && (dd < 1.0
                        || (dx * cx + dy * cy) / (dd * cd) >= std::f64::consts::FRAC_1_SQRT_2)
            })
        };
        if let Some(door) = self
            .loot_doors_tried
            .iter()
            .find(|(s, d)| s == sig && f.interacting_with(*d))
            .map(|(_, d)| *d)
        {
            return Some(Decision {
                reasons: vec![DecisionReason {
                    code: "door_before_loot_committed".to_string(),
                    explanation: format!("approaching door {door:?}"),
                }],
                goal: Some(GoalInfo {
                    kind: "interact".to_string(),
                    target_node: None,
                    entity_id: Some(door),
                    summary: format!("approaching door {door:?}"),
                }),
                ..Decision::default()
            });
        }
        self.ensure_door_targets(obs);
        let leads_away = self.door_targets.clone().unwrap_or_default();
        let door = self
            .closed_doors_to_try(f)
            .into_iter()
            .filter(|a| !leads_away.contains_key(&a.target))
            .filter(|a| pos(a.target).is_some_and(toward))
            .filter(|a| !self.loot_doors_tried.contains(&(sig.clone(), a.target)))
            .min_by_key(|a| (a.distance_mm, a.target))?
            .target;
        self.loot_doors_tried.insert((sig.clone(), door));
        self.active_intent = Some(ActiveIntent {
            target: door,
            command_name: "door".to_string(),
            ticks: 0,
        });
        Some(Decision {
            commands: vec![CoreCommand::Interact {
                actor: f.leader,
                target: door,
                queue: QueueMode::Replace,
            }],
            reasons: vec![DecisionReason {
                code: "door_before_loot".to_string(),
                explanation: format!(
                    "a container is out of reach in this state: opening closed door {door:?} first"
                ),
            }],
            goal: Some(GoalInfo {
                kind: "interact".to_string(),
                target_node: None,
                entity_id: Some(door),
                summary: format!("open door {door:?}"),
            }),
            ..Decision::default()
        })
    }

    pub(super) fn rule_closed_doors(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let sig = &f.sig;
        let leader_affordances = &f.leader_affordances;
        let member_affordances = &f.member_affordances;
        let member_statuses = &f.member_statuses;
        // Priority 8c: Immediate closed doors in line of sight or nearby in room
        let mut closed_doors = self.closed_doors_to_try(f);
        let back = self.back_doors(obs);
        // (route-v63) A door whose transition is a failed route waits too.
        let failed = self.failed_route_doors(obs);
        closed_doors.retain(|aff| !failed.contains(&aff.target));
        // (route-v179) Nor does a door in a way out concern a party that stays.
        if self.goal_stays(&obs.module.module) {
            let ways_out = self.ways_out(obs);
            closed_doors.retain(|aff| !ways_out.contains(&aff.target));
        }
        // On a trip to another module (policy v17) the doors that lead nearer
        // to it are the ones taken, back doors included; the other doors to a
        // module wait.
        let trip = if self.wants_here() {
            None
        } else {
            self.seek_plan(&obs.module.module)
        };
        if let Some((hops, here)) = &trip {
            self.ensure_door_targets(obs);
            let targets = self.door_targets.clone().unwrap_or_default();
            closed_doors.retain(|aff| match targets.get(&aff.target) {
                Some(module) => hops.get(module).is_some_and(|d| d < here),
                None => !back.contains(&aff.target),
            });
        } else {
            closed_doors.retain(|aff| !back.contains(&aff.target));
        }
        // (route-v98) A door in front of the trigger the party came by holds no
        // transition itself, and is a way back all the same. (route-v100) On a
        // trip too, the place the plan heads for included, unless the way back
        // is the way there.
        let back_is_on = trip
            .as_ref()
            .is_some_and(|(hops, here)| hops.get(&self.previous_module).is_some_and(|d| d < here));
        if !back_is_on {
            let front = self.doors_before_back_trigger(obs);
            closed_doors.retain(|aff| !front.contains(&aff.target));
        }
        closed_doors.sort_by_key(|aff| (aff.distance_mm, aff.target));
        for door in closed_doors {
            if door.locked == Some(true) {
                let ctx = LockEvaluationContext {
                    leader,
                    target: door.target,
                    affordances: leader_affordances,
                    member_statuses,
                    member_affordances,
                };
                if let Some(dec) = self.handle_locked_object(obs, sig, ctx) {
                    return Some(dec);
                }
            } else if f.interacting_with(door.target) {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "door_approach_committed".to_string(),
                        explanation: format!("approaching door {:?}", door.target),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: None,
                        entity_id: Some(door.target),
                        summary: format!("approaching door {:?}", door.target),
                    }),
                });
            } else {
                self.active_intent = Some(ActiveIntent {
                    target: door.target,
                    command_name: "door".to_string(),
                    ticks: 0,
                });
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Interact {
                        actor: leader,
                        target: door.target,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "open_door".to_string(),
                        explanation: format!("opening closed door {:?}", door.target),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "interact".to_string(),
                        target_node: None,
                        entity_id: Some(door.target),
                        summary: format!("open door {:?}", door.target),
                    }),
                });
            }
        }
        None
    }
}

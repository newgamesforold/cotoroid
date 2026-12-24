// SPDX-License-Identifier: GPL-3.0-or-later

//! Locked doors and containers: unlocking, bashing and the keys that are read.

use super::*;

impl RoutePolicy {
    /// What to do about a locked target; `None` when every way open is spent
    /// (route-v51: the target is then remembered, so that what opens it by
    /// script becomes a goal).
    pub(super) fn handle_locked_object(
        &mut self,
        obs: &Observation<'_>,
        sig: &ProgressSignature,
        ctx: LockEvaluationContext<'_>,
    ) -> Option<Decision> {
        let target = ctx.target;
        let decision = self.try_locked_object(obs, sig, ctx);
        if decision.is_none() {
            self.spent_locks.insert(target);
        }
        decision
    }

    /// (route-v83) A plain try of a locked object that was called off on the
    /// way (a fight, a script, a nearer container) never touched it, so it is
    /// no try. The Endar Spire's bridge door opens by the script of a click;
    /// one called off on seed 2 counted, and the bot stood before it for good.
    pub(super) fn forget_lock_try(&mut self, actor: EntityId, target: EntityId) {
        if self.lock_tries.remove(&(actor, target)).is_none() {
            return;
        }
        let times = self
            .lock_tries_called_off
            .entry((actor, target))
            .or_default();
        *times += 1;
        if *times > MAX_LOCK_TRIES_CALLED_OFF {
            return;
        }
        for ((_, object), tracking) in &mut self.lock_states {
            if *object == target {
                tracking.normal_interacted.remove(&actor);
            }
        }
    }

    /// (route-v102) A script called the leader's order on a locked object off
    /// before it was carried out (KotOR II's T3-M4 is kept to its part of the
    /// docks): the order is no try of the lock.
    pub(super) fn note_lock_cut(&mut self, leader: EntityId, target: EntityId) {
        for ((_, object), tracking) in &mut self.lock_states {
            if *object != target {
                continue;
            }
            if tracking.bash_attempts > 0 {
                tracking.bash_attempts -= 1;
            } else if let Some(n) = tracking.security_attempts.get_mut(&leader) {
                *n = n.saturating_sub(1);
            }
        }
    }

    /// (route-v85) The leader's blows do not mark this door: the plan's cutter
    /// goes into the main hand, as a player takes the plasma torch to KotOR
    /// II's tunnel door. Bashing starts again once it is there.
    fn take_cutter(
        &mut self,
        obs: &Observation<'_>,
        who: EntityId,
        door: EntityId,
    ) -> Option<Decision> {
        let now = obs.snapshot.tick.0;
        if let Some(c) = self.cutting {
            let waits = c.who == who && c.door == door && now < c.since + SHOOT_EQUIP_TICKS;
            return waits.then(|| Decision {
                reasons: vec![DecisionReason {
                    code: "cutter_waiting".to_string(),
                    explanation: "the cutter is being taken in hand".to_string(),
                }],
                ..Decision::default()
            });
        }
        let cutter = self.cutter?;
        let is_door = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == door && e.kind == EntityKind::Door);
        let tries = self.cutter_tries.get(&(who, door)).copied().unwrap_or(0);
        if !is_door || tries >= CUTTER_TRIES || self.equip_refused.contains(&(who, cutter)) {
            return None;
        }
        self.cutter_tries.insert((who, door), tries + 1);
        self.cutting = Some(Cutting {
            who,
            door,
            cutter,
            back: self.leader_worn_items.get(&SLOT_RIGHT_WEAPON).copied(),
            since: now,
        });
        // The orders spent with the other weapon do not count.
        for ((_, object), tracking) in &mut self.lock_states {
            if *object == door {
                tracking.bash_attempts = 0;
            }
        }
        self.unreachable_targets.retain(|(_, t)| *t != door);
        Some(Self::equip_decision(
            who,
            cutter,
            SLOT_RIGHT_WEAPON,
            "take_cutter",
            format!("blows do not mark {door:?}: taking the cutter {cutter:?}"),
            format!("wield {cutter:?}"),
        ))
    }

    /// (route-v85) The former weapon goes back into the hand when the door is
    /// open or gone, a fight begins, or the try has lasted too long.
    pub(super) fn rule_cutter_away(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let c = self.cutting?;
        let now = f.obs.snapshot.tick.0;
        let shut = f
            .obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.id == c.door && !e.dead && e.open != Some(true));
        let dull = self
            .blunt_hits
            .get(&(c.who, c.door))
            .is_some_and(|n| *n >= BLUNT_HITS)
            && now >= c.since + SHOOT_EQUIP_TICKS;
        if shut && !dull && fight.engaged.is_empty() && now < c.since + CUTTER_TICKS {
            return None;
        }
        self.cutting = None;
        let back = c
            .back
            .filter(|b| f.gear_pool.iter().any(|it| it.item == *b))?;
        Some(Self::equip_decision(
            c.who,
            back,
            SLOT_RIGHT_WEAPON,
            "cutter_away",
            format!(
                "done with the cutter {:?}: wielding {back:?} again",
                c.cutter
            ),
            format!("wield {back:?} again"),
        ))
    }

    fn try_locked_object(
        &mut self,
        obs: &Observation<'_>,
        sig: &ProgressSignature,
        ctx: LockEvaluationContext<'_>,
    ) -> Option<Decision> {
        let is_already_interacting = ctx
            .member_statuses
            .get(&ctx.leader)
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| {
                a.kind == ActionKind::Interact
                    && a.target == Some(ActionTargetView::Entity(ctx.target))
            });

        let is_already_bashing = ctx
            .member_statuses
            .get(&ctx.leader)
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| {
                a.kind == ActionKind::Attack
                    && a.target == Some(ActionTargetView::Entity(ctx.target))
            });

        let now = obs.snapshot.tick.0;
        // (route-v81) The leader's hits take nothing off it.
        let too_hard = self
            .blunt_hits
            .get(&(ctx.leader, ctx.target))
            .is_some_and(|n| *n >= BLUNT_HITS);
        if too_hard && let Some(dec) = self.take_cutter(obs, ctx.leader, ctx.target) {
            return Some(dec);
        }
        if is_already_bashing && too_hard {
            self.unreachable_targets.insert((sig.clone(), ctx.target));
            self.last_bash_tick = None;
            return None;
        }
        if is_already_interacting || is_already_bashing {
            // (route-v39) An order on a locked target that never ends (a
            // walk that cannot arrive) held the bot for good: past the
            // budget the target is given up and something else is ordered.
            let since = *self.lock_committed_since.entry(ctx.target).or_insert(now);
            if now.saturating_sub(since) >= LOCK_COMMIT_TICKS {
                self.unreachable_targets.insert((sig.clone(), ctx.target));
                return None;
            }
            return Some(Decision {
                queries: Vec::new(),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "locked_action_committed".to_string(),
                    explanation: format!("already acting on locked target {:?}", ctx.target),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "unlock".to_string(),
                    target_node: None,
                    entity_id: Some(ctx.target),
                    summary: "acting on locked target".to_string(),
                }),
            });
        }

        // (route-v86) Three tries, or more at a lock the member's skill can open.
        let within_skill: BTreeSet<EntityId> = self
            .locks_within_skill
            .iter()
            .filter(|(_, lock)| *lock == ctx.target)
            .map(|(member, _)| *member)
            .collect();
        let security_tries = |member: EntityId| {
            if within_skill.contains(&member) {
                SECURITY_TRIES_WITHIN_SKILL
            } else {
                SECURITY_TRIES
            }
        };
        let lock_entry = self
            .lock_states
            .entry((sig.clone(), ctx.target))
            .or_default();

        // 1. Normal interact first per party member (permits keys and scripted hooks)
        // (route-v77) Not again at once: the state can change by the try itself.
        for (&(member, target), t) in &self.lock_tries {
            if target == ctx.target && now < t.saturating_add(LOCK_RETRY_TICKS) {
                lock_entry.normal_interacted.insert(member);
            }
        }
        if !lock_entry.normal_interacted.contains(&ctx.leader) {
            self.lock_tries.insert((ctx.leader, ctx.target), now);
            lock_entry.normal_interacted.insert(ctx.leader);
            // (route-v71) A new order has its own budget: one broken off by a
            // rest or a fight left the clock running, and the next try was
            // given up on its first tick.
            self.lock_committed_since.remove(&ctx.target);
            // The order is the intent now: a refusal of it must not be charged
            // to an older intent for another target.
            self.active_intent = Some(ActiveIntent {
                target: ctx.target,
                command_name: "interact".to_string(),
                ticks: 0,
            });
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Interact {
                    actor: ctx.leader,
                    target: ctx.target,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![DecisionReason {
                    code: "locked_first_interact".to_string(),
                    explanation: "normal interaction first to trigger keys and script hooks"
                        .to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "unlock".to_string(),
                    target_node: None,
                    entity_id: Some(ctx.target),
                    summary: "normal interact for keys/scripts".to_string(),
                }),
            });
        }

        // 2. Evaluate Security skill across leader and companions
        let target_aff = ctx.affordances.iter().find(|a| a.target == ctx.target);
        let leader_sec_opt =
            target_aff.and_then(|a| a.extra.iter().find(|e| e.action == ObjectAction::Security));
        let leader_untrained = leader_sec_opt.is_some_and(|e| {
            e.unavailable == Some(RejectReason::CannotUnlock(LockRefusal::Untrained))
        });
        // (route-v39) The leader's own answer is kept too: two untrained
        // companions handed the lead to each other every tick, each "known"
        // untrained only while it was not the leader.
        if leader_sec_opt.is_some() {
            lock_entry
                .member_untrained
                .insert(ctx.leader, leader_untrained);
        }
        let leader_sec_valid = leader_sec_opt.is_some_and(|e| e.unavailable.is_none());
        // (route-v110) Nobody picks a lock that needs its key, so nobody's
        // skill is a reason to take the lead from who may break it.
        let needs_key = leader_sec_opt.is_some_and(|e| {
            e.unavailable == Some(RejectReason::CannotUnlock(LockRefusal::KeyRequired))
        });
        let leader_sec_skill = ctx
            .member_statuses
            .get(&ctx.leader)
            .and_then(|s| s.skills.get(&SKILL_SECURITY_ROW).copied())
            .unwrap_or(0);

        // Check if any companion has higher Security skill or is trained while leader is untrained
        let mut companion_candidates: Vec<(i32, EntityId)> = Vec::new();
        let mut members_wanted = false;
        // (route-v79) Two members each taken for the better one handed the
        // lead to each other on every tick.
        let handed_enough = |member: EntityId| {
            let handed = self.lock_handovers.get(&(member, ctx.target));
            handed.is_some_and(|(since, times)| {
                *times >= MAX_LOCK_HANDOVERS && now < since.saturating_add(LOCK_RETRY_TICKS)
            })
        };
        for &member in &obs.snapshot.control.party {
            if member != ctx.leader
                && !needs_key
                && !self.stuck_members.contains_key(&member)
                && !handed_enough(member)
            {
                // A companion's affordances are asked for only when they
                // decide something (policy v19): its skill is what makes it a
                // candidate, and the answer says whether it is trained at all.
                if let Some(affs) = ctx.member_affordances.get(&member) {
                    let untrained = affs
                        .iter()
                        .find(|a| a.target == ctx.target)
                        .and_then(|a| a.extra.iter().find(|e| e.action == ObjectAction::Security))
                        .is_some_and(|e| {
                            e.unavailable
                                == Some(RejectReason::CannotUnlock(LockRefusal::Untrained))
                        });
                    lock_entry.member_untrained.insert(member, untrained);
                }
                let known = lock_entry.member_untrained.get(&member).copied();
                let comp_untrained = known.unwrap_or(false);
                let comp_attempts = lock_entry
                    .security_attempts
                    .get(&member)
                    .copied()
                    .unwrap_or(0);
                let comp_sec_skill = ctx
                    .member_statuses
                    .get(&member)
                    .and_then(|s| s.skills.get(&SKILL_SECURITY_ROW).copied())
                    .unwrap_or(0);

                if !comp_untrained
                    && comp_attempts < security_tries(member)
                    && (leader_untrained || comp_sec_skill > leader_sec_skill)
                {
                    members_wanted |= known.is_none();
                    companion_candidates.push((comp_sec_skill, member));
                }
            }
        }
        if members_wanted && self.members_asked_at != Some(now) {
            self.members_asked_at = Some(now);
            return Some(self.requery_with_members(obs, ctx.leader));
        }

        if !companion_candidates.is_empty() {
            companion_candidates.sort();
            if let Some((_best_skill, best_companion)) = companion_candidates.pop() {
                let handed = self
                    .lock_handovers
                    .entry((best_companion, ctx.target))
                    .or_insert((now, 0));
                if now >= handed.0.saturating_add(LOCK_RETRY_TICKS) {
                    *handed = (now, 0);
                }
                handed.1 += 1;
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::SetLeader {
                        actor: best_companion,
                    }],
                    reasons: vec![DecisionReason {
                        code: "switch_leader_for_lock".to_string(),
                        explanation: format!(
                            "switching leader to companion {:?} with higher Security skill",
                            best_companion
                        ),
                    }],
                    candidates: Vec::new(),
                    chosen_action: Some(ChosenAction {
                        name: "set_leader".to_string(),
                        target_node: None,
                        entity_id: Some(best_companion),
                        command: None,
                    }),
                    goal: Some(GoalInfo {
                        kind: "unlock".to_string(),
                        target_node: None,
                        entity_id: Some(ctx.target),
                        summary: "switch leader for Security".to_string(),
                    }),
                });
            }
        }

        // Leader attempts Security if valid and trained
        if leader_sec_valid && !leader_untrained {
            let attempts = lock_entry
                .security_attempts
                .get(&ctx.leader)
                .copied()
                .unwrap_or(0);
            if attempts < security_tries(ctx.leader) {
                *lock_entry.security_attempts.entry(ctx.leader).or_default() += 1;
                self.lock_committed_since.remove(&ctx.target);
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Security {
                        actor: ctx.leader,
                        target: ctx.target,
                        queue: QueueMode::Replace,
                    }],
                    reasons: vec![DecisionReason {
                        code: "security_attempt".to_string(),
                        explanation: format!("attempting Security (attempt {})", attempts + 1),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "unlock".to_string(),
                        target_node: None,
                        entity_id: Some(ctx.target),
                        summary: "Security skill attempt".to_string(),
                    }),
                });
            }
        }

        // 3. Try Bash if valid and available
        let bash_valid = target_aff.is_some_and(|a| {
            a.extra
                .iter()
                .any(|e| e.action == ObjectAction::Bash && e.unavailable.is_none())
        });

        if bash_valid && !too_hard && lock_entry.bash_attempts < MAX_BASH_ATTEMPTS {
            lock_entry.bash_attempts += 1;
            self.lock_committed_since.remove(&ctx.target);
            self.last_bash_tick = Some(now);
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Bash {
                    actor: ctx.leader,
                    target: ctx.target,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![DecisionReason {
                    code: "bash_attempt".to_string(),
                    explanation: "attempting Bash on locked object".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "unlock".to_string(),
                    target_node: None,
                    entity_id: Some(ctx.target),
                    summary: "Bash attempt".to_string(),
                }),
            });
        }

        // 4. Another party member may open it by a plain interaction (a key in
        // their pack or a script hook that tests who clicked). The leader
        // changes first; the new leader then takes step 1 above.
        let next_member = obs.snapshot.control.party.iter().copied().find(|m| {
            *m != ctx.leader
                && !lock_entry.normal_interacted.contains(m)
                && !self.stuck_members.contains_key(m)
        });
        let switched = self.leader_switches.get(&ctx.target).copied().unwrap_or(0);
        if let Some(member) = next_member.filter(|_| switched < MAX_LEADER_SWITCHES) {
            *self.leader_switches.entry(ctx.target).or_default() += 1;
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::SetLeader { actor: member }],
                reasons: vec![DecisionReason {
                    code: "switch_leader_for_interact".to_string(),
                    explanation: format!(
                        "no unlock option left for {:?}; trying party member {:?}",
                        ctx.leader, member
                    ),
                }],
                candidates: Vec::new(),
                chosen_action: Some(ChosenAction {
                    name: "set_leader".to_string(),
                    target_node: None,
                    entity_id: Some(member),
                    command: None,
                }),
                goal: Some(GoalInfo {
                    kind: "unlock".to_string(),
                    target_node: None,
                    entity_id: Some(ctx.target),
                    summary: "switch leader to retry a plain interaction".to_string(),
                }),
            });
        }

        None
    }
}

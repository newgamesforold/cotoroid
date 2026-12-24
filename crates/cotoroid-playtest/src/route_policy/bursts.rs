// SPDX-License-Identifier: GPL-3.0-or-later

//! (route-v51) Creatures that burst: keep clear of them, and fight them only
//! from range.
//!
//! A creature bursts when the content says so (`PlotGraph::bursting_templates`:
//! its heartbeat, notice, death or user-defined script makes damage in a
//! shape around it, as KotOR II's floating mines do). Its reach is the
//! largest shape it searches. The leader never stands within the reach plus
//! [`BURST_MARGIN_MM`]: it steps away first. It attacks one only when the
//! core's attack preview says the attack is ranged.

use super::*;

impl RoutePolicy {
    /// The reach of `entity` if it bursts.
    pub(super) fn burst_reach(&self, obs: &Observation<'_>, entity: EntityId) -> Option<u32> {
        let map = self.bursting.as_ref()?;
        if map.is_empty() {
            return None;
        }
        let template = obs
            .module
            .entities
            .iter()
            .find(|d| d.id == entity)?
            .template
            .as_deref()?
            .to_ascii_lowercase();
        map.get(&template).copied()
    }

    /// (route-v52) Whether `at` lies within a living bursting creature's
    /// reach plus the margin plus `extra_mm` (a container there is left: the
    /// mines float near the loot).
    pub(super) fn near_living_burst(
        &self,
        obs: &Observation<'_>,
        at: Position,
        extra_mm: u32,
    ) -> bool {
        if self.bursting.as_ref().is_none_or(BTreeMap::is_empty) {
            return false;
        }
        obs.snapshot.entities.iter().filter(|e| !e.dead).any(|e| {
            self.burst_reach(obs, e.id).is_some_and(|reach| {
                let r = i64::from(reach)
                    + i64::try_from(BURST_MARGIN_MM).unwrap_or(0)
                    + i64::from(extra_mm);
                let (dx, dy) = (e.position.x_mm - at.x_mm, e.position.y_mm - at.y_mm);
                dx * dx + dy * dy <= r * r
            })
        })
    }

    /// Whether a living bursting creature is all but within its reach of `at`.
    fn burst_imminent(&self, obs: &Observation<'_>, at: Position) -> bool {
        obs.snapshot.entities.iter().filter(|e| !e.dead).any(|e| {
            self.burst_reach(obs, e.id).is_some_and(|reach| {
                let r = i64::from(reach) + i64::try_from(BURST_REPLAN_MM).unwrap_or(0);
                let (dx, dy) = (e.position.x_mm - at.x_mm, e.position.y_mm - at.y_mm);
                dx * dx + dy * dy <= r * r
            })
        })
    }

    /// Whether the leader may attack `target`: anything but a bursting
    /// creature, and that only with a ranged attack (asked of the core).
    pub(super) fn may_attack(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
        target: EntityId,
    ) -> bool {
        if self.burst_reach(obs, target).is_none() {
            return true;
        }
        self.ranged_attack.get(&(leader, target)) == Some(&true)
    }

    /// One attack preview for each bursting hostile in view whose attack
    /// kind is not known yet.
    pub(super) fn burst_queries(&self, obs: &Observation<'_>, leader: EntityId) -> Vec<Query> {
        self.hostile_ids
            .iter()
            .copied()
            .filter(|id| obs.snapshot.entities.iter().any(|e| e.id == *id && !e.dead))
            .filter(|id| self.burst_reach(obs, *id).is_some())
            .filter(|id| !self.ranged_attack.contains_key(&(leader, *id)))
            .take(2)
            .map(|target| Query::AttackPreview {
                actor: leader,
                target,
                mode: None,
            })
            .collect()
    }

    /// Steps the leader away from the nearest living bursting creature that
    /// is within its reach plus the margin: straight away from it, or turned
    /// up to 90 degrees either way where the floor ends.
    pub(super) fn rule_keep_clear_of_bursts(
        &mut self,
        f: &Frame<'_>,
        _fight: &Fight<'_>,
    ) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let here = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == leader)?
            .position;
        let mut nearest: Option<(u64, EntityId, Position, u32)> = None;
        // (route-v53) Every bursting creature near enough to matter: the step
        // goes away from all of them (one step from a mine had walked into
        // the next).
        let mut threats: Vec<(u64, Position, u32)> = Vec::new();
        for e in obs
            .snapshot
            .entities
            .iter()
            .filter(|e| !e.dead && e.id != leader)
        {
            let Some(reach) = self.burst_reach(obs, e.id) else {
                continue;
            };
            if obs.snapshot.control.party.contains(&e.id) {
                continue;
            }
            let dx = e.position.x_mm - here.x_mm;
            let dy = e.position.y_mm - here.y_mm;
            let dist = ((dx * dx + dy * dy) as f64).sqrt() as u64;
            if dist <= u64::from(reach) + BURST_MARGIN_MM + BURST_WATCH_MM {
                threats.push((dist, e.position, reach));
            }
            if dist <= u64::from(reach) + BURST_MARGIN_MM && nearest.is_none_or(|(d, ..)| dist < d)
            {
                nearest = Some((dist, e.id, e.position, reach));
            }
        }
        let (dist, mine, at, reach) = nearest?;
        let now = obs.snapshot.tick.0;
        // A step already ordered is walked out first, unless a creature is
        // about to burst on the leader (route-v53: then the step is planned
        // again).
        let imminent = threats
            .iter()
            .any(|(d, _, r)| *d <= u64::from(*r) + BURST_REPLAN_MM);
        if let Some(t) = self.burst_step_at
            && !imminent
            && now.saturating_sub(t) < BURST_STEP_TICKS
            && obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == leader && e.target.is_some())
        {
            return Some(Decision {
                reasons: vec![DecisionReason {
                    code: "keep_clear_of_burst_moving".to_string(),
                    explanation: format!("stepping away from {mine:?} ({dist} mm)"),
                }],
                ..Decision::default()
            });
        }
        // Away from every threat, the nearer weighing more.
        let (mut ux, mut uy) = (0.0f64, 0.0f64);
        for (d, p, _) in &threats {
            let (ax, ay) = ((here.x_mm - p.x_mm) as f64, (here.y_mm - p.y_mm) as f64);
            let l = (ax * ax + ay * ay).sqrt().max(1.0);
            let w = 1.0 / (*d as f64).max(500.0);
            ux += ax / l * w;
            uy += ay / l * w;
        }
        if ux == 0.0 && uy == 0.0 {
            (ux, uy) = ((here.x_mm - at.x_mm) as f64, (here.y_mm - at.y_mm) as f64);
        }
        let len = (ux * ux + uy * uy).sqrt();
        if len < 1e-12 {
            (ux, uy) = (1.0, 0.0);
        } else {
            (ux, uy) = (ux / len, uy / len);
        }
        let step = BURST_STEP_MM as f64;
        // Straight away, then 45 and 90 degrees either side: (sine, cosine).
        const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
        const TURNS: [(f64, f64); 5] = [(0.0, 1.0), (H, H), (-H, H), (1.0, 0.0), (-1.0, 0.0)];
        let spot = |&(s, c): &(f64, f64)| {
            let (vx, vy) = (ux * c - uy * s, ux * s + uy * c);
            let x = here.x_mm + (vx * step) as i64;
            let y = here.y_mm + (vy * step) as i64;
            super::travel::walkable_height(&obs.module.walkmesh, x, y).map(|z| Position {
                x_mm: x,
                y_mm: y,
                z_mm: z,
            })
        };
        // A spot clear of every threat first; any walkable spot otherwise.
        let clear = |p: &Position| {
            threats.iter().all(|(_, t, r)| {
                let (dx, dy) = ((p.x_mm - t.x_mm) as f64, (p.y_mm - t.y_mm) as f64);
                (dx * dx + dy * dy).sqrt() > f64::from(*r) + BURST_MARGIN_MM as f64
            })
        };
        let target = TURNS
            .iter()
            .filter_map(spot)
            .find(|p| clear(p))
            .or_else(|| TURNS.iter().find_map(spot))?;
        // (route-v53) What the leader was walking to lies past a creature that
        // bursts: it is given up until a door opens or the world changes.
        // (route-v54) Only once BURST_GIVE_UP steps this visit have cut the
        // walk to it short: a mine drifting past a console the plot needs
        // must not make the console unreachable for good.
        if let Some(intent) = self.active_intent.take() {
            let cut = self.burst_interrupts.entry(intent.target).or_default();
            *cut += 1;
            if *cut >= BURST_GIVE_UP {
                self.unreached_placeables
                    .insert((f.sig.open_doors.clone(), intent.target));
                self.unreachable_targets
                    .insert((f.sig.clone(), intent.target));
            }
        }
        self.burst_step_at = Some(now);
        Some(Decision {
            commands: vec![CoreCommand::MoveIntent {
                entity: leader,
                target,
            }],
            reasons: vec![DecisionReason {
                code: "keep_clear_of_burst".to_string(),
                explanation: format!(
                    "{mine:?} bursts within {reach} mm and is {dist} mm away: stepping away"
                ),
            }],
            goal: Some(GoalInfo {
                kind: "combat".to_string(),
                target_node: None,
                entity_id: Some(mine),
                summary: "keeping clear of a creature that bursts".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v57) The nearest living creature that bursts which the leader
    /// could shoot: within [`SHOOT_RANGE_MM`], beyond its reach plus a
    /// metre, not known to be out of sight and not given up on.
    pub(super) fn shoot_target(&self, f: &Frame<'_>) -> Option<(EntityId, i64)> {
        let obs = f.obs;
        let here = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == f.leader)?
            .position;
        obs.snapshot
            .entities
            .iter()
            .filter(|e| !e.dead && e.id != f.leader)
            .filter(|e| !obs.snapshot.control.party.contains(&e.id))
            .filter(|e| {
                self.shoot_orders
                    .get(&e.id)
                    .is_none_or(|n| *n < SHOOT_GIVE_UP)
            })
            .filter(|e| {
                f.leader_affordances
                    .iter()
                    .find(|a| a.target == e.id)
                    .is_none_or(|a| a.line_of_sight != Some(false))
            })
            .filter_map(|e| {
                let reach = i64::from(self.burst_reach(obs, e.id)?);
                let (dx, dy) = (e.position.x_mm - here.x_mm, e.position.y_mm - here.y_mm);
                let away = (dx * dx + dy * dy).isqrt();
                (away > reach + 1_000 && away <= SHOOT_RANGE_MM).then_some((e.id, away))
            })
            .min_by_key(|(id, away)| (*away, *id))
    }

    /// (route-v57) Whether a living creature that bursts floats within
    /// [`SHOOT_RELEASE_MM`] of the leader.
    fn burst_near_leader(&self, f: &Frame<'_>) -> bool {
        let obs = f.obs;
        let Some(here) = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == f.leader)
            .map(|e| e.position)
        else {
            return false;
        };
        obs.snapshot
            .entities
            .iter()
            .filter(|e| !e.dead && !obs.snapshot.control.party.contains(&e.id))
            .any(|e| {
                self.burst_reach(obs, e.id).is_some() && {
                    let (dx, dy) = (e.position.x_mm - here.x_mm, e.position.y_mm - here.y_mm);
                    dx * dx + dy * dy <= SHOOT_RELEASE_MM * SHOOT_RELEASE_MM
                }
            })
    }

    /// (route-v57) Whether the gear rules must leave `actor`'s main hand: a
    /// ranged weapon is wielded there to shoot creatures that burst.
    pub(super) fn main_hand_held(&self, actor: EntityId) -> bool {
        self.ranged_swap.is_some_and(|(a, ..)| a == actor)
            || self.cutting.is_some_and(|c| c.who == actor)
    }

    /// (route-v57) Shoots a creature that bursts from beyond its reach, as the
    /// walkthroughs do with KotOR II's floating mines: the weapon in hand is
    /// asked about first (the core's attack preview says whether the attack
    /// is ranged); a melee one is swapped for a pack weapon not yet found to
    /// be melee, and the swap is held until no such creature floats near,
    /// when the weapon it replaced is wielded again.
    pub(super) fn rule_shoot_bursts(
        &mut self,
        f: &Frame<'_>,
        _fight: &Fight<'_>,
    ) -> Option<Decision> {
        if self.bursting.as_ref().is_none_or(BTreeMap::is_empty) {
            return None;
        }
        let leader = f.leader;
        let in_hand = self.leader_worn_items.get(&SLOT_RIGHT_WEAPON).copied();
        let Some((mine, away)) = self.shoot_target(f) else {
            // Nothing left to shoot: the weapon the ranged one replaced.
            let (actor, weapon, back) = self.ranged_swap?;
            if actor != leader || self.burst_near_leader(f) {
                return None;
            }
            self.ranged_swap = None;
            let back = back.filter(|b| f.gear_pool.iter().any(|it| it.item == *b))?;
            if in_hand != Some(weapon) {
                return None;
            }
            return Some(Decision {
                commands: vec![CoreCommand::Equip {
                    actor,
                    item: back,
                    slot: SLOT_RIGHT_WEAPON,
                }],
                reasons: vec![DecisionReason {
                    code: "unwield_ranged".to_string(),
                    explanation: format!(
                        "no creature that bursts is near: wielding {back:?} again"
                    ),
                }],
                goal: Some(GoalInfo {
                    kind: "equip".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: format!("wield {back:?} again"),
                }),
                ..Decision::default()
            });
        };
        // The step away from a creature about to burst comes first.
        let view = f.obs.snapshot.entities.iter().find(|e| e.id == leader)?;
        let here = view.position;
        let now = f.obs.snapshot.tick.0;
        // (route-v121) A step is walked to its end and a shot under way is let
        // go, unless one is about to burst. Stopping at the edge of the margin
        // to shoot, the leader was inside it again a few ticks later, for ever:
        // no shot left the barrel. A whole step is worth a round of shots.
        if !self.burst_imminent(f.obs, here) {
            let steps = self
                .burst_step_at
                .is_some_and(|t| now.saturating_sub(t) < BURST_STEP_TICKS)
                && view.target.is_some();
            let shoots = f
                .leader_status
                .and_then(|s| s.current_action.as_ref())
                .is_some_and(|a| {
                    a.kind == ActionKind::Attack
                        && a.phase == ActionPhase::Committed
                        && matches!(a.target, Some(ActionTargetView::Entity(t))
                            if self.burst_reach(f.obs, t).is_some())
                });
            let code = if steps {
                Some("keep_clear_of_burst_moving")
            } else if shoots {
                Some("shoot_burst_committed")
            } else {
                None
            };
            if let Some(code) = code {
                return Some(Decision {
                    reasons: vec![DecisionReason {
                        code: code.to_string(),
                        explanation: "a step or a shot under way is finished".to_string(),
                    }],
                    ..Decision::default()
                });
            }
        }
        if self.near_living_burst(f.obs, here, 0) {
            return None;
        }
        // An equip ordered is waited for (it lands a few ticks later).
        if let Some((item, at)) = self.shoot_equip_at
            && in_hand != Some(item)
            && !self.equip_refused.contains(&(leader, item))
            && now.saturating_sub(at) < SHOOT_EQUIP_TICKS
        {
            return Some(Decision {
                reasons: vec![DecisionReason {
                    code: "wield_ranged_waiting".to_string(),
                    explanation: format!("waiting for {item:?} to be in hand"),
                }],
                ..Decision::default()
            });
        }
        let ranged = in_hand.and_then(|w| self.ranged_items.get(&w).copied());
        match (in_hand, ranged) {
            (Some(weapon), None) => {
                // Not asked yet with this weapon in hand.
                if self
                    .ranged_probe
                    .is_some_and(|(a, t, w)| a == leader && t == mine && w == weapon)
                {
                    return Some(Decision {
                        reasons: vec![DecisionReason {
                            code: "shoot_burst_probing".to_string(),
                            explanation: format!("waiting for the preview of {weapon:?}"),
                        }],
                        ..Decision::default()
                    });
                }
                self.ranged_probe = Some((leader, mine, weapon));
                Some(Decision {
                    queries: vec![Query::AttackPreview {
                        actor: leader,
                        target: mine,
                        mode: None,
                    }],
                    reasons: vec![DecisionReason {
                        code: "shoot_burst_probe".to_string(),
                        explanation: format!("asking whether {weapon:?} attacks {mine:?} at range"),
                    }],
                    ..Decision::default()
                })
            }
            (Some(_), Some(true)) => {
                let acting = f
                    .leader_status
                    .and_then(|s| s.current_action.as_ref())
                    .is_some_and(|a| {
                        a.kind == ActionKind::Attack
                            && a.target == Some(ActionTargetView::Entity(mine))
                    });
                if acting {
                    return Some(Decision {
                        reasons: vec![DecisionReason {
                            code: "shoot_burst_committed".to_string(),
                            explanation: format!("shooting {mine:?}"),
                        }],
                        goal: Some(GoalInfo {
                            kind: "combat".to_string(),
                            target_node: None,
                            entity_id: Some(mine),
                            summary: format!("shoot {mine:?}, it bursts"),
                        }),
                        ..Decision::default()
                    });
                }
                *self.shoot_orders.entry(mine).or_insert(0) += 1;
                self.active_intent = Some(ActiveIntent {
                    target: mine,
                    command_name: "attack".to_string(),
                    ticks: 0,
                });
                let command = CoreCommand::Attack {
                    actor: leader,
                    target: mine,
                    queue: QueueMode::Replace,
                };
                Some(Decision {
                    commands: vec![command.clone()],
                    reasons: vec![DecisionReason {
                        code: "shoot_burst".to_string(),
                        explanation: format!(
                            "{mine:?} bursts and is {away} mm away: shooting it from range"
                        ),
                    }],
                    chosen_action: Some(ChosenAction {
                        name: "attack".to_string(),
                        target_node: None,
                        entity_id: Some(mine),
                        command: Some(command),
                    }),
                    goal: Some(GoalInfo {
                        kind: "combat".to_string(),
                        target_node: None,
                        entity_id: Some(mine),
                        summary: format!("shoot {mine:?}, it bursts"),
                    }),
                    ..Decision::default()
                })
            }
            _ => {
                // A melee weapon or none: a pack weapon not found to be melee,
                // one known to be ranged first.
                let item = f
                    .gear_pool
                    .iter()
                    .filter(|it| (it.equip_slots & (1 << SLOT_RIGHT_WEAPON)) != 0)
                    .filter(|it| self.ranged_items.get(&it.item) != Some(&false))
                    .filter(|it| !self.equip_refused.contains(&(leader, it.item)))
                    .filter(|it| self.may_wear(leader, it.item, SLOT_RIGHT_WEAPON))
                    .min_by_key(|it| (self.ranged_items.get(&it.item) != Some(&true), it.item.0))
                    .map(|it| it.item)?;
                if self.ranged_swap.is_none_or(|(a, ..)| a != leader) {
                    self.ranged_swap = Some((leader, item, in_hand));
                } else if let Some(swap) = self.ranged_swap.as_mut() {
                    swap.1 = item;
                }
                self.pending_hint_equip = Some((leader, item));
                self.shoot_equip_at = Some((item, now));
                self.ranged_attack.retain(|(a, _), _| *a != leader);
                self.active_intent = None;
                Some(Decision {
                    commands: vec![CoreCommand::Equip {
                        actor: leader,
                        item,
                        slot: SLOT_RIGHT_WEAPON,
                    }],
                    reasons: vec![DecisionReason {
                        code: "wield_ranged".to_string(),
                        explanation: format!(
                            "{mine:?} bursts: trying {item:?} to shoot it from range"
                        ),
                    }],
                    chosen_action: Some(ChosenAction {
                        name: "equip".to_string(),
                        target_node: None,
                        entity_id: None,
                        command: None,
                    }),
                    goal: Some(GoalInfo {
                        kind: "equip".to_string(),
                        target_node: None,
                        entity_id: Some(mine),
                        summary: format!("wield {item:?} to shoot {mine:?}"),
                    }),
                    ..Decision::default()
                })
            }
        }
    }
}

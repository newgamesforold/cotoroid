// SPDX-License-Identifier: GPL-3.0-or-later

//! Healing rules and the numbers behind them.

use super::*;

impl RoutePolicy {
    /// (route-v41) The share of hit points the plan's `@heal:N` word asks the
    /// party to be healed to out of a fight, for the milestone worked on (a
    /// word naming a module counts only there).
    pub(super) fn plan_heal_percent(&self) -> Option<i32> {
        let g = self.goals.as_ref()?;
        let m = g.plan.milestones().get(g.current?)?;
        m.hints.iter().find_map(|h| match h {
            crate::goals::GoalHint::Heal { percent, module }
                if module
                    .as_deref()
                    .is_none_or(|m| m.eq_ignore_ascii_case(&self.current_module)) =>
            {
                i32::try_from(*percent).ok()
            }
            _ => None,
        })
    }

    /// (route-v171) Whether the leader is alone with enough healing units to
    /// use them freely, in a fight and while waiting.
    pub(super) fn plenty_alone(&self, obs: &Observation<'_>) -> bool {
        self.heal_units >= HEAL_PLENTY_ALONE_UNITS && obs.snapshot.control.party.len() <= 1
    }

    /// (route-v41) The share of hit points the plan's `@wait:N` word asks
    /// the party to regenerate to out of a fight, for the milestone worked on
    /// (a word naming a module counts only there), unless the wait was given
    /// up in this module.
    pub(super) fn plan_wait_percent(&self) -> Option<i32> {
        if self.powers.regen_gave_up {
            return None;
        }
        let g = self.goals.as_ref()?;
        // (route-v177) The wait is for before a run past foes, not after it: the
        // leader got through with 20 hit points and stood a quarter of an hour
        // with the ship in reach, until the run was called off.
        if g.run_begun {
            return None;
        }
        let m = g.plan.milestones().get(g.current?)?;
        m.hints.iter().find_map(|h| match h {
            crate::goals::GoalHint::Wait { percent, module }
                if module
                    .as_deref()
                    .is_none_or(|m| m.eq_ignore_ascii_case(&self.current_module)) =>
            {
                i32::try_from(*percent).ok()
            }
            _ => None,
        })
    }

    /// The hit points under which the leader is healed: four times the biggest hit
    /// taken in the last [`HIT_MEMORY_TICKS`] ticks, at least 50 and at most 80
    /// percent of the maximum (policy v8: sooner than v7's 3 times, 35 and 70,
    /// since the fade of bodies and the sight rule made the last fight of the
    /// Endar Spire cost more units than the pack held) (a heal needs the current round to end and then
    /// about 90 ticks, so waiting for the last hit points is too late).
    pub(super) fn heal_below(&self, who: EntityId, status: &CharacterStatusView, now: u64) -> i32 {
        let floor = (status.max_hp * HEAL_FLOOR_PERCENT + 99) / 100;
        let ceiling = (status.max_hp * HEAL_CEILING_PERCENT) / 100;
        let peak = self
            .recent_hits
            .get(&who)
            .into_iter()
            .flatten()
            .filter(|(t, _)| t.saturating_add(HIT_MEMORY_TICKS) > now)
            .map(|(_, amount)| *amount)
            .max()
            .unwrap_or(0);
        (HEAL_HIT_MULTIPLE * peak).clamp(floor, ceiling.max(floor))
    }

    /// Healing units (stack sizes) in the pack of items known to heal.
    pub(super) fn healing_units(&self, items: &[&ItemView]) -> u32 {
        items
            .iter()
            .filter(|it| {
                self.cached_item_options
                    .get(&it.item)
                    .is_some_and(|o| o.use_category == ItemUseCategory::HealingItem)
            })
            .map(|it| it.stack.max(1))
            .sum()
    }

    /// Whether a leader below the heal threshold is better left alone: damage
    /// to it is being prevented by the minimum-hit-points flag (it cannot die,
    /// so an item would be wasted; without regeneration the pack is the only
    /// source of hit points), or only the reserve is left and the leader is not
    /// close to death.
    pub(super) fn heal_not_needed(
        &self,
        leader: EntityId,
        status: &CharacterStatusView,
        items: &[&ItemView],
        tough_foe_alive: bool,
        now: u64,
    ) -> bool {
        // A prevented hit counts for GUARD_MEMORY_TICKS: a guard that a script
        // has lifted must not keep the leader from its pack (policy v16).
        if self
            .min_hp_guarded
            .get(&leader)
            .is_some_and(|t| t.saturating_add(GUARD_MEMORY_TICKS) > now)
        {
            return true;
        }
        let units = self.healing_units(items);
        // The reserve is for a fight in the next module; with a tough foe
        // alive here the fight is now, and a unit left in the pack at death
        // is the worst way to keep it.
        if tough_foe_alive {
            return false;
        }
        (1..=HEAL_RESERVE_UNITS).contains(&units)
            && status.current_hp * 100 >= status.max_hp * HEAL_RESERVE_PERCENT
    }

    /// Whether this is the first module of a new game. A run from a save is
    /// already mid-game: nothing about its first module is an opening.
    pub(super) fn in_opening_module(&self) -> bool {
        self.previous_module.is_empty() && !self.mid_game
    }

    /// Whether healing units are held back in the leader's module (policy v16): the
    /// module is the first of a new game, or the leader came into it at 1 hit point
    /// (the opening keeps its leader there by script, so a unit used is lost), and it
    /// is more than [`HEAL_HOLD_HOPS`] module changes from the destination (a module
    /// the plot graph does not place is never held).
    pub(super) fn heal_held(&self, obs: &Observation<'_>) -> bool {
        (self.entered_at_one_hp == Some(true) || self.in_opening_module())
            && self
                .module_hops
                .get(&obs.module.module)
                .is_some_and(|hops| *hops > HEAL_HOLD_HOPS)
    }

    /// Whether a tough hostile (at least [`TOUGH_FOE_HP`] hit points, from a
    /// status query) is alive in the world.
    pub(super) fn tough_foe_alive(&self, obs: &Observation<'_>) -> bool {
        obs.snapshot.entities.iter().any(|e| {
            !e.dead
                && self
                    .hostile_max_hp
                    .get(&e.id)
                    .is_some_and(|hp| *hp >= TOUGH_FOE_HP)
        })
    }

    pub(super) fn rule_emergency_heal(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let leader_status = f.leader_status;
        let inventory_items = &f.inventory_items;
        // Priority 5: Emergency healing, and a top-up while no fight is on
        let fight_on = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.in_combat && !e.dead && e.kind == EntityKind::Creature);
        if let Some(status) = leader_status {
            self.entered_at_one_hp = match self.entered_at_one_hp {
                // A save that happens to stand at 1 hit point was not kept there
                // by the opening's script: nothing is held back.
                None if self.mid_game && self.previous_module.is_empty() => Some(false),
                None => Some(status.current_hp <= 1),
                Some(true) if status.current_hp > 1 => Some(false),
                other => other,
            };
        }
        let top_up = leader_status.is_some_and(|s| {
            !fight_on
                && self.plan_wait_percent().is_none()
                && s.current_hp * 100
                    < s.max_hp
                        * self
                            .top_up_percent()
                            .max(self.plan_heal_percent().unwrap_or(0))
        });
        let all_packs: Vec<&ItemView> = inventory_items
            .iter()
            .chain(f.member_pack_items.iter())
            .copied()
            .collect();
        let now = obs.snapshot.tick.0;
        let heals = |it: &ItemView| {
            self.cached_item_options.get(&it.item).filter(|o| {
                o.use_category == ItemUseCategory::HealingItem
                    && o.legal_target_kinds.self_target
                    && !self.heal_refused.contains(&(leader, it.tag.clone()))
            })
        };
        let heals_any = |it: &ItemView| heals(it).is_some();
        let heals_leader = |it: &ItemView| heals(it).filter(|_| !self.held_back(f, it));
        // (route-v119) Against a foe with more hit points than the leader has,
        // an item that heals in full is used at once: it costs no attack, only
        // one fits in a round, and waiting for half the hit points left the
        // leader half dead when the next foes joined.
        // (route-v167) With plenty in the pack it is used like that in every
        // fight, and where the plan waits for the hit points to come back: the
        // leader died alone in a tomb with a hundred medpacs, the first of them
        // used at 136 of 319, and stood a quarter of an hour between fights.
        // (route-v171) Only a leader who is alone uses them while waiting: a
        // party's wait costs nothing, and one ate 200 of them before the tomb.
        let alone = self.plenty_alone(obs);
        let plenty = alone || self.heal_units >= HEAL_PLENTY_UNITS;
        let mut near = obs.snapshot.entities.iter();
        let fighting = near.any(|e| e.id == leader && e.in_combat);
        let waits = |s: &CharacterStatusView| {
            let wanted = self.plan_wait_percent();
            !fighting && wanted.is_some_and(|p| s.current_hp * 100 < s.max_hp * p)
        };
        let whole = leader_status
            .filter(|s| {
                (plenty && fighting)
                    || (alone && waits(s))
                    || obs.snapshot.entities.iter().any(|e| {
                        e.in_combat
                            && !e.dead
                            && self
                                .hostile_max_hp
                                .get(&e.id)
                                .is_some_and(|hp| *hp > s.max_hp)
                    })
            })
            .and_then(|s| {
                all_packs
                    .iter()
                    .filter_map(|it| {
                        let spell = heals_leader(it)?.activation_power?;
                        let points = *self.powers.heal_points.get(&spell)?;
                        (1..=s.max_hp - s.current_hp)
                            .contains(&points)
                            .then_some((points, it.item))
                    })
                    .max_by_key(|(points, item)| (*points, std::cmp::Reverse(*item)))
                    .map(|(_, item)| item)
            });
        let in_need =
            leader_status.is_some_and(|s| top_up || s.current_hp < self.heal_below(leader, s, now));
        if let Some(status) = leader_status
            && (in_need || whole.is_some())
            && !self.heal_not_needed(
                leader,
                status,
                &all_packs,
                self.tough_foe_alive(obs),
                obs.snapshot.tick.0,
            )
            && !self.heal_held(obs)
        {
            let is_already_healing = status
                .current_action
                .as_ref()
                .is_some_and(|a| a.kind == ActionKind::Item || a.kind == ActionKind::Cast);

            // The order of the tick before has not shown its `ItemUsed` yet.
            let recently_healed = self.last_healed_tick.is_some_and(|last| {
                now < last + HEAL_ORDER_TICKS
                    && self.last_item_used_tick.is_none_or(|used| used < last)
            });

            // Look for known healing item in the packs of the party
            // (route-v78) The first in the pack, but below [`STRONG_HEAL_PERCENT`]
            // the one seen to heal most, one not tried yet before it: a leader
            // at 2 hit points had used the weakest of three kinds.
            let low = status.current_hp * 100 < status.max_hp * STRONG_HEAL_PERCENT;
            let heal_item = all_packs
                .iter()
                .filter_map(|it| {
                    let opts = heals_leader(it)?;
                    let points = opts
                        .activation_power
                        .and_then(|spell| self.powers.heal_points.get(&spell))
                        .copied()
                        .unwrap_or(i32::MAX);
                    Some((if low { points } else { 0 }, it.item))
                })
                .enumerate()
                .max_by_key(|(i, (points, _))| (*points, std::cmp::Reverse(*i)))
                .map(|(_, (_, item))| item);
            let heal_item = if in_need {
                // (route-v185) What the plan holds back only if nothing else heals.
                heal_item.or_else(|| all_packs.iter().find(|it| heals_any(it)).map(|it| it.item))
            } else {
                whole
            };

            let ready = self.free_item_next.get(&leader).is_none_or(|t| now >= *t);
            if let Some(item_id) = heal_item
                && ready
                && !recently_healed
            {
                // Free (ADR-0047): it heals in the command phase, so the round
                // and the attack go on (policy v20; `Replace` lost the attack,
                // waited for the round and took 90 ticks more, and the leader
                // could die with the cast under way).
                self.heal_order = all_packs
                    .iter()
                    .find(|it| it.item == item_id)
                    .map(|it| (leader, it.tag.clone()));
                self.last_healed_tick = Some(now);
                return Some(Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::UseItem {
                        actor: leader,
                        item: item_id,
                        target: leader,
                        queue: QueueMode::Free,
                    }],
                    reasons: vec![DecisionReason {
                        code: "emergency_heal".to_string(),
                        explanation: format!(
                            "HP {}/{} below the heal trigger; using healing item {:?}",
                            status.current_hp, status.max_hp, item_id
                        ),
                    }],
                    candidates: Vec::new(),
                    chosen_action: Some(ChosenAction {
                        name: "use_item".to_string(),
                        target_node: None,
                        entity_id: Some(leader),
                        command: None,
                    }),
                    goal: Some(GoalInfo {
                        kind: "heal".to_string(),
                        target_node: None,
                        entity_id: Some(leader),
                        summary: "emergency heal".to_string(),
                    }),
                });
            }
            if is_already_healing || recently_healed {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "healing_committed".to_string(),
                        explanation: "waiting for healing action to complete".to_string(),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "heal".to_string(),
                        target_node: None,
                        entity_id: Some(leader),
                        summary: "healing in progress".to_string(),
                    }),
                });
            }
            if heal_item.is_some() {
                // This round's free item is spent: the fight goes on, but the
                // next one is the heal's.
                self.heal_waits_at = Some(now);
                return None;
            } else {
                // Check if uninspected items can be queried in round 1
                let uninspected: Vec<Query> = all_packs
                    .iter()
                    .filter(|it| !self.cached_item_options.contains_key(&it.item))
                    .map(|it| Query::ItemOptions {
                        actor: leader,
                        item: it.item,
                    })
                    .collect();

                if !uninspected.is_empty() {
                    return Some(Decision {
                        queries: uninspected,
                        commands: Vec::new(),
                        reasons: vec![DecisionReason {
                            code: "query_item_options".to_string(),
                            explanation: "inspecting inventory item options for healing items"
                                .to_string(),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: None,
                    });
                }
            }
        }
        None
    }
}

impl RoutePolicy {
    /// Whether the bot knows this item's power to cure poison (route-v22).
    pub(super) fn is_cure(&self, item: ItemId) -> bool {
        self.cached_item_options
            .get(&item)
            .is_some_and(|o| o.raw_talent_category == Some(CURE_POISON_TALENT))
    }

    /// Priority 5c (route-v22): a poisoned member of the party is given a cure
    /// from the pack, in a fight or out of it. Poison of the ability kind takes
    /// a point of every ability each period; the sooner it ends, the less is
    /// lost.
    pub(super) fn rule_cure_poison(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let now = obs.snapshot.tick.0;
        if self.free_item_next.get(&leader).is_some_and(|t| now < *t) {
            return None;
        }
        let member = obs.snapshot.control.party.iter().copied().find(|m| {
            self.poisoned.contains_key(m)
                && self
                    .last_cure
                    .get(m)
                    .is_none_or(|t| now >= t + FREE_ITEM_ROUND_TICKS)
                && (*m == leader || f.member_statuses.get(m).is_some_and(|s| s.alive))
        })?;
        let item = f
            .inventory_items
            .iter()
            .chain(f.member_pack_items.iter())
            .map(|it| it.item)
            .find(|&it| self.is_cure(it))?;
        self.last_cure.insert(member, now);
        Some(Decision {
            queries: Vec::new(),
            commands: vec![CoreCommand::UseItem {
                actor: leader,
                item,
                target: member,
                queue: QueueMode::Free,
            }],
            reasons: vec![DecisionReason {
                code: "cure_poison".to_string(),
                explanation: format!("{member:?} is poisoned; using {item:?} on it"),
            }],
            candidates: Vec::new(),
            chosen_action: Some(ChosenAction {
                name: "use_item".to_string(),
                target_node: None,
                entity_id: Some(member),
                command: None,
            }),
            goal: Some(GoalInfo {
                kind: "heal".to_string(),
                target_node: None,
                entity_id: Some(member),
                summary: "cure poison".to_string(),
            }),
        })
    }
}

impl RoutePolicy {
    /// (route-v45) The share of its hit points below which the leader is
    /// healed while no fight is on: higher while the pack is well stocked.
    pub(super) fn top_up_percent(&self) -> i32 {
        if self.heal_units >= HEAL_WANT_UNITS {
            TOP_UP_STOCKED_PERCENT
        } else {
            TOP_UP_PERCENT
        }
    }
}

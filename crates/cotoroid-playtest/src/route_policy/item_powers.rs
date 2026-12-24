// SPDX-License-Identifier: GPL-3.0-or-later

//! (route-v51) Worn items with a power aimed at foes.
//!
//! An item the leader wears whose activation power can target a creature,
//! is not a healing item and cannot target the user alone (KotOR II's
//! T3-M4 shock arm, which the content gives unlimited uses) is used on the
//! hostile being fought, at most once every [`ITEM_POWER_TICKS`]. What an
//! item does is read from the core's item options; nothing is named.
//!
//! (route-v72) A worn item whose power works on its user only (an energy
//! shield) is used on the leader instead, as a free item, when a fight with a
//! tough foe is on, at most once every [`SELF_POWER_TICKS`].
//!
//! (route-v88) A leader who fights a tough foe alone takes the pack items
//! that work on oneself and heal nothing (stims), each tag at most once every
//! [`STIM_TICKS`]. Before, they were taken only before a fight, and a fight
//! that starts out of a conversation has no before.

//!
//! (route-v94) The shield is raised again as soon as it is used up (a follower
//! whose own AI renews it lasted longer than the leader did), and an empty one
//! is changed for one from the pack. A device is not used again on a kind of
//! foe that proved immune to it. Of several grenades, each is thrown once at a
//! kind of foe and then the one that hurt it most.
//!
//! (route-v117) A grenade takes the round of attacks. One is thrown only while
//! its power has done more a throw than the leader's attacks a round, and
//! (route-v118) so is a device used on a foe.

use super::*;

/// (route-v94) How long after an order its outcome is put down to it.
const OUTCOME_TICKS: u64 = 270;
/// (route-v117) Rounds of the leader's attacks seen before they are compared
/// with a throw, and the throws made before that.
const ROUNDS_MEASURED: i64 = 3;
const THROWS_UNMEASURED: i64 = 3;
/// (route-v181) Below this share of its hit points a leader who wears no shield
/// puts one on, and the two arm slots such an item goes on.
const SHIELD_HURT_PERCENT: i32 = 67;
const ARM_SLOTS: u32 = (1 << 7) | (1 << 8);
/// (route-v108) How long after its order a device may not show as the
/// current action yet.
const DEVICE_STARTS_TICKS: u64 = 3;

/// (route-v94) What the leader's devices and grenades did, by the power they
/// cast and the tag of the foe.
#[derive(Debug, Default)]
pub(super) struct FoeNotes {
    immune: BTreeSet<(i32, String)>,
    /// Damage dealt and foes hurt.
    blasts: BTreeMap<(i32, String), (i64, i64)>,
    /// (route-v117) The leaders' attack rounds and the damage of their hits.
    rounds: BTreeMap<EntityId, (i64, i64)>,
    /// (route-v117) Throws of each power and the damage they did.
    throws: BTreeMap<i32, (i64, i64)>,
    /// The last device: its power, its target and when.
    aimed: Option<(i32, EntityId, u64)>,
    /// The last grenade: its power and when.
    thrown: Option<(i32, u64)>,
}

impl FoeNotes {
    /// A creature was immune to what it had to save against.
    pub(super) fn immune(&mut self, creature: EntityId, kind: String, now: u64) {
        if let Some((power, target, at)) = self.aimed
            && target == creature
            && now.saturating_sub(at) <= OUTCOME_TICKS
        {
            self.immune.insert((power, kind));
        }
    }

    /// A foe was hurt by an effect of the leader's.
    pub(super) fn blast(&mut self, kind: String, amount: i32, now: u64) {
        if let Some((power, at)) = self.thrown
            && now.saturating_sub(at) <= OUTCOME_TICKS
        {
            let (sum, hits) = self.blasts.entry((power, kind)).or_default();
            *sum += i64::from(amount);
            *hits += 1;
            self.throws.entry(power).or_default().1 += i64::from(amount);
        }
    }

    /// (route-v117) A leader starts a round of attacks.
    pub(super) fn round(&mut self, leader: EntityId) {
        self.rounds.entry(leader).or_default().0 += 1;
    }

    /// (route-v117) A leader's attack hurts a foe.
    pub(super) fn hit(&mut self, leader: EntityId, amount: i32) {
        self.rounds.entry(leader).or_default().1 += i64::from(amount);
    }

    /// (route-v117) Whether a throw of this power is worth a round of the
    /// leader's attacks, by what both have done so far: a throw takes the
    /// round. Until enough rounds are seen only a few throws are made, none of
    /// a power that did nothing.
    pub(super) fn pays(&self, power: i32, leader: EntityId) -> bool {
        let (throws, hurt) = self.throws.get(&power).copied().unwrap_or_default();
        let (rounds, dealt) = self.rounds.get(&leader).copied().unwrap_or_default();
        if rounds < ROUNDS_MEASURED {
            let all: i64 = self.throws.values().map(|(n, _)| n).sum();
            return (throws == 0 || hurt > 0) && all < THROWS_UNMEASURED;
        }
        throws == 0 || hurt * rounds > dealt * throws
    }

    /// A grenade of this power is thrown at this kind of foe.
    pub(super) fn throws(&mut self, power: i32, kind: String, now: u64) {
        self.thrown = Some((power, now));
        self.throws.entry(power).or_default().0 += 1;
        self.blasts.entry((power, kind)).or_default();
    }

    /// What a grenade of this power is worth against this kind of foe: one
    /// not thrown yet comes first, then the damage a foe took.
    pub(super) fn worth(&self, power: i32, kind: &str) -> i64 {
        self.blasts
            .get(&(power, kind.to_string()))
            .map_or(i64::MAX, |(sum, hits)| sum / (*hits).max(1))
    }
}

impl RoutePolicy {
    /// (route-v94) The tag of a creature, which its kind shares.
    pub(super) fn foe_kind(&self, obs: &Observation<'_>, id: EntityId) -> String {
        obs.module
            .entities
            .iter()
            .chain(self.spawned.iter())
            .find(|e| e.id == id)
            .and_then(|e| e.tag.as_deref())
            .unwrap_or_default()
            .to_ascii_lowercase()
    }

    /// (route-v94) Whether the item works on its user only and has a charge.
    fn works_on_user(o: &ItemOptionsView) -> bool {
        o.activation_power.is_some()
            && o.use_category == ItemUseCategory::Other
            && o.legal_target_kinds.self_target
            && !o.legal_target_kinds.creature
            && o.charges.is_none_or(|c| c > 0)
    }

    pub(super) fn rule_item_power_in_fight(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        // (route-v176) Foes the plan runs past are no fight, but their blows ask
        // for the shield too: the party ran past three droids with eight
        // shields unused, and fell.
        let running = self.goal_runs_past_foes() && self.hit_by_spared(f.obs);
        if !(fight.in_combat || running) || self.leader_worn_items.is_empty() {
            return None;
        }
        let now = f.obs.snapshot.tick.0;
        // (route-v94) What works on oneself is free: no round is waited for.
        let device_rests = self
            .item_power_at
            .is_some_and(|t| now.saturating_sub(t) < ITEM_POWER_TICKS);
        let own_rests = self
            .self_power_at
            .is_some_and(|t| now.saturating_sub(t) < SELF_POWER_TICKS);
        let acts = f.leader_status.and_then(|s| s.current_action.as_ref());
        let uses = acts.is_some_and(|a| matches!(a.kind, ActionKind::Item | ActionKind::Cast));
        // (route-v108) The order for a device stands until it is carried out:
        // an attack given on the next tick took its place every time, and T3-M4
        // shot at one droid for an hour at half its rate.
        if let Some(since) = self.item_power_at.map(|t| now.saturating_sub(t))
            && (since <= DEVICE_STARTS_TICKS || (uses && since <= OUTCOME_TICKS))
        {
            return Some(Self::hold(
                "device_order_stands",
                "combat",
                "the order for a device stands",
            ));
        }
        if (device_rests && own_rests) || uses {
            return None;
        }
        let target = self.pick_hostile(&fight.in_sight);
        if target.is_none() && !running {
            return None;
        }
        let tough = running
            || fight.hostiles.iter().any(|aff| {
                self.hostile_max_hp
                    .get(&aff.target)
                    .is_some_and(|hp| *hp >= TOUGH_FOE_HP)
            });
        let hurt = f
            .leader_status
            .is_some_and(|s| s.current_hp * 100 < s.max_hp * SHIELD_HURT_PERCENT);
        let wears_shield = self.leader_worn_items.values().any(|i| {
            self.cached_item_options
                .get(i)
                .is_some_and(Self::works_on_user)
        });
        let mut unknown = Vec::new();
        let mut usable = None;
        let mut on_self = None;
        let mut empty = None;
        let kind = target.map_or_else(String::new, |t| self.foe_kind(f.obs, t.target));
        for (slot, item) in self.leader_worn_items.iter().map(|(s, i)| (*s, *i)) {
            match self.cached_item_options.get(&item) {
                None => unknown.push(Query::ItemOptions {
                    actor: f.leader,
                    item,
                }),
                Some(o) => {
                    let aimed = o.activation_power.is_some()
                        && o.use_category == ItemUseCategory::Other
                        && o.legal_target_kinds.creature
                        && o.charges.is_none_or(|c| c > 0)
                        && !self
                            .foe_notes
                            .immune
                            .contains(&(o.activation_power.unwrap_or(-1), kind.clone()))
                        // (route-v118) A device takes the round, as a throw does.
                        && self
                            .foe_notes
                            .pays(o.activation_power.unwrap_or(-1), f.leader);
                    if aimed && usable.is_none() {
                        usable = Some((item, o.activation_power.unwrap_or(-1)));
                    }
                    if Self::works_on_user(o)
                        && !own_rests
                        && tough
                        && on_self.is_none()
                        && !self.worn_held_back(f, slot)
                    {
                        on_self = Some(item);
                    }
                    if o.activation_power.is_some()
                        && o.charges == Some(0)
                        && o.legal_target_kinds.self_target
                        && !o.legal_target_kinds.creature
                    {
                        empty = Some(slot);
                    }
                }
            }
        }
        if !unknown.is_empty() {
            return Some(Decision {
                queries: unknown,
                reasons: vec![DecisionReason {
                    code: "item_power_options".to_string(),
                    explanation: "reading what the worn items do".to_string(),
                }],
                ..Decision::default()
            });
        }
        if let Some(item) = on_self {
            self.self_power_at = Some(now);
            return Some(Decision {
                commands: vec![CoreCommand::UseItem {
                    actor: f.leader,
                    item,
                    target: f.leader,
                    queue: QueueMode::Free,
                }],
                reasons: vec![DecisionReason {
                    code: "worn_item_on_self".to_string(),
                    explanation: format!("using worn item {item:?} on oneself in a tough fight"),
                }],
                ..Decision::default()
            });
        }
        // (route-v94) The worn one is empty: one from the pack takes its place.
        if let Some(slot) = empty
            && tough
            && !own_rests
            && let Some(item) = self.shields_in_pack(f).into_iter().find(|i| {
                self.cached_item_options.get(i).is_some_and(|o| {
                    Self::works_on_user(o) && o.equipment.iter().any(|e| e.slot == slot && e.legal)
                })
            })
        {
            return Some(Decision {
                commands: vec![CoreCommand::Equip {
                    actor: f.leader,
                    item,
                    slot,
                }],
                reasons: vec![DecisionReason {
                    code: "fresh_shield".to_string(),
                    explanation: format!(
                        "{item:?} takes the place of the empty one in slot {slot}"
                    ),
                }],
                ..Decision::default()
            });
        }
        // (route-v181) None is worn: the arms hold something better for the rest
        // of the time, and the shields stayed in the pack for whole games. A
        // leader who is hurt puts one on.
        if empty.is_none()
            && tough
            && !own_rests
            && (hurt || self.reserve_open())
            && !wears_shield
            && let Some(d) = self.shield_from_pack(f)
        {
            return Some(d);
        }
        if device_rests {
            return None;
        }
        let (target, (item, power)) = target.zip(usable)?;
        self.foe_notes.throws(power, kind, now);
        self.foe_notes.aimed = Some((power, target.target, now));
        self.item_power_at = Some(now);
        self.active_intent = None;
        Some(Decision {
            commands: vec![CoreCommand::UseItem {
                actor: f.leader,
                item,
                target: target.target,
                queue: QueueMode::Replace,
            }],
            reasons: vec![DecisionReason {
                code: "item_power_in_fight".to_string(),
                explanation: format!(
                    "using worn item {item:?} on hostile {:?} at {} mm",
                    target.target, target.distance_mm
                ),
            }],
            goal: Some(GoalInfo {
                kind: "combat".to_string(),
                target_node: None,
                entity_id: Some(target.target),
                summary: "worn item's power on a foe".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// The pack items for the arms that the plan does not hold back, those it
    /// held until now first (route-v185: they are the ones worth keeping).
    fn shields_in_pack(&self, f: &Frame<'_>) -> Vec<ItemId> {
        let mut arms: Vec<&ItemView> = f
            .inventory_items
            .iter()
            .copied()
            .filter(|it| it.equip_slots & ARM_SLOTS != 0 && !self.held_back(f, it))
            .collect();
        arms.sort_by_key(|it| self.plan_hold(&it.tag).is_none());
        arms.iter().map(|it| it.item).collect()
    }

    /// (route-v181) Puts on the first pack item for the arms that works on its
    /// user; what such items do is read first, each once.
    fn shield_from_pack(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let arms = self.shields_in_pack(f);
        let found = arms.iter().find_map(|i| {
            let o = self.cached_item_options.get(i)?;
            let slot = o.equipment.iter().find(|e| e.legal)?.slot;
            Self::works_on_user(o).then_some((*i, slot))
        });
        if let Some((item, slot)) = found {
            return Some(Decision {
                commands: vec![CoreCommand::Equip {
                    actor: f.leader,
                    item,
                    slot,
                }],
                reasons: vec![DecisionReason {
                    code: "shield_from_pack".to_string(),
                    explanation: format!("hurt in a tough fight: {item:?} goes on slot {slot}"),
                }],
                ..Decision::default()
            });
        }
        let unread: Vec<Query> = arms
            .into_iter()
            .filter(|i| !self.cached_item_options.contains_key(i) && self.options_asked.insert(*i))
            .map(|item| Query::ItemOptions {
                actor: f.leader,
                item,
            })
            .collect();
        (!unread.is_empty()).then(|| Decision {
            queries: unread,
            reasons: vec![DecisionReason {
                code: "shield_options".to_string(),
                explanation: "reading what the pack items for the arms do".to_string(),
            }],
            ..Decision::default()
        })
    }

    /// See the module docs (route-v88).
    pub(super) fn rule_stims_alone(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        // (route-v155) And only once somebody fights the party.
        if !fight.in_combat || fight.engaged.is_empty() {
            return None;
        }
        let foes = fight
            .hostiles
            .iter()
            .filter_map(|aff| self.hostile_max_hp.get(&aff.target).copied());
        let alone = f.obs.snapshot.control.party.len() == 1;
        // (route-v103) Beside companions only when the foes are many or
        // strong: KotOR II's three assassin droids have 170 hit points each.
        let hard = if alone {
            foes.into_iter().any(|hp| hp >= TOUGH_FOE_HP)
        } else {
            foes.sum::<i32>() >= HARD_FIGHT_HP
        };
        if !hard {
            return None;
        }
        let now = f.obs.snapshot.tick.0;
        // (route-v120) One at a time: each takes the round's free item, and
        // seventeen ordered at once kept the healing items out for rounds.
        let waits = self.stims_at.values().max().is_some_and(|at| {
            now < at + HEAL_ORDER_TICKS && self.last_item_used_tick.is_none_or(|used| used < *at)
        });
        if waits
            || self
                .free_item_next
                .get(&f.leader)
                .is_some_and(|next| now < *next)
        {
            return None;
        }
        let mut unknown = Vec::new();
        let takes = |it: &&&ItemView| it.usable && !self.held_back(f, it);
        for it in f.inventory_items.iter().filter(takes) {
            let Some(opts) = self.cached_item_options.get(&it.item) else {
                unknown.push(Query::ItemOptions {
                    actor: f.leader,
                    item: it.item,
                });
                continue;
            };
            let tag = it.tag.to_ascii_lowercase();
            if opts.use_category != ItemUseCategory::Other
                || !opts.legal_target_kinds.self_target
                || self
                    .stims_at
                    .get(&tag)
                    .is_some_and(|t| now.saturating_sub(*t) < STIM_TICKS)
            {
                continue;
            }
            self.stims_at.insert(tag, now);
            return Some(Decision {
                commands: vec![CoreCommand::UseItem {
                    actor: f.leader,
                    item: it.item,
                    target: f.leader,
                    queue: QueueMode::Free,
                }],
                reasons: vec![DecisionReason {
                    code: "stim_alone".to_string(),
                    explanation: format!("a hard fight: taking {:?}", it.item),
                }],
                ..Decision::default()
            });
        }
        (!unknown.is_empty()).then(|| Decision {
            queries: unknown,
            reasons: vec![DecisionReason {
                code: "stim_options".to_string(),
                explanation: "reading what the usable pack items do".to_string(),
            }],
            ..Decision::default()
        })
    }
}

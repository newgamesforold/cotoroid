// SPDX-License-Identifier: GPL-3.0-or-later

//! What the policy learns from a tick: its progress signature, the events it reads and the module-entry reset.

use super::*;

/// Whether an event leaves the leader's affordance answer as it was: walking,
/// a script that ran and did nothing the core reports, an accepted order, the
/// blows of a round. What is not listed counts as a change (a door, a death, a
/// new enemy seen, a conversation, a refusal, an item), so a new event kind is
/// on the safe side.
fn keeps_affordances(ev: &CoreEvent) -> bool {
    match ev {
        CoreEvent::EntityMoved { .. }
        | CoreEvent::TargetReached { .. }
        | CoreEvent::PathPlanned { .. }
        | CoreEvent::SteerStopped { .. }
        | CoreEvent::SteerSuppressed { .. }
        | CoreEvent::AnimationStarted { .. }
        | CoreEvent::ScriptRan { .. }
        | CoreEvent::TriggerExited { .. }
        | CoreEvent::Presentation { .. }
        | CoreEvent::AttackResolved { .. }
        | CoreEvent::Damaged { .. }
        | CoreEvent::InitiativeRolled { .. }
        | CoreEvent::CombatRoundEnded { .. }
        | CoreEvent::CombatRoundVisual { .. }
        | CoreEvent::SavingThrowRolled { .. }
        | CoreEvent::EffectApplied { .. }
        | CoreEvent::EffectRemoved { .. } => true,
        CoreEvent::CommandResult { outcome, .. } => !matches!(outcome, CommandOutcome::Rejected(_)),
        _ => false,
    }
}

impl RoutePolicy {
    /// Whether the leader's last affordance answer can stand for this tick
    /// (policy v19; the query is the bot's largest cost): it is for the same
    /// leader and the same progress signature (module, journal, party, living
    /// creatures, open doors, conversation), no event that may change it has
    /// arrived, and it is at most [`AFFORDANCE_REUSE_TICKS`] old, or
    /// [`AFFORDANCE_FIGHT_TICKS`] with the party fighting or a hostile near.
    pub(super) fn affordances_still_good(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
        sig: &ProgressSignature,
    ) -> bool {
        let Some(last) = &self.affordance_answer else {
            return false;
        };
        let party_fights = obs.snapshot.entities.iter().any(|e| {
            e.in_combat && !e.dead && (e.id == leader || obs.snapshot.control.party.contains(&e.id))
        });
        let good_for = if party_fights || last.hostile_near {
            AFFORDANCE_FIGHT_TICKS
        } else {
            AFFORDANCE_REUSE_TICKS
        };
        last.leader == leader
            && !last.dirty
            && obs.snapshot.tick.0 < last.tick.saturating_add(good_for)
            && last.sig == *sig
    }

    /// The answer this tick's first query round chose to reuse.
    pub(super) fn reused_answer(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
    ) -> Option<Arc<Vec<Affordance>>> {
        if self.affordances_reused_at != Some(obs.snapshot.tick.0) {
            return None;
        }
        self.affordance_answer
            .as_ref()
            .filter(|a| a.leader == leader)
            .map(|a| Arc::clone(&a.answer))
    }

    /// Keep a new answer of the leader's for the next ticks.
    pub(super) fn remember_affordances(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        sig: &ProgressSignature,
        answer: &[Affordance],
    ) {
        let hostile_near = answer.iter().any(|a| {
            a.kind == EntityKind::Creature
                && (a.hostile == Some(true) || a.action == Some(DefaultAction::Attack))
                && a.distance_mm <= AFFORDANCE_HOSTILE_MM
                && !obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == a.target && e.dead)
        });
        self.affordance_answer = Some(AffordanceAnswer {
            tick: obs.snapshot.tick.0,
            leader,
            sig: sig.clone(),
            hostile_near,
            dirty: false,
            answer: Arc::new(answer.to_vec()),
        });
    }

    /// The whole query round again, with the companions' affordances: the
    /// runner replaces the earlier results with the answers.
    pub(super) fn requery_with_members(&self, obs: &Observation<'_>, leader: EntityId) -> Decision {
        Decision {
            queries: self.tick_queries(obs, leader, true, true),
            reasons: vec![DecisionReason {
                code: "query_member_affordances".to_string(),
                explanation: "a lock needs a companion's Security option".to_string(),
            }],
            ..Decision::default()
        }
    }

    pub(super) fn signature(&self, obs: &Observation<'_>) -> ProgressSignature {
        // (route-v189) A door broken down is a way opened too, and it never
        // reads as open: it goes from the world. The exit behind the upper
        // force field of KotOR II's sky ramp was walked to once, before the
        // field fell, and never again.
        let standing = &obs.snapshot.entities;
        let broken = obs
            .module
            .entities
            .iter()
            .filter(|d| d.kind == EntityKind::Door && standing.iter().all(|e| e.id != d.id))
            .map(|d| d.id);
        let open_doors = standing
            .iter()
            .filter(|e| e.kind == EntityKind::Door && (e.dead || e.open == Some(true)))
            .map(|e| e.id)
            .chain(broken)
            .collect();

        let live_creatures = obs
            .snapshot
            .entities
            .iter()
            .filter(|e| e.kind == EntityKind::Creature && !e.dead)
            .count();

        let dialogue_node = obs
            .snapshot
            .dialogue
            .as_ref()
            .map(|d| (d.conversation.0, d.entry));

        ProgressSignature {
            module: obs.module.module.clone(),
            journal_count: self.journal_entries.len(),
            party: obs.snapshot.control.party.clone(),
            live_creatures,
            open_doors,
            dialogue_node,
            kinds_held: self.ever_held.len(),
        }
    }

    pub(super) fn update_active_intent(&mut self, obs: &Observation<'_>, sig: &ProgressSignature) {
        if let Some(intent) = &mut self.active_intent {
            if obs.snapshot.dialogue.is_none()
                && obs
                    .snapshot
                    .control
                    .locks
                    .iter()
                    .all(|l| l.blocks.is_empty())
            {
                intent.ticks += 1;
            }
            let leader = obs.snapshot.control.leader.unwrap_or(obs.module.player);
            let pos = |id: EntityId| {
                obs.snapshot
                    .entities
                    .iter()
                    .find(|e| e.id == id)
                    .map(|e| e.position)
            };
            if let (Some(a), Some(b)) = (pos(leader), pos(intent.target)) {
                let (closest, progressed) = approach_progress(
                    self.intent_closest,
                    intent.target,
                    approach_distance_mm(a, b),
                );
                self.intent_closest = Some(closest);
                if progressed {
                    intent.ticks = 0;
                }
            }
            let target_dead = obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == intent.target && e.dead);
            let target_open = obs
                .snapshot
                .entities
                .iter()
                .any(|e| e.id == intent.target && e.open == Some(true))
                // (route-v187) The core holds the use while the lid opens.
                && !self.opening_to_use.contains(&intent.target);

            if target_dead || target_open {
                self.active_intent = None;
            } else if intent.ticks > HUNT_GIVE_UP_TICKS {
                if intent.command_name == "attack" {
                    self.blocked_hostiles
                        .insert(intent.target, (self.world_epoch, obs.snapshot.tick.0));
                }
                self.unreachable_targets
                    .insert((sig.clone(), intent.target));
                let is_door = obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == intent.target && e.kind == EntityKind::Door);
                if !is_door {
                    self.visited_interacts.insert(intent.target);
                    self.unreached_placeables
                        .insert((sig.open_doors.clone(), intent.target));
                }
                self.active_intent = None;
            }
        }
    }

    /// Reads the events of the step that just ended, once per tick (the
    /// runner offers the same events again in each query round): the world
    /// epoch, what a door's fail-to-open script did, and hostiles an approach
    /// failed on.
    pub(super) fn observe_events(&mut self, obs: &Observation<'_>, leader: EntityId) {
        let tick = obs.snapshot.tick.0;
        if self.last_observed_tick == Some(tick) {
            return;
        }
        self.last_observed_tick = Some(tick);
        // (route-v38) What scripts create here, for tags the module view
        // does not hold.
        for ev in obs.events {
            match ev {
                cotoroid_protocol::CoreEvent::ObjectCreated {
                    descriptor,
                    creator,
                    ..
                } => {
                    let left_by = creator.and_then(|c| {
                        obs.module
                            .entities
                            .iter()
                            .chain(self.spawned.iter())
                            .find(|d| d.id == c && d.kind == EntityKind::Creature)
                            .and_then(|d| d.tag.clone())
                    });
                    if let (EntityKind::Placeable, Some(tag)) = (descriptor.kind, left_by) {
                        self.creature_bags.insert(descriptor.id, tag);
                    }
                    self.spawned.retain(|d| d.id != descriptor.id);
                    self.spawned.push(descriptor.clone());
                }
                cotoroid_protocol::CoreEvent::EntityDestroyed { entity, .. } => {
                    self.spawned.retain(|d| d.id != *entity);
                }
                _ => {}
            }
        }

        if let Some(answer) = &mut self.affordance_answer {
            answer.dirty |= obs.events.iter().any(|ev| !keeps_affordances(ev));
        }

        self.observe_healer_events(obs.events, &obs.snapshot.control.party);
        // (route-v29) An `obj:` candidate that took the party to another
        // module is an exit.
        if let Some((id, name)) = self.last_candidate.clone()
            && obs.events.iter().any(|ev| {
                matches!(ev, CoreEvent::InteractionCompleted {
                    target,
                    effect: cotoroid_protocol::InteractEffect::TransitionRequested,
                    ..
                } if *target == id)
            })
        {
            if name.starts_with("obj:") {
                self.obj_exits.insert(name);
            }
            self.last_candidate = None;
        }
        for ev in obs.events {
            if self.leader_unreachable.0 != Some(leader) {
                self.leader_unreachable = (Some(leader), 0);
            }
            match ev {
                CoreEvent::InteractionFailed {
                    actor,
                    reason: cotoroid_protocol::InteractionFailure::Unreachable,
                    ..
                } if *actor == leader => {
                    if self.leader_unreachable.1 == 0 {
                        self.leader_fail_from = obs
                            .snapshot
                            .entities
                            .iter()
                            .find(|e| e.id == leader)
                            .map(|e| e.position);
                    }
                    self.leader_unreachable.1 += 1;
                }
                CoreEvent::InteractionCompleted {
                    actor,
                    target,
                    hooks,
                    ..
                } if *actor == leader => {
                    self.leader_unreachable.1 = 0;
                    self.last_completed = Some(*target);
                    if hooks.contains(&ScriptHook::Used) {
                        self.used_at = Some((*target, tick));
                    }
                }
                // (route-v138) The explorer opens a thing to see what it does
                // and is done with it; what lies in it is still to be taken
                // (the datapad of KotOR II's Korriban academy stayed behind).
                CoreEvent::ContainerOpened {
                    container,
                    actor,
                    reopened: false,
                    items,
                    ..
                } if *actor == leader && !items.is_empty() => {
                    self.visited_interacts.remove(container);
                    if let Some(spot) = Self::container_spot(obs, *container) {
                        self.looted_spots.remove(&spot);
                    }
                }
                _ => {}
            }
            // (route-v69) See `loot_misses`.
            match ev {
                CoreEvent::InteractionFailed {
                    target,
                    reason: cotoroid_protocol::InteractionFailure::Unreachable,
                    ..
                } if obs
                    .snapshot
                    .entities
                    .iter()
                    .any(|e| e.id == *target && e.kind == EntityKind::Placeable) =>
                {
                    self.loot_misses += 1;
                }
                CoreEvent::InteractionCompleted { actor, .. }
                    if obs.snapshot.control.party.contains(actor) =>
                {
                    self.loot_misses = 0;
                }
                _ => {}
            }
            self.observe_power_event(ev, leader, tick);
            self.powers.note_withstood(ev, &obs.snapshot.control.party);
            self.note_mender(ev, &obs.snapshot.control.party);
            match ev {
                CoreEvent::EffectApplied {
                    target,
                    effect,
                    kind: cotoroid_protocol::EffectKind::Poison,
                    ..
                } => {
                    self.poisoned.entry(*target).or_default().insert(*effect);
                }
                // (route-v94) The leader's shield is used up: the next one may
                // be raised at once.
                CoreEvent::EffectRemoved {
                    target,
                    kind: cotoroid_protocol::EffectKind::ForceShield,
                    ..
                } if *target == leader => {
                    self.self_power_at = None;
                }
                CoreEvent::SavingThrowRolled {
                    creature,
                    result: cotoroid_protocol::SaveResult::Immune,
                    ..
                } => {
                    let kind = self.foe_kind(obs, *creature);
                    self.foe_notes.immune(*creature, kind, obs.snapshot.tick.0);
                }
                CoreEvent::EffectRemoved {
                    target,
                    effect,
                    kind: cotoroid_protocol::EffectKind::Poison,
                    ..
                } => {
                    if let Some(set) = self.poisoned.get_mut(target) {
                        set.remove(effect);
                        if set.is_empty() {
                            self.poisoned.remove(target);
                        }
                    }
                }
                _ => {}
            }
            if let CoreEvent::CommandResult {
                outcome:
                    CommandOutcome::Rejected(RejectReason::CannotAttack(AttackRefusal::ModeUnavailable)),
                ..
            } = ev
                && let Some(pair) = self.pending_mode
            {
                self.mode_unavailable.insert(pair);
            }
            if let CoreEvent::CommandResult {
                outcome: CommandOutcome::Rejected(RejectReason::CannotEquip(_)),
                ..
            } = ev
                && let Some(pair) = self.pending_hint_equip
            {
                self.equip_refused.insert(pair);
            }
            match ev {
                CoreEvent::StoreOpened {
                    store,
                    credits,
                    sells,
                    buys,
                    stock,
                    ..
                } => {
                    self.credits = Some(*credits);
                    self.open_store = Some(OpenShop {
                        store: *store,
                        sells: *sells,
                        stock: stock.clone(),
                        bought: 0,
                        buys: *buys,
                        offers: Vec::new(),
                        offers_asked: false,
                        sold_for_credits: false,
                        ticks: 0,
                        failed: false,
                        offered: stock.iter().map(|s| s.item.item).collect(),
                        gear_asked: BTreeSet::new(),
                        gear_bought: BTreeSet::new(),
                    });
                }
                CoreEvent::StoreClosed { .. } => self.forget_stock(),
                CoreEvent::UnlockAttempted {
                    actor,
                    target,
                    roll: Some(roll),
                    bonus,
                    dc,
                    success: false,
                    ..
                } if *roll < 20 && bonus.saturating_add(20) >= *dc => {
                    self.locks_within_skill.insert((*actor, *target));
                }
                CoreEvent::ItemBought { credits, units, .. } => {
                    self.credits = Some(*credits);
                    if let Some(shop) = &mut self.open_store {
                        shop.bought += *units;
                    }
                }
                CoreEvent::ItemSold { credits, .. } | CoreEvent::CreditsChanged { credits, .. } => {
                    self.credits = Some(*credits);
                }
                CoreEvent::CommandResult {
                    outcome: CommandOutcome::Rejected(RejectReason::CannotTrade(_)),
                    ..
                } => {
                    if let Some(shop) = &mut self.open_store {
                        shop.failed = true;
                    }
                }
                _ => {}
            }
            if let CoreEvent::ItemEquipped { owner, .. } | CoreEvent::ItemUnequipped { owner, .. } =
                ev
            {
                self.mode_unavailable.retain(|(who, _)| who != owner);
            }
            // (route-v81) Another weapon may wear down what the last did not.
            if let CoreEvent::ItemEquipped { owner, slot, .. } = ev
                && *slot == SLOT_RIGHT_WEAPON
            {
                self.blunt_hits.retain(|(who, _), _| who != owner);
            }
            if let CoreEvent::CommandResult {
                // (route-v139) Out of range: what the container's script did had
                // moved the leader off before the take came.
                outcome:
                    CommandOutcome::Rejected(RejectReason::CannotTake(
                        TakeRefusal::NotOpen | TakeRefusal::OutOfRange,
                    )),
                ..
            } = ev
                && let Some(body) = self.pending_take.take()
            {
                self.close_due = None;
                let entry = self.take_refused.entry(body).or_insert((0, 0));
                entry.1 += 1;
                entry.0 = tick + TAKE_RETRY_TICKS;
                if entry.1 <= MAX_TAKE_REFUSALS {
                    self.visited_interacts.remove(&body);
                    if let Some(spot) = Self::container_spot(obs, body) {
                        self.looted_spots.remove(&spot);
                    }
                }
            }
            // (route-v109) Only tries that came to nothing count: a companion
            // who joins late has a dozen levels to take.
            if let CoreEvent::LevelGained { creature, .. } = ev {
                self.level_up_attempts.remove(creature);
            }
            if let CoreEvent::Died { entity, .. } = ev {
                self.min_hp_guarded.remove(entity);
                // A goal the creature was while alive (a talk, an approach) does
                // not cover its body: the pack is a new thing to loot (v12).
                self.visited_interacts.remove(entity);
            }
            match ev {
                CoreEvent::Died { .. } => self.change_counts[0] += 1,
                CoreEvent::ItemMoved { .. } => self.change_counts[1] += 1,
                CoreEvent::ExperienceChanged { .. } => self.change_counts[2] += 1,
                // The party gained, lost or used items (loot, a purchase, a
                // gift): its gear is looked at again (route-v26).
                CoreEvent::ItemsChanged { holders, .. }
                    if holders
                        .iter()
                        .any(|h| obs.snapshot.control.party.contains(h)) =>
                {
                    self.gear_dirty = true;
                }
                _ => {}
            }
            if let CoreEvent::OpenStateChanged {
                entity,
                open: true,
                by,
                ..
            } = ev
            {
                // A door that has opened has done its job; a script that shuts
                // and seals it later is not waiting on anything.
                self.opened_doors.insert(*entity);
                self.hook_watch.remove(entity);
                // (route-v69) And the way to the containers given up.
                self.loot_misses = 0;
                // (route-v68) It may have shut the way to an exit trigger.
                for t in &self.exit_trigger_ents {
                    self.walked_triggers.remove(t);
                }
                let party = &obs.snapshot.control.party;
                if !by.is_some_and(|b| party.contains(&b)) {
                    self.renew_exits_given_up(obs, *entity);
                }
            }
            match ev {
                CoreEvent::InteractionCompleted {
                    tick,
                    target,
                    hooks,
                    ..
                } if hooks.contains(&ScriptHook::FailToOpen) => {
                    let epoch = self.world_epoch;
                    let talk = self.talk_epoch;
                    let watch = self.hook_watch.entry(*target).or_default();
                    if watch.clicks > 0 && epoch == watch.epoch_at_click {
                        watch.stale_clicks += 1;
                    } else {
                        watch.stale_clicks = 0;
                    }
                    watch.clicks += 1;
                    watch.last_click_tick = tick.0;
                    watch.epoch_at_click = epoch;
                    watch.talk_at_click = talk;
                    watch.instructions_changed = false;
                    watch.issued_tick = None;
                }
                CoreEvent::ScriptRan {
                    caller: ScriptObject::Entity(door),
                    source: ScriptSource::Hook(ScriptHook::FailToOpen),
                    instructions,
                    ..
                } => {
                    let watch = self.hook_watch.entry(*door).or_default();
                    if watch
                        .last_instructions
                        .is_some_and(|before| before != *instructions)
                    {
                        watch.instructions_changed = true;
                        watch.stale_clicks = 0;
                    }
                    watch.last_instructions = Some(*instructions);
                }
                CoreEvent::AttackEnded {
                    actor,
                    target,
                    reason: AttackEndReason::Unreachable,
                    ..
                } if *actor == leader => {
                    self.blocked_hostiles
                        .insert(*target, (self.world_epoch, tick));
                }
                CoreEvent::ItemUsed {
                    actor,
                    item,
                    charges_left,
                    consumed,
                    ..
                } if *actor == leader => {
                    // (route-v94) A worn item just emptied is read again.
                    // (route-v169) Not a stack of medpacs, which has no
                    // charges: a waiting party used one of each and stopped.
                    let heals = self
                        .cached_item_options
                        .get(item)
                        .is_some_and(|o| o.use_category == ItemUseCategory::HealingItem);
                    if *charges_left == 0 && !consumed && !heals {
                        self.cached_item_options.remove(item);
                    }
                    self.last_item_used_tick = Some(tick);
                    self.heal_order = None;
                    if obs
                        .snapshot
                        .entities
                        .iter()
                        .any(|e| e.id == leader && e.in_combat)
                    {
                        self.free_item_next
                            .insert(leader, tick + FREE_ITEM_ROUND_TICKS);
                    }
                }
                CoreEvent::DialogueStarted {
                    conversation, kind, ..
                } => {
                    if *kind != cotoroid_protocol::DialogueKind::Bark {
                        self.walk_talked_short();
                    }
                    self.talk_epoch += 1;
                    if *kind == cotoroid_protocol::DialogueKind::Bark {
                        self.bark = Some(*conversation);
                    }
                }
                CoreEvent::DialogueEnded { .. } => {
                    self.talk_epoch += 1;
                }
                CoreEvent::CombatRoundVisual {
                    attacker, target, ..
                } if *attacker == leader => {
                    self.foe_notes.round(leader);
                    // (route-v130) A foe the leader trades blows with is no
                    // approach that never ends: a duel of 1500 ticks was given
                    // up as out of reach, and the leader rested under the
                    // blows until the foe counted again.
                    if let Some(intent) = self.active_intent.as_mut()
                        && intent.command_name == "attack"
                        && intent.target == *target
                    {
                        intent.ticks = 0;
                    }
                }
                CoreEvent::Damaged {
                    tick,
                    target,
                    source,
                    amount,
                    applied,
                    prevented,
                    cause,
                    ..
                } => {
                    // Its own bolt, sent back by a deflection: nobody to fight.
                    let own_bolt = *source == Some(*target)
                        && matches!(cause, cotoroid_protocol::DamageCause::Attack(_));
                    let source = &source.filter(|_| !own_bolt);
                    if *source == Some(leader)
                        && matches!(cause, cotoroid_protocol::DamageCause::Attack(_))
                    {
                        self.foe_notes.hit(leader, *applied);
                    }
                    if *source == Some(leader)
                        && *cause == cotoroid_protocol::DamageCause::Effect
                        && !obs.snapshot.control.party.contains(target)
                    {
                        let kind = self.foe_kind(obs, *target);
                        self.foe_notes.blast(kind, *amount, tick.0);
                    }
                    if let Some(src) = source
                        && obs.snapshot.control.party.contains(target)
                    {
                        *self.foe_dealt.entry(*src).or_default() += i64::from(*applied);
                    }
                    // (route-v129) A trigger is nobody's attacker: the gas
                    // and the mines of KotOR II's tunnels hurt the leader
                    // every few seconds, and as a living foe they kept the
                    // loot rules shut for good.
                    let by_trigger = source.is_some_and(|src| {
                        obs.snapshot
                            .entities
                            .iter()
                            .any(|e| e.id == src && e.kind == EntityKind::Trigger)
                    });
                    if by_trigger {
                        // Nobody to fight.
                    } else if *target == leader
                        && let Some(src) = source
                    {
                        self.attacked_by.insert(*src, tick.0);
                    } else if obs.snapshot.control.party.contains(target)
                        && let Some(src) = source
                        && !obs.snapshot.control.party.contains(src)
                    {
                        self.members_hit_by.insert(*src, (*target, tick.0));
                    }
                    // (route-v52) Hurt by something that is not a creature (a
                    // steam vent, a trap): the party does not stand and wait
                    // for regeneration there.
                    let party_hit =
                        *target == leader || obs.snapshot.control.party.contains(target);
                    let by_creature = source.is_some_and(|s| {
                        obs.snapshot
                            .entities
                            .iter()
                            .any(|e| e.id == s && e.kind == EntityKind::Creature)
                    });
                    if party_hit && *applied > 0 && !by_creature && !own_bolt {
                        self.hurt_by_world_at = Some(tick.0);
                    }
                    // (route-v50) A locked object the leader's hits wear down is
                    // being opened: its order budget starts again, so a long bash
                    // that makes progress is not given up as an order that never
                    // ends (the budget ran from the first, useless bash before
                    // the right tool was in hand).
                    if *source == Some(leader) && *applied > 0 && prevented.is_none() {
                        self.lock_committed_since.insert(*target, tick.0);
                        self.blunt_hits.remove(&(leader, *target));
                        // (route-v110) Nor are its orders spent: a line that
                        // each blow brings up cut four of them short before
                        // KotOR II's second force field fell.
                        for ((_, object), tracking) in &mut self.lock_states {
                            if object == target {
                                tracking.bash_attempts = 0;
                            }
                        }
                    }
                    // (route-v81) One too hard for what the leader holds.
                    // (route-v162) Nor does one the game holds at its last hit
                    // point fall to more blows: KotOR II's force fields are
                    // for one companion's arm, and the bot hit one for half an
                    // hour.
                    if *source == Some(leader)
                        && *applied == 0
                        && matches!(prevented, None | Some(DamagePrevented::MinOneHp))
                    {
                        *self.blunt_hits.entry((leader, *target)).or_default() += 1;
                    }
                    // (route-v49) The creature just talked to that hurts the
                    // party is no ally: its grace ends (the Sith governor's
                    // talk ends in his attack, and the leader left the party
                    // to him while it looted).
                    if source.is_some()
                        && *source == self.ally_grace_owner
                        && obs.snapshot.control.party.contains(target)
                    {
                        self.ally_grace_until = 0;
                    }
                    if matches!(prevented, Some(DamagePrevented::MinOneHp)) {
                        self.min_hp_guarded.insert(*target, tick.0);
                    }
                    let hits = self.recent_hits.entry(*target).or_default();
                    hits.retain(|(t, _)| t.saturating_add(HIT_MEMORY_TICKS) > tick.0);
                    hits.push((tick.0, *amount));
                }
                // (route-v187) Counted at once, the party's own lid set off a
                // retry of something else that broke off the use.
                CoreEvent::OpenStateChanged {
                    entity,
                    open: true,
                    by: Some(by),
                    ..
                } if obs.snapshot.control.party.contains(by)
                    && obs
                        .snapshot
                        .entities
                        .iter()
                        .any(|e| e.id == *entity && e.kind == EntityKind::Placeable) =>
                {
                    self.opening_to_use.insert(*entity);
                }
                // Broken off: the lid is shut again and nothing has changed.
                CoreEvent::OpenStateChanged {
                    entity,
                    open: false,
                    ..
                } if self.opening_to_use.remove(entity) => {}
                CoreEvent::InteractionCompleted { target, .. }
                    if self.opening_to_use.remove(target) =>
                {
                    self.world_epoch += 1;
                }
                CoreEvent::ObjectCreated { .. }
                | CoreEvent::EntityDestroyed { .. }
                | CoreEvent::Died { .. }
                | CoreEvent::LockChanged { .. }
                | CoreEvent::OpenStateChanged { .. }
                | CoreEvent::JournalUpdated { .. }
                | CoreEvent::LevelGained { .. }
                | CoreEvent::PartyMemberJoined { .. }
                | CoreEvent::PartyMemberLeft { .. } => {
                    self.world_epoch += 1;
                }
                _ => {}
            }
        }
        self.pending_mode = None;
        self.pending_hint_equip = None;
    }

    /// Whether a hostile the bot could not reach is still left alone: the
    /// world has not changed since the failure and [`HOSTILE_RETRY_TICKS`]
    /// have not passed (creatures keep moving in a fight, so a path that was
    /// blocked by a body or a door in the way may be free later).
    pub(super) fn hostile_blocked(&self, target: EntityId, now: u64) -> bool {
        self.blocked_hostiles
            .get(&target)
            .is_some_and(|(epoch, since)| {
                *epoch == self.world_epoch && now < since + HOSTILE_RETRY_TICKS
            })
    }

    /// A click on a locked door whose fail-to-open script is watched: due when
    /// the world changed since the last click or the script ran differently,
    /// after a back-off, and until the cap.
    pub(super) fn hook_retry_due(&self, door: EntityId, now: u64) -> bool {
        let Some(watch) = self.hook_watch.get(&door) else {
            return false;
        };
        if watch.clicks == 0 || watch.clicks >= MAX_HOOK_CLICKS || self.opened_doors.contains(&door)
        {
            return false;
        }
        if watch
            .issued_tick
            .is_some_and(|issued| now < issued + HOOK_BACKOFF_PER_CLICK * 4)
        {
            return false;
        }
        if watch.stale_clicks >= MAX_STALE_CLICKS && watch.epoch_at_click == self.world_epoch {
            return false;
        }
        let changed = watch.instructions_changed
            || watch.epoch_at_click.max(watch.epoch_at_issue) < self.world_epoch
            || watch.talk_at_click.max(watch.talk_at_issue) < self.talk_epoch;
        let waited = now.saturating_sub(watch.last_click_tick);
        let backoff = if watch.instructions_changed {
            0
        } else {
            HOOK_BACKOFF_PER_CLICK * u64::from(watch.clicks)
        };
        changed && waited >= backoff
    }

    /// (route-v85) Entity ids restart with each module: what was learned about a
    /// person is not about whoever has the number here. On Peragus the player is
    /// T3-M4 for three modules, under the number the main character has in the
    /// next: a medpac refused to the droid was never offered to the main
    /// character, who died with ten of them in the pack.
    fn forget_people(&mut self) {
        self.armor_checked.clear();
        self.attacked_by.clear();
        self.blunt_hits.clear();
        self.foe_dealt.clear();
        self.cutting = None;
        self.cutter_tries.clear();
        self.locks_within_skill.clear();
        self.equip_refused.clear();
        self.equip_tried.clear();
        self.gear_asked.clear();
        self.gear_attempts.clear();
        self.gear_options.clear();
        self.gear_pending.clear();
        self.heal_refused.clear();
        self.last_cure.clear();
        self.level_up_attempts.clear();
        self.members_hit_by.clear();
        self.menders.clear();
        self.mode_previews.clear();
        self.mode_unavailable.clear();
        self.npc_entities.clear();
        self.poisoned.clear();
        self.ranged_attack.clear();
        self.recent_hits.clear();
        self.weapon_basis.clear();
        self.weapon_checked.clear();
        self.weapon_left.clear();
        // What an item can be used on is an answer for the one who asked.
        self.cached_item_options.clear();
        self.heal_order = None;
        self.pending_mode = None;
        self.pending_hint_equip = None;
    }

    /// The first tick in a new module: spend or clear the door that led here and
    /// reset every per-module memory.
    pub(super) fn enter_module(&mut self, obs: &Observation<'_>) {
        self.mines = mines::Mines::default();
        // A visit that ended with the world as it was on entry spends the
        // door into that module until something else changes.
        let mark = self.progress_mark(&obs.snapshot.control.party);
        if let Some(entered) = self.entered_mark.take() {
            if entered == mark {
                self.idle_visit_marks
                    .insert(self.current_module.clone(), mark.clone());
            } else {
                self.idle_visit_marks.remove(&self.current_module);
            }
        }
        self.entered_mark = Some(mark);
        let plot = self.plot_mark(&obs.snapshot.control.party);
        *self
            .loop_entries
            .entry((obs.module.module.clone(), plot.clone()))
            .or_default() += 1;
        // (route-v65) Back where it came from with the journal and party as
        // they were: the module left was a dead end from the way in (a floor
        // whose ways on stay locked), and that way in is a failed route until
        // one of them changes.
        let route = self.pocket_mark_now(&obs.snapshot.control.party);
        if obs.module.module == self.previous_module
            && self.arrival_plot.as_deref() == Some(route.as_str())
            // (route-v66) Not while a way on was left untried: then nothing
            // says the module is a dead end.
            && !self.onward_untried
            && let Some(t) = self.arrival_transition
            && self.pocket_routes.insert(t)
        {
            self.dead_dirty = true;
        }
        self.arrival_plot = Some(route);
        // Nothing was looked at yet: a module left before that is no dead end.
        self.onward_untried = true;
        self.previous_module =
            std::mem::replace(&mut self.current_module, obs.module.module.clone());
        // (route-v63) The transition ordered last in the module left is the
        // way the leader came in.
        let from = format!("transition:{}/", self.previous_module);
        self.arrival_transition = self
            .last_transition
            .take()
            .filter(|t| obs.graph.name(*t).starts_with(&from))
            .or_else(|| {
                // (route-v65) Not ordered as a transition (a door rule opened
                // it): the one way from there to here, if only one.
                let here = format!("module:{}", self.current_module);
                let ways: Vec<NodeId> = obs
                    .graph
                    .edges
                    .iter()
                    .filter(|e| {
                        e.kind == EdgeKind::Leads
                            && obs.graph.name(e.from).starts_with(&from)
                            && obs.graph.name(e.to) == here
                    })
                    .map(|e| e.from)
                    .collect();
                match ways.as_slice() {
                    [one] => Some(*one),
                    _ => None,
                }
            });
        if let Some(t) = self.arrival_transition {
            *self.ways_taken.entry(t).or_default() += 1;
        }
        self.spawned.clear();
        self.creature_bags.clear();
        self.worn_tests = obs.graph.worn_item_tests(&self.current_module);
        // (route-v30) Members stuck in the last module are free again.
        self.stuck_members.clear();
        self.ensure_destination_distances(obs.graph);
        if self.route_items.is_empty() {
            for module in self.module_hops.keys() {
                for (tag, _) in obs.graph.worn_item_tests(module) {
                    self.route_items.insert(tag);
                }
            }
            for tag in &self.route_items {
                let modules: BTreeSet<String> = self
                    .module_hops
                    .keys()
                    .filter(|m| !obs.graph.holders_of(tag, m).is_empty())
                    .cloned()
                    .collect();
                if !modules.is_empty() {
                    self.item_modules.insert(tag.clone(), modules);
                }
            }
        }
        for (tag, modules) in &self.item_modules {
            if modules.contains(&self.current_module) && !self.held_tags.contains(tag) {
                *self
                    .item_visits
                    .entry((tag.clone(), self.current_module.clone()))
                    .or_default() += 1;
            }
        }
        self.store_openers = obs.graph.store_openers(&self.current_module);
        self.healers = obs.graph.healers(&self.current_module);
        self.fight_openers = obs.graph.fight_openers(&self.current_module);
        self.talk_hp_wanted.clear();
        self.talk_npc_hp.clear();
        self.healer_trip_taken = false;
        if self.healer_module_set.is_none() {
            self.healer_module_set = Some(obs.graph.healer_modules().into_iter().collect());
        }
        self.powers.enter_module();
        self.forget_people();
        self.explore_walk = None;
        self.look_again_mark = Some(self.progress_mark(&obs.snapshot.control.party));
        self.free_item_next.clear();
        self.party_hurt = false;
        self.gear_dirty = true;
        self.member_heal_units = 0;
        self.affordance_answer = None;
        self.galaxy_consoles = obs.graph.galaxy_map_consoles(&self.current_module);
        self.door_openers = obs.graph.door_openers(&self.current_module);
        self.plot_triggers = obs
            .graph
            .plot_triggers(&self.current_module)
            .into_iter()
            .collect();
        self.exit_triggers = obs
            .graph
            .exit_triggers(&self.current_module)
            .into_iter()
            .collect();
        self.exit_trigger_ents = self
            .exit_triggers
            .iter()
            .flat_map(|n| self.binder.resolve_node(obs.graph, *n, obs.module))
            .collect();
        self.hazard_triggers = obs
            .graph
            .hazard_triggers(&self.current_module)
            .into_iter()
            .flat_map(|n| self.binder.resolve_node(obs.graph, n, obs.module))
            .collect();
        self.spent_locks.clear();
        if let Some(g) = self.goals.as_mut() {
            g.renewed = 0;
        }
        self.unreached_placeables.clear();
        if let Some((node, at)) = self.last_plot_walk.take()
            && obs.snapshot.tick.0 < at.saturating_add(PLOT_EXIT_TICKS)
        {
            self.plot_exits.insert(node);
        }
        self.walked_triggers.clear();
        self.doors_renewed.clear();
        self.doors_before_back.clear();
        // (route-v99) The map is asked anew each time the party is aboard: the
        // next leg may go to another planet.
        self.galaxy_answered = false;
        self.console_tries = 0;
        self.console_cuts = (None, 0);
        self.leave_orders = 0;
        self.door_cuts.clear();
        self.talk_cuts.clear();
        self.transition_orders.clear();
        self.burst_interrupts.clear();
        self.transition_walk = false;
        self.walk_try = None;
        self.last_leave_order = None;
        self.module_nodes = obs
            .graph
            .node_ids()
            .filter(|n| obs.graph.name(*n).contains(&obs.module.module))
            .collect();
        if self.seek_active {
            self.seek_changes += 1;
        }
        self.seek_active = false;
        if self.store_module_set.is_none() {
            self.store_module_set = Some(obs.graph.store_modules().into_iter().collect());
        }
        // Node ids count from zero in each module's world.
        self.line_seen.clear();
        self.line_skipped.clear();
        self.open_store = None;
        self.stock_probed.clear();
        self.item_holders = self
            .route_items
            .iter()
            .map(|tag| (tag.clone(), obs.graph.holders_of(tag, &self.current_module)))
            .filter(|(_, holders)| !holders.is_empty())
            .collect();
        self.door_targets = None;
        self.wear_tried.clear();
        // (route-v70) The writers used in the module left are done, the one
        // that took the party away included.
        let plot = self.plot_mark(&obs.snapshot.control.party);
        for n in std::mem::take(&mut self.writers_ordered) {
            if self.pending_gate_writers.remove(&n) {
                self.gate_writers_done.insert((n, plot.clone()));
            }
        }
        self.visited_interacts.clear();
        self.pathless_tries.clear();
        // Entity ids restart with each module: a body opened in an earlier
        // module is not an open body here (policy v12).
        self.opened_bodies.clear();
        self.take_refused.clear();
        self.close_due = None;
        self.console_skills.clear();
        self.console_leads.clear();
        self.visited_triggers.clear();
        self.visited_talks.clear();
        self.used_at = None;
        self.active_intent = None;
        self.door_walk_leaves = None;
        self.min_hp_guarded.clear();
        self.leader_switches.clear();
        self.lock_committed_since.clear();
        self.lock_tries.clear();
        self.lock_tries_called_off.clear();
        self.lock_handovers.clear();
        self.placeable_uses.clear();
        self.last_completed = None;
        self.loot_misses = 0;
        self.entered_at_one_hp = None;
        // Conversation ids restart with each module (a world of its own),
        // so a resref cached under an id belongs to the module it was seen in.
        self.dialogue_resrefs.clear();
        self.ally_hold_ticks = 0;
        self.hostile_ids.clear();
        self.shoot_orders.clear();
        self.hostile_max_hp.clear();
        self.retry_after.clear();
    }

    /// The journal, rejected commands, failed interactions and ended
    /// conversations of the tick's events.
    pub(super) fn absorb_events(&mut self, obs: &Observation<'_>, sig: &ProgressSignature) {
        let leader = obs.snapshot.control.leader.unwrap_or(obs.module.player);
        for ev in obs.events {
            // (route-v58) The leader reached something in this world state.
            if let CoreEvent::InteractionCompleted { actor, .. } = ev
                && *actor == leader
            {
                self.reached_states.insert(sig.clone());
            }
            if let CoreEvent::PathPlanned {
                entity, corners, ..
            } = ev
                && *entity == leader
            {
                self.note_door_walk(obs, leader, corners);
            }
            match ev {
                cotoroid_protocol::CoreEvent::JournalUpdated { quest, state, .. } => {
                    self.journal_entries.insert(quest.clone(), *state);
                }
                CoreEvent::InteractionFailed {
                    actor,
                    target,
                    reason: cotoroid_protocol::InteractionFailure::Cancelled(cause),
                    ..
                } => {
                    self.forget_lock_try(*actor, *target);
                    if *actor == leader
                        && matches!(
                            cause,
                            cotoroid_protocol::CancelCause::ClearAllActions
                                | cotoroid_protocol::CancelCause::Conversation
                        )
                    {
                        self.note_door_cut(*target);
                        self.note_lock_cut(leader, *target);
                        // (route-v104) The crew's scenes on KotOR II's ship
                        // cancelled three clicks, and the party left on foot.
                        if self.console_cuts.0 == Some(*target)
                            && self.console_cuts.1 < MAX_CONSOLE_CUTS
                        {
                            self.console_cuts.1 += 1;
                            self.console_tries = self.console_tries.saturating_sub(1);
                        }
                    }
                }
                cotoroid_protocol::CoreEvent::CommandResult {
                    outcome: cotoroid_protocol::CommandOutcome::Rejected(r),
                    ..
                } => {
                    // (route-v38) A healing item the member may not use is
                    // not offered to it again.
                    if matches!(
                        r,
                        cotoroid_protocol::RejectReason::CannotUse(
                            cotoroid_protocol::UseRefusal::NotForDroids
                                | cotoroid_protocol::UseRefusal::DroidOnly
                        )
                    ) && let Some(order) = self.heal_order.take()
                    {
                        self.heal_refused.insert(order);
                        self.last_healed_tick = None;
                    }
                    // A body that was not open yet is not a lost target: it
                    // is looted again after a wait (v12).
                    if !matches!(
                        r,
                        cotoroid_protocol::RejectReason::CannotTake(
                            TakeRefusal::NotOpen | TakeRefusal::OutOfRange
                        ) | cotoroid_protocol::RejectReason::CannotUse(_)
                            | cotoroid_protocol::RejectReason::CannotCast(_)
                            | cotoroid_protocol::RejectReason::CannotRest(_)
                    ) && let Some(intent) = self.active_intent.take()
                        && !matches!(
                            r,
                            cotoroid_protocol::RejectReason::WrongContext
                                | cotoroid_protocol::RejectReason::InputLocked(_)
                                | cotoroid_protocol::RejectReason::CannotAttack(
                                    AttackRefusal::ModeUnavailable
                                )
                        )
                    {
                        self.visited_interacts.insert(intent.target);
                        self.unreachable_targets
                            .insert((sig.clone(), intent.target));
                    }
                }
                cotoroid_protocol::CoreEvent::InteractionFailed { target, reason, .. } => {
                    if matches!(
                        reason,
                        cotoroid_protocol::InteractionFailure::Unreachable
                            | cotoroid_protocol::InteractionFailure::TargetGone
                    ) {
                        self.unreachable_targets.insert((sig.clone(), *target));
                        if matches!(reason, cotoroid_protocol::InteractionFailure::Unreachable) {
                            self.chain_site_unreached(obs, *target);
                            self.pathless_targets.insert((sig.clone(), *target));
                            *self.pathless_tries.entry(*target).or_insert(0) += 1;
                            self.unreached_placeables
                                .insert((sig.open_doors.clone(), *target));
                        }
                        let is_door = obs
                            .snapshot
                            .entities
                            .iter()
                            .any(|e| e.id == *target && e.kind == EntityKind::Door);
                        if !is_door {
                            self.visited_interacts.insert(*target);
                            self.retry_after.insert(*target, self.world_epoch);
                        }
                    }
                    if self
                        .active_intent
                        .as_ref()
                        .is_some_and(|i| i.target == *target)
                    {
                        self.active_intent = None;
                    }
                }
                cotoroid_protocol::CoreEvent::DialogueEnded { conversation, .. } => {
                    // A conversation that ended with replies never tried may
                    // go on if it is started again (a menu whose first entry
                    // is "leave"); each creature is asked at most
                    // MAX_RETALKS times.
                    if let Some((owner, resref, offered)) = self.last_dialogue.take() {
                        if !obs.snapshot.control.party.contains(&owner) {
                            self.ally_grace_until = obs.snapshot.tick.0 + ALLY_GRACE_TICKS;
                            self.ally_grace_owner = Some(owner);
                        }
                        let untried = offered.iter().any(|r| {
                            !self
                                .dialogue_reply_attempts
                                .contains_key(&(resref.clone(), *r))
                        });
                        // (route-v54) A conversation that moved the plot on is
                        // held again: the speaker's next lines may go on
                        // (a recording made one fragment at a time).
                        let moved = self
                            .talk_start_plot
                            .take()
                            .is_some_and(|m| m != self.plot_mark(&obs.snapshot.control.party))
                            || std::mem::take(&mut self.talk_wrote_gate);
                        let asked = self.retalk_count.entry(owner).or_default();
                        if (untried || moved) && *asked < MAX_RETALKS {
                            *asked += 1;
                            self.retalk.insert(owner, *asked);
                        }
                    }
                    // (route-v66) A bark stops nobody: a walk ordered before
                    // it goes on and stays the bot's intent.
                    let bark = self.bark == Some(*conversation);
                    if bark {
                        self.bark = None;
                    }
                    if bark
                        && self
                            .active_intent
                            .as_ref()
                            .is_some_and(|i| i.command_name != "talk")
                    {
                        // Kept.
                    } else if let Some(intent) = self.active_intent.take() {
                        if intent.command_name == "talk" {
                            self.visited_interacts.insert(intent.target);
                        } else {
                            self.talked_over = Some(intent);
                        }
                    }
                }
                cotoroid_protocol::CoreEvent::Died { entity, .. }
                    if self
                        .active_intent
                        .as_ref()
                        .is_some_and(|i| i.target == *entity) =>
                {
                    self.active_intent = None;
                }
                _ => {}
            }
        }
    }
}

/// Straight-line ground distance between two positions, in mm.
pub(super) fn approach_distance_mm(a: Position, b: Position) -> i64 {
    let dx = i128::from(a.x_mm) - i128::from(b.x_mm);
    let dy = i128::from(a.y_mm) - i128::from(b.y_mm);
    i64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(i64::MAX)
}

/// The nearest approach to `target` after a leader at `dist` mm, and
/// whether this step got at least [`INTENT_PROGRESS_MM`] nearer than the
/// best so far (policy v35). A new target starts from `dist` with no
/// progress.
pub(super) fn approach_progress(
    closest: Option<(EntityId, i64)>,
    target: EntityId,
    dist: i64,
) -> ((EntityId, i64), bool) {
    match closest {
        Some((t, best)) if t == target => {
            if dist + INTENT_PROGRESS_MM <= best {
                ((t, dist), true)
            } else {
                ((t, best), false)
            }
        }
        _ => ((target, dist), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(index: u32) -> EntityId {
        EntityId {
            index,
            generation: 0,
        }
    }

    #[test]
    fn a_long_walk_that_keeps_closing_in_restarts_the_give_up_count() {
        let door = id(31);
        let (c, p) = approach_progress(None, door, 105_000);
        assert_eq!((c, p), ((door, 105_000), false));
        let (c, p) = approach_progress(Some(c), door, 104_500);
        assert_eq!(
            (c, p),
            ((door, 105_000), false),
            "under a metre is not progress"
        );
        let (c, p) = approach_progress(Some(c), door, 103_900);
        assert_eq!((c, p), ((door, 103_900), true));
        let (c, p) = approach_progress(Some(c), door, 108_000);
        assert_eq!(
            (c, p),
            ((door, 103_900), false),
            "backing off keeps the best"
        );
    }

    #[test]
    fn a_new_target_starts_its_own_approach() {
        let (c, p) = approach_progress(Some((id(31), 2_000)), id(30), 50_000);
        assert_eq!((c, p), ((id(30), 50_000), false));
    }

    #[test]
    fn approach_distance_is_planar() {
        let a = Position {
            x_mm: 0,
            y_mm: 0,
            z_mm: 0,
        };
        let b = Position {
            x_mm: 3_000,
            y_mm: 4_000,
            z_mm: 9_000,
        };
        assert_eq!(approach_distance_mm(a, b), 5_000);
    }
}

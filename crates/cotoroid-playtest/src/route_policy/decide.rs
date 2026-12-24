// SPDX-License-Identifier: GPL-3.0-or-later

//! The top-level order of rules and the reading of a tick's query results.

use super::*;

impl RoutePolicy {
    pub(super) fn rule_party_selection(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        // Priority 3: Party-selection screen
        if obs.snapshot.control.context == PlayContext::PartySelection {
            return Some(self.handle_party_selection(obs));
        }
        None
    }

    /// (route-v65) A conversation whose line toward the destination a skill
    /// check withheld is started again by the party member with the most
    /// ranks in that skill: made leader first, then sent to talk.
    pub(super) fn rule_skill_talk(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        if obs.snapshot.dialogue.is_some() {
            self.skill_talk_sent = None;
            return None;
        }
        if let Some((target, idle)) = self.skill_talk_sent {
            if idle < SKILL_TALK_OPENS_TICKS {
                self.skill_talk_sent = Some((target, idle + 1));
                return Some(Decision {
                    reasons: vec![DecisionReason {
                        code: "skill_talk_opens".into(),
                        explanation: format!("waiting for the talk with {target:?} to open"),
                    }],
                    goal: Some(GoalInfo {
                        kind: "talk".into(),
                        target_node: None,
                        entity_id: Some(target),
                        summary: "waiting for the conversation".into(),
                    }),
                    ..Decision::default()
                });
            }
            self.skill_talk_sent = None;
        }
        let (target, skills) = self.skill_talk.clone()?;
        if !obs.snapshot.entities.iter().any(|e| e.id == target) {
            self.skill_talk = None;
            return None;
        }
        let rank = |m: EntityId| -> i32 {
            let status = if m == f.leader {
                f.leader_status
            } else {
                f.member_statuses.get(&m).copied()
            };
            status
                .map(|s| {
                    skills
                        .iter()
                        .filter_map(|k| s.skills.get(k).copied())
                        .max()
                        .unwrap_or(0)
                })
                .unwrap_or(0)
        };
        if self.skill_talk_tried.contains(&(target, f.leader)) {
            // Made leader for it: talk now, once.
            self.skill_talk = None;
            self.visited_interacts.remove(&target);
            // The walk there is committed: no lock or loot rule takes the
            // lead away from the member on its way.
            self.active_intent = Some(ActiveIntent {
                target,
                command_name: "interact".to_string(),
                ticks: 0,
            });
            self.skill_talk_sent = Some((target, 0));
            return Some(Decision {
                commands: vec![CoreCommand::Interact {
                    actor: f.leader,
                    target,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![DecisionReason {
                    code: "skill_talk".into(),
                    explanation: format!(
                        "talking to {target:?} again as the member with the most ranks in skills {skills:?}"
                    ),
                }],
                goal: Some(GoalInfo {
                    kind: "talk".into(),
                    target_node: None,
                    entity_id: Some(target),
                    summary: "talk again with the skilled member".into(),
                }),
                ..Decision::default()
            });
        }
        let here = rank(f.leader);
        let best = obs
            .snapshot
            .control
            .party
            .iter()
            .copied()
            .filter(|m| *m != f.leader && !self.stuck_members.contains_key(m))
            .filter(|m| !self.skill_talk_tried.contains(&(target, *m)))
            .map(|m| (rank(m), m))
            .filter(|(r, _)| *r > here)
            .max();
        let Some((_, member)) = best else {
            self.skill_talk = None;
            return None;
        };
        self.skill_talk_tried.insert((target, member));
        Some(Decision {
            commands: vec![CoreCommand::SetLeader { actor: member }],
            reasons: vec![DecisionReason {
                code: "switch_leader_for_skill_talk".into(),
                explanation: format!(
                    "making {member:?} leader to talk to {target:?}: most ranks in skills {skills:?}"
                ),
            }],
            goal: Some(GoalInfo {
                kind: "talk".into(),
                target_node: None,
                entity_id: Some(target),
                summary: "switch leader for a skill check".into(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v67) What a placeable's use script starts (a console's
    /// conversation) comes a tick after the use. Until then the bot orders
    /// nothing: a second use would start a second conversation, which opens
    /// when the first is left.
    pub(super) fn rule_used_settles(
        &mut self,
        f: &Frame<'_>,
        fight: &Fight<'_>,
    ) -> Option<Decision> {
        let (target, at) = self.used_at?;
        let now = f.obs.snapshot.tick.0;
        if fight.in_combat
            || f.obs.snapshot.dialogue.is_some()
            || now >= at.saturating_add(USE_SETTLE_TICKS)
        {
            self.used_at = None;
            return None;
        }
        Some(Decision {
            reasons: vec![DecisionReason {
                code: "used_settles".to_string(),
                explanation: format!("{target:?} was just used; waiting for what its script does"),
            }],
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: Some(target),
                summary: "waiting for a use script".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v145) A script keeps the screen black: it is about to show
    /// something, and an order given now may wipe it. Mira's scene on KotOR
    /// II's Malachor starts a second after the fade; sent to a container in
    /// between, she never spoke and the game stood still. Only so long, and
    /// not in a fight. (route-v148) From the moment the screen begins to go
    /// dark: on Nar Shaddaa the bot left Mira's rooms during the fade, and the
    /// scene locked the doors between the party and its attackers.
    fn rule_black_screen(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let fade = &obs.snapshot.presentation.fade;
        let black = match fade.phase {
            cotoroid_protocol::FadePhase::Held => true,
            cotoroid_protocol::FadePhase::Ramping => {
                fade.direction == cotoroid_protocol::FadeDirection::Out
            }
            _ => false,
        } && obs.snapshot.dialogue.is_none();
        if !black {
            self.black_since = None;
            return None;
        }
        let now = obs.snapshot.tick.0;
        let since = *self.black_since.get_or_insert(now);
        let fighting = obs
            .snapshot
            .entities
            .iter()
            .any(|e| e.in_combat && obs.snapshot.control.party.contains(&e.id));
        if fighting || now >= since.saturating_add(BLACK_WAIT_TICKS) {
            return None;
        }
        Some(Decision {
            reasons: vec![DecisionReason {
                code: "black_screen".to_string(),
                explanation: "a script keeps the screen black; waiting for its scene".to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: None,
                summary: "waiting for a scene".to_string(),
            }),
            ..Decision::default()
        })
    }

    /// (route-v64) A conversation start a script queued on the leader (a
    /// module's cutscene on entry) is its current action: the bot, which
    /// never orders one itself, waits for it instead of replacing it.
    /// (route-v68) So does a scripted jump, which often comes before one: an
    /// order given on that tick would wipe the jump and the conversation.
    pub(super) fn rule_scripted_talk_start(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let starting = f
            .leader_status
            .and_then(|s| s.current_action.as_ref())
            .is_some_and(|a| matches!(a.kind, ActionKind::StartConversation | ActionKind::JumpTo));
        if !starting {
            return None;
        }
        Some(Decision {
            reasons: vec![DecisionReason {
                code: "scripted_talk_start".to_string(),
                explanation: "a script moves the leader or starts a conversation for it; waiting"
                    .to_string(),
            }],
            goal: Some(GoalInfo {
                kind: "wait".to_string(),
                target_node: None,
                entity_id: None,
                summary: "waiting for a scripted conversation".to_string(),
            }),
            ..Decision::default()
        })
    }

    pub(super) fn rule_scripted_lock(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        // If control is locked by script/cutscene, wait without issuing commands.
        // (route-v58) Only a lock that blocks something: `SetPlayerRestrictMode`
        // holds one that blocks no command (KotOR II space suits).
        if obs
            .snapshot
            .control
            .locks
            .iter()
            .any(|l| !l.blocks.is_empty())
        {
            return Some(Decision {
                queries: Vec::new(),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "script_control_locked".to_string(),
                    explanation: "waiting for scripted lock to release".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "wait".to_string(),
                    target_node: None,
                    entity_id: None,
                    summary: "waiting for scripted lock".to_string(),
                }),
            });
        }
        None
    }

    /// The queries of a tick's first round: everything but what can wait.
    /// A companion's affordances are asked only by the lock rule that reads
    /// them (see [`Self::requery_with_members`]), and the leader's answer is
    /// reused while [`Self::affordances_still_good`] says so.
    pub(super) fn tick_queries(
        &self,
        obs: &Observation<'_>,
        leader: EntityId,
        leader_affordances: bool,
        member_affordances: bool,
    ) -> Vec<Query> {
        let mut queries = vec![Query::CharacterStatus { actor: leader }];
        if leader_affordances {
            queries.push(Query::Affordances { actor: leader });
        }
        // The party pack is held by the player character whoever leads
        // (ADR-0058, route-v34); it is the "leader pack" of the rules.
        queries.extend([
            Query::Inventory {
                owner: obs.module.player,
            },
            Query::Equipment { owner: leader },
            Query::Journal,
            Query::Credits,
        ]);
        for &member in &obs.snapshot.control.party {
            if member != leader {
                queries.push(Query::CharacterStatus { actor: member });
                if member_affordances {
                    queries.push(Query::Affordances { actor: member });
                }
            }
        }
        // The followers' packs and worn gear are read when the party's gear
        // may have changed (route-v26): items came in, the party or the module
        // changed, or a tough foe was seen. Otherwise their packs are read only
        // while someone is hurt, for the healing rules, as before.
        for &member in &obs.snapshot.control.party {
            if member != leader {
                let own_pack = member != obs.module.player;
                if self.gear_dirty {
                    if own_pack {
                        queries.push(Query::Inventory { owner: member });
                    }
                    queries.push(Query::Equipment { owner: member });
                } else if self.party_hurt && own_pack {
                    queries.push(Query::Inventory { owner: member });
                }
            }
        }
        queries.extend(self.power_queries(obs, leader));
        queries.extend(self.hint_queries(obs, leader));
        queries.extend(self.mode_queries(obs, leader));
        queries.extend(self.burst_queries(obs, leader));
        queries.extend(self.goal_queries(obs));
        // The hit points of the hostiles seen so far (a few a tick).
        for &foe in self
            .hostile_ids
            .iter()
            .filter(|id| !self.hostile_max_hp.contains_key(*id))
            .take(4)
        {
            queries.push(Query::CharacterStatus { actor: foe });
        }
        // (route-v46) The hit points of a creature whose conversation can end
        // in a fight, before the bot talks to it.
        for &who in self
            .talk_hp_wanted
            .iter()
            .filter(|id| !self.talk_npc_hp.contains_key(*id))
            .take(2)
        {
            queries.push(Query::CharacterStatus { actor: who });
        }
        queries
    }

    pub(super) fn rule_query_round_0(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        sig: &ProgressSignature,
    ) -> Option<Decision> {
        // If queries were not yet requested in round 0, request character status and affordances
        if obs.query_results.is_empty() {
            // (route-v182) New body gear may bar powers: they are read at once.
            if self.body_settles(obs.snapshot.tick.0) {
                self.powers.read_now();
                self.gear_dirty = true;
            }
            self.powers.plan_read(obs.snapshot.tick.0);
            let reuse = self.affordances_still_good(obs, leader, sig);
            if obs.snapshot.control.party.len() != self.gear_party_size {
                self.gear_party_size = obs.snapshot.control.party.len();
                self.gear_dirty = true;
            }
            self.gear_read_tick = self.gear_dirty.then_some(obs.snapshot.tick.0);
            self.affordances_reused_at = reuse.then_some(obs.snapshot.tick.0);
            return Some(Decision {
                queries: self.tick_queries(obs, leader, !reuse, false),
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "query_round_0".to_string(),
                    explanation: "inspecting actor status, affordances and party inventory"
                        .to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: None,
            });
        }
        None
    }

    pub(super) fn rule_level_query_answer(&mut self, obs: &Observation<'_>) -> Option<Decision> {
        // The answer to a level-up query arrives alone (the runner replaces the
        // earlier results) and names no actor: apply it to the one asked for.
        if let Some(actor) = self.level_query_actor {
            for res in obs.query_results {
                if let QueryResult::DefaultLevelUpChoices(answer) = res {
                    self.level_query_actor = None;
                    *self.level_up_attempts.entry(actor).or_default() += 1;
                    if let Ok(choices) = answer {
                        return Some(Self::level_up_decision(actor, choices));
                    }
                    break;
                }
            }
        }
        None
    }

    pub(super) fn rule_item_options_read(&mut self, f: &Frame<'_>) -> Option<Decision> {
        let obs = f.obs;
        let leader_status = f.leader_status;
        // The answer to an item-options query arrives alone (the earlier
        // results are replaced): the options are cached, and the decision is
        // made on the next tick with everything in view (policy v9; before,
        // the empty view of this round could issue a stray command).
        if leader_status.is_none()
            && obs.query_results.iter().all(|r| {
                matches!(
                    r,
                    QueryResult::ItemOptions(_)
                            | QueryResult::Store(_)
                            // (route-v86) Asked with the store's offers.
                            | QueryResult::UpgradeItem(_)
                )
            })
        {
            return Some(Decision {
                reasons: vec![DecisionReason {
                    code: "item_options_read".to_string(),
                    explanation: "item options cached; deciding on the next tick".to_string(),
                }],
                ..Decision::default()
            });
        }
        None
    }
}

/// Return the decision of a rule that fired; fall through when it did not.
macro_rules! take {
    ($rule:expr) => {
        if let Some(decision) = $rule {
            return decision;
        }
    };
}

impl RoutePolicy {
    /// A hostile or ally that was unreachable is tried again once the world
    /// has changed since.
    pub(super) fn expire_retries(&mut self) {
        let epoch_now = self.world_epoch;
        let visited = &mut self.visited_interacts;
        self.retry_after.retain(|ent, epoch| {
            if epoch_now > *epoch {
                visited.remove(ent);
                false
            } else {
                true
            }
        });
    }

    /// Read the query results of the tick into a [`Frame`], and note what
    /// they say about the pack and the credits.
    pub(super) fn read_queries<'a>(
        &mut self,
        obs: &'a Observation<'a>,
        leader: EntityId,
        sig: ProgressSignature,
        reused: Option<&'a Vec<Affordance>>,
    ) -> Frame<'a> {
        // Parse query results
        let mut leader_status: Option<&CharacterStatusView> = None;
        let mut leader_affordances: Vec<&Affordance> = Vec::new();
        let mut member_affordances: BTreeMap<EntityId, Vec<&Affordance>> = BTreeMap::new();
        let mut member_statuses: BTreeMap<EntityId, &CharacterStatusView> = BTreeMap::new();
        let mut inventory_items: Vec<&ItemView> = Vec::new();
        let mut member_pack_items: Vec<&ItemView> = Vec::new();
        let mut follower_items: Vec<&ItemView> = Vec::new();
        let mut packs_read = 0;
        let mut leader_equipped_tags: BTreeMap<u8, String> = BTreeMap::new();
        let mut leader_bare = false;
        let mut member_equipped: BTreeMap<EntityId, BTreeMap<u8, String>> = BTreeMap::new();
        let mut equipment_read = 0usize;

        let mut affordance_query_actors = vec![leader];
        for &member in &obs.snapshot.control.party {
            if member != leader {
                affordance_query_actors.push(member);
            }
        }
        let mut aff_actor_idx = 0;

        for res in obs.query_results {
            match res {
                QueryResult::CharacterStatus(Some(status)) => {
                    if status.actor == leader {
                        leader_status = Some(status);
                    }
                    if self.talk_hp_wanted.contains(&status.actor) {
                        let best = self.talk_npc_hp.entry(status.actor).or_insert(0);
                        *best = (*best).max(status.max_hp);
                    }
                    if status.actor != leader
                        && !obs.snapshot.control.party.contains(&status.actor)
                        && (!self.talk_hp_wanted.contains(&status.actor)
                            || self.hostile_ids.contains(&status.actor))
                    {
                        let new_tough = status.max_hp >= TOUGH_FOE_HP
                            && !self.hostile_max_hp.contains_key(&status.actor);
                        self.hostile_max_hp.insert(status.actor, status.max_hp);
                        // A better weapon is wielded against a tough foe:
                        // the party's gear is looked at again (route-v26).
                        self.gear_dirty |= new_tough;
                    }
                    // (route-v45) What each companion is like, for the party
                    // choice: the most hit points seen on it.
                    if obs.snapshot.control.party.contains(&status.actor)
                        && let Some(npc) = self.npc_entities.get(&status.actor)
                    {
                        let best = self.npc_max_hp.entry(*npc).or_insert(0);
                        *best = (*best).max(status.max_hp);
                    }
                    member_statuses.insert(status.actor, status);
                }
                QueryResult::UpgradeItem(Some(view)) => {
                    let room = view
                        .slots
                        .iter()
                        .filter(|s| s.installed.is_none() && s.kind.is_upgrade())
                        .count();
                    self.upgrade_room
                        .insert(view.item.item, u8::try_from(room).unwrap_or(u8::MAX));
                    // (route-v45) Upgrade parts are known by what fits a slot.
                    for s in &view.slots {
                        for c in &s.fits {
                            self.known_upgrades.insert(c.item.tag.to_ascii_lowercase());
                        }
                    }
                }
                QueryResult::Party(view) => {
                    self.someone_away = view.available.iter().any(|a| a.selectable && !a.in_party);
                    for a in &view.available {
                        if let Some(e) = a.entity {
                            self.npc_entities.insert(e, a.npc);
                        }
                    }
                }
                QueryResult::Affordances(affs) => {
                    if let Some(&actor) = affordance_query_actors.get(aff_actor_idx) {
                        aff_actor_idx += 1;
                        if actor == leader {
                            for aff in affs {
                                leader_affordances.push(aff);
                            }
                            self.remember_affordances(obs, leader, &sig, affs);
                        }
                        member_affordances.insert(actor, affs.iter().collect());
                    }
                }
                QueryResult::Inventory(items) => {
                    // The leader's pack is asked for first.
                    if packs_read == 0 {
                        inventory_items.extend(items.iter());
                    } else {
                        follower_items.extend(items.iter());
                    }
                    packs_read += 1;
                }
                QueryResult::Equipment(equipped) => {
                    // The leader's worn gear is asked for first, then each
                    // follower's in party order (route-v26); later answers
                    // (a goal's own reads) are not a member's.
                    let followers_read = self.gear_read_tick == Some(obs.snapshot.tick.0);
                    let owner = if equipment_read == 0 {
                        Some(leader)
                    } else if !followers_read {
                        None
                    } else {
                        obs.snapshot
                            .control
                            .party
                            .iter()
                            .copied()
                            .filter(|m| *m != leader)
                            .nth(equipment_read - 1)
                    };
                    equipment_read += 1;
                    if let Some(owner) = owner {
                        let worn = member_equipped.entry(owner).or_default();
                        for eq in equipped {
                            worn.insert(eq.slot, eq.item.tag.to_ascii_lowercase());
                        }
                    }
                    if equipment_read == 1 {
                        self.leader_worn_items.clear();
                        self.leader_body = equipped
                            .iter()
                            .find(|e| e.slot == SLOT_BODY)
                            .map(|e| e.item.base_item);
                        leader_bare = !equipped.iter().any(|e| e.slot == SLOT_RIGHT_WEAPON);
                        for eq in equipped {
                            leader_equipped_tags.insert(eq.slot, eq.item.tag.to_ascii_lowercase());
                            self.leader_worn_items.insert(eq.slot, eq.item.item);
                        }
                    }
                }
                QueryResult::AttackPreview(Ok(view)) => {
                    self.ranged_attack
                        .insert((view.actor, view.target), view.ranged);
                    if let Some((actor, target, weapon)) = self.ranged_probe
                        && actor == view.actor
                        && target == view.target
                    {
                        self.ranged_items.insert(weapon, view.ranged);
                        self.ranged_probe = None;
                    }
                    self.mode_previews.insert(
                        (view.actor, view.target, view.mode),
                        Self::round_damage(view),
                    );
                }
                QueryResult::Credits(c) => self.credits = Some(*c),
                QueryResult::Store(Some(view)) => {
                    self.credits = Some(view.credits);
                    if let Some(shop) = &mut self.open_store
                        && shop.store == view.store
                    {
                        shop.offers = view.pack.clone();
                    }
                }
                QueryResult::Journal(entries) => {
                    for entry in entries {
                        self.journal_entries.insert(entry.tag.clone(), entry.state);
                    }
                }
                QueryResult::ItemOptions(Some(opts)) => {
                    self.cached_item_options.insert(opts.item, opts.clone());
                    let asked = self.gear_pending.remove(&opts.item).unwrap_or(leader);
                    self.gear_options.insert((asked, opts.item), opts.clone());
                }
                _ => {}
            }
        }

        if aff_actor_idx == 0
            && let Some(answer) = reused
        {
            leader_affordances.extend(answer.iter());
            member_affordances.insert(leader, answer.iter().collect());
        }

        if obs
            .query_results
            .iter()
            .any(|r| matches!(r, QueryResult::Inventory(_)))
        {
            self.held_tags = inventory_items
                .iter()
                .map(|i| i.tag.to_ascii_lowercase())
                .chain(leader_equipped_tags.values().cloned())
                .collect();
            self.ever_held.extend(self.held_tags.iter().cloned());
        }
        // The followers' packs are read every tick for the gear rules
        // (route-v26), but the healing rules see them only while someone is
        // hurt, as before: counting them always changed which store and
        // healing rules fired, and with them the course of whole runs.
        let packs_hurt = self.party_hurt;
        if packs_hurt {
            member_pack_items.extend(follower_items.iter().copied());
        }
        if packs_read > 1 && packs_hurt {
            self.member_heal_units = self.healing_units(&member_pack_items);
        }
        self.heal_units = self.healing_units(&inventory_items) + self.member_heal_units;
        self.read_power_answers(obs, leader);
        self.party_hurt = obs.snapshot.control.party.iter().any(|m| {
            member_statuses
                .get(m)
                .is_some_and(|s| s.alive && s.current_hp < s.max_hp)
        });
        let mut gear_pool: Vec<&ItemView> = Vec::new();
        for it in inventory_items.iter().chain(follower_items.iter()) {
            if !gear_pool.iter().any(|p| p.item == it.item) {
                gear_pool.push(it);
            }
        }
        Frame {
            obs,
            leader,
            sig,
            leader_status,
            leader_affordances,
            member_affordances,
            member_statuses,
            inventory_items,
            member_pack_items,
            leader_equipped_tags,
            leader_bare,
            member_equipped,
            gear_pool,
        }
    }
}

impl Policy for RoutePolicy {
    fn name(&self) -> &'static str {
        POLICY_VERSION
    }

    /// The rules, in the order they are tried; a change of the goal plan's
    /// milestone is noted on the decision taken.
    fn decide(&mut self, obs: &Observation<'_>) -> Decision {
        if self.bursting.is_none() {
            self.bursting = Some(obs.graph.bursting_templates());
        }
        self.bash_focus = self
            .last_bash_tick
            .is_some_and(|t| t.saturating_add(BASH_FOCUS_TICKS) > obs.snapshot.tick.0);
        let mut decision = self.decide_by_rules(obs);
        // (route-v37) A decision that asks queries is not recorded (the
        // runner asks again): the note waits for the one that is.
        if !decision.queries.is_empty() {
            return decision;
        }
        if let Some(note) = self.goals.as_mut().and_then(|g| g.note.take()) {
            decision.reasons.insert(
                0,
                DecisionReason {
                    code: "goal_changed".to_string(),
                    explanation: note,
                },
            );
        }
        decision
    }
}

impl RoutePolicy {
    /// The rules, in the order they are tried; the first that fires decides.
    fn decide_by_rules(&mut self, obs: &Observation<'_>) -> Decision {
        if self.current_module != obs.module.module {
            self.enter_module(obs);
        }

        self.ensure_destination_distances(obs.graph);
        self.refresh_dead_routes(obs);
        self.binder.refresh(obs.module);

        let leader = obs.snapshot.control.leader.unwrap_or(obs.module.player);
        let sig = self.signature(obs);
        self.observe_events(obs, leader);
        self.expire_retries();
        self.update_active_intent(obs, &sig);
        self.absorb_events(obs, &sig);
        self.note_automatic_replies(obs);
        self.update_goals(obs);
        // (route-v131) A walk was chosen for the step before: the scene that
        // ended it may have put the party somewhere else. KotOR II's Khoonda:
        // the battle began with the player at the front, and the leader ran
        // 1000 ticks back to the trigger picked before the last talk.
        if self.transition_walk && self.goals.as_ref().is_some_and(|g| g.note.is_some()) {
            self.walk_cut_short();
            self.explore_walk = None;
            self.transition_walk = false;
        }

        self.crafts = obs.graph.crafts;
        // Screens and queries, before the world is looked at.
        take!(self.rule_party_selection(obs)); // 3
        take!(self.rule_galaxy_map(obs));
        take!(self.rule_upgrade_screen(obs, leader));
        take!(self.rule_swoop_screen(obs)); // (v46)
        take!(self.rule_pazaak(obs));
        take!(self.rule_minigame(obs));
        take!(self.rule_scripted_lock(obs));
        take!(self.rule_stuck_leader(obs, leader)); // (route-v29)
        take!(self.rule_party_tactics(obs));
        take!(self.rule_goal_difficulty(obs));
        take!(self.rule_dialogue(obs, leader, &sig)); // 4
        take!(self.rule_close_container(obs, leader)); // (route-v159)
        take!(self.rule_query_round_0(obs, leader, &sig));
        take!(self.rule_level_query_answer(obs));
        take!(self.rule_level_options_answer(obs));
        take!(self.rule_upgrade_answer(obs)); // route-v45
        let reused = self.reused_answer(obs, leader);
        let f = self.read_queries(obs, leader, sig, reused.as_deref());
        self.cutter = f
            .gear_pool
            .iter()
            .find(|it| {
                self.cutter_tags
                    .iter()
                    .any(|t| crate::goals::tag_matches(t, &it.tag))
            })
            .map(|it| it.item);
        self.worn_now = Self::gear_members(&f).into_iter().collect();
        take!(self.rule_item_options_read(&f));
        take!(self.rule_open_store(&f)); // 4b
        take!(self.rule_black_screen(&f)); // 4c- (route-v145)
        take!(self.rule_scripted_talk_start(&f)); // 4c (route-v64)

        let fight = self.size_up_fight(&f); // 6

        take!(self.rule_cutter_away(&f, &fight)); // 6++ (route-v85)
        take!(self.rule_player_leads_fight(&f, &fight)); // 6+ (route-v77)

        // (route-v109) Levels before the long rest: it came first, so
        // companions fought on far below their level.
        if !fight.in_combat && fight.hostiles.is_empty() {
            take!(self.rule_level_ups(&f)); // 5---
        }

        // Healing.
        // (route-v93) The dead are searched before a long rest: their bodies
        // go after a minute, with the medpacs the rest is for.
        if fight.engaged.is_empty() && self.recovering(&f) {
            take!(self.rule_loot_bodies(&f, &fight)); // 5--
        }
        let rest = self.rule_rest(&f, &fight); // 5-
        if rest.is_some() {
            self.note_fresh(obs.snapshot.tick.0); // (route-v155)
        }
        take!(rest);
        take!(self.rule_emergency_heal(&f)); // 5
        // 5b (to route-v47): a low companion heals itself (ADR-0056 decision 17).
        take!(self.rule_cure_poison(&f)); // 5c (route-v22)

        // Fighting.
        // (route-v56) A grenade first: at a mine from beyond its reach,
        // before the step away that keeps the leader at the edge of it.
        take!(self.rule_shoot_bursts(&f, &fight)); // 6-4 (route-v57)
        take!(self.rule_grenade(&f, &fight)); // 6-
        take!(self.rule_keep_clear_of_bursts(&f, &fight)); // 6-3 (route-v51)
        take!(self.rule_arm_in_fight(&f, &fight)); // (route-v113)
        take!(self.rule_stims_alone(&f, &fight)); // (route-v88)
        take!(self.rule_item_power_in_fight(&f, &fight)); // 6-1 (route-v51)
        take!(self.rule_cast_in_fight(&f, &fight)); // 6-2
        take!(self.rule_attack(&f, &fight));
        take!(self.rule_go_back(&f, &fight)); // 6a0 (route-v75)
        take!(self.rule_ally_fights(&fight)); // 6a
        take!(self.rule_committed_cast(&f)); // 6a2
        take!(self.rule_round_runs_out(&f, &fight)); // 6a3 (route-v67)
        take!(self.rule_order_waits_for_round(&f, &fight)); // 6a3b (route-v85)
        take!(self.rule_used_settles(&f, &fight)); // 6a4 (route-v67)
        take!(self.rule_disarm_mines(&f, &fight)); // 6a5 (route-v82)
        take!(self.rule_door_walk_leaves(&f)); // 6a6 (route-v186)
        take!(self.rule_active_intent(&f, &fight)); // 6b
        take!(self.rule_transition_walk(&f, &fight)); // 6b (route-v52)
        if fight.hostiles.is_empty() {
            take!(self.rule_skill_talk(&f)); // 6c (route-v65)
        }

        // Upkeep: level-ups and equipment.
        if !fight.in_combat {
            take!(self.rule_know_the_pack(&f)); // 6z
            take!(self.rule_level_ups(&f)); // 7
            take!(self.rule_equip_basics(&f)); // 7b
            take!(self.rule_equip_empty_slots(&f)); // 7c
            take!(self.rule_equip_higher_rank(&f)); // 7c+ (route-v145)
            take!(self.rule_tough_foe_prep(&f, &fight)); // 7d, 7e
        }
        take!(self.rule_goal_nowear(&f, &fight)); // 7e1 (route-v21)
        take!(self.rule_wear_tested_items(&f, &fight)); // 7e2
        take!(self.rule_better_armor(&f, &fight)); // 7f
        // A full gear pass found nothing to do: the followers' gear is not
        // read again until something changes (route-v26).
        if !fight.in_combat && self.gear_read_tick == Some(obs.snapshot.tick.0) {
            self.gear_dirty = false;
        }

        // Between planets.
        if !fight.in_combat {
            // (route-v126) The ship's workbench before its map: the party flew
            // on with upgrades in the pack that fitted what it wore.
            if !self.galaxy_consoles.is_empty() {
                take!(self.rule_visit_workbench(&f, &fight)); // 7x2
            }
            // (route-v122) What the plan wants aboard comes before the map: a
            // talk with one of the crew was never had, as the party flew on.
            if !self.galaxy_consoles.is_empty() && self.goal_is_here(&obs.module.module) {
                take!(self.rule_goal_hints(&f, &fight)); // 7y
            }
            // (route-v123) A step that says so (`@needs:crew`) hears the crew
            // out first, wherever they stand.
            // (route-v172) A step that finishes the ship (`@clear`) does so too,
            // and stays aboard until it is over.
            let clears = self.goal_clears(&obs.module.module);
            if !self.galaxy_consoles.is_empty() && (clears || self.goal_hears_crew()) {
                take!(self.rule_talk_unseen(&f)); // 8b
            }
            // (route-v178) Nor does the party leave it during any side step to
            // be done aboard: it walked out into the station after a talk with
            // one of the crew, and did not find back.
            if !self.goal_stays(&obs.module.module) {
                take!(self.rule_use_console(&f)); // 7z
                take!(self.rule_leave_ship(&f)); // 7z2
            }
        }

        // Loot, talk and doors.
        take!(self.rule_visit_healer(&f, &fight)); // 7x (route-v26)
        take!(self.rule_visit_workbench(&f, &fight)); // 7x2 (route-v45)
        take!(self.rule_sweep_containers(&f, &fight)); // 7w (route-v45)
        take!(self.rule_goal_loot(&f, &fight)); // 7w2 (route-v71)
        take!(self.rule_take_opened(&f, &fight)); // 7x3 (route-v107)
        if self.goal_hunts() {
            take!(self.rule_loot_bodies(&f, &fight)); // 7x3 (route-v103)
        }
        take!(self.rule_goal_hints(&f, &fight)); // 7y (route-v21)
        take!(self.rule_loot_bodies(&f, &fight)); // 7b (policy v10)
        // On the road to the goal's module through a module seen before, its
        // containers and people are left alone (route-v22).
        if !self.goal_travelling(&obs.module.module) {
            take!(self.rule_loot_containers(&f, &fight)); // 8
            take!(self.rule_talk_npcs(&f)); // 8b
        }
        // (route-v62) A condition-chain goal of this module still unused
        // comes before the closed doors: one may lead out of the module.
        // (route-v71) So does the way on, on a road the plan calls open,
        // until something proves out of reach: then the shut doors are tried
        // (clicking one may be what the story waits for).
        let straight_on = self.goal_direct(&obs.module.module)
            && !self.unreachable_targets.iter().any(|(s, _)| *s == f.sig);
        if self.chain_site_here(obs) || straight_on {
            take!(self.rule_graph_candidates(&f)); // 8b1
        }
        take!(self.rule_door_retry(&f, &fight)); // 8b2
        take!(self.rule_closed_doors(&f)); // 8c

        // The goal: hunt, graph, explore.
        take!(self.rule_hunt_engaged(&f, &fight)); // 8d
        take!(self.rule_hunt_when_stalled(&f, &fight)); // 8e (route-v43)
        take!(self.rule_graph_candidates(&f)); // 9
        take!(self.rule_explore(&f)); // 10
        take!(self.rule_hunt_leftover(&f, &fight)); // 10b
        if !self.goal_travelling(&obs.module.module) {
            take!(self.rule_talk_unseen(&f)); // 10b2 (route-v69)
        }
        take!(self.rule_look_again(&f)); // 10c

        self.note_idle(&obs.module.module, obs.snapshot.tick.0); // (route-v153)
        Self::idle_wait()
    }
}

/// (route-v29) How many interactions in a row a companion leading may fail as
/// unreachable before the lead goes back to the main character.
const STUCK_LEADER_FAILS: u32 = 3;
/// (route-v30) How far a leader must have walked since its first failure
/// not to count as stuck.
const STUCK_LEADER_MOVE_MM: i64 = 3_000;

/// Whether someone who stood at `from` and stands at `to` has walked away.
fn walked_off(from: cotoroid_protocol::Position, to: cotoroid_protocol::Position) -> bool {
    let (dx, dy) = (from.x_mm - to.x_mm, from.y_mm - to.y_mm);
    dx * dx + dy * dy > STUCK_LEADER_MOVE_MM * STUCK_LEADER_MOVE_MM
}

impl RoutePolicy {
    /// A companion made leader (for a lock, a skill) that can reach nothing
    /// (it stands where it cannot get out, such as an elevator shaft it was
    /// placed in on arrival) hands the lead back to the main character, who
    /// is not left behind such a door: a leader does not rejoin the party.
    pub(super) fn rule_stuck_leader(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
    ) -> Option<Decision> {
        // (route-v191) A member that walked away from where it was stuck is
        // out: Atton starts in a closed room of KotOR II's Peragus hangar, and
        // a door further on opens only to a member with his Security.
        self.stuck_members.retain(|member, from| {
            obs.snapshot
                .entities
                .iter()
                .find(|e| e.id == *member)
                .is_none_or(|e| !walked_off(*from, e.position))
        });
        let player = obs.module.player;
        if leader == player
            || self.leader_unreachable.1 < STUCK_LEADER_FAILS
            || !obs.snapshot.control.party.contains(&player)
        {
            return None;
        }
        // (route-v30) A leader that walked on since its first failure is not
        // stuck: unreachable targets are common, a leader that cannot move is
        // not.
        let here = obs
            .snapshot
            .entities
            .iter()
            .find(|e| e.id == leader)
            .map(|e| e.position);
        let moved = match (self.leader_fail_from, here) {
            (Some(a), Some(b)) => walked_off(a, b),
            _ => false,
        };
        if moved {
            self.leader_unreachable.1 = 0;
            return None;
        }
        self.leader_unreachable = (Some(player), 0);
        if let Some(at) = here {
            self.stuck_members.insert(leader, at);
        }
        self.active_intent = None;
        // (route-v37) What the stuck leader could not reach, the main
        // character may: a door into the next module was given up for good.
        self.unreachable_targets.clear();
        self.pathless_targets.clear();
        self.pathless_tries.clear();
        Some(Decision {
            commands: vec![CoreCommand::SetLeader { actor: player }],
            reasons: vec![DecisionReason {
                code: "stuck_leader_back".to_string(),
                explanation: format!(
                    "leader {leader:?} reached nothing {STUCK_LEADER_FAILS} times; the main character leads again"
                ),
            }],
            ..Decision::default()
        })
    }
}

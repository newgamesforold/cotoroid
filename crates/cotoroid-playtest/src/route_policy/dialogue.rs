// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversations, the party-selection screen and talking to creatures.

use super::*;

/// How a reply ranks, lowest first: the loop rank, the distance to the goal,
/// risky, picked too often (of those, one that leaves first), what it does to a
/// companion's influence (route-v123), whether it moves the alignment the way
/// the plan leans (route-v149, v161), what it changes (inverted), the journal
/// depth, the way to a line that raises an influence, the code-lock depth (route-v59), the unlock
/// depth, whether it ends, attempts, offered without a condition, the content
/// reply number and its place in the list offered.
type ReplyScore = (
    (u8, (bool, usize)),
    u8,
    u32,
    u32,
    bool,
    u8,
    (u8, u8, u8),
    (u8, u8, u8, u8, bool),
    u32,
    bool,
    u32,
    usize,
);

/// (route-v149) How a reply ranks by the side the plan leans to: one that moves
/// the alignment that way first, one that moves it the other way last. A plan
/// that leans to neither side ranks all alike.
fn lean_rank(lean: Option<AlignmentLean>, effects: Option<&ReplyEffects>) -> u8 {
    let (Some(lean), Some(fx)) = (lean, effects) else {
        return 1;
    };
    let (with, against) = match lean {
        AlignmentLean::Dark => (fx.align_dark, fx.align_light),
        AlignmentLean::Light => (fx.align_light, fx.align_dark),
    };
    match (with, against) {
        (true, false) => 0,
        (false, true) => 2,
        _ => 1,
    }
}

/// How many conversation steps ahead a reply is searched for a journal entry
/// (route-v22): a quest offered a few exchanges down is still told apart
/// from small talk.
const REPLY_JOURNAL_LOOKAHEAD: u8 = 8;

/// How many conversation steps ahead a reply is searched for a script that
/// unlocks or opens something (route-v50): a computer's menu is a step or two
/// above the line that opens the door.
const REPLY_UNLOCK_LOOKAHEAD: u8 = 6;
/// (route-v123) How many conversation steps ahead a line that raises a
/// companion's influence is looked for.
const REPLY_INFLUENCE_LOOKAHEAD: u8 = 6;
/// (route-v59) How many links on a step of a code lock is looked for.
const REPLY_LOCK_LOOKAHEAD: u8 = 4;
/// (route-v59) Replies within this many links of a step of a code lock rank
/// with the unlocked ones.
const LOCK_RANK_DEPTH: u8 = 2;

/// (route-v62) How many conversation steps on a reply may lead to a write of a
/// global of the condition chain and still rank with the unlocked ones.
const CHAIN_REPLY_LOOKAHEAD: u8 = 3;

impl RoutePolicy {
    /// (route-v37) The party-table slots the `@needs:npcN` words of the
    /// milestone worked on and the next name, in plan order.
    pub(super) fn plan_wanted_npcs(&self) -> Vec<i32> {
        let Some(g) = self.goals.as_ref() else {
            return Vec::new();
        };
        let Some(i) = g.current else {
            return Vec::new();
        };
        g.plan
            .milestones()
            .iter()
            .skip(i)
            .take(2)
            .flat_map(|m| m.hints.iter())
            .filter_map(|h| match h {
                crate::goals::GoalHint::Needs(w) => w
                    .to_ascii_lowercase()
                    .strip_prefix("npc")
                    .and_then(|n| n.parse::<i32>().ok()),
                _ => None,
            })
            .collect()
    }

    pub(super) fn handle_party_selection(&self, obs: &Observation<'_>) -> Decision {
        if obs.query_results.is_empty() {
            return Decision {
                queries: vec![Query::PartySelection],
                commands: Vec::new(),
                reasons: vec![DecisionReason {
                    code: "query_party_selection".to_string(),
                    explanation: "inspecting party selection slots".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: None,
            };
        }

        // (route-v45) The hit points of the companions on the screen: from the
        // party table when one was a member before, else read here (a new
        // companion joins through this screen).
        let mut seen_hp: BTreeMap<i32, i32> = self.npc_max_hp.clone();
        let statuses: Vec<&CharacterStatusView> = obs
            .query_results
            .iter()
            .filter_map(|r| match r {
                QueryResult::CharacterStatus(Some(s)) => Some(s),
                _ => None,
            })
            .collect();
        for res in obs.query_results {
            if let QueryResult::PartySelection(Some(view)) = res {
                let mut members = Vec::new();
                let max_picks = usize::try_from(view.max_picks).unwrap_or(0);
                for s in &view.slots {
                    if let Some(e) = s.entity
                        && let Some(st) = statuses.iter().find(|st| st.actor == e)
                    {
                        let hp = seen_hp.entry(s.npc).or_insert(0);
                        *hp = (*hp).max(st.max_hp);
                    }
                }
                let unread: Vec<Query> = view
                    .slots
                    .iter()
                    .filter(|s| s.selectable && !seen_hp.contains_key(&s.npc))
                    .filter_map(|s| s.entity)
                    .map(|actor| Query::CharacterStatus { actor })
                    .collect();
                if statuses.is_empty() && !unread.is_empty() {
                    let mut queries = vec![Query::PartySelection];
                    queries.extend(unread);
                    return Decision {
                        queries,
                        commands: Vec::new(),
                        reasons: vec![DecisionReason {
                            code: "query_party_candidates".to_string(),
                            explanation: "reading the hit points of the companions offered"
                                .to_string(),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: None,
                    };
                }

                // 1. Forced members
                for &f in &view.forced {
                    if !members.contains(&f) {
                        members.push(f);
                    }
                }

                // (route-v37) 1b. The companions the plan wants for the
                // milestone worked on or the next (`@needs:npcN`): a door that
                // opens only for one of them (T3-M4 at the Sith base).
                for npc in self.plan_wanted_npcs() {
                    if view.slots.iter().any(|s| s.npc == npc && s.selectable)
                        && !members.contains(&npc)
                        && members.len() < max_picks
                    {
                        members.push(npc);
                    }
                }

                // (route-v45) 1c. A front-liner: the companion seen with the
                // most hit points, so the party has one to hold the foes (the
                // owner played Taris with Zaalbar; the id order left him out).
                // (route-v46) A companion never seen (one who joins through
                // this screen has no body until picked: Zaalbar after the
                // sewers) is tried once, so its hit points are known next time.
                if let Some(unseen) = view
                    .slots
                    .iter()
                    .filter(|s| s.selectable && !members.contains(&s.npc))
                    .filter(|s| !seen_hp.contains_key(&s.npc))
                    .map(|s| s.npc)
                    .min()
                    && members.len() < max_picks
                {
                    members.push(unseen);
                }
                if let Some(tank) = view
                    .slots
                    .iter()
                    .filter(|s| s.selectable && !members.contains(&s.npc))
                    .filter_map(|s| seen_hp.get(&s.npc).map(|hp| (*hp, s.npc)))
                    .max_by_key(|(hp, npc)| (*hp, -npc))
                    .map(|(_, npc)| npc)
                    && members.len() < max_picks
                {
                    members.push(tank);
                }

                // 2. Retain current chosen members
                for slot in &view.slots {
                    if slot.chosen
                        && slot.selectable
                        && !members.contains(&slot.npc)
                        && members.len() < max_picks
                    {
                        members.push(slot.npc);
                    }
                }

                // 3. Fill available slots in NPC-ID order
                let mut available_slots = view.slots.clone();
                available_slots.sort_by_key(|s| s.npc);

                for slot in available_slots {
                    if slot.selectable && !members.contains(&slot.npc) && members.len() < max_picks
                    {
                        members.push(slot.npc);
                    }
                }

                return Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::ChooseParty {
                        members: members.clone(),
                    }],
                    reasons: vec![DecisionReason {
                        code: "choose_party".to_string(),
                        explanation: format!("picked party members: {:?}", members),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "party_selection".to_string(),
                        target_node: None,
                        entity_id: None,
                        summary: "confirm party selection".to_string(),
                    }),
                };
            }
        }

        Decision::default()
    }

    pub(super) fn handle_dialogue(
        &mut self,
        obs: &Observation<'_>,
        dlg: &cotoroid_protocol::DialogueView,
        _sig: &ProgressSignature,
        leader: EntityId,
    ) -> Decision {
        let resref = self
            .dialogue_resrefs
            .get(&dlg.conversation)
            .cloned()
            .unwrap_or_else(|| obs.module.module.clone());
        // (route-v65) The replies are known from the start of the
        // line: one left alone (an empty reply taken by itself) is
        // seen here too.
        if !dlg.replies.is_empty()
            && let Some(owner) = match dlg.owner {
                ScriptObject::Entity(e) => Some(e),
                _ => dlg.speaker,
            }
        {
            let node = |kind: char, i: u32| {
                obs.graph
                    .find(&format!(
                        "dlg:{}@{}#{kind}{i}",
                        resref.to_ascii_lowercase(),
                        obs.module.module.to_ascii_lowercase()
                    ))
                    .or_else(|| {
                        obs.graph
                            .find(&format!("dlg:{}#{kind}{i}", resref.to_ascii_lowercase()))
                    })
            };
            if let Some(entry) = node('e', dlg.entry) {
                let offered: Vec<NodeId> = dlg
                    .replies
                    .iter()
                    .filter_map(|r| node('r', r.reply))
                    .collect();
                self.note_skill_gates(obs, owner, leader, entry, &offered, &[]);
            }
        }
        match dlg.phase {
            cotoroid_protocol::DialoguePhase::Speaking { .. } => {
                if dlg.paused {
                    return Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::Wait],
                        reasons: vec![DecisionReason {
                            code: "dialogue_paused_wait".to_string(),
                            explanation:
                                "a script paused the conversation; waiting for it to resume"
                                    .to_string(),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "dialogue".to_string(),
                            target_node: None,
                            entity_id: None,
                            summary: "conversation paused by a script".to_string(),
                        }),
                    };
                }
                // A line is heard for `SKIP_LINE_AFTER_TICKS`, then skipped
                // once, as a player does (policy v15; before, every line was
                // waited out and voice-over took about two thirds of a
                // 300,000-tick run). A paused conversation and an unskippable
                // one are waited out.
                let now = obs.snapshot.tick.0;
                let seen = *self.line_seen.entry(dlg.node).or_insert(now);
                if dlg.skippable
                    && now >= seen + SKIP_LINE_AFTER_TICKS
                    && self.line_skipped.insert(dlg.node)
                {
                    return Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::SkipNode {
                            actor: leader,
                            node: dlg.node,
                        }],
                        reasons: vec![DecisionReason {
                            code: "dialogue_skip_line".to_string(),
                            explanation: "skipping the rest of the line".to_string(),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: Some(GoalInfo {
                            kind: "dialogue".to_string(),
                            target_node: None,
                            entity_id: None,
                            summary: "skipping the line".to_string(),
                        }),
                    };
                }
                Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::Wait],
                    reasons: vec![DecisionReason {
                        code: if dlg.skippable {
                            "dialogue_wait_line"
                        } else {
                            "dialogue_wait_unskippable"
                        }
                        .to_string(),
                        explanation: "waiting for the dialogue line to end".to_string(),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "dialogue".to_string(),
                        target_node: None,
                        entity_id: None,
                        summary: "listening to the line".to_string(),
                    }),
                }
            }
            cotoroid_protocol::DialoguePhase::AwaitingReply => {
                if dlg.replies.is_empty() {
                    return Decision {
                        queries: Vec::new(),
                        commands: vec![CoreCommand::Wait],
                        reasons: vec![DecisionReason {
                            code: "dialogue_awaiting_no_replies".to_string(),
                            explanation: "dialogue awaiting reply but reply list is empty; waiting"
                                .to_string(),
                        }],
                        candidates: Vec::new(),
                        chosen_action: None,
                        goal: None,
                    };
                }

                if self.talk_conversation != Some(dlg.conversation) {
                    self.talk_conversation = Some(dlg.conversation);
                    self.talk_start_plot = Some(self.plot_mark(&obs.snapshot.control.party));
                    self.talk_wrote_gate = false;
                    self.talk_replies.clear();
                    self.talk_menus.clear();
                    self.talk_aborted = false;
                    // (route-v55) The talk asked for is under way: a console
                    // held again is no longer waiting for it.
                    if let ScriptObject::Entity(owner) = dlg.owner
                        && obs
                            .snapshot
                            .entities
                            .iter()
                            .any(|e| e.id == owner && e.kind == EntityKind::Placeable)
                    {
                        self.retalk.remove(&owner);
                    }
                }

                let resref = self
                    .dialogue_resrefs
                    .get(&dlg.conversation)
                    .cloned()
                    .unwrap_or_else(|| obs.module.module.clone());

                if let Some(owner) = match dlg.owner {
                    ScriptObject::Entity(e) => Some(e),
                    _ => dlg.speaker,
                } {
                    self.last_dialogue = Some((
                        owner,
                        resref.to_ascii_lowercase(),
                        dlg.replies.iter().map(|r| r.reply).collect(),
                    ));
                }

                // Replies are offered: shortest graph distance to the goal
                // first. Among replies the graph does not place (policy v13)
                // the one that changes the world most comes first: what the
                // action scripts of the reply and of the entries after it do
                // (a fight, a journal entry, a new object, a module or
                // conversation), read from content. A reply picked
                // `REPLY_REPEAT_CAP` times without the conversation moving on
                // gives way to the others. Then least attempted, smallest
                // reply index.
                // Policy v20: the replies already chosen in this conversation go
                // behind the rest, and once the menu comes back a reply that ends
                // the conversation comes before the ones chosen before it, whatever
                // the graph says of them: a conversation that returns to its menu
                // never reaches the destination by the same reply.
                // The conversation of a creature the goal plan names for its
                // milestone (route-v22): its replies are told apart by how near
                // a journal entry they lead.
                let owner_tag = match dlg.owner {
                    ScriptObject::Entity(e) => Some(e),
                    _ => dlg.speaker,
                }
                .and_then(|id| obs.module.entities.iter().find(|e| e.id == id))
                .and_then(|e| e.tag.clone());
                let hinted = owner_tag.is_some_and(|t| self.goal_talks_to(&t));
                let looping = dlg
                    .replies
                    .iter()
                    .any(|r| self.talk_replies.contains_key(&r.reply));
                let mut scored_replies: Vec<ReplyScore> = Vec::new();
                let mut offered_nodes: Vec<NodeId> = Vec::new();
                let entry_id = obs
                    .graph
                    .find(&format!(
                        "dlg:{}@{}#e{}",
                        resref.to_ascii_lowercase(),
                        obs.module.module.to_ascii_lowercase(),
                        dlg.entry
                    ))
                    .or_else(|| {
                        obs.graph.find(&format!(
                            "dlg:{}#e{}",
                            resref.to_ascii_lowercase(),
                            dlg.entry
                        ))
                    });

                let lean = self.goals.as_ref().and_then(goals::GoalState::lean);
                // (route-v174) No reply offered is the plan's next one here.
                let off_plan = !dlg.replies.iter().any(|r| {
                    matches!(
                        self.goal_reply_order(&resref, dlg.conversation, dlg.entry, r.reply),
                        Some((false, _))
                    )
                });
                let back_to_menu = self.replies_back_to_open_menu(obs, dlg, &resref);
                for (offered_idx, reply) in dlg.replies.iter().enumerate() {
                    let reply_node_name_module = format!(
                        "dlg:{}@{}#r{}",
                        resref.to_ascii_lowercase(),
                        obs.module.module.to_ascii_lowercase(),
                        reply.reply
                    );
                    let reply_node_name_bare =
                        format!("dlg:{}#r{}", resref.to_ascii_lowercase(), reply.reply);
                    let reply_id = obs
                        .graph
                        .find(&reply_node_name_module)
                        .or_else(|| obs.graph.find(&reply_node_name_bare));
                    let dist = reply_id
                        .and_then(|id| self.destination_distances.get(&id).copied())
                        .unwrap_or(u32::MAX);
                    offered_nodes.extend(reply_id);
                    let effects = reply_id.map(|id| obs.graph.reply_effects(id));
                    // A reply that opens a store comes first while the bot wants
                    // one (policy v15).
                    let change = match effects {
                        Some(fx) if fx.opens_store && self.wants_store() => 3,
                        Some(fx) => fx.state_change(),
                        None => 0,
                    };

                    // Among replies alike so far, in a hinted conversation, the
                    // one nearest a journal state the milestone checks comes
                    // first (route-v22).
                    let journal_depth = reply_id
                        .filter(|_| hinted)
                        .and_then(|id| {
                            obs.graph
                                .reply_journal_depth(id, REPLY_JOURNAL_LOOKAHEAD, &|n| {
                                    self.goal_wants_journal(n)
                                })
                        })
                        .unwrap_or(u8::MAX);
                    // (route-v50) Among replies alike so far, the one nearest a
                    // script that unlocks or opens a door or placeable comes
                    // first: at a computer, the way on is behind its menu, and
                    // the plain reply with the smallest index usually leaves.
                    let unlock_depth = reply_id
                        .and_then(|id| obs.graph.reply_unlock_depth(id, REPLY_UNLOCK_LOOKAHEAD))
                        .unwrap_or(u8::MAX);
                    let influence_depth = reply_id
                        .and_then(|id| {
                            obs.graph
                                .reply_influence_depth(id, REPLY_INFLUENCE_LOOKAHEAD)
                        })
                        .unwrap_or(u8::MAX);
                    // (route-v59) KotOR II code locks: a reply that is a step
                    // of one (a right word, or the last word whose link checks
                    // them all), or within [`LOCK_RANK_DEPTH`] links of one
                    // (the menu item that leads to the words), comes with the
                    // unlocked ones; the nearer first.
                    let lock_depth = reply_id
                        .and_then(|id| obs.graph.reply_lock_depth(id, REPLY_LOCK_LOOKAHEAD))
                        .unwrap_or(u8::MAX);
                    let attempts = self
                        .dialogue_reply_attempts
                        .get(&(resref.to_ascii_lowercase(), reply.reply))
                        .copied()
                        .unwrap_or(0);

                    // A reply after which creatures may turn hostile
                    // (`ChangeToStandardFaction` in a script on or after it)
                    // gives way to the others, however seldom it was tried
                    // (policy v17).
                    let risky = effects.is_some_and(|fx| fx.changes_faction);
                    let uses = self.talk_replies.get(&reply.reply).copied().unwrap_or(0);
                    let ends = reply_id.is_some_and(|id| obs.graph.reply_ends_talk(id));
                    let loop_rank = match (uses, looping) {
                        (0, false) => 0,
                        (0, true) if !risky => 0,
                        (_, true) if ends => 1,
                        (0, _) => 2,
                        (n, _) => 2 + n,
                    };
                    let back_to_open = back_to_menu.contains(&reply.reply);
                    let loop_rank = if back_to_open {
                        loop_rank.min(1)
                    } else if ends && !back_to_menu.is_empty() {
                        loop_rank.max(2)
                    } else {
                        loop_rank
                    };
                    // A reply the plan names comes before all others (route-v24).
                    // (route-v96) In the plan's order, each once a conversation.
                    let named =
                        self.goal_reply_order(&resref, dlg.conversation, dlg.entry, reply.reply);
                    let back = if off_plan && !ends {
                        self.goal_reply_elsewhere(&resref, dlg.conversation, dlg.entry, reply.reply)
                    } else {
                        None
                    };
                    let named = back.or(named);
                    // At a healer the leader went to, the reply nearest the
                    // heal comes next (route-v26).
                    let heal_depth = reply_id
                        .filter(|_| self.wants_heal_reply())
                        .and_then(|id| obs.graph.reply_heal_depth(id, HEAL_REPLY_LOOKAHEAD))
                        .unwrap_or(u8::MAX);
                    // (route-v27) A reply the game offered only after checking
                    // something (papers held, a skill, a plot state) usually
                    // unlocks what the plain ones do not: among replies tried
                    // as often, it comes first.
                    let gated = entry_id
                        .zip(reply_id)
                        .is_some_and(|(e, r)| obs.graph.link_is_conditional(e, r));
                    // (route-v39) A reply the plan forbids (`@noreply`) is
                    // taken only when nothing else is offered.
                    // (route-v55) A gated reply never tried whose condition
                    // reads a global the bot's own replies wrote is the step
                    // its earlier work unlocked (a recording put together at
                    // other consoles, now played): it comes next after one the
                    // plan names.
                    let unlocked = gated
                        && attempts == 0
                        && entry_id.zip(reply_id).is_some_and(|(e, r)| {
                            obs.graph
                                .link_condition_globals(e, r)
                                .iter()
                                .any(|g| self.gate_writes.contains(&obs.graph.global_of(*g)))
                        });
                    // (route-v62) A reply that soon writes a global of the
                    // condition chain is a step toward the withheld line.
                    // (route-v66) Not once it was chosen over and over: then
                    // the way out of the menu is as good.
                    let chained = attempts < REPLY_REPEAT_CAP
                        && reply_id.is_some_and(|id| {
                            obs.graph
                                .reply_global_write_depth(
                                    id,
                                    CHAIN_REPLY_LOOKAHEAD,
                                    &self.chain.globals,
                                )
                                .is_some()
                        });
                    let rank = if self.goal_forbids_reply(&resref, dlg.entry, reply.reply) {
                        3
                    } else if named.is_some() {
                        0
                    } else if unlocked || chained || lock_depth <= LOCK_RANK_DEPTH {
                        1
                    } else {
                        2
                    };
                    scored_replies.push((
                        (rank, named.unwrap_or_default()),
                        heal_depth,
                        loop_rank,
                        dist,
                        risky,
                        // (route-v69) Of those chosen over and over, one
                        // that leaves comes first: a console whose other
                        // replies lead back to its menu is left.
                        match (attempts >= REPLY_REPEAT_CAP && !back_to_open, ends) {
                            (false, _) => 0_u8,
                            (true, true) => 1,
                            (true, false) => 2,
                        },
                        // (route-v123) KotOR II: what a companion thinks of the
                        // player opens their stories and their training (the
                        // bot's word-first choices had cost it most of it).
                        (
                            match effects {
                                Some(fx) if fx.influence_up && !fx.influence_down => 0,
                                Some(fx) if fx.influence_down && !fx.influence_up => 2,
                                _ => 1,
                            },
                            // (route-v161) The plan's side comes before a
                            // fight or a quest the other side offers.
                            lean_rank(lean, effects.as_ref()),
                            u8::MAX - change,
                        ),
                        // (route-v50) Then one that keeps the conversation
                        // going before one that ends it: a computer's menu is
                        // read before it is closed (the plain reply with the
                        // smallest index is often the one that leaves).
                        (
                            journal_depth,
                            lock_depth,
                            unlock_depth,
                            influence_depth,
                            ends,
                        ),
                        attempts,
                        !gated,
                        reply.reply,
                        offered_idx,
                    ));
                }

                // (route-v61) A reply nearer the destination than every one
                // offered, that the entry did not offer (its condition
                // failed), is a route that failed until the plot moves.
                if let Some(entry) = entry_id {
                    let nearest_offered = offered_nodes
                        .iter()
                        .filter_map(|n| self.destination_distances.get(n).copied())
                        .min()
                        .unwrap_or(u32::MAX);
                    let withheld: Vec<NodeId> = obs
                        .graph
                        .next_nodes(entry)
                        .into_iter()
                        .filter(|n| !offered_nodes.contains(n))
                        .filter(|n| {
                            self.destination_distances
                                .get(n)
                                .is_some_and(|d| *d < nearest_offered)
                        })
                        .collect();
                    // (route-v63) A withheld reply now offered seeds the
                    // chain no more.
                    self.chain_withheld
                        .retain(|r, _| !offered_nodes.contains(r));
                    let owner = match dlg.owner {
                        ScriptObject::Entity(e) => Some(e),
                        _ => dlg.speaker,
                    };
                    if let Some(owner) = owner {
                        self.note_skill_gates(obs, owner, leader, entry, &offered_nodes, &withheld);
                    }
                    for n in withheld {
                        self.mark_dead_route(n);
                        if self.chain_spent.contains(&n) {
                            continue;
                        }
                        // (route-v62) What its condition reads seeds the chain.
                        self.chain_withheld.insert(n, entry);
                    }
                    self.chain_seeds = self
                        .chain_withheld
                        .iter()
                        .flat_map(|(r, e)| obs.graph.link_condition_globals(*e, *r))
                        .collect();
                }
                scored_replies.sort();
                let (
                    best_step,
                    _,
                    best_rank,
                    _,
                    _,
                    _,
                    _,
                    _,
                    best_attempts,
                    _,
                    best_reply_idx,
                    best_offered_idx,
                ) = scored_replies[0];

                // Every reply offered has been chosen over and over, the best
                // one twice as often, and none ends the conversation: it is
                // left, once.
                let worn_out = scored_replies.len() > 1
                    && scored_replies
                        .iter()
                        .all(|(_, _, _, _, _, _, _, _, attempts, ..)| {
                            *attempts >= REPLY_REPEAT_CAP
                        })
                    && best_attempts >= MENU_REPEAT_CAP;
                // (route-v97) Not while the plan has a step here that this
                // conversation has not taken: a panel played with for long
                // before the plan came to it was left at once each time.
                let on_plan = matches!(best_step, (0, (false, _)));
                if (best_rank > 2 + REPLY_REPEAT_CAP || worn_out) && !on_plan && !self.talk_aborted
                {
                    self.talk_aborted = true;
                    return Decision {
                        commands: vec![CoreCommand::AbortConversation { actor: leader }],
                        reasons: vec![DecisionReason {
                            code: "dialogue_abort_loop".to_string(),
                            explanation: "the conversation only goes round; leaving it".to_string(),
                        }],
                        goal: Some(GoalInfo {
                            kind: "dialogue".to_string(),
                            target_node: None,
                            entity_id: None,
                            summary: "leaving a conversation that goes round".to_string(),
                        }),
                        ..Decision::default()
                    };
                }
                *self.talk_replies.entry(best_reply_idx).or_default() += 1;
                // (route-v50) A reply that writes a global some conversation
                // opens on counts as progress (see `gate_writes`).
                let chosen_id = obs
                    .graph
                    .find(&format!(
                        "dlg:{}@{}#r{}",
                        resref.to_ascii_lowercase(),
                        obs.module.module.to_ascii_lowercase(),
                        best_reply_idx
                    ))
                    .or_else(|| {
                        obs.graph.find(&format!(
                            "dlg:{}#r{}",
                            resref.to_ascii_lowercase(),
                            best_reply_idx
                        ))
                    });
                if let Some(id) = chosen_id {
                    let gates = self
                        .gate_globals
                        .get_or_insert_with(|| obs.graph.condition_globals());
                    let written: Vec<_> = obs
                        .graph
                        .reply_written_globals(id)
                        .into_iter()
                        .filter(|g| gates.contains(g))
                        .collect();
                    // (route-v54) Even a global already written counts for
                    // talking to this speaker again (a recording made in steps
                    // writes the same globals each time).
                    self.talk_wrote_gate |= !written.is_empty();
                    self.gate_writes.extend(written);
                }
                // (route-v29) A reply the plan names is recorded as taken: the
                // hints after it may act now.
                let on_plan = self.goal_names_reply(&resref, dlg.entry, best_reply_idx);
                if (on_plan || matches!(best_step, (0, (false, _))))
                    && let Some(g) = self.goals.as_mut()
                {
                    if g.talk_taken.0 != Some(dlg.conversation) {
                        g.talk_taken = (Some(dlg.conversation), BTreeSet::new());
                    }
                    g.talk_taken.1.insert((dlg.entry, best_reply_idx));
                }
                if on_plan && let Some(g) = self.goals.as_mut() {
                    g.replies_taken.insert((
                        resref.to_ascii_lowercase(),
                        dlg.entry,
                        best_reply_idx,
                    ));
                    // (route-v37) It also counts for a `*` entry.
                    g.replies_taken.insert((
                        resref.to_ascii_lowercase(),
                        crate::goals::ANY_ENTRY,
                        best_reply_idx,
                    ));
                }

                let chosen_reply_node =
                    format!("dlg:{}#r{}", resref.to_ascii_lowercase(), best_reply_idx);

                *self
                    .dialogue_reply_attempts
                    .entry((resref.to_ascii_lowercase(), best_reply_idx))
                    .or_default() += 1;

                Decision {
                    queries: Vec::new(),
                    commands: vec![CoreCommand::SelectReply {
                        actor: leader,
                        node: dlg.node,
                        reply: u32::try_from(best_offered_idx).unwrap_or(0),
                    }],
                    reasons: vec![DecisionReason {
                        code: "select_dialogue_reply".to_string(),
                        explanation: format!(
                            "selected reply #{} (content index {}) toward destination",
                            best_offered_idx, best_reply_idx
                        ),
                    }],
                    candidates: scored_replies
                        .into_iter()
                        .map(
                            |(_, _, _, d, _, _, (influence, inv_change, align), (_, _, unlock, _, _), att, plain, r_idx, o_idx)| {
                                CandidateScore {
                                    target: format!("reply_#{}", o_idx),
                                    entity_id: None,
                                    score: i64::from(d),
                                    detail: format!(
                                        "content_reply={}, attempts={}, change={}, gated={}, unlock_depth={}, influence={}, align={}",
                                        r_idx,
                                        att,
                                        u8::MAX - inv_change,
                                        !plain,
                                        unlock,
                                        influence,
                                        align
                                    ),
                                }
                            },
                        )
                        .collect(),
                    chosen_action: Some(ChosenAction {
                        name: "select_reply".to_string(),
                        target_node: Some(chosen_reply_node),
                        entity_id: None,
                        command: None,
                    }),
                    goal: Some(GoalInfo {
                        kind: "dialogue".to_string(),
                        target_node: None,
                        entity_id: None,
                        summary: format!("select reply index {}", best_offered_idx),
                    }),
                }
            }
            _ => Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Wait],
                reasons: vec![DecisionReason {
                    code: "dialogue_unknown_phase".to_string(),
                    explanation: "unknown dialogue phase; waiting".to_string(),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: None,
            },
        }
    }

    /// (route-v188) The replies offered at a console that lead back to a menu
    /// of this conversation where a reply is still to be taken. "Back" is
    /// chosen at every visit, so it soon counts as worn out and the bot logged
    /// out after one branch, for good when what it wanted lay behind another.
    /// Such a reply comes before one that ends the conversation. Each return
    /// needs a menu reply not taken yet, so the conversation still ends. A
    /// console the plan has replies for is left to the plan.
    fn replies_back_to_open_menu(
        &mut self,
        obs: &Observation<'_>,
        dlg: &cotoroid_protocol::DialogueView,
        resref: &str,
    ) -> BTreeSet<u32> {
        let console = matches!(dlg.owner, ScriptObject::Entity(owner)
            if obs.snapshot.entities.iter()
                .any(|e| e.id == owner && e.kind == EntityKind::Placeable));
        if !console || self.goal_has_replies_for(resref) {
            return BTreeSet::new();
        }
        let resref = resref.to_ascii_lowercase();
        let module = obs.module.module.to_ascii_lowercase();
        let node = |kind: char, i: u32| {
            obs.graph
                .find(&format!("dlg:{resref}@{module}#{kind}{i}"))
                .or_else(|| obs.graph.find(&format!("dlg:{resref}#{kind}{i}")))
        };
        // What this menu offers, as it stands now: conditions change.
        let offers = dlg
            .replies
            .iter()
            .map(|r| r.reply)
            .filter(|r| {
                !self.goal_forbids_reply(&resref, dlg.entry, *r)
                    && node('r', *r).is_some_and(|id| {
                        !obs.graph.reply_ends_talk(id)
                            && !obs.graph.reply_effects(id).changes_faction
                    })
            })
            .collect();
        self.talk_menus.insert(dlg.entry, offers);
        let open: BTreeSet<NodeId> = self
            .talk_menus
            .iter()
            .filter(|(entry, offers)| {
                **entry != dlg.entry
                    && offers.iter().any(|r| {
                        !self.talk_replies.contains_key(r)
                            && self
                                .dialogue_reply_attempts
                                .get(&(resref.clone(), *r))
                                .is_none_or(|n| *n < REPLY_REPEAT_CAP)
                    })
            })
            .filter_map(|(entry, _)| node('e', *entry))
            .collect();
        dlg.replies
            .iter()
            .map(|r| r.reply)
            .filter(|r| {
                node('r', *r)
                    .is_some_and(|id| obs.graph.next_nodes(id).iter().any(|e| open.contains(e)))
            })
            .collect()
    }

    fn party_in_combat(obs: &Observation<'_>) -> bool {
        let control = &obs.snapshot.control;
        obs.snapshot.entities.iter().any(|e| {
            e.in_combat
                && !e.dead
                && (control.leader == Some(e.id) || control.party.contains(&e.id))
        })
    }

    pub(super) fn rule_dialogue(
        &mut self,
        obs: &Observation<'_>,
        leader: EntityId,
        sig: &ProgressSignature,
    ) -> Option<Decision> {
        // Priority 4: Dialogue and scripted control
        if let Some(dlg) = &obs.snapshot.dialogue {
            if let cotoroid_protocol::ScriptObject::Entity(owner_ent) = dlg.owner {
                self.visited_interacts.insert(owner_ent);
            }
            if let Some(speaker_ent) = dlg.speaker {
                self.visited_interacts.insert(speaker_ent);
            }
            // (route-v73) A bark takes no input and leaves the party free: a
            // fight goes on while it is spoken. Out of a fight it is heard
            // out, since a door's answer decides what is tried next.
            if !holds_party(dlg) && Self::party_in_combat(obs) {
                return None;
            }
            // If we don't have the conversation resref cached and queries haven't run, query it
            if !self.dialogue_resrefs.contains_key(&dlg.conversation)
                && obs.query_results.is_empty()
            {
                return Some(Decision {
                    queries: vec![Query::DialogueIdentity],
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "query_dialogue_identity".to_string(),
                        explanation: "identifying active conversation resref".to_string(),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: None,
                });
            }

            // Cache dialogue identity if returned in query results
            for res in obs.query_results {
                if let QueryResult::DialogueIdentity(Some(id_view)) = res {
                    self.dialogue_resrefs
                        .insert(id_view.conversation_id, id_view.resref.clone());
                }
            }

            return Some(self.handle_dialogue(obs, dlg, sig, leader));
        }
        None
    }

    /// (route-v65) A reply of `entry` withheld behind a skill check that
    /// leads on (one of `toward`, nearer the destination, or to an unlock)
    /// is asked for again by another speaker (`rule_skill_talk`).
    fn note_skill_gates(
        &mut self,
        obs: &Observation<'_>,
        owner: EntityId,
        leader: EntityId,
        entry: NodeId,
        offered: &[NodeId],
        toward: &[NodeId],
    ) {
        if self.skill_talk_tried.contains(&(owner, leader)) {
            return;
        }
        for n in obs.graph.next_nodes(entry) {
            if offered.contains(&n) {
                continue;
            }
            let leads_on = toward.contains(&n)
                || self.destination_distances.contains_key(&n)
                || obs
                    .graph
                    .reply_unlock_depth(n, REPLY_UNLOCK_LOOKAHEAD)
                    .is_some();
            let skills = obs.graph.link_condition_skills(entry, n);
            if leads_on && !skills.is_empty() {
                self.skill_talk = Some((owner, skills));
            }
        }
    }

    /// The place of a creature of this module in the area's list, if it has one.
    fn talk_key(obs: &Observation<'_>, who: EntityId) -> Option<(String, u32)> {
        let index = obs
            .module
            .entities
            .iter()
            .find(|e| e.id == who)
            .and_then(|e| e.git_index)?;
        Some((obs.module.module.clone(), index))
    }

    /// Whether the last conversation with this creature left the world as it
    /// is now (policy v20): the same lines would be heard again for nothing.
    pub(super) fn talk_is_spent(&self, obs: &Observation<'_>, who: EntityId) -> bool {
        Self::talk_key(obs, who)
            .and_then(|key| self.talk_marks.get(&key))
            .is_some_and(|mark| *mark == self.progress_mark(&obs.snapshot.control.party))
    }

    /// The creatures of this module whose conversation can end in a fight
    /// (route-v46), as living creatures of the world.
    pub(super) fn fight_opener_entities(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        let mut out = BTreeSet::new();
        for &node in &self.fight_openers {
            for ent in self.binder.resolve_node(obs.graph, node, obs.module) {
                out.insert(ent);
            }
        }
        out
    }

    /// The summed most hit points of the party in view (route-v46).
    pub(super) fn party_max_hp(
        obs: &Observation<'_>,
        statuses: &BTreeMap<EntityId, &CharacterStatusView>,
    ) -> i32 {
        obs.snapshot
            .control
            .party
            .iter()
            .filter_map(|m| statuses.get(m))
            .map(|s| s.max_hp)
            .sum()
    }

    /// Whether a talk with `who` waits (route-v46): its conversation can end
    /// in a fight and it would outlast the party, or its hit points are not
    /// known yet (they are asked for on the next tick).
    pub(super) fn talk_waits(
        &mut self,
        who: EntityId,
        fighters: &BTreeSet<EntityId>,
        party_hp: i32,
    ) -> bool {
        if !fighters.contains(&who) {
            return false;
        }
        match self.talk_npc_hp.get(&who) {
            Some(hp) => Self::talk_too_risky(*hp, party_hp),
            None => {
                self.talk_hp_wanted.insert(who);
                true
            }
        }
    }

    /// Whether a side talk with a speaker of `npc_hp` hit points, whose
    /// conversation can end in a fight, waits for a stronger party (route-v46).
    pub(super) fn talk_too_risky(npc_hp: i32, party_hp: i32) -> bool {
        npc_hp * 100 > party_hp * RISKY_TALK_PERCENT
    }

    pub(super) fn rule_talk_npcs(&mut self, f: &Frame<'_>) -> Option<Decision> {
        self.talk_npcs(f, false)
    }

    /// (route-v69) Nothing else is left to do: the nearest person not talked
    /// to yet is gone to though nobody sees them from here (a companion who
    /// waits in another room of the ship).
    pub(super) fn rule_talk_unseen(&mut self, f: &Frame<'_>) -> Option<Decision> {
        self.talk_npcs(f, true)
    }

    fn talk_npcs(&mut self, f: &Frame<'_>, unseen: bool) -> Option<Decision> {
        let obs = f.obs;
        let leader = f.leader;
        let sig = &f.sig;
        let leader_affordances = &f.leader_affordances;
        // Priority 8b: Talk to non-party friendly creatures in line of sight
        let mut talkable_npcs: Vec<&&Affordance> = leader_affordances
            .iter()
            .filter(|aff| {
                aff.kind == EntityKind::Creature
                    && aff.action == Some(DefaultAction::Talk)
                    && aff.unavailable.is_none()
                    && !obs.snapshot.control.party.contains(&aff.target)
                    && (self.retalk.contains_key(&aff.target)
                        || (!self.visited_talks.contains(&(sig.clone(), aff.target))
                            && !self.visited_interacts.contains(&aff.target)
                            && !self.talk_is_spent(obs, aff.target)))
                    && (aff.line_of_sight == Some(true)
                        || (unseen
                            && !self
                                .unreachable_targets
                                .contains(&(sig.clone(), aff.target))))
            })
            .collect();

        // (route-v46) A talk that can end in a fight waits while the speaker
        // would outlast the party; its hit points are asked for first.
        if !talkable_npcs.is_empty() {
            let fighters = self.fight_opener_entities(obs);
            let party_hp = Self::party_max_hp(obs, &f.member_statuses);
            talkable_npcs.retain(|aff| !self.talk_waits(aff.target, &fighters, party_hp));
        }

        if !talkable_npcs.is_empty() {
            talkable_npcs.sort_by_key(|aff| (aff.distance_mm, aff.target));
            let npc = talkable_npcs[0];
            self.visited_talks.insert((sig.clone(), npc.target));
            if let Some(key) = Self::talk_key(obs, npc.target) {
                let mark = self.progress_mark(&obs.snapshot.control.party);
                self.talk_marks.insert(key, mark);
            }
            self.visited_interacts.insert(npc.target);
            self.retalk.remove(&npc.target);

            if f.interacting_with(npc.target) {
                return Some(Decision {
                    queries: Vec::new(),
                    commands: Vec::new(),
                    reasons: vec![DecisionReason {
                        code: "talk_approach_committed".to_string(),
                        explanation: format!("approaching NPC {:?} to talk", npc.target),
                    }],
                    candidates: Vec::new(),
                    chosen_action: None,
                    goal: Some(GoalInfo {
                        kind: "dialogue".to_string(),
                        target_node: None,
                        entity_id: Some(npc.target),
                        summary: format!("talking to NPC {:?}", npc.target),
                    }),
                });
            }

            self.active_intent = Some(ActiveIntent {
                target: npc.target,
                command_name: "talk".to_string(),
                ticks: 0,
            });
            return Some(Decision {
                queries: Vec::new(),
                commands: vec![CoreCommand::Interact {
                    actor: leader,
                    target: npc.target,
                    queue: QueueMode::Replace,
                }],
                reasons: vec![DecisionReason {
                    code: "talk_npc".to_string(),
                    explanation: format!("initiating dialogue with NPC {:?}", npc.target),
                }],
                candidates: Vec::new(),
                chosen_action: None,
                goal: Some(GoalInfo {
                    kind: "dialogue".to_string(),
                    target_node: None,
                    entity_id: Some(npc.target),
                    summary: format!("talk to NPC {:?}", npc.target),
                }),
            });
        }
        None
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Distances and hop counts over the plot graph, and the door bookkeeping built on them.

use super::*;

/// (route-v60) What a step that changes module costs in
/// [`compute_destination_distances`]: a route with fewer module changes is
/// nearer, however many conversation lines and scripts it takes.
pub(super) const MODULE_CHANGE_COST: u32 = 1_000;

/// Computes the shortest distances backwards from the destination module node
/// to every node of the graph. Each propagating edge costs one step, and one
/// that changes module (a transition leading to a module, a script starting
/// one) costs [`MODULE_CHANGE_COST`] (route-v60; before, every edge was one
/// step, and two doors looked nearer than a console whose conversation jumps
/// to the destination).
#[must_use]
pub fn compute_destination_distances(
    graph: &PlotGraph,
    dest_module: &str,
) -> BTreeMap<NodeId, u32> {
    compute_destination_distances_without(graph, dest_module, &BTreeSet::new(), &BTreeSet::new())
}

/// (route-v61) [`compute_destination_distances`] with the routes through
/// `excluded` left out: those nodes get no distance, and nothing reaches the
/// destination through them. (route-v62) Each node of `sources` is a goal as
/// near as the destination: distance 0, and routes lead to it too.
#[must_use]
pub fn compute_destination_distances_without(
    graph: &PlotGraph,
    dest_module: &str,
    excluded: &BTreeSet<NodeId>,
    sources: &BTreeSet<NodeId>,
) -> BTreeMap<NodeId, u32> {
    let dest_name = format!("module:{}", dest_module.to_ascii_lowercase());
    let Some(dest_node) = graph.find(&dest_name) else {
        return BTreeMap::new();
    };

    let mut reverse_adj: BTreeMap<NodeId, Vec<(NodeId, u32)>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.kind.propagates() {
            let cost = if matches!(edge.kind, EdgeKind::Leads | EdgeKind::StartsModule) {
                MODULE_CHANGE_COST
            } else {
                1
            };
            reverse_adj
                .entry(edge.to)
                .or_default()
                .push((edge.from, cost));
        }
    }

    let mut dist: BTreeMap<NodeId, u32> = BTreeMap::new();
    let mut heap = std::collections::BinaryHeap::new();
    dist.insert(dest_node, 0);
    heap.push(std::cmp::Reverse((0u32, dest_node)));
    for &s in sources {
        if !excluded.contains(&s) && dist.insert(s, 0).is_none() {
            heap.push(std::cmp::Reverse((0u32, s)));
        }
    }
    while let Some(std::cmp::Reverse((d, u))) = heap.pop() {
        if dist.get(&u).is_some_and(|best| d > *best) {
            continue;
        }
        for &(v, cost) in reverse_adj.get(&u).into_iter().flatten() {
            if excluded.contains(&v) {
                continue;
            }
            let nd = d.saturating_add(cost);
            if dist.get(&v).is_none_or(|best| nd < *best) {
                dist.insert(v, nd);
                heap.push(std::cmp::Reverse((nd, v)));
            }
        }
    }

    dist
}

/// The fewest doors from each module to any module of `wanted` (0 for those),
/// by a breadth-first search backwards over `links` (module to the modules its
/// doors lead to). Modules that cannot reach one are absent.
#[must_use]
pub fn compute_seek_hops(
    links: &BTreeMap<String, BTreeSet<String>>,
    wanted: &BTreeSet<String>,
) -> BTreeMap<String, u32> {
    let mut back: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (from, tos) in links {
        for to in tos {
            back.entry(to.as_str()).or_default().push(from.as_str());
        }
    }
    let mut dist: BTreeMap<String, u32> = BTreeMap::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    for w in wanted {
        dist.insert(w.clone(), 0);
        queue.push_back(w.as_str());
    }
    while let Some(m) = queue.pop_front() {
        let d = dist[m];
        for &p in back.get(m).into_iter().flatten() {
            if !dist.contains_key(p) {
                dist.insert(p.to_string(), d + 1);
                queue.push_back(p);
            }
        }
    }
    dist
}

/// Modules still to cross before the destination, per module resref: the
/// fewest module changes on any route of the plot graph from that module to
/// the destination module (0 for the destination). Modules that cannot reach it
/// are absent.
#[must_use]
pub fn compute_module_hops(graph: &PlotGraph, dest_module: &str) -> BTreeMap<String, u32> {
    let dest_name = format!("module:{}", dest_module.to_ascii_lowercase());
    let Some(dest_node) = graph.find(&dest_name) else {
        return BTreeMap::new();
    };
    let mut reverse_adj: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.kind.propagates() {
            reverse_adj.entry(edge.to).or_default().push(edge.from);
        }
    }
    // Zero-one breadth-first search backwards from the destination: stepping
    // back onto a module node costs one module change, any other node nothing.
    let mut cost: BTreeMap<NodeId, u32> = BTreeMap::new();
    let mut queue: VecDeque<NodeId> = VecDeque::new();
    cost.insert(dest_node, 0);
    queue.push_back(dest_node);
    while let Some(u) = queue.pop_front() {
        let d = cost[&u];
        for &v in reverse_adj.get(&u).into_iter().flatten() {
            let step = u32::from(graph.name(v).starts_with("module:"));
            let nd = d + step;
            if cost.get(&v).is_none_or(|&old| nd < old) {
                cost.insert(v, nd);
                if step == 0 {
                    queue.push_front(v);
                } else {
                    queue.push_back(v);
                }
            }
        }
    }
    cost.iter()
        .filter_map(|(&n, &c)| {
            graph
                .name(n)
                .strip_prefix("module:")
                .map(|m| (m.to_string(), c))
        })
        .collect()
}

impl RoutePolicy {
    /// What the run has changed so far: the journal, the party and the counts
    /// of deaths, item moves and experience gains. Two equal marks mean
    /// nothing happened between them (policy v12).
    pub(super) fn progress_mark(&self, party: &[EntityId]) -> String {
        // The size of the party, not its ids: a follower is a new entity in
        // every module it enters.
        format!(
            "{:?}|{}|{:?}|{}",
            self.journal_entries,
            party.len(),
            self.change_counts,
            self.gate_writes.len()
        )
    }

    /// (route-v66) Whether this module has a way toward the destination, other
    /// than back to the module the leader came from, that was not tried: not
    /// a failed route, and its door or trigger neither given up as locked nor
    /// found unreachable.
    pub(super) fn has_untried_way_on(&mut self, obs: &Observation<'_>, plot: &str) -> bool {
        let here = format!("transition:{}/", obs.module.module);
        for node in self.module_nodes.clone() {
            if !obs.graph.name(node).starts_with(&here)
                || !self.destination_distances.contains_key(&node)
                || self.is_failed_route(node)
            {
                continue;
            }
            let Some(target) = self.transition_targets.get(&node).cloned() else {
                continue;
            };
            if target == self.previous_module || self.loop_spent(&target, plot) {
                continue;
            }
            let untried = self
                .binder
                .resolve_node(obs.graph, node, obs.module)
                .into_iter()
                .any(|ent| {
                    !self.spent_locks.contains(&ent)
                        && !self
                            .unreachable_targets
                            .iter()
                            .any(|(sig, t)| *t == ent && sig.module == obs.module.module)
                        && self.walked_triggers.get(&ent).copied().unwrap_or(0) < TRIGGER_WALKS
                });
            if untried {
                return true;
            }
        }
        false
    }

    /// (route-v69) Whether this module has a way on, other than back to the
    /// module the leader came from. Asked once `update_way_on` found none
    /// untried: such a way was tried and is shut. Its failed mark is not
    /// enough, since a reply that moves the plot takes the mark away.
    pub(super) fn has_tried_way_on(&self, obs: &Observation<'_>) -> bool {
        let here = format!("transition:{}/", obs.module.module);
        !self.previous_module.is_empty()
            && self.module_nodes.iter().any(|node| {
                obs.graph.name(*node).starts_with(&here)
                    && (self.is_failed_route(*node)
                        || self.destination_distances.contains_key(node))
                    && self
                        .transition_targets
                        .get(node)
                        .is_some_and(|t| *t != self.previous_module)
            })
    }

    /// (route-v69) What opens, by script, a door of this module that is not
    /// open now.
    pub(super) fn closed_door_openers(&mut self, obs: &Observation<'_>) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::new();
        for (door, openers) in &self.door_openers {
            let closed = self
                .binder
                .resolve_node(obs.graph, *door, obs.module)
                .into_iter()
                .any(|ent| {
                    obs.snapshot
                        .entities
                        .iter()
                        .any(|e| e.id == ent && e.open == Some(false))
                });
            if closed {
                out.extend(openers.iter().copied());
            }
        }
        out
    }

    /// (route-v66) Looks again whether a way on is untried (see
    /// `onward_untried`); `true` when the way back has to wait for it.
    pub(super) fn update_way_on(&mut self, obs: &Observation<'_>, plot: &str) -> bool {
        self.onward_untried =
            !self.previous_module.is_empty() && self.has_untried_way_on(obs, plot);
        self.onward_untried
    }

    /// (route-v65) What brings back a dead-end way in: the journal and the
    /// party.
    pub(super) fn pocket_mark_now(&self, party: &[EntityId]) -> String {
        format!("{:?}|{}", self.journal_entries, party.len())
    }

    /// (route-v65) Whether a transition is no route now: failed, a blocked
    /// way in or a dead-end way in.
    pub(super) fn is_failed_route(&self, node: NodeId) -> bool {
        self.dead_routes.contains(&node)
            || self.blocked_arrivals.contains(&node)
            || self.pocket_routes.contains(&node)
    }

    /// (route-v61) What moves the plot for the failed routes: the journal,
    /// the party and what the bot's own replies wrote (looting, fights and
    /// experience do not).
    pub(super) fn route_mark(&self, party: &[EntityId]) -> String {
        format!(
            "{:?}|{}|{}",
            self.journal_entries,
            party.len(),
            self.gate_writes.len()
        )
    }

    /// (route-v51) The plot part of the progress mark: journal, experience,
    /// party size and gate globals, without deaths or moved items (respawning
    /// foes and loot change those on every visit).
    pub(super) fn plot_mark(&self, party: &[EntityId]) -> String {
        format!(
            "{:?}|{}|{}|{}",
            self.journal_entries,
            party.len(),
            self.change_counts[2],
            self.gate_writes.len()
        )
    }

    /// Whether a door into `target` is spent by a loop (route-v51): the bot
    /// entered it [`LOOP_ENTRIES`] times with the plot as it is now.
    pub(super) fn loop_spent(&self, target: &str, plot: &str) -> bool {
        self.loop_entries
            .get(&(target.to_owned(), plot.to_owned()))
            .is_some_and(|n| *n >= LOOP_ENTRIES)
    }

    /// (route-v51) The objects that open, by script, a door of this module
    /// that is locked and whose every way open the bot has spent (route-v52:
    /// or that it has clicked twice in vain: a door that keeps saying no while
    /// foes die around it is never spent).
    pub(super) fn shut_door_openers(
        &mut self,
        obs: &Observation<'_>,
        affordances: &[&Affordance],
    ) -> BTreeSet<NodeId> {
        if self.door_openers.is_empty() {
            return BTreeSet::new();
        }
        let mut out = BTreeSet::new();
        for (door, openers) in self.door_openers.clone() {
            let shut = self
                .binder
                .resolve_node(obs.graph, door, obs.module)
                .into_iter()
                .any(|ent| {
                    (self.spent_locks.contains(&ent)
                        || self
                            .hook_watch
                            .get(&ent)
                            .is_some_and(|w| w.clicks >= OPENER_AFTER_CLICKS))
                        && affordances
                            .iter()
                            .any(|a| a.target == ent && a.locked == Some(true))
                });
            if shut {
                out.extend(openers);
            }
        }
        out
    }

    /// The doors of this module that lead into a module whose last visit
    /// changed nothing, with nothing changed since (policy v12). A door
    /// that is only clicked because it stands in reach goes behind every
    /// other goal while it is on this list.
    pub(super) fn spent_doors(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        if self.idle_visit_marks.is_empty() {
            return BTreeSet::new();
        }
        self.ensure_door_targets(obs);
        let mark = self.progress_mark(&obs.snapshot.control.party);
        self.door_targets
            .iter()
            .flatten()
            .filter(|(_, target)| self.idle_visit_marks.get(*target) == Some(&mark))
            .map(|(ent, _)| *ent)
            .collect()
    }

    /// The modules that hold an item the route's scripts read from a slot, the
    /// party has never had, and a visit may still get (policy v19).
    pub(super) fn wanted_item_modules(&self) -> BTreeSet<String> {
        self.item_modules
            .iter()
            .filter(|(tag, _)| !self.held_tags.contains(*tag) && !self.ever_held.contains(*tag))
            .flat_map(|(tag, modules)| {
                modules
                    .iter()
                    .filter(move |m| {
                        self.item_visits
                            .get(&(tag.clone(), (*m).clone()))
                            .is_none_or(|n| *n < MAX_ITEM_VISITS)
                    })
                    .cloned()
            })
            .collect()
    }

    /// Doors tried and found shut since the world last changed: a trip does not
    /// plan through them, so a step behind one is out of reach for now and the
    /// bot stays on its route.
    pub(super) fn closed_links(&self) -> impl Iterator<Item = (&String, &String)> {
        self.shut_links
            .iter()
            .filter(|(_, epoch)| **epoch == self.world_epoch)
            .map(|((from, to), _)| (from, to))
    }

    /// The trip to another module that is wanted (policy v17): the fewest
    /// doors from each module to one where a conversation can open a store
    /// (while healing is wanted) or that holds an item the route needs, and the
    /// distance from `module`; none when it is too far or the run has made its
    /// module changes for such trips.
    pub(super) fn seek_plan(&self, module: &str) -> Option<(BTreeMap<String, u32>, u32)> {
        if self.seek_changes >= SEEK_CHANGE_BUDGET {
            return None;
        }
        let mut wanted_modules: BTreeSet<String> = BTreeSet::new();
        if self.wants_store()
            && let Some(stores) = &self.store_module_set
        {
            wanted_modules.extend(stores.iter().cloned());
        }
        wanted_modules.extend(self.wanted_item_modules());
        // (route-v55) And the modules of gate writers sought.
        wanted_modules.extend(self.gate_writer_module_set.iter().cloned());
        wanted_modules.remove(module);
        if wanted_modules.is_empty() {
            return None;
        }
        let mut links = self.module_links.clone();
        for (from, to) in self.closed_links() {
            if let Some(tos) = links.get_mut(from) {
                tos.remove(to);
            }
        }
        let hops = compute_seek_hops(&links, &wanted_modules);
        let here = hops.get(module).copied().filter(|d| *d <= SEEK_MAX_HOPS)?;
        Some((hops, here))
    }

    /// (route-v87) The road to the destination: the fewest doors and triggers
    /// from each module to it, and the distance from `module`. None when no
    /// link leads there (a script has to take the party).
    pub(super) fn road_plan(&self, module: &str) -> Option<(BTreeMap<String, u32>, u32)> {
        let mut links = self.module_links.clone();
        for (from, to) in self.closed_links() {
            if let Some(tos) = links.get_mut(from) {
                tos.remove(to);
            }
        }
        let hops = compute_seek_hops(
            &links,
            &BTreeSet::from([self.destination_module.to_ascii_lowercase()]),
        );
        let here = hops.get(module).copied()?;
        Some((hops, here))
    }

    /// Whether this module holds a carrier of a wanted item or a merchant
    /// that is wanted (what rule 9 treats as a goal in the module).
    pub(super) fn wants_here(&self) -> bool {
        self.item_holders.iter().any(|(tag, holders)| {
            !holders.is_empty() && !self.held_tags.contains(tag) && !self.ever_held.contains(tag)
        }) || (self.wants_store() && !self.store_openers.is_empty())
    }

    /// The doors of this module that lead back to the module the bot has just
    /// come from (policy v14, v20): the door
    /// beside the arrival point is not a way on, and rule 8c would take it at once.
    pub(super) fn back_doors(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        if self.previous_module.is_empty() {
            if !self.mid_game {
                return BTreeSet::new();
            }
            // A run from a save did not come through any door it can name. Any
            // door that does not lead nearer may be the one it came by, so it
            // is no reflex way on either (rule 9 still weighs it by distance).
            self.ensure_door_targets(obs);
            let hops = |m: &str| self.module_hops.get(m).copied().unwrap_or(u32::MAX);
            let here = hops(&self.current_module);
            let targets = self.door_targets.iter().flatten();
            return targets
                .filter(|(_, target)| hops(target) >= here)
                .map(|(ent, _)| *ent)
                .collect();
        }
        // Policy v20: also when that module is nearer by the graph. The bot came
        // here for a reason, and rule 9 weighs the door by distance after what
        // this module offers; before, a door beside the arrival point took it
        // straight back on its first tick.
        self.ensure_door_targets(obs);
        self.door_targets
            .iter()
            .flatten()
            .filter(|(_, target)| **target == self.previous_module)
            .map(|(ent, _)| *ent)
            .collect()
    }

    pub(super) fn ensure_door_targets(&mut self, obs: &Observation<'_>) {
        if self.door_targets.is_none() {
            let mut map = BTreeMap::new();
            for &node in &self.module_nodes {
                let Some(target) = self.transition_targets.get(&node) else {
                    continue;
                };
                for ent in self.binder.resolve_node(obs.graph, node, obs.module) {
                    map.insert(ent, target.clone());
                }
            }
            self.door_targets = Some(map);
        }
    }

    /// Reads the transitions and the distances to the destination once: a
    /// destination the graph does not hold, or a graph with no transitions,
    /// must not cost a walk over every edge at each observation.
    pub(super) fn ensure_destination_distances(&mut self, graph: &PlotGraph) {
        if self.graph_read {
            return;
        }
        self.graph_read = true;
        for edge in &graph.edges {
            if edge.kind == EdgeKind::Leads
                && graph.name(edge.from).starts_with("transition:")
                && let Some(m) = graph.name(edge.to).strip_prefix("module:")
            {
                self.transition_targets.insert(edge.from, m.to_string());
                if let Some(from) = graph
                    .name(edge.from)
                    .strip_prefix("transition:")
                    .and_then(|n| n.split('/').next())
                {
                    self.module_links
                        .entry(from.to_string())
                        .or_default()
                        .insert(m.to_string());
                }
            }
        }
        self.destination_distances = compute_destination_distances(graph, &self.destination_module);
        self.module_hops = compute_module_hops(graph, &self.destination_module);
    }

    /// (route-v61) A route that failed: a transition tried without leaving,
    /// or a reply toward the destination its entry did not offer. It is left
    /// out of the distances until the plot moves.
    pub(super) fn mark_dead_route(&mut self, node: NodeId) {
        if self.dead_routes.insert(node) {
            self.dead_dirty = true;
        }
    }

    /// (route-v61) Forgets the failed routes once the plot has moved, and
    /// computes the distances again when the set changed.
    pub(super) fn refresh_dead_routes(&mut self, obs: &Observation<'_>) {
        let pockets = self.pocket_mark_now(&obs.snapshot.control.party);
        if pockets != self.pocket_mark {
            self.pocket_mark = pockets;
            if !self.pocket_routes.is_empty() {
                self.pocket_routes.clear();
                self.dead_dirty = true;
            }
        }
        // The plot moves with the journal, the party and what the bot's own
        // replies wrote; looting and fights do not reopen a failed route.
        let mark = self.route_mark(&obs.snapshot.control.party);
        if mark != self.dead_mark {
            self.dead_mark = mark;
            if !self.dead_routes.is_empty() {
                self.dead_routes.clear();
                self.dead_dirty = true;
            }
            // (route-v62) The chain's sites are sought again (route-v63: the
            // seeds stay until the withheld reply is offered).
            self.chain_unreached.clear();
            if !self.chain_sites.is_empty() {
                for s in std::mem::take(&mut self.chain_sites) {
                    self.pending_gate_writers.remove(&s);
                }
                self.dead_dirty = true;
            }
        }
        if self.dead_dirty {
            self.dead_dirty = false;
            self.recompute_distances(obs.graph);
        }
    }

    /// (route-v63) A chain site of this module the leader cannot reach from
    /// where it came in: the way in is a failed route for it (the distances
    /// look for another), and the site is still sought.
    pub(super) fn chain_site_unreached(&mut self, obs: &Observation<'_>, target: EntityId) {
        let here = format!("obj:{}/", obs.module.module);
        // The order already counted the site as used: every site of the
        // chain is looked at.
        let site = self.chain.sites.iter().copied().find(|s| {
            obs.graph.name(*s).starts_with(&here)
                && self
                    .binder
                    .resolve_node(obs.graph, *s, obs.module)
                    .contains(&target)
        });
        if let Some(site) = site {
            self.chain_unreached.insert(site);
            self.gate_writers_done.retain(|(n, _)| *n != site);
            self.chain_sites.insert(site);
            self.pending_gate_writers.insert(site);
            self.block_arrival();
            return;
        }
        // A transition on to the destination the leader cannot reach from
        // where it came in counts the same.
        let way_on = format!("transition:{}/", obs.module.module);
        let previous = format!("module:{}", self.previous_module);
        let on_route = self.module_nodes.clone().into_iter().any(|n| {
            obs.graph.name(n).starts_with(&way_on)
                && self.destination_distances.contains_key(&n)
                && !obs.graph.edges.iter().any(|e| {
                    e.from == n && e.kind == EdgeKind::Leads && obs.graph.name(e.to) == previous
                })
                && self
                    .binder
                    .resolve_node(obs.graph, n, obs.module)
                    .contains(&target)
        });
        if on_route {
            self.block_arrival();
        }
    }

    /// (route-v63) The way the leader came in is a blocked arrival.
    fn block_arrival(&mut self) {
        if let Some(t) = self.arrival_transition
            && self.blocked_arrivals.insert(t)
        {
            self.dead_dirty = true;
        }
    }

    /// (route-v63) The doors of this module whose transition is a failed
    /// route or a blocked way in: the door rules leave them to the distances.
    pub(super) fn failed_route_doors(&mut self, obs: &Observation<'_>) -> BTreeSet<EntityId> {
        let here = format!("transition:{}/", obs.module.module);
        let nodes: Vec<NodeId> = self
            .dead_routes
            .iter()
            .chain(self.blocked_arrivals.iter())
            .chain(self.pocket_routes.iter())
            .copied()
            .filter(|n| obs.graph.name(*n).starts_with(&here))
            .collect();
        nodes
            .into_iter()
            .flat_map(|n| self.binder.resolve_node(obs.graph, n, obs.module))
            .collect()
    }

    /// (route-v62) Whether a condition-chain site of this module is still
    /// sought.
    pub(super) fn chain_site_here(&self, obs: &Observation<'_>) -> bool {
        let here = format!("obj:{}/", obs.module.module);
        self.chain_sites
            .iter()
            .any(|s| !self.chain_unreached.contains(s) && obs.graph.name(*s).starts_with(&here))
    }

    /// The destination distances with the failed routes left out and the
    /// chain sites sought as goals (route-v62).
    pub(super) fn recompute_distances(&mut self, graph: &PlotGraph) {
        let excluded: BTreeSet<NodeId> = self
            .dead_routes
            .iter()
            .chain(self.blocked_arrivals.iter())
            .chain(self.pocket_routes.iter())
            .copied()
            .collect();
        self.destination_distances = compute_destination_distances_without(
            graph,
            &self.destination_module,
            &excluded,
            &self.chain_sites,
        );
    }

    /// (route-v62) Follows the chain back from the seeds when they changed:
    /// its sites not used since the plot last moved are sought.
    fn update_chain(&mut self, obs: &Observation<'_>, modules: &[&str], plot: &str) {
        if self.chain_seeds != self.chain_for {
            if self.chain_seeds.is_empty() && !self.blocked_arrivals.is_empty() {
                self.blocked_arrivals.clear();
                self.dead_dirty = true;
            }
            self.chain_for = self.chain_seeds.clone();
            self.chain = if self.chain_seeds.is_empty() {
                cotoroid_content::plot::ConditionChain::default()
            } else {
                obs.graph.condition_chain(&self.chain_seeds, modules)
            };
        }
        // (route-v71) On a road the plan calls open the chain waits.
        if self.goal_direct(&obs.module.module) {
            if !self.chain_sites.is_empty() {
                for s in std::mem::take(&mut self.chain_sites) {
                    self.pending_gate_writers.remove(&s);
                }
                self.dead_dirty = true;
            }
            return;
        }
        let before = self.chain_sites.len();
        for &s in &self.chain.sites {
            if !self.gate_writers_done.contains(&(s, plot.to_owned())) && self.chain_sites.insert(s)
            {
                self.pending_gate_writers.insert(s);
            }
        }
        // A site used is no goal any more.
        let gone: Vec<NodeId> = self
            .chain_sites
            .iter()
            .copied()
            .filter(|s| !self.pending_gate_writers.contains(s))
            .collect();
        for s in &gone {
            self.chain_sites.remove(s);
        }
        self.chain_tried.extend(gone.iter().copied());
        self.chain_tried
            .extend(self.chain_unreached.iter().copied());
        if self.chain_sites.len() != before || !gone.is_empty() {
            self.dead_dirty = true;
        }
        // (route-v64) A chain tried to the end, every site near enough used
        // or found unreachable, without its reply offered: its replies are
        // spent (a condition no writer can meet, such as a value set once).
        let near: Vec<NodeId> = {
            let here = obs.module.module.clone();
            self.chain
                .sites
                .iter()
                .copied()
                .filter(|s| {
                    let module = obs
                        .graph
                        .name(*s)
                        .strip_prefix("obj:")
                        .and_then(|n| n.split('/').next())
                        .unwrap_or_default()
                        .to_owned();
                    let hops = compute_seek_hops(&self.module_links, &BTreeSet::from([module]));
                    hops.get(&here).is_some_and(|h| *h <= CHAIN_SITE_HOPS)
                })
                .collect()
        };
        if !self.chain_withheld.is_empty()
            && !near.is_empty()
            && near.iter().all(|s| self.chain_tried.contains(s))
        {
            self.chain_spent.extend(self.chain_withheld.keys().copied());
            self.chain_withheld.clear();
            self.chain_seeds.clear();
            self.chain_tried.clear();
            for s in std::mem::take(&mut self.chain_sites) {
                self.pending_gate_writers.remove(&s);
            }
            self.dead_dirty = true;
        }
    }
}

impl RoutePolicy {
    /// (route-v55) Updates the gate writers sought: an opener of a door still
    /// shut that the leader has used this visit adds the objects, in any
    /// module the routes reach, that write what its conversation checks for;
    /// a writer used in this visit is done until the plot moves.
    pub(super) fn update_gate_writers(&mut self, obs: &Observation<'_>, shut: &BTreeSet<NodeId>) {
        let plot = self.plot_mark(&obs.snapshot.control.party);
        let here = format!("obj:{}/", obs.module.module);
        // Writers of this module the leader has used are done; (route-v63)
        // a chain site it could not reach is not used.
        let used: Vec<NodeId> = self
            .pending_gate_writers
            .iter()
            .copied()
            .filter(|n| obs.graph.name(*n).starts_with(&here))
            .filter(|n| !self.chain_unreached.contains(n))
            .filter(|n| {
                self.binder
                    .resolve_node(obs.graph, *n, obs.module)
                    .iter()
                    .any(|e| {
                        self.visited_interacts.contains(e)
                            || self.visited_talks.iter().any(|(_, t)| t == e)
                    })
            })
            .collect();
        for n in used {
            self.pending_gate_writers.remove(&n);
            self.gate_writers_done.insert((n, plot.clone()));
        }
        let mut modules: BTreeSet<String> = self.module_links.keys().cloned().collect();
        modules.insert(obs.module.module.clone());
        let modules: Vec<&str> = modules.iter().map(String::as_str).collect();
        self.update_chain(obs, &modules, &plot);
        for opener in shut {
            let used = self
                .binder
                .resolve_node(obs.graph, *opener, obs.module)
                .iter()
                .any(|e| self.visited_interacts.contains(e));
            if !used {
                continue;
            }
            let writers = self
                .gate_writer_cache
                .entry(*opener)
                .or_insert_with(|| obs.graph.gate_writers(*opener, &modules))
                .clone();
            for w in writers {
                if !self.gate_writers_done.contains(&(w, plot.clone())) {
                    self.pending_gate_writers.insert(w);
                }
            }
        }
        self.gate_writer_module_set = self.gate_writer_modules(obs.graph);
    }

    /// (route-v55) The modules of the gate writers sought.
    pub(super) fn gate_writer_modules(&self, graph: &PlotGraph) -> BTreeSet<String> {
        self.pending_gate_writers
            .iter()
            .filter_map(|n| {
                graph
                    .name(*n)
                    .strip_prefix("obj:")
                    .and_then(|s| s.split('/').next())
                    .map(str::to_owned)
            })
            .collect()
    }
}

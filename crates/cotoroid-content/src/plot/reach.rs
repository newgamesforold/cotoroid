// SPDX-License-Identifier: GPL-3.0-or-later

//! Reachability over the plot-route graph: from the start module, which
//! modules, scripts, conversations and journal entries can the plot reach,
//! and through what.
//!
//! Every edge that carries control ([`EdgeKind::propagates`]) is taken: a
//! transition is traversable and a conversation link is followable unless
//! the graph says otherwise (it never does yet; conditions are labels).
//! The search is a breadth-first search over edges in their sorted order, so
//! the evidence chain of a node is a shortest chain and is the same on every
//! run.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::model::{Edge, EdgeKind, NodeId, NodeKind, PlotGraph};

/// Outgoing edges per node (the graph's edge set is sorted by source).
#[derive(Debug, Clone)]
pub struct Adjacency {
    edges: Vec<Edge>,
    /// `starts[n]..starts[n + 1]` are the edges out of node `n`.
    starts: Vec<usize>,
}

impl Adjacency {
    /// Index the edges of `g`.
    #[must_use]
    pub fn new(g: &PlotGraph) -> Self {
        let edges: Vec<Edge> = g.edges.iter().cloned().collect();
        let n = g.node_count();
        let mut starts = vec![0usize; n + 1];
        for e in &edges {
            starts[e.from.index() + 1] += 1;
        }
        for i in 0..n {
            starts[i + 1] += starts[i];
        }
        Self { edges, starts }
    }

    /// Edge indexes out of `n`.
    fn range(&self, n: NodeId) -> std::ops::Range<usize> {
        let i = n.index();
        match (self.starts.get(i), self.starts.get(i + 1)) {
            (Some(&a), Some(&b)) => a..b,
            _ => 0..0,
        }
    }

    /// The edges out of `n`.
    #[must_use]
    pub fn out(&self, n: NodeId) -> &[Edge] {
        let r = self.range(n);
        self.edges.get(r).unwrap_or(&[])
    }

    /// All edges, sorted.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }
}

/// One step of an evidence chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainStep {
    /// Where the step starts.
    pub from: NodeId,
    /// The edge kind.
    pub kind: EdgeKind,
    /// The edge label.
    pub label: String,
    /// Where it ends.
    pub to: NodeId,
}

/// The result of a search from one node.
#[derive(Debug, Clone)]
pub struct Reachability {
    /// The start nodes.
    pub starts: Vec<NodeId>,
    reached: Vec<bool>,
    parent: Vec<Option<usize>>,
}

impl Reachability {
    /// Breadth-first search from `starts` over the edges that carry control.
    #[must_use]
    pub fn compute(g: &PlotGraph, adj: &Adjacency, starts: &[NodeId]) -> Self {
        let n = g.node_count();
        let mut r = Self {
            starts: starts.to_vec(),
            reached: vec![false; n],
            parent: vec![None; n],
        };
        let mut q = VecDeque::new();
        for &s in starts {
            if s.index() < n && !r.reached[s.index()] {
                r.reached[s.index()] = true;
                q.push_back(s);
            }
        }
        while let Some(u) = q.pop_front() {
            for ei in adj.range(u) {
                let e = &adj.edges[ei];
                if !e.kind.propagates() || r.reached[e.to.index()] {
                    continue;
                }
                r.reached[e.to.index()] = true;
                r.parent[e.to.index()] = Some(ei);
                q.push_back(e.to);
            }
        }
        r
    }

    /// True if the node was reached.
    #[must_use]
    pub fn is_reached(&self, n: NodeId) -> bool {
        self.reached.get(n.index()).copied().unwrap_or(false)
    }

    /// Number of nodes reached.
    #[must_use]
    pub fn reached_count(&self) -> usize {
        self.reached.iter().filter(|r| **r).count()
    }

    /// The chain from the start to `target`, first step first; empty if the
    /// target is the start or was not reached.
    #[must_use]
    pub fn chain(&self, adj: &Adjacency, target: NodeId) -> Vec<ChainStep> {
        let mut steps = Vec::new();
        let mut cur = target;
        while let Some(Some(ei)) = self.parent.get(cur.index()) {
            let Some(e) = adj.edges.get(*ei) else { break };
            steps.push(ChainStep {
                from: e.from,
                kind: e.kind,
                label: e.label.clone(),
                to: e.to,
            });
            cur = e.from;
            if steps.len() > self.parent.len() {
                break;
            }
        }
        steps.reverse();
        steps
    }
}

/// How the start module was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartInfo {
    /// The start modules (lowercase): the one requested, or every root.
    pub modules: Vec<String>,
    /// `requested` or `derived from the module graph`.
    pub how: String,
    /// The modules with no way in and at least one way out (the candidates
    /// of the derivation), sorted, each with the number of modules (itself
    /// included) that can be reached from it.
    pub roots: Vec<(String, usize)>,
}

/// What the module-level structure looks like: the modules each module's
/// content can lead to, found by following the edges of the module's own
/// closure (stopping at other modules), and the nodes of that closure.
#[derive(Debug, Clone, Default)]
pub struct ModuleGraph {
    /// Module node to the module nodes it leads to.
    pub out: BTreeMap<NodeId, BTreeSet<NodeId>>,
    /// Module node to the number of nodes in its closure.
    pub closure_size: BTreeMap<NodeId, usize>,
}

/// The nodes in a module's own closure: everything its content can run
/// without leaving the module, and the modules it can lead to.
fn closure(g: &PlotGraph, adj: &Adjacency, module: NodeId) -> (Vec<NodeId>, BTreeSet<NodeId>) {
    let mut seen = BTreeSet::from([module]);
    let mut out = BTreeSet::new();
    let mut q = VecDeque::from([module]);
    let mut nodes = vec![module];
    while let Some(u) = q.pop_front() {
        for e in adj.out(u) {
            if !e.kind.propagates() {
                continue;
            }
            if g.kind(e.to) == NodeKind::Module {
                if e.to != module {
                    out.insert(e.to);
                }
                continue;
            }
            if seen.insert(e.to) {
                nodes.push(e.to);
                q.push_back(e.to);
            }
        }
    }
    (nodes, out)
}

/// Compute the module-level graph.
#[must_use]
pub fn module_graph(g: &PlotGraph, adj: &Adjacency) -> ModuleGraph {
    let mut mg = ModuleGraph::default();
    for info in g.modules.values().filter(|i| i.present) {
        let Some(m) = info.node else { continue };
        let (nodes, out) = closure(g, adj, m);
        mg.closure_size.insert(m, nodes.len());
        mg.out.insert(m, out);
    }
    mg
}

/// The nodes in the closure of any of `modules` (used to tell a setter in an
/// unreachable module from one that no module runs).
#[must_use]
pub fn closure_union(g: &PlotGraph, adj: &Adjacency, modules: &[NodeId]) -> Vec<bool> {
    let mut mark = vec![false; g.node_count()];
    for &m in modules {
        for n in closure(g, adj, m).0 {
            mark[n.index()] = true;
        }
    }
    mark
}

/// Choose the start modules.
///
/// With `requested`, that module (it must exist in the install). Without:
/// the game's own start is not stored in content (the engine starts the
/// first module itself), so the start is every *root* of the module graph:
/// a module that no other module leads to, that no script names as a
/// string constant, and that leads somewhere. A root is a place the engine
/// or a computed module name puts the player in, so the plot can begin or
/// resume there. A single known start (the first module of the game) is
/// requested with `--from`. With no root at all the first module (by name)
/// that leads somewhere is used. No module name appears in this code.
///
/// # Errors
///
/// A message if `requested` names no module of the install or the install has
/// no module.
pub fn choose_start(
    g: &PlotGraph,
    mg: &ModuleGraph,
    requested: Option<&str>,
) -> Result<StartInfo, String> {
    let present: Vec<(&String, NodeId)> = g
        .modules
        .iter()
        .filter(|(_, i)| i.present)
        .filter_map(|(n, i)| i.node.map(|id| (n, id)))
        .collect();
    if present.is_empty() {
        return Err("the install has no module".to_owned());
    }
    let mut has_in: BTreeSet<NodeId> = BTreeSet::new();
    for (m, outs) in &mg.out {
        for o in outs {
            if o != m {
                has_in.insert(*o);
            }
        }
    }
    let forward = |from: NodeId| -> usize {
        let mut seen = BTreeSet::from([from]);
        let mut q = VecDeque::from([from]);
        while let Some(u) = q.pop_front() {
            for o in mg.out.get(&u).into_iter().flatten() {
                if seen.insert(*o) {
                    q.push_back(*o);
                }
            }
        }
        seen.len()
    };
    let roots: Vec<(String, usize)> = present
        .iter()
        .filter(|(n, id)| {
            !has_in.contains(id)
                && !g.module_mentions.contains(n.as_str())
                && mg.out.get(id).is_some_and(|o| !o.is_empty())
        })
        .map(|(n, id)| ((*n).clone(), forward(*id)))
        .collect();
    if let Some(r) = requested {
        let r = r.to_ascii_lowercase();
        if !present.iter().any(|(n, _)| **n == r) {
            return Err(format!("module `{r}` is not in the install"));
        }
        return Ok(StartInfo {
            modules: vec![r],
            how: "requested".to_owned(),
            roots,
        });
    }
    if roots.is_empty() {
        let pick = present
            .iter()
            .find(|(_, id)| mg.out.get(id).is_some_and(|o| !o.is_empty()))
            .or_else(|| present.first())
            .map(|(n, _)| (*n).clone())
            .ok_or_else(|| "the install has no module".to_owned())?;
        return Ok(StartInfo {
            modules: vec![pick],
            how: "no module is a root: the first module that leads somewhere".to_owned(),
            roots,
        });
    }
    Ok(StartInfo {
        modules: roots.iter().map(|(n, _)| n.clone()).collect(),
        how: "every root of the module graph".to_owned(),
        roots,
    })
}

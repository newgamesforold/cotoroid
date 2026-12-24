// SPDX-License-Identifier: GPL-3.0-or-later

//! Architecture invariant: simulation crates must not depend, transitively,
//! on a frontend/rendering stack (`godot*`, `gdext*`, `bevy*`, `wgpu*`).
//!
//! The graph comes from `cargo metadata`. Normal and build dependencies count;
//! dev-dependencies do not (they are not linked into the shipped crate).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Command;

/// Crates that make up the simulation. Only those present in the workspace are
/// checked, so the list can name crates that are planned but not yet created.
pub const SIMULATION_CRATES: &[&str] = &[
    "cotoroid-core",
    "cotoroid-ncs",
    "cotoroid-rules",
    "cotoroid-save",
    "cotoroid-formats",
    "cotoroid-resources",
    "cotoroid-protocol",
];

/// Package-name prefixes that a simulation crate must never reach.
/// `cotoroid-godot` is the Godot frontend adapter: simulation crates must not reach
/// it directly (it would also be caught transitively through `godot`).
pub const FORBIDDEN_PREFIXES: &[&str] = &["godot", "gdext", "bevy", "wgpu", "cotoroid-godot"];

/// Errors from reading or interpreting `cargo metadata`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ArchitectureError {
    /// `cargo metadata` could not be started.
    #[error("failed to run cargo metadata: {0}")]
    Spawn(#[from] std::io::Error),
    /// `cargo metadata` exited with a failure status.
    #[error("cargo metadata failed: {0}")]
    CargoFailed(String),
    /// The output was not the JSON shape we expect.
    #[error("unexpected cargo metadata output: {0}")]
    Malformed(String),
}

impl From<serde_json::Error> for ArchitectureError {
    fn from(err: serde_json::Error) -> Self {
        Self::Malformed(err.to_string())
    }
}

/// A dependency graph keyed by package name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DependencyGraph {
    edges: BTreeMap<String, BTreeSet<String>>,
}

impl DependencyGraph {
    /// Creates an empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `from -> to` (and makes sure both nodes exist).
    pub fn add_edge(&mut self, from: &str, to: &str) {
        self.edges
            .entry(from.to_owned())
            .or_default()
            .insert(to.to_owned());
        self.edges.entry(to.to_owned()).or_default();
    }

    /// Adds an isolated node.
    pub fn add_node(&mut self, name: &str) {
        self.edges.entry(name.to_owned()).or_default();
    }

    /// Whether `name` is a node of the graph.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.edges.contains_key(name)
    }

    fn deps_of(&self, name: &str) -> impl Iterator<Item = &String> {
        self.edges.get(name).into_iter().flatten()
    }
}

/// A forbidden package reachable from a simulation crate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The simulation crate the walk started from.
    pub root: String,
    /// Dependency chain from `root` to the forbidden package, inclusive.
    pub path: Vec<String>,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} reaches forbidden package: {}",
            self.root,
            self.path.join(" -> ")
        )
    }
}

/// Whether `name` belongs to a forbidden stack.
#[must_use]
pub fn is_forbidden(name: &str) -> bool {
    FORBIDDEN_PREFIXES.iter().any(|p| name.starts_with(p))
}

/// Walks the graph transitively from each root and reports every forbidden
/// package reached, with the shortest chain that reaches it. Roots missing from
/// the graph are skipped. Output is sorted and deterministic.
#[must_use]
pub fn find_violations(graph: &DependencyGraph, roots: &[&str]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for root in roots {
        if !graph.contains(root) {
            continue;
        }
        let mut parent: BTreeMap<&str, &str> = BTreeMap::new();
        let mut seen: BTreeSet<&str> = BTreeSet::from([*root]);
        let mut queue: VecDeque<&str> = VecDeque::from([*root]);
        while let Some(node) = queue.pop_front() {
            for dep in graph.deps_of(node) {
                if !seen.insert(dep.as_str()) {
                    continue;
                }
                parent.insert(dep.as_str(), node);
                if is_forbidden(dep) {
                    let mut path = vec![dep.clone()];
                    let mut cursor = dep.as_str();
                    while let Some(prev) = parent.get(cursor) {
                        path.push((*prev).to_owned());
                        cursor = prev;
                    }
                    path.reverse();
                    violations.push(Violation {
                        root: (*root).to_owned(),
                        path,
                    });
                }
                queue.push_back(dep.as_str());
            }
        }
    }
    violations
}

/// A parsed `cargo metadata` result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceGraph {
    /// Normal + build dependency edges between all resolved packages.
    pub graph: DependencyGraph,
    /// Names of the workspace member packages.
    pub members: BTreeSet<String>,
}

impl WorkspaceGraph {
    /// Simulation crates that exist in this workspace.
    #[must_use]
    pub fn simulation_roots(&self) -> Vec<&'static str> {
        SIMULATION_CRATES
            .iter()
            .copied()
            .filter(|name| self.members.contains(*name))
            .collect()
    }
}

/// Parses `cargo metadata --format-version 1` JSON.
///
/// # Errors
///
/// Returns [`ArchitectureError::Malformed`] if the JSON lacks the expected
/// `packages`, `workspace_members` or `resolve` structure.
pub fn parse_metadata(json: &str) -> Result<WorkspaceGraph, ArchitectureError> {
    let root: serde_json::Value = serde_json::from_str(json)?;
    let malformed = |what: &str| ArchitectureError::Malformed(format!("missing {what}"));

    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    for pkg in root["packages"]
        .as_array()
        .ok_or_else(|| malformed("packages"))?
    {
        let id = pkg["id"].as_str().ok_or_else(|| malformed("package id"))?;
        let name = pkg["name"]
            .as_str()
            .ok_or_else(|| malformed("package name"))?;
        names.insert(id, name);
    }

    let mut members = BTreeSet::new();
    for id in root["workspace_members"]
        .as_array()
        .ok_or_else(|| malformed("workspace_members"))?
    {
        let id = id
            .as_str()
            .ok_or_else(|| malformed("workspace member id"))?;
        if let Some(name) = names.get(id) {
            members.insert((*name).to_owned());
        }
    }

    let mut graph = DependencyGraph::new();
    for node in root["resolve"]["nodes"]
        .as_array()
        .ok_or_else(|| malformed("resolve.nodes"))?
    {
        let id = node["id"].as_str().ok_or_else(|| malformed("node id"))?;
        let Some(from) = names.get(id) else { continue };
        graph.add_node(from);
        for dep in node["deps"].as_array().into_iter().flatten() {
            let Some(pkg) = dep["pkg"].as_str() else {
                continue;
            };
            let Some(to) = names.get(pkg) else { continue };
            // kind: null = normal, "build", "dev". A dependency counts unless
            // every kind it is declared with is "dev".
            let kinds: Vec<&serde_json::Value> =
                dep["dep_kinds"].as_array().into_iter().flatten().collect();
            let linked =
                kinds.is_empty() || kinds.iter().any(|k| k["kind"].as_str() != Some("dev"));
            if linked {
                graph.add_edge(from, to);
            }
        }
    }

    Ok(WorkspaceGraph { graph, members })
}

/// Runs `cargo metadata` for the workspace at `manifest_path` and parses it.
///
/// # Errors
///
/// Returns an error if cargo cannot be run, fails, or prints unexpected output.
pub fn load_workspace_graph(manifest_path: &Path) -> Result<WorkspaceGraph, ArchitectureError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(manifest_path)
        .output()?;
    if !output.status.success() {
        return Err(ArchitectureError::CargoFailed(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    let json = String::from_utf8(output.stdout)
        .map_err(|e| ArchitectureError::Malformed(e.to_string()))?;
    parse_metadata(&json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &str)]) -> DependencyGraph {
        let mut g = DependencyGraph::new();
        for (a, b) in edges {
            g.add_edge(a, b);
        }
        g
    }

    #[test]
    fn clean_graph_has_no_violations() {
        let g = graph(&[("cotoroid-core", "serde"), ("serde", "serde_derive")]);
        assert!(find_violations(&g, &["cotoroid-core"]).is_empty());
    }

    #[test]
    fn direct_forbidden_dependency_is_found() {
        let g = graph(&[("cotoroid-core", "godot")]);
        let v = find_violations(&g, &["cotoroid-core"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].path, ["cotoroid-core", "godot"]);
    }

    #[test]
    fn transitive_forbidden_dependency_is_found_with_chain() {
        let g = graph(&[
            ("cotoroid-core", "helper"),
            ("helper", "render-utils"),
            ("render-utils", "wgpu-hal"),
        ]);
        let v = find_violations(&g, &["cotoroid-core"]);
        assert_eq!(v.len(), 1);
        assert_eq!(
            v[0].path,
            ["cotoroid-core", "helper", "render-utils", "wgpu-hal"]
        );
        assert!(v[0].to_string().contains("wgpu-hal"));
    }

    #[test]
    fn each_forbidden_family_is_detected() {
        for bad in [
            "godot-core",
            "gdext-thing",
            "bevy_ecs",
            "wgpu",
            "cotoroid-godot",
        ] {
            let g = graph(&[("cotoroid-core", bad)]);
            assert_eq!(find_violations(&g, &["cotoroid-core"]).len(), 1, "{bad}");
        }
    }

    #[test]
    fn violation_is_reported_per_root_and_cycles_terminate() {
        let g = graph(&[
            ("a", "b"),
            ("b", "a"),
            ("b", "bevy"),
            ("c", "bevy"),
            ("d", "serde"),
        ]);
        let v = find_violations(&g, &["a", "c", "d", "missing"]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].root, "a");
        assert_eq!(v[1].root, "c");
    }

    #[test]
    fn metadata_parser_ignores_dev_dependencies() {
        let json = r#"{
          "packages": [
            {"id": "core 0.1.0", "name": "cotoroid-core"},
            {"id": "godot 0.1.0", "name": "godot"},
            {"id": "serde 1.0.0", "name": "serde"}
          ],
          "workspace_members": ["core 0.1.0"],
          "resolve": {"nodes": [
            {"id": "core 0.1.0", "deps": [
              {"name": "serde", "pkg": "serde 1.0.0", "dep_kinds": [{"kind": null, "target": null}]},
              {"name": "godot", "pkg": "godot 0.1.0", "dep_kinds": [{"kind": "dev", "target": null}]}
            ]},
            {"id": "godot 0.1.0", "deps": []},
            {"id": "serde 1.0.0", "deps": []}
          ]}
        }"#;
        let ws = parse_metadata(json).unwrap();
        assert_eq!(ws.simulation_roots(), ["cotoroid-core"]);
        assert!(find_violations(&ws.graph, &ws.simulation_roots()).is_empty());
    }

    #[test]
    fn metadata_parser_counts_build_dependencies() {
        let json = r#"{
          "packages": [
            {"id": "core 0.1.0", "name": "cotoroid-core"},
            {"id": "bevy 0.1.0", "name": "bevy"}
          ],
          "workspace_members": ["core 0.1.0"],
          "resolve": {"nodes": [
            {"id": "core 0.1.0", "deps": [
              {"name": "bevy", "pkg": "bevy 0.1.0", "dep_kinds": [{"kind": "build", "target": null}]}
            ]},
            {"id": "bevy 0.1.0", "deps": []}
          ]}
        }"#;
        let ws = parse_metadata(json).unwrap();
        assert_eq!(find_violations(&ws.graph, &ws.simulation_roots()).len(), 1);
    }

    #[test]
    fn malformed_metadata_is_an_error_not_a_panic() {
        assert!(parse_metadata("{}").is_err());
        assert!(parse_metadata("not json").is_err());
    }
}

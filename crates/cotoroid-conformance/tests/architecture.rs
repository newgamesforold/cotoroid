// SPDX-License-Identifier: GPL-3.0-or-later

//! Architecture test: no simulation crate may depend, transitively, on
//! godot*, gdext*, bevy* or wgpu*.

use std::path::PathBuf;

use cotoroid_conformance::architecture::{find_violations, load_workspace_graph};

fn workspace_manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml")
}

#[test]
fn simulation_crates_do_not_depend_on_frontend_stacks() {
    let ws = load_workspace_graph(&workspace_manifest()).expect("cargo metadata");
    let roots = ws.simulation_roots();

    // Guard against a vacuous pass: the crates that exist today must be checked.
    assert!(roots.contains(&"cotoroid-core"), "roots: {roots:?}");
    assert!(roots.contains(&"cotoroid-protocol"), "roots: {roots:?}");
    // And the walk must really traverse dependencies.
    assert!(
        ws.graph.contains("serde"),
        "graph does not include external crates"
    );

    let violations = find_violations(&ws.graph, &roots);
    assert!(
        violations.is_empty(),
        "simulation crates reach forbidden packages:\n{}",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn godot_adapter_is_a_frontend_and_the_detector_sees_it() {
    let ws = load_workspace_graph(&workspace_manifest()).expect("cargo metadata");
    if !ws.members.contains("cotoroid-godot") {
        return; // frontend crate not part of this workspace
    }
    // It is deliberately not a simulation crate...
    assert!(
        !cotoroid_conformance::architecture::SIMULATION_CRATES.contains(&"cotoroid-godot"),
        "cotoroid-godot must not be listed as a simulation crate"
    );
    // ...and it really does reach godot, so the check above is not vacuous.
    let seen = find_violations(&ws.graph, &["cotoroid-godot"]);
    assert!(
        seen.iter()
            .any(|v| v.path.last().map(String::as_str) == Some("godot")),
        "detector did not see cotoroid-godot -> godot: {seen:?}"
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

//! The synthetic module of the galaxy-map tests (protocol v25,
//! ADR-0040): the party module plus a four-row planet table, a module-load
//! script that makes some planets available and selectable and opens the map
//! on row 0, and the `k_sup_galaxymap` selection script. Shared by
//! `galaxy_map_adapters.rs` (the adapters, no Godot) and `godot_smoke.rs` (the
//! screen in a headless Godot). Hand-built; no game content. The including
//! test crate must declare `scripts_common` and `party_common`
//! (`cotoroid-core/tests/`) at its root.

use cotoroid_formats::twoda::TwoDa;

use crate::party_common::{self, nullary, record};
use crate::scripts_common::{E, TestModule, d};

/// The planet the map opens on.
pub const HERE: i32 = 0;
/// Rows of the planet table: label, name column, description column, guitag.
/// Row 2 is never made available (the map does not draw it).
pub const ROWS: [(&str, &str, &str, &str); 4] = [
    ("Home", "****", "****", "LBL_Home"),
    ("Alpha", "****", "****", "LBL_Alpha"),
    ("Hidden", "****", "****", "****"),
    ("Beta", "****", "****", "LBL_Beta"),
];
/// Rows that are available, and of those the rows that can be picked.
pub const AVAILABLE: [i32; 3] = [0, 1, 3];
pub const SELECTABLE: [i32; 2] = [0, 1];
/// The slot the selection script records `GetSelectedPlanet` in.
pub const SELECTED_SLOT: u32 = 10;

fn planetary() -> Vec<u8> {
    let mut t = TwoDa::new(
        ["label", "name", "description", "icon", "model", "guitag"]
            .map(String::from)
            .to_vec(),
    );
    for (label, name, description, tag) in ROWS {
        let cell = |v: &str| (v != "****").then(|| v.to_owned());
        t.push_row(vec![
            Some(label.to_owned()),
            cell(name),
            cell(description),
            None,
            None,
            cell(tag),
        ]);
    }
    t.to_binary().expect("2da")
}

/// The synthetic module whose load script opens the map.
pub fn module() -> TestModule {
    let mut m = party_common::module();
    m.file("planetary.2da", planetary());
    m.script(
        cotoroid_core::galaxy::SELECTION_SCRIPT,
        vec![record(SELECTED_SLOT, nullary("GetSelectedPlanet"))],
    );
    let mut body = Vec::new();
    for row in AVAILABLE {
        body.push(d("SetPlanetAvailable", vec![E::I(row), E::I(1)]));
    }
    for row in SELECTABLE {
        body.push(d("SetPlanetSelectable", vec![E::I(row), E::I(1)]));
    }
    body.push(d("ShowGalaxyMap", vec![E::I(HERE)]));
    m.script("gl_load", body).on_module_load("gl_load");
    m
}

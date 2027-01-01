// SPDX-License-Identifier: GPL-3.0-or-later

//! Every integration test of this frontend, one module per file, in one test program: one link
//! instead of one per file, each of which pulls in the whole engine and takes gigabytes of memory.
//! A new test file is added here as `pub mod <file>;`. Shared helpers are declared once below and
//! reached from a test module as `use crate::<helper>;`.

#[path = "../../../crates/cotoroid-core/tests/combat_common/mod.rs"]
mod combat_common;
mod common;
#[path = "../../../crates/cotoroid-core/tests/dialogue_common/mod.rs"]
mod dialogue_common;
mod fx_stage;
#[path = "../../../crates/cotoroid-godot/tests/galaxy_fixture/mod.rs"]
mod galaxy_fixture;
#[path = "../../../crates/cotoroid-core/tests/interact_common/mod.rs"]
mod interact_common;
#[path = "../../../crates/cotoroid-core/tests/items_common/mod.rs"]
mod items_common;
#[path = "../../../crates/cotoroid-core/tests/k2_common/mod.rs"]
mod k2_common;
mod look_support;
#[path = "../../../crates/cotoroid-core/tests/party_common/mod.rs"]
mod party_common;
#[path = "../../../crates/cotoroid-godot/tests/pazaak_fixture/mod.rs"]
mod pazaak_fixture;
mod people_stage;
#[path = "../../../crates/cotoroid-godot/tests/screens_fixture/mod.rs"]
mod screens_fixture;
#[path = "../../../crates/cotoroid-core/tests/scripts_common/mod.rs"]
mod scripts_common;
#[path = "../../../crates/cotoroid-core/tests/transition_common/mod.rs"]
mod transition_common;
#[path = "../../../crates/cotoroid-core/tests/use_common/mod.rs"]
mod use_common;

pub mod area;
pub mod area_uses;
pub mod dialog_escape;
pub mod fx_blades;
pub mod fx_conditions;
pub mod fx_explosions;
pub mod fx_fights;
pub mod fx_ground;
pub mod fx_levels;
pub mod fx_powers;
pub mod fx_shells;
pub mod fx_visuals;
pub mod galaxy_map;
pub mod hud_overlay;
pub mod input_over_world;
pub mod look_depth;
pub mod look_emitters;
pub mod look_flares;
pub mod look_grass;
pub mod look_light;
pub mod look_rooms;
pub mod look_sheets;
pub mod look_surfaces;
pub mod look_things;
pub mod menu_backdrop;
pub mod menu_creation;
pub mod menu_mods;
pub mod menu_pad;
pub mod menu_report;
pub mod menu_saves;
pub mod menu_setup;
pub mod menu_title;
pub mod minigame;
pub mod pad_controls;
pub mod page_figures;
pub mod page_powers;
pub mod page_workbench;
pub mod pages;
pub mod panels_deeds;
pub mod panels_hud;
pub mod panels_pages;
pub mod panels_talk;
pub mod people_sounds;
pub mod people_talk;
pub mod screens;
pub mod sound_veil;
pub mod story;
pub mod traps;

/// A file that nobody added above would never run, and nobody would notice.
#[test]
fn every_test_file_is_part_of_this_program() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let listed = include_str!("integration.rs");
    for file in std::fs::read_dir(folder).expect("the folder of the tests") {
        let name = file.expect("a file").file_name();
        let Some(name) = name.to_str().and_then(|name| name.strip_suffix(".rs")) else {
            continue;
        };
        assert!(
            name == "integration" || listed.contains(&format!("\npub mod {name};\n")),
            "add `pub mod {name};` to tests/integration.rs"
        );
    }
}

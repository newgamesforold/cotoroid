// SPDX-License-Identifier: GPL-3.0-or-later

//! Every integration test of this crate, one module per file, in one test binary:
//! one link instead of one per file (each link pulls in the whole crate graph).
//! A new test file is added here as `pub mod <file>;`. Shared helpers are declared
//! once below and reached from a test module as `use crate::<helper>;`.

#[path = "../../../crates/cotoroid-core/tests/combat_common/mod.rs"]
mod combat_common;
mod common;
#[path = "../../../crates/cotoroid-core/tests/control_common/mod.rs"]
mod control_common;
#[path = "../../../crates/cotoroid-core/tests/dialogue_common/mod.rs"]
mod dialogue_common;
#[path = "../../../crates/cotoroid-core/tests/interact_common/mod.rs"]
mod interact_common;
#[path = "../../../crates/cotoroid-core/tests/items_common/mod.rs"]
mod items_common;
#[path = "../../../crates/cotoroid-core/tests/perception_common/mod.rs"]
mod perception_common;
#[path = "../../../crates/cotoroid-core/tests/save_common/mod.rs"]
mod save_common;
#[path = "../../../crates/cotoroid-core/tests/scripts_common/mod.rs"]
mod scripts_common;
#[path = "../../../crates/cotoroid-core/tests/upgrades_common/mod.rs"]
mod upgrades_common;
#[path = "../../../crates/cotoroid-core/tests/use_common/mod.rs"]
mod use_common;

pub mod assets_cli;
pub mod chain_segments;
pub mod choose_cli;
pub mod content_plot_cli;
pub mod doctor;
pub mod fight_words_cli;
pub mod formats_cli;
pub mod inspect_views;
pub mod install_upgrade_cli;
pub mod leak_check_git;
pub mod live_words_cli;
pub mod manifest;
pub mod module_deferred_cli;
pub mod module_dialogue_cli;
pub mod module_follow_dialogue_cli;
pub mod module_scripts_cli;
pub mod movies_cli;
pub mod ncs_cli;
pub mod ncs_run_cli;
pub mod playtest_start_round_cli;
pub mod playtest_sweep_cli;
pub mod report_cli;
pub mod saves_cli;
pub mod saves_load_cli;
pub mod setup_cli;
pub mod t1_armour_bodies;
pub mod t1_ncs;
pub mod t1_power_lists;
pub mod t1_traps;
pub mod t1_worldfree_host;

/// With `autotests = false` a test file left out of the list above is never built, so
/// its tests would vanish without a word: every `tests/*.rs` must be a module here.
#[test]
fn every_test_file_is_a_module_of_this_binary() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let listed = include_str!("integration.rs");
    let mut missing: Vec<String> = std::fs::read_dir(&dir)
        .expect("read tests/")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .filter(|stem| stem != "integration" && !listed.contains(&format!("pub mod {stem};")))
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "add to tests/integration.rs: {missing:?}"
    );
}

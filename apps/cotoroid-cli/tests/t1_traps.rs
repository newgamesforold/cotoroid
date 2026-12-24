// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used, clippy::print_stdout)]

//! T1 (licensed data, local only): the trap objects of a few shipped modules
//! (`specs/traps.md`). Loads each module with scripts on, sets
//! every trap off with the player as the creature that entered, and checks
//! that the trap scripts of `traps.2da` load, run and abort nothing. Prints
//! counts only.
//!
//! The test does nothing unless the checkout's own `config/local.paths.toml`
//! names the `k1-patched` install (it prints a `SKIPPED:` line).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::{LoadOptions, PlayerSpec, load_module_with_player};
use cotoroid_resources::{
    ContentProfile, ProfileId, ResRef, ResourceManager, StackOptions, find_path_ci,
};

fn install() -> Option<PathBuf> {
    let root = cotoroid_resources::developer_install(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        ProfileId::K1Patched,
    )?;
    find_path_ci(&root, "chitin.key")
        .is_some_and(|p| p.is_file())
        .then_some(root)
}

#[test]
fn the_trap_scripts_of_the_table_run_on_the_shipped_modules() {
    let Some(root) = install() else {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    };
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: root,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let (mut manager, _) =
        ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
    let options = LoadOptions {
        scripts: ScriptConfig {
            mode: ScriptMode::Fallback,
            ..Default::default()
        },
    };
    let mut by_type: BTreeMap<i32, usize> = BTreeMap::new();
    let (mut modules, mut traps, mut fired, mut aborted, mut missing) = (0, 0, 0, 0, 0_u64);
    for name in [
        "tar_m03ab",
        "tar_m08aa",
        "kas_m22ab",
        "korr_m38aa",
        "tat_m18ab",
        "unk_m44aa",
    ] {
        let r = ResRef::new(name).unwrap();
        if manager.set_module_by_name(Some(&r)).is_err() {
            continue;
        }
        let Ok(loaded) =
            load_module_with_player(&manager, name, 0, &options, &PlayerSpec::default())
        else {
            continue;
        };
        modules += 1;
        let mut world = loaded.world;
        assert!(!world.traps().rows.is_empty(), "{name}: traps.2da is read");
        let ids: Vec<_> = world.traps().traps.keys().copied().collect();
        let player = world.module_view().unwrap().player;
        for id in ids {
            traps += 1;
            *by_type
                .entry(world.trap_info(id).unwrap().trap_type)
                .or_default() += 1;
            world.force_fire_trap(id, Some(player));
            world.step(&[]);
        }
        let stats = world.script_stats().unwrap();
        aborted += stats.aborted.len();
        fired += usize::try_from(
            world
                .traps()
                .stats
                .counts
                .get("fired")
                .copied()
                .unwrap_or(0),
        )
        .unwrap();
        missing += world
            .traps()
            .stats
            .counts
            .get("script_missing")
            .copied()
            .unwrap_or(0);
    }
    println!(
        "t1 traps: {modules} modules, {traps} traps, {fired} fired, {aborted} aborted, {missing} without a script, by type {by_type:?}"
    );
    assert_eq!(aborted, 0);
    // The two rock-fall rows (12 and 13) name scripts the install does not
    // hold: firing them runs nothing.
    let rock = by_type.get(&12).copied().unwrap_or(0) + by_type.get(&13).copied().unwrap_or(0);
    assert_eq!(missing, rock as u64);
    assert_eq!(fired, traps);
}

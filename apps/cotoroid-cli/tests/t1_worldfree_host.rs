// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1 (licensed data, local only): the core's script engine builds from each
//! profile's own `nwscript.nss` with its handlers and the world-free ones
//! (nothing mismatched, nothing extra), no world-free handler reads a core
//! `location`/`event` table, and every animation name the core can ask for is
//! a row of `animations.2da`. Output is counts and names only.
//!
//! The test does nothing unless the checkout's own `config/local.paths.toml`
//! names the `k1-vanilla` or `k1-patched` install (it prints a `SKIPPED:`
//! line).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cotoroid_core::script::{ScriptEngine, animation};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_protocol::EntityKind;
use cotoroid_resources::{
    ContentProfile, GameId, ProfileId, ResRef, ResourceKey, ResourceManager, ResourceType,
    StackOptions, find_path_ci,
};

fn installs() -> Vec<(ProfileId, PathBuf)> {
    [ProfileId::K1Vanilla, ProfileId::K1Patched]
        .into_iter()
        .filter_map(|id| {
            cotoroid_resources::developer_install(Path::new(env!("CARGO_MANIFEST_DIR")), id)
                .map(|root| (id, root))
        })
        .filter(|(_, root)| find_path_ci(root, "chitin.key").is_some_and(|p| p.is_file()))
        .collect()
}

#[test]
fn the_core_engine_binds_both_handler_sets_to_each_profile() {
    let found = installs();
    if found.is_empty() {
        eprintln!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    }
    for (id, root) in found {
        let profile = ContentProfile {
            id,
            install_root: root,
            language: "en".into(),
            k1cp_version: None,
            k1cp_hotfix: None,
            mod_set: None,
        };
        let (manager, _) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();
        let get = |name: &str, ty: ResourceType| {
            manager
                .resolve(&ResourceKey::new(ResRef::new(name).unwrap(), ty))
                .unwrap()
                .map(|r| r.bytes)
        };
        let nss = get("nwscript", ResourceType::Nss).unwrap();
        let engine = ScriptEngine::new(&nss, Default::default()).unwrap();
        println!(
            "{id}: core {} world-free-only {} implemented {} (world-free extra {})",
            engine.bound_count(),
            engine.world_free_count(),
            engine.implemented_count(),
            engine.world_free_extra()
        );
        assert_eq!(engine.world_free_extra(), 0, "{id}");
        assert!(
            engine.location_event_hazards().is_empty(),
            "{id}: {:?}",
            engine.location_event_hazards()
        );

        let table = TwoDa::parse(&get("animations", ResourceType::TwoDa).unwrap()).unwrap();
        let names: BTreeSet<String> = (0..table.row_count())
            .filter_map(|r| table.cell_by_name(r, "name"))
            .map(str::to_ascii_lowercase)
            .collect();
        // Every name of the constants this game has. KotOR I has no creature
        // constants 33 to 46 or 121 to 124: those are KotOR II's own
        // (ADR-0031 amendments 40 and 41), and the table is shared.
        let kotor2_only = |kind: EntityKind, id: i32| {
            kind == EntityKind::Creature && (matches!(id, 33..=46 | 121..=124))
        };
        let wanted: BTreeSet<&str> = [EntityKind::Creature, EntityKind::Placeable]
            .into_iter()
            .flat_map(|kind| {
                animation::table_for(kind)
                    .unwrap_or_default()
                    .iter()
                    .filter(move |s| id.game() != GameId::K1 || !kotor2_only(kind, s.id))
                    .flat_map(|s| s.names.iter().copied())
            })
            .collect();
        let missing: Vec<&str> = wanted.into_iter().filter(|n| !names.contains(*n)).collect();
        assert!(
            missing.is_empty(),
            "{id}: not in animations.2da: {missing:?}"
        );
    }
}

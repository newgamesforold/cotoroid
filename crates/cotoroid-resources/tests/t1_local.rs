// SPDX-License-Identifier: GPL-3.0-or-later

//! T1: open the owner's reference installs through the real resolver.
//!
//! Local only. The test does nothing unless the checkout's own
//! `config/local.paths.toml` names the `k1-vanilla` or `k1-patched` install
//! (missing content never breaks `cargo test`; it prints a `SKIPPED:` line). It
//! prints counts, never names or content:
//!
//! ```text
//! cargo test --release -p cotoroid-resources --test t1_local -- --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use cotoroid_resources::{
    ContentProfile, ProfileId, ProviderKind, ResourceKey, ResourceManager, StackOptions,
    find_path_ci,
};

fn installs() -> Vec<(ProfileId, PathBuf)> {
    [ProfileId::K1Vanilla, ProfileId::K1Patched]
        .into_iter()
        .filter_map(|id| {
            cotoroid_resources::developer_install(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
                id,
            )
            .map(|root| (id, root))
        })
        .filter(|(_, root)| find_path_ci(root, "chitin.key").is_some_and(|p| p.is_file()))
        .collect()
}

#[test]
fn reference_installs_open_and_every_module_loads() {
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
        let (mut manager, report) =
            ResourceManager::open_profile(&profile, StackOptions::default()).unwrap();

        let bif_count = manager.layer(ProviderKind::Chitin).len();
        let bifs = manager.layer(ProviderKind::Chitin);
        let chitin_keys: usize = bifs.iter().map(|p| p.keys().unwrap().len()).sum();
        assert_eq!(bif_count, 26, "{id}");
        assert_eq!(chitin_keys, 25_836, "{id}");
        assert_eq!(manager.layer(ProviderKind::GlobalRim).len(), 10, "{id}");
        assert_eq!(manager.layer(ProviderKind::GlobalLips).len(), 1, "{id}");
        assert_eq!(manager.layer(ProviderKind::PatchErf).len(), 1, "{id}");
        assert_eq!(
            manager.layer(ProviderKind::TexturePackQuality).len(),
            1,
            "{id}"
        );
        assert_eq!(manager.layer(ProviderKind::TexturePackGui).len(), 1, "{id}");

        let names = manager.module_names().unwrap();
        assert_eq!(names.len(), 117, "{id}");
        let mut with_mod = 0;
        for name in &names {
            manager.set_module_by_name(Some(name)).unwrap();
            // The module's own first capsule: a Cotoroid Fixes layer (ADR-0063)
            // sits in front of it in the modules it fixes.
            let first = manager
                .layer(ProviderKind::ModuleCapsule)
                .iter()
                .find(|p| {
                    !p.id()
                        .as_str()
                        .starts_with(cotoroid_resources::fixes::MODULE_PROVIDER_PREFIX)
                })
                .unwrap();
            with_mod += usize::from(first.id().as_str().ends_with(".mod"));
        }
        let expected_mods = if id == ProfileId::K1Patched { 94 } else { 0 };
        assert_eq!(with_mod, expected_mods, "{id}");

        // A resource every install resolves, and its provenance chain.
        manager.set_module_by_name(None).unwrap();
        let key = ResourceKey::parse("appearance.2da").unwrap();
        let chain = manager.trace(&key).unwrap();
        assert!(!chain.is_empty(), "{id}");
        assert!(manager.resolve(&key).unwrap().is_some(), "{id}");
        println!(
            "{id}: {} BIFs, {chitin_keys} chitin keys, {} modules ({with_mod} via .mod), appearance.2da held by {} providers, {} build notes",
            bif_count,
            names.len(),
            chain.len(),
            report.diagnostics.len()
        );
    }
}

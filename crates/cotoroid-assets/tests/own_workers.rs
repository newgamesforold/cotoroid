// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! A build never starts rayon's global pool, whose threads cannot be stopped:
//! one still running the Godot extension's code when the extension is unloaded
//! crashes the process. Alone in its file, so in a process of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cotoroid_assets::convert::{BuildRequest, Converter};
use cotoroid_assets::fixture::{test_image, tga_bytes};
use cotoroid_resources::{
    ContentProfile, MemoryProvider, ProfileId, ProviderKind, ResourceKey, ResourceManager,
    SharedProvider, TextureQuality,
};

#[test]
fn a_build_leaves_the_global_pool_unstarted() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("chitin.key"), b"x").unwrap();
    let mut chitin = MemoryProvider::new("chitin:test.bif", ProviderKind::Chitin);
    // Large enough for its BC7 level to be cut into parallel strips.
    chitin.push(
        ResourceKey::parse("large.tga").unwrap(),
        tga_bytes(512, 512, &test_image(512, 512, 128)),
    );
    let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
    layers.insert(ProviderKind::Chitin, vec![Arc::new(chitin)]);
    let manager = ResourceManager::from_layers(layers).unwrap();
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: dir.path().to_path_buf(),
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let cache = dir.path().join("cache");
    let mut converter =
        Converter::open(&manager, &profile, &cache, None, TextureQuality::High).unwrap();
    let summary = converter
        .build(&BuildRequest {
            textures: BTreeSet::from(["large".to_owned()]),
            ..BuildRequest::default()
        })
        .unwrap();
    assert_eq!(summary.textures.converted, 1);
    // Fails when the global pool was started already.
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build_global()
        .expect("the build started rayon's global pool");
}

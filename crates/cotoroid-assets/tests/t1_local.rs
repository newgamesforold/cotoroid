// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! T1: convert every model of the owner's reference installs in memory and
//! validate the GLBs structurally.
//!
//! Local only. The test does nothing unless the checkout's own
//! `config/local.paths.toml` names the `k1-vanilla` or `k1-patched` install
//! (missing content never breaks `cargo test`; it prints a `SKIPPED:` line). It
//! prints counts, never names or content, and writes nothing:
//!
//! ```text
//! cargo test --release -p cotoroid-assets --test t1_local -- --nocapture
//! ```

mod common;

use std::path::PathBuf;

use cotoroid_assets::model::{ModelOptions, convert_model};
use cotoroid_assets::texture::{convert_tga, convert_tpc};
use cotoroid_formats::mdl::Mdl;
use cotoroid_resources::{
    ContentProfile, ProfileId, ResourceKey, ResourceManager, ResourceType, StackOptions,
    find_path_ci,
};
use rayon::prelude::*;

fn installs() -> Vec<(ProfileId, PathBuf)> {
    [ProfileId::K1Vanilla, ProfileId::K1Patched]
        .into_iter()
        .filter_map(|id| {
            cotoroid_resources::developer_install(&common::crate_dir(), id).map(|root| (id, root))
        })
        .filter(|(_, root)| find_path_ci(root, "chitin.key").is_some_and(|p| p.is_file()))
        .collect()
}

#[test]
fn every_model_converts_to_a_valid_glb_and_textures_encode() {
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
        let mut models = std::collections::BTreeSet::new();
        let mut textures = std::collections::BTreeSet::new();
        for p in manager.providers() {
            for k in p.keys().unwrap() {
                match k.restype {
                    ResourceType::Mdl => {
                        models.insert(k.resref);
                    }
                    ResourceType::Tpc | ResourceType::Tga => {
                        textures.insert(k.resref);
                    }
                    _ => {}
                }
            }
        }
        let models: Vec<_> = models.into_iter().collect();
        let results: Vec<Result<(usize, usize, usize), String>> = models
            .par_iter()
            .map(|r| {
                let mdl = manager
                    .resolve(&ResourceKey::new(*r, ResourceType::Mdl))
                    .map_err(|e| e.to_string())?
                    .ok_or("gone")?;
                let mdx = manager
                    .resolve(&ResourceKey::new(*r, ResourceType::Mdx))
                    .map_err(|e| e.to_string())?
                    .map(|m| m.bytes)
                    .unwrap_or_default();
                let parsed = Mdl::parse(&mdl.bytes, &mdx).map_err(|e| e.to_string())?;
                let out =
                    convert_model(&parsed, &ModelOptions::default()).map_err(|e| e.to_string())?;
                // Validation panics on a structural problem; report it as an
                // error string instead so one bad file does not hide the rest.
                let glb = out.glb.clone();
                std::panic::catch_unwind(move || common::validate(&glb))
                    .map_err(|_| "structural validation failed".to_owned())?;
                Ok((
                    out.report.meshes,
                    out.report.skins_exported,
                    out.report.skins_dropped,
                ))
            })
            .collect();
        let failed = results.iter().filter(|r| r.is_err()).count();
        let (meshes, skins, dropped) = results
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2));
        println!(
            "{id}: {} models converted and validated, {failed} failed; {meshes} meshes, {skins} skins exported, {dropped} skins dropped",
            models.len() - failed
        );
        assert_eq!(failed, 0, "{id}: {:?}", results.iter().find(|r| r.is_err()));

        // Textures: the first 300 by name, decoded and PNG-encoded.
        let sample: Vec<_> = textures.into_iter().take(300).collect();
        let bad = sample
            .par_iter()
            .filter(|r| {
                let Ok(Some(found)) = manager.open_texture(r) else {
                    return true;
                };
                let out = if found.key.restype == ResourceType::Tga {
                    convert_tga(&found.bytes)
                } else {
                    convert_tpc(&found.bytes)
                };
                out.is_err()
            })
            .count();
        println!(
            "{id}: {} sampled textures encoded, {bad} failed",
            sample.len() - bad
        );
        assert_eq!(bad, 0, "{id}");
    }
}

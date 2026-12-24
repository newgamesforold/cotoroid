// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Real-content check (ignored by default; needs the configured k1-patched profile):
//! the icons of every item the containers, creatures and stores of the
//! opening module and an early enclave module hold resolve to a
//! texture of the stack and convert into the cache. Prints counts only.
//!
//! `cargo test -p cotoroid-godot --test integration item_icons_real:: -- --ignored --nocapture`

use std::path::Path;

use cotoroid_core::PlayerSpec;
use cotoroid_godot::session::open_profile_module;

#[test]
#[ignore = "needs the k1cp install and asset cache"]
fn the_icons_of_the_opening_and_enclave_items_resolve() {
    for module in ["end_m01aa", "danm13"] {
        icons_resolve(module);
    }
}

fn icons_resolve(module: &str) {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Ok(session) = open_profile_module(
        None,
        here,
        "k1-patched",
        module,
        0,
        &PlayerSpec::default(),
        &[],
    ) else {
        eprintln!("content not configured; nothing checked");
        return;
    };
    let mut resrefs = std::collections::BTreeSet::new();
    let mut items = 0_usize;
    let mut unnamed = 0_usize;
    for (id, _) in session.world.saved_items().iter() {
        items += 1;
        match session.world.item_icon_resref(id) {
            Some(r) => {
                resrefs.insert(r);
            }
            None => unnamed += 1,
        }
    }
    let converted = resrefs
        .iter()
        .filter(|r| {
            session
                .audio
                .icon_file(&session.cache_dir, r)
                .is_some_and(|p| p.is_file())
        })
        .count();
    eprintln!(
        "{module}: items {items}, without icon class {unnamed}, distinct icons {}, resolved and converted {converted}",
        resrefs.len()
    );
    assert!(items > 0);
    assert_eq!(converted, resrefs.len());
}

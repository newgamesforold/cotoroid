// SPDX-License-Identifier: GPL-3.0-or-later

//! Converting an original save to a Cotoroid save (ADR-0061 decision 12) on
//! the synthetic module and synthetic saves. No game content.

use crate::save_common;

use cotoroid_core::synthetic::SYNTHETIC_MODULE;
use cotoroid_core::world_save::import::{ConvertError, convert_original};
use cotoroid_core::world_save::{RestoreContext, restore_world, snapshot_hash};
use save_common::{content, write};

#[test]
fn a_converted_save_restores_to_the_same_snapshot_hash() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let folder = write(dir.path(), &m, true);
    let mut manager = m.manager();
    let converted =
        convert_original(&mut manager, &folder, 7, "synthetic", None).expect("converts");
    assert_eq!(converted.module, SYNTHETIC_MODULE);
    assert!(converted.start.starts_with("run header: start"));
    assert_eq!(converted.native.header.profile, "synthetic");

    let mut fresh = m.manager();
    let restored = restore_world(
        &converted.native,
        RestoreContext {
            manager: &mut fresh,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores");
    let hash = snapshot_hash(&restored.world).expect("hash");
    assert_eq!(hash, converted.native.header.snapshot_hash);
}

#[test]
fn the_mod_set_is_recorded_in_the_header() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let folder = write(dir.path(), &m, false);
    let mut manager = m.manager();
    let converted = convert_original(&mut manager, &folder, 0, "k1-modded", Some("abc123".into()))
        .expect("converts");
    assert_eq!(converted.native.header.profile, "k1-modded");
    assert_eq!(converted.native.header.mod_set.as_deref(), Some("abc123"));
}

#[test]
fn a_malformed_save_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = content();
    let folder = write(dir.path(), &m, true);
    let mut manager = m.manager();

    std::fs::write(folder.join("savenfo.res"), b"garbage").expect("overwrite");
    let garbage = convert_original(&mut manager, &folder, 0, "synthetic", None);
    assert!(matches!(garbage, Err(ConvertError::Read(_))), "{garbage:?}");

    std::fs::remove_file(folder.join("savenfo.res")).expect("remove");
    let missing = convert_original(&mut manager, &folder, 0, "synthetic", None);
    assert!(matches!(missing, Err(ConvertError::Read(_))), "{missing:?}");

    let not_a_folder = convert_original(
        &mut manager,
        &dir.path().join("does-not-exist"),
        0,
        "synthetic",
        None,
    );
    assert!(matches!(not_a_folder, Err(ConvertError::Read(_))));
}

// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! The synthetic cache writer used by the Godot loader's smoke test, and the
//! cache facts of converter version 19.

use cotoroid_assets::cache::{Fingerprint, Index};
use cotoroid_assets::dds::Dds;
use cotoroid_assets::fixture::write_texture_fixture;
use serde_json::Value;

fn json(path: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn the_fixture_writes_two_caches_that_match_their_expectations() {
    let dir = tempfile::tempdir().unwrap();
    write_texture_fixture(dir.path()).unwrap();
    let expect = json(&dir.path().join("expect.json"));

    // v19: stamp, index (typed), LATEST, one DDS per texture.
    let d19 = dir.path().join(expect["v19_dir"].as_str().unwrap());
    let stamp: Fingerprint =
        serde_json::from_slice(&std::fs::read(d19.join("stamp.json")).unwrap()).unwrap();
    assert_eq!(stamp.converter_version, 19);
    let index: Index =
        serde_json::from_slice(&std::fs::read(d19.join("index.json")).unwrap()).unwrap();
    assert_eq!(index.converter_version, 19);
    let latest = std::fs::read_to_string(d19.parent().unwrap().join("LATEST")).unwrap();
    assert_eq!(latest.trim(), stamp.id);
    assert_eq!(latest.trim().len(), 16);
    let want = expect["v19"].as_object().unwrap();
    for name in ["fx_bc1", "fx_bc3", "fx_bc7", "fx_grey", "fx_odd", "fx_cube"] {
        let e = &want[name];
        let entry = &index.textures[name];
        assert_eq!(entry.files, [format!("textures/{name}.dds")]);
        let dds = Dds::read(&std::fs::read(d19.join(&entry.files[0])).unwrap()).unwrap();
        assert_eq!(u64::from(dds.width), e["width"].as_u64().unwrap(), "{name}");
        assert_eq!(
            u64::from(dds.height),
            e["height"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(u64::from(dds.mips()), e["mips"].as_u64().unwrap(), "{name}");
        assert_eq!(dds.format.name(), e["stored_format"], "{name}");
        assert_eq!(entry.stored_format.name(), e["stored_format"], "{name}");
        assert_eq!(dds.is_cube(), e["kind"] == "cube", "{name}");
        assert_eq!(entry.mips, dds.mips());
    }
    let formats: Vec<&str> = ["fx_bc1", "fx_bc3", "fx_bc7", "fx_grey", "fx_odd", "fx_cube"]
        .iter()
        .map(|n| want[*n]["stored_format"].as_str().unwrap())
        .collect();
    assert_eq!(formats, ["bc1", "bc3", "bc7", "bc7", "rgba8", "bc1"]);
    assert_eq!(want["fx_bc1"]["godot_format"], 17);
    assert_eq!(want["fx_bc3"]["godot_format"], 19);
    assert_eq!(want["fx_bc7"]["godot_format"], 22);
    assert_eq!(want["fx_odd"]["godot_format"], 5);
    assert_eq!(want["fx_cube"]["slot_colours"].as_array().unwrap().len(), 6);

    // Godot slot 2 is +Y = TPC file face 3 (yellow), slot 3 is face 2 (blue).
    let cube = Dds::read(&std::fs::read(d19.join("textures/fx_cube.dds")).unwrap()).unwrap();
    for slot in 0..6 {
        let px = cube.decode_rgba8(slot, 0).unwrap();
        let want_rgba: Vec<u64> = want["fx_cube"]["slot_colours"][slot]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap())
            .collect();
        let got: Vec<u64> = px[..4].iter().map(|&b| u64::from(b)).collect();
        assert_eq!(got, want_rgba, "slot {slot}");
    }

    // v18: stamp version 18, PNGs, six cube faces.
    let d18 = dir.path().join(expect["v18_dir"].as_str().unwrap());
    let stamp18 = json(&d18.join("stamp.json"));
    assert_eq!(stamp18["converter_version"], 18);
    assert_eq!(json(&d18.join("index.json"))["converter_version"], 18);
    assert!(d18.parent().unwrap().join("LATEST").is_file());
    for name in ["fx_bc1", "fx_bc3", "fx_bc7", "fx_grey", "fx_odd"] {
        assert!(d18.join(format!("textures/{name}.png")).is_file(), "{name}");
    }
    for face in 0..6 {
        assert!(
            d18.join(format!("textures/fx_cube.face{face}.png"))
                .is_file()
        );
    }
    assert!(!d18.join("textures/fx_cube.png").exists());
    assert_eq!(
        expect["v18"]["fx_bc1"]["godot_format"], 4,
        "opaque PNG is RGB8"
    );
    assert_eq!(
        expect["v18"]["fx_bc3"]["godot_format"], 5,
        "alpha PNG is RGBA8"
    );
}

#[test]
fn an_older_converter_version_index_is_not_taken() {
    use cotoroid_assets::cache::{CacheLayout, write_atomic};
    use cotoroid_resources::{ContentProfile, ProfileId, TextureQuality};
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("inst");
    std::fs::create_dir_all(&install).unwrap();
    let profile = ContentProfile {
        id: ProfileId::K1Patched,
        install_root: install,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };
    let fp = cotoroid_assets::cache::fingerprint(&profile, TextureQuality::High, None).unwrap();
    assert_eq!(fp.converter_version, cotoroid_assets::CONVERTER_VERSION);
    let layout = CacheLayout::new(dir.path(), "k1-patched", &fp.id);
    let mut old = Index::new(&fp);
    old.converter_version = cotoroid_assets::CONVERTER_VERSION - 1;
    old.failures.insert("tex:x".into(), "from v18".into());
    write_atomic(&layout.index_path(), &serde_json::to_vec(&old).unwrap()).unwrap();
    assert!(
        Index::load_or_new(&layout, &fp)
            .unwrap()
            .failures
            .is_empty()
    );
}

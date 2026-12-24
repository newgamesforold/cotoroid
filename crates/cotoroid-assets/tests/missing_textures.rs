// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Converter version 16 (ADR-0004 section 20): a texture that is not in the
//! resource stack gets no glTF image, texture or URI. Synthetic models only.

use std::collections::BTreeSet;

use cotoroid_assets::model::{ModelOptions, ModelOutput, convert_model};
use cotoroid_formats::mdl::Mdl;
use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};
use serde_json::Value;

mod common;

use common::validate;

fn room() -> SyntheticModel {
    let mut m = SyntheticModel::new("room");
    let mut wall = SynNode::dummy("wall", Some(0));
    wall.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.5, 0.5]; 3]),
        faces: vec![[0, 1, 2]],
        bitmap: "Wall_A".into(),
        lightmap: "LM_01".into(),
        render: true,
    });
    m.add(wall);
    m
}

fn convert(model: &SyntheticModel, missing: &[&str]) -> (ModelOutput, Value) {
    let (mdl, mdx) = model.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let options = ModelOptions {
        missing_textures: missing
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<BTreeSet<_>>(),
        ..ModelOptions::default()
    };
    let out = convert_model(&parsed, &options).unwrap();
    let (json, _) = validate(&out.glb);
    (out, json)
}

fn kotor(material: &Value) -> &Value {
    &material["extras"]["kotor"]
}

#[test]
fn a_missing_diffuse_and_lightmap_leave_no_image_entries() {
    let (out, json) = convert(&room(), &["wall_a", "lm_01"]);
    for key in ["images", "textures", "samplers"] {
        assert!(json.get(key).is_none(), "{key} is absent: {json}");
    }
    let material = &json["materials"][0];
    assert!(
        material["pbrMetallicRoughness"]
            .get("baseColorTexture")
            .is_none()
    );
    assert!(material.get("occlusionTexture").is_none());
    // The base colour stays (untextured): metallic/roughness only.
    assert_eq!(material["pbrMetallicRoughness"]["metallicFactor"], 0.0);
    // The names stay, with flags, so a reader can tell why.
    assert_eq!(material["name"], "wall_a");
    assert_eq!(kotor(material)["bitmap"], "wall_a");
    assert_eq!(kotor(material)["lightmap"], "lm_01");
    assert_eq!(kotor(material)["bitmap_missing"], true);
    assert_eq!(kotor(material)["lightmap_missing"], true);
    // The index still learns the names (it lists them as missing).
    assert!(out.textures.contains("wall_a") && out.textures.contains("lm_01"));
    let r = &out.report;
    assert_eq!(
        (
            r.textures_omitted_missing,
            r.diffuse_omitted_missing,
            r.lightmaps_omitted_missing,
            r.emitter_textures_omitted_missing,
        ),
        (2, 1, 1, 0)
    );
    // No string of the file names a PNG.
    assert!(!json.to_string().contains(".dds"), "{json}");
}

#[test]
fn a_present_texture_is_unaffected() {
    let (out, json) = convert(&room(), &["something_else"]);
    assert_eq!(json["images"].as_array().unwrap().len(), 2);
    assert_eq!(json["images"][0]["uri"], "../textures/wall_a.dds");
    assert_eq!(json["images"][1]["uri"], "../textures/lm_01.dds");
    let material = &json["materials"][0];
    assert_eq!(
        material["pbrMetallicRoughness"]["baseColorTexture"]["index"],
        0
    );
    assert_eq!(material["occlusionTexture"]["index"], 1);
    assert!(kotor(material).get("bitmap_missing").is_none());
    assert!(kotor(material).get("lightmap_missing").is_none());
    assert_eq!(out.report.textures_omitted_missing, 0);

    // The default options (nothing known to be missing) write the same file.
    let (default_out, _) = convert(&room(), &[]);
    assert_eq!(default_out.glb, out.glb);
}

#[test]
fn only_a_missing_lightmap_keeps_the_diffuse_link() {
    let (out, json) = convert(&room(), &["lm_01"]);
    assert_eq!(json["images"].as_array().unwrap().len(), 1);
    assert_eq!(json["textures"].as_array().unwrap().len(), 1);
    assert_eq!(json["images"][0]["uri"], "../textures/wall_a.dds");
    let material = &json["materials"][0];
    assert_eq!(
        material["pbrMetallicRoughness"]["baseColorTexture"]["index"],
        0
    );
    assert!(material.get("occlusionTexture").is_none());
    assert_eq!(kotor(material)["lightmap_missing"], true);
    assert!(kotor(material).get("bitmap_missing").is_none());
    assert_eq!(
        (
            out.report.textures_omitted_missing,
            out.report.diffuse_omitted_missing,
            out.report.lightmaps_omitted_missing,
        ),
        (1, 0, 1)
    );
}

#[test]
fn only_a_missing_diffuse_keeps_the_lightmap_link_on_the_first_image() {
    let (out, json) = convert(&room(), &["wall_a"]);
    assert_eq!(json["images"].as_array().unwrap().len(), 1);
    assert_eq!(json["images"][0]["uri"], "../textures/lm_01.dds");
    let material = &json["materials"][0];
    assert!(
        material["pbrMetallicRoughness"]
            .get("baseColorTexture")
            .is_none()
    );
    assert_eq!(material["occlusionTexture"]["index"], 0);
    assert_eq!(material["occlusionTexture"]["texCoord"], 1);
    assert_eq!(kotor(material)["bitmap_missing"], true);
    assert_eq!(
        (
            out.report.textures_omitted_missing,
            out.report.diffuse_omitted_missing,
            out.report.lightmaps_omitted_missing,
        ),
        (1, 1, 0)
    );
}

#[test]
fn a_missing_emitter_texture_has_no_uri() {
    let mut m = SyntheticModel::new("fx");
    let mut e = SynNode::dummy("smoke", Some(0));
    e.kind = SynKind::Emitter;
    m.add(e);

    let (present, json) = convert(&m, &[]);
    let emitter = &json["nodes"][1]["extras"]["kotor"]["emitter"];
    assert_eq!(emitter["texture_uri"], "../textures/fx_smoke.dds");
    assert!(emitter.get("texture_missing").is_none());
    assert_eq!(present.report.textures_omitted_missing, 0);

    let (out, json) = convert(&m, &["fx_smoke"]);
    let emitter = &json["nodes"][1]["extras"]["kotor"]["emitter"];
    assert!(emitter.get("texture_uri").is_none());
    assert_eq!(emitter["texture_missing"], true);
    assert_eq!(emitter["update"], "fountain");
    // Still a dependency, so the index lists it as missing.
    assert!(out.textures.contains("fx_smoke"));
    assert_eq!(out.report.emitter_textures_omitted_missing, 1);
    assert_eq!(out.report.textures_omitted_missing, 1);
}

#[test]
fn the_counters_survive_the_index_round_trip_and_old_entries_load() {
    let (out, _) = convert(&room(), &["wall_a", "lm_01"]);
    let text = serde_json::to_string(&out.report).unwrap();
    let back: cotoroid_assets::model::ModelReport = serde_json::from_str(&text).unwrap();
    assert_eq!(back, out.report);

    // A report written before version 16 has none of the counters.
    let mut value: Value = serde_json::from_str(&text).unwrap();
    let map = value.as_object_mut().unwrap();
    for key in [
        "textures_omitted_missing",
        "diffuse_omitted_missing",
        "lightmaps_omitted_missing",
        "emitter_textures_omitted_missing",
    ] {
        map.remove(key).unwrap();
    }
    let old: cotoroid_assets::model::ModelReport = serde_json::from_value(value).unwrap();
    assert_eq!(old.textures_omitted_missing, 0);
}

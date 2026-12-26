// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes what the converter made of the test models, so that they have what only real content has otherwise.

// Each file of tests uses some of it.
#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;

use cotoroid_assets::fixture::rgba8_dds;
use cotoroid_siloxide::area::cast::{Cast, Part};
use cotoroid_siloxide::area::tiers::Tiers;
use serde_json::{Value, json};
use siloxide::prelude::*;
use siloxide::testing::Robot;

use crate::common::Content;

fn cache(content: &Content) -> PathBuf {
    content.saves().with_file_name("cache")
}

/// Write a picture into the asset cache.
pub fn add_picture(
    content: &Content,
    name: &str,
    size: u32,
    color: impl Fn(u32, u32) -> [u8; 4],
) -> Result<(), BoxError> {
    let places = (0..size).flat_map(|y| (0..size).map(move |x| (x, y)));
    let pixels: Vec<u8> = places.flat_map(|(x, y)| color(x, y)).collect();
    let file = format!("textures/{name}.dds");
    fs::write(cache(content).join(&file), rgba8_dds(size, size, &pixels)?)?;
    let list = cache(content).join("index.json");
    let mut index: Value = serde_json::from_slice(&fs::read(&list)?)?;
    index["textures"][name] = json!({ "files": [file] });
    Ok(fs::write(list, serde_json::to_vec(&index)?)?)
}

/// Change the document of a model. Its meshes stay.
pub fn edit(
    content: &Content,
    model: &str,
    change: impl FnOnce(&mut Value),
) -> Result<(), BoxError> {
    let file = cache(content).join("models").join(format!("{model}.glb"));
    let bytes = fs::read(&file)?;
    let length = u32::from_le_bytes(bytes[12..16].try_into()?) as usize;
    let mut document: Value = serde_json::from_slice(&bytes[20..20 + length])?;
    change(&mut document);
    let mut text = serde_json::to_vec(&document)?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let rest = &bytes[20 + length..];
    let mut whole = bytes[..8].to_vec();
    whole.extend(((20 + text.len() + rest.len()) as u32).to_le_bytes());
    whole.extend((text.len() as u32).to_le_bytes());
    whole.extend(b"JSON");
    whole.extend(text);
    whole.extend(rest);
    Ok(fs::write(file, whole)?)
}

/// Add a node below the first one. Returns its place among the nodes.
pub fn add_node(document: &mut Value, node: Value) -> usize {
    let nodes = document["nodes"].as_array_mut().expect("it has nodes");
    let index = nodes.len();
    nodes.push(node);
    let root = document["scenes"][0]["nodes"][0]
        .as_u64()
        .expect("it has a root");
    let root = &mut document["nodes"][root as usize];
    if root["children"].is_null() {
        root["children"] = json!([]);
    }
    let children = root["children"].as_array_mut().expect("it is a list");
    children.push(json!(index));
    index
}

/// A node with an emitter. Its place is in metres, with Y up.
pub fn emitter(name: &str, place: [f32; 3], emitter: Value, controllers: Value) -> Value {
    json!({
        "name": name,
        "translation": place,
        "extras": { "kotor": {
            "type": "emitter",
            "emitter": emitter,
            "static_controllers": controllers,
        }},
    })
}

/// Show everything that the program shows by itself, and not the little that tests are content with.
pub fn show_all(robot: &mut Robot) {
    robot.tree().insert_resource(Tiers::default());
}

/// Let a model use a picture. Returns the place of its texture.
pub fn add_texture(document: &mut Value, uri: &str) -> usize {
    let mut push = |list: &str, value: Value| {
        let list = document[list].as_array_mut().expect("it has some");
        list.push(value);
        list.len() - 1
    };
    let image = push("images", json!({ "uri": uri }));
    push("textures", json!({ "source": image }))
}

/// The node of the mesh of a model that has this name in it.
pub fn mesh(robot: &mut Robot, part: &Part, name: &str) -> NodeId {
    let nodes = &part.model.model.model.nodes;
    let parts = part.model.parts(robot.tree(), part.node);
    let found = parts.into_iter().find(|own| nodes[own.1].name == name);
    found.unwrap_or_else(|| panic!("there is no {name}")).0
}

/// Everyone who is in the scene.
pub fn cast(robot: &mut Robot) -> Cast {
    let cast = robot.tree().resource::<Cast>();
    cast.expect("the area is there").clone()
}

/// The node of one of a model's bones.
pub fn bone(robot: &mut Robot, part: &Part, name: &str) -> NodeId {
    let found = part.bone(robot.tree(), name);
    found.unwrap_or_else(|| panic!("there is no {name}"))
}

/// Put a file of the game into the module.
pub fn add_file(content: &Content, name: &str, bytes: &[u8]) -> Result<(), BoxError> {
    let folder = content.saves().with_file_name("content");
    Ok(fs::write(folder.join(name), bytes)?)
}

/// Add another copy of a mesh with a material and notes of its own. `place` and `size` are in metres, and shares of the mesh.
pub fn add_panel(
    document: &mut Value,
    mesh: &str,
    (name, place, size): (&str, [f32; 3], f32),
    material: Value,
    own: &Value,
) {
    let nodes = document["nodes"].as_array().expect("it has nodes");
    let node = nodes.iter().find(|node| node["name"] == mesh);
    let mesh = node.expect("it has the mesh")["mesh"]
        .as_u64()
        .expect("it is a mesh");
    let mut mesh = document["meshes"][mesh as usize].clone();
    let materials = document["materials"].as_array_mut().expect("it has some");
    let mut whole = materials[0].clone();
    whole
        .as_object_mut()
        .expect("it is an object")
        .remove("occlusionTexture");
    whole["extras"] = json!({ "kotor": {} });
    for (key, value) in material.as_object().expect("it is an object") {
        whole[key] = value.clone();
    }
    mesh["primitives"][0]["material"] = json!(materials.len());
    materials.push(whole);
    let meshes = document["meshes"].as_array_mut().expect("it has some");
    let index = meshes.len();
    meshes.push(mesh);
    let node = json!({
        "name": name, "mesh": index, "translation": place, "scale": [size, size, size],
        "extras": { "kotor": { "type": "mesh", "mesh": own } },
    });
    add_node(document, node);
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The hall with someone in view of the camera who holds a lightsaber. All of it is made here.

use std::collections::BTreeMap;

use cotoroid_assets::saber::{SABER_VERTICES, source_index};
use cotoroid_core::synthetic::module_files;
use cotoroid_formats::gff::{FileType, Gff, ResRef, Struct, Value};
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};
use cotoroid_formats::twoda::TwoDa;
use siloxide::prelude::*;

use crate::common::{Content, hall, plain_tga};

const SCALE: u32 = 36;
/// What scripts can call, as the core's own tests have it.
const NSS: &str =
    include_str!("../../../../crates/cotoroid-core/tests/fixtures/synthetic_world.nss");
/// The bit of the right hand among the places for things.
const RIGHT_HAND: u32 = 16;

pub fn content() -> Result<Content, BoxError> {
    let mut files: BTreeMap<String, Vec<u8>> = module_files().into_iter().collect();
    let mut models = hall::models();
    models.push(saber());
    for model in models {
        let (mdl, mdx) = model.build();
        files.insert(format!("{}.mdl", model.name), mdl);
        files.insert(format!("{}.mdx", model.name), mdx);
    }
    let mut table = |name: &str, columns: &[&str], rows: &[&[&str]]| {
        let mut table = TwoDa::new(columns.iter().map(|column| (*column).to_owned()).collect());
        for row in rows {
            let cells = row.iter();
            table.push_row(
                cells
                    .map(|cell| (*cell != "****").then(|| (*cell).to_owned()))
                    .collect(),
            );
        }
        files.insert(format!("{name}.2da"), table.to_binary()?);
        Ok::<_, BoxError>(())
    };
    table(
        "appearance",
        &["label", "modeltype", "race", "modela", "normalhead"],
        &[
            &["syn", "B", "****", "syn_mc", "0"],
            &["person", "B", "****", hall::BODY, "0"],
        ],
    )?;
    table("heads", &["label", "head"], &[&["0", hall::HEAD]])?;
    table(
        "baseitems",
        &["label", "equipableslots", "itemclass", "modeltype"],
        &[&["saber", "0x0030", "syn_saber", "0"]],
    )?;

    // One of them has a model.
    let effects = super::EFFECTS.iter().map(|name| {
        let is_known = *name == "VFX_IMP_THING";
        let shell = if ["VFX_DUR_SHELL", "VFX_DUR_HOLD"].contains(name) {
            "1401"
        } else {
            "****"
        };
        [
            *name,
            "F",
            if is_known { hall::BLADE } else { "****" },
            shell,
        ]
    });
    let effects: Vec<[&str; 4]> = effects.collect();
    let effects: Vec<&[&str]> = effects.iter().map(<[_; 4]>::as_slice).collect();
    table(
        "visualeffects",
        &["label", "type_fd", "imp_root_m_node", "progfx_duration"],
        &effects,
    )?;

    // Each power is a row of the table, and a constant of the list of what scripts can call.
    let rows: Vec<[&str; 4]> = super::POWERS
        .iter()
        .map(|(name, side)| [*name, *side, "500", "1500"])
        .collect();
    let rows: Vec<&[&str]> = rows.iter().map(<[_; 4]>::as_slice).collect();
    table(
        "spells",
        &["label", "goodevil", "conjtime", "casttime"],
        &rows,
    )?;
    let mut script = NSS.to_owned();
    for (row, (name, _)) in super::POWERS.iter().enumerate() {
        script.push_str(&format!("\nint FORCE_POWER_{name} = {row};"));
    }
    files.insert("nwscript.nss".to_owned(), script.into_bytes());
    // The texture of the shell is plain red.
    files.insert("fx_tex_01.tga".to_owned(), plain_tga(8, [255, 0, 0]));

    let mut saber = Gff::new(FileType(*b"UTI "));
    for (name, value) in [
        ("TemplateResRef", Value::ResRef(ResRef::new("syn_s1"))),
        ("Tag", Value::ExoString("SYN_S1".to_owned())),
        ("BaseItem", Value::Int(0)),
        ("ModelVariation", Value::Byte(1)),
        ("Identified", Value::Byte(1)),
    ] {
        saber.root.push(name, value);
    }
    files.insert("syn_s1.uti".to_owned(), saber.to_bytes()?);
    let mut person = Gff::parse(files.get("syn_c.utc").ok_or("there is no .utc")?)?;
    let mut held = Struct::new(RIGHT_HAND);
    held.push("EquippedRes", Value::ResRef(ResRef::new("syn_s1")));
    person.root.push("Equip_ItemList", Value::List(vec![held]));
    files.insert("syn_c.utc".to_owned(), person.to_bytes()?);

    let mut place = Gff::parse(files.get("syn_area.git").ok_or("there is no .git")?)?;
    let everyone = place.root.fields.iter_mut();
    let mut creatures = everyone.filter(|field| field.label == "Creature List");
    let Some(Value::List(creatures)) = creatures.next().map(|field| &mut field.value) else {
        return Err("nobody is there".into());
    };
    for (name, value) in [
        ("XPosition", 3.2),
        ("YPosition", 0.9),
        ("ZPosition", 0.0),
        ("XOrientation", -1.0),
        ("YOrientation", 0.0),
    ] {
        creatures[0].fields.retain(|field| field.label != name);
        creatures[0].push(name, Value::Float(value));
    }
    files.insert("syn_area.git".to_owned(), place.to_bytes()?);
    Content::dressed(files, "1")
}

/// A hilt with a blade that grows out of it.
fn saber() -> SyntheticModel {
    let name = "syn_saber_001";
    let mut model = SyntheticModel::new(name);
    let part = |name: &str, kind: SynKind| SynNode {
        kind,
        ..SynNode::dummy(name, Some(0))
    };
    let hilt = hall::cuboid([0.0, 0.0, 0.0], [0.05, 0.05, 0.25], "metal");
    model.add(part("hilt", SynKind::TriMesh(hilt)));
    model.add(part("blade", SynKind::Saber(blade())));
    model.animations = [("powerup", 0.01, 1.0), ("powerdown", 1.0, 0.01)]
        .into_iter()
        .map(|(clip, from, to)| SynAnimation {
            name: clip.to_owned(),
            length: 0.4,
            transition: 0.0,
            root: name.to_owned(),
            events: Vec::new(),
            nodes: vec![
                (name.to_owned(), None, vec![]),
                (
                    "blade".to_owned(),
                    Some(0),
                    vec![SynController {
                        type_id: SCALE,
                        column_count: 1,
                        times: vec![0.0, 0.4],
                        values: vec![from, to],
                    }],
                ),
            ],
        })
        .collect();
    model
}

/// The points of a flat blade, as a model file keeps them: two halves, each of rows of four points.
fn blade() -> SynMesh {
    let mut points = vec![([0.0; 3], [0.0; 2]); SABER_VERTICES];
    let rows = SABER_VERTICES / 2 / 4;
    for place in 0..SABER_VERTICES {
        let side = if place / 4 < rows { 1.0 } else { -1.0 };
        let up = (place / 4 % rows) as f32 / (rows - 1) as f32;
        let out = (place % 4) as f32 / 3.0 * side;
        points[source_index(place)] = ([out * 0.05, 0.0, 0.12 + up], [0.5 + out / 2.0, up]);
    }
    let (positions, uv): (Vec<_>, Vec<_>) = points.into_iter().unzip();
    SynMesh {
        normals: Some(vec![[0.0, 1.0, 0.0]; positions.len()]),
        positions,
        uv1: Some(uv),
        bitmap: "blade".to_owned(),
        render: true,
        ..SynMesh::default()
    }
}

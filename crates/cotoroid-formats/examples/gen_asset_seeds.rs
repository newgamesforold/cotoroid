// SPDX-License-Identifier: GPL-3.0-or-later

//! Generate fuzz seed corpora for the `mdl`, `tpc` and `tga` fuzz targets.
//!
//! ```text
//! cargo run -p cotoroid-formats --example gen_asset_seeds -- <fuzz-corpus-root>
//! ```
//!
//! Writes `<root>/mdl/`, `<root>/tpc/` and `<root>/tga/`: a few valid
//! synthetic files, plus deterministic single-byte mutations and truncations
//! of them. For `mdl` the file layout is the one the target expects: two
//! bytes (little endian) with the MDL length, the MDL, then the MDX.
//!
//! Everything is built from code. No game content is read.

use std::fs;
use std::path::{Path, PathBuf};

use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SynSkin, SyntheticModel,
};

fn tri() -> SynMesh {
    SynMesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        faces: vec![[0, 1, 2]],
        bitmap: "tex".into(),
        lightmap: "lm".into(),
        render: true,
    }
}

fn model(k2: bool) -> SyntheticModel {
    let mut m = SyntheticModel::new("seed");
    m.k2 = k2;
    m.supermodel = Some("super".into());
    let kinds = [
        SynKind::TriMesh(tri()),
        SynKind::Skin(
            tri(),
            SynSkin {
                weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
                indices: vec![[0.0; 4]; 3],
                bone_map: vec![-1.0, -1.0, 0.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0],
                rotations: vec![[1.0, 0.0, 0.0, 0.0]; 9],
                translations: vec![[0.0; 3]; 9],
            },
        ),
        SynKind::Dangly(tri(), vec![0.0, 0.5, 1.0]),
        SynKind::Aabb(tri(), vec![0, 0]),
        SynKind::Light,
        SynKind::Emitter,
        SynKind::Reference("other".into()),
        SynKind::Saber(tri()),
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let mut n = SynNode::dummy(&format!("n{i}"), Some(0));
        n.kind = kind;
        n.controllers = vec![SynController {
            type_id: 8,
            column_count: 3,
            times: vec![0.0, 1.0],
            values: vec![0.0, 0.0, 0.0, 1.0, 2.0, 3.0],
        }];
        m.add(n);
    }
    m.animations.push(SynAnimation {
        name: "anim".into(),
        length: 2.0,
        transition: 0.25,
        root: "seed".into(),
        events: vec![(0.5, "event".into())],
        nodes: vec![(
            "n0".into(),
            None,
            vec![SynController {
                type_id: 20,
                column_count: 2,
                times: vec![0.0],
                values: vec![f32::from_bits(0x7FDF_F3FF)],
            }],
        )],
    });
    m
}

fn tga(rle: bool) -> Vec<u8> {
    let mut f = vec![0, 0, if rle { 10 } else { 2 }, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    f.extend_from_slice(&[2, 0, 2, 0, 32, 0x20]);
    if rle {
        f.extend_from_slice(&[0x81, 1, 2, 3, 255, 0x81, 4, 5, 6, 128]);
    } else {
        for p in 0..4_u8 {
            f.extend_from_slice(&[p, p, p, 255]);
        }
    }
    f
}

fn tpc(data_size: u32, w: u16, h: u16, encoding: u8, mips: u8, pixels: usize) -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&data_size.to_le_bytes());
    f[4..8].copy_from_slice(&1.0_f32.to_le_bytes());
    f[8..10].copy_from_slice(&w.to_le_bytes());
    f[10..12].copy_from_slice(&h.to_le_bytes());
    f[12] = encoding;
    f[13] = mips;
    f.extend((0..pixels).map(|i| (i * 37) as u8));
    f.extend_from_slice(b"proceduretype cycle\nnumx 2\n");
    f
}

fn write_with_mutations(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<usize> {
    fs::create_dir_all(dir)?;
    let mut n = 0;
    fs::write(dir.join(name), bytes)?;
    n += 1;
    // Deterministic mutations: every 7th byte set to 0xFF, then truncations.
    for (k, at) in (0..bytes.len()).step_by(7).enumerate().take(48) {
        let mut m = bytes.to_vec();
        m[at] = 0xFF;
        fs::write(dir.join(format!("{name}.flip{k}")), &m)?;
        n += 1;
    }
    for (k, cut) in [1_usize, 4, 12, 40, 100, 207, 209, 400]
        .into_iter()
        .enumerate()
    {
        if cut < bytes.len() {
            fs::write(
                dir.join(format!("{name}.cut{k}")),
                &bytes[..bytes.len() - cut],
            )?;
            n += 1;
        }
    }
    Ok(n)
}

fn main() -> std::io::Result<()> {
    let root: PathBuf = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: gen_asset_seeds <fuzz-corpus-root>");
    let mut total = 0;
    for (name, k2) in [("k1", false), ("k2", true)] {
        let (mdl, mdx) = model(k2).build();
        let mut input = u16::try_from(mdl.len())
            .expect("small model")
            .to_le_bytes()
            .to_vec();
        input.extend_from_slice(&mdl);
        input.extend_from_slice(&mdx);
        total += write_with_mutations(&root.join("mdl"), &format!("model-{name}"), &input)?;
    }
    let tpcs: [(&str, Vec<u8>); 5] = [
        ("rgb", tpc(0, 4, 4, 2, 3, 48 + 12 + 3)),
        ("rgba", tpc(0, 2, 2, 4, 2, 16 + 4)),
        ("grey", tpc(0, 4, 2, 1, 1, 8)),
        ("dxt1", tpc(8, 4, 4, 2, 1, 8)),
        ("cube-dxt5", tpc(16, 4, 24, 4, 1, 16 * 6)),
    ];
    for (name, bytes) in tpcs {
        total += write_with_mutations(&root.join("tpc"), name, &bytes)?;
    }
    total += write_with_mutations(&root.join("tga"), "raw", &tga(false))?;
    total += write_with_mutations(&root.join("tga"), "rle", &tga(true))?;
    println!("wrote {total} seed files under {}", root.display());
    Ok(())
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `inspect mdl|tpc|tga <file>`: shape and counts of models and textures.
//!
//! Output is counts, type names and sizes. Node, texture and animation names
//! are never printed unless `--animations` is given for a model (animation
//! names, lengths and event counts, game-derived: redirect to `private/logs/`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::Args;
use cotoroid_formats::mdl::{Mdl, ModelTiming};
use cotoroid_formats::tga::Tga;
use cotoroid_formats::tpc::{Tpc, TpcInfo};

/// Arguments of `inspect mdl`.
#[derive(Debug, Args)]
pub struct InspectModel {
    /// The MDL file.
    pub file: PathBuf,
    /// The MDX file (default: the MDL path with the extension `mdx`; none is
    /// fine for a model without meshes).
    #[arg(long)]
    pub mdx: Option<PathBuf>,
    /// Also list the animations: name, length, transition time, event count.
    #[arg(long)]
    pub animations: bool,
}

/// Arguments of `inspect tpc` and `inspect tga`.
#[derive(Debug, Args)]
pub struct InspectTexture {
    /// The texture file.
    pub file: PathBuf,
}

fn read(path: &Path) -> anyhow::Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Runs `inspect mdl`.
///
/// # Errors
///
/// Unreadable or unparseable files.
pub fn run_mdl(args: &InspectModel) -> anyhow::Result<String> {
    let mdl_bytes = read(&args.file)?;
    let mdx_path = args.mdx.clone().unwrap_or_else(|| {
        let default = args.file.with_extension("mdx");
        let parent = args
            .file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let Some(stem) = args.file.file_stem().and_then(|s| s.to_str())
            && let Some(found) = cotoroid_resources::find_path_ci(parent, &format!("{stem}.mdx"))
        {
            return found;
        }
        default
    });
    let mdx_bytes = if mdx_path.is_file() {
        read(&mdx_path)?
    } else {
        Vec::new()
    };
    let mdl = Mdl::parse(&mdl_bytes, &mdx_bytes)
        .with_context(|| format!("cannot parse {} as a model", args.file.display()))?;
    let mut out = mdl_shape(&mdl, !mdx_bytes.is_empty());
    if args.animations {
        out.push_str(&animation_list(&mdl.timing()));
    }
    Ok(out)
}

/// Runs `inspect tpc`.
///
/// # Errors
///
/// Unreadable or unparseable files.
pub fn run_tpc(args: &InspectTexture) -> anyhow::Result<String> {
    let bytes = read(&args.file)?;
    let tpc = Tpc::parse(&bytes)
        .with_context(|| format!("cannot parse {} as TPC", args.file.display()))?;
    Ok(tpc_shape(&tpc.info()))
}

/// Runs `inspect tga`.
///
/// # Errors
///
/// Unreadable or unparseable files.
pub fn run_tga(args: &InspectTexture) -> anyhow::Result<String> {
    let bytes = read(&args.file)?;
    let tga = Tga::parse(&bytes)
        .with_context(|| format!("cannot parse {} as TGA", args.file.display()))?;
    Ok(tga_shape(&tga))
}

/// Shape of a model: counts only.
#[must_use]
pub fn mdl_shape(m: &Mdl, mdx_present: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "format: mdl");
    let _ = writeln!(out, "engine: {}", m.header.engine.label());
    let _ = writeln!(
        out,
        "mdx: {}",
        if mdx_present { "present" } else { "absent" }
    );
    let _ = writeln!(out, "classification: {}", m.header.classification);
    let _ = writeln!(
        out,
        "supermodel: {}",
        if m.header.supermodel.is_some() {
            "named"
        } else {
            "none"
        }
    );
    let _ = writeln!(out, "nodes: {}", m.nodes.len());
    let mut types: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut vertices, mut faces, mut controllers) = (0_usize, 0_usize, 0_usize);
    let mut controller_ids: BTreeMap<u32, usize> = BTreeMap::new();
    for n in &m.nodes {
        *types.entry(n.node_type().label()).or_default() += 1;
        controllers += n.controllers.len();
        for c in &n.controllers {
            *controller_ids.entry(c.type_id).or_default() += 1;
        }
        if let Some(mesh) = &n.mesh {
            vertices += usize::from(mesh.vertex_count);
            faces += mesh.faces.len();
        }
    }
    for (t, n) in &types {
        let _ = writeln!(out, "node.{t}: {n}");
    }
    let _ = writeln!(out, "vertices: {vertices}");
    let _ = writeln!(out, "faces: {faces}");
    let _ = writeln!(out, "controllers: {controllers}");
    for (id, n) in &controller_ids {
        let _ = writeln!(out, "controller.{id}: {n}");
    }
    let events: usize = m.animations.iter().map(|a| a.events.len()).sum();
    let anim_nodes: usize = m.animations.iter().map(|a| a.nodes.len()).sum();
    let _ = writeln!(out, "animations: {}", m.animations.len());
    let _ = writeln!(out, "animation_nodes: {anim_nodes}");
    let _ = writeln!(out, "animation_events: {events}");
    let longest = m
        .animations
        .iter()
        .map(|a| a.length)
        .fold(0.0_f32, f32::max);
    let _ = writeln!(out, "longest_animation_s: {longest:.3}");
    let _ = writeln!(out, "warnings: {}", m.warnings.len());
    out
}

/// One line per animation: name, length, transition time, event count.
#[must_use]
pub fn animation_list(t: &ModelTiming) -> String {
    let mut out = String::new();
    for a in &t.animations {
        let _ = writeln!(
            out,
            "animation {} length={:.3}s transition={:.3}s events={}",
            a.name,
            a.length_s,
            a.transition_s,
            a.events.len()
        );
    }
    out
}

/// Shape of a TPC.
#[must_use]
pub fn tpc_shape(i: &TpcInfo) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "format: tpc");
    let _ = writeln!(out, "pixel_format: {}", i.format);
    let _ = writeln!(out, "width: {}", i.width);
    let _ = writeln!(out, "height: {}", i.height);
    let _ = writeln!(out, "layers: {}", i.layer_count);
    let _ = writeln!(out, "mips: {} (header {})", i.mip_count, i.header_mip_count);
    let _ = writeln!(out, "data_size: {}", i.data_size);
    let _ = writeln!(out, "data_size_matches: {}", i.data_size_matches);
    let _ = writeln!(out, "alpha_test: {}", i.alpha_test);
    let _ = writeln!(out, "pixel_bytes: {}", i.pixel_bytes);
    let _ = writeln!(out, "txi: {}", if i.has_txi { "yes" } else { "no" });
    let _ = writeln!(out, "txi_bytes: {}", i.txi_len);
    out
}

/// Shape of a TGA.
#[must_use]
pub fn tga_shape(g: &Tga) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "format: tga");
    let _ = writeln!(out, "width: {}", g.width);
    let _ = writeln!(out, "height: {}", g.height);
    let _ = writeln!(out, "bits_per_pixel: {}", g.source_bits_per_pixel);
    let _ = writeln!(out, "greyscale: {}", g.greyscale);
    let _ = writeln!(out, "rle: {}", g.rle);
    let _ = writeln!(out, "alpha: {}", g.has_alpha);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cotoroid_formats::mdl::synthetic::{SynKind, SynMesh, SynNode, SyntheticModel};

    #[test]
    fn model_shape_counts_and_hides_names() {
        let mut s = SyntheticModel::new("SecretModelName");
        let mut n = SynNode::dummy("SecretNode", Some(0));
        n.kind = SynKind::TriMesh(SynMesh {
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: None,
            uv1: None,
            uv2: None,
            faces: vec![[0, 1, 2]],
            bitmap: "SecretTexture".into(),
            lightmap: String::new(),
            render: true,
        });
        s.add(n);
        let (mdl, mdx) = s.build();
        let m = Mdl::parse(&mdl, &mdx).unwrap();
        let text = mdl_shape(&m, true);
        assert!(text.contains("nodes: 2"));
        assert!(text.contains("node.trimesh: 1"));
        assert!(text.contains("vertices: 3"));
        assert!(text.contains("faces: 1"));
        assert!(text.contains("engine: k1-pc"));
        assert!(!text.to_ascii_lowercase().contains("secret"));
    }

    #[test]
    fn tga_and_tpc_shapes() {
        // 1x1 24-bit uncompressed TGA.
        let mut f = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0];
        f.extend_from_slice(&[1, 2, 3]);
        let g = Tga::parse(&f).unwrap();
        let text = tga_shape(&g);
        assert!(text.contains("bits_per_pixel: 24"));
        assert!(text.contains("alpha: false"));
        // 2x2 RGB TPC with one mip.
        let mut t = vec![0_u8; 128];
        t[8..10].copy_from_slice(&2_u16.to_le_bytes());
        t[10..12].copy_from_slice(&2_u16.to_le_bytes());
        t[12] = 2;
        t[13] = 1;
        t.extend_from_slice(&[0; 12]);
        let info = Tpc::parse(&t).unwrap().info();
        let text = tpc_shape(&info);
        assert!(text.contains("width: 2"));
        assert!(text.contains("layers: 1"));
    }
}

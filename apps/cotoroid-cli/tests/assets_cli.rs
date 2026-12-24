// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Integration tests: the real `cotoroid-cli` binary on a synthetic install in
//! a temp "lab": `inspect mdl|tpc|tga`, `formats scan --profile` over models
//! and textures, and `assets convert|build`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cotoroid_formats::bif::{Bif, BifResource};
use cotoroid_formats::key::{KeyBifEntry, KeyEntry, KeyFile};
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SyntheticModel,
};
use cotoroid_formats::resref::ResRef16;

const MDL: u16 = 2002;
const MDX: u16 = 3008;
const TGA: u16 = 3;
const TPC: u16 = 3007;

fn model(name: &str, supermodel: Option<&str>) -> (Vec<u8>, Vec<u8>) {
    let mut m = SyntheticModel::new(name);
    m.supermodel = supermodel.map(str::to_owned);
    let mut n = SynNode::dummy("geo", Some(0));
    n.kind = SynKind::TriMesh(SynMesh {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: Some(vec![[0.0, 0.0, 1.0]; 3]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2]],
        bitmap: "wall_a".into(),
        lightmap: String::new(),
        render: true,
    });
    m.add(n);
    m.animations.push(SynAnimation {
        name: "Run".into(),
        length: 1.5,
        transition: 0.25,
        root: name.into(),
        events: vec![(0.5, "Step".into())],
        nodes: vec![(
            "geo".into(),
            None,
            vec![SynController {
                type_id: 8,
                column_count: 3,
                times: vec![0.0, 1.0],
                values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            }],
        )],
    });
    m.build()
}

fn tga() -> Vec<u8> {
    let mut f = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 24, 0x20];
    f.extend_from_slice(&[0, 0, 255, 0, 255, 0]);
    f
}

fn tpc() -> Vec<u8> {
    let mut f = vec![0_u8; 128];
    f[0..4].copy_from_slice(&8_u32.to_le_bytes());
    f[8..10].copy_from_slice(&4_u16.to_le_bytes());
    f[10..12].copy_from_slice(&4_u16.to_le_bytes());
    f[12] = 2;
    f[13] = 1;
    f.extend_from_slice(&[0x00, 0xF8, 0, 0, 0, 0, 0, 0]);
    f
}

struct Lab {
    dir: tempfile::TempDir,
}

impl Lab {
    /// A lab whose k1cp install has a chitin BIF with: model `room` (with a
    /// supermodel `base`), model `base`, TGA `wall_a`, and an unused TPC.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("private/installs/k1cp-reference");
        std::fs::create_dir_all(root.join("data")).unwrap();
        let (room_mdl, room_mdx) = model("room", Some("base"));
        let (base_mdl, base_mdx) = model("base", None);
        let items: [(&str, u16, Vec<u8>); 6] = [
            ("room", MDL, room_mdl),
            ("room", MDX, room_mdx),
            ("base", MDL, base_mdl),
            ("base", MDX, base_mdx),
            ("wall_a", TGA, tga()),
            ("unused", TPC, tpc()),
        ];
        let bif = Bif {
            resources: items
                .iter()
                .map(|(_, t, d)| BifResource {
                    res_type: u32::from(*t),
                    data: d.clone(),
                })
                .collect(),
        };
        let bytes = bif.to_bytes_as(0).unwrap();
        std::fs::write(root.join("data/a.bif"), &bytes).unwrap();
        let key = KeyFile {
            bifs: vec![KeyBifEntry {
                file_size: u32::try_from(bytes.len()).unwrap(),
                name: "data\\a.bif".into(),
                drives: 1,
            }],
            resources: items
                .iter()
                .enumerate()
                .map(|(i, (name, t, _))| KeyEntry {
                    resref: ResRef16::new(name).unwrap(),
                    res_type: *t,
                    resource_id: KeyEntry::make_id(0, u32::try_from(i).unwrap()),
                })
                .collect(),
            ..KeyFile::default()
        };
        std::fs::write(root.join("chitin.key"), key.to_bytes().unwrap()).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
            // Hermetic: run from the temp lab so the checkout's git-ignored config is not found.
            .current_dir(self.path())
            .env_remove("KOTOR_LAB_ROOT")
            .env_remove("KOTOR_GAME_ROOT")
            .env_remove("KOTOR_K1CP_ROOT")
            .env_remove("COTOROID_K2")
            .args(["--lab-root"])
            .arg(self.path())
            .args(["--profile", "k1-patched"])
            .args(args)
            .output()
            .expect("run cotoroid-cli")
    }

    fn assets_dir(&self) -> PathBuf {
        self.path().join("private/caches/k1-patched/assets")
    }

    fn cache_dir(&self) -> PathBuf {
        let latest = std::fs::read_to_string(self.assets_dir().join("LATEST")).unwrap();
        self.assets_dir().join(latest.trim())
    }
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn assets_convert_writes_the_model_its_texture_and_supermodel_and_the_index() {
    let lab = Lab::new();
    let out = lab.cli(&["assets", "convert", "ROOM"]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    let cache = lab.cache_dir();
    assert!(cache.join("models/room.glb").is_file(), "{t}");
    assert!(
        cache.join("models/base.glb").is_file(),
        "the supermodel follows"
    );
    assert!(cache.join("textures/wall_a.dds").is_file());
    assert!(!cache.join("textures/unused.dds").exists());
    assert!(cache.join("index.json").is_file() && cache.join("stamp.json").is_file());
    assert!(t.contains("room.glb"), "prints where the file went: {t}");
    assert!(t.contains("models"), "{t}");

    let index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(cache.join("index.json")).unwrap()).unwrap();
    assert_eq!(index["profile"], "k1-patched");
    assert_eq!(
        index["models"]["room"]["supermodel_chain"],
        serde_json::json!(["base"])
    );
    assert_eq!(index["models"]["room"]["source"]["layer"], "10:chitin");
    assert_eq!(
        index["models"]["room"]["source"]["provider"],
        "chitin:data/a.bif"
    );
    assert_eq!(index["textures"]["wall_a"]["format"], "tga");
    assert_eq!(index["models"]["room"]["report"]["animations_exported"], 1);

    // The GLB is a valid glTF (parsed by the gltf crate in the assets tests;
    // here: the magic and the length field).
    let glb = std::fs::read(cache.join("models/room.glb")).unwrap();
    assert_eq!(&glb[..4], b"glTF");
    assert_eq!(
        u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
        glb.len()
    );
}

#[test]
fn assets_convert_with_no_deps_and_texture_conversion() {
    let lab = Lab::new();
    let out = lab.cli(&["assets", "convert", "room", "--no-deps"]);
    assert!(out.status.success(), "{}", text(&out));
    let cache = lab.cache_dir();
    assert!(cache.join("models/room.glb").is_file());
    assert!(!cache.join("models/base.glb").exists());
    assert!(!cache.join("textures/wall_a.dds").exists());

    let out = lab.cli(&["assets", "convert", "unused", "--type", "tpc"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(cache.join("textures/unused.dds").is_file());

    let out = lab.cli(&["assets", "convert", "nothing_here"]);
    assert!(!out.status.success());
}

#[test]
fn assets_build_all_is_incremental_and_dry_run_writes_nothing() {
    let lab = Lab::new();
    let dry = lab.cli(&["assets", "build", "--all", "--dry-run"]);
    assert!(dry.status.success(), "{}", text(&dry));
    assert!(
        text(&dry).contains("targets: 2 models, 2 textures"),
        "{}",
        text(&dry)
    );
    assert!(!lab.assets_dir().exists(), "a dry run writes nothing");

    let first = lab.cli(&["assets", "build", "--all", "--no-smoke-bake"]);
    let t = text(&first);
    assert!(first.status.success(), "{t}");
    let models = t.lines().find(|l| l.starts_with("models")).unwrap();
    let nums: Vec<&str> = models.split_whitespace().collect();
    // requested converted cached failed missing
    assert_eq!(&nums[1..], ["2", "2", "0", "0", "0"], "{t}");
    assert!(lab.cache_dir().join("textures/unused.dds").is_file());
    assert!(
        t.contains("texture storage:"),
        "the storage counts print: {t}"
    );

    let second = lab.cli(&["assets", "build", "--all", "--no-smoke-bake"]);
    let t = text(&second);
    let models = t.lines().find(|l| l.starts_with("models")).unwrap();
    let nums: Vec<&str> = models.split_whitespace().collect();
    assert_eq!(
        &nums[1..],
        ["2", "0", "2", "0", "0"],
        "second run is all cached: {t}"
    );

    let none = lab.cli(&["assets", "build"]);
    assert!(!none.status.success());
    assert!(text(&none).contains("--module"));
}

#[test]
fn formats_scan_profile_counts_models_and_textures() {
    let lab = Lab::new();
    let out = lab.cli(&["formats", "scan"]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    let row = |ext: &str| -> Vec<String> {
        t.lines()
            .find(|l| l.split_whitespace().next() == Some(ext))
            .unwrap_or_else(|| panic!("no {ext} row in\n{t}"))
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(&row("mdl")[1..4], ["2", "2", "0"], "{t}");
    assert_eq!(&row("mdx")[1..4], ["2", "2", "0"], "{t}");
    assert_eq!(&row("tga")[1..4], ["1", "1", "0"]);
    assert_eq!(&row("tpc")[1..4], ["1", "1", "0"]);
    assert!(t.contains("asset structure"), "{t}");
    assert!(t.contains("    trimesh: 2"), "{t}");
    assert!(t.contains("sum animations: 2"), "{t}");
    assert!(t.contains("tpc.format"), "{t}");
}

#[test]
fn inspect_commands_print_shape_not_names() {
    let dir = tempfile::tempdir().unwrap();
    let (mdl, mdx) = model("secretmodel", None);
    let mdl_path = dir.path().join("x.mdl");
    std::fs::write(&mdl_path, &mdl).unwrap();
    std::fs::write(dir.path().join("x.mdx"), &mdx).unwrap();
    std::fs::write(dir.path().join("t.tga"), tga()).unwrap();
    std::fs::write(dir.path().join("t.tpc"), tpc()).unwrap();
    let run = |args: &[&str], file: &Path| {
        Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
            .arg("inspect")
            .args(args)
            .arg(file)
            .output()
            .unwrap()
    };

    let out = run(&["mdl"], &mdl_path);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("nodes: 2"), "{t}");
    assert!(t.contains("node.trimesh: 1"));
    assert!(t.contains("vertices: 3"));
    assert!(t.contains("animations: 1"));
    assert!(t.contains("animation_events: 1"));
    assert!(t.contains("mdx: present"));
    assert!(!t.contains("secretmodel") && !t.contains("run") && !t.contains("wall_a"));

    let out = Command::new(env!("CARGO_BIN_EXE_cotoroid-cli"))
        .args(["inspect", "mdl", "--animations"])
        .arg(&mdl_path)
        .output()
        .unwrap();
    let t = text(&out);
    assert!(
        t.contains("animation run length=1.500s transition=0.250s events=1"),
        "{t}"
    );

    let t = text(&run(&["tga"], &dir.path().join("t.tga")));
    assert!(
        t.contains("bits_per_pixel: 24") && t.contains("width: 2"),
        "{t}"
    );
    let t = text(&run(&["tpc"], &dir.path().join("t.tpc")));
    assert!(
        t.contains("pixel_format: dxt1") && t.contains("layers: 1"),
        "{t}"
    );

    let bad = run(&["mdl"], &dir.path().join("t.tga"));
    assert!(!bad.status.success());
}

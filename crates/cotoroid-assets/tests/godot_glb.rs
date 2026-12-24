// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Godot smoke test: a real (headless) Godot loads a converted **synthetic**
//! `.glb` with `GLTFDocument` and the node and mesh counts must match what the
//! converter reported.
//!
//! Godot is found via `GODOT_BIN`, else by scanning `tools/godot/` under the
//! lab (`KOTOR_LAB_ROOT`, else the `lab_root` of the checkout's own
//! `config/local.paths.toml`), else on `PATH`. When it cannot be found the test
//! prints `SKIPPED: Godot not found` and passes (missing tools never break
//! `cargo test`). The whole-module test also needs a `config/local.paths.toml`
//! naming the `k1-patched` (or `k1-vanilla`) install, else it prints
//! `SKIPPED:` too. The script is written to the temporary directory, so
//! nothing is added to the Godot project.
//!
//! The whole-module test (`end_m01aa_converted_models_import_in_godot_with_animations`)
//! converts and imports a stable sample of each supermodel and head group in
//! Godot (about 15s). Set `COTOROID_GLB_FULL=1` to convert the whole module and
//! import every creature and head model (about 90s); do that when the converter
//! or animation code changes.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use cotoroid_assets::model::{ModelOptions, convert_model};
use cotoroid_formats::mdl::Mdl;
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SynSkin, SyntheticModel,
};

/// Models imported per (supermodel, head) group unless `COTOROID_GLB_FULL=1`.
/// In `end_m01aa` the ~100 creature and head models fall into 6 groups, and one
/// per group already covers every animation count; three leaves margin.
const SAMPLE_PER_GROUP: usize = 3;

/// Whether a creature or head model is tested, counting it against its group
/// `(supermodel, is_head)`; false for other models and once the group is full.
fn take_in_sample(
    per_group: &mut std::collections::BTreeMap<(String, bool), usize>,
    resref: &str,
    supermodel: Option<&str>,
    cap: usize,
) -> bool {
    if resref.starts_with("s_") {
        return false;
    }
    let is_creature = supermodel.is_some_and(|s| {
        s.starts_with("s_male") || s.starts_with("s_female") || s.starts_with("s_droid")
    });
    let is_head = resref.starts_with("pmh")
        || resref.starts_with("pfh")
        || resref.starts_with("nmh")
        || resref.starts_with("nfh")
        || resref.ends_with('h');
    if !is_creature && !is_head {
        return false;
    }
    let group = per_group
        .entry((supermodel.unwrap_or_default().to_owned(), is_head))
        .or_default();
    if *group >= cap {
        return false;
    }
    *group += 1;
    true
}

const SCRIPT: &str = r#"extends SceneTree

func _count(node: Node, counts: Dictionary) -> void:
	counts["nodes"] += 1
	if node is MeshInstance3D and node.mesh != null:
		counts["meshes"] += 1
		counts["surfaces"] += node.mesh.get_surface_count()
	if node is Skeleton3D:
		counts["skeletons"] += 1
	if node is AnimationPlayer:
		counts["animations"] += node.get_animation_list().size()
	for child in node.get_children():
		_count(child, counts)

func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var start_us := Time.get_ticks_usec()
	var err := doc.append_from_file(args[0], state)
	if err != OK:
		print("glb_smoke: load failed %d" % err)
		quit(2)
		return
	var root := doc.generate_scene(state)
	var elapsed_us := Time.get_ticks_usec() - start_us
	if root == null:
		print("glb_smoke: no scene")
		quit(3)
		return
	var counts := {"nodes": 0, "meshes": 0, "surfaces": 0, "skeletons": 0, "animations": 0}
	_count(root, counts)
	print("glb_smoke: nodes=%d meshes=%d surfaces=%d skeletons=%d animations=%d gltf_nodes=%d gltf_meshes=%d time_us=%d" % [
		counts["nodes"], counts["meshes"], counts["surfaces"], counts["skeletons"],
		counts["animations"], state.get_nodes().size(), state.get_meshes().size(), elapsed_us])
	root.free()
	quit(0)
"#;

fn synthetic_model() -> SyntheticModel {
    let mesh = |bitmap: &str| SynMesh {
        positions: vec![
            [1.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, 0.0, 3.0],
            [1.0, 2.0, 3.0],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [1, 3, 2]],
        bitmap: bitmap.into(),
        lightmap: String::new(),
        render: true,
    };
    let mut m = SyntheticModel::new("smoke");
    let mut wall = SynNode::dummy("wall", Some(0));
    wall.position = [0.5, 0.0, 1.0];
    wall.kind = SynKind::TriMesh(mesh("wall_a"));
    m.add(wall);
    let mut bone = SynNode::dummy("bone", Some(0));
    bone.position = [0.0, 1.0, 0.0];
    m.add(bone);
    let mut skinned = SynNode::dummy("skinned", Some(0));
    skinned.kind = SynKind::Skin(
        mesh("wall_a"),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0; 4]; 4],
            bone_map: vec![-1.0, -1.0, 0.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            translations: vec![[0.0; 3]; 4],
        },
    );
    m.add(skinned);
    // The skin's only bone is node 2 ("bone" is index 2 in preorder: 0 root,
    // 1 wall, 2 bone, 3 skinned), as the bone map above says.
    m.animations.push(SynAnimation {
        name: "slide".into(),
        length: 1.0,
        transition: 0.0,
        root: "smoke".into(),
        events: vec![],
        nodes: vec![
            ("smoke".into(), None, vec![]),
            (
                "bone".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                }],
            ),
        ],
    });
    m
}

#[test]
fn godot_loads_a_converted_synthetic_glb() {
    let Some(godot) = common::find_godot() else {
        println!("SKIPPED: Godot not found");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("models")).unwrap();
    std::fs::create_dir_all(dir.path().join("textures")).unwrap();

    let (mdl, mdx) = synthetic_model().build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    assert_eq!(out.report.skins_exported, 1);
    let glb_path = dir.path().join("models").join("smoke.glb");
    std::fs::write(&glb_path, &out.glb).unwrap();
    // The texture the material points at, as a 2x2 PNG.
    let rgba: Vec<u8> = (0..4).flat_map(|i| [i * 60, 100, 200, 255]).collect();
    let dds = cotoroid_assets::fixture::rgba8_dds(2, 2, &rgba).unwrap();
    std::fs::write(dir.path().join("textures").join("wall_a.dds"), dds).unwrap();
    // Godot crashes when a script that imports a glTF runs without a project,
    // so the temporary directory is made into a minimal one.
    std::fs::write(
        dir.path().join("project.godot"),
        "config_version=5

[application]
config/name=\"glb_smoke\"
",
    )
    .unwrap();
    std::fs::write(dir.path().join("glb_smoke.gd"), SCRIPT).unwrap();

    let output = common::run_godot(|| {
        common::godot_command(&godot, dir.path())
            .args(["--headless", "--path"])
            .arg(dir.path())
            .args(["--script", "res://glb_smoke.gd", "--"])
            .arg(&glb_path)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    });
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout
        .lines()
        .find(|l| l.starts_with("glb_smoke:"))
        .unwrap_or_else(|| {
            panic!(
                "no glb_smoke line; status {:?}\nstdout:\n{stdout}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )
        });
    println!("{line}");
    let value = |key: &str| -> usize {
        line.split_whitespace()
            .find_map(|w| w.strip_prefix(&format!("{key}=")))
            .unwrap_or_else(|| panic!("{key} missing in `{line}`"))
            .parse()
            .unwrap()
    };
    assert!(output.status.success(), "{line}");
    // The converter wrote 4 nodes and 2 meshes; Godot's importer keeps the
    // glTF node and mesh counts in its state and may add a Skeleton3D and an
    // AnimationPlayer to the scene.
    assert_eq!(value("gltf_nodes"), out.report.nodes);
    assert_eq!(value("gltf_meshes"), out.report.meshes);
    assert_eq!(value("meshes"), out.report.meshes);
    assert_eq!(value("surfaces"), out.report.meshes);
    assert!(value("skeletons") >= 1);
    assert_eq!(value("animations"), 1);
}

/// Prints what `frontends/godot/scripts/emitters.gd` made of a converted
/// model's emitters.
/// Runs `command` with its output in files under `dir`, killing it after `limit`.
fn output_within(command: &mut Command, dir: &Path, limit: Duration) -> Output {
    let out_path = dir.join("godot.out");
    let err_path = dir.join("godot.err");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&out_path).unwrap())
        .stderr(std::fs::File::create(&err_path).unwrap())
        .spawn()
        .unwrap();
    const POLL: Duration = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if waited > limit {
            child.kill().ok();
            child.wait().ok();
            panic!(
                "Godot did not finish within {limit:?}\nstderr:\n{}",
                std::fs::read_to_string(&err_path).unwrap_or_default()
            );
        }
        std::thread::sleep(POLL);
        waited += POLL;
    };
    Output {
        status,
        stdout: std::fs::read(&out_path).unwrap(),
        stderr: std::fs::read(&err_path).unwrap(),
    }
}

const EMITTER_SCRIPT: &str = r#"extends SceneTree

const EMITTERS := preload("res://emitters.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

func _initialize() -> void:
	# These checks read the original particles; the modern views have their own smoke.
	MODERN_FX.tier = MODERN_FX.OFF
	var path: String = OS.get_cmdline_user_args()[0]
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	if doc.append_from_file(path, state) != OK:
		print("emitter_smoke: load failed")
		quit(2)
		return
	var root := doc.generate_scene(state)
	var stats: Dictionary = EMITTERS.apply(root, path)
	print("emitter_smoke: emitters=%d drawn=%d skipped=%d" % [stats["emitters"], stats["drawn"], stats["skipped"]])
	for p in root.find_children("*", "CPUParticles3D", true, false):
		var mat: StandardMaterial3D = p.mesh.material
		var tex: Texture2D = mat.albedo_texture
		print("emitter_particles: parent=%s amount=%d lifetime=%.3f extents=%.3f,%.3f,%.3f spread=%.3f vel=%.3f..%.3f quad=%.3f size_curve=%.3f,%.3f,%.3f alpha_mid=%.3f frames=%dx%d anim_speed=%.4f tex=%dx%d blend=%d" % [
			p.get_parent().name, p.amount, p.lifetime,
			p.emission_box_extents.x, p.emission_box_extents.y, p.emission_box_extents.z,
			p.spread, p.initial_velocity_min, p.initial_velocity_max, p.mesh.size.x,
			p.scale_amount_curve.sample(0.0), p.scale_amount_curve.sample(0.5), p.scale_amount_curve.sample(1.0),
			p.color_ramp.sample(0.5).a, mat.particles_anim_h_frames, mat.particles_anim_v_frames,
			p.anim_speed_min, tex.get_width() if tex else 0, tex.get_height() if tex else 0, mat.blend_mode])
	root.free()
	quit(0)
"#;

fn emitter_controllers() -> Vec<SynController> {
    let one = |type_id: u32, values: Vec<f32>| SynController {
        type_id,
        column_count: u8::try_from(values.len()).unwrap(),
        times: vec![0.0],
        values,
    };
    vec![
        one(88, vec![4.0]),             // birthrate
        one(120, vec![2.5]),            // lifeexp
        one(172, vec![100.0]),          // xsize (cm)
        one(176, vec![50.0]),           // ysize (cm)
        one(160, vec![1.0]),            // spread (rad)
        one(168, vec![1.0]),            // velocity
        one(140, vec![0.5]),            // randvel
        one(144, vec![1.0]),            // sizestart
        one(232, vec![2.0]),            // sizemid
        one(148, vec![4.0]),            // sizeend
        one(392, vec![1.0, 0.5, 0.25]), // colorstart
        one(84, vec![0.0]),             // alphastart
        one(216, vec![0.5]),            // alphamid
        one(80, vec![0.0]),             // alphaend
        one(112, vec![0.0]),            // framestart
        one(108, vec![3.0]),            // frameend
    ]
}

#[test]
fn godot_draws_a_converted_fountain_emitter_with_its_particle_texture() {
    let Some(godot) = common::find_godot() else {
        println!("SKIPPED: Godot not found");
        return;
    };
    let script_src = common::crate_dir().join("../../frontends/godot/scripts/emitters.gd");
    let emitters_gd = std::fs::read_to_string(&script_src).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("models")).unwrap();
    std::fs::create_dir_all(dir.path().join("textures")).unwrap();

    let mut m = SyntheticModel::new("fx");
    for name in ["smoke", "boom", "bare"] {
        let mut e = SynNode::dummy(name, Some(0));
        e.kind = SynKind::Emitter;
        e.controllers = emitter_controllers();
        m.add(e);
    }
    let (mdl, mdx) = m.build();
    let mut parsed = Mdl::parse(&mdl, &mdx).unwrap();
    // The synthetic emitter is a fountain with a chunk; make "smoke" a plain
    // fountain, "boom" an explosion and "bare" texture-less.
    for (i, (update, texture)) in [
        ("fountain", "fx_smoke"),
        ("explosion", "fx_smoke"),
        ("fountain", "null"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = parsed.nodes[i + 1].emitter.as_mut().unwrap();
        e.update = update.to_owned();
        e.texture = texture.to_owned();
        e.chunk_name = String::new();
    }
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    assert_eq!(out.report.emitters, 3);
    let glb_path = dir.path().join("models").join("fx.glb");
    std::fs::write(&glb_path, &out.glb).unwrap();
    let rgba: Vec<u8> = (0..16).flat_map(|i| [200, 200, 200, i * 15]).collect();
    let dds = cotoroid_assets::fixture::rgba8_dds(4, 4, &rgba).unwrap();
    std::fs::write(dir.path().join("textures").join("fx_smoke.dds"), dds).unwrap();
    std::fs::write(
        dir.path().join("project.godot"),
        "config_version=5

[application]
config/name=\"emitter_smoke\"

[shader_globals]

cot_fx_time={
\"type\": \"float\",
\"value\": 0.0
}
",
    )
    .unwrap();
    std::fs::write(dir.path().join("emitters.gd"), emitters_gd).unwrap();
    std::fs::write(dir.path().join("emitter_smoke.gd"), EMITTER_SCRIPT).unwrap();
    // What emitters.gd loads by its project path.
    let frontend = common::crate_dir().join("../../frontends/godot");
    for folder in ["scripts", "shaders"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    for file in [
        "scripts/modern_fx.gd",
        "scripts/fx_particles.gd",
        "scripts/fx_smoke_maps.gd",
        "scripts/cache_textures.gd",
        "scripts/clip_share.gd",
        "scripts/emitter_flags.gd",
        "scripts/fx_clock.gd",
        "scripts/fx_clock_driver.gd",
        "scripts/settings_graphics.gd",
        "scripts/fx_particles_watch.gd",
        "scripts/fx_particles_chunks.gd",
        "scripts/fx_burst.gd",
        "scripts/fx_ribbon.gd",
        "scripts/fx_lightning.gd",
        "scripts/fx_blast.gd",
        "scripts/explosion_fx.gd",
        "scripts/fx_combat.gd",
        "shaders/fx_time.gdshaderinc",
        "shaders/fx_particle.gdshader",
        "shaders/fx_particle_fog.gdshader",
        "shaders/fx_particle_sprite.gdshader",
        "shaders/fx_lightning.gdshader",
        "shaders/fx_explosion_shard.gdshader",
        "shaders/fx_explosion_spark.gdshader",
        "shaders/fx_explosion_volume.gdshader",
        "shaders/fx_explosion_glare.gdshader",
        "shaders/fx_explosion_dust.gdshader",
        "shaders/fx_combat_shockwave.gdshader",
        "shaders/fx_combat_bolt_core.gdshader",
        "shaders/fx_combat_bolt_glow.gdshader",
        "shaders/fx_combat_flash.gdshader",
        "shaders/fx_combat_spark.gdshader",
    ] {
        std::fs::copy(frontend.join(file), dir.path().join(file)).unwrap();
    }

    let mut command = common::godot_command(&godot, dir.path());
    command
        .args(["--headless", "--path"])
        .arg(dir.path())
        .args(["--script", "res://emitter_smoke.gd", "--"])
        .arg(&glb_path)
        .current_dir(dir.path());
    // Godot waits forever when a script given to --script fails to load.
    let output =
        common::run_godot(|| output_within(&mut command, dir.path(), Duration::from_secs(120)));
    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("{stdout}");
    assert!(
        output.status.success(),
        "status {:?}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout
            .lines()
            .any(|l| l == "emitter_smoke: emitters=3 drawn=2 skipped=1"),
        "the textured fountain and explosion are drawn, the bare one is not"
    );
    let particles: Vec<&str> = stdout
        .lines()
        .filter(|l| l.starts_with("emitter_particles:"))
        .collect();
    assert_eq!(particles.len(), 2, "{particles:?}");
    // The explosion fires its birth rate once, when a detonate event comes.
    assert!(
        particles
            .iter()
            .any(|l| l.contains("parent=boom amount=4 ")),
        "{particles:?}"
    );
    let line = particles
        .iter()
        .find(|l| l.contains("parent=smoke "))
        .expect("the fountain");
    for expected in [
        "parent=smoke",
        "amount=10",                 // birthrate 4 x lifeexp 2.5
        "lifetime=2.500",            // lifeexp
        "extents=0.500,0.000,0.250", // half of xsize, ysize in metres on glTF x, z
        "spread=28.648",             // half the spread angle, in degrees
        "vel=1.000..1.500",          // velocity + random(0, randvel)
        "quad=4.000",                // the largest size; the curve scales it
        "size_curve=0.250,0.500,1.000",
        "alpha_mid=0.500",
        "frames=2x3",        // the synthetic grid
        "anim_speed=0.6667", // frames 0..3 of 6 over the life
        "tex=4x4",           // the cached PNG was found by texture_uri
        "blend=1",           // the synthetic emitter blends `lighten`: additive
    ] {
        assert!(
            line.split_whitespace().any(|w| w == expected),
            "`{expected}` missing in `{line}`"
        );
    }
}

#[test]
fn end_m01aa_converted_models_import_in_godot_with_animations() {
    let Some(godot) = common::find_godot() else {
        println!("SKIPPED: Godot not found");
        return;
    };
    let install_dir = [
        cotoroid_resources::ProfileId::K1Patched,
        cotoroid_resources::ProfileId::K1Vanilla,
    ]
    .into_iter()
    .filter_map(|id| cotoroid_resources::developer_install(&common::crate_dir(), id))
    .find(|d| cotoroid_resources::find_path_ci(d, "chitin.key").is_some_and(|p| p.is_file()));

    let Some(install_root) = install_dir else {
        println!("SKIPPED: a config/local.paths.toml naming the install is needed");
        return;
    };

    let profile = cotoroid_resources::ContentProfile {
        id: cotoroid_resources::ProfileId::K1Patched,
        install_root,
        language: "en".into(),
        k1cp_version: None,
        k1cp_hotfix: None,
        mod_set: None,
    };

    let (mut manager, _) = cotoroid_resources::ResourceManager::open_profile(
        &profile,
        cotoroid_resources::StackOptions::default(),
    )
    .unwrap();
    let end_m01aa = cotoroid_resources::ResRef::new("end_m01aa").unwrap();
    if manager.set_module_by_name(Some(&end_m01aa)).is_err() {
        println!("SKIPPED: end_m01aa module not found in install");
        return;
    }
    let targets = cotoroid_assets::convert::module_targets(&manager, &end_m01aa).unwrap();

    let dir = tempfile::tempdir().unwrap();

    let mut conv = cotoroid_assets::convert::Converter::open(
        &manager,
        &profile,
        dir.path(),
        None,
        cotoroid_resources::TextureQuality::High,
    )
    .unwrap();

    // A sample is enough to cover every supermodel and head class; the full set
    // is `COTOROID_GLB_FULL=1`. It is chosen from the MDL headers, before the
    // conversion, so the models that are not tested are never converted.
    let full = std::env::var_os("COTOROID_GLB_FULL").is_some_and(|v| v == "1");
    let models = if full {
        targets.models.clone()
    } else {
        let mut per_group = std::collections::BTreeMap::new();
        let mut sample = std::collections::BTreeSet::new();
        for name in &targets.models {
            let Ok(resref) = cotoroid_resources::ResRef::new(name) else {
                continue;
            };
            let Ok(Some(mdl)) = manager.resolve(&cotoroid_resources::ResourceKey::new(
                resref,
                cotoroid_resources::ResourceType::Mdl,
            )) else {
                continue;
            };
            let mdx = manager
                .resolve(&cotoroid_resources::ResourceKey::new(
                    resref,
                    cotoroid_resources::ResourceType::Mdx,
                ))
                .ok()
                .flatten()
                .map(|m| m.bytes)
                .unwrap_or_default();
            let Ok(parsed) = Mdl::parse(&mdl.bytes, &mdx) else {
                continue;
            };
            if take_in_sample(
                &mut per_group,
                name,
                parsed.header.supermodel.as_deref(),
                SAMPLE_PER_GROUP,
            ) {
                sample.insert(name.clone());
            }
        }
        sample
    };

    let req = cotoroid_assets::convert::BuildRequest {
        models,
        textures: std::collections::BTreeSet::new(),
        dependencies: true,
        stunt_variants: std::collections::BTreeSet::new(),
    };

    let summary = conv.build(&req).unwrap();
    assert!(
        summary.models.converted > 0,
        "must convert end_m01aa models"
    );

    // Measure total converted model cache size
    let mut total_cache_bytes = 0_u64;
    for entry in conv.index().models.values() {
        total_cache_bytes += entry.bytes;
    }
    println!(
        "end_m01aa: {} models converted, total model cache size: {} bytes ({:.2} MB)",
        conv.index().models.len(),
        total_cache_bytes,
        total_cache_bytes as f64 / (1024.0 * 1024.0),
    );

    // Verify creature and head models in end_m01aa have animations in Godot's AnimationPlayer
    let cap = if full { usize::MAX } else { SAMPLE_PER_GROUP };
    let mut per_group = std::collections::BTreeMap::new();
    let mut tested = Vec::new();
    for (resref, entry) in &conv.index().models {
        if take_in_sample(&mut per_group, resref, entry.supermodel.as_deref(), cap) {
            let glb_path = conv.layout().abs(&entry.file);
            assert!(glb_path.is_file(), "glb file must exist: {:?}", glb_path);
            tested.push((resref, entry.bytes, glb_path));
        }
    }
    assert!(
        !tested.is_empty(),
        "must test at least one creature or head model in end_m01aa"
    );

    let glbs: Vec<PathBuf> = tested.iter().map(|(_, _, p)| p.clone()).collect();
    let lines = common::godot_import_batch(&godot, dir.path(), &glbs);
    for ((resref, bytes, _), line) in tested.iter().zip(&lines) {
        let field = |key: &str| -> u64 {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(key))
                .unwrap_or_else(|| panic!("failed loading {resref}: {line}"))
                .parse()
                .unwrap()
        };
        let anim_count = field("animations=");
        println!(
            "end_m01aa model {resref}: size={bytes} bytes, import_time={:.2} ms, animations={anim_count}",
            field("time_us=") as f64 / 1000.0,
        );
        assert!(
            anim_count > 0,
            "creature/head model {resref} must have animations in Godot's AnimationPlayer"
        );
    }
}

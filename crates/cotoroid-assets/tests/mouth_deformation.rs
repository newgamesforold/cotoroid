// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! Forced-pose mouth deformation tests: synthetic skinned mouth, synthetic
//! Node3D mouth, and mixed fixture containing both.
//!
//! Godot loads the converted GLB files via the exact runtime import path
//! (`GLTFDocument.append_from_file` -> `generate_scene`) and drives them through
//! the real mouth controller (`mouth_sync.gd`) using the 16 corrected reserved
//! pose clips (`__cotoroid_lip_pose_00` .. `15`), proving that mouth geometry
//! and parts deform numerically under different poses and halfway transitions.
//! Independent synthetic oracles check temporal `(shape + 1) / 16` sampling;
//! the nonlinear position timeline also distinguishes endpoint-pose blending
//! from sampling the talk timeline once at a blended sample time.

mod common;

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(50);

/// WORKAROUND `common::godot_start_crash`: a Godot that died of its own start-up race is started
/// again. Once Godot is fixed this is `run_once` alone.
fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> (Option<i32>, String) {
    let mut start = 1;
    loop {
        let (status, text) = run_once(cmd, timeout);
        if !common::godot_start_crash::start_again(start, status, text.trim().is_empty()) {
            return (status, text);
        }
        start += 1;
    }
}

fn run_once(cmd: &mut Command, timeout: Duration) -> (Option<i32>, String) {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn child process");
    let mut out = child.stdout.take().expect("piped stdout");
    let mut err = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err.read_to_end(&mut buf);
        buf
    });
    let polls = (timeout.as_millis() / POLL.as_millis()).max(1);
    let mut status = None;
    let mut timed_out = true;
    for _ in 0..polls {
        if let Some(s) = child.try_wait().expect("poll child") {
            status = s.code();
            timed_out = false;
            break;
        }
        std::thread::sleep(POLL);
    }
    if timed_out {
        let _ = child.kill();
        let _ = child.wait();
    }
    let mut text = String::from_utf8_lossy(&out_reader.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(
        &err_reader.join().unwrap_or_default(),
    ));
    (status, text)
}

use cotoroid_assets::model::{ModelOptions, convert_model};
use cotoroid_formats::mdl::Mdl;
use cotoroid_formats::mdl::synthetic::{
    SynAnimation, SynController, SynKind, SynMesh, SynNode, SynSkin, SyntheticModel,
};

const GD_TEST_SCRIPT: &str = r#"extends Node

const MOUTH_SYNC := preload("res://scripts/mouth_sync.gd")

class MockWorld extends Node:
	var entity_kind_override := "creature"
	var entity_alive_override := true

	func entity_alive(_idx: int) -> bool:
		return entity_alive_override

	func entity_kind(_idx: int) -> String:
		return entity_kind_override

	func entity_index_for_id(idx: int, _gen: int) -> int:
		return idx

	func prepare_lip(candidates: PackedStringArray) -> Dictionary:
		if candidates.is_empty() or candidates[0] == "missing":
			return {}
		return {
			"resref": candidates[0],
			"length_seconds": 1.0,
			"times": PackedFloat32Array([0.0, 1.0]),
			"shapes": PackedByteArray([0, 15])
		}

	func forget_voices() -> void:
		pass

	func sample_lip(times: PackedFloat32Array, shapes: PackedByteArray, time: float) -> Dictionary:
		if times.is_empty():
			return {"left_shape": 0, "right_shape": 0, "blend": 0.0}
		if time <= times[0]:
			return {"left_shape": shapes[0], "right_shape": shapes[0], "blend": 0.0}
		if time >= times[times.size() - 1]:
			var last := shapes.size() - 1
			return {"left_shape": shapes[last], "right_shape": shapes[last], "blend": 0.0}
		for i in range(times.size() - 1):
			var t0 := times[i]
			var t1 := times[i + 1]
			if time >= t0 and time <= t1:
				var dt := t1 - t0
				var alpha := (time - t0) / dt if dt > 0.0 else 0.0
				return {"left_shape": shapes[i], "right_shape": shapes[i + 1], "blend": alpha}
		return {"left_shape": shapes[0], "right_shape": shapes[0], "blend": 0.0}


class MockAudioFrontend extends Node:
	var playing := true
	var play_time := 0.0
	var paused := false

	func is_voice_playing() -> bool:
		return playing

	func get_voice_playback_time() -> float:
		return play_time

	func is_voice_paused() -> bool:
		return paused


class MockModule extends Node:
	var head_player: AnimationPlayer = null
	var body_player: AnimationPlayer = null

	func get_entity_head_player(_i: int) -> AnimationPlayer:
		return head_player

	func get_entity_body_player(_i: int) -> AnimationPlayer:
		return body_player


var _frames := 0
var _skinned_path := ""
var _node3d_path := ""
var _mixed_path := ""


func _ready() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() < 3:
		printerr("mouth_deformation: expected 3 GLB paths (skinned, node3d, mixed)")
		get_tree().quit(1)
		return

	_skinned_path = args[0]
	_node3d_path = args[1]
	_mixed_path = args[2]


func _process(_delta: float) -> void:
	_frames += 1
	if _frames == 1:
		var mock_world := MockWorld.new()
		add_child(mock_world)
		var mock_audio := MockAudioFrontend.new()
		add_child(mock_audio)
		var mock_mod := MockModule.new()
		add_child(mock_mod)

		var mouth_sync: Node = MOUTH_SYNC.new()
		add_child(mouth_sync)
		mouth_sync.setup(mock_world, mock_audio, mock_mod)

		_test_skinned_mouth(_skinned_path, mouth_sync, mock_world, mock_audio, mock_mod)
		_test_node3d_mouth(_node3d_path, mouth_sync, mock_world, mock_audio, mock_mod)
		_test_mixed_mouth(_mixed_path, mouth_sync, mock_world, mock_audio, mock_mod)

		print("mouth_deformation: ALL BACKEND DEFORMATION TESTS PASSED")
		get_tree().quit(0)
	elif _frames > 2:
		printerr("mouth_test: aborted before completion (possible assertion failure)")
		get_tree().quit(1)


# Helper to compute a bone's world transform by traversing the Skeleton3D hierarchy
func _get_bone_world_pose(skel: Skeleton3D, target_bone: int) -> Transform3D:
	var curr := target_bone
	var chain := []
	while curr >= 0:
		chain.append(curr)
		curr = skel.get_bone_parent(curr)
	chain.reverse()
	var xform := Transform3D.IDENTITY
	for b in chain:
		xform = xform * skel.get_bone_pose(b)
	return xform

# Helper to compute a skinned vertex's deformed position
func _calc_deformed_vert(skel: Skeleton3D, skin: Skin, verts: PackedVector3Array, bones: PackedInt32Array, weights: PackedFloat32Array, v_idx: int) -> Vector3:
	var v0 := verts[v_idx]
	var v_def := Vector3.ZERO
	for i in range(4):
		var b := bones[v_idx * 4 + i]
		var w := weights[v_idx * 4 + i]
		if w <= 0.0001:
			continue
		var bone_name := skel.get_bone_name(b)
		var skin_bind_idx := -1
		for s_i in range(skin.get_bind_count()):
			if skin.get_bind_name(s_i) == bone_name or skin.get_bind_bone(s_i) == b:
				skin_bind_idx = s_i
				break
		var ibm := skin.get_bind_pose(skin_bind_idx) if skin_bind_idx >= 0 else Transform3D.IDENTITY
		var bone_xform := _get_bone_world_pose(skel, b)
		v_def += (bone_xform * ibm * v0) * w
	return v_def

# Synthetic fixture rows are keyed at i / 15. The position's row value is
# (0, -0.005 - 0.001*i*i, 0) in KotOR coordinates, hence +Z after conversion.
# Derive the expected temporal bracket without reading the exported clips.
func _expected_pose(shape: int, rotation_axis: Vector3, rest := Vector3.ZERO) -> Transform3D:
	var row := 15.0 * float(shape + 1) / 16.0
	var lo := int(floor(row))
	var hi := mini(lo + 1, 15)
	var fraction := row - lo
	var displacement := lerpf(0.005 + 0.001 * lo * lo, 0.005 + 0.001 * hi * hi, fraction)
	# All authored rotations share an axis: spherical interpolation is linear
	# interpolation of their angles. This is independent of the baked output.
	var angle := lerpf(2.0 * atan(0.02 + 0.01 * lo), 2.0 * atan(0.02 + 0.01 * hi), fraction)
	return Transform3D(Basis(Quaternion(rotation_axis, angle)), rest + Vector3(0, 0, displacement))

func _expected_blend(alpha: float, rotation_axis: Vector3, rest := Vector3.ZERO) -> Transform3D:
	var left := _expected_pose(0, rotation_axis, rest)
	var right := _expected_pose(15, rotation_axis, rest)
	return Transform3D(Basis(left.basis.get_rotation_quaternion().slerp(right.basis.get_rotation_quaternion(), alpha)), left.origin.lerp(right.origin, alpha))

func _assert_pose(actual: Transform3D, expected: Transform3D, label: String) -> void:
	assert(actual.origin.distance_to(expected.origin) < 0.00001, label + " temporal position mismatch")
	var dot := absf(actual.basis.get_rotation_quaternion().dot(expected.basis.get_rotation_quaternion()))
	assert(1.0 - dot < 0.00001, label + " temporal rotation mismatch")

func _test_skinned_mouth(path: String, mouth_sync: Node, mock_world: Node, mock_audio: Node, mock_mod: Node) -> void:
	print("--- Testing Skinned Mouth with Mouth Controller: ", path, " ---")
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	assert(doc.append_from_file(path, state) == OK, "failed to append skinned glb")
	var root_node := doc.generate_scene(state)
	assert(root_node != null, "failed to generate scene")
	add_child(root_node)

	var skel: Skeleton3D = root_node.find_children("*", "Skeleton3D", true, false)[0]
	var ap: AnimationPlayer = root_node.find_children("*", "AnimationPlayer", true, false)[0]
	var mesh_inst: MeshInstance3D = root_node.find_children("*", "MeshInstance3D", true, false)[0]
	var skin: Skin = mesh_inst.skin
	var mesh: Mesh = mesh_inst.mesh
	var arrays := mesh.surface_get_arrays(0)
	var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var bones: PackedInt32Array = arrays[Mesh.ARRAY_BONES]
	var weights: PackedFloat32Array = arrays[Mesh.ARRAY_WEIGHTS]

	# Verify all 16 reserved poses were exported into the GLB
	for s in range(16):
		var clip_name := "__cotoroid_lip_pose_%02d" % s
		assert(ap.has_animation(clip_name), "Missing reserved pose %s in skinned GLB" % clip_name)

	# 1. Test attached head binding
	mock_mod.head_player = ap
	mock_mod.body_player = null
	var lip_data: Dictionary = mock_world.prepare_lip(PackedStringArray(["synth_lip"]))
	var speaker_id := {"index": 0, "generation": 1}
	assert(mouth_sync._bind(0, speaker_id, lip_data) != null, "Failed to bind attached head")

	# 2. Test integrated head fallback binding
	mouth_sync.cut()
	mock_mod.head_player = null
	mock_mod.body_player = ap
	assert(mouth_sync._bind(0, speaker_id, lip_data) != null, "Failed to bind integrated head fallback")
	assert(mouth_sync.is_active(), "MouthSync should be active")
	assert(mouth_sync.session_of(0).recipients[0].skeleton == skel, "MouthSync skeleton mismatch")
	assert(mouth_sync.session_of(0).recipients[0].modifier != null and mouth_sync.session_of(0).recipients[0].modifier.active, "Modifier not active")

	var mod: SkeletonModifier3D = mouth_sync.session_of(0).recipients[0].modifier

	# Start ordinary base animation on AnimationPlayer
	ap.play("idle")

	# Step 1: Mouth phase (frame time) at 0.0 -> Shape 0, sampled at talk time 1/16 (not rest).
	mock_audio.playing = true
	mock_audio.paused = false
	mouth_sync._process(0.0)
	mod._process_modification_with_delta(0.016)
	var v_pose0 := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	var jaw_idx := skel.find_bone("jaw_bone")
	assert(jaw_idx >= 0)
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_pose(0, Vector3.RIGHT), "skinned shape 0")
	assert(v_pose0.distance_to(_expected_pose(0, Vector3.RIGHT) * verts[0]) < 0.00001, "skinned shape 0 deformation mismatch")

	# Step 2: Mouth phase (frame time) at 0.5 -> halfway transition between Shape 0 and Shape 15 (blend 0.5)
	mouth_sync._process(0.5)
	mod._process_modification_with_delta(0.016)
	var v_pose_mid := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_blend(0.5, Vector3.RIGHT), "skinned midpoint")
	assert(v_pose_mid.distance_to(_expected_blend(0.5, Vector3.RIGHT) * verts[0]) < 0.00001, "skinned midpoint deformation mismatch")

	# Step 3: Mouth phase (frame time) at 1.0 -> Shape 15 (sharp jaw displacement)
	mouth_sync._process(0.5)
	mod._process_modification_with_delta(0.016)
	var v_pose15 := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_pose(15, Vector3.RIGHT), "skinned shape 15")
	assert(v_pose15.distance_to(_expected_pose(15, Vector3.RIGHT) * verts[0]) < 0.00001, "skinned shape 15 deformation mismatch")

	var disp_total := v_pose15.distance_to(v_pose0)
	var disp_half := v_pose_mid.distance_to(v_pose0)
	print("  Skinned mouth: Pose 0=", v_pose0, " -> Pose 15=", v_pose15, " disp=", disp_total, " half_disp=", disp_half)
	assert(disp_total > 0.15, "Skinned mouth vertex did not deform significantly under Shape 15")
	assert(abs(disp_half - disp_total * 0.5) < 0.02, "Skinned mouth halfway transition not linear")

	# Step 4: Ensure ordinary animation cannot overwrite the mouth pose
	ap.advance(0.016)
	mod._process_modification_with_delta(0.016)
	var v_after_base := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	assert(v_after_base.distance_to(v_pose15) < 0.001, "Ordinary animation overwrote bone pose")

	mouth_sync.cut()
	remove_child(root_node)
	root_node.free()

func _test_node3d_mouth(path: String, mouth_sync: Node, mock_world: Node, mock_audio: Node, mock_mod: Node) -> void:
	print("--- Testing Node3D Mouth with Mouth Controller: ", path, " ---")
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	assert(doc.append_from_file(path, state) == OK, "failed to append node3d glb")
	var root_node := doc.generate_scene(state)
	assert(root_node != null, "failed to generate scene")
	add_child(root_node)

	var ap: AnimationPlayer = root_node.find_children("*", "AnimationPlayer", true, false)[0]
	var mouth_node: Node3D = root_node.find_child("mouth_part", true, false) as Node3D
	assert(mouth_node != null, "mouth_part node not found")

	for s in range(16):
		var clip_name := "__cotoroid_lip_pose_%02d" % s
		assert(ap.has_animation(clip_name), "Missing reserved pose %s in node3d GLB" % clip_name)

	mock_mod.head_player = ap
	mock_mod.body_player = null
	var lip_data: Dictionary = mock_world.prepare_lip(PackedStringArray(["synth_lip"]))
	var speaker_id := {"index": 0, "generation": 1}
	assert(mouth_sync._bind(0, speaker_id, lip_data) != null, "Failed to bind node3d speaker")
	assert(mouth_sync.is_active(), "MouthSync should be active")
	assert(ap.callback_mode_process == AnimationMixer.ANIMATION_CALLBACK_MODE_PROCESS_MANUAL, "Player should be manual")

	ap.play("idle")

	# Step 1: Mouth phase (frame time) at 0.0 -> Shape 0
	mock_audio.playing = true
	mouth_sync._process(0.0)
	var pos0 := mouth_node.position
	_assert_pose(mouth_node.transform, _expected_pose(0, Vector3.FORWARD), "Node3D shape 0")

	# Step 2: Mouth phase (frame time) at 0.5 -> halfway transition
	mouth_sync._process(0.5)
	var pos_mid := mouth_node.position
	_assert_pose(mouth_node.transform, _expected_blend(0.5, Vector3.FORWARD), "Node3D midpoint")

	# Step 3: Mouth phase (frame time) at 1.0 -> Shape 15
	mouth_sync._process(0.5)
	var pos15 := mouth_node.position
	_assert_pose(mouth_node.transform, _expected_pose(15, Vector3.FORWARD), "Node3D shape 15")

	var disp_total := pos15.distance_to(pos0)
	var disp_half := pos_mid.distance_to(pos0)
	print("  Node3D mouth_part: Pose 0=", pos0, " -> Pose 15=", pos15, " disp=", disp_total, " half_disp=", disp_half)
	assert(disp_total > 0.1, "Node3D mouth_part did not move significantly")
	assert(abs(disp_half - disp_total * 0.5) < 0.02, "Node3D mouth halfway transition not linear")

	# Step 4: Ensure base animation advance doesn't overwrite mouth position
	ap.play("talk")
	mouth_sync._process(0.0)
	assert(mouth_node.position.distance_to(pos15) < 0.001, "Base animation overwrote Node3D mouth position")

	mouth_sync.cut()
	remove_child(root_node)
	root_node.free()

func _test_mixed_mouth(path: String, mouth_sync: Node, mock_world: Node, mock_audio: Node, mock_mod: Node) -> void:
	print("--- Testing Mixed Mouth Fixture with Mouth Controller: ", path, " ---")
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	assert(doc.append_from_file(path, state) == OK, "failed to append mixed glb")
	var root_node := doc.generate_scene(state)
	assert(root_node != null, "failed to generate scene")
	add_child(root_node)

	var skel: Skeleton3D = root_node.find_children("*", "Skeleton3D", true, false)[0]
	var ap: AnimationPlayer = root_node.find_children("*", "AnimationPlayer", true, false)[0]
	var mesh_inst: MeshInstance3D = root_node.find_child("mouth_skin", true, false) as MeshInstance3D
	var teeth_node: Node3D = root_node.find_child("teeth_part", true, false) as Node3D
	assert(mesh_inst != null, "mouth_skin mesh instance not found")
	assert(teeth_node != null, "teeth_part Node3D not found")

	var skin: Skin = mesh_inst.skin
	var mesh: Mesh = mesh_inst.mesh
	var arrays := mesh.surface_get_arrays(0)
	var verts: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var bones: PackedInt32Array = arrays[Mesh.ARRAY_BONES]
	var weights: PackedFloat32Array = arrays[Mesh.ARRAY_WEIGHTS]

	for s in range(16):
		var clip_name := "__cotoroid_lip_pose_%02d" % s
		assert(ap.has_animation(clip_name), "Missing reserved pose %s in mixed GLB" % clip_name)

	mock_mod.head_player = ap
	mock_mod.body_player = null
	var lip_data: Dictionary = mock_world.prepare_lip(PackedStringArray(["synth_lip"]))
	var speaker_id := {"index": 0, "generation": 1}
	assert(mouth_sync._bind(0, speaker_id, lip_data) != null, "Failed to bind mixed speaker")
	assert(mouth_sync.is_active(), "MouthSync should be active")
	assert(mouth_sync.session_of(0).recipients[0].modifier != null and mouth_sync.session_of(0).recipients[0].modifier.active, "Modifier not active")

	var mod: SkeletonModifier3D = mouth_sync.session_of(0).recipients[0].modifier
	ap.play("idle")

	# Step 1: Mouth phase (frame time) at 0.0 -> Shape 0
	mock_audio.playing = true
	mouth_sync._process(0.0)
	mod._process_modification_with_delta(0.016)
	var v_skinned_0 := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	var pos_teeth_0 := teeth_node.position
	var jaw_idx := skel.find_bone("jaw_bone")
	assert(jaw_idx >= 0)
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_pose(0, Vector3.RIGHT), "mixed bone shape 0")
	_assert_pose(teeth_node.transform, _expected_pose(0, Vector3.RIGHT, Vector3(0, 0.05, 0)), "mixed part shape 0")

	# Step 2: Mouth phase (frame time) at 0.5 -> halfway transition
	mouth_sync._process(0.5)
	mod._process_modification_with_delta(0.016)
	var v_skinned_mid := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	var pos_teeth_mid := teeth_node.position
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_blend(0.5, Vector3.RIGHT), "mixed bone midpoint")
	_assert_pose(teeth_node.transform, _expected_blend(0.5, Vector3.RIGHT, Vector3(0, 0.05, 0)), "mixed part midpoint")
	assert(v_skinned_mid.distance_to(_expected_blend(0.5, Vector3.RIGHT) * verts[0]) < 0.00001, "mixed midpoint deformation mismatch")

	# Step 3: Mouth phase (frame time) at 1.0 -> Shape 15
	mouth_sync._process(0.5)
	mod._process_modification_with_delta(0.016)
	var v_skinned_15 := _calc_deformed_vert(skel, skin, verts, bones, weights, 0)
	var pos_teeth_15 := teeth_node.position
	_assert_pose(skel.get_bone_pose(jaw_idx), _expected_pose(15, Vector3.RIGHT), "mixed bone shape 15")
	_assert_pose(teeth_node.transform, _expected_pose(15, Vector3.RIGHT, Vector3(0, 0.05, 0)), "mixed part shape 15")

	var skinned_disp := v_skinned_15.distance_to(v_skinned_0)
	var teeth_disp := pos_teeth_15.distance_to(pos_teeth_0)
	var skinned_half_disp := v_skinned_mid.distance_to(v_skinned_0)
	var teeth_half_disp := pos_teeth_mid.distance_to(pos_teeth_0)
	print("  Mixed Skinned Vertex: Pose 0=", v_skinned_0, " -> Pose 15=", v_skinned_15, " disp=", skinned_disp, " half_disp=", skinned_half_disp)
	print("  Mixed Node3D Part:    Pose 0=", pos_teeth_0, " -> Pose 15=", pos_teeth_15, " disp=", teeth_disp, " half_disp=", teeth_half_disp)

	assert(skinned_disp > 0.15, "Mixed skinned mouth did not deform under Shape 15")
	assert(teeth_disp > 0.1, "Mixed Node3D teeth part did not move under Shape 15")
	assert(abs(skinned_half_disp - skinned_disp * 0.5) < 0.02, "Mixed skinned halfway transition not linear")
	assert(abs(teeth_half_disp - teeth_disp * 0.5) < 0.02, "Mixed Node3D halfway transition not linear")

	# Step 4: Test pause/resume
	mock_audio.paused = true
	mouth_sync._process(0.016)
	mod._process_modification_with_delta(0.016)
	assert(teeth_node.position.distance_to(pos_teeth_15) < 0.001, "Mouth advanced while paused")
	mock_audio.paused = false

	# Step 5: natural release: the phase reached D at step 3; the last shape fades over 0.5 s (v0.4.1)
	var session: Object = mouth_sync.session_of(0)
	assert(session.state == MOUTH_SYNC.State.NATURAL, "MouthSync should be in its natural release")
	mouth_sync._process(0.125)
	mod._process_modification_with_delta(0.125)
	var w: float = session.recipients[0].weight
	assert(w < 0.9 and w > 0.1, "Weight should decay")
	mouth_sync._process(0.4)
	assert(not mouth_sync.is_active(), "MouthSync should end after the release")

	mouth_sync.cut()
	remove_child(root_node)
	root_node.free()
"#;

const GD_TEST_SCENE: &str = r#"[gd_scene load_steps=2 format=3]

[ext_resource type="Script" path="res://mouth_test.gd" id="1_test"]

[node name="MouthTest" type="Node"]
script = ExtResource("1_test")
"#;

fn test_mesh(bitmap: &str) -> SynMesh {
    SynMesh {
        positions: vec![
            [-0.05, 0.0, 0.1],
            [0.05, 0.0, 0.1],
            [-0.05, -0.05, 0.1],
            [0.05, -0.05, 0.1],
        ],
        normals: Some(vec![[0.0, 0.0, 1.0]; 4]),
        uv1: Some(vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]),
        uv2: None,
        faces: vec![[0, 1, 2], [1, 3, 2]],
        bitmap: bitmap.into(),
        lightmap: String::new(),
        render: true,
    }
}

/// Synthetic skinned mouth fixture: Skeleton bone driving a skinned mesh.
/// Authors 16 nonlinear talk keys and an idle base animation.
fn build_synthetic_skinned_mouth() -> SyntheticModel {
    let mut m = SyntheticModel::new("skinned_mouth");
    // Node 0 is root
    // Node 1: jaw_bone
    let mut jaw = SynNode::dummy("jaw_bone", Some(0));
    jaw.position = [0.0, 0.0, 0.0];
    m.add(jaw);

    // Node 2: mouth_skin
    let mut skin_node = SynNode::dummy("mouth_skin", Some(0));
    skin_node.kind = SynKind::Skin(
        test_mesh("mouth_mat"),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0, 0.0, 0.0, 0.0]; 4],
            // bone 0 is node 1 (jaw_bone)
            bone_map: vec![-1.0, 0.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]],
            translations: vec![[0.0; 3]],
        },
    );
    m.add(skin_node);

    let mut pos_times = Vec::new();
    let mut pos_values = Vec::new();
    let mut rot_times = Vec::new();
    let mut rot_values = Vec::new();

    for s in 0..16 {
        let t = (s as f32) * (1.0 / 15.0);
        pos_times.push(t);
        let fi = s as f32;
        pos_values.extend_from_slice(&[0.0, -0.005 - 0.001 * fi * fi, 0.0]);

        rot_times.push(t);
        let x = 0.02 + 0.01 * fi;
        let w = 1.0;
        let len = (x * x + w * w).sqrt();
        rot_values.extend_from_slice(&[x / len, 0.0, 0.0, w / len]);
    }

    // Base ordinary animation "idle"
    m.animations.push(SynAnimation {
        name: "idle".into(),
        length: 1.0,
        transition: 0.0,
        root: "skinned_mouth".into(),
        events: vec![],
        nodes: vec![
            ("skinned_mouth".into(), None, vec![]),
            (
                "jaw_bone".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                }],
            ),
        ],
    });

    // Talk position and rotation channels, sampled temporally to bake mouth poses.
    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "skinned_mouth".into(),
        events: vec![],
        nodes: vec![
            ("skinned_mouth".into(), None, vec![]),
            (
                "jaw_bone".into(),
                Some(0),
                vec![
                    SynController {
                        type_id: 8, // CONTROLLER_POSITION
                        column_count: 3,
                        times: pos_times,
                        values: pos_values,
                    },
                    SynController {
                        type_id: 20, // CONTROLLER_ORIENTATION
                        column_count: 4,
                        times: rot_times,
                        values: rot_values,
                    },
                ],
            ),
        ],
    });
    m
}

/// Synthetic Node3D mouth fixture: Unskinned Node3D part.
/// Authors 16 nonlinear talk keys and an idle base animation.
fn build_synthetic_node3d_mouth() -> SyntheticModel {
    let mut m = SyntheticModel::new("node3d_mouth");
    // Node 1: mouth_part
    let mut part = SynNode::dummy("mouth_part", Some(0));
    part.position = [0.0, 0.0, 0.0];
    part.kind = SynKind::TriMesh(test_mesh("mouth_mat"));
    m.add(part);

    let mut pos_times = Vec::new();
    let mut pos_values = Vec::new();
    let mut rot_times = Vec::new();
    let mut rot_values = Vec::new();

    for s in 0..16 {
        let t = (s as f32) * (1.0 / 15.0);
        pos_times.push(t);
        let fi = s as f32;
        pos_values.extend_from_slice(&[0.0, -0.005 - 0.001 * fi * fi, 0.0]);

        rot_times.push(t);
        let y = 0.02 + 0.01 * fi;
        let w = 1.0;
        let len = (y * y + w * w).sqrt();
        rot_values.extend_from_slice(&[0.0, y / len, 0.0, w / len]);
    }

    // Base ordinary animation "idle"
    m.animations.push(SynAnimation {
        name: "idle".into(),
        length: 1.0,
        transition: 0.0,
        root: "node3d_mouth".into(),
        events: vec![],
        nodes: vec![
            ("node3d_mouth".into(), None, vec![]),
            (
                "mouth_part".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                }],
            ),
        ],
    });

    // talk animation keying mouth_part position and rotation
    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "node3d_mouth".into(),
        events: vec![],
        nodes: vec![
            ("node3d_mouth".into(), None, vec![]),
            (
                "mouth_part".into(),
                Some(0),
                vec![
                    SynController {
                        type_id: 8, // CONTROLLER_POSITION
                        column_count: 3,
                        times: pos_times,
                        values: pos_values,
                    },
                    SynController {
                        type_id: 20, // CONTROLLER_ORIENTATION
                        column_count: 4,
                        times: rot_times,
                        values: rot_values,
                    },
                ],
            ),
        ],
    });
    m
}

/// Synthetic mixed fixture: Skinned mouth AND unskinned Node3D teeth part.
/// Authors 16 nonlinear talk keys on both targets and an idle base animation.
fn build_synthetic_mixed_mouth() -> SyntheticModel {
    let mut m = SyntheticModel::new("mixed_mouth");
    // Node 1: jaw_bone
    let mut jaw = SynNode::dummy("jaw_bone", Some(0));
    jaw.position = [0.0, 0.0, 0.0];
    m.add(jaw);

    // Node 2: mouth_skin (skinned to jaw_bone)
    let mut skin_node = SynNode::dummy("mouth_skin", Some(0));
    skin_node.kind = SynKind::Skin(
        test_mesh("mouth_mat"),
        SynSkin {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            indices: vec![[0.0, 0.0, 0.0, 0.0]; 4],
            bone_map: vec![-1.0, 0.0, -1.0, -1.0],
            rotations: vec![[1.0, 0.0, 0.0, 0.0]],
            translations: vec![[0.0; 3]],
        },
    );
    m.add(skin_node);

    // Node 3: teeth_part (Node3D trimesh)
    let mut teeth = SynNode::dummy("teeth_part", Some(0));
    teeth.position = [0.0, 0.0, 0.05];
    teeth.kind = SynKind::TriMesh(test_mesh("teeth_mat"));
    m.add(teeth);

    let mut pos_times = Vec::new();
    let mut jaw_pos_values = Vec::new();
    let mut teeth_pos_values = Vec::new();
    let mut rot_times = Vec::new();
    let mut rot_values = Vec::new();

    for s in 0..16 {
        let t = (s as f32) * (1.0 / 15.0);
        pos_times.push(t);
        let fi = s as f32;
        jaw_pos_values.extend_from_slice(&[0.0, -0.005 - 0.001 * fi * fi, 0.0]);
        teeth_pos_values.extend_from_slice(&[0.0, -0.005 - 0.001 * fi * fi, 0.0]);

        rot_times.push(t);
        let x = 0.02 + 0.01 * fi;
        let w = 1.0;
        let len = (x * x + w * w).sqrt();
        rot_values.extend_from_slice(&[x / len, 0.0, 0.0, w / len]);
    }

    // Base ordinary animation "idle"
    m.animations.push(SynAnimation {
        name: "idle".into(),
        length: 1.0,
        transition: 0.0,
        root: "mixed_mouth".into(),
        events: vec![],
        nodes: vec![
            ("mixed_mouth".into(), None, vec![]),
            (
                "jaw_bone".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                }],
            ),
            (
                "teeth_part".into(),
                Some(0),
                vec![SynController {
                    type_id: 8,
                    column_count: 3,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                }],
            ),
        ],
    });

    // talk animation keying both jaw_bone and teeth_part
    m.animations.push(SynAnimation {
        name: "talk".into(),
        length: 1.0,
        transition: 0.0,
        root: "mixed_mouth".into(),
        events: vec![],
        nodes: vec![
            ("mixed_mouth".into(), None, vec![]),
            (
                "jaw_bone".into(),
                Some(0),
                vec![
                    SynController {
                        type_id: 8,
                        column_count: 3,
                        times: pos_times.clone(),
                        values: jaw_pos_values,
                    },
                    SynController {
                        type_id: 20,
                        column_count: 4,
                        times: rot_times.clone(),
                        values: rot_values.clone(),
                    },
                ],
            ),
            (
                "teeth_part".into(),
                Some(0),
                vec![
                    SynController {
                        type_id: 8,
                        column_count: 3,
                        times: pos_times,
                        values: teeth_pos_values,
                    },
                    SynController {
                        type_id: 20,
                        column_count: 4,
                        times: rot_times,
                        values: rot_values,
                    },
                ],
            ),
        ],
    });
    m
}

fn convert_to_glb(model: &SyntheticModel) -> Vec<u8> {
    let (mdl, mdx) = model.build();
    let parsed = Mdl::parse(&mdl, &mdx).unwrap();
    let out = convert_model(&parsed, &ModelOptions::default()).unwrap();
    out.glb
}

#[test]
fn synthetic_mouth_fixtures_deform_in_godot_runtime_path() {
    let Some(godot) = common::find_godot() else {
        println!("SKIPPED: Godot not found");
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let models_dir = dir.path().join("models");
    let textures_dir = dir.path().join("textures");
    let scripts_dir = dir.path().join("scripts");
    std::fs::create_dir_all(&models_dir).unwrap();
    std::fs::create_dir_all(&textures_dir).unwrap();
    std::fs::create_dir_all(&scripts_dir).unwrap();

    // Copy production mouth_sync.gd into the test Godot project
    let mouth_sync_src = common::crate_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("frontends")
        .join("godot")
        .join("scripts")
        .join("mouth_sync.gd");
    assert!(
        mouth_sync_src.is_file(),
        "mouth_sync.gd not found at {:?}",
        mouth_sync_src
    );
    std::fs::copy(&mouth_sync_src, scripts_dir.join("mouth_sync.gd")).unwrap();

    // 1. Skinned mouth
    let skinned_glb = convert_to_glb(&build_synthetic_skinned_mouth());
    let skinned_path = models_dir.join("skinned_mouth.glb");
    std::fs::write(&skinned_path, skinned_glb).unwrap();

    // 2. Node3D mouth
    let node3d_glb = convert_to_glb(&build_synthetic_node3d_mouth());
    let node3d_path = models_dir.join("node3d_mouth.glb");
    std::fs::write(&node3d_path, node3d_glb).unwrap();

    // 3. Mixed mouth
    let mixed_glb = convert_to_glb(&build_synthetic_mixed_mouth());
    let mixed_path = models_dir.join("mixed_mouth.glb");
    std::fs::write(&mixed_path, mixed_glb).unwrap();

    // Dummy 2x2 textures for materials
    let rgba: Vec<u8> = vec![255; 16];
    let dds = cotoroid_assets::fixture::rgba8_dds(2, 2, &rgba).unwrap();
    std::fs::write(textures_dir.join("mouth_mat.dds"), &dds).unwrap();
    std::fs::write(textures_dir.join("teeth_mat.dds"), &dds).unwrap();

    // Godot project files
    std::fs::write(
        dir.path().join("project.godot"),
        "config_version=5\n\n[application]\nconfig/name=\"mouth_test\"\nrun/main_scene=\"res://mouth_test.tscn\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("mouth_test.gd"), GD_TEST_SCRIPT).unwrap();
    std::fs::write(dir.path().join("mouth_test.tscn"), GD_TEST_SCENE).unwrap();

    let mut cmd = common::godot_command(&godot, dir.path());
    cmd.args(["--headless", "--path"])
        .arg(dir.path())
        .arg("res://mouth_test.tscn")
        .arg("--")
        .arg(&skinned_path)
        .arg(&node3d_path)
        .arg(&mixed_path)
        .current_dir(dir.path());

    let (status, output) = run_with_timeout(&mut cmd, Duration::from_secs(15));
    println!("Godot output:\n{output}");

    assert_eq!(
        status,
        Some(0),
        "Godot mouth deformation test failed: exit status {:?}\noutput:\n{output}",
        status
    );
    assert!(
        !output.contains("SCRIPT ERROR") && !output.contains("Assertion failed"),
        "Godot script error or assertion failed in mouth deformation:\noutput:\n{output}"
    );
    assert!(
        output.contains("mouth_deformation: ALL BACKEND DEFORMATION TESTS PASSED"),
        "Expected pass marker not found in output:\n{output}"
    );
}

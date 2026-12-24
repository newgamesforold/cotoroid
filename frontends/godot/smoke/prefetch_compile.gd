# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed smoke test of a module load's model parse against shader compiles on the main thread
# (scripts/model_prefetch.gd, scripts/shader_warmup.gd). Once a new game on a fresh
# install froze for good under the loading screen: the parse held every worker, each worker waited
# for the main thread to service the rendering server (a mesh made in `generate_scene`), and the
# main thread waited for the workers to compile a shader not yet in the cache (the warm-up's
# `prepare_step`). Needs a real renderer: headless nothing is compiled and nothing waits.
#
# While a model parse and a stunt parse run, as a load starts them, each frame (up to MAX_COMPILES)
# makes a spatial shader no cache can hold (its code is new each frame), puts it on a quad in front
# of the camera and calls the warm-up's step. Passing means the parse ends and the frames go on: a
# deadlock leaves the process asleep, and the test's timeout fails it. Prints PREFETCH_COMPILE_OK.
#
# By default the files are synthetic (textured meshes written to user://, no game content). They
# keep the path working but do NOT reproduce the freeze: their parse never waits on the main thread
# long enough. Real models do: with COTOROID_PREFETCH_GLB_DIR naming a converted cache's
# `models` folder (read only, never copied), the code before the fix froze 3 runs in 3 with every
# worker asleep in the parse, and the fix passed 3 in 3 (12-thread laptop, Intel UHD).
extends Node3D

const MODEL_PREFETCH := preload("res://scripts/model_prefetch.gd")
const SHADER_WARMUP := preload("res://scripts/shader_warmup.gd")

## Files parsed at once: more than any machine's workers, so the parse could take them all.
const FILES := 96
## Grid cells a side of each mesh (two triangles a cell).
const CELLS := 64
## Meshes in each file, each its own node: a mesh is calls into the rendering server, each of
## which waits for the main thread, so the parse spans many frames.
const PARTS := 24
## Frames the parse may take at most (it takes a few dozen); then the smoke fails, not hangs.
const MAX_FRAMES := 3000
## New shaders compiled while the parse runs, at most (about what the warm-up loads; each costs a
## driver compile, which takes a while on an integrated GPU).
const MAX_COMPILES := 24

var _failures := 0
var _shaders := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("prefetch_compile FAIL: %s" % what)


# A glTF with PARTS nodes under a root, each holding its own CELLS x CELLS grid mesh (the same
# data) with its own material: textured, of varied alpha modes, sides and emission, as the game's
# models are (a material is made on the worker, and makes its shader there). The height and the
# texture are offset by `seed` so that no two files are the same.
func _gltf(seed: int) -> Dictionary:
	var nodes: Array = [{"name": "Root%d" % seed, "children": range(1, PARTS + 1)}]
	var meshes: Array = []
	var materials: Array = []
	var alpha := ["OPAQUE", "MASK", "BLEND"]
	for p in PARTS:
		nodes.append({"name": "Part%d" % p, "mesh": p, "translation": [float(p), 0.0, 0.0]})
		meshes.append({"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 2}, "indices": 1, "material": p}]})
		var mat := {
			"name": "Mat%d_%d" % [seed, p],
			"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "baseColorFactor": [1.0, float(p) / PARTS, 0.5, 1.0],
				"metallicFactor": float(p % 2), "roughnessFactor": 0.5},
			"alphaMode": alpha[p % 3],
			"doubleSided": p % 4 < 2,
		}
		if p % 5 == 0:
			mat["emissiveFactor"] = [0.2, 0.1, 0.0]
		materials.append(mat)
	var pos := PackedFloat32Array()
	var uv := PackedFloat32Array()
	var idx := PackedInt32Array()
	var side := CELLS + 1
	for y in side:
		for x in side:
			pos.append_array([float(x) * 0.1, sin(float(x * y + seed)) * 0.05, float(y) * 0.1])
			uv.append_array([float(x) / CELLS, float(y) / CELLS])
	for y in CELLS:
		for x in CELLS:
			var a := y * side + x
			idx.append_array([a, a + side, a + 1, a + 1, a + side, a + side + 1])
	var pos_bytes := pos.to_byte_array()
	var idx_bytes := idx.to_byte_array()
	var uv_bytes := uv.to_byte_array()
	var buf := pos_bytes.duplicate()
	buf.append_array(idx_bytes)
	buf.append_array(uv_bytes)
	var img := Image.create(64, 64, true, Image.FORMAT_RGBA8)
	img.fill(Color(float(seed % 7) / 7.0, 0.5, 0.25, 0.8))
	img.generate_mipmaps()
	var png := img.save_png_to_buffer()
	return {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0]}],
		"nodes": nodes,
		"meshes": meshes,
		"materials": materials,
		"textures": [{"source": 0}],
		"images": [{"uri": "data:image/png;base64," + Marshalls.raw_to_base64(png)}],
		"buffers": [{"byteLength": buf.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(buf)}],
		"bufferViews": [
			{"buffer": 0, "byteOffset": 0, "byteLength": pos_bytes.size()},
			{"buffer": 0, "byteOffset": pos_bytes.size(), "byteLength": idx_bytes.size()},
			{"buffer": 0, "byteOffset": pos_bytes.size() + idx_bytes.size(), "byteLength": uv_bytes.size()},
		],
		"accessors": [
			{"bufferView": 0, "componentType": 5126, "count": side * side, "type": "VEC3",
				"min": [0.0, -0.05, 0.0], "max": [float(CELLS) * 0.1, 0.05, float(CELLS) * 0.1]},
			{"bufferView": 1, "componentType": 5125, "count": idx.size(), "type": "SCALAR"},
			{"bufferView": 2, "componentType": 5126, "count": side * side, "type": "VEC2"},
		],
	}


func _write(i: int) -> String:
	var path := "user://prefetch_compile_%03d.gltf" % i
	var f := FileAccess.open(path, FileAccess.WRITE)
	f.store_string(JSON.stringify(_gltf(i)))
	f.close()
	return ProjectSettings.globalize_path(path)


# A spatial shader with code no earlier frame (and no earlier run) used, on a quad the camera sees:
# the renderer compiles it now, on the worker pool, while this thread waits.
func _compile_new_shader(holder: Node3D) -> void:
	_shaders += 1
	var shader := Shader.new()
	shader.code = "shader_type spatial;\nvoid fragment() { ALBEDO = vec3(%d.0 / 4096.0, %d.0 / 977.0, 0.5); }\n" % [_shaders, Time.get_ticks_usec() % 977]
	var m := ShaderMaterial.new()
	m.shader = shader
	var mi := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(0.02, 0.02)
	mi.mesh = quad
	mi.material_override = m
	mi.position = Vector3(float(_shaders % 16) * 0.03 - 0.24, 0.0, -1.5)
	holder.add_child(mi)


func _run() -> void:
	if DisplayServer.get_name() == "headless":
		printerr("prefetch_compile FAIL: needs a window (a real renderer)")
		get_tree().quit(1)
		return
	var cam := Camera3D.new()
	add_child(cam)
	cam.current = true
	var holder := Node3D.new()
	cam.add_child(holder)
	var paths := PackedStringArray()
	# COTOROID_PREFETCH_GLB_DIR: parse the GLBs of a converted cache instead (a manual run
	# against real models; nothing is read from it unless named).
	var real_dir := OS.get_environment("COTOROID_PREFETCH_GLB_DIR")
	if real_dir != "":
		for f in DirAccess.get_files_at(real_dir):
			if f.ends_with(".glb") and paths.size() < FILES:
				paths.append(real_dir.path_join(f))
	else:
		for i in FILES:
			paths.append(_write(i))
	var half := FILES / 2
	var models := MODEL_PREFETCH.new()
	models.start(paths.slice(0, half))
	var stunts := MODEL_PREFETCH.new()
	stunts.start(paths.slice(half), {}, false, true)
	print("prefetch_compile: %d files, %d processors" % [FILES, OS.get_processor_count()])

	var frames := 0
	while not (models.is_done() and stunts.is_done()) and frames < MAX_FRAMES:
		if _shaders < MAX_COMPILES:
			_compile_new_shader(holder)
		SHADER_WARMUP.prepare_step()
		await get_tree().process_frame
		frames += 1
	_check(frames < MAX_FRAMES, "the parse ended (%d frames)" % frames)
	models.finish()
	stunts.finish()
	print("prefetch_compile: parse done in %d frames, %d shaders compiled meanwhile" % [frames, _shaders])
	# A few frames more draw what was compiled.
	for i in 3:
		_compile_new_shader(holder)
		await get_tree().process_frame
	holder.free()
	var kept: int = MODEL_PREFETCH.CREATURE_MODEL.drop_prefetched()
	_check(kept == half, "every model parsed (%d of %d)" % [kept, half])
	if _failures == 0:
		print("PREFETCH_COMPILE_OK")
		get_tree().quit(0)
	else:
		get_tree().quit(1)

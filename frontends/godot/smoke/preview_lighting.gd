# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless check that the model previews of character creation and the party screen's template
# fallback are drawn like the world's models: through the lighting node's `process_model`
# (modern surface materials, lightmaps, model lights at the effects tier). Synthetic models
# written to user:// in code; no game content.
# * creature_model.gd given a lighting object calls its `process_model` for each model it loads
#   (body and head), and builds the same body with none;
# * CREATURE_MODEL.preview_lighting reuses the scene's lighting node; scratch_lighting (when there is
#   none) builds a real area_lighting.gd node in a world of its own,
#   joined to the Graphics group, and a body built through it comes out;
# * creation_stage.gd makes that node on setup and hands it to its body builder.
# One `preview_lighting: name=pass|FAIL` line per check, `PREVIEW_LIGHTING_SMOKE_OK` when all hold.
#   godot --headless --path frontends/godot res://smoke/preview_lighting.tscn
extends Node

const CREATURE_MODEL := preload("res://scripts/creature_model.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const STAGE := preload("res://scripts/creation_stage.gd")

const DIR := "user://preview_lighting"

var _failed := 0


class FakeWorld:
	extends RefCounted
	var dir := ""

	func model_path(resref: String) -> String:
		var path := "%s/models/%s.glb" % [dir, resref]
		return path if FileAccess.file_exists(path) else ""


# Stands in for area_lighting.gd: counts what `process_model` is asked.
class CountingLighting:
	extends RefCounted
	var calls := 0

	func process_model(_root: Node3D, _extras: Dictionary, _base_dir := "") -> Dictionary:
		calls += 1
		return {"materials": 0, "lights": 0}


func _ready() -> void:
	_run.call_deferred()


func _check(check_name: String, ok: bool) -> void:
	print("preview_lighting: %s=%s" % [check_name, "pass" if ok else "FAIL"])
	if not ok:
		_failed += 1
		printerr("preview_lighting FAIL: %s" % check_name)


func _write_model(resref: String) -> void:
	DirAccess.make_dir_recursive_absolute(DIR + "/models")
	var root := Node3D.new()
	root.name = resref
	var mi := MeshInstance3D.new()
	var mesh := BoxMesh.new()
	mesh.size = Vector3(0.5, 1.2, 0.3)
	mi.mesh = mesh
	var mat := StandardMaterial3D.new()
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(Color(1, 0, 0, 1))
	mat.albedo_texture = ImageTexture.create_from_image(image)
	mi.material_override = mat
	root.add_child(mi)
	var hook := Node3D.new()
	hook.name = "headhook"
	hook.position = Vector3(0, 1.3, 0)
	root.add_child(hook)
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	doc.append_from_scene(root, state)
	doc.write_to_filesystem(state, "%s/models/%s.glb" % [DIR, resref])
	root.free()


func _run() -> void:
	_write_model("plbody")
	_write_model("plhead")
	var world := FakeWorld.new()
	world.dir = ProjectSettings.globalize_path(DIR)

	# --- a fake lighting object is asked to process each model ---
	var counting := CountingLighting.new()
	var cm := CREATURE_MODEL.new()
	cm.setup(world, counting)
	var body: Node3D = cm.build_body("plbody", "", "plhead")
	_check("body_built_with_lighting", body != null)
	_check("process_model_called_for_body_and_head", counting.calls == 2)

	# --- nothing breaks without one ---
	var bare := CREATURE_MODEL.new()
	bare.setup(world)
	_check("body_built_without_lighting", bare.build_body("plbody", "", "plhead") != null)

	# --- the scratch lighting is a real area_lighting.gd node ---
	var lit: Node3D = CREATURE_MODEL.scratch_lighting(self, null)
	_check("scratch_lighting_is_area_lighting", lit != null and lit.get_script() == AREA_LIGHTING)
	_check("scratch_lighting_in_graphics_group", lit.is_in_group(AREA_LIGHTING.GRAPHICS_GROUP))
	_check("scratch_lighting_has_own_world", (lit.get_parent() as SubViewport).own_world_3d)
	var real := CREATURE_MODEL.new()
	real.setup(world, lit)
	var real_body: Node3D = real.build_body("plbody", "", "plhead")
	_check("body_built_through_real_lighting", real_body != null and real_body.find_children("*", "MeshInstance3D", true, false).size() >= 2)

	# --- the creator's stage wires it ---
	var stage: Control = STAGE.new()
	add_child(stage)
	stage.setup(world, "k1", Color.WHITE)
	_check("stage_makes_lighting", stage._lighting != null and stage._lighting.get_script() == AREA_LIGHTING)
	_check("stage_builder_uses_it", stage._builder.lighting == stage._lighting)
	# A preview reuses the lighting already in the scene: a second node would set the global shader
	# values (key light, ambient) the first one set.
	_check("stage_reuses_scene_lighting", stage._lighting == lit)
	var other := Node.new()
	add_child(other)
	_check("preview_lighting_reuses_scene_lighting", CREATURE_MODEL.preview_lighting(other) == lit)
	other.free()

	if _failed == 0:
		print("PREVIEW_LIGHTING_SMOKE_OK")
	get_tree().quit(1 if _failed > 0 else 0)

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of procedural effect numbers (audit C3; scripts/visual_fx.gd, scripts/prog_fx.gd).
# A stub world and module stand in for the core. Checks that
#   - a `shell` number draws the target's body again (a twin beside each visible mesh, a hair
#     larger, in the effect texture) and leaves the originals untouched;
#   - a lasting shell lives until its kept effect is removed, and takes its twins with it;
#   - a flipbook texture plays its frames in place by the effect's own clock, and does not scroll;
#   - a once-only shell ends after its own short time;
#   - a number nothing explains is counted and warned about, never drawn or dropped silently;
#   - a weapon held on a hand hook gets no twin, from a shell or any other body look;
#   - a missing texture or a missing body is counted.
# Prints PROG_FX_OK.
extends Node

const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const BODY_TWINS := preload("res://scripts/body_twins.gd")

var _failures := 0


class StubWorld extends Node:
	var table := {}
	var texture_path := ""

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and index == 1 else -1

	func entity_alive(i: int) -> bool:
		return i == 1

	func interpolated_position(_i: int) -> Vector3:
		return Vector3.ZERO

	func audio_clock_held() -> bool:
		return false

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func entity_size_category(_i: int) -> int:
		return 3

	func visual_effect_phases(effect: int, _size: int) -> Dictionary:
		return table.get(effect, {})

	func visual_effect_beam_model(_effect: int) -> String:
		return ""

	func kept_visuals() -> Array:
		return []

	func effect_texture_flipbook(resref: String) -> Dictionary:
		return {"path": texture_path, "numx": 2, "numy": 4, "fps": 16.0} if resref == "fx_tex_02" else {}

	func effect_texture_path(resref: String) -> String:
		return texture_path if resref == "fx_tex_01" else ""


class StubModule extends Node:
	var nodes := {}

	func get_entity_node(i: int) -> Node3D:
		return nodes.get(i)

	func instance_model(_resref: String) -> Node3D:
		return null


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("prog_fx FAIL: %s" % what)


func _prog(phase: String, number: int, kind: String, texture: String) -> Dictionary:
	return {"phase": phase, "number": number, "kind": kind, "texture": texture}


func _row(prog: Array, lasting: bool) -> Dictionary:
	return {"impact": [], "duration": [], "cessation": [], "lasting": lasting, "size_fallback": false, "prog": prog}


func _look(effect: int, permanent: bool, ticks: int, kept: Variant) -> Dictionary:
	var p := {"effect": effect, "entity": {"index": 1, "generation": 0}, "permanent": permanent, "ticks": ticks}
	if kept != null:
		p["kept"] = kept
	return {"Presentation": {"tick": 1, "change": {"VisualEffectOnObject": p}}}


func _removed(effect: int) -> Dictionary:
	return {"EffectRemoved": {"tick": 2, "target": {"index": 1, "generation": 0}, "effect": effect, "kind": "Visual", "reason": "Removed"}}


func _mesh() -> ArrayMesh:
	var m := ArrayMesh.new()
	m.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, BoxMesh.new().get_mesh_arrays())
	return m


func _twin_list(body: Node) -> Array:
	return body.find_children("*", "MeshInstance3D", true, false).filter(func(n): return n.has_meta("shell_twin"))


func _twins(body: Node) -> int:
	return _twin_list(body).size()


func _ready() -> void:
	var png := "user://prog_fx_smoke.png"
	var image := Image.create_empty(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color(0.2, 0.6, 1.0, 1.0))
	image.save_png(png)
	var world := StubWorld.new()
	world.texture_path = ProjectSettings.globalize_path(png)
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	# A body of three meshes: two visible (one under a child node), one hidden.
	var body := Node3D.new()
	add_child(body)
	var torso := MeshInstance3D.new()
	torso.name = "torso"
	torso.mesh = _mesh()
	body.add_child(torso)
	var arm_root := Node3D.new()
	body.add_child(arm_root)
	var arm := MeshInstance3D.new()
	arm.name = "arm"
	arm.mesh = _mesh()
	arm_root.add_child(arm)
	var hidden := MeshInstance3D.new()
	hidden.name = "holstered"
	hidden.mesh = _mesh()
	hidden.visible = false
	body.add_child(hidden)
	# A weapon held on a hand hook (creature_model.gd attach_to_hook marks it): looks leave it out.
	var hook := Node3D.new()
	hook.name = "rhand"
	arm_root.add_child(hook)
	var weapon := Node3D.new()
	weapon.set_meta(BODY_TWINS.HELD_WEAPON_META, true)
	hook.add_child(weapon)
	var blade := MeshInstance3D.new()
	blade.name = "blade"
	blade.mesh = _mesh()
	weapon.add_child(blade)
	module.nodes[1] = body
	var fx: Node = VISUAL_FX.new()
	add_child(fx)
	fx.world = world
	fx.module = module

	# ---- a lasting shell: twins beside the visible meshes, until the effect is removed ----
	world.table[20] = _row([_prog("duration", 1401, "shell", "fx_tex_01")], true)
	fx.ingest([_look(20, true, 0, 41)])
	_check(fx.counts.prog_shells == 1, "one shell drawn (%d)" % fx.counts.prog_shells)
	_check(_twins(body) == 2, "a twin for each of the two visible meshes, none for the hidden one or the held weapon (%d)" % _twins(body))
	_check(_twin_list(weapon).is_empty(), "the held weapon gets no shell twin")
	var twin: MeshInstance3D = _twin_list(body)[0]
	var torso_twin: MeshInstance3D = null
	for t in _twin_list(body):
		if t.get_parent() == body:
			torso_twin = t
	var mat: StandardMaterial3D = twin.material_override
	_check(mat != null and mat.grow and mat.grow_amount > 0.0, "the twin is a hair larger (grow)")
	_check(mat.albedo_texture != null and mat.blend_mode == BaseMaterial3D.BLEND_MODE_ADD, "in the effect texture, added")
	_check(torso.material_override == null and torso.material_overlay == null, "the original mesh is not touched")
	var before := mat.uv1_offset
	fx.step(0.5)
	_check(mat.uv1_offset != before, "the shell scrolls")
	fx.step(100.0)
	_check(fx.stats().live == 1, "a kept shell lives on")
	torso.visible = false
	fx.step(0.016)
	_check(not torso_twin.visible, "a twin follows its original out of sight")
	torso.visible = true
	fx.ingest([_removed(41)])
	fx.step(0.016)
	_check(fx.stats().live == 0, "the effect's removal ends the shell")
	_check(_twins(body) == 0, "and takes its twins with it (%d left)" % _twins(body))

	# ---- a flipbook texture plays its frames, it does not scroll ----
	world.table[25] = _row([_prog("duration", 1402, "shell", "fx_tex_02")], true)
	fx.ingest([_look(25, true, 0, 42)])
	_check(_twins(body) == 2, "a flipbook shell twins the body too (%d)" % _twins(body))
	var book := _twin_list(body)[0].material_override as ShaderMaterial
	_check(book != null and book.get_shader_parameter("grid") == Vector3(2.0, 4.0, 16.0), "with the texture's grid and rate")
	_check(book != null and book.get_shader_parameter("frames_tex") != null, "and its picture")
	fx.step(0.5)
	_check(book != null and is_equal_approx(float(book.get_shader_parameter("t")), 0.5), "its clock runs")
	fx.step(0.0, true)
	_check(book != null and is_equal_approx(float(book.get_shader_parameter("t")), 0.5), "and stands while the game is held")
	fx.ingest([_removed(42)])
	fx.step(0.016)
	_check(_twins(body) == 0, "and it ends with its effect")

	# ---- the twins every body look shares (status looks, Force aura, afflictions) skip the weapon too ----
	var shared: Array = []
	BODY_TWINS.make(body, StandardMaterial3D.new(), "LookTwin", "status_twin", shared)
	_check(shared.size() == 2, "a body look twins the two visible body meshes, not the held weapon (%d)" % shared.size())
	for pair in shared:
		_check(pair[0] != blade, "no body-look twin of the weapon's blade")
	BODY_TWINS.free_all(shared)

	# ---- a once-only shell ends by itself ----
	hidden.visible = true
	world.table[21] = _row([_prog("impact", 1401, "shell", "fx_tex_01")], false)
	fx.ingest([_look(21, false, 0, null)])
	_check(_twins(body) == 3, "an impact shell is drawn (the holster is out now: %d twins)" % _twins(body))
	fx.step(fx.SHELL_IMPACT_LIFE + 0.2)
	_check(fx.stats().live == 0 and _twins(body) == 0, "and is gone after its short life")

	# ---- a timed shell lives as long as the effect ----
	fx.ingest([_look(20, false, 120, null)])
	fx.step(1.5)
	_check(fx.stats().live == 1, "a 2 s effect still has its shell at 1.5 s")
	fx.step(0.7)
	_check(fx.stats().live == 0, "and not at 2.2 s")

	# ---- numbers nothing explains, beams, missing textures and bodies are counted ----
	world.table[22] = _row([_prog("duration", 1700, "unmapped", ""), _prog("duration", 1800, "unmapped", "")], true)
	fx.ingest([_look(22, true, 0, 50)])
	_check(fx.counts.prog_unmapped == 2 and fx.stats().live == 0, "two unmapped numbers: counted, nothing drawn (%d)" % fx.counts.prog_unmapped)
	world.table[23] = _row([_prog("duration", 610, "beam", "")], true)
	fx.ingest([_look(23, true, 0, 51)])
	_check(fx.counts.prog_beam == 1 and fx.stats().live == 0, "a beam number is the beam path's, counted")
	world.table[24] = _row([_prog("duration", 1405, "shell", "fx_tex_05")], true)
	fx.ingest([_look(24, true, 0, 52)])
	_check(fx.counts.prog_no_texture == 1 and fx.stats().live == 0, "a texture the cache lacks is counted")
	module.nodes.erase(1)
	fx.ingest([_look(20, true, 0, 53)])
	_check(fx.counts.prog_no_body == 1 and fx.stats().live == 0, "a target with no body in the scene is counted")
	module.nodes[1] = body

	# ---- a body that goes away ends the shell ----
	fx.ingest([_look(20, true, 0, 54)])
	_check(fx.stats().live == 1, "a shell on a live body")
	body.get_parent().remove_child(body)
	fx.step(0.016)
	_check(fx.stats().live == 0, "the body leaving the scene ends it")
	body.free()

	if _failures == 0:
		print("PROG_FX_OK: shells follow their effect, unmapped numbers are counted")
		get_tree().quit(0)
	else:
		get_tree().quit(1)

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the effect rehearsal (scripts/effect_rehearsal.gd): every part builds without
# errors at each effects tier with the module's own combat effects, what the parts drew with is
# kept, the pooled flashes and particles and the bolts' lights go back, the models to read ahead come from the
# game's tables, `release` lets everything go, and `run` does nothing headless.
# Prints EFFECT_REHEARSAL_OK.
extends Node

const REHEARSAL := preload("res://scripts/effect_rehearsal.gd")
const COMBAT_FX := preload("res://scripts/combat_fx.gd")
const FX_COMBAT := preload("res://scripts/fx_combat.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")

var _failures := 0


# Four weapons (the first two fire the same bolt, the third one with no model, the last none) and two effects of
# which one is a grenade.
class StubWorld extends Node:
	signal step_events(events_json: String)

	func table_row(_table: String, row: int) -> Dictionary:
		return {"label": "row"} if row < 4 else {}

	func combat_fx(base_item: int, _target_id: int) -> Dictionary:
		if base_item == 3:
			return {"ranged": false, "projectile_model": "", "muzzle_flash_model": ""}
		if base_item == 2:
			return {"ranged": true, "projectile_model": "", "muzzle_flash_model": "flash_b"}
		return {"ranged": true, "projectile_model": "bolt_a", "muzzle_flash_model": "flash_a"}

	func visual_effect_name(effect: int) -> String:
		return {3001: "VFX_IMP_SOMETHING", 3002: "VFX_FNF_GRENADE_FRAGMENTATION"}.get(effect, "")

	func visual_effect_phases(effect: int, _size: int) -> Dictionary:
		return {"impact": [{"model": "blast_%d" % effect, "at": "root"}], "duration": [], "cessation": []}


class StubModule extends Node3D:
	func instance_model(_model: String) -> Node3D:
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.1, 0.1, 0.5)
		mesh.mesh = box
		root.add_child(mesh)
		return root


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("effect_rehearsal FAIL: %s" % what)


func _body() -> Node3D:
	var holder := Node3D.new()
	var mesh := MeshInstance3D.new()
	mesh.mesh = BoxMesh.new()
	holder.add_child(mesh)
	add_child(holder)
	return holder


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	_check(not REHEARSAL.wanted(), "nothing is wanted headless")
	_check(REHEARSAL.bolt_looks(world) == [["bolt_a", "flash_a"], ["", "flash_b"]], "each pair of bolt and flash is listed once")
	_check(Array(REHEARSAL.models(world)) == ["bolt_a", "flash_a", "flash_b", "blast_3002"], "the models are the weapons' and the grenades'")
	var was := MODERN_FX.tier
	for tier in [MODERN_FX.OFF, MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.FULL, MODERN_FX.ULTRA]:
		_tier(tier, world, module)
	MODERN_FX.tier = was
	REHEARSAL.release()
	_check(REHEARSAL._kept.is_empty() and REHEARSAL._decals.is_empty(), "release lets go of everything")
	var before := get_child_count()
	await REHEARSAL.run(self, null, world, [])
	_check(get_child_count() == before and REHEARSAL._kept.is_empty(), "run does nothing headless")
	if _failures == 0:
		print("EFFECT_REHEARSAL_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _tier(tier: int, world: Node, module: Node) -> void:
	MODERN_FX.tier = tier
	REHEARSAL.release()
	var label := "tier %d: " % tier
	var combat: Node = COMBAT_FX.new()
	add_child(combat)
	combat.set_process(false)
	combat.setup(world, module)
	var body := _body()
	var holder := Node3D.new()
	add_child(holder)
	var names := {}
	for part in REHEARSAL.parts(combat, world, [body]):
		names[part[0]] = true
		var had := holder.get_child_count()
		(part[1] as Callable).call(holder)
		REHEARSAL.keep(holder)
		if part[0] != "outline":
			_check(holder.get_child_count() > had, label + "%s puts something in the scene" % part[0])
	_check(PICK_HALO.has_halo(body.get_child(0)), label + "the outline is on a body")
	PICK_HALO.set_halo(body, false)
	_check(names.has("explosion"), label + "explosions are rehearsed")
	_check(names.has("class_burst") == (tier >= MODERN_FX.LOW), label + "the small effects are rehearsed with the modern effects")
	# Every material and particle program in the scene is kept, by itself or by one of the same shader.
	var programs := 0
	for node in holder.find_children("*", "GeometryInstance3D", true, false):
		if node is GPUParticles3D:
			programs += 1
			_check(REHEARSAL._kept.has(node.process_material), label + "the particle program of %s is kept" % node.name)
		var m: Material = (node as GeometryInstance3D).material_override
		if m != null:
			_check(REHEARSAL._kept.has(m) or (m is ShaderMaterial and REHEARSAL._kept.has(m.shader)), label + "the material of %s is kept" % node.name)
	_check(programs > 0, label + "particles are rehearsed (%d)" % programs)
	combat.rehearsed(holder)
	var stats: Dictionary = combat._fxc.stats()
	_check(stats.flashes == stats.flashes_free and stats.sparks == stats.sparks_free, label + "flashes and sparks went back to their pools")
	_check(stats.bolt_lights == 0, label + "no bolt light is left")
	_check(combat.stats().live == 0 and combat.stats().fx_models == 0, label + "the fights' own lists are untouched")
	holder.free()
	combat.free()
	body.free()

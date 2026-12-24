# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the row looks of the telekinesis and barrier families (ADR-0062 V4): a script visual
# (VFX_IMP_FORCE_PUSH, _WAVE, _WHIRLWIND, VFX_FNF_FORCE_WAVE, VFX_DUR_FORCE_WHIRLWIND, VFX_PRO_FORCE_AURA,
# _SHIELD, _ARMOR) with no live cast behind it is drawn with its power's look, target only: no gather, no
# caster, replaced in visual_fx (designed_replaced). A kept barrier holds until its effect is removed. A
# visual whose cause has a live cast makes no extra look. Stub world and module; synthetic names, no content.
# Prints FX_ROWS_TELEKINESIS_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FOLLOWERS := preload("res://smoke/fx_followers.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")

const DT := 1.0 / 60.0
const SPELLS := {10: "FORCE_POWER_FORCE_PUSH", 11: "FORCE_POWER_FORCE_WAVE", 12: "FORCE_POWER_FORCE_WHIRLWIND",
	13: "FORCE_POWER_FORCE_AURA", 14: "FORCE_POWER_FORCE_SHIELD", 15: "FORCE_POWER_FORCE_ARMOR"}
const VFX_NAMES := {31: "VFX_IMP_FORCE_PUSH", 32: "VFX_IMP_FORCE_WAVE", 33: "VFX_FNF_FORCE_WAVE", 34: "VFX_IMP_FORCE_WHIRLWIND",
	35: "VFX_DUR_FORCE_WHIRLWIND", 36: "VFX_PRO_FORCE_AURA", 37: "VFX_PRO_FORCE_SHIELD", 38: "VFX_PRO_FORCE_ARMOR"}

var _failures := 0
var _orphans := {}   # followers already reported
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0)}

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return false

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(SPELLS.get(spell, ""))

	func spell_of_constant(name: String) -> int:
		for k in SPELLS:
			if SPELLS[k] == name:
				return k
		return -1

	func spell_side(_spell: int) -> String:
		return "universal"

	func visual_effect_name(effect: int) -> String:
		return str(VFX_NAMES.get(effect, ""))

	func visual_effect_phases(_effect: int, _size: int) -> Dictionary:
		return {}

	func effect_texture_path(_resref: String) -> String:
		return ""

	func visual_effect_model(_effect: int) -> String:
		return "stub_model"

	func kept_visuals() -> Array:
		return []

	func status_looks() -> Array:
		return []


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)

	func instance_model(_resref: String) -> Node3D:
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		mesh.mesh = BoxMesh.new()
		root.add_child(mesh)
		return root


var world: StubWorld
var module: StubModule
var power: Node
var vfx: Node


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_rows_telekinesis FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		vfx.step(DT, false)
		power.step(DT, false)
		for line in FOLLOWERS.orphans(power):
			if not _orphans.has(line):
				_orphans[line] = true
				_check(false, line)


func _look_of(id: String) -> Node:
	for n in power.get_children():
		if n.get("look_id") == id:
			return n
	return null


func _on(effect: int, entity: int, extra := {}) -> void:
	var p := {"effect": effect, "entity": _id(entity), "ticks": 0, "permanent": false}
	p.merge(extra, true)
	vfx.ingest([{"Presentation": {"change": {"VisualEffectOnObject": p}}}])


func _at(effect: int, x_mm: int) -> void:
	vfx.ingest([{"Presentation": {"change": {"VisualEffectAtLocation": {"effect": effect,
		"position": {"x_mm": x_mm, "y_mm": 0, "z_mm": 0}, "ticks": 0, "permanent": false}}}}])


func _removed(effect: int, entity: int) -> void:
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(entity), "effect": effect, "kind": "ArmorClassIncrease", "reason": "Removed"}}])


func _designed(id: String) -> int:
	return int(power.stats().designed.get(id, 0))


func _replaced() -> int:
	return int(vfx.stats().get("designed_replaced", 0))


## Runs until no look lives (or `max_f` frames); true when it ended.
func _ends(max_f := 400) -> bool:
	for f in max_f:
		if power.live_looks() == 0:
			return true
		_frames(1)
	return power.live_looks() == 0


func _row(effect: int, entity: int, id: String, what: String, extra := {}) -> Node:
	var d0 := _designed(id)
	var r0 := _replaced()
	var rl0 := int(power.stats().row_looks)
	_on(effect, entity, extra)
	var look := _look_of(id)
	_check(look != null, "%s: makes the %s look" % [what, id])
	_check(_designed(id) == d0 + 1 and int(power.stats().row_looks) == rl0 + 1, "%s: counted as a row look" % what)
	_check(_replaced() == r0 + 1, "%s: the content's visual is replaced" % what)
	if look != null:
		_check(look.target_only() and not look.from_beam(), "%s: target only" % what)
		_check(look.get("gather") == null, "%s: nothing gathers at a caster's hands" % what)
		_check(int(look.cast.caster) == entity and int(look.cast.target) == entity, "%s: no caster apart from the creature" % what)
	return look


func _ready() -> void:
	_run.call_deferred()


func _run() -> void:
	world = StubWorld.new()
	add_child(world)
	module = StubModule.new()
	add_child(module)
	for i in world.positions:
		var holder := Node3D.new()
		holder.name = "Holder%d" % i
		module.add_child(holder)
		holder.position = world.positions[i]
		var am := ArrayMesh.new()
		am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, BoxMesh.new().get_mesh_arrays())
		var mi := MeshInstance3D.new()
		mi.mesh = am
		holder.add_child(mi)
		module.holders[i] = holder
	var cam := Camera3D.new()
	add_child(cam)
	cam.position = Vector3(0, 2, 8)
	cam.current = true
	vfx = VISUAL_FX.new()
	add_child(vfx)
	vfx.set_process(false)
	vfx.setup(world, module)
	power = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	vfx.designed = power
	power.player = 1

	REGISTRY.reload()
	_check(int(REGISTRY.stats().conflicts) == 0, "no family conflicts (%s)" % REGISTRY.stats())
	var want := {"VFX_IMP_FORCE_PUSH": "push", "VFX_IMP_FORCE_WAVE": "wave", "VFX_FNF_FORCE_WAVE": "wave", "VFX_IMP_FORCE_WHIRLWIND": "whirlwind",
		"VFX_DUR_FORCE_WHIRLWIND": "whirlwind", "VFX_PRO_FORCE_AURA": "aura", "VFX_PRO_FORCE_SHIELD": "shield", "VFX_PRO_FORCE_ARMOR": "armour"}
	for n in want:
		_check(str(REGISTRY.row_look_of(n).get("look", "")) == want[n], "%s is a row of %s" % [n, want[n]])

	# Tier 0: nothing is drawn or replaced.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var r0 := _replaced()
	_on(31, 2)
	_frames(10)
	_check(power.live_looks() == 0 and int(power.stats().row_looks) == 0 and _replaced() == r0, "tier 0: nothing happens")

	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1

	# Push, wave and a one-shot whirlwind on a creature.
	var look := _row(31, 2, "push", "push")
	_frames(2)
	_check(_ends(), "push ends")
	look = _row(32, 2, "wave", "wave on a creature")
	_check(_ends(), "wave on a creature ends")
	look = _row(34, 2, "whirlwind", "whirlwind impact")
	_check(_ends(), "whirlwind impact ends")

	# The ring of a wave at a place, and on a creature.
	var d0 := _designed("wave")
	var r1 := _replaced()
	_at(33, 3000)
	look = _look_of("wave")
	_check(look != null and _designed("wave") == d0 + 1 and _replaced() == r1 + 1, "a wave at a place makes a wave and replaces the visual")
	if look != null:
		_check(look.target_only() and int(look.cast.caster) == -1 and look.cast.location is Vector3, "the place wave has no caster, only a place")
		_frames(3)
		_check(look.part_count() > 0, "the place wave builds its ring")
	_check(_ends(), "the place wave ends")
	look = _row(33, 2, "wave", "wave (fnf) on a creature")
	_check(_ends(), "wave (fnf) on a creature ends")

	# A kept whirlwind and kept barriers hold until their effect leaves.
	var kept := 700
	for row in [[35, "whirlwind"], [36, "aura"], [37, "shield"], [38, "armour"]]:
		kept += 1
		look = _row(int(row[0]), 1, str(row[1]), "kept %s" % row[1], {"kept": kept, "permanent": true})
		_frames(150)
		_check(look != null and is_instance_valid(look) and power.live_looks() == 1, "kept %s still holds after 2.5 s" % row[1])
		if row[1] != "whirlwind" and look != null and is_instance_valid(look):
			var h: Variant = look.holders.get(1)
			_check(h is Dictionary and h.shell != null, "kept %s holds a shell on the creature" % row[1])
		_removed(kept, 1)
		_check(_ends(600), "kept %s ends with its effect" % row[1])

	# A visual whose cause has a live cast makes no extra row look.
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": 10, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 18, "end_tick": _tick + 48}}])
	_frames(4)
	var rl0 := int(power.stats().row_looks)
	var r2 := _replaced()
	_on(31, 2, {"spell": 10, "creator": _id(1)})
	_check(int(power.stats().row_looks) == rl0, "a visual with a live cast behind it makes no row look")
	_check(_replaced() == r2 + 1, "that visual is the cast's and replaced")
	_check(_ends(), "the cast ends")

	if _failures == 0:
		print("FX_ROWS_TELEKINESIS_OK")
	else:
		print("FX_ROWS_TELEKINESIS_FAILED %d" % _failures)
	get_tree().quit(0 if _failures == 0 else 1)

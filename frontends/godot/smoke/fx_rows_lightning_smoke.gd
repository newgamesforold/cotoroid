# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the row looks of the lightning and hold families (ADR-0062 V4;
# scripts/fx_redesign/families/lightning.gd, holds.gd): a script visual or beam with no cast behind it
# is drawn with the family's power look, target only (no hand parts) or from the beam's source, and
# the content visual is replaced. A visual whose cause has a live cast makes no extra look. Tier 0 draws
# nothing. Prints FX_ROWS_LIGHTNING_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")

const DT := 1.0 / 60.0
const NAMES := {1: "FORCE_POWER_SHOCK", 2: "FORCE_POWER_LIGHTNING", 3: "FORCE_POWER_FORCE_STORM", 12: "FORCE_POWER_HOLD"}
const VFX := {101: "VFX_PRO_LIGHTNING_L", 102: "VFX_PRO_LIGHTNING_S", 103: "VFX_DUR_HOLD", 111: "VFX_BEAM_LIGHTNING_DARK_L",
	112: "VFX_BEAM_LIGHTNING_DARK_S", 113: "VFX_BEAM_SHOCK", 114: "VFX_BEAM_FORCE_STORM_ARC"}

var _failures := 0
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(8, 0, 0), 3: Vector3(-4, 0, 3), 4: Vector3(3, 0, 6)}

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
		return str(NAMES.get(spell, ""))

	func spell_of_constant(name: String) -> int:
		for k in NAMES:
			if NAMES[k] == name:
				return int(k)
		return -1

	func spell_side(_spell: int) -> String:
		return "universal"

	func visual_effect_name(effect: int) -> String:
		return str(VFX.get(effect, ""))

	func visual_effect_model(_effect: int) -> String:
		return "stub_model"

	func kept_visuals() -> Array:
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


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_rows_lightning FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		vfx.step(DT, false)
		power.step(DT, false)


func _settle(limit := 1200) -> int:
	for f in limit:
		if power.live_looks() == 0:
			return f
		_frames(1)
	return limit


func _stat(key: String) -> int:
	return int(power.stats().get(key, 0))


func _designed(id: String) -> int:
	return int((power.stats().designed as Dictionary).get(id, 0))


func _replaced() -> int:
	return int(vfx.stats().get("designed_replaced", 0))


func _look(id: String) -> Node:
	for n in power.get_children():
		if n.get("look_id") == id:
			return n
	return null


func _present(change: Dictionary) -> void:
	vfx.ingest([{"Presentation": {"tick": _tick, "change": change}}])


func _visual(effect: int, entity: int, extra := {}) -> void:
	var p := {"effect": effect, "entity": _id(entity), "kept": null, "spell": -1, "creator": null}
	p.merge(extra, true)
	_present({"VisualEffectOnObject": p})


func _beam(effect: int, src: int, dst: int, ticks: int, extra := {}) -> void:
	var p := {"effect": effect, "source": _id(src), "target": _id(dst), "ticks": ticks, "spell": -1, "creator": null}
	p.merge(extra, true)
	_present({"Beam": p})


func _channels() -> Array:
	return power.find_children("Channel*", "MeshInstance3D", true, false).filter(func(n: Node) -> bool: return not n.is_queued_for_deletion())


## The most any bolt of the look strays from `centre` (its start point).
func _stray(centre: Vector3) -> float:
	var far := 0.0
	for c in _channels():
		far = maxf(far, ((c as Node3D).global_position - centre).length())
	return far


func _run() -> void:
	world = StubWorld.new()
	add_child(world)
	module = StubModule.new()
	add_child(module)
	for i in world.positions:
		var holder := Node3D.new()
		module.add_child(holder)
		holder.position = world.positions[i]
		module.holders[i] = holder
	var cam := Camera3D.new()
	add_child(cam)
	cam.position = Vector3(0, 2, 12)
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
	for r in VFX.values():
		_check(not REGISTRY.row_look_of(r).is_empty(), "%s is a row look" % r)
	_check(int(REGISTRY.stats().conflicts) == 0 and int(REGISTRY.stats().bad_files) == 0, "registry scan %s" % REGISTRY.stats())

	# Tier 0: nothing.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_visual(101, 2)
	_beam(111, 1, 2, 60)
	_frames(5)
	_check(_stat("row_looks") == 0 and _stat("row_beams") == 0 and power.live_looks() == 0 and _replaced() == 0, "tier 0: nothing is drawn or replaced")
	vfx.reset()

	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	var target_pos: Vector3 = world.positions[2]

	# Visual rows on a creature with no cause: target only.
	for row in [[101, "lightning"], [102, "shock"]]:
		var before := _designed(row[1])
		var rep := _replaced()
		_visual(row[0], 2)
		_frames(6)
		_check(_designed(row[1]) == before + 1, "%s makes the %s look" % [VFX[row[0]], row[1]])
		_check(_replaced() == rep + 1, "%s content visual is replaced" % VFX[row[0]])
		var look := _look(row[1])
		_check(look != null and look.target_only() and not look.from_beam(), "%s look is target only" % VFX[row[0]])
		_check(look != null and look.get("sparks") == null, "%s: no hand sparks" % VFX[row[0]])
		var crawl := _channels().size()
		_check(crawl >= 2, "%s: bolts crawl over the victim (%d)" % [VFX[row[0]], crawl])
		_check(_stray(target_pos) < 2.5, "%s: every bolt is on the victim (%.2f m)" % [VFX[row[0]], _stray(target_pos)])
		_check(_settle() < 1200, "%s look ends" % VFX[row[0]])
		_frames(30)
		_check(_channels().is_empty(), "%s bolts are freed" % VFX[row[0]])

	# A lasting lightning (a duration): the shell lasts that long.
	_visual(101, 2, {"ticks": 180})
	_frames(120)
	_check(power.live_looks() == 1 and not _channels().is_empty(), "a 3 s lightning is still on at 2 s")
	_check(_settle() < 1200, "the 3 s lightning ends")
	_frames(30)

	# A kept hold: until its effect is removed.
	var rep2 := _replaced()
	_visual(103, 3, {"kept": 777, "permanent": true})
	_frames(10)
	var hold := _look("stasis")
	_check(_designed("stasis") >= 1 and hold != null and hold.target_only(), "VFX_DUR_HOLD makes the stasis look, target only")
	_check(_replaced() == rep2 + 1, "VFX_DUR_HOLD content visual is replaced")
	_check(hold != null and hold.get("thread") == null and hold.get("gather") == null, "hold: no hand thread or gather")
	_frames(600)
	_check(power.live_looks() == 1 and hold != null and (hold.skins as Array).size() == 1, "the kept hold keeps its ice at 10 s")
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "effect": 777, "target": _id(3), "kind": "Visual"}}])
	_check(_settle() < 300, "the hold ends after its effect is removed")
	_frames(10)

	# Beams: the look from the source; claimed; ends after its ticks.
	for row in [[111, "lightning"], [112, "shock"], [113, "shock"], [114, "storm"]]:
		var before_b := _designed(row[1])
		var rep3 := _replaced()
		var rb := _stat("row_beams")
		_beam(row[0], 1, 2, 90)
		_frames(6)
		_check(_stat("row_beams") == rb + 1 and _designed(row[1]) == before_b + 1, "%s makes the %s look" % [VFX[row[0]], row[1]])
		_check(_replaced() == rep3 + 1, "%s beam is claimed" % VFX[row[0]])
		var bl := _look(row[1])
		_check(bl != null and bl.from_beam() and not bl.target_only(), "%s look is from the beam" % VFX[row[0]])
		var caster_end := 0
		for c in _channels():
			if ((c as Node3D).global_position - Vector3(0, 1, 0)).length() < 1.5:
				caster_end += 1
		_check(caster_end >= 1, "%s: bolts start at the source (%d)" % [VFX[row[0]], caster_end])
		_frames(60)
		_check(power.live_looks() == 1, "%s still on at 1 s of 1.5 s" % VFX[row[0]])
		_check(_settle() < 300, "%s look ends after its ticks" % VFX[row[0]])
		_frames(30)

	# Cause with a live cast: no extra look.
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": 2, "target": _id(2), "location": null,
		"cost": 5, "impact_tick": _tick + 20, "end_tick": _tick + 60}}])
	_frames(5)
	var rl := _stat("row_looks")
	var rb2 := _stat("row_beams")
	var rep4 := _replaced()
	_visual(101, 2, {"spell": 2, "creator": _id(1)})
	_beam(111, 1, 2, 60, {"spell": 2, "creator": _id(1)})
	_check(_stat("row_looks") == rl and _stat("row_beams") == rb2, "a cause with a live cast makes no row look")
	_check(_replaced() >= rep4 + 1, "the cast covers the visual")
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": 2, "target": _id(2), "location": null,
		"spent": 5, "force_points": 10, "impact_ran": true}}])
	_settle()

	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_frames(2)

	if _failures == 0:
		print("FX_ROWS_LIGHTNING_OK row_looks=%d row_beams=%d designed=%s" % [_stat("row_looks"), _stat("row_beams"), power.stats().designed])
		get_tree().quit(0)
	else:
		printerr("FX_ROWS_LIGHTNING_FAILED %d" % _failures)
		get_tree().quit(1)

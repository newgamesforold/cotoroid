# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the redesign's shared timing and ground pieces on a stub world (no content). Checks: a cast's `hold_s` is
# the time from its impact tick to the end of the caster's arm hold (start + conjure + cast ticks,
# never past the cast's end), the cast's end when the world gives no phases, and look.arm_hold_s()
# reads it; GROUND.area draws the rim and swirl (and the ink pool on the dark side) at the given
# radius, stays for its hold, fades, and ends at once on stop() after its fade; a follow callable
# moves it; tier 1 draws no ink. Prints FX_GROUND_AREA_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")

const DT := 1.0 / 60.0
const NAMES := {1: "FORCE_POWER_STUN", 2: "FORCE_POWER_FORCE_PUSH"}

var _failures := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(4, 0, 0)}

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return false

	func spell_constant_name(spell: int) -> String:
		return str(NAMES.get(spell, ""))

	func spell_side(_spell: int) -> String:
		return "light"

	func power_phase_ticks(spell: int) -> Dictionary:
		# Row 1 has phases; row 2 (no row) has none.
		return {"conjure": 30, "cast": 60, "catch": 0} if spell == 1 else {}

	func visual_effect_name(_effect: int) -> String:
		return ""

	func status_looks() -> Array:
		return []


class StubModule extends Node3D:
	func get_entity_node(_i: int) -> Node3D:
		return null


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_ground_area FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _area_meshes(a: Node) -> int:
	return a.find_children("*", "MeshInstance3D", true, false).size()


func _run_area(look: Node, n: int) -> void:
	for f in n:
		look.advance(DT)


func _run() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	var cam := Camera3D.new()
	add_child(cam)
	cam.current = true
	var power: Node = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	MODERN_FX.tier = 3
	MODERN_FX.version += 1

	# Hold timing: start 100, conjure 30 + cast 60 -> arm down at 190; impact 131 -> 59 ticks.
	_check(is_equal_approx(power.arm_hold_s(1, 100, 131, 250), 59.0 / 60.0), "hold: conjure + cast from the start, less the impact")
	_check(is_equal_approx(power.arm_hold_s(1, 100, 131, 160), 29.0 / 60.0), "hold: never past the cast's end")
	_check(is_equal_approx(power.arm_hold_s(2, 100, 112, 160), 48.0 / 60.0), "hold: no phases -> the cast's end")
	power.ingest([{"CastStarted": {"tick": 100, "action": 1, "caster": _id(1), "spell": 1, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": 131, "end_tick": 250}}])
	var cast_look: Node = null
	for c in power.get_children():
		if c.get_script() != null and c.has_method("arm_hold_s"):
			cast_look = c
	_check(cast_look != null, "a designed look was made for the cast")
	if cast_look != null:
		_check(is_equal_approx(cast_look.arm_hold_s(), 59.0 / 60.0), "look.arm_hold_s reads the cast's hold (%f)" % cast_look.arm_hold_s())

	# Ground area, dark: ink pool + glow, the radius, the hold, the fade.
	var look: Node3D = LOOK.new()
	add_child(look)
	look.cast = {"side": "dark", "hold_s": 0.5}
	var a: Node3D = GROUND.area(look, Vector3(1, 0, 2), 3.0)
	_check(_area_meshes(a) == 2, "dark area: ink and glow (%d)" % _area_meshes(a))
	var q: QuadMesh = (a.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
	_check(is_equal_approx(q.size.x, 2.0 * 3.0 / GROUND.EDGE), "area: quad sized so the rim sits at the radius (%f)" % q.size.x)
	_check(a.global_position.distance_to(Vector3(1, GROUND.LIFT, 2)) < 0.001, "area: on the floor at its centre")
	_run_area(look, int((0.18 + 0.5) / DT) - 2)
	_check(look.part_count() == 1, "area: still there through its hold")
	_run_area(look, int(0.5 / DT) + 2)
	_check(look.part_count() == 0, "area: gone after its fade")

	# Light, stopped early, following a mover.
	look.cast = {"side": "light"}
	var mover := [Vector3(0, 0, 0)]
	var b: Node3D = GROUND.area(look, Vector3.ZERO, 2.0, {"hold_s": -1.0, "follow": func() -> Vector3: return mover[0]})
	_check(_area_meshes(b) == 1, "light area: glow only (%d)" % _area_meshes(b))
	mover[0] = Vector3(5, 0, 0)
	_run_area(look, 60)
	_check(look.part_count() == 1 and absf(b.global_position.x - 5.0) < 0.001, "area: an unending hold stays and follows")
	b.stop()
	_run_area(look, int(0.45 / DT) + 2)
	_check(look.part_count() == 0, "area: stop() fades it out")

	# Tier 1: no ink.
	MODERN_FX.tier = 1
	look.cast = {"side": "dark", "hold_s": 0.2}
	var c: Node3D = GROUND.area(look, Vector3.ZERO, 2.0)
	_check(_area_meshes(c) == 1, "tier 1: no ink pool (%d)" % _area_meshes(c))
	MODERN_FX.tier = 3

	if _failures == 0:
		print("FX_GROUND_AREA_OK")
	get_tree().quit(0 if _failures == 0 else 1)

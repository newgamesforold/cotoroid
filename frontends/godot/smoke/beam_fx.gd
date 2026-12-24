# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of script beams (`EffectBeam`, scripts/beam_fx.gd driven by scripts/visual_fx.gd):
# a stub world and module stand in for the core. A `Beam` presentation event draws a bolt from the
# source's body node to the target, both ends follow their bodies, a miss ends beside the target,
# the life is the event's ticks, a held clock keeps it, and a stale entity draws nothing (counted).
# Prints BEAM_FX_OK.
extends Node

const VISUAL_FX := preload("res://scripts/visual_fx.gd")

var _failures := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0.0, 0.0, 0.0), 2: Vector3(6.0, 0.0, 0.0)}
	var held := false

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions[i]

	func audio_clock_held() -> bool:
		return held

	func visual_effect_beam_model(_effect: int) -> String:
		return ""

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0


class StubModule extends Node:
	var bodies := {}

	func get_entity_node(i: int) -> Node3D:
		return bodies.get(i)

	func instance_model(_resref: String) -> Node3D:
		return null


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("beam_fx FAIL: %s" % what)


# A body that is taken off keeps its nodes until it is freed: the new body's hook counts, not the old one's.
func _check_a_swapped_body() -> void:
	var beam := preload("res://scripts/beam_fx.gd")
	var root := Node3D.new()
	add_child(root)
	var cache := {}
	var old := Node3D.new()
	old.name = "rhand"
	root.add_child(old)
	_check(beam.hook(root, "rhand", cache) == old, "the hook of the body")
	root.remove_child(old)
	var fresh := Node3D.new()
	fresh.name = "rhand"
	root.add_child(fresh)
	_check(beam.hook(root, "rhand", cache) == fresh, "the hook of the body it changed to")
	old.free()
	root.free()


func _beam(effect: int, src: int, dst: int, part: int, miss: bool, permanent: bool, ticks: int, generation := 0) -> Dictionary:
	return {"Presentation": {"tick": 1, "change": {"Beam": {
		"effect": effect, "source": {"index": src, "generation": 0}, "target": {"index": dst, "generation": generation},
		"body_part": part, "miss": miss, "permanent": permanent, "ticks": ticks}}}}


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	# The source has a right-hand hook raised 1.2 m and 0.3 m aside; the target has none.
	var body := Node3D.new()
	module.add_child(body)
	body.global_position = world.positions[1]
	var hand := Node3D.new()
	hand.name = "rhand"
	body.add_child(hand)
	hand.position = Vector3(0.3, 1.2, 0.0)
	module.bodies[1] = body

	var fx: Node = VISUAL_FX.new()
	add_child(fx)
	fx.world = world
	fx.module = module

	fx.ingest([_beam(609, 1, 2, 4, false, false, 120)])
	_check(fx.counts.beams == 1 and fx.stats().live == 1, "a beam event makes one live beam")
	_check(fx.counts.beam_model_fallback == 1, "a model that is not cached draws the default bolt (counted)")
	var rec: Dictionary = fx._live[0]
	var node: Node3D = rec.node
	_check(node.bolt_count() == 1, "the beam holds one bolt")
	var ends: Array = node.ends()
	_check((ends[0] as Vector3).is_equal_approx(Vector3(0.3, 1.2, 0.0)), "the beam starts on the source's right-hand node")
	_check((ends[1] as Vector3).is_equal_approx(Vector3(6.0, 1.0, 0.0)), "the beam ends at the target's chest height (no hook)")
	var bolt: MeshInstance3D = node.bolts[0]
	_check(bolt.target().is_equal_approx(bolt.to_local(ends[1])), "the bolt is aimed at the target")

	# Both ends follow their bodies.
	world.positions[2] = Vector3(6.0, 0.0, 3.0)
	body.global_position = Vector3(0.0, 0.0, -1.0)
	fx.step(0.016)
	ends = node.ends()
	_check((ends[0] as Vector3).is_equal_approx(Vector3(0.3, 1.2, -1.0)), "the start follows the source's hand")
	_check((ends[1] as Vector3).is_equal_approx(Vector3(6.0, 1.0, 3.0)), "the end follows the target")
	_check_a_swapped_body()

	# 120 ticks = 2 s: held clock keeps it, then it ends.
	fx.step(1.0, true)
	_check(fx.stats().live == 1 and float(fx._live[0].left) > 1.9, "a held clock does not age a beam")
	fx.step(1.5)
	_check(fx.stats().live == 1, "still there before its time")
	fx.step(0.6)
	_check(fx.stats().live == 0, "gone at its time")

	# A miss ends beside the target, not on it.
	fx.ingest([_beam(609, 1, 2, 1, true, false, 0)])
	fx.step(0.016)
	var miss_end: Vector3 = (fx._live[0].node as Node3D).ends()[1]
	var target_chest: Vector3 = world.positions[2] + Vector3(0.0, 1.0, 0.0)
	var aside := Vector2(miss_end.x - target_chest.x, miss_end.z - target_chest.z).length()
	_check(aside > 0.5 and aside < 1.0, "a missed beam ends a little beside the target")
	fx.step(1.2)
	_check(fx.stats().live == 0, "an instant beam is short")

	# Permanent: long. Body gone: ends. Stale entity: nothing, counted.
	fx.ingest([_beam(609, 1, 2, 2, false, true, 0)])
	fx.step(5.0)
	_check(fx.stats().live == 1, "a permanent beam lives on")
	# Its target dies: the body is still there, and so is the beam (the core ends it at its own time).
	fx.ingest([{"Died": {"tick": 2, "entity": {"index": 2, "generation": 0}, "killer": null, "cause": "Effect"}}])
	fx.step(1.0)
	_check(fx.stats().live == 1, "a beam stays on a dead body")
	world.positions.erase(2)
	fx.step(0.016)
	_check(fx.stats().live == 0, "a beam ends when a body is gone")
	fx.ingest([_beam(609, 1, 1, 1, false, false, 0, 77)])
	_check(fx.counts.beam_no_entity == 1 and fx.stats().live == 0, "a stale entity draws nothing and is counted")

	# Effects tier 0 hides model lightning, but a script beam is still drawn.
	var modern := preload("res://scripts/modern_fx.gd")
	var was_tier: int = modern.tier
	modern.tier = 0
	world.positions[2] = Vector3(6.0, 0.0, 0.0)
	fx.ingest([_beam(609, 1, 2, 1, false, false, 60)])
	fx.step(0.016)
	var low_bolt: MeshInstance3D = (fx._live[0].node as Node3D).bolts[0]
	_check(low_bolt.visible and low_bolt.tier >= 1, "a beam is drawn at effects tier 0")
	modern.tier = was_tier

	if _failures == 0:
		print("BEAM_FX_OK: bolt between body nodes, follow, miss, life, held clock, stale entity")
		get_tree().quit(0)
	else:
		get_tree().quit(1)

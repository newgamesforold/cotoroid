# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of kept visuals (``, scripts/visual_fx.gd): a stub world and module stand
# in for the core. A `VisualEffectOnObject` that names a kept effect lives until that effect's
# `EffectRemoved` (no time cap, not the 30 s cap of a timed look), whatever the
# reason; a removal of another effect leaves it; a look that names no effect keeps its own
# length. Prints VISUAL_FX_KEPT_OK.
extends Node

const VISUAL_FX := preload("res://scripts/visual_fx.gd")

var _failures := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0.0, 0.0, 0.0), 2: Vector3(4.0, 0.0, 0.0)}

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions[i]

	func audio_clock_held() -> bool:
		return false

	func visual_effect_model(_effect: int) -> String:
		return "stub_glow"

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	var kept: Array = []

	func kept_visuals() -> Array:
		return kept

	func entity_kind(i: int) -> String:
		return "placeable" if i >= 100 else "creature"

	func visual_effect_beam_model(_effect: int) -> String:
		return ""


class StubModule extends Node:
	# A model with a mesh takes the content path (no explosion or class rebuild).
	func instance_model(_resref: String) -> Node3D:
		var root := Node3D.new()
		var mesh := MeshInstance3D.new()
		mesh.mesh = BoxMesh.new()
		root.add_child(mesh)
		return root


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("visual_fx_kept FAIL: %s" % what)


func _look(entity: int, permanent: bool, ticks: int, kept: Variant) -> Dictionary:
	var p := {"effect": 1001, "entity": {"index": entity, "generation": 0}, "permanent": permanent, "ticks": ticks}
	if kept != null:
		p["kept"] = kept
	return {"Presentation": {"tick": 1, "change": {"VisualEffectOnObject": p}}}


func _removed(entity: int, effect: int, reason: String) -> Dictionary:
	return {"EffectRemoved": {"tick": 2, "target": {"index": entity, "generation": 0}, "effect": effect, "kind": "Visual", "reason": reason}}


func _ready() -> void:
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	var fx: Node = VISUAL_FX.new()
	add_child(fx)
	fx.world = world
	fx.module = module

	# A permanent kept look: lives past a long time, ends at its effect's removal.
	fx.ingest([{"EffectApplied": {"tick": 1, "target": {"index": 1, "generation": 0}, "effect": 7, "kind": "Visual", "values": [1001], "creator": null, "spell": -1, "duration": "Permanent", "expires": null}}, _look(1, true, 0, 7)])
	_check(fx.stats().live == 1, "a kept permanent look is drawn")
	fx.step(5000.0)
	_check(fx.stats().live == 1, "a kept permanent look lives on, however long")
	# A persistent look is shown within 252 m of the camera and not beyond it.
	var camera := Camera3D.new()
	add_child(camera)
	camera.global_position = Vector3.ZERO
	camera.current = true
	_check(fx.in_persistent_range(Vector3(251.0, 0.0, 0.0)), "a persistent look 251 m off is shown")
	_check(not fx.in_persistent_range(Vector3(253.0, 0.0, 0.0)), "...and not 253 m off")
	camera.free()
	fx.ingest([_removed(1, 8, "Removed")])
	fx.step(0.016)
	_check(fx.stats().live == 1, "the removal of another effect leaves it")
	fx.ingest([_removed(1, 7, "Removed")])
	_check(fx.stats().kept_ended == 1, "its effect's removal ends it (counted)")
	fx.step(0.016)
	_check(fx.stats().live == 0, "gone on the next frame")

	# A kept timed look of 40 s outlives the 30 s cap of an unkept one and ends at its expiry.
	fx.ingest([_look(2, false, 2400, 9)])
	fx.step(35.0)
	_check(fx.stats().live == 1, "a kept timed look is not cut at 30 s")
	fx.ingest([_removed(2, 9, "Expired")])
	fx.step(0.016)
	_check(fx.stats().live == 0, "a kept timed look ends at its effect's expiry")

	# Applied and cleared in one batch (a linked death): drawn, then ended.
	fx.ingest([_look(1, true, 0, 11), _removed(1, 11, "Cleared")])
	fx.step(0.016)
	_check(fx.stats().live == 0, "a look whose effect left in the same batch ends")

	# A look that names no effect keeps its own length and ignores removals.
	fx.ingest([_look(1, false, 120, null)])
	fx.ingest([_removed(1, 0, "Removed"), _removed(1, -1, "Removed")])
	fx.step(1.0)
	_check(fx.stats().live == 1, "an unkept look ignores effect removals")
	fx.step(1.1)
	_check(fx.stats().live == 0, "an unkept look ends at its own time")
	_check(fx.stats().kept_ended == 3, "three kept looks ended by their effects")

	# A restore or module change: what is drawn is cleared and the snapshot's lasting looks
	# come back, a holder that is gone is skipped, and a resynced look still ends at its
	# effect's removal.
	fx.ingest([_look(1, false, 600, null)])
	world.kept = [
		{"index": 1, "effect": 1001, "kept": 21, "permanent": true, "ticks_left": 0},
		{"index": 2, "effect": 1002, "kept": 22, "permanent": false, "ticks_left": 300},
		{"index": 9, "effect": 1003, "kept": 23, "permanent": true, "ticks_left": 0},
	]
	fx.resync()
	_check(fx.stats().live == 2, "the two looks whose holders are here come back, the old one is cleared")
	_check(int(fx.counts.get("resynced", 0)) == 2, "two resynced (counted)")
	fx.ingest([_removed(2, 22, "Expired")])
	fx.step(0.016)
	_check(fx.stats().live == 1, "a resynced look ends at its effect's expiry")
	fx.ingest([{"ModuleChanged": {}}])
	_check(fx.stats().live == 2, "a module change resyncs from the snapshot too")

	# An arrival: the batch that changes the module also carries the looks its scripts put on, which
	# the snapshot already lists. Each is drawn once.
	fx.ingest([{"ModuleChanged": {}}, _look(1, true, 0, 21)])
	_check(fx.stats().live == 2, "a look the resync drew is not drawn again (%d)" % fx.stats().live)

	# A script that puts the same lasting look on an object again and again: one is drawn for as long
	# as any copy is left. On a creature each is drawn, as before.
	fx.reset()
	world.positions[100] = Vector3(0.0, 0.0, 10.0)
	for k in 60:
		fx.ingest([_look(100, true, 0, 300 + k)])
	_check(fx.stats().live == 1, "sixty copies of a look on an object draw one (%d)" % fx.stats().live)
	fx.ingest([_removed(100, 300, "Removed"), _removed(100, 310, "Removed")])
	fx.step(0.016)
	_check(fx.stats().live == 1, "another copy takes the look over")
	for k in range(1, 60):
		fx.ingest([_removed(100, 300 + k, "Removed")])
	fx.step(0.016)
	_check(fx.stats().live == 0, "the look ends with its last copy (%d)" % fx.stats().live)
	fx.ingest([_look(1, true, 0, 401), _look(1, true, 0, 402)])
	_check(fx.stats().live == 2, "a creature shows each")

	# Kept beams from object to object are scenery: all are drawn, they last, and they leave a
	# fight's beams their budget.
	fx.reset()
	world.kept = []
	for i in fx.MAX_STANDING_BEAMS + 1:
		world.positions[100 + i] = Vector3(5.0 * i, 0.0, 10.0)
	var arcs: Array = []
	for i in fx.MAX_STANDING_BEAMS:
		arcs.append({"index": 101 + i, "effect": 609, "kept": 500 + i, "permanent": true, "ticks_left": 0, "source": 100 + i, "body_part": 2, "miss": false})
	world.kept = arcs
	fx.resync()
	_check(fx.stats().live == fx.MAX_STANDING_BEAMS, "every standing beam comes back (%d)" % fx.stats().live)
	_check(preload("res://scripts/fx_lightning_bolt.gd").over_cap() == 0, "none of their bolts is hidden by a cap")
	for i in fx.MAX_BEAMS:
		fx.ingest([{"Presentation": {"tick": 3, "change": {"Beam": {"effect": 609, "source": {"index": 1, "generation": 0},
			"target": {"index": 2, "generation": 0}, "body_part": 1, "miss": false, "permanent": false, "ticks": 0}}}}])
	_check(fx.stats().live == fx.MAX_STANDING_BEAMS + fx.MAX_BEAMS and int(fx.counts.dropped_beams) == 0, "a fight's beams keep their budget")
	fx.step(5000.0)
	_check(fx.stats().live == fx.MAX_STANDING_BEAMS, "the fight's beams end, the standing ones stay")
	world.positions.erase(100)
	fx.step(0.016)
	_check(fx.stats().live == fx.MAX_STANDING_BEAMS - 1, "a standing beam ends with the object it starts from")

	if _failures == 0:
		print("VISUAL_FX_KEPT_OK: kept looks end at their effect's removal, expiry or clearing; unkept looks keep their length")
		get_tree().quit(0)
	else:
		get_tree().quit(1)

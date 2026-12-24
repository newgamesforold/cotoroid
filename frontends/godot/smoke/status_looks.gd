# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of status looks (scripts/status_looks.gd, ADR-0026 amendment 29): a stub world and
# module stand in for the core. A creature the world lists as poisoned gets a body shell (one twin per
# mesh); an effect tick flares it; it ends when the world stops listing it; a rebuilt body gets its
# twins again; a dead creature, an unknown look, the setting off and tier 0 draw nothing. Then body
# shell v2 itself: dissolve in and out, anchors, tick pulse, hidden looks a designed look stands in
# for, tiers and the particle budget. Prints STATUS_LOOKS_OK.
extends Node

const STATUS_LOOKS := preload("res://scripts/status_looks.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const STATUS_BODY_V2 := preload("res://shaders/status_body_v2.gdshader")

var _failures := 0


class StubWorld extends Node:
	var alive := {1: true, 2: true, 3: false}
	var looks: Array = []

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and alive.has(index) else -1

	func entity_alive(i: int) -> bool:
		return bool(alive.get(i, false))

	func audio_clock_held() -> bool:
		return false

	func status_looks() -> Array:
		return looks


class StubModule extends Node3D:
	var bodies := {}

	func get_entity_node(i: int) -> Node3D:
		return bodies.get(i)


static func _box() -> MeshInstance3D:
	var am := ArrayMesh.new()
	am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, BoxMesh.new().get_mesh_arrays())
	var mi := MeshInstance3D.new()
	mi.mesh = am
	return mi


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("status_looks FAIL: %s" % what)


func _twins(body: Node3D) -> int:
	var n := 0
	for c in body.find_children("*", "MeshInstance3D", true, false):
		if (c as Node).has_meta("status_twin"):
			n += 1
	return n


func _ready() -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	var world := StubWorld.new()
	add_child(world)
	var module := StubModule.new()
	add_child(module)
	for i in [1, 2, 3]:
		var body := Node3D.new()
		var model := Node3D.new()
		model.name = "Model"
		body.add_child(model)
		model.add_child(_box())
		if i == 2:
			var hh := Node3D.new()
			hh.name = "headhook"
			hh.position = Vector3(0.0, 1.7, 0.0)
			model.add_child(hh)
		module.add_child(body)
		module.bodies[i] = body
	var looks: Node = STATUS_LOOKS.new()
	add_child(looks)
	looks.world = world
	looks.module = module
	looks.set_enabled(true)

	# Poisoned: a shell twin on its one mesh (tier 3).
	world.looks = [{"index": 1, "look": "poison", "permanent": false, "ticks_left": 600}]
	looks.ingest([{"EffectApplied": {"tick": 1, "target": {"index": 1, "generation": 0}, "effect": 5, "kind": "Poison"}}])
	looks.step(0.016)
	_check(looks.stats().live == 1, "a poisoned creature gets a look")
	_check(_twins(module.bodies[1]) == 1, "one twin per mesh")
	var node: Node = looks.look_node(1, "poison")
	_check(node != null, "the poison look node")

	# A poison tick flares it; damage of another cause does not.
	looks.ingest([{"Damaged": {"tick": 2, "target": {"index": 1, "generation": 0}, "cause": "Effect", "amount": 2, "applied": 2}}])
	looks.ingest([{"Damaged": {"tick": 2, "target": {"index": 1, "generation": 0}, "cause": {"Attack": 4}, "amount": 3, "applied": 3}}])
	_check(int(looks.stats().flares) == 1, "an effect tick flares the look, an attack does not")

	# The body is rebuilt (an armour swap): the twins are made again on the new mesh.
	var model: Node3D = module.bodies[1].get_node("Model")
	module.bodies[1].remove_child(model)
	model.free()
	var fresh := Node3D.new()
	fresh.name = "Model"
	module.bodies[1].add_child(fresh)
	fresh.add_child(_box())
	looks.step(0.6)
	looks.step(0.016)
	_check(_twins(module.bodies[1]) == 1, "the new body gets its twin")
	_check(int(node.rebuilds) >= 1, "counted as a rebuild")

	# An unknown look and a dead creature draw nothing; the unknown one is counted.
	world.looks.append({"index": 2, "look": "mystery", "permanent": true, "ticks_left": 0})
	world.looks.append({"index": 3, "look": "poison", "permanent": true, "ticks_left": 0})
	looks.ingest([{"EffectApplied": {"tick": 3}}])
	looks.step(0.016)
	_check(looks.stats().live == 1, "an unknown look and a dead creature draw nothing")
	_check(int(looks.stats().unstyled) >= 1, "the unknown look is counted")

	# The poison ends: the world stops listing it.
	world.looks = []
	looks.ingest([{"EffectRemoved": {"tick": 4, "target": {"index": 1, "generation": 0}, "effect": 5, "kind": "Poison", "reason": "Expired"}}])
	looks.step(0.016)
	for i in 12:
		looks.step(0.05)    # it dissolves out in 0.4 s
	await get_tree().process_frame
	_check(looks.stats().live == 0 and looks.stats().dying == 0, "the look ends with the poison")
	_check(_twins(module.bodies[1]) == 0, "its twins are gone")

	# The setting off draws nothing; tier 0 draws nothing.
	world.looks = [{"index": 1, "look": "poison", "permanent": true, "ticks_left": 0}]
	looks.set_enabled(false)
	looks.step(0.016)
	_check(looks.stats().live == 0, "the setting off draws nothing")
	looks.set_enabled(true)
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	looks.step(0.016)
	_check(looks.stats().live == 0, "tier 0 draws nothing")
	MODERN_FX.tier = MODERN_FX.LOW
	MODERN_FX.version += 1
	looks.step(0.016)
	node = looks.look_node(1, "poison")
	_check(node != null and not node.has_motes(), "tier 1: the shell without particles")

	# A restore: what is drawn is cleared and the list drawn again.
	looks.resync()
	_check(looks.stats().live == 1, "a resync draws the listed look again")

	# Every look the world can name has a style, builds at tier 3 and lasts.
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	var names := ["stasis", "stun", "sleep", "force_held", "fear", "confused", "poison", "rooted", "slow", "haste",
		"static", "weakened", "strengthened"]
	for name in names:
		world.looks = [{"index": 2, "look": name, "permanent": true, "ticks_left": 0}]
		looks.ingest([{"EffectApplied": {"tick": 5}}])
		looks.step(0.016)
		var n: Node = looks.look_node(2, name)
		_check(n != null, "look %s is drawn" % name)
		if n != null:
			for i in 30:
				looks.step(0.05)
			_check(looks.look_node(2, name) != null, "look %s lasts" % name)

	# Several looks on one creature: only the first MAX_PER_CREATURE (the world's order) are drawn.
	world.looks = [
		{"index": 2, "look": "stun", "permanent": true, "ticks_left": 0},
		{"index": 2, "look": "poison", "permanent": true, "ticks_left": 0},
		{"index": 2, "look": "slow", "permanent": true, "ticks_left": 0},
	]
	var capped_before := int(looks.stats().per_creature_cap)
	looks.ingest([{"EffectApplied": {"tick": 6}}])
	looks.step(0.016)
	_check(looks.look_node(2, "stun") != null and looks.look_node(2, "poison") != null, "the first two looks are drawn")
	_check(looks.look_node(2, "slow") == null, "the third is not")
	_check(int(looks.stats().per_creature_cap) > capped_before, "the third is counted")

	_v2_checks(looks, world, module)
	await get_tree().process_frame
	_v2_end_checks(looks, world, module)


	if _failures == 0:
		print("STATUS_LOOKS_OK: poison shell drawn, flared, rebuilt and ended from the world's list")
		get_tree().quit(0)
	else:
		get_tree().quit(1)


class StubPower extends Node:
	var hidden := {}    # entity -> PackedStringArray

	func replaced_looks(entity: int) -> PackedStringArray:
		return hidden.get(entity, PackedStringArray())

	func claims_visual(_effect: int, _entity: int, _at: Vector3) -> bool:
		return false


# The body shell v2: dissolve in and out, anchors, tiers, the particle budget, hidden looks, tick pulse.
func _v2_checks(looks: Node, world: StubWorld, module: StubModule) -> void:
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	looks.reset()
	var power := StubPower.new()
	add_child(power)
	looks.power = power
	world.looks = [{"index": 1, "look": "poison", "permanent": true, "ticks_left": 0}]
	looks.ingest([{"EffectApplied": {"tick": 20}}])
	looks.step(0.016)
	var node: Node = looks.look_node(1, "poison")
	_check(node != null and node.material.shader == STATUS_BODY_V2, "the shell uses the v2 shader")
	if node != null:
		_check(node.phase == "in" and float(node.material.get_shader_parameter("dissolve")) < 0.2, "it starts dissolved")
		for i in 12:
			looks.step(0.05)
		_check(node.phase == "idle" and float(node.material.get_shader_parameter("dissolve")) >= 1.0, "it dissolves in within 0.3 s")
		_check(float(node.material.get_shader_parameter("mask_hi")) < 999.0, "poison is anchored chest down (mask %s)" % node.material.get_shader_parameter("mask_hi"))
		# A damage tick of an effect pulses it (every look whose row says so), an attack does not.
		looks.ingest([{"Damaged": {"tick": 21, "target": {"index": 1, "generation": 0}, "cause": "Effect", "amount": 2, "applied": 2}}])
		_check(float(node._flare) > 0.9, "a tick pulses the v2 look")
		looks.step(0.3)
		_check(float(node._flare) < 0.1, "the pulse is over within 0.3 s")
		# It ends by dissolving out: still ticked for 0.4 s, then freed.
		world.looks = []
		looks.ingest([{"EffectRemoved": {"tick": 22, "target": {"index": 1, "generation": 0}, "effect": 5, "kind": "Poison", "reason": "Expired"}}])
		looks.step(0.016)
		_check(looks.stats().live == 0 and looks.stats().dying == 1, "the look dissolves out (dying %s)" % looks.stats().dying)
		_check(node.phase == "out" and is_instance_valid(node), "it is still there while it dissolves")
		for i in 12:
			looks.step(0.05)
		_check(looks.stats().dying == 0, "and is gone after 0.4 s")

	# A look a designed look stands in for is not drawn, and is counted.
	power.hidden = {1: PackedStringArray(["force_held"])}
	world.looks = [{"index": 1, "look": "force_held", "permanent": true, "ticks_left": 0}]
	var replaced_before := int(looks.stats().replaced)
	looks.ingest([{"EffectApplied": {"tick": 23}}])
	looks.step(0.016)
	_check(looks.look_node(1, "force_held") == null and int(looks.stats().replaced) > replaced_before, "a replaced status look is hidden and counted")
	power.hidden = {}
	looks.ingest([{"EffectRemoved": {"tick": 24}}])
	looks.step(0.016)
	_check(looks.look_node(1, "force_held") != null, "it comes back when the designed look ends")
	var fh: Node = looks.look_node(1, "force_held")
	if fh != null:
		for i in 8:
			looks.step(0.05)
		looks.ingest([{"Damaged": {"tick": 25, "target": {"index": 1, "generation": 0}, "cause": "Effect", "amount": 2, "applied": 2}}])
		_check(float(fh._flare) > 0.9 and str(fh.style.get("pattern")) == "band", "the hold's band takes the tick")

	# Every look builds at every modern tier; particles stay within the look's 40, tier 1 has none.
	var names := ["stasis", "stun", "sleep", "force_held", "fear", "confused", "poison", "rooted", "slow", "haste",
		"static", "weakened", "strengthened"]
	for tier in [MODERN_FX.LOW, MODERN_FX.FAST, MODERN_FX.FULL, MODERN_FX.ULTRA]:
		MODERN_FX.tier = tier
		MODERN_FX.version += 1
		for name in names:
			looks.reset()
			world.looks = [{"index": 2, "look": name, "permanent": true, "ticks_left": 0}]
			looks.ingest([{"EffectApplied": {"tick": 30}}])
			looks.step(0.016)
			var n: Node = looks.look_node(2, name)
			_check(n != null, "tier %d: look %s is drawn" % [tier, name])
			if n == null:
				continue
			for i in 10:
				looks.step(0.05)
			_check(int(n._particles) <= 40, "tier %d: %s within the particle budget (%d)" % [tier, name, n._particles])
			if tier == MODERN_FX.LOW:
				_check(int(n._particles) == 0 and not n.has_motes(), "tier 1: %s has no particles" % name)
			world.looks = []
			looks.ingest([{"EffectRemoved": {"tick": 31}}])
			looks.step(0.016)
			_check(int(n._particles) <= 40, "tier %d: %s within the budget after its end (%d)" % [tier, name, n._particles])
	# Stasis at tier 4 asks for more than 40 (12 glints and 30 shards): the cap refuses and counts.
	MODERN_FX.tier = MODERN_FX.ULTRA
	MODERN_FX.version += 1
	looks.reset()
	world.looks = [{"index": 2, "look": "stasis", "permanent": true, "ticks_left": 0}]
	looks.ingest([{"EffectApplied": {"tick": 32}}])
	looks.step(0.016)
	var st: Node = looks.look_node(2, "stasis")
	if st != null:
		world.looks = []
		looks.ingest([{"EffectRemoved": {"tick": 33}}])
		looks.step(0.016)
		_check(int(st.refused) > 0 and int(st._particles) == 40, "tier 4 stasis: the cap refuses and counts (%d, %d)" % [st.refused, st._particles])
	looks.reset()
	looks.step(0.016)
	# Free frames for the freed twins before the next check.


func _v2_end_checks(looks: Node, world: StubWorld, module: StubModule) -> void:
	_check(looks.stats().live == 0 and looks.stats().dying == 0, "reset clears every v2 look at once")
	_check(_twins(module.bodies[2]) == 0, "and their twins")

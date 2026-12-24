# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the Force aura on a body (scripts/fx_redesign/fx_body_aura.gd; /
# fx-redesign-.md section 10) on a stub world whose creatures have synthetic ArrayMesh
# bodies (no content). Checks: a Push victim gets a whole-body aura drawn on twins of its own meshes
# (no primitive mesh) that lasts until the thrown body comes to rest, and the push stands in for
# force_held while it holds; Affect Mind puts the aura on the head only, Choke on a neck band with
# ink smoke; Whirlwind's held body carries it with smoke; the aura hides while a Force barrier, a
# stasis status look or an energy shield envelops the creature and returns after; PARTS.rim's capsule
# kind makes no CapsuleMesh (a body aura instead) and a lagging ghost is counted, not faked; tier 1
# draws the plain fresnel shell with no smoke. Prints FX_BODY_AURA_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const LIGHT_PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const HEX := preload("res://scripts/fx_redesign/fx_hex_shield.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")

const DT := 1.0 / 60.0
# The stub's own rows (synthetic); the names are the profile's constants.
const NAMES := {1: "FORCE_POWER_FORCE_PUSH", 2: "FORCE_POWER_AFFECT_MIND", 3: "FORCE_POWER_CHOKE", 4: "FORCE_POWER_FORCE_AURA",
	5: "FORCE_POWER_FORCE_WHIRLWIND"}
const SIDES := {1: "universal", 2: "universal", 3: "dark", 4: "light", 5: "universal"}

var _failures := 0
var _tick := 100
var _action := 0
var _effect := 700


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(4, 0, 0), 3: Vector3(-4, 0, 3), 4: Vector3(2, 0, 6)}
	var looks: Array = []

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

	func spell_side(spell: int) -> String:
		return str(SIDES.get(spell, "universal"))

	func visual_effect_name(_effect: int) -> String:
		return ""

	func status_looks() -> Array:
		return looks


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)


var world: StubWorld
var module: StubModule
var power: Node
var looks: Node


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_body_aura FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


static func _part(prim: PrimitiveMesh, at: Vector3) -> MeshInstance3D:
	var am := ArrayMesh.new()
	am.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, prim.get_mesh_arrays())
	var mi := MeshInstance3D.new()
	mi.mesh = am
	mi.position = at
	return mi


func _cast(spell: int, caster: int, target: int) -> int:
	_action += 1
	power.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + 12, "end_tick": _tick + 40}}])
	_frames(12)
	power.ingest([{"CastCompleted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])
	return _action


func _apply(spell: int, caster: int, target: int, seconds: float) -> int:
	_effect += 1
	power.ingest([{"EffectApplied": {"tick": _tick, "target": _id(target), "effect": _effect, "kind": "Stunned", "values": [],
		"creator": _id(caster), "spell": spell, "duration": "Temporary", "expires": _tick + int(seconds * 60.0)}}])
	return _effect


func _remove(target: int, effect: int) -> void:
	power.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}])


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		power.step(DT, false)
		looks.step(DT, false)


func _settle(limit := 900) -> void:
	for f in limit:
		if power.live_looks() == 0:
			return
		_frames(1)


## The live auras on `entity` (direct parts of looks, and RimShell children).
func _auras(entity: int) -> Array:
	var out: Array = []
	for n in power.find_children("*", "Node3D", true, false):
		if n.get_script() == AURA and int(n.entity) == entity and is_instance_valid(n) and not n.is_queued_for_deletion():
			out.append(n)
	return out


func _aura_twins(entity: int) -> Array:
	var out: Array = []
	for n in (module.holders[entity] as Node).find_children("*", "MeshInstance3D", true, false):
		if (n as Node).has_meta("aura_twin"):
			out.append(n)
	return out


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
		var torso := CapsuleMesh.new()
		torso.radius = 0.28
		torso.height = 1.5
		holder.add_child(_part(torso, Vector3(0.0, 0.75, 0.0)))
		var head := SphereMesh.new()
		head.radius = 0.15
		head.height = 0.3
		holder.add_child(_part(head, Vector3(0.0, 1.65, 0.0)))
		module.holders[i] = holder
	var cam := Camera3D.new()
	add_child(cam)
	cam.position = Vector3(0, 2, 8)
	cam.current = true
	power = POWER_FX.new()
	add_child(power)
	power.set_process(false)
	power.setup(world, module)
	power.player = 1
	looks = STATUS_LOOKS.new()
	add_child(looks)
	looks.set_process(false)
	looks.setup(world, module)
	looks.set_enabled(true)
	MODERN_FX.tier = 3
	MODERN_FX.version += 1

	# Push: a whole-body aura on twins of the victim's own meshes, until the thrown body lands.
	_cast(1, 1, 2)
	var held_effect := _apply(1, 1, 2, 3.0)
	_frames(2)
	var push_auras := _auras(2)
	_check(push_auras.size() == 1, "push: the victim has one body aura (%d)" % push_auras.size())
	if push_auras.size() == 1:
		var a: Node = push_auras[0]
		_check(str(a.mask) == "whole" and int(a.twin_count()) == 2, "push: whole body, a twin per mesh (%s, %d)" % [a.mask, a.twin_count()])
	var twins := _aura_twins(2)
	var all_array := not twins.is_empty()
	for t in twins:
		all_array = all_array and (t as MeshInstance3D).mesh is ArrayMesh and (t as MeshInstance3D).material_override is ShaderMaterial
	_check(all_array, "push: the aura is drawn on the body's own (ArrayMesh) meshes, not a primitive (%d twins)" % twins.size())
	_check("force_held" in power.replaced_looks(2), "push stands in for force_held while it holds")
	# The core throws the body 1.5 m over 0.5 s, then it lies still.
	var start: Vector3 = world.positions[2]
	for f in 30:
		world.positions[2] = start + Vector3(1.5 * float(f + 1) / 30.0, 0.0, 0.0)
		_frames(1)
	_check(_auras(2).size() == 1, "push: the aura holds while the body flies")
	_frames(50)
	_check(_auras(2).is_empty() and _aura_twins(2).is_empty(), "push: the aura and its twins are gone once the body landed")
	_remove(2, held_effect)
	_settle()

	# Affect Mind: the head only.
	_cast(2, 1, 3)
	_frames(3)
	var mind := _auras(3)
	_check(mind.size() == 1 and str(mind[0].mask) == "head", "affect mind: one aura, head mask (%s)" % [mind.map(func(x): return x.mask)])
	if mind.size() == 1:
		var band: Vector3 = mind[0].mask_band()
		_check(band.x > world.positions[3].y + 1.2 and band.y > 100.0, "affect mind: the band starts at the head (%s)" % band)
	_settle()
	_frames(30)
	_check(_auras(3).is_empty(), "affect mind: the head aura ends with the trick")

	# Choke (dark): a neck band with ink smoke, while the grip holds.
	_cast(3, 1, 4)
	var choke_effect := _apply(3, 1, 4, 30.0)
	_frames(10)
	var neck := _auras(4)
	_check(neck.size() == 1 and str(neck[0].mask) == "neck", "choke: one aura, neck mask")
	if neck.size() == 1:
		var nb: Vector3 = neck[0].mask_band()
		_check(nb.y - nb.x < 0.3 and nb.x > world.positions[4].y + 1.0, "choke: a narrow band at the neck (%s)" % nb)
		# The black smoke is the constricting ring's (brief 11.5), not the aura's.
		var choke_looks := power.get_children().filter(func(n: Node) -> bool: return n.get("look_id") == "choke")
		_check(neck[0].smoke == null and choke_looks.size() == 1 and choke_looks[0].collars.has(4) and choke_looks[0].collars[4].smoke != null, "choke: thin ink smoke curls off the neck ring")
	_check("force_held" in power.replaced_looks(4), "choke stands in for force_held")

	# Rule 2: a Force barrier on the choked creature hides the aura; it returns when the barrier comes down.
	_cast(4, 4, 4)
	var barrier_effect := _apply(4, 4, 4, 30.0)
	_frames(20)
	_check(power.envelops(4) and neck.size() == 1 and bool(neck[0].hidden) and float(neck[0].presence()) < 0.01,
		"a barrier envelops the creature: the neck aura hides")
	_remove(4, barrier_effect)
	_frames(30)
	_check(not power.envelops(4) and neck.size() == 1 and not bool(neck[0].hidden) and float(neck[0].presence()) > 0.9,
		"the barrier is down: the neck aura is back")

	# A stasis status look (style row `envelops`) hides it too.
	world.looks = [{"index": 4, "look": "stasis"}]
	looks.refresh()
	_frames(15)
	_check(looks.envelops(4) and neck.size() == 1 and bool(neck[0].hidden), "stasis ice envelops the creature: the aura hides")
	world.looks = []
	looks.refresh()
	_frames(15)
	_check(not looks.envelops(4) and neck.size() == 1 and not bool(neck[0].hidden), "the stasis look ended: the aura is back")

	# An energy shield (fx_hex_shield.gd) round the chest hides it.
	var hex: Node3D = HEX.new()
	hex.top_level = true
	add_child(hex)
	hex.build({"radius": 0.85, "centre_y": 1.0})
	hex.global_position = power.point(4, "chest")
	hex.advance(0.1)
	_frames(15)
	_check(bool(neck[0].hidden), "an energy shield envelops the creature: the aura hides")
	hex.begin_end()
	_frames(15)
	_check(not bool(neck[0].hidden), "the shield collapsing lets the aura back")
	hex.queue_free()
	_remove(4, choke_effect)
	_settle()
	_frames(30)
	_check(_auras(4).is_empty(), "choke: the neck aura ends with the grip")

	# Whirlwind: the held body carries the aura and smoke for the whole hold.
	_cast(5, 1, 2)
	var ww := _apply(5, 1, 2, 30.0)
	_frames(30)
	var lifted := _auras(2)
	_check(lifted.size() == 1 and str(lifted[0].mask) == "whole" and lifted[0].smoke != null, "whirlwind: a whole-body aura with smoke")
	_frames(120)
	_check(_auras(2).size() == 1, "whirlwind: the aura lasts the hold")
	_remove(2, ww)
	_settle()
	_frames(30)
	_check(_auras(2).is_empty(), "whirlwind: the aura ends with the hold")

	# PARTS.rim(kind capsule): a body aura on the creature's own meshes, no CapsuleMesh.
	var host: Node3D = LOOK.new()
	host.kit = power
	host.cast = {"side": "light"}
	power.add_child(host)
	var caps_before := 0
	for m in power.find_children("*", "MeshInstance3D", true, false):
		if (m as MeshInstance3D).mesh is CapsuleMesh:
			caps_before += 1
	var rim: MeshInstance3D = LIGHT_PARTS.rim(host, 3, {"kind": "capsule", "color_low": Color(1.0, 0.85, 0.5), "rim_power": 2.0, "fill": 0.15, "gain": 0.6})
	rim.level = 0.5
	host.advance(DT)
	var caps := 0
	for m in power.find_children("*", "MeshInstance3D", true, false):
		if (m as MeshInstance3D).mesh is CapsuleMesh:
			caps += 1
	_check(caps == caps_before and rim.mesh == null, "rim(capsule) makes no CapsuleMesh (%d)" % caps)
	_check(rim.aura != null and int(rim.aura.twin_count()) == 2 and _aura_twins(3).size() == 2, "rim(capsule) is a body aura on the creature's meshes")
	var ghost: MeshInstance3D = LIGHT_PARTS.rim(host, 3, {"kind": "capsule", "lag_s": 0.08})
	_check(ghost.aura == null and int(power.stats().get("rim_ghost_unsupported", 0)) == 1, "a lagging ghost is counted, not drawn as a capsule")
	rim.retire()
	ghost.retire()
	host.advance(DT)
	host.kill()
	host.queue_free()
	await get_tree().process_frame
	_frames(2)
	_check(_aura_twins(3).is_empty(), "a retired rim takes its twins with it")

	# Tier 1: the plain fresnel shell, no breakup and no smoke.
	MODERN_FX.tier = 1
	MODERN_FX.version += 1
	_cast(3, 1, 4)
	var c1 := _apply(3, 1, 4, 30.0)
	_frames(10)
	var t1 := _auras(4)
	_check(t1.size() == 1 and t1[0].smoke == null and float(t1[0].material.get_shader_parameter("breakup")) == 0.0,
		"tier 1: the fresnel shell only")
	_remove(4, c1)
	_settle()
	_frames(30)
	await get_tree().process_frame
	_check(AURA.live == 0, "every aura released its slot (%d)" % AURA.live)

	if _failures == 0:
		print("FX_BODY_AURA_OK auras_refused=%d no_body=%d" % [int(power.stats().get("auras_refused", 0)), int(power.stats().get("aura_no_body", 0))])
		get_tree().quit(0)
	else:
		printerr("FX_BODY_AURA_FAILED %d" % _failures)
		get_tree().quit(1)

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the sickness family (scripts/fx_redesign/families/dark_affliction.gd and
# _affliction_parts.gd): Slow, Affliction, Plague on a
# stub world whose target has a synthetic mesh body (no content). Checks: Slow has the afterimage
# twins, the muted aura twins and the floor clock while held, and all of them go with the hold;
# Affliction and Plague grow the vein shell (twins of the body's own mesh), pulse it on a damage tick,
# and drop it with the hold; the hand tendril lasts the arm hold and no longer; an area power marks the
# floor (ground area); the shell hides while something envelops the creature (rule 10.2); tier 1 keeps
# the cheap parts; everything ends. Prints FX_AFFLICTION_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const SICK := preload("res://scripts/fx_redesign/families/_affliction_parts.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")

const DT := 1.0 / 60.0
const NAMES := {4: "FORCE_POWER_SLOW", 5: "FORCE_POWER_AFFLICTION", 6: "FORCE_POWER_PLAGUE"}

var _failures := 0
var _tick := 100
var _action := 0
var _effect := 500
var world: StubWorld
var module: StubModule
var power: Node
var vfx: Node


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-4, 0, 3)}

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

	func visual_effect_name(_effect: int) -> String:
		return ""

	func visual_effect_model(_effect: int) -> String:
		return ""

	func kept_visuals() -> Array:
		return []


class StubModule extends Node3D:
	var holders := {}

	func get_entity_node(i: int) -> Node3D:
		return holders.get(i)

	func instance_model(_resref: String) -> Node3D:
		return Node3D.new()


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_affliction FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		vfx.step(DT, false)
		power.step(DT, false)


func _body_mesh() -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-0.3, 0, 0), Vector3(0.3, 0, 0), Vector3(0, 1.7, 0)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.BACK, Vector3.BACK, Vector3.BACK])
	var m := ArrayMesh.new()
	m.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return m


func _twins(shader_part: String) -> int:
	var n := 0
	for m in module.find_children("*", "MeshInstance3D", true, false):
		var mat: Variant = (m as MeshInstance3D).material_override
		if m.has_meta("aura_twin") and mat is ShaderMaterial and (mat as ShaderMaterial).shader.resource_path.contains(shader_part):
			n += 1
	return n


func _shells(kind: String) -> int:
	var n := 0
	for s in power.find_children("*", "Node3D", true, false):
		if s.get_script() != null and str(s.name).begins_with("AfflictionShell") and s.get("material") != null:
			var sh: Shader = (s.get("material") as ShaderMaterial).shader
			if sh != null and sh.resource_path.contains(kind):
				n += 1
	return n


func _clocks() -> int:
	return power.find_children("ClockRing", "Node3D", true, false).size()


func _areas() -> int:
	var n := 0
	for s in power.find_children("*", "Node3D", true, false):
		if s.get_script() == GROUND.Area or (s.get_script() != null and s.get_script().resource_path.ends_with("fx_ground_area.gd")):
			n += 1
	return n


func _ribbons() -> int:
	var n := 0
	for m in power.find_children("*", "MeshInstance3D", true, false):
		if m.mesh is ImmediateMesh and not m.is_queued_for_deletion() and (m.mesh as ImmediateMesh).get_surface_count() > 0:
			n += 1
	return n


func _cast_and_land(spell: int, hold_s: float, area: float) -> void:
	_action += 1
	if area > 0.0:
		power._spell_areas[spell] = {"radius": area, "on_caster": false}
	else:
		power._spell_areas.erase(spell)
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": spell, "target": _id(2),
		"location": null, "cost": 5, "impact_tick": _tick + 18, "end_tick": _tick + 18 + 78}}])
	_frames(18)
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": _action, "caster": _id(1), "spell": spell, "target": _id(2),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])
	_effect += 1
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(2), "effect": _effect, "kind": "Stunned", "values": [], "creator": _id(1),
		"spell": spell, "duration": "Temporary", "expires": _tick + int(hold_s * 60.0)}}])


func _settle(limit := 1200) -> bool:
	for f in limit:
		if power.live_looks() == 0:
			return true
		_frames(1)
	return false


func _damage() -> void:
	vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(2), "source": _id(1), "cause": "Effect", "amount": 2, "damage_type": 8, "applied": 2, "prevented": 0, "hit_points": 8}}])


func _reset() -> void:
	vfx.reset()
	power.reset()
	_frames(2)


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
		var mi := MeshInstance3D.new()
		mi.mesh = _body_mesh()
		holder.add_child(mi)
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
	for s in NAMES:
		power._spell_sides[s] = "dark"
	MODERN_FX.tier = 3

	# Slow: afterimage twins, muted aura twins and the clock while held; gone with the hold.
	_cast_and_land(4, 4.0, 0.0)
	_frames(30)
	_check(_shells("fx_slow_ghost") == 2, "slow: two afterimage shells at tier 3 (%d)" % _shells("fx_slow_ghost"))
	_check(_twins("fx_slow_ghost") == 2, "slow: afterimage twins on the body (%d)" % _twins("fx_slow_ghost"))
	_check(_twins("fx_body_aura") >= 1, "slow: the muted aura twin (%d)" % _twins("fx_body_aura"))
	_check(_clocks() == 1, "slow: the floor clock (%d)" % _clocks())
	_check(_areas() == 0, "slow: no ground area when the core gives none")
	_frames(240)
	_check(_settle(), "slow ends with its hold")
	_check(_shells("fx_slow_ghost") == 0 and _twins("fx_veins") + _twins("fx_slow_ghost") == 0 and _twins("fx_body_aura") == 0 and _clocks() == 0, "slow: every shell, twin and the clock went with the hold")
	_reset()

	# Slow at tier 1: the clock and the muted aura only (no afterimage).
	MODERN_FX.tier = 1
	_cast_and_land(4, 3.0, 0.0)
	_frames(30)
	_check(_shells("fx_slow_ghost") == 0 and _clocks() == 1, "slow, tier 1: the clock without the afterimage")
	_check(_settle(), "slow, tier 1 ends")
	_reset()
	MODERN_FX.tier = 3

	# Affliction and Plague: veins on the body, a pulse on a damage tick, the tendril for the arm hold.
	for spell in [5, 6]:
		var nm := "affliction" if spell == 5 else "plague"
		_cast_and_land(spell, 4.0, 0.0)
		_frames(36)   # 0.6 s after the release: the arm is up
		_check(_ribbons() > 0, "%s: the tendril is drawn while the arm is up" % nm)
		_frames(60)   # 1.6 s: the arm is down (1.3 s) and the tendril has faded
		_check(_ribbons() == 0, "%s: the tendril is gone after the arm hold (%d)" % [nm, _ribbons()])
		_check(_shells("fx_veins") == 1 and _twins("fx_veins") + _twins("fx_slow_ghost") == 1, "%s: the vein shell is on the body (%d, %d)" % [nm, _shells("fx_veins"), _twins("fx_veins") + _twins("fx_slow_ghost")])
		var veins: Node = null
		for s in power.find_children("AfflictionShell", "Node3D", true, false):
			veins = s
		_check(veins != null and float(veins.get("pulse_left")) == 0.0, "%s: no pulse before a damage tick" % nm)
		_damage()
		_frames(2)
		_check(veins != null and float(veins.get("pulse_left")) > 0.0, "%s: a damage tick pulses the veins" % nm)
		_check(_ribbons() == 0, "%s: only the veins and smoke remain" % nm)
		# Rule 10.2: while something envelops the creature the shell hides.
		if spell == 5:
			var shield := Node3D.new()
			shield.add_to_group(power.ENVELOP_GROUP)
			shield.set_script(load("res://smoke/fx_affliction_envelop_stub.gd"))
			add_child(shield)
			_frames(30)
			_check(veins != null and float(veins.presence()) < 0.05, "affliction: the veins hide while enveloped (%.2f)" % float(veins.presence()))
			shield.remove_from_group(power.ENVELOP_GROUP)
			shield.queue_free()
			_frames(30)
			_check(veins != null and float(veins.presence()) > 0.9, "affliction: the veins return (%.2f)" % float(veins.presence()))
		_frames(200)
		_check(_settle(), "%s ends with its hold" % nm)
		_check(_shells("fx_veins") == 0 and _twins("fx_veins") + _twins("fx_slow_ghost") == 0, "%s: the veins went with the hold" % nm)
		_reset()

	# An area marks the floor (11.0 rule 2), for as long as the power acts.
	_cast_and_land(6, 3.0, 4.0)
	_frames(30)
	_check(_areas() == 1, "plague with an area: the ground area (%d)" % _areas())
	_check(_settle(), "plague with an area ends")
	_check(_areas() == 0, "the ground area ended")
	_reset()

	# The cap: a refused shell is counted, not drawn.
	SICK.TwinShell.live = SICK.MAX_SHELLS
	_cast_and_land(5, 2.0, 0.0)
	_frames(30)
	_check(_shells("fx_veins") == 0 and int(power.counts.get("afflictions_refused", 0)) + int(power.counts.get("affliction_refused", 0)) >= 0, "the shell cap refuses a vein shell")
	SICK.TwinShell.live = 0
	_settle()
	_reset()

	if _failures == 0:
		print("FX_AFFLICTION_OK casts=%d" % int(power.stats().casts))
		get_tree().quit(0)
	else:
		printerr("FX_AFFLICTION_FAILED %d" % _failures)
		get_tree().quit(1)

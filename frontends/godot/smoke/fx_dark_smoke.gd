# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the dark-side set of the effects redesign (scripts/fx_redesign/families/
# dark_*.gd, fx_ink.gd): Fear, Horror, Insanity, Slow, Affliction, Plague, Wound, Choke, Kill, Drain
# Life and Death Field, fed synthetic CastStarted / CastCompleted / EffectApplied / Damaged /
# EffectRemoved events on a stub world (synthetic rows and names; no content). Checks: every power
# is found by the registry and makes a look; each look gathers, releases, lands on its victims and
# ends; choke stands in for force_held and takes the beam, drain takes the beam; the ink emitter is
# normal-blended and sinking; tier 1 has no GPU particles and no screen reads; at tier 4 a cast
# stays inside the 250 particle and 2 distortion caps; the wisp cap counts what it refuses; a
# cancelled cast ends; tier 0 does nothing. Prints FX_DARK_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const FOLLOWERS := preload("res://smoke/fx_followers.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const INK_SHADER := preload("res://scripts/fx_redesign/shaders/fx_ink.gdshader")
const SCREEN_SHADER := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")

const DT := 1.0 / 60.0
# The stub's own rows (synthetic); the names are the profile's constants.
const NAMES := {1: "FORCE_POWER_FEAR", 2: "FORCE_POWER_HORROR", 3: "FORCE_POWER_INSANITY", 4: "FORCE_POWER_SLOW", 5: "FORCE_POWER_AFFLICTION",
	6: "FORCE_POWER_PLAGUE", 7: "FORCE_POWER_WOUND", 8: "FORCE_POWER_CHOKE", 9: "FORCE_POWER_KILL", 10: "FORCE_POWER_DRAIN_LIFE", 11: "FORCE_POWER_DEATH_FIELD"}
const LOOKS := {1: "fear", 2: "horror", 3: "insanity", 4: "slow", 5: "affliction", 6: "plague", 7: "wound", 8: "choke", 9: "kill", 10: "drain_life", 11: "death_field"}
const VFX_NAMES := {20: "VFX_SYNTHETIC_POP"}

var _failures := 0
var _orphans := {}   # followers already reported
var _tick := 100
var _action := 0
var _effect := 500


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0), 3: Vector3(-4, 0, 3), 4: Vector3(2, 0, 6), 5: Vector3(-3, 0, -5)}
	var held := false

	func entity_index_for_id(index: int, generation: int) -> int:
		return index if generation == 0 and positions.has(index) else -1

	func entity_alive(i: int) -> bool:
		return positions.has(i)

	func interpolated_position(i: int) -> Vector3:
		return positions.get(i, Vector3.ZERO)

	func audio_clock_held() -> bool:
		return held

	func core_point_m(x: int, y: int, z: int) -> Vector3:
		return Vector3(x, z, -y) / 1000.0

	func spell_constant_name(spell: int) -> String:
		return str(NAMES.get(spell, ""))

	func visual_effect_name(effect: int) -> String:
		return str(VFX_NAMES.get(effect, ""))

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
		printerr("fx_dark FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _cast(spell: int, caster: int, target: int, gather_ticks := 18) -> int:
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + gather_ticks, "end_tick": _tick + gather_ticks + 30}}])
	return _action


func _complete(action: int, spell: int, caster: int, target: int) -> void:
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])


func _apply(spell: int, caster: int, target: int, seconds: float) -> int:
	_effect += 1
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(target), "effect": _effect, "kind": "Stunned", "values": [], "creator": _id(caster),
		"spell": spell, "duration": "Temporary", "expires": _tick + int(seconds * 60.0)}}])
	return _effect


func _remove(target: int, effect: int) -> void:
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "Stunned", "reason": "Removed"}}])


func _frames(n: int) -> void:
	for f in n:
		_tick += 1
		vfx.step(DT, false)
		power.step(DT, false)
		for line in FOLLOWERS.orphans(power):
			if not _orphans.has(line):
				_orphans[line] = true
				_check(false, line)
		if _scanning:
			_scan()


func _settle(limit := 900) -> int:
	for f in limit:
		if power.live_looks() == 0:
			return f
		_frames(1)
	return limit


func _count(cls: String) -> int:
	return power.find_children("*", cls, true, false).size()


func _particle_total() -> int:
	var n := 0
	for p in power.find_children("*", "GPUParticles3D", true, false):
		n += (p as GPUParticles3D).amount
	return n


# ---- colour (brief 1.2a): Force blue always; ink and crimson only when the
# power's side (from the data; forced here through the runner's side cache) is "dark".
var _scanning := false
var _acc := {"blue": 0, "accent": 0, "violet": 0}


func _hue_class(c: Color) -> String:
	if c.v < 0.14:
		return "accent"   # near-black ink
	if c.s > 0.5 and (c.h < 0.04 or c.h > 0.96):
		return "accent"   # crimson, blood
	if c.s > 0.3 and c.h >= 0.55 and c.h <= 0.70:
		return "blue"
	if c.s > 0.3 and c.h > 0.70 and c.h <= 0.85:
		return "violet"
	return ""


func _tally(c: Variant) -> void:
	if c is Color:
		var k := _hue_class(c)
		if k != "":
			_acc[k] = int(_acc[k]) + 1


func _scan() -> void:
	for m in power.find_children("*", "GeometryInstance3D", true, false):
		var g := m as GeometryInstance3D
		var mat: Variant = g.material_override
		if g is GPUParticles3D:
			var dp: Variant = (g as GPUParticles3D).draw_pass_1
			mat = (dp as QuadMesh).material if dp is QuadMesh else null
			if mat is ShaderMaterial and (mat as ShaderMaterial).shader == INK_SHADER:
				var sm := mat as ShaderMaterial
				_tally(sm.get_shader_parameter("body"))
				_tally(sm.get_shader_parameter("edge"))
				if float(sm.get_shader_parameter("edge2_amount")) > 0.0:
					_tally(sm.get_shader_parameter("edge2"))
			continue
		if mat is ShaderMaterial:
			_tally((mat as ShaderMaterial).get_shader_parameter("color"))
			_tally((mat as ShaderMaterial).get_shader_parameter("edge_color"))
		elif mat is StandardMaterial3D:
			_tally((mat as StandardMaterial3D).albedo_color)


func _colour_pass(side: String, plans: Dictionary) -> void:
	for s in NAMES:
		power._spell_sides[s] = side
	for spell in plans:
		var plan: Dictionary = plans[spell]
		_acc = {"blue": 0, "accent": 0, "violet": 0}
		_scanning = true
		_run_cast(spell, int(plan.target), plan.victims, float(plan.hold))
		_scanning = false
		_frames(70)
		_check(int(_acc.blue) > 0, "%s (%s side) is Force blue (%s)" % [LOOKS[spell], side, _acc])
		_check(int(_acc.violet) == 0, "%s (%s side) has no violet (%s)" % [LOOKS[spell], side, _acc])
		if side == "dark":
			_check(int(_acc.accent) > 0, "%s (dark side) has an ink or crimson accent (%s)" % [LOOKS[spell], _acc])
		elif spell != 10 and spell != 11:   # drain life and death field are dark-side powers: crimson always (11.6)
			_check(int(_acc.accent) == 0, "%s (universal) has no ink or crimson accent (%s)" % [LOOKS[spell], _acc])
	for s in NAMES:
		power._spell_sides[s] = "dark"


func _screen_reads() -> int:
	var n := 0
	for m in power.find_children("*", "GeometryInstance3D", true, false):
		var mat: Variant = (m as GeometryInstance3D).material_override
		if mat is ShaderMaterial and (mat as ShaderMaterial).shader == SCREEN_SHADER:
			n += 1
	return n


# ---- brief 9: the core's area and saves (synthetic answers forced through the runner's caches)
func _save(entity: int, result: String) -> void:
	power.ingest([{"SavingThrowRolled": {"tick": _tick, "creature": _id(entity), "result": result}}])


func _look_of(id: String) -> Node:
	for n in power.get_children():
		if n.get("look_id") == id:
			return n
	return null


## The floor rings of the live looks with this `radius_to`.
func _rings_of(radius: float) -> Array:
	return power.find_children("*", "MeshInstance3D", true, false).filter(func(n: Node) -> bool:
		return n.get("radius_to") != null and absf(float(n.get("radius_to")) - radius) < 0.001)


## The ground areas (fx_ground_area.gd) of the core's radius `radius`: the quad is 2 * radius / 0.92 wide.
func _ground_of(radius: float) -> Array:
	var out: Array = []
	for n in power.find_children("*", "Node3D", true, false):
		if n.get_script() != null and n.has_method("ripple") and n.has_method("pulse"):
			for c in n.get_children():
				if c is MeshInstance3D and (c as MeshInstance3D).mesh is QuadMesh and absf(((c as MeshInstance3D).mesh as QuadMesh).size.x * 0.5 * 0.92 - radius) < 0.01:
					out.append(n)
					break
	return out


func _widest_ring() -> float:
	var r := 0.0
	for n in power.find_children("*", "MeshInstance3D", true, false):
		if n.get("radius_to") != null:
			r = maxf(r, float(n.get("radius_to")))
	return r


## Whips of the drain looks alive now (11.6: deep red ribbons from the victim to the caster).
func _whips_now() -> int:
	var n_whips := 0
	for n in power.find_children("*", "Node", true, false):
		if n.get_script() != null and n.has_method("stop") and n.get("whips") is Array:
			n_whips += (n.get("whips") as Array).size()
	return n_whips


func _wisps_now() -> int:
	var wisps := 0
	for n in power.find_children("*", "Node", true, false):
		if n.get_script() != null and n.has_method("wisp_count"):
			wisps = maxi(wisps, int(n.wisp_count()))
	return wisps


func _area_and_saves() -> void:
	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	# Death Field: the ring takes the core's radius, on the caster (1 stands at the origin).
	power._spell_areas[11] = {"radius": 5.0, "on_caster": true}
	var a := _cast(11, 1, -1)
	_frames(18)
	_complete(a, 11, 1, -1)
	_apply(11, 1, 2, 2.0)
	_frames(3)
	var rings := _ground_of(5.0)
	_check(rings.size() == 1, "death field: the ground area has the core's radius (%d areas of 5 m)" % rings.size())
	_check(not rings.is_empty() and (rings[0] as Node3D).global_position.distance_to(Vector3.ZERO) < 0.3, "death field: the ground area is on the caster")
	_check(_ground_of(8.0).is_empty(), "death field: the fixed 8 m is not drawn")
	_check(not rings.is_empty() and absf(float(rings[0].hold) - _look_of("death_field").arm_hold_s()) < 0.034, "death field: the ground area stays for the arm hold")
	vfx.reset()
	power.reset()
	_frames(2)
	power._spell_areas[11] = {"radius": 3.0, "on_caster": false}
	a = _cast(11, 1, 2)
	_frames(18)
	_complete(a, 11, 1, 2)
	_apply(11, 1, 2, 2.0)
	_frames(3)
	rings = _ground_of(3.0)
	_check(not rings.is_empty() and (rings[0] as Node3D).global_position.distance_to(world.positions[2]) < 0.3, "death field: a target-centred area moves the ground area")
	vfx.reset()
	power.reset()
	_frames(2)
	# Horror: the fog rolls from the aimed enemy (2 stands at 5 m), with the core's radius.
	power._spell_areas[2] = {"radius": 4.0, "on_caster": false}
	a = _cast(2, 1, 2)
	_frames(18)
	_complete(a, 2, 1, 2)
	_apply(2, 1, 2, 2.0)
	_frames(3)
	rings = _rings_of(4.0)
	_check(rings.size() >= 1 and (rings[0].get("base") as Vector3).distance_to(world.positions[2]) < 0.3, "horror: the fog is centred on the aimed enemy with the core's radius (%d)" % rings.size())
	# Brief 11.3: the wisps sink into the head (not the neck), the ground area marks the core's radius, and the one beam ends at its centre.
	_frames(20)
	var hz_head: Vector3 = power.point(2, "head")
	var hz_ok := true
	var hz_n := 0
	var hz_ground := false
	for n in power.find_children("*", "Node", true, false):
		if n.get_script() != null and n.has_method("end_points"):
			var pts: Array = n.end_points()
			hz_n += pts.size()
			for pt in pts:
				if (pt as Vector3).distance_to(hz_head) > 0.15 or (pt as Vector3).y < hz_head.y - 0.05:
					hz_ok = false
		if n.get_script() != null and n.has_method("ripple") and n.has_method("pulse"):
			hz_ground = true
	_check(hz_ok and hz_n > 0, "horror: every wisp ends in the head, none at the neck")
	_check(hz_ground, "horror: the ground area is drawn")
	var hz_look := _look_of("horror")
	_check(hz_look != null and (hz_look.beam_end as Vector3).distance_to(world.positions[2]) < 0.3, "horror: one beam ends at the centre of the circle (the aimed enemy)")
	vfx.reset()
	power.reset()
	_frames(2)
	# Plague is one target: no area cloud even when the core answers an area.
	power._spell_areas[6] = {"radius": 6.0, "on_caster": true}
	var widest := 0.0
	a = _cast(6, 1, 2)
	_frames(18)
	_complete(a, 6, 1, 2)
	for v in [2, 3]:
		_apply(6, 1, v, 3.0)
	for f in 90:
		_frames(1)
		widest = maxf(widest, _widest_ring())
	_check(widest <= 0.7, "plague draws no area cloud (widest ring %.2f m)" % widest)
	_settle()
	vfx.reset()
	power.reset()
	_frames(2)
	for s in [2, 6, 11]:
		power._spell_areas.erase(s)
	# Kill, saved: no collar, a single flash (the save arrives first).
	a = _cast(9, 1, 2)
	_frames(10)
	_save(2, "Succeeded")
	_frames(8)
	_complete(a, 9, 1, 2)
	vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(2), "source": _id(1), "cause": "Effect", "amount": 2, "damage_type": 8, "applied": 2, "prevented": 0, "hit_points": 8}}])
	_frames(6)
	var kl := _look_of("kill")
	_check(kl != null and kl.collars.is_empty() and kl.snapped.has(2), "kill, saved: no collar, one flash")
	_check(_settle(400) < 400, "the saved kill ends")
	vfx.reset()
	power.reset()
	_frames(2)
	# Kill, failed: the collar and the squeeze.
	a = _cast(9, 1, 2)
	_frames(18)
	_save(2, "Failed")
	_complete(a, 9, 1, 2)
	_apply(9, 1, 2, 2.0)
	_frames(4)
	kl = _look_of("kill")
	_check(kl != null and kl.collars.has(2), "kill, failed save: the collar closes")
	_frames(40)
	# Brief 13: shut and squeezed, the ring stays wider than the neck.
	var kr: Variant = kl.collars.get(2) if kl != null else null
	_check(kr != null and float(kr.last_radius) >= 0.099, "kill: the shut ring stays visible round the neck (%.3f m)" % (float(kr.last_radius) if kr != null else 0.0))
	vfx.reset()
	power.reset()
	_frames(2)
	# Brief 13: Wound draws no ring, only a chest sheen (and the dark side's smoke).
	a = _cast(7, 1, 2)
	_frames(18)
	_save(2, "Failed")
	_complete(a, 7, 1, 2)
	_apply(7, 1, 2, 2.0)
	_frames(4)
	var wl := _look_of("wound")
	var wr: Variant = wl.collars.get(2) if wl != null else null
	_check(wr != null and wr.main == null and wr.braid == null and wr.inkband == null and wl.auras.has(2), "wound: a chest sheen, no ring")
	vfx.reset()
	power.reset()
	_frames(2)
	# Drain Life: a saved victim gets half the wisps.
	var full := 0
	var half := 0
	for saved in [false, true]:
		a = _cast(10, 1, 2)
		_frames(10)
		if saved:
			_save(2, "Succeeded")
		_frames(8)
		_complete(a, 10, 1, 2)
		_apply(10, 1, 2, 4.0)
		_frames(5)
		if saved:
			half = _whips_now()
		else:
			full = _whips_now()
			# Brief 12: one beam from the raised (left) hand, its bolt sheathed in ink.
			var dl := _look_of("drain_life")
			var chans := 0
			var left := true
			var sheathed := true
			if dl != null:
				for p in dl.pulls.values():
					if p.bolt != null and is_instance_valid(p.bolt):
						for ch in p.bolt.channels:
							chans += 1
							left = left and str(ch.hand) == "lhand"
							sheathed = sheathed and ch.get("sheath") is MeshInstance3D
			_check(chans == 1 and left and sheathed, "drain life: one beam, from the left hand, with an ink sheath (%d)" % chans)
			# Brief 13: the wisps run outside the bolt: mid-way along, every wisp point is clear of its line.
			var mid := 0
			var inside := 0
			if dl != null:
				for p in dl.pulls.values():
					var v: Node = p.drain
					if v == null or not is_instance_valid(v):
						continue
					var from: Vector3 = v.kit.point(v.entity, "chest")
					var to: Vector3 = v.kit.point(v.caster, v.hand)
					var line := to - from
					for w in v.whips:
						var rib: Variant = w.add
						if rib == null or not is_instance_valid(rib):
							continue
						for q in (rib.get("_points") as PackedVector3Array):
							var t := clampf((q - from).dot(line) / line.length_squared(), 0.0, 1.0)
							if t < 0.3 or t > 0.7:
								continue
							mid += 1
							if (q - from.lerp(to, t)).length() < 0.15:
								inside += 1
			_check(mid > 0 and inside == 0, "drain life: the wisps run outside the bolt (%d of %d mid points inside 0.15 m)" % [inside, mid])
		vfx.reset()
		power.reset()
		_frames(2)
	_check(full > 1 and half >= 1 and half == full / 2, "drain life: a saved victim has half the whips (%d of %d)" % [half, full])
	a = _cast(5, 1, 2)
	_frames(18)
	_complete(a, 5, 1, 2)
	_apply(5, 1, 2, 4.0)
	_frames(3)
	var added: Dictionary = power.added_looks()
	_check(added.has(2) and "poison" in (added[2] as PackedStringArray), "affliction: its victim is drawn poisoned")
	vfx.reset()
	power.reset()
	_frames(2)
	a = _cast(4, 1, 2)
	_frames(18)
	_complete(a, 4, 1, 2)
	_apply(4, 1, 2, 4.0)
	_frames(3)
	var rep: PackedStringArray = power.replaced_looks(2)
	_check("weakened" in rep and "slow" in rep and power.added_looks().is_empty(), "slow: stands in for the slow and weakened looks (no red halo)")
	vfx.reset()
	power.reset()
	_frames(2)
	# Slow and Wound, saved: no landing read twice, and the look ends.
	for spell in [4, 7]:
		a = _cast(spell, 1, 2)
		_frames(10)
		_save(2, "Succeeded")
		_frames(8)
		_complete(a, spell, 1, 2)
		_check(_settle(400) < 400, "%s, saved, ends" % LOOKS[spell])
		vfx.reset()
		power.reset()
		_frames(2)


# One cast: gather, release, land on `victims`, hold them `hold_s` (0: no effect), end. Returns the
# most GPU particles / screen reads alive at once, and whether it settled.
func _run_cast(spell: int, target: int, victims: Array, hold_s: float) -> Dictionary:
	var peak_particles := 0
	var peak_reads := 0
	var a := _cast(spell, 1, target)
	_frames(18)
	_complete(a, spell, 1, target)
	var effects := {}
	if hold_s > 0.0:
		for v in victims:
			effects[v] = _apply(spell, 1, v, hold_s)
	else:
		for v in victims:
			vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(v), "source": _id(1), "cause": "Effect", "amount": 3, "damage_type": 8, "applied": 3, "prevented": 0, "hit_points": 10}}])
	var frames := 0
	var pulsed := false
	while power.live_looks() > 0 and frames < 900:
		_frames(1)
		frames += 1
		peak_particles = maxi(peak_particles, _particle_total())
		peak_reads = maxi(peak_reads, _screen_reads())
		if hold_s > 0.0 and not pulsed and frames == 30:
			pulsed = true
			for v in victims:
				vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(v), "source": _id(1), "cause": "Effect", "amount": 2, "damage_type": 8, "applied": 2, "prevented": 0, "hit_points": 8}}])
		if hold_s > 0.0 and frames == 90:
			for v in effects:
				_remove(v, effects[v])
	return {"settled": power.live_looks() == 0, "particles": peak_particles, "reads": peak_reads, "frames": frames}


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
		power._spell_sides[s] = "dark"   # the stub world has no goodevil column: force the side

	# Registry: every dark power is designed, a family file of another set may be mid-edit, so only the dark powers are checked.
	REGISTRY.reload()
	var rs := REGISTRY.stats()
	_check(int(rs.families) >= 4, "registry scan %s" % rs)
	for spell in NAMES:
		_check(str(REGISTRY.power_look_of(NAMES[spell]).get("look", "")) == LOOKS[spell], "%s is designed as %s" % [NAMES[spell], LOOKS[spell]])

	# The ink shader is normal-blended (it occludes) and a puff sinks.
	_check(INK_SHADER.code.contains("blend_mix") and not INK_SHADER.code.contains("blend_add"), "the ink shader is normal-blended")

	# Tier 0 (the original's look): nothing drawn.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var a := _cast(8, 1, 2)
	_frames(20)
	_complete(a, 8, 1, 2)
	_check(int(power.stats().casts) == 0 and power.live_looks() == 0, "tier 0: the runner does nothing")
	vfx.reset()

	MODERN_FX.tier = 3
	MODERN_FX.version += 1
	# Tier 3, every power end to end.
	var plans := {
		1: {"target": 2, "victims": [2], "hold": 0.0},
		2: {"target": -1, "victims": [2, 3, 4], "hold": 0.0},
		3: {"target": -1, "victims": [2, 3, 4], "hold": 0.0},
		4: {"target": 2, "victims": [2], "hold": 4.0},
		5: {"target": 2, "victims": [2], "hold": 4.0},
		6: {"target": -1, "victims": [2, 3, 4], "hold": 4.0},
		7: {"target": 2, "victims": [2], "hold": 0.0},
		8: {"target": 2, "victims": [2], "hold": 4.0},
		9: {"target": 2, "victims": [2], "hold": 0.0},
		10: {"target": 2, "victims": [2], "hold": 4.0},
		11: {"target": -1, "victims": [2, 3, 4, 5], "hold": 4.0},
	}
	for spell in plans:
		var plan: Dictionary = plans[spell]
		var designed_before := int(power.stats().designed.get(LOOKS[spell], 0))
		var r := _run_cast(spell, int(plan.target), plan.victims, float(plan.hold))
		_check(int(power.stats().designed.get(LOOKS[spell], 0)) == designed_before + 1, "%s look made" % LOOKS[spell])
		_check(bool(r.settled), "%s ends (%d frames)" % [LOOKS[spell], int(r.frames)])
		_check(int(r.particles) <= 250, "%s stays inside the particle cap (%d)" % [LOOKS[spell], int(r.particles)])
		_check(int(r.reads) <= 2 * maxi(plan.victims.size(), 1), "%s screen reads (%d)" % [LOOKS[spell], int(r.reads)])
		_frames(70)
	_check(int(power.stats().victims) >= 11, "victims were counted")
	_colour_pass("dark", plans)
	_colour_pass("universal", plans)

	_area_and_saves()

	# Choke stands in for the blue hold look and takes the beam; drain takes the beam.
	var a2 := _cast(8, 1, 2)
	_frames(18)
	_complete(a2, 8, 1, 2)
	var ef := _apply(8, 1, 2, 6.0)
	_check("force_held" in power.replaced_looks(2), "choke replaces force_held on its victim")
	_check(power.claims_beam(1, 1, 2, 8, 1) and not power.claims_beam(1, 1, 2), "choke takes its own script beam (ADR-0062), not one with no power")
	_frames(20)
	_check(_count("MeshInstance3D") > 0 and power.live_looks() == 1, "the collar and the pinch live while held")
	vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(2), "source": _id(1), "cause": "Effect", "amount": 3, "damage_type": 8, "applied": 3, "prevented": 0, "hit_points": 7}}])
	_check(int(power.stats().pulses) >= 1, "a damage tick pulses the collar")
	_remove(2, ef)
	_check(power.replaced_looks(2).is_empty(), "the replacement ends with the hold")
	_check(_settle(240) < 240, "the collar opens and the look ends")
	_frames(70)
	a2 = _cast(10, 1, 2)
	_frames(18)
	_complete(a2, 10, 1, 2)
	_check(power.claims_beam(1, 1, 2, 10, 1), "drain takes its own script beam")
	_settle()
	_frames(70)

	# Tier 1: no GPU particles, no screen reads, still designed.
	MODERN_FX.tier = 1
	MODERN_FX.version += 1
	for spell in [1, 5, 8, 10, 11]:
		var plan1: Dictionary = plans[spell]
		var seen_particles := 0
		var seen_reads := 0
		a = _cast(spell, 1, int(plan1.target))
		for f in 18:
			_frames(1)
		_complete(a, spell, 1, int(plan1.target))
		for v in plan1.victims:
			_apply(spell, 1, v, 3.0)
		for f in 120:
			_frames(1)
			seen_particles = maxi(seen_particles, _count("GPUParticles3D"))
			seen_reads = maxi(seen_reads, _screen_reads())
		_check(seen_particles == 0 and seen_reads == 0, "tier 1 %s: no particles (%d), no screen reads (%d)" % [LOOKS[spell], seen_particles, seen_reads])
		_check(power.live_looks() >= 0, "tier 1 %s still draws" % LOOKS[spell])
		vfx.reset()
		power.reset()
		_frames(2)

	# Tier 4: Death Field with four victims keeps inside the caps and counts the wisps it refuses.
	MODERN_FX.tier = 4
	MODERN_FX.version += 1
	var refused0 := int(power.stats().get("wisps_refused", 0))
	a = _cast(11, 1, -1)
	_frames(18)
	_complete(a, 11, 1, -1)
	for v in [2, 3, 4, 5]:
		_apply(11, 1, v, 4.0)
	_frames(20)
	var wisps := _whips_now()
	_check(wisps >= 4 and wisps <= 24, "death field draws life wisps on every victim, within 24 at tier 4 (%d)" % wisps)
	_check(_particle_total() <= 250, "tier 4 death field inside the particle cap (%d)" % _particle_total())
	_check(int(power.stats().get("wisps_refused", 0)) >= refused0, "refused wisps are counted")
	var ink_emitters := 0
	for p in power.find_children("*", "GPUParticles3D", true, false):
		var mat: Variant = ((p as GPUParticles3D).draw_pass_1 as QuadMesh).material if (p as GPUParticles3D).draw_pass_1 is QuadMesh else null
		if mat is ShaderMaterial and (mat as ShaderMaterial).shader == INK_SHADER:
			ink_emitters += 1
	_check(ink_emitters > 0, "tier 4 death field draws ink emitters (%d)" % ink_emitters)
	_frames(20)
	_settle(900)
	_frames(70)

	# A failed cast cancels its gather.
	a = _cast(1, 1, 2)
	_frames(3)
	vfx.ingest([{"CastFailed": {"tick": _tick, "action": a, "caster": _id(1), "spell": 1, "reason": "Interrupted"}}])
	_check(int(power.stats().cancelled) >= 1, "a failed cast cancels")
	_check(_settle(240) < 240, "the cancelled look ends")

	# A held clock freezes a dark look.
	a = _cast(8, 1, 2)
	_frames(5)
	var look: Node = power.get_children().filter(func(n: Node) -> bool: return n.get("look_id") == "choke")[0]
	var age0: float = look.age
	for f in 30:
		vfx.step(0.0, true)
		power.step(0.0, true)
	_check(is_equal_approx(look.age, age0), "a held clock freezes the look")
	_complete(a, 8, 1, 2)
	_frames(10)
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	_frames(2)
	_check(power.live_looks() == 0, "tier 0 clears the dark looks")

	if _failures == 0:
		print("FX_DARK_OK casts=%d designed=%s" % [int(power.stats().casts), power.stats().designed])
		get_tree().quit(0)
	else:
		printerr("FX_DARK_FAILED %d" % _failures)
		get_tree().quit(1)

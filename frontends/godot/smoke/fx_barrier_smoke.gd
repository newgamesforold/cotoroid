# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke of the redesigned Force barriers (scripts/fx_redesign/families/barrier.gd): Force
# Aura, Force Shield and Force Armour on a stub world and module (synthetic names; no content).
# Checks: the family claims the three names; tier 0 draws nothing of it; at the modern tiers a
# cast gathers, releases, and the effect on the holder raises the shell (body shell v2) and, for
# Shield and Armour, the egg (tier 1: a ring at the waist), Armour's floor ring (tier 4: motes);
# a missed attack or a save the holder makes pulses the shell and (tier 2 up) sends a ripple, a damage tick only dips the rim to 15 % for 0.2 s (brief 9.11); the end dissolves the
# shell and contracts the egg; the cast claims its script visuals (designed_replaced); a held clock
# freezes it; a status look the designed hold stands in for stays hidden (status_looks.gd).
# Prints FX_BARRIER_OK.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const REGISTRY := preload("res://scripts/fx_redesign/fx_registry.gd")
const POWER_FX := preload("res://scripts/fx_redesign/power_fx.gd")
const VISUAL_FX := preload("res://scripts/visual_fx.gd")
const STATUS_LOOKS := preload("res://scripts/status_looks.gd")

const DT := 1.0 / 60.0
const NAMES := {1: "FORCE_POWER_FORCE_AURA", 2: "FORCE_POWER_FORCE_SHIELD", 3: "FORCE_POWER_FORCE_ARMOR"}
const VFX_NAMES := {11: "VFX_SYNTHETIC_POP", 21: "VFX_PRO_FORCE_AURA", 22: "VFX_PRO_FORCE_SHIELD", 23: "VFX_PRO_FORCE_ARMOR"}
const SHELL_NAMES := {21: true, 22: true, 23: true}

var _failures := 0
var _tick := 100
var _action := 0


class StubWorld extends Node:
	var positions := {1: Vector3(0, 0, 0), 2: Vector3(5, 0, 0)}
	var looks: Array = []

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

	func visual_effect_name(effect: int) -> String:
		return str(VFX_NAMES.get(effect, ""))

	## Opt-in synthetic effect rows with a procedural shell (the content's barrier shell; synthetic rows and a
	## generated image, no content).
	var shell_rows := false
	var shell_png := ""

	func visual_effect_phases(effect: int, _size: int) -> Dictionary:
		if not shell_rows or not SHELL_NAMES.has(effect):
			return {}
		return {"impact": [], "duration": [], "cessation": [], "lasting": false,
			"prog": [{"kind": "shell", "number": 1405, "phase": "impact", "texture": "synthetic_shell"}]}

	func effect_texture_path(resref: String) -> String:
		return shell_png if resref == "synthetic_shell" else ""

	func visual_effect_model(_effect: int) -> String:
		return "stub_model"

	func kept_visuals() -> Array:
		return []

	func status_looks() -> Array:
		return looks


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
		printerr("fx_barrier FAIL: %s" % what)


func _id(i: int) -> Variant:
	return {"index": i, "generation": 0} if i >= 0 else null


func _cast(spell: int, caster: int, target: int, gather_ticks := 18) -> int:
	_action += 1
	vfx.ingest([{"CastStarted": {"tick": _tick, "action": _action, "caster": _id(caster), "spell": spell, "target": _id(target),
		"location": null, "cost": 5, "impact_tick": _tick + gather_ticks, "end_tick": _tick + gather_ticks + 30}}])
	return _action


func _complete(action: int, spell: int, caster: int, target: int) -> void:
	vfx.ingest([{"CastCompleted": {"tick": _tick, "action": action, "caster": _id(caster), "spell": spell,
		"target": _id(target), "location": null, "spent": 5, "force_points": 10, "impact_ran": true}}])


func _hold(spell: int, caster: int, target: int, effect: int, ticks := 900) -> void:
	vfx.ingest([{"EffectApplied": {"tick": _tick, "target": _id(target), "effect": effect, "kind": "ArmorClassIncrease", "values": [],
		"creator": _id(caster), "spell": spell, "duration": "Temporary", "expires": _tick + ticks}}])


func _frames(n: int, held := false) -> void:
	for f in n:
		if not held:
			_tick += 1
		vfx.step(0.0 if held else DT, held)
		power.step(0.0 if held else DT, held)


func _look_of(id: String) -> Node:
	for n in power.get_children():
		if n.get("look_id") == id:
			return n
	return null


func _run_cast(spell: int, tier: int, holder: int, effect: int) -> Node:
	MODERN_FX.tier = tier
	MODERN_FX.version += 1
	var a := _cast(spell, 1, holder)
	_frames(8)
	var name: String = NAMES[spell]
	var id: String = str(REGISTRY.power_look_of(name).get("look", ""))
	var look := _look_of(id)
	_check(look != null and power.live_looks() == 1, "tier %d: %s gathers at CastStarted" % [tier, id])
	_frames(12)
	_complete(a, spell, 1, holder)
	_hold(spell, 1, holder, effect)
	_frames(3)
	return look


# Every colour a look's parts draw with (particles; colour parameters of shader materials).
func _colours(root: Node) -> Array:
	var out: Array = []
	for n in root.find_children("*", "", true, false):
		if n is GPUParticles3D:
			var pm: Variant = (n as GPUParticles3D).process_material
			if pm is ParticleProcessMaterial:
				out.append((pm as ParticleProcessMaterial).color)
		elif n is GeometryInstance3D:
			var m: Variant = (n as GeometryInstance3D).material_override
			if m is ShaderMaterial:
				for p in ["color_low", "color_high", "line_color", "node_color", "color", "edge_color", "edge"]:
					var v: Variant = (m as ShaderMaterial).get_shader_parameter(p)
					if v is Color:
						out.append(v)
	return out


func _is_blue(c: Color) -> bool:
	return c.s > 0.3 and c.v > 0.5 and c.h >= 0.5 and c.h <= 0.72


func _is_gold(c: Color) -> bool:
	return c.s > 0.3 and c.v > 0.6 and c.h >= 0.06 and c.h <= 0.16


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

	# The registry: the three names are the barrier family's.
	REGISTRY.reload()
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_AURA").get("look", "")) == "aura", "aura is designed")
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_SHIELD").get("look", "")) == "shield", "shield is designed")
	_check(str(REGISTRY.power_look_of("FORCE_POWER_FORCE_ARMOR").get("look", "")) == "armour", "armour is designed")
	_check(int(REGISTRY.stats().conflicts) == 0, "no family conflicts (%s)" % REGISTRY.stats())

	# Tier 0 (the original's look): nothing designed.
	MODERN_FX.tier = MODERN_FX.OFF
	MODERN_FX.version += 1
	var a := _cast(2, 1, 1)
	_frames(25)
	_check(int(power.stats().casts) == 0 and power.live_looks() == 0, "tier 0: the barrier runner does nothing")
	vfx.reset()

	# Force Shield on its caster at tier 3.
	var look := _run_cast(2, MODERN_FX.FULL, 1, 501)
	var h: Variant = look.holders.get(1) if look != null else null
	_check(h is Dictionary, "the effect raises a holder")
	if h is Dictionary:
		_check(h.shell != null and is_instance_valid(h.shell) , "the shell is held")
		_check(h.egg == null, "shield has no egg (no oval)")
		_check(h.ring == null, "shield has no floor ring")
		_check("force_held" not in power.replaced_looks(1) and power.replaced_looks(1).is_empty(), "a barrier hides no status look")
		var r0 := int(vfx.stats().get("designed_replaced", 0))
		vfx.ingest([{"Presentation": {"change": {"VisualEffectOnObject": {"effect": 11, "entity": _id(1), "ticks": 0, "permanent": true,
			"spell": 2, "creator": _id(1)}}}}])
		_check(int(vfx.stats().get("designed_replaced", 0)) == r0 + 1, "the content's visual on the holder is replaced and counted")
		_frames(30)
		_check(h.shell.phase == "idle" and float(h.shell.material.get_shader_parameter("dissolve")) >= 1.0, "the shell is in after 0.3 s")
		_check(look.age > 0.0 and look.holders.size() == 1, "the look lasts while held")
		# A held clock freezes it.
		var age0: float = look.age
		_frames(20, true)
		_check(is_equal_approx(look.age, age0), "a held clock freezes the barrier")
		# Damage that lands shows no ripple (the barrier absorbs nothing): the rim dips to 15 % for 0.2 s (brief 9.11).
		var parts0: int = look.part_count()
		vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(1), "source": _id(2), "cause": {"Attack": 1}, "amount": 4, "damage_type": 8,
			"applied": 4, "prevented": 0, "hit_points": 10}}])
		_frames(1)
		_check(int(h.hits) == 0 and look.part_count() <= parts0 and float(h.shell._flare) < 0.5, "a landed hit sends no ripple and no pulse")
		_check(float(h.shell.material.get_shader_parameter("rim_gain")) < 0.2 * 0.9 + 0.01, "a landed hit dips the rim to 15 percent")
		_frames(30)
		_check(is_equal_approx(float(h.shell.material.get_shader_parameter("rim_gain")), 0.9), "the rim is back after 0.2 s")
		# An attack that misses, or a save the holder makes, sends the ripple.
		parts0 = look.part_count()
		look.on_miss(1)
		_check(float(h.shell._flare) > 0.9 and int(h.hits) == 1, "a miss pulses the shell")
		_check(look.part_count() > parts0, "and sends a ripple across the shell")
		parts0 = look.part_count()
		look.on_held_save(1, "Succeeded")
		_check(int(h.hits) == 2 and look.part_count() > parts0, "a save the holder makes ripples too")
		look.on_held_save(1, "Failed")
		_check(int(h.hits) == 2, "a failed save does not")
		# The end: the shell dissolves down, then everything is freed.
		vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(1), "effect": 501, "kind": "ArmorClassIncrease", "reason": "Removed"}}])
		_frames(3)
		_check(bool(h.ending) and h.shell != null and h.shell.phase == "out", "the end dissolves the shell")
		for f in 90:
			if power.live_looks() == 0:
				break
			_frames(1)
		_check(power.live_looks() == 0 and look.holders.is_empty(), "the barrier is gone after its end")
	_frames(70)

	# Force Aura: the rim only, no egg, no ring.
	look = _run_cast(1, MODERN_FX.FULL, 1, 502)
	h = look.holders.get(1) if look != null else null
	if h is Dictionary:
		_check(h.shell != null and h.egg == null and h.ring == null, "aura is the rim only")
		_check(is_equal_approx(float(h.shell.style.get("idle")), 0.25), "aura idles at 25 %")
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(1), "effect": 502, "kind": "ArmorClassIncrease", "reason": "Removed"}}])
	for f in 90:
		_frames(1)
	_frames(70)
	_check(power.live_looks() == 0, "aura ends")

	# Force Armour on an ally at tier 4: rim, a floor ring and motes rising from it; no egg.
	look = _run_cast(3, MODERN_FX.ULTRA, 2, 503)
	h = look.holders.get(2) if look != null else null
	_check(h is Dictionary, "armour raises a holder on its target")
	if h is Dictionary:
		_check(h.shell != null and h.egg == null and h.ring != null, "armour has the rim and a floor ring, no egg")
		_check(h.motes != null, "armour has motes rising from the ring at tier 4")
		_check(is_equal_approx(float(h.shell.style.get("idle")), 0.35), "armour idles at 35 %")
		_check(int(look.get_meta("fx_particles", 0)) <= 250, "within the cast's particle cap")
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(2), "effect": 503, "kind": "ArmorClassIncrease", "reason": "Removed"}}])
	for f in 90:
		_frames(1)
	_frames(70)
	_check(power.live_looks() == 0, "armour ends")

	# Tier 1: no egg (nor its waist ring), no particles, no motes.
	look = _run_cast(3, MODERN_FX.LOW, 1, 504)
	h = look.holders.get(1) if look != null else null
	if h is Dictionary:
		_check(h.egg == null, "tier 1: no egg")
		_check(h.motes == null and not h.shell.has_motes(), "tier 1: no particles")
		vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(1), "source": _id(2), "cause": {"Attack": 1}, "amount": 4, "damage_type": 8,
			"applied": 4, "prevented": 0, "hit_points": 10}}])
		look.on_miss(1)
		_check(float(h.shell._flare) > 0.9, "tier 1: a miss still pulses the shell")
	vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(1), "effect": 504, "kind": "ArmorClassIncrease", "reason": "Removed"}}])
	for f in 90:
		_frames(1)
	_frames(70)

	# A cast whose effect never comes ends one second after its release.
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	a = _cast(2, 1, 1)
	_frames(18)
	_complete(a, 2, 1, 1)
	for f in 100:
		_frames(1)
	_check(power.live_looks() == 0, "a cast with no effect ends by itself")
	_frames(70)

	# Status looks: a hold a designed look stands in for stays hidden (brief 1.5).
	MODERN_FX.tier = MODERN_FX.FULL
	MODERN_FX.version += 1
	var looks: Node = STATUS_LOOKS.new()
	add_child(looks)
	looks.world = world
	looks.module = module
	looks.set_enabled(true)
	looks.power = power
	# Force blue with side accents (1.2a): the shell is Force blue, its heart takes the side's accent (gold light,
	# crimson dark, blue-white universal); a light-side Armour (tier 4) draws gold motes, a universal one none.
	var BL: Variant = load("res://scripts/fx_redesign/families/barrier.gd").BarrierLook
	var s_light: Dictionary = BL.shell_style("aura", "light")
	var s_uni: Dictionary = BL.shell_style("aura", "universal")
	_check(_is_blue(s_light.colour) and _is_gold(s_light.heart), "light shell: blue body, gold heart")
	_check(_is_blue(s_uni.colour) and _is_blue(s_uni.heart) and not _is_gold(s_uni.heart), "universal shell: blue body and heart")
	var eff := 800
	for side in ["light", "universal"]:
		eff += 1
		power._spell_sides.clear()
		power._spell_sides[3] = side
		var arm_look := _run_cast(3, MODERN_FX.ULTRA, 2, eff)
		var blue := 0
		var gold := 0
		for f in 6:
			_frames(4)
			if arm_look != null and is_instance_valid(arm_look):
				for c in _colours(arm_look):
					if _is_blue(c):
						blue += 1
					elif _is_gold(c):
						gold += 1
		_check(blue >= 1, "armour %s: Force blue is drawn (%d)" % [side, blue])
		_check((gold >= 1) == (side == "light"), "armour %s: gold only for light (%d)" % [side, gold])
		vfx.ingest([{"EffectRemoved": {"tick": _tick, "target": _id(2), "effect": eff, "kind": "ArmorClassIncrease", "reason": "Removed"}}])
		_frames(120)
	power._spell_sides.clear()

	world.looks = [{"index": 2, "look": "force_held", "permanent": false, "ticks_left": 600}]
	looks.ingest([{"EffectApplied": {"tick": _tick}}])
	looks.step(DT)
	_check(looks.look_node(2, "force_held") != null, "force_held is drawn when nothing replaces it")
	var ww := _cast_whirlwind_stub()
	looks.ingest([{"EffectApplied": {"tick": _tick}}])
	looks.step(DT)
	_check(ww and looks.look_node(2, "force_held") == null and int(looks.stats().replaced) > 0, "a designed hold hides it and the count shows")

	_run_content_shell()

	if _failures == 0:
		print("FX_BARRIER_OK: aura, shield and armour gather, rise, pulse, ripple and dissolve on the stub world")
		get_tree().quit(0)
	else:
		get_tree().quit(1)


# The content's own barrier shell (brief 11.8): when the effect table names a procedural shell for the
# power's VFX_PRO_* row, the barrier holds that shell (the creature's meshes in the effect texture) for its
# whole life, brighter than the original's 0.85 and in the order Aura < Shield < Armour; it dips on a landed
# hit, flares on a turned attack, fades in over 0.3 s and out over 0.4 s.
func _run_content_shell() -> void:
	var img := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	img.fill(Color(0.6, 0.8, 1.0, 1.0))
	var png := "user://barrier_shell_synthetic.png"
	img.save_png(png)
	world.shell_png = ProjectSettings.globalize_path(png)
	world.shell_rows = true
	vfx.reset()
	var gains := {}
	for spell in [1, 2, 3]:
		var look := _run_cast(spell, MODERN_FX.FULL, 1, 600 + spell)
		var h: Variant = look.holders.get(1) if look != null else null
		_check(h is Dictionary and h.shell != null and h.shell.has_method("set_dip"), "spell %d: the content's shell is held" % spell)
		if not (h is Dictionary and h.shell != null and h.shell.has_method("set_dip")):
			continue
		var shell: Node = h.shell
		_check(shell.twin_count() > 0, "spell %d: the shell has twins of the body's meshes" % spell)
		_frames(40)
		_check(shell.phase == "idle", "spell %d: in after 0.3 s" % spell)
		var base: float = shell.level()
		gains[spell] = base
		_check(base >= 0.85 * 1.2, "spell %d: at least 20 percent stronger than the original (%.2f)" % [spell, base])
		_frames(600)
		_check(look != null and is_instance_valid(shell) and shell.phase == "idle" and is_instance_valid(look), "spell %d: the shell stands for the whole duration (10 s)" % spell)
		# A landed hit dips it, a turned attack flares it.
		vfx.ingest([{"Damaged": {"tick": _tick, "target": _id(1), "source": _id(2), "cause": "Effect", "amount": 3, "damage_type": 8, "applied": 3, "prevented": 0, "hit_points": 10}}])
		_frames(2)
		_check(shell.level() < base * 0.3, "spell %d: a landed hit dips the shell (%.2f)" % [spell, shell.level()])
		_frames(20)
		var after_dip: float = shell.level()
		_check(absf(after_dip - base) < base * 0.1, "spell %d: and it comes back" % spell)
		shell.flare()
		_check(shell.level() > base * 1.4, "spell %d: a turned attack flares it" % spell)
		var mat: StandardMaterial3D = shell.shell.material
		_check(mat.blend_mode == BaseMaterial3D.BLEND_MODE_ADD and mat.grow and mat.grow_amount > 0.01, "spell %d: additive, grown off the body by more than the original's 1 cm" % spell)
		# The end fades it out over 0.4 s.
		vfx.ingest([{"EffectRemoved": {"tick": _tick, "effect": 600 + spell, "target": _id(1)}}])
		_frames(10)
		_check(shell.phase == "out" and shell.level() < base, "spell %d: the end fades the shell" % spell)
		_frames(40)
		_check(power.live_looks() == 0 and not is_instance_valid(shell) or shell.is_queued_for_deletion(), "spell %d: and it is gone" % spell)
		vfx.reset()
		_frames(70)
	_check(gains.has(1) and gains.has(2) and gains.has(3) and gains[1] < gains[2] and gains[2] < gains[3], "Aura < Shield < Armour in brightness (%s)" % gains)
	world.shell_rows = false


# A stand-in for Whirlwind's claim on creature 2: the power runner is told, as it would be by a real
# cast, that a look of a family that replaces `force_held` holds it.
func _cast_whirlwind_stub() -> bool:
	var stub := StubReplacer.new()
	stub.hidden = {2: PackedStringArray(["force_held"])}
	add_child(stub)
	var looks: Node = null
	for c in get_children():
		if c.has_method("look_node"):
			looks = c
	if looks == null:
		return false
	looks.power = stub
	return true


class StubReplacer extends Node:
	var hidden := {}

	func replaced_looks(entity: int) -> PackedStringArray:
		return hidden.get(entity, PackedStringArray())

	func claims_visual(_effect: int, _entity: int, _at: Vector3) -> bool:
		return false

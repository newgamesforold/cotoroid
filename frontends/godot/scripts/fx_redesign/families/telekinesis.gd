# SPDX-License-Identifier: GPL-3.0-or-later
#
# Telekinesis family of the effects redesign:
# Force Push, Force Wave, Force Whirlwind and Force Jump. Bent air first (M2 distortion), dust and
# grit second (normal blend, the floor's tone), a thin Force-blue edge third; no stars, no rings of
# sprites, no magenta. The body's reaction (knockdown, flight, lift) is the core's; the look sells
# the force behind it. Keyed by the profile's constant names (fx_family.gd); no row numbers.
#
# Timings follow the brief and the core: the gather is CastStarted's impact time, the push front
# leaves the hand 0.12 s before the impact so it lands on the core's impact tick, the whirlwind is
# held exactly as long as the cast's own effect on the target. Wave: the front starts at the
# release (the impact tick) and crosses the radius in WAVE_CROSS_S (0.35 s) as a 1.6 m wall (brief 11.1); a victim's aura waits for the front but at most
# WAVE_SHELL_MAX_S, so it never trails the core's knockdown by more than that.
#
# Section 10: the Force has hold of the body. Push and Wave victims carry a whole-body aura on their
# own meshes (fx_body_aura.gd) from the impact until they land; Whirlwind's victim carries it for the
# whole hold, with thin black smoke curling off the body and two ink strands wound into the column.
# While the designed look holds a creature it stands in for the `force_held` status look
# (`replaces_status_looks`), so the two never draw together.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const HEX := preload("res://scripts/fx_redesign/fx_hex_shield.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_telekinesis_parts.gd")
const WALL := preload("res://scripts/fx_redesign/families/_telekinesis_wall.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")

const WAVE_RADIUS := 8.0
const WAVE_SPEED := 18.0
const WAVE_CROSS_S := 0.35
const WAVE_MAX_SPEED := 40.0
const WAVE_SHELL_MAX_S := 0.2
const PUSH_TRAVEL := 0.12


func id() -> String:
	return "telekinesis"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_FORCE_PUSH": "push",
		"FORCE_POWER_FORCE_WAVE": "wave",
		"FORCE_POWER_FORCE_WHIRLWIND": "whirlwind",
	}


## (ADR-0062 V4) The script visuals of the three powers, drawn target only when no cast is behind them:
## the push's impact on the creature, the wave's hit on it (or its ring from a place), the whirlwind's
## vortex on the held creature.
func row_looks() -> Dictionary:
	return {
		"VFX_IMP_FORCE_PUSH": {"look": "push", "power": "FORCE_POWER_FORCE_PUSH"},
		"VFX_IMP_FORCE_WAVE": {"look": "wave", "power": "FORCE_POWER_FORCE_WAVE"},
		"VFX_FNF_FORCE_WAVE": {"look": "wave", "power": "FORCE_POWER_FORCE_WAVE"},
		"VFX_IMP_FORCE_WHIRLWIND": {"look": "whirlwind", "power": "FORCE_POWER_FORCE_WHIRLWIND"},
		"VFX_DUR_FORCE_WHIRLWIND": {"look": "whirlwind", "power": "FORCE_POWER_FORCE_WHIRLWIND"},
	}


## Force Jump has no cast: its script visual (a VFX_* name with a JUMP word) is drawn here.
func visual_look(vfx_name: String) -> String:
	return "jump" if ("_" + vfx_name.to_upper()).contains("_JUMP") else ""


func claim_radius(look: String) -> float:
	return WAVE_RADIUS if look == "wave" else 0.0


func replaces_status_looks(look: String) -> PackedStringArray:
	# The body aura is the Force's hold for all three (brief 10 rule 1), so none draws over force_held.
	return PackedStringArray(["force_held"]) if look in ["push", "wave", "whirlwind"] else PackedStringArray()


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"push":
			return PushLook.new()
		"wave":
			return WaveLook.new()
		"whirlwind":
			return WhirlwindLook.new()
	return null


func make_visual_look(look: String, _kit: Node) -> Node3D:
	return JumpLook.new() if look == "jump" else null


# ---------------------------------------------------------------- Force Push (2.1)

class PushLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var cone: MeshInstance3D
	var front: MeshInstance3D
	var travel_t := -1.0
	var travel_len := PUSH_TRAVEL

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "left", gather_s, {"motes": 12})
		travel_len = minf(PUSH_TRAVEL, gather_s)
		after(maxf(gather_s - PUSH_TRAVEL, 0.0), _start_travel)

	func _end_point() -> Vector3:
		var t := int(cast.target)
		if t >= 0:
			return kit.point(t, "chest")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "chest") + kit.facing(c, c) * 5.0

	func _start_travel() -> void:
		if released or finished or travel_t >= 0.0:
			return
		cone = DISTORT.make(self, "cone", {"top_radius": 0.3, "bottom_radius": 0.8, "height": 1.0, "strength": 0.02, "edge_alpha": 0.3, "edge_width": 0.02})
		front = DISTORT.make(self, "torus", {"radius": 1.0, "inner": 0.12, "strength": 0.03, "edge_alpha": 0.5})
		front.set_param("lead", 0.8)
		travel_t = 0.0
		update(0.0)

	func update(dt: float) -> void:
		if travel_t < 0.0 or released:
			return
		travel_t += dt
		var f := clampf(travel_t / maxf(travel_len, 0.001), 0.0, 1.0)
		var hand: Vector3 = kit.point(int(cast.caster), "lhand")
		var end := _end_point()
		var line := end - hand
		var length := maxf(line.length(), 0.1)
		if is_instance_valid(cone):
			var sz := _size()
			cone.global_basis = PARTS.basis_along(hand - end).scaled(Vector3(sz, length, sz))
			cone.global_position = hand.lerp(end, 0.5)
			cone.set_param("clip_low", 0.5 - f)
			cone.set_fade(0.7 * f)
		if is_instance_valid(front):
			var r := lerpf(0.3, 0.8, f) * _size()
			front.global_basis = PARTS.basis_along(line).scaled(Vector3(r, r, r))
			front.global_position = hand.lerp(end, f)
			front.set_param("lead_axis", Vector3.UP)
			front.set_fade(1.0)

	## A victim that saved sees the cone and shell at 60 % size (brief 9.1).
	func _size() -> float:
		return 0.6 if int(cast.target) >= 0 and resisted(int(cast.target)) else 1.0

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		for n in [cone, front]:
			if n != null and is_instance_valid(n):
				n.give_back()
				n.done()
		var t := int(cast.target)
		if target_only():
			# A script visual: the impact on the creature, thrown away along its own facing; no hand.
			if t >= 0:
				var back: Vector3 = kit.point(t, "chest") + kit.facing(t, t)
				_hit(t, back)
				PARTS.flash(self, kit.point(t, "chest"))
			elif cast.location is Vector3:
				PARTS.flash(self, (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0))
			finish()
			return
		var from: Vector3 = kit.point(int(cast.caster), "lhand")
		if t >= 0:
			_hit(t, from)
			PARTS.flash(self, kit.point(t, "chest"))
		else:
			PARTS.flash(self, _end_point())
		finish()

	## Brief 11.1: the burst that marks the hit rides the victim. A victim that saved stays put, so it keeps the
	## resisted read; one that is thrown carries the burst on its chest for the flight (smeared back along the
	## path, dissipating as it lands) instead of a flash where it stood.
	func _hit(t: int, from: Vector3) -> void:
		if resisted(t):
			PARTS.push_on(self, t, from, 1.2, {2: 15, 3: 30, 4: 30}, true)
			return
		PARTS.held_aura(self, t, false)
		WALL.pin_burst(self, t, from, 1.2)
		PARTS.thrown_dust(self, t, from, {2: 15, 3: 30, 4: 30})
		PARTS.flight_extras(self, t, from)

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		for n in [cone, front]:
			if n != null and is_instance_valid(n):
				n.done()
		finish()


# ---------------------------------------------------------------- Force Wave (2.1)

class WaveLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var centre := Vector3.ZERO
	var front_t := -1.0
	var band: MeshInstance3D
	var band2: MeshInstance3D
	var ring: MeshInstance3D
	var wall: Node
	var skirt: Node
	var pending: Array = []
	var shelled := {}
	const BAND_INNER := 0.08

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "chest", gather_s, {"blob_from": 0.2, "blob_to": 0.4, "motes": 16})

	## The reach is the core's (brief 9.0), the front crosses it in about 0.45 s (40 m/s at most).
	func _radius() -> float:
		return maxf(area_radius(WAVE_RADIUS), 1.0)

	func _speed() -> float:
		return minf(_radius() / WAVE_CROSS_S, WAVE_MAX_SPEED)

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		var c := int(cast.caster)
		var tgt := int(cast.target)
		if target_only() and tgt >= 0:
			_hit_only(tgt)
			return
		# (ADR-0062 V4) A wave at a place rolls out from it; no caster.
		centre = (cast.location as Vector3) if target_only() and cast.location is Vector3 else kit.feet(c)
		if not target_only() and not area_on_caster(true) and tgt >= 0:
			centre = kit.feet(tgt)
		front_t = 0.0
		wall = WALL.wall(self)
		wall.centre = centre
		# Brief 11 rule 2: the floor the wave reaches (centred where the area is: the caster, else the target).
		GROUND.area(self, centre, _radius(), {})
		if MODERN_FX.tier >= MODERN_FX.FULL:
			band = DISTORT.make(self, "torus", {"radius": 1.0, "inner": BAND_INNER, "strength": 0.03, "edge_alpha": 0.5})
			band.set_param("top_only", 1.0)
			if MODERN_FX.tier >= MODERN_FX.ULTRA:
				# Tier 4: a second, fainter refraction ring 0.1 s behind (at this size one thin front reads as a floor decal).
				band2 = DISTORT.make(self, "torus", {"radius": 1.0, "inner": BAND_INNER, "strength": 0.02, "edge_alpha": 0.3})
				band2.set_param("top_only", 1.0)
		if band == null or not band.screen:
			# Tiers 1-2 (or no slot): a flat ring on the floor with the Force-blue rim.
			ring = RINGS.ring(self, centre, {"radius_from": 0.2, "radius_to": _radius(), "grow_s": _radius() / _speed(), "life_s": _radius() / _speed() + 0.3,
				"width": 0.1, "color": PALETTE.FORCE_CORE, "alpha": 0.6, "tau": 0.0})
		skirt = DUST.burst(self, centre, kit.particles(self, {2: 50, 3: 100, 4: 150}), {"shape": "ring", "radius": 0.5, "emit_s": _radius() / _speed(),
			"dir": Vector3.UP, "cone_deg": 35.0, "speed": Vector2(1.6, 3.4), "gravity": -4.5, "life_s": 1.1, "size": Vector2(0.07, 0.16), "color": PALETTE.DUST})
		var chest: Vector3 = centre + Vector3(0.0, 1.0, 0.0) if target_only() else kit.point(c, "chest")
		DISTORT.screen_pulse(self, chest, 3.0, 0.015, 0.2)
		if MODERN_FX.tier >= MODERN_FX.ULTRA:
			DUST.burst(self, centre + Vector3(0.0, 0.3, 0.0), kit.particles(self, {4: 10}), {"shape": "ring", "radius": 1.0, "dir": Vector3.UP, "cone_deg": 120.0,
				"speed": Vector2(2.0, 4.0), "gravity": -9.8, "life_s": 1.0, "size": Vector2(0.03, 0.06), "color": Color(0.12, 0.11, 0.1), "flakes": true, "spin": 540.0, "fade": false})
		PARTS.flash(self, chest)
		for e in pending:
			_shell_for(int(e))
		pending.clear()

	## (ADR-0062 V4) The wave's hit on one creature, from a script visual: the Force takes hold of the body
	## with a burst of dust off it; no wall (the wave itself is somewhere else).
	func _hit_only(entity: int) -> void:
		centre = kit.feet(entity)
		var chest: Vector3 = kit.point(entity, "chest")
		PARTS.flash(self, chest)
		DUST.burst(self, chest, kit.particles(self, {2: 10, 3: 20, 4: 30}), {"dir": Vector3.UP, "cone_deg": 120.0, "speed": Vector2(1.5, 3.5),
			"gravity": -6.0, "life_s": 0.7, "size": Vector2(0.025, 0.07), "color": PALETTE.DUST})
		PARTS.held_aura(self, entity, false)
		finish()

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster) or target_only():
			return
		if not released:
			pending.append(entity)
			return
		_shell_for(entity)

	func _shell_for(entity: int) -> void:
		if shelled.has(entity):
			return
		shelled[entity] = true
		var d: float = kit.feet(entity).distance_to(centre)
		var wait := minf(d / _speed(), WAVE_SHELL_MAX_S)
		# Brief 11.1: no pulse of its own on a victim; the wall is the hit, and the Force takes hold of the body as it arrives.
		after(wait, func() -> void:
			if kit.alive(entity):
				PARTS.held_aura(self, entity, resisted(entity)))

	func update(dt: float) -> void:
		if front_t < 0.0:
			return
		front_t += dt
		var span := _radius() / _speed()
		var f := clampf(front_t / span, 0.0, 1.0)
		var r := maxf(_radius() * f, 0.2)
		var thin := 1.0 - smoothstep(0.7, 1.0, f)
		if wall != null and is_instance_valid(wall):
			wall.radius = r
			# Full strength until it nears the edge, then it thins out within 0.15 s of arriving.
			wall.fade = (1.0 - 0.4 * smoothstep(0.7, 1.0, f)) * (1.0 - clampf((front_t - span) / 0.15, 0.0, 1.0)) * smoothstep(0.0, 0.05, front_t)
			if front_t >= span + 0.15:
				wall.done()
		if band != null and is_instance_valid(band):
			# The tube is 2 * BAND_INNER thick at scale 1; it is stretched to the wall height.
			band.global_basis = Basis().scaled(Vector3(r, WALL.WALL_HEIGHT / (2.0 * BAND_INNER), r))
			band.global_position = centre + Vector3(0.0, WALL.WALL_HEIGHT * 0.5, 0.0)
			band.set_fade(thin)
			if f >= 1.0:
				band.done()
		if band2 != null and is_instance_valid(band2):
			var f2 := clampf((front_t - 0.1) / span, 0.0, 1.0)
			var r2 := maxf(_radius() * f2, 0.2)
			band2.global_basis = Basis().scaled(Vector3(r2, WALL.WALL_HEIGHT / (2.0 * BAND_INNER), r2))
			band2.global_position = centre + Vector3(0.0, WALL.WALL_HEIGHT * 0.5, 0.0)
			band2.set_fade(0.5 * (1.0 - smoothstep(0.7, 1.0, f2)))
			if f2 >= 1.0:
				band2.done()
		if skirt != null and is_instance_valid(skirt):
			skirt.set_ring_radius(r)
		if front_t >= span + 0.1 and not finished:
			finish()


# ---------------------------------------------------------------- Force Whirlwind (2.1)

class WhirlwindLook extends "res://scripts/fx_redesign/fx_look.gd":
	const R_BOTTOM := 1.0
	const R_TOP := 1.4
	const HEIGHT := 2.4
	const TURNS := 2.2
	const IDLE := 0.3
	const PULSE := 0.6
	const NO_HOLD_S := 0.6
	var gather: Node3D
	var ribbons: Array = []
	var debris: Node3D
	var floor_ring: MeshInstance3D
	var foot := Vector3.ZERO
	var spin := 0.0
	var turn_speed := 0.8
	var level := 1.0
	var pulse_t := 0.0
	var grow_t := 0.0
	var holding := false
	var ending := -1.0
	var since_release := 0.0
	## "" (it lands), "tear" (the target saved: the column tears apart, brief 9.1) or "immune" (a shielded droid: the column breaks on the hex sphere).
	var mode := ""
	var hex: Node3D = null
	var hex_done := false
	var hex_hit_at := -1.0
	var end_s := 0.4
	## The held body's aura (brief 10 rule 1) and the black smoke of rule 3: ink strands wound into the
	## column and a thin stream of wisps carried up it.
	var aura: Node3D = null
	var smoke_strands: Array = []
	var smoke_wisps: Node = null

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "left", gather_s, {"circle": 0.2, "motes": 12})

	func _target() -> int:
		return int(cast.target)

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		var t := _target()
		foot = kit.feet(t) if t >= 0 else (cast.location if cast.location is Vector3 else kit.feet(int(cast.caster)))
		# A 0.1 s gust from the hand to the target.
		if not target_only():
			var gust: MeshInstance3D = RIBBON.make(self, {"blend": "add", "width": 0.12, "color": PALETTE.FORCE_CORE, "alpha": 0.35, "life_s": 0.1, "streaks": 0.8, "scroll": 3.0})
			gust.set_points(RIBBON.arc(kit.point(int(cast.caster), "lhand"), foot + Vector3(0.0, 1.0, 0.0), 0.15))
		for k in 2:
			var rb: MeshInstance3D = RIBBON.make(self, {"blend": "distort", "width": 0.25, "facing": "side", "color": PALETTE.FORCE_CORE, "edge_alpha": 0.35, "strength": 0.02})
			ribbons.append(rb)
		debris = DUST.orbiters(self, kit.particles(self, {2: 20, 3: 40, 4: 60}), {"center": func() -> Vector3: return foot,
			"r_bottom": R_BOTTOM * 0.8, "r_top": R_TOP * 0.8, "height": HEIGHT, "turns_per_s": 1.2, "lift": 0.7, "color": PALETTE.DUST})
		floor_ring = RINGS.ring(self, foot, {"radius_from": R_BOTTOM, "radius_to": R_BOTTOM, "grow_s": 0.01, "life_s": 3600.0, "width": 0.3,
			"color": PALETTE.DUST.darkened(0.45), "alpha": 0.45, "blend": "mix", "breakup": 0.6, "fill": 0.15, "tau": 0.0})
		if MODERN_FX.tier >= MODERN_FX.ULTRA:
			DUST.burst(self, foot, kit.particles(self, {4: 40}), {"shape": "ring", "radius": R_BOTTOM, "emit_s": 1.0, "dir": Vector3.UP, "cone_deg": 40.0,
				"speed": Vector2(0.8, 1.8), "gravity": -1.5, "life_s": 1.2, "size": Vector2(0.08, 0.18), "color": PALETTE.DUST})
		PARTS.flash(self, foot + Vector3(0.0, 1.2, 0.0))
		_make_smoke()
		if _target() >= 0 and saves.has(_target()):
			_set_mode(str(saves[_target()]))
		update(0.0)

	func on_save(entity: int, result: String) -> void:
		if entity == _target() and released:
			_set_mode(result)

	## A save negates the whirlwind: the column starts from the floor, reaches waist height and tears apart in 0.3 s;
	## an immune (shielded) target meets the hex sphere, which ripples once, and the column breaks on it.
	func _set_mode(result: String) -> void:
		if mode != "" or holding or result == "Failed":
			return
		mode = "immune" if result == "Immune" else "tear"
		end_s = 0.3 if mode == "tear" else 0.4
		if mode == "immune":
			hex = HEX.new()
			add_child(hex)
			var t := _target()
			var chest: Vector3 = kit.point(t, "chest") if t >= 0 else foot + Vector3(0.0, 1.0, 0.0)
			var module: Variant = kit.get("module")
			var body: Variant = module.get_entity_node(t) if t >= 0 and module != null and module.has_method("get_entity_node") else null
			hex.global_position = chest
			hex.build({"radius": 0.9, "centre_y": maxf(chest.y - foot.y, 0.6), "dense": true, "lights": kit.lights,
				"body": body if is_instance_valid(body) and body is Node3D else null,
				"exclude": [module.get_entity_weapon_node(t, false), module.get_entity_weapon_node(t, true)]
					if t >= 0 and module != null and module.has_method("get_entity_weapon_node") else []})
			hex_hit_at = since_release + 0.15

	func on_hold(entity: int, _seconds: float) -> void:
		if entity == _target():
			holding = true
			if aura == null and mode == "" and ending < 0.0:
				aura = AURA.start(self, entity, {"mask": "whole", "intensity": 0.85, "flow": 0.5, "breakup": 0.85, "smoke": 10,
					"fade_in": 0.2, "fade_out": 0.4})

	## Rule 3: thin black smoke wound into the column (two ink strands inside the dust ribbons, tier 2 and up)
	## and a few wisps carried up it, curling (turbulence). Normal blend: it never glows.
	func _make_smoke() -> void:
		if MODERN_FX.tier < MODERN_FX.FAST:
			return
		for k in 2:
			smoke_strands.append(RIBBON.make(self, {"blend": "mix", "width": 0.05, "facing": "side", "color": PALETTE.DARK_INK, "alpha": 0.0,
				"soft": 0.95, "taper": "both"}))
		smoke_wisps = INK.stream(self, kit.particles(self, {2: 6, 3: 12, 4: 16}), INK.wisp_opts({"shape": "ring", "radius": R_BOTTOM * 0.7,
			"dir": Vector3.UP, "cone_deg": 25.0, "speed": Vector2(0.8, 1.5), "gravity": 0.2, "damping": 0.3, "life_s": 1.4,
			"size": Vector2(0.05, 0.12), "alpha": 0.45, "erode": 0.5, "edge": PALETTE.FORCE_CORE, "edge_amount": 0.3, "edge_hdr": 1.0}))
		if smoke_wisps != null:
			smoke_wisps.global_position = foot
			var pm := (smoke_wisps as GPUParticles3D).process_material as ParticleProcessMaterial
			if pm != null:
				pm.tangential_accel_min = 2.5
				pm.tangential_accel_max = 3.5
				pm.turbulence_enabled = true
				pm.turbulence_noise_strength = 1.4
				pm.turbulence_noise_scale = 1.5
				pm.turbulence_influence_min = 0.04
				pm.turbulence_influence_max = 0.1

	func on_hold_end(entity: int) -> void:
		if entity == _target():
			_end()

	func on_pulse(entity: int) -> void:
		if entity == _target():
			pulse_t = 0.25

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		finish()

	func _end() -> void:
		if ending >= 0.0 or not released:
			return
		ending = 0.0
		if aura != null and is_instance_valid(aura):
			aura.end()
		if smoke_wisps != null and is_instance_valid(smoke_wisps):
			smoke_wisps.stop()
		if hex != null and is_instance_valid(hex):
			hex.begin_end()
		if debris != null and is_instance_valid(debris):
			debris.drop()

	func update(dt: float) -> void:
		if not released or finished:
			return
		since_release += dt
		if mode == "tear" and ending < 0.0 and since_release > 0.3:
			_end()
		elif mode == "immune" and ending < 0.0 and since_release > 0.45:
			_end()
		elif not holding and ending < 0.0 and since_release > NO_HOLD_S:
			_end()
		if hex != null and is_instance_valid(hex):
			if hex_hit_at >= 0.0 and since_release >= hex_hit_at:
				hex_hit_at = -1.0
				hex.hit(kit.point(int(cast.caster), "chest") - kit.point(_target(), "chest") if _target() >= 0 and not target_only() else Vector3.FORWARD)
			if not hex.advance(dt):
				hex.queue_free()
				hex = null
				hex_done = true
		grow_t += dt
		var speed := turn_speed
		var fade := 1.0
		if ending >= 0.0:
			ending += dt
			var e := clampf(ending / end_s, 0.0, 1.0)
			speed *= 1.0 - e
			fade = 1.0 - e
			if e >= 1.0 and mode == "immune" and hex != null:
				fade = 0.0
			elif e >= 1.0:
				for rb in ribbons + smoke_strands:
					if is_instance_valid(rb):
						rb.done()
				if floor_ring != null and is_instance_valid(floor_ring):
					floor_ring.life = floor_ring.age
				finish()
				return
		if debris != null and is_instance_valid(debris):
			debris.speed_scale = speed / turn_speed
		spin += speed * TAU * dt
		pulse_t = maxf(pulse_t - dt, 0.0)
		level = maxf(lerpf(level, IDLE, 1.0 - exp(-dt / 0.25)), IDLE)
		var bright := maxf(level, PULSE if pulse_t > 0.0 else 0.0) * fade
		var grow := clampf(grow_t / 0.25, 0.0, 1.0)
		# A saved whirlwind only reaches the waist; a column that meets the hex sphere stops short of the chest.
		var hgt := HEIGHT if mode == "" else (1.0 if mode == "tear" else 1.3)
		var top := foot.y + hgt * grow
		var flung := 1.0
		if ending >= 0.0:
			var ee := clampf(ending / end_s, 0.0, 1.0)
			top = foot.y + hgt * (1.0 - ee) if mode == "" else foot.y + hgt
			if mode == "tear":
				flung = 1.0 + 2.0 * ee
		for k in ribbons.size():
			var rb: MeshInstance3D = ribbons[k]
			if not is_instance_valid(rb):
				continue
			var sign := 1.0 if k == 0 else -1.0
			var h: Dictionary = RIBBON.helix(foot, R_BOTTOM * flung, R_TOP * flung, hgt, TURNS * sign, spin * sign + PI * float(k), 48)
			rb.set_points(h.points, h.sides)
			rb.set_param("clip_high", top)
			rb.set_param("edge_alpha", 0.35 * bright / IDLE * 0.5)
			rb.set_alpha(clampf(bright / IDLE * 0.5, 0.0, 1.0))
		if floor_ring != null and is_instance_valid(floor_ring):
			floor_ring.alpha_scale = fade
		# The ink strands wind inside the dust ribbons, a little slower, up to the column's top.
		for k in smoke_strands.size():
			var sr: Variant = smoke_strands[k]
			if not (is_instance_valid(sr) and sr is MeshInstance3D):
				continue
			var sh := maxf(top - foot.y, 0.05)
			var sgn := 1.0 if k == 0 else -1.0
			var hs: Dictionary = RIBBON.helix(foot + Vector3(0.0, 0.1, 0.0), R_BOTTOM * 0.6 * flung, R_TOP * 0.55 * flung, sh, 1.6 * sgn,
				spin * 0.8 * sgn + 1.3 + PI * float(k), 40)
			sr.set_points(hs.points, hs.sides)
			sr.set_alpha(0.45 * fade * grow)


# ---------------------------------------------------------------- Force Jump (2.16)

class JumpLook extends "res://scripts/fx_redesign/fx_look.gd":
	func on_visual(entity: int, at: Vector3) -> void:
		var feet: Vector3 = kit.feet(entity) if entity >= 0 else at
		RINGS.ring(self, feet, {"radius_from": 0.3, "radius_to": 1.5, "grow_s": 0.35, "life_s": 0.9, "width": 0.35, "color": PALETTE.DUST,
			"alpha": 0.55, "blend": "mix", "breakup": 0.7, "fill": 0.2, "tau": 0.3})
		if MODERN_FX.tier >= MODERN_FX.FULL:
			var d: MeshInstance3D = DISTORT.make(self, "torus", {"radius": 1.0, "inner": 0.1, "strength": 0.025, "edge_alpha": 0.0, "body_glow": 0.0, "life": 0.2})
			d.global_position = feet + Vector3(0.0, 0.15, 0.0)
			var grow := RingGrow.new()
			grow.part = d
			add_part(grow)
		DUST.burst(self, feet + Vector3(0.0, 0.05, 0.0), kit.particles(self, {2: 15, 3: 30, 4: 45}), {"shape": "ring", "radius": 0.4, "dir": Vector3.UP,
			"cone_deg": 160.0, "speed": Vector2(1.0, 2.5), "gravity": -5.0, "life_s": 0.7, "size": Vector2(0.05, 0.12), "color": PALETTE.DUST})
		RINGS.decal(self, feet, {"kind": "scuff", "size": 1.2, "alpha": 0.4, "life_s": 2.0})
		finish()


## A landing's refraction ring growing 0.3 -> 1.2 m over its 0.2 s life.
class RingGrow extends Node:
	var part: MeshInstance3D
	var age := 0.0
	var held := false

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if not is_instance_valid(part) or not part.is_inside_tree():
			return false
		var f := clampf(age / 0.2, 0.0, 1.0)
		var r := lerpf(0.3, 1.2, f)
		part.global_basis = Basis().scaled(Vector3(r, 1.0, r))
		part.set_fade(1.0 - f)
		return f < 1.0

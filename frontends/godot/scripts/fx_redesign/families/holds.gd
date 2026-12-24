# SPDX-License-Identifier: GPL-3.0-or-later
#
# Hold family of the effects redesign: Stun, Stasis
# and Stasis Field. The Force fixes a creature in place. Gather in G-blue, a thin Force-blue thread
# travels from the hand to the target for 0.1 s, and the release is a ring clamp: three thin
# horizontal rings at knee, waist and shoulder snap inward to the body's radius in 0.12 s, flash,
# and fade as the lasting status look (status_looks.gd, the section 3 work) rises. The clamp's
# colour: Force blue throughout (brief 1.2a; `force_rim` for Stun, `force_core` for Stasis; the stun-white and the ice are now only highlights), with
# a sparkle in the side's accent on the held creature (gold light, crimson dark, none universal).
# Stasis Field: a 0.3 s expanding hemisphere of frost (a distortion dome with an ice rim and a
# floor ring, 12 m/s) from the point of impact, freezing each victim as the front reaches it, a
# frost decal on the floor (tier 2 and up; tier 4 lets it creep in over 0.5 s) and frost glitter
# along the front.
# The lasting look stays the status look's (this family replaces none); droid stun and disable are in droid.gd.
# Section 10: the Stasis skin is a body aura on the creature's own meshes (rule 4), and the look `envelops` its
# creature while the ice forms (rule 2), so no other Force aura is drawn over the ice.
# Second pass (brief 9.2): all three are light, so the clamp is Force blue with gold glints. Stun is an attack on the
# mind: the thread goes to the head and two rings close at brow and throat. Stasis forms an ice crystal skin over the
# clamp. A victim that saved gets the resisted read (rings stop half-closed and break into blue flakes; the ice skins
# over and shatters). Stasis Field is a low dome centred on the aimed enemy with the core's radius (area_radius);
# FIELD_RADIUS is only the fallback, and a victim the core's effects reach is clamped whatever its distance (after
# the time the front would take, at most MAX_DELAY_S).
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")

const FIELD_RADIUS := 5.0
const FIELD_SPEED := 12.0
const MAX_DELAY_S := 0.6
const THREAD_S := 0.1
const FLASH_S := 0.06
const BEAM_FADE_S := 0.15
## Target only: how long the ice stays on a creature when no hold says (ADR-0062 V4), and how long it takes to melt.
const INSTANT_S := 1.5
const MELT_S := 0.5
const LASTING_S := 1.0e6


func id() -> String:
	return "holds"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_STUN": "stun",
		"FORCE_POWER_STASIS": "stasis",
		"FORCE_POWER_HOLD": "stasis",
		"FORCE_POWER_MASS_STASIS": "stasis_field",
		"FORCE_POWER_SLEEP": "stasis_field",
	}


## (ADR-0062 V4) A lasting hold a cutscene puts on a creature: the Stasis ice on it, for as long as the effect lasts.
func row_looks() -> Dictionary:
	return {"VFX_DUR_HOLD": {"look": "stasis", "power": "FORCE_POWER_HOLD"}}


func claim_radius(look: String) -> float:
	return FIELD_RADIUS if look == "stasis_field" else 0.0


func make_cast_look(_look: String, _kit: Node) -> Node3D:
	return HoldLook.new()


class HoldLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var thread: MeshInstance3D
	var thread_t := -1.0
	var beam_t := 0.0
	var hemi: MeshInstance3D
	var field_t := -1.0
	var centre := Vector3.ZERO
	var pending: Array = []
	var clamped := {}
	var skins: Array = []

	func _field() -> bool:
		return look_id == "stasis_field"

	## The Stasis ice skin surrounds its creature while it forms and hands over to the status look (which
	## says the same through its style row); a Force aura on it hides meanwhile (brief 10 rule 2).
	func envelops(entity: int) -> bool:
		for s in skins:
			if int(s.entity) == entity and not bool(s.saved):
				return true
		return false

	func _color() -> Color:
		return PALETTE.FORCE_CORE

	func _flash_color() -> Color:
		return PALETTE.FORCE_RIM if look_id == "stun" else PALETTE.FORCE_CORE

	## The aimed power's reach, from the core (brief 9.0).
	func _radius() -> float:
		return maxf(area_radius(FIELD_RADIUS), 1.0)

	func _speed() -> float:
		return maxf(FIELD_SPEED, _radius() / 0.5)

	## A low dome at large radii so it does not swallow the scene (height 40 % of the radius from 10 m up).
	func _dome_h() -> float:
		return clampf(remap(_radius(), 5.0, 10.0, 1.0, 0.4), 0.4, 1.0)

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "both" if _field() else "left", gather_s, {"motes": 10})
		if not _field():
			after(maxf(gather_s - THREAD_S, 0.0), _start_thread)

	func _end_point() -> Vector3:
		var t := int(cast.target)
		if t >= 0:
			return kit.point(t, "head" if look_id == "stun" else "chest")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "chest") + kit.facing(c, c) * 4.0

	func _start_thread() -> void:
		if released or finished or thread_t >= 0.0:
			return
		thread = RIBBON.make(self, {"width": 0.03, "color": PALETTE.FORCE_CORE, "alpha": 0.8, "taper": "both", "streaks": 0.5, "scroll": 2.0})
		thread_t = 0.0

	## Brief 11 rule 1: the beam from the hand reaches the target, then stays until the caster lowers the arm
	## (`arm_hold_s()` after the release) and fades within BEAM_FADE_S.
	func _step_beam(dt: float) -> void:
		if thread_t < 0.0 or not is_instance_valid(thread):
			return
		thread_t += dt
		var hand: Vector3 = kit.point(int(cast.caster), "lhand")
		var head := hand.lerp(_end_point(), clampf(thread_t / THREAD_S, 0.0, 1.0))
		thread.set_points(RIBBON.waver(hand, head, 0.04, 7.0, age, float(int(cast.caster)), 16))
		if not released:
			return
		beam_t += dt
		var hold := arm_hold_s()
		if beam_t >= hold + BEAM_FADE_S:
			thread.done()
			thread_t = -1.0
		elif beam_t > hold:
			thread.set_alpha(0.8 * (1.0 - (beam_t - hold) / BEAM_FADE_S))

	func update(dt: float) -> void:
		_step_skins(dt)
		if target_only() and released and not finished and skins.is_empty():
			finish()
		_step_beam(dt)
		if field_t >= 0.0:
			field_t += dt
			var r := minf(_speed() * field_t, _radius())
			if is_instance_valid(hemi):
				hemi.global_position = centre
				hemi.scale = Vector3(maxf(r, 0.05), maxf(r * _dome_h(), 0.05), maxf(r, 0.05))
				var settle := maxf(field_t - _radius() / _speed(), 0.0)
				hemi.set_fade(exp(-settle / 0.25))

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		var caster := int(cast.caster)
		if _field():
			_release_field()
		else:
			if thread_t < 0.0 and caster >= 0 and not target_only():
				thread = RIBBON.make(self, {"width": 0.03, "color": PALETTE.FORCE_CORE, "alpha": 0.8, "taper": "both", "streaks": 0.5, "scroll": 2.0})
				thread_t = THREAD_S
			beam_t = 0.0
			var at := _end_point()
			kit.lights.flash(at, _flash_color(), 1.5, 4.0, 0.0, FLASH_S * 0.5, FLASH_S * 2.0, bool(cast.get("player", false)))
		for e in pending:
			_clamp(int(e), 0.0)
		pending.clear()
		if target_only():
			# Ends with its ice (update), not after an arm hold: no hand holds it up.
			if int(cast.target) < 0:
				finish()
			return
		after(MAX_DELAY_S + 0.5 if _field() else maxf(0.6, arm_hold_s() + BEAM_FADE_S + 0.1), finish)
		if caster < 0:
			finish()

	func _release_field() -> void:
		var t := int(cast.target)
		if area_on_caster(false):
			centre = kit.feet(int(cast.caster))
		elif cast.location is Vector3:
			centre = cast.location
		elif t >= 0:
			centre = kit.feet(t)
		else:
			centre = kit.feet(int(cast.caster)) + kit.facing(int(cast.caster), int(cast.caster)) * 3.0
		var travel := _radius() / _speed()
		hemi = DISTORT.make(self, "hemisphere", {"radius": 1.0, "edge": PALETTE.FORCE_CORE, "edge_alpha": 0.5, "strength": 0.015,
			"body_glow": 0.05, "edge_width": 0.04, "life": travel + 1.0})
		field_t = 0.0
		update(0.0)
		# Brief 11 rule 2: the floor the field reaches, marked for as long as the arm is up.
		GROUND.area(self, centre, _radius(), {})
		RINGS.ring(self, centre, {"radius_from": 0.2, "radius_to": _radius(), "grow_s": travel, "life_s": travel + 0.5, "width": 0.12,
			"color": PALETTE.FORCE_CORE, "alpha": 0.7, "tau": 0.2})
		RINGS.decal(self, centre, {"kind": "frost", "size": _radius() * 2.0, "alpha": 0.4,
			"fade_in_s": 0.5 if MODERN_FX.tier >= MODERN_FX.ULTRA else 0.05, "life_s": 2.0})
		# Frost glitter along the front: stasis_ice stays as the crystalline highlight on the Force blue; a third of it in the side's accent.
		var glitter: int = kit.particles(self, {2: 20, 3: 40, 4: 60})
		var accent := str(side()) != "universal"
		var ice_n := (glitter * 2) / 3 if accent else glitter
		var glitter_opts := {"shape": "ring", "radius": 0.5, "emit_s": travel, "dir": Vector3.UP, "cone_deg": 40.0, "speed": Vector2(0.4, 1.2),
			"gravity": -0.6, "life_s": 0.8, "size": Vector2(0.02, 0.05), "color": PALETTE.STASIS_ICE, "blend": "add"}
		DUST.burst(self, centre + Vector3(0.0, 0.1, 0.0), ice_n, glitter_opts)
		if accent:
			glitter_opts["color"] = PARTS.accent_color(self)
			DUST.burst(self, centre + Vector3(0.0, 0.1, 0.0), glitter - ice_n, glitter_opts)
		kit.lights.flash(centre + Vector3(0.0, 0.5, 0.0), PALETTE.FORCE_RIM, 1.5, 5.0, 0.0, FLASH_S * 0.5, FLASH_S * 2.0, bool(cast.get("player", false)))

	func on_victim(entity: int) -> void:
		if (entity == int(cast.caster) and not target_only()) or clamped.has(entity):
			return
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			return
		var delay := 0.0
		if _field():
			var d: Vector3 = kit.feet(entity) - centre
			d.y = 0.0
			delay = clampf(d.length() / _speed() - field_t, 0.0, MAX_DELAY_S)
		_clamp(entity, delay)

	func _clamp(entity: int, delay: float) -> void:
		if clamped.has(entity):
			return
		clamped[entity] = true
		if _field() and delay > 0.0:
			after(delay, func() -> void: _clamp_now(entity))
		else:
			_clamp_now(entity)

	func _clamp_now(entity: int) -> void:
		if finished or not kit.alive(entity):
			return
		var saved := resisted(entity)
		var chest: Vector3 = kit.point(entity, "chest")
		var feet_y: float = kit.feet(entity).y
		if look_id == "stun":
			# An attack on the mind (brief 9.2): two rings close at the throat and the brow, gold glints on their
			# edges rising 0.3 m as they close. A saved victim's rings stop half-closed and break into blue flakes.
			var throat_h: float = float(kit.point(entity, "throat").y) - feet_y
			var brow_h: float = float(kit.point(entity, "head").y) - feet_y
			var opts := {"color": _color(), "alpha": 0.8, "heights": [throat_h, brow_h], "from_r": 0.4, "to_r": 0.2}
			if saved:
				opts["to_r"] = 0.3
				opts["life_s"] = 0.3
				opts["alpha"] = 0.6
			RINGS.clamp_rings(self, entity, opts)
			var head: Vector3 = kit.point(entity, "head")
			PARTS.sparkle(self, head - Vector3(0.0, 0.1, 0.0), {2: 3, 3: 5, 4: 6}, {"shape": "ring", "radius": 0.25, "cone_deg": 15.0,
				"speed": Vector2(0.4, 0.6), "life_s": 0.7, "emit_s": 0.12})
			if saved:
				DUST.burst(self, head - Vector3(0.0, 0.1, 0.0), kit.particles(self, {2: 6, 3: 10, 4: 14}), {"shape": "ring", "radius": 0.3,
					"dir": Vector3.UP, "cone_deg": 90.0, "speed": Vector2(0.6, 1.4), "gravity": -2.0, "life_s": 0.6, "size": Vector2(0.02, 0.05),
					"color": PALETTE.FORCE_RIM, "blend": "add", "flakes": true})
			return
		# Stasis: the clamp is the Force (force_core), the crystal forming over it is the result (stasis_ice).
		if not saved:
			RINGS.clamp_rings(self, entity, {"color": _color(), "alpha": 0.8})
		else:
			RINGS.clamp_rings(self, entity, {"color": _color(), "alpha": 0.5, "life_s": 0.3})
		# The ice skin is on the body's own meshes (brief 10 rule 4: PARTS.rim's capsule kind is a body aura now), with
		# a little crystal breakup; it is itself the thing that envelops, so it never hides for it.
		var skin: MeshInstance3D = PARTS.rim(self, entity, {"kind": "capsule", "color_low": PALETTE.STASIS_ICE, "rim_power": 2.0, "fill": 0.25, "gain": 0.9,
			"envelop_hide": false, "breakup": 0.45, "grow": 0.02})
		skin.level = 0.0
		skins.append({"rim": skin, "t": 0.0, "saved": saved, "entity": entity, "burst": false, "until": INSTANT_S})
		if saved:
			return
		# The side's accent: motes rise off the crystal's facets as it forms (8, slow; gold for light).
		PARTS.sparkle(self, chest, {2: 4, 3: 8, 4: 8}, {"shape": "sphere", "radius": 0.35, "cone_deg": 30.0, "speed": Vector2(0.1, 0.3),
			"life_s": 1.0, "emit_s": 0.5})

	## The ice skin: it forms over 0.4 s and hands over to the status look by 1.1 s; a saved victim's shatters at once.
	func _step_skins(dt: float) -> void:
		for s in skins.duplicate():
			var rim: Variant = s.rim
			if not (is_instance_valid(rim) and rim is Node):
				skins.erase(s)
				continue
			s["t"] = float(s.t) + dt
			var t := float(s.t)
			if bool(s.saved):
				rim.level = 0.6 * smoothstep(0.0, 0.1, t) * (1.0 - smoothstep(0.12, 0.2, t))
				if t >= 0.1 and not bool(s.burst):
					s["burst"] = true
					if kit.alive(int(s.entity)):
						DUST.burst(self, kit.point(int(s.entity), "chest"), kit.particles(self, {2: 8, 3: 14, 4: 20}), {"shape": "sphere", "radius": 0.4,
							"dir": Vector3.DOWN, "cone_deg": 120.0, "speed": Vector2(0.6, 1.6), "gravity": -6.0, "life_s": 0.6,
							"size": Vector2(0.02, 0.05), "color": PALETTE.STASIS_ICE, "blend": "add", "flakes": true})
				if t >= 0.25:
					rim.retire()
					skins.erase(s)
			elif target_only():
				# Held until its effect leaves (`until`), then it melts.
				var until := float(s.until)
				rim.level = 0.55 * smoothstep(0.0, 0.4, t) * (1.0 - smoothstep(until, until + MELT_S, t))
				if t >= until + MELT_S:
					rim.retire()
					skins.erase(s)
			else:
				rim.level = 0.55 * smoothstep(0.0, 0.4, t) * (1.0 - smoothstep(0.7, 1.1, t))
				if t >= 1.1:
					rim.retire()
					skins.erase(s)

	## Target only: the ice stays for the hold's length (seconds < 0: until `on_hold_end`).
	func on_hold(entity: int, seconds: float) -> void:
		if not target_only():
			return
		for s in skins:
			if int(s.entity) == entity:
				s["until"] = float(s.t) + seconds if seconds > 0.0 else LASTING_S

	func on_hold_end(entity: int) -> void:
		if not target_only():
			return
		for s in skins:
			if int(s.entity) == entity:
				s["until"] = minf(float(s.until), float(s.t))

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		if thread != null and is_instance_valid(thread):
			thread.done()
		finish()

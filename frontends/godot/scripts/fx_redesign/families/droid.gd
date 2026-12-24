# SPDX-License-Identifier: GPL-3.0-or-later
#
# Droid family of the effects redesign: Droid
# Stun, Disable Droid and Destroy Droid. Force powers on technology: the ion teal on the droid, hard edges, a
# crawl of filaments over the chassis. The manipulation itself is Force blue (brief 1.2a): the caster gathers as for any cast with a blue glow, the EMP front is blue; the ion crackle on the droid is the result and stays teal.
#
#   Droid Stun / Disable Droid   the hold's clamp is replaced by an ion burst on each victim: an
#       EMP ring 1.2 m wide at chest height, ion filaments (bolts of the "ion" lightning palette,
#       6 at tier 2 and up, 3 at tier 1) crawling over the chassis for 0.5 s, a spray of ion sparks
#       (tier 2 and up). The lasting look is the status look's (not replaced here).
#   (the front and its per-droid timing are described below)
# Second pass (brief 9.3): a short force_core thread with two gold glints runs from the caster's hand to the aimed
# droid for all three. Disable and Destroy send the EMP front out from the AIMED droid (or the caster when the core's
# area is on the caster) to the core's radius (area_radius, EMP_RADIUS only as the fallback); Destroy sprays twice
# the sparks and adds a 0.1 s white-teal core flash per droid, Disable is the lighter one. Only droids the core
# affected get the burst; a droid that saved gets half the sparks and no lasting crawl. Sparse gold glints ride the
# ring's top edge. A victim the core's effects reach is burst whatever its distance (after the time the front would
# take, at most MAX_DELAY_S). One light per cast: the flash at the release.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_lightning_parts.gd")
const UTIL := preload("res://scripts/fx_redesign/families/_lightning_util.gd")
const LIGHT_PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")

const EMP_RADIUS := 8.0
const EMP_SPEED := 14.0
const MAX_DELAY_S := 0.7
const FLASH_S := 0.06
const THREAD_S := 0.1


func id() -> String:
	return "droid"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_DROID_STUN": "droid_stun",
		"FORCE_POWER_DROID_DISABLE": "droid_disable",
		"FORCE_POWER_DROID_DESTROY": "droid_destroy",
	}


## (ADR-0062 V4) Script visuals with no cast: the ion crackle on the droid. A scripted droid death (VFX_IMP_DROID_KILL
## from a plot script) keeps its explosion: only Droid Destroy's own impact script draws this one.
func row_looks() -> Dictionary:
	return {
		"VFX_IMP_DROID_DISABLE": {"look": "droid_disable", "power": "FORCE_POWER_DROID_DISABLE"},
		"VFX_IMP_DROID_KILL": {"look": "droid_destroy", "power": "FORCE_POWER_DROID_DESTROY", "causes": ["FORCE_POWER_DROID_DESTROY"]},
	}


func claim_radius(look: String) -> float:
	return EMP_RADIUS if look != "droid_stun" else 0.0


func make_cast_look(_look: String, _kit: Node) -> Node3D:
	return DroidLook.new()


class DroidLook extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var glow: MeshInstance3D
	var glow_age := 0.0
	var glow_dur := 0.25
	var band: MeshInstance3D
	var front_t := -1.0
	var centre := Vector3.ZERO
	var pending: Array = []
	var burst := {}
	var thread: MeshInstance3D
	var thread_t := -1.0
	var rim_glints: Node = null
	var glints: Node = null

	func _destroy() -> bool:
		return look_id == "droid_destroy"

	## Disable and Destroy send an EMP front out from the aimed droid (brief 9.3); Stun hits the one droid.
	func _front() -> bool:
		return look_id != "droid_stun" and not target_only()

	func _radius() -> float:
		return maxf(area_radius(EMP_RADIUS), 1.0)

	func _speed() -> float:
		return maxf(EMP_SPEED, _radius() / 0.6)

	func _end_point() -> Vector3:
		var t := int(cast.target)
		if t >= 0:
			return kit.point(t, "chest")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "chest") + kit.facing(c, c) * 4.0

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "left", gather_s, {"motes": 10})
		glow_dur = gather_s
		glow = UTIL.glow_mesh(Color(1, 1, 1, 0))
		add_child(glow)
		after(maxf(gather_s - THREAD_S, 0.0), _start_thread)

	func _hand_glow(f: float) -> void:
		if glow == null or not is_instance_valid(glow):
			return
		var c := PALETTE.FORCE_RIM
		UTIL.set_glow(glow, kit.point(int(cast.caster), "lhand"), lerpf(0.03, 0.08, f), 0.5 * f, Color(c.r * 1.3, c.g * 1.3, c.b * 1.3))

	func _start_thread() -> void:
		if released or finished or thread_t >= 0.0:
			return
		thread = RIBBON.make(self, {"width": 0.03, "color": PALETTE.FORCE_CORE, "alpha": 0.8, "taper": "both"})
		thread_t = 0.0

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		if glow != null and is_instance_valid(glow):
			glow.queue_free()
			glow = null
		if thread != null and is_instance_valid(thread):
			thread.done()
		if target_only():
			# A script visual: only the crackle on the droid, no thread, glints or hand (ADR-0062 V4).
			for e in pending:
				_reach(int(e))
			pending.clear()
			after(0.8, finish)
			return
		var caster := int(cast.caster)
		var player := bool(cast.get("player", false))
		var hand: Vector3 = kit.point(caster, "lhand")
		var end := _end_point()
		# Two gold glints run along the thread the Force carries it by (light side; the ion on the droid is the result).
		for k in 2:
			LIGHT_PARTS.sparkle(self, hand.lerp(end, 0.3 + 0.35 * float(k)), {2: 2, 3: 2, 4: 3}, {"shape": "sphere", "radius": 0.05, "cone_deg": 40.0,
				"speed": Vector2(0.2, 0.5), "life_s": 0.4})
		if _front():
			var t := int(cast.target)
			centre = kit.feet(caster) if (area_on_caster(false) or t < 0) else kit.feet(t)
			front_t = 0.0
			var travel := _radius() / _speed()
			# The floor the EMP reaches (brief 11.0 rule 2), until the front has passed and faded.
			GROUND.area(self, centre, _radius(), {"hold_s": maxf(arm_hold_s(), travel + 0.4)})
			RINGS.ring(self, centre, {"radius_from": 0.5, "radius_to": _radius(), "grow_s": travel, "life_s": travel + 0.4, "width": 0.16,
				"color": PALETTE.FORCE_CORE, "alpha": 0.7, "tau": 0.15, "lift": 0.3})
			if MODERN_FX.tier >= MODERN_FX.FAST:
				# A refraction ring (a thin torus) riding the EMP front, the Force's grip closing on the machines; no cylinder.
				band = DISTORT.make(self, "torus", {"radius": 1.0, "inner": 0.05, "edge": PALETTE.FORCE_CORE, "edge_alpha": 0.5, "strength": 0.015,
					"body_glow": 0.03, "life": travel + 0.4, "tau": 0.15})
			# Sparse gold glints ride the ring's top edge; nothing on the droids.
			rim_glints = LIGHT_PARTS.sparkle(self, centre + Vector3(0.0, 0.6, 0.0), {2: 6, 3: 10, 4: 14}, {"shape": "ring", "radius": 0.5,
				"emit_s": travel, "cone_deg": 20.0, "speed": Vector2(0.2, 0.5), "life_s": 0.6})
			kit.lights.flash(centre + Vector3(0.0, 0.8, 0.0), PALETTE.FORCE_RIM, 2.0 if _destroy() else 1.5, 5.0, 0.0, FLASH_S * 0.5, FLASH_S * 2.0, player)
		else:
			kit.lights.flash(kit.point(caster, "lhand"), PALETTE.FORCE_RIM, 1.5, 4.0, 0.0, FLASH_S * 0.5, FLASH_S * 2.0, player)
		# The side's sparkle at the caster's hand (gold light, crimson dark, none universal).
		LIGHT_PARTS.sparkle(self, hand, {2: 4, 3: 6, 4: 8}, {"shape": "sphere", "radius": 0.15, "cone_deg": 80.0, "speed": Vector2(0.3, 0.8), "life_s": 0.8})
		for e in pending:
			_reach(int(e))
		pending.clear()
		after(MAX_DELAY_S + 0.7 if _front() else 0.8, finish)

	func update(dt: float) -> void:
		if not released and glow != null:
			glow_age += dt
			_hand_glow(clampf(glow_age / maxf(glow_dur, 0.05), 0.0, 1.0))
		if thread_t >= 0.0 and not released and is_instance_valid(thread):
			thread_t += dt
			var hand: Vector3 = kit.point(int(cast.caster), "lhand")
			var head := hand.lerp(_end_point(), clampf(thread_t / THREAD_S, 0.0, 1.0))
			thread.set_points(RIBBON.waver(hand, head, 0.04, 7.0, age, float(int(cast.caster)), 16))
		if front_t >= 0.0:
			front_t += dt
			var r := minf(0.5 + _speed() * front_t, _radius())
			if rim_glints != null and is_instance_valid(rim_glints) and rim_glints.has_method("set_ring_radius"):
				rim_glints.set_ring_radius(r)
			if is_instance_valid(band):
				band.global_position = centre + Vector3(0.0, 0.3, 0.0)
				band.scale = Vector3(r, r, r)
				band.set_fade(exp(-maxf(front_t - _radius() / _speed(), 0.0) / 0.15))

	func on_victim(entity: int) -> void:
		if entity == int(cast.caster) and not target_only() or burst.has(entity):
			return
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			return
		_reach(entity)

	func _reach(entity: int) -> void:
		if burst.has(entity):
			return
		burst[entity] = true
		var delay := 0.0
		var crawl_s := 0.5
		if _front():
			var d: Vector3 = kit.feet(entity) - centre
			d.y = 0.0
			delay = clampf(d.length() / _speed() - maxf(front_t, 0.0), 0.0, MAX_DELAY_S)
			crawl_s = 0.3
		if delay > 0.0:
			after(delay, func() -> void: _burst_now(entity, crawl_s))
		else:
			_burst_now(entity, crawl_s)

	func _burst_now(entity: int, crawl_s: float) -> void:
		if not finished and kit.alive(entity):
			ion_burst(entity, crawl_s)

	## Burst of ion on one creature (the EMP ring, the filaments, the sparks). `crawl_s` the filaments' length.
	## A droid that saved gets half the sparks and no lasting crawl; Destroy Droid sprays twice the sparks and
	## adds a 0.1 s white-teal core flash per droid (brief 9.3).
	func ion_burst(entity: int, crawl_s: float) -> void:
		var chest: Vector3 = kit.point(entity, "chest")
		var saved := resisted(entity)
		RINGS.ring(self, chest, {"radius_from": 0.15, "radius_to": 0.6, "grow_s": 0.12, "life_s": 0.5, "width": 0.07, "color": PALETTE.ION,
			"alpha": 0.85, "tau": 0.12, "lift": 0.0})
		if not saved:
			PARTS.crawl(self, entity, "ion", 6 if MODERN_FX.tier >= MODERN_FX.FAST else 3, crawl_s)
		var sparks: Dictionary = {2: 8, 3: 14, 4: 24}
		var mult := 2.0 if _destroy() else 1.0
		if saved:
			mult *= 0.5
		for k in sparks:
			sparks[k] = maxi(int(float(sparks[k]) * mult), 1)
		DUST.burst(self, chest, kit.particles(self, sparks), {"dir": Vector3.UP, "cone_deg": 100.0, "speed": Vector2(1.5, 3.5),
			"gravity": -6.0, "life_s": 0.35, "size": Vector2(0.015, 0.035), "color": PALETTE.ION, "blend": "add"})
		if _destroy() and not saved:
			kit.lights.flash(chest, Color(0.85, 1.0, 1.0), 1.2, 3.0, 0.0, 0.03, 0.1, false)

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		if glow != null and is_instance_valid(glow):
			glow.queue_free()
			glow = null
		finish()

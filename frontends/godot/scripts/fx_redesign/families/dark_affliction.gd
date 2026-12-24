# SPDX-License-Identifier: GPL-3.0-or-later
#
# Sickness family of the effects redesign (third pass 11.4):
# Slow, Affliction and Plague, a sickness that settles on the body. Every look here follows the arm
# (11.0 rule 1): a beam or tendril from the hand starts at the release and lasts `arm_hold_s()`.
# What the power leaves on the target lasts the effect's own hold (on_hold .. on_hold_end).
#
# * Slow (one colour story: Force blue, with the dark side's ink): time dragging. A late, pale copy of
#   the body trails its motion (the afterimage), a muted shell with a little ink dulls the body, heavy
#   motes sink slowly off it, and a ring of tick marks on the floor winds down to the end of the effect.
# * Affliction and Plague (reimagined): a dark tendril sinks into the chest (the arm hold), then
#   black-crimson veins creep over the body itself (a shell of twins of the creature's own meshes,
#   families/_affliction_parts.gd and shaders/fx_veins.gdshader), thin ink smoke seeps off it, and each
#   damage tick pulses the veins. Plague is stronger (thicker veins, more smoke) and sheds drifting
#   ink spores.
# * Area (11.0 rule 2): a power with an area marks the floor it reaches (fx_ground_area.gd).
# * Rule 10.2: while something else envelops the creature the body shells hide (the parts check
#   `kit.envelops(entity, look)`).
#
# The lasting look the core adds (`status_slow`, `status_poison`, `status_weakened`) is unchanged. Keyed
# by the profile's constant names; no row numbers.
extends "res://scripts/fx_redesign/fx_family.gd"

const LOOK := preload("res://scripts/fx_redesign/fx_look.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_dark_parts.gd")
const SICK := preload("res://scripts/fx_redesign/families/_affliction_parts.gd")

const MAX_LASTING := 6
const FADE_S := 0.15       # a beam fades within this once the arm is down


func id() -> String:
	return "dark_affliction"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_SLOW": "slow",
		"FORCE_POWER_AFFLICTION": "affliction",
		"FORCE_POWER_PLAGUE": "plague",
	}


## (ADR-0062 V4) A script affliction with no cast behind it: the sap on the creature, no hand or tendril.
func row_looks() -> Dictionary:
	return {"VFX_PRO_AFFLICT": {"look": "affliction", "power": "FORCE_POWER_AFFLICTION"}}


func claim_radius(_look: String) -> float:
	return 0.0   # the core's own area (look.area_radius) decides the reach; the runner takes the larger


## Slow draws its own muted blue shell, so the core's slow and weakened status looks stand down while it holds
## (no red halo on top of the blue one).
func replaces_status_looks(look: String) -> PackedStringArray:
	return PackedStringArray(["slow", "weakened"]) if look == "slow" else PackedStringArray()


## Affliction poisons its victim (it should look poisoned): the poison status look the
## core gives Plague's victims is drawn on Affliction's while it holds them.
func adds_status_looks(look: String) -> PackedStringArray:
	return PackedStringArray(["poison"]) if look == "affliction" else PackedStringArray()


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"slow":
			return SlowLook.new()
		"affliction", "plague":
			return ToxinLook.new()
	return null


# ---------------------------------------------------------------- shared

class SicknessBase extends "res://scripts/fx_redesign/fx_look.gd":
	var gather: Node3D
	var curl: Node
	var release_age := -1.0
	var landed := {}       # entity -> true: it was hit (a victim, or the target)
	var threaded := {}
	var resolved := {}     # entity -> true: its resisted read or its landing already played
	var holding := {}      # entity -> record of its lasting parts
	var ground: Node = null
	var kept := {}         # entity -> true: a row look whose visual lasts (ADR-0062 V4)

	func on_gather(gather_s: float) -> void:
		var caster := int(cast.caster)
		gather = GATHER.start(self, caster, gather_preset(), "left", gather_s, {"blob_from": 0.1, "blob_to": 0.18, "motes": 8})
		curl = PARTS.hand_curl(self, caster, "lhand", gather_s, 8, _curl_extra())

	func _curl_extra() -> Dictionary:
		return {}

	func on_release() -> void:
		super.on_release()
		release_age = age
		if gather != null and is_instance_valid(gather):
			gather.release()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		var t := int(cast.target)
		if t >= 0 and t != int(cast.caster) and kit.alive(t):
			_beam(t)
		for e in landed.keys():
			_beam(int(e))
		_mark_ground()

	## The beam of one victim, from the release for what is left of the arm hold.
	func _beam(entity: int) -> void:
		if not released or threaded.has(entity) or not kit.alive(entity):
			return
		threaded[entity] = true
		var left := maxf(arm_hold_s() - (age - release_age), 0.25)
		_make_beam(entity, left)

	func _make_beam(_entity: int, _left: float) -> void:
		pass

	## Rule 11.0.2: the floor the power reaches.
	func _mark_ground() -> void:
		var r := area_radius(0.0)
		if r <= 0.0:
			return
		var at := Vector3.ZERO
		var caster := int(cast.caster)
		var t := int(cast.target)
		if area_on_caster(false) and kit.alive(caster):
			at = kit.feet(caster)
		elif t >= 0 and kit.alive(t):
			at = kit.feet(t)
		elif cast.get("location") is Vector3:
			at = cast.location
		else:
			at = kit.feet(caster)
		ground = GROUND.area(self, at, r, {"hold_s": -1.0})

	func on_victim(entity: int) -> void:
		if (entity == int(cast.caster) and not target_only()) or not kit.alive(entity):
			return
		landed[entity] = true
		if target_only():
			# No caster: the sickness settles on the body for the arm hold, or for as long as the visual lasts.
			if not holding.has(entity) and holding.size() < MAX_LASTING:
				holding[entity] = _start_lasting(entity, arm_hold_s())
				after(arm_hold_s(), func() -> void:
					if not kept.has(entity):
						on_hold_end(entity))
			return
		_beam(entity)

	func on_hold(entity: int, seconds: float) -> void:
		if target_only():
			kept[entity] = true
		if (entity == int(cast.caster) and not target_only()) or not kit.alive(entity) or resisted(entity):
			return
		landed[entity] = true
		var rec: Variant = holding.get(entity)
		if rec != null:
			_refresh(entity, rec, seconds)
			return
		if holding.size() >= MAX_LASTING:
			kit.count("afflictions_refused")
			return
		holding[entity] = _start_lasting(entity, seconds)

	func _refresh(_entity: int, _rec: Dictionary, _seconds: float) -> void:
		pass

	func _start_lasting(_entity: int, _seconds: float) -> Dictionary:
		return {}

	func _stop_lasting(_entity: int, _rec: Dictionary) -> void:
		pass

	func on_hold_end(entity: int) -> void:
		var rec: Variant = holding.get(entity)
		if rec != null:
			_stop_lasting(entity, rec)
			holding.erase(entity)

	## The look ends once the arm is down and nothing is held.
	func update(_dt: float) -> void:
		if released and not finished and holding.is_empty() and age >= release_age + arm_hold_s() + 0.25:
			_end_all()

	func _end_all() -> void:
		if ground != null and is_instance_valid(ground):
			ground.stop()
		finish()

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		if curl != null and is_instance_valid(curl):
			curl.stop()
		for e in holding.keys():
			_stop_lasting(int(e), holding[e])
		holding.clear()
		_end_all()

	func kill() -> void:
		super.kill()

	## The look has held the floor area for as long as anything is held; with nothing held it ends.
	func on_pulse(entity: int) -> void:
		var rec: Variant = holding.get(entity)
		if rec != null:
			_pulse(entity, rec)

	func _pulse(_entity: int, _rec: Dictionary) -> void:
		pass

	## Particles alive at once for a lasting stream of `by_tier` counts; 0 at tier 1.
	func _alive(by_tier: Dictionary) -> int:
		return int(kit.particles(self, by_tier))


# ---------------------------------------------------------------- Slow (11.4)

class SlowLook extends SicknessBase:
	## Time dragging: a thin Force-blue thread from the hand to the head for the arm hold, a deep-blue
	## outer edge, no other colour.
	func _make_beam(entity: int, left: float) -> void:
		var caster := int(cast.caster)
		PARTS.tendril(self, func() -> Vector3: return kit.point(caster, "lhand"),
			func() -> Vector3: return kit.point(entity, "head"),
			{"travel_s": 0.15, "hold_s": maxf(left - 0.15 - FADE_S, 0.05), "fade_s": FADE_S, "width": 0.02, "amp": 0.05, "seed": float(entity),
				"edge": PALETTE.FORCE_DEEP})

	## The haze of the mind: a small ink cloud at the head (dark side). `sideways`: it disperses to both
	## sides instead of settling (a resisted Slow).
	func _haze(entity: int, sideways: bool) -> void:
		if not PARTS.dark(self):
			return
		var head: Vector3 = kit.point(entity, "head")
		var n: int = int(kit.particles(self, {2: 10, 3: 14, 4: 14}))
		if not sideways:
			INK.puffs(self, head, n, PARTS.ink_edge({"shape": "sphere", "radius": 0.12, "dir": Vector3.DOWN, "cone_deg": 60.0, "speed": Vector2(0.0, 0.15),
				"gravity": 0.0, "life_s": 0.35, "size": Vector2(0.08, 0.16), "edge2_amount": 0.0}))
			return
		var side: Vector3 = kit.facing(entity, int(cast.caster)).cross(Vector3.UP)
		side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
		for s in [1.0, -1.0]:
			INK.puffs(self, head, maxi(n / 2, 1), PARTS.ink_edge({"shape": "sphere", "radius": 0.1, "dir": side * s, "cone_deg": 50.0, "speed": Vector2(0.6, 1.2),
				"gravity": 0.0, "damping": 0.5, "life_s": 0.45, "size": Vector2(0.06, 0.13), "edge2_amount": 0.0}))

	## Resisted: the thread, and the haze disperses sideways; nothing settles.
	func on_save(entity: int, result: String) -> void:
		if result == "Failed" or entity == int(cast.caster) or resolved.has(entity) or not kit.alive(entity):
			return
		resolved[entity] = true
		landed[entity] = true
		_beam(entity)
		_haze(entity, true)

	func on_victim(entity: int) -> void:
		super.on_victim(entity)
		if entity == int(cast.caster) or resolved.has(entity) or not kit.alive(entity) or resisted(entity):
			return
		resolved[entity] = true
		_haze(entity, false)

	func _start_lasting(entity: int, seconds: float) -> Dictionary:
		var dark := PARTS.dark(self)
		var slate: Color = PALETTE.SLOW_SLATE
		var parts: Array = []
		# Muted: a dim blue-grey shell with a little ink, sinking slowly (flow runs down).
		var aura: Node = AURA.start(self, entity, {"color": PALETTE.FORCE_DEEP.lerp(slate, 0.5), "color_high": PALETTE.FORCE_DEEP.lerp(slate, 0.35),
			"rim_color": PALETTE.FORCE_RIM.lerp(slate, 0.4), "accent": PALETTE.FORCE_RIM, "intensity": 0.8, "fill": 0.1, "rim_power": 1.8, "breakup": 0.5,
			"flow": -0.06, "glints": 0.0, "ink": 0.55 if dark else 0.0, "fade_in": 0.4, "fade_out": 0.5})
		if aura != null:
			parts.append(aura)
		# The afterimage: late copies of the body (a second, fainter one from tier 3).
		var g1: Node = SICK.ghost(self, entity, {"scale": 1.0, "fade_in": 0.3, "fade_out": 0.5})
		if g1 != null:
			parts.append(g1)
		if MODERN_FX.tier >= MODERN_FX.FULL:
			var g2: Node = SICK.ghost(self, entity, {"scale": 2.0, "intensity": 0.5, "fill": 0.2, "fade_in": 0.4, "fade_out": 0.5})
			if g2 != null:
				parts.append(g2)
		# The clock at the feet, winding down.
		var clock: Node = SICK.clock(self, entity, seconds)
		parts.append(clock)
		var rec := {"parts": parts, "clock": clock, "emitters": []}
		# Heavy motes sinking off the body.
		var alive := _alive({2: 10, 3: 16, 4: 16})
		if alive > 0:
			var life := 2.0
			var span := minf(seconds if seconds > 0.0 else 12.0, 30.0)
			var m := DUST.burst(self, kit.point(entity, "chest"), ceili(float(alive) * span / life), {"shape": "sphere", "radius": 0.32, "dir": Vector3.DOWN,
				"cone_deg": 50.0, "speed": Vector2(0.02, 0.12), "gravity": -0.12, "damping": 0.3, "life_s": life, "emit_s": span, "size": Vector2(0.02, 0.045),
				"color": PALETTE.FORCE_RIM, "blend": "add"})
			if m != null:
				m.follow = func() -> Vector3: return kit.point(entity, "chest") + Vector3(0.0, 0.25, 0.0)
				rec.emitters.append(m)
		# The dark side's ink: thin wisps sinking, edged in Force blue.
		if dark:
			var wisps := _alive({2: 4, 3: 6, 4: 6})
			var s := INK.stream(self, wisps, INK.wisp_opts({"shape": "sphere", "radius": 0.25, "dir": Vector3.DOWN, "cone_deg": 60.0, "speed": Vector2(0.03, 0.12),
				"gravity": -0.1, "damping": 0.6, "life_s": 1.6, "size": Vector2(0.05, 0.11), "alpha": 0.45, "erode": 0.5, "edge": PALETTE.FORCE_CORE,
				"edge_amount": 0.4, "edge2_amount": 0.0}))
			if s != null:
				s.follow = func() -> Vector3: return kit.point(entity, "chest")
				rec.emitters.append(s)
		return rec

	func _refresh(_entity: int, rec: Dictionary, seconds: float) -> void:
		var c: Variant = rec.get("clock")
		if c != null and is_instance_valid(c):
			c.set_hold(seconds)

	func _stop_lasting(_entity: int, rec: Dictionary) -> void:
		for p in rec.get("parts", []):
			if is_instance_valid(p):
				p.end()
		for e in rec.get("emitters", []):
			if is_instance_valid(e):
				e.stop()


# ---------------------------------------------------------------- Affliction and Plague (11.4)

class ToxinLook extends SicknessBase:
	func _plague() -> bool:
		return look_id == "plague"

	func _curl_extra() -> Dictionary:
		return {"edge2": PALETTE.DARK_CRIMSON}

	## A dark tendril from the hand that sinks into the chest, for the arm hold.
	func _make_beam(entity: int, left: float) -> void:
		var caster := int(cast.caster)
		SICK.sink_tendril(self, func() -> Vector3: return kit.point(caster, "lhand"),
			func() -> Vector3: return kit.point(entity, "chest"), maxf(left - 0.18 - FADE_S, 0.05),
			{"travel_s": 0.18, "fade_s": FADE_S, "width": 0.065 if _plague() else 0.045, "seed": float(entity)})

	## Resisted Affliction: the tendril, then a splash of ink on the body that drips off in 0.3 s; no
	## veins. Plague has no resisted read: it always lands.
	func on_save(entity: int, result: String) -> void:
		if _plague() or result == "Failed" or entity == int(cast.caster) or resolved.has(entity) or not kit.alive(entity):
			return
		resolved[entity] = true
		landed[entity] = true
		_beam(entity)
		var n: int = int(kit.particles(self, {2: 8, 3: 12, 4: 12}))
		if PARTS.dark(self):
			INK.puffs(self, kit.point(entity, "chest"), n, PARTS.ink_edge({"shape": "sphere", "radius": 0.15, "speed": Vector2(0.2, 0.6), "gravity": -2.5, "dir": Vector3.DOWN,
				"cone_deg": 120.0, "life_s": 0.3, "size": Vector2(0.06, 0.14), "body": PARTS.BILE_INK, "edge2": PARTS.BILE_EDGE, "edge2_amount": 0.9}))

	func _start_lasting(entity: int, seconds: float) -> Dictionary:
		var mul := 2 if _plague() else 1
		var veins: Node = SICK.veins(self, entity, {"strength": 1.6 if _plague() else 1.0, "creep_s": 1.4 if _plague() else 1.8, "fade_in": 0.2, "fade_out": 0.7})
		var rec := {"veins": veins, "emitters": []}
		# Thin ink smoke seeping off the body (dark side).
		var wisps := _alive({2: 5 * mul, 3: 8 * mul, 4: 8 * mul}) if PARTS.dark(self) else 0
		if wisps > 0:
			var s := INK.stream(self, wisps, INK.wisp_opts({"shape": "sphere", "radius": 0.24, "dir": Vector3.UP, "cone_deg": 120.0, "speed": Vector2(0.05, 0.2),
				"gravity": 0.06, "damping": 0.7, "life_s": 1.3, "size": Vector2(0.04, 0.1), "alpha": 0.5, "erode": 0.5, "edge": PALETTE.DARK_CRIMSON,
				"edge_amount": 0.5, "edge_hdr": 1.0, "edge2_amount": 0.0}))
			if s != null:
				s.follow = func() -> Vector3: return kit.point(entity, "chest")
				rec.emitters.append(s)
		# Plague sheds drifting ink spores.
		if _plague():
			var alive := _alive({2: 10, 3: 16, 4: 16})
			if alive > 0:
				var life := 2.4
				var span := minf(seconds if seconds > 0.0 else 12.0, 30.0)
				var sp := DUST.burst(self, kit.point(entity, "chest"), ceili(float(alive) * span / life), {"shape": "sphere", "radius": 0.4, "dir": Vector3.UP,
					"cone_deg": 160.0, "speed": Vector2(0.05, 0.25), "gravity": 0.04, "damping": 0.4, "life_s": life, "emit_s": span, "size": Vector2(0.015, 0.035),
					"color": Color(0.09, 0.02, 0.04) if PARTS.dark(self) else PALETTE.FORCE_RIM, "blend": "mix" if PARTS.dark(self) else "add"})
				if sp != null:
					sp.follow = func() -> Vector3: return kit.point(entity, "chest")
					rec.emitters.append(sp)
		return rec

	func _stop_lasting(_entity: int, rec: Dictionary) -> void:
		var v: Variant = rec.get("veins")
		if v != null and is_instance_valid(v):
			v.end()
		for e in rec.get("emitters", []):
			if is_instance_valid(e):
				e.stop()

	## Each damage tick pulses the veins and puffs a little ink.
	func _pulse(entity: int, rec: Dictionary) -> void:
		var v: Variant = rec.get("veins")
		if v != null and is_instance_valid(v):
			v.pulse()
		if not PARTS.dark(self):
			return
		var n: int = int(kit.particles(self, {2: 3, 3: 5, 4: 5}))
		INK.puffs(self, kit.point(entity, "chest"), n, PARTS.ink_edge({"shape": "sphere", "radius": 0.2, "speed": Vector2(0.1, 0.3), "gravity": 0.0, "dir": Vector3.UP,
			"cone_deg": 160.0, "life_s": 0.5, "size": Vector2(0.05, 0.1), "edge": PALETTE.DARK_CRIMSON, "edge2_amount": 0.0}))

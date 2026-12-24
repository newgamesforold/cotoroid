# SPDX-License-Identifier: GPL-3.0-or-later
#
# Healing family of the effects redesign: Cure and Heal, both
# party-wide (the look only on members the core healed; droids get none). Redone in the language other action RPGs
# use for a heal: soft light falling onto the creature, a warm glow on the body that swells and fades, a soft flash
# at the chest, a few sparkles lifting off. No rings, no columns (rule 10.4).
# The caster gathers in both palms (the side's gather). At the release every creature the core's effects land on
# gets its own (Heal is party-wide):
#   * a shower: gold and white motes (a light-side power; blue-white for one of no side) falling from about 2 m
#     above the head, gently, down across the body, with a few Force-blue motes among them (brief 1.2a: the Force
#     is blue, the heal's heart gold);
#   * the glow: a gold-white body-mesh shell (fx_body_aura.gd on the creature's own meshes) that swells in 0.55 s
#     and fades by 2.0 s, with gold glints; it hides while something else surrounds the creature (rule 10.2);
#   * a soft flash at the chest (one big soft puff of light, plus the pooled light) and a few sparkles rising off;
#   * Cure is smaller (about half the motes, a smaller glow and flash) and draws a dark wisp of sickness out of
#     the body that rises, thins and dissolves (normal-blended ink, the one dark note).
# A power with an area marks the ground at its centre (rule 11.0.2). Tier 1: the glow and the pooled light only (no
# particles); tiers 2+ add the shower, the flash puff, the sparkles and (Cure) the wisp; tier 4 a pooled light per
# healed creature (the pool allows 4), below that one light for the cast.
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")

## The glow swells to its peak and starts to fade (seconds from the creature's bless).
const GLOW_PEAK_S := 0.55
const GLOW_FADE_S := 1.0
const END_S := 2.0
const SHOWER_S := 0.9
## Late victims (an effect landing a few ticks after the release) still get their heal.
const LATE_S := 0.6


func id() -> String:
	return "light_heal"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_HEAL": "heal",
		"FORCE_POWER_CURE": "cure",
	}


func row_looks() -> Dictionary:
	return {
		"VFX_IMP_HEAL": {"look": "heal", "power": "FORCE_POWER_HEAL"},
		"VFX_IMP_CURE": {"look": "cure", "power": "FORCE_POWER_CURE", "causes": ["FORCE_POWER_CURE"]},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"heal":
			return HealLook.new(false)
		"cure":
			return HealLook.new(true)
	return null


class HealLook extends "res://scripts/fx_redesign/fx_look.gd":
	var cure := false
	var gather: Node3D
	var pending: Array = []
	var recs := {}
	var lit := false

	func _init(is_cure := false) -> void:
		cure = is_cure

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "both", gather_s, {"motes": 10})

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		for e in pending:
			_bless(int(e))
		pending.clear()
		var r := area_radius(0.0)
		if r > 0.0:
			var c := int(cast.caster) if area_on_caster(true) else (int(cast.target) if int(cast.target) >= 0 else int(cast.caster))
			GROUND.area(self, kit.feet(c), r)
		after(LATE_S, finish)

	func on_victim(entity: int) -> void:
		if not released:
			if not pending.has(entity):
				pending.append(entity)
			return
		_bless(entity)

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		finish()

	## The side's colours for the heal: [gold, white, glow low, glow high]. A power of no side is Force blue and
	## blue-white (no gold, brief 1.2a).
	func _colours() -> Array:
		if PARTS.is_light(self):
			return [PALETTE.LIGHT_HEART, PALETTE.LIGHT_WHITE, PALETTE.LIGHT_HEART, PALETTE.LIGHT_WHITE]
		return [PALETTE.FORCE_RIM, PALETTE.FORCE_RIM.lerp(Color.WHITE, 0.4), PALETTE.FORCE_CORE, PALETTE.FORCE_RIM]

	func _bless(e: int) -> void:
		if e < 0 or recs.has(e) or not kit.alive(e):
			return
		var body_h: float = PARTS.body_height(kit, e)
		var s := body_h / 1.8
		var col := _colours()
		var gold: Color = col[0]
		var white: Color = col[1]
		var chest: Vector3 = kit.point(e, "chest")
		var scale_c := 0.55 if cure else 1.0

		# The glow on the body: gold-white, swelling and fading, with gold glints.
		var aura: Variant = AURA.start(self, e, {"mask": "whole", "color": col[2], "color_high": col[3], "rim_color": white, "rim_power": 1.7, "fill": 0.16,
			"breakup": 0.3, "flow": 0.35, "glints": 0.8, "accent": gold, "side": side(), "intensity": 0.0, "gain": 0.95 * (0.8 if cure else 1.0),
			"fade_in": 0.2, "fade_out": 0.5, "grow": 0.02})

		# The shower: motes fall from about 2 m above the head, across the body.
		var total: int = kit.particles(self, {2: 8 if cure else 16, 3: 12 if cure else 26, 4: 16 if cure else 36})
		var top := body_h + 0.45 * s
		var shower: Array = []
		if total > 0:
			var blue_n := maxi(total / 5, 1)
			var white_n := maxi(total / 4, 1)
			var gold_n := maxi(total - blue_n - white_n, 1)
			var rad := (0.3 if cure else 0.42) * s
			for spec in [[gold_n, gold, Vector2(0.022, 0.05)], [white_n, white, Vector2(0.03, 0.07)], [blue_n, PALETTE.FORCE_RIM, Vector2(0.015, 0.035)]]:
				var em: Variant = DUST.burst(self, kit.feet(e) + Vector3(0.0, top, 0.0), int(spec[0]), {"shape": "sphere", "radius": rad, "dir": Vector3.DOWN,
					"cone_deg": 20.0, "speed": Vector2(0.4, 0.8), "gravity": -0.5, "damping": 0.2, "life_s": 1.8, "emit_s": SHOWER_S,
					"size": spec[2], "color": spec[1], "blend": "add"})
				if em != null:
					em.follow = func() -> Vector3: return kit.feet(e) + Vector3(0.0, top, 0.0)
					shower.append(em)

		# The soft flash at the chest: one big soft puff of light, and the pooled light.
		if kit.particles(self, {2: 1}) > 0:
			DUST.burst(self, chest, 1, {"dir": Vector3.UP, "speed": Vector2(0.0, 0.0), "gravity": 0.0, "life_s": 0.55,
				"size": Vector2(0.9, 1.0) * scale_c * s, "color": PALETTE.hdr(white, 0.55), "blend": "add"})
		if MODERN_FX.tier >= MODERN_FX.ULTRA or not lit:
			lit = true
			PARTS.flash(self, chest, gold, 0.9 * scale_c, 3.5, 0.35, END_S)

		# A few sparkles rising off the body.
		var sp: int = kit.particles(self, {2: 2 if cure else 4, 3: 4 if cure else 8, 4: 6 if cure else 11})
		if sp > 0:
			var em2: Variant = DUST.burst(self, chest, sp, {"shape": "sphere", "radius": 0.24 * s, "dir": Vector3.UP, "cone_deg": 50.0, "speed": Vector2(0.35, 0.8),
				"gravity": 0.2, "life_s": 1.3, "emit_s": 0.8, "size": Vector2(0.012, 0.03), "color": white, "blend": "add"})
			if em2 != null:
				em2.follow = func() -> Vector3: return kit.point(e, "chest") if kit.alive(e) else chest

		# Cure draws the sickness out: a dark wisp that rises from the chest, thins and dissolves.
		if cure:
			var w: int = kit.particles(self, {2: 3, 3: 5, 4: 7})
			if w > 0:
				INK.puffs(self, chest, w, INK.wisp_opts({"shape": "sphere", "radius": 0.14 * s, "dir": Vector3.UP, "cone_deg": 70.0, "speed": Vector2(0.15, 0.4),
					"gravity": 0.12, "damping": 0.9, "life_s": 1.2, "emit_s": 0.5, "size": Vector2(0.08, 0.17), "alpha": 0.55, "erode": 0.65,
					"edge": PALETTE.FORCE_CORE, "edge_amount": 0.25, "edge_hdr": 1.0}))

		recs[e] = {"t": 0.0, "aura": aura, "shower": shower, "ended": false}

	func update(dt: float) -> void:
		for e in recs.keys():
			var rec: Dictionary = recs[e]
			var t := float(rec.t) + dt
			rec["t"] = t
			var aura: Variant = rec.aura
			if is_instance_valid(aura):
				# Swells to its peak, then fades by END_S.
				var swell := smoothstep(0.0, GLOW_PEAK_S, t) * (1.0 - smoothstep(GLOW_PEAK_S, GLOW_PEAK_S + GLOW_FADE_S, t))
				aura.level = swell
				if t >= END_S and not bool(rec.ended):
					rec["ended"] = true
					aura.end(0.2)
			if t >= END_S + 0.3:
				recs.erase(e)

	## Heal also clears poison (brief 9.10): on a member whose poison the core removes, the poison look dissolves upward
	## with a gold lift (12 light_heart motes from the chest; blue-white for a power of no side).
	func on_cure_poison(entity: int) -> void:
		if cure or entity < 0 or not kit.alive(entity):
			return
		PARTS.sparkle(self, kit.point(entity, "chest"), {2: 6, 3: 12, 4: 12}, {"shape": "sphere", "radius": 0.2, "cone_deg": 25.0,
			"speed": Vector2(0.5, 0.9), "life_s": 1.0, "emit_s": 0.4, "universal": true})

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Suppression family of the effects redesign (universal: blue
# only, no accent): Force Suppression and Force Breach. Both read as a DEBUFF: what protects the target is torn
# off it (the language other games use for a dispel or a buff strip: a hostile grip, the protective glow
# peeled away in shards that fall, motion downward). The caster gathers in G-blue on the right hand.
#   Release (the core's impact tick): a tether of Force from the hand to the target's chest for the arm hold
#   (`arm_hold_s()`, brief 11 rule 1) and 0.15 s more to fade; a Force grip falls on the target (thin curved
#   fingers of Force, a comet each, that descend from above the head and close round the upper body, then
#   clench); the target's own protective glow shows (a pale shell on the body's own meshes,
#   `_suppress_parts.gd`, hidden while something else surrounds the creature) and is then stripped away from the
#   head down by a tear line with a hot seam, a rain of shards (tumbling slivers) breaking off along the line
#   and falling, plus fine glimmer dust sinking.
#   Suppression: a plain glow, peeled in 0.7 s, three or four fingers.
#   Breach, harder: five fingers, a brighter shell over which cracks run (cellular, white-hot) for 0.6 s
#   before the whole shell shatters in 0.28 s, half again as many shards, a dust puff at the feet.
# A power with an area marks the ground (rule 11.0.2). When the target resisted (or the core removed nothing) the
# grip slips off: no shell, no shards. The removal itself is the core's: the creature's lasting looks follow its
# `EffectRemoved` events, this file only draws the tearing.
# Tiers: 1 the grip, the shell (no cracks) and 6 shards (CPU); 2+ cracks, dust and more shards.
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const GROUND := preload("res://scripts/fx_redesign/fx_ground_area.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const SUP := preload("res://scripts/fx_redesign/families/_suppress_parts.gd")

const FALL_S := 0.28
const FINGER_PTS := 16
const TETHER_FADE_S := 0.15


func id() -> String:
	return "light_suppress"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_SUPRESS_FORCE": "suppression",
		"FORCE_POWER_FORCE_BREACH": "breach",
	}


func row_looks() -> Dictionary:
	return {
		"VFX_IMP_FORCE_BREACH": {"look": "breach", "power": "FORCE_POWER_FORCE_BREACH"},
		"VFX_IMP_SUPPRESS_FORCE": {"look": "suppression", "power": "FORCE_POWER_SUPRESS_FORCE"},
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"suppression":
			return SuppressLook.new(false)
		"breach":
			return SuppressLook.new(true)
	return null


class SuppressLook extends "res://scripts/fx_redesign/fx_look.gd":
	var breach := false
	var gather: Node3D
	var fingers: Array = []        # {rib, ang}
	var tether: Variant = null
	var shell: Variant = null
	var shards: Variant = null
	var t := -1.0                  # seconds since the release
	var strip_start := 0.32
	var strip_s := 0.7
	var crack_from := 0.1
	var crack_to := 0.7
	var body_h := 1.8
	var slipped := false
	var started_strip := false
	var finger_alpha := 0.0
	var tgt := -1
	## Set when the core removed nothing (brief 9.14): the grip slips off, a clean miss.
	var clean_miss := false

	func _init(is_breach := false) -> void:
		breach = is_breach
		if breach:
			strip_start = 0.72
			strip_s = 0.28

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "left", gather_s, {"motes": 8})

	func _end_point() -> Vector3:
		var tg := int(cast.target)
		if tg >= 0:
			return kit.point(tg, "chest")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.0, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "chest") + kit.facing(c, c) * 5.0

	func _feet() -> Vector3:
		if tgt >= 0:
			return kit.feet(tgt)
		var e := _end_point()
		return Vector3(e.x, e.y - 1.0, e.z)

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		tgt = int(cast.target)
		t = 0.0
		if tgt >= 0:
			body_h = PARTS.body_height(kit, tgt)
		slipped = clean_miss or (tgt >= 0 and resisted(tgt))
		var end := _end_point()
		PARTS.flash(self, end, PALETTE.FORCE_RIM, 1.2, 3.5, 0.15, 0.6)
		_make_tether()
		_make_fingers()
		if not slipped and tgt >= 0:
			var is_hard := breach
			shell = SUP.shell(self, tgt, {"level": 1.15 if is_hard else 0.9, "cracks": 4.0 if (is_hard and MODERN_FX.tier >= MODERN_FX.FAST) else 0.0,
				"fade_in": 0.12, "fade_out": 0.12})
		var r := area_radius(0.0)
		if r > 0.0:
			var c := int(cast.caster) if area_on_caster(false) else (tgt if tgt >= 0 else int(cast.caster))
			GROUND.area(self, kit.feet(c), r)
		after(strip_start + strip_s + 1.0, finish)

	func _make_tether() -> void:
		# A script visual has no caster hand to tether from (ADR-0062 V4).
		if target_only():
			return
		tether = RIBBON.make(self, {"blend": "add", "width": 0.04, "color": PALETTE.FORCE_RIM, "alpha": 0.6, "taper": "both", "streaks": 0.3, "scroll": 2.0})

	func _make_fingers() -> void:
		var n := 5 if breach else (3 if MODERN_FX.tier <= MODERN_FX.LOW else 4)
		for k in n:
			var rib: Variant = RIBBON.make(self, {"blend": "add", "width": 0.085 if breach else 0.06, "color": PALETTE.FORCE_RIM, "alpha": 0.0, "taper": "both"})
			fingers.append({"rib": rib, "ang": float(k) * TAU / float(n) + 0.3})

	## A finger's curve: from above the head, spreading out and curling in round the upper body.
	func _finger_points(ang: float, head_u: float, tail_u: float, clench: float) -> PackedVector3Array:
		var s := body_h / 1.8
		var feet := _feet()
		var top_y := feet.y + body_h + 0.9 * s
		var low_y := feet.y + body_h * 0.38
		var r_end := 0.34 * s * clench
		var pts := PackedVector3Array()
		for i in FINGER_PTS:
			var u := lerpf(tail_u, head_u, float(i) / float(FINGER_PTS - 1))
			var e := u * u * (3.0 - 2.0 * u)
			var r := lerpf(0.95 * s, r_end, e)
			var a := ang + u * 0.7
			pts.append(Vector3(feet.x + cos(a) * r, lerpf(top_y, low_y, u), feet.z + sin(a) * r))
		return pts

	## The target's protective glow (shell) strips from the head down along a tear line; shards break off it.
	func _begin_strip() -> void:
		started_strip = true
		if shell == null or slipped:
			return
		var n: int = kit.particles(self, {1: 6 if not breach else 8, 2: 14 if not breach else 22, 3: 22 if not breach else 34, 4: 28 if not breach else 44})
		if n > 0:
			shards = SUP.shards(self, n, {"entity": tgt, "color": PALETTE.FORCE_RIM.lerp(Color.WHITE, 0.25), "start_at": 0.0, "spread_s": strip_s,
				"top_m": body_h, "bottom_m": 0.1, "radius": 0.28 * body_h / 1.8, "size": 0.09 if breach else 0.07, "life_s": 0.75, "gravity": -6.0})
		var d: int = kit.particles(self, {2: 8 if not breach else 14, 3: 14 if not breach else 22, 4: 20 if not breach else 30})
		if d > 0:
			var dust: Variant = DUST.burst(self, kit.point(tgt, "chest"), d, {"shape": "sphere", "radius": 0.3, "dir": Vector3.DOWN, "cone_deg": 100.0,
				"speed": Vector2(0.15, 0.5), "gravity": -2.0, "life_s": 0.9, "emit_s": strip_s, "size": Vector2(0.015, 0.035), "color": PALETTE.FORCE_RIM, "blend": "add"})
			if dust != null:
				dust.follow = func() -> Vector3: return kit.point(tgt, "chest") if kit.alive(tgt) else _end_point()
		if breach:
			var p: int = kit.particles(self, {2: 6, 3: 10, 4: 14})
			if p > 0:
				DUST.burst(self, _feet() + Vector3(0.0, 0.05, 0.0), p, {"shape": "ring", "radius": 0.35, "dir": Vector3.UP, "cone_deg": 100.0, "speed": Vector2(0.8, 1.6),
					"gravity": -2.5, "life_s": 0.5, "size": Vector2(0.07, 0.14), "color": PALETTE.DUST})
			PARTS.flash(self, kit.point(tgt, "chest") if kit.alive(tgt) else _end_point(), Color.WHITE.lerp(PALETTE.FORCE_RIM, 0.5), 1.4, 3.5, 0.12, 0.4)

	func update(dt: float) -> void:
		if t < 0.0:
			return
		t += dt
		var tr: Variant = tether
		if is_instance_valid(tr):
			var hold := arm_hold_s()
			if t >= hold + TETHER_FADE_S:
				tr.done()
				tether = null
			else:
				var a: Vector3 = kit.point(int(cast.caster), "lhand")
				var b: Vector3 = _end_point()
				tr.set_points(RIBBON.waver(a, b, 0.05, 6.0, t, 1.3, 20))
				tr.set_alpha(0.6 * (1.0 - smoothstep(hold, hold + TETHER_FADE_S, t)))
		_update_fingers()
		if shell != null and is_instance_valid(shell):
			if breach and not started_strip:
				shell.set_crack(smoothstep(crack_from, crack_to, t))
			if not started_strip and t >= strip_start:
				_begin_strip()
			if started_strip:
				var f := clampf((t - strip_start) / strip_s, 0.0, 1.0)
				shell.set_strip(lerpf(body_h + 0.1, -0.15, f))
				if f >= 1.0 and not shell.ending:
					shell.end()
		elif not started_strip and t >= strip_start:
			started_strip = true

	func _update_fingers() -> void:
		var end_t := strip_start + strip_s if not slipped else FALL_S + 0.25
		var fall := clampf(t / FALL_S, 0.0, 1.0)
		var head_u := 1.0 - pow(1.0 - fall, 2.0)
		var tail_u := maxf(head_u - 0.55, 0.0) if fall < 1.0 else 0.0
		# After the fall the grip clenches (tighter on Breach), stronger as the glow is torn.
		var clench := 1.0 - (0.22 if breach else 0.14) * smoothstep(FALL_S, strip_start, t)
		if slipped:
			clench = 1.0 + 0.25 * smoothstep(FALL_S, end_t, t)
		var alpha := (0.8 if breach else 0.65) * smoothstep(0.0, 0.06, t) * (1.0 - smoothstep(end_t, end_t + 0.25, t))
		for f in fingers:
			var rib: Variant = f.rib
			if not is_instance_valid(rib):
				continue
			if t >= end_t + 0.25:
				rib.done()
				f["rib"] = null
				continue
			rib.set_points(_finger_points(float(f.ang), head_u, tail_u, clench))
			rib.set_alpha(alpha)

	## The core stripped nothing from the target (the runner does not route this yet; see the report).
	func on_nothing_removed() -> void:
		clean_miss = true
		slipped = true
		if shell != null and is_instance_valid(shell):
			shell.end()

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		finish()

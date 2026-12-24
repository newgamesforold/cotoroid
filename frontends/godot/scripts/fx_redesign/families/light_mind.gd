# SPDX-License-Identifier: GPL-3.0-or-later
#
# Mind family, light and universal half, of the effects redesign:
# Affect Mind and Dominate Mind. A thread and a halo, head to head and nothing else: a small
# G-blue glint at the caster's raised hand, a hair-thin `mind_light` ribbon sagging from the caster's
# head to the target's head (a pulse running along it, landing on the core's impact tick), and thin
# thin Force wisps curling in round the head and sinking into the brain (crown and temples; brief 11.3: no disc
# at the neck), with a soft glint at the eyes. Dominate: more wisps held longer, a second thread, and a refraction ripple through the head (tier 3+). The only
# light-side power that does not glow warm: the thread and wisps stay Force blue (`mind_light`), and a light-side cast adds only a few gold glints round the head (brief 1.2a; a mind trick is subtle). The lasting look of the
# affected creature is the status looks' (section 3), not this file's.
# Section 10 rule 1: for the beat of the trick the target's head (only) carries the Force aura on its own
# meshes (fx_body_aura.gd, mask "head"), with the side's glints.
extends "res://scripts/fx_redesign/fx_family.gd"

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const GATHER := preload("res://scripts/fx_redesign/fx_gather.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PARTS := preload("res://scripts/fx_redesign/families/_light_parts.gd")
const AURA := preload("res://scripts/fx_redesign/fx_body_aura.gd")
const WISPS := preload("res://scripts/fx_redesign/families/_mind_wisps.gd")

const THREAD_S := 0.15
const THREAD_WIDTH := 0.015


func id() -> String:
	return "light_mind"


func power_looks() -> Dictionary:
	return {
		"FORCE_POWER_AFFECT_MIND": "affect_mind",
		"FORCE_POWER_DOMINATE": "dominate",
	}


func make_cast_look(look: String, _kit: Node) -> Node3D:
	match look:
		"affect_mind":
			return MindLook.new(false)
		"dominate":
			return MindLook.new(true)
	return null


class MindLook extends "res://scripts/fx_redesign/fx_look.gd":
	var dominate := false
	var gather: Node3D
	var threads: Array = []
	var thread_len := THREAD_S
	var thread_on := false
	var wisps: Node
	var ripple: Node3D

	func _init(is_dominate := false) -> void:
		dominate = is_dominate

	func on_gather(gather_s: float) -> void:
		gather = GATHER.start(self, int(cast.caster), gather_preset(), "left", gather_s, {"blob_from": 0.08, "blob_to": 0.12, "motes": 6})
		thread_len = minf(THREAD_S, gather_s)
		after(maxf(gather_s - thread_len, 0.0), _start_threads)

	func _end_point() -> Vector3:
		var t := int(cast.target)
		if t >= 0:
			return kit.point(t, "head")
		if cast.location is Vector3:
			return (cast.location as Vector3) + Vector3(0.0, 1.6, 0.0)
		var c := int(cast.caster)
		return kit.point(c, "head") + kit.facing(c, c) * 4.0

	func _start_threads() -> void:
		if thread_on or released or finished:
			return
		thread_on = true
		for k in (2 if dominate else 1):
			var rib: MeshInstance3D = RIBBON.make(self, {"blend": "add", "width": THREAD_WIDTH, "color": PALETTE.MIND_LIGHT, "alpha": 0.9,
				"scroll": 3.0, "streaks": 0.6})
			threads.append({"rib": rib, "t": -0.05 * float(k), "k": k})

	func on_release() -> void:
		super.on_release()
		if gather != null and is_instance_valid(gather):
			gather.release()
		if not thread_on:
			_start_threads()
		var head := _end_point()
		var dur := 1.3 if dominate else 0.7
		var tgt := int(cast.target)
		var at_head := func() -> Vector3:
			return kit.point(tgt, "head") if tgt >= 0 else head
		# Thin wisps curl in round the head and sink into the brain (crown and temples); Dominate
		# has more of them and holds them longer (brief 11.3).
		if tgt >= 0:
			var count := maxi(3, int(kit.particles(self, {2: 10, 3: 14, 4: 18} if dominate else {2: 6, 3: 8, 4: 10})))
			wisps = WISPS.into_head(self, tgt, {"count": count, "life_s": dur, "in_s": 0.3 if dominate else 0.22, "light": true, "seed": float(tgt)})
		# T2+: glints round the head.
		# Blue glints in the Force's colour; a light-side cast makes them gold and lets them drift up.
		var glint_opts := {"shape": "sphere", "radius": 0.3, "emit_s": 0.3, "cone_deg": 30.0, "speed": Vector2(0.0, 0.05), "life_s": 0.4,
			"size": Vector2(0.012, 0.025), "universal": true}
		var glints: Node = PARTS.sparkle(self, head, {2: 9, 3: 9, 4: 15}, glint_opts)
		if glints != null:
			glints.follow = at_head
		if PARTS.is_light(self):
			# The blue glints stay (a third as many), under the gold ones.
			var blue: Node = DUST.burst(self, head, kit.particles(self, {2: 6, 3: 12, 4: 20}), {"shape": "sphere", "radius": 0.3, "emit_s": 0.3,
				"dir": Vector3.UP, "cone_deg": 30.0, "speed": Vector2(0.0, 0.05), "gravity": 0.0, "life_s": 0.4, "size": Vector2(0.012, 0.025),
				"color": PALETTE.MIND_LIGHT, "blend": "add"})
			if blue != null:
				blue.follow = at_head
		# The eyes' soft glint: blue-white, gold on a light-side cast.
		var eyes: MeshInstance3D = RINGS.ring(self, head, {"radius_from": 0.0, "radius_to": 0.07, "grow_s": 0.05, "life_s": 0.1, "width": 0.07,
			"color": PALETTE.LIGHT_HEART if PARTS.is_light(self) else PALETTE.MIND_LIGHT, "alpha": 0.7, "fill": 1.0, "billboard": true, "tau": 0.0, "lift": 0.0})
		eyes.follow = at_head
		if dominate and MODERN_FX.tier >= MODERN_FX.FULL:
			var rp: MeshInstance3D = DISTORT.make(self, "sphere", {"radius": 1.0, "strength": 0.03, "edge": PALETTE.MIND_LIGHT, "edge_alpha": 0.15,
				"body_glow": 0.0, "life": 0.6})
			rp.global_position = head
			ripple = rp
			PARTS.grow(self, rp, 0.2, 0.7, 0.4, 0.5)
		PARTS.flash(self, head, PALETTE.MIND_LIGHT, 0.8, 2.5)
		if tgt >= 0:
			AURA.start(self, tgt, {"mask": "head", "intensity": 1.0 if dominate else 0.8, "fade_in": 0.1, "fade_out": 0.3,
				"life_s": dur, "flow": 0.15, "breakup": 0.7})
		after(dur + 0.1, finish)

	func update(dt: float) -> void:
		if thread_on:
			_update_threads(dt)

	func _update_threads(dt: float) -> void:
		var a: Vector3 = kit.point(int(cast.caster), "head")
		var b := _end_point()
		for th in threads:
			var rib: Variant = th.rib
			if not (is_instance_valid(rib) and rib is MeshInstance3D):
				continue
			th["t"] = float(th.t) + dt
			var t := float(th.t)
			if t < 0.0:
				rib.set_alpha(0.0)
				continue
			var f := clampf(t / thread_len, 0.02, 1.0)
			var tip := a.lerp(b, f)
			var pts: PackedVector3Array
			if int(th.k) == 0:
				pts = RIBBON.sag(a, tip, 0.1 * f)
			else:
				var side := (b - a).cross(Vector3.UP)
				side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
				pts = RIBBON.arc(a, tip, 0.08 * f, side)
			rib.set_points(pts)
			var after_arrival := maxf(t - thread_len, 0.0)
			rib.set_alpha(0.9 * exp(-after_arrival / 0.07))
			if after_arrival > 0.4:
				rib.done()
				th["rib"] = null

	func on_cancel() -> void:
		if gather != null and is_instance_valid(gather):
			gather.cancel()
		for th in threads:
			if is_instance_valid(th.rib) and th.rib is MeshInstance3D:
				th.rib.done()
		finish()

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Mind wisps of the effects redesign: thin Force
# ribbons that curl in from around a creature's head and sink INTO the brain (the crown and the
# temples), then drain in after their tips. Shared by the mind families (light_mind.gd,
# dark_mind.gd); they replace the old crown that ended at the neck.
#
#   WISPS.into_head(look, entity, opts) -> Wisps node (a part of `look`)
#       opts: count (6), life_s (0.6: from the first wisp's start to the last sunk), in_s (0.25: the
#             time a wisp takes to curl in), stagger_s (0.03), flicker (false), dark (false: ink and
#             crimson under the blue), light (false: the pale mind blue), seed (0.0)
#   wisps.wisp_count() -> int        wisps drawn
#   wisps.end_points() -> Array      the world point each wisp sinks to (inside the head)
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")

const N := 14
## The crown sits this far above the head point; a temple this far to the side.
const CROWN_UP := 0.07
const TEMPLE_OUT := 0.09


static func into_head(look: Node, entity: int, opts := {}) -> Node:
	var w := Wisps.new()
	w.setup(look, entity, opts)
	look.add_part(w)
	return w


class Wisps extends Node:
	var _kit: Node
	var _entity := 0
	var _items: Array = []
	var _life := 0.6
	var _in := 0.25
	var _flicker := false
	var _last_head := Vector3.ZERO
	var held := false
	var age := 0.0

	func setup(look: Node, entity: int, opts: Dictionary) -> void:
		_kit = look.kit
		_entity = entity
		_life = float(opts.get("life_s", 0.6))
		_in = maxf(float(opts.get("in_s", 0.25)), 0.05)
		_flicker = bool(opts.get("flicker", false))
		var count := maxi(int(opts.get("count", 6)), 1)
		var stagger := float(opts.get("stagger_s", 0.03))
		var is_dark := bool(opts.get("dark", false))
		var is_light := bool(opts.get("light", false))
		var seed := float(opts.get("seed", 0.0))
		_last_head = _kit.point(entity, "head")
		for i in count:
			var u := float(i) / float(count)
			var ang := (u + 0.13 * sin(seed + float(i) * 2.1)) * TAU
			var r0 := 0.38 + 0.14 * fposmod(sin(float(i) * 12.9898 + seed) * 43758.5, 1.0)
			var h0 := 0.08 + 0.3 * fposmod(sin(float(i) * 78.233 + seed) * 12345.6, 1.0)
			var turn := (0.45 + 0.3 * u) * TAU * (1.0 if i % 2 == 0 else -1.0)
			# Every third wisp goes to the crown, the rest to the temples.
			var crown := i % 3 == 0
			var rt := 0.0 if crown else TEMPLE_OUT
			var ty := CROWN_UP if crown else 0.0
			var rib: Array = []
			var core_col: Color = PALETTE.MIND_LIGHT if is_light else PALETTE.FORCE_CORE
			var rim_col: Color = Color.WHITE.lerp(PALETTE.MIND_LIGHT, 0.5) if is_light else PALETTE.FORCE_RIM
			rib.append(RIBBON.make(look, {"blend": "add", "width": 0.05, "color": core_col, "alpha": 0.5, "soft": 0.95, "taper": "both"}))
			rib.append(RIBBON.make(look, {"blend": "add", "width": 0.02, "color": rim_col, "alpha": 0.9, "soft": 0.7, "taper": "both"}))
			if is_dark:
				var ink: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": 0.04, "color": PALETTE.DARK_INK, "alpha": 0.85, "soft": 0.7, "taper": "both"})
				var edge: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": 0.07, "color": PALETTE.DARK_CRIMSON, "alpha": 0.4, "soft": 0.95, "taper": "both"})
				_prio(ink, -1)
				_prio(edge, -2)
				rib.append(ink)
				rib.append(edge)
			_items.append({"rib": rib, "ang": ang, "r0": r0, "h0": h0, "turn": turn, "rt": rt, "ty": ty, "delay": stagger * float(i)})

	static func _prio(r: MeshInstance3D, p: int) -> void:
		if r != null and r.material_override != null:
			(r.material_override as Material).render_priority = p

	## The i-th wisp's point at f in 0..1 round `head`; f = 1 is inside the head.
	func _point(it: Dictionary, f: float, head: Vector3) -> Vector3:
		var inv := pow(1.0 - f, 1.6)
		var r := lerpf(float(it.rt), float(it.r0), inv)
		var a := float(it.ang) + float(it.turn) * f
		var y := lerpf(float(it.ty), float(it.h0), inv)
		return head + Vector3(cos(a) * r, y, sin(a) * r)

	func wisp_count() -> int:
		return _items.size()

	func end_points() -> Array:
		var out: Array = []
		for it in _items:
			out.append(_point(it, 1.0, _last_head))
		return out

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if _kit.alive(_entity):
			_last_head = _kit.point(_entity, "head")
		var sink := minf(0.3, _life * 0.4)
		var alive_any := false
		for it in _items:
			var rib: Array = it.rib
			var t := age - float(it.delay)
			if t >= _life or not is_instance_valid(rib[0]):
				for r in rib:
					if is_instance_valid(r):
						r.done()
				it["rib"] = rib
				continue
			alive_any = true
			if t < 0.0:
				continue
			var head_f := clampf(t / _in, 0.0, 1.0)
			var tail_f := clampf((t - (_life - sink)) / sink, 0.0, 1.0)
			var vis := true
			if _flicker:
				var ph := fmod(t, 1.0)
				vis = not ((ph >= 0.25 and ph < 0.3) or (ph >= 0.75 and ph < 0.8))
			var pts := PackedVector3Array()
			var hi := head_f
			var lo := tail_f
			if hi - lo > 0.02 and vis:
				for k in N:
					var f := lerpf(lo, hi, float(k) / float(N - 1))
					pts.append(_point(it, f, _last_head))
			for r in rib:
				r.set_points(pts)
		return alive_any

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the drain family (dark_drain.gd; 12). Not a
# family (the leading "_" keeps the registry's scan off it).
#
#   PARTS.victim(look, caster, entity, opts) -> Victim     what one drained creature draws, for `life_s`
#       from the release (the caster's arm hold, 11 rule 1), then it fades in 0.15 s:
#         * life wisps: short, broken crimson strands torn off the victim's chest that stream back
#           outside the dark bolt (brief 13) to the caster's casting hand, spiralling loosely round it, each fading in
#           and out on the way (wisps, not a coherent beam, and one beam, not two)
#         * a crimson flush on the caster's hand while the wisps feed it (the lead victim only)
#       The bolt itself (`_lightning_parts.gd` with a dark sheath) is the look's own.
#       opts: whips (int: wisps, 8), life_s (0.8), hand ("lhand"), flush (false), thin (false: a saved
#       drain takes half the wisps)
#       victim.stop()   fade out now; victim.life, victim.age (seconds, the part's own clock);
#       victim.whips    the live wisps (an Array, for the smokes)
# Tier 1 draws additive wisps only; tier 2 adds a blood-dark body under each. A wisp is a short
# ribbon (6 points; fx_ribbon.gd), so the cost stays low.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const DARK := preload("res://scripts/fx_redesign/families/_dark_parts.gd")

const FADE_S := 0.15
## The dark bolt: a small crimson inner glow round a white-hot core, inside an ink sheath (the outer
## glow reads dark; _lightning_parts.gd `sheath`). The lightning shader is additive.
const BOLT_TINT := Color(0.5, 0.04, 0.1, 1.0)
const BOLT_WHITE := 0.9
const BOLT_BLOOM := 0.15
const BOLT_WIDTH := 0.09
const BOLT_SHEATH := Color(0.0392, 0.0118, 0.0235, 0.85)
## A wisp: its share of the line, the trips per second, and how far it runs from the line (m). Owner
## the wisps were lost inside the bolt, so they run outside it, between
## WISP_OUT and WISP_OUT + WISP_STRAY from its line, closing in only at the two ends.
const WISP_LEN := 0.16
const WISP_RATE := 0.9
const WISP_OUT := 0.2
const WISP_STRAY := 0.1
const WISP_POINTS := 6


static func victim(look: Node, caster: int, entity: int, opts := {}) -> Node:
	var v := Victim.new()
	look.add_part(v)
	v.setup(look, caster, entity, opts)
	return v


class Victim extends Node:
	var kit: Node
	var caster := -1
	var entity := -1
	var hand := "lhand"
	var life := 0.8
	var age := 0.0
	var held := false
	var whips: Array = []   # the wisps: {add, body, phase, rate, seed, turn}
	var flush: MeshInstance3D
	var _last_victim := Vector3.ZERO

	func setup(look: Node, who: int, target: int, opts: Dictionary) -> void:
		kit = look.get("kit")
		caster = who
		entity = target
		life = float(opts.get("life_s", 0.8))
		hand = str(opts.get("hand", "lhand"))
		var tier := clampi(MODERN_FX.tier, 1, 4)
		var count := maxi(int(opts.get("whips", 8)), 1)
		if bool(opts.get("thin", false)):
			count = maxi(count / 2, 1)
		var rng := RandomNumberGenerator.new()
		rng.seed = hash(Vector2i(who, target))
		for i in count:
			var w := {"phase": float(i) / float(count) + rng.randf_range(-0.04, 0.04), "rate": WISP_RATE * rng.randf_range(0.8, 1.25),
				"seed": rng.randf() * TAU, "turn": rng.randf_range(1.0, 2.2) * (1.0 if i % 2 == 0 else -1.0), "body": null}
			w["add"] = RIBBON.make(look, {"blend": "add", "width": rng.randf_range(0.035, 0.055), "taper": "both",
				"color": PALETTE.hdr(PALETTE.DARK_CRIMSON, PALETTE.HDR_DARK_CRIMSON), "alpha": 0.0, "soft": 0.9, "core": 0.4})
			if tier >= 2:
				w["body"] = RIBBON.make(look, {"blend": "mix", "width": 0.06, "taper": "both", "color": PALETTE.DARK_BLOOD, "alpha": 0.0, "soft": 0.95})
				DARK.order(w.body, -1)
			whips.append(w)
		if tier >= 2 and bool(opts.get("flush", false)):
			flush = DARK.make_glint(self, PALETTE.hdr(PALETTE.DARK_CRIMSON, PALETTE.HDR_DARK_CRIMSON), true)
		_last_victim = kit.point(entity, "chest")
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	func stop() -> void:
		life = minf(life, age)

	func _finish() -> void:
		for w in whips:
			for key in ["add", "body"]:
				if w[key] != null and is_instance_valid(w[key]):
					(w[key] as Node).done()
		if flush != null and is_instance_valid(flush):
			flush.queue_free()
		whips.clear()

	## A point `t` of the way from the victim (0) to the hand (1), strayed round the line.
	func _at(from: Vector3, to: Vector3, side: Vector3, up: Vector3, t: float, w: Dictionary) -> Vector3:
		var ang := float(w.seed) + t * TAU * float(w.turn) + age * 2.0
		# Out past the bolt's glow and sheath at once, back in only at the chest and the hand.
		var reach := pow(sin(PI * t), 0.35)
		var stray := reach * (WISP_OUT + WISP_STRAY * (0.5 + 0.5 * sin(float(w.seed) * 3.0 + age * 3.0)))
		return from.lerp(to, t) + (side * cos(ang) + up * sin(ang)) * stray

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		var k := 1.0 if age <= life else 1.0 - (age - life) / FADE_S
		if k <= 0.0:
			_finish()
			return false
		var a := smoothstep(0.0, 0.1, age) * k
		if kit.alive(entity):
			_last_victim = kit.point(entity, "chest")
		var from: Vector3 = _last_victim
		# No caster (a script visual): the wisps tear off the chest and rise past the head, nothing runs to a hand.
		var to: Vector3 = kit.point(caster, hand) if caster >= 0 else kit.point(entity, "head") + Vector3(0.0, 0.5, 0.0)
		var line: Vector3 = to - from
		var side := line.cross(Vector3.UP)
		side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
		var up := side.cross(line).normalized() if line.length() > 0.001 else Vector3.UP
		for w in whips:
			# Each wisp makes the trip again and again, victim to hand, fading in as it tears off and out as it arrives.
			var head := fposmod(float(w.phase) + age * float(w.rate), 1.0)
			var pts := PackedVector3Array()
			for j in WISP_POINTS:
				var t := clampf(head - WISP_LEN * float(j) / float(WISP_POINTS - 1), 0.0, 1.0)
				pts.append(_at(from, to, side, up, t, w))
			var fade := sin(PI * head) * (0.7 + 0.3 * sin(float(w.seed) + age * 9.0))
			var add: MeshInstance3D = w.add
			if is_instance_valid(add):
				add.set_points(pts)
				add.set_alpha(0.9 * a * fade)
			var body: MeshInstance3D = w.body
			if body != null and is_instance_valid(body):
				body.set_points(pts)
				body.set_alpha(0.7 * a * fade)
		if flush != null and is_instance_valid(flush):
			DARK.set_glint(flush, to, 0.22 + 0.06 * sin(age * TAU * 1.5), 0.6 * a)
		return true

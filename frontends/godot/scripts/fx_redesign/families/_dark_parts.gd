# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts shared by the dark-side families of the effects redesign (dark_mind.gd, dark_affliction.gd,
# dark_choke.gd, dark_drain.gd). Design decision:
# the manipulation is Force blue (force_core / force_rim, additive); a look whose
# power is of the dark side (`look.side() == "dark"`, from the data, never a name) adds near-black ink
# (normal blend) and crimson edges, veins and embers that sink. A universal look is blue alone: the
# ink and crimson parts below return null or are skipped for it.
#
# Not a family (the leading "_" keeps the registry's scan off it). Everything here is a part of a look
# (fx_look.gd `add_part`): a Node with `tick(dt) -> bool` and `set_held(bool)`.
#
#   Driver                  a part that calls `fn(age, dt) -> bool` every tick (false: done)
#   hand_curl(...)          ink wisps curling into the casting hand while the gather runs
#   tendril(...)            a wavering Force-blue ribbon (ink and crimson edge for the dark side) that leaps from a to b
#   crown(...)              short blue tendrils (ink and crimson for the dark side) gripping a head from above, dissolving downward
#   wrap_band(...)          a band of ink that sinks down a body (a wrap, a falling ash band)
#   hand_pinch(...)         the held pinch point at a hand: blue glint, crimson glint and ink for the dark side
#   Collar                  the tightening collar at a throat (a part; see make_collar): a ring band of bent air
#   WispFlow                drain wisps flowing from victims to a caster
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const RINGS := preload("res://scripts/fx_redesign/fx_rings.gd")
const DUST := preload("res://scripts/fx_redesign/fx_dust.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const INK := preload("res://scripts/fx_redesign/fx_ink.gd")

## Toxin palette of Affliction and Plague (2.4): near-black green ink, bile edge, low cloud.
const PATH := "res://scripts/fx_redesign/families/_dark_parts.gd"
const BILE_INK := Color("#0A1204")
const BILE_EDGE := Color("#3A4512")
const BILE_CLOUD := Color("#1A2208")


## True when the look's power is of the dark side (the data's goodevil, via the look): it then adds
## the ink and crimson accent to its blue. Universal and light looks stay blue alone.
static func dark(look: Node) -> bool:
	return str(look.call("side")) == "dark"


## Ink puff options with the Force-blue outer edge and the crimson band inside it (1.2a).
static func ink_edge(extra := {}) -> Dictionary:
	return {"edge": PALETTE.FORCE_CORE, "edge2": PALETTE.DARK_CRIMSON, "edge2_amount": 0.8}.merged(extra, true)


## Crimson embers dropping from `at` (the dark accent: embers sink; additive, short).
static func embers(look: Node, at: Vector3, count: int, opts := {}) -> Node:
	if not dark(look):
		return null
	var n: int = int(look.kit.particles(look, {2: count / 2, 3: count, 4: count}))
	return DUST.burst(look, at, n, {"shape": "sphere", "radius": float(opts.get("radius", 0.2)), "dir": Vector3.DOWN, "cone_deg": 140.0,
		"speed": Vector2(0.2, 0.9), "gravity": -3.0, "life_s": float(opts.get("life_s", 0.8)), "size": Vector2(0.02, 0.045),
		"color": PALETTE.hdr(PALETTE.DARK_CRIMSON, PALETTE.HDR_DARK_CRIMSON), "blend": "add"})


class Driver extends Node:
	var fn: Callable
	var age := 0.0
	var held := false
	var ending_at := -1.0

	func set_held(h: bool) -> void:
		held = h

	## Asks the driver's `fn` to wind down (it reads `ending_at` and `age`).
	func end() -> void:
		if ending_at < 0.0:
			ending_at = age

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		return bool(fn.call(age, dt))


## A small camera-facing soft quad (a glint or a flush). Alpha is driven by the owner.
static func make_glint(parent: Node, color: Color, additive: bool) -> MeshInstance3D:
	var m := MeshInstance3D.new()
	var q := QuadMesh.new()
	q.size = Vector2.ONE
	m.mesh = q
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD if additive else BaseMaterial3D.BLEND_MODE_MIX
	mat.albedo_color = Color(color.r, color.g, color.b, 0.0)
	mat.albedo_texture = DUST.soft_texture()
	mat.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
	m.material_override = mat
	m.top_level = true
	m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	parent.add_child(m)
	return m


static func set_glint(g: MeshInstance3D, at: Vector3, size: float, alpha: float) -> void:
	if g == null or not is_instance_valid(g):
		return
	g.global_position = at
	g.scale = Vector3.ONE * size
	((g.material_override) as StandardMaterial3D).albedo_color.a = clampf(alpha, 0.0, 1.0)


## A single soft flash at `at` (a glint that rises in 0.03 s and fades in `life_s`): the resisted Kill's
## crimson flash at the throat (9.7). `color` is the flash; additive. Returns the driver.
static func flash(look: Node, color: Color, at: Callable, size: float, life_s: float) -> Node:
	var d := Driver.new()
	look.add_part(d)
	var g := make_glint(d, color, true)
	d.fn = func(age: float, _dt: float) -> bool:
		if age >= life_s:
			return false
		set_glint(g, at.call(), size * (1.0 + 0.5 * age / maxf(life_s, 0.01)), 0.9 * smoothstep(0.0, 0.03, age) * (1.0 - age / maxf(life_s, 0.01)))
		return true
	return d


## A ribbon drawn under (render priority -1) or over (+1) another ribbon of the same place.
static func order(r: MeshInstance3D, priority: int) -> void:
	if r != null and r.material_override != null:
		(r.material_override as Material).render_priority = priority


## Ink wisps drawn into the casting hand while the gather runs (G-dark; tier 2+). Returns the
## emitter (call stop() at the release) or null.
static func hand_curl(look: Node, entity: int, place: String, gather_s: float, alive: int, extra := {}) -> Node:
	if not dark(look):
		return null
	var kit: Node = look.kit
	var n: int = int(kit.particles(look, {2: alive, 3: alive, 4: alive}))
	var life := clampf(gather_s, 0.15, 0.5)
	var e: Node = INK.puffs(look, kit.point(entity, place), n, INK.wisp_opts(ink_edge({
		"shape": "sphere", "radius": 0.4, "speed": Vector2(0.0, 0.0), "gravity": 0.0, "dir": Vector3.UP,
		"inward": 0.8 / (life * life), "life_s": life, "emit_s": maxf(gather_s, 0.1), "size": Vector2(0.05, 0.1),
		"damping": 0.0}).merged(extra, true)))
	if e != null:
		e.follow = func() -> Vector3: return kit.point(entity, place)
	return e


## A tendril: a Force-blue ribbon (`width` m, force_rim over a wider force_core glow, additive)
## wavering (sine noise `amp` m) from `from.call()` to `to.call()`. For the dark side an ink ribbon
## runs under the blue and a crimson edge ribbon under that (`opts.edge`). The head leaps out in
## `travel_s`, holds `hold_s`, then the tail runs after it and it ends. Returns the driver.
static func tendril(look: Node, from: Callable, to: Callable, opts := {}) -> Node:
	var w := float(opts.get("width", 0.04))
	var ribbons: Array = []
	var glow: MeshInstance3D = RIBBON.make(look, {"blend": "add", "width": w * 1.9, "color": PALETTE.FORCE_CORE, "alpha": 0.6, "soft": 0.95})
	var core: MeshInstance3D = RIBBON.make(look, {"blend": "add", "width": w * 0.8, "color": PALETTE.FORCE_RIM, "alpha": 0.9, "soft": 0.7})
	ribbons.append(glow)
	ribbons.append(core)
	if dark(look):
		var ink: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": w * 1.5, "color": opts.get("color", PALETTE.DARK_INK), "alpha": 0.9, "soft": 0.7})
		var rim: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": w * 2.4, "color": opts.get("edge", PALETTE.DARK_CRIMSON), "alpha": 0.5, "soft": 0.95})
		order(ink, -1)
		order(rim, -2)
		ribbons.append(ink)
		ribbons.append(rim)
	var travel := maxf(float(opts.get("travel_s", 0.18)), 0.02)
	var hold_s := float(opts.get("hold_s", 0.1))
	var fade_s := maxf(float(opts.get("fade_s", 0.25)), 0.02)
	var amp := float(opts.get("amp", 0.1))
	var wob := float(opts.get("seed", 0.0))
	var n := 20
	var d := Driver.new()
	d.fn = func(age: float, _dt: float) -> bool:
		for r in ribbons:
			if not is_instance_valid(r):
				return false
		var head := clampf(age / travel, 0.0, 1.0)
		var tail := clampf((age - travel - hold_s) / fade_s, 0.0, 1.0)
		if tail >= 1.0:
			for r in ribbons:
				r.done()
			return false
		var pts: PackedVector3Array = RIBBON.waver(from.call(), to.call(), amp, 2.0, age, wob, n)
		var hi := int(round(head * float(n - 1)))
		var lo := int(round(tail * float(n - 1)))
		if head < 1.0:
			lo = maxi(lo, hi - int(float(n) * 0.6))
		var sub := pts.slice(lo, hi + 1) if hi - lo >= 1 else PackedVector3Array()
		for r in ribbons:
			r.set_points(sub)
		return true
	look.add_part(d)
	return d


## A crown round `entity`'s head: `count` short Force-blue tendrils drop in from above in 0.15 s, grip,
## and dissolve downward over `life_s`; a Force-blue halo pulses at 2 Hz for 0.6 s. For the dark side
## each tendril has an ink ribbon and a crimson edge under the blue. `opts.flicker` blanks the crown
## for 0.05 s twice a second (Insanity). Returns the driver.
static func crown(look: Node, entity: int, count: int, life_s: float, opts := {}) -> Node:
	var kit: Node = look.kit
	var flicker := bool(opts.get("flicker", false))
	var is_dark := dark(look)
	var items: Array = []
	for i in count:
		var ribbons: Array = []
		ribbons.append(RIBBON.make(look, {"blend": "add", "width": 0.07, "color": PALETTE.FORCE_CORE, "alpha": 0.55, "soft": 0.95, "taper": "tail"}))
		ribbons.append(RIBBON.make(look, {"blend": "add", "width": 0.028, "color": PALETTE.FORCE_RIM, "alpha": 0.9, "soft": 0.7, "taper": "tail"}))
		if is_dark:
			var ink: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": 0.05, "color": PALETTE.DARK_INK, "alpha": 0.9, "soft": 0.7, "taper": "tail"})
			var rim: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": 0.085, "color": PALETTE.DARK_CRIMSON, "alpha": 0.45, "soft": 0.95, "taper": "tail"})
			order(ink, -1)
			order(rim, -2)
			ribbons.append(ink)
			ribbons.append(rim)
		items.append({"ribbons": ribbons, "ang": (float(i) + float(opts.get("phase", 0.0))) / float(maxi(count, 1)) * TAU})
	var halo: MeshInstance3D = RINGS.ring(look, kit.point(entity, "head"), {"radius_from": 0.3, "radius_to": 0.3, "grow_s": 0.01, "life_s": 0.6,
		"width": 0.04, "color": PALETTE.FORCE_CORE, "alpha": 0.7, "blend": "add", "tau": 0.0})
	halo.follow = func() -> Vector3: return kit.point(entity, "head") + Vector3(0.0, 0.05, 0.0)
	# The halo lives 0.6 s, the crown up to `life_s`: hold it weakly, or the lambda's capture is freed
	# under it (Godot reports every call).
	var halo_ref: WeakRef = weakref(halo)
	var d := Driver.new()
	var n := 10
	d.fn = func(age: float, _dt: float) -> bool:
		if age >= life_s:
			for it in items:
				for r in it.ribbons:
					if is_instance_valid(r):
						r.done()
			return false
		var head: Vector3 = kit.point(entity, "head")
		var grip := clampf(age / 0.15, 0.0, 1.0)
		var dissolve := clampf((age - 0.25) / maxf(life_s - 0.25, 0.05), 0.0, 1.0)
		var vis := 1.0
		if flicker:
			var ph := fmod(age, 1.0)
			if (ph >= 0.25 and ph < 0.3) or (ph >= 0.75 and ph < 0.8):
				vis = 0.0
		var halo_now: Variant = halo_ref.get_ref()
		if halo_now != null and is_instance_valid(halo_now):
			halo_now.alpha_scale = (0.45 + 0.55 * sin(age * TAU * 2.0)) * vis if age < 0.6 else 0.0
		for it in items:
			var c := Vector3(cos(it.ang), 0.0, sin(it.ang))
			var p0 := head + c * 0.30 + Vector3(0.0, 0.50, 0.0)
			var p1 := head + c * 0.36 + Vector3(0.0, 0.18, 0.0)
			var p2 := head + c * 0.13 + Vector3(0.0, -0.14, 0.0)
			var pts := PackedVector3Array()
			for k in n:
				var f := float(k) / float(n - 1)
				var sway := sin(age * 5.0 + it.ang * 3.0) * 0.02 * f
				pts.append(p0.lerp(p1, f).lerp(p1.lerp(p2, f), f) + c * sway)
			var hi := int(round(grip * float(n - 1)))
			var lo := int(round(dissolve * float(n - 1)))
			var sub := pts.slice(lo, hi + 1) if (hi - lo >= 1 and vis > 0.0) else PackedVector3Array()
			for r in it.ribbons:
				if is_instance_valid(r):
					r.set_points(sub)
		return true
	look.add_part(d)
	return d


## A horizontal band (`height` m tall, `radius` m; `opts.blend` "mix" for ink, "add" for the Force blue)
## that sinks from `y_from` to `y_to` (heights above the entity's feet) over `life_s` round `entity`.
## Returns the driver.
static func wrap_band(look: Node, entity: int, color: Color, y_from: float, y_to: float, life_s: float, opts := {}) -> Node:
	var kit: Node = look.kit
	var band: MeshInstance3D = RIBBON.make(look, {"blend": str(opts.get("blend", "mix")), "width": float(opts.get("height", 0.16)), "facing": "side", "taper": "none",
		"color": color, "alpha": 0.0, "soft": 0.9})
	var radius := float(opts.get("radius", 0.36))
	var peak := float(opts.get("alpha", 0.6))
	var d := Driver.new()
	d.fn = func(age: float, _dt: float) -> bool:
		if age >= life_s or not is_instance_valid(band):
			if is_instance_valid(band):
				band.done()
			return false
		var f := age / life_s
		var y := lerpf(y_from, y_to, f)
		var h: Dictionary = RIBBON.helix(kit.feet(entity) + Vector3(0.0, y, 0.0), radius, radius, 0.0, 1.0, age * 2.0, 28)
		band.set_points(h.points, h.sides)
		band.set_alpha(peak * sin(f * PI))
		return true
	look.add_part(d)
	return d


## A thrown spit (Affliction; 2.4): a short fat Force-blue ribbon blob (`width` m) arcing from `from`
## to `to` in `travel_s`, landing at the end of the travel. For the dark side a bile-black ink blob
## sits inside the blue (the blue is its edge). Returns the driver.
static func spit(look: Node, from: Callable, to: Callable, travel_s: float, opts := {}) -> Node:
	var w := float(opts.get("width", 0.12))
	var glow: MeshInstance3D = RIBBON.make(look, {"blend": "add", "width": w * 1.6, "color": PALETTE.FORCE_CORE, "alpha": 0.6, "soft": 0.95, "taper": "both"})
	var ribbons: Array = [glow]
	if dark(look):
		var blob: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": w, "color": opts.get("color", BILE_INK), "alpha": 0.95, "soft": 0.95, "taper": "both"})
		order(glow, -1)
		ribbons.append(blob)
	else:
		ribbons.append(RIBBON.make(look, {"blend": "add", "width": w * 0.8, "color": PALETTE.FORCE_RIM, "alpha": 0.9, "soft": 0.8, "taper": "both"}))
	var n := 24
	var d := Driver.new()
	d.fn = func(age: float, _dt: float) -> bool:
		var u := age / maxf(travel_s, 0.02)
		var ok := true
		for r in ribbons:
			ok = ok and is_instance_valid(r)
		if u >= 1.0 or not ok:
			for r in ribbons:
				if is_instance_valid(r):
					r.done()
			return false
		var a: Vector3 = from.call()
		var b: Vector3 = to.call()
		var pts: PackedVector3Array = RIBBON.arc(a, b, 0.3, Vector3.UP, n)
		var span := maxf(a.distance_to(b), 0.5)
		var hi := int(round(u * float(n - 1)))
		var lo := int(round(maxf(u - 0.3 / span, 0.0) * float(n - 1)))
		var sub := pts.slice(lo, hi + 1) if hi - lo >= 1 else PackedVector3Array()
		for r in ribbons:
			r.set_points(sub)
		return true
	look.add_part(d)
	return d


## The held pinch at a hand (Choke, Kill, Wound; 2.5): a Force-blue glint, until end(). For the dark
## side a small crimson glint sits in it and ink is drawn in. Returns the driver (call `end()`); the
## ink stream stops with it.
static func hand_pinch(look: Node, entity: int, place: String) -> Node:
	var kit: Node = look.kit
	var d := Driver.new()
	look.add_part(d)
	var glint := make_glint(d, PALETTE.FORCE_CORE, true)
	var is_dark := dark(look)
	var ember: MeshInstance3D = make_glint(d, PALETTE.DARK_CRIMSON, true) if is_dark else null
	var stream: Node = null
	if is_dark:
		var n: int = int(kit.particles(look, {2: 8, 3: 8, 4: 8}))
		stream = INK.stream(look, n, INK.wisp_opts(ink_edge({"shape": "sphere", "radius": 0.3, "speed": Vector2(0.0, 0.0), "gravity": 0.0, "dir": Vector3.UP,
			"inward": 0.5, "life_s": 0.7, "size": Vector2(0.05, 0.1), "damping": 0.0})))
	if stream != null:
		stream.follow = func() -> Vector3: return kit.point(entity, place)
	d.fn = func(age: float, _dt: float) -> bool:
		var k := 1.0
		if d.ending_at >= 0.0:
			k = clampf(1.0 - (age - d.ending_at) / 0.2, 0.0, 1.0)
			if stream != null and is_instance_valid(stream) and stream.emitting:
				stream.stop()
			if k <= 0.0:
				return false
		var at: Vector3 = kit.point(entity, place)
		var pulse := 0.75 + 0.25 * sin(age * TAU * 0.5)
		set_glint(glint, at, 0.09 + 0.014 * sin(age * TAU * 0.8), 0.7 * pulse * smoothstep(0.0, 0.15, age) * k)
		set_glint(ember, at - Vector3(0.0, 0.01, 0.0), 0.045, 0.6 * pulse * smoothstep(0.0, 0.15, age) * k)
		return true
	return d


## A tightening collar at `entity`'s throat. kind: "choke" | "wound" | "kill".
static func make_collar(look: Node, entity: int, kind: String) -> Node:
	var c := Collar.new()
	c.setup(look, entity, kind)
	look.add_part(c)
	c.tick(0.0)
	return c


class Collar extends Node:
	const R_OPEN := 0.18
	const R_SHUT := 0.09
	const CLOSE_S := 0.2
	const IDLE := 0.35
	const PULSE := 0.7
	const END_S := 0.3
	const SNAP_S := 0.08
	const BAND_TUBE := 0.22
	var look: Node
	var kit: Node
	var entity := -1
	var kind := "choke"
	var age := 0.0
	var held := false
	var pulse_t := 0.0
	var ending := -1.0
	var band: MeshInstance3D
	var fingers: Array = []
	var height := 0.12
	# Wound sits on the chest as a band round the ribs (9.7); the others on the throat.
	var anchor := "throat"
	var scale_r := 1.0
	var end_s := 0.3
	var big := false

	func setup(owner_look: Node, who: int, which: String) -> void:
		look = owner_look
		kit = look.kit
		entity = who
		kind = which
		height = 0.16 if kind == "wound" else (0.14 if kind == "kill" else 0.12)
		if kind == "wound":
			anchor = "chest"
			scale_r = 2.6
		var is_dark_side: bool = str(look.call("side")) == "dark"
		var rim: Color = PALETTE.DARK_CRIMSON if (kind == "wound" and is_dark_side) else PALETTE.FORCE_CORE
		# A ring band of bent air at the throat (brief 10 rule 4: no distortion cylinder round a body). The tube is
		# 2 * BAND_TUBE thick at scale 1; tick() stretches it to `height`.
		band = DISTORT.make(look, "torus", {"radius": 1.0, "inner": BAND_TUBE, "strength": 0.02, "edge": rim, "edge_alpha": 0.2, "edge_width": 0.06, "body_glow": 0.0})
		band.set_param("tint", PALETTE.FORCE_DEEP)
		var count := 0 if kind == "wound" else (6 if kind == "kill" else 3)
		var is_dark: bool = str(look.call("side")) == "dark"
		for i in count:
			# The grip is Force blue; the dark side lays an ink finger and a crimson vein along it.
			var layers: Array = []
			layers.append({"r": RIBBON.make(look, {"blend": "add", "width": 0.03, "color": PALETTE.FORCE_RIM, "alpha": 0.0, "soft": 0.6, "taper": "tail"}), "a": 0.8})
			if is_dark:
				var ink: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": 0.05, "color": PALETTE.DARK_INK, "alpha": 0.0, "soft": 0.6, "taper": "tail"})
				ink.material_override.render_priority = -1
				layers.append({"r": ink, "a": 0.9})
				layers.append({"r": RIBBON.make(look, {"blend": "add", "width": 0.012, "color": PALETTE.DARK_CRIMSON, "alpha": 0.0, "soft": 0.5, "taper": "tail"}), "a": 0.7})
			fingers.append({"layers": layers, "ang": float(i) / float(count) * TAU + 0.4})

	func set_held(h: bool) -> void:
		held = h

	func pulse() -> void:
		pulse_t = 0.25

	## One hard squeeze (Kill's single beat; 9.7), larger than a damage tick's.
	func slam() -> void:
		pulse_t = 0.25
		big = true

	## The hold never lands (a save): the collar forms and snaps open at once (9.7).
	func snap() -> void:
		end_s = SNAP_S
		end()

	func end() -> void:
		if ending < 0.0:
			ending = 0.0
			if str(look.call("side")) != "dark":
				return
			var n: int = int(kit.particles(look, {2: 8, 3: 8, 4: 8}))
			var o := {"shape": "sphere", "radius": 0.15, "speed": Vector2(0.2, 0.6), "gravity": -0.8, "life_s": 0.6, "size": Vector2(0.06, 0.14),
				"edge": PALETTE.FORCE_CORE, "edge2": PALETTE.DARK_CRIMSON, "edge2_amount": 0.8}
			INK.puffs(look, kit.point(entity, anchor), n, INK.wisp_opts(o))

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		pulse_t = maxf(pulse_t - dt, 0.0)
		var k := 1.0
		var open := 0.0
		if ending >= 0.0:
			ending += dt
			open = clampf(ending / end_s, 0.0, 1.0)
			k = 1.0 - open
		var close := smoothstep(0.0, 1.0, clampf(age / CLOSE_S, 0.0, 1.0))
		var squeeze := ((0.04 if big else 0.015) * scale_r * sin(pulse_t / 0.25 * PI)) if pulse_t > 0.0 else 0.0
		var r := (lerpf(R_OPEN, R_SHUT, close) + open * 0.1) * scale_r - squeeze
		# Bright as it closes, idling at 35 %, 70 % on a damage tick (1.4 rule 2).
		var bright := lerpf(1.0, IDLE, clampf((age - CLOSE_S) / 0.25, 0.0, 1.0))
		if pulse_t > 0.0:
			bright = maxf(bright, PULSE)
		var throat: Vector3 = kit.point(entity, anchor)
		if is_instance_valid(band):
			band.global_basis = Basis().scaled(Vector3(r, height / (2.0 * BAND_TUBE), r))
			band.global_position = throat
			band.set_param("edge_alpha", 0.6 * bright)
			band.set_fade(k * smoothstep(0.0, 0.06, age))
		for f in fingers:
			var dir := Vector3(cos(f.ang), 0.0, sin(f.ang))
			var pts := PackedVector3Array()
			var reach := close
			for j in 6:
				var u := float(j) / 5.0
				var rad := lerpf(0.34, r + 0.012, u)
				pts.append(throat + dir * rad + Vector3(0.0, 0.1 * (1.0 - u) * (1.0 - 0.4 * close) + 0.03 * sin(u * PI), 0.0))
			var hi := clampi(int(round(reach * 5.0)) + 1, 0, 6)
			for layer in f.layers:
				var rb: MeshInstance3D = layer.r
				if not is_instance_valid(rb):
					continue
				rb.set_points(pts.slice(0, hi) if hi >= 2 else PackedVector3Array())
				rb.set_alpha(float(layer.a) * k * (0.7 + 0.3 * bright))
		if ending >= 0.0 and open >= 1.0:
			if is_instance_valid(band):
				band.done()
			for f in fingers:
				for layer in f.layers:
					if is_instance_valid(layer.r):
						layer.r.done()
			return false
		return true


## A drain flow for `caster` with at most `cap` wisps in all (the tier's count; 2.6).
static func make_wisps(look: Node, caster: int, cap: int) -> Node:
	var w := WispFlow.new()
	look.add_part(w)
	w.setup(look, caster, cap)
	return w


## Drain wisps: `victim -> caster` flows of Force-blue wisps (2.6); the dark side heads them with a
## crimson glint and trails ink under them. Add victims with
## add_victim(); stop() lets the wisps in flight arrive and ends the part. The caster's chest
## flushes blue (and crimson for the dark side) for 0.3 s each second while it flows.
class WispFlow extends Node:
	var look: Node
	var kit: Node
	var caster := -1
	var wisps: Array = []
	var flowing := true
	var age := 0.0
	var held := false
	var cap := 0
	var thin := false
	var flush: MeshInstance3D
	var flush2: MeshInstance3D
	var is_dark := false
	var refused := 0

	func setup(owner_look: Node, who: int, wisp_cap: int) -> void:
		look = owner_look
		kit = look.kit
		caster = who
		cap = wisp_cap
		thin = MODERN_FX.tier <= MODERN_FX.LOW
		is_dark = str(look.call("side")) == "dark"
		flush = _glint_new(PALETTE.FORCE_CORE, true)
		if is_dark:
			flush2 = _glint_new(PALETTE.DARK_CRIMSON, true)

	func set_held(h: bool) -> void:
		held = h

	func wisp_count() -> int:
		return wisps.size()

	## Adds up to `count` wisps for `victim` (fewer when the cast's cap is spent; refusals counted).
	func add_victim(victim: int, count: int, fade := false) -> int:
		var given := 0
		for i in count:
			if wisps.size() >= cap:
				refused += 1
				kit.count("wisps_refused")
				continue
			var w := {"victim": victim, "t": -randf() * 0.7, "dur": randf_range(0.6, 0.9), "side": Vector3(randf() - 0.5, 0.0, randf() - 0.5).normalized(),
				"bulge": randf_range(0.4, 0.9) * (1.0 if randf() < 0.5 else -1.0), "lift": randf_range(0.0, 0.5), "off": Vector3(randf() - 0.5, randf() * 0.6 - 0.3, randf() - 0.5) * 0.4,
				"phase": randf() * TAU, "fade": fade}
			var width := 0.02 if thin else 0.03
			# Force blue is the stream; the dark side trails ink under it and heads it with a crimson glint.
			w["blue"] = RIBBON.make(look, {"blend": "add", "width": width, "color": PALETTE.FORCE_CORE, "alpha": 0.0 if not thin else 0.5, "soft": 0.8, "taper": "both"})
			if is_dark:
				var tail_r: MeshInstance3D = RIBBON.make(look, {"blend": "mix", "width": width * 1.7, "color": PALETTE.DARK_INK, "alpha": 0.8, "soft": 0.85, "taper": "both"})
				tail_r.material_override.render_priority = -1
				w["tail"] = tail_r
			if not thin:
				w["glint"] = _glint_new(PALETTE.DARK_CRIMSON if is_dark else PALETTE.FORCE_RIM, true)
			wisps.append(w)
			given += 1
		return given

	func stop() -> void:
		flowing = false

	func _path(w: Dictionary, u: float) -> Vector3:
		var a: Vector3 = kit.point(int(w.victim), "chest") + (w.off as Vector3)
		var b: Vector3 = kit.point(caster, "chest")
		var ctrl := a.lerp(b, 0.5) + (w.side as Vector3) * float(w.bulge) + Vector3(0.0, float(w.lift), 0.0)
		var p := a.lerp(ctrl, u).lerp(ctrl.lerp(b, u), u)
		# The last stretch spirals into the chest.
		var spiral := smoothstep(0.6, 1.0, u) * (1.0 - 0.75 * smoothstep(0.9, 1.0, u)) * 0.24
		return p + Vector3(cos(float(w.phase) + u * TAU * 1.5), 0.0, sin(float(w.phase) + u * TAU * 1.5)) * spiral

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		var chest: Vector3 = kit.point(caster, "chest")
		var bump := 0.0
		if flowing and not wisps.is_empty():
			var ph := fmod(age, 1.0)
			bump = sin(ph / 0.3 * PI) if ph < 0.3 else 0.0
		_glint_at(flush, chest, 0.9, 0.16 * bump)
		_glint_at(flush2, chest, 0.6, 0.1 * bump)
		var alive := 0
		for w in wisps:
			# Validity first: a typed assignment of a freed mesh is itself an error.
			if not is_instance_valid(w.blue):
				continue
			var blue: MeshInstance3D = w.blue
			w.t = float(w.t) + dt
			if float(w.t) >= float(w.dur):
				if flowing:
					w.t = -randf() * 0.2
					w.dur = randf_range(0.6, 0.9)
					w.side = Vector3(randf() - 0.5, 0.0, randf() - 0.5).normalized()
					w.phase = randf() * TAU
				else:
					blue.done()
					_tail_done(w)
					_glint_at(w.get("glint"), Vector3.ZERO, 0.01, 0.0)
					continue
			alive += 1
			var u := float(w.t) / float(w.dur)
			if u < 0.0:
				blue.set_points(PackedVector3Array())
				_tail_set(w, PackedVector3Array())
				_glint_at(w.get("glint"), Vector3.ZERO, 0.01, 0.0)
				continue
			var span := maxf(kit.point(int(w.victim), "chest").distance_to(chest), 0.5)
			var u_tail := maxf(u - 0.6 / span, 0.0)
			var pts := PackedVector3Array()
			for k in 12:
				pts.append(_path(w, lerpf(u_tail, u, float(k) / 11.0)))
			blue.set_points(pts)
			_tail_set(w, pts)
			# A thin stream fades before it arrives (9.8): the heal reads as coming from one body.
			var fk := 1.0 - smoothstep(0.45, 0.85, u) if bool(w.get("fade", false)) else 1.0
			if not thin or fk < 1.0:
				blue.set_alpha(0.85 * fk)
				_tail_alpha(w, 0.8 * fk)
			_glint_at(w.get("glint"), pts[11], 0.07, 0.9 * fk * smoothstep(0.0, 0.1, u) * (1.0 - smoothstep(0.92, 1.0, u)))
		return flowing or alive > 0

	# The outer script's statics, by path (an inner class does not rely on reaching them by name).
	func _glint_new(color: Color, additive: bool) -> MeshInstance3D:
		return load(PATH).make_glint(self, color, additive)

	func _glint_at(g: MeshInstance3D, at: Vector3, size: float, alpha: float) -> void:
		load(PATH).set_glint(g, at, size, alpha)

	func _tail_set(w: Dictionary, pts: PackedVector3Array) -> void:
		var t: Variant = w.get("tail")
		if is_instance_valid(t) and t is MeshInstance3D:
			(t as MeshInstance3D).set_points(pts)

	func _tail_alpha(w: Dictionary, a: float) -> void:
		var t: Variant = w.get("tail")
		if is_instance_valid(t) and t is MeshInstance3D:
			(t as MeshInstance3D).set_alpha(a)

	func _tail_done(w: Dictionary) -> void:
		var t: Variant = w.get("tail")
		if is_instance_valid(t) and t is MeshInstance3D:
			(t as MeshInstance3D).done()

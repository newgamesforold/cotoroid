# SPDX-License-Identifier: GPL-3.0-or-later
#
# M4 ribbon and trail of the effects redesign: strips
# along a curve (helix, arc, sag, wavering line, or any points), camera-facing or standing on a
# given side vector, with a taper, UV scroll and streaks; and trails sampled from a moving point
# (a hand, a hip, a thrown blade). Geometry is rebuilt each tick (ImmediateMesh), so a family moves
# a ribbon simply by giving it new points.
#
# API (static):
#   var r := RIBBON.make(look, opts) -> Ribbon        a part, added to `look`
#       opts: width (m, 0.05), color (Color), alpha (1), blend ("add" | "mix" | "distort"),
#             taper ("none" | "head" | "tail" | "both"; "both" default), soft (0.7),
#             scroll (0), streaks (0), core (0), facing ("camera" | "side"), life_s (0: until
#             done()), strength (distort: 0.02), edge_alpha (distort: 0.35)
#       "distort" asks the kit for a distortion slot (M2): screen refraction at tier 3+, else the
#       edge-only rim; r.screen says which.
#   r.set_points(points: PackedVector3Array, sides := PackedVector3Array())  world points, tail
#       to head; `sides` (facing "side") the across direction per point
#   r.set_alpha(a)  r.set_width(w)  r.set_color(c)  r.done()
#   RIBBON.helix(foot, r_bottom, r_top, height, turns, phase, n := 48) -> {points, sides}
#       sides point outward (a band standing round the axis)
#   RIBBON.arc(a, b, bulge, side := Vector3.UP, n := 24) -> PackedVector3Array  (a curve bulging
#       `bulge` metres toward `side` in the middle)
#   RIBBON.sag(a, b, sag, n := 24) -> PackedVector3Array  (hangs `sag` metres down in the middle)
#   RIBBON.waver(a, b, amp, freq, t, seed := 0.0, n := 24) -> PackedVector3Array  (a sideways
#       sine noise, both ends fixed)
#   var tr := RIBBON.trail(look, source: Callable, length_s, opts) -> Trail   samples
#       source.call() -> Vector3 every tick and draws the last length_s seconds (opts as make);
#       tr.length_s can change (shorten to 0 to end it); tr.stop() ends it when it has shrunk
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RIBBON_ADD := preload("res://scripts/fx_redesign/shaders/fx_ribbon_add.gdshader")
const RIBBON_MIX := preload("res://scripts/fx_redesign/shaders/fx_ribbon_mix.gdshader")
const DISTORT_SCREEN := preload("res://scripts/fx_redesign/shaders/fx_distortion.gdshader")
const DISTORT_EDGE := preload("res://scripts/fx_redesign/shaders/fx_distortion_edge.gdshader")


static func make(look: Node, opts := {}) -> MeshInstance3D:
	var r := Ribbon.new()
	r.setup(look, opts)
	look.add_part(r)
	return r


static func trail(look: Node, source: Callable, length_s: float, opts := {}) -> MeshInstance3D:
	var t := Trail.new()
	t.setup(look, opts)
	t.source = source
	t.length_s = length_s
	look.add_part(t)
	return t


static func helix(foot: Vector3, r_bottom: float, r_top: float, height: float, turns: float, phase: float, n := 48) -> Dictionary:
	var points := PackedVector3Array()
	var sides := PackedVector3Array()
	for i in n:
		var f := float(i) / float(n - 1)
		var ang := phase + f * turns * TAU
		var out := Vector3(cos(ang), 0.0, sin(ang))
		points.append(foot + out * lerpf(r_bottom, r_top, f) + Vector3(0.0, f * height, 0.0))
		sides.append(Vector3.UP)
	return {"points": points, "sides": sides}


static func arc(a: Vector3, b: Vector3, bulge: float, side := Vector3.UP, n := 24) -> PackedVector3Array:
	var out := PackedVector3Array()
	for i in n:
		var f := float(i) / float(n - 1)
		out.append(a.lerp(b, f) + side.normalized() * bulge * 4.0 * f * (1.0 - f))
	return out


static func sag(a: Vector3, b: Vector3, amount: float, n := 24) -> PackedVector3Array:
	return arc(a, b, amount, Vector3.DOWN, n)


static func waver(a: Vector3, b: Vector3, amp: float, freq: float, t: float, seed := 0.0, n := 24) -> PackedVector3Array:
	var out := PackedVector3Array()
	var d := b - a
	var side := d.cross(Vector3.UP)
	side = side.normalized() if side.length() > 0.001 else Vector3.RIGHT
	var up := side.cross(d).normalized() if d.length() > 0.001 else Vector3.UP
	for i in n:
		var f := float(i) / float(n - 1)
		var env := sin(f * PI)
		var w := sin(f * freq * TAU + t * 7.0 + seed) * 0.6 + sin(f * freq * 2.3 * TAU - t * 5.0 + seed * 1.7) * 0.4
		var w2 := cos(f * freq * 1.7 * TAU + t * 6.0 + seed * 0.3)
		out.append(a + d * f + (side * w + up * w2 * 0.5) * amp * env)
	return out


class Ribbon extends MeshInstance3D:
	var width := 0.05
	var taper := "both"
	var facing := "camera"
	var life := 0.0
	var age := 0.0
	var held := false
	var screen := false
	var _mat: ShaderMaterial
	var _im: ImmediateMesh
	var _points := PackedVector3Array()
	var _sides := PackedVector3Array()
	var _over := false
	var _kit: Node = null
	var _look: Node = null

	func setup(look: Node, opts: Dictionary) -> void:
		_look = look
		_kit = look.get("kit")
		width = float(opts.get("width", 0.05))
		taper = str(opts.get("taper", "both"))
		facing = str(opts.get("facing", "camera"))
		life = float(opts.get("life_s", 0.0))
		_im = ImmediateMesh.new()
		mesh = _im
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		_mat = ShaderMaterial.new()
		var blend := str(opts.get("blend", "add"))
		if blend == "distort":
			screen = MODERN_FX.tier >= MODERN_FX.FULL and _kit != null and bool(_kit.grant_distortion(look))
			_mat.shader = DISTORT_SCREEN if screen else DISTORT_EDGE
			_mat.set_shader_parameter("uv_edge", 1.0)
			_mat.set_shader_parameter("strength", float(opts.get("strength", 0.02)))
			_mat.set_shader_parameter("edge_color", opts.get("color", PALETTE.FORCE_CORE))
			_mat.set_shader_parameter("edge_alpha", float(opts.get("edge_alpha", 0.35)))
			_mat.set_shader_parameter("edge_width", 0.04)
			_mat.set_shader_parameter("tint", PALETTE.FORCE_DEEP)
			_mat.set_shader_parameter("body_glow", 0.04)
		else:
			_mat.shader = RIBBON_MIX if blend == "mix" else RIBBON_ADD
			_mat.set_shader_parameter("color", opts.get("color", PALETTE.FORCE_CORE))
			_mat.set_shader_parameter("alpha", float(opts.get("alpha", 1.0)))
			_mat.set_shader_parameter("soft", float(opts.get("soft", 0.7)))
			_mat.set_shader_parameter("scroll", float(opts.get("scroll", 0.0)))
			_mat.set_shader_parameter("streaks", float(opts.get("streaks", 0.0)))
			_mat.set_shader_parameter("core", float(opts.get("core", 0.0)))
		material_override = _mat

	func set_points(points: PackedVector3Array, sides := PackedVector3Array()) -> void:
		_points = points
		_sides = sides
		_rebuild()

	func set_alpha(a: float) -> void:
		if _mat.shader == RIBBON_ADD or _mat.shader == RIBBON_MIX:
			_mat.set_shader_parameter("alpha", a)
		else:
			_mat.set_shader_parameter("fade", a)

	func set_width(w: float) -> void:
		width = w
		_rebuild()

	func set_color(c: Color) -> void:
		_mat.set_shader_parameter("color", c)
		_mat.set_shader_parameter("edge_color", c)

	func set_param(name: String, value: Variant) -> void:
		_mat.set_shader_parameter(name, value)

	func done() -> void:
		_over = true

	func _exit_tree() -> void:
		if screen and _kit != null and is_instance_valid(_kit):
			_kit.return_distortion(_look)
			screen = false

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		_mat.set_shader_parameter("time_s", age)
		if life > 0.0 and age >= life:
			return false
		if facing == "camera" and dt > 0.0:
			_rebuild()
		return not _over

	func _taper(f: float) -> float:
		match taper:
			"head":
				return 1.0 - smoothstep(0.7, 1.0, f)
			"tail":
				return smoothstep(0.0, 0.3, f)
			"both":
				return smoothstep(0.0, 0.15, f) * (1.0 - smoothstep(0.85, 1.0, f))
		return 1.0

	func _rebuild() -> void:
		_im.clear_surfaces()
		var n := _points.size()
		if n < 2:
			return
		var eye := Vector3.ZERO
		var cam: Camera3D = get_viewport().get_camera_3d() if is_inside_tree() else null
		if cam != null:
			eye = cam.global_position
		# The node sits at the origin (top level): the points are world points.
		global_transform = Transform3D.IDENTITY
		_im.surface_begin(Mesh.PRIMITIVE_TRIANGLE_STRIP, _mat)
		for i in n:
			var p := _points[i]
			var t := (_points[mini(i + 1, n - 1)] - _points[maxi(i - 1, 0)]).normalized()
			var side: Vector3
			if facing == "side" and i < _sides.size():
				side = _sides[i].normalized()
			else:
				var view := (eye - p).normalized() if cam != null else Vector3.BACK
				side = t.cross(view)
				side = side.normalized() if side.length() > 0.0001 else Vector3.UP
			var f := float(i) / float(n - 1)
			var k := _taper(f)
			var nrm := side.cross(t).normalized()
			_im.surface_set_color(Color(1, 1, 1, k))
			_im.surface_set_normal(nrm)
			_im.surface_set_uv(Vector2(f, 0.0))
			_im.surface_add_vertex(p - side * width * 0.5)
			_im.surface_set_color(Color(1, 1, 1, k))
			_im.surface_set_normal(nrm)
			_im.surface_set_uv(Vector2(f, 1.0))
			_im.surface_add_vertex(p + side * width * 0.5)
		_im.surface_end()


class Trail extends Ribbon:
	var source: Callable
	var length_s := 0.15
	var stopping := false
	var _samples: Array = []   # [age_at_sample, point]

	func stop() -> void:
		stopping = true

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		_mat.set_shader_parameter("time_s", age)
		if dt > 0.0 and not stopping and source.is_valid():
			_samples.append([age, source.call()])
		while not _samples.is_empty() and age - float(_samples[0][0]) > maxf(length_s, 0.0):
			_samples.pop_front()
		var pts := PackedVector3Array()
		for s in _samples:
			pts.append(s[1])
		_points = pts
		_rebuild()
		if stopping and _samples.size() < 2:
			return false
		if life > 0.0 and age >= life:
			return false
		return not _over

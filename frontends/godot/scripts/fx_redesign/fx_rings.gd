# SPDX-License-Identifier: GPL-3.0-or-later
#
# M6 ring and decal kit of the effects redesign: flat
# rings on the floor or in any plane (or facing the camera), clamping rings that close round a
# body, and decal stamps (dust sweep, scuff, scorch, frost, ink). Every factory adds the part to
# the look (fx_look.gd `add_part`) and returns it; parts end themselves after their life.
#
# API (static):
#   RINGS.ring(look, at, opts) -> Ring        a ring on a quad
#       opts: radius_from (m, 0), radius_to (m, 1), grow_s (0.3; ease-out), life_s (1.0),
#             width (m, 0.06), color (Color), alpha (1), tau (s, exp fade, 0.25; 0 = linear to
#             the end of life), blend ("add" | "mix"), fill (0..1), breakup (0..1 dust noise),
#             basis (Basis: the ring's plane is its x/z; default flat on the floor),
#             billboard (bool: face the camera), lift (m above `at`, 0.02)
#       ring.follow = callable(): Vector3 to move it each tick; ring.alpha_scale for a look curve
#   RINGS.clamp_rings(look, entity, opts) -> ClampRings   horizontal rings closing on a body
#       opts: heights ([0.45, 1.0, 1.45] m above the feet), from_r (0.7), to_r (0.35),
#             close_s (0.12), life_s (0.45), color, alpha (0.8), inner (minor radius, 0.012)
#   RINGS.decal(look, at, opts) -> Stamp or null (tier 1: decals off)
#       opts: kind ("dust_sweep" | "scuff" | "scorch" | "frost" | "ink"), size (Vector3 or float
#             m across, 2), yaw (radians; a sweep's long axis is local +z), color (Color, the
#             kind's default), alpha (0.35), fade_in_s (0.05), life_s (1.5)
#   Textures are made procedurally once per kind (no content).
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const RING_ADD := preload("res://scripts/fx_redesign/shaders/fx_ring_add.gdshader")
const RING_MIX := preload("res://scripts/fx_redesign/shaders/fx_ring_mix.gdshader")
const DECAL_SIZE := 128

static var _decal_textures := {}


static func ring(look: Node, at: Vector3, opts := {}) -> MeshInstance3D:
	var r := Ring.new()
	r.setup(opts)
	look.add_part(r)
	r.global_position = at + Vector3(0.0, float(opts.get("lift", 0.02)), 0.0)
	r.base = at
	r.tick(0.0)
	return r


static func clamp_rings(look: Node, entity: int, opts := {}) -> Node3D:
	var c := ClampRings.new()
	c.kit = look.get("kit")
	c.entity = entity
	look.add_part(c)
	c.setup(opts)
	return c


static func decal(look: Node, at: Vector3, opts := {}) -> Decal:
	if MODERN_FX.tier < MODERN_FX.FAST:
		return null
	var kind := str(opts.get("kind", "scuff"))
	var d := Stamp.new()
	d.texture_albedo = decal_texture(kind)
	var size: Variant = opts.get("size", 2.0)
	d.size = size if size is Vector3 else Vector3(float(size), 1.0, float(size))
	d.modulate = opts.get("color", _decal_color(kind))
	d.peak = float(opts.get("alpha", 0.35))
	d.fade_in = float(opts.get("fade_in_s", 0.05))
	d.life = float(opts.get("life_s", 1.5))
	d.upper_fade = 0.3
	d.lower_fade = 0.3
	d.cull_mask = 0xFFFFF
	d.albedo_mix = 1.0
	d.top_level = true
	look.add_part(d)
	d.global_position = at + Vector3(0.0, 0.3, 0.0)
	d.rotation.y = float(opts.get("yaw", 0.0))
	d.tick(0.0)
	return d


static func _decal_color(kind: String) -> Color:
	match kind:
		"scorch":
			return Color(0.05, 0.04, 0.035)
		"frost":
			return PALETTE.STASIS_ICE
		"ink":
			return PALETTE.DARK_INK
	return PALETTE.DUST.darkened(0.25)


## The procedural texture of a decal kind, made once (alpha carries the shape).
static func decal_texture(kind: String) -> Texture2D:
	if _decal_textures.has(kind):
		return _decal_textures[kind]
	var img := Image.create(DECAL_SIZE, DECAL_SIZE, false, Image.FORMAT_RGBA8)
	var noise := FastNoiseLite.new()
	noise.seed = kind.hash() & 0xFFFF
	noise.frequency = 0.06
	for y in DECAL_SIZE:
		for x in DECAL_SIZE:
			var u := (float(x) + 0.5) / DECAL_SIZE * 2.0 - 1.0
			var v := (float(y) + 0.5) / DECAL_SIZE * 2.0 - 1.0
			var n := noise.get_noise_2d(x, y) * 0.5 + 0.5
			var a := 0.0
			match kind:
				"dust_sweep":
					# A streak along v (the push direction), dense at its start, blurred along its length.
					var across := 1.0 - smoothstep(0.25, 0.9, absf(u))
					var along := (1.0 - smoothstep(0.6, 1.0, v)) * smoothstep(-1.0, -0.6, v)
					var streaks := noise.get_noise_2d(x * 3.0, y * 0.25) * 0.5 + 0.5
					a = across * along * (0.45 + 0.55 * streaks)
				"frost":
					var r := sqrt(u * u + v * v)
					a = (1.0 - smoothstep(0.55, 1.0, r)) * smoothstep(0.35, 0.7, n)
				_:
					var r2 := sqrt(u * u + v * v)
					a = (1.0 - smoothstep(0.35 + 0.35 * n, 1.0, r2)) * (0.5 + 0.5 * n)
			img.set_pixel(x, y, Color(1.0, 1.0, 1.0, clampf(a, 0.0, 1.0)))
	var tex := ImageTexture.create_from_image(img)
	_decal_textures[kind] = tex
	return tex


class Ring extends MeshInstance3D:
	var radius_from := 0.0
	var radius_to := 1.0
	var grow := 0.3
	var life := 1.0
	var width := 0.06
	var tau := 0.25
	var peak := 1.0
	var alpha_scale := 1.0
	var billboard := false
	var age := 0.0
	var held := false
	var base := Vector3.ZERO
	var follow: Callable
	var _mat: ShaderMaterial
	var _size := 1.0

	func setup(opts: Dictionary) -> void:
		radius_from = float(opts.get("radius_from", 0.0))
		radius_to = float(opts.get("radius_to", 1.0))
		grow = maxf(float(opts.get("grow_s", 0.3)), 0.001)
		life = float(opts.get("life_s", 1.0))
		width = float(opts.get("width", 0.06))
		tau = float(opts.get("tau", 0.25))
		peak = float(opts.get("alpha", 1.0))
		billboard = bool(opts.get("billboard", false))
		_size = maxf(radius_from, radius_to) + width * 2.0 + 0.05
		var quad := QuadMesh.new()
		quad.size = Vector2(_size * 2.0, _size * 2.0)
		if not billboard:
			quad.orientation = PlaneMesh.FACE_Y
		mesh = quad
		_mat = ShaderMaterial.new()
		_mat.shader = RING_MIX if str(opts.get("blend", "add")) == "mix" else RING_ADD
		_mat.set_shader_parameter("color", opts.get("color", PALETTE.FORCE_CORE))
		_mat.set_shader_parameter("fill", float(opts.get("fill", 0.0)))
		_mat.set_shader_parameter("breakup", float(opts.get("breakup", 0.0)))
		_mat.set_shader_parameter("seed", randf() * 10.0)
		material_override = _mat
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		top_level = true
		if opts.has("basis"):
			basis = opts.basis

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life:
			return false
		if follow.is_valid():
			global_position = follow.call()
		if billboard and is_inside_tree():
			var cam := get_viewport().get_camera_3d()
			if cam != null:
				global_basis = cam.global_basis
		var g := 1.0 - pow(1.0 - clampf(age / grow, 0.0, 1.0), 3.0)
		var r := lerpf(radius_from, radius_to, g)
		var a := peak * alpha_scale
		if tau > 0.0:
			a *= exp(-maxf(age - grow, 0.0) / tau)
		else:
			a *= 1.0 - clampf(age / life, 0.0, 1.0)
		_mat.set_shader_parameter("radius", r / _size)
		_mat.set_shader_parameter("width", width / _size)
		_mat.set_shader_parameter("alpha", a)
		return true


class ClampRings extends Node3D:
	var kit: Node
	var entity := -1
	var heights: Array = [0.45, 1.0, 1.45]
	var from_r := 0.7
	var to_r := 0.35
	var close := 0.12
	var life := 0.45
	var peak := 0.8
	var age := 0.0
	var held := false
	var _rings: Array[MeshInstance3D] = []
	var _mat: ShaderMaterial

	func setup(opts: Dictionary) -> void:
		heights = opts.get("heights", heights)
		from_r = float(opts.get("from_r", from_r))
		to_r = float(opts.get("to_r", to_r))
		close = maxf(float(opts.get("close_s", close)), 0.001)
		life = float(opts.get("life_s", life))
		peak = float(opts.get("alpha", peak))
		top_level = true
		var std := StandardMaterial3D.new()
		std.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		std.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		std.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		std.albedo_color = opts.get("color", PALETTE.FORCE_CORE)
		std.cull_mode = BaseMaterial3D.CULL_DISABLED
		for h in heights:
			var t := TorusMesh.new()
			var inner := float(opts.get("inner", 0.012))
			t.inner_radius = 1.0 - inner
			t.outer_radius = 1.0 + inner
			t.rings = 40
			t.ring_segments = 6
			var m := MeshInstance3D.new()
			m.mesh = t
			m.material_override = std
			m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			m.position.y = float(h)
			add_child(m)
			_rings.append(m)
		tick(0.0)

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life:
			return false
		if kit != null and is_instance_valid(kit) and entity >= 0:
			global_position = kit.feet(entity)
		var g := 1.0 - pow(1.0 - clampf(age / close, 0.0, 1.0), 2.0)
		var r := lerpf(from_r, to_r, g)
		var a := peak * (1.0 if age < close else exp(-(age - close) / 0.12))
		for m in _rings:
			m.scale = Vector3(r, 1.0, r)
			var mat := m.material_override as StandardMaterial3D
			var c := mat.albedo_color
			mat.albedo_color = Color(c.r, c.g, c.b, a)
		return true


class Stamp extends Decal:
	var peak := 0.35
	var fade_in := 0.05
	var life := 1.5
	var age := 0.0
	var held := false

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if age >= life:
			return false
		var a := peak * clampf(age / maxf(fade_in, 0.001), 0.0, 1.0) * (1.0 - smoothstep(life * 0.4, life, age))
		modulate.a = a
		return true

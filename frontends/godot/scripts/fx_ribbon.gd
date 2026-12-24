# SPDX-License-Identifier: GPL-3.0-or-later
#
# A `linked` emitter drawn as a ribbon: N live particles draw N - 1 connected quad segments
# joining consecutive particle positions (i to i + 1) and sharing the vertices between neighbours, instead of N
# separate camera-facing sprites. The particles are integrated here on the CPU, because the ribbon needs their
# positions (Godot's CPUParticles3D and GPUParticles3D keep them inside the engine): at the birth rate, from the
# emitter's rectangle, inside the spread cone, with `mass` as a signed pull and `drag` as `pow(drag, dt)` where
# it acts, living `lifeexp` seconds, with the width from the size controller and the colour and alpha from the
# start, middle and end values (the midpoint at half the life). Particles are kept in birth order, so segment i joins
# the i-th oldest to the next. One ImmediateMesh surface, a triangle strip of N vertex pairs (2 N vertices, N - 1
# segments), is rebuilt each frame in world space; the strip is turned about its own length to face the camera. The
# texture's U runs across the ribbon and V along it (the first frame of a flipbook).
#
# Cost: a few dozen GDScript operations per particle and frame; `cpu_usec` adds up the time of `step` and `build`
# at most MAX_PARTICLES particles per emitter. Presentation only.
extends Node3D

const FX := preload("res://scripts/fx_particles.gd")
const MAX_PARTICLES := 128
const MAX_STEP := 0.1

var rate := 0.0             # particles a second
var life := 1.0
var speed := 0.0
var rand_speed := 0.0
var spread := 0.0           # radians, the half-angle of the cone
var half_x := 0.0           # the emitter's rectangle, metres
var half_z := 0.0
var pull := 0.0             # m/s², downward
var drag := 0.0             # the factor kept per second where it acts, else 0
var sizes := [0.1, 0.1, 0.1]
var colours: Array = [Color.WHITE, Color.WHITE, Color.WHITE]
var uv_scale := Vector2.ONE
var uv_offset := Vector2.ZERO

var segments := 0           # segments in the last mesh (N - 1 for N live particles, 0 for fewer than 2)
var vertices := 0           # vertices of the last surface
var cpu_usec := 0           # time spent in `step` and `build`, microseconds

var _pos := PackedVector3Array()
var _vel := PackedVector3Array()
var _age := PackedFloat32Array()
var _carry := 0.0
var _rng := RandomNumberGenerator.new()
var _mesh := ImmediateMesh.new()
var _view: MeshInstance3D


## A ribbon node for emitter data `e`, `c` (the converter's emitter and controller dictionaries), or null without one.
static func make(e: Dictionary, c: Dictionary, texture: Texture2D, birthrate: float, seed_value: int) -> Node3D:
	var life_s := FX._value(c, "lifeexp", 0.0)
	var sizes_v := [FX._value(c, "sizestart", 0.0), FX._value(c, "sizemid", 0.0), FX._value(c, "sizeend", 0.0)]
	if texture == null or birthrate <= 0.0 or life_s <= 0.0 or float(sizes_v.max()) <= 0.0:
		return null
	var ribbon: Node3D = load("res://scripts/fx_ribbon.gd").new()
	ribbon.name = "Ribbon"
	ribbon.rate = birthrate
	ribbon.life = life_s
	ribbon.speed = FX._value(c, "velocity", 0.0)
	ribbon.rand_speed = maxf(0.0, FX._value(c, "randvel", 0.0))
	ribbon.spread = 0.5 * FX._value(c, "spread", 0.0)
	ribbon.half_x = 0.005 * FX._value(c, "xsize", 0.0)
	ribbon.half_z = 0.005 * FX._value(c, "ysize", 0.0)
	ribbon.pull = FX.mass_pull(c)
	ribbon.drag = FX._value(c, "drag", 0.0) if FX.drag_applies(e, c) else 0.0
	ribbon.sizes = sizes_v
	var alpha0 := FX._value(c, "alphastart", 1.0)
	ribbon.colours = [
		_colour(c, "colorstart", alpha0),
		_colour(c, "colormid", FX._value(c, "alphamid", 1.0)),
		_colour(c, "colorend", FX._value(c, "alphaend", 1.0)),
	]
	var h := maxi(int(e.get("x_grid", 1)), 1)
	var v := maxi(int(e.get("y_grid", 1)), 1)
	ribbon.uv_scale = Vector2(1.0 / h, 1.0 / v)
	if h * v > 1:
		var first := clampi(int(FX._value(c, "framestart", 0.0)), 0, h * v - 1)
		ribbon.uv_offset = Vector2(float(first % h) / h, float(floori(float(first) / h)) / v)
	ribbon._rng.seed = seed_value
	ribbon._setup(texture, str(e.get("blend", "")))
	return ribbon


static func _colour(c: Dictionary, key: String, alpha: float) -> Color:
	var v: Variant = c.get(key, null)
	if v is Array and v.size() >= 3:
		return Color(float(v[0]), float(v[1]), float(v[2]), alpha)
	return Color(1.0, 1.0, 1.0, alpha)


func _setup(texture: Texture2D, blend: String) -> void:
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.cull_mode = BaseMaterial3D.CULL_DISABLED
	m.vertex_color_use_as_albedo = true
	m.vertex_color_is_srgb = true
	m.albedo_texture = texture
	m.render_priority = FX.OVER_WATER_PRIORITY
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	if blend == "lighten":
		m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		m.disable_fog = true
	_view = MeshInstance3D.new()
	_view.name = "RibbonMesh"
	_view.mesh = _mesh
	_view.material_override = m
	_view.top_level = true       # the strip's vertices are world positions
	_view.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_view)


## Live particles.
func count() -> int:
	return _age.size()


## The position of live particle `i` (oldest first).
func position_of(i: int) -> Vector3:
	return _pos[i]


## Advances the particles `dt` seconds with the emitter at `xf` (world): ages and drops the dead (the oldest are first),
## moves the rest (pull, then drag, then the move), and spawns the births of the step.
func step(dt: float, xf: Transform3D) -> void:
	var t0 := Time.get_ticks_usec()
	dt = clampf(dt, 0.0, MAX_STEP)
	var dead := 0
	for i in _age.size():
		_age[i] += dt
		if _age[i] >= life:
			dead = i + 1
	if dead > 0:
		_pos = _pos.slice(dead)
		_vel = _vel.slice(dead)
		_age = _age.slice(dead)
	var keep := FX.drag_velocity(1.0, drag, dt)
	for i in _age.size():
		var v := _vel[i]
		v.y -= pull * dt
		v *= keep
		_vel[i] = v
		_pos[i] += v * dt
	_carry += rate * dt
	while _carry >= 1.0 and _age.size() < MAX_PARTICLES:
		_carry -= 1.0
		_spawn(xf, _rng.randf() * dt)
	_carry = minf(_carry, 1.0)
	cpu_usec += Time.get_ticks_usec() - t0


func _spawn(xf: Transform3D, age_now: float) -> void:
	var theta := _rng.randf() * spread
	var phi := _rng.randf() * TAU
	var dir := Vector3(sin(theta) * cos(phi), cos(theta), sin(theta) * sin(phi))
	var v := xf.basis * dir * (speed + _rng.randf() * rand_speed)
	var at := Vector3(_rng.randf_range(-half_x, half_x), 0.0, _rng.randf_range(-half_z, half_z))
	_pos.append(xf * at + v * age_now)
	_vel.append(v)
	_age.append(age_now)


static func _sample(a: float, b: float, c: float, f: float) -> float:
	return lerpf(a, b, f * 2.0) if f < 0.5 else lerpf(b, c, (f - 0.5) * 2.0)


func _colour_at(f: float) -> Color:
	var a: Color = colours[0]
	var b: Color = colours[1]
	var c: Color = colours[2]
	return Color(_sample(a.r, b.r, c.r, f), _sample(a.g, b.g, c.g, f), _sample(a.b, b.b, c.b, f), _sample(a.a, b.a, c.a, f))


## Rebuilds the strip for a camera at `cam_pos`: N live particles give 2 N vertices (a pair across the ribbon at each,
## width from the size controller) and N - 1 segments. Returns the segments. Fewer than 2 particles draw nothing.
func build(cam_pos: Vector3) -> int:
	var t0 := Time.get_ticks_usec()
	_mesh.clear_surfaces()
	var n := _age.size()
	segments = maxi(n - 1, 0)
	vertices = 0
	if n >= 2:
		_mesh.surface_begin(Mesh.PRIMITIVE_TRIANGLE_STRIP)
		for i in n:
			var f := clampf(_age[i] / life, 0.0, 1.0)
			var half := 0.5 * _sample(sizes[0], sizes[1], sizes[2], f)
			var along := _pos[mini(i + 1, n - 1)] - _pos[maxi(i - 1, 0)]
			var side := along.cross(cam_pos - _pos[i])
			side = side.normalized() * half if side.length_squared() > 1e-12 else Vector3(half, 0.0, 0.0)
			var colour := _colour_at(f)
			var v := float(i) / float(n - 1)
			_mesh.surface_set_color(colour)
			_mesh.surface_set_uv(Vector2(0.0, v) * uv_scale + uv_offset)
			_mesh.surface_add_vertex(_pos[i] - side)
			_mesh.surface_set_color(colour)
			_mesh.surface_set_uv(Vector2(1.0, v) * uv_scale + uv_offset)
			_mesh.surface_add_vertex(_pos[i] + side)
			vertices += 2
		_mesh.surface_end()
	cpu_usec += Time.get_ticks_usec() - t0
	return segments


func _process(delta: float) -> void:
	if not is_visible_in_tree():
		return
	step(delta, global_transform)
	var camera := get_viewport().get_camera_3d()
	build(camera.global_position if camera != null else global_position + Vector3.UP * 10.0)

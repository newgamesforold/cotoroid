# SPDX-License-Identifier: GPL-3.0-or-later
#
# Particle helpers of the effects redesign: grit, dust, motes and flakes as GPU particles (tier 2
# and up; tier 1 has none, 1.6), and orbiting debris drawn on the CPU (a MultiMesh). Shared by the
# families: dust for telekinesis and jumps, motes for gathers and heals, flakes for debris.
# Particle counts come from the kit's budget (`kit.particles(look, {2: n2, 3: n3, 4: n4})`, at most
# 250 per cast, 8.3), so a family states the brief's counts per tier and never exceeds the cap.
#
# API (static; each returns the part, already added to `look`, or null when `count` <= 0):
#   DUST.burst(look, at, count, opts) -> Emitter
#       opts: dir (Vector3 UP), cone_deg (180), speed (Vector2 1..3 m/s), gravity (-9.8 m/s2 on y),
#             life_s (0.8), size (Vector2 0.03..0.08 m), color (DUST), blend ("mix" | "add"),
#             emit_s (0: all at once; >0: spread over that time, a stream), shape ("point" |
#             "sphere" | "ring"), radius (m, for sphere / ring), ring_axis (Vector3 UP),
#             inward (m/s2 toward the centre: gather motes), damping (0), spin (deg/s, flakes),
#             local (bool: particles move with the emitter; gather motes), flakes (bool: dark
#             tumbling quads instead of soft puffs), fade (bool true: alpha falls over life)
#       emitter.follow = callable(): Vector3   move the emitter each tick
#       emitter.set_ring_radius(r)             a ring emitter's radius (a rolling front)
#       emitter.stop()                         stop emitting; it ends when the last one dies
#   DUST.orbiters(look, count, opts) -> Orbiters    debris turning round an axis, lifting
#       opts: center (callable(): Vector3, the column's foot), r_bottom (1.0), r_top (1.4),
#             height (2.4), turns_per_s (1.2), lift (m/s, 0.6), size (Vector2 0.03..0.09),
#             color (DUST)
#       orbiters.speed_scale (0..1, slows the turn), orbiters.drop() (fall with gravity, then end)
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")

static var _soft_tex: Texture2D = null


static func soft_texture() -> Texture2D:
	if _soft_tex == null:
		var g := Gradient.new()
		g.set_color(0, Color(1, 1, 1, 1))
		g.set_color(1, Color(1, 1, 1, 0))
		var t := GradientTexture2D.new()
		t.gradient = g
		t.fill = GradientTexture2D.FILL_RADIAL
		t.fill_from = Vector2(0.5, 0.5)
		t.fill_to = Vector2(1.0, 0.5)
		t.width = 64
		t.height = 64
		_soft_tex = t
	return _soft_tex


static func burst(look: Node, at: Vector3, count: int, opts := {}) -> GPUParticles3D:
	if count <= 0 or MODERN_FX.tier < MODERN_FX.FAST:
		return null
	var e := Emitter.new()
	e.setup(count, opts)
	look.add_part(e)
	e.global_position = at
	e.emitting = true
	return e


static func orbiters(look: Node, count: int, opts := {}) -> Node3D:
	if count <= 0 or MODERN_FX.tier < MODERN_FX.FAST:
		return null
	var o := Orbiters.new()
	o.setup(count, opts)
	look.add_part(o)
	o.tick(0.0)
	return o



class Emitter extends GPUParticles3D:
	var follow: Callable
	var age := 0.0
	var emit_for := 0.0
	var span := 1.0
	var held := false
	var _pm: ParticleProcessMaterial

	func setup(count: int, opts: Dictionary) -> void:
		var life := float(opts.get("life_s", 0.8))
		emit_for = float(opts.get("emit_s", 0.0))
		if emit_for > 0.0:
			amount = maxi(1, ceili(float(count) / emit_for * life))
			explosiveness = 0.0
		else:
			amount = count
			explosiveness = 1.0
			one_shot = true
		lifetime = life
		span = maxf(emit_for, 0.0) + life + 0.05
		local_coords = bool(opts.get("local", false))
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var size: Vector2 = opts.get("size", Vector2(0.03, 0.08))
		var q := QuadMesh.new()
		q.size = Vector2.ONE
		q.material = _draw_material(opts)
		draw_pass_1 = q
		_pm = ParticleProcessMaterial.new()
		_pm.direction = opts.get("dir", Vector3.UP)
		_pm.spread = float(opts.get("cone_deg", 180.0)) * 0.5
		var speed: Vector2 = opts.get("speed", Vector2(1.0, 3.0))
		_pm.initial_velocity_min = speed.x
		_pm.initial_velocity_max = speed.y
		_pm.gravity = Vector3(0.0, float(opts.get("gravity", -9.8)), 0.0)
		_pm.scale_min = size.x
		_pm.scale_max = size.y
		_pm.damping_min = float(opts.get("damping", 0.0))
		_pm.damping_max = float(opts.get("damping", 0.0))
		var inward := float(opts.get("inward", 0.0))
		if inward != 0.0:
			_pm.radial_accel_min = -inward
			_pm.radial_accel_max = -inward
		var spin := float(opts.get("spin", 0.0))
		if spin != 0.0:
			_pm.angular_velocity_min = -spin
			_pm.angular_velocity_max = spin
		var c: Color = opts.get("color", PALETTE.DUST)
		_pm.color = c
		if bool(opts.get("fade", true)):
			var g := Gradient.new()
			g.set_color(0, Color(1, 1, 1, 1))
			g.set_color(1, Color(1, 1, 1, 0))
			g.add_point(0.15, Color(1, 1, 1, 1))
			var gt := GradientTexture1D.new()
			gt.gradient = g
			_pm.color_ramp = gt
		match str(opts.get("shape", "point")):
			"sphere":
				_pm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
				_pm.emission_sphere_radius = float(opts.get("radius", 0.5))
			"ring":
				_pm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_RING
				_pm.emission_ring_axis = opts.get("ring_axis", Vector3.UP)
				_pm.emission_ring_radius = float(opts.get("radius", 1.0))
				_pm.emission_ring_inner_radius = float(opts.get("radius", 1.0)) * 0.9
				_pm.emission_ring_height = 0.05
		process_material = _pm
		visibility_aabb = AABB(Vector3(-12, -4, -12), Vector3(24, 10, 24))

	func _draw_material(opts: Dictionary) -> StandardMaterial3D:
		var m := StandardMaterial3D.new()
		m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		m.vertex_color_use_as_albedo = true
		m.billboard_mode = BaseMaterial3D.BILLBOARD_PARTICLES
		m.billboard_keep_scale = true
		if str(opts.get("blend", "mix")) == "add":
			m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		if not bool(opts.get("flakes", false)):
			m.albedo_texture = load("res://scripts/fx_redesign/fx_dust.gd").soft_texture()
		if MODERN_FX.tier >= MODERN_FX.FULL:
			m.proximity_fade_enabled = true
			m.proximity_fade_distance = 0.25
		return m

	func set_ring_radius(r: float) -> void:
		_pm.emission_ring_radius = maxf(r, 0.01)
		_pm.emission_ring_inner_radius = maxf(r * 0.9, 0.0)

	func stop() -> void:
		emitting = false
		span = minf(span, age + lifetime + 0.05)

	func set_held(h: bool) -> void:
		held = h
		speed_scale = 0.0 if h else 1.0

	func tick(dt: float) -> bool:
		if held:
			return true
		age += dt
		if follow.is_valid():
			global_position = follow.call()
		if emit_for > 0.0 and age >= emit_for and emitting:
			emitting = false
		return age < span


class Orbiters extends MultiMeshInstance3D:
	var center: Callable
	var r_bottom := 1.0
	var r_top := 1.4
	var height := 2.4
	var turns := 1.2
	var lift := 0.6
	var speed_scale := 1.0
	var held := false
	var dropping := false
	var age := 0.0
	var _phase: PackedFloat32Array
	var _h: PackedFloat32Array
	var _vy: PackedFloat32Array
	var _pos: PackedVector3Array
	var _foot := Vector3.ZERO

	func setup(count: int, opts: Dictionary) -> void:
		center = opts.get("center", Callable())
		r_bottom = float(opts.get("r_bottom", r_bottom))
		r_top = float(opts.get("r_top", r_top))
		height = float(opts.get("height", height))
		turns = float(opts.get("turns_per_s", turns))
		lift = float(opts.get("lift", lift))
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var size: Vector2 = opts.get("size", Vector2(0.03, 0.09))
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		var q := QuadMesh.new()
		q.size = Vector2.ONE
		var m := StandardMaterial3D.new()
		m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		m.vertex_color_use_as_albedo = true
		m.cull_mode = BaseMaterial3D.CULL_DISABLED
		q.material = m
		mm.mesh = q
		mm.instance_count = count
		multimesh = mm
		_phase = PackedFloat32Array()
		_h = PackedFloat32Array()
		_vy = PackedFloat32Array()
		_pos = PackedVector3Array()
		var rng := RandomNumberGenerator.new()
		rng.seed = count * 7919 + int(height * 100.0)
		var base: Color = opts.get("color", PALETTE.DUST)
		for i in count:
			_phase.append(rng.randf() * TAU)
			_h.append(rng.randf() * height)
			_vy.append(0.0)
			_pos.append(Vector3.ZERO)
			mm.set_instance_color(i, base.darkened(rng.randf() * 0.4))
			var s := rng.randf_range(size.x, size.y)
			mm.set_instance_transform(i, Transform3D(Basis().scaled(Vector3(s, s, s)), Vector3.ZERO))

	func drop() -> void:
		dropping = true
		age = 0.0

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if center.is_valid() and not dropping:
			_foot = center.call()
		var mm := multimesh
		for i in mm.instance_count:
			var p := _pos[i]
			if dropping:
				_vy[i] = _vy[i] - 9.8 * dt
				p += Vector3(0.0, _vy[i] * dt, 0.0)
				p.y = maxf(p.y, _foot.y)
			else:
				_phase[i] = _phase[i] + turns * TAU * dt * speed_scale * (0.8 + 0.4 * fmod(float(i) * 0.618, 1.0))
				_h[i] = fmod(_h[i] + lift * dt * speed_scale, height)
				var r := lerpf(r_bottom, r_top, _h[i] / height) * (0.55 + 0.45 * fmod(float(i) * 0.37, 1.0))
				p = _foot + Vector3(cos(_phase[i]) * r, _h[i], sin(_phase[i]) * r)
			_pos[i] = p
			var t := mm.get_instance_transform(i)
			var s := t.basis.get_scale().x
			var spin := Basis(Vector3(0.3, 1.0, 0.2).normalized(), _phase[i] * 2.0)
			mm.set_instance_transform(i, Transform3D(spin.scaled(Vector3(s, s, s)), p))
		return not (dropping and age > 0.6)

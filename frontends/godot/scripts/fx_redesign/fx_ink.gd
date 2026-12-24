# SPDX-License-Identifier: GPL-3.0-or-later
#
# M5 ink smoke of the effects redesign: the
# dark side's body. Dark puffs and wisps drawn with NORMAL blending (they occlude the scene, they
# never glow), a thin Force-blue band at their edge with an optional crimson band inside it (1.2a),
# falling and pooling instead of rising.
# GPU particles from tier 2 (tier 1 has none, 1.6); counts come from the kit's budget
# (`kit.particles(look, {2: n, 3: n, 4: n})`) and the caller passes the result in.
#
# API (static; each returns the emitter, already added to `look`, or null when `count` <= 0 or at
# tier 1):
#   INK.puffs(look, at, count, opts) -> InkEmitter     a burst (all at once, or over emit_s)
#   INK.stream(look, alive, opts) -> InkEmitter        a continuous source holding about `alive`
#                                                      puffs at once until stop() (a lasting look)
#       opts: body (Color, dark_ink), edge (Color, dark_crimson; the families pass force_core), edge2 /
#             edge2_amount (inner band, default 0; the families pass dark_crimson), edge_amount (0.7), edge_hdr
#             (1.2), alpha (0.75), erode (0.3), dir (Vector3.DOWN), cone_deg (180), speed (Vector2
#             0.2..0.8 m/s), gravity (-0.6 on y: it sinks), damping (0.6), life_s (1.1), size
#             (Vector2 0.12..0.3 m), shape ("point" | "sphere" | "ring" | "disc"), radius (m),
#             ring_axis (Vector3.UP), inward (m/s2 toward the emitter), emit_s (0: all at once),
#             local (bool: moves with the emitter)
#       emitter.follow = callable(): Vector3   move the emitter each tick
#                                              (never a lambda that reads a member of a part: the
#                                              emitter may outlive that part; copy it to locals)
#       emitter.set_ring_radius(r)             a ring emitter's radius (a rolling front)
#       emitter.stop()                         stop emitting; it ends when the last puff dies
#   INK.wisp_opts(extra) -> Dictionary         opts for thin fast wisps (small, quicker, thinner)
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_ink.gdshader")


static func puffs(look: Node, at: Vector3, count: int, opts := {}) -> GPUParticles3D:
	if count <= 0 or MODERN_FX.tier < MODERN_FX.FAST:
		return null
	var e := InkEmitter.new()
	e.setup(count, opts)
	look.add_part(e)
	e.global_position = at
	e.emitting = true
	return e


static func stream(look: Node, alive: int, opts := {}) -> GPUParticles3D:
	if alive <= 0 or MODERN_FX.tier < MODERN_FX.FAST:
		return null
	var o := opts.duplicate()
	var life := float(o.get("life_s", 1.1))
	var emit_s := float(o.get("emit_s", 600.0))
	o["emit_s"] = emit_s
	var count := ceili(float(alive) * emit_s / maxf(life, 0.05))
	var e := InkEmitter.new()
	e.setup(count, o)
	look.add_part(e)
	e.emitting = true
	return e


static func wisp_opts(extra := {}) -> Dictionary:
	var o := {"size": Vector2(0.06, 0.14), "speed": Vector2(0.5, 1.2), "life_s": 0.8, "edge_amount": 0.9, "alpha": 0.7}
	o.merge(extra, true)
	return o


class InkEmitter extends GPUParticles3D:
	var follow: Callable
	var age := 0.0
	var emit_for := 0.0
	var span := 1.0
	var held := false
	var _pm: ParticleProcessMaterial

	func setup(count: int, opts: Dictionary) -> void:
		var life := float(opts.get("life_s", 1.1))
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
		var size: Vector2 = opts.get("size", Vector2(0.12, 0.3))
		var q := QuadMesh.new()
		q.size = Vector2.ONE
		var m := ShaderMaterial.new()
		m.shader = SHADER
		m.set_shader_parameter("body", opts.get("body", PALETTE.DARK_INK))
		m.set_shader_parameter("edge", opts.get("edge", PALETTE.DARK_CRIMSON))
		m.set_shader_parameter("edge2", opts.get("edge2", PALETTE.DARK_CRIMSON))
		m.set_shader_parameter("edge2_amount", float(opts.get("edge2_amount", 0.0)))
		m.set_shader_parameter("edge_amount", float(opts.get("edge_amount", 0.7)))
		m.set_shader_parameter("edge_hdr", float(opts.get("edge_hdr", 1.2)))
		m.set_shader_parameter("alpha_max", float(opts.get("alpha", 0.75)))
		m.set_shader_parameter("erode", float(opts.get("erode", 0.3)))
		q.material = m
		draw_pass_1 = q
		_pm = ParticleProcessMaterial.new()
		_pm.direction = opts.get("dir", Vector3.DOWN)
		_pm.spread = float(opts.get("cone_deg", 180.0)) * 0.5
		var speed: Vector2 = opts.get("speed", Vector2(0.2, 0.8))
		_pm.initial_velocity_min = speed.x
		_pm.initial_velocity_max = speed.y
		_pm.gravity = Vector3(0.0, float(opts.get("gravity", -0.6)), 0.0)
		_pm.scale_min = size.x
		_pm.scale_max = size.y
		_pm.damping_min = float(opts.get("damping", 0.6))
		_pm.damping_max = float(opts.get("damping", 0.6))
		_pm.angle_min = 0.0
		_pm.angle_max = 360.0
		# The puff swells a little as it spreads, then thins out with its alpha ramp.
		var sc := Curve.new()
		sc.add_point(Vector2(0.0, 0.6))
		sc.add_point(Vector2(0.4, 1.0))
		sc.add_point(Vector2(1.0, 1.25))
		var sct := CurveTexture.new()
		sct.curve = sc
		_pm.scale_curve = sct
		var inward := float(opts.get("inward", 0.0))
		if inward != 0.0:
			_pm.radial_accel_min = -inward
			_pm.radial_accel_max = -inward
		var g := Gradient.new()
		g.set_color(0, Color(1, 1, 1, 0))
		g.add_point(0.12, Color(1, 1, 1, 1))
		g.add_point(0.55, Color(1, 1, 1, 0.8))
		g.set_color(g.get_point_count() - 1, Color(1, 1, 1, 0))
		var gt := GradientTexture1D.new()
		gt.gradient = g
		_pm.color_ramp = gt
		match str(opts.get("shape", "point")):
			"sphere":
				_pm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_SPHERE
				_pm.emission_sphere_radius = float(opts.get("radius", 0.5))
			"ring", "disc":
				_pm.emission_shape = ParticleProcessMaterial.EMISSION_SHAPE_RING
				_pm.emission_ring_axis = opts.get("ring_axis", Vector3.UP)
				_pm.emission_ring_radius = float(opts.get("radius", 1.0))
				_pm.emission_ring_inner_radius = float(opts.get("radius", 1.0)) * (0.9 if str(opts.get("shape")) == "ring" else 0.0)
				_pm.emission_ring_height = 0.05
		process_material = _pm
		visibility_aabb = AABB(Vector3(-12, -4, -12), Vector3(24, 10, 24))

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

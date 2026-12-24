# SPDX-License-Identifier: GPL-3.0-or-later
#
# Ground area of the effects redesign: the floor
# a power reaches, marked while it acts, so its size reads at a glance. A disc of the core's radius
# (look.area_radius) on the floor: a bright Force-blue rim, a swirl inside in the side's colours
# (light: gold, running outward; dark: ink pooled under a crimson-tinted swirl, running inward;
# universal: blue, turning in place), a dashed ring just inside the rim, and at the release a band
# that runs from the centre to the rim. It fades in, holds, and fades out.
#
# API (static):
#   GROUND.area(look, at, radius, opts) -> Area   added to the look (fx_look.gd add_part)
#       opts: side ("light" | "dark" | "universal"; default look.side()), hold_s (how long it stays
#             at full strength after the fade-in; < 0: until area.stop(), default look.arm_hold_s()),
#             fade_in_s (0.18), fade_out_s (0.45), alpha (1), fill (0.35), runes (0.6),
#             ripple (true: the release band at once; false: call area.ripple() yourself),
#             follow (Callable -> Vector3: the centre each frame, e.g. a caster-centred area)
#   area.stop()       start the fade-out now
#   area.ripple()     run the release band (again)
#   area.pulse(s)     brighten for s seconds (a damage tick inside the area)
# Tier 1 draws the rim alone (no swirl, no ink). The textures are procedural (no content).
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const SHADER_ADD := preload("res://scripts/fx_redesign/shaders/fx_ground_area_add.gdshader")
const SHADER_MIX := preload("res://scripts/fx_redesign/shaders/fx_ground_area_mix.gdshader")
## The reach sits at this fraction of the quad's half size (fx_ground_area.gdshaderinc FXG_EDGE).
const EDGE := 0.92
const LIFT := 0.03
const RIPPLE_S := 0.45


static func area(look: Node, at: Vector3, radius: float, opts := {}) -> Node3D:
	var a := Area.new()
	var side := str(opts.get("side", look.call("side") if look.has_method("side") else "universal"))
	var hold := float(opts.get("hold_s", look.call("arm_hold_s") if look.has_method("arm_hold_s") else 0.8))
	a.setup(maxf(radius, 0.3), side, hold, opts)
	look.add_part(a)
	a.global_position = at + Vector3(0.0, LIFT, 0.0)
	if bool(opts.get("ripple", true)):
		a.ripple()
	a.tick(0.0)
	return a


class Area extends Node3D:
	var follow: Callable
	var hold := 0.8
	var fade_in := 0.18
	var fade_out := 0.45
	var peak := 1.0
	var age := 0.0
	var held := false
	var stopping := -1.0
	var _rip := -1.0
	var _pulse := 0.0
	var _glow: MeshInstance3D
	var _ink: MeshInstance3D
	var _glow_mat: ShaderMaterial
	var _ink_mat: ShaderMaterial

	func setup(radius: float, side: String, hold_s: float, opts: Dictionary) -> void:
		hold = hold_s
		fade_in = maxf(float(opts.get("fade_in_s", fade_in)), 0.01)
		fade_out = maxf(float(opts.get("fade_out_s", fade_out)), 0.01)
		peak = float(opts.get("alpha", 1.0))
		if opts.has("follow"):
			follow = opts.follow
		top_level = true
		var acc := PALETTE.accent(side)
		var lite := MODERN_FX.tier < MODERN_FX.FAST
		var size := radius / EDGE
		var seed := randf() * 10.0
		var flow := float(acc.get("drift", 0.0))
		var fill := 0.0 if lite else float(opts.get("fill", 0.35))
		var runes := float(opts.get("runes", 0.6))
		# The dark side pools ink first, so the additive rim draws over it.
		if side == "dark" and not lite:
			_ink_mat = _material(SHADER_MIX, size, seed, flow, fill * 1.6, runes)
			_ink_mat.set_shader_parameter("fill_color", PALETTE.DARK_INK)
			_ink = _quad(size, _ink_mat)
		var fill_c: Color = PALETTE.FORCE_CORE
		match side:
			"light":
				fill_c = PALETTE.LIGHT_HEART
			"dark":
				fill_c = PALETTE.DARK_CRIMSON.darkened(0.2)
		_glow_mat = _material(SHADER_ADD, size, seed, flow, fill, runes)
		_glow_mat.set_shader_parameter("rim_color", PALETTE.hdr(PALETTE.FORCE_RIM, 1.4))
		_glow_mat.set_shader_parameter("fill_color", PALETTE.saturated(fill_c))
		_glow = _quad(size, _glow_mat)

	func _material(shader: Shader, _size: float, seed: float, flow: float, fill: float, runes: float) -> ShaderMaterial:
		var m := ShaderMaterial.new()
		m.shader = shader
		m.set_shader_parameter("seed", seed)
		m.set_shader_parameter("flow", flow)
		m.set_shader_parameter("fill", fill)
		m.set_shader_parameter("runes", runes)
		m.set_shader_parameter("alpha", 0.0)
		return m

	func _quad(size: float, mat: ShaderMaterial) -> MeshInstance3D:
		var q := QuadMesh.new()
		q.size = Vector2(size * 2.0, size * 2.0)
		q.orientation = PlaneMesh.FACE_Y
		var m := MeshInstance3D.new()
		m.mesh = q
		m.material_override = mat
		m.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(m)
		return m

	func stop() -> void:
		if stopping < 0.0:
			stopping = age

	func ripple() -> void:
		_rip = 0.0

	func pulse(seconds := 0.25) -> void:
		_pulse = maxf(_pulse, seconds)

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if stopping < 0.0 and hold >= 0.0 and age >= fade_in + hold:
			stopping = fade_in + hold
		var a := clampf(age / fade_in, 0.0, 1.0)
		if stopping >= 0.0:
			var out := (age - stopping) / fade_out
			if out >= 1.0:
				return false
			a *= 1.0 - out
		if _pulse > 0.0:
			a *= 1.0 + 0.5 * clampf(_pulse / 0.25, 0.0, 1.0)
			_pulse = maxf(_pulse - dt, 0.0)
		if follow.is_valid():
			global_position = (follow.call() as Vector3) + Vector3(0.0, LIFT, 0.0)
		var r := -1.0
		if _rip >= 0.0:
			_rip += dt
			r = _rip / RIPPLE_S
			if r > 1.05:
				_rip = -1.0
				r = -1.0
		for m in [_glow_mat, _ink_mat]:
			if m == null:
				continue
			m.set_shader_parameter("alpha", a * peak)
			m.set_shader_parameter("phase", age)
			m.set_shader_parameter("ripple", r)
		return true

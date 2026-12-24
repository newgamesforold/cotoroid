# SPDX-License-Identifier: GPL-3.0-or-later
#
# Parts of the Suppression family (light_suppress.gd): what the
# Force tears off a target. Not a family (the leading "_" keeps the registry's scan off it).
#
#   SUP.shell(look, entity, opts) -> Shell   the glow that protects the target: a pale fresnel shell on twins
#       of the creature's own meshes (scripts/body_twins.gd), shown only below a line that sinks from the head to
#       the feet (the glow is stripped away downward), with an optional crack pattern that runs across it
#       (Breach). It hides while something else surrounds the creature (brief 10 rule 2) and returns after.
#       opts: color_low, color_high, seam_color, level (1.0), cracks (cell count per metre; 0 none; tier 2+),
#             fade_in (0.12), fade_out (0.15)
#       shell.set_strip(m)      the line's height above the feet in metres (1000: nothing stripped)
#       shell.set_crack(c)      0..1, how far the cracks have run
#       shell.end()             fades it out and frees the twins
#   SUP.shards(look, n, opts) -> Shards     n shards of the shell breaking off, falling, spinning and dissolving
#       opts: entity, color, life_s (0.55..0.85), gravity (-6), radius (0.3, the body's), start_at /
#             spread_s (the spawns spread over this time, from `start_at`), top_m / bottom_m (the height of a
#             spawn follows the tear line from the top to the bottom over the spread), size (0.07)
#       shards.mean_vy()        mean vertical speed of the shards in flight (negative: falling)
# Every part has `tick(dt) -> bool` and `set_held(bool)` (fx_look.gd), is frozen with the clock and ends itself.
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const TWINS := preload("res://scripts/body_twins.gd")
const SHELL_SHADER := preload("res://scripts/fx_redesign/shaders/fx_suppress_shell.gdshader")

const TWIN_META := "aura_twin"
const HIDE_S := 0.15
const REBUILD_CHECK := 0.5


static func shell(look: Node, entity: int, opts := {}) -> Node3D:
	var s := Shell.new()
	look.add_part(s)
	s.setup(look, entity, opts)
	return s


static func shards(look: Node, n: int, opts := {}) -> Node3D:
	if n <= 0:
		return null
	var s := Shards.new()
	look.add_part(s)
	s.setup(look, n, opts)
	return s


class Shell extends Node3D:
	var look: Node
	var kit: Node
	var entity := -1
	var material: ShaderMaterial
	var level := 1.0
	var held := false
	var ending := false
	var age := 0.0
	var rebuilds := 0
	var _twins: Array = []
	var _body: Node3D = null
	var _fade := 0.0
	var _env := 1.0
	var _fade_in := 0.12
	var _fade_out := 0.15
	var _strip := 1000.0
	var _crack := 0.0
	var _check := 0.0
	var _gone := false
	var _first := true
	var _cracks_on := false

	func setup(owner_look: Node, who: int, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = who
		name = "SuppressShell"
		level = float(opts.get("level", 1.0))
		_fade_in = maxf(float(opts.get("fade_in", 0.12)), 0.01)
		_fade_out = maxf(float(opts.get("fade_out", 0.15)), 0.01)
		material = ShaderMaterial.new()
		material.shader = SHELL_SHADER
		material.set_shader_parameter("tint_low", opts.get("color_low", PALETTE.FORCE_CORE))
		material.set_shader_parameter("tint_high", opts.get("color_high", PALETTE.FORCE_RIM))
		material.set_shader_parameter("seam_tint", opts.get("seam_color", PALETTE.FORCE_RIM.lerp(Color.WHITE, 0.5)))
		# Tier 1: no cracks (the loop in the shader is the dear part).
		_cracks_on = float(opts.get("cracks", 0.0)) > 0.0
		material.set_shader_parameter("crack_cells", maxf(float(opts.get("cracks", 4.0)), 1.0))
		_make_twins()
		tick(0.0)

	func set_strip(m: float) -> void:
		_strip = m

	func set_crack(c: float) -> void:
		_crack = clampf(c, 0.0, 1.0) if _cracks_on else 0.0

	func set_held(h: bool) -> void:
		held = h

	func end() -> void:
		ending = true

	func twin_count() -> int:
		return _twins.size()

	func _find_body() -> Node3D:
		if kit != null and kit.has_method("body"):
			var b: Variant = kit.body(entity)
			if is_instance_valid(b) and b is Node3D:
				return b
		return null

	func _make_twins() -> void:
		_body = _find_body()
		if _body != null:
			TWINS.make(_body, material, "SuppressTwin", TWIN_META, _twins)
		if not _twins.is_empty() and kit != null and kit.has_method("count"):
			kit.count("suppress_twins", _twins.size())

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if kit == null or not is_instance_valid(kit) or not kit.alive(entity):
			_release()
			return false
		var hidden: bool = bool(kit.envelops(entity, look)) if kit.has_method("envelops") else false
		if _first:
			_first = false
			_env = 0.0 if hidden else 1.0
		else:
			_env = move_toward(_env, 0.0 if hidden else 1.0, dt / HIDE_S)
		if ending:
			_fade = maxf(_fade - dt / _fade_out, 0.0)
			if _fade <= 0.0:
				_release()
				return false
		else:
			_fade = minf(_fade + dt / _fade_in, 1.0)
		var body := _find_body()
		if body != _body:
			TWINS.free_all(_twins)
			_make_twins()
		_check -= dt
		var flags := TWINS.sync(_twins, _fade * _env > 0.003)
		if (flags & TWINS.STALE) != 0 or (_check <= 0.0 and _twins.is_empty()):
			TWINS.free_all(_twins)
			_make_twins()
			rebuilds += 1
		if _check <= 0.0:
			_check = REBUILD_CHECK
		var feet: Vector3 = kit.feet(entity)
		var head_y: float = float(kit.point(entity, "head").y)
		material.set_shader_parameter("level", level * _fade * _env)
		material.set_shader_parameter("t", age)
		material.set_shader_parameter("strip_y", feet.y + _strip if _strip < 900.0 else 1000.0)
		material.set_shader_parameter("crack", _crack)
		material.set_shader_parameter("crack_from", kit.point(entity, "chest"))
		material.set_shader_parameter("body_y0", feet.y)
		material.set_shader_parameter("body_h", maxf(head_y - feet.y + 0.14, 0.4))
		return true

	func _release() -> void:
		if _gone:
			return
		_gone = true
		TWINS.free_all(_twins)

	func _exit_tree() -> void:
		_release()


class Shards extends MultiMeshInstance3D:
	var look: Node
	var kit: Node
	var entity := -1
	var held := false
	var age := 0.0
	var gravity := -6.0
	var radius := 0.3
	var _spawn: Array = []    # [time, height_m, angle], sorted by time
	var _pos := PackedVector3Array()
	var _vel := PackedVector3Array()
	var _axis := PackedVector3Array()
	var _spin := PackedFloat32Array()
	var _born := PackedFloat32Array()   # age at spawn; < 0: not yet
	var _life := PackedFloat32Array()
	var _size := PackedFloat32Array()
	var _color := Color.WHITE
	var _count := 0
	var _last := Vector3.ZERO

	func setup(owner_look: Node, n: int, opts: Dictionary) -> void:
		look = owner_look
		kit = look.get("kit")
		entity = int(opts.get("entity", -1))
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		gravity = float(opts.get("gravity", -6.0))
		radius = float(opts.get("radius", 0.3))
		_color = opts.get("color", PALETTE.FORCE_RIM)
		_count = n
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.mesh = _shard_mesh()
		mm.instance_count = n
		multimesh = mm
		var rng := RandomNumberGenerator.new()
		rng.seed = n * 7919 + 17
		var start_at := float(opts.get("start_at", 0.0))
		var spread := maxf(float(opts.get("spread_s", 0.3)), 0.01)
		var top_m := float(opts.get("top_m", 1.8))
		var bottom_m := float(opts.get("bottom_m", 0.0))
		var base := float(opts.get("size", 0.07))
		var life_lo := float(opts.get("life_s", 0.7)) * 0.75
		var life_hi := float(opts.get("life_s", 0.7)) * 1.2
		for i in n:
			var f := (float(i) + rng.randf()) / float(n)
			_spawn.append([start_at + f * spread, lerpf(top_m, bottom_m, f) + rng.randf_range(-0.1, 0.1), rng.randf() * TAU])
			_pos.append(Vector3.ZERO)
			_vel.append(Vector3.ZERO)
			_axis.append(Vector3(rng.randf_range(-1.0, 1.0), rng.randf_range(-1.0, 1.0), rng.randf_range(-1.0, 1.0)).normalized())
			_spin.append(rng.randf_range(6.0, 14.0) * (1.0 if rng.randf() > 0.5 else -1.0))
			_born.append(-1.0)
			_life.append(rng.randf_range(life_lo, life_hi))
			_size.append(base * rng.randf_range(0.6, 1.3))
			mm.set_instance_transform(i, Transform3D(Basis().scaled(Vector3.ZERO), Vector3.ZERO))
			mm.set_instance_color(i, Color(0, 0, 0, 1))
		var m := StandardMaterial3D.new()
		m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		m.vertex_color_use_as_albedo = true
		m.cull_mode = BaseMaterial3D.CULL_DISABLED
		mm.mesh.surface_set_material(0, m)
		visibility_aabb_hint()
		tick(0.0)

	func visibility_aabb_hint() -> void:
		custom_aabb = AABB(Vector3(-40, -10, -40), Vector3(80, 30, 80))

	## A thin diamond: a sliver of glass.
	func _shard_mesh() -> ArrayMesh:
		var verts := PackedVector3Array([Vector3(0.0, 0.7, 0.0), Vector3(-0.22, 0.0, 0.0), Vector3(0.0, -0.5, 0.0), Vector3(0.22, 0.0, 0.0)])
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = verts
		arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.BACK, Vector3.BACK, Vector3.BACK, Vector3.BACK])
		arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2, 0, 2, 3])
		var mesh := ArrayMesh.new()
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		return mesh

	func set_held(h: bool) -> void:
		held = h

	## Mean vertical speed (m/s) of the shards in flight; 0 when none.
	func mean_vy() -> float:
		var sum := 0.0
		var n := 0
		for i in _count:
			if _born[i] >= 0.0 and age - _born[i] < _life[i]:
				sum += _vel[i].y
				n += 1
		return sum / float(n) if n > 0 else 0.0

	func in_flight() -> int:
		var n := 0
		for i in _count:
			if _born[i] >= 0.0 and age - _born[i] < _life[i]:
				n += 1
		return n

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		if kit != null and is_instance_valid(kit) and kit.alive(entity):
			_last = kit.feet(entity)
		var mm := multimesh
		var alive := false
		for i in _count:
			var spawn: Array = _spawn[i]
			if _born[i] < 0.0:
				if age < float(spawn[0]):
					alive = true
					continue
				_born[i] = age
				var ang := float(spawn[2])
				var out := Vector3(cos(ang), 0.0, sin(ang))
				_pos[i] = _last + out * radius + Vector3(0.0, float(spawn[1]), 0.0)
				_vel[i] = out * randf_range(0.3, 0.9) + Vector3(0.0, randf_range(-0.2, -0.6), 0.0)
			var life := _life[i]
			var a := age - _born[i]
			if a >= life:
				mm.set_instance_transform(i, Transform3D(Basis().scaled(Vector3.ZERO), Vector3.ZERO))
				continue
			alive = true
			_vel[i] = _vel[i] + Vector3(0.0, gravity * dt, 0.0)
			_pos[i] = _pos[i] + _vel[i] * dt
			var f := a / life
			var s := _size[i] * (1.0 - 0.6 * f)
			var basis := Basis(_axis[i], _spin[i] * a).scaled(Vector3(s, s * 1.6, s))
			mm.set_instance_transform(i, Transform3D(basis, _pos[i]))
			var fade := (1.0 - f * f) * smoothstep(0.0, 0.06, a)
			mm.set_instance_color(i, Color(_color.r * fade, _color.g * fade, _color.b * fade, 1.0))
		return alive

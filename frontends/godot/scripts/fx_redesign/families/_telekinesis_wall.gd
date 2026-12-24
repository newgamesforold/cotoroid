# SPDX-License-Identifier: GPL-3.0-or-later
#
# The Force Wave's wall of Force and the Force Push's
# pinned burst. Not a family (the leading "_" keeps the registry's scan off it).
#
#   Wall      an open ring band 1.6 m high (an additive streak shader on a procedural ring mesh), a part
#             of the look; the look sets `radius`, `centre` and `fade` each frame.
#   PinBurst  the Push's blue burst that rides the victim: a refraction shell on the victim's chest, a
#             smear trail behind it along the path, and a fade as the victim lands.
extends RefCounted

const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const DISTORT := preload("res://scripts/fx_redesign/fx_distortion.gd")
const RIBBON := preload("res://scripts/fx_redesign/fx_ribbon.gd")
const SHADER := preload("res://scripts/fx_redesign/shaders/fx_tk_wall.gdshader")
const PARTS := preload("res://scripts/fx_redesign/families/_telekinesis_parts.gd")

const WALL_HEIGHT := 1.6
const SEGMENTS := 72

class Wall extends MeshInstance3D:
	static var _mesh: ArrayMesh = null
	var centre := Vector3.ZERO
	var radius := 0.2
	var fade := 1.0
	var age := 0.0
	var held := false
	var over := false
	var _mat: ShaderMaterial

	## A unit open ring (radius 1, height 1): UV.x round it, UV.y up.
	static func ring_mesh() -> ArrayMesh:
		if _mesh != null:
			return _mesh
		var verts := PackedVector3Array()
		var uvs := PackedVector2Array()
		var idx := PackedInt32Array()
		for i in SEGMENTS + 1:
			var a := TAU * float(i) / float(SEGMENTS)
			var p := Vector3(cos(a), 0.0, sin(a))
			verts.append(p)
			uvs.append(Vector2(float(i) / float(SEGMENTS), 0.0))
			verts.append(p + Vector3(0.0, 1.0, 0.0))
			uvs.append(Vector2(float(i) / float(SEGMENTS), 1.0))
		for i in SEGMENTS:
			var k := i * 2
			idx.append_array(PackedInt32Array([k, k + 1, k + 2, k + 1, k + 3, k + 2]))
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = verts
		arrays[Mesh.ARRAY_TEX_UV] = uvs
		arrays[Mesh.ARRAY_INDEX] = idx
		_mesh = ArrayMesh.new()
		_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		return _mesh

	func setup() -> void:
		mesh = ring_mesh()
		top_level = true
		cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		extra_cull_margin = 16.0
		_mat = ShaderMaterial.new()
		_mat.shader = SHADER
		_mat.set_shader_parameter("color", PALETTE.FORCE_CORE)
		_mat.set_shader_parameter("rim_color", PALETTE.FORCE_RIM)
		_mat.set_shader_parameter("seed", randf() * 10.0)
		_mat.set_shader_parameter("alpha", 0.0)
		material_override = _mat
		visibility_aabb_hint()

	func visibility_aabb_hint() -> void:
		custom_aabb = AABB(Vector3(-16, -1, -16), Vector3(32, 4, 32))

	func place() -> void:
		global_basis = Basis().scaled(Vector3(radius, WALL_HEIGHT, radius))
		global_position = centre

	func done() -> void:
		over = true

	func set_held(h: bool) -> void:
		held = h

	func tick(dt: float) -> bool:
		if held:
			dt = 0.0
		age += dt
		_mat.set_shader_parameter("time_s", age)
		_mat.set_shader_parameter("alpha", 0.9 * fade)
		place()
		return not over


static func wall(look: Node) -> Node:
	var w := Wall.new()
	w.setup()
	look.add_part(w)
	return w


## The Push's burst riding `entity`: starts where the victim stands, follows its chest for the flight, smears
## back along the path and dissipates once it stops (or after MAX_S). `r` is the shell radius.
class PinBurst extends Node:
	const MAX_S := 1.0
	const MIN_S := 0.2
	const FADE_S := 0.3
	const STILL_SPEED := 0.6
	var look: Node
	var kit: Node
	var entity := -1
	var radius := 1.2
	var shell: MeshInstance3D
	var smear: MeshInstance3D
	var age := 0.0
	var landed := -1.0
	var still := 0.0
	var held := false
	var _last := Vector3.ZERO
	var _dir := Vector3.RIGHT
	var _seeded := false

	func set_held(h: bool) -> void:
		held = h

	func begin(from: Vector3) -> void:
		var at: Vector3 = kit.point(entity, "chest")
		_last = at
		var away := at - from
		away.y = 0.0
		_dir = away.normalized() if away.length() > 0.001 else Vector3.RIGHT
		shell = DISTORT.make(look, "hemisphere", {"radius": 1.0, "strength": 0.03, "edge_alpha": 0.5, "life": MAX_S + FADE_S + 0.2})
		# Locals, not members: the trail is a part of its own and must not hold this one, which may be freed first.
		var runner := kit
		var who := entity
		smear = RIBBON.trail(look, func() -> Vector3: return runner.point(who, "chest"), 0.3,
			{"width": 0.5, "color": PALETTE.FORCE_RIM, "alpha": 0.55, "taper": "tail", "streaks": 0.8, "scroll": 3.0, "soft": 0.9})
		_apply(0.0)

	func _apply(dt: float) -> void:
		var at: Vector3 = kit.point(entity, "chest")
		if dt > 0.0:
			var v := (at - _last) / dt
			if v.length() > 1.0:
				_dir = Vector3(v.x, 0.0, v.z).normalized() if Vector2(v.x, v.z).length() > 0.5 else _dir
			still = still + dt if v.length() < STILL_SPEED else 0.0
		_last = at
		var grow := 1.0 - pow(1.0 - clampf(age / 0.1, 0.0, 1.0), 2.0)
		var s := maxf(radius * lerpf(0.5, 1.0, grow), 0.05)
		var k := 1.0
		if landed >= 0.0:
			k = 1.0 - clampf((age - landed) / FADE_S, 0.0, 1.0)
			s *= lerpf(1.0, 1.4, 1.0 - k)
		if is_instance_valid(shell):
			shell.global_position = at
			# +y of the dome runs the way the body flies; it is longer along the flight than across it.
			shell.global_basis = PARTS.basis_along(_dir).scaled(Vector3(s, s * 1.15, s))
			shell.set_fade(k)
		if is_instance_valid(smear):
			smear.set_alpha(0.55 * k)

	func tick(dt: float) -> bool:
		if held:
			return true
		age += dt
		if not kit.alive(entity):
			_end()
			return false
		_apply(dt)
		if landed < 0.0 and ((age >= MIN_S and still >= 0.1) or age >= MAX_S):
			landed = age
			if is_instance_valid(smear):
				smear.stop()
		if landed >= 0.0 and age - landed >= FADE_S:
			_end()
			return false
		return true

	func _end() -> void:
		for n in [shell, smear]:
			if is_instance_valid(n):
				n.done()
		if is_instance_valid(smear):
			smear.stop()


static func pin_burst(look: Node, entity: int, from: Vector3, r: float) -> Node:
	var p := PinBurst.new()
	p.look = look
	p.kit = look.kit
	p.entity = entity
	p.radius = r
	look.add_part(p)
	p.begin(from)
	return p

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Hit ripples on force fields (modern effects, group D). A force field or additive hologram
# surface (shaders/fx_forcefield.gdshaderinc) draws a ring that runs out from a spot where it
# was struck, from effects tier 1 up. The shader takes the spot and the age of up to two ripples
# per mesh as instance uniforms (`fx_hit_a`, `fx_hit_b`: world position, age in seconds);
# this file chooses the meshes and keeps the ages.
#
# Which meshes: those in the group FIELD_GROUP, which area_lighting.gd gives the meshes whose
# material it built as a force field (the content's water procedure over an additive texture)
# and mesh_fx.gd the meshes of a hologram or keyed additive surface. `hit(tree, point)` ripples
# every such mesh whose box, grown by `reach`, holds the point.
#
# The event: a shot that strikes a room's or a door's collision and is stopped there (the
# frontend's own ray test in scripts/combat_fx.gd `_find_wall`, an effect of a bolt that missed;
# nothing the core decided) calls `hit`. There is no other frontend event that says "a shot hit
# this thing": a hit on a creature goes to the creature. Presentation only.
extends RefCounted

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const PALETTE := preload("res://scripts/fx_redesign/fx_palette.gd")
const FIELD_GROUP := "fx_field_meshes"
const A := "fx_hit_a"
const B := "fx_hit_b"
const MAX_LIVE := 12
# (fx-redesign 4.4) A ring 0.06 m wide that lives 1.2 s (the shader's own 1.6 s timeline is played
# faster), and a few sparks at the struck point from tier 2.
const WIDTH := 0.06
const LIFE := 1.2
const SHADER_LIFE := 1.6          # the shader's FX_RIPPLE_LIFE
const WIDTH_UNIFORM := "fx_hit_width"
const MAX_SPARKS := 8             # spark bursts alive at once; one refused is counted
const SPARK_LIFE := 0.6

## What the redesigned paths did or turned away (the smoke reads it).
static var counts := {"sparks": 0, "sparks_refused": 0, "recycled": 0}
static var _sparks_live := 0

## {"mesh": MeshInstance3D, "slot": "fx_hit_a"|"fx_hit_b", "point": Vector3, "age": float}
static var _live: Array[Dictionary] = []
static var _driver: Node
static var _flip := false


## Tags `mesh` as a force field a shot can ripple.
static func mark(mesh: Node) -> void:
	if mesh != null and not mesh.is_in_group(FIELD_GROUP):
		mesh.add_to_group(FIELD_GROUP)


## Starts a ripple at world `point` on every force-field mesh in `tree` whose box, grown by
## `reach` metres, holds it. Returns how many meshes ripple. Does nothing at effects tier 0
## (the shader draws the original there).
static func hit(tree: SceneTree, point: Vector3, reach := 0.6) -> int:
	if tree == null or MODERN_FX.tier < 1:
		return 0
	var count := 0
	for found in tree.get_nodes_in_group(FIELD_GROUP):
		var mesh := found as MeshInstance3D
		if mesh == null or not is_instance_valid(mesh) or mesh.mesh == null or not mesh.is_inside_tree() or not mesh.is_visible_in_tree():
			continue
		var box := (mesh.global_transform * mesh.mesh.get_aabb()).grow(reach)
		if not box.has_point(point):
			continue
		_start(mesh, point)
		count += 1
	if count > 0:
		_ensure_driver(tree)
	return count


static func _start(mesh: MeshInstance3D, point: Vector3) -> void:
	# A second hit on a mesh that already has one goes to the other slot; two at once at most.
	var used := 0
	for r in _live:
		if r["mesh"] == mesh:
			used += 1
	_flip = not _flip
	var slot := A if _flip else B
	for i in range(_live.size() - 1, -1, -1):
		var r: Dictionary = _live[i]
		if r["mesh"] == mesh and (r["slot"] == slot or used >= 2):
			_live.remove_at(i)
			used -= 1
			break
	if _live.size() >= MAX_LIVE:
		var oldest: Dictionary = _live.pop_front()
		_clear(oldest)
		counts["recycled"] += 1
	_live.append({"mesh": mesh, "slot": slot, "point": point, "age": 0.0})
	mesh.set_instance_shader_parameter(slot, Vector4(point.x, point.y, point.z, 0.0))
	mesh.set_instance_shader_parameter(WIDTH_UNIFORM, WIDTH)
	if MODERN_FX.tier >= MODERN_FX.FAST and mesh.is_inside_tree():
		_spark(mesh.get_tree(), point)


## The seconds a ripple lives now.
static func life() -> float:
	return LIFE


# A few sparks at the struck point (tier 2 and up): CPU particles that free themselves.
static func _spark(tree: SceneTree, point: Vector3) -> void:
	if _sparks_live >= MAX_SPARKS or tree == null or tree.root == null:
		counts["sparks_refused"] += 1
		return
	var p := CPUParticles3D.new()
	p.one_shot = true
	p.amount = 5 if MODERN_FX.tier == MODERN_FX.FAST else 8
	p.lifetime = SPARK_LIFE
	p.explosiveness = 1.0
	p.direction = Vector3.UP
	p.spread = 180.0
	p.initial_velocity_min = 0.6
	p.initial_velocity_max = 1.6
	p.gravity = Vector3(0.0, -2.5, 0.0)
	var quad := QuadMesh.new()
	quad.size = Vector2(0.02, 0.02)
	var m := StandardMaterial3D.new()
	m.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	m.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	m.billboard_mode = BaseMaterial3D.BILLBOARD_ENABLED
	m.albedo_color = PALETTE.STUN_WHITE * 1.4
	quad.material = m
	p.mesh = quad
	tree.root.add_child(p)
	p.global_position = point
	p.emitting = true
	_sparks_live += 1
	counts["sparks"] += 1
	tree.create_timer(SPARK_LIFE + 0.2).timeout.connect(func() -> void:
		_sparks_live = maxi(_sparks_live - 1, 0)
		if is_instance_valid(p):
			p.queue_free())


static func _clear(r: Dictionary) -> void:
	var mesh: Variant = r["mesh"]
	if is_instance_valid(mesh):
		(mesh as MeshInstance3D).set_instance_shader_parameter(r["slot"], Vector4(0.0, 0.0, 0.0, -1.0))


## Ripples now running.
static func live_count() -> int:
	return _live.size()


## Advances every ripple by `delta` seconds and writes the ages. Called each frame by the driver.
static func advance(delta: float) -> void:
	for i in range(_live.size() - 1, -1, -1):
		var r: Dictionary = _live[i]
		if not is_instance_valid(r["mesh"]):
			_live.remove_at(i)
			continue
		r["age"] = float(r["age"]) + delta
		if float(r["age"]) > life():
			_clear(r)
			_live.remove_at(i)
			continue
		var p: Vector3 = r["point"]
		(r["mesh"] as MeshInstance3D).set_instance_shader_parameter(r["slot"], Vector4(p.x, p.y, p.z, float(r["age"]) * SHADER_LIFE / life()))


## Forgets every ripple (a new module): the meshes are about to be freed.
static func reset() -> void:
	for r in _live:
		_clear(r)
	_live.clear()


static func _ensure_driver(tree: SceneTree) -> void:
	if is_instance_valid(_driver) or tree.root == null:
		return
	_driver = (load("res://scripts/fx_field_ripple_driver.gd") as GDScript).new()
	_driver.name = "FxFieldRippleDriver"
	tree.root.add_child.call_deferred(_driver)

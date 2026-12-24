# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the click box and the halo (scripts/pick_halo.gd, session
# 54). Everything is built in code, no game content; the skinned body is a glTF made
# here and loaded by Godot's own importer, the way the converter's skins arrive. It
# checks:
#   - a standing body gives a tall box; the same body lying on the floor gives a low
#     one, so a ray at head height over it misses and a ray at its body hits
#   - a skinned mesh is boxed by its posed bones (rest, laid flat, moved), not by the
#     bounds of the rest pose
#   - the box leaves out emitter quads, sprites and, for an entity with a model, the
#     debug dots; a dot is the box of an entity with nothing else; nothing shown gives
#     an empty box
#   - a small thing is grown to the minimum extent about its centre
#   - the ray test: hit, miss, inside, parallel; the nearer of two boxes is hit
#     first; a scaled holder ranks in world distance
#   - the body test: capsules round the bones of a skinned body, not the weapon in
#     its hand; a mesh box each for a rigid body; in an overlap the nearer box loses to
#     the body the ray meets (module.gd pick_entity)
#   - set_halo puts the outline on each mesh, leaves an overlay that is there alone,
#     skips the emitter quads, may be repeated, and off puts the originals back
# Prints PICK_HALO_SMOKE_OK.
extends Node

const PICK_HALO := preload("res://scripts/pick_halo.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("pick_halo_smoke FAIL: %s" % what)


func _near(a: float, b: float, eps := 0.001) -> bool:
	return absf(a - b) < eps


# ---- synthetic bodies ----

# A holder with a capsule 1.8 m tall standing on the origin, inside a "model" node.
func _rigid_body() -> Array:
	var holder := Node3D.new()
	var model := Node3D.new()
	model.name = "Model"
	holder.add_child(model)
	var capsule := CapsuleMesh.new()
	capsule.radius = 0.25
	capsule.height = 1.8
	var mi := MeshInstance3D.new()
	mi.name = "Body"
	mi.mesh = capsule
	mi.position = Vector3(0.0, 0.9, 0.0)
	model.add_child(mi)
	add_child(holder)
	return [holder, model, mi]


# A glTF with three joints one on top of the other (0, 0.9 and 1.8 m up) and a
# triangle bound one vertex to each, as the converter's skins are.
func _skinned_gltf() -> Dictionary:
	var pos := PackedFloat32Array([-0.2, 0.0, 0.0, 0.2, 0.9, 0.0, 0.0, 1.8, 0.0])
	var nor := PackedFloat32Array([0, 0, 1, 0, 0, 1, 0, 0, 1])
	var joints := PackedByteArray([0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0])
	var weights := PackedFloat32Array([1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0])
	var idx := PackedByteArray()
	idx.resize(8)
	for k in 3:
		idx.encode_u16(k * 2, k)
	var ibm := PackedFloat32Array()
	for k in 3:
		ibm.append_array(PackedFloat32Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -0.9 * k, 0, 1]))
	var buf := PackedByteArray()
	buf.append_array(pos.to_byte_array())      # 0   36
	buf.append_array(nor.to_byte_array())      # 36  36
	buf.append_array(joints)                   # 72  12
	buf.append_array(weights.to_byte_array())  # 84  48
	buf.append_array(idx)                      # 132 8
	buf.append_array(ibm.to_byte_array())      # 140 192
	return {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0, 3]}],
		"nodes": [
			{"name": "Root", "children": [1]},
			{"name": "Mid", "translation": [0, 0.9, 0], "children": [2]},
			{"name": "Top", "translation": [0, 0.9, 0]},
			{"name": "Skin", "mesh": 0, "skin": 0},
		],
		"skins": [{"joints": [0, 1, 2], "inverseBindMatrices": 5, "skeleton": 0}],
		"meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2, "WEIGHTS_0": 3}, "indices": 4}]}],
		"buffers": [{"byteLength": buf.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(buf)}],
		"bufferViews": [
			{"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
			{"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
			{"buffer": 0, "byteOffset": 72, "byteLength": 12, "target": 34962},
			{"buffer": 0, "byteOffset": 84, "byteLength": 48, "target": 34962},
			{"buffer": 0, "byteOffset": 132, "byteLength": 6, "target": 34963},
			{"buffer": 0, "byteOffset": 140, "byteLength": 192},
		],
		"accessors": [
			{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.2, 0, 0], "max": [0.2, 1.8, 0]},
			{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
			{"bufferView": 2, "componentType": 5121, "count": 3, "type": "VEC4"},
			{"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"},
			{"bufferView": 4, "componentType": 5123, "count": 3, "type": "SCALAR"},
			{"bufferView": 5, "componentType": 5126, "count": 3, "type": "MAT4"},
		],
	}


# A holder with the imported skinned body under it: [holder, skeleton, mesh instance].
func _skinned_body() -> Array:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var err := doc.append_from_buffer(JSON.stringify(_skinned_gltf()).to_utf8_buffer(), "", state)
	_check(err == OK, "the synthetic skinned glTF loads (%d)" % err)
	var root := doc.generate_scene(state) as Node3D
	var holder := Node3D.new()
	holder.add_child(root)
	add_child(holder)
	var skeleton := root.find_children("*", "Skeleton3D", true, false)[0] as Skeleton3D
	var mi := root.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D
	return [holder, skeleton, mi]


func _run() -> void:
	_run_rigid()
	_run_skinned()
	_run_body()
	_run_which_meshes()
	_run_ray()
	_run_halo()
	if _failures == 0:
		print("PICK_HALO_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("pick_halo_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_rigid() -> void:
	var body := _rigid_body()
	var holder: Node3D = body[0]
	var model: Node3D = body[1]
	var box := PICK_HALO.posed_box(holder)
	_check(_near(box.position.y, 0.0) and _near(box.end.y, 1.8), "standing: the box is as tall as the body: %s" % [box])
	_check(_near(box.size.x, 0.5) and _near(box.size.z, 0.5), "...and as thick: %s" % [box.size])
	# A ray over the head hits the standing body only at its height, none above it.
	var head_ray := PICK_HALO.hit_distance(holder, box, Vector3(0.0, 1.5, 5.0), Vector3(0.0, 0.0, -1.0))
	_check(_near(head_ray, 4.75), "standing: a ray at 1.5 m hits the body: %f" % head_ray)

	# Lying on the floor: the model laid on its side and lifted by its radius.
	model.rotation.x = PI * 0.5
	model.position = Vector3(0.0, 0.25, 0.0)
	box = PICK_HALO.posed_box(holder)
	_check(box.end.y < 0.6 and box.position.y > -0.01, "lying: the box is low: %s" % [box])
	_check(box.size.z > 1.7, "lying: the box lies along the floor: %s" % [box.size])
	head_ray = PICK_HALO.hit_distance(holder, box, Vector3(0.0, 1.5, 5.0), Vector3(0.0, 0.0, -1.0))
	_check(head_ray < 0.0, "lying: a ray at 1.5 m misses: %f" % head_ray)
	var body_ray := PICK_HALO.hit_distance(holder, box, Vector3(0.0, 0.25, 5.0), Vector3(0.0, 0.0, -1.0))
	_check(body_ray > 0.0, "lying: a ray at the body hits: %f" % body_ray)
	# A holder carrying a turn and a position: the same result in the world.
	holder.rotation.y = 0.7
	holder.position = Vector3(3.0, 0.0, -2.0)
	box = PICK_HALO.posed_box(holder)
	_check(box.end.y < 0.6, "lying, holder placed and turned: the box is still low in its own space: %s" % [box])
	var from := Vector3(3.0, 1.5, 5.0)
	_check(PICK_HALO.hit_distance(holder, box, from, Vector3(0.0, 0.0, -1.0)) < 0.0, "...a ray at 1.5 m above it misses")
	from.y = 0.25
	_check(PICK_HALO.hit_distance(holder, box, from, Vector3(0.0, 0.0, -1.0)) > 0.0, "...a ray at the body hits")
	holder.free()

	# The minimum extent.
	var tiny := Node3D.new()
	var small := MeshInstance3D.new()
	var cube := BoxMesh.new()
	cube.size = Vector3(0.05, 0.05, 0.05)
	small.mesh = cube
	small.position = Vector3(1.0, 0.5, 0.0)
	tiny.add_child(small)
	add_child(tiny)
	box = PICK_HALO.posed_box(tiny)
	_check(_near(box.size.x, PICK_HALO.MIN_EXTENT) and _near(box.size.y, PICK_HALO.MIN_EXTENT) and _near(box.size.z, PICK_HALO.MIN_EXTENT),
		"min extent: %s" % [box.size])
	_check(box.get_center().is_equal_approx(Vector3(1.0, 0.5, 0.0)), "...grown about the centre: %s" % [box.get_center()])
	var thin := PICK_HALO.with_min_extent(AABB(Vector3(0, 0, 0), Vector3(2.0, 0.1, 0.5)))
	_check(_near(thin.size.x, 2.0) and _near(thin.size.y, 0.3) and _near(thin.size.z, 0.5) and _near(thin.get_center().y, 0.05),
		"min extent only grows the thin axis: %s" % [thin])
	tiny.free()


func _run_skinned() -> void:
	var body := _skinned_body()
	var holder: Node3D = body[0]
	var skeleton: Skeleton3D = body[1]
	var mi: MeshInstance3D = body[2]
	_check(skeleton.get_bone_count() == 3, "the importer made a skeleton of 3 bones (%d)" % skeleton.get_bone_count())
	_check(mi.skin != null and mi.skin.get_bind_count() == 3, "the mesh carries a skin that binds 3 bones")
	_check(mi.get_node_or_null(mi.skeleton) == skeleton, "the mesh's skeleton path resolves to the skeleton")
	var pad := PICK_HALO.BODY_PAD
	var box := PICK_HALO.posed_box(holder)
	_check(_near(box.position.y, -pad) and _near(box.end.y, 1.8 + pad), "rest: the box spans the bones plus padding: %s" % [box])
	# Laid flat: the root turns the column of bones onto the floor.
	skeleton.set_bone_pose_rotation(0, Quaternion(Vector3.RIGHT, -PI * 0.5))
	box = PICK_HALO.posed_box(holder)
	_check(box.end.y < 0.6, "laid flat: the box is low: %s" % [box])
	_check(box.size.z > 1.7, "laid flat: the box lies along the floor: %s" % [box.size])
	var over := PICK_HALO.hit_distance(holder, box, Vector3(0.0, 1.5, 5.0), Vector3(0.0, 0.0, -1.0))
	_check(over < 0.0, "laid flat: a ray at 1.5 m misses: %f" % over)
	var along := PICK_HALO.hit_distance(holder, box, Vector3(0.0, 0.0, 5.0), Vector3(0.0, 0.0, -1.0))
	_check(along > 0.0, "laid flat: a ray along the body hits: %f" % along)
	# Moved: the box goes with the bones, not with the bounds of the rest pose.
	skeleton.set_bone_pose_rotation(0, Quaternion.IDENTITY)
	skeleton.set_bone_pose_position(0, Vector3(4.0, 0.0, 0.0))
	box = PICK_HALO.posed_box(holder)
	_check(_near(box.position.x, 4.0 - pad - 0.0) or box.get_center().x > 3.5, "moved: the box follows the root: %s" % [box])
	_check(box.get_center().x > 3.5 and box.size.y > 1.9, "moved: tall and over there: %s" % [box])
	# The holder's own placement is taken out of the box.
	holder.position = Vector3(10.0, 0.0, 0.0)
	var placed := PICK_HALO.posed_box(holder)
	_check(placed.get_center().is_equal_approx(box.get_center()), "the box is in the holder's space: %s vs %s" % [placed, box])
	holder.free()


func _run_which_meshes() -> void:
	var body := _rigid_body()
	var holder: Node3D = body[0]
	var model: Node3D = body[1]
	var plain := PICK_HALO.posed_box(holder)
	# An emitter quad far away, a hidden mesh, a sprite and a label do not count.
	var quad := MeshInstance3D.new()
	quad.name = "ProjectileFx0"
	quad.mesh = QuadMesh.new()
	quad.position = Vector3(30.0, 5.0, 0.0)
	model.add_child(quad)
	var hidden := MeshInstance3D.new()
	hidden.mesh = BoxMesh.new()
	hidden.position = Vector3(0.0, 40.0, 0.0)
	hidden.visible = false
	model.add_child(hidden)
	var sprites := MultiMeshInstance3D.new()
	sprites.multimesh = MultiMesh.new()
	sprites.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	sprites.multimesh.mesh = BoxMesh.new()
	sprites.multimesh.instance_count = 1
	sprites.position = Vector3(0.0, 50.0, 0.0)
	model.add_child(sprites)
	var label := Label3D.new()
	label.position = Vector3(0.0, 60.0, 0.0)
	holder.add_child(label)
	# A debug dot beside a model is not part of it.
	var dot := MeshInstance3D.new()
	dot.mesh = SphereMesh.new()
	dot.position = Vector3(0.0, 70.0, 0.0)
	dot.add_to_group(PICK_HALO.MARKER_GROUP)
	holder.add_child(dot)
	var box := PICK_HALO.posed_box(holder)
	_check(box == plain, "quads, hidden meshes, sprites, labels and dots are left out: %s vs %s" % [box, plain])
	holder.free()

	# An entity of nothing but a dot is boxed by the dot; with the dot hidden, by nothing.
	var lone := Node3D.new()
	var lone_dot := MeshInstance3D.new()
	var ball := SphereMesh.new()
	ball.radius = 0.15
	ball.height = 0.3
	lone_dot.mesh = ball
	lone_dot.position = Vector3(0.0, 0.15, 0.0)
	lone_dot.add_to_group(PICK_HALO.MARKER_GROUP)
	lone.add_child(lone_dot)
	add_child(lone)
	box = PICK_HALO.posed_box(lone)
	_check(box.size.x > 0.0 and box.get_center().is_equal_approx(Vector3(0.0, 0.15, 0.0)), "a dot alone is the box: %s" % [box])
	lone_dot.visible = false
	box = PICK_HALO.posed_box(lone)
	_check(box.size == Vector3.ZERO, "nothing shown: an empty box: %s" % [box])
	lone.free()
	var bare := Node3D.new()
	add_child(bare)
	_check(PICK_HALO.posed_box(bare).size == Vector3.ZERO, "no mesh at all: an empty box")
	bare.free()


func _run_ray() -> void:
	var box := AABB(Vector3(-1, 0, -1), Vector3(2, 2, 2))
	var down_z := Vector3(0.0, 0.0, -1.0)
	_check(_near(PICK_HALO.ray_box(Vector3(0.0, 1.0, 5.0), down_z, box), 4.0), "ray hits the front face")
	_check(PICK_HALO.ray_box(Vector3(3.0, 1.0, 5.0), down_z, box) < 0.0, "ray beside the box misses (parallel to a slab)")
	_check(PICK_HALO.ray_box(Vector3(0.0, 3.0, 5.0), down_z, box) < 0.0, "ray over the box misses")
	_check(PICK_HALO.ray_box(Vector3(0.0, 1.0, -5.0), down_z, box) < 0.0, "box behind the ray: miss")
	_check(_near(PICK_HALO.ray_box(Vector3(0.0, 1.0, 0.0), down_z, box), 0.0), "inside: distance 0")
	var slant := Vector3(0.0, -1.0, -1.0).normalized()
	_check(_near(PICK_HALO.ray_box(Vector3(0.0, 5.0, 5.0), slant, box), 4.0 * sqrt(2.0)), "slanted ray down onto the front face")
	_check(PICK_HALO.ray_box(Vector3(0.0, 9.0, 5.0), slant, box) < 0.0, "slanted ray that passes over")

	# Two bodies on one ray: the nearer is hit first.
	var near_body := _rigid_body()
	var far_body := _rigid_body()
	var near_holder: Node3D = near_body[0]
	var far_holder: Node3D = far_body[0]
	near_holder.position = Vector3(0.0, 0.0, -5.0)
	far_holder.position = Vector3(0.0, 0.0, -8.0)
	var origin := Vector3(0.0, 1.0, 0.0)
	var near_box := PICK_HALO.posed_box(near_holder)
	var far_box := PICK_HALO.posed_box(far_holder)
	var near_t := PICK_HALO.hit_distance(near_holder, near_box, origin, down_z)
	var far_t := PICK_HALO.hit_distance(far_holder, far_box, origin, down_z)
	_check(near_t > 0.0 and far_t > near_t, "the nearer box wins: %f < %f" % [near_t, far_t])
	_check(_near(near_t, 4.75) and _near(far_t, 7.75), "...distances are world metres: %f, %f" % [near_t, far_t])
	# A scaled holder still ranks in world distance: scale 3 makes the box 1.5 m deep,
	# its front face at 8 - 0.75 = 7.25 and then the unscaled body at 5 is still first.
	far_holder.scale = Vector3(3.0, 3.0, 3.0)
	far_t = PICK_HALO.hit_distance(far_holder, far_box, origin, down_z)
	_check(_near(far_t, 8.0 - 0.75), "scaled holder: world distance %f" % far_t)
	# Moved in front of the other, it is first.
	far_holder.position = Vector3(0.0, 0.0, -3.0)
	far_t = PICK_HALO.hit_distance(far_holder, far_box, origin, down_z)
	_check(far_t > 0.0 and far_t < near_t, "a scaled box in front is hit first: %f < %f" % [far_t, near_t])
	near_holder.free()
	far_holder.free()


func _run_halo() -> void:
	var body := _rigid_body()
	var holder: Node3D = body[0]
	var model: Node3D = body[1]
	var mi: MeshInstance3D = body[2]
	var head := MeshInstance3D.new()
	head.name = "Head"
	head.mesh = SphereMesh.new()
	model.add_child(head)
	# A mesh with an overlay of its own, and an emitter quad (which has one).
	var own := ShaderMaterial.new()
	var owned := MeshInstance3D.new()
	owned.name = "Owned"
	owned.mesh = BoxMesh.new()
	owned.material_overlay = own
	model.add_child(owned)
	var quad := MeshInstance3D.new()
	quad.name = "ProjectileFx0"
	quad.mesh = QuadMesh.new()
	quad.material_overlay = own
	model.add_child(quad)
	var bare_quad := MeshInstance3D.new()
	bare_quad.name = "ProjectileFx1"
	bare_quad.mesh = QuadMesh.new()
	model.add_child(bare_quad)
	var hidden := MeshInstance3D.new()
	hidden.name = "Hidden"
	hidden.mesh = BoxMesh.new()
	hidden.visible = false
	model.add_child(hidden)

	var material := PICK_HALO.halo_material()
	_check(material != null and material.shader != null and material.shader.code.contains("stencil_mode write"), "the halo material first marks the object in the stencil buffer")
	var outline := material.next_pass as ShaderMaterial
	_check(outline != null and outline.shader.code.contains("compare_not_equal") and outline.render_priority > material.render_priority, "...then draws the outline outside it, after every mask")
	_check(outline != null and outline.get_shader_parameter("halo_color") == PICK_HALO.HALO_COLOUR, "...in the old ring's gold")
	# The outline never shows through walls. It is depth-tested, pulled towards the
	# camera along the view ray so the floor at the feet does not swallow it; the beacon likewise.
	_check(outline != null and not outline.shader.code.contains("depth_test_disabled") and outline.shader.code.contains("PULL_M"), "the outline is depth-tested (no halo through walls) and pulled towards the camera")
	_check(not PICK_HALO.BEACON_SHADER.contains("depth_test_disabled") and PICK_HALO.BEACON_SHADER.contains("PULL_M"), "the beacon is depth-tested too")
	# The outline's instance uniform shares the mesh's slots with the body shader's: it must sit in
	# a slot the body never numbers into (it took slot 0, the body's +x ambient, and tinted it green).
	_check(outline != null and outline.shader.code.contains("halo_centre : instance_index(15)"), "the outline's mesh centre is in instance slot 15")
	for body_shader in ["res://shaders/surface.gdshader", "res://shaders/model_fx.gdshader", "res://shaders/room_lightmap.gdshader"]:
		var used := _instance_uniforms(body_shader)
		_check(used >= 1 and used <= 15, "%s numbers its instance uniforms below slot 15 (%d)" % [body_shader, used])
	var glow := PICK_HALO.glow_material()
	_check(glow != null and glow.shader.code.contains("blend_add") and glow.get_shader_parameter("halo_color") == PICK_HALO.HALO_COLOUR, "a door's halo is a gold glow on its surface")
	_check(glow.render_priority > 0, "the glow is drawn after the door's own surfaces (a blended panel would cover it)")
	PICK_HALO.set_halo(holder, true)
	_check(mi.material_overlay == material and head.material_overlay == material, "on: the body and the head have the outline")
	_check(owned.material_overlay == own and quad.material_overlay == own, "on: an overlay that was there is left alone")
	_check(bare_quad.material_overlay == null and hidden.material_overlay == null, "on: emitter quads and hidden meshes get none")
	_check(PICK_HALO.has_halo(mi) and not PICK_HALO.has_halo(owned), "has_halo says which")
	PICK_HALO.set_halo(holder, true)
	_check(mi.material_overlay == material and PICK_HALO.has_halo(mi), "on twice: the same")
	# A mesh that appears while it is on gets it on the next call; one hidden later keeps it until off.
	var weapon := MeshInstance3D.new()
	weapon.mesh = BoxMesh.new()
	model.add_child(weapon)
	PICK_HALO.set_halo(holder, true)
	_check(weapon.material_overlay == material, "a mesh added since is outlined by the next call")
	head.visible = false
	PICK_HALO.set_halo(holder, false)
	_check(mi.material_overlay == null and head.material_overlay == null and weapon.material_overlay == null, "off: the originals are back (hidden mesh too)")
	_check(owned.material_overlay == own and quad.material_overlay == own, "off: the overlays that were there are still there")
	_check(not PICK_HALO.has_halo(mi) and not mi.has_meta(PICK_HALO.HALO_META), "off: no mark left")
	PICK_HALO.set_halo(holder, false)
	PICK_HALO.set_halo(holder, true, true)
	_check(mi.material_overlay == glow and weapon.material_overlay == glow, "glow: the meshes get the door glow instead")
	PICK_HALO.set_halo(holder, false)
	_check(mi.material_overlay == null and weapon.material_overlay == null, "glow off: the originals are back")
	_check(mi.material_overlay == null, "off twice: the same")
	# A halo on null is harmless (module.gd checks a holder that may be freed).
	PICK_HALO.set_halo(null, true)
	# Skinned meshes take the overlay too.
	holder.free()
	var skinned := _skinned_body()
	var skinned_holder: Node3D = skinned[0]
	var skinned_mi: MeshInstance3D = skinned[2]
	PICK_HALO.set_halo(skinned_holder, true)
	_check(skinned_mi.material_overlay == material, "a skinned mesh is outlined")
	PICK_HALO.set_halo(skinned_holder, false)
	_check(skinned_mi.material_overlay == null, "...and put back")
	skinned_holder.free()
	# An object that shows no mesh (the invisible placeable of the escape pod) gets a
	# beacon ring instead, and the beacon is no part of its click box or its meshes.
	var bare := Node3D.new()
	bare.add_child(Node3D.new())
	add_child(bare)
	PICK_HALO.set_halo(bare, true, false, 0.9, 0.5)
	_check(PICK_HALO.has_beacon(bare), "no mesh: the halo is a beacon")
	var beacon := bare.get_node(NodePath(PICK_HALO.BEACON_NAME)) as MeshInstance3D
	_check(beacon != null and beacon.position.y == 0.5 and beacon.mesh is QuadMesh and (beacon.mesh as QuadMesh).size.x == 1.0, "...at the click sphere, sized on the screen by its shader")
	_check(is_equal_approx(PICK_HALO.reticle_px(0.0), 64.0) and is_equal_approx(PICK_HALO.reticle_px(5.0), 64.0), "the reticle is 64 px up to 5 units")
	_check(is_equal_approx(PICK_HALO.reticle_px(30.0), 16.0) and is_equal_approx(PICK_HALO.reticle_px(90.0), 16.0), "...16 px at 30 units and beyond (placeable, door)")
	_check(is_equal_approx(PICK_HALO.reticle_px(17.5), 40.0) and is_equal_approx(PICK_HALO.reticle_px(30.0, PICK_HALO.RETICLE_FLOOR_CREATURE_PX), 32.0), "...linear between, 32 px for a creature")
	_check(PICK_HALO.surface_meshes(bare).is_empty() and PICK_HALO.posed_box(bare).size == Vector3.ZERO, "...and is not counted as a mesh of the object")
	PICK_HALO.set_halo(bare, true, false, 0.9, 0.5)
	_check(bare.get_child_count() == 2, "on twice: one beacon")
	PICK_HALO.set_halo(bare, false)
	_check(not PICK_HALO.has_beacon(bare), "off: the beacon is gone")
	bare.free()
	_check_adopted()
	var solid := _rigid_body()
	PICK_HALO.set_halo(solid[0], true)
	_check(not PICK_HALO.has_beacon(solid[0]), "an object with a mesh gets the outline and no beacon")
	PICK_HALO.set_halo(solid[0], false)
	solid[0].free()


# One resolver says what an object with no mesh of its own is made of (pick_halo.gd `shape`, owner
# option B), and the halo, click and marker read it: a body beside it that takes no
# click (outlined), else room fixtures at its spot by strict rules (they glow), else a marker at
# its model's hook or MARKER_HEIGHT. Off puts everything back.
func _check_adopted() -> void:
	var rooms := Node3D.new()
	add_child(rooms)
	# At the spot: a 1 m fixture whose footprint comes 0.3 m from the object.
	var fixture := _box_mesh(Vector3(1.0, 1.0, 1.0), Vector3(0.8, 0.5, 0.0), rooms)
	var wall := _box_mesh(Vector3(10.0, 3.0, 0.2), Vector3(1.0, 1.5, 0.0), rooms)
	var near_miss := _box_mesh(Vector3(1.0, 1.0, 1.0), Vector3(1.6, 0.5, 2.0), rooms)
	var cliff := _box_mesh(Vector3(2.3, 4.5, 2.0), Vector3(-1.3, 2.2, 0.0), rooms)
	var overhead := _box_mesh(Vector3(1.0, 0.3, 1.0), Vector3(0.0, 4.0, 0.0), rooms)
	var sheet := _box_mesh(Vector3(1.8, 0.1, 2.6), Vector3(0.0, 1.0, 0.0), rooms)
	var slab := _box_mesh(Vector3(1.6, 0.25, 1.6), Vector3(0.0, 0.0, 0.5), rooms)
	var flecks := StandardMaterial3D.new()
	flecks.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	flecks.albedo_texture = ImageTexture.create_from_image(Image.create(4, 4, false, Image.FORMAT_RGBA8))
	sheet.set_surface_override_material(0, flecks)
	var bare := Node3D.new()
	add_child(bare)
	var s := PICK_HALO.shape(bare, rooms)
	_check(s["kind"] == "fixture" and _only(s["meshes"], fixture), "shape: the fixture at its spot only (not the wall, the one 2 m off, the cliff, the one overhead, the see-through sheet, the floor slab): %s" % [s["meshes"]])
	_check(bare.has_meta(PICK_HALO.SHAPE_META) and PICK_HALO.shape(bare, null) == s, "shape: resolved once and kept")
	var anchor: Vector3 = s["anchor"]
	_check(_near(anchor.x, 0.8) and _near(anchor.y, 1.0), "shape: its anchor is over the fixture's top: %s" % anchor)
	var parts := PICK_HALO.shape_boxes(bare, s)
	_check(parts.size() == 1 and PICK_HALO.hit_distance_any(bare, parts, Vector3(0.8, 5.0, 0.0), Vector3.DOWN) > 0.0, "shape: a click on the fixture hits")
	PICK_HALO.set_halo(bare, true, false, 0.6, 0.5, rooms)
	_check(PICK_HALO.has_halo(fixture) and fixture.material_overlay != null and _glow_copy(fixture) == null, "fixture: it is outlined like a mesh of its own")
	for other in [wall, near_miss, cliff, overhead, sheet, slab]:
		_check(not PICK_HALO.has_halo(other), "fixture: %s does not glow" % other.name)
	_check(not PICK_HALO.has_beacon(bare), "fixture: no marker")
	PICK_HALO.set_halo(bare, false, false, 0.6, 0.5, rooms)
	_check(_glow_copy(fixture) == null and not PICK_HALO.has_halo(fixture) and fixture.material_overlay == null, "fixture: off puts the mesh back")
	# The floor shadows hold the overlay of room meshes near the party (fx_shadow.gd), which are the
	# ones a player at the object hovers: the glow still shows, and the shadow's overlay stays.
	var shadow := ShaderMaterial.new()
	fixture.material_overlay = shadow
	PICK_HALO.set_halo(bare, true, false, 0.6, 0.5, rooms)
	_check(_glow_copy(fixture) != null and fixture.material_overlay == shadow and _glow_copy(fixture).material_overlay == PICK_HALO.halo_material() and _glow_copy(fixture).material_override == PICK_HALO.invisible_material(), "fixture under a floor shadow: outlined through an invisible copy, and the shadow stays")
	_check((_glow_copy(fixture).layers & PICK_HALO.LAYER_BAKED) == 0, "fixture: the copy is not on the layer the floor shadows look for")
	PICK_HALO.set_halo(bare, false, false, 0.6, 0.5, rooms)
	_check(_glow_copy(fixture) == null and fixture.material_overlay == shadow, "fixture under a floor shadow: off leaves the shadow")
	fixture.material_overlay = null
	_check(PICK_HALO.see_through_texture(StandardMaterial3D.new()) == null, "an opaque surface is not see-through")
	var crystal := ShaderMaterial.new()
	crystal.shader = Shader.new()
	crystal.shader.code = "shader_type spatial;
#define ALPHA_BLEND
#define ALPHA_IS_MASK
uniform sampler2D albedo_tex;
void fragment() {}
"
	_check(PICK_HALO.see_through_texture(crystal) == null, "a surface whose texture alpha is an env mask (a crystal) is not see-through")
	bare.free()
	# A ladder up a shaft (one room mesh 9 m tall, 1.3 m wide) at the use point, and a lamp's lit
	# face on the wall 2.5 m beside it: the ladder, not the lamp; the name stays at head height.
	var shaft := Node3D.new()
	add_child(shaft)
	var ladder := _box_mesh(Vector3(1.3, 9.0, 0.3), Vector3(0.0, 4.5, -0.6), shaft)
	_box_mesh(Vector3(1.0, 0.43, 0.03), Vector3(2.5, 1.0, -0.9), shaft)
	var use_point := Node3D.new()
	add_child(use_point)
	var at_ladder := PICK_HALO.shape(use_point, shaft)
	_check(at_ladder["kind"] == "fixture" and _only(at_ladder["meshes"], ladder), "a tall narrow ladder at the use point, not the lamp beside it")
	_check(_near((at_ladder["anchor"] as Vector3).y, PICK_HALO.ANCHOR_MAX_HEIGHT), "the ladder's name floats at head height, not 9 m up")
	use_point.free()
	shaft.free()
	# A ladder whose use point stands a metre in front of it (a city module) is still the ladder.
	var well := Node3D.new()
	add_child(well)
	var far_ladder := _box_mesh(Vector3(1.0, 9.0, 0.3), Vector3(0.0, 4.5, -1.1), well)
	var front := Node3D.new()
	add_child(front)
	var at_far := PICK_HALO.shape(front, well)
	_check(at_far["kind"] == "fixture" and _only(at_far["meshes"], far_ladder), "a ladder 0.95 m behind its use point is still taken")
	front.free()
	well.free()
	# The remains by a corpse: an invisible use point half a metre from a body that takes
	# no click. The body comes before the room fixture beside it and is outlined, not given a glow
	# copy; a click tests one box per mesh; a body beyond ADOPT_BODY_RADIUS is not taken.
	var remains := Node3D.new()
	remains.position = Vector3(0.5, 0.0, 0.0)
	add_child(remains)
	var corpse := Node3D.new()
	corpse.position = Vector3(1.0, 0.0, 0.0)
	add_child(corpse)
	var torso := _box_mesh(Vector3(1.0, 0.4, 1.0), Vector3(0.0, 0.2, 0.0), corpse)
	var far_corpse := Node3D.new()
	far_corpse.position = Vector3(0.5 + PICK_HALO.ADOPT_BODY_RADIUS + 0.5, 0.0, 0.0)
	_box_mesh(Vector3(1.0, 1.0, 1.0), Vector3.ZERO, far_corpse)
	add_child(far_corpse)
	var by_body := PICK_HALO.shape(remains, rooms, [far_corpse, corpse])
	_check(by_body["kind"] == "body" and _only(by_body["meshes"], torso), "the body beside the remains, before the room fixture")
	PICK_HALO.set_halo(remains, true, false, 0.6, 0.5, rooms)
	_check(PICK_HALO.has_halo(torso) and _glow_copy(torso) == null and torso.material_overlay != null and not PICK_HALO.has_halo(fixture), "a body is outlined, and the fixture beside it is not lit")
	PICK_HALO.set_halo(remains, false, false, 0.6, 0.5, rooms)
	_check(not PICK_HALO.has_halo(torso) and torso.material_overlay == null, "a body: off puts it back")
	var body_parts := PICK_HALO.shape_boxes(remains, by_body)
	_check(_near(PICK_HALO.hit_distance_any(remains, body_parts, Vector3(1.0, 5.0, 0.0), Vector3.DOWN), 5.0 - 0.4), "a click on the body lands on the remains")
	_check(PICK_HALO.hit_distance_any(remains, body_parts, Vector3(-0.5, 5.0, 0.0), Vector3.DOWN) < 0.0, "a click beside the use point, off the body, misses")
	var lone := Node3D.new()
	lone.position = Vector3(0.5, 0.0, 0.0)
	add_child(lone)
	_check(PICK_HALO.shape(lone, rooms, [far_corpse])["kind"] == "fixture", "a body too far is not taken; the fixture is")
	lone.free()
	remains.free()
	corpse.free()
	far_corpse.free()
	rooms.free()
	# Nothing sure: a marker at the model's hook, else MARKER_HEIGHT over its feet.
	var hooked := Node3D.new()
	var model := Node3D.new()
	hooked.add_child(model)
	var hook := Node3D.new()
	hook.name = "lookathook"
	hook.position = Vector3(0.02, 0.67, 0.0)
	model.add_child(hook)
	add_child(hooked)
	var marked := PICK_HALO.shape(hooked, null)
	_check(marked["kind"] == "marker" and (marked["anchor"] as Vector3).is_equal_approx(Vector3(0.02, 0.67, 0.0)), "marker: at the model's lookathook: %s" % marked["anchor"])
	PICK_HALO.set_halo(hooked, true, false, 0.6, 0.5, null)
	var ring := hooked.get_node_or_null(NodePath(PICK_HALO.BEACON_NAME)) as Node3D
	_check(ring != null and ring.position.is_equal_approx(Vector3(0.02, 0.67, 0.0)), "marker: the ring is drawn at the hook")
	PICK_HALO.set_halo(hooked, false)
	_check(not PICK_HALO.has_beacon(hooked), "marker: off removes it")
	hooked.free()
	var alone := Node3D.new()
	add_child(alone)
	PICK_HALO.set_halo(alone, true, false, 0.6, 0.5, null)
	_check(PICK_HALO.has_beacon(alone) and _near((alone.get_node(NodePath(PICK_HALO.BEACON_NAME)) as Node3D).position.y, PICK_HALO.MARKER_HEIGHT), "no room, no hook: the marker at MARKER_HEIGHT")
	PICK_HALO.set_halo(alone, false)
	alone.free()


# A box mesh of `size` at `at` under `parent`.
func _box_mesh(size: Vector3, at: Vector3, parent: Node) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	var mesh := BoxMesh.new()
	mesh.size = size
	mi.mesh = mesh
	mi.position = at
	parent.add_child(mi)
	return mi


# How many instance uniforms the shader at `path` declares, its includes followed.
func _instance_uniforms(path: String) -> int:
	var count := 0
	for line in FileAccess.get_file_as_string(path).split("\n"):
		var text := line.strip_edges()
		if text.begins_with("#include"):
			count += _instance_uniforms(text.get_slice("\"", 1))
		elif text.begins_with("instance uniform"):
			count += 1
	return count


func _glow_copy(mi: MeshInstance3D) -> MeshInstance3D:
	return mi.get_node_or_null(PICK_HALO.GLOW_COPY_NAME) as MeshInstance3D


# Whether `meshes` is exactly [`mi`].
func _only(meshes: Array, mi: MeshInstance3D) -> bool:
	return meshes.size() == 1 and meshes[0] == mi


func _run_body() -> void:
	var down_z := Vector3(0.0, 0.0, -1.0)
	# The capsule test on its own.
	var a := Vector3(0.0, 0.0, 0.0)
	var b := Vector3(0.0, 1.8, 0.0)
	_check(_near(PICK_HALO.ray_capsule(Vector3(0.0, 1.0, 5.0), down_z, a, b, 0.2), 4.8), "capsule: a ray through the middle enters at the radius")
	_check(PICK_HALO.ray_capsule(Vector3(0.3, 1.0, 5.0), down_z, a, b, 0.2) < 0.0, "capsule: a ray beside it misses")
	_check(PICK_HALO.ray_capsule(Vector3(0.0, 2.1, 5.0), down_z, a, b, 0.2) < 0.0, "capsule: a ray over its top misses")
	_check(PICK_HALO.ray_capsule(Vector3(0.0, 1.9, 5.0), down_z, a, b, 0.2) > 0.0, "capsule: a ray over the end bone, inside the cap, hits")
	_check(PICK_HALO.ray_capsule(Vector3(0.0, 1.0, -5.0), down_z, a, b, 0.2) < 0.0, "capsule: behind the ray, a miss")
	_check(_near(PICK_HALO.ray_capsule(Vector3(0.0, 5.0, 0.0), Vector3.DOWN, a, a, 0.5), 4.5), "capsule: a point is a sphere")
	_check(_near(PICK_HALO.ray_capsule(Vector3(0.0, 9.0, 0.0), Vector3.DOWN, a, b, 0.2), 7.0), "capsule: a ray down its axis enters at the top cap")

	# A skinned body with a rigid weapon held out to its side: the click box takes in the
	# weapon, the body test does not.
	var body := _skinned_body()
	var holder: Node3D = body[0]
	var weapon := MeshInstance3D.new()
	weapon.name = "Weapon"
	var blade := BoxMesh.new()
	blade.size = Vector3(1.0, 0.1, 0.1)
	weapon.mesh = blade
	weapon.position = Vector3(0.8, 1.0, 0.0)
	holder.add_child(weapon)
	var box := PICK_HALO.posed_box(holder)
	var at_blade := Vector3(1.0, 1.0, 5.0)
	_check(PICK_HALO.hit_distance(holder, box, at_blade, down_z) > 0.0, "skinned: the click box takes in the weapon")
	_check(PICK_HALO.body_hit_distance(holder, at_blade, down_z) < 0.0, "skinned: the body test does not")
	_check(_near(PICK_HALO.body_hit_distance(holder, Vector3(0.0, 1.0, 5.0), down_z), 5.0 - PICK_HALO.LIMB_RADIUS), "skinned: a ray at the bones meets the body at the limb's radius")
	_check(PICK_HALO.body_hit_distance(holder, Vector3(0.6, 1.0, 5.0), down_z) < 0.0, "skinned: a ray between the bones and the weapon misses the body")
	# A rigid head on the body's head hook is body: a ray over the top bone, at the head, meets it.
	var hook := Node3D.new()
	hook.name = "HeadHook"
	hook.position = Vector3(0.0, 1.8, 0.0)
	holder.add_child(hook)
	var head := MeshInstance3D.new()
	var skull := BoxMesh.new()
	skull.size = Vector3(0.25, 0.3, 0.25)
	head.mesh = skull
	head.position = Vector3(0.0, 0.3, 0.0)
	hook.add_child(head)
	_check(PICK_HALO.body_hit_distance(holder, Vector3(0.0, 2.2, 5.0), down_z) > 0.0, "skinned: a rigid head on the head hook is body")
	hook.free()

	# The crowd: the near body's weapon sticks out in front of a far body. Ranked by box, the
	# near one takes the click; ranked by body, the far one the pointer is on.
	var far_body := _skinned_body()
	var far: Node3D = far_body[0]
	far.position = Vector3(1.0, 0.0, -3.0)
	var at_far := Vector3(1.0, 1.0, 5.0)
	var near_box_t := PICK_HALO.hit_distance(holder, box, at_far, down_z)
	var far_box_t := PICK_HALO.hit_distance(far, PICK_HALO.posed_box(far), at_far, down_z)
	_check(near_box_t > 0.0 and far_box_t > near_box_t, "crowd: by box the near body is hit first: %f < %f" % [near_box_t, far_box_t])
	var far_body_t := PICK_HALO.body_hit_distance(far, at_far, down_z)
	_check(far_body_t > 0.0 and PICK_HALO.body_hit_distance(holder, at_far, down_z) < 0.0, "crowd: by body only the far one is met: %f" % far_body_t)
	holder.free()
	far.free()

	# A rigid body: each mesh's own box, so the gap between two parts is not the body.
	var rigid := Node3D.new()
	for x in [-0.5, 0.5]:
		var part := MeshInstance3D.new()
		var cube := BoxMesh.new()
		cube.size = Vector3(0.4, 0.4, 0.4)
		part.mesh = cube
		part.position = Vector3(x, 1.0, 0.0)
		rigid.add_child(part)
	add_child(rigid)
	_check(_near(PICK_HALO.body_hit_distance(rigid, Vector3(0.5, 1.0, 5.0), down_z), 4.8), "rigid: a ray at a part meets it")
	_check(PICK_HALO.body_hit_distance(rigid, Vector3(0.0, 1.0, 5.0), down_z) < 0.0, "rigid: a ray between the parts misses")
	_check(PICK_HALO.hit_distance(rigid, PICK_HALO.posed_box(rigid), Vector3(0.0, 1.0, 5.0), down_z) > 0.0, "...though its click box takes it")
	rigid.free()

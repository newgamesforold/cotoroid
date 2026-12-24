# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the atmosphere, reflection and shadow effects (scripts/fx_atmosphere.gd,
# fx_atmosphere_probes.gd, fx_shadow.gd, called from area_lighting.gd), with synthetic nodes and
# no game content. Headless Godot cannot judge pixels; this tests the configuration by tier:
#   - fog: the area's fog is the plain depth fog at every tier, with no volumetric haze of its
#     own; a haze body (fill smoke) turns volumetric fog on at tier 3+ with no density of
#     its own, in an area with or without fog; below tier 3, not Forward+, or classic: off
#   - the additive sheets: a thin additive plane is listed and gets a proximity fade from tier 1,
#     none at tier 0; a cube or a glow is not a sheet
#   - the sky: a material marked `extras.kotor.surface.sky` gets a second pass from tier 2 (and
#     loses it below); the second pass shows both sides when the sky does; a sky box face whose UVs
#     lie inside its texture is clamped at its edges (and its pass with it), one that tiles is not
#   - the reflection probes: one per room, UPDATE_ONCE, the baked layer, not interior, made one at
#     a time, never more than the cap, gone below tier 3; glows and huge meshes are not in a
#     room's box
#   - the actor shadows: blobs on the nearest actors only (the cap), none below tier 2; at tier 3 and up
#     a directional light whose shadow map holds the actors and which lights the rooms' layer, and
#     the overlay on the room meshes near an actor only; gone below tier 3
# Prints FX_ATMOSPHERE_SMOKE_OK.
extends Node

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const ATMOSPHERE := preload("res://scripts/fx_atmosphere.gd")
const FX := preload("res://scripts/fx_particles.gd")
const PROBES := preload("res://scripts/fx_atmosphere_probes.gd")
const SHADOWS := preload("res://scripts/fx_shadow.gd")

var _failures := 0
var _camera: Camera3D
var _env: Environment
var _world_env: WorldEnvironment
var _lighting: Node3D


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_atmosphere_smoke FAIL: %s" % what)


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


# A sky-like texture: a vertical gradient, nothing cut out. `flat` is one colour; `cut` has holes.
func _texture(flat := false, cut := false) -> ImageTexture:
	var image := Image.create(32, 32, false, Image.FORMAT_RGBA8)
	for y in 32:
		for x in 32:
			var l := 0.45 if flat else float(y) / 31.0
			image.set_pixel(x, y, Color(l * 0.7, l * 0.85, l, 0.0 if (cut and x < 12) else 1.0))
	return ImageTexture.create_from_image(image)


func _box(size: Vector3, material: Material = null) -> MeshInstance3D:
	var mesh := BoxMesh.new()
	mesh.size = size
	var mi := MeshInstance3D.new()
	mi.mesh = mesh
	if material != null:
		mesh.material = material
	return mi


func _additive() -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _texture()
	m.set_meta("extras", {"kotor": {"blending": "additive"}})
	return m


# A material as the converter makes a sky: `extras.kotor.surface.sky`.
func _sky_material() -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _texture()
	m.set_meta("extras", {"kotor": {"surface": {"sky": true}}})
	return m


func _set_tier(fx: String) -> void:
	_lighting.set_fx(fx)


func _run() -> void:
	_camera = Camera3D.new()
	_camera.current = true
	add_child(_camera)
	_env = Environment.new()
	_world_env = WorldEnvironment.new()
	_world_env.environment = _env
	add_child(_world_env)
	_lighting = AREA_LIGHTING.new()
	add_child(_lighting)
	_lighting.setup(null, _camera, _world_env)

	_run_fog()
	_run_sheets()
	_run_sky()
	await _run_probes()
	await _run_shadows()

	if _failures == 0:
		print("FX_ATMOSPHERE_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("fx_atmosphere_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_fog() -> void:
	var atmosphere: Node = _lighting._atmosphere
	var fog := {"fog_on": true, "fog_near": 5.0, "fog_far": 60.0, "fog_color": Color(0.3, 0.2, 0.1)}
	_set_tier("ultra")
	_lighting.set_area(fog)
	# The area's fog is its plain depth fog at every tier: nothing is added on top.
	_check(_env.fog_enabled and _near(_env.fog_depth_end, 60.0), "ultra: the plain depth fog, with the area's distances")
	_check(not _env.volumetric_fog_enabled, "ultra with fog: no volumetric fog of the area's own")
	_check(atmosphere.get_node_or_null("AreaHaze") == null, "no area haze volume")
	_set_tier("full")
	_check(MODERN_FX.tier == MODERN_FX.FULL, "full is tier 3")
	_check(_env.fog_enabled and not _env.volumetric_fog_enabled, "full with fog: the plain fog only")
	# A haze body turns volumetric fog on by itself and adds no haze of its own, with or without the area's fog.
	FX.renderer_override = 1
	var body := FogVolume.new()
	body.add_to_group(FX.FOG_GROUP)
	add_child(body)
	_lighting.set_area({"fog_on": false, "fog_near": 0.0, "fog_far": 0.0})
	_check(_env.volumetric_fog_enabled, "a haze body in an area with no fog: volumetric fog on")
	_check(_near(_env.volumetric_fog_density, 0.0), "...with no haze of its own")
	_check(int(atmosphere.stats.haze_bodies) == 1, "the atmosphere counts the body")
	_lighting.set_area(fog)
	_check(_env.volumetric_fog_enabled and _near(_env.volumetric_fog_density, 0.0) and _env.fog_enabled,
			"a haze body in an area with fog: volumetric fog on, no haze of its own, the plain fog kept")
	_set_tier("fast")
	_check(not _env.volumetric_fog_enabled, "tier 2: a body does not turn it on")
	_check(_env.fog_enabled, "tier 2 keeps the plain fog")
	_set_tier("full")
	FX.renderer_override = 0
	_lighting.set_area({"fog_on": false, "fog_near": 0.0, "fog_far": 0.0})
	_check(not _env.volumetric_fog_enabled, "not Forward+: a body does not turn it on")
	FX.renderer_override = -1
	body.free()
	atmosphere.update(0.1, [])
	_lighting.set_area({"fog_on": false, "fog_near": 0.0, "fog_far": 0.0})
	_check(not _env.volumetric_fog_enabled, "the body gone: volumetric fog off again")
	_lighting.set_area(fog)
	_lighting.set_mode("classic")
	_check(MODERN_FX.tier == MODERN_FX.OFF and not _env.volumetric_fog_enabled and _env.fog_enabled, "classic: only the plain fog")
	_lighting.set_mode("modern")


func _run_sheets() -> void:
	_check(FIXUPS.is_sheet(Vector3(4.0, 3.0, 0.02)), "a 4 x 3 m plane is a sheet")
	_check(not FIXUPS.is_sheet(Vector3(1.0, 1.0, 1.0)), "a cube is not a sheet")
	_check(not FIXUPS.is_sheet(Vector3(0.5, 0.4, 0.01)), "a small flat card (a glow) is not a sheet")
	var pane := _additive()
	var glow := _additive()
	var root := Node3D.new()
	root.add_child(_box(Vector3(4.0, 3.0, 0.02), pane))
	root.add_child(_box(Vector3(0.6, 0.6, 0.6), glow))
	add_child(root)
	FIXUPS.sheets.clear()
	var changed := FIXUPS.apply(root)
	_check(changed == 2, "both additive materials are fixed (%d)" % changed)
	_check(FIXUPS.sheets.size() == 1 and FIXUPS.sheets[0].get_ref() == pane, "only the pane is listed")
	_set_tier("full")
	_lighting.update(0.016)
	_check(pane.proximity_fade_enabled and not glow.proximity_fade_enabled, "tier 3: the pane has a soft edge, the glow does not")
	_set_tier("off")
	_check(not pane.proximity_fade_enabled, "tier 0: the pane is as the content has it")
	_set_tier("low")
	_check(pane.proximity_fade_enabled, "tier 1: the soft edge is on")
	_set_tier("full")
	root.queue_free()
	FIXUPS.sheets.clear()


func _run_sky() -> void:
	var sky := _box(Vector3(1000.0, 1000.0, 1000.0), _sky_material())
	var plain := _box(Vector3(2.0, 2.0, 2.0), _additive())
	var root := Node3D.new()
	root.add_child(sky)
	root.add_child(plain)
	add_child(root)
	_set_tier("full")
	_lighting.process_model(root, {})
	_check(_lighting.surfaces.stats.sky == 1, "one sky surface built (%d)" % _lighting.surfaces.stats.sky)
	var sm := sky.mesh.surface_get_material(0) as ShaderMaterial
	_check(sm != null and sm.shader.code.contains("#define SKY"), "the sky is a surface shader with SKY")
	_check(sm != null and sm.shader.code.contains("#define EDGE_CLAMP\n"), "a marked sky box face is clamped at its edges")
	var second: ShaderMaterial = sm.next_pass as ShaderMaterial if sm != null else null
	_check(second != null, "tier 3: the sky has a second pass")
	_check(second != null and second.shader.code.contains("cloud_layer") and second.shader.code.contains("blend_add"), "the pass draws clouds and stars, added")
	_check(second != null and not second.shader.code.contains("cull_disabled"), "a one-sided sky is a one-sided pass")
	_check(_lighting._atmosphere.stats.sky_passes == 1, "counted")
	_set_tier("fast")
	_check(sm.next_pass != null, "tier 2: the sky has the pass")
	_set_tier("low")
	_check(sm.next_pass == null, "tier 1: the sky is the texture as it is")
	_set_tier("off")
	_check(sm.next_pass == null, "tier 0: the sky is the texture as it is")
	_set_tier("ultra")
	_check(sm.next_pass != null, "tier 4: the pass is back")
	var plain_material := plain.mesh.surface_get_material(0)
	_check(not (plain_material is ShaderMaterial and plain_material.next_pass != null), "a surface that is not a sky has no pass")
	# Both sides.
	var two_sided := _sky_material()
	two_sided.cull_mode = BaseMaterial3D.CULL_DISABLED
	var sky2 := _box(Vector3(1000.0, 1000.0, 1000.0), two_sided)
	var root2 := Node3D.new()
	root2.add_child(sky2)
	add_child(root2)
	_lighting.process_model(root2, {})
	var sm2 := sky2.mesh.surface_get_material(0) as ShaderMaterial
	_check(sm2 != null and sm2.next_pass != null and (sm2.next_pass as ShaderMaterial).shader.code.contains("cull_disabled"),
			"a two-sided sky gets a two-sided pass")
	_lighting.reset_models()
	_check(sm.next_pass == null and _lighting._atmosphere.stats.sky_passes == 0, "a reset forgets the skies")
	# A sky box is told by its size, whatever its material says (the converter marks none).
	var unmarked := StandardMaterial3D.new()
	unmarked.albedo_texture = _texture()
	var huge := _box(Vector3(1000.0, 1000.0, 1000.0), unmarked)
	var small := _box(Vector3(3.0, 3.0, 3.0), _additive())
	var plain_wall := StandardMaterial3D.new()
	plain_wall.albedo_texture = _texture()
	var wall := _box(Vector3(6.0, 3.0, 0.3), plain_wall)
	var root3 := Node3D.new()
	root3.add_child(huge)
	root3.add_child(small)
	root3.add_child(wall)
	add_child(root3)
	_set_tier("full")
	_lighting.process_model(root3, {})
	var huge_shown := huge.mesh.surface_get_material(0) as ShaderMaterial
	# Drawn as a sky: unlit, as painted (lit, each face took its own share of the light and the corners showed).
	_check(huge_shown != null and huge_shown.shader.code.contains("#define SKY\n") and huge_shown.shader.code.contains(", unshaded"),
			"a huge mesh with an unmarked sky material is drawn as an unlit sky")
	_check(huge_shown != null and not huge_shown.shader.code.contains("fog_disabled"), "...taking fog as its room does")
	_check(huge_shown != null and huge_shown.next_pass is ShaderMaterial, "...and gets the sky pass")
	_check(plain_wall.next_pass == null and wall.mesh.surface_get_material(0) == plain_wall, "a wall does not")
	# The joins of a sky box: its faces show their texture once, so it is clamped at the edges (a wrapping texture
	# blends each edge with the opposite one in the far mip levels, and the box shows); the pass reads it the same way.
	_check(huge_shown != null and huge_shown.shader.code.contains("#define EDGE_CLAMP\n"), "the sky box's texture is clamped at its edges")
	_check(huge_shown != null and (huge_shown.next_pass as ShaderMaterial).shader.code.contains("filter_linear_mipmap, repeat_disable;"),
			"...and so is its cloud pass")
	_check(plain_wall.texture_repeat, "a wall's texture still wraps")
	_check(ATMOSPHERE.uvs_within_unit(huge.mesh, 0), "a box's UVs lie inside the texture")
	var tiled_uvs := PackedVector2Array([Vector2(0.0, 0.0), Vector2(4.0, 0.0), Vector2(0.0, 4.0)])
	var tiled_arrays := []
	tiled_arrays.resize(Mesh.ARRAY_MAX)
	tiled_arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-600, 0, -600), Vector3(600, 0, -600), Vector3(-600, 600, 600)])
	tiled_arrays[Mesh.ARRAY_TEX_UV] = tiled_uvs
	var tiled_mesh := ArrayMesh.new()
	tiled_mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, tiled_arrays)
	var tiled := StandardMaterial3D.new()
	tiled.albedo_texture = _texture()
	tiled_mesh.surface_set_material(0, tiled)
	var tiled_node := MeshInstance3D.new()
	tiled_node.mesh = tiled_mesh
	_check(not ATMOSPHERE.uvs_within_unit(tiled_mesh, 0), "a surface that tiles its texture is not inside it")
	var root4 := Node3D.new()
	root4.add_child(tiled_node)
	add_child(root4)
	_lighting.process_model(root4, {})
	# A huge surface that tiles its texture (a race track's ground) is not drawn as a sky, and keeps wrapping.
	_check(tiled_mesh.surface_get_material(0) == tiled and tiled.texture_repeat,
			"a huge sky-like surface that tiles its texture is not drawn as a sky and keeps wrapping")
	# The rule that any mesh over 300 m is a sky was too loose: the material and texture decide.
	var flat_box := StandardMaterial3D.new()
	flat_box.albedo_texture = _texture(true)
	var cutout := StandardMaterial3D.new()
	cutout.albedo_texture = _texture(false, true)
	var billboard := StandardMaterial3D.new()
	billboard.albedo_texture = _texture()
	billboard.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	var lit := StandardMaterial3D.new()
	lit.albedo_texture = _texture()
	lit.ao_texture = _texture()
	var long_wall := StandardMaterial3D.new()
	long_wall.albedo_texture = _texture()
	var big := Vector3(1000.0, 1000.0, 1000.0)
	_check(ATMOSPHERE.is_sky_surface(unmarked, big, false), "a gradient on a kilometre box is a sky")
	_check(not ATMOSPHERE.is_sky_surface(flat_box, big, false), "a flat colour box (a grey wall, a black GUI box) is not")
	_check(not ATMOSPHERE.is_sky_surface(cutout, big, false), "a texture with cut-out texels is not")
	_check(not ATMOSPHERE.is_sky_surface(billboard, big, false), "a blended skyline billboard is not")
	_check(not ATMOSPHERE.is_sky_surface(lit, big, false), "a lightmapped room part is not")
	_check(not ATMOSPHERE.is_sky_surface(long_wall, Vector3(400.0, 40.0, 6.0), false), "a long, narrow mesh is not")
	_check(not ATMOSPHERE.is_sky_surface(long_wall, Vector3(440.0, 417.0, 61.0), false), "a disc smaller than a sky box (a planet in a backdrop) is not")
	_check(small.mesh.surface_get_material(0).next_pass == null, "an additive glow does not")
	# The lid of a sky box may be one flat colour (a desert sky's top face): it is the same box when the model's other
	# huge faces are sky; alone it is still not.
	_check(ATMOSPHERE.is_sky_surface(flat_box, big, false, true), "a flat face beside sky faces is the lid of the box")
	_check(not ATMOSPHERE.is_sky_surface(cutout, big, false, true), "...but a cut-out one is not")
	var side_material := StandardMaterial3D.new()
	side_material.albedo_texture = _texture()
	var lid_material := StandardMaterial3D.new()
	lid_material.albedo_texture = _texture(true)
	var side_box := _box(Vector3(1000.0, 1000.0, 1000.0), side_material)
	var lid_box := _box(Vector3(1000.0, 20.0, 1000.0), lid_material)
	var root5 := Node3D.new()
	root5.add_child(side_box)
	root5.add_child(lid_box)
	add_child(root5)
	_lighting.process_model(root5, {})
	var lid_shown := lid_box.mesh.surface_get_material(0) as ShaderMaterial
	_check(lid_shown != null and lid_shown.shader.code.contains("#define SKY\n") and lid_shown.shader.code.contains(", unshaded"),
			"a flat lid in a model with sky faces is drawn as the same unlit sky")
	_check(lid_shown != null and lid_shown.next_pass is ShaderMaterial, "...with the same cloud pass")
	var lone_lid := StandardMaterial3D.new()
	lone_lid.albedo_texture = _texture(true)
	var lone_box := _box(Vector3(1000.0, 20.0, 1000.0), lone_lid)
	var root6 := Node3D.new()
	root6.add_child(lone_box)
	add_child(root6)
	_lighting.process_model(root6, {})
	_check(lone_box.mesh.surface_get_material(0) == lone_lid and lone_lid.next_pass == null, "a flat huge box alone stays as it is")
	root5.queue_free()
	root6.queue_free()
	_set_tier("low")
	_check(huge_shown.next_pass == null, "tier 1: the huge mesh is as it is")
	_set_tier("full")
	root.queue_free()
	root2.queue_free()
	root3.queue_free()
	root4.queue_free()


func _room(at: Vector3, solid: Vector3, with_glow := false, with_huge := false) -> Node3D:
	var room := Node3D.new()
	room.position = at
	room.add_child(_box(solid))
	if with_glow:
		room.add_child(_box(Vector3(900.0, 1.0, 1.0), _additive()))
	if with_huge:
		var huge := _box(Vector3(2000.0, 2000.0, 2000.0))
		huge.position = Vector3(0.0, 9000.0, 0.0)
		room.add_child(huge)
	for child in room.get_children():
		child.layers = PROBES.LAYER_BAKED
	return room


func _run_probes() -> void:
	_set_tier("full")
	var rooms := Node3D.new()
	rooms.name = "Rooms"
	add_child(rooms)
	_camera.global_position = Vector3(0.0, 1.0, 0.0)
	var near := _room(Vector3(5.0, 0.0, 0.0), Vector3(10.0, 4.0, 8.0), true, true)
	var far := _room(Vector3(80.0, 0.0, 0.0), Vector3(12.0, 5.0, 12.0))
	var tiny := _room(Vector3(-50.0, 0.0, 0.0), Vector3(1.0, 1.0, 1.0))
	rooms.add_child(far)
	rooms.add_child(near)
	rooms.add_child(tiny)
	var box: AABB = PROBES.room_box(near)
	_check(box.size.x > 9.0 and box.size.x < 11.0, "the glow and the huge mesh are not in the room's box (%s)" % box.size)
	var probes: Node = _lighting._room_probes
	for i in PROBES.RESCAN_FRAMES + 1:
		_lighting.update(0.016)
	_check(probes.stats.rooms == 3 and probes.stats.skipped == 1, "three rooms seen, the tiny one skipped (%s)" % [probes.stats])
	var before: int = probes.stats.probes
	for window in 3:
		for i in PROBES.FRAMES_PER_PROBE:
			_lighting.update(0.016)
		_check(int(probes.stats.probes) - before <= 1, "at most one probe is made in %d frames" % PROBES.FRAMES_PER_PROBE)
		before = probes.stats.probes
	var all := get_tree().root.find_children("RoomProbe", "ReflectionProbe", true, false)
	_check(all.size() == 2, "a probe for each of the two real rooms (%d)" % all.size())
	var first := near.get_node_or_null("RoomProbe") as ReflectionProbe
	_check(first != null, "the nearest room has its probe")
	if first != null:
		_check(first.update_mode == ReflectionProbe.UPDATE_ONCE, "captured once, never every frame")
		_check(first.cull_mask == PROBES.LAYER_BAKED, "it captures the rooms' baked layer only")
		_check(not first.interior and first.box_projection, "it blends with the environment, box-projected")
		_check(first.size.x > box.size.x and first.size.x < box.size.x + 3.0, "it fills the room's box (%s)" % first.size)
	for p in all:
		_check((p as ReflectionProbe).update_mode != ReflectionProbe.UPDATE_ALWAYS, "no probe updates every frame")
	# A room freed while it waits in the queue (the area changed): no probe and no script error.
	var gone := Node3D.new()
	gone.free()
	var count: int = probes.stats.probes
	probes._make([gone, AABB()])
	_check(int(probes.stats.probes) == count, "a freed room gets no probe")
	_set_tier("fast")
	await get_tree().process_frame
	_check(get_tree().root.find_children("RoomProbe", "ReflectionProbe", true, false).is_empty(), "tier 2: no room probes")
	_set_tier("full")
	rooms.queue_free()
	_lighting.reset_models()
	await get_tree().process_frame


func _run_shadows() -> void:
	_set_tier("full")
	var rooms := Node3D.new()
	rooms.name = "Rooms"
	add_child(rooms)
	var floor_a := _room(Vector3(0.0, 0.0, 0.0), Vector3(20.0, 0.2, 20.0))
	var floor_b := _room(Vector3(200.0, 0.0, 0.0), Vector3(20.0, 0.2, 20.0))
	rooms.add_child(floor_a)
	rooms.add_child(floor_b)
	_camera.global_position = Vector3(0.0, 5.0, 10.0)
	# Twelve actors in a row along x.
	var actors: Array = []
	for i in 12:
		var a := Node3D.new()
		a.position = Vector3(float(i) * 1.5 - 8.0, 0.0, 0.0)
		add_child(a)
		actors.append(a)
	_lighting.set_actor_source(func() -> Array: return actors)
	_set_tier("fast")
	for i in 30:
		_lighting.update(0.05)
	var blobs := _blobs()
	_check(blobs.size() == SHADOWS.MAX_BLOBS, "the pool is capped (%d)" % blobs.size())
	var shaded := 0
	for a in actors:
		if _lighting._shadows.has_blob(a):
			shaded += 1
	_check(shaded == SHADOWS.MAX_BLOBS, "the blobs follow the actors (%d)" % shaded)
	_check(_lighting._shadows.has_blob(actors[5]), "an actor near the camera has a blob")
	_check((actors[5] as Node3D).get_node_or_null("ContactShadow") == null, "a blob is not a child of its actor (the hover outline walks those)")
	_check(not _lighting._shadows.has_blob(actors[11]) or not _lighting._shadows.has_blob(actors[0]),
			"the farthest of the row do not all have one")
	var blob := blobs[0] as MeshInstance3D
	_check(blob.material_override is ShaderMaterial and (blob.material_override as ShaderMaterial).shader.code.contains("blend_mul"),
			"a blob multiplies the surface under it")
	_check(blob.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "a blob casts no shadow")
	# An actor detached from the tree (a module change) hides its blob and raises no error.
	var detached := actors[5] as Node3D
	var followed: MeshInstance3D = null
	for b in _blobs():
		if _lighting._shadows._hosts.get(b.get_instance_id()) == detached:
			followed = b
	_check(followed != null, "the blob of actor 5 is found")
	remove_child(detached)
	_lighting._shadows._timer = 10.0  # no re-selection in between: only the follow step sees the actor gone
	_lighting.update(0.05)
	_check(followed != null and not followed.visible, "a blob whose actor left the tree is hidden")
	add_child(detached)
	_lighting._shadows._timer = 10.0
	_lighting.update(0.05)
	_check(followed != null and followed.visible, "and shows again when the actor returns")
	_check(_lighting._shadows.get_node_or_null("ActorShadow") == null, "tier 2: no real shadow light")
	# A mesh on a near actor, and a placeable's on the same visual layer that is no actor.
	var body := MeshInstance3D.new()
	body.mesh = BoxMesh.new()
	actors[5].add_child(body)
	var crate := MeshInstance3D.new()
	crate.mesh = BoxMesh.new()
	crate.position = Vector3(0.0, 0.5, 1.0)
	add_child(crate)
	_set_tier("full")
	for i in 40:
		_lighting.update(0.05)
	var light := _lighting._shadows.get_node_or_null("ActorShadow") as DirectionalLight3D
	_check(light != null and light.shadow_enabled, "tier 3: a shadow-casting directional light")
	if light != null:
		_check(light.shadow_caster_mask == SHADOWS.LAYER_SHADOW_CASTER, "only the actors cast into it")
		_check((body.layers & light.shadow_caster_mask) != 0 and (body.layers & SHADOWS.LAYER_ACTORS) != 0,
			"a near actor's mesh is on the caster layer and keeps its own")
		_check((crate.layers & light.shadow_caster_mask) == 0, "a placeable on the actors' visual layer casts nothing")
		_check(((floor_a.get_child(0) as MeshInstance3D).layers & light.shadow_caster_mask) == 0, "nor does a room")
		_check(light.light_cull_mask == SHADOWS.LAYER_BAKED, "it lights only the rooms' layer")
		_check(light.light_energy < 0.01, "and adds no light of its own")
	var over_a := (floor_a.get_child(0) as MeshInstance3D).material_overlay
	var over_b := (floor_b.get_child(0) as MeshInstance3D).material_overlay
	_check(over_a is ShaderMaterial and over_b == null, "the room under the actors has the overlay, the far one does not")
	_check(int(_lighting._shadows.stats.real_meshes) == 1, "one mesh overlaid (%d)" % _lighting._shadows.stats.real_meshes)
	_check(_blobs().size() == SHADOWS.MAX_BLOBS, "the blobs stay beside the real shadow")
	_check(is_equal_approx((_blobs()[0] as Node3D).scale.x, SHADOWS.BLOB_SIZE_REAL), "smaller beside a real shadow")
	_check_shadow_direction(light, over_a as ShaderMaterial)
	_set_tier("fast")
	for i in 5:
		_lighting.update(0.05)
	_check(_lighting._shadows.get_node_or_null("ActorShadow") == null, "tier 2: the real shadow is gone")
	_check((floor_a.get_child(0) as MeshInstance3D).material_overlay == null, "and the overlay with it")
	_check(is_equal_approx((_blobs()[0] as Node3D).scale.x, SHADOWS.BLOB_SIZE), "and the blobs are full size again")
	_set_tier("low")
	for i in 5:
		_lighting.update(0.05)
	_check(_blobs().is_empty(), "tier 1: no blobs")
	_set_tier("full")
	for a in actors:
		a.queue_free()
	rooms.queue_free()
	await get_tree().process_frame


# The contact shadows that are in the tree (the pool's boxes, children of the shadow node).
func _blobs() -> Array:
	var out := []
	for child in _lighting._shadows.get_children():
		if child.has_meta(SHADOWS.META):
			out.append(child)
	return out


# The real shadow comes from the area's sun, or from overhead among its lamps, and only eases from one to the other.
func _check_shadow_direction(light: DirectionalLight3D, cast: ShaderMaterial) -> void:
	var sun := Node.new()
	var lamp := Node.new()
	var far := [Vector3(-400.0, 400.0, 0.0), 5000.0, sun]
	var near := [Vector3(0.0, 4.0, 0.0), 10.0, lamp]
	_check(AREA_LIGHTING.shadow_lamp([], Vector3.ZERO) == null, "no shadow light: none is chosen")
	_check(AREA_LIGHTING.shadow_lamp([far], Vector3.ZERO) == sun, "the sun reaches the whole area")
	_check(AREA_LIGHTING.shadow_lamp([far, near], Vector3.ZERO) == lamp, "the nearest that reaches is chosen")
	_check(AREA_LIGHTING.shadow_lamp([far, near], Vector3(30.0, 0.0, 0.0)) == sun, "a lamp out of range is not")
	var a := [Vector3(-5.0, 0.0, 0.0), 10.0, lamp]
	var b := [Vector3(4.5, 0.0, 0.0), 10.0, sun]
	_check(AREA_LIGHTING.shadow_lamp([a, b], Vector3.ZERO, lamp) == lamp, "the one in use stays while another is hardly nearer")
	_check(AREA_LIGHTING.shadow_lamp([a, b], Vector3(3.0, 0.0, 0.0), lamp) == sun, "and goes when it is much nearer")
	sun.free()
	lamp.free()
	_check(SHADOWS.shine_from(Vector3(0.0, 9.0, 0.0), Vector3.ZERO).is_equal_approx(Vector3.DOWN), "a lamp overhead shines down")
	_check(is_equal_approx(rad_to_deg(asin(-SHADOWS.shine_from(Vector3(9.0, 0.1, 0.0), Vector3.ZERO).y)), SHADOWS.MIN_ELEVATION),
			"a level one is held at the least height")
	_check_lean()
	if light == null or cast == null:
		return
	var fixed := -light.global_basis.z
	# A lamp close by, level with the actors, then the sun over it.
	var lamp_node := _shadow_light(Vector3(-4.0, 1.0, 0.0), 12.0)
	var steps := _ease_shadow(light, cast)
	var steep := rad_to_deg(asin(light.global_basis.z.y))
	_check(steep > SHADOWS.LAMP_ELEVATION - 1.0, "among lamps the shadow is short (%.0f degrees)" % steep)
	_check(is_equal_approx(snappedf(float(cast.get_shader_parameter("strength")), 0.01), SHADOWS.LAMP_STRENGTH), "and fainter")
	_check(steps[0] < 5.0 and steps[1] >= SHADOWS.LAMP_STRENGTH - 0.01, "it eases there and never fades out (%s)" % [steps])
	var sun_node := _shadow_light(Vector3(-400.0, 400.0, 0.0), 5000.0)
	steps = _ease_shadow(light, cast)
	var shine := -light.global_basis.z
	_check(shine.distance_to(Vector3(1.0, -1.0, 0.0).normalized()) < 0.05 and shine.distance_to(fixed) > 0.3,
			"the shadow falls away from the area's sun, whatever lamp is near (%s)" % shine)
	_check(absf(float(cast.get_shader_parameter("strength")) - SHADOWS.CAST_STRENGTH) < 0.01, "at the sun's strength")
	_check(steps[0] < 5.0 and steps[1] >= SHADOWS.LAMP_STRENGTH - 0.01, "it eases there and never fades out (%s)" % [steps])
	sun_node.visible = false
	lamp_node.visible = false
	_ease_shadow(light, cast)
	_check(light.global_basis.z.y > 0.999, "with every light of the area hidden the shadow lies under the feet")
	# The player's camera pushed in by a wall, and a frame held up by loading: it only eases.
	var under := light.global_basis.z
	lamp_node.visible = true
	_camera.global_position += Vector3(0.0, 0.0, 3.0)
	for i in 3:
		_lighting.update(1.0)
	_check(rad_to_deg(under.angle_to(light.global_basis.z)) < 6.0, "neither the player's camera nor a long frame makes it jump")
	# A scene's camera cuts: what would ease is there at once.
	var world: Variant = _lighting._world
	var scene := SceneCamera.new()
	_lighting._world = scene
	_lighting.update(0.05)
	_camera.global_position -= Vector3(0.0, 0.0, 3.0)
	_lighting.update(0.05)
	var after_cut := light.global_basis.z
	_ease_shadow(light, cast)
	_check(after_cut.distance_to(light.global_basis.z) < 0.01 and after_cut.y < 0.99, "after a cut the shadow is where it belongs at once")
	_lighting._world = world
	scene.free()
	_check_focus()
	sun_node.free()
	lamp_node.free()
	_ease_shadow(light, cast)
	_check((-light.global_basis.z).distance_to(fixed) < 0.01, "in an area with no shadow light it falls as the fill light shines")


# The lean of a shadow among lamps: continuous, short, and none where lamps cancel out.
func _check_lean() -> void:
	var one := [Vector3(-4.0, 4.0, 0.0), 10.0, null, 1.0]
	var other := [Vector3(4.0, 4.0, 0.0), 10.0, null, 1.0]
	_check(SHADOWS.lean_among([], Vector3.ZERO) == Vector2.ZERO, "no lamp in reach: the shadow lies under the feet")
	_check(SHADOWS.lean_among([one], Vector3.ZERO).x > 0.1, "one lamp leans it away")
	_check(SHADOWS.lean_among([one, other], Vector3.ZERO).length() < 0.001, "two on opposite sides leave it under the feet")
	var level := SHADOWS.lean_among([[Vector3(-3.0, 1.0, 0.0), 10.0, null, 1.0]], Vector3.ZERO)
	_check(is_equal_approx(rad_to_deg(atan(1.0 / level.length())), SHADOWS.LAMP_ELEVATION), "a level lamp leans it no further than the least height")
	var worst := 0.0
	var before := SHADOWS.lean_among([one, other], Vector3(-3.0, 0.0, 0.0))
	for i in range(1, 61):
		var now := SHADOWS.lean_among([one, other], Vector3(-3.0 + i * 0.1, 0.0, 0.0))
		worst = maxf(worst, now.distance_to(before))
		before = now
	_check(worst < 0.05, "walking from one lamp to the next it never jumps (%.3f)" % worst)


# The shadow is aimed for the leader; in a scene for the nearest actor, who stays while another is only a little nearer.
func _check_focus() -> void:
	var shadows: Node = _lighting._shadows
	var a := Node3D.new()
	var b := Node3D.new()
	add_child(a)
	add_child(b)
	var eye := _camera.global_position
	shadows._focus_id = 0
	a.global_position = eye + Vector3(4.0, 0.0, 0.0)
	b.global_position = eye + Vector3(-5.0, 0.0, 0.0)
	shadows._pick_near([a, b])
	_check(shadows.focus() == a.global_position, "the nearest actor is the first in focus")
	b.global_position = eye + Vector3(-3.0, 0.0, 0.0)
	shadows._pick_near([a, b])
	_check(shadows.focus() == a.global_position, "it stays in focus while another is a little nearer")
	b.global_position = eye + Vector3(-1.0, 0.0, 0.0)
	shadows._pick_near([a, b])
	_check(shadows.focus() == b.global_position, "and goes when another is much nearer")
	shadows.leader = a
	shadows._pick_near([a, b])
	_check(shadows.focus() == a.global_position, "the leader has it, whoever is nearer")
	shadows._pick_near([b])
	_check(shadows.focus() == b.global_position, "but only where it is one of the actors")
	shadows.leader = null
	a.free()
	b.free()


# A world whose content holds the camera.
class SceneCamera:
	extends Object
	func camera_is_content() -> bool:
		return true


# A model light marked as casting shadows.
func _shadow_light(at: Vector3, reach: float) -> Node3D:
	var node := Node3D.new()
	var model_light := OmniLight3D.new()
	model_light.name = "ModelLight"
	model_light.omni_range = reach
	model_light.set_meta("lit", {"energy": 1.0, "scale": 1.0, "color": Color.WHITE, "range": reach, "multiplier": 1.0,
			"fit": false, "priority": 1, "dynamic_type": 2, "shadow": true, "fading": false})
	model_light.add_to_group(AREA_LIGHTING.GROUP)
	node.add_child(model_light)
	add_child(node)
	node.global_position = at
	return node


# Eight seconds of the shadow easing: the most it turned in a frame (degrees), and the faintest it was.
func _ease_shadow(light: DirectionalLight3D, cast: ShaderMaterial) -> Array:
	var turn := 0.0
	var faintest := 1.0
	var before := light.global_basis.z
	for i in 160:
		_lighting.update(0.05)
		turn = maxf(turn, rad_to_deg(before.angle_to(light.global_basis.z)))
		faintest = minf(faintest, float(cast.get_shader_parameter("strength")))
		before = light.global_basis.z
	return [turn, faintest]

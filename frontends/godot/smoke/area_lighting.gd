# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the area lighting (scripts/area_lighting.gd):
# synthetic model scenes (materials with a lightmap as the AO texture, light
# nodes with their parameters in `extras.kotor`, as the converter writes them),
# textures written to user://, no game content. Headless Godot cannot judge
# pixels; this tests the configuration:
#   - a lightmapped material becomes a ShaderMaterial with the diffuse, the
#     lightmap and the colour, in the variant of its alpha mode, cull mode and
#     fog setting; its mesh moves to the baked visual layer; the metadata is
#     kept; an additive material and a plain one stay StandardMaterial3D
#   - the model's "fogged" byte: 0 sets disable_fog on plain materials and
#     `fog_disabled` in the shader; 1 or absent leaves fog on
#   - light nodes become OmniLight3D with the colour, range and energy; a node
#     of a cache before converter v13 (no colour or radius) is skipped and
#     counted; lights a lightmap already holds (affect no moving object) are
#     skipped; the rest of a lightmapped model light only the actors' layer
#   - the Environment follows a synthetic area lighting dictionary: ambient with
#     its floor, fog on and its near, far and colour, no fog, null colours,
#     a world without area_lighting()
#   - the classic switch: tonemapping linear, no glow, no SSAO, no lights, the
#     materials' classic parameter, back to modern; the effects levels
#   - the budget: only the nearest lights are lit, at most the shadow budget
#     have shadows, lights fade in and out; flashes live and expire
#   - the actors' ambient probes (scripts/lightmap_probes.gd): the lightmap texels the rays
#     from an actor find (rays onto a trimesh like the camera collision, the triangle's UV2)
#     set the ambient colour of its ReflectionProbe (a ray that finds nothing
#     counts as the area's ambient, the result never falls below the area's); no lightmap
#     around, the area's ambient; the pure `combine`; released in classic
#   - a lightmapped room's shadowed lights light only the actors, at their own energy, whichever have
#     the shadow; a room's non-lightmapped meshes cast only if their MDL "shadow" byte says so
#   - the suns of an area whose rooms have no lightmap light those rooms at full strength in every
#     mode, in place of the actors' fill light; not a lightmapped or self-lit mesh, and no lamp that
#     lights moving things only
#   - the fitted falloff of the actors' lamps, their choice by priority and distance from the
#     nearest actor, ambient-only lamps of lightmapped models as ambient colour
#   - parse_args
# Prints AREA_LIGHTING_SMOKE_OK.
extends Node

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const DIR := "user://area_lighting_smoke"

var _failures := 0
var _camera: Camera3D
var _env: Environment
var _world_env: WorldEnvironment


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("area_lighting_smoke FAIL: %s" % what)


func _near(a: float, b: float) -> bool:
	return absf(a - b) < 0.001


func _same(a: Color, b: Color) -> bool:
	return _near(a.r, b.r) and _near(a.g, b.g) and _near(a.b, b.b)


# One channel, sRGB to linear light and back (0..1).
func _lin1(v: float) -> float:
	return Color(v, v, v).srgb_to_linear().r


func _srgb1(v: float) -> float:
	return Color(v, v, v).linear_to_srgb().r


# ---- builders ----

func _texture(shade: float) -> ImageTexture:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(Color(shade, shade, shade, 1.0))
	return ImageTexture.create_from_image(image)


# A one-triangle mesh with two UV sets and `material` on its surface.
func _mesh(material: Material) -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 0, 0), Vector3(1, 0, 0), Vector3(0, 0, 1)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.UP, Vector3.UP, Vector3.UP])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	arrays[Mesh.ARRAY_TEX_UV2] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.surface_set_material(0, material)
	return mesh


# A material as the glTF importer makes it from the converter's: the diffuse as
# the albedo, the lightmap as the AO texture on UV2.
func _material(lightmap: bool, transparency := BaseMaterial3D.TRANSPARENCY_DISABLED, double := false,
		additive := false) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _texture(0.8)
	m.albedo_color = Color(1.0, 0.9, 0.8, 1.0)
	m.transparency = transparency
	m.alpha_scissor_threshold = 0.4
	if double:
		m.cull_mode = BaseMaterial3D.CULL_DISABLED
	if lightmap:
		m.ao_enabled = true
		m.ao_texture = _texture(0.5)
		m.ao_on_uv2 = true
	var kotor := {"bitmap": "wall", "lightmap": "lm" if lightmap else null}
	if additive:
		kotor["blending"] = "additive"
	m.set_meta("extras", {"kotor": kotor})
	return m


func _mesh_node(node_name: String, material: Material) -> MeshInstance3D:
	var n := MeshInstance3D.new()
	n.name = node_name
	n.mesh = _mesh(material)
	return n


# A light node as the converter writes it. `values` false is a cache before
# converter v13 (the flags only).
func _light(node_name: String, at: Vector3, values := true, dynamic_type := 1, affect := true,
		shadow := false, ambient_only := false, fading := false, multiplier := 2.0, priority := 3) -> Node3D:
	var n := Node3D.new()
	n.name = node_name
	n.position = at
	var light := {
		"priority": priority, "ambient_only": ambient_only, "dynamic_type": dynamic_type,
		"affect_dynamic": affect, "shadow": shadow, "flare": false, "fading": fading,
		"flare_radius": 0.0, "flare_textures": [],
	}
	if values:
		light["color"] = [1.0, 0.5, 0.25]
		light["radius"] = 6.0
		light["multiplier"] = multiplier
	n.set_meta("extras", {"kotor": {"type": "light", "light": light}})
	return n


func _model(children: Array) -> Node3D:
	var root := Node3D.new()
	root.name = "Model"
	for child in children:
		root.add_child(child)
	return root


func _lights_of(root: Node) -> Array:
	return root.find_children("*", "OmniLight3D", true, false)


func _shader_code(m: Material) -> String:
	return (m as ShaderMaterial).shader.code


func _new_lighting() -> Node3D:
	var node: Node3D = AREA_LIGHTING.new()
	add_child(node)
	node.setup(null, _camera, _world_env)
	return node


# ---- the run ----

func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR))
	_camera = Camera3D.new()
	_camera.current = true
	add_child(_camera)
	_env = Environment.new()
	_world_env = WorldEnvironment.new()
	_world_env.environment = _env
	add_child(_world_env)

	_run_args()
	_run_materials()
	_run_scissor_antialiasing()
	_run_fog_byte()
	_run_lights()
	_run_area()
	_run_switch()
	await _run_budget()
	await _run_room_shadow_lights()
	_run_room_casters()
	await _run_suns()
	await _run_far_lamps()
	await _run_actor_gap()
	_run_lamp_fit()
	await _run_lamp_choice()
	await _run_flash()
	await _run_probes_case()
	await _run_sky_box()

	if _failures == 0:
		print("AREA_LIGHTING_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("area_lighting_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


# A sky box far beyond the camera's far plane (a window onto the sky): the far plane grows to
# reach it, and goes back when the sky box is gone (`tar_m02af`).
func _run_sky_box() -> void:
	_camera.far = 500.0
	_camera.global_position = Vector3.ZERO
	var lighting := _new_lighting()
	var sky := _mesh_node("sky", _material(false))
	var big := ArrayMesh.new()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-500, 1000, -500), Vector3(500, 1000, -500), Vector3(-500, 1000, 500)])
	big.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	sky.mesh = big
	var small := _mesh_node("small", _material(false))
	var room := _model([sky, small])
	lighting.process_model(room, {})
	_check(sky.is_in_group(lighting.HUGE_GROUP), "the sky box is a huge mesh")
	_check(not small.is_in_group(lighting.HUGE_GROUP), "a room mesh is not")
	add_child(room)
	sky.position = Vector3(0.0, -562.0, 0.0)
	lighting.update(0.1)
	_check(_camera.far > 800.0, "the far plane reaches the sky box (%.0f)" % _camera.far)
	# The ordinary ceiling cuts a sky box 9 km off (a race's far face); a stage that declares its far clip lifts it.
	sky.position = Vector3(0.0, -10000.0, 0.0)
	lighting.update(0.1)
	_check(_near(_camera.far, lighting.MAX_CAMERA_FAR), "the ceiling holds a sky box 9 km off (%.0f)" % _camera.far)
	lighting.far_limit = 40000.0
	lighting.update(0.1)
	_check(_camera.far > 9000.0, "a stage's far clip lets the far plane reach it (%.0f)" % _camera.far)
	lighting.far_limit = lighting.MAX_CAMERA_FAR
	sky.position = Vector3(0.0, -562.0, 0.0)
	room.queue_free()
	await get_tree().process_frame
	lighting.update(0.1)
	_check(_near(_camera.far, 500.0), "the far plane is back at the scene's (%.0f)" % _camera.far)
	lighting.queue_free()


func _run_args() -> void:
	var l: Node3D = AREA_LIGHTING.new()
	_check(l.mode == "modern" and l.fx == "full", "defaults are modern and full")
	var bad: PackedStringArray = l.parse_args(PackedStringArray(["--lighting=classic", "--lighting-fx=fast", "--x"]))
	_check(l.mode == "classic" and l.fx == "fast" and bad.is_empty(), "parse_args: classic, fast")
	bad = l.parse_args(PackedStringArray(["--lighting=neon", "--lighting-fx=huge"]))
	_check(bad.size() == 2 and l.mode == "classic" and l.fx == "fast", "parse_args: unknown values are reported and ignored")
	bad = l.parse_args(PackedStringArray(["--lighting-gain=2.5", "--lighting-probes=0", "--lighting-ambient=0.1,0.2,0.3", "--lighting-fog=1,2,0.1,0.2,0.3"]))
	_check(bad.is_empty() and _near(l.lightmap_gain, 2.5) and not l.probes_on, "parse_args: gain and probes")
	l.set_area({})
	_check(_same(l.area["ambient"], Color(0.1, 0.2, 0.3)) and l.area["fog_on"] and _near(l.area["fog_far"], 2.0), "parse_args: the test overrides replace the core's colours")
	bad = l.parse_args(PackedStringArray(["--lighting-gain=x", "--lighting-fog=1,2", "--lighting-ambient=1"]))
	_check(bad.size() == 3, "parse_args: bad numbers are reported")
	l.free()


# Alpha to coverage for scissored surfaces: modern tiers only. The room shader variant gets the
# render mode and the antialiased edge at tier >= 1 and neither at tier 0; a scissored
# StandardMaterial3D (material_fixups.gd) gets the mode at tier >= 1, loses it again when the tier
# falls to 0 on the next prepared model, and an opaque or blended material is never touched.
func _run_scissor_antialiasing() -> void:
	var fixups := preload("res://scripts/material_fixups.gd")
	var fx := preload("res://scripts/modern_fx.gd")
	var saved_tier: int = fx.tier
	for tier in [fx.OFF, fx.LOW, fx.ULTRA]:
		var on: bool = tier >= 1
		var lighting := _new_lighting()
		# The lighting syncs the tier from its own switches; set ours after it.
		fx.tier = tier
		fx.version += 1
		var root := _model([_mesh_node("scissor", _material(true, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR))])
		add_child(root)
		lighting.process_model(root, {"fogged": true})
		var sm: Material = (root.get_node("scissor") as MeshInstance3D).mesh.surface_get_material(0)
		var code := _shader_code(sm)
		_check(code.contains(", alpha_to_coverage;") == on, "tier %d: room scissor render mode alpha_to_coverage is %s" % [tier, on])
		_check(code.contains("#define ALPHA_A2C") == on, "tier %d: room scissor define ALPHA_A2C is %s" % [tier, on])
		_check(code.contains("ALPHA_ANTIALIASING_EDGE"), "tier %d: the shader source has the antialiasing edge" % tier)
		root.queue_free()
		fx.tier = tier
		fx.version += 1
		var std := _material(false, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR)
		var blended := _material(false, BaseMaterial3D.TRANSPARENCY_ALPHA)
		var holder := _model([_mesh_node("s", std), _mesh_node("b", blended)])
		add_child(holder)
		fixups.apply(holder)
		var want := BaseMaterial3D.ALPHA_ANTIALIASING_ALPHA_TO_COVERAGE if on else BaseMaterial3D.ALPHA_ANTIALIASING_OFF
		_check(std.alpha_antialiasing_mode == want, "tier %d: scissor StandardMaterial3D antialiasing mode" % tier)
		_check(blended.alpha_antialiasing_mode == BaseMaterial3D.ALPHA_ANTIALIASING_OFF, "tier %d: a blended material is untouched" % tier)
		holder.queue_free()
	# A material seen at a modern tier follows a fall to tier 0 on the next apply.
	fx.tier = fx.FULL
	fx.version += 1
	var followed := _material(false, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR)
	var h2 := _model([_mesh_node("f", followed)])
	add_child(h2)
	fixups.apply(h2)
	_check(followed.alpha_antialiasing_mode == BaseMaterial3D.ALPHA_ANTIALIASING_ALPHA_TO_COVERAGE, "scissor material antialiased at full")
	fx.tier = fx.OFF
	fx.version += 1
	fixups.apply(_model([]))
	_check(followed.alpha_antialiasing_mode == BaseMaterial3D.ALPHA_ANTIALIASING_OFF, "scissor material follows the tier back to 0")
	h2.queue_free()
	fx.tier = saved_tier
	fx.version += 1


func _run_materials() -> void:
	var lighting := _new_lighting()
	var plain := _material(false)
	var opaque := _material(true)
	var scissor := _material(true, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR)
	var blended := _material(true, BaseMaterial3D.TRANSPARENCY_ALPHA, true)
	var glow := _material(true, BaseMaterial3D.TRANSPARENCY_ALPHA, false, true)
	var root := _model([
		_mesh_node("plain", plain), _mesh_node("opaque", opaque), _mesh_node("scissor", scissor),
		_mesh_node("blended", blended), _mesh_node("glow", glow),
	])
	add_child(root)
	var out: Dictionary = lighting.process_model(root, {"fogged": true})
	_check(out.materials == 3, "three lightmapped materials replaced (%s)" % out)
	var m_plain: Material = (root.get_node("plain") as MeshInstance3D).mesh.surface_get_material(0)
	var m_opaque: Material = (root.get_node("opaque") as MeshInstance3D).mesh.surface_get_material(0)
	var m_scissor: Material = (root.get_node("scissor") as MeshInstance3D).mesh.surface_get_material(0)
	var m_blend: Material = (root.get_node("blended") as MeshInstance3D).mesh.surface_get_material(0)
	var m_glow: Material = (root.get_node("glow") as MeshInstance3D).mesh.surface_get_material(0)
	_check(m_plain == plain and m_plain is StandardMaterial3D, "a plain material stays a StandardMaterial3D")
	_check(m_glow == glow, "an additive material stays (material_fixups handles it)")
	_check(m_opaque is ShaderMaterial and m_scissor is ShaderMaterial and m_blend is ShaderMaterial,
			"lightmapped materials are ShaderMaterials")
	_check(m_opaque.get_shader_parameter("albedo_tex") == opaque.albedo_texture, "diffuse texture kept")
	_check(m_opaque.get_shader_parameter("lightmap_tex") == opaque.ao_texture, "the AO texture is the lightmap")
	_check(_same(m_opaque.get_shader_parameter("albedo_color"), Color(1.0, 0.9, 0.8)), "colour kept")
	_check(_near(m_scissor.get_shader_parameter("scissor_threshold"), 0.4), "scissor threshold kept")
	_check(m_opaque.get_meta("extras")["kotor"]["lightmap"] == "lm", "metadata kept (the camera collision reads it)")
	var code_opaque := _shader_code(m_opaque)
	_check(code_opaque.contains("ambient_light_disabled") and code_opaque.contains("specular_disabled"),
			"rooms take no ambient and no specular")
	_check(not code_opaque.contains("fog_disabled") and not code_opaque.contains("cull_disabled"), "opaque: fog on, culled")
	_check(not code_opaque.contains("#define ALPHA") and not code_opaque.contains("#define LIGHTMAP_UV1"), "opaque: no alpha, UV2")
	_check(_shader_code(m_scissor).contains("#define ALPHA_SCISSOR"), "scissor variant")
	var code_blend := _shader_code(m_blend)
	_check(code_blend.contains("#define ALPHA_BLEND") and code_blend.contains("cull_disabled"), "blend, double-sided variant")
	_check((root.get_node("opaque") as MeshInstance3D).layers == AREA_LIGHTING.LAYER_BAKED, "lightmapped mesh on the baked layer")
	_check((root.get_node("plain") as MeshInstance3D).layers == 1, "a plain mesh stays on the actors' layer")
	_check(lighting.stats.materials == 3 and lighting.stats.baked_meshes == 3, "stats count materials and meshes")
	# A lightmap on the first UV set.
	var uv1 := _material(true)
	uv1.ao_on_uv2 = false
	var root2 := _model([_mesh_node("uv1", uv1)])
	add_child(root2)
	lighting.process_model(root2, {})
	var m_uv1: Material = (root2.get_node("uv1") as MeshInstance3D).mesh.surface_get_material(0)
	_check(_shader_code(m_uv1).contains("#define LIGHTMAP_UV1"), "lightmap on UV1 variant")
	# Variants are shared.
	var root3 := _model([_mesh_node("a", _material(true)), _mesh_node("b", _material(true))])
	add_child(root3)
	lighting.process_model(root3, {})
	_check((root3.get_node("a") as MeshInstance3D).mesh.surface_get_material(0).shader
			== (root3.get_node("b") as MeshInstance3D).mesh.surface_get_material(0).shader, "equal variants share a shader")
	# A lightmap the content lacks (the converter writes no occlusion texture and says so): the surface
	# is still baked, with a black lightmap, not lit like an actor.
	var missing := _material(false)
	missing.get_meta("extras")["kotor"]["lightmap"] = "gone"
	missing.get_meta("extras")["kotor"]["lightmap_missing"] = true
	var root4 := _model([_mesh_node("missing", missing), _mesh_node("plain", _material(false))])
	add_child(root4)
	var out4: Dictionary = lighting.process_model(root4, {})
	var m_missing: Material = (root4.get_node("missing") as MeshInstance3D).mesh.surface_get_material(0)
	_check(out4.materials == 1 and m_missing is ShaderMaterial and lighting.stats.lightmap_missing == 1,
			"a missing lightmap: the surface takes the room shader (%s)" % out4)
	var black: Texture2D = m_missing.get_shader_parameter("lightmap_tex") if m_missing is ShaderMaterial else null
	_check(black != null and black.get_image().get_pixel(0, 0).get_luminance() == 0.0, "a missing lightmap: the baked light is black")
	_check((root4.get_node("missing") as MeshInstance3D).layers == AREA_LIGHTING.LAYER_BAKED, "a missing lightmap: on the baked layer")
	_check((root4.get_node("plain") as MeshInstance3D).mesh.surface_get_material(0) is StandardMaterial3D,
			"a material that names no lightmap is still plain")
	root.queue_free()
	root2.queue_free()
	root3.queue_free()
	root4.queue_free()
	lighting.queue_free()


func _run_fog_byte() -> void:
	var lighting := _new_lighting()
	# fogged 0: plain materials take no fog and the room shader says fog_disabled.
	var plain := _material(false)
	var lit := _material(true)
	var root := _model([_mesh_node("plain", plain), _mesh_node("lit", lit)])
	add_child(root)
	lighting.process_model(root, {"fogged": false})
	_check(plain.disable_fog, "fogged=false: a plain material has disable_fog")
	_check(_shader_code((root.get_node("lit") as MeshInstance3D).mesh.surface_get_material(0)).contains("fog_disabled"),
			"fogged=false: the room shader is fog_disabled")
	_check(lighting.stats.fog_off >= 2, "fog_off counted (%d)" % lighting.stats.fog_off)
	# fogged 1 and absent (an older cache): fog applies.
	var p1 := _material(false)
	var p2 := _material(false)
	var r1 := _model([_mesh_node("p", p1)])
	var r2 := _model([_mesh_node("p", p2)])
	add_child(r1)
	add_child(r2)
	lighting.process_model(r1, {"fogged": true})
	lighting.process_model(r2, {})
	_check(not p1.disable_fog and not p2.disable_fog, "fogged=true or absent: fog applies")
	root.queue_free()
	r1.queue_free()
	r2.queue_free()
	lighting.queue_free()


func _run_lights() -> void:
	var lighting := _new_lighting()
	# A model with no lightmap: every light with values becomes an OmniLight3D on all layers.
	var prop := _model([
		_mesh_node("m", _material(false)),
		_light("full", Vector3(1, 2, 3), true, 0, false),
		_light("old", Vector3.ZERO, false),
		_light("ambient", Vector3.ZERO, true, 1, true, false, true),
	])
	add_child(prop)
	var out: Dictionary = lighting.process_model(prop, {})
	var lights := _lights_of(prop)
	_check(out.lights == 2 and lights.size() == 2, "two lights made, the v12 one skipped (%d)" % lights.size())
	_check(lighting.stats.skip_no_values == 1, "the light without values is counted")
	var l: OmniLight3D = prop.get_node("full/ModelLight")
	_check(_same(l.light_color, Color(1.0, 0.5, 0.25)), "light colour")
	_check(_near(l.omni_range, 6.0), "light range is the radius")
	_check(_near(float(l.get_meta("lit")["energy"]), 2.0 * AREA_LIGHTING.LIGHT_ENERGY_SCALE), "light energy follows the multiplier")
	_check(l.light_cull_mask == AREA_LIGHTING.LAYER_ALL, "a prop's light lights every layer")
	_check(not l.visible and l.is_in_group(AREA_LIGHTING.GROUP), "lights start off, in the group")
	var a: OmniLight3D = prop.get_node("ambient/ModelLight")
	_check(_near(a.light_specular, 0.0) and a.get_meta("lit")["energy"] < 2.0 * 1.0 + 0.001, "ambient-only: no specular, softer")
	# A lightmapped model: lights that affect no moving object are baked; the rest light the actors' layer.
	var room := _model([
		_mesh_node("floor", _material(true)),
		_light("baked", Vector3.ZERO, true, 0, false),
		_light("dyn", Vector3(0, 2, 0), true, 1, false, true, false, true),
		_light("old", Vector3.ZERO, false),
	])
	add_child(room)
	var out2: Dictionary = lighting.process_model(room, {"fogged": true})
	_check(out2.lights == 1, "room: one light made (%d)" % out2.lights)
	_check(lighting.stats.skip_baked == 1, "room: the baked light is skipped and counted")
	_check(lighting.stats.skip_no_values == 2, "room: the light without values counted")
	var d: OmniLight3D = room.get_node("dyn/ModelLight")
	_check(d.light_cull_mask == AREA_LIGHTING.LAYER_ACTORS, "a room's dynamic light lights the actors' layer only")
	_check(d.get_meta("lit")["shadow"] and d.get_meta("lit")["fading"], "shadow and fading flags kept")
	_check(lighting.stats.lights == 3 and lighting.stats.lights_shadow == 1, "stats: lights and shadow-capable")
	# Copies of a model do not share state.
	var copy: Node3D = room.duplicate()
	add_child(copy)
	var c: OmniLight3D = copy.get_node("dyn/ModelLight")
	c.light_energy = 3.0
	_check(d.light_energy != 3.0, "a copy's light is its own node")
	prop.queue_free()
	room.queue_free()
	copy.queue_free()
	lighting.queue_free()


# Open ground with no lightmap: the far lamps of the sky model light it, and nothing of them is lost
# to the distance.
func _run_suns() -> void:
	var lighting := _new_lighting()
	var ground := _mesh_node("ground", _material(false))
	var glowing := _mesh_node("glowing", _material(false))
	glowing.set_meta("extras", {"kotor": {"type": "trimesh", "mesh": {"self_illum": [1.0, 1.0, 1.0]}}})
	var plain := _model([ground, glowing])
	var baked := _model([_mesh_node("floor", _material(true))])
	var sun := _light("sun", Vector3(0, 600, 0), true, 1, false, true)
	var far_actor_lamp := _light("actors_only", Vector3(0, 600, 0), true, 2, false)
	var near_lamp := _light("near", Vector3(0, 3, 0), true, 1, false)
	for lamp: Node3D in [sun, far_actor_lamp]:
		lamp.get_meta("extras")["kotor"]["light"]["radius"] = 18000.0
	var sky := _model([sun, far_actor_lamp, near_lamp])
	for room: Node3D in [plain, baked, sky]:
		lighting.process_model(room, {})
		add_child(room)
	_check(lighting.settle_sunlit_rooms([plain, null, baked]) == 0 and ground.layers == AREA_LIGHTING.LAYER_ACTORS,
			"no sun: the ground keeps its layer")
	_check(lighting.settle_sunlit_rooms([plain, null, baked, sky]) == 1, "one lamp is a sun")
	var l: OmniLight3D = sun.get_node("ModelLight")
	var spec: Dictionary = l.get_meta("lit")
	var arrives: float = AREA_LIGHTING.godot_attenuation(600.0, l.omni_range, float(spec["energy"]), l.omni_attenuation)
	_check(absf(arrives - 2.0) < 0.05, "the sun arrives at its own strength (%.3f)" % arrives)
	_check((l.light_cull_mask & ground.layers) != 0, "the sun lights the ground")
	_check((l.light_cull_mask & AREA_LIGHTING.LAYER_ACTORS) != 0, "the sun lights the actors")
	_check((lighting._fill.light_cull_mask & ground.layers) == 0, "the actors' fill does not light the ground")
	_check((l.light_cull_mask & (baked.get_node("floor") as MeshInstance3D).layers) == 0, "the sun does not light a lightmapped mesh twice")
	_check(glowing.layers == AREA_LIGHTING.LAYER_ACTORS, "a self-lit mesh is left alone")
	_check(not (far_actor_lamp.get_node("ModelLight").get_meta("lit") as Dictionary).get("sun", false), "a lamp for moving things only is no sun")
	_check(not (near_lamp.get_node("ModelLight").get_meta("lit") as Dictionary).get("sun", false), "a near lamp is no sun")
	for setup: Array in [["modern", "full"], ["modern", "off"], ["classic", "full"]]:
		lighting.set_mode(setup[0])
		lighting.set_fx(setup[1])
		for i in 5:
			lighting.update(0.2)
		_check(l.visible and _near(l.light_energy, float(spec["energy"])) and not l.shadow_enabled,
				"the sun is lit, with no shadow, in %s/%s" % setup)
		if setup == ["modern", "full"]:
			_check(lighting._shadow_lamp == l, "the actors' own shadow still falls away from the sun")
	for node: Node in [plain, baked, sky, lighting]:
		node.queue_free()
	await get_tree().process_frame


# Most outdoor areas hold their sun as a far lamp that lights moving things only: it reaches the actors at the
# original's strength, the fill gives way to it, and it comes back where the lamp's room is hidden.
func _run_far_lamps() -> void:
	var lighting := _new_lighting()
	lighting.set_area({"ambient": Color(0.2, 0.5, 0.6)})
	var baked := _model([_mesh_node("floor", _material(true))])
	var sun := _light("sun", Vector3(0, 600, 0), true, 2, true, true)
	var mid := _light("mid", Vector3(0, 250, 0), true, 2)
	var glow := _light("glow", Vector3(0, 600, 0), true, 2, true, false, true)
	var lamp := _light("lamp", Vector3(0, 3, 0), true, 2)
	for far: Node3D in [sun, glow]:
		far.get_meta("extras")["kotor"]["light"]["radius"] = 18000.0
	mid.get_meta("extras")["kotor"]["light"]["radius"] = 500.0
	glow.get_meta("extras")["kotor"]["light"]["multiplier"] = 0.2
	var sky := _model([sun, mid, glow, lamp])
	for room: Node3D in [baked, sky]:
		lighting.process_model(room, {})
		add_child(room)
	_check(lighting.settle_sunlit_rooms([baked, null, sky]) == 0, "none of them lights the rooms")
	_check(lighting.settle_far_lamps([baked, null, sky]) == 3, "three far lamps")
	for far: Array in [[sun, 600.0], [mid, 250.0]]:
		var l: OmniLight3D = far[0].get_node("ModelLight")
		var spec: Dictionary = l.get_meta("lit")
		var arrives: float = AREA_LIGHTING.godot_attenuation(far[1], l.omni_range, float(spec["energy"]), l.omni_attenuation)
		var wanted: float = 2.0 * AREA_LIGHTING.research_attenuation(far[1], l.omni_range)
		_check(absf(arrives - wanted) < 0.05, "%s arrives at the original's strength (%.3f of %.3f)" % [far[0].name, arrives, wanted])
		_check(l.light_cull_mask == AREA_LIGHTING.LAYER_ACTORS, "it lights the actors only")
	_check(not (lamp.get_node("ModelLight").get_meta("lit") as Dictionary).get("far", false), "a near lamp is no far lamp")
	var ambient: Color = lighting.actor_ambient()
	_check(absf(ambient.r - 0.4) < 0.01 and absf(ambient.g - 0.6) < 0.01 and absf(ambient.b - 0.65) < 0.01,
			"the ambient-only one adds to the area's ambient (%s)" % ambient)
	for setup: Array in [["modern", "full", true], ["modern", "off", true], ["classic", "full", false]]:
		lighting.set_mode(setup[0])
		lighting.set_fx(setup[1])
		for i in 5:
			lighting.update(0.2)
		var l: OmniLight3D = sun.get_node("ModelLight")
		_check(l.visible == setup[2] and not l.shadow_enabled, "lit %s, with no Godot shadow, in %s/%s" % [setup[2], setup[0], setup[1]])
	lighting.set_mode("modern")
	lighting.set_fx("full")
	for i in 5:
		lighting.update(0.2)
	_check(lighting._shadow_lamp == sun.get_node("ModelLight"), "the actors' own shadow still falls away from the sun")
	_check(_near(lighting._fill.light_energy, AREA_LIGHTING.FILL_ENERGY * AREA_LIGHTING.FILL_SHARE_MIN), "the fill gives way")
	sky.visible = false
	for i in 5:
		lighting.update(0.2)
	_check(_near(lighting._fill.light_energy, AREA_LIGHTING.FILL_ENERGY), "the fill is back where the sky is hidden")
	_check(lighting.settle_far_lamps([baked]) == 0 and _same(lighting.actor_ambient(), Color(0.3, 0.5, 0.6)),
			"the next area starts without them")
	for node: Node in [baked, sky, lighting]:
		node.queue_free()
	await get_tree().process_frame


func _run_area() -> void:
	var lighting := _new_lighting()
	lighting.set_area({
		"ambient": Color(0.5, 0.1, 0.9), "fog_on": true, "fog_near": 10.0, "fog_far": 60.0,
		"fog_color": Color(0.2, 0.3, 0.4), "sun_ambient": null, "sun_diffuse": null,
	})
	_check(_env.fog_enabled and _env.fog_mode == Environment.FOG_MODE_DEPTH, "fog on, depth mode")
	_check(_near(_env.fog_depth_begin, 10.0) and _near(_env.fog_depth_end, 60.0), "fog near and far")
	_check(_same(_env.fog_light_color, Color(0.2, 0.3, 0.4)), "fog colour")
	_check(_same(_env.background_color, Color(0.2, 0.3, 0.4)),
			"the clear colour shows as the fog colour")
	var amb := _env.ambient_light_color
	_check(_near(amb.r, 0.5) and _near(amb.g, AREA_LIGHTING.AMBIENT_FLOOR) and _near(amb.b, 0.9),
			"ambient follows the area, floored per channel")
	_check(_env.ambient_light_source == Environment.AMBIENT_SOURCE_COLOR, "ambient from a colour")
	# No fog, null colours: defaults.
	lighting.set_area({"ambient": null, "fog_on": false, "fog_near": 0.0, "fog_far": 0.0, "fog_color": null})
	_check(not _env.fog_enabled, "fog off")
	_check(_same(_env.ambient_light_color, AREA_LIGHTING.DEFAULT_AMBIENT), "null ambient is the default")
	_check(_same(_env.background_color, AREA_LIGHTING.DEFAULT_CLEAR), "no fog: the dark clear colour")
	# Fog on with no colour and a bad range.
	lighting.set_area({"fog_on": true, "fog_near": 30.0, "fog_far": 20.0})
	_check(_env.fog_enabled and _env.fog_depth_end > _env.fog_depth_begin, "a bad fog range is made valid")
	# An empty dictionary and a world without area_lighting().
	lighting.set_area({})
	_check(not _env.fog_enabled, "empty area: no fog")
	var bare := Node.new()
	lighting._world = bare
	lighting.refresh_area()
	_check(not _env.fog_enabled and _same(_env.ambient_light_color, AREA_LIGHTING.DEFAULT_AMBIENT),
			"a world without area_lighting(): defaults")
	bare.free()
	lighting._world = null
	# fog_on with a zero far is not fog.
	lighting.set_area({"fog_on": true, "fog_near": 0.0, "fog_far": 0.0})
	_check(not _env.fog_enabled, "fog_far 0 is no fog")
	lighting.queue_free()


func _run_switch() -> void:
	var lighting := _new_lighting()
	var lit := _material(true)
	var root := _model([_mesh_node("lit", lit)])
	add_child(root)
	lighting.process_model(root, {})
	var m: ShaderMaterial = (root.get_node("lit") as MeshInstance3D).mesh.surface_get_material(0)
	lighting.set_area({"fog_on": true, "fog_near": 1.0, "fog_far": 50.0, "fog_color": Color(0.1, 0.1, 0.1)})
	# modern, full: tonemapped, glow, SSAO, no SSIL; the area's fog adds no volumetric fog (fx_atmosphere.gd).
	_check(_env.tonemap_mode == Environment.TONE_MAPPER_AGX, "modern: AgX tonemapping")
	_check(_env.adjustment_contrast == 1.0, "modern: no contrast adjustment, which would take the dark to black")
	_check(AREA_LIGHTING.stored_rgb(Color(0.25, 0.5, 0.75)) == Vector3(0.25, 0.5, 0.75) and AREA_LIGHTING.stored_rgb(null) == Vector3.ZERO,
			"an area file's sun colour is taken as stored, none is black")
	_check(_env.glow_enabled and _env.ssao_enabled and not _env.ssil_enabled and not _env.volumetric_fog_enabled,
			"modern/full: glow, SSAO, no volumetric fog for the area's fog")
	_check(_near(m.get_shader_parameter("classic"), 0.0), "modern: the materials are not classic")
	_check(_near(m.get_shader_parameter("lightmap_gain"), AREA_LIGHTING.DEFAULT_LIGHTMAP_GAIN), "modern: the lightmaps are lifted a little")
	_check(lighting._fill.visible, "modern: the actor fill light is on")
	lighting.set_fx("ultra")
	_check(_env.ssil_enabled and not _env.volumetric_fog_enabled and _env.fog_enabled, "ultra: SSIL; the area's plain fog only")
	lighting.set_fx("fast")
	_check(_env.glow_enabled and not _env.ssao_enabled and not _env.ssil_enabled and not _env.volumetric_fog_enabled,
			"fast: no SSAO, SSIL or volumetric fog")
	lighting.set_fx("off")
	_check(not _env.glow_enabled and not _env.ssao_enabled, "off: no glow, no SSAO")
	lighting.cycle_fx()
	_check(lighting.fx == "low", "cycle_fx goes off -> low")
	_check(_env.glow_enabled and not _env.ssao_enabled and not _env.ssil_enabled, "low: glow, no SSAO or SSIL")
	_check(AREA_LIGHTING.LIGHT_BUDGET.low < AREA_LIGHTING.LIGHT_BUDGET.fast and AREA_LIGHTING.SHADOW_BUDGET.low == 0,
			"low: fewer lights than fast, no shadows")
	_check(lighting.surface_level() == 1, "low: surface level 1")
	lighting.cycle_fx()
	_check(lighting.fx == "fast", "cycle_fx goes low -> fast")
	lighting.set_fx("full")
	lighting.set_mode("classic")
	_check(_env.tonemap_mode == Environment.TONE_MAPPER_LINEAR, "classic: linear tonemapping")
	_check(not _env.glow_enabled and not _env.ssao_enabled and not _env.ssil_enabled and not _env.volumetric_fog_enabled
			and not _env.adjustment_enabled, "classic: no extras")
	_check(_env.fog_enabled, "classic keeps the area's fog")
	_check(_near(m.get_shader_parameter("classic"), 1.0), "classic: the materials are classic")
	_check(_near(m.get_shader_parameter("lightmap_gain"), 1.0), "classic: the lightmaps as authored")
	_check(not lighting._fill.visible, "classic: no fill light")
	lighting.toggle_mode()
	_check(lighting.mode == "modern" and _env.tonemap_mode == Environment.TONE_MAPPER_AGX
			and _near(m.get_shader_parameter("classic"), 0.0), "toggle_mode returns to modern")
	_check(lighting.text().begins_with("lighting modern/full"), "the HUD line names the mode (%s)" % lighting.text())
	root.queue_free()
	lighting.queue_free()


# The lightmap holds a room's lights: a shadowed one must not light the walls as well, or the walls
# change in steps as the shadows pass from light to light with the camera.
func _run_room_shadow_lights() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	var kids: Array = [_mesh_node("floor", _material(true))]
	for i in 12:
		kids.append(_light("l%d" % i, Vector3(float(i) * 6.0, 1.0, 0.0), true, 1, false, true))
	var room := _model(kids)
	add_child(room)
	lighting.process_model(room, {})
	lighting.set_fx("ultra")
	await get_tree().process_frame
	for at in [-1.0, 30.0]:
		_camera.global_position = Vector3(at, 1.0, 0.0)
		for i in 8:
			lighting.update(0.5)
		var shadowed := 0
		for l in _lights_of(room):
			var light := l as OmniLight3D
			_check(light.light_cull_mask == AREA_LIGHTING.LAYER_ACTORS, "a room's light never lights the rooms (%s at %.0f)" % [light.get_parent().name, at])
			if light.shadow_enabled:
				shadowed += 1
			if light.visible:
				_check(_near(light.light_energy, AREA_LIGHTING.fitted_energy(6.0, 2.0)), "a shadow does not change a lit light's energy (%.2f)" % light.light_energy)
		_check(shadowed == AREA_LIGHTING.SHADOW_BUDGET["ultra"], "ultra: %d shadowed (%d)" % [AREA_LIGHTING.SHADOW_BUDGET["ultra"], shadowed])
	_camera.global_position = Vector3.ZERO
	lighting.free()
	room.free()


# A room's non-lightmapped meshes (its fighters outside the windows) cast only when the MDL says so,
# its lightmapped walls always do (they stop a shadowed light).
func _run_room_casters() -> void:
	var lighting := _new_lighting()
	var wall := _mesh_node("wall", _material(true))
	var fighter := _mesh_node("fighter", _material(false))
	var flagged := _mesh_node("flagged", _material(false))
	var bare := _mesh_node("bare", _material(false))
	fighter.set_meta("extras", {"kotor": {"mesh": {"shadow": false}}})
	flagged.set_meta("extras", {"kotor": {"mesh": {"shadow": true}}})
	var room := _model([wall, fighter, flagged, bare])
	add_child(room)
	lighting.process_model(room, {})
	_check(wall.layers == AREA_LIGHTING.LAYER_BAKED and fighter.layers == AREA_LIGHTING.LAYER_ACTORS, "room casters: the layers as expected")
	var off: int = lighting.settle_room_casters(room)
	_check(off == 2 and lighting.stats.room_casters_off == 2, "room casters: two turned off (%d)" % off)
	_check(wall.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_ON, "room casters: a lightmapped wall casts")
	_check(fighter.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "room casters: byte 0 does not cast")
	_check(flagged.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_ON, "room casters: byte 1 casts")
	_check(bare.cast_shadow == GeometryInstance3D.SHADOW_CASTING_SETTING_OFF, "room casters: no byte does not cast")
	lighting.free()
	room.free()


func _run_budget() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	# Thirty lights in a row along +x, the nearest at the camera; every second
	# one can cast shadows.
	var kids := []
	for i in 30:
		kids.append(_light("l%d" % i, Vector3(float(i) * 2.0, 1.0, 0.0), true, 1, true, i % 2 == 0))
	var room := _model(kids)
	add_child(room)
	lighting.process_model(room, {})
	_check(lighting.stats.lights == 30, "thirty lights made")
	_camera.global_position = Vector3(-1.0, 1.0, 0.0)
	lighting.set_fx("full")
	await get_tree().process_frame
	for i in 6:
		lighting.update(0.5)
	var lit := []
	var shadowed := 0
	for l in _lights_of(room):
		if l.visible:
			lit.append(l)
		if l.shadow_enabled:
			shadowed += 1
	_check(lit.size() == AREA_LIGHTING.LIGHT_BUDGET["full"], "full: %d lights lit (%d)" % [AREA_LIGHTING.LIGHT_BUDGET["full"], lit.size()])
	_check(shadowed == AREA_LIGHTING.SHADOW_BUDGET["full"], "full: %d shadowed (%d)" % [AREA_LIGHTING.SHADOW_BUDGET["full"], shadowed])
	var nearest_lit := room.get_node("l0/ModelLight") as OmniLight3D
	var far_lit := room.get_node("l29/ModelLight") as OmniLight3D
	_check(nearest_lit.visible and not far_lit.visible, "the nearest lights are the lit ones")
	_check(nearest_lit.shadow_enabled, "the nearest shadow-capable light has the shadow")
	_check(lighting.state().active == AREA_LIGHTING.LIGHT_BUDGET["full"], "state reports the active lights")
	# Fast: no shadows, a smaller budget.
	lighting.set_fx("fast")
	for i in 6:
		lighting.update(0.5)
	var lit_fast := 0
	var shadow_fast := 0
	for l in _lights_of(room):
		if l.visible:
			lit_fast += 1
		if l.shadow_enabled:
			shadow_fast += 1
	_check(lit_fast == AREA_LIGHTING.LIGHT_BUDGET["fast"] and shadow_fast == 0, "fast: %d lights, no shadows (%d, %d)" % [AREA_LIGHTING.LIGHT_BUDGET["fast"], lit_fast, shadow_fast])
	# The camera moves: the lit ones follow, and a fading light ramps.
	_camera.global_position = Vector3(58.0, 1.0, 0.0)
	lighting.update(0.11)
	var f29 := room.get_node("l29/ModelLight") as OmniLight3D
	_check(f29.visible and f29.light_energy < f29.get_meta("lit")["energy"], "a light that starts is ramping in")
	for i in 6:
		lighting.update(0.5)
	_check(f29.visible and _near(f29.light_energy, f29.get_meta("lit")["energy"]), "and arrives at its energy")
	# Fade in 0.3 s, out 0.15 s, for every light. l0 is out now; bring f29 back and out again.
	_check(not (room.get_node("l0/ModelLight") as OmniLight3D).visible, "the lights left behind go out")
	# Classic: every light off.
	lighting.set_mode("classic")
	for i in 6:
		lighting.update(0.5)
	var any_lit := false
	for l in _lights_of(room):
		any_lit = any_lit or l.visible
	_check(not any_lit, "classic: no model light is lit")
	# Hidden parent: its lights are off.
	lighting.set_mode("modern")
	room.get_node("l29").visible = false
	for i in 6:
		lighting.update(0.5)
	_check(not f29.visible, "a light under a hidden node is off")
	room.queue_free()
	lighting.queue_free()


# A model light inside a creature moves out to ACTOR_LIGHT_GAP from
# its axis, away from it, and goes back when the creature leaves; a light above its
# head stays.
func _run_actor_gap() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	var actor := Node3D.new()
	add_child(actor)
	lighting.set_actor_source(func() -> Array: return [actor])
	var room := _model([_light("chest", Vector3(0.1, 1.4, 0.0)), _light("above", Vector3(0.2, 3.0, 0.0))])
	add_child(room)
	lighting.process_model(room, {})
	_camera.global_position = Vector3(-2.0, 1.5, 0.0)
	lighting.set_fx("full")
	await get_tree().process_frame
	for i in 6:
		lighting.update(0.5)
	var chest := room.get_node("chest/ModelLight") as OmniLight3D
	var above := room.get_node("above/ModelLight") as OmniLight3D
	var gap := Vector2(chest.global_position.x, chest.global_position.z).length()
	_check(chest.visible and _near(gap, AREA_LIGHTING.ACTOR_LIGHT_GAP), "a light in a creature's chest is %.2f m from its axis (%.3f)" % [AREA_LIGHTING.ACTOR_LIGHT_GAP, gap])
	_check(chest.global_position.x > 0.0 and _near(chest.global_position.y, 1.4), "it moves away from the axis, at its own height")
	_check(above.visible and above.position == Vector3.ZERO, "a light above the creature's head stays")
	actor.position = Vector3(10.0, 0.0, 0.0)
	lighting.update(0.5)
	_check(chest.position == Vector3.ZERO, "the light goes back when the creature leaves")
	room.queue_free()
	actor.queue_free()
	lighting.queue_free()
	await get_tree().process_frame


func _run_probes_case() -> void:
	var lighting := _new_lighting()
	await _run_probes(lighting)
	lighting.queue_free()
	await get_tree().process_frame

func _run_flash() -> void:
	var lighting := _new_lighting()
	lighting.flash(Vector3(1, 2, 3), Color(1, 0.8, 0.4), 4.0, 5.0, 0.2)
	_check(lighting.state().flashes == 1, "a flash is made")
	var lights := get_tree().get_nodes_in_group(AREA_LIGHTING.FLASH_GROUP)
	_check(lights.size() == 1 and (lights[0] as OmniLight3D).global_position.is_equal_approx(Vector3(1, 2, 3)), "at its place")
	lighting.update(0.1)
	_check(_near((lights[0] as OmniLight3D).light_energy, 2.0), "and fades linearly")
	lighting.update(0.15)
	_check(lighting.state().flashes == 0, "and expires")
	for i in 10:
		lighting.flash(Vector3.ZERO, Color.WHITE, 1.0, 3.0, 5.0)
	_check(lighting.state().flashes == AREA_LIGHTING.MAX_FLASHES, "at most MAX_FLASHES live")
	lighting.set_mode("classic")
	lighting.flash(Vector3.ZERO, Color.WHITE, 1.0, 3.0, 5.0)
	_check(lighting.state().flashes == AREA_LIGHTING.MAX_FLASHES, "classic: no new flash")
	lighting.reset_models()
	_check(lighting.state().flashes == 0, "reset_models clears flashes")
	lighting.queue_free()
	await get_tree().process_frame


func _quad_with_lightmap() -> MeshInstance3D:
	# A 1 x 1 m floor quad (two indexed triangles) whose lightmap is two texels
	# along u: red on the left, blue on the right.
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 0, 0), Vector3(1, 0, 0), Vector3(1, 0, 1), Vector3(0, 0, 1)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.UP, Vector3.UP, Vector3.UP, Vector3.UP])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(1, 1), Vector2(0, 1)])
	arrays[Mesh.ARRAY_TEX_UV2] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(1, 1), Vector2(0, 1)])
	arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2, 0, 2, 3])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var m := _material(true)
	var image := Image.create(2, 1, false, Image.FORMAT_RGBA8)
	image.set_pixel(0, 0, Color(1, 0, 0, 1))
	image.set_pixel(1, 0, Color(0, 0, 1, 1))
	m.ao_texture = ImageTexture.create_from_image(image)
	mesh.surface_set_material(0, m)
	var mi := MeshInstance3D.new()
	mi.name = "Floor"
	mi.mesh = mesh
	return mi


func _run_probes(lighting: Node3D) -> void:
	const PROBES := preload("res://scripts/lightmap_probes.gd")
	const LAYER := 1 << 19
	lighting.set_area({"ambient": Color(0.3, 0.3, 0.3)})
	var room := Node3D.new()
	var floor_mi := _quad_with_lightmap()
	room.add_child(floor_mi)
	add_child(room)
	lighting.process_model(room, {})
	var body := StaticBody3D.new()
	body.collision_layer = LAYER
	body.collision_mask = 0
	var shape := floor_mi.mesh.create_trimesh_shape()
	shape.backface_collision = true
	var collider := CollisionShape3D.new()
	collider.shape = shape
	collider.set_meta("mesh_instance", floor_mi)
	body.add_child(collider)
	room.add_child(body)
	var left := Node3D.new()
	left.position = Vector3(0.25, 0.0, 0.5)
	var right := Node3D.new()
	right.position = Vector3(0.75, 0.0, 0.5)
	var off := Node3D.new()
	off.position = Vector3(5.0, 0.0, 5.0)
	for a in [left, right, off]:
		add_child(a)
	_camera.global_position = Vector3(0.5, 3.0, 3.0)
	var probes: Node3D = PROBES.new()
	lighting.attach_probes(probes)
	probes.setup(func(): return [left, right, off], _camera, lighting, LAYER)
	await get_tree().physics_frame
	await get_tree().physics_frame
	lighting.learn_mesh(floor_mi.mesh)
	lighting.update(0.3)
	_check(probes.stats.probes == 3, "a probe for each actor (%d)" % probes.stats.probes)
	_check(probes.stats.late_reads == 0, "a mesh learnt while loading is not read again in play")
	lighting.forget_meshes()
	_check(probes.floor_light(Vector3(0.25, 0.0, 0.5)) != null and probes.stats.late_reads == 1, "a mesh nobody told of is read when it is needed (%d)" % probes.stats.late_reads)
	probes.floor_light(Vector3(0.75, 0.0, 0.5))
	_check(probes.stats.late_reads == 1, "and only once")
	lighting.learn_mesh(QuadMesh.new())
	var pl := left.get_node("AmbientProbe") as ReflectionProbe
	var pr := right.get_node("AmbientProbe") as ReflectionProbe
	var po := off.get_node("AmbientProbe") as ReflectionProbe
	_check(pl.ambient_mode == ReflectionProbe.AMBIENT_COLOR and pl.cull_mask == 0 and _near(pl.intensity, 1.0), "the probe only carries an ambient colour, at full strength (Godot 4.8 scales it by the intensity)")
	# Expected: the floor ray (FLOOR_SHARE of the mean) finds the texel, the
	# other rays find nothing and count as the area's ambient; the mean is scaled by the gain
	# (lightmap_gain x SURFACE_ALBEDO), mixed with the area's ambient at AREA_MIX, in linear
	# light, encoded to sRGB for the probe and never below floor_of (area).
	var area := 0.3
	var area_lin := _lin1(area)
	var gain: float = lighting.lightmap_gain * PROBES.SURFACE_ALBEDO
	var mix: float = PROBES.AREA_MIX
	var share: float = PROBES.FLOOR_SHARE
	var lit: float = maxf(_srgb1((share * 1.0 * gain + (1.0 - share) * area_lin) * (1.0 - mix) + area_lin * mix), PROBES.floor_of(area))
	var unlit: float = maxf(_srgb1(((1.0 - share) * area_lin) * (1.0 - mix) + area_lin * mix), PROBES.floor_of(area))
	_check(_near(pl.ambient_color.r, lit) and _near(pl.ambient_color.b, unlit) and _near(pl.ambient_color.g, unlit),
			"the left texel (red) gives a red ambient (%s)" % pl.ambient_color)
	_check(_near(pr.ambient_color.b, lit) and _near(pr.ambient_color.r, unlit),
			"the right texel (blue) gives a blue ambient (%s)" % pr.ambient_color)
	_check(lit > unlit, "the lit channel is above the floor (%f > %f)" % [lit, unlit])
	_check(_same(po.ambient_color, Color(0.3, 0.3, 0.3)), "no lightmap around: the area's ambient (%s)" % po.ambient_color)
	_check_probe_combine(PROBES)
	_check_probe_directional(PROBES)
	_check(probes.stats.misses >= 1, "a miss is counted")
	_check(lighting.under_roof(left.position + Vector3.DOWN * 3.0), "a room's surface overhead is a roof")
	_check(not lighting.under_roof(left.position) and not lighting.under_roof(off.position), "on it, and beside it, is open sky")
	await _check_sun_stops_at_a_roof(lighting, left)
	# Off: the probes are freed (a classic switch, or --lighting-probes=0).
	lighting.set_mode("classic")
	await get_tree().process_frame
	_check(not is_instance_valid(pl) or pl.is_queued_for_deletion(), "classic: the probes are released")
	lighting.set_mode("modern")
	for a in [left, right, off]:
		a.queue_free()
	room.queue_free()


# The actors' shadow falls from the sun of an area under open sky, and from the lamps under a roof.
func _check_sun_stops_at_a_roof(lighting: Node, actor: Node3D) -> void:
	var sun := _light_scene_for_shadow(Vector3(0.0, 400.0, 300.0), 5000.0)
	lighting.set_fx("full")
	lighting.set_actor_source(func(): return [actor])
	var place := actor.position
	for i in 3:
		lighting.update(0.3)
	_check(lighting._shadow_lamp == sun.get_child(0), "under open sky the shadow falls from the sun")
	actor.position = place + Vector3.DOWN * 3.0
	await get_tree().physics_frame
	lighting._shadows._focus_id = actor.get_instance_id()
	for i in 3:
		lighting.update(0.3)
	_check(lighting._shadows.focus() == actor.position and lighting._shadow_lamp == null and lighting._shadow_lamps is Array,
			"under a roof it does not")
	actor.position = place
	sun.free()


func _light_scene_for_shadow(at: Vector3, reach: float) -> Node3D:
	var node := Node3D.new()
	var light := OmniLight3D.new()
	light.omni_range = reach
	light.set_meta("lit", {"energy": 1.0, "scale": 1.0, "color": Color.WHITE, "range": reach, "multiplier": 1.0,
			"fit": false, "priority": 1, "dynamic_type": 2, "shadow": true, "fading": false})
	light.add_to_group(AREA_LIGHTING.GROUP)
	node.add_child(light)
	add_child(node)
	node.global_position = at
	return node


# The pure ambient maths of the probes.
func _check_probe_combine(PROBES: GDScript) -> void:
	var area := Color(0.3, 0.3, 0.3)
	var a_lin := _lin1(0.3)
	var mix: float = PROBES.AREA_MIX
	# Every ray finds 0.8: the mean times the gain, mixed with the area's ambient in linear light,
	# encoded to sRGB.
	var c: Color = PROBES.combine([Color(0.8, 0.8, 0.8), Color(0.8, 0.8, 0.8)], [0.5, 0.5], area, 1.0)
	_check(_near(c.r, _srgb1(0.8 * (1.0 - mix) + a_lin * mix)), "combine: the mean, mixed with the area's (%s)" % c)
	# The gain scales the lightmap colours, not the area's.
	c = PROBES.combine([Color(0.4, 0.4, 0.4)], [1.0], area, 2.0)
	_check(_near(c.r, _srgb1(0.8 * (1.0 - mix) + a_lin * mix)), "combine: the gain scales the lightmap's colours (%s)" % c)
	# A ray that found nothing counts as the area's ambient.
	c = PROBES.combine([null, null], [0.5, 0.5], Color(0.4, 0.4, 0.4), 2.0)
	_check(_same(c, Color(0.4, 0.4, 0.4)), "combine: no hits is the area's ambient (%s)" % c)
	c = PROBES.combine([Color(1, 1, 1), null], [0.25, 0.75], area, 1.0)
	_check(_near(c.r, _srgb1((0.25 * 1.0 + 0.75 * a_lin) * (1.0 - mix) + a_lin * mix)), "combine: a miss weighs as the area's (%s)" % c)
	# A lightmap value is linear light and Godot decodes the probe's colour from sRGB, so
	# what reaches the actor is the lightmap's light, not that value decoded again (a hangar interior).
	c = PROBES.combine([Color(0.5, 0.5, 0.5)], [1.0], area, 1.0)
	_check(_near(c.srgb_to_linear().r, 0.5 * (1.0 - mix) + a_lin * mix), "combine: the probe decodes to the lightmap's light (%s -> %f)" % [c, c.srgb_to_linear().r])
	# Shares are relative: they need not sum to one.
	var a: Color = PROBES.combine([Color(0.9, 0.5, 0.1), Color(0.5, 0.5, 0.5)], [1.0, 3.0], area, 1.0)
	var b: Color = PROBES.combine([Color(0.9, 0.5, 0.1), Color(0.5, 0.5, 0.5)], [0.25, 0.75], area, 1.0)
	_check(_same(a, b), "combine: shares are relative")
	# The floor: a black room is not a black creature, and the lightmap only adds to the area's ambient.
	c = PROBES.combine([Color(0, 0, 0)], [1.0], area, 1.0)
	_check(_near(c.r, PROBES.floor_of(0.3)) and c.r >= 0.3, "combine: a black lightmap gives the floor, not below the area's (%s)" % c)
	_check(_near(PROBES.floor_of(0.0), PROBES.ABSOLUTE_FLOOR), "floor_of: never below the absolute floor")
	c = PROBES.combine([], [], area, 1.0)
	_check(_same(c, area), "combine: nothing at all is the area's ambient")
	# The rays: shares sum to one, directions are unit vectors, one down, one up, the walls round.
	var rays: Array = PROBES.rays()
	var total := 0.0
	var unit := true
	var downs := 0
	var ups := 0
	for ray in rays:
		total += ray[1]
		unit = unit and _near((ray[0] as Vector3).length(), 1.0)
		downs += int((ray[0] as Vector3).y < -0.9)
		ups += int((ray[0] as Vector3).y > 0.9)
	_check(rays.size() == 2 + PROBES.WALL_RAYS and _near(total, 1.0) and unit and downs == 1 and ups == 1,
			"rays: %d rays, shares sum %f" % [rays.size(), total])
	# The rays cross a hangar (`tar_m08aa`: walls 10 to 40 m away, the roof 11 m up).
	var reach_ok := true
	for ray in rays:
		var d := ray[0] as Vector3
		if absf(d.y) < 0.5:
			reach_ok = reach_ok and float(ray[2]) >= 40.0
		elif d.y > 0.9:
			reach_ok = reach_ok and float(ray[2]) >= 20.0
	_check(reach_ok, "rays: the walls' and the ceiling's reach a large room's far side")


# The fitted falloff of the lamps that light the actors.
func _run_lamp_fit() -> void:
	var A := AREA_LIGHTING
	_check(_near(A.research_attenuation(5.0, 10.0), 0.4706) and _near(A.research_attenuation(10.0, 10.0), 0.1818), "research attenuation: 0.4706 at R/2, 0.1818 at R")
	_check(_near(A.research_attenuation(0.0, 3.0), 1.0) and _near(A.research_attenuation(0.05, 0.0), 1.0 / (1.0 + 9.0 * 0.0025 / 0.02)), "research attenuation: 1 at the lamp; a radius under 0.1 counts as 0.1")
	var worst := 0.0
	for radius in [0.1, 0.5, 1.0, 3.0, 6.0, 10.0, 20.0, 45.0]:
		var e: float = A.fitted_energy(radius, 1.0)
		_check(e > 0.0 and e < 3.0, "fitted energy for R=%.1f is sane (%.3f)" % [radius, e])
		_check(_near(A.godot_attenuation(radius * 0.5, radius, e, A.ACTOR_LAMP_DECAY), A.research_attenuation(radius * 0.5, radius)), "the fit meets the research at R/2 (R=%.1f)" % radius)
		var sq := 0.0
		var n := 0
		for i in 81:
			var x := 0.05 + 0.01 * i
			var err: float = A.godot_attenuation(x * radius, radius, e, A.ACTOR_LAMP_DECAY) - A.research_attenuation(x * radius, radius)
			sq += err * err
			n += 1
		worst = maxf(worst, sqrt(sq / n))
	_check(worst < 0.09, "fit RMS error over 0.05 R .. 0.85 R stays under 0.09 for every radius (%.3f)" % worst)
	print("lamp fit: decay %.2f, worst RMS %.3f; R=10: E=%.3f, 1 m %.2f (research %.2f), 5 m %.2f (%.2f), 7.5 m %.2f (%.2f), 10 m %.2f (%.2f)" % [
		A.ACTOR_LAMP_DECAY, worst, A.fitted_energy(10.0, 1.0),
		A.godot_attenuation(1.0, 10.0, A.fitted_energy(10.0, 1.0), A.ACTOR_LAMP_DECAY), A.research_attenuation(1.0, 10.0),
		A.godot_attenuation(5.0, 10.0, A.fitted_energy(10.0, 1.0), A.ACTOR_LAMP_DECAY), A.research_attenuation(5.0, 10.0),
		A.godot_attenuation(7.5, 10.0, A.fitted_energy(10.0, 1.0), A.ACTOR_LAMP_DECAY), A.research_attenuation(7.5, 10.0),
		A.godot_attenuation(10.0, 10.0, A.fitted_energy(10.0, 1.0), A.ACTOR_LAMP_DECAY), A.research_attenuation(10.0, 10.0)])
	_check(_near(A.fitted_energy(6.0, 2.0), 2.0 * A.fitted_energy(6.0, 1.0)), "energy scales with the multiplier")
	_check(_near(A.fitted_energy(10.0, 50.0), A.fitted_energy(10.0, A.ACTOR_LAMP_MAX_MULTIPLIER)) and _near(A.fitted_energy(10.0, 3.0), 3.0 * A.fitted_energy(10.0, 1.0)), "a huge content multiplier stops at the cap; 3 is not cut")
	_check(A.lamp_priority(null) == 5 and A.lamp_priority(4294967289) == 5 and A.lamp_priority(0) == 5 and A.lamp_priority(2) == 2 and A.lamp_priority(2.0) == 2, "priority: missing or outside 1..5 is the default")
	var white := Color(1, 1, 1)
	var high := A.lamp_key(white, 4, 1, 0.9, 5)
	var low := A.lamp_key(white, 2, 1, 0.1, 1)
	_check(A.lamp_before(high, low) and not A.lamp_before(low, high), "ranking: the higher priority wins over a nearer lamp")
	_check(A.lamp_before(A.lamp_key(white, 3, 1, 0.9, 5), A.lamp_key(white, 3, 2, 0.1, 1)) and A.lamp_before(A.lamp_key(white, 3, 2, 0.9, 5), A.lamp_key(white, 3, 0, 0.1, 1)), "ranking: same priority, affectdynamic 1 before 2 before 0")
	_check(A.lamp_before(A.lamp_key(white, 3, 1, 0.1, 9), A.lamp_key(white, 3, 1, 0.2, 1)) and A.lamp_before(A.lamp_key(white, 3, 1, 0.1, 1), A.lamp_key(white, 3, 1, 0.1, 2)) and not A.lamp_before(A.lamp_key(white, 3, 1, 0.1, 2), A.lamp_key(white, 3, 1, 0.1, 1)), "ranking: then distance / radius, then identity")
	_check(A.lamp_before(A.lamp_key(Color(0.1, 0, 0), 1, 0, 0.9, 9), A.lamp_key(Color(0, 0, 0), 5, 1, 0.1, 1)), "ranking: a black lamp comes after any non-black one")
	_check(_near(A.brightness_gamma(0), 2.0) and _near(A.brightness_gamma(100), 0.23) and absf(A.brightness_gamma(57) - 0.9911) < 0.0001, "brightness: the original's gamma at 0, 57, 100")
	_check(A.brightness_curve(A.BRIGHTNESS_DEFAULT) == null and _near(A.brightness_exponent(A.BRIGHTNESS_DEFAULT), 1.0), "brightness: the default is the identity (no curve)")
	var dark := A.brightness_curve(20)
	var bright := A.brightness_curve(90)
	_check(dark != null and bright != null and dark.get_image().get_pixel(128, 0).r < 128.0 / 255.0 and bright.get_image().get_pixel(128, 0).r > 128.0 / 255.0 and dark.get_image().get_pixel(255, 0).r == 1.0 and dark.get_image().get_pixel(0, 0).r == 0.0, "brightness: below the default darkens, above brightens, ends fixed")
	# Which lights get the fit, and what an ambient-only lamp becomes.
	var lighting := _new_lighting()
	var prop := _model([_mesh_node("m", _material(false)), _light("p", Vector3.ZERO, true, 1, true, false, false, false, 2.0)])
	var room := _model([
		_mesh_node("floor", _material(true)),
		_light("dyn", Vector3(0, 2, 0), true, 1, true, false, false, false, 2.0),
		_light("amb", Vector3(3, 2, 0), true, 1, true, false, true, false, 2.0),
		_light("amb_old", Vector3(3, 2, 0), false, 1, true, false, true),
	])
	add_child(prop)
	add_child(room)
	lighting.process_model(prop, {})
	var out: Dictionary = lighting.process_model(room, {})
	var p: OmniLight3D = prop.get_node("p/ModelLight")
	_check(_near(p.omni_attenuation, 1.4) and _near(float(p.get_meta("lit")["energy"]), 2.0) and not p.get_meta("lit")["fit"], "a light with no lightmap keeps the old curve")
	var d: OmniLight3D = room.get_node("dyn/ModelLight")
	_check(_near(d.omni_attenuation, A.ACTOR_LAMP_DECAY) and d.get_meta("lit")["fit"] and _near(float(d.get_meta("lit")["energy"]), A.fitted_energy(6.0, 2.0)), "a lightmapped room's lamp is fitted")
	_check(out.lights == 1 and room.get_node_or_null("amb/ModelLight") == null and room.get_node_or_null("amb/AmbientLamp") != null, "a lightmapped room's ambient-only lamp is no Godot light")
	_check(lighting.stats.ambient_lamps == 1, "ambient lamps are counted (the one without values is not)")
	var c: Color = lighting.ambient_lamp_colour(Vector3(3, 2, 3))
	var k := 2.0 * A.research_attenuation(3.0, 6.0) * A.AMBIENT_LAMP_GAIN
	_check(_same(c, Color(1.0 * k, 0.5 * k, 0.25 * k)), "ambient lamp colour = colour x multiplier x attenuation (%.3f %.3f %.3f)" % [c.r, c.g, c.b])
	_check(_same(lighting.ambient_lamp_colour(Vector3(3, 2, 7)), Color(0, 0, 0)), "none beyond the radius")
	lighting.set_mode("classic")
	_check(_same(lighting.ambient_lamp_colour(Vector3(3, 2, 3)), Color(0, 0, 0)), "none in classic")
	# A keyed radius changes the fitted energy.
	lighting.set_mode("modern")
	lighting.set_light_track(d, null, 12.0, null)
	_check(_near(float(lighting._light_state(d.get_instance_id())["base"]), A.fitted_energy(12.0, 2.0)), "a keyed radius refits the energy")
	prop.queue_free()
	room.queue_free()
	lighting.queue_free()


# The actors' lamps are chosen by priority, then distance / radius from the nearest actor;
# the rooms' lights keep the camera's order.
func _run_lamp_choice() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	var actor := Node3D.new()
	actor.position = Vector3(20.0, 0.0, 0.0)
	add_child(actor)
	lighting.set_actor_source(func() -> Array: return [actor])
	var kids: Array = [_mesh_node("floor", _material(true))]
	for i in 6:
		kids.append(_light("near_cam%d" % i, Vector3(float(i), 1.0, 0.0)))
	for i in 6:
		kids.append(_light("near_actor%d" % i, Vector3(16.0 + float(i) * 1.5, 1.0, 0.0)))
	kids.append(_light("important", Vector3(15.0, 1.0, 0.0), true, 1, true, false, false, false, 2.0, 4))
	kids.append(_light("far", Vector3(40.0, 1.0, 0.0)))
	var room := _model(kids)
	add_child(room)
	lighting.process_model(room, {})
	_camera.global_position = Vector3(-1.0, 1.0, 0.0)
	lighting.set_fx("low")
	await get_tree().process_frame
	for i in 6:
		lighting.update(0.5)
	var lit := []
	for l in _lights_of(room):
		if l.visible:
			lit.append(String(l.get_parent().name))
	lit.sort()
	_check(lit.size() == AREA_LIGHTING.LIGHT_BUDGET["low"], "low budget: %d lamps lit (%d)" % [AREA_LIGHTING.LIGHT_BUDGET["low"], lit.size()])
	_check(lit.has("important"), "the better priority is chosen though it is farther from the actor (%s)" % str(lit))
	_check(lit.has("near_actor2") and lit.has("near_actor3") and lit.has("near_actor4") and not lit.any(func(n): return n.begins_with("near_cam") or n == "far"), "the rest are the ones nearest the actor, not the camera (%s)" % str(lit))
	room.queue_free()
	actor.queue_free()
	lighting.queue_free()
	await get_tree().process_frame


# The directional room light: the ambient cube, its changes, the fill's share and
# the per-actor material swap (scripts/lightmap_probes.gd, shaders/actor_ambient.gdshaderinc).
func _check_probe_directional(PROBES: GDScript) -> void:
	var area := Color(0.3, 0.3, 0.3)
	var dirs: Array = []
	var shares: Array = []
	for ray in PROBES.rays():
		dirs.append(ray[0])
		shares.append(ray[1])
	# A bright wall to +X only (the first wall ray points +X), dark lightmap everywhere else.
	var colours: Array = []
	for i in dirs.size():
		colours.append(Color(1, 1, 1) if (dirs[i] as Vector3).dot(Vector3.RIGHT) > 0.95 else Color(0.05, 0.05, 0.05))
	var faces: Array = PROBES.faces_of(colours, shares, dirs, area, 1.0)
	_check(faces.size() == 6, "cube: six faces")
	_check((faces[0] as Color).r > (faces[1] as Color).r, "cube: the +X face is lit by the +X wall (%s, %s)" % [faces[0], faces[1]])
	var mixed: Color = PROBES.mixed_of(colours, shares, area, 1.0)
	var probe: Color = PROBES.combine(colours, shares, area, 1.0)
	var deltas: Array = PROBES.face_deltas(faces, mixed, probe)
	_check((deltas[0] as Color).r > 0.0 and (deltas[1] as Color).r <= 0.0, "cube: +X brighter than the mean, -X not (%s, %s)" % [deltas[0], deltas[1]])
	var p_lin := probe.srgb_to_linear().r
	for i in 6:
		var r := (p_lin + (deltas[i] as Color).r) / p_lin
		_check(r >= PROBES.RATIO_MIN - 1e-4 and r <= PROBES.RATIO_MAX + 1e-4, "cube: face %d within the ratio bounds (%f)" % [i, r])
	# Even light: no change by direction.
	var even: Array = []
	for i in dirs.size():
		even.append(Color(0.5, 0.5, 0.5))
	var flat: Array = PROBES.face_deltas(PROBES.faces_of(even, shares, dirs, area, 1.0), PROBES.mixed_of(even, shares, area, 1.0), PROBES.combine(even, shares, area, 1.0))
	var biggest := 0.0
	for d in flat:
		biggest = maxf(biggest, absf((d as Color).r))
	_check(biggest < 1e-4, "cube: even light gives no change (%f)" % biggest)
	# The fill's share.
	_check(_near(PROBES.fill_share(0.0, 0.5, PROBES.FILL_SAMPLES - 1), 1.0), "fill: all of it before enough samples")
	_check(_near(PROBES.fill_share(0.5, 0.5, 100), 1.0), "fill: all of it at the area's mean")
	_check(_near(PROBES.fill_share(0.0, 0.5, 100), PROBES.FILL_MIN), "fill: the least in the dark")
	var mid: float = PROBES.fill_share(0.5 * PROBES.FILL_REL * 0.5, 0.5, 100)
	_check(mid > PROBES.FILL_MIN and mid < 1.0, "fill: in between, in proportion (%f)" % mid)
	# The fill from the room's direction: the brightest face gets the moved part of the fill in full,
	# a black face ROOM_FILL_BASE of it, even light the same on every face.
	var fill_rgb := Color(0.5, 0.5, 0.5)
	var lit_faces := [Color(1, 1, 1), Color(0, 0, 0), Color(0.5, 0.5, 0.5), Color(0.5, 0.5, 0.5), Color(0.5, 0.5, 0.5), Color(0.5, 0.5, 0.5)]
	var room: Array = PROBES.room_fill(lit_faces, fill_rgb, 1.0)
	_check(_near((room[0] as Color).r, 0.5 * (1.0 - PROBES.FILL_KEEP)), "room fill: the brightest face gets the moved part (%s)" % room[0])
	_check(_near((room[1] as Color).r, 0.5 * (1.0 - PROBES.FILL_KEEP) * PROBES.ROOM_FILL_BASE), "room fill: a black face gets the base (%s)" % room[1])
	var half: Array = PROBES.room_fill(lit_faces, fill_rgb, 0.5)
	_check(_near((half[0] as Color).r, (room[0] as Color).r * 0.5), "room fill: follows the fill's share")
	var even_room: Array = PROBES.room_fill([Color(0.4, 0.4, 0.4), Color(0.4, 0.4, 0.4), Color(0.4, 0.4, 0.4), Color(0.4, 0.4, 0.4), Color(0.4, 0.4, 0.4), Color(0.4, 0.4, 0.4)], fill_rgb, 1.0)
	_check(_near((even_room[2] as Color).r, (even_room[5] as Color).r), "room fill: even light, every face the same")
	# The swap: a plain lit material gets the AMBIENT_DIR twin per instance; an additive one and
	# the shared template are left alone; unlight takes it back.
	var lit := StandardMaterial3D.new()
	var glow := StandardMaterial3D.new()
	glow.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	glow.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	glow.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	var mesh := ArrayMesh.new()
	var box := BoxMesh.new()
	for m in [lit, glow]:
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, box.get_mesh_arrays())
		mesh.surface_set_material(mesh.get_surface_count() - 1, m)
	var mi := MeshInstance3D.new()
	mi.mesh = mesh
	var holder := Node3D.new()
	holder.add_child(mi)
	var swapped: int = PROBES.light_meshes(PROBES.meshes_of(holder))
	var shown := mi.get_surface_override_material(0)
	_check(swapped == 1 and shown is ShaderMaterial and "#define AMBIENT_DIR\n" in (shown as ShaderMaterial).shader.code, "swap: the lit surface takes AMBIENT_DIR")
	_check(mi.get_surface_override_material(1) == null, "swap: the additive surface is left")
	_check(mesh.surface_get_material(0) == lit, "swap: the shared mesh keeps its material")
	PROBES.unlight_meshes([mi])
	_check(mi.get_surface_override_material(0) == null, "swap: unlight takes it back")
	holder.free()

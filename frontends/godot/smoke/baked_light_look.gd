# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) of a lightmapped surface's brightness
# (shaders/lightmap_sample.gdshaderinc `baked_light`, scripts/area_lighting.gd `set_tone`). Synthetic only: a quad with
# one grey as its texture and one as its lightmap, drawn with both shaders that draw lightmaps.
#   classic   texture and lightmap are multiplied as stored values, like the original: 0.2 x 0.2 shows as 0.04;
#   sun       the sun colours of an area file add to the lightmap before the product, the diffuse one by the normal;
#   modern    the tone curve keeps the dark: a dark surface is not darker than the classic picture of it, and a light
#             one is not much lighter.
# Prints BAKED_LIGHT_LOOK_OK.
#   godot --path frontends/godot --resolution 96x96 res://smoke/baked_light_look.tscn
extends Node

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const SIZE := 32
# Texture and lightmap greys, stored values 0..255.
const PAIRS := [[51, 51], [64, 38], [128, 26], [153, 77], [128, 128], [204, 179], [230, 255]]

var _failures := 0
var _view: SubViewport
var _quad: MeshInstance3D
var _env: Environment


func _check(ok: bool, what: String) -> void:
	print("baked_light_look: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("baked_light_look FAIL: %s" % what)


func _ready() -> void:
	get_window().size = Vector2i(96, 96)
	_view = SubViewport.new()
	_view.size = Vector2i(SIZE, SIZE)
	_view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_view.own_world_3d = true
	add_child(_view)
	_env = Environment.new()
	_env.background_mode = Environment.BG_COLOR
	_env.background_color = Color(0, 0, 0)
	_env.ambient_light_source = Environment.AMBIENT_SOURCE_DISABLED
	var world := WorldEnvironment.new()
	world.environment = _env
	_view.add_child(world)
	var cam := Camera3D.new()
	cam.projection = Camera3D.PROJECTION_ORTHOGONAL
	cam.size = 1.0
	cam.position = Vector3(0, 0, 2)
	_view.add_child(cam)
	_quad = MeshInstance3D.new()
	_quad.mesh = _quad_mesh()
	_view.add_child(_quad)
	_run.call_deferred()


# A quad that fills the view, with both UV sets.
func _quad_mesh() -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(-1, -1, 0), Vector3(-1, 1, 0), Vector3(1, 1, 0), Vector3(1, -1, 0)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.BACK, Vector3.BACK, Vector3.BACK, Vector3.BACK])
	var uv := PackedVector2Array([Vector2(0, 1), Vector2(0, 0), Vector2(1, 0), Vector2(1, 1)])
	arrays[Mesh.ARRAY_TEX_UV] = uv
	arrays[Mesh.ARRAY_TEX_UV2] = uv
	arrays[Mesh.ARRAY_INDEX] = PackedInt32Array([0, 1, 2, 0, 2, 3])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


func _grey(v: int) -> ImageTexture:
	var img := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	img.fill(Color8(v, v, v))
	return ImageTexture.create_from_image(img)


func _materials() -> Dictionary:
	var room := ShaderMaterial.new()
	room.shader = load("res://shaders/room_lightmap.gdshader")
	var shader := Shader.new()
	shader.code = "#define HAS_LIGHTMAP\n" + (load("res://shaders/surface.gdshader") as Shader).code
	var surface := ShaderMaterial.new()
	surface.shader = shader
	return {"room": room, "surface": surface}


# An area's sun on a surface that faces it, one that is turned away, and none.
func _run_sun(made: Dictionary) -> void:
	AREA_LIGHTING.set_tone(_env, false)
	RenderingServer.global_shader_parameter_set(&"cot_sun_ambient", Vector3.ONE * 0.1)
	RenderingServer.global_shader_parameter_set(&"cot_sun_diffuse", Vector3.ONE * 0.2)
	for kind: String in made:
		var m: ShaderMaterial = made[kind]
		_quad.material_override = m
		m.set_shader_parameter("classic", 1.0)
		m.set_shader_parameter("lightmap_gain", 1.0)
		m.set_shader_parameter("albedo_tex", _grey(128))
		m.set_shader_parameter("lightmap_tex", _grey(51))
		RenderingServer.global_shader_parameter_set(&"cot_sun_dir", Vector3.BACK)
		var facing := await _grab()
		RenderingServer.global_shader_parameter_set(&"cot_sun_dir", Vector3.FORWARD)
		var away := await _grab()
		print("baked_light_look: %s sun facing=%.1f away=%.1f" % [kind, facing, away])
		_check(absf(facing - 128.0 * 0.5) <= 1.5, "%s_faces_the_sun" % kind)
		_check(absf(away - 128.0 * 0.3) <= 1.5, "%s_turned_from_the_sun" % kind)
	RenderingServer.global_shader_parameter_set(&"cot_sun_ambient", Vector3.ZERO)
	RenderingServer.global_shader_parameter_set(&"cot_sun_diffuse", Vector3.ZERO)


# The brightness (0..255) of the middle of the view.
func _grab() -> float:
	for i in 3:
		await RenderingServer.frame_post_draw
	var img := _view.get_texture().get_image()
	var sum := 0.0
	for y in range(12, 20):
		for x in range(12, 20):
			sum += img.get_pixel(x, y).g
	return sum / 64.0 * 255.0


func _run() -> void:
	var made := _materials()
	for kind: String in made:
		var m: ShaderMaterial = made[kind]
		_quad.material_override = m
		for pair: Array in PAIRS:
			m.set_shader_parameter("albedo_tex", _grey(pair[0]))
			m.set_shader_parameter("lightmap_tex", _grey(pair[1]))
			var stored := float(pair[0]) * float(pair[1]) / 255.0
			AREA_LIGHTING.set_tone(_env, false)
			m.set_shader_parameter("classic", 1.0)
			m.set_shader_parameter("lightmap_gain", 1.0)
			var classic := await _grab()
			AREA_LIGHTING.set_tone(_env, true)
			m.set_shader_parameter("classic", 0.0)
			m.set_shader_parameter("lightmap_gain", AREA_LIGHTING.DEFAULT_LIGHTMAP_GAIN)
			var modern := await _grab()
			print("baked_light_look: %s %d x %d stored=%.1f classic=%.1f modern=%.1f" % [kind, pair[0], pair[1], stored, classic, modern])
			_check(absf(classic - stored) <= 1.5, "%s_%dx%d_classic_is_the_stored_product" % [kind, pair[0], pair[1]])
			# The curve rolls off the brightest light, so only darker pairs have a floor.
			var floor_at := stored - 1.5 if stored < 150.0 else stored * 0.8
			_check(modern >= floor_at and modern <= stored * 1.25 + 4.0, "%s_%dx%d_modern_keeps_the_dark" % [kind, pair[0], pair[1]])
	await _run_sun(made)
	if _failures == 0:
		print("BAKED_LIGHT_LOOK_OK")
	get_tree().quit(0 if _failures == 0 else 1)

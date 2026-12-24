# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) of the directional room light on actors
# (shaders/actor_ambient.gdshaderinc, scripts/lightmap_probes.gd). Synthetic only: a
# grey sphere in an opaque view, lit by an ambient colour, a directional light and an omni light,
# drawn once with the importer's plain StandardMaterial3D and once with the material
# scripts/mesh_fx.gd makes of it (model_fx.gdshader with AMBIENT_DIR, which has its own light()):
#   same        at the defaults the two are the same picture (the light() stands in for Godot's own);
#   fill        amb_fill 0 takes the directional light away and keeps the omni light;
#   cube        a positive change on +X lights the sphere's +X side and leaves -X; a negative change
#               on -X darkens that side (signed emission);
#   probe       an actor's probe (lightmap_probes.gd make_probe) with no other ambient light is the same
#               picture as that ambient colour (Godot 4.8 scales it by the probe's intensity).
# Prints ACTOR_AMBIENT_LOOK_OK.
#   godot --path frontends/godot --resolution 96x96 res://smoke/actor_ambient_look.tscn
extends Node

const MESH_FX := preload("res://scripts/mesh_fx.gd")
const LIGHTMAP_PROBES := preload("res://scripts/lightmap_probes.gd")
const SIZE := 96

var _failures := 0
var _view: SubViewport
var _sphere: MeshInstance3D
var _dir: DirectionalLight3D
var _omni: OmniLight3D


func _check(ok: bool, what: String) -> void:
	print("actor_ambient_look: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("actor_ambient_look FAIL: %s" % what)


func _ready() -> void:
	get_window().size = Vector2i(SIZE, SIZE)
	_view = SubViewport.new()
	_view.size = Vector2i(SIZE, SIZE)
	_view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_view.own_world_3d = true
	add_child(_view)
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0, 0, 0)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.25, 0.25, 0.25)
	env.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	var world := WorldEnvironment.new()
	world.environment = env
	_view.add_child(world)
	var cam := Camera3D.new()
	cam.projection = Camera3D.PROJECTION_ORTHOGONAL
	cam.size = 2.2
	cam.position = Vector3(0, 0, 3)
	_view.add_child(cam)
	_dir = DirectionalLight3D.new()
	_dir.rotation_degrees = Vector3(-30, 50, 0)
	_dir.light_energy = 1.2
	_view.add_child(_dir)
	_omni = OmniLight3D.new()
	_omni.position = Vector3(-1.2, -0.6, 1.4)
	_omni.omni_range = 4.0
	_omni.light_energy = 1.5
	_omni.light_color = Color(0.4, 0.6, 1.0)
	_view.add_child(_omni)
	_sphere = MeshInstance3D.new()
	var mesh := SphereMesh.new()
	mesh.radial_segments = 64
	mesh.rings = 32
	mesh.radius = 1.0
	mesh.height = 2.0
	_sphere.mesh = mesh
	_view.add_child(_sphere)
	_run.call_deferred()


func _grab() -> Image:
	for i in 4:
		await RenderingServer.frame_post_draw
	return _view.get_texture().get_image()


func _run() -> void:
	var std := StandardMaterial3D.new()
	std.albedo_color = Color(0.6, 0.6, 0.6)
	std.roughness = 1.0
	_sphere.material_override = std
	var a := await _grab()
	var made: Variant = MESH_FX._from_standard(std)
	_check(made is ShaderMaterial and "#define AMBIENT_DIR" in (made as ShaderMaterial).shader.code, "lit_material_takes_ambient_dir")
	_sphere.material_override = made
	var b := await _grab()
	var worst := 0.0
	var sum := 0.0
	var n := 0
	for y in range(0, SIZE, 2):
		for x in range(0, SIZE, 2):
			var d := _diff(a.get_pixel(x, y), b.get_pixel(x, y))
			worst = maxf(worst, d)
			sum += d
			n += 1
	print("actor_ambient_look: same worst=%.4f mean=%.5f" % [worst, sum / n])
	_check(worst <= 3.0 / 255.0, "defaults_draw_as_godot")
	# The surface shader (diffuse_lambert, a SPECULAR of its own from a sky reflection mask): the
	# AMBIENT_DIR variant at its defaults against the same variant without it.
	var img := Image.create(2, 2, false, Image.FORMAT_RGBA8)
	img.fill(Color(0.6, 0.6, 0.6, 0.4))
	var tex := ImageTexture.create_from_image(img)
	var source: Shader = load("res://shaders/surface.gdshader")
	_dir.light_energy = 0.4
	_omni.light_energy = 0.5
	var pair: Array[Image] = []
	for extra in ["", "#define AMBIENT_DIR\n"]:
		var shader := Shader.new()
		shader.code = "#define ENV_SKY\n#define SPEC\n" + extra + source.code
		var sm := ShaderMaterial.new()
		sm.shader = shader
		sm.set_shader_parameter("albedo_tex", tex)
		sm.set_shader_parameter("sky_refl", 1.0)
		_sphere.material_override = sm
		pair.append(await _grab())
	var worst_surface := 0.0
	for y in range(0, SIZE, 2):
		for x in range(0, SIZE, 2):
			worst_surface = maxf(worst_surface, _diff(pair[0].get_pixel(x, y), pair[1].get_pixel(x, y)))
	print("actor_ambient_look: surface worst=%.4f centre=%s" % [worst_surface, _point(pair[0], Vector2(0.3, 0.3))])
	var unsaturated := 0
	for y in range(0, SIZE, 4):
		for x in range(0, SIZE, 4):
			var p := pair[0].get_pixel(x, y)
			if p.r > 0.05 and p.r < 0.9:
				unsaturated += 1
	print("actor_ambient_look: surface unsaturated samples %d" % unsaturated)
	_check(worst_surface <= 3.0 / 255.0, "surface_defaults_draw_as_godot")
	_check(unsaturated > 100, "surface_picture_has_range")
	_dir.light_energy = 1.2
	_omni.light_energy = 1.5
	_sphere.material_override = made
	# The fill share: directional light off, omni kept.
	var lit_dir := _point(b, Vector2(0.45, -0.35))
	var lit_omni := _point(b, Vector2(-0.5, -0.3))
	_sphere.set_instance_shader_parameter(&"amb_fill", 0.0)
	var c := await _grab()
	var no_dir := _point(c, Vector2(0.45, -0.35))
	var omni_kept := _point(c, Vector2(-0.5, -0.3))
	_dir.visible = false
	_sphere.set_instance_shader_parameter(&"amb_fill", 1.0)
	var d_img := await _grab()
	var dir_off := _point(d_img, Vector2(0.45, -0.35))
	_dir.visible = true
	print("actor_ambient_look: fill lit=%.3f none=%.3f off=%.3f" % [lit_dir.r, no_dir.r, dir_off.r])
	_check(lit_dir.r > no_dir.r + 0.1 and absf(no_dir.r - dir_off.r) <= 3.0 / 255.0, "fill_share_zero_is_no_directional")
	_check(absf(lit_omni.b - omni_kept.b) <= 0.08, "fill_share_keeps_omni")
	# The ambient cube: +X brighter by a known amount, -X darker.
	_sphere.set_instance_shader_parameter(&"amb_xp", Vector4(0.2, 0.0, 0.0, 0.0))
	_sphere.set_instance_shader_parameter(&"amb_xn", Vector4(-0.1, -0.1, -0.1, 0.0))
	var e := await _grab()
	var px_before := _point(b, Vector2(0.9, 0.0))
	var px_after := _point(e, Vector2(0.9, 0.0))
	var nx_before := _point(b, Vector2(-0.9, 0.0))
	var nx_after := _point(e, Vector2(-0.9, 0.0))
	print("actor_ambient_look: cube +x %.3f->%.3f (g %.3f->%.3f), -x %.3f->%.3f" % [
		px_before.r, px_after.r, px_before.g, px_after.g, nx_before.g, nx_after.g])
	_check(px_after.r > px_before.r + 0.02 and absf(px_after.g - px_before.g) <= 3.0 / 255.0, "cube_lights_its_side")
	_check(nx_after.g < nx_before.g - 0.02, "cube_negative_darkens")
	var top_before := _point(b, Vector2(0.0, 0.9))
	var top_after := _point(e, Vector2(0.0, 0.9))
	_check(absf(top_after.r - top_before.r) <= 0.02, "cube_leaves_top")
	# The same change on all six faces is the same picture as that much more ambient light: the
	# cube is in the units of the probe's ambient colour.
	for face in [&"amb_xp", &"amb_xn", &"amb_yp", &"amb_yn", &"amb_zp", &"amb_zn"]:
		var lin := Color(0.35, 0.35, 0.35).srgb_to_linear().r - Color(0.25, 0.25, 0.25).srgb_to_linear().r
		_sphere.set_instance_shader_parameter(face, Vector4(lin, lin, lin, 0.0))
	var f := await _grab()
	for face in [&"amb_xp", &"amb_xn", &"amb_yp", &"amb_yn", &"amb_zp", &"amb_zn"]:
		_sphere.set_instance_shader_parameter(face, Vector4.ZERO)
	var env: Environment = (_view.get_child(0) as WorldEnvironment).environment
	env.ambient_light_color = Color(0.35, 0.35, 0.35)
	var g := await _grab()
	var worst_amb := 0.0
	for y in range(0, SIZE, 2):
		for x in range(0, SIZE, 2):
			worst_amb = maxf(worst_amb, _diff(f.get_pixel(x, y), g.get_pixel(x, y)))
	for p in [Vector2(0, 0), Vector2(0.6, 0.0), Vector2(-0.6, 0.0), Vector2(0.0, 0.9), Vector2(0.0, -0.9)]:
		print("actor_ambient_look: at %s base=%s cube=%s amb=%s" % [p, _point(b, p), _point(f, p), _point(g, p)])
	print("actor_ambient_look: cube as ambient worst=%.4f" % worst_amb)
	_check(worst_amb <= 3.0 / 255.0, "cube_in_ambient_units")
	# The actor's probe in place of the Environment's ambient light.
	env.ambient_light_color = Color(0, 0, 0)
	var probe := LIGHTMAP_PROBES.make_probe(Color(0.35, 0.35, 0.35))
	probe.position = Vector3.ZERO
	_view.add_child(probe)
	for i in 10:   # its one capture takes a few frames
		await RenderingServer.frame_post_draw
	var by_probe := await _grab()
	_view.remove_child(probe)
	probe.free()
	var worst_probe := 0.0
	for y in range(0, SIZE, 2):
		for x in range(0, SIZE, 2):
			worst_probe = maxf(worst_probe, _diff(by_probe.get_pixel(x, y), g.get_pixel(x, y)))
	print("actor_ambient_look: probe as ambient worst=%.4f" % worst_probe)
	_check(worst_probe <= 3.0 / 255.0, "probe_gives_its_ambient_colour")
	# A face of the cube worth E (linear) where the normal faces it is a directional light of energy E
	# shining that way (area_lighting.gd fill_light, lightmap_probes.gd room_fill), on a plain lit
	# material with no ambient and no other light.
	env.ambient_light_color = Color(0, 0, 0)
	env.ambient_light_energy = 0.0
	_omni.visible = false
	_dir.rotation_degrees = Vector3(0, 0, 0)   # shines along -Z, onto the face of the sphere the camera sees
	_dir.light_energy = 0.5
	_dir.light_color = Color(1.0, 0.97, 0.92)
	_dir.light_specular = 0.0
	var lit_by_light := await _grab()
	_dir.visible = false
	var c_lin := Color(1.0, 0.97, 0.92).srgb_to_linear()
	_sphere.set_instance_shader_parameter(&"amb_zp", Vector4(c_lin.r * 0.5, c_lin.g * 0.5, c_lin.b * 0.5, 0.0))
	var lit_by_cube := await _grab()
	_sphere.set_instance_shader_parameter(&"amb_zp", Vector4.ZERO)
	var by_light := _point(lit_by_light, Vector2(0, 0))
	var by_cube := _point(lit_by_cube, Vector2(0, 0))
	print("actor_ambient_look: face E against light E at the centre %s %s" % [by_light, by_cube])
	_check(_diff(by_light, by_cube) <= 3.0 / 255.0, "cube_face_matches_directional_energy")
	# The cut-out variants with alpha to coverage (modern tiers, MSAA on) compile and draw: the
	# converter's scissored material through mesh_fx.gd, the surface shader's and the room shader's.
	# The test fails on any SHADER ERROR line.
	_view.msaa_3d = Viewport.MSAA_4X
	env.ambient_light_color = Color(0.5, 0.5, 0.5)
	env.ambient_light_energy = 1.0
	var cut := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	for y in 8:
		for x in 8:
			cut.set_pixel(x, y, Color(0.8, 0.8, 0.8, 1.0 if x >= y else 0.0))
	var cut_tex := ImageTexture.create_from_image(cut)
	var scissor := StandardMaterial3D.new()
	scissor.albedo_texture = cut_tex
	scissor.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	var variants := {"model_fx": MESH_FX._from_standard(scissor)}
	var surface := Shader.new()
	surface.code = "#define ALPHA_SCISSOR\n#define ALPHA_A2C\n" + source.code.replace("render_mode diffuse_lambert;", "render_mode diffuse_lambert, alpha_to_coverage;")
	var room := Shader.new()
	var room_source: Shader = load("res://shaders/room_lightmap.gdshader")
	room.code = "#define ALPHA_SCISSOR\n#define ALPHA_A2C\n" + room_source.code.replace("diffuse_lambert;", "diffuse_lambert, alpha_to_coverage;")
	for pair2 in [["surface", surface], ["room", room]]:
		var sm := ShaderMaterial.new()
		sm.shader = pair2[1]
		sm.set_shader_parameter("albedo_tex", cut_tex)
		sm.set_shader_parameter("lightmap_tex", tex)
		variants[pair2[0]] = sm
	_check("alpha_to_coverage" in ((variants["model_fx"] as ShaderMaterial).shader.code), "model_fx_scissor_takes_a2c")
	for key in variants:
		_sphere.material_override = variants[key]
		var shot := await _grab()
		var drawn := 0
		for y in range(0, SIZE, 3):
			for x in range(0, SIZE, 3):
				if shot.get_pixel(x, y).r > 0.05:
					drawn += 1
		print("actor_ambient_look: a2c %s drawn samples %d" % [key, drawn])
		_check(drawn > 50, "a2c_%s_draws" % key)
	if _failures == 0:
		print("ACTOR_AMBIENT_LOOK_OK")
		get_tree().quit(0)
	else:
		get_tree().quit(1)


# The pixel at `p` in the sphere's own frame (-1..1, y up), as seen by the camera.
func _point(img: Image, p: Vector2) -> Color:
	var scale := SIZE / 2.2
	var x := clampi(int(SIZE * 0.5 + p.x * scale), 0, SIZE - 1)
	var y := clampi(int(SIZE * 0.5 - p.y * scale), 0, SIZE - 1)
	return img.get_pixel(x, y)


func _diff(p: Color, q: Color) -> float:
	return maxf(absf(p.r - q.r), maxf(absf(p.g - q.g), absf(p.b - q.b)))

# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) that an additive surface takes no fog. Godot mixes
# the fog colour into a fragment before it is blended, so on an additive material the fog is added over
# the whole quad, where the texture is black too: a lighter square round every flame and lamp glow in a
# fogged area. Synthetic only: a quad 10 m away in white fog that is half
# strength there, its texture black with a white middle, drawn with
#   sprite      the additive sprite of a `single` emitter (shaders/fx_particle_sprite.gdshader);
#   old_sprite  the tier 0 sprite of the same emitter (scripts/emitters.gd);
#   model       a model's additive material as scripts/material_fixups.gd leaves it.
# The black part of the quad must stay as dark as the background and the middle must stay bright.
# Prints ADDITIVE_FOG_LOOK_OK.
#   godot --path frontends/godot --resolution 96x96 res://smoke/additive_fog_look.tscn
extends Node

const FX_PARTICLES := preload("res://scripts/fx_particles.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const MATERIAL_FIXUPS := preload("res://scripts/material_fixups.gd")
const SIZE := 96

var _failures := 0
var _view: SubViewport
var _quad: MeshInstance3D


func _check(ok: bool, what: String) -> void:
	print("additive_fog_look: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("additive_fog_look FAIL: %s" % what)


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
	env.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	env.fog_enabled = true
	env.fog_mode = Environment.FOG_MODE_DEPTH
	env.fog_depth_begin = 0.0
	env.fog_depth_end = 20.0
	env.fog_depth_curve = 1.0
	env.fog_density = 1.0
	env.fog_light_color = Color(0.8, 0.8, 0.8)
	env.fog_sky_affect = 0.0
	var world := WorldEnvironment.new()
	world.environment = env
	_view.add_child(world)
	var cam := Camera3D.new()
	cam.fov = 20.0
	_view.add_child(cam)
	_quad = MeshInstance3D.new()
	var mesh := QuadMesh.new()
	mesh.size = Vector2(2.0, 2.0)
	_quad.mesh = mesh
	_quad.position = Vector3(0, 0, -10.0)
	_view.add_child(_quad)
	_run.call_deferred()


func _texture() -> ImageTexture:
	var image := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	image.fill(Color(0, 0, 0, 1))
	image.fill_rect(Rect2i(6, 6, 4, 4), Color(1, 1, 1, 1))
	return ImageTexture.create_from_image(image)


func _grab() -> Image:
	for i in 4:
		await RenderingServer.frame_post_draw
	return _view.get_texture().get_image()


func _case(label: String, material: Material) -> void:
	_quad.mesh.surface_set_material(0, material)
	var image := await _grab()
	var edge := image.get_pixel(SIZE / 2 + 18, SIZE / 2).get_luminance()
	var middle := image.get_pixel(SIZE / 2, SIZE / 2).get_luminance()
	var outside := image.get_pixel(4, 4).get_luminance()
	print("additive_fog_look: %s edge=%.3f middle=%.3f outside=%.3f" % [label, edge, middle, outside])
	_check(edge <= outside + 2.0 / 255.0, "%s_black_part_adds_nothing" % label)
	_check(middle >= 0.5, "%s_middle_is_bright" % label)


func _run() -> void:
	var tex := _texture()
	var sprite := FX_PARTICLES.sprite_material("additive_fog_look", tex, 0, true, false, Vector4(1, 1, 0, 0), false)
	sprite.set_shader_parameter("soft", 0.0)
	await _case("sprite", sprite)
	var old := ShaderMaterial.new()
	old.shader = EMITTERS._sprite_shader(true, false)
	old.set_shader_parameter("tex", tex)
	await _case("old_sprite", old)
	var std := StandardMaterial3D.new()
	std.albedo_texture = tex
	std.set_meta("extras", {"kotor": {"blending": "additive"}})
	_quad.mesh.surface_set_material(0, std)
	MATERIAL_FIXUPS.apply(_view)
	await _case("model", std)
	if _failures == 0:
		print("ADDITIVE_FOG_LOOK_OK")
	get_tree().quit(1 if _failures > 0 else 0)

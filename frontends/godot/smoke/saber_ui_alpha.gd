# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) of glowing (additive) surfaces in a transparent
# model view (scripts/inv_model_view.gd: a lit lightsaber's glow planes drew a
# black star in the inventory). Synthetic only: a generated texture, black on the left half and red
# on the right, on two quads, each in a transparent SubViewport drawn with the view's premultiplied
# material over a grey panel:
#   top     the modern blade body shader (shaders/fx_combat_saber_core.gdshader);
#   bottom  the converter's additive StandardMaterial3D (BLEND_MODE_ADD, as material_fixups.gd
#           makes it), passed through the view's see_through_additives as the inventory does.
# In both, where the texture is black the panel shows through unchanged (it used to turn black) and
# where it is red the red is added over the panel. Prints SABER_UI_ALPHA_OK.
#   godot --path frontends/godot --resolution 128x192 res://smoke/saber_ui_alpha.tscn
extends Node

const VIEW := preload("res://scripts/inv_model_view.gd")
const CORE := preload("res://shaders/fx_combat_saber_core.gdshader")
const FX_SABER := preload("res://scripts/fx_combat_saber.gd")
const GREY := 0.5

var _failures := 0
var _saber := {}


func _check(ok: bool, what: String) -> void:
	print("saber_ui_alpha: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("saber_ui_alpha FAIL: %s" % what)


func _ready() -> void:
	get_window().size = Vector2i(128, 192)
	var panel := ColorRect.new()
	panel.color = Color(GREY, GREY, GREY)
	panel.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(panel)
	var img := Image.create(8, 8, false, Image.FORMAT_RGBA8)
	for y in 8:
		for x in 8:
			img.set_pixel(x, y, Color(0.0, 0.0, 0.0) if x < 4 else Color(0.6, 0.0, 0.0))
	var tex := ImageTexture.create_from_image(img)
	var core := ShaderMaterial.new()
	core.shader = CORE
	core.set_shader_parameter("use_tex", true)
	core.set_shader_parameter("blade_tex", tex)
	_view(0, core)
	var std := StandardMaterial3D.new()
	std.albedo_texture = tex
	std.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	std.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	std.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	var quad := _view(64, null, std)
	_check(VIEW.see_through_additives(quad.get_parent()) == 1, "one_additive_surface_converted")
	_check(quad.mesh.surface_get_material(0) == std, "shared_material_left_alone")
	_end_on(128)
	_run.call_deferred()


# A transparent view in the band of rows y..y+63 with one quad drawn with `override` (or a mesh
# material `surface`). Returns the quad.
func _view(y: int, override: Material, surface: Material = null) -> MeshInstance3D:
	var box := SubViewportContainer.new()
	box.stretch = true
	box.position = Vector2(0, y)
	box.size = Vector2(128, 64)
	box.material = VIEW.premul_material()
	add_child(box)
	var vp := SubViewport.new()
	vp.own_world_3d = true
	vp.transparent_bg = true
	vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	box.add_child(vp)
	var cam := Camera3D.new()
	cam.projection = Camera3D.PROJECTION_ORTHOGONAL
	cam.size = 1.0
	cam.position = Vector3(0, 0, 2)
	vp.add_child(cam)
	var root := Node3D.new()
	vp.add_child(root)
	var quad := MeshInstance3D.new()
	var mesh := QuadMesh.new()
	mesh.size = Vector2(2.0, 2.0)
	if surface != null:
		mesh.material = surface
	quad.mesh = mesh
	quad.material_override = override
	root.add_child(quad)
	return quad


# Band 3: a modern blade (fx_combat_saber.gd) whose flat strip points almost straight at the camera.
# Drawn fixed it was a thin edge with a star at its end; drawn as a capsule it is a round glow.
func _end_on(y: int) -> void:
	var box := SubViewportContainer.new()
	box.stretch = true
	box.position = Vector2(0, y)
	box.size = Vector2(128, 64)
	box.material = VIEW.premul_material()
	add_child(box)
	var vp := SubViewport.new()
	vp.own_world_3d = true
	vp.transparent_bg = true
	vp.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	box.add_child(vp)
	var cam := Camera3D.new()
	cam.fov = 40.0
	cam.position = Vector3(0, 0, 1.6)
	vp.add_child(cam)
	var img := Image.create(32, 32, false, Image.FORMAT_RGBA8)
	for py in 32:
		for px in 32:
			var r := Vector2(px - 15.5, py - 15.5).length() / 16.0
			var v := clampf(1.0 - r, 0.0, 1.0)
			img.set_pixel(px, py, Color(v, v * 0.8, v * 0.2))
	var mat := StandardMaterial3D.new()
	mat.albedo_texture = ImageTexture.create_from_image(img)
	var strip := MeshInstance3D.new()
	var mesh := QuadMesh.new()
	mesh.size = Vector2(0.2, 1.0)
	mesh.material = mat
	strip.mesh = mesh
	strip.set_meta("extras", {"kotor": {"type": "saber"}})
	var weapon := Node3D.new()
	weapon.rotation_degrees = Vector3(80.0, 0.0, 0.0)
	weapon.add_child(strip)
	vp.add_child(weapon)
	_saber = FX_SABER.attach(weapon)

func _run() -> void:
	for _i in 6:
		await RenderingServer.frame_post_draw
	var shot := get_viewport().get_texture().get_image()
	for band in [["core", 32], ["standard_add", 96]]:
		var y: int = band[1] * shot.get_height() / 192
		var dark := shot.get_pixel(shot.get_width() / 8, y)
		var red := shot.get_pixel(shot.get_width() * 7 / 8, y)
		print("saber_ui_alpha: %s dark=%s red=%s" % [band[0], dark, red])
		_check(absf(dark.r - GREY) < 0.03 and absf(dark.g - GREY) < 0.03 and absf(dark.b - GREY) < 0.03,
				"%s_black_texel_shows_panel" % band[0])
		_check(red.r > GREY + 0.1 and absf(red.g - GREY) < 0.03 and absf(red.b - GREY) < 0.03,
				"%s_red_texel_adds_over_panel" % band[0])
	# The end-on blade: its lit pixels make a round patch, not a line.
	var lo := Vector2i(9999, 9999)
	var hi := Vector2i(-1, -1)
	var lit := 0
	for py in range(shot.get_height() * 128 / 192, shot.get_height()):
		for px in shot.get_width():
			var c := shot.get_pixel(px, py)
			if c.r > GREY + 0.15:
				lit += 1
				lo = Vector2i(mini(lo.x, px), mini(lo.y, py))
				hi = Vector2i(maxi(hi.x, px), maxi(hi.y, py))
	var extent := Vector2(hi - lo) + Vector2.ONE
	print("saber_ui_alpha: end_on lit=%d extent=%s" % [lit, extent])
	_check(lit > 150 and extent.x / extent.y < 2.0 and extent.y / extent.x < 2.0, "end_on_blade_is_a_round_glow")
	FX_SABER.detach(_saber)
	if _failures == 0:
		print("SABER_UI_ALPHA_OK")
	get_tree().quit(1 if _failures > 0 else 0)

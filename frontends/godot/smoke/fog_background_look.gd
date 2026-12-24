# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) that in a fogged area the empty background shows
# the same colour as fully fogged geometry. The original clears to the fog colour, so a gap in a
# room (between the roots of the Shadowlands canopy, say) reads as more fog. Godot 4.7 drew an
# Environment's BG_COLOR one sRGB-to-linear step darker than the same colour used as fog, so the
# gaps came out black against fog-coloured roots.
# Synthetic only: area_lighting.gd sets up the Environment for a fog colour; a wall far past the
# fog's end covers the left half of the view and the right half is empty. Both halves must match,
# in modern and classic mode. Prints FOG_BACKGROUND_LOOK_OK.
#   godot --path frontends/godot --resolution 96x96 res://smoke/fog_background_look.tscn
extends Node

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const SIZE := 96
const FOG := Color(0.129, 0.141, 0.180)

var _failures := 0
var _view: SubViewport
var _camera: Camera3D
var _world_env: WorldEnvironment


func _check(ok: bool, what: String) -> void:
	print("fog_background_look: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("fog_background_look FAIL: %s" % what)


func _ready() -> void:
	get_window().size = Vector2i(SIZE, SIZE)
	_view = SubViewport.new()
	_view.size = Vector2i(SIZE, SIZE)
	_view.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_view.own_world_3d = true
	add_child(_view)
	_world_env = WorldEnvironment.new()
	_view.add_child(_world_env)
	_camera = Camera3D.new()
	_camera.fov = 60.0
	_camera.far = 500.0
	_view.add_child(_camera)
	# A wall at 200 m, past the fog's end (70 m), covering the left half of the view.
	var wall := MeshInstance3D.new()
	var mesh := QuadMesh.new()
	mesh.size = Vector2(400.0, 400.0)
	wall.mesh = mesh
	wall.position = Vector3(-200.0, 0.0, -200.0)
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.6, 0.5, 0.4)
	wall.material_override = mat
	_view.add_child(wall)
	_run.call_deferred()


func _grab() -> Image:
	for i in 4:
		await RenderingServer.frame_post_draw
	return _view.get_texture().get_image()


func _case(lighting: Node3D, mode: String) -> void:
	lighting.set_mode(mode)
	var image := await _grab()
	var fogged := image.get_pixel(SIZE / 4, SIZE / 2)
	var empty := image.get_pixel(SIZE * 3 / 4, SIZE / 2)
	print("fog_background_look: %s fogged=%s empty=%s" % [mode, fogged, empty])
	var diff := maxf(absf(fogged.r - empty.r), maxf(absf(fogged.g - empty.g), absf(fogged.b - empty.b)))
	_check(diff <= 2.0 / 255.0, "%s_background_matches_fog" % mode)
	_check(fogged.get_luminance() > 4.0 / 255.0, "%s_fog_is_not_black" % mode)


func _run() -> void:
	var lighting: Node3D = AREA_LIGHTING.new()
	_view.add_child(lighting)
	lighting.setup(null, _camera, _world_env)
	lighting.set_area({"fog_on": true, "fog_near": 0.0, "fog_far": 70.0, "fog_color": FOG})
	await _case(lighting, "modern")
	await _case(lighting, "classic")
	if _failures == 0:
		print("FOG_BACKGROUND_LOOK_OK")
	get_tree().quit(1 if _failures > 0 else 0)

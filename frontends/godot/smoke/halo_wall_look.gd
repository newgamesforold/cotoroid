# SPDX-License-Identifier: GPL-3.0-or-later
#
# Rendering check (needs a window, not --headless) of the hover outline against walls
# (scripts/pick_halo.gd, shaders/pick_halo.gdshader: the outline must not show
# through walls). Synthetic only: a box standing on a floor, outlined with `set_halo`, and a wall
# in front of its left half. The camera looks down a little, as the game's does.
#   right   the outline shows beside the box where nothing is in front
#   wall    no gold anywhere over the wall (it used to be drawn through)
#   bottom  the outline shows along the box's bottom edge too, against the floor in front of it
#           (the band is pulled towards the camera, so the floor does not swallow it)
# Also compiles the outline shader for real (a headless run never does). Prints HALO_WALL_LOOK_OK.
#   godot --path frontends/godot --resolution 256x256 res://smoke/halo_wall_look.tscn
extends Node3D

const PICK_HALO := preload("res://scripts/pick_halo.gd")

var _failures := 0
var _cam: Camera3D
var _holder: Node3D
var _wall: MeshInstance3D


func _check(ok: bool, what: String) -> void:
	print("halo_wall_look: %s=%s" % [what, "pass" if ok else "FAIL"])
	if not ok:
		_failures += 1
		printerr("halo_wall_look FAIL: %s" % what)


func _box(size: Vector3, at: Vector3, colour: Color) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	var mesh := BoxMesh.new()
	mesh.size = size
	var mat := StandardMaterial3D.new()
	mat.albedo_color = colour
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mesh.material = mat
	mi.mesh = mesh
	mi.position = at
	return mi


func _ready() -> void:
	get_window().size = Vector2i(256, 256)
	var env := WorldEnvironment.new()
	env.environment = Environment.new()
	env.environment.background_mode = Environment.BG_COLOR
	env.environment.background_color = Color(0.1, 0.1, 0.12)
	env.environment.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	add_child(env)
	_cam = Camera3D.new()
	_cam.fov = 50.0
	_cam.position = Vector3(0.0, 1.6, 4.0)
	add_child(_cam)
	_cam.look_at(Vector3(0.0, 0.5, 0.0), Vector3.UP)
	add_child(_box(Vector3(8.0, 0.1, 8.0), Vector3(0.0, -0.05, 0.0), Color(0.25, 0.25, 0.25)))
	_holder = Node3D.new()
	add_child(_holder)
	_holder.add_child(_box(Vector3(1.0, 1.0, 1.0), Vector3(0.0, 0.5, 0.0), Color(0.1, 0.2, 0.45)))
	# The wall covers everything left of x = 0 between the box and the camera.
	_wall = _box(Vector3(3.0, 3.0, 0.1), Vector3(-1.5, 1.0, 1.4), Color(0.35, 0.3, 0.25))
	add_child(_wall)
	PICK_HALO.set_halo(_holder, true)
	_run.call_deferred()


func _gold(c: Color) -> bool:
	return c.r > 0.7 and c.g > 0.5 and c.b < 0.45


# Gold pixels in the screen rectangle from `a` to `b` (pixels).
func _count(shot: Image, a: Vector2, b: Vector2) -> int:
	var n := 0
	for y in range(maxi(0, int(minf(a.y, b.y))), mini(shot.get_height(), int(maxf(a.y, b.y)) + 1)):
		for x in range(maxi(0, int(minf(a.x, b.x))), mini(shot.get_width(), int(maxf(a.x, b.x)) + 1)):
			if _gold(shot.get_pixel(x, y)):
				n += 1
	return n


func _run() -> void:
	for _i in 8:
		await RenderingServer.frame_post_draw
	var shot := get_viewport().get_texture().get_image()
	var scale := float(shot.get_width()) / float(get_viewport().get_visible_rect().size.x)
	var p := func(v: Vector3) -> Vector2: return _cam.unproject_position(v) * scale
	# The box's front-right silhouette corner region, its right edge, and its bottom-right edge.
	var right_top: Vector2 = p.call(Vector3(0.5, 1.0, 0.5))
	var right_bottom: Vector2 = p.call(Vector3(0.5, 0.0, 0.5))
	var right := _count(shot, right_top + Vector2(-1, 4), right_bottom + Vector2(8, -4))
	var bottom := _count(shot, p.call(Vector3(0.1, 0.0, 0.5)) + Vector2(0, -2), right_bottom + Vector2(-4, 8))
	# Everything the wall covers on screen (from its near face's corners, inset a little).
	var wall_tl: Vector2 = p.call(Vector3(-2.9, 2.4, 1.45))
	var wall_br: Vector2 = p.call(Vector3(-0.05, -0.0, 1.45))
	var wall := _count(shot, wall_tl + Vector2(2, 2), wall_br + Vector2(-3, -2))
	print("halo_wall_look: gold right=%d bottom=%d wall=%d" % [right, bottom, wall])
	_check(right > 10, "outline_beside_the_box")
	_check(bottom > 3, "outline_along_the_bottom_edge")
	_check(wall == 0, "no_outline_through_the_wall")
	if _failures == 0:
		print("HALO_WALL_LOOK_OK")
	get_tree().quit(1 if _failures > 0 else 0)

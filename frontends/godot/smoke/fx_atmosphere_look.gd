# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed look at the sky pass of scripts/fx_atmosphere.gd on synthetic geometry. Not a test
# (a headless run has no renderer): a dome whose texture is bright sky on one half and black
# space on the other, built through area_lighting.gd's `process_model` like a converted sky
# surface, seen from the middle, with the camera drifting sideways to show the parallax of the
# cloud layers. Writes PNGs under the folder of --out; keep it outside the
# repository.
#   --out=<dir>       where to save (a Windows path, C:/...)
#   --shots=a,b,c     frames to save (default 30,150)
#   --yaw=<degrees>   where the camera looks (0 the bright half, 180 the black half)
extends Node3D

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")

var _out := ""
var _shots := [30, 150]
var _yaw := 0.0
var _frame := 0
var _camera: Camera3D
var _lighting: Node3D


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--shots="):
			_shots = []
			for part in arg.substr(8).split(","):
				_shots.append(part.to_int())
		elif arg.begins_with("--yaw="):
			_yaw = arg.substr(6).to_float()
	_build()


# Bright blue sky over u in [0.5, 1), black space over [0, 0.5); a horizon glow near v = 0.5.
func _sky_texture() -> ImageTexture:
	var img := Image.create(256, 128, true, Image.FORMAT_RGBA8)
	for y in 128:
		for x in 256:
			var colour := Color(0.0, 0.0, 0.01, 1.0)
			if x >= 128:
				var up := 1.0 - float(y) / 64.0
				colour = Color(0.35, 0.55, 0.85).lerp(Color(0.75, 0.82, 0.9), clampf(1.0 - up, 0.0, 1.0))
			img.set_pixel(x, y, colour)
	img.generate_mipmaps()
	return ImageTexture.create_from_image(img)


func _build() -> void:
	_camera = Camera3D.new()
	_camera.current = true
	_camera.far = 4000.0
	_camera.fov = 75.0
	_camera.rotation_degrees = Vector3(28.0, _yaw, 0.0)
	add_child(_camera)
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.02, 0.02, 0.03)
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	add_child(world_env)
	_lighting = AREA_LIGHTING.new()
	add_child(_lighting)
	_lighting.setup(null, _camera, world_env)
	_lighting.set_area({})

	var sphere := SphereMesh.new()
	sphere.radius = 800.0
	sphere.height = 1600.0
	var material := StandardMaterial3D.new()
	material.albedo_texture = _sky_texture()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.set_meta("extras", {"kotor": {"surface": {"sky": true}}})
	var dome := MeshInstance3D.new()
	dome.mesh = sphere
	sphere.material = material
	var root := Node3D.new()
	root.add_child(dome)
	add_child(root)
	_lighting.process_model(root, {})
	print("fx_atmosphere_look: sky passes ", _lighting._atmosphere.stats.sky_passes, " tier ", _lighting.state().fx)


func _process(_delta: float) -> void:
	_frame += 1
	# Drift the camera sideways: nearer layers slide against farther ones.
	_camera.position.x = float(_frame) * 0.4
	if _shots.has(_frame) and _out != "":
		var img := get_viewport().get_texture().get_image()
		img.save_png("%s_%d.png" % [_out, _frame])
	if _frame > int(_shots.max()) + 2:
		get_tree().quit()

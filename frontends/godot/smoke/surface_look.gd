# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed look at the surface materials on synthetic geometry. Not a
# test (a headless run has no pixels): a row of mirror spheres, a bump-mapped
# sphere, a cycling quad, water, a glowing sphere, built with scripts/surface_materials.gd
# from images made in code, with one cube map from the asset cache (an env map is
# the one thing hard to make up). Write the image outside
# the repository.
#   --out=<png>        where to save (a Windows path, C:/...)
#   --cache=<dir>      the cache's textures folder (for --cube); default none
#   --cube=<resref>    the cube map on the spheres (default a synthetic one)
#   --fix=fixed|raw    the cube face fix-up (default fixed)
#   --level=1..4       the surface level (default 3)
#   --wait=<frames>    frames before the shot (default 40)
#   --yaw=<degrees>    turn the camera around the row
#   --bg=sky           instead of the row, look out of the middle of the cube map (the
#                      Environment sky of scripts/surface_materials.gd `sky_for`) to check
#                      the face orientation: the horizon must be level and unbroken
#   --lamp=x,y,z       with --bg=bump, the light position (default -5,0,3)
#   --pitch=<degrees>  with --bg=sky, look up (+) or down (-)
#   --water-y=<m>      height of the water plane over the floor (default 0.05)
#   --cam=x,y,z,tx,ty,tz  camera position and target (default row view)
#   --table=a,b,c,d,e,f  cube face table: each is file-face:turns:flipx:flipy (see cube_table)
extends Node3D

const SURFACE_MATERIALS := preload("res://scripts/surface_materials.gd")

var _out := ""
var _cache := ""
var _cube := ""
var _fix := true
var _level := 3
var _wait := 40
var _yaw := 0.0
var _bg := ""
var _pitch := 0.0
var _table := ""
var _water_y := 0.05
var _cam: PackedFloat64Array = PackedFloat64Array()
var _lamp := Vector3(-5.0, 0.0, 3.0)
var _frames := 0
var _entries: Array = []
var _surf := SURFACE_MATERIALS.new()


func _ready() -> void:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--cache="):
			_cache = arg.substr(8)
		elif arg.begins_with("--cube="):
			_cube = arg.substr(7)
		elif arg.begins_with("--fix="):
			_fix = arg.substr(6) != "raw"
		elif arg.begins_with("--level="):
			_level = arg.substr(8).to_int()
		elif arg.begins_with("--wait="):
			_wait = arg.substr(7).to_int()
		elif arg.begins_with("--yaw="):
			_yaw = arg.substr(6).to_float()
		elif arg.begins_with("--bg="):
			_bg = arg.substr(5)
		elif arg.begins_with("--pitch="):
			_pitch = arg.substr(8).to_float()
		elif arg.begins_with("--lamp="):
			var lp := arg.substr(7).split_floats(",")
			_lamp = Vector3(lp[0], lp[1], lp[2])
		elif arg.begins_with("--table="):
			_table = arg.substr(8)
		elif arg.begins_with("--water-y="):
			_water_y = arg.substr(10).to_float()
		elif arg.begins_with("--cam="):
			_cam = arg.substr(6).split_floats(",")
	_surf.cube_fixup = _fix
	if _table != "":
		var t: Array = []
		for part in _table.split(","):
			var f := part.split(":")
			t.append([int(f[0]), int(f[1]), int(f[2]), int(f[3])])
		_surf.cube_table = t
	_build()


func _std(tex: Texture2D, color := Color.WHITE) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = tex
	m.albedo_color = color
	return m


func _checker(size := 64, cells := 8, a := Color(0.8, 0.8, 0.8, 0.0), b := Color(0.3, 0.3, 0.35, 0.0)) -> ImageTexture:
	var img := Image.create(size, size, true, Image.FORMAT_RGBA8)
	for y in size:
		for x in size:
			img.set_pixel(x, y, a if ((x * cells / size) + (y * cells / size)) % 2 == 0 else b)
	img.generate_mipmaps()
	return ImageTexture.create_from_image(img)


func _add(mesh: Mesh, at: Vector3, std: StandardMaterial3D, spec: Dictionary, ctx: Dictionary) -> void:
	var built := _surf.build(std, spec, ctx)
	var mi := MeshInstance3D.new()
	mi.mesh = mesh
	mi.position = at
	if built.is_empty():
		mi.material_override = std
	else:
		mi.material_override = built.material
		_entries.append(built)
	add_child(mi)


func _build() -> void:
	var dir := ProjectSettings.globalize_path("user://surface_look")
	DirAccess.make_dir_recursive_absolute(dir)
	# Synthetic images the specs point at.
	for i in 6:
		var img := Image.create(64, 64, false, Image.FORMAT_RGBA8)
		for y in 64:
			for x in 64:
				var c := Color.from_hsv(float(i) / 6.0, 0.5, 0.9)
				if (x / 8 + y / 8) % 2 == 0:
					c = c.darkened(0.35)
				img.set_pixel(x, y, c)
		img.save_png("%s/face%d.png" % [dir, i])
	var height := Image.create(64, 64, false, Image.FORMAT_L8)
	for y in 64:
		for x in 64:
			var v := 0.5 + 0.5 * sin(float(x) * 0.6) * sin(float(y) * 0.6)
			height.set_pixel(x, y, Color(v, v, v))
	height.save_png("%s/height.png" % dir)
	var cyc := Image.create(64, 16, false, Image.FORMAT_RGBA8)
	for f in 4:
		for y in 16:
			for x in 16:
				cyc.set_pixel(f * 16 + x, y, Color.from_hsv(float(f) / 4.0, 0.9, 1.0 if (x + y) % 8 < 4 else 0.5))

	var env_uris: Array = []
	var env_dir := dir
	var env_name := "synthetic"
	if _cube != "" and _cache != "":
		env_dir = _cache
		env_name = _cube
		for i in 6:
			env_uris.append("%s.face%d.png" % [_cube, i])
	else:
		for i in 6:
			env_uris.append("face%d.png" % i)
	var ctx := {"base_dir": env_dir, "lightmapped": false, "fog_off": false, "uv1": false}
	var sphere := SphereMesh.new()
	sphere.radius = 0.5
	sphere.height = 1.0
	sphere.radial_segments = 64
	sphere.rings = 32
	var quad := QuadMesh.new()
	quad.size = Vector2(1.0, 1.0)
	var plane := PlaneMesh.new()
	plane.size = Vector2(2.0, 2.0)

	# 1: mirror sphere (alpha 0 = fully reflective), 2: half-reflective checker, 3: bump,
	# 4: cycle, 5: glow, 6: water.
	var mirror := _std(_checker(8, 1, Color(0.6, 0.6, 0.6, 0.0), Color(0.6, 0.6, 0.6, 0.0)))
	_add(sphere, Vector3(-3.0, 0.5, 0.0), mirror, {"env": "cube", "envmap": env_name, "env_uris": env_uris}, ctx)
	var chk := _std(_checker(64, 8, Color(0.8, 0.8, 0.8, 0.5), Color(0.2, 0.25, 0.3, 0.9)))
	_add(sphere, Vector3(-1.8, 0.5, 0.0), chk, {"env": "cube", "envmap": env_name, "env_uris": env_uris}, ctx)
	var bumped := _std(_checker(8, 1, Color(0.7, 0.7, 0.7, 1.0), Color(0.7, 0.7, 0.7, 1.0)))
	_add(sphere, Vector3(-0.6, 0.5, 0.0), bumped, {"bump_uri": "height.png", "bump_scale": 1.0, "bump_is_height": true}, {"base_dir": dir})
	var cyc_tex := ImageTexture.create_from_image(cyc)
	_add(quad, Vector3(0.6, 0.5, 0.0), _std(cyc_tex), {"cycle": Vector3(4, 1, 4.0)}, ctx)
	var glow := _std(_checker(8, 1, Color(0.4, 0.4, 0.4, 1.0), Color(0.4, 0.4, 0.4, 1.0)))
	_add(sphere, Vector3(1.8, 0.5, 0.0), glow, {"illum": Vector3(0.6, 0.3, 0.1)}, ctx)
	var water := _std(_checker(64, 6, Color(0.1, 0.35, 0.5, 1.0), Color(0.15, 0.45, 0.6, 1.0)), Color.WHITE)
	_add(plane, Vector3(3.4, _water_y, 0.0), water, {"water": true, "water_alpha": 0.5}, ctx)
	# Ground and light.
	var ground := MeshInstance3D.new()
	var gp := PlaneMesh.new()
	gp.size = Vector2(14.0, 8.0)
	ground.mesh = gp
	ground.material_override = _std(_checker(64, 16, Color(0.5, 0.5, 0.5, 1.0), Color(0.3, 0.3, 0.3, 1.0)))
	add_child(ground)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-50.0, 30.0, 0.0)
	add_child(sun)
	var omni := OmniLight3D.new()
	omni.position = Vector3(-0.6, 1.6, 1.4)
	omni.omni_range = 5.0
	omni.light_energy = 2.0
	add_child(omni)
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.1, 0.12, 0.16)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.5, 0.5, 0.55)
	env.tonemap_mode = Environment.TONE_MAPPER_AGX
	var we := WorldEnvironment.new()
	we.environment = env
	add_child(we)
	for entry in _entries:
		_surf.configure(entry, _level, 0.5, false)
	var cam := Camera3D.new()
	cam.name = "Camera"
	add_child(cam)
	if _bg == "bump":
		for child in get_children():
			if child is MeshInstance3D or child is Light3D:
				child.queue_free()
		var dome := Image.create(128, 128, false, Image.FORMAT_L8)
		for y in 128:
			for x in 128:
				var r2 := pow((x - 64.0) / 48.0, 2.0) + pow((y - 64.0) / 48.0, 2.0)
				var h := maxf(0.0, 1.0 - r2)
				dome.set_pixel(x, y, Color(h, h, h))
		dome.save_png("%s/dome.png" % dir)
		var quad_mesh := QuadMesh.new()
		quad_mesh.size = Vector2(3.0, 3.0)
		_add(quad_mesh, Vector3.ZERO, _std(_checker(8, 1, Color(0.7, 0.7, 0.7, 1.0), Color(0.7, 0.7, 0.7, 1.0))), {"bump_uri": "dome.png", "bump_scale": 1.0, "bump_is_height": true}, {"base_dir": dir})
		for entry in _entries:
			_surf.configure(entry, _level, 0.1, false)
		var lamp := DirectionalLight3D.new()
		add_child(lamp)
		lamp.look_at_from_position(_lamp, Vector3.ZERO, Vector3.UP if absf(_lamp.y) < 3.0 else Vector3.RIGHT)
		env.ambient_light_color = Color(0.1, 0.1, 0.1)
		cam.position = Vector3(0.0, 0.0, 4.0)
		cam.look_at(Vector3.ZERO)
	elif _bg == "sky":
		_surf.texture_dir = _cache
		for child in get_children():
			if child is MeshInstance3D:
				child.queue_free()
		var sky := _surf.sky_for(_cube)
		env.background_mode = Environment.BG_SKY
		env.sky = sky
		env.tonemap_mode = Environment.TONE_MAPPER_LINEAR
		cam.fov = 100.0
		cam.rotation_degrees = Vector3(_pitch, _yaw, 0.0)
	else:
		cam.position = Vector3(0.0, 1.3, 4.6).rotated(Vector3.UP, deg_to_rad(_yaw))
		cam.look_at(Vector3(0.2, 0.5, 0.0))
		if _cam.size() == 6:
			cam.position = Vector3(_cam[0], _cam[1], _cam[2])
			cam.look_at(Vector3(_cam[3], _cam[4], _cam[5]))
	cam.current = true
	print("surface_look: level %d, cube %s, fix-up %s, stats %s" % [_level, env_name, _fix, _surf.stats])


func _physics_process(_delta: float) -> void:
	_frames += 1
	if _frames == _wait:
		await RenderingServer.frame_post_draw
		var image := get_viewport().get_texture().get_image()
		var err := image.save_png(_out)
		print("surface_look: size=%s err=%d out=%s" % [image.get_size(), err, _out])
		get_tree().quit(0 if err == OK and not _out.is_empty() else 1)

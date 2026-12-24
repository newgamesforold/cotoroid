# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windowed look at swaying and glowing on synthetic geometry. Not a test (a
# headless run has no renderer, so it neither compiles shaders nor draws): hanging banners
# pinned along their top edge, built with the plain material (shaders/model_fx.gdshader),
# the room shader and surface.gdshader (so every shader variant is compiled by the real
# renderer: a SHADER ERROR in the log is a failure), carried left and right and turned by
# their parents; a glowing cube, a fading cube and a pulsing light driven through
# scripts/mesh_fx.gd with a hand-made clip. Writes PNGs under the folder of --out; keep it
# outside the repository.
#   --out=<dir>       where to save (a Windows path, C:/...)
#   --dangly=0|1      the setting (default 1)
#   --shots=a,b,c     frames to save (default 20,50,80,110,140)
extends Node3D

const DANGLY := preload("res://scripts/dangly.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")

var _out := ""
var _shots := [20, 50, 80, 110, 140]
var _frame := 0
var _dangly := DANGLY.new()
var _movers: Array = []
var _fx_root: Node3D
var _camera: Camera3D
var _lighting: Node3D


func _ready() -> void:
	var args := OS.get_cmdline_user_args()
	for arg in args:
		if arg.begins_with("--out="):
			_out = arg.substr(6)
		elif arg.begins_with("--shots="):
			_shots = []
			for part in arg.substr(8).split(","):
				_shots.append(part.to_int())
	_dangly.parse_args(args)
	_build()


func _checker(a: Color, b: Color) -> ImageTexture:
	var img := Image.create(64, 64, true, Image.FORMAT_RGBA8)
	for y in 64:
		for x in 64:
			img.set_pixel(x, y, a if ((x / 8) + (y / 8)) % 2 == 0 else b)
	img.generate_mipmaps()
	return ImageTexture.create_from_image(img)


# A banner `width` wide and 1.5 high hanging from y = 1.5, `rows` x 2 vertices; the weight
# grows from 0 at the top to 1 at the bottom.
func _banner(material: Material, rows := 10) -> ArrayMesh:
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var weights := PackedFloat32Array()
	for r in rows + 1:
		var f := float(r) / rows
		for c in 2:
			vertices.append(Vector3(c * 0.9, 1.5 - 1.5 * f, 0.0))
			normals.append(Vector3.BACK)
			uvs.append(Vector2(c, f))
			weights.append(f)
			weights.append(0.0)
	var uv2 := uvs.duplicate()
	var indices := PackedInt32Array()
	for r in rows:
		var a := r * 2
		indices.append_array([a, a + 1, a + 2, a + 1, a + 3, a + 2])
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_TEX_UV2] = uv2
	arrays[Mesh.ARRAY_CUSTOM0] = weights
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
			Mesh.ARRAY_CUSTOM_RG_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
	mesh.surface_set_material(0, material)
	return mesh


func _banner_node(node_name: String, material: Material, tint: Color) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	mi.name = node_name
	mi.mesh = _banner(material)
	mi.set_meta("extras", {"kotor": {"mesh": {"dangly": {
		"displacement": 0.3, "tightness": 2.0, "period": 2.0, "weight_attribute": "TEXCOORD_2"}}}})
	return mi


func _box_node(node_name: String, material: Material) -> MeshInstance3D:
	var mi := MeshInstance3D.new()
	mi.name = node_name
	var box := BoxMesh.new()
	box.size = Vector3(0.9, 0.9, 0.9)
	box.material = material
	mi.mesh = box
	mi.set_meta("extras", {"kotor": {"mesh": {}}})
	return mi


func _build() -> void:
	var env := Environment.new()
	env.background_mode = Environment.BG_COLOR
	env.background_color = Color(0.10, 0.11, 0.14)
	env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	env.ambient_light_color = Color(0.55, 0.55, 0.6)
	var world_env := WorldEnvironment.new()
	world_env.environment = env
	add_child(world_env)
	_camera = Camera3D.new()
	_camera.current = true
	_camera.position = Vector3(0.0, 1.0, 8.0)
	add_child(_camera)
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-40, 25, 0)
	sun.shadow_enabled = true
	add_child(sun)
	var floor_mesh := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(30, 14)
	floor_mesh.mesh = plane
	floor_mesh.position = Vector3(0, -0.5, -1)
	var floor_mat := StandardMaterial3D.new()
	floor_mat.albedo_color = Color(0.35, 0.35, 0.38)
	floor_mesh.material_override = floor_mat
	add_child(floor_mesh)

	_lighting = AREA_LIGHTING.new()
	add_child(_lighting)
	_lighting.setup(null, _camera, world_env)
	MESH_FX.lighting = _lighting

	_fx_root = Node3D.new()
	_fx_root.name = "Model"
	add_child(_fx_root)

	# Three banners carried by parents that sweep and turn: the plain material, the room shader (a
	# lightmap as the AO texture) and surface.gdshader (a self-illuminated material).
	var tex := _checker(Color(0.85, 0.2, 0.2), Color(0.95, 0.85, 0.3))
	var plain := StandardMaterial3D.new()
	plain.albedo_texture = tex
	plain.cull_mode = BaseMaterial3D.CULL_DISABLED
	var lit := StandardMaterial3D.new()
	lit.albedo_texture = _checker(Color(0.2, 0.5, 0.9), Color(0.9, 0.95, 1.0))
	lit.ao_enabled = true
	lit.ao_texture = _checker(Color(1, 1, 1), Color(0.8, 0.8, 0.8))
	lit.ao_on_uv2 = true
	lit.cull_mode = BaseMaterial3D.CULL_DISABLED
	var fancy := StandardMaterial3D.new()
	fancy.albedo_texture = _checker(Color(0.2, 0.8, 0.4), Color(0.1, 0.4, 0.2))
	fancy.cull_mode = BaseMaterial3D.CULL_DISABLED
	fancy.set_meta("extras", {"kotor": {"bitmap": "fancy", "surface": {"procedure": "cycle"}}})
	var x := -6.0
	for pair in [["Plain", plain], ["Lit", lit], ["Surface", fancy]]:
		var mover := Node3D.new()
		mover.name = "Mover" + pair[0]
		mover.position = Vector3(x, 0, 0)
		_fx_root.add_child(mover)
		mover.add_child(_banner_node(pair[0], pair[1], Color.WHITE))
		_movers.append(mover)
		x += 2.6

	# A glow cube, a fade cube and a pulsing light: a hand-made clip.
	var glow_mat := StandardMaterial3D.new()
	glow_mat.albedo_texture = _checker(Color(0.6, 0.6, 0.65), Color(0.4, 0.4, 0.45))
	_fx_root.add_child(_box_node("Glow", glow_mat))
	(_fx_root.get_node("Glow") as Node3D).position = Vector3(2.0, 0.0, 0.0)
	var fade_mat := StandardMaterial3D.new()
	fade_mat.albedo_texture = _checker(Color(0.8, 0.5, 0.2), Color(0.5, 0.3, 0.1))
	_fx_root.add_child(_box_node("Fader", fade_mat))
	(_fx_root.get_node("Fader") as Node3D).position = Vector3(3.4, 0.0, 0.0)
	var torch := Node3D.new()
	torch.name = "Torch"
	torch.position = Vector3(2.7, 1.4, 1.0)
	torch.set_meta("extras", {"kotor": {"type": "light", "light": {
		"priority": 1, "ambient_only": false, "dynamic_type": 1, "affect_dynamic": true, "shadow": false,
		"fading": false, "color": [1.0, 0.9, 0.7], "radius": 5.0, "multiplier": 1.5}}})
	_fx_root.add_child(torch)

	var track := func(controller: String, columns: int, values: Array) -> Dictionary:
		var times := [0.0, 0.5, 1.0, 1.5, 2.0]
		return {"c": columns, "t": PackedFloat32Array(times), "v": PackedFloat32Array(values)}
	var clip := {"length": 2.0,
		"meshes": {
			"glow": {"selfillumcolor": track.call("selfillumcolor", 3, [0, 0, 0, 0.1, 0.9, 1.0, 0, 0, 0, 1.0, 0.4, 0.1, 0, 0, 0])},
			"fader": {"alpha": track.call("alpha", 1, [1.0, 0.5, 0.15, 0.5, 1.0])},
		},
		"lights": {"torch": {
			"multiplier": track.call("multiplier", 1, [0.4, 2.5, 0.6, 3.0, 0.4]),
			"color": track.call("color", 3, [1, 0.9, 0.7, 1, 0.3, 0.2, 0.3, 0.5, 1, 1, 0.8, 0.5, 1, 0.9, 0.7]),
		}}}
	_fx_root.set_meta(MESH_FX.TRACKS_META, {"pulse": clip})
	_lighting.process_model(_fx_root, {})
	var out := MESH_FX.prepare(_fx_root)
	var bound := MESH_FX.bind(_fx_root)
	print("mesh_fx_look: prepared ", out, " bound ", bound, "; ", MESH_FX.text())
	print("mesh_fx_look: shaders ", _fx_root.find_child("Plain", true, false).mesh.surface_get_material(0).shader != null,
			" lit ", _fx_root.find_child("Lit", true, false).mesh.surface_get_material(0).get_class(),
			" surface ", _fx_root.find_child("Surface", true, false).mesh.surface_get_material(0).get_class())


func _process(_delta: float) -> void:
	var dt := 1.0 / 60.0
	_frame += 1
	var t := float(_frame) * dt
	# The banners are carried left and right, and the middle one is turned.
	for i in _movers.size():
		var mover: Node3D = _movers[i]
		var base_x := -6.0 + 2.6 * i
		mover.position.x = base_x + 0.9 * sin(t * 2.2 + i)
		if i == 1:
			mover.rotation.y = 0.8 * sin(t * 1.7)
	MESH_FX.update(_fx_root, "pulse", fposmod(t, 2.0))
	_lighting.update(dt)
	_dangly.update(get_tree(), _camera, dt, false)
	if _frame in _shots and _out != "":
		var image := get_viewport().get_texture().get_image()
		var path := "%s/mesh_fx_%03d_%s.png" % [_out, _frame, "dangly" if _dangly.enabled else "static"]
		print("mesh_fx_look: ", path, " err=", image.save_png(path), " ", _dangly.text())
	if _frame >= int(_shots.max()) + 2:
		get_tree().quit()

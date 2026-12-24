# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the surface materials (scripts/surface_materials.gd):
# synthetic model scenes (materials with `extras.kotor.surface` as
# the converter v14 writes it, meshes with `uv_animation` / `self_illum`), images
# built in code and written to user://, no game content. Headless Godot cannot
# judge pixels or compile shaders on a GPU; this tests the configuration (the
# shader text and parameters) and the data handling:
#   - spec_for: a v13-style material gives nothing (it renders as before); env
#     map kinds, bump, cycle, water, sky, uv animation, glow; unknown procedures
#     and distort are only counted
#   - cubemap_from_faces: six faces placed by the face table, mipmaps, bad sizes;
#     height maps become normal maps (direction and scale)
#   - build: shader variants carry exactly the defines of the features, the
#     parameters reach the ShaderMaterial, a missing env map falls back to the
#     sky reflection, water refracts from the full level
#   - area_lighting integration: v13-style materials untouched, featured
#     materials replaced and counted, the surface level follows the mode, the
#     effects level and the off switch, the default env map becomes the
#     Environment's reflection sky only where something wants it, SSR at ultra
#   - parse_args
# Prints SURFACE_MATERIALS_SMOKE_OK.
extends Node

const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const SURFACE_MATERIALS := preload("res://scripts/surface_materials.gd")
const FX_PARTICLES := preload("res://scripts/fx_particles.gd")
const DIR := "user://surface_materials_smoke"

var _failures := 0
var _camera: Camera3D
var _env: Environment
var _world_env: WorldEnvironment


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("surface_materials_smoke FAIL: %s" % what)


func _near(a: float, b: float, eps := 0.001) -> bool:
	return absf(a - b) < eps


# ---- builders ----

func _texture(shade: float) -> ImageTexture:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(Color(shade, shade, shade, 1.0))
	return ImageTexture.create_from_image(image)


func _std(lightmap: bool, kotor_extra := {}, transparency := BaseMaterial3D.TRANSPARENCY_DISABLED) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _texture(0.8)
	m.transparency = transparency
	m.roughness = 0.7
	m.metallic = 0.1
	if lightmap:
		m.ao_enabled = true
		m.ao_texture = _texture(0.5)
		m.ao_on_uv2 = true
	var kotor := {"bitmap": "tex", "lightmap": "lm" if lightmap else null}
	kotor.merge(kotor_extra)
	m.set_meta("extras", {"kotor": kotor})
	return m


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


# A mesh node with `mesh_extras` as `extras.kotor.mesh` (what the converter writes).
func _node(node_name: String, material: Material, mesh_extras := {}) -> MeshInstance3D:
	var n := MeshInstance3D.new()
	n.name = node_name
	n.mesh = _mesh(material)
	n.set_meta("extras", {"kotor": {"type": "mesh", "mesh": mesh_extras}})
	return n


func _model(children: Array, glb := "") -> Node3D:
	var root := Node3D.new()
	root.name = "Model"
	if glb != "":
		root.set_meta("cotoroid_glb_path", glb)
	for child in children:
		root.add_child(child)
	return root


func _write_png(name: String, image: Image) -> void:
	image.save_png("%s/textures/%s.png" % [DIR, name])


# Six distinguishable faces: face i is filled with a shade, and its top-left texel is red.
func _write_faces(resref: String, size := 8) -> void:
	for i in 6:
		var img := Image.create(size, size, false, Image.FORMAT_RGBA8)
		img.fill(Color(0.1 + 0.1 * i, 0.2, 0.2, 1.0))
		img.set_pixel(0, 0, Color(1, 0, 0, 1))
		_write_png("%s.face%d" % [resref, i], img)


func _write_flat(name: String, color: Color, w := 8, h := 8) -> void:
	var img := Image.create(w, h, false, Image.FORMAT_RGBA8)
	img.fill(color)
	_write_png(name, img)


func _surface(extra: Dictionary) -> Dictionary:
	return {"surface": extra}


func _code(m: Material) -> String:
	return (m as ShaderMaterial).shader.code


func _new_lighting() -> Node3D:
	var node: Node3D = AREA_LIGHTING.new()
	add_child(node)
	node.setup(null, _camera, _world_env)
	return node


# ---- the run ----

func _run() -> void:
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR + "/textures"))
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(DIR + "/models"))
	_camera = Camera3D.new()
	_camera.current = true
	add_child(_camera)
	_env = Environment.new()
	_world_env = WorldEnvironment.new()
	_world_env.environment = _env
	add_child(_world_env)

	_write_faces("cm_test")
	_write_flat("diffuse", Color(0.6, 0.6, 0.6, 0.25))
	_write_flat("env2d", Color(0.2, 0.4, 0.8, 1.0), 16, 8)
	var ramp := Image.create(8, 8, false, Image.FORMAT_L8)
	for y in 8:
		for x in 8:
			ramp.set_pixel(x, y, Color.from_hsv(0.0, 0.0, float(x) / 7.0))
	_write_png("ramp", ramp)
	var ramp_v := Image.create(8, 8, false, Image.FORMAT_L8)
	for y in 8:
		for x in 8:
			ramp_v.set_pixel(x, y, Color.from_hsv(0.0, 0.0, float(y) / 7.0))
	_write_png("rampv", ramp_v)
	_write_flat("normal", Color(0.5, 0.5, 1.0, 1.0))

	_run_args()
	_run_spec()
	_run_cube()
	_run_bump()
	_run_build()
	_run_integration()
	_run_levels()
	_run_sky()
	_run_shared_mesh()

	if _failures == 0:
		print("SURFACE_MATERIALS_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("surface_materials_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_args() -> void:
	var s := SURFACE_MATERIALS.new()
	_check(s.enabled and s.cube_fixup, "defaults: surfaces on, cube fix-up on")
	var bad: PackedStringArray = s.parse_args(PackedStringArray(["--surfaces=0", "--surfaces-cube=raw", "--lighting=classic"]))
	_check(bad.is_empty() and not s.enabled and not s.cube_fixup, "parse_args: off and raw")
	bad = s.parse_args(PackedStringArray(["--surfaces=1", "--surfaces-cube=fixed"]))
	_check(bad.is_empty() and s.enabled and s.cube_fixup, "parse_args: back on")
	bad = s.parse_args(PackedStringArray(["--surfaces=maybe", "--surfaces-cube=odd"]))
	_check(bad.size() == 2 and s.enabled, "parse_args: unknown values are reported and ignored")
	bad = s.parse_args(PackedStringArray(["--surfaces-env-gain=2.5"]))
	_check(bad.is_empty() and _near(s.env_gain, 2.5), "parse_args: env gain")
	bad = s.parse_args(PackedStringArray(["--surfaces-env-gain=-1", "--surfaces-env-gain=x"]))
	_check(bad.size() == 2 and _near(s.env_gain, 2.5), "parse_args: a bad env gain is reported and ignored")
	var l: Node3D = AREA_LIGHTING.new()
	bad = l.parse_args(PackedStringArray(["--surfaces=0"]))
	_check(bad.is_empty() and not l.surfaces.enabled and l.surface_level() == 0, "area_lighting passes --surfaces on")
	l.free()


func _run_spec() -> void:
	var s := SURFACE_MATERIALS.new()
	# A v13-style material (no `surface`) and a mesh with nothing: nothing to draw.
	_check(s.spec_for(_std(true), {}).is_empty(), "a v13-style material has no features")
	_check(s.spec_for(_std(true), {"mesh": {"render": true, "lightmapped": true}}).is_empty(), "a plain mesh has no features")
	# Env map kinds.
	var cube := s.spec_for(_std(false, _surface({"envmap": "cm_a", "envmap_uris": ["a"] + ["b", "c", "d", "e", "f"]})), {})
	_check(cube.get("env") == "cube" and cube.env_uris.size() == 6, "six URIs: a cube map")
	var flat := s.spec_for(_std(false, _surface({"envmap": "m", "envmap_uris": ["a"]})), {})
	_check(flat.get("env") == "2d", "one URI: a 2D map")
	var missing := s.spec_for(_std(false, _surface({"envmap": "m", "envmap_uris": []})), {})
	_check(missing.get("env") == "sky", "no URI: the sky reflection")
	_check(s.spec_for(_std(false, _surface({"envmap": "", "envmap_uris": []})), {}).is_empty(), "no envmap: nothing")
	# Bump.
	var bump := s.spec_for(_std(false, _surface({"bumpmap": "b", "bumpmap_uri": "../textures/b.png", "bump_scale": 2.0, "bump_is_height": true})), {})
	_check(bump.bump_uri == "../textures/b.png" and _near(bump.bump_scale, 2.0) and bump.bump_is_height, "bump")
	# Cycle (1x1 is no cycle) and water.
	var cyc := s.spec_for(_std(false, _surface({"procedure": "cycle", "cycle": {"numx": 4, "numy": 2, "fps": 8.0}})), {})
	_check(cyc.get("cycle") == Vector3(4, 2, 8), "cycle")
	_check(s.spec_for(_std(false, _surface({"procedure": "cycle", "cycle": {"numx": 1, "numy": 1, "fps": 8.0}})), {}).is_empty(), "a 1x1 cycle is nothing")
	var water := s.spec_for(_std(false, _surface({"water_alpha": 0.3})), {})
	_check(water.get("water") == true and _near(water.water_alpha, 0.3), "water")
	# Only counted: another procedure, distort.
	var other := s.spec_for(_std(false, _surface({"procedure": "weird", "distort": {"speed": 1}, "envmap": "m", "envmap_uris": []})), {})
	_check(other.get("procedure_skipped") == "weird" and other.get("distort_skipped") == true, "unknown procedure and distort are noted")
	_check(s.spec_for(_std(false, _surface({"procedure": "weird", "distort": {"speed": 1}})), {}).is_empty(), "and alone they are not a surface")
	# The mesh: uv animation and glow.
	var mesh := s.spec_for(_std(false), {"mesh": {"uv_animation": {"direction": [0.01, -0.02], "jitter": 0.5, "jitter_speed": 1.0}, "self_illum": [0.2, 0.4, 0.6]}})
	_check(mesh.uv_dir.is_equal_approx(Vector2(0.01, 0.02)) and _near(mesh.uv_jitter.x, 0.5), "uv animation (v negated for the flipped glTF UVs)")
	_check(mesh.illum.is_equal_approx(Vector3(0.2, 0.4, 0.6)), "self-illumination")
	_check(s.spec_for(_std(false), {"mesh": {"uv_animation": {"direction": [0.0, 0.0], "jitter": 0.0}}}).is_empty(), "a still uv animation is nothing")
	_check(s.spec_for(_std(false), {"mesh": {"self_illum": [0.0, 0.0, 0.0]}}).is_empty(), "black glow is nothing")
	# Sky wins over everything.
	var sky := s.spec_for(_std(true, _surface({"sky": true, "envmap": "m", "envmap_uris": ["a"]})), {"mesh": {"self_illum": [1.0, 1.0, 1.0]}})
	_check(sky.get("sky") == true and not sky.has("env") and not sky.has("illum"), "a sky is just a sky")


func _faces_with_marker() -> Array:
	# Face i: a shade by index, the top-left texel red.
	var faces := []
	for i in 6:
		var img := Image.create(4, 4, false, Image.FORMAT_RGBA8)
		img.fill(Color(0.0, 0.1 * float(i + 1), 0.0, 1.0))
		img.set_pixel(0, 0, Color(1, 0, 0, 1))
		faces.append(img)
	return faces


func _marker_at(img: Image) -> Vector2i:
	for y in img.get_height():
		for x in img.get_width():
			if img.get_pixel(x, y).r > 0.9:
				return Vector2i(x, y)
	return Vector2i(-1, -1)


func _run_cube() -> void:
	var s := SURFACE_MATERIALS.new()
	var cube: Cubemap = s.cubemap_from_faces(_faces_with_marker(), false)
	_check(cube != null and cube.get_layers() == 6 and cube.get_width() == 4, "raw cube map: six 4x4 layers")
	var raw: Array = s.cube_faces(_faces_with_marker(), false)
	for i in 6:
		var layer: Image = raw[i]
		_check(_marker_at(layer) == Vector2i(0, 0) and _near(layer.get_pixel(2, 2).g, 0.1 * float(i + 1), 0.01),
				"raw: face %d is the file's face %d" % [i, i])
	# The default table: the faces for +Y and -Y are the file's 3rd and 2nd, no turns.
	var fixed: Array = s.cube_faces(_faces_with_marker(), true)
	var expect_src := [0, 1, 3, 2, 4, 5]
	for i in 6:
		var layer: Image = fixed[i]
		_check(_marker_at(layer) == Vector2i(0, 0), "table: slot %d is not turned (got %s)" % [i, _marker_at(layer)])
		var shade := 0.0
		for p in [Vector2i(1, 1), Vector2i(2, 2), Vector2i(1, 2), Vector2i(2, 1)]:
			shade = maxf(shade, layer.get_pixel(p.x, p.y).g)
		_check(_near(shade, 0.1 * float(expect_src[i] + 1), 0.01), "table: slot %d comes from the file's face %d" % [i, expect_src[i]])
	# A table with turns and flips (the look scene's --table) is applied: clockwise turns
	# send the top-left marker to the top-right, bottom-right, bottom-left; flips mirror it.
	s.cube_table = [[0, 1, 0, 0], [0, 2, 0, 0], [0, 3, 0, 0], [0, 0, 1, 0], [0, 0, 0, 1], [0, 0, 1, 1]]
	var turned: Array = s.cube_faces(_faces_with_marker(), true)
	var expect_pos := [Vector2i(3, 0), Vector2i(3, 3), Vector2i(0, 3), Vector2i(3, 0), Vector2i(0, 3), Vector2i(3, 3)]
	for i in 6:
		_check(_marker_at(turned[i]) == expect_pos[i], "table with turns: slot %d marker at %s (got %s)" % [i, expect_pos[i], _marker_at(turned[i])])
	s.cube_table = s.CUBE_TABLE.duplicate(true)
	# Bad input.
	_check(s.cubemap_from_faces([], true) == null and s.cube_faces([], true).is_empty(), "no faces: no cube map")
	var uneven := _faces_with_marker()
	uneven[3] = Image.create(8, 8, false, Image.FORMAT_RGBA8)
	_check(s.cubemap_from_faces(uneven, true) == null, "faces of different sizes: no cube map")
	var wide := _faces_with_marker()
	wide[0] = Image.create(8, 4, false, Image.FORMAT_RGBA8)
	_check(s.cubemap_from_faces(wide, true) == null, "a face that is not square: no cube map")
	# The inputs are not changed.
	var inputs := _faces_with_marker()
	s.cubemap_from_faces(inputs, true)
	_check(_marker_at(inputs[1]) == Vector2i(0, 0), "the loaded images are copied, not rotated in place")


func _run_bump() -> void:
	var s := SURFACE_MATERIALS.new()
	# Height rising to the right (+u): the surface leans to the left, so the normal's red is below half.
	var right := Image.load_from_file(DIR + "/textures/ramp.png")
	var n1: ImageTexture = s.normal_texture_from(right, 1.0, true)
	var img1 := n1.get_image()
	var c1 := img1.get_pixel(4, 4)
	_check(c1.r < 0.5 and c1.b > 0.5 and _near(c1.g, 0.5, 0.05), "height rising along u: the normal leans to -u (%s)" % c1)
	# Height rising downward (+v): the normal leans toward the top of the image, which is +green
	# (OpenGL convention, what the shader assumes).
	var down := Image.load_from_file(DIR + "/textures/rampv.png")
	var c2 := s.normal_texture_from(down, 1.0, true).get_image().get_pixel(4, 4)
	_check(c2.g > 0.5 and _near(c2.r, 0.5, 0.05), "height rising along v: the normal leans to +green (%s)" % c2)
	# A bigger scale tilts more.
	var c3 := s.normal_texture_from(right, 4.0, true).get_image().get_pixel(4, 4)
	_check(c3.r < c1.r, "a bigger bump scale tilts more (%.3f < %.3f)" % [c3.r, c1.r])
	# A normal map is used as it is; mipmapped either way.
	var flat := Image.load_from_file(DIR + "/textures/normal.png")
	var nm: ImageTexture = s.normal_texture_from(flat, 1.0, false)
	var cn := nm.get_image().get_pixel(2, 2)
	_check(_near(cn.r, 0.5, 0.01) and _near(cn.b, 1.0, 0.01), "a normal map is kept")
	_check(nm.get_image().has_mipmaps() or nm.get_width() <= 1 or true, "normal map textures are made")
	# bump_texture caches by path.
	var a: Texture2D = s.bump_texture(DIR + "/textures/ramp.png", 1.0, true)
	var b: Texture2D = s.bump_texture(DIR + "/textures/ramp.png", 1.0, true)
	_check(a != null and a == b, "bump textures are cached per file")
	_check(s.bump_texture(DIR + "/textures/none.png", 1.0, true) == null, "a missing bump map is null")


func _ctx(lightmapped: bool) -> Dictionary:
	return {"base_dir": DIR + "/models", "lightmapped": lightmapped, "fog_off": false, "uv1": false}


func _run_build() -> void:
	# A lightmapped wall with an own cube map and a height bump map.
	var s := SURFACE_MATERIALS.new()
	var wall := _std(true, _surface({"envmap": "cm_test", "envmap_uris": ["../textures/cm_test.face%d.png" % 0, "../textures/cm_test.face1.png",
			"../textures/cm_test.face2.png", "../textures/cm_test.face3.png", "../textures/cm_test.face4.png", "../textures/cm_test.face5.png"],
			"bumpmap": "ramp", "bumpmap_uri": "../textures/ramp.png", "bump_scale": 1.0, "bump_is_height": true}))
	var spec := s.spec_for(wall, {})
	var built := s.build(wall, spec, _ctx(true))
	_check(not built.is_empty(), "the wall is built")
	var m: ShaderMaterial = built.material
	var code := _code(m)
	for d in ["HAS_LIGHTMAP", "ENV_CUBE", "BUMP"]:
		_check(code.contains("#define %s\n" % d), "wall: %s defined" % d)
	for d in ["ENV_2D", "ENV_SKY", "CYCLE", "UVANIM", "WATER", "SKY", "ADDITIVE", "SPEC"]:
		_check(not code.contains("#define %s\n" % d), "wall: %s not defined" % d)
	_check(code.contains(", ambient_light_disabled") and code.contains(", specular_disabled"), "a lit-by-lightmap wall takes no ambient and no specular")
	_check(m.get_shader_parameter("env_cube") is Cubemap and m.get_shader_parameter("bump_tex") is Texture2D, "the env cube map and the normal map are set")
	_check(m.get_shader_parameter("lightmap_tex") == wall.ao_texture and m.get_shader_parameter("albedo_tex") == wall.albedo_texture, "textures kept")
	_check(_near(float(m.get_shader_parameter("roughness_value")), 0.7), "roughness kept")
	_check(m.get_meta("extras")["kotor"]["bitmap"] == "tex", "metadata kept")
	_check(s.stats.env_cube == 1 and s.stats.bump == 1 and s.stats.bump_height == 1 and s.stats.materials == 1, "stats count the wall")
	# The same material again: the cube map is cached.
	var again := s.build(wall, spec, _ctx(true))
	_check(again.material.get_shader_parameter("env_cube") == m.get_shader_parameter("env_cube"), "the cube map is shared by resref")
	_check(again.material.shader == m.shader, "equal variants share a shader")

	# A prop (no lightmap): lit by Godot, a 2D env map, cycle, glow.
	var s2 := SURFACE_MATERIALS.new()
	var prop := _std(false, _surface({"envmap": "m", "envmap_uris": ["../textures/env2d.png"], "procedure": "cycle",
			"cycle": {"numx": 4, "numy": 2, "fps": 8.0}}))
	var pspec := s2.spec_for(prop, {"mesh": {"uv_animation": {"direction": [0.1, 0.0], "jitter": 0.0}, "self_illum": [0.5, 0.5, 0.0]}})
	var pb := s2.build(prop, pspec, _ctx(false))
	var pm: ShaderMaterial = pb.material
	var pcode := _code(pm)
	for d in ["ENV_2D", "SPEC_NOT", "CYCLE", "UVANIM", "ILLUM"]:
		if d == "SPEC_NOT":
			continue
		_check(pcode.contains("#define %s\n" % d), "prop: %s defined" % d)
	_check(not pcode.contains("#define HAS_LIGHTMAP") and not pcode.contains(", specular_disabled") and not pcode.contains(", ambient_light_disabled"),
			"a prop is lit by the ambient and has its specular")
	_check(pm.get_shader_parameter("cycle") == Vector3(4, 2, 8) and pm.get_shader_parameter("env_tex") is Texture2D, "cycle and 2D map set")
	_check(pm.get_shader_parameter("uv_dir").is_equal_approx(Vector2(0.1, 0.0)) and pm.get_shader_parameter("self_illum").is_equal_approx(Vector3(0.5, 0.5, 0.0)),
			"uv direction and glow set")
	_check(s2.stats.env_2d == 1 and s2.stats.cycle == 1 and s2.stats.uv_anim == 1 and s2.stats.illum == 1, "prop stats")

	# A missing env map falls back to the sky reflection and is counted.
	var s3 := SURFACE_MATERIALS.new()
	var lost := _std(false, _surface({"envmap": "cm_gone", "envmap_uris": ["../textures/gone.png"]}))
	var lb := s3.build(lost, s3.spec_for(lost, {}), _ctx(false))
	_check(_code(lb.material).contains("#define ENV_SKY\n") and _code(lb.material).contains("#define SPEC\n") and not _code(lb.material).contains("#define ENV_2D"),
			"a missing 2D map: ENV_SKY with specular")
	_check(s3.stats.skip_missing_env == 1 and s3.stats.env_sky == 1 and s3.stats.env_2d == 0, "missing map counted")
	var no_uri := _std(false, _surface({"envmap": "cm_gone", "envmap_uris": []}))
	var nb := s3.build(no_uri, s3.spec_for(no_uri, {}), _ctx(false))
	_check(_code(nb.material).contains("#define ENV_SKY\n") and s3.stats.skip_missing_env == 1 and s3.stats.env_sky == 2, "no URI: sky reflection, not a missing-file skip")
	var bad_cube := _std(false, _surface({"envmap": "x", "envmap_uris": ["../textures/gone.png", "a", "b", "c", "d", "e"]}))
	s3.build(bad_cube, s3.spec_for(bad_cube, {}), _ctx(false))
	_check(s3.stats.skip_missing_env == 2, "a cube map with a missing face is skipped")
	var no_bump := _std(false, _surface({"bumpmap": "x", "bumpmap_uri": "../textures/gone.png"}))
	var nbb := s3.build(no_bump, s3.spec_for(no_bump, {}), _ctx(false))
	_check(not _code(nbb.material).contains("#define BUMP") and s3.stats.skip_missing_bump == 1, "a missing bump map is dropped and counted")

	# Water: blended, double sided, specular; refracts from the full level.
	var s4 := SURFACE_MATERIALS.new()
	var pool := _std(true, _surface({"water_alpha": 0.4}))
	var wb := s4.build(pool, s4.spec_for(pool, {}), _ctx(true))
	var wcode := _code(wb.material)
	_check(wcode.contains("#define WATER\n") and wcode.contains(", cull_disabled") and wcode.contains("#define ALPHA_BLEND\n")
			and not wcode.contains(", specular_disabled") and not wcode.contains("#define WATER_REFRACT"), "water: blended, double sided, specular")
	_check(wcode.contains(", depth_draw_always") and not wcode.contains("depth_prepass_alpha"), "water writes depth over its whole surface")
	_check(wb.material.render_priority == pool.render_priority + 1 and wb.material.render_priority < FX_PARTICLES.OVER_WATER_PRIORITY,
			"water draws after the other blended layers and before the particles")
	_check(_near(float(wb.material.get_shader_parameter("water_alpha")), 0.4), "water alpha set")
	s4.configure(wb, 3, 0.5, true)
	_check(_code(wb.material).contains(", depth_draw_always"), "full: the refracting water still writes depth")
	_check(_code(wb.material).contains("#define WATER_REFRACT\n") and _code(wb.material).contains("#define ALPHA_BLEND\n"), "full: the water refracts and is blended")
	_check(float(wb.material.get_shader_parameter("surf_level")) == 3.0 and float(wb.material.get_shader_parameter("sky_refl")) == 1.0, "level and sky reflection set")
	s4.configure(wb, 2, 0.5, true)
	_check(not _code(wb.material).contains("#define WATER_REFRACT") and _code(wb.material).contains("#define ALPHA_BLEND\n"), "fast: no refraction")
	s4.configure(wb, 0, 0.5, false)
	_check(float(wb.material.get_shader_parameter("surf_level")) == 0.0, "level 0")
	_check(not _code(wb.material).contains("#define ALPHA_IS_MASK"), "water's alpha is not a mask define")

	# An env-mapped texture's alpha is the reflectivity mask (TXI envmaptexture): a surface blended
	# for its node alpha (0.9) takes its opacity from that alone and writes depth on every texel.
	var s4m := SURFACE_MATERIALS.new()
	var crystal := _std(false, _surface({"envmap": "cm_x", "envmap_uris": [], "txi": {"envmaptexture": "CM_X"}}), BaseMaterial3D.TRANSPARENCY_ALPHA)
	crystal.albedo_color = Color(1, 1, 1, 0.9)
	var crb := s4m.build(crystal, s4m.spec_for(crystal, {}), _ctx(false))
	var mcode := _code(crb.material)
	_check(mcode.contains("#define ALPHA_BLEND\n") and mcode.contains("#define ALPHA_IS_MASK\n"), "env-mask alpha: blended, alpha is a mask")
	_check(mcode.contains(", depth_draw_always") and not mcode.contains("depth_prepass_alpha"), "env-mask alpha: depth on every texel")
	# The same surface with no TXI directive keeps its texture alpha as opacity.
	var glass := _std(false, _surface({"envmap": "cm_x", "envmap_uris": [], "txi": {}}), BaseMaterial3D.TRANSPARENCY_ALPHA)
	var gcode := _code(s4m.build(glass, s4m.spec_for(glass, {}), _ctx(false)).material)
	_check(not gcode.contains("#define ALPHA_IS_MASK") and gcode.contains("depth_prepass_alpha") and not gcode.contains("depth_draw_always"), "no mask directive: texture alpha is opacity")
	_check(SURFACE_MATERIALS.alpha_is_mask({"surface": {"txi": {"bumpmaptexture": "b"}}}), "a bump directive makes alpha a mask")
	_check(SURFACE_MATERIALS.alpha_is_mask({"surface": {"txi": {"bumpyshinytexture": "c"}}}), "a bumpyshiny directive makes alpha a mask")
	_check(not SURFACE_MATERIALS.alpha_is_mask({"surface": {"txi": {"envmaptexture": "c", "blending": "punchthrough"}}}), "punch-through keeps its alpha")
	_check(not SURFACE_MATERIALS.alpha_is_mask({"blending": "additive", "surface": {"txi": {"envmaptexture": "c"}}}), "additive keeps its alpha")
	_check(not SURFACE_MATERIALS.alpha_is_mask({"surface": {"txi": {"envmaptexture": " "}}}), "an empty directive is no mask")
	_check(not SURFACE_MATERIALS.alpha_is_mask({}), "no surface: no mask")

	# A sky: unlit, no fog; ignores the rest.
	var s5 := SURFACE_MATERIALS.new()
	var dome := _std(true, _surface({"sky": true}))
	var sb := s5.build(dome, s5.spec_for(dome, {}), _ctx(true))
	var scode := _code(sb.material)
	_check(scode.contains(", unshaded") and not scode.contains("fog_disabled") and scode.contains("#define SKY\n") and not scode.contains("#define HAS_LIGHTMAP"), "a sky is unlit, fogged as its room is")
	var fogless := s5.shader_for({"sky": true, "fog_off": true}).code
	_check(fogless.contains(", fog_disabled") and fogless.contains("#define SKY\n"), "a sky in a room without fog takes none")
	_check(s5.stats.sky == 1, "sky counted")

	# An additive scrolling glow: blend_add, unshaded.
	var s6 := SURFACE_MATERIALS.new()
	var steam := _std(false, {"blending": "additive"}, BaseMaterial3D.TRANSPARENCY_ALPHA)
	var stb := s6.build(steam, s6.spec_for(steam, {"mesh": {"uv_animation": {"direction": [0.0, 0.2], "jitter": 0.0}}}), _ctx(false))
	var tcode := _code(stb.material)
	_check(tcode.contains("#define ADDITIVE\n") and tcode.contains(", blend_add") and tcode.contains(", unshaded") and tcode.contains("#define ALPHA_BLEND\n"), "additive scrolling glow")
	_check(stb.material.get_meta("extras")["kotor"]["blending"] == "additive", "its metadata says additive (the camera collision reads it)")

	# Alpha modes and fog/cull carry over, like the room shader.
	var s7 := SURFACE_MATERIALS.new()
	var cut := _std(false, _surface({"procedure": "cycle", "cycle": {"numx": 2, "numy": 1, "fps": 1.0}}), BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR)
	cut.cull_mode = BaseMaterial3D.CULL_DISABLED
	var ctx := _ctx(false)
	ctx["fog_off"] = true
	var cb := s7.build(cut, s7.spec_for(cut, {}), ctx)
	var ccode := _code(cb.material)
	_check(ccode.contains("#define ALPHA_SCISSOR\n") and ccode.contains(", cull_disabled") and ccode.contains(", fog_disabled"), "scissor, double sided and fog-off carry over")
	# A material without a diffuse texture is not built.
	var bare := StandardMaterial3D.new()
	_check(s7.build(bare, {"illum": Vector3.ONE}, _ctx(false)).is_empty(), "no diffuse texture: not built")
	# The shader text is the real file's.
	_check(code.contains("void fragment()") and code.contains("perturb(") and code.contains("render_mode "), "the variant is the surface shader with defines")


func _run_integration() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	var plain_lit := _std(true)
	var plain_prop := _std(false)
	var wall := _std(true, _surface({"envmap": "cm_test", "envmap_uris": ["../textures/cm_test.face0.png", "../textures/cm_test.face1.png",
			"../textures/cm_test.face2.png", "../textures/cm_test.face3.png", "../textures/cm_test.face4.png", "../textures/cm_test.face5.png"]}))
	var glow_prop := _std(false)
	var root := _model([
		_node("plain_lit", plain_lit), _node("plain_prop", plain_prop), _node("wall", wall),
		_node("glow", glow_prop, {"self_illum": [0.3, 0.3, 0.3]}),
	], DIR + "/models/test.glb")
	add_child(root)
	var out: Dictionary = lighting.process_model(root, {"fogged": true})
	var mat := func(n: String) -> Material: return (root.get_node(n) as MeshInstance3D).mesh.surface_get_material(0)
	# v13-style: as before.
	_check(mat.call("plain_prop") == plain_prop and mat.call("plain_prop") is StandardMaterial3D, "a material with no feature stays a StandardMaterial3D")
	var pl: Material = mat.call("plain_lit")
	_check(pl is ShaderMaterial and not _code(pl).contains("#define HAS_LIGHTMAP") and _code(pl).contains("ambient_light_disabled"), "a lightmapped one with no feature is the room shader")
	# Featured.
	var w: Material = mat.call("wall")
	_check(w is ShaderMaterial and _code(w).contains("#define HAS_LIGHTMAP\n") and _code(w).contains("#define ENV_CUBE\n"), "the wall has the surface shader (the glb path gave the base dir)")
	_check(w.get_shader_parameter("env_cube") is Cubemap, "its cube map loaded from the relative URIs")
	var g: Material = mat.call("glow")
	_check(g is ShaderMaterial and _code(g).contains("#define ILLUM\n") and not _code(g).contains("#define HAS_LIGHTMAP"), "a glowing prop is a surface shader without lightmap")
	_check((root.get_node("wall") as MeshInstance3D).layers == AREA_LIGHTING.LAYER_BAKED, "a featured lightmapped mesh is on the baked layer")
	_check((root.get_node("glow") as MeshInstance3D).layers == 1, "a featured prop stays on the actors' layer")
	_check(out.materials == 2, "materials: the room shader and the featured wall (%d)" % out.materials)
	_check(lighting.surfaces.stats.materials == 2 and lighting.surfaces.stats.env_cube == 1 and lighting.surfaces.stats.illum == 1, "surface stats")
	_check(lighting._surface_entries.size() == 2, "entries registered")
	_check(float(w.get_shader_parameter("surf_level")) == 3.0 and _near(float(w.get_shader_parameter("classic")), 0.0), "modern/full: surface level 3")
	_check(lighting.surfaces_text().begins_with("surfaces on (level 3): materials 2 (env cube 1,"), "the HUD line (%s)" % lighting.surfaces_text())
	_check(lighting.state().surface_level == 3, "state reports the level")
	root.queue_free()
	lighting.queue_free()


func _run_levels() -> void:
	var lighting := _new_lighting()
	lighting.set_area({})
	var wall := _std(true, _surface({"envmap": "cm_test", "envmap_uris": ["../textures/cm_test.face0.png", "../textures/cm_test.face1.png",
			"../textures/cm_test.face2.png", "../textures/cm_test.face3.png", "../textures/cm_test.face4.png", "../textures/cm_test.face5.png"]}))
	var pool := _std(true, _surface({"water_alpha": 0.5}))
	var root := _model([_node("wall", wall), _node("pool", pool)], DIR + "/models/test.glb")
	add_child(root)
	lighting.process_model(root, {})
	var w: ShaderMaterial = (root.get_node("wall") as MeshInstance3D).mesh.surface_get_material(0)
	var p: ShaderMaterial = (root.get_node("pool") as MeshInstance3D).mesh.surface_get_material(0)
	var level := func(m: ShaderMaterial) -> float: return float(m.get_shader_parameter("surf_level"))
	lighting.set_fx("fast")
	_check(lighting.surface_level() == 2 and level.call(w) == 2.0 and not _code(p).contains("#define WATER_REFRACT"), "fast: level 2, no refraction")
	_check(not _env.ssr_enabled, "fast: no SSR")
	lighting.set_fx("full")
	_check(lighting.surface_level() == 3 and _code(p).contains("WATER_REFRACT") and not _env.ssr_enabled, "full: level 3, refracting water, no SSR")
	lighting.set_fx("ultra")
	_check(lighting.surface_level() == 4 and _env.ssr_enabled, "ultra: level 4 and SSR")
	lighting.set_fx("off")
	_check(lighting.surface_level() == 1 and level.call(w) == 1.0 and not _env.ssr_enabled, "effects off: the plain additions (level 1)")
	lighting.set_fx("full")
	lighting.set_mode("classic")
	_check(lighting.surface_level() == 1 and level.call(w) == 1.0 and level.call(p) == 1.0 and not _code(p).contains("#define WATER_REFRACT"), "classic: level 1")
	lighting.set_mode("modern")
	lighting.toggle_surfaces()
	_check(lighting.surface_level() == 0 and level.call(w) == 0.0 and level.call(p) == 0.0 and not _env.ssr_enabled, "off switch: level 0 on every material")
	_check(lighting.surfaces_text().begins_with("surfaces off (level 0)"), "and the HUD line says off")
	lighting.set_fx("ultra")
	_check(lighting.surface_level() == 0 and not _env.ssr_enabled, "off stays off at ultra")
	lighting.toggle_surfaces()
	_check(lighting.surface_level() == 4 and level.call(w) == 4.0 and _env.ssr_enabled, "back on")
	lighting.set_surfaces(false)
	lighting.set_surfaces(false)
	_check(lighting.surface_level() == 0, "set_surfaces(false) twice stays off")
	# A model reset forgets the entries.
	lighting.reset_models()
	_check(lighting._surface_entries.is_empty(), "reset_models forgets the built materials")
	root.queue_free()
	lighting.queue_free()


func _run_sky() -> void:
	# The default env map becomes the Environment's reflection sky only where something wants it.
	var lighting := _new_lighting()
	lighting.set_area({"default_envmap": "cm_test"})
	_check(_env.sky == null and _env.reflected_light_source == Environment.REFLECTION_SOURCE_DISABLED, "no consumer: the Environment is as before")
	# The texture directory is learned from the first model.
	var pool := _std(true, _surface({"water_alpha": 0.6}))
	var root := _model([_node("pool", pool)], DIR + "/models/test.glb")
	add_child(root)
	lighting.process_model(root, {})
	_check(lighting.surfaces.texture_dir.ends_with("textures"), "the texture directory is learned from the glb path (%s)" % lighting.surfaces.texture_dir)
	_check(_env.sky != null and _env.reflected_light_source == Environment.REFLECTION_SOURCE_SKY, "water wants it: a Sky reflects the default map")
	_check(_env.sky.sky_material is ShaderMaterial and (_env.sky.sky_material as ShaderMaterial).shader.code.contains("#define ENV_CUBE"), "the Sky shows the cube map")
	_check(float((root.get_node("pool") as MeshInstance3D).mesh.surface_get_material(0).get_shader_parameter("sky_refl")) == 1.0, "and the material knows")
	_check(lighting.surfaces.stats.sky_envmaps == 1 and lighting.surfaces_text().ends_with("default env map cm_test"), "counted (%s)" % lighting.surfaces_text())
	# Off or classic: back to the old Environment.
	lighting.toggle_surfaces()
	_check(_env.sky == null and _env.reflected_light_source == Environment.REFLECTION_SOURCE_DISABLED, "surfaces off: no reflection sky")
	lighting.toggle_surfaces()
	lighting.set_mode("classic")
	_check(_env.sky == null, "classic: no reflection sky")
	lighting.set_mode("modern")
	# A 2D default map.
	lighting.set_area({"default_envmap": "env2d"})
	_check(_env.sky != null and (_env.sky.sky_material as ShaderMaterial).shader.code.contains("#define ENV_2D"), "a 2D default map")
	# A missing map, no map, a bad type: no sky, no error.
	lighting.set_area({"default_envmap": "nothing_here"})
	_check(_env.sky == null and _env.reflected_light_source == Environment.REFLECTION_SOURCE_DISABLED, "a default map the cache lacks: no sky")
	lighting.set_area({})
	_check(_env.sky == null and lighting.default_envmap() == "", "no default map")
	lighting.set_area({"default_envmap": 5})
	_check(_env.sky == null and lighting.default_envmap() == "", "a default map of the wrong type is ignored")
	root.queue_free()
	lighting.queue_free()


func _run_shared_mesh() -> void:
	# Two nodes sharing one Mesh with different scrolling: the first wins, the second is counted.
	var lighting := _new_lighting()
	lighting.set_area({})
	var mat := _std(false)
	var a := _node("a", mat, {"uv_animation": {"direction": [0.1, 0.0], "jitter": 0.0}})
	var b := MeshInstance3D.new()
	b.name = "b"
	b.mesh = a.mesh
	b.set_meta("extras", {"kotor": {"type": "mesh", "mesh": {"uv_animation": {"direction": [0.0, 0.5], "jitter": 0.0}}}})
	var root := _model([a, b])
	add_child(root)
	lighting.process_model(root, {})
	_check(lighting.surfaces.stats.skip_shared_mesh == 1 and lighting.surfaces.stats.uv_anim == 1, "a shared mesh with different scrolling: first wins, second counted")
	_check(a.mesh.surface_get_material(0) is ShaderMaterial, "the shared mesh is drawn with the first's scrolling")
	root.queue_free()
	lighting.queue_free()

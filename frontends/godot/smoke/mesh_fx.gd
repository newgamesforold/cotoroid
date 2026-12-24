# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of swaying and glowing (scripts/dangly.gd, scripts/mesh_fx.gd,
# shaders/model_fx.gdshader): a synthetic glTF built in code, as the
# converter (version 15) writes one (TEXCOORD_2 weights, danglymesh extras, the clips'
# mesh_tracks and light_tracks), loaded through Godot's own importer; no game content.
# Headless Godot draws nothing, so this tests what is decided on the CPU and what the
# shaders must parse to:
#   - the importer puts TEXCOORD_2 in the mesh's CUSTOM0 (weights 0 pinned, 1 free)
#   - a danglymesh's StandardMaterial3D becomes a ShaderMaterial of model_fx.gdshader
#     (the diffuse texture, colour, cull and alpha mode kept, the metadata kept, the
#     `albedo_tex` uniform the armour bodies set); a material with features the converter
#     never writes is left alone and counted; one of ours (the room shader) keeps its
#     object and takes `#define FX`; every shader variant parses
#   - a danglymesh joins the sway group; a mesh without the weights does not (counted static)
#   - the spring: a parent that accelerates leaves the free end behind (the offset opposes the
#     acceleration), the offset never exceeds `displacement`, it settles when the parent stops,
#     it stops with the world's clock, resets on a teleport, rests beyond the distance limit and
#     with the switch off; the offset is passed in the mesh's own space (a rotated parent) as
#     the instance uniform `fx_sway`
#   - mesh tracks: the glow colour and the alpha follow the clip, an opaque material is drawn
#     through its blended twin only while the alpha is below 1, a masked one cannot fade
#     (counted), an armour copy of a faded material is not disturbed
#   - light tracks: the OmniLight3D's colour, range and energy follow the clip, and are back to
#     the node's own when the clip does not key it
#   - an ordinary blended material writes depth (a pre-pass), additive and decal ones do not
#   - --tracks=0 and --dangly=0 and --dangly-gain
# Prints MESH_FX_SMOKE_OK.
extends Node

const DANGLY := preload("res://scripts/dangly.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const AREA_LIGHTING := preload("res://scripts/area_lighting.gd")
const ARMOUR_BODIES := preload("res://scripts/armour_bodies.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")

const DISPLACEMENT := 0.12

var _failures := 0
var _camera: Camera3D
var _world_env: WorldEnvironment
var _lighting: Node3D


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("mesh_fx_smoke FAIL: %s" % what)


func _near(a: float, b: float, eps := 0.001) -> bool:
	return absf(a - b) < eps


# ---- the synthetic glTF ----

func _gltf() -> Dictionary:
	# Mesh 0: a strip that hangs from y = 1 (pinned, weight 0) to y = 0 (free, weight 1).
	# Mesh 1: the same without the weights.
	var pos := PackedFloat32Array([0, 1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0])
	var nor := PackedFloat32Array([0, 0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1])
	var uv := PackedFloat32Array([0, 0, 1, 0, 1, 1, 0, 1])
	var weights := PackedFloat32Array([0, 0, 0, 0, 1, 0, 1, 0])
	var order := [0, 1, 2, 0, 2, 3]
	var idx := PackedByteArray()
	idx.resize(12)
	for i in order.size():
		idx.encode_u16(i * 2, order[i])
	var buf := PackedByteArray()
	buf.append_array(pos.to_byte_array())      # 0   48
	buf.append_array(nor.to_byte_array())      # 48  48
	buf.append_array(uv.to_byte_array())       # 96  32
	buf.append_array(weights.to_byte_array())  # 128 32
	buf.append_array(idx)                      # 160 12
	var dangly := {"displacement": DISPLACEMENT, "tightness": 2.0, "period": 1.5, "constraints": 4,
		"weight_attribute": "TEXCOORD_2", "max_constraint": 1.0}
	var static_dangly := {"displacement": DISPLACEMENT, "tightness": 2.0, "period": 1.5, "constraints": 2, "max_constraint": 1.0}
	var light := {
		"priority": 1, "ambient_only": false, "dynamic_type": 1, "affect_dynamic": true, "shadow": false,
		"flare": false, "fading": false, "flare_radius": 0.0, "flare_textures": [],
		"color": [1.0, 0.5, 0.25], "radius": 6.0, "multiplier": 2.0,
	}
	var pulse := {"kotor": {"length": 1.0,
		"mesh_tracks": [
			{"node": 3, "name": "glow", "controller": "selfillumcolor", "columns": 3, "times": [0.0, 1.0], "values": [0.0, 0.0, 0.0, 1.0, 0.5, 0.0]},
			{"node": 4, "name": "fader", "controller": "alpha", "columns": 1, "times": [0.0, 1.0], "values": [1.0, 0.0]},
			{"node": 5, "name": "masked", "controller": "alpha", "columns": 1, "times": [0.0, 1.0], "values": [1.0, 0.0]},
		],
		"light_tracks": [
			{"node": 6, "name": "torch", "controller": "multiplier", "columns": 1, "times": [0.0, 1.0], "values": [1.0, 3.0]},
			{"node": 6, "name": "torch", "controller": "radius", "columns": 1, "times": [0.0, 1.0], "values": [2.0, 8.0]},
			{"node": 6, "name": "torch", "controller": "color", "columns": 3, "times": [0.0, 1.0], "values": [1.0, 0.0, 0.0, 0.0, 0.0, 1.0]},
		]}}
	return {
		"asset": {"version": "2.0"},
		"scene": 0, "scenes": [{"nodes": [0]}],
		"nodes": [
			{"name": "Root", "children": [1, 3, 4, 5, 6, 7]},
			{"name": "Hang", "children": [2]},
			{"name": "Hair", "mesh": 0, "extras": {"kotor": {"mesh": {"dangly": dangly}}}},
			{"name": "Glow", "mesh": 1, "extras": {"kotor": {"mesh": {}}}},
			{"name": "Fader", "mesh": 1, "extras": {"kotor": {"mesh": {}}}},
			{"name": "Masked", "mesh": 1, "extras": {"kotor": {"mesh": {}}}},
			{"name": "Torch", "extras": {"kotor": {"type": "light", "light": light}}},
			{"name": "Cloth", "mesh": 2, "extras": {"kotor": {"mesh": {"dangly": static_dangly}}}},
		],
		"meshes": [
			{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "TEXCOORD_2": 3}, "indices": 4, "material": 0}]},
			{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 4, "material": 1}]},
			{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "indices": 4, "material": 0}]},
		],
		"materials": [
			{"name": "hair", "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.6, 0.4, 1.0], "metallicFactor": 0.0, "roughnessFactor": 1.0},
				"doubleSided": true, "extras": {"kotor": {"bitmap": "hair"}}},
			{"name": "plain", "pbrMetallicRoughness": {"baseColorFactor": [1, 1, 1, 1], "metallicFactor": 0.0, "roughnessFactor": 1.0},
				"extras": {"kotor": {"bitmap": "plain"}}},
		],
		"animations": [{"name": "pulse", "channels": [], "samplers": [], "extras": pulse}],
		"buffers": [{"byteLength": buf.size(), "uri": "data:application/octet-stream;base64," + Marshalls.raw_to_base64(buf)}],
		"bufferViews": [
			{"buffer": 0, "byteOffset": 0, "byteLength": 48, "target": 34962},
			{"buffer": 0, "byteOffset": 48, "byteLength": 48, "target": 34962},
			{"buffer": 0, "byteOffset": 96, "byteLength": 32, "target": 34962},
			{"buffer": 0, "byteOffset": 128, "byteLength": 32, "target": 34962},
			{"buffer": 0, "byteOffset": 160, "byteLength": 12, "target": 34963},
		],
		"accessors": [
			{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
			{"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
			{"bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2"},
			{"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC2"},
			{"bufferView": 4, "componentType": 5123, "count": 6, "type": "SCALAR"},
		],
	}


# The model as module.gd builds a template: tracks, then the lighting, then MESH_FX.
func _build() -> Node3D:
	var doc := GLTFDocument.new()
	var state := GLTFState.new()
	var err := doc.append_from_buffer(JSON.stringify(_gltf()).to_utf8_buffer(), "", state)
	_check(err == OK, "the synthetic glTF loads (%d)" % err)
	var root := doc.generate_scene(state) as Node3D
	if OS.get_environment("MFX_DEBUG") != "":
		root.print_tree_pretty()
	root.set_meta(MESH_FX.TRACKS_META, MESH_FX.read_tracks(state))
	_lighting.process_model(root, {})
	MESH_FX.prepare(root)
	return root


func _mesh(root: Node, node_name: String) -> MeshInstance3D:
	return root.find_child(node_name, true, false) as MeshInstance3D


func _code(m: Material) -> String:
	return (m as ShaderMaterial).shader.code if m is ShaderMaterial and (m as ShaderMaterial).shader != null else ""


func _parses(m: Material) -> bool:
	# The dummy renderer of a headless run neither compiles shaders nor lists their uniforms, so
	# this only checks that the code declares what the scripts set; a windowed run
	# (smoke/mesh_fx_look.tscn) is where Godot compiles them.
	return _code(m).contains("albedo_tex")


# ---- the run ----

func _run() -> void:
	_camera = Camera3D.new()
	_camera.current = true
	add_child(_camera)
	_world_env = WorldEnvironment.new()
	_world_env.environment = Environment.new()
	add_child(_world_env)
	_lighting = AREA_LIGHTING.new()
	add_child(_lighting)
	_lighting.setup(null, _camera, _world_env)
	MESH_FX.lighting = _lighting
	MESH_FX.tracks_enabled = true

	_run_import_and_materials()
	_run_other_shaders()
	_run_blend_depth()
	_run_holo_figure()
	await _run_spring()
	_run_dangly_switches()
	await _run_tracks()

	if _failures == 0:
		print("MESH_FX_SMOKE_OK")
		get_tree().quit(0)
	else:
		printerr("mesh_fx_smoke: %d failure(s)" % _failures)
		get_tree().quit(1)


func _run_import_and_materials() -> void:
	var before := MESH_FX.stats.duplicate()
	var root := _build()
	add_child(root)
	var hair := _mesh(root, "Hair")
	_check(hair != null and hair.mesh != null, "the importer made the hair mesh")
	var fmt: int = hair.mesh.surface_get_format(0)
	_check((fmt & Mesh.ARRAY_FORMAT_CUSTOM0) != 0, "TEXCOORD_2 is in the mesh's CUSTOM0 (format %d)" % fmt)
	var arrays := hair.mesh.surface_get_arrays(0)
	var custom: Variant = arrays[Mesh.ARRAY_CUSTOM0]
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	_check(custom is PackedFloat32Array and custom.size() >= vertices.size() * 2, "CUSTOM0 holds two floats per vertex")
	if custom is PackedFloat32Array:
		var pinned := 0.0
		var free := 0.0
		for i in vertices.size():
			var w: float = custom[i * (custom.size() / vertices.size())]
			if vertices[i].y > 0.5:
				pinned = maxf(pinned, w)
			else:
				free = maxf(free, w)
		_check(pinned == 0.0 and free == 1.0, "pinned vertices have weight 0, free ones 1 (%s, %s)" % [pinned, free])
	_check((_mesh(root, "Glow").mesh.surface_get_format(0) & Mesh.ARRAY_FORMAT_CUSTOM0) == 0, "a mesh without TEXCOORD_2 has no CUSTOM0")

	var m := hair.mesh.surface_get_material(0)
	_check(m is ShaderMaterial, "the hair's StandardMaterial3D became a ShaderMaterial")
	var code := _code(m)
	_check(code.contains("#define FX
") and code.contains("cull_disabled") and not code.contains("ALPHA_BLEND\n"), "double-sided, opaque variant")
	_check(code.contains("model_fx.gdshaderinc") or code.contains("fx_displace") or code.contains("CUSTOM0"), "the shader displaces the vertices")
	_check(_parses(m), "the shader, with its include, parses")
	var tint: Color = (m as ShaderMaterial).get_shader_parameter("albedo_color")
	var expect := Color(0.8, 0.6, 0.4).linear_to_srgb()
	_check(_near(tint.r, expect.r) and _near(tint.g, expect.g) and _near(tint.b, expect.b), "the colour is kept")
	_check(m.get_meta("extras")["kotor"]["bitmap"] == "hair", "the converter's metadata is kept")
	_check(code.contains("uniform sampler2D albedo_tex") and code.contains("uniform vec4 albedo_color"), "albedo_tex and albedo_color are uniforms")

	_check(hair.is_in_group(DANGLY.GROUP), "the danglymesh is in the sway group")
	var info: Dictionary = hair.get_meta(MESH_FX.FX_META)
	var anchor: Vector3 = info["dangly"]["anchor"]
	_check(_near(anchor.y, 0.0) and anchor.x > 0.0 and anchor.x < 1.0, "the anchor is the centroid of the free vertices (%s)" % anchor)
	var cloth := _mesh(root, "Cloth")
	_check(not cloth.is_in_group(DANGLY.GROUP) and not cloth.has_meta(MESH_FX.FX_META), "a danglymesh without weights stays as authored")
	_check(not _mesh(root, "Glow").is_in_group(DANGLY.GROUP), "a plain mesh is not in the sway group")
	_check(MESH_FX.stats.dangly - before.dangly == 2 and MESH_FX.stats.dangly_weighted - before.dangly_weighted == 1
			and MESH_FX.stats.dangly_static - before.dangly_static == 1, "stats: two dangly meshes, one weighted, one static")
	# An instance (module.gd duplicates the template; armour_bodies.gd builds a swapped-in body
	# the same way): the mesh is in the sway group, with the same shared material.
	var copy := root.duplicate() as Node3D
	add_child(copy)
	var copy_hair := _mesh(copy, "Hair")
	_check(copy_hair.is_in_group(DANGLY.GROUP) and copy_hair.has_meta(MESH_FX.FX_META), "a duplicate of the template sways too")
	_check(copy_hair.mesh.surface_get_material(0) == hair.mesh.surface_get_material(0), "...and shares the material")
	copy.queue_free()
	root.queue_free()

	# A material with a feature the converter never writes is left alone.
	var odd := StandardMaterial3D.new()
	odd.normal_enabled = true
	_check(MESH_FX._fx_material(odd) == null, "a normal-mapped material is unsupported")
	var hold := StandardMaterial3D.new()
	hold.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	hold.alpha_scissor_threshold = 0.3
	var made := MESH_FX._fx_material(hold)
	_check(made is ShaderMaterial and _code(made).contains("#define ALPHA_SCISSOR") and _parses(made), "scissor variant parses")
	_check(_near((made as ShaderMaterial).get_shader_parameter("scissor_threshold"), 0.3), "scissor threshold kept")
	var add := StandardMaterial3D.new()
	add.set_meta("extras", {"kotor": {"blending": "additive"}})
	made = MESH_FX._fx_material(add)
	_check(_code(made).contains("blend_add") and _code(made).contains("unshaded") and _parses(made), "additive variant: blend_add, unshaded")
	var blend := StandardMaterial3D.new()
	blend.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	blend.disable_fog = true
	made = MESH_FX._fx_material(blend)
	_check(_code(made).contains("#define ALPHA_BLEND") and _code(made).contains("fog_disabled") and _parses(made), "blend variant: fog disabled")
	_check(_code(MESH_FX._fx_material(StandardMaterial3D.new())) == _code(MESH_FX._fx_material(StandardMaterial3D.new())),
			"equal materials share a shader")


# The shaders of ours take the FX define in place (their object stays), and parse with it.
func _run_other_shaders() -> void:
	var root := Node3D.new()
	var tex := ImageTexture.create_from_image(_flat(0.7))
	var lit := StandardMaterial3D.new()
	lit.albedo_texture = tex
	lit.ao_enabled = true
	lit.ao_texture = ImageTexture.create_from_image(_flat(0.5))
	lit.ao_on_uv2 = true
	root.add_child(_code_mesh("Lit", lit, {"mesh": {"dangly": {"displacement": 0.1, "tightness": 1.0, "period": 1.0, "weight_attribute": "TEXCOORD_2"}}}, true))
	add_child(root)
	_lighting.process_model(root, {})
	var shown := _mesh(root, "Lit").mesh.surface_get_material(0)
	_check(shown is ShaderMaterial and not _code(shown).contains("#define FX
"), "a lightmapped material is the room shader before MESH_FX")
	MESH_FX.prepare(root)
	var after := _mesh(root, "Lit").mesh.surface_get_material(0)
	_check(after == shown, "the room shader's material keeps its object")
	_check(_code(after).begins_with("#define FX\n") and _parses(after), "the room shader takes #define FX and parses")
	_check(_mesh(root, "Lit").is_in_group(DANGLY.GROUP), "a mesh built from arrays with CUSTOM0 sways")
	var twin := MESH_FX._twin_of(after)
	_check(twin != null and twin != after and _code(twin).contains("#define FX_BLEND") and _parses(twin), "an opaque room material has a blended twin")
	_check(MESH_FX._twin_of(after) == twin, "the twin is made once")
	# surface.gdshader.
	var surf := ShaderMaterial.new()
	var base: Shader = load("res://shaders/surface.gdshader")
	var shader := Shader.new()
	shader.code = base.code
	surf.shader = shader
	var fx := MESH_FX._fx_shader(shader, false)
	_check(fx != null and fx.code.begins_with("#define FX\n"), "surface.gdshader takes #define FX")
	var probe := ShaderMaterial.new()
	probe.shader = fx
	var fx_blend := MESH_FX._fx_shader(shader, true)
	_check(fx_blend != null and fx_blend.code.begins_with("#define FX
#define FX_BLEND
") or fx_blend.code.begins_with("#define FX_BLEND
"), "...and FX_BLEND for the twin")
	_check(MESH_FX.keep_fx(probe, shader) == shader, "keep_fx leaves a material that is not marked")
	probe.set_meta("cotoroid_fx", true)
	_check(MESH_FX.keep_fx(probe, shader) == fx, "keep_fx re-applies FX to a marked material")
	_check(MESH_FX._fx_shader(Shader.new(), false) == null, "a shader without the FX parts is refused")
	root.queue_free()


# An ordinary blended material writes depth where it is opaque: the fix-ups
# give it a depth pre-pass, and a swaying mesh's shader takes depth_prepass_alpha, whichever
# ran first. Additive, decal (double-sided) and hologram materials are left as they were.
func _run_blend_depth() -> void:
	var tex := ImageTexture.create_from_image(_flat(0.6))
	var plain := func(extra: Dictionary) -> StandardMaterial3D:
		var m := StandardMaterial3D.new()
		m.albedo_texture = tex
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		m.set_meta("extras", {"kotor": extra})
		return m
	var hair: StandardMaterial3D = plain.call({})
	var glow: StandardMaterial3D = plain.call({"blending": "additive"})
	var decal: StandardMaterial3D = plain.call({})
	decal.cull_mode = BaseMaterial3D.CULL_DISABLED
	_check(FIXUPS.blend_writes_depth(hair), "an ordinary blended material should write depth")
	_check(not FIXUPS.blend_writes_depth(glow), "an additive one does not")
	_check(not FIXUPS.blend_writes_depth(decal), "a double-sided decal does not")
	# mesh_fx first (as creature_model.gd does), then the fix-ups.
	var root := Node3D.new()
	var weights := {"mesh": {"dangly": {"displacement": 0.1, "tightness": 1.0, "period": 1.0, "weight_attribute": "TEXCOORD_2"}}}
	root.add_child(_code_mesh("Hair", hair, weights, true))
	root.add_child(_code_mesh("Glow", glow, weights, true))
	root.add_child(_code_mesh("Head", hair, {}, false))
	root.add_child(_code_mesh("GlowStill", glow, {}, false))
	add_child(root)
	MESH_FX.prepare(root)
	var hair_shown := _mesh(root, "Hair").mesh.surface_get_material(0)
	var glow_shown := _mesh(root, "Glow").mesh.surface_get_material(0)
	_check(hair_shown is ShaderMaterial and _code(hair_shown).contains("depth_prepass_alpha") and _parses(hair_shown),
			"a swaying blended mesh's shader writes depth (depth_prepass_alpha) and parses")
	_check(glow_shown is ShaderMaterial and not _code(glow_shown).contains("depth_prepass_alpha"), "an additive swaying mesh's does not")
	FIXUPS.apply(root)
	_check(hair.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS, "the fix-ups give the head's blended material a depth pre-pass")
	_check(glow.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA and glow.blend_mode == BaseMaterial3D.BLEND_MODE_ADD, "an additive one stays additive with no pre-pass")
	_check(not FIXUPS.blend_writes_depth(hair), "the rule does not apply twice")
	# The fix-ups first, then mesh_fx: the pre-pass carries over.
	var later: StandardMaterial3D = plain.call({})
	FIXUPS.apply(_code_mesh("Later", later, {}, false))
	var made: Variant = MESH_FX._from_standard(later)
	_check(made is ShaderMaterial and _code(made).contains("depth_prepass_alpha"), "a material fixed first keeps its pre-pass in the shader")
	var holo: Variant = MESH_FX._from_standard(plain.call({}), true)
	_check(holo is ShaderMaterial and not _code(holo).contains("depth_prepass_alpha"), "a hologram takes no pre-pass")
	root.queue_free()


# A hologram figure shows its front surface only: the head (not skinned) takes the depth pass with the body,
# so the eyeballs behind the face do not show through. A lone unskinned hologram sheet takes none.
func _run_holo_figure() -> void:
	var tex := ImageTexture.create_from_image(_flat(0.6))
	var glass := func() -> StandardMaterial3D:
		var m := StandardMaterial3D.new()
		m.albedo_texture = tex
		m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		m.set_meta("extras", {"kotor": {}})
		return m
	var keyed := {"alpha": {"c": 1, "t": PackedFloat32Array([0.0, 1.0]), "v": PackedFloat32Array([1.0, 1.0])}}
	var figure := Node3D.new()
	figure.add_child(_code_mesh("Body", glass.call(), {}, true))
	figure.add_child(_code_mesh("Head", glass.call(), {}, false))
	figure.set_meta(MESH_FX.TRACKS_META, {"idle": {"length": 1.0, "meshes": {"body": keyed, "head": keyed}, "lights": {}}})
	var sheet := Node3D.new()
	sheet.add_child(_code_mesh("Field", glass.call(), {}, false))
	sheet.set_meta(MESH_FX.TRACKS_META, {"idle": {"length": 1.0, "meshes": {"field": keyed}, "lights": {}}})
	add_child(figure)
	add_child(sheet)
	MESH_FX.prepare(figure)
	MESH_FX.prepare(sheet)
	var head: Variant = _mesh(figure, "Head").mesh.surface_get_material(0)
	var body: Variant = _mesh(figure, "Body").mesh.surface_get_material(0)
	var field: Variant = _mesh(sheet, "Field").mesh.surface_get_material(0)
	_check(body is ShaderMaterial and body.next_pass != null, "a hologram body shows its front surface only")
	_check(head is ShaderMaterial and head.next_pass != null, "a hologram figure's unskinned head shows its front surface only too")
	_check(field is ShaderMaterial and field.next_pass == null, "a hologram sheet with no skinned body is left as it was")
	figure.queue_free()
	sheet.queue_free()


func _flat(shade: float) -> Image:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(Color(shade, shade, shade, 1.0))
	return image


# A mesh node from arrays with the weights in CUSTOM0 (two floats: the flag is RG_FLOAT).
func _code_mesh(node_name: String, material: Material, kotor: Dictionary, weights: bool) -> MeshInstance3D:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 1, 0), Vector3(1, 1, 0), Vector3(0, 0, 0)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.BACK, Vector3.BACK, Vector3.BACK])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	arrays[Mesh.ARRAY_TEX_UV2] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	var flags := 0
	if weights:
		arrays[Mesh.ARRAY_CUSTOM0] = PackedFloat32Array([0, 0, 0, 0, 1, 0])
		flags = Mesh.ARRAY_CUSTOM_RG_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {}, flags)
	mesh.surface_set_material(0, material)
	var n := MeshInstance3D.new()
	n.name = node_name
	n.mesh = mesh
	n.set_meta("extras", {"kotor": kotor})
	return n


func _frames(dangly, parent: Node3D, count: int, step: Vector3, accel: Vector3, dt := 1.0 / 60.0) -> Array:
	var worst := 0.0
	var min_x := 0.0
	var max_x := 0.0
	var vel := step
	for i in count:
		vel += accel * dt
		parent.position += vel * dt
		dangly.update(get_tree(), _camera, dt, false)
		var d: Vector3 = dangly.offset_of(_mesh(parent, "Hair"))
		worst = maxf(worst, d.length())
		min_x = minf(min_x, d.x)
		max_x = maxf(max_x, d.x)
	return [worst, min_x, max_x, vel]


func _run_spring() -> void:
	var root := _build()
	root.position = Vector3(0, 0, -3)
	add_child(root)
	var hang := root.find_child("Hang", true, false) as Node3D
	var hair := _mesh(root, "Hair")
	var dangly := DANGLY.new()
	await get_tree().process_frame
	dangly.update(get_tree(), _camera, 1.0 / 60.0, false)
	_check(dangly.stats.meshes >= 1, "the sway group has the mesh")
	_check(dangly.sent_of(hair).w == 1.0, "a mesh in range is sent as swaying")
	var sway: Variant = hair.get_instance_shader_parameter("fx_sway")
	_check(sway is Vector4 and sway.w == 1.0, "the instance uniform fx_sway is set (%s)" % [sway])
	# Accelerate the parent along +x: the free end is left behind (offset along -x).
	var run := _frames(dangly, hang, 40, Vector3.ZERO, Vector3(8, 0, 0))
	_check(run[1] < -0.003, "the free end lags behind an accelerating parent (min x %s)" % run[1])
	_check(run[0] <= DISPLACEMENT * DANGLY.DEFAULT_GAIN + 0.0005, "the offset never exceeds displacement (%s)" % run[0])
	# A violent acceleration is clamped.
	var hit := _frames(dangly, hang, 10, Vector3.ZERO, Vector3(120, 0, 0))
	_check(hit[0] <= DISPLACEMENT * DANGLY.DEFAULT_GAIN + 0.0005, "a violent move stays within displacement (%s)" % hit[0])
	_check(dangly.flutter_of(hair).x > 0.0, "a swinging mesh flutters (%s)" % dangly.flutter_of(hair).x)
	# Stop: it settles to rest, with no idle wind or flutter left.
	hang.position = hang.position
	var rest := _frames(dangly, hang, 360, Vector3.ZERO, Vector3.ZERO)
	var still: Vector3 = dangly.offset_of(hair)
	_check(still.length() < DISPLACEMENT * 0.5, "the offset settles when the parent stops (%s)" % still.length())
	_check(still.length() < 0.0002, "a mesh whose parent stands still comes to rest (%s)" % still.length())
	_check(dangly.flutter_of(hair).x == 0.0, "a mesh at rest does not flutter (%s)" % dangly.flutter_of(hair).x)
	# And stays at rest: a further second changes nothing that can be seen.
	var later := _frames(dangly, hang, 60, Vector3.ZERO, Vector3.ZERO)
	_check(later[0] < 0.0002, "a still mesh stays still (%s)" % later[0])
	_check(rest[0] <= DISPLACEMENT * DANGLY.DEFAULT_GAIN + 0.0005, "...without overshooting the limit")
	# In the mesh's own space: turn the parent half a turn; the sent offset is the local one.
	hang.position = Vector3.ZERO
	await get_tree().process_frame
	_frames(dangly, hang, 20, Vector3.ZERO, Vector3(4, 0, 0))
	_check(dangly.offset_of(hair).length() > 0.002, "there is an offset to turn")
	hair.position.x = 1.0
	hair.rotation.y = PI
	dangly.update(get_tree(), _camera, 1.0 / 60.0, true)
	var world_d: Vector3 = dangly.offset_of(hair)
	var sent: Vector4 = dangly.sent_of(hair)
	var local := hair.global_transform.basis.inverse() * world_d
	_check(_near(sent.x, local.x, 0.003) and _near(sent.z, local.z, 0.003), "the offset is passed in the mesh's own space")
	hair.position.x = 0.0
	hair.rotation.y = 0.0
	# Held clock: nothing moves.
	var held_before: Vector3 = dangly.offset_of(hair)
	hang.position += Vector3(1.0, 0, 0)
	dangly.update(get_tree(), _camera, 1.0 / 60.0, true)
	_check(dangly.offset_of(hair) == held_before, "the springs stop while the clock is held")
	# Teleport: no swing.
	_frames(dangly, hang, 10, Vector3.ZERO, Vector3(8, 0, 0))
	hang.position += Vector3(30, 0, 0)
	dangly.update(get_tree(), _camera, 1.0 / 60.0, false)
	_check(dangly.offset_of(hair).length() < 0.0001, "a jump of the anchor resets the spring")
	# Far from the camera: at rest.
	_camera.position = Vector3(500, 0, 0)
	dangly.update(get_tree(), _camera, 1.0 / 60.0, false)
	var far: Variant = hair.get_instance_shader_parameter("fx_sway")
	_check(far is Vector4 and far.w == 0.0 and dangly.stats.far >= 1, "a mesh beyond the distance limit stands still")
	_camera.position = Vector3.ZERO
	# The gain scales the limit.
	var strong := DANGLY.new()
	strong.parse_args(PackedStringArray(["--dangly-gain=0.5"]))
	_check(_near(strong.gain, 0.5), "--dangly-gain")
	_check(_near(DANGLY.spring_for(0.1, 1.0, 1.0, 0.5).radius, 0.05), "the limit is displacement x gain")
	_check(DANGLY.spring_for(10.0, 1.0, 1.0, 1.0).radius <= DANGLY.MAX_RADIUS, "the limit is capped")
	root.queue_free()
	await get_tree().process_frame


func _run_dangly_switches() -> void:
	var d := DANGLY.new()
	_check(d.enabled and _near(d.gain, DANGLY.DEFAULT_GAIN), "defaults: on, the default gain")
	var rest := d.parse_args(PackedStringArray(["--dangly=0", "--other"]))
	_check(not d.enabled and rest == PackedStringArray(["--other"]), "--dangly=0")
	d.parse_args(PackedStringArray(["--dangly=1"]))
	_check(d.enabled, "--dangly=1")
	# Off: a mesh is back at rest.
	var root := _build()
	root.position = Vector3(0, 0, -3)
	add_child(root)
	var hair := _mesh(root, "Hair")
	d.update(get_tree(), _camera, 1.0 / 60.0, false)
	_check(hair.get_instance_shader_parameter("fx_sway") is Vector4 and hair.get_instance_shader_parameter("fx_sway").w == 1.0, "swaying")
	d.set_enabled(false, get_tree())
	var off: Variant = hair.get_instance_shader_parameter("fx_sway")
	_check(off is Vector4 and off.w == 0.0, "switched off: back at rest")
	d.update(get_tree(), _camera, 1.0 / 60.0, false)
	var still: Variant = hair.get_instance_shader_parameter("fx_sway")
	_check(still.w == 0.0, "off: it stays at rest")
	d.toggle(get_tree())
	d.update(get_tree(), _camera, 1.0 / 60.0, false)
	_check(hair.get_instance_shader_parameter("fx_sway").w == 1.0, "on again")
	root.queue_free()


func _glow(mi: MeshInstance3D) -> Vector4:
	var v: Variant = mi.get_instance_shader_parameter("fx_glow")
	return v if v is Vector4 else Vector4.ZERO


func _run_tracks() -> void:
	MESH_FX.tracks_enabled = true
	var root := _build()
	add_child(root)
	await get_tree().process_frame
	var tracks: Dictionary = root.get_meta(MESH_FX.TRACKS_META)
	_check(tracks.has("pulse") and tracks["pulse"]["meshes"].has("glow") and tracks["pulse"]["lights"].has("torch"), "read_tracks finds the clip's mesh and light tracks")
	_check(_near(tracks["pulse"]["length"], 1.0), "the clip's length")
	var n := MESH_FX.bind(root)
	_check(n == 4, "bind lists three tracked meshes and one light (%d)" % n)
	var glow := _mesh(root, "Glow")
	var fader := _mesh(root, "Fader")
	var masked := _mesh(root, "Masked")
	# Glow follows the clip.
	MESH_FX.update(root, "pulse", 0.0)
	_check(_glow(glow).w == 1.0 and _near(_glow(glow).x, 0.0), "t=0: the glow starts black")
	MESH_FX.update(root, "pulse", 0.5)
	var g := _glow(glow)
	_check(_near(g.x, 0.5) and _near(g.y, 0.25) and _near(g.z, 0.0) and g.w == 1.0, "t=0.5: half way (%s)" % [g])
	MESH_FX.update(root, "pulse", 2.0)
	_check(_near(_glow(glow).x, 1.0), "past the last key it holds")
	# Fade: opaque until below 1, blended twin while fading, back after.
	var original := fader.mesh.surface_get_material(0)
	MESH_FX.update(root, "pulse", 0.0)
	_check(fader.get_surface_override_material(0) == null, "alpha 1: the original material is drawn")
	MESH_FX.update(root, "pulse", 0.5)
	var twin := fader.get_surface_override_material(0)
	_check(twin is ShaderMaterial and twin != original and _code(twin).contains("#define FX_BLEND") and _parses(twin), "alpha < 1: the blended twin is drawn")
	var a: Variant = fader.get_instance_shader_parameter("fx_alpha")
	_check(a is float and _near(a, 0.5), "the opacity follows the track (%s)" % [a])
	MESH_FX.update(root, "pulse", 0.25)
	_check(fader.get_surface_override_material(0) == twin and _near(fader.get_instance_shader_parameter("fx_alpha"), 0.75), "the same twin all the way")
	MESH_FX.update(root, "pulse", 0.0)
	_check(fader.get_surface_override_material(0) == null and _near(fader.get_instance_shader_parameter("fx_alpha"), 1.0), "alpha back to 1: the original again")
	# An armour copy of the original is put back as it was.
	var copy := (original as ShaderMaterial).duplicate() as ShaderMaterial
	fader.set_surface_override_material(0, copy)
	MESH_FX.update(root, "pulse", 0.5)
	var copy_twin := fader.get_surface_override_material(0)
	_check(copy_twin != copy and copy_twin != twin and _code(copy_twin).contains("#define FX_BLEND"), "a per-entity copy fades through its own twin")
	MESH_FX.update(root, "pulse", 0.0)
	_check(fader.get_surface_override_material(0) == copy, "...and the copy is put back")
	fader.set_surface_override_material(0, null)
	# The armour bodies set `albedo_tex` of the material they copy; the copy keeps the shader.
	(original as ShaderMaterial).set_shader_parameter("albedo_tex", ImageTexture.create_from_image(_flat(0.6)))
	var retextured: Material = ARMOUR_BODIES._retextured(original, ImageTexture.create_from_image(_flat(0.2)))
	_check(retextured is ShaderMaterial and _code(retextured) == _code(original), "armour bodies can re-texture the converted material")
	# A masked material cannot fade.
	var stats_before: int = MESH_FX.stats.fade_no_twin
	masked.set_surface_override_material(0, MESH_FX._fx_material(_scissor()))
	MESH_FX.update(root, "pulse", 0.5)
	_check(MESH_FX.stats.fade_no_twin == stats_before + 1, "a masked material cannot fade (counted)")
	MESH_FX.update(root, "pulse", 0.0)
	masked.set_surface_override_material(0, null)

	# The light node.
	var light := _lights(root)[0] as OmniLight3D
	_check(light != null, "the light node has its OmniLight3D")
	var spec: Dictionary = light.get_meta("lit")
	_check(_near(spec.range, 6.0) and _near(spec.scale, 1.0), "the light remembers its own range and scale")
	_camera.position = Vector3(0, 0, 3)
	for i in 8:
		_lighting.update(0.2)
	MESH_FX.update(root, "pulse", 0.0)
	_check(_near(light.omni_range, 2.0) and light.light_color.r > 0.99 and light.light_color.b < 0.01, "t=0: range and colour from the clip")
	_check(_near(light.light_energy, 1.0, 0.05), "t=0: energy = multiplier 1 (%s)" % light.light_energy)
	MESH_FX.update(root, "pulse", 1.0)
	_check(_near(light.omni_range, 8.0) and light.light_color.b > 0.99 and light.light_color.r < 0.01, "t=1: range 8, blue")
	_check(_near(light.light_energy, 3.0, 0.05), "t=1: energy = multiplier 3 (%s)" % light.light_energy)
	for i in 3:
		_lighting.update(0.2)
	_check(_near(light.light_energy, 3.0, 0.05), "the fade ramp keeps the track's energy (%s)" % light.light_energy)
	# A clip that does not key it: back to the node's own.
	MESH_FX.update(root, "other", 0.3)
	_check(_near(light.omni_range, 6.0) and _near(light.light_color.g, 0.5) and _near(light.light_energy, 2.0, 0.05),
			"a clip without a track leaves the light as made (%s, %s)" % [light.omni_range, light.light_energy])
	_check(_glow(glow).w == 0.0, "...and the meshes without glow")

	# The switch.
	MESH_FX.update(root, "pulse", 0.5)
	MESH_FX.tracks_enabled = false
	MESH_FX.update(root, "pulse", 0.5)
	_check(_glow(glow).w == 0.0 and fader.get_surface_override_material(0) == null, "--tracks=0: no glow, no fade")
	_check(_near(light.omni_range, 6.0), "--tracks=0: the light as made")
	MESH_FX.tracks_enabled = true
	MESH_FX.parse_args(PackedStringArray(["--tracks=0"]))
	_check(not MESH_FX.tracks_enabled, "--tracks=0 parsed")
	MESH_FX.parse_args(PackedStringArray(["--tracks=1"]))
	_check(MESH_FX.tracks_enabled, "--tracks=1 parsed")

	# drive: the clip a player has assigned, else `default` on the clock (none here: nothing set).
	_check(MESH_FX.drive(root, null, 0.3) == "default", "drive without a player uses the default clip")
	root.queue_free()
	await get_tree().process_frame


func _scissor() -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	return m


func _lights(root: Node) -> Array:
	return root.find_children("*", "OmniLight3D", true, false)

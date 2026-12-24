# SPDX-License-Identifier: GPL-3.0-or-later
#
# Headless smoke test of the modern surface effects (group D): decals, force fields and
# holograms, the corpse dissolve and the shader variants of water and flipbooks. Synthetic
# scenes built in code, no game content. A headless run draws no pixels (the windowed look is
# smoke/surface_look.gd); this tests the decisions and the configuration:
#   - decals: only a blended, double-sided, non-additive surface is one and takes #define DECAL
#   - force fields: HOLO only on a mesh that keys `alpha` AND has an additive (not a glow sprite) or translucent
#     material; a glow-only mesh and an opaque one get none; a shared material is not changed
#   - corpse dissolve: at tier 1 and up a plain body dissolves on its copy (stand-ins are
#     overrides of the copy; the original node and the shared mesh keep their materials), at
#     tier 0 and for a material that cannot take it the transparency fade stays
#   - body bag: while its body's copy is held the bag's meshes are hidden and the copy is its
#     shape ("body"); as the copy fades the bag fades in; once it is gone the bag is as it was
#   - shader text: the water refracts (depth texture) only from level 3; cycle and uv scroll
#     have their modern code behind the tier
# Prints FX_SURFACE_SMOKE_OK.
extends Node

const SURFACE_MATERIALS := preload("res://scripts/surface_materials.gd")
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const CORPSE_FADE := preload("res://scripts/corpse_fade.gd")
const DISSOLVE := preload("res://scripts/fx_surface_dissolve.gd")
const PICK_HALO := preload("res://scripts/pick_halo.gd")

var _failures := 0


func _ready() -> void:
	_run.call_deferred()


func _check(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("fx_surface_smoke FAIL: %s" % what)


func _texture() -> ImageTexture:
	var image := Image.create(4, 4, false, Image.FORMAT_RGBA8)
	image.fill(Color(0.8, 0.8, 0.8, 1.0))
	return ImageTexture.create_from_image(image)


func _std(transparency: int, cull: int, extra := {}) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_texture = _texture()
	m.transparency = transparency
	m.cull_mode = cull
	m.set_meta("extras", {"kotor": extra})
	return m


func _mesh(material: Material) -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 0, 0), Vector3(1, 0, 0), Vector3(0, 0, 1)])
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.UP, Vector3.UP, Vector3.UP])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.surface_set_material(0, material)
	return mesh


func _code(m: Material) -> String:
	return (m as ShaderMaterial).shader.code


func _run() -> void:
	_run_decal()
	_run_water()
	_run_holo()
	_run_dissolve()
	_run_shaders()
	MODERN_FX.tier = MODERN_FX.FULL
	if _failures == 0:
		print("FX_SURFACE_SMOKE_OK")
	get_tree().quit(1 if _failures > 0 else 0)


func _run_decal() -> void:
	var surf := SURFACE_MATERIALS.new()
	var decal := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED)
	var spec := surf.spec_for(decal, {})
	_check(spec.get("decal", false) == true, "a blended double-sided surface is a decal")
	_check(surf.spec_for(_std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK), {}).is_empty(), "a one-sided blended surface is not")
	_check(surf.spec_for(_std(BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.CULL_DISABLED), {}).is_empty(), "an opaque double-sided surface is not")
	_check(surf.spec_for(_std(BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR, BaseMaterial3D.CULL_DISABLED), {}).is_empty(), "a masked double-sided surface is not")
	_check(surf.spec_for(_std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED, {"blending": "additive"}), {}).is_empty(), "an additive double-sided surface (a glow) is not")
	var built := surf.build(decal, spec, {"base_dir": "", "lightmapped": false, "fog_off": false, "uv1": false})
	_check(not built.is_empty() and "#define DECAL\n" in _code(built.material) and "#define ALPHA_BLEND\n" in _code(built.material), "decal variant has DECAL and ALPHA_BLEND")
	_check(int(surf.stats.decal) == 1, "decal counted")
	var plain := surf.spec_for(_std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK), {})
	_check(plain.is_empty(), "no surface shader for an ordinary blended surface")
	# One that gets the surface shader for another reason (a self-lit door panel) still writes depth
	# where it is opaque; a decal and an additive surface do not.
	var ctx := {"base_dir": "", "lightmapped": false, "fog_off": false, "uv1": false}
	var panel := surf.build(_std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK), {"illum": Color(0.2, 0.2, 0.2)}, ctx)
	_check(not panel.is_empty() and "#define ALPHA_BLEND
" in _code(panel.material) and "depth_prepass_alpha" in _code(panel.material), "a one-sided blended surface with the surface shader writes depth (depth_prepass_alpha)")
	_check(not ("depth_prepass_alpha" in _code(built.material)), "a decal does not")
	var glow := surf.build(_std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK, {"blending": "additive"}), {"illum": Color(0.2, 0.2, 0.2)}, ctx)
	_check(not glow.is_empty() and not ("depth_prepass_alpha" in _code(glow.material)), "an additive surface does not")


# A model root with a track table: `alpha_nodes` key opacity, `glow_nodes` key glow.
func _tracked_root(nodes: Dictionary, alpha_nodes: Array, glow_nodes: Array) -> Node3D:
	var root := Node3D.new()
	var meshes := {}
	for node_name in nodes:
		var mi := MeshInstance3D.new()
		mi.name = node_name
		mi.mesh = _mesh(nodes[node_name])
		root.add_child(mi)
		var keyed := {}
		if alpha_nodes.has(node_name):
			keyed["alpha"] = {"c": 1, "t": PackedFloat32Array([0.0, 1.0]), "v": PackedFloat32Array([1.0, 0.5])}
		if glow_nodes.has(node_name):
			keyed["selfillumcolor"] = {"c": 3, "t": PackedFloat32Array([0.0, 1.0]), "v": PackedFloat32Array([0, 0, 0, 1, 1, 1])}
		if not keyed.is_empty():
			meshes[String(node_name).to_lower()] = keyed
	root.set_meta(MESH_FX.TRACKS_META, {"default": {"length": 1.0, "meshes": meshes, "lights": {}}})
	return root


func _holo_of(root: Node3D, node_name: String) -> bool:
	var mi := root.get_node(node_name) as MeshInstance3D
	var m := mi.mesh.surface_get_material(0)
	return m is ShaderMaterial and "#define HOLO\n" in _code(m)


func _run_holo() -> void:
	var additive := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED, {"blending": "additive"})
	additive.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	var blended := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK)
	var opaque := _std(BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.CULL_BACK)
	var glow_only := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK)
	var root := _tracked_root({"field": additive, "ghost": blended, "wall": opaque, "panel": glow_only}, ["field", "ghost", "wall"], ["panel"])
	MESH_FX.prepare(root)
	_check(load("res://shaders/fx_holo_depth.gdshader") is Shader, "the hologram depth pass shader loads")
	_check(_holo_of(root, "field"), "an additive mesh that keys alpha is a force field")
	_check(_holo_of(root, "ghost"), "a translucent mesh that keys alpha is a hologram")
	_check(not _holo_of(root, "wall"), "an opaque mesh that keys alpha is not")
	_check(not _holo_of(root, "panel"), "a glowing panel that keys only glow is not")
	_check(int(MESH_FX.stats.holo) >= 2, "force fields counted")
	# An additive glow sprite (a bright spot on black) that keys alpha is a flickering glow, not a field.
	var spot := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	spot.fill(Color.BLACK)
	spot.fill_rect(Rect2i(4, 4, 8, 8), Color.WHITE)
	var sprite_mat := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED, {"blending": "additive"})
	sprite_mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	sprite_mat.albedo_texture = ImageTexture.create_from_image(spot)
	var sheet := Image.create(16, 16, false, Image.FORMAT_RGBA8)
	sheet.fill(Color(0.3, 0.5, 0.9))
	var sheet_mat := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED, {"blending": "additive"})
	sheet_mat.blend_mode = BaseMaterial3D.BLEND_MODE_ADD
	sheet_mat.albedo_texture = ImageTexture.create_from_image(sheet)
	var root3 := _tracked_root({"thrust": sprite_mat, "cage": sheet_mat}, ["thrust", "cage"], [])
	MESH_FX.prepare(root3)
	_check(not _holo_of(root3, "thrust"), "an additive glow sprite that keys alpha is not a field")
	_check(_holo_of(root3, "cage"), "an additive sheet texture that keys alpha is a field")
	root3.free()
	# A material shared by a keyed and an unkeyed mesh: the unkeyed one stays plain.
	var shared := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK)
	var root2 := _tracked_root({"a": shared, "b": shared}, ["a"], ["b"])
	MESH_FX.prepare(root2)
	_check(_holo_of(root2, "a") and not _holo_of(root2, "b"), "a shared material is not made holo for the mesh that does not key alpha")
	root.free()
	root2.free()


func _body(material: Material) -> Node3D:
	var holder := Node3D.new()
	var mi := MeshInstance3D.new()
	mi.name = "body"
	mi.mesh = _mesh(material)
	holder.add_child(mi)
	return holder


func _run_dissolve() -> void:
	var plain := _std(BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.CULL_BACK)
	var stand_in := DISSOLVE.material_for(plain)
	_check(stand_in != null and stand_in.shader.code.find("#define") < 0, "a plain opaque material has a dissolve stand-in")
	_check(DISSOLVE.material_for(plain) == stand_in, "the stand-in is made once")
	var masked := DISSOLVE.material_for(_std(BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR, BaseMaterial3D.CULL_DISABLED))
	_check(masked != null and "#define ALPHA_SCISSOR\n" in masked.shader.code and "cull_disabled" in masked.shader.code, "a masked double-sided material keeps its mode")
	var normal := _std(BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.CULL_BACK)
	normal.normal_enabled = true
	_check(DISSOLVE.material_for(normal) == null, "a material with a normal map cannot take the dissolve")
	_check(DISSOLVE.material_for(ShaderMaterial.new()) == null, "a shader material cannot take the dissolve")
	var emissive := _std(BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.CULL_BACK)
	emissive.emission_enabled = true
	_check(DISSOLVE.material_for(emissive) == null, "an emissive material cannot take the dissolve")

	var parent := Node3D.new()
	add_child(parent)
	# Tier 3: the copy dissolves, the original keeps everything.
	MODERN_FX.tier = MODERN_FX.FULL
	var holder := _body(plain)
	parent.add_child(holder)
	var fade := CORPSE_FADE.new()
	var copy := fade.begin(holder)
	_check(copy != null, "a copy is made")
	var copy_mesh := copy.get_node("body") as MeshInstance3D
	_check(copy_mesh.get_surface_override_material(0) == stand_in, "the copy's surface is the stand-in")
	var original := holder.get_node("body") as MeshInstance3D
	_check(original.get_surface_override_material(0) == null and original.mesh.surface_get_material(0) == plain and original.transparency == 0.0, "the original node is untouched")
	fade._advance(CORPSE_FADE.FADE_SECONDS * 0.5)
	_check(absf(float(copy_mesh.get_instance_shader_parameter("fx_dissolve")) - 0.5) < 0.01, "half way: progress 0.5")
	_check(copy_mesh.transparency == 0.0, "the dissolving mesh does not also go transparent")
	fade._advance(CORPSE_FADE.FADE_SECONDS)
	_check(fade.fading_count() == 0, "the copy is freed when done")
	# Tier 0: the transparency fade.
	MODERN_FX.tier = MODERN_FX.OFF
	var holder0 := _body(plain)
	parent.add_child(holder0)
	var fade0 := CORPSE_FADE.new()
	var copy0 := fade0.begin(holder0)
	var m0 := copy0.get_node("body") as MeshInstance3D
	_check(m0.get_surface_override_material(0) == null, "tier 0: no stand-in")
	fade0._advance(CORPSE_FADE.FADE_SECONDS * 0.5)
	_check(absf(m0.transparency - 0.5) < 0.01, "tier 0: transparency fade as before")
	# A body that cannot dissolve keeps the transparency fade at tier 3.
	MODERN_FX.tier = MODERN_FX.FULL
	var holder_n := _body(normal)
	parent.add_child(holder_n)
	var fade_n := CORPSE_FADE.new()
	var m_n := fade_n.begin(holder_n).get_node("body") as MeshInstance3D
	fade_n._advance(CORPSE_FADE.FADE_SECONDS * 0.5)
	_check(m_n.get_surface_override_material(0) == null and absf(m_n.transparency - 0.5) < 0.01, "a body that cannot dissolve fades by transparency")
	_check(is_equal_approx(CORPSE_FADE.transparency_at(0.0, CORPSE_FADE.FADE_SECONDS), 1.0), "FADE_SECONDS still sets the length")
	# A script's FadeOut: held fully visible for hold_ticks, then faded.
	MODERN_FX.tier = MODERN_FX.OFF
	var holder_h := _body(plain)
	parent.add_child(holder_h)
	var fade_h := CORPSE_FADE.new()
	var m_h := fade_h.begin(holder_h, 1.0).get_node("body") as MeshInstance3D
	fade_h._advance(0.75)
	_check(m_h.transparency == 0.0, "held: still opaque inside the hold")
	fade_h._advance(0.25 + CORPSE_FADE.FADE_SECONDS * 0.5)
	_check(absf(m_h.transparency - 0.5) < 0.01, "after the hold the fade runs")
	fade_h._advance(CORPSE_FADE.FADE_SECONDS)
	_check(fade_h.fading_count() == 0, "the held copy is freed when done")
	_run_haloed_copy(parent, plain)


# A body hovered as it went: the copy carries no halo, the original's is taken off by module.gd as
# before (section 389; the copy kept the outline until it faded).
func _run_haloed_copy(parent: Node3D, plain: Material) -> void:
	MODERN_FX.tier = MODERN_FX.OFF
	var body := _body(plain)
	parent.add_child(body)
	PICK_HALO.set_halo(body, true)
	var original := body.get_node("body") as MeshInstance3D
	_check(PICK_HALO.has_halo(original) and original.material_overlay != null, "the hovered body carries the halo")
	var fade := CORPSE_FADE.new()
	var copy := fade.begin(body)
	var copied := copy.get_node("body") as MeshInstance3D
	_check(not PICK_HALO.has_halo(copied) and copied.material_overlay == null, "the copy carries no halo")
	_check(not PICK_HALO.has_beacon(copy), "the copy carries no beacon")
	_check(PICK_HALO.has_halo(original), "the original keeps its halo for module.gd to take off")
	PICK_HALO.set_halo(body, false)
	_check(not PICK_HALO.has_halo(original) and original.material_overlay == null, "the original's halo comes off")

func _surface_code(opts: Dictionary) -> String:
	return SURFACE_MATERIALS.new().shader_for(opts).code


# Real water against a force field. Both are told by data only: the TXI's own water opacity or a
# water token in the bitmap name, on a surface that blends normally, against the content's "water"
# procedure on an additive one (a force cage). Synthetic names, no game content.
func _flat_mesh(material: Material, up := true) -> ArrayMesh:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = PackedVector3Array([Vector3(0, 0, 0), Vector3(8, 0, 0), Vector3(0, 0.01, 8)])
	var n := Vector3.UP if up else Vector3.RIGHT
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([n, n, n])
	arrays[Mesh.ARRAY_TEX_UV] = PackedVector2Array([Vector2(0, 0), Vector2(1, 0), Vector2(0, 1)])
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	mesh.surface_set_material(0, material)
	return mesh


func _run_water() -> void:
	var by_name := {"bitmap": "xx_water02", "surface": {}}
	var by_alpha := {"bitmap": "xx_pool", "surface": {"water_alpha": 0.4}}
	var fall := {"bitmap": "xx_waterfall", "surface": {"water_alpha": 0.5}}
	var cage := {"bitmap": "xx_field", "blending": "additive", "surface": {"procedure": "water", "distort": {"speed": 4}}}
	var plain := {"bitmap": "xx_floor", "surface": {}}
	_check(SURFACE_MATERIALS.is_real_water(by_name), "a bitmap with a water token is water")
	_check(SURFACE_MATERIALS.is_real_water(by_alpha), "the TXI's water opacity makes water")
	_check(not SURFACE_MATERIALS.is_real_water(fall), "a waterfall is not a pool")
	_check(not SURFACE_MATERIALS.is_real_water(cage) and SURFACE_MATERIALS.is_force_field(cage), "the water procedure is a force field, not water")
	_check(not SURFACE_MATERIALS.is_real_water({"bitmap": "xx_water", "blending": "additive", "surface": {}}), "an additive surface is not water")
	_check(not SURFACE_MATERIALS.is_real_water(plain) and not SURFACE_MATERIALS.is_real_water({}), "a floor is not water")
	var surf := SURFACE_MATERIALS.new()
	var pool_mat := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_BACK, by_name)
	var spec := surf.spec_for(pool_mat, {}, _flat_mesh(pool_mat), 0)
	_check(spec.get("water", false) == true and not spec.has("force_field"), "a flat water sheet gets the water look")
	_check(surf.spec_for(pool_mat, {}, _flat_mesh(pool_mat, false), 0).is_empty(), "a water texture on a wall is not water")
	var cage_mat := _std(BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.CULL_DISABLED, cage)
	var cage_spec := surf.spec_for(cage_mat, {}, _mesh(cage_mat), 0)
	_check(cage_spec.get("force_field", false) == true and not cage_spec.has("water"), "the cage gets the force-field look, not water")
	var built := surf.build(cage_mat, cage_spec, {"base_dir": "", "lightmapped": false, "fog_off": false, "uv1": false})
	var code := _code(built.material)
	_check("#define FORCEFIELD\n" in code and "#define WATER" not in code and "blend_add" in code, "the cage variant is the additive force field")
	var pool_built := surf.build(pool_mat, spec, {"base_dir": "", "lightmapped": false, "fog_off": false, "uv1": false})
	surf.configure(pool_built, 2, 0.5, false)
	_check("#define WATER_DEPTH\n" in _code(pool_built.material) and "#define WATER_REFRACT" not in _code(pool_built.material), "tier 2 water has depth, no refraction")
	surf.configure(pool_built, 3, 0.5, false)
	_check("#define WATER_REFRACT\n" in _code(pool_built.material) and "#define WATER_DEPTH\n" in _code(pool_built.material), "tier 3 water refracts")
	_check(pool_built.material.get_shader_parameter("water_nm_a") is Texture2D and pool_built.material.get_shader_parameter("water_nm_b") is Texture2D, "the generated normal maps are set")


func _run_shaders() -> void:
	var water := _surface_code({"water": true, "refract": false, "alpha": 2})
	var water_refract := _surface_code({"water": true, "refract": true, "alpha": 2})
	_check("#define WATER\n" in water and "#define WATER_REFRACT\n" not in water, "water below level 3 does not refract")
	_check("#define WATER_REFRACT\n" in water_refract, "refracting water has the define that brings the depth texture")
	var source := FileAccess.get_file_as_string("res://shaders/surface.gdshader")
	_check("hint_depth_texture" in source and "water_world_normal" in source and "caustic(" in source, "the water has world-plane normals, foam depth and caustics")
	_check("cycle_cell(uv, mod(f + 1.0, frames))" in source and "cot_fx_tier >= 1.0" in source, "the flipbook crossfade is behind the tier")
	_check("flow_sample" in source, "the scrolling texture has the flow-map shimmer")
	var plain := _surface_code({"cycle": true, "alpha": 0})
	_check("#define CYCLE\n" in plain and "#define WATER" not in plain and "#define DECAL" not in plain, "a flipbook pays only for its own define")

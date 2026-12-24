# SPDX-License-Identifier: GPL-3.0-or-later
#
# The surface materials of the content: environment maps (shiny
# metal, armour, polished floors), bump maps, cycling and scrolling textures,
# water, self-illumination and skies. Presentation only. The converter writes
# what the bitmap's TXI and the MDL say into the glTF extras (material
# `extras.kotor.surface`, mesh `extras.kotor.mesh.uv_animation` and
# `.self_illum`, converter v14); the area's default environment map comes from
# the core (`CotoroidWorld.area_lighting().default_envmap`). Nothing here
# decides an outcome.
#
# Like the lighting, the data is the input and Godot's renderer is how it is
# shown, not a copy of the old fixed-function shading:
#
# * A material that has a feature becomes a ShaderMaterial of
#   shaders/surface.gdshader, built from the old material's textures, in a
#   variant with just the features it has. A material with none keeps its old
#   material, so a cache without the data renders as before.
# * Own env map: the six faces of a cube map (assembled by `cube_faces`) or a 2D map, added as reflection masked by
#   the diffuse texture's alpha (reflectivity = 1 - alpha, the KotOR
#   convention: that alpha is not an opacity). Modern look: with fresnel, a
#   little blur, and scaled by how lit the surface is, so a dark corner does not
#   glow.
# * No own map (the TXI names one the cache lacks): Godot's own reflections,
#   from the Environment's sky built from the area's default env map (so a
#   ReflectionProbe, SSR at ultra and roughness all apply).
# * Bump: a height map becomes a normal map when loaded (`Image.bump_map_to_normal_map`,
#   cached per resref); the shader bends the normal with it (the meshes need no
#   tangents) so real-time light and reflections show the relief.
# * Cycle textures (flipbook numx x numy at fps) and the MDL's uv animation run in
#   the shader from TIME. Self-illumination adds diffuse x colour to the emission,
#   so glow picks it up. Water: two scrolling ripple layers, fresnel, opacity from
#   `water_alpha`, the sky reflection and, at full and ultra, a refracted look
#   at what is behind. Skies are drawn unlit and unfogged.
#
# Level (the shader's `surf_level`): 0 off (`--surfaces=0`, F10), 1 classic
# lighting or effects off (cycle, scrolling, self-illumination and the env map
# added plainly, as the old engine did), 2 fast, 3 full, 4 ultra.
extends RefCounted

const SHADER_PATH := "res://shaders/surface.gdshader"
const SKY_SHADER_PATH := "res://shaders/area_sky.gdshader"
const MESH_FX := preload("res://scripts/mesh_fx.gd")
const CACHE_TEXTURES := preload("res://scripts/cache_textures.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
# Where the six faces of a KotOR cube map (file order) go in Godot's cube map, which is
# sampled with the direction in the game's Z-up frame. Each slot (+X -X +Y -Y +Z -Z) is
# [file face, quarter turns clockwise, flip x, flip y]. Worked out by looking out of the
# middle of the maps (smoke/surface_look.gd --bg=sky): the four side faces are authored
# upright, which is what a Z-up lookup in GL/Vulkan orientation needs (+X shows the sky
# on its left, -X on its right, -Y on top, +Y at the bottom), so no turns are needed and the
# horizon is level and unbroken across all seams; the two faces for +Y and -Y are in the
# file in the other order. Not xoreos' fix-up (swap the first two faces and turn the six
# by 1, 3, 0, 2, 2, 0 quarter turns), which is for its own frame and gave a broken horizon here.
const CUBE_TABLE := [[0, 0, 0, 0], [1, 0, 0, 0], [3, 0, 0, 0], [2, 0, 0, 0], [4, 0, 0, 0], [5, 0, 0, 0]]
# The height maps are small differences between neighbouring texels; this lifts
# the TXI's bump scale to a visible slope.
const HEIGHT_GAIN := 6.0
const MAX_CUBE_SIZE := 512
const MODERN_ENV_BOOST := 1.6
const WATER_MAP_SIZE := 256
const WATER_BUMP := 5.0

# `--surfaces=0` turns every feature off (compare with the old look).
var enabled := true
# `--surfaces-cube=raw` uses the faces in file order as they are (to compare).
var cube_fixup := true
# Strength of the own env maps (`--surfaces-env-gain=<n>`; 1 = the content's reflectivity as is).
var env_gain := 1.0
# Which file face goes to each of Godot's six slots (+X -X +Y -Y +Z -Z), and how it turns:
# [file face, quarter turns clockwise, flip x, flip y].
var cube_table: Array = CUBE_TABLE.duplicate(true)
var stats := {}
# Directory that holds the cache's textures: `<resref>.dds` (a cube map or a 2D map) in a v19 cache,
# `<resref>.png` and `<resref>.face0..5.png` before it (cache_textures.gd decides).
var texture_dir := ""
var _cubes := {}
var _normals := {}
var _shaders := {}
var _skies := {}
var _water_maps: Array = []
var _warned_dds_cube := false


func _init() -> void:
	reset_stats()


func reset_stats() -> void:
	stats = {
		"materials": 0,     # materials replaced by a surface shader
		"env_cube": 0,      # own cube map
		"env_2d": 0,        # own 2D map
		"env_sky": 0,       # the TXI's map is missing: Godot's reflection of the default map
		"bump": 0,          # of which height maps: bump_height
		"bump_height": 0,
		"cycle": 0,
		"uv_anim": 0,
		"water": 0,
		"decal": 0,         # authored decals with the soft alpha edge
		"illum": 0,
		"sky": 0,
		"distort_skipped": 0,
		"procedure_skipped": 0,   # a procedure other than cycle and water
		"skip_missing_env": 0,    # a map that could not be loaded (fell back to the sky)
		"skip_missing_bump": 0,
		"skip_shared_mesh": 0,    # a mesh shared by nodes with different uv animation / glow
		"sky_envmaps": 0,         # Environment skies built from the default map
		"cube_options_ignored": 0, # raw / table overrides asked of a v19 cache (cannot apply)
	}


func parse_args(args: PackedStringArray) -> PackedStringArray:
	var bad := PackedStringArray()
	for arg in args:
		if arg.begins_with("--surfaces-cube="):
			var v := arg.substr(16)
			if v == "raw" or v == "fixed":
				cube_fixup = v == "fixed"
			else:
				bad.append(arg)
		elif arg.begins_with("--surfaces-env-gain="):
			var g := arg.substr(20)
			if g.is_valid_float() and g.to_float() >= 0.0:
				env_gain = g.to_float()
			else:
				bad.append(arg)
		elif arg.begins_with("--surfaces="):
			var v := arg.substr(11)
			if v == "0" or v == "1":
				enabled = v == "1"
			else:
				bad.append(arg)
	return bad


# ---- what a material asks for ----

static func _dict(v: Variant) -> Dictionary:
	return v if v is Dictionary else {}


static func _num(v: Variant, fallback: float) -> float:
	return float(v) if (v is float or v is int) else fallback


static func _str(v: Variant) -> String:
	return String(v) if (v is String or v is StringName) else ""


static func _vec2(v: Variant) -> Vector2:
	if v is Array and v.size() >= 2:
		return Vector2(_num(v[0], 0.0), _num(v[1], 0.0))
	return Vector2.ZERO


# The features of a surface: `material`'s metadata (`extras.kotor.surface`) and
# the mesh node's extras (`extras.kotor.mesh`). Empty when it has none, so a cache
# before converter v14 (and v13) gives {} for most meshes. Counts nothing.
func spec_for(material: Material, mesh_kotor: Dictionary, mesh: Mesh = null, surface_index := -1, is_sky := false) -> Dictionary:
	var kotor := _dict(_dict(material.get_meta("extras") if material.has_meta("extras") else null).get("kotor", null))
	var surface := _dict(kotor.get("surface", null))
	var spec := {}
	# `is_sky`: the caller found a sky box by its size and texture (area_lighting.gd; the converter marks none).
	if is_sky or bool(surface.get("sky", false)):
		spec["sky"] = true
		# A sky box face that shows its texture once is clamped at its edges (fx_atmosphere.gd clamp_sky_edges).
		if mesh != null and preload("res://scripts/fx_atmosphere.gd").uvs_within_unit(mesh, surface_index):
			spec["edge_clamp"] = true
	var uris: Variant = surface.get("envmap_uris", [])
	var envmap := _str(surface.get("envmap", ""))
	if envmap != "" and not spec.has("sky"):
		spec["envmap"] = envmap
		spec["env_uris"] = uris if uris is Array else []
		spec["env"] = _env_kind(uris, _str(surface.get("envmap_kind", "")))
	var bump_uri := _str(surface.get("bumpmap_uri", ""))
	if bump_uri != "" and not spec.has("sky"):
		spec["bump_uri"] = bump_uri
		spec["bump_scale"] = _num(surface.get("bump_scale", null), 1.0)
		spec["bump_is_height"] = bool(surface.get("bump_is_height", false))
	var cyc := _dict(surface.get("cycle", null))
	var nx := int(_num(cyc.get("numx", null), 1.0))
	var ny := int(_num(cyc.get("numy", null), 1.0))
	if nx * ny > 1 and not spec.has("sky"):
		spec["cycle"] = Vector3(float(nx), float(ny), _num(cyc.get("fps", null), 0.0))
	var procedure := _str(surface.get("procedure", ""))
	if is_force_field(kotor) and not spec.has("sky"):
		# The "water" procedure is a force field's distortion, drawn as one (never as water).
		spec["force_field"] = true
	elif is_real_water(kotor) and not spec.has("sky") and (mesh == null or surface_is_flat_up(mesh, surface_index)):
		spec["water"] = true
		spec["water_alpha"] = clampf(_num(surface.get("water_alpha", null), 0.6), 0.05, 1.0)
	elif procedure != "" and procedure != "cycle":
		spec["procedure_skipped"] = procedure
	if not _dict(surface.get("distort", null)).is_empty():
		spec["distort_skipped"] = true
	if not spec.has("sky"):
		spec.merge(spec_for_mesh(mesh_kotor))
	# The ones that only note a thing we do not draw do not make a surface shader.
	if not spec.has("sky") and is_decal(material):
		spec["decal"] = true
	var drawn := false
	for key in ["sky", "env", "bump_uri", "cycle", "water", "force_field", "uv_dir", "illum", "decal"]:
		drawn = drawn or spec.has(key)
	if not drawn:
		return {}
	return spec


# Whether a material (its `extras.kotor` dictionary) is real water: a surface that blends normally
# and either carries the TXI's own water opacity (`wateralpha`, written by the converter as
# `surface.water_alpha`) or has a `water` token in its bitmap name (not a waterfall). The
# content's "water" procedure is not water: it is the distortion of a force field, always
# additive. A classification by data, no module or model names. The caller adds the geometry
# test (`is_flat_up`) so a window or a waterfall that shares the TXI field is not drawn as a pool.
static func is_real_water(kotor: Dictionary) -> bool:
	var surface := _dict(kotor.get("surface", null))
	if _str(surface.get("procedure", "")) == "water" or _str(kotor.get("blending", "")) == "additive":
		return false
	if _str(surface.get("procedure", "")) != "" and _str(surface.get("procedure", "")) != "cycle":
		return false
	var bitmap := _str(kotor.get("bitmap", "")).to_lower()
	if bitmap.contains("waterfall") or bitmap.contains("watersuit"):
		return false
	var has_alpha: Variant = surface.get("water_alpha", null)
	return has_alpha is float or has_alpha is int or bitmap.contains("water")


# Whether the material's texture alpha is an env or bump mask rather than an opacity: its TXI
# (`surface.txi`, as the converter writes it) names an `envmaptexture`, `bumpyshinytexture` or
# `bumpmaptexture` (cotoroid-assets `TextureTraits::alpha_is_mask`), and its blending is not additive
# or punch-through (those keep the alpha, as the converter's alpha mode does).
static func alpha_is_mask(kotor: Dictionary) -> bool:
	var txi := _dict(_dict(kotor.get("surface", null)).get("txi", null))
	var blending := _str(txi.get("blending", "")).strip_edges().to_lower()
	if blending == "additive" or blending == "punchthrough" or _str(kotor.get("blending", "")) == "additive":
		return false
	for key in ["envmaptexture", "bumpyshinytexture", "bumpmaptexture"]:
		if _str(txi.get(key, "")).strip_edges() != "":
			return true
	return false


# Whether `kotor` is a force field: the "water" procedure (a distortion over an additive texture).
static func is_force_field(kotor: Dictionary) -> bool:
	return _str(_dict(kotor.get("surface", null)).get("procedure", "")) == "water"


# Whether a mesh is a flat, upward-facing sheet: its normals point up (+Y in Godot's frame) and
# its box is thin compared with its width. `normal_up` is the mean of the normals' Y.
static func is_flat_up(aabb: AABB, normal_up: float) -> bool:
	var thin := aabb.size.y <= 0.25 * maxf(aabb.size.x, aabb.size.z) + 0.05
	return thin and normal_up >= 0.8


# `is_flat_up` for one surface of a mesh, from its arrays. A surface with no normals is not flat-up.
static func surface_is_flat_up(mesh: Mesh, surface_index: int) -> bool:
	if mesh == null or surface_index < 0 or surface_index >= mesh.get_surface_count():
		return false
	var arrays := mesh.surface_get_arrays(surface_index)
	var verts: Variant = arrays[Mesh.ARRAY_VERTEX]
	var normals: Variant = arrays[Mesh.ARRAY_NORMAL]
	if not (verts is PackedVector3Array) or not (normals is PackedVector3Array) or verts.is_empty() or normals.size() != verts.size():
		return false
	var low := Vector3(INF, INF, INF)
	var high := Vector3(-INF, -INF, -INF)
	for v in verts:
		low = low.min(v)
		high = high.max(v)
	var up := 0.0
	for n in normals:
		up += n.y
	return is_flat_up(AABB(low, high - low), up / float(normals.size()))


# Whether `material` is an authored decal (a blast mark and the like): blended and double-sided,
# not additive. The converter writes `doubleSided` for nothing but the TXI `decal` trait
# (ADR-0004 section 7), so this reads the trait from the material and names no texture.
static func is_decal(material: Material) -> bool:
	if not (material is StandardMaterial3D):
		return false
	var std := material as StandardMaterial3D
	if std.albedo_texture == null or std.cull_mode != BaseMaterial3D.CULL_DISABLED:
		return false
	if std.transparency == BaseMaterial3D.TRANSPARENCY_DISABLED or std.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		return false
	var kotor := _dict(_dict(std.get_meta("extras") if std.has_meta("extras") else null).get("kotor", null))
	return kotor.get("blending", "") != "additive" and std.blend_mode == BaseMaterial3D.BLEND_MODE_MIX


# The scrolling and glow of a mesh node (its `extras.kotor.mesh`): uv_dir,
# uv_jitter, illum. The MDL's scroll direction is in the game's UV space, but the
# converter writes glTF UVs with v flipped (`kotor_to_gltf_uv`: v -> 1 - v), so its
# y is negated here; without that a vertical scroll runs backwards (the Dantooine
# grove waterfall flowed upwards).
func spec_for_mesh(mesh_kotor: Dictionary) -> Dictionary:
	var mesh := _dict(mesh_kotor.get("mesh", null))
	var spec := {}
	var uv := _dict(mesh.get("uv_animation", null))
	if not uv.is_empty():
		var dir := _vec2(uv.get("direction", null))
		dir.y = -dir.y
		var jitter := _num(uv.get("jitter", null), 0.0)
		if not dir.is_zero_approx() or jitter != 0.0:
			spec["uv_dir"] = dir
			spec["uv_jitter"] = Vector2(jitter, jitter)
	var glow: Variant = mesh.get("self_illum", null)
	if glow is Array and glow.size() >= 3:
		var g := Vector3(_num(glow[0], 0.0), _num(glow[1], 0.0), _num(glow[2], 0.0))
		if g.x > 0.0 or g.y > 0.0 or g.z > 0.0:
			spec["illum"] = g
	return spec


# The kind of env map a surface names: v19 lists one .dds and says "cube" or "2d" in `envmap_kind`;
# before it six face PNGs mean a cube map and one PNG a 2D map. "sky" when the list fits neither.
static func _env_kind(uris: Variant, kind: String) -> String:
	if not (uris is Array):
		return "sky"
	if kind == "cube" or kind == "2d":
		return kind if uris.size() == 1 else "sky"
	return "cube" if uris.size() == 6 else ("2d" if uris.size() == 1 else "sky")


# The part of a spec that belongs to the mesh node, as text ("" when none): two
# nodes sharing one Mesh resource with different values cannot both be shown.
static func mesh_key(spec: Dictionary) -> String:
	if not spec.has("uv_dir") and not spec.has("illum"):
		return ""
	return "%s|%s|%s" % [spec.get("uv_dir", ""), spec.get("uv_jitter", ""), spec.get("illum", "")]


# ---- images ----

func _resolve(base_dir: String, uri: String) -> String:
	if uri.begins_with("res://") or uri.begins_with("user://") or uri.is_absolute_path():
		return uri
	return base_dir.path_join(uri).simplify_path()


# The RGBA8 CPU image at `path` (shared, copy before changing), through the cache loader. A face a
# v18 cube map lacks is an error; `probe` is for a map that may legitimately be absent.
func _load_image(path: String, probe := false) -> Image:
	return CACHE_TEXTURES.image(path, probe)


# The six faces of a cube map in KotOR file order as copies in Godot's face order
# (+X -X +Y -Y +Z -Z), square RGBA8, placed by `cube_table` unless `fixup` is
# false. Empty when the faces are not six equal squares.
func cube_faces(faces: Array, fixup := true) -> Array:
	if faces.size() != 6:
		return []
	var images: Array = []
	var size := 0
	for f in faces:
		if not (f is Image):
			return []
		var img: Image = (f as Image).duplicate()
		if img.is_empty() or img.get_width() != img.get_height():
			return []
		if size == 0:
			size = img.get_width()
		elif img.get_width() != size:
			return []
		img.convert(Image.FORMAT_RGBA8)
		images.append(img)
	if size > MAX_CUBE_SIZE:
		for img in images:
			(img as Image).resize(MAX_CUBE_SIZE, MAX_CUBE_SIZE, Image.INTERPOLATE_LANCZOS)
	if not fixup:
		return images
	var out: Array = []
	for slot in 6:
		var entry: Array = cube_table[slot]
		var img: Image = (images[int(entry[0])] as Image).duplicate()
		for s in int(entry[1]):
			img.rotate_90(CLOCKWISE)
		if int(entry[2]) != 0:
			img.flip_x()
		if int(entry[3]) != 0:
			img.flip_y()
		out.append(img)
	return out


# A mipmapped Cubemap from `cube_faces`. Null when the faces are not six equal squares.
func cubemap_from_faces(faces: Array, fixup := true) -> Cubemap:
	var images := cube_faces(faces, fixup)
	if images.is_empty():
		return null
	for img in images:
		(img as Image).generate_mipmaps()
	var cube := Cubemap.new()
	if cube.create_from_images(images) != OK:
		return null
	return cube


# A v19 cube map: one .dds whose faces are already in Godot's order (the converter applied
# `CUBE_TABLE` and `MAX_CUBE_SIZE`). `--surfaces-cube=raw` and a changed `cube_table` act on the six
# face PNGs of a v18 cache only; here they are reported once and the converter's order is used.
func _cube_dds(path: String, probe := false) -> Cubemap:
	if (not cube_fixup or cube_table != CUBE_TABLE) and not _warned_dds_cube:
		_warned_dds_cube = true
		stats.cube_options_ignored += 1
		push_warning("surface_materials: --surfaces-cube=raw and cube table overrides need a converter v18 cache; using the converter's face order")
	var key := "dds|" + path
	if _cubes.has(key):
		return _cubes[key]
	var cube := CACHE_TEXTURES.cubemap(path, probe)
	_cubes[key] = cube
	return cube


func _cube(uris: Array, base_dir: String, probe := false) -> Cubemap:
	var paths := PackedStringArray()
	for u in uris:
		paths.append(_resolve(base_dir, _str(u)))
	if paths.size() == 1:
		return _cube_dds(paths[0], probe)
	var key := ("|".join(paths)) + str(cube_fixup)
	if _cubes.has(key):
		return _cubes[key]
	var faces: Array = []
	for p in paths:
		var img := _load_image(p, probe)
		if img == null:
			faces.clear()
			break
		faces.append(img)
	var cube: Cubemap = cubemap_from_faces(faces, cube_fixup) if faces.size() == 6 else null
	_cubes[key] = cube
	return cube


func _texture_2d(path: String, probe := false) -> Texture2D:
	var key := "2d|" + path
	if _cubes.has(key):
		return _cubes[key]
	# v18: the PNG with generated mipmaps; v19: the DDS with its chain (one shared texture).
	var tex: Texture2D = CACHE_TEXTURES.texture(path, true, probe)
	_cubes[key] = tex
	return tex


# A normal map from the bump map at `path`: a height map is converted
# (`Image.bump_map_to_normal_map`), a normal map is used as it is. Cached.
func bump_texture(path: String, scale: float, is_height: bool) -> Texture2D:
	var key := "%s|%s|%.3f" % [path, is_height, scale]
	if _normals.has(key):
		return _normals[key]
	var tex: Texture2D = null
	var img := _load_image(path)
	if img != null:
		tex = normal_texture_from(img, scale, is_height)
	_normals[key] = tex
	return tex


# Two seamless normal maps for the modern water, generated (simplex noise, no game content), made
# once. The alpha of the first holds a grey noise for the foam. 256 x 256.
func water_normal_maps() -> Array:
	if not _water_maps.is_empty():
		return _water_maps
	var maps: Array = []
	for pass_index in 2:
		var noise := FastNoiseLite.new()
		noise.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
		noise.fractal_type = FastNoiseLite.FRACTAL_FBM
		noise.fractal_octaves = 4
		noise.frequency = 0.035 if pass_index == 0 else 0.055
		noise.seed = 1301 + 977 * pass_index
		var height := noise.get_seamless_image(WATER_MAP_SIZE, WATER_MAP_SIZE)
		height.convert(Image.FORMAT_L8)
		var grey: Image = null
		if pass_index == 0:
			var other := FastNoiseLite.new()
			other.noise_type = FastNoiseLite.TYPE_CELLULAR
			other.frequency = 0.03
			other.seed = 77
			grey = other.get_seamless_image(WATER_MAP_SIZE, WATER_MAP_SIZE)
			grey.convert(Image.FORMAT_L8)
		height.bump_map_to_normal_map(WATER_BUMP)
		height.convert(Image.FORMAT_RGBA8)
		if grey != null:
			for y in WATER_MAP_SIZE:
				for x in WATER_MAP_SIZE:
					var c := height.get_pixel(x, y)
					c.a = grey.get_pixel(x, y).r
					height.set_pixel(x, y, c)
		else:
			for y in WATER_MAP_SIZE:
				for x in WATER_MAP_SIZE:
					var c := height.get_pixel(x, y)
					c.a = 1.0
					height.set_pixel(x, y, c)
		height.generate_mipmaps()
		maps.append(ImageTexture.create_from_image(height))
	_water_maps = maps
	return _water_maps


func normal_texture_from(img: Image, scale: float, is_height: bool) -> ImageTexture:
	var copy := img.duplicate() as Image
	if is_height:
		copy.convert(Image.FORMAT_L8)
		copy.bump_map_to_normal_map(maxf(scale, 0.05) * HEIGHT_GAIN)
	else:
		copy.convert(Image.FORMAT_RGBA8)
	copy.generate_mipmaps()
	return ImageTexture.create_from_image(copy)


# ---- the shader ----

# The shader variant: `opts` has lightmap, uv1 (lightmap on the first UV set), alpha
# (0 opaque, 1 scissor, 2 blend), cull_off, fog_off, env ("", cube, 2d, sky),
# bump, cycle, uvanim, illum, water, refract, sky, additive. `depth` (an ordinary blended
# surface, see `build`) adds the depth pre-pass.
func shader_for(opts: Dictionary) -> Shader:
	var defines := ""
	var modes := "diffuse_lambert"
	var lightmap := bool(opts.get("lightmap", false))
	var env := String(opts.get("env", ""))
	var water := bool(opts.get("water", false))
	var spec_on := env == "sky" or water
	if bool(opts.get("sky", false)):
		# Unlit: a sky box's faces are self-lit (the content gives them full self-illumination and no
		# lightmap), so they show the texture as painted. Lit, each face took its own share of the
		# scene's light by the way it faces, and the box's corners showed. Fog as the room's byte says.
		modes += ", unshaded"
		if bool(opts.get("fog_off", false)):
			modes += ", fog_disabled"
		defines += "#define SKY\n"
		if bool(opts.get("edge_clamp", false)):
			defines += "#define EDGE_CLAMP\n"
	else:
		if bool(opts.get("additive", false)):
			modes += ", unshaded, blend_add, fog_disabled"
			defines += "#define ADDITIVE\n"
		elif lightmap:
			modes += ", ambient_light_disabled"
			if not spec_on:
				modes += ", specular_disabled"
		elif not water:
			# A lit surface takes the directional room light of a probed actor
			# (shaders/actor_ambient.gdshaderinc); at its defaults it draws as before.
			defines += "#define AMBIENT_DIR\n"
		if lightmap:
			defines += "#define HAS_LIGHTMAP\n"
			if bool(opts.get("uv1", false)):
				defines += "#define LIGHTMAP_UV1\n"
		if bool(opts.get("fog_off", false)) and not bool(opts.get("additive", false)):
			modes += ", fog_disabled"
	if bool(opts.get("cull_off", false)) or water:
		modes += ", cull_disabled"
	var alpha := 2 if water else int(opts.get("alpha", 0))
	if bool(opts.get("additive", false)) or (alpha == 2 and (water or not bool(opts.get("refract", false)))):
		defines += "#define ALPHA_BLEND\n"
		var mask := bool(opts.get("alpha_mask", false)) and alpha == 2 and not water and not bool(opts.get("additive", false))
		if mask:
			defines += "#define ALPHA_IS_MASK\n"
		if bool(opts.get("depth", false)) and alpha == 2 and not water and not bool(opts.get("additive", false)) and not bool(opts.get("sky", false)):
			# A see-through surface whose opacity is the node alpha alone is see-through
			# everywhere, so the pre-pass (opaque texels only) would write no depth at all:
			# it writes depth on every texel, as the original does.
			modes += ", depth_draw_always" if mask else ", depth_prepass_alpha"
		elif water and not bool(opts.get("additive", false)):
			# Water blends normally, so it writes depth over its whole surface. It is
			# drawn after the other blended layers (see `build`), so a bank under it still shows; the
			# particles drawn after it (fx_particles.gd `OVER_WATER_PRIORITY`) are hidden under the
			# surface and drawn over it, where before the water painted out everything blended in
			# front of it (smoke against the sea below the horizon).
			modes += ", depth_draw_always"
	elif alpha == 1:
		defines += "#define ALPHA_SCISSOR\n"
		# Alpha to coverage on the cut-out edge at the modern tiers (with MSAA; material_fixups.gd).
		if MODERN_FX.at_least(1):
			modes += ", alpha_to_coverage"
			defines += "#define ALPHA_A2C\n"
	if env == "cube":
		defines += "#define ENV_CUBE\n"
	elif env == "2d":
		defines += "#define ENV_2D\n"
	elif env == "sky":
		defines += "#define ENV_SKY\n"
	if spec_on:
		defines += "#define SPEC\n"
	for pair in [["bump", "BUMP"], ["cycle", "CYCLE"], ["uvanim", "UVANIM"], ["illum", "ILLUM"], ["water", "WATER"], ["decal", "DECAL"]]:
		if bool(opts.get(pair[0], false)):
			defines += "#define %s\n" % pair[1]
	if water and (bool(opts.get("wdepth", false)) or bool(opts.get("refract", false))):
		defines += "#define WATER_DEPTH\n"
	if water and bool(opts.get("refract", false)):
		defines += "#define WATER_REFRACT\n"
	if bool(opts.get("forcefield", false)) and bool(opts.get("additive", false)):
		defines += "#define FORCEFIELD\n"
	var key := modes + "|" + defines
	if _shaders.has(key):
		return _shaders[key]
	preload("res://scripts/fx_clock.gd").ensure_driver()   # the surface shader reads the effects clock
	var base: Shader = load(SHADER_PATH)
	var shader := Shader.new()
	shader.code = defines + base.code.replace("render_mode diffuse_lambert;", "render_mode %s;" % modes)
	_shaders[key] = shader
	return shader


# Builds the ShaderMaterial for `material` (the old StandardMaterial3D) with the
# features of `spec`. `ctx`: base_dir (where the glb's relative URIs start),
# lightmapped, fog_off, uv1. Returns {material, opts} or {} when the surface has
# no diffuse texture. Counts the features.
func build(material: StandardMaterial3D, spec: Dictionary, ctx: Dictionary) -> Dictionary:
	if material.albedo_texture == null:
		return {}
	var base_dir := String(ctx.get("base_dir", ""))
	var lightmapped := bool(ctx.get("lightmapped", false))
	var alpha := 0
	if material.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		alpha = 1
	elif material.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
		alpha = 2
	var kotor := _dict(_dict(material.get_meta("extras") if material.has_meta("extras") else null).get("kotor", null))
	var additive: bool = kotor.get("blending", "") == "additive"
	# The content's "water" procedure is mostly an additive force-field texture; water drawing
	# is for surfaces that blend normally.
	if additive:
		spec = spec.duplicate()
		for key in ["env", "envmap", "bump_uri", "water"]:
			spec.erase(key)
	elif spec.has("force_field"):
		spec = spec.duplicate()
		spec.erase("force_field")
	var opts := {
		"lightmap": lightmapped, "uv1": bool(ctx.get("uv1", false)), "alpha": alpha,
		"cull_off": material.cull_mode == BaseMaterial3D.CULL_DISABLED,
		"fog_off": bool(ctx.get("fog_off", false)), "additive": additive,
		"sky": spec.has("sky"), "edge_clamp": spec.has("sky") and spec.has("edge_clamp"), "env": "",
		"bump": false, "cycle": spec.has("cycle"), "uvanim": spec.has("uv_dir"),
		"illum": spec.has("illum"), "water": spec.has("water") and not additive, "refract": false, "wdepth": false, "forcefield": spec.has("force_field") and additive,
		"decal": spec.has("decal") and alpha == 2 and not additive and not spec.has("water"),
	}
	# An ordinary blended surface still writes depth where it is opaque (see
	# material_fixups.gd `blend_writes_depth`), whichever of this and the fix-ups ran first: without
	# it a door whose texture has an alpha channel hid nothing blended behind it (a found mine showed
	# through), and its hover glow was drawn under some of its panels.
	opts["depth"] = alpha == 2 and not additive and not bool(opts["water"]) and not bool(opts["decal"]) and not bool(opts["sky"]) \
			and (material.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS or FIXUPS.blend_writes_depth(material))
	# A texture whose TXI names an env or bump map keeps its alpha as that map's mask, not an
	# opacity (the converter's `alpha_is_mask`): such a surface is blended only for
	# its node alpha, which is then its whole opacity (the Dantooine crystals at 0.9, whose HD
	# textures carry a reflectivity mask from 0.25 to 0.9).
	opts["alpha_mask"] = alpha == 2 and not additive and not bool(opts["water"]) and alpha_is_mask(kotor)
	if bool(opts["decal"]):
		stats.decal += 1
	var sm := ShaderMaterial.new()
	if bool(opts["forcefield"]):
		# A shot that strikes the field ripples it (scripts/fx_field_ripple.gd).
		sm.set_meta("cotoroid_field", true)
	sm.set_shader_parameter("albedo_tex", material.albedo_texture)
	if lightmapped:
		sm.set_shader_parameter("lightmap_tex", material.ao_texture)
	sm.set_shader_parameter("albedo_color", material.albedo_color)
	sm.set_shader_parameter("scissor_threshold", material.alpha_scissor_threshold)
	sm.set_shader_parameter("roughness_value", material.roughness)
	sm.set_shader_parameter("metallic_value", material.metallic)
	if spec.has("cycle"):
		sm.set_shader_parameter("cycle", spec["cycle"])
		stats.cycle += 1
	if spec.has("uv_dir"):
		sm.set_shader_parameter("uv_dir", spec["uv_dir"])
		sm.set_shader_parameter("uv_jitter", spec["uv_jitter"])
		stats.uv_anim += 1
	if spec.has("illum"):
		sm.set_shader_parameter("self_illum", spec["illum"])
		stats.illum += 1
	if spec.has("water"):
		sm.set_shader_parameter("water_alpha", spec["water_alpha"])
		var maps := water_normal_maps()
		sm.set_shader_parameter("water_nm_a", maps[0])
		sm.set_shader_parameter("water_nm_b", maps[1])
		stats.water += 1
	if spec.has("sky"):
		stats.sky += 1
	# Own env map; a missing one falls back to Godot's reflection of the default map.
	var env := String(spec.get("env", ""))
	if env == "cube":
		var cube: Cubemap = _cube(spec.get("env_uris", []), base_dir)
		if cube != null:
			sm.set_shader_parameter("env_cube", cube)
			stats.env_cube += 1
		else:
			env = "sky"
			stats.skip_missing_env += 1
	elif env == "2d":
		var uris: Array = spec.get("env_uris", [])
		var tex: Texture2D = _texture_2d(_resolve(base_dir, _str(uris[0]))) if not uris.is_empty() else null
		if tex != null:
			sm.set_shader_parameter("env_tex", tex)
			stats.env_2d += 1
		else:
			env = "sky"
			stats.skip_missing_env += 1
	if env == "sky":
		stats.env_sky += 1
	opts["env"] = env
	# Bump.
	if spec.has("bump_uri"):
		var btex: Texture2D = bump_texture(_resolve(base_dir, String(spec["bump_uri"])), float(spec.get("bump_scale", 1.0)),
				bool(spec.get("bump_is_height", false)))
		if btex != null:
			sm.set_shader_parameter("bump_tex", btex)
			sm.set_shader_parameter("bump_strength", 1.0)
			opts["bump"] = true
			stats.bump += 1
			if bool(spec.get("bump_is_height", false)):
				stats.bump_height += 1
		else:
			stats.skip_missing_bump += 1
	if spec.has("procedure_skipped"):
		stats.procedure_skipped += 1
	if spec.has("distort_skipped"):
		stats.distort_skipped += 1
	sm.shader = shader_for(opts)
	sm.render_priority = material.render_priority
	# Water is drawn after the other blended layers (a bank or moss band under it shows through it
	# whatever the camera does; transparent objects are otherwise sorted by distance, so the order
	# changed as the camera moved).
	if spec.has("water") and not additive:
		sm.render_priority = clampi(material.render_priority + 1, -128, 127)
	for key in material.get_meta_list():
		sm.set_meta(key, material.get_meta(key))
	stats.materials += 1
	return {"material": sm, "opts": opts}


# Sets the runtime state of a built material: `level` (see the header), the
# lighting of surfaces with no lightmap (`env_light`), whether the Environment
# reflects the default map (`sky_refl`), and the water's shader (refracting from
# the full level).
func configure(entry: Dictionary, level: int, env_light: float, sky_refl: bool) -> void:
	var sm: ShaderMaterial = entry.material
	sm.set_shader_parameter("surf_level", float(level))
	sm.set_shader_parameter("env_light", env_light)
	# The modern look lifts the content's reflectivity a little (it is subtle by design: the
	# diffuse alpha is mostly high); classic adds it as it is.
	sm.set_shader_parameter("env_gain", env_gain * (MODERN_ENV_BOOST if level >= 2 else 1.0))
	sm.set_shader_parameter("sky_refl", 1.0 if sky_refl else 0.0)
	sm.set_shader_parameter("env_blur", 1.0 if level >= 2 else 0.0)
	var opts: Dictionary = entry.opts
	if bool(opts.get("water", false)):
		var refract := level >= 3
		var wdepth := level >= 2
		if refract != bool(opts.get("refract", false)) or wdepth != bool(opts.get("wdepth", false)):
			opts["refract"] = refract
			opts["wdepth"] = wdepth
			sm.shader = MESH_FX.keep_fx(sm, shader_for(opts))


# ---- the area's default environment map ----

# A Sky that shows the env map `resref` (a cube map from `<resref>.dds`, or in a v18 cache from
# `<resref>.face0..5.png`, or a 2D `<resref>.dds` / `<resref>.png`) in the area's frame, for the Environment's
# reflections. Null when the cache has neither. Cached.
func sky_for(resref: String) -> Sky:
	if resref == "" or texture_dir == "":
		return null
	if _skies.has(resref):
		return _skies[resref]
	var sky: Sky = null
	var shader: Shader = load(SKY_SHADER_PATH)
	var cube: Cubemap = null
	var flat: Texture2D = null
	if CACHE_TEXTURES.is_dds_cache(texture_dir.get_base_dir()):
		# v19: one <resref>.dds, a cube map or a 2D map; the file itself says which.
		var found := CACHE_TEXTURES.dds_resource(texture_dir.path_join(resref + ".dds"), true)
		cube = found as Cubemap
		flat = found as Texture2D
	else:
		var uris: Array = []
		for i in 6:
			uris.append("%s.face%d.png" % [resref, i])
		cube = _cube(uris, texture_dir, true)
		if cube == null:
			flat = _texture_2d(texture_dir.path_join(resref + ".png"), true)
	var material := ShaderMaterial.new()
	var define := ""
	if cube != null:
		define = "#define ENV_CUBE\n"
		material.set_shader_parameter("env_cube", cube)
	elif flat != null:
		define = "#define ENV_2D\n"
		material.set_shader_parameter("env_tex", flat)
	if define != "":
		var variant := Shader.new()
		variant.code = define + shader.code
		material.shader = variant
		sky = Sky.new()
		sky.sky_material = material
		sky.radiance_size = Sky.RADIANCE_SIZE_256
		stats.sky_envmaps += 1
	_skies[resref] = sky
	return sky


func forget() -> void:
	_cubes.clear()
	_normals.clear()
	_skies.clear()

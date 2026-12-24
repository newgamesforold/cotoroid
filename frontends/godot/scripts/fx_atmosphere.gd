# SPDX-License-Identifier: GPL-3.0-or-later
#
# The atmosphere of an area at the modern effects tiers (scripts/modern_fx.gd). Owned by
# area_lighting.gd, which calls `apply` whenever the lighting changes (so the tier applies
# live) and `update` each frame. Presentation only: nothing here reaches the core.
#
#   fog      the area's own fog is the plain depth fog (area_lighting.gd, the ARE's near, far and
#            colour) at every tier; nothing here adds to it (no extra fog at
#            higher settings). Volumetric fog runs only for haze bodies (fill smoke,
#            fx_particles.gd) at tier 3+, with no haze of its own.
#   planes   tier 1+: the flat additive sheets of a room (dust, haze, glow panes:
#            material_fixups.gd) fade where they meet a surface instead of cutting a hard line.
#            Nothing in the content tells dust from the other additive meshes (the converter only
#            knows `blending additive`), so no volume is built for them; their soft edge is all.
#   sky      tier 2+: a sky surface (a sky box: a mesh far larger than a room, as the converter
#            does not mark skies; or a material marked `extras.kotor.surface.sky`) gets a second
#            pass (shaders/fx_atmosphere_sky.gdshader) with drifting clouds, twinkling stars and
#            parallax. Tier 0 and 1 leave the sky texture as it is.
extends Node

const MODERN_FX := preload("res://scripts/modern_fx.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")
const FX := preload("res://scripts/fx_particles.gd")
const SKY_SHADER_PATH := "res://shaders/fx_atmosphere_sky.gdshader"

# Where haze bodies need volumetric fog (fill smoke): the grid reaches this far, so its froxels
# are finer than the 64 m default's; the bodies are rooms and corridors.
const HAZE_BODY_LENGTH := 40.0
# Soft edge of the additive sheets: they fade within this many metres of a surface.
const PLANE_FADE := 0.9

var stats := {"sky_passes": 0, "soft_planes": 0, "haze_bodies": 0}
var _applied := false
var _haze_bodies := 0
var _env: Environment
var _camera: Camera3D
var _skies: Array = []
var _sky_shaders := {}
var _seen_sheets := -1


func setup(env: Environment, camera: Camera3D) -> void:
	CLOCK.ensure_driver()   # the sky and the haze read the effects clock
	_env = env
	_camera = camera


# Applies the tier to everything here. The area's fog (`_fogging`, `_fog`, `_fog_far`) is the
# plain depth fog of area_lighting.gd alone; it adds nothing here.
func apply(_fogging: bool, _fog: Color, _fog_far: float) -> void:
	if _env == null:
		return
	_apply_fog()
	_apply_skies()
	_apply_planes()


# ---- fog ----

# Volumetric fog runs only where haze bodies need it (fill smoke, fx_particles.gd). The
# Environment adds no haze of its own: the bodies are all that shows.
func _apply_fog() -> void:
	_applied = true
	_haze_bodies = FX.haze_bodies(get_tree(), MODERN_FX.tier) if is_inside_tree() else 0
	stats.haze_bodies = _haze_bodies
	_env.volumetric_fog_enabled = _haze_bodies > 0
	if _haze_bodies > 0:
		_env.volumetric_fog_density = 0.0
		_env.volumetric_fog_albedo = Color.WHITE
		_env.volumetric_fog_emission = Color.BLACK
		_env.volumetric_fog_ambient_inject = 0.0
		_env.volumetric_fog_length = HAZE_BODY_LENGTH


func update(_delta: float, _actors: Array) -> void:
	if FIXUPS.sheet_serial != _seen_sheets:
		_seen_sheets = FIXUPS.sheet_serial
		_apply_planes()
	# A haze body appeared or went (a model loaded or freed, the tier changed): volumetric fog follows, and the emitters
	# are told at once, since a body shows only while it runs.
	if _env != null and _applied and is_inside_tree() \
			and (FX.haze_bodies(get_tree(), MODERN_FX.tier) > 0) != (_haze_bodies > 0):
		_apply_fog()
		FX.forget_environment()
		FX.apply_all(get_tree(), MODERN_FX.tier)


# ---- additive sheets ----

func _apply_planes() -> void:
	var on := MODERN_FX.at_least(MODERN_FX.LOW)
	var live := 0
	for found in FIXUPS.sheets:
		var material := found.get_ref() as StandardMaterial3D
		if material == null:
			continue
		live += 1
		if material.proximity_fade_enabled != on:
			material.proximity_fade_enabled = on
		if on:
			material.proximity_fade_distance = PLANE_FADE
	stats.soft_planes = live if on else 0


# ---- sky ----

# A surface that is a sky was found (area_lighting.process_model): `material` is what the surface
# shows. Two signals say so, both from the content's data: the surface material is marked
# (`extras.kotor.surface.sky`, which surface_materials.gd reads) and the mesh is a sky box, that
# is far larger than a room (area_lighting.gd HUGE_MESH_SIZE: the faces of a window's sky are
# about a kilometre wide). The converter does not mark skies yet, so the second signal is the one
# that fires. Additive materials (glows, layers of light) get no pass.
func note_sky(material: Material, extent := Vector3.ZERO, marked := false, lid := false) -> void:
	var tex := _albedo_of(material)
	if tex == null or _is_additive_material(material) or material.next_pass != null:
		return
	if not is_sky_surface(material, extent, marked, lid):
		return
	for entry in _skies:
		if entry.material == material:
			return
	var cull_off := _is_two_sided(material)
	var pass_material := ShaderMaterial.new()
	pass_material.shader = _sky_shader(cull_off, edges_clamped(material))
	_skies.append({"material": material, "pass": pass_material})
	_apply_skies()


func forget() -> void:
	for entry in _skies:
		if is_instance_valid(entry.material):
			entry.material.next_pass = null
	_skies.clear()
	stats.sky_passes = 0
	FIXUPS.sheets.clear()


static func _albedo_of(material: Material) -> Texture2D:
	if material is StandardMaterial3D:
		return (material as StandardMaterial3D).albedo_texture
	if material is ShaderMaterial:
		return (material as ShaderMaterial).get_shader_parameter("albedo_tex") as Texture2D
	return null


static func _color_of(material: Material) -> Color:
	if material is StandardMaterial3D:
		return (material as StandardMaterial3D).albedo_color
	if material is ShaderMaterial:
		var c: Variant = (material as ShaderMaterial).get_shader_parameter("albedo_color")
		return c if c is Color else Color.WHITE
	return Color.WHITE


static func _is_two_sided(material: Material) -> bool:
	if material is StandardMaterial3D:
		return (material as StandardMaterial3D).cull_mode == BaseMaterial3D.CULL_DISABLED
	if material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		return (material as ShaderMaterial).shader.code.contains("cull_disabled")
	return false


static func _is_additive_material(material: Material) -> bool:
	if material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		return (material as ShaderMaterial).shader.code.contains("blend_add")
	if material.has_meta("extras"):
		var extras: Variant = material.get_meta("extras", null)
		if extras is Dictionary and extras.get("kotor", {}) is Dictionary:
			return extras["kotor"].get("blending", "") == "additive"
	return false


func _sky_shader(cull_off: bool, clamped := false) -> Shader:
	var key := "%s|%s" % [cull_off, clamped]
	if not _sky_shaders.has(key):
		var base: Shader = load(SKY_SHADER_PATH)
		var shader := Shader.new()
		var code := base.code
		if cull_off:
			code = code.replace("render_mode unshaded,", "render_mode cull_disabled, unshaded,")
		if clamped:
			code = code.replace("filter_linear_mipmap, repeat_enable;", "filter_linear_mipmap, repeat_disable;")
		shader.code = code
		_sky_shaders[key] = shader
	return _sky_shaders[key]


# ---- sky box edges ----

## Whether every UV of `mesh`'s surface lies inside the texture (0..1, a hair of slack): a face that
## shows its texture once, as a sky box's faces do (the content insets them by about a texel), not
## one that tiles it.
static func uvs_within_unit(mesh: Mesh, surface: int) -> bool:
	if mesh == null or surface < 0 or surface >= mesh.get_surface_count():
		return false
	var arrays := mesh.surface_get_arrays(surface)
	var uvs: Variant = arrays[Mesh.ARRAY_TEX_UV] if arrays.size() > Mesh.ARRAY_TEX_UV else null
	if not (uvs is PackedVector2Array) or (uvs as PackedVector2Array).is_empty():
		return false
	const SLACK := 0.001
	for uv in uvs as PackedVector2Array:
		if uv.x < -SLACK or uv.y < -SLACK or uv.x > 1.0 + SLACK or uv.y > 1.0 + SLACK:
			return false
	return true


## A sky box's faces meet edge to edge, and the content paints each face's texture to match its
## neighbours there; but a face texture's own opposite edges differ (a side face is sky at the top
## and horizon at the bottom). Sampled with wrapping (the converter's glTF sampler is REPEAT), the
## far mip levels blend each edge with the opposite one, so every join of the box shows as a band
## of the wrong colour. Clamped to the edge, the joins meet. Only a StandardMaterial3D can be
## changed here; a surface shader sky clamps by its EDGE_CLAMP variant (surface_materials.gd).
static func clamp_sky_edges(material: Material) -> void:
	if material is StandardMaterial3D:
		(material as StandardMaterial3D).texture_repeat = false


static func edges_clamped(material: Material) -> bool:
	if material is StandardMaterial3D:
		return not (material as StandardMaterial3D).texture_repeat
	if material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		return (material as ShaderMaterial).shader.code.contains("#define EDGE_CLAMP\n")
	return false


func _apply_skies() -> void:
	var on := MODERN_FX.at_least(MODERN_FX.FAST)
	var live := 0
	for entry in _skies:
		var material: Material = entry.material
		if not is_instance_valid(material):
			continue
		var pass_material: ShaderMaterial = entry.pass
		if on:
			pass_material.set_shader_parameter("albedo_tex", _albedo_of(material))
			pass_material.set_shader_parameter("albedo_color", _color_of(material))
			if material.next_pass != pass_material:
				material.next_pass = pass_material
			live += 1
		elif material.next_pass == pass_material:
			material.next_pass = null
	stats.sky_passes = live


# ---- what is a sky ----

## A sky box's faces are about a kilometre wide: both of the two longest sides of its box reach this.
const SKY_MIN_EXTENT := 500.0
## A sky texture is a gradient, not one flat colour: the spread of its brightness is at least this.
const SKY_MIN_SPREAD := 0.04
const SKY_SAMPLES := 24

static var _sky_texture_cache := {}


## Whether a surface gets the cloud and star pass. `marked`: the content says it is a sky
## (`extras.kotor.surface.sky`). Otherwise the data must say so: an opaque, unlit surface with no
## environment map, on a mesh whose two longest sides reach SKY_MIN_EXTENT (a sky box, not a long
## wall, a light beam or a tree), whose texture is a gradient with nothing cut out of it. A
## skyline billboard (blended, cut out), a lightmapped room part, a flat colour (a grey wall box, a
## black GUI box) and a planet disc in a cutscene backdrop (smaller than a sky box) are not skies.
## `lid`: the model already has faces that pass, so this one is another face of the same sky box
## and need not be a gradient (Tatooine's top face is nearly one navy: spread 0.021); it must still
## be opaque, uncut and as large.
static func is_sky_surface(material: Material, extent: Vector3, marked: bool, lid := false) -> bool:
	if material == null or not _is_opaque_unlit(material):
		return false
	var tex := _albedo_of(material)
	if tex == null:
		return false
	if not marked:
		var sides := [extent.x, extent.y, extent.z]
		sides.sort()
		if sides[1] < SKY_MIN_EXTENT:
			return false
	return texture_is_sky_like(tex, 0.0 if lid else SKY_MIN_SPREAD)


## The texture test alone: no cut-out texels and a spread of brightness (not one flat colour).
static func texture_is_sky_like(tex: Texture2D, min_spread := SKY_MIN_SPREAD) -> bool:
	var key := tex.get_instance_id()
	if not _sky_texture_cache.has(key):
		_sky_texture_cache[key] = _texture_spread(tex)
	var spread: float = _sky_texture_cache[key]
	return spread >= 0.0 and spread >= min_spread


## The spread of a texture's brightness, or -1 when it has cut-out texels or no image.
static func _texture_spread(tex: Texture2D) -> float:
	var image := tex.get_image()
	if image != null and not image.is_empty():
		if image.is_compressed():
			image.decompress()
		image.convert(Image.FORMAT_RGBA8)
		var w := image.get_width()
		var h := image.get_height()
		var sum := 0.0
		var sum_sq := 0.0
		var cut := false
		for j in SKY_SAMPLES:
			for i in SKY_SAMPLES:
				var c := image.get_pixel(mini(w - 1, i * w / SKY_SAMPLES), mini(h - 1, j * h / SKY_SAMPLES))
				var l := 0.299 * c.r + 0.587 * c.g + 0.114 * c.b
				sum += l
				sum_sq += l * l
				cut = cut or c.a < 0.9
		var n := float(SKY_SAMPLES * SKY_SAMPLES)
		var variance := maxf(sum_sq / n - (sum / n) * (sum / n), 0.0)
		if not cut:
			return sqrt(variance)
	return -1.0


static func _is_opaque_unlit(material: Material) -> bool:
	if material is StandardMaterial3D:
		var std := material as StandardMaterial3D
		if std.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED or std.ao_texture != null:
			return false
	elif material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		var code := (material as ShaderMaterial).shader.code
		for banned in ["#define ALPHA_BLEND\n", "#define ALPHA_SCISSOR\n", "#define ADDITIVE\n", "#define HAS_LIGHTMAP\n", "#define ENV_CUBE\n", "#define ENV_2D\n", "#define ENV_SKY\n", "#define WATER\n"]:
			if banned in code:
				return false
	else:
		return false
	if material.has_meta("extras"):
		var extras: Variant = material.get_meta("extras", null)
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if kotor is Dictionary and (kotor.get("lightmap", null) != null or kotor.get("blending", "") == "additive"):
			return false
	return true


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_sky_texture_cache.clear()

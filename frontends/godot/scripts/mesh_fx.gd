# SPDX-License-Identifier: GPL-3.0-or-later
#
# Swaying and glowing models (converter version 15). Two things the
# content keys on meshes and lights that Godot's importer does not carry:
#
# 1. Danglymeshes (scripts/dangly.gd moves them). `prepare` finds the meshes with
#    `extras.kotor.mesh.dangly` whose primitive has the per-vertex weight
#    (TEXCOORD_2 -> CUSTOM0.x), notes the free end (`anchor`) and puts their
#    materials on a shader that can displace the vertices.
# 2. Mesh tracks and light tracks. The converter writes each clip's keyed mesh
#    controllers (`selfillumcolor`, `alpha`) as `extras.kotor.mesh_tracks` and the
#    keyed light controllers (`color`, `radius`, `multiplier`) as
#    `extras.kotor.light_tracks` (ADR-0004 sections 17 and 19). Like
#    scripts/emitters.gd, `read_tracks(state)` takes them from the document JSON
#    (the importer drops animation extras), `bind` lists what a model keys, and
#    `drive` samples the clip its AnimationPlayer plays (or the `default` clip
#    looped on the presentation clock) every frame:
#      - self illumination: the glow colour, added to the surface's emission (diffuse
#        x colour, so the tonemapper and glow pick it up), as an instance uniform
#      - alpha: the opacity; an opaque material is drawn through a blended twin
#        only while the alpha is below 1
#      - light colour, radius and multiplier: the OmniLight3D that area_lighting.gd
#        made for the light node
#
# Why a shader of our own. Godot gives no access to the code of the importer's
# StandardMaterial3D, so a danglymesh or a tracked mesh whose material is a plain
# StandardMaterial3D gets shaders/model_fx.gdshader instead, which does what the
# importer's material does for what the converter writes (a diffuse texture and
# colour, roughness 1, metallic 0, opaque / masked / blended, double-sided,
# additive) plus the displacement and the instance parameters. A material that
# is already one of ours (the room shader of area_lighting.gd, surface.gdshader)
# keeps its object, so the lighting mode and the surface level still reach it:
# its shader is replaced in place by the same code with `#define FX`. Nothing
# else is changed: a StandardMaterial3D with features the converter never writes
# (normal map, emission, ...) is left as it is and counted as unsupported. The
# materials are shared by every creature that uses the model; the per-mesh values
# are instance uniforms (shaders/model_fx.gdshaderinc).
#
# Force fields and holograms (modern effects, group D). A mesh some clip keys the opacity of
# (an `alpha` track) whose material is additive or translucent takes #define HOLO in its
# shader: a fresnel edge, drifting scanlines and a slow shimmer (shaders/model_fx.gdshaderinc),
# at effects tier 1 and up. Decided from the data alone; a glow-only mesh (a lamp, a panel) or
# an opaque one gets none. Hit ripples (scripts/fx_field_ripple.gd) run on these meshes: they are in the
# group that a shot which strikes a wall can ripple.
#
# `--tracks=0|1` (default 1; F2) turns the glow, fade and light tracks off.
extends RefCounted

const CLIP_SHARE := preload("res://scripts/clip_share.gd")
const EMITTERS := preload("res://scripts/emitters.gd")
const FIELD_RIPPLE := preload("res://scripts/fx_field_ripple.gd")
const CLOCK := preload("res://scripts/fx_clock.gd")
const FIXUPS := preload("res://scripts/material_fixups.gd")
const MODERN_FX := preload("res://scripts/modern_fx.gd")

const STD_SHADER_PATH := "res://shaders/model_fx.gdshader"
const TRACKS_META := "cotoroid_mesh_tracks"    # {clip -> {"length", "meshes": {name -> {controller -> track}}, "lights": {...}}}
const BOUND_META := "cotoroid_mesh_fx_bound"    # on an instance: {"meshes": [...], "lights": [...]}
const HOLO_DEPTH_SHADER_PATH := "res://shaders/fx_holo_depth.gdshader"
const HOLO_META := "cotoroid_holo"             # on a material that has the force-field touch
const FX_META := "cotoroid_fx"                 # on a MeshInstance3D that prepare handled
const TWIN_META := "cotoroid_fx_twin"           # on a material: its blended twin
const DEFAULT_CLIP := "default"
const MESH_GLOW := "selfillumcolor"
## The lamps that count down to a race, by the names of their meshes in both games, and the colour each shines in, linear.
## Their glow is nearly white in the files. What is below nothing takes daylight of the other colours away, which would
## make the lamp pale. The sheet of glow around a lamp has the same name with GLOW_SHEET after it. The Siloxide frontend has the
## same colours (`area/signals.rs`).
const SIGNALS := {
	"slightred": Vector3(0.5, -1.0, -1.0),
	"slightyellow": Vector3(0.5, 0.05, -1.0),
	"slightgreen": Vector3(-1.0, 0.45, -0.3),
}
const GLOW_SHEET := "01"
## How much brighter such a sheet is than the lamp itself. The tonemapper turns the brightest light pale, so the strength is
## in what shines around the lamp.
const SIGNAL_GLOW := 2.4
const MESH_ALPHA := "alpha"
const DANGLY_GROUP := "cotoroid_dangly"      # scripts/dangly.gd GROUP

## `--tracks`, F2: the glow, fade and light tracks.
static var tracks_enabled := true
## The AreaLighting node, for `adopt_material` of the twins and the light tracks.
static var lighting: Object = null

# Counts over the process, for the HUD and the checks.
static var stats := {
	"dangly": 0,            # danglymeshes found
	"dangly_weighted": 0,   # ... with the per-vertex weight in CUSTOM0 (they sway)
	"dangly_static": 0,     # ... without it (they stay as authored)
	"tracked": 0,           # meshes that some clip or key set drives
	"materials": 0,         # materials converted or re-shaded
	"unsupported": 0,       # surfaces left alone: a material with features the converter never writes
	"twins": 0,             # blended twins made
	"fade_no_twin": 0,      # fades that cannot be drawn: a masked material
	"holo": 0,              # materials given the force-field touch
}

static var _fx_shaders := {}   # source shader instance id (+ blend) -> {"source", "fx"}
static var _std_shaders := {}  # modes + defines -> Shader
static var _sprite_of := {}    # texture instance id -> whether it is a glow sprite (is_glow_sprite)


static func _kotor(node: Node) -> Dictionary:
	if not node.has_meta("extras"):
		return {}
	var extras: Variant = node.get_meta("extras", null)
	if not (extras is Dictionary):
		return {}
	var kotor: Variant = extras.get("kotor", null)
	return kotor if kotor is Dictionary else {}


static func parse_args(args: PackedStringArray) -> PackedStringArray:
	var rest := PackedStringArray()
	for arg in args:
		if arg.begins_with("--tracks="):
			var value := arg.substr(9)
			if value == "0":
				tracks_enabled = false
			elif value == "1":
				tracks_enabled = true
			else:
				printerr("unknown --tracks value: %s" % value)
		else:
			rest.append(arg)
	return rest


static func text() -> String:
	return "mesh fx %s: dangly %d (sway %d, static %d), tracked meshes %d, materials %d (unsupported %d, twins %d, fade without twin %d)" % [
		"on" if tracks_enabled else "off", stats.dangly, stats.dangly_weighted, stats.dangly_static, stats.tracked,
		stats.materials, stats.unsupported, stats.twins, stats.fade_no_twin]


# ---------------------------------------------------------------- tracks

## The clips' keyed mesh and light controllers of a converted model, from the
## document JSON of `state` (a GLTFState after `append_from_file`):
## {clip -> {"length": seconds, "meshes": {lowercase node name -> {controller -> track}},
## "lights": {...}}} with a track as `EMITTERS.read_tracks` has it ({"c", "t", "v"}).
## Empty when the cache has none (converter version 14 or older). Malformed entries
## are skipped.
static func read_tracks(state: GLTFState) -> Dictionary:
	var out := {}
	var animations: Variant = state.get_json().get("animations", [])
	if not animations is Array:
		return out
	for a in animations:
		if not a is Dictionary or not a.has("name"):
			continue
		var extras: Variant = a.get("extras", {})
		var kotor: Variant = extras.get("kotor", {}) if extras is Dictionary else {}
		if not kotor is Dictionary:
			continue
		var meshes := {}
		var lights := {}
		var length := float(kotor.get("length", 0.0))
		for pair in [["mesh_tracks", meshes], ["light_tracks", lights]]:
			var list: Variant = kotor.get(pair[0], null)
			if not list is Array:
				continue
			for t in list:
				var track: Dictionary = EMITTERS._make_track(t)
				if track.is_empty():
					continue
				var times: PackedFloat32Array = track["t"]
				length = maxf(length, times[times.size() - 1])
				var node_name := str(t["name"]).to_lower()
				var by_node: Dictionary = pair[1]
				if not by_node.has(node_name):
					by_node[node_name] = {}
				by_node[node_name][str(t["controller"]).to_lower()] = track
		if not meshes.is_empty() or not lights.is_empty():
			out[String(a["name"])] = {"length": length, "meshes": meshes, "lights": lights}
	return out


# ---------------------------------------------------------------- prepare

## Gets the meshes of `root` (a model template: the scene generated from a .glb,
## after `lighting.process_model`) ready: the danglymeshes and the meshes some clip
## or key sets drive take shaders that can sway and glow. Call once per template.
## Returns the counts of this model.
static func prepare(root: Node3D) -> Dictionary:
	CLOCK.ensure_driver()   # force fields and holograms read the effects clock
	var out := {"dangly": 0, "sway": 0, "tracked": 0}
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	var targets := {}
	var alpha_keyed := {}
	for clip in tracks:
		for node_name in tracks[clip]["meshes"]:
			targets[node_name] = true
			if tracks[clip]["meshes"][node_name].has(MESH_ALPHA):
				alpha_keyed[node_name] = true
	var done := {}
	# A figure is a model with a skinned body. Its unskinned parts (a head, whose eyeballs sit behind the face)
	# are part of the hologram figure too, so they take the front-surface pass with it.
	var figure := false
	for found in root.find_children("*", "MeshInstance3D", true, false):
		if (found as MeshInstance3D).mesh != null and _has_weights((found as MeshInstance3D).mesh):
			figure = true
			break
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if mi.mesh == null:
			continue
		var kotor := _kotor(mi)
		var mesh_kotor: Dictionary = kotor.get("mesh", {}) if kotor.get("mesh", null) is Dictionary else {}
		var dangly: Variant = mesh_kotor.get("dangly", null)
		var node_name := String(mi.name).to_lower()
		var tracked := targets.has(node_name)
		var info := {}
		if dangly is Dictionary:
			stats.dangly += 1
			out.dangly += 1
			var weighted := _has_weights(mi.mesh)
			if weighted and str(dangly.get("weight_attribute", "")) == "TEXCOORD_2":
				info["dangly"] = {
					"displacement": float(dangly.get("displacement", 0.0)),
					"tightness": float(dangly.get("tightness", 0.0)),
					"period": float(dangly.get("period", 0.0)),
					"anchor": _anchor(mi.mesh),
				}
				stats.dangly_weighted += 1
				out.sway += 1
			else:
				stats.dangly_static += 1
		if tracked:
			info["tracked"] = true
			stats.tracked += 1
			out.tracked += 1
		if info.is_empty():
			continue
		var any := false
		# A mesh that starts unseen (static alpha 0, converter version 23) is a signal the content turns on, such as
		# the swoop race's start lights, not a standing field: it fades without the hologram look.
		var holo_mesh: bool = tracked and alpha_keyed.has(node_name) and _rest_alpha(mi) > 0.0
		for s in mi.mesh.get_surface_count():
			var material := mi.mesh.surface_get_material(s)
			if material == null:
				continue
			var holo := holo_mesh and is_holo_material(material)
			var done_key := [material, holo]
			if not done.has(done_key):
				done[done_key] = _fx_material(material, holo)
			var made: Material = done[done_key]
			# A figure (a model with a skinned body) that is a hologram shows its front surface only.
			if holo and made is ShaderMaterial and (made as ShaderMaterial).next_pass == null and figure:
				_add_depth_pass(made as ShaderMaterial, (made as ShaderMaterial).shader.code)
			if made != null:
				if made != material:
					mi.mesh.surface_set_material(s, made)
				if holo:
					FIELD_RIPPLE.mark(mi)
				any = true
			else:
				stats.unsupported += 1
		if any:
			mi.set_meta(FX_META, info)
			if info.has("dangly"):
				mi.add_to_group(DANGLY_GROUP)
	return out


# Whether the mesh's first surface has the weight channel (CUSTOM0 as two floats).
static func _has_weights(mesh: Mesh) -> bool:
	if not mesh is ArrayMesh:
		return false
	for s in mesh.get_surface_count():
		var fmt: int = mesh.surface_get_format(s)
		if fmt & Mesh.ARRAY_FORMAT_CUSTOM0:
			return true
	return false


# The centroid of the free vertices (by their weights), in the mesh's own space; the
# middle of its box when the arrays cannot be read.
static func _anchor(mesh: Mesh) -> Vector3:
	var sum := Vector3.ZERO
	var total := 0.0
	for s in mesh.get_surface_count():
		if not (mesh.surface_get_format(s) & Mesh.ARRAY_FORMAT_CUSTOM0):
			continue
		var arrays := mesh.surface_get_arrays(s)
		if arrays.size() <= Mesh.ARRAY_CUSTOM0:
			continue
		var vertices: Variant = arrays[Mesh.ARRAY_VERTEX]
		var custom: Variant = arrays[Mesh.ARRAY_CUSTOM0]
		if not vertices is PackedVector3Array or not custom is PackedFloat32Array:
			continue
		var stride := 2
		if custom.size() == vertices.size() * 4:
			stride = 4
		if custom.size() < vertices.size() * stride:
			continue
		for i in vertices.size():
			var w: float = custom[i * stride]
			if w > 0.0:
				sum += vertices[i] * w
				total += w
	if total > 0.0:
		return sum / total
	return mesh.get_aabb().get_center()


# ---------------------------------------------------------------- materials

# The material to show in place of `material` for a mesh that sways or glows, `material`
# itself when only its shader changed, or null when it cannot (unsupported).
static func _fx_material(material: Material, holo := false) -> Material:
	if material is ShaderMaterial:
		var sm := material as ShaderMaterial
		if sm.shader == null:
			return null
		var shader := _fx_shader(sm.shader, false, holo)
		if shader == null:
			return null
		var target := sm
		if holo:
			# A copy, so that a mesh sharing the material without the touch keeps it plain.
			target = sm.duplicate() as ShaderMaterial
			for key in sm.get_meta_list():
				target.set_meta(key, sm.get_meta(key))
			if is_instance_valid(lighting) and lighting.has_method("adopt_material"):
				lighting.adopt_material(target, sm)
			target.set_meta(HOLO_META, true)
			stats.holo += 1
		target.shader = shader
		target.set_meta("cotoroid_fx", true)
		stats.materials += 1
		return target
	if material is StandardMaterial3D:
		return _from_standard(material as StandardMaterial3D, holo)
	return null


## Whether `material` is additive or translucent (drawn blended, not opaque or masked): the
## material half of the force-field rule (the other half is a keyed `alpha` track). An additive glow sprite
## (a bright spot on black, such as the Ebon Hawk's flickering engine exhaust) is not a field: the field look
## covers the whole sheet and would draw it as a banded rectangle (ADR-0049 amendment 9).
static func is_holo_material(material: Material) -> bool:
	if material is StandardMaterial3D:
		var std := material as StandardMaterial3D
		var extras: Variant = std.get_meta("extras") if std.has_meta("extras") else null
		var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
		if (kotor is Dictionary and kotor.get("blending", "") == "additive") or std.blend_mode == BaseMaterial3D.BLEND_MODE_ADD:
			return not is_glow_sprite(std.albedo_texture)
		return std.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED and std.transparency != BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR
	if material is ShaderMaterial and (material as ShaderMaterial).shader != null:
		var sm := material as ShaderMaterial
		var code := sm.shader.code
		if "#define SKY\n" in code:
			return false
		if "#define ADDITIVE\n" in code:
			return not is_glow_sprite(sm.get_shader_parameter("albedo_tex") as Texture2D)
		return "#define ALPHA_BLEND\n" in code
	return false


## Whether a texture is a glow sprite: dark at its border (mean brightness under 0.06 on the outer ring of a
## 16x16 copy) and bright in its middle (over 0.4 on the centre 4x4). A field's texture covers the sheet.
static func is_glow_sprite(texture: Texture2D) -> bool:
	if texture == null:
		return false
	var key := texture.get_instance_id()
	if _sprite_of.has(key):
		return _sprite_of[key]
	var result := false
	var img := texture.get_image()
	if img != null and not img.is_empty():
		img = img.duplicate() as Image
		if img.is_compressed():
			img.decompress()
		if not img.is_compressed():
			img.resize(16, 16, Image.INTERPOLATE_BILINEAR)
			var ring := 0.0
			var ring_n := 0
			var centre := 0.0
			for y in 16:
				for x in 16:
					var l := img.get_pixel(x, y).get_luminance()
					if x == 0 or y == 0 or x == 15 or y == 15:
						ring += l
						ring_n += 1
					elif x >= 6 and x < 10 and y >= 6 and y < 10:
						centre += l
			result = ring / float(ring_n) < 0.06 and centre / 16.0 > 0.4
	_sprite_of[key] = result
	return result


# The code of `source` with `#define FX` (and FX_BLEND for the blended twin) in front,
# for a shader of ours that has the FX parts; null for any other.
static func _fx_shader(source: Shader, blend: bool, holo := false) -> Shader:
	var key := "%d|%s|%s" % [source.get_instance_id(), blend, holo]
	if _fx_shaders.has(key):
		return _fx_shaders[key]["fx"]
	var code := source.code
	var made: Shader = null
	if "model_fx.gdshaderinc" in code or "fx_displace" in code:
		var prefix := "#define FX_BLEND\n" if blend else ""
		if holo and not ("#define HOLO\n" in code):
			prefix += "#define HOLO\n"
		if not code.begins_with("#define FX\n") and not ("\n#define FX\n" in code):
			prefix = "#define FX\n" + prefix
		if prefix == "":
			made = source
		else:
			made = Shader.new()
			made.code = prefix + code
	_fx_shaders[key] = {"source": source, "fx": made}
	return made


# A material's shader sets, for a rebuilt shader (surface_materials.gd re-swaps the water's):
## `shader` made fx again when `material` is marked; otherwise `shader`.
static func keep_fx(material: Material, shader: Shader) -> Shader:
	if material.has_meta("cotoroid_fx"):
		var fx := _fx_shader(shader, false, material.has_meta(HOLO_META))
		if fx != null:
			return fx
	return shader


## Whether `std` only has what the converter writes (a diffuse texture and colour, roughness,
## metallic, alpha mode, culling): the materials model_fx.gdshader and the corpse dissolve
## (scripts/fx_surface_dissolve.gd) can stand in for.
static func is_plain_standard(std: StandardMaterial3D) -> bool:
	return not (std.normal_enabled or std.emission_enabled or std.ao_enabled or std.ao_texture != null \
			or std.rim_enabled or std.clearcoat_enabled or std.heightmap_enabled \
			or std.backlight_enabled or std.subsurf_scatter_enabled or std.refraction_enabled \
			or std.billboard_mode != BaseMaterial3D.BILLBOARD_DISABLED \
			or std.shading_mode == BaseMaterial3D.SHADING_MODE_PER_VERTEX or std.uv1_triplanar)


## The model_fx.gdshader material that draws `std` with the directional room light of a probed
## actor (AMBIENT_DIR, scripts/lightmap_probes.gd), or null when `std` is not a plain lit material.
static func lit_from_standard(std: StandardMaterial3D) -> ShaderMaterial:
	var made := _from_standard(std)
	if made is ShaderMaterial and "#define AMBIENT_DIR\n" in (made as ShaderMaterial).shader.code:
		return made as ShaderMaterial
	return null


static func _from_standard(std: StandardMaterial3D, holo := false) -> Material:
	if not is_plain_standard(std):
		return null
	var kotor_extras: Variant = std.get_meta("extras") if std.has_meta("extras") else null
	var kotor: Variant = kotor_extras.get("kotor", null) if kotor_extras is Dictionary else null
	var additive: bool = (kotor is Dictionary and kotor.get("blending", "") == "additive") \
			or std.blend_mode == BaseMaterial3D.BLEND_MODE_ADD
	var alpha := 0
	if std.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		alpha = 1
	elif std.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
		alpha = 2
	if additive:
		alpha = 2
	var modes := "diffuse_burley, specular_schlick_ggx"
	var defines := "#define FX\n"
	if additive or std.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED:
		modes += ", unshaded"
	if additive:
		modes += ", blend_add, fog_disabled"
		defines += "#define ADDITIVE\n"
	if std.cull_mode == BaseMaterial3D.CULL_DISABLED:
		modes += ", cull_disabled"
	elif std.cull_mode == BaseMaterial3D.CULL_FRONT:
		modes += ", cull_front"
	if std.disable_fog and not additive:
		modes += ", fog_disabled"
	# An ordinary blended surface still writes depth where it is opaque (see
	# material_fixups.gd), whichever of prepare and the fix-ups ran first. Not for holograms.
	if not holo and (std.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS or FIXUPS.blend_writes_depth(std)):
		modes += ", depth_prepass_alpha"
	if alpha == 1:
		defines += "#define ALPHA_SCISSOR\n"
		# Alpha to coverage on the cut-out edge at the modern tiers (with MSAA; material_fixups.gd).
		if MODERN_FX.at_least(1):
			modes += ", alpha_to_coverage"
			defines += "#define ALPHA_A2C\n"
	elif alpha == 2:
		defines += "#define ALPHA_BLEND\n"
	if std.vertex_color_use_as_albedo:
		defines += "#define VERTEX_COLOUR\n"
	var holo_on := holo and alpha == 2
	if holo_on:
		defines += "#define HOLO\n"
	# A lit surface takes the directional room light of a probed actor (actor_ambient.gdshaderinc).
	if not (additive or holo_on or std.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED):
		defines += "#define AMBIENT_DIR\n"
	var key := modes + "|" + defines
	if not _std_shaders.has(key):
		var base: Shader = load(STD_SHADER_PATH)
		var shader := Shader.new()
		shader.code = defines + base.code.replace("render_mode diffuse_burley, specular_schlick_ggx;", "render_mode %s;" % modes)
		_std_shaders[key] = shader
	var sm := ShaderMaterial.new()
	sm.shader = _std_shaders[key]
	if std.albedo_texture != null:
		sm.set_shader_parameter("albedo_tex", std.albedo_texture)
	sm.set_shader_parameter("albedo_color", std.albedo_color)
	sm.set_shader_parameter("roughness_value", std.roughness)
	sm.set_shader_parameter("metallic_value", std.metallic)
	sm.set_shader_parameter("scissor_threshold", std.alpha_scissor_threshold)
	sm.render_priority = std.render_priority
	for key_ in std.get_meta_list():
		sm.set_meta(key_, std.get_meta(key_))
	sm.set_meta("cotoroid_fx", true)
	if holo_on:
		sm.set_meta(HOLO_META, true)
		stats.holo += 1
	stats.materials += 1
	return sm


# A translucent hologram draws only its front surface: a depth-only pass (shaders/fx_holo_depth.gdshader)
# is chained to the colour material with a lower render priority, so it is drawn before the colour of
# every hologram surface and the parts behind the front one (eyeballs, teeth) fail the depth test.
# `code` is the colour shader's text, for its culling.
static func _add_depth_pass(colour: ShaderMaterial, code: String) -> void:
	var cull := ""
	if "cull_disabled" in code:
		cull = ", cull_disabled"
	elif "cull_front" in code:
		cull = ", cull_front"
	var key := "depth|" + cull
	if not _std_shaders.has(key):
		var base: Shader = load(HOLO_DEPTH_SHADER_PATH)
		var shader := Shader.new()
		shader.code = base.code.replace("blend_mix;", "blend_mix" + cull + ";")
		_std_shaders[key] = shader
	var depth := ShaderMaterial.new()
	depth.shader = _std_shaders[key]
	depth.render_priority = clampi(colour.render_priority - 10, -128, 127)
	colour.next_pass = depth


# Whether `material` is drawn opaque by a shader that has the FX parts (so a
# blended twin of it can fade).
static func _is_opaque_fx(material: Material) -> bool:
	if not (material is ShaderMaterial) or (material as ShaderMaterial).shader == null:
		return false
	var code := (material as ShaderMaterial).shader.code
	if not ("#define FX\n" in code):
		return false
	return not ("#define ALPHA_BLEND\n" in code or "#define ALPHA_SCISSOR\n" in code or "#define SKY\n" in code)


# The blended twin of an opaque FX material: same parameters, the shader with
# FX_BLEND. Made once, registered with the lighting so its mode follows. Null when
# `material` is not one.
static func _twin_of(material: Material) -> Material:
	if material == null:
		return null
	if material.has_meta(TWIN_META):
		# (A duplicate carries its original's metadata, but not its twin.)
		var known: Variant = material.get_meta(TWIN_META)
		if known is Material and int(known.get_meta("cotoroid_twin_of", 0)) == material.get_instance_id():
			return known
	if not _is_opaque_fx(material):
		return null
	var sm := material as ShaderMaterial
	var twin := sm.duplicate() as ShaderMaterial
	twin.shader = _fx_shader(sm.shader, true)
	if twin.shader == null:
		return null
	for key in sm.get_meta_list():
		twin.set_meta(key, sm.get_meta(key))
	twin.remove_meta(TWIN_META)
	twin.set_meta("cotoroid_twin_of", sm.get_instance_id())
	if is_instance_valid(lighting) and lighting.has_method("adopt_material"):
		lighting.adopt_material(twin, sm)
	sm.set_meta(TWIN_META, twin)
	stats.twins += 1
	return twin


# ---------------------------------------------------------------- bind and drive

## Lists what some clip or key of `root` (an instance, not yet or already in the
## tree) sets: tracked meshes and lights, for `drive`. Returns the number listed.
static func bind(root: Node) -> int:
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	var light_names := {}
	for clip in tracks:
		for node_name in tracks[clip]["lights"]:
			light_names[node_name] = true
	var meshes := []
	for found in root.find_children("*", "MeshInstance3D", true, false):
		var mi := found as MeshInstance3D
		if not mi.has_meta(FX_META):
			continue
		var info: Dictionary = mi.get_meta(FX_META)
		if not info.has("tracked"):
			continue
		meshes.append({
			"mi": mi, "name": String(mi.name).to_lower(),
			"blended": false, "rest": [], "alpha": 1.0, "glow": Vector4(-1.0, 0.0, 0.0, 0.0),
			"rest_alpha": _rest_alpha(mi),
		})
		_mark_signal(meshes[-1])
	var lights := []
	if not light_names.is_empty():
		for found in root.find_children("*", "Node3D", true, false):
			var node := found as Node3D
			if not light_names.has(String(node.name).to_lower()):
				continue
			var light := node.get_node_or_null("ModelLight") as OmniLight3D
			if light != null:
				lights.append({"light": light, "name": String(node.name).to_lower(), "on": false})
	if meshes.is_empty() and lights.is_empty():
		return 0
	root.set_meta(BOUND_META, {"meshes": meshes, "lights": lights})
	return meshes.size() + lights.size()


## Chooses the clip and time for `root` and calls `update`: the clip `player` (the
## model's AnimationPlayer, or null) has assigned, at its position; else the
## `default` clip looped at `clock`. Returns the clip used ("" when nothing is bound).
static func drive(root: Node, player: AnimationPlayer, clock: float) -> String:
	if not root.has_meta(BOUND_META):
		return ""
	var clip := DEFAULT_CLIP
	var time := clock
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	if player != null and player.assigned_animation != "":
		clip = CLIP_SHARE.clip_name(player.assigned_animation)
		time = EMITTERS.player_time(player)
	else:
		var length := float(tracks.get(clip, {}).get("length", 0.0))
		if length > 0.0:
			time = fposmod(clock, length)
	update(root, clip, time)
	return clip


## Sets the bound meshes and lights of `root` as `clip` has them at `time` seconds;
## A controller the clip does not key is at its
## static value (no glow of its own, opaque, the light as made).
static func update(root: Node, clip: String, time: float) -> void:
	if not root.has_meta(BOUND_META):
		return
	var bound: Dictionary = root.get_meta(BOUND_META)
	var tracks: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	var clip_data: Dictionary = tracks.get(clip, {})
	var by_mesh: Dictionary = clip_data.get("meshes", {})
	var by_light: Dictionary = clip_data.get("lights", {})
	for m in bound["meshes"]:
		var mi: MeshInstance3D = m["mi"]
		if not is_instance_valid(mi):
			continue
		_drive_mesh(m, by_mesh.get(m["name"], {}), time)
	for l in bound["lights"]:
		var light: OmniLight3D = l["light"]
		if not is_instance_valid(light):
			continue
		_drive_light(l, by_light.get(l["name"], {}), time)


## `update` for several clips at once (a room plays all its looping clips): each
## bound mesh and light follows the first of `pairs` ([clip, seconds], see
## `EMITTERS.loop_pairs`) that keys it, at that time; one no clip keys is at its
## static value.
static func update_loops(root: Node, pairs: Array) -> void:
	if not root.has_meta(BOUND_META):
		return
	var bound: Dictionary = root.get_meta(BOUND_META)
	var clips: Dictionary = root.get_meta(TRACKS_META, {}) if root.has_meta(TRACKS_META) else {}
	for m in bound["meshes"]:
		if not is_instance_valid(m["mi"]):
			continue
		var picked := EMITTERS.pick_keyed(clips, pairs, "meshes", m["name"])
		_drive_mesh(m, picked[0], picked[1])
	for l in bound["lights"]:
		if not is_instance_valid(l["light"]):
			continue
		var picked := EMITTERS.pick_keyed(clips, pairs, "lights", l["name"])
		_drive_light(l, picked[0], picked[1])


## `drive` for a model that several looping clips play at once: `players` are the
## AnimationPlayers, each on its own clip. Returns the pairs used ([] when nothing
## is bound).
static func drive_loops(root: Node, players: Array, clock: float) -> Array:
	if not root.has_meta(BOUND_META):
		return []
	var pairs := EMITTERS.loop_pairs(root, players, clock, TRACKS_META)
	update_loops(root, pairs)
	return pairs


# The opacity a bound mesh has while no clip keys its alpha: 0 for a mesh whose static alpha is 0 (the converter
# writes one a clip fades in at full opacity, converter version 23, ADR-0004 section 33: the swoop race's start
# lights wait unseen), else 1 (a static alpha between 0 and 1 is already in the material).
static func _rest_alpha(mi: MeshInstance3D) -> float:
	var statics: Variant = _kotor(mi).get("static_controllers", {})
	if statics is Dictionary and statics.get(MESH_ALPHA, null) is Array:
		var a: Array = statics[MESH_ALPHA]
		if not a.is_empty() and float(a[0]) <= 0.0:
			return 0.0
	return 1.0


# Notes the colour of mesh `m`, if it is a lamp of SIGNALS or the sheet of glow around one.
static func _mark_signal(m: Dictionary) -> void:
	var node_name: String = m["name"]
	if SIGNALS.has(node_name):
		m["signal"] = SIGNALS[node_name]
	elif SIGNALS.has(node_name.trim_suffix(GLOW_SHEET)):
		m["signal_sheet"] = SIGNALS[node_name.trim_suffix(GLOW_SHEET)]


## The glow that the clips give mesh `m`, `glow` (w 1 when they key one), in the colour of its lamp.
static func signal_glow(m: Dictionary, glow: Vector4) -> Vector4:
	if m.has("signal"):
		var c: Vector3 = m["signal"]
		return Vector4(glow.x * c.x, glow.y * c.y, glow.z * c.z, glow.w)
	if m.has("signal_sheet"):
		# The shader shows such a sheet 1 + glow times as bright as its picture, and the files have a glow of 1.
		var c: Vector3 = (m["signal_sheet"] as Vector3).max(Vector3.ZERO) * 2.0 * SIGNAL_GLOW - Vector3.ONE
		return Vector4(c.x, c.y, c.z, 1.0)
	return glow


static func _drive_mesh(m: Dictionary, tr: Dictionary, time: float) -> void:
	var mi: MeshInstance3D = m["mi"]
	var glow := Vector4(0.0, 0.0, 0.0, 0.0)
	var alpha := float(m.get("rest_alpha", 1.0))
	if tracks_enabled:
		if tr.has(MESH_GLOW):
			var t: Dictionary = tr[MESH_GLOW]
			glow = Vector4(EMITTERS._track_at(t, time, 0), EMITTERS._track_at(t, time, 1), EMITTERS._track_at(t, time, 2), 1.0)
		if tr.has(MESH_ALPHA):
			alpha = clampf(EMITTERS._track_at(tr[MESH_ALPHA], time, 0), 0.0, 1.0)
		# A speaking droid's talk glow (mouth_sync.gd) over the clip's or the static one.
		if m.has("lip_glow"):
			var lip: Vector4 = m["lip_glow"]
			var base := Vector3(glow.x, glow.y, glow.z) if glow.w > 0.0 else _static_glow(mi)
			var c := base.lerp(Vector3(lip.x, lip.y, lip.z), lip.w)
			glow = Vector4(c.x, c.y, c.z, 1.0)
		glow = signal_glow(m, glow)
	var last_glow: Vector4 = m["glow"]
	if glow != last_glow:
		mi.set_instance_shader_parameter("fx_glow", glow)
		m["glow"] = glow
	var fading := alpha < 0.999
	if fading != m["blended"]:
		_set_blended(m, fading)
	if fading or float(m["alpha"]) < 0.999:
		if absf(alpha - float(m["alpha"])) > 0.0005:
			mi.set_instance_shader_parameter("fx_alpha", alpha)
	m["alpha"] = alpha
	mi.set_meta("cotoroid_fx_state", {"glow": glow, "alpha": alpha, "blended": m["blended"]})


## mouth_sync.gd: the self-illumination colour `rgb` a speaker's talk clip gives bound mesh `m` now,
## over what the mesh would show by `weight` (0 removes it). Applied by the next `_drive_mesh`.
static func set_lip_glow(m: Dictionary, rgb: Vector3, weight: float) -> void:
	if weight <= 0.0:
		m.erase("lip_glow")
	else:
		m["lip_glow"] = Vector4(rgb.x, rgb.y, rgb.z, clampf(weight, 0.0, 1.0))


# The mesh's static self-illumination colour (converter `extras.kotor.mesh.self_illum`), black when none.
static func _static_glow(mi: MeshInstance3D) -> Vector3:
	var mesh: Variant = _kotor(mi).get("mesh", {})
	var c: Variant = mesh.get("self_illum", null) if mesh is Dictionary else null
	if c is Array and c.size() >= 3:
		return Vector3(float(c[0]), float(c[1]), float(c[2]))
	return Vector3.ZERO


# Draws the mesh through the blended twins of its opaque materials (or back through
# what it had). A surface that is already blended fades as it is; a masked one
# cannot fade (counted).
static func _set_blended(m: Dictionary, on: bool) -> void:
	var mi: MeshInstance3D = m["mi"]
	var count := mi.mesh.get_surface_count()
	if on:
		var rest := []
		for s in count:
			rest.append(mi.get_surface_override_material(s))
			var active := mi.get_active_material(s)
			var twin := _twin_of(active)
			if twin != null:
				mi.set_surface_override_material(s, twin)
			elif active != null and not _fades_as_is(active):
				stats.fade_no_twin += 1
		m["rest"] = rest
	else:
		var rest: Array = m["rest"]
		for s in mini(count, rest.size()):
			mi.set_surface_override_material(s, rest[s])
		m["rest"] = []
	m["blended"] = on


static func _fades_as_is(material: Material) -> bool:
	if not (material is ShaderMaterial) or (material as ShaderMaterial).shader == null:
		return false
	var code := (material as ShaderMaterial).shader.code
	return "#define FX\n" in code and ("#define ALPHA_BLEND\n" in code)


static func _drive_light(l: Dictionary, tr: Dictionary, time: float) -> void:
	var light: OmniLight3D = l["light"]
	if not is_instance_valid(lighting) or not lighting.has_method("set_light_track"):
		return
	var keyed := tracks_enabled and not tr.is_empty()
	if not keyed and not l["on"]:
		return
	var color: Variant = null
	var radius: Variant = null
	var multiplier: Variant = null
	if keyed:
		if tr.has("color"):
			var t: Dictionary = tr["color"]
			color = Color(EMITTERS._track_at(t, time, 0), EMITTERS._track_at(t, time, 1), EMITTERS._track_at(t, time, 2))
		if tr.has("radius"):
			radius = EMITTERS._track_at(tr["radius"], time, 0)
		if tr.has("multiplier"):
			multiplier = EMITTERS._track_at(tr["multiplier"], time, 0)
	lighting.set_light_track(light, color, radius, multiplier)
	l["on"] = keyed


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_fx_shaders.clear()
	_std_shaders.clear()

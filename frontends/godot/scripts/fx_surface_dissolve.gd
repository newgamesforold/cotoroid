# SPDX-License-Identifier: GPL-3.0-or-later
#
# The dissolve materials of a fading corpse (modern effects, group D). scripts/corpse_fade.gd
# leaves a copy of a dead creature's node; at effects tier 1 and up the copy's meshes break up
# (shaders/fx_surface_dissolve.gdshader) instead of turning see-through. This builds the
# stand-in material for a surface and sets the progress. Presentation only.
#
# A stand-in is made for a plain StandardMaterial3D only (what the converter writes: see
# MESH_FX.is_plain_standard). Any other material (a surface, lightmap or importer material with
# more than that, a ShaderMaterial) cannot take the dissolve: `plan` then says so and
# corpse_fade.gd keeps the transparency fade for that mesh. The stand-ins are put on the copy's
# MeshInstance3D as surface override materials, never on the shared Mesh, so the original
# node's look is untouched. One stand-in per source material, kept for the process.
extends RefCounted

const MESH_FX := preload("res://scripts/mesh_fx.gd")
const SHADER_PATH := "res://shaders/fx_surface_dissolve.gdshader"
const PARAM := &"fx_dissolve"

static var _shaders := {}    # modes + defines -> Shader
static var _made := {}       # source material instance id -> ShaderMaterial (or null)


## The dissolve stand-in of `source`, or null when it cannot take the dissolve.
static func material_for(source: Material) -> ShaderMaterial:
	if source == null or not (source is StandardMaterial3D or source is ShaderMaterial):
		return null
	var key := source.get_instance_id()
	if _made.has(key):
		return _made[key]
	var made: ShaderMaterial = null
	if source is StandardMaterial3D:
		made = _build(source as StandardMaterial3D)
	else:
		made = _build_from_shader(source as ShaderMaterial)
	_made[key] = made
	return made


# The bodies the game really makes go through area_lighting.process_model and mesh_fx.prepare,
# which turn a material with an env map, a bump map, glow, sway or a track into a ShaderMaterial
# of our own shaders (surface.gdshader, model_fx.gdshader). They all have the same plain inputs
# (albedo_tex, albedo_color, roughness_value, metallic_value, scissor_threshold); the dissolve
# takes those and the mode lines of the shader text, and leaves the env map, bump and glow out
# of a body that is going away. A shader that is not one of ours, a sky, an additive glow or an
# unshaded one cannot take it.
static func _build_from_shader(sm: ShaderMaterial) -> ShaderMaterial:
	if sm.shader == null:
		return null
	var code := sm.shader.code
	var texture: Variant = sm.get_shader_parameter("albedo_tex")
	if not (texture is Texture2D) or code.find("uniform sampler2D albedo_tex") < 0:
		return null
	if "#define SKY\n" in code or "#define ADDITIVE\n" in code or "#define HOLO\n" in code \
			or "#define WATER\n" in code or "#define DECAL\n" in code:
		return null
	var modes := "diffuse_burley, specular_schlick_ggx"
	for line in code.split("\n"):
		if line.begins_with("render_mode "):
			var tokens := line.trim_prefix("render_mode ").trim_suffix(";").split(",")
			for token in tokens:
				var t := token.strip_edges()
				if t == "unshaded" or t == "blend_add":
					return null
				if t == "cull_disabled" or t == "cull_front" or t == "fog_disabled":
					modes += ", " + t
	var defines := ""
	if "#define ALPHA_SCISSOR\n" in code:
		defines += "#define ALPHA_SCISSOR\n"
	elif "#define ALPHA_BLEND\n" in code:
		defines += "#define ALPHA_BLEND\n"
	var sm_out := ShaderMaterial.new()
	sm_out.shader = _shader_for(modes, defines)
	sm_out.set_shader_parameter("albedo_tex", texture)
	var colour: Variant = sm.get_shader_parameter("albedo_color")
	sm_out.set_shader_parameter("albedo_color", colour if colour is Color else Color.WHITE)
	for pair in [["roughness_value", 1.0], ["metallic_value", 0.0], ["scissor_threshold", 0.5]]:
		var v: Variant = sm.get_shader_parameter(pair[0])
		sm_out.set_shader_parameter(pair[0], float(v) if (v is float or v is int) else pair[1])
	sm_out.render_priority = sm.render_priority
	return sm_out


static func _shader_for(modes: String, defines: String) -> Shader:
	var shader_key := modes + "|" + defines
	if not _shaders.has(shader_key):
		var base: Shader = load(SHADER_PATH)
		var shader := Shader.new()
		shader.code = defines + base.code.replace("render_mode diffuse_burley, specular_schlick_ggx;", "render_mode %s;" % modes)
		_shaders[shader_key] = shader
	return _shaders[shader_key]


static func _build(std: StandardMaterial3D) -> ShaderMaterial:
	if std.albedo_texture == null or not MESH_FX.is_plain_standard(std):
		return null
	var extras: Variant = std.get_meta("extras") if std.has_meta("extras") else null
	var kotor: Variant = extras.get("kotor", null) if extras is Dictionary else null
	# An additive surface (a glow) is not a body to dissolve; vertex colours are not carried.
	if (kotor is Dictionary and kotor.get("blending", "") == "additive") or std.blend_mode != BaseMaterial3D.BLEND_MODE_MIX \
			or std.vertex_color_use_as_albedo or std.shading_mode == BaseMaterial3D.SHADING_MODE_UNSHADED:
		return null
	var modes := "diffuse_burley, specular_schlick_ggx"
	var defines := ""
	if std.cull_mode == BaseMaterial3D.CULL_DISABLED:
		modes += ", cull_disabled"
	elif std.cull_mode == BaseMaterial3D.CULL_FRONT:
		modes += ", cull_front"
	if std.disable_fog:
		modes += ", fog_disabled"
	if std.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
		defines += "#define ALPHA_SCISSOR\n"
	elif std.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
		defines += "#define ALPHA_BLEND\n"
	var shader_key := modes + "|" + defines
	if not _shaders.has(shader_key):
		var base: Shader = load(SHADER_PATH)
		var shader := Shader.new()
		shader.code = defines + base.code.replace("render_mode diffuse_burley, specular_schlick_ggx;", "render_mode %s;" % modes)
		_shaders[shader_key] = shader
	var sm := ShaderMaterial.new()
	sm.shader = _shaders[shader_key]
	sm.set_shader_parameter("albedo_tex", std.albedo_texture)
	sm.set_shader_parameter("albedo_color", std.albedo_color)
	sm.set_shader_parameter("roughness_value", std.roughness)
	sm.set_shader_parameter("metallic_value", std.metallic)
	sm.set_shader_parameter("scissor_threshold", std.alpha_scissor_threshold)
	sm.render_priority = std.render_priority
	return sm


## Gives `mi` (a mesh of the copy) the stand-ins for all its surfaces as override materials.
## Returns false, changing nothing, when any surface cannot take the dissolve.
static func apply(mi: MeshInstance3D) -> bool:
	if mi.mesh == null:
		return false
	var count := mi.mesh.get_surface_count()
	var stand_ins := []
	for s in count:
		var active := mi.get_active_material(s)
		var stand_in := material_for(active)
		if stand_in == null:
			return false
		stand_ins.append(stand_in)
	for s in count:
		mi.set_surface_override_material(s, stand_ins[s])
	return true


## Sets the progress (0 whole .. 1 gone) of a mesh `apply` handled.
static func set_progress(mi: GeometryInstance3D, progress: float) -> void:
	mi.set_instance_shader_parameter(PARAM, clampf(progress, 0.0, 1.0))


## Drops the resources this script keeps in static variables (the game is quitting: they would outlive the renderer).
static func release_caches() -> void:
	_shaders.clear()
	_made.clear()

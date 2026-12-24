// SPDX-License-Identifier: GPL-3.0-or-later
//
// The surface of a converted model's plain material (the glTF importer's
// StandardMaterial3D: a diffuse texture and colour, roughness 1, metallic 0,
// opaque, masked or blended, one- or two-sided) for a mesh that sways or whose
// glow or opacity an animation keys (scripts/mesh_fx.gd). The
// importer's material cannot take a vertex displacement or an instance
// parameter, and Godot does not give out the code it generates, so this does
// what it does for these materials and adds the displacement of
// model_fx.gdshaderinc. Lit by Godot's lights and the ambient like the
// StandardMaterial3D it replaces.
//
// scripts/mesh_fx.gd builds variants of this file by text: it prepends the
// defines below and rewrites the render_mode line (cull, fog, unshaded, blend).
//   ALPHA_BLEND ALPHA_SCISSOR ADDITIVE VERTEX_COLOUR; AMBIENT_DIR (lit material of a model:
//   directional room light and the fill share of a probed actor, actor_ambient.gdshaderinc); FX_BLEND (a twin of an opaque
//   material that fades); FX is always defined. HOLO (a force field or
//   hologram: fresnel edge, scanlines, shimmer; see model_fx.gdshaderinc).
shader_type spatial;
render_mode diffuse_burley, specular_schlick_ggx;

#ifdef HOLO
global uniform float cot_fx_tier;
#endif
#include "res://shaders/model_fx.gdshaderinc"
#ifdef AMBIENT_DIR
#include "res://shaders/actor_ambient.gdshaderinc"
#endif
#if defined(HOLO) && defined(ADDITIVE)
#include "res://shaders/fx_forcefield.gdshaderinc"
#endif

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform vec4 albedo_color : source_color = vec4(1.0);
uniform float roughness_value = 1.0;
uniform float metallic_value = 0.0;
uniform float scissor_threshold = 0.5;

void vertex() {
	VERTEX = fx_displace(VERTEX, CUSTOM0.x);
}

void fragment() {
	vec4 base = texture(albedo_tex, UV) * albedo_color;
#ifdef VERTEX_COLOUR
	base *= COLOR;
#endif
	ALBEDO = base.rgb;
	ROUGHNESS = roughness_value;
	METALLIC = metallic_value;
	EMISSION = base.rgb * fx_glow.rgb * fx_glow.a;
#ifdef AMBIENT_DIR
	// The directional part of the room light round a probed actor (actor_ambient.gdshaderinc).
	EMISSION += base.rgb * (1.0 - metallic_value) * actor_ambient_delta(normalize((INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).xyz));
#endif
#if defined(ALPHA_BLEND) || defined(FX_BLEND)
	ALPHA = base.a * fx_alpha;
#endif
#ifdef ALPHA_SCISSOR
	ALPHA = base.a;
	ALPHA_SCISSOR_THRESHOLD = scissor_threshold;
#ifdef ALPHA_A2C
	ALPHA_ANTIALIASING_EDGE = 0.3;
	ALPHA_TEXTURE_COORDINATE = UV * vec2(textureSize(albedo_tex, 0));
#endif
#endif
#ifdef HOLO
	vec2 holo = fx_holo(VERTEX, NORMAL, VIEW, INV_VIEW_MATRIX, cot_fx_tier);
	ALBEDO *= 1.0 + holo.y * 0.8;
	ALPHA = clamp(ALPHA * holo.x * (1.0 + holo.y * 0.6), 0.0, 1.0);
#ifdef ADDITIVE
	// An additive part of a hologram (eyes, a mouth bar) is drawn like the rest of the figure
	// (fx_forcefield.gdshaderinc), not by its own texture and glow: no part is brighter than the
	// body. The opacity keeps its keyed blink (fx_alpha).
	if (cot_fx_tier >= 1.0) {
		vec4 field = fx_field_look(base, textureLod(albedo_tex, vec2(0.5), 10.0).rgb, VERTEX, NORMAL, VIEW, INV_VIEW_MATRIX);
		ALBEDO = field.rgb;
		EMISSION = vec3(0.0);
		ALPHA = field.a * fx_alpha;
	}
#endif
#endif
}

#ifdef AMBIENT_DIR
void light() {
	float share = LIGHT_IS_DIRECTIONAL ? amb_fill : 1.0;
	actor_light(NORMAL, LIGHT, VIEW, LIGHT_COLOR * share, ATTENUATION, ROUGHNESS, METALLIC, ALBEDO,
			SPECULAR_AMOUNT, false, 0.5, DIFFUSE_LIGHT, SPECULAR_LIGHT);
}
#endif

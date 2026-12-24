// SPDX-License-Identifier: GPL-3.0-or-later
//
// A lightmapped surface of a room or a prop (scripts/area_lighting.gd). The
// authored baked lighting (the model's lightmap, on the second UV set) is the
// main art of the area's look: the surface shows diffuse x lightmap (the
// stored values, `baked_light`) as its own emission, so the tonemapper, glow and fog see it as lit light. The
// diffuse colour still takes real-time light on top (a muzzle flash, a
// carried light, the shadows of the few shadowed lights), but not the
// environment's ambient light, which the lightmap already holds
// (`ambient_light_disabled`), and has no specular highlight.
//
// area_lighting.gd builds variants of this file by text: it adds the fog and
// cull render modes to the render_mode line and prepends a define for the
// blended or scissored alpha mode, and one for a lightmap on the first UV set.
shader_type spatial;
render_mode ambient_light_disabled, specular_disabled, diffuse_lambert;

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform sampler2D lightmap_tex : source_color, filter_linear, repeat_disable;
#include "res://shaders/lightmap_sample.gdshaderinc"
uniform vec4 albedo_color : source_color = vec4(1.0);
// Brightness of the baked light; the lightmaps hold the authored look at 1.
uniform float lightmap_gain = 1.0;
// How much the diffuse colour takes of real-time light (0 = none).
uniform float dynamic_response = 1.0;
// 1 = classic look: diffuse x lightmap only, no real-time light.
uniform float classic = 0.0;
uniform float scissor_threshold = 0.5;

// Swaying and glowing (scripts/mesh_fx.gd): FX is defined for the
// meshes a danglymesh or an animation's mesh track needs; FX_BLEND for the
// blended twin an opaque mesh takes while it is fading.
#ifdef FX
#include "res://shaders/model_fx.gdshaderinc"
#define FX_ALPHA fx_alpha
void vertex() {
	VERTEX = fx_displace(VERTEX, CUSTOM0.x);
}
#else
#define FX_ALPHA 1.0
#endif

void fragment() {
	vec4 base = texture(albedo_tex, UV) * albedo_color;
	vec3 world_normal = (INV_VIEW_MATRIX * vec4(NORMAL, 0.0)).xyz;
#ifdef LIGHTMAP_UV1
	vec3 baked = baked_light(base.rgb, lightmap_sample(UV), world_normal, FRAGCOORD.xy);
#else
	vec3 baked = baked_light(base.rgb, lightmap_sample(UV2), world_normal, FRAGCOORD.xy);
#endif
	ALBEDO = base.rgb * dynamic_response * (1.0 - classic);
	EMISSION = base.rgb * baked * lightmap_gain;
#ifdef FX
	EMISSION += base.rgb * fx_glow.rgb * fx_glow.a;
#endif
	ROUGHNESS = 1.0;
#ifdef ALPHA_BLEND
	ALPHA = base.a * FX_ALPHA;
#endif
#ifdef ALPHA_SCISSOR
	ALPHA = base.a;
	ALPHA_SCISSOR_THRESHOLD = scissor_threshold;
#ifdef ALPHA_A2C
	// Modern tiers with MSAA: alpha to coverage antialiases the cut edge (render_mode alpha_to_coverage).
	ALPHA_ANTIALIASING_EDGE = 0.3;
	ALPHA_TEXTURE_COORDINATE = UV * vec2(textureSize(albedo_tex, 0));
#endif
#endif
#if defined(FX_BLEND) && !defined(ALPHA_BLEND) && !defined(ALPHA_SCISSOR)
	ALPHA = base.a * fx_alpha;
#endif
}

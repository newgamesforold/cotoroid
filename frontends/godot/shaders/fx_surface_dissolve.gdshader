// SPDX-License-Identifier: GPL-3.0-or-later
//
// The dissolve of a fading corpse (modern effects, group D; scripts/corpse_fade.gd). The
// copy of a dead creature's body does not turn see-through: it breaks up along a 3D noise
// of its own surface, with a faint warm glow on the edge of what is left. Built by
// scripts/fx_surface_dissolve.gd from the body's plain material (a diffuse texture and
// colour, roughness, metallic, masked / blended / opaque, one- or two-sided) and lit by
// Godot's lights like the StandardMaterial3D it stands in for. The progress is the instance
// uniform `fx_dissolve` (0 whole, 1 gone), set per mesh by the script, so one material serves
// every copy. Variants by text: the defines below and the render_mode line (cull, fog).
//   ALPHA_BLEND ALPHA_SCISSOR
shader_type spatial;
render_mode diffuse_burley, specular_schlick_ggx;

instance uniform float fx_dissolve = 0.0;

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap_anisotropic, repeat_enable;
uniform vec4 albedo_color : source_color = vec4(1.0);
uniform float roughness_value = 1.0;
uniform float metallic_value = 0.0;
uniform float scissor_threshold = 0.5;
uniform vec3 edge_color : source_color = vec3(1.0, 0.55, 0.25);

// The width of the glowing edge, in noise units.
const float EDGE = 0.07;

varying vec3 local_pos;

float hash31(vec3 p) {
	p = fract(p * vec3(0.1031, 0.1030, 0.0973));
	p += dot(p, p.yxz + 33.33);
	return fract((p.x + p.y) * p.z);
}

float value_noise(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	float a = mix(mix(hash31(i), hash31(i + vec3(1, 0, 0)), f.x), mix(hash31(i + vec3(0, 1, 0)), hash31(i + vec3(1, 1, 0)), f.x), f.y);
	float b = mix(mix(hash31(i + vec3(0, 0, 1)), hash31(i + vec3(1, 0, 1)), f.x), mix(hash31(i + vec3(0, 1, 1)), hash31(i + vec3(1, 1, 1)), f.x), f.y);
	return mix(a, b, f.z);
}

void vertex() {
	local_pos = VERTEX;
}

void fragment() {
	vec4 base = texture(albedo_tex, UV) * albedo_color;
#ifdef ALPHA_SCISSOR
	if (base.a < scissor_threshold) {
		discard;
	}
#endif
	float p = clamp(fx_dissolve, 0.0, 1.0);
	float n = 0.65 * value_noise(local_pos * 9.0) + 0.35 * value_noise(local_pos * 23.0 + 7.0);
	// Squeezed so that p = 0 cuts nothing and p = 1 cuts everything.
	n = clamp((n - 0.2) / 0.6, 0.0, 1.0) * 0.98;
	float cut = p * (1.0 + EDGE) - EDGE;
	if (n < cut) {
		discard;
	}
	float edge = (1.0 - clamp((n - cut) / EDGE, 0.0, 1.0)) * smoothstep(0.0, 0.08, p);
	ALBEDO = base.rgb * (1.0 - 0.5 * edge);
	ROUGHNESS = roughness_value;
	METALLIC = metallic_value;
	EMISSION = edge_color * edge * 0.8;
#ifdef ALPHA_BLEND
	ALPHA = base.a;
#endif
}

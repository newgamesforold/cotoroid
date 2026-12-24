// SPDX-License-Identifier: GPL-3.0-or-later
//
// M5 ink smoke particle (scripts/fx_redesign/fx_ink.gd):
// a billboarded puff with a noisy, eroding silhouette, drawn NORMAL-blended (it
// occludes, it never glows) in a near-black body with a thin Force-blue outer edge band (or crimson) that is
// strongest while the puff is young and dies back as it ages. Particle data: INSTANCE_CUSTOM.x is
// the random angle (used as a per-puff seed), INSTANCE_CUSTOM.y the normalised age.
//   body, edge   palette tokens (dark_ink; edge force_core or dark_crimson)
//   edge2, edge2_amount  an inner band, deeper in the puff than the edge (crimson inside a blue edge); 0 = none
//   edge_amount  0..1 how much of the edge band shows
//   edge_hdr     multiplier on the edge colour (HDR x1.5 at most, 1.2)
//   alpha_max    peak opacity of the body (0.6 to 0.85)
//   erode        how fast the silhouette eats away over the particle's life
shader_type spatial;
render_mode blend_mix, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;

uniform vec4 body : source_color = vec4(0.0392, 0.0118, 0.0235, 1.0);
uniform vec4 edge : source_color = vec4(0.7529, 0.0941, 0.1647, 1.0);
uniform vec4 edge2 : source_color = vec4(0.7529, 0.0941, 0.1647, 1.0);
uniform float edge2_amount = 0.0;
uniform float edge_amount = 0.7;
uniform float edge_hdr = 1.2;
uniform float alpha_max = 0.75;
uniform float erode = 0.3;

varying float v_life;
varying float v_seed;

float ink_hash(vec2 p) {
	return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float ink_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(ink_hash(i), ink_hash(i + vec2(1.0, 0.0)), u.x), mix(ink_hash(i + vec2(0.0, 1.0)), ink_hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

void vertex() {
	// Camera-facing quad that keeps the particle's scale (the usual particle billboard).
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	MODELVIEW_MATRIX = MODELVIEW_MATRIX * mat4(vec4(length(MODEL_MATRIX[0].xyz), 0.0, 0.0, 0.0), vec4(0.0, length(MODEL_MATRIX[1].xyz), 0.0, 0.0), vec4(0.0, 0.0, length(MODEL_MATRIX[2].xyz), 0.0), vec4(0.0, 0.0, 0.0, 1.0));
	v_life = INSTANCE_CUSTOM.y;
	v_seed = fract(sin(INSTANCE_CUSTOM.x * 12.9898 + 4.1) * 43758.5453) * 31.0;
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	// The noise drifts downward as the puff ages: the smoke churns and sinks in place.
	vec2 q = p * 1.7 + vec2(v_seed, v_seed * 0.63) + vec2(0.0, v_life * 0.9);
	float n = ink_noise(q) * 0.6 + ink_noise(q * 2.3 + 5.0) * 0.4;
	float d = r + (n - 0.5) * 0.85 + v_life * erode;
	float mask = 1.0 - smoothstep(0.35, 0.95, d);
	// A thin band just inside the silhouette; the body is dark, the band is the only colour.
	float rim = smoothstep(0.02, 0.2, mask) * (1.0 - smoothstep(0.2, 0.6, mask));
	float young = 1.0 - smoothstep(0.0, 0.75, v_life);
	vec3 c = mix(body.rgb, edge.rgb * edge_hdr, clamp(rim * edge_amount * (0.3 + 0.7 * young), 0.0, 1.0));
	// A second, inner band (the crimson vein inside the Force-blue edge).
	float rim2 = smoothstep(0.35, 0.55, mask) * (1.0 - smoothstep(0.55, 0.8, mask));
	c = mix(c, edge2.rgb * edge_hdr, clamp(rim2 * edge2_amount * (0.3 + 0.7 * young), 0.0, 1.0));
	ALBEDO = c;
	ALPHA = clamp(mask * alpha_max * COLOR.a * smoothstep(0.0, 0.08, v_life + 0.02), 0.0, 1.0);
}

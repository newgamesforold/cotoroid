// SPDX-License-Identifier: GPL-3.0-or-later
//
// The Force Wave's wall (families/_telekinesis_wall.gd): an open ring band, UV.x round the ring and
// UV.y up from the floor. Additive blue streaks running up the band, a hot line along its top edge,
// and a foot that fades into the dust. Procedural; no content.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;

uniform vec4 color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform vec4 rim_color : source_color = vec4(0.62, 0.78, 1.0, 1.0);
uniform float alpha = 1.0;
uniform float time_s = 0.0;
uniform float seed = 0.0;

float hash(vec2 p) {
	return fract(sin(dot(p + seed, vec2(41.3, 289.1))) * 43758.5453);
}

float noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), u.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

void fragment() {
	float v = UV.y;
	// Streaks: long in v, narrow round the ring, drifting up and shearing with time.
	float n = noise(vec2(UV.x * 90.0, v * 1.6 - time_s * 2.2));
	float n2 = noise(vec2(UV.x * 37.0 + 11.0, v * 3.0 - time_s * 3.4));
	float streak = smoothstep(0.38, 0.92, n * 0.6 + n2 * 0.5);
	float body = smoothstep(0.0, 0.12, v) * (1.0 - smoothstep(0.45, 1.0, v));
	float top = exp(-pow((1.0 - v) * 9.0, 2.0));
	float foot = exp(-pow(v * 7.0, 2.0)) * 0.5;
	vec3 c = color.rgb * (0.12 + 1.3 * streak) * body + rim_color.rgb * (top * 0.9 + foot * 0.3);
	ALBEDO = c * alpha;
}

// SPDX-License-Identifier: GPL-3.0-or-later
//
// M4 ribbon (scripts/fx_redesign/fx_ribbon.gd): a strip with UV.x along its length (0 tail, 1
// head) and UV.y across. The vertex colour's alpha carries the taper; COLOR.rgb tints.
//   color, alpha   a palette token and overall alpha
//   soft           0..1 how soft the long edges are
//   scroll         UV.x units per second the streak noise runs (positive: toward the head)
//   streaks        0..1 noise streaks along the length (0: a clean strip)
//   core           0..1 a brighter thin core along the middle

uniform vec4 color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform float alpha = 1.0;
uniform float soft = 0.7;
uniform float scroll = 0.0;
uniform float streaks = 0.0;
uniform float core = 0.0;
uniform float time_s = 0.0;

float fxrb_hash(vec2 p) {
	return fract(sin(dot(p, vec2(41.3, 289.1))) * 43758.5453);
}

float fxrb_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(fxrb_hash(i), fxrb_hash(i + vec2(1.0, 0.0)), u.x), mix(fxrb_hash(i + vec2(0.0, 1.0)), fxrb_hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

float fxrb_mask(vec2 uv, float taper) {
	float a = abs(uv.y * 2.0 - 1.0);
	float edge = 1.0 - smoothstep(1.0 - soft, 1.0, a);
	float s = 1.0;
	if (streaks > 0.0) {
		float n = fxrb_noise(vec2(uv.x * 9.0 - time_s * scroll * 9.0, uv.y * 3.0));
		s = mix(1.0, 0.35 + 0.9 * n, streaks);
	}
	float c = core * (1.0 - smoothstep(0.0, 0.25, a));
	return (edge * s + c) * taper;
}

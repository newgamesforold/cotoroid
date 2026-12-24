// SPDX-License-Identifier: GPL-3.0-or-later
//
// The speed shell (families/_speed_parts.gd): Force-blue
// streaks flowing back along a runner's body, drawn on twins of the creature's own meshes. The streak
// pattern lives in world space, stretched along the heading (`heading`, a flat unit vector) and scrolling
// backwards at `scroll` m/s, so it reads as the air rushing past; the legs carry most of it (`leg_bias`).
// `layers` (1 to 3) adds finer, faster streak layers for the higher tiers. Additive; presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

uniform vec4 tint_deep : source_color = vec4(0.08, 0.16, 0.48, 1.0);
uniform vec4 tint_core : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform vec4 tint_rim : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform float level = 1.0;
uniform float grow = 0.016;
uniform float rim_pow = 2.0;
uniform float fill = 0.1;
uniform vec2 heading = vec2(1.0, 0.0);
uniform float scroll = 7.0;
uniform float streaks = 1.0;
uniform float layers = 1.0;
uniform float leg_bias = 0.65;
uniform float body_y0 = 0.0;
uniform float body_h = 1.8;
uniform float t = 0.0;

varying vec3 wpos;

void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	VERTEX += NORMAL * grow;
}

float hash(vec3 p) {
	p = fract(p * 0.3183099 + 0.1);
	p *= 17.0;
	return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

float noise(vec3 x) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(mix(hash(i), hash(i + vec3(1, 0, 0)), f.x),
			mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x), f.y),
		mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x),
			mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, rim_pow);
	float h = clamp((wpos.y - body_y0) / max(body_h, 0.1), 0.0, 1.0);
	float legs = mix(1.0, 1.0 - leg_bias, smoothstep(0.35, 0.62, h));

	vec2 d = normalize(heading);
	vec2 pd = vec2(-d.y, d.x);
	float u = dot(wpos.xz, pd);
	float v = dot(wpos.xz, d);
	// Features move toward -d (backwards) as t grows: the phase v + t * scroll stays fixed along v = -t * scroll.
	float s1 = noise(vec3(u * 20.0, wpos.y * 8.0, v * 1.1 + t * scroll));
	float streak = smoothstep(0.5, 0.88, s1);
	if (layers > 1.5) {
		float s2 = noise(vec3(u * 34.0 + 3.7, wpos.y * 12.0, v * 1.6 + t * scroll * 1.7));
		streak = max(streak, smoothstep(0.55, 0.9, s2) * 0.85);
	}
	if (layers > 2.5) {
		float s3 = noise(vec3(u * 52.0 + 9.1, wpos.y * 17.0, v * 2.4 + t * scroll * 2.6));
		streak = max(streak, smoothstep(0.58, 0.92, s3) * 0.7);
	}
	float base = (rim * 0.85 + fill) * (0.5 + 0.5 * streak * streaks);
	vec3 col = mix(tint_deep.rgb, tint_core.rgb, clamp(h * 1.4 + rim * 0.5, 0.0, 1.0));
	vec3 light = col * base * legs;
	light += tint_rim.rgb * streak * streaks * (0.25 + rim) * legs * 1.1;
	ALBEDO = light * level;
}

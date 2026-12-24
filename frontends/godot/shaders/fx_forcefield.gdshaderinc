// SPDX-License-Identifier: GPL-3.0-or-later
#include "res://shaders/fx_time.gdshaderinc"
//
// The look of an additive force field or hologram, shared by shaders/surface.gdshader (a
// flipbook or force-field surface) and shaders/model_fx.gdshader (the plain parts of a figure:
// eyes, a mouth bar), so every part of one hologram is drawn the same way: same tint, same
// brightness, same bands. Each part takes the hue of its own texture (the parts of a figure share
// one asset, so they agree) pushed to full saturation, and ignores the glow the content sets on
// a part (self-illumination) so that no part is brighter than the body. A texture that is
// brighter than average only lifts its part a little (the eyes: 0.8 to 1.2 of the glow).
// Hit ripples: a shot that strikes the field (scripts/fx_field_ripple.gd) sets one of two instance
// uniforms, each the world position of the hit (xyz) and its age in seconds (w; negative: none). A
// ring runs out from the spot, brightest at its front, with a flash where it was struck.
instance uniform vec4 fx_hit_a = vec4(0.0, 0.0, 0.0, -1.0);
instance uniform vec4 fx_hit_b = vec4(0.0, 0.0, 0.0, -1.0);
// The ring width in metres (the redesign narrows it to 0.06; scripts/fx_field_ripple.gd sets it).
instance uniform float fx_hit_width = 0.16;
const float FX_RIPPLE_LIFE = 1.6;
const float FX_RIPPLE_SPEED = 3.2;

float fx_ripple(vec3 wp, vec4 hit) {
	if (hit.w < 0.0 || hit.w > FX_RIPPLE_LIFE) {
		return 0.0;
	}
	float d = distance(wp, hit.xyz);
	float front = (d - hit.w * FX_RIPPLE_SPEED) / fx_hit_width;
	float ring = exp(-front * front);
	float flash = exp(-d * d / 0.08) * exp(-hit.w * 7.0);
	float fade = 1.0 - smoothstep(0.6, FX_RIPPLE_LIFE, hit.w);
	return (0.9 * ring + flash) * fade;
}

// Returns rgb: the colour to add, a: the opacity. Included behind HOLO or FORCEFIELD.
vec4 fx_field_look(vec4 base, vec3 avg, vec3 view_pos, vec3 normal, vec3 view, mat4 inv_view) {
	vec3 wp = (inv_view * vec4(view_pos, 1.0)).xyz;
	float ndf = clamp(abs(dot(normal, view)), 0.0, 1.0);
	float rim = pow(1.0 - ndf, 2.0);
	float peak = max(max(avg.r, avg.g), max(avg.b, 0.02));
	vec3 chroma = avg - vec3(min(min(avg.r, avg.g), avg.b));
	float cmax = max(max(chroma.r, chroma.g), max(chroma.b, 0.001));
	vec3 hue = chroma / cmax;
	// A washed-out texture has no hue to keep: it falls back to a cool energy blue.
	vec3 glow = mix(vec3(0.15, 0.6, 1.0), hue, clamp(cmax / peak * 3.0, 0.0, 1.0)) * 0.9;
	float travel = wp.y * 5.0 - cot_fx_time * 1.6 + 0.6 * sin(wp.x * 2.0 + wp.z * 2.0 + cot_fx_time * 0.5);
	float band = pow(0.5 + 0.5 * sin(travel), 4.0);
	float thin = pow(0.5 + 0.5 * sin(wp.y * 24.0 - cot_fx_time * 4.0), 8.0) * 0.5;
	float lift = 0.8 + 0.4 * clamp(dot(base.rgb, vec3(0.3333)), 0.0, 1.0);
	vec3 core = glow * (0.12 + 0.75 * band + thin) * lift;
	vec3 edge = mix(glow, vec3(1.0), 0.2) * rim * 1.2;
	float hit = clamp(fx_ripple(wp, fx_hit_a) + fx_ripple(wp, fx_hit_b), 0.0, 1.5);
	core += mix(glow, vec3(1.0), 0.45) * hit * 1.8;
	return vec4(core + edge, clamp(0.08 + 0.5 * band + 0.2 * thin + rim * 0.9 + 0.8 * hit, 0.0, 1.0));
}

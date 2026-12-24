// SPDX-License-Identifier: GPL-3.0-or-later
//
// The refraction pass of body shell v2 (scripts/status_look.gd, tier 3 and up, a style with
// `refract`): the screen behind the creature, bent through moving noise. Unlike the first refract
// pass (since removed) it follows the shell's anchor and presence, and with
// `band_h` > 0 bends only a band round `band_y` (the Force hold's turning band). Edge strongest,
// a faint warp inside; the shell's own rim stays readable on top. Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_mix, fog_disabled, shadows_disabled;

uniform sampler2D screen_tex : hint_screen_texture, repeat_disable, filter_linear_mipmap;
uniform vec4 tint : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform float refract_strength = 0.02;   // screen-uv units at the rim
uniform float grow = 0.012;
uniform float mask_lo = -1000.0;
uniform float mask_hi = 1000.0;
uniform float mask_soft = 0.15;
uniform float band_y = 0.0;
uniform float band_h = 0.0;              // 0: the whole anchor
uniform float presence = 1.0;            // 0..1: fades with the shell's dissolve
uniform float t = 0.0;
varying vec3 mpos;
varying float world_y;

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

void vertex() {
	mpos = VERTEX;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
	VERTEX += NORMAL * grow;
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, 1.6);
	float am = smoothstep(mask_lo - mask_soft, mask_lo, world_y) * (1.0 - smoothstep(mask_hi, mask_hi + mask_soft, world_y));
	if (band_h > 0.0) {
		am *= 1.0 - smoothstep(band_h * 0.6, band_h + 0.04, abs(world_y - band_y));
	}
	vec3 q = mpos * 6.0 + vec3(0.0, -t * 0.6, t * 0.4);
	vec2 warp = vec2(noise(q) - 0.5, noise(q + 31.7) - 0.5) * 2.0;
	float amount = refract_strength * (0.25 + 0.75 * rim);
	vec3 seen = textureLod(screen_tex, SCREEN_UV + warp * amount, 0.0).rgb;
	ALBEDO = seen + tint.rgb * rim * 0.12;
	ALPHA = clamp((0.3 + 0.5 * rim) * am * presence, 0.0, 0.85);
}

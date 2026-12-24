// SPDX-License-Identifier: GPL-3.0-or-later
//
// The Force's hold on a body
// (scripts/fx_redesign/fx_body_aura.gd). Drawn on twins of the creature's own meshes
// (scripts/body_twins.gd), grown a little along the normals, so it follows the skinned body:
//   * a fresnel rim in Force blue (tint_low at the feet to tint_high at the head), turning to
//     rim_tint at the very edge, plus an optional even `fill` (a flush on the body);
//   * a slow flowing breakup (`breakup` 0..1): the shell torn into soft patches that drift along the
//     body at `flow` m/s (tier 1 draws the plain rim: breakup 0);
//   * optional flow bands (`bands`, `band_speed`) for the light rims that used to be capsules;
//   * accent glints (`glints`, colour `accent`: gold light, crimson dark, blue-white universal);
//   * ink fouling the blue (`ink_amount`, dark side): the premultiplied alpha darkens what is behind;
//   * a world-y anchor band (mask_lo..mask_hi, softened by mask_soft) so it can sit on the head, the
//     neck, the chest or the legs only, set every frame from the body's hooks;
//   * `presence` 0..1 fades it in and out, broken up by the same noise (no hard pop).
// Premultiplied blending: rgb is the light added, alpha the part of the picture taken away (the ink).
// Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;

uniform vec4 tint_low : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform vec4 tint_high : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform vec4 rim_tint : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform vec4 accent : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform vec4 ink : source_color = vec4(0.04, 0.01, 0.02, 1.0);
uniform float level = 1.0;        // overall brightness (intensity x gain x fade)
uniform float grow = 0.015;       // metres along the normals
uniform float rim_pow = 2.2;
uniform float rim_gain = 1.0;
uniform float fill = 0.0;
uniform float breakup = 0.0;
uniform float flow = 0.2;         // m/s the breakup drifts (positive up the body)
uniform float cells = 5.0;        // breakup cells per metre
uniform float bands = 0.0;
uniform float band_speed = 0.0;
uniform float glints = 0.0;
uniform float ink_amount = 0.0;
uniform float mask_lo = -1000.0;
uniform float mask_hi = 1000.0;
uniform float mask_soft = 0.15;
uniform float body_y0 = 0.0;
uniform float body_h = 1.8;
uniform float presence = 1.0;
uniform float t = 0.0;

varying vec3 mpos;
varying float world_y;

void vertex() {
	mpos = VERTEX;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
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
	float am = smoothstep(mask_lo - mask_soft, mask_lo, world_y) * (1.0 - smoothstep(mask_hi, mask_hi + mask_soft, world_y));
	float h = clamp((world_y - body_y0) / max(body_h, 0.1), 0.0, 1.0);

	// The flowing breakup: two octaves drifting along the body, the second turning slowly.
	vec3 q = mpos * cells + vec3(0.0, -t * flow * cells, 0.0);
	float n = noise(q) * 0.65 + noise(q * 2.03 + vec3(5.2, 1.3, 7.1) + vec3(t * 0.13, 0.0, -t * 0.11)) * 0.35;
	float patches = mix(1.0, smoothstep(0.3, 0.72, n) * 1.45 + 0.12, breakup);
	// In and out through the same noise: patches go first, then the rest.
	float pres = smoothstep(n - 0.12, n + 0.12, presence * 1.25 - 0.12);
	float band = max(1.0 + bands * sin((h * 2.5 - t * band_speed) * 6.2831853), 0.0);

	float glow = max(rim * rim_gain, fill) * patches * band * am * pres * level;
	vec3 col = mix(tint_low.rgb, tint_high.rgb, h);
	col = mix(col, rim_tint.rgb, clamp(rim * rim * 0.8, 0.0, 1.0));
	vec3 light = col * glow;

	if (glints > 0.0) {
		vec3 gq = mpos * 21.0 + vec3(0.0, -t * flow * 10.0, t * 0.7);
		float gn = noise(gq);
		float g = pow(smoothstep(0.8, 0.98, gn), 2.0) * glints * (0.35 + rim) * am * pres * min(level, 1.5);
		light += accent.rgb * g * 1.6;
	}

	float d = 0.0;
	if (ink_amount > 0.0) {
		float k = noise(q * 1.4 + vec3(3.1, t * 0.2, 9.4));
		d = clamp(ink_amount * smoothstep(0.55, 0.78, k) * (0.3 + rim) * am * pres * min(level, 1.0), 0.0, 0.85);
	}
	ALBEDO = light * (1.0 - d) + ink.rgb * d;
	ALPHA = d;
}

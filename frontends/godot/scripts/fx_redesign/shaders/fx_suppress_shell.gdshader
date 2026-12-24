// SPDX-License-Identifier: GPL-3.0-or-later
//
// The glow a Force suppression tears off
// (families/_suppress_parts.gd): a pale fresnel shell on twins of the creature's own meshes, shown only
// BELOW a world-y line (`strip_y`) that sinks from the head to the feet, so the glow is stripped away
// downward, with a hot seam along the tear. Breach adds cracks: a cellular crack pattern that runs out
// from `crack_from` as `crack` goes 0 to 1 and glows white-hot before the shell shatters. Additive.
// Presentation only; procedural, no content.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

uniform vec4 tint_low : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform vec4 tint_high : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform vec4 seam_tint : source_color = vec4(0.85, 0.92, 1.0, 1.0);
uniform float level = 1.0;
uniform float grow = 0.02;
uniform float rim_pow = 1.7;
uniform float fill = 0.14;
uniform float strip_y = 1000.0;
uniform float strip_soft = 0.16;
uniform float seam = 1.4;
uniform float crack = 0.0;
uniform float crack_cells = 4.0;
uniform float crack_reach = 1.9;
uniform vec3 crack_from = vec3(0.0);
uniform float body_y0 = 0.0;
uniform float body_h = 1.8;
uniform float t = 0.0;

varying vec3 mpos;
varying vec3 wpos;

void vertex() {
	mpos = VERTEX;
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

vec3 hash3(vec3 p) {
	return fract(sin(vec3(dot(p, vec3(127.1, 311.7, 74.7)), dot(p, vec3(269.5, 183.3, 246.1)), dot(p, vec3(113.5, 271.9, 124.6)))) * 43758.5453);
}

// Distance gap between the nearest and second nearest cell point: small on a cell edge (a crack).
float crack_gap(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	float d1 = 8.0;
	float d2 = 8.0;
	for (int z = -1; z <= 1; z++) {
		for (int y = -1; y <= 1; y++) {
			for (int x = -1; x <= 1; x++) {
				vec3 g = vec3(float(x), float(y), float(z));
				vec3 r = g + hash3(i + g) - f;
				float d = dot(r, r);
				if (d < d1) {
					d2 = d1;
					d1 = d;
				} else if (d < d2) {
					d2 = d;
				}
			}
		}
	}
	return sqrt(d2) - sqrt(d1);
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, rim_pow);
	float h = clamp((wpos.y - body_y0) / max(body_h, 0.1), 0.0, 1.0);
	float n = noise(mpos * 7.0 + vec3(0.0, t * 0.6, 0.0));

	// The tear line: the shell shows below it, ragged by the noise.
	float k = strip_y - wpos.y + (n - 0.5) * strip_soft * 2.0;
	float shown = smoothstep(0.0, strip_soft, k);
	float tear = smoothstep(-0.04, 0.02, k) * (1.0 - smoothstep(0.02, 0.13, k));

	vec3 col = mix(tint_low.rgb, tint_high.rgb, h);
	float body = (rim + fill) * (0.8 + 0.4 * noise(mpos * 4.0 - vec3(0.0, t * 1.2, 0.0)));
	vec3 light = col * body * shown;
	light += seam_tint.rgb * tear * seam * (0.5 + rim);

	if (crack > 0.0) {
		float front = 1.0 - smoothstep(crack * crack_reach - 0.3, crack * crack_reach, distance(wpos, crack_from));
		float line = 1.0 - smoothstep(0.0, 0.1, crack_gap(mpos * crack_cells));
		float hot = line * front * shown;
		light += seam_tint.rgb * hot * (1.6 + 1.2 * crack);
		light += col * front * 0.25 * crack * shown;
	}
	ALBEDO = light * level;
}

// SPDX-License-Identifier: GPL-3.0-or-later
//
// Black-crimson veins creeping over a body (Affliction and Plague
// families/_affliction_parts.gd VeinShell). Drawn on twins of the creature's own meshes
// (scripts/body_twins.gd), so it follows the skinned body. The vein network is the edge set of a 3D
// cellular pattern in the mesh's own space (tier 2 and up; tier 1 a cheaper ridged noise); `creep`
// 0..1.4 spreads it outward from the chest height, a bright crimson leading edge running ahead of
// it; `pulse` 0..1 (a damage tick) brightens and thickens the veins; `strength` thickens them and
// adds ink bruising (Plague). Premultiplied blending: rgb is the light added (crimson), alpha the
// part of the picture taken away (the ink round the veins). Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;

uniform vec4 vein_col : source_color = vec4(0.75, 0.09, 0.16, 1.0);
uniform vec4 ink : source_color = vec4(0.04, 0.01, 0.02, 1.0);
uniform float level = 1.0;
uniform float grow = 0.012;
uniform float creep = 0.0;
uniform float origin_y = 1.0;
uniform float reach = 1.0;
uniform float pulse = 0.0;
uniform float strength = 1.0;
uniform float cells = 6.0;
uniform float lite = 0.0;
uniform float t = 0.0;

varying vec3 mpos;
varying float world_y;

void vertex() {
	mpos = VERTEX;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
	VERTEX += NORMAL * grow;
}

vec3 hash3(vec3 p) {
	vec3 q = vec3(dot(p, vec3(127.1, 311.7, 74.7)), dot(p, vec3(269.5, 183.3, 246.1)), dot(p, vec3(113.5, 271.9, 124.6)));
	return fract(sin(q) * 43758.5453);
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

vec2 worley(vec3 p) {
	vec3 ip = floor(p);
	vec3 fp = fract(p);
	float f1 = 8.0;
	float f2 = 8.0;
	for (int k = -1; k <= 1; k++) {
		for (int j = -1; j <= 1; j++) {
			for (int i = -1; i <= 1; i++) {
				vec3 g = vec3(float(i), float(j), float(k));
				vec3 r = g + hash3(ip + g) - fp;
				float d = dot(r, r);
				if (d < f1) {
					f2 = f1;
					f1 = d;
				} else if (d < f2) {
					f2 = d;
				}
			}
		}
	}
	return vec2(sqrt(f1), sqrt(f2));
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, 2.0);
	vec3 q = mpos * cells;
	float n = noise(q * 0.45 + vec3(3.0, 1.0, 7.0));
	float e;
	if (lite > 0.5) {
		e = abs(noise(q * 0.8) - 0.5) * 0.9;
	} else {
		vec2 w = worley(q + (n - 0.5) * 0.9);
		e = w.y - w.x;
	}
	// How far the veins have crept from the chest: height distance, torn by the noise.
	float d = abs(world_y - origin_y) / max(reach, 0.1) + (n - 0.5) * 0.35;
	float front = 1.0 - smoothstep(creep - 0.18, creep, d);
	float w_line = 0.05 * strength * (1.0 + pulse * 0.7) * (1.0 + (1.0 - clamp(d, 0.0, 1.0)) * 0.5);
	float core = 1.0 - smoothstep(w_line * 0.4, w_line, e);
	float halo = 1.0 - smoothstep(w_line, w_line * 3.2, e);
	float flowp = 0.8 + 0.2 * sin(t * 2.6 - d * 9.0);
	float lead = smoothstep(0.12, 0.0, abs(d - (creep - 0.09))) * core * step(0.001, creep);
	vec3 light = vein_col.rgb * (core * (0.7 * flowp + pulse * 1.6) + lead * 1.2 + rim * 0.06 * strength) * front * level;
	float bruise = smoothstep(0.58, 0.8, noise(q * 0.6 + vec3(5.0, t * 0.05, 2.0))) * 0.22 * strength;
	float dk = clamp((halo * 0.75 * (1.0 - core * 0.8) + bruise) * front * level, 0.0, 0.9);
	ALBEDO = light * (1.0 - dk) + ink.rgb * dk;
	ALPHA = dk;
}

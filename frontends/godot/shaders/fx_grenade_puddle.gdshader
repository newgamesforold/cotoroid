// SPDX-License-Identifier: GPL-3.0-or-later
//
// The puddle an adhesive grenade leaves (scripts/fx_grenade_families.gd): a glossy amber goo disc with
// a lobed edge that spreads from the middle (`spread` 0..1), thicker and darker in places, with wet
// highlights and a brighter rim, fading over its life (`fade`). Drawn flat on the ground, no decal, no
// post effect. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix, fog_disabled;

uniform vec4 tint : source_color = vec4(0.85, 0.5, 0.06, 1.0);
uniform float spread = 0.0;
uniform float fade = 1.0;
uniform float seed = 0.0;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

float vnoise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(hash12(i), hash12(i + vec2(1.0, 0.0)), f.x), mix(hash12(i + vec2(0.0, 1.0)), hash12(i + vec2(1.0, 1.0)), f.x), f.y);
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float a = atan(p.y, p.x);
	float lobes = 1.0 + 0.16 * sin(a * 5.0 + seed) + 0.09 * sin(a * 9.0 - seed * 1.7) + 0.05 * sin(a * 14.0 + seed * 0.6);
	float edge = (1.0 - pow(1.0 - clamp(spread, 0.0, 1.0), 2.0)) * 0.86 * lobes;
	float disc = 1.0 - smoothstep(edge - 0.05, edge, r);
	float thick = 0.7 + 0.6 * vnoise(p * 5.0 + seed);
	float wet = pow(smoothstep(0.55, 0.95, vnoise(p * 8.0 + seed * 2.0)), 2.0);
	float rim = smoothstep(edge - 0.18, edge - 0.02, r) * disc;
	// Splatter beyond the edge: small blobs that appear as the puddle spreads.
	vec2 cell = floor(p * 11.0 + seed);
	vec2 off = vec2(hash12(cell), hash12(cell + 7.0));
	float blob = 1.0 - smoothstep(0.08, 0.2, length(fract(p * 11.0 + seed) - off));
	float splat = blob * step(0.84, hash12(cell + 3.0)) * step(edge, r) * step(r, edge + 0.22) * step(0.05, spread);
	vec3 c = tint.rgb * thick + vec3(1.0, 0.85, 0.5) * wet * 0.5 + tint.rgb * rim * 0.4;
	ALBEDO = c;
	ALPHA = clamp((disc * 0.92 + splat * 0.85) * fade, 0.0, 1.0);
}

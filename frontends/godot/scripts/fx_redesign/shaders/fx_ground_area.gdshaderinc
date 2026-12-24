// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ground area of the effects redesign (scripts/fx_redesign/fx_ground_area.gd, brief 11 rule 2): the
// floor inside a power's reach, drawn on a quad (UV 0..1, centre 0.5; the reach is radius 0.92 of
// the half size so the rim's glow fits).
//   rim_color   the edge line; fill_color  the swirl inside; alpha overall
//   flow        +1 the swirl runs outward (light), -1 inward (dark), 0 it turns in place
//   phase       game seconds (the look's own clock: frozen while held)
//   ripple      0..1 a bright band from the centre to the rim (the release), < 0 none
//   fill        0..1 strength of the inside; rim  strength of the edge
//   runes       0..1 a broken second ring just inside the rim, turning against the swirl
//   seed        decorrelates the noise

uniform vec4 rim_color : source_color = vec4(0.4980, 0.6510, 1.0, 1.0);
uniform vec4 fill_color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform float alpha = 1.0;
uniform float flow = 0.0;
uniform float phase = 0.0;
uniform float ripple = -1.0;
uniform float fill = 0.35;
uniform float rim = 1.0;
uniform float runes = 0.6;
uniform float seed = 0.0;

const float FXG_EDGE = 0.92;

float fxg_hash(vec2 p) {
	return fract(sin(dot(p, vec2(127.1, 311.7)) + seed * 17.13) * 43758.5453);
}

float fxg_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(fxg_hash(i), fxg_hash(i + vec2(1.0, 0.0)), u.x), mix(fxg_hash(i + vec2(0.0, 1.0)), fxg_hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

float fxg_fbm(vec2 p) {
	return 0.6 * fxg_noise(p) + 0.3 * fxg_noise(p * 2.1 + 3.7) + 0.1 * fxg_noise(p * 4.3 - 1.3);
}

// x: the edge line, y: the inside swirl, z: the rune ring, w: the ripple band (each 0..1).
vec4 fxg_layers(vec2 uv) {
	vec2 p = (uv * 2.0 - 1.0) / FXG_EDGE;
	float r = length(p);
	if (r > 1.12) {
		return vec4(0.0);
	}
	float ang = atan(p.y, p.x);
	// Edge: a crisp line with a soft glow both sides, its brightness wandering round the circle.
	float d = abs(r - 1.0);
	float wander = 0.75 + 0.25 * fxg_noise(vec2(ang * 3.0 + phase * 0.6, phase * 0.3));
	float line = (1.0 - smoothstep(0.0, 0.018, d)) + 0.45 * (1.0 - smoothstep(0.0, 0.09, d));
	line *= wander;
	// Inside: log-polar swirl so the streaks spiral, running out or in with `flow`.
	float lr = log(max(r, 0.02));
	vec2 sp = vec2(ang * 2.0 + lr * 2.5 + phase * 0.35, lr * 3.0 - phase * flow * 0.9);
	float s = fxg_fbm(sp * vec2(1.6, 1.0));
	float inside = smoothstep(0.42, 0.85, s) * (1.0 - smoothstep(0.86, 1.0, r));
	inside *= 0.35 + 0.65 * smoothstep(0.0, 0.7, r);
	// Runes: a dashed ring at 0.86, turning against the swirl.
	float rr = 1.0 - smoothstep(0.0, 0.012, abs(r - 0.86));
	float dash = step(0.45, fract((ang / 6.2831853) * 28.0 - phase * 0.08 * (flow == 0.0 ? 1.0 : -flow)));
	float rune = rr * dash * (0.6 + 0.4 * fxg_noise(vec2(ang * 9.0, phase)));
	// Ripple: a band travelling out at release.
	float rip = 0.0;
	if (ripple >= 0.0) {
		float band = abs(r - ripple);
		rip = (1.0 - smoothstep(0.0, 0.07, band)) * (1.0 - ripple * 0.6) * step(r, 1.0);
	}
	return vec4(line * rim, inside * fill, rune * runes, rip);
}

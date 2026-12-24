// SPDX-License-Identifier: GPL-3.0-or-later
//
// M6 ring (scripts/fx_redesign/fx_rings.gd): a ring drawn on a quad (UV 0..1, centre 0.5).
//   radius   the ring's centre line as a fraction of the quad's half size (0..1)
//   width    its width, same units; soft  edge softness (fraction of width)
//   color    a palette token; alpha  overall
//   fill     0..1 a faint fill inside the ring (a disc of dust)
//   breakup  0..1 noise that breaks the ring up (dust); 0 a clean line
//   seed     decorrelates the noise between rings

uniform float radius = 0.5;
uniform float width = 0.08;
uniform float soft = 0.6;
uniform vec4 color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform float alpha = 1.0;
uniform float fill = 0.0;
uniform float breakup = 0.0;
uniform float seed = 0.0;

float fxr_hash(vec2 p) {
	return fract(sin(dot(p, vec2(127.1, 311.7)) + seed * 17.13) * 43758.5453);
}

float fxr_noise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	vec2 u = f * f * (3.0 - 2.0 * f);
	return mix(mix(fxr_hash(i), fxr_hash(i + vec2(1.0, 0.0)), u.x), mix(fxr_hash(i + vec2(0.0, 1.0)), fxr_hash(i + vec2(1.0, 1.0)), u.x), u.y);
}

float fxr_ring(vec2 uv) {
	vec2 p = uv * 2.0 - 1.0;
	float r = length(p);
	float d = abs(r - radius) / max(width, 0.0001);
	float line = 1.0 - smoothstep(1.0 - soft, 1.0, d);
	float inside = fill * (1.0 - smoothstep(radius - width, radius, r));
	float a = max(line, inside) * (1.0 - smoothstep(0.96, 1.0, r));
	if (breakup > 0.0) {
		float ang = atan(p.y, p.x);
		float n = fxr_noise(vec2(ang * 4.0, r * 9.0) + seed);
		a *= mix(1.0, smoothstep(0.25, 0.75, n), breakup);
	}
	return a;
}

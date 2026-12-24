// SPDX-License-Identifier: GPL-3.0-or-later
//
// A piece of debris thrown by an explosion (scripts/explosion_fx.gd): dark, rough, lit by the
// scene, glowing only while it is hot. The particle's colour is the glow (HDR ramp that falls to
// black), so a shard leaves the fireball red and is a dark fragment a moment later.
//
// No two pieces are alike (identical size and direction looked wrong): each
// particle draws its own size from a skewed spread (many small, a few large: the cube of a random
// number), and its own stretch along three axes, from its instance id. `size_lo` and `size_hi` bound
// the multiplier of the emitter's own scale.
shader_type spatial;
render_mode cull_disabled, specular_disabled;

uniform float size_lo = 0.4;
uniform float size_hi = 2.4;
uniform float seed = 0.0;

varying vec4 col;

float hash11(float x) {
	return fract(sin(x * 12.9898 + seed * 78.233) * 43758.5453);
}

void vertex() {
	col = COLOR;
	float h = hash11(float(INSTANCE_ID) + 1.0);
	float k = mix(size_lo, size_hi, h * h * h);
	vec3 stretch = vec3(
		mix(0.7, 1.7, hash11(float(INSTANCE_ID) + 17.0)),
		mix(0.6, 1.3, hash11(float(INSTANCE_ID) + 31.0)),
		mix(0.6, 1.4, hash11(float(INSTANCE_ID) + 53.0)));
	VERTEX *= k * stretch;
}

void fragment() {
	ALBEDO = vec3(0.050, 0.044, 0.040);
	ROUGHNESS = 0.9;
	EMISSION = col.rgb;
}

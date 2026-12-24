// SPDX-License-Identifier: GPL-3.0-or-later
//
// The draw side of the drain's wisps (scripts/fx_beam_styles.gd, shaders/fx_beam_flow.gdshader
// kind 0): a streak, not a puff. The particle's transform carries the segment of the wisp's path
// it covers: its X column is the chord along the path (direction and length), the length of its Y
// column is the width. The quad is stretched along that chord and turned to face the camera about
// it (a velocity-aligned billboard). Its alpha is smoky: it tapers to a thin tail, has a noisy
// edge and noisy density (seeded by INSTANCE_CUSTOM.x, so it holds still while the game's clock
// is held), and several overlapping, fading segments make one wisp. Added; presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
uniform float energy = 1.0;
varying vec4 col;
varying float seedv;

float h21(vec2 p) {
	return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float vnoise(vec2 p) {
	vec2 i = floor(p);
	vec2 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(h21(i), h21(i + vec2(1.0, 0.0)), f.x), mix(h21(i + vec2(0.0, 1.0)), h21(i + vec2(1.0, 1.0)), f.x), f.y);
}

void vertex() {
	col = COLOR;
	seedv = INSTANCE_CUSTOM.x;
	vec3 centre = MODEL_MATRIX[3].xyz;
	vec3 along = MODEL_MATRIX[0].xyz;
	float width = length(MODEL_MATRIX[1].xyz);
	vec3 to_cam = INV_VIEW_MATRIX[3].xyz - centre;
	vec3 side = cross(along, to_cam);
	float sl = length(side);
	side = sl > 0.00001 ? side / sl : vec3(0.0, 1.0, 0.0);
	vec3 world = centre + along * VERTEX.x + side * (VERTEX.y * width);
	POSITION = PROJECTION_MATRIX * VIEW_MATRIX * vec4(world, 1.0);
}

void fragment() {
	float x = UV.x;                       // 0 the tail, 1 the head (the way the wisp flows)
	float v = UV.y * 2.0 - 1.0;
	float n1 = vnoise(vec2(x * 3.5 + seedv, v * 2.0 + seedv * 0.7));
	float n2 = vnoise(vec2(x * 8.0 - seedv * 1.3, v * 4.0 + 3.0));
	// A tapering body: thin tail, fullest just behind the head, a pointed head.
	float hw = mix(0.18, 1.0, pow(x, 0.7)) * (1.0 - 0.75 * smoothstep(0.8, 1.0, x));
	float edge = 1.0 - abs(v) * (0.8 + 0.7 * n1) / max(hw, 0.05);
	float body = pow(clamp(edge, 0.0, 1.0), 1.4);
	float dens = 0.45 + 0.9 * n2;
	float ends = smoothstep(0.0, 0.25, x) * (1.0 - smoothstep(0.88, 1.0, x));
	float a = body * dens * (0.35 + 0.65 * x) * ends;
	ALBEDO = col.rgb * tint.rgb * energy;
	ALPHA = clamp(a * col.a * tint.a, 0.0, 1.0);
}

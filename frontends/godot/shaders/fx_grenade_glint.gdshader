// SPDX-License-Identifier: GPL-3.0-or-later
//
// A frost glint (scripts/fx_grenade_families.gd): a camera-facing four-point star with a bright
// heart, additive. The particle's colour ramp makes it twinkle. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

varying vec4 col;

void vertex() {
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	mat4 world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	VERTEX.xy *= vec2(sx, sy);
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
	col = COLOR;
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float a = exp(-abs(p.x) * 18.0) * exp(-abs(p.y) * 2.2);
	float b = exp(-abs(p.y) * 18.0) * exp(-abs(p.x) * 2.2);
	float core = exp(-dot(p, p) * 34.0);
	float s = (a + b) * 0.8 + core;
	s *= 1.0 - smoothstep(0.82, 1.0, length(p));
	ALBEDO = col.rgb * s;
	ALPHA = clamp(s * col.a, 0.0, 1.0);
}

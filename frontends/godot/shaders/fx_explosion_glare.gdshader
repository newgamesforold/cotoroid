// SPDX-License-Identifier: GPL-3.0-or-later
//
// The detonation flash of an explosion (scripts/explosion_fx.gd): a camera-facing, very bright
// point with a soft halo, for the first tenth of a second. It is HDR so the scene glow blooms it.
// It has no depth test (the floor must not cut it in a line) but is hidden by a surface that is
// well in front of the explosion. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_add, fog_disabled;

uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
uniform vec4 tint : source_color = vec4(1.0, 0.92, 0.7, 1.0);
uniform float strength = 1.0;
uniform float clear_m = 2.0;   // an occluder this much nearer than the flash hides it

void vertex() {
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	mat4 world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	VERTEX.xy *= vec2(sx, sy);
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float point = exp(-r * r * 60.0);
	float halo = pow(clamp(1.0 - r, 0.0, 1.0), 2.6);
	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 sv = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	float scene_z = -(sv.xyz / sv.w).z;
	float here = -VERTEX.z;
	float visible = smoothstep(here - clear_m - 0.6, here - clear_m, scene_z);
	ALBEDO = tint.rgb * strength * (point * 9.0 + halo * 0.5);
	ALPHA = (1.0 - smoothstep(0.85, 1.0, r)) * visible;
}

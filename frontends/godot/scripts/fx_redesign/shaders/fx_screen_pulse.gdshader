// SPDX-License-Identifier: GPL-3.0-or-later
//
// M2 large screen-space distortion (tier 4 only): a camera-facing quad that pushes the picture out
// in a ring spreading from its middle (a shockwave or a Wave's pulse). `progress` 0..1; the quad is
// as big as the ring gets. No colour of its own. Drawn with the depth test off, guarded so a body
// in front is not smeared (as fx_combat_shockwave.gdshader).
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_mix, fog_disabled, shadows_disabled;

uniform sampler2D screen_tex : hint_screen_texture, repeat_disable, filter_linear;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
uniform float progress = 0.0;
uniform float strength = 0.015;
uniform float band = 0.12;

void vertex() {
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	mat4 world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	VERTEX.xy *= vec2(sx, sy);
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
}

float view_depth(vec2 uv, mat4 inv_proj) {
	float d = texture(depth_tex, uv).r;
	vec4 v = inv_proj * vec4(uv * 2.0 - 1.0, d, 1.0);
	return clamp(-v.z / max(abs(v.w), 0.0001), 0.0, 1000.0);
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float radius = 0.1 + 0.9 * (1.0 - pow(1.0 - progress, 2.0));
	float d = (r - radius) / band;
	float ring = exp(-d * d * 2.0) * (1.0 - smoothstep(0.85, 1.0, r));
	float life = exp(-progress * 3.0) * (1.0 - progress);
	if (ring * life < 0.002) {
		discard;
	}
	vec2 dir = r > 0.001 ? p / r : vec2(0.0);
	vec2 uv2 = clamp(SCREEN_UV - vec2(dir.x, -dir.y) * ring * life * strength, vec2(0.001), vec2(0.999));
	float guard = smoothstep(0.4, 1.4, view_depth(SCREEN_UV, INV_PROJECTION_MATRIX) - view_depth(uv2, INV_PROJECTION_MATRIX));
	uv2 = mix(uv2, SCREEN_UV, guard);
	ALBEDO = texture(screen_tex, uv2).rgb;
	ALPHA = clamp(ring * life * 6.0, 0.0, 1.0);
}

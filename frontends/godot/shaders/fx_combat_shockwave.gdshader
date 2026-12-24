// SPDX-License-Identifier: GPL-3.0-or-later
//
// The shockwave of a big explosion at the ultra tier (scripts/explosion_fx.gd): a
// camera-facing quad that bends the picture behind it in a ring spreading from the
// middle. The ring pushes the screen out along the radius, with a very faint bright rim.
// `progress` runs 0 to 1; the quad is as big as the ring gets. It reads the screen
// texture, so it needs the transparent pass and costs only while it lives. It is drawn with
// the depth test off: with it on, the floor and any body cut the quad in a dead straight edge
// and a blocky patch. Two things keep the bend from showing as shapes: the ring's strength and
// width vary a little round its circumference (it is never a perfect, even circle), and a pixel
// does not borrow the colour of something that stands well in front of it (a body between the
// camera and the ring would otherwise be smeared into a flap behind itself).
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_mix, fog_disabled;

uniform sampler2D screen_tex : hint_screen_texture, repeat_disable, filter_linear;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
uniform float progress = 0.0;
uniform float strength = 0.045;
uniform float band = 0.09;
uniform vec4 rim : source_color = vec4(1.0, 0.8, 0.5, 1.0);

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
	float ang = atan(p.y, p.x);
	// uneven round the ring, smoothly (no jump anywhere on the circle)
	float uneven = 0.75 + 0.25 * sin(ang * 3.0 + 1.3) * cos(ang * 2.0 - 0.7);
	float radius = 0.12 + 0.88 * (1.0 - pow(1.0 - progress, 2.2));
	float d = (r - radius) / band;
	float ring = exp(-d * d * 2.0) * (1.0 - smoothstep(0.8, 1.0, r)) * uneven;
	float life = pow(clamp(1.0 - progress, 0.0, 1.0), 1.3);
	vec2 dir = r > 0.001 ? p / r : vec2(0.0);
	vec2 push = vec2(dir.x, -dir.y) * ring * life * strength;
	vec2 uv2 = clamp(SCREEN_UV - push, vec2(0.001), vec2(0.999));
	// do not pull in the colour of something much nearer than this pixel
	float here = view_depth(SCREEN_UV, INV_PROJECTION_MATRIX);
	float there = view_depth(uv2, INV_PROJECTION_MATRIX);
	float guard = smoothstep(0.4, 1.4, here - there);
	uv2 = mix(uv2, SCREEN_UV, guard);
	if (ring * life < 0.002) {
		discard;
	}
	vec3 bent = texture(screen_tex, uv2).rgb;
	ALBEDO = bent + rim.rgb * ring * life * 0.03;
	ALPHA = clamp(ring * life * 6.0, 0.0, 1.0);
}

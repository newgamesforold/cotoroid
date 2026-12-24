// SPDX-License-Identifier: GPL-3.0-or-later
//
// The lens flare of a lamp (scripts/lens_flares.gd):
// a camera-facing additive picture at the light, drawn over the scene (no depth test) and hidden
// the way a real flare is: the lamp's screen position is tested against the scene depth at the
// centre and on a ring around it, so a pillar, a door frame or the lamp's own housing cuts it
// by the share of the ring that is covered, and it fades out at the screen edge. Presentation only.
//
// One quad per flare element of the light (its authored size and position, converter version 18).
// The quad is placed in clip space: `pos_t` 1 is the lamp itself, smaller values lie on the line from
// the lamp toward the centre of the screen (0 is the centre). Its size is `size_m` metres at the
// lamp's distance, so it shrinks with distance as a picture of that size would, and is held to
// `max_screen` of the screen height so a large halo seen from close by does not fill the screen.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_add, fog_disabled;

uniform sampler2D flare_tex : source_color, filter_linear_mipmap, repeat_disable;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
uniform vec4 tint : source_color = vec4(1.0);
uniform float strength = 1.0;       // distance fade and the manager's choice, 0..1
uniform float size_m = 0.9;         // metres across at the lamp (the authored size x 0.2; provisional)
uniform float pos_t = 1.0;          // 1: at the lamp; toward 0: along the line to the screen centre
uniform float max_screen = 0.8;     // the most of the screen height the quad may cover
uniform float clear_m = 0.3;        // an occluder this much nearer than the lamp hides it
uniform float ring_px = 14.0;       // radius of the ring of depth taps, in pixels

varying vec2 centre_uv;
varying float lamp_z;

void vertex() {
	vec4 lamp_view = VIEW_MATRIX * MODEL_MATRIX[3];
	vec4 clip = PROJECTION_MATRIX * lamp_view;
	lamp_z = -lamp_view.z;
	vec2 ndc = clip.xy / max(clip.w, 0.0001);
	centre_uv = ndc * 0.5 + 0.5;
	vec2 full = vec2(PROJECTION_MATRIX[0][0], PROJECTION_MATRIX[1][1]) * size_m / max(lamp_z, 0.05);
	full *= min(1.0, 2.0 * max_screen / max(full.y, 0.0001));
	if (lamp_z <= 0.0) {
		POSITION = vec4(2.0, 2.0, 2.0, 1.0);   // behind the camera: off the screen
	} else {
		POSITION = vec4(ndc * pos_t + VERTEX.xy * full, 0.5, 1.0);
	}
}

void fragment() {
	vec2 px = 1.0 / VIEWPORT_SIZE;
	float seen = 0.0;
	for (int i = 0; i < 9; i++) {
		// Tap 0 is the lamp itself, 1 to 8 a ring around it.
		float a = 6.2831853 * float(i - 1) / 8.0;
		vec2 uv = centre_uv + (i == 0 ? vec2(0.0) : vec2(cos(a), sin(a)) * ring_px * px);
		float depth = texture(depth_tex, uv).r;
		vec4 sv = INV_PROJECTION_MATRIX * vec4(uv * 2.0 - 1.0, depth, 1.0);
		float scene_z = -(sv.xyz / sv.w).z;
		seen += step(lamp_z - clear_m, scene_z);
	}
	seen /= 9.0;
	// Off the screen or behind the camera: gone, softly at the edge.
	vec2 edge = min(centre_uv, 1.0 - centre_uv);
	float on_screen = smoothstep(0.0, 0.06, min(edge.x, edge.y)) * step(0.0, lamp_z);
	vec4 t = texture(flare_tex, UV);
	ALBEDO = t.rgb * tint.rgb * strength * seen * on_screen;
	ALPHA = clamp(max(t.a, max(t.r, max(t.g, t.b))), 0.0, 1.0);
}

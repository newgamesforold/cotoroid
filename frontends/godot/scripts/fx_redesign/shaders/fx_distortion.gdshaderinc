// SPDX-License-Identifier: GPL-3.0-or-later
//
// M2 distortion volume (scripts/fx_redesign/fx_distortion.gd): one body for both variants. With
// FXD_SCREEN defined it bends the screen texture behind the mesh along the view-space normal and
// adds a thin fresnel edge (tiers 3 and 4); without, it draws the edge only, additive (tier 1, or
// when the per-cast distortion budget is spent). One screen-texture sample per fragment.
//
// Uniforms (all set from fx_distortion.gd):
//   strength      screen-UV offset at the strongest point (0.03: the push front)
//   edge_color    the fresnel edge's colour (a palette token), edge_alpha its alpha
//   edge_width    the edge as a fraction of the radius (0.02-0.03)
//   fade          overall 0..1 (the look's age curve)
//   lead, lead_axis  0..1 how much the strength falls off away from the object-space axis (a
//                 travelling front is strong at its leading side); lead_axis in object space
//   top_only      0..1 the edge only on the upper half (Wave's rim on the top edge)
//   clip_low, clip_high  object-space y outside which nothing is drawn (grow / dissolve)
//   uv_edge       1: a flat ribbon, the edge is across UV.y instead of the fresnel
//   tint, tint_amount  a faint colour in the bent air (force_deep at 10 %)
//   body_glow     edge-only variant: a faint fill so the shape still reads without the warp
// A ribbon's shimmer runs on the effects' clock, so it holds while the game is paused.
#include "res://shaders/fx_time.gdshaderinc"


#ifdef FXD_SCREEN
uniform sampler2D screen_tex : hint_screen_texture, repeat_disable, filter_linear;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
#endif
uniform float strength = 0.03;
uniform vec4 edge_color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform float edge_alpha = 0.5;
uniform float edge_width = 0.025;
uniform float fade = 1.0;
uniform float lead = 0.0;
uniform vec3 lead_axis = vec3(0.0, 0.0, 1.0);
uniform float top_only = 0.0;
uniform float clip_low = -1000.0;
uniform float clip_high = 1000.0;
uniform float uv_edge = 0.0;
uniform vec4 tint : source_color = vec4(0.0784, 0.1608, 0.4784, 1.0);
uniform float tint_amount = 0.1;
uniform float body_glow = 0.06;

varying vec3 obj_p;
varying vec3 obj_n;

void vertex() {
	obj_p = VERTEX;
	obj_n = NORMAL;
}

#ifdef FXD_SCREEN
float fxd_view_depth(vec2 uv, mat4 inv_proj) {
	float d = texture(depth_tex, uv).r;
	vec4 v = inv_proj * vec4(uv * 2.0 - 1.0, d, 1.0);
	return clamp(-v.z / max(abs(v.w), 0.0001), 0.0, 1000.0);
}
#endif

void fragment() {
	if (obj_p.y < clip_low || obj_p.y > clip_high) {
		discard;
	}
	float rim;
	float body;
	vec2 dir;
	if (uv_edge > 0.5) {
		float a = abs(UV.y * 2.0 - 1.0);
		rim = smoothstep(1.0 - edge_width * 8.0, 1.0, a) * (1.0 - smoothstep(0.97, 1.0, a));
		body = 1.0 - a * a;
		dir = vec2(sin(UV.x * 23.0 + cot_fx_time * 3.0), cos(UV.x * 17.0 - cot_fx_time * 2.0));
	} else {
		vec3 n = normalize(NORMAL);
		float f = 1.0 - abs(dot(n, normalize(VIEW)));
		rim = smoothstep(1.0 - edge_width * 8.0, 1.0, f);
		body = pow(f, 1.5);
		dir = n.xy;
	}
	vec3 on = normalize(obj_n + vec3(0.0001));
	float lead_mask = mix(1.0, smoothstep(-0.2, 1.0, dot(on, normalize(lead_axis))), clamp(lead, 0.0, 1.0));
	rim *= mix(1.0, smoothstep(0.05, 0.6, on.y), clamp(top_only, 0.0, 1.0));
	float k = clamp(fade, 0.0, 1.0);
#ifdef FXD_SCREEN
	vec2 push = vec2(dir.x, -dir.y) * strength * body * lead_mask * k;
	vec2 uv2 = clamp(SCREEN_UV - push, vec2(0.001), vec2(0.999));
	// Never pull in the colour of something much nearer than this pixel.
	float here = fxd_view_depth(SCREEN_UV, INV_PROJECTION_MATRIX);
	float there = fxd_view_depth(uv2, INV_PROJECTION_MATRIX);
	uv2 = mix(uv2, SCREEN_UV, smoothstep(0.4, 1.4, here - there));
	vec3 bent = texture(screen_tex, uv2).rgb;
	bent = mix(bent, tint.rgb, tint_amount * body * k);
	float a_edge = rim * edge_alpha * k;
	ALBEDO = bent + edge_color.rgb * a_edge;
	ALPHA = clamp(max(body * lead_mask * k * 1.5, a_edge), 0.0, 1.0);
	if (ALPHA < 0.003) {
		discard;
	}
#else
	ALBEDO = edge_color.rgb * (rim * edge_alpha + body * body_glow * lead_mask) * k;
#endif
}

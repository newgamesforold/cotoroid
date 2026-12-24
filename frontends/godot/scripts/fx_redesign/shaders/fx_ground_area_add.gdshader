// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ground area, additive (the Force-blue rim, light-side gold): see fx_ground_area.gdshaderinc.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ground_area.gdshaderinc"

void fragment() {
	vec4 l = fxg_layers(UV);
	vec3 c = rim_color.rgb * (l.x + l.z + l.w * 1.5) + fill_color.rgb * l.y;
	ALBEDO = c * alpha;
}

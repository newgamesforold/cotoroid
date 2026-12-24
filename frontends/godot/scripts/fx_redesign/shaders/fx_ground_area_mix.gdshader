// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ground area, normal blend (the dark side's ink pooled on the floor, under the additive rim): see
// fx_ground_area.gdshaderinc. Only the inside and the rune ring draw; `fill_color` is the ink.
shader_type spatial;
render_mode blend_mix, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ground_area.gdshaderinc"

void fragment() {
	vec4 l = fxg_layers(UV);
	ALBEDO = fill_color.rgb;
	ALPHA = clamp((l.y * 1.4 + l.z * 0.5) * alpha, 0.0, 0.85);
}

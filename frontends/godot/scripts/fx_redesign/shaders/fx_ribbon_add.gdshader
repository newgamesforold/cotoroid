// SPDX-License-Identifier: GPL-3.0-or-later
//
// M4 ribbon, additive (light: threads, trails, rims). See fx_ribbon.gdshaderinc.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ribbon.gdshaderinc"

void fragment() {
	ALBEDO = color.rgb * COLOR.rgb * fxrb_mask(UV, COLOR.a) * alpha;
}

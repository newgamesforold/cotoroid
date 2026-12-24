// SPDX-License-Identifier: GPL-3.0-or-later
//
// M4 ribbon, normal blend (ink tendrils, dust streaks: things that occlude). See fx_ribbon.gdshaderinc.
shader_type spatial;
render_mode blend_mix, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ribbon.gdshaderinc"

void fragment() {
	ALBEDO = color.rgb * COLOR.rgb;
	ALPHA = clamp(fxrb_mask(UV, COLOR.a) * alpha, 0.0, 1.0);
}

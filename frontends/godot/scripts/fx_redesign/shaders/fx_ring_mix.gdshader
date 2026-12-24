// SPDX-License-Identifier: GPL-3.0-or-later
//
// M6 ring, normal blend (dust, ink: things that occlude). See fx_ring.gdshaderinc.
shader_type spatial;
render_mode blend_mix, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ring.gdshaderinc"

void fragment() {
	ALBEDO = color.rgb;
	ALPHA = clamp(fxr_ring(UV) * alpha, 0.0, 1.0);
}

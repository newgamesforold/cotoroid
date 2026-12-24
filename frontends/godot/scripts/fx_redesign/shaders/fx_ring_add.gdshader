// SPDX-License-Identifier: GPL-3.0-or-later
//
// M6 ring, additive (light: Force-blue edges, light-side rings). See fx_ring.gdshaderinc.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_ring.gdshaderinc"

void fragment() {
	ALBEDO = color.rgb * fxr_ring(UV) * alpha;
}

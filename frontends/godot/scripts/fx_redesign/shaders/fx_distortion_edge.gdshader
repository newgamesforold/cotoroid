// SPDX-License-Identifier: GPL-3.0-or-later
//
// M2 distortion volume, edge-only variant (tier 1, or the per-cast budget spent): the fresnel edge
// additive, no screen texture. See fx_distortion.gdshaderinc.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#include "res://scripts/fx_redesign/shaders/fx_distortion.gdshaderinc"

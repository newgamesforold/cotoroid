// SPDX-License-Identifier: GPL-3.0-or-later
//
// M2 distortion volume, screen-texture variant (tiers 3-4). See fx_distortion.gdshaderinc.
shader_type spatial;
render_mode blend_mix, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;
#define FXD_SCREEN
#include "res://scripts/fx_redesign/shaders/fx_distortion.gdshaderinc"

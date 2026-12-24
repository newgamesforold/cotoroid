// SPDX-License-Identifier: GPL-3.0-or-later
//
// Sampling a baked lightmap (scripts/modern_fx.gd). A room's lightmap is an atlas of patches
// packed edge to edge with no gutter, and about half of a floor's inner edges are seams between
// patches that have nothing to do with each other. So a lookup must not reach past its own
// patch: the samplers have no mipmaps (`filter_linear`: a smaller level averages neighbouring
// patches, and the floor in the distance showed every seam as a light or dark band), and the
// smoothing reaches no further than plain bilinear (half a texel).
//
// The lightmaps are low resolution, so plain bilinear filtering shows diamond-shaped steps in
// every soft shadow. From tier 1 the position inside the texel is eased (a quintic curve) before
// the one bilinear lookup: the steps' sharp creases become smooth, with bilinear's footprint. The
// bicubic filter this replaced (a B-spline in four taps) reached 1.5 texels and drew the seams.
// Tier 0 is the plain lookup. Include after `lightmap_tex`.
#include "res://shaders/lightmap_light.gdshaderinc"

vec3 lightmap_sample(vec2 uv) {
	if (cot_fx_tier < 0.5) {
		return texture(lightmap_tex, uv).rgb;
	}
	vec2 size = vec2(textureSize(lightmap_tex, 0));
	vec2 st = uv * size + 0.5;
	vec2 i = floor(st);
	vec2 f = st - i;
	f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
	return texture(lightmap_tex, (i + f - 0.5) / size).rgb;
}

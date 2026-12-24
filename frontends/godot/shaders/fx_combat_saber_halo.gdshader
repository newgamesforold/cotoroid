// SPDX-License-Identifier: GPL-3.0-or-later
//
// A lightsaber blade (scripts/fx_combat_saber.gd), the halo pass, a material overlay of the
// blade's mesh: the surface pushed out a little along its normal and drawn added, from a
// blurred read of the blade's own texture in the texture's own hue. It is the soft outer glow
// and is kept faint: the blade's width is the original's (the body pass), so the halo must not
// widen it or shift its colour (a halo tinted with one picked colour turned the gold blade
// orange).
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform sampler2D blade_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform bool use_tex = true;
uniform vec4 tint : source_color = vec4(0.3, 0.55, 1.0, 1.0);
uniform float grow = 0.012;
uniform float energy = 0.0;

void vertex() {
	VERTEX += NORMAL * grow;
}

void fragment() {
	vec3 c = tint.rgb;
	if (use_tex) {
		// The blurred texture itself, in its own colours and brightness: a halo tinted with one picked
		// colour (or with the blur's normalised hue) turned the gold blade orange and red, because the
		// added blades sum above 1 and the tone mapper turns that towards yellow (the original's look).
		c = textureLod(blade_tex, UV, 3.0).rgb;
	}
	ALBEDO = c * energy;
	// Premultiplied with no alpha is a pure add of the colour, as blend_add with alpha 1, but it leaves
	// the target's alpha alone: blend_add adds the alpha as well, so in a transparent view (the inventory
	// model, inv_model_view.gd) the planes' dark texels turned opaque black.
	ALPHA = 0.0;
}

// SPDX-License-Identifier: GPL-3.0-or-later
//
// The depth pass of a translucent hologram (scripts/mesh_fx.gd `_add_depth_pass`). A see-through
// figure is drawn with its parts in any order, so the eyeballs, teeth and tongue inside a head
// show through the face. This pass is drawn before the colour of every hologram surface (its
// render priority is lower), writes the depth of the surface nearest the viewer and no colour;
// the colour pass then fails the depth test everywhere behind it, so only the front surface of
// the figure is seen. The surface is pushed 4 mm inwards along its normal so that the front
// surface's own colour still passes. The render_mode line is rewritten for the culling of the
// colour pass.
shader_type spatial;
render_mode unshaded, depth_draw_always, fog_disabled, blend_mix;

void vertex() {
	VERTEX -= NORMAL * 0.004;
}

void fragment() {
	ALBEDO = vec3(0.0);
	ALPHA = 0.0;
}

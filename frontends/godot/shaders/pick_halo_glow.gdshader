// SPDX-License-Identifier: GPL-3.0-or-later
//
// The halo of a door under the cursor (scripts/pick_halo.gd). A door sits inset in
// its frame, so an outline around its shape would trace edges the frame hides; this
// lights the visible surface instead: a gold wash, stronger towards the edges as the
// surface turns away, added over the door's own shading. Depth-tested like any
// overlay, so only what can be seen glows.
shader_type spatial;
render_mode unshaded, blend_add, depth_draw_never, cull_back, fog_disabled;

uniform vec4 halo_color : source_color = vec4(1.0, 0.85, 0.2, 1.0);
uniform float wash = 0.07;
uniform float rim = 0.3;

void fragment() {
	float facing = clamp(dot(normalize(NORMAL), normalize(VIEW)), 0.0, 1.0);
	ALBEDO = halo_color.rgb * (wash + rim * pow(1.0 - facing, 2.0));
}

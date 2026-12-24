// SPDX-License-Identifier: GPL-3.0-or-later
//
// The first pass of the halo (scripts/pick_halo.gd): marks the pixels the object
// covers in the stencil buffer and draws nothing. It ignores depth, so the whole
// silhouette is marked even where a wall, a door frame or another body is in front;
// the outline pass (pick_halo.gdshader) then draws only outside the marked pixels,
// which leaves a clean band around the shape and nothing across it. The outline pass is
// depth-tested, so a wall in front still hides the band.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, fog_disabled;
stencil_mode write, compare_always, 1;

void fragment() {
	ALBEDO = vec3(0.0);
	ALPHA = 0.0;
}

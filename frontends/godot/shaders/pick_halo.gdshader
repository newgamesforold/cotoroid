// SPDX-License-Identifier: GPL-3.0-or-later
//
// The halo of the object under the cursor (scripts/pick_halo.gd), its second pass:
// the surface drawn again with each vertex pushed out on screen by a fixed number of
// pixels, along its normal where the surface turns away from the viewer and away
// from the mesh's centre where it faces the viewer (a flat door seen head on). It
// draws only where the first pass (pick_halo_mask.gdshader) did not mark the object,
// so there are no lines across the shape. It is depth-tested: a wall, a door frame or
// a body in front hides the band where it covers it (the outline must
// not show through walls). Each vertex is first pulled PULL_M towards the camera along
// its own view ray, which leaves it where it is on screen but keeps the band in front
// of the floor at a body's feet and of the surface an object stands on or against.
// The width scales with the viewport height (the reference is 1080), so the line reads
// the same at any resolution and distance. Applied as a material overlay; Godot skins
// the vertices before this runs, so skinned bodies work.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, fog_disabled;

// Metres the band is pulled towards the camera before the depth test (see above).
const float PULL_M = 0.25;
stencil_mode read, compare_not_equal, 1;

uniform vec4 halo_color : source_color = vec4(1.0, 0.85, 0.2, 1.0);
uniform float width_px = 3.0;
// The centre of the mesh's bounds, in its own space (set per mesh by pick_halo.gd).
// Instance uniforms share one set of 16 slots per mesh across all its materials, and each
// shader numbers its own from 0 in declaration order. Left to itself this one took slot 0,
// which the body shader (surface.gdshader, model_fx.gdshader) reads as amb_xp, the ambient
// from the +x side (actor_ambient.gdshaderinc): the mesh centre lit the hovered body green.
// Slot 15 is the last; the body shaders stop below it (smoke/pick_halo.gd checks).
instance uniform vec3 halo_centre : instance_index(15) = vec3(0.0);

vec2 unit_or_zero(vec2 v) {
	float len = length(v);
	return len > 1e-5 ? v / len : vec2(0.0);
}

void vertex() {
	vec4 view = MODELVIEW_MATRIX * vec4(VERTEX, 1.0);
	float dist = length(view.xyz);
	if (dist > 1e-4) {
		view.xyz *= max(dist - PULL_M, 0.05) / dist;
	}
	vec4 clip = PROJECTION_MATRIX * view;
	vec4 centre = PROJECTION_MATRIX * (MODELVIEW_MATRIX * vec4(halo_centre, 1.0));
	if (clip.w > 1e-4 && centre.w > 1e-4) {
		// Directions on screen, in pixels: along the normal as the screen sees it, and
		// away from the mesh's centre. Where the surface turns away from the viewer (the
		// silhouette of a body) the normal is right; where it faces the viewer (a flat
		// door or panel seen head on) it projects to almost nothing and the push away
		// from the centre takes over.
		vec3 view_normal = normalize(mat3(MODELVIEW_MATRIX) * NORMAL);
		vec2 along_normal = unit_or_zero((PROJECTION_MATRIX * vec4(view_normal, 0.0)).xy * VIEWPORT_SIZE);
		vec2 from_centre = unit_or_zero((clip.xy / clip.w - centre.xy / centre.w) * VIEWPORT_SIZE);
		float edge = smoothstep(0.25, 0.6, length(view_normal.xy));
		vec2 dir = unit_or_zero(mix(from_centre, along_normal, edge));
		float px = width_px * (VIEWPORT_SIZE.y / 1080.0);
		// One pixel is 2 / VIEWPORT_SIZE in normalised device coordinates; clip.w
		// undoes the perspective divide, so the offset is constant on screen.
		clip.xy += dir * (px * 2.0 / VIEWPORT_SIZE) * clip.w;
	}
	POSITION = clip;
}

void fragment() {
	ALBEDO = halo_color.rgb;
}

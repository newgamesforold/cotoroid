// SPDX-License-Identifier: GPL-3.0-or-later
//
// The receiving side of an actor's real shadow at tier 3 and up (scripts/fx_shadow.gd). A room's light is
// baked (its emission), which a shadow cannot darken, so the room meshes near an actor get this
// as an overlay: a black surface whose opacity is the shadow that the directional "ActorShadow"
// light finds there. Only that light is read (the other lights of the room do not change the
// overlay), and only the actors cast into its shadow map; the rooms' baked light is not touched.
// A surface turned away from that light takes none: it is in the wall's own shade, and the map,
// which holds no walls, would show an actor on the far side of one.
// Presentation only.
shader_type spatial;
render_mode ambient_light_disabled, specular_disabled, diffuse_lambert, depth_draw_never, fog_disabled;

// How dark the shadow gets (0 none, 1 black).
uniform float strength = 0.8;

void fragment() {
	ALBEDO = vec3(0.0);
	ALPHA = 0.0;
}

void light() {
	if (LIGHT_IS_DIRECTIONAL) {
		float facing = smoothstep(0.0, 0.2, dot(NORMAL, LIGHT));
		ALPHA = strength * facing * (1.0 - clamp(ATTENUATION, 0.0, 1.0));
	}
}

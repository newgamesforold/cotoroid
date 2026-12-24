// SPDX-License-Identifier: GPL-3.0-or-later
//
// The soft contact shadow under an actor (scripts/fx_shadow.gd), at tier 2 and up. It is a
// projected decal drawn by the shader: the box it is drawn on is a volume, and for each pixel
// the box covers the shader rebuilds the surface point from the depth buffer and darkens it
// where it is inside the box and faces up. A Decal node cannot do this job: the rooms' light is
// their baked emission, which a Decal cannot darken (it changes albedo only). The darkening is
// a multiply (blend_mul), so it works on whatever the surface shows. Presentation only.
shader_type spatial;
render_mode unshaded, blend_mul, cull_front, depth_test_disabled, depth_draw_never, fog_disabled;

uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
// How dark the middle of the shadow is (0 none, 1 black).
uniform float strength = 0.7;
// Half-height of the volume's reach around the actor's feet, in metres, and its centre
// height above the feet (the box is centred on the node).
uniform float reach = 0.35;
uniform float box_height = 1.0;
uniform float centre_height = 0.35;
uniform vec3 shadow_tint = vec3(0.0, 0.0, 0.02);

void fragment() {
	vec2 uv = SCREEN_UV;
	float depth = textureLod(depth_tex, uv, 0.0).r;
	vec4 view = INV_PROJECTION_MATRIX * vec4(uv * 2.0 - 1.0, depth, 1.0);
	view.xyz /= view.w;
	vec3 world = (INV_VIEW_MATRIX * vec4(view.xyz, 1.0)).xyz;
	vec3 local = (inverse(MODEL_MATRIX) * vec4(world, 1.0)).xyz;
	if (abs(local.x) > 0.5 || abs(local.z) > 0.5 || abs(local.y) > 0.5) {
		discard;
	}
	// Only surfaces that face up take it (not the legs of the actor itself, not walls).
	vec3 n = normalize(cross(dFdx(view.xyz), dFdy(view.xyz)));
	vec3 n_world = normalize((INV_VIEW_MATRIX * vec4(n, 0.0)).xyz);
	float up = smoothstep(0.55, 0.85, abs(n_world.y));
	float r = length(local.xz) * 2.0;
	float radial = 1.0 - smoothstep(0.15, 1.0, r);
	radial = radial * radial * (3.0 - 2.0 * radial);
	float above = local.y * box_height + centre_height;
	float level = 1.0 - smoothstep(reach * 0.35, reach, abs(above));
	float a = clamp(strength * radial * up * level, 0.0, 1.0);
	ALBEDO = mix(vec3(1.0), shadow_tint, a);
}

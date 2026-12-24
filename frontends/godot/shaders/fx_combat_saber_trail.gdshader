// SPDX-License-Identifier: GPL-3.0-or-later
//
// The swept trail of a lightsaber blade (scripts/fx_combat_saber.gd): a fixed strip mesh
// whose vertices are placed from the last few positions of the blade's base and tip (world
// space, shifted along by the script a few times a second). UV.x is the sample (0 now, 1 the
// oldest), UV.y runs from the base (0) to the tip (1). While the blade is still all samples
// coincide and the strip has no area; a swing opens it into a ribbon that fades with age,
// brightest at the tip. Added (premultiplied, alpha 0), unshaded. The node sits at the world origin, top level.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform vec3 base_hist[16];
uniform vec3 tip_hist[16];
uniform int samples = 12;
uniform vec4 tint : source_color = vec4(0.3, 0.55, 1.0, 1.0);
uniform float energy = 1.4;
varying float age;
varying float along;

void vertex() {
	int idx = clamp(int(UV.x * float(samples - 1) + 0.5), 0, samples - 1);
	VERTEX = mix(base_hist[idx], tip_hist[idx], UV.y);
	age = UV.x;
	along = UV.y;
}

void fragment() {
	float fade = pow(1.0 - age, 3.4);
	float weight = clamp(fade * mix(0.12, 0.8, along * along), 0.0, 1.0);
	// Added: the colour times its weight and no alpha (premultiplied, alpha 0), the same sum as
	// blend_add with ALPHA = weight, but a transparent view (inv_model_view.gd) keeps its alpha.
	ALBEDO = mix(tint.rgb, vec3(1.0), 0.25) * energy * 0.85 * weight;
	ALPHA = 0.0;
}

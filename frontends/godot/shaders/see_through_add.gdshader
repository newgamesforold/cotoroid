// SPDX-License-Identifier: GPL-3.0-or-later
//
// An additive surface of a model shown in a transparent view (scripts/inv_model_view.gd), in
// place of its StandardMaterial3D with BLEND_MODE_ADD (scripts/material_fixups.gd). Godot's add
// blend adds the alpha to the target as well as the colour, so in a transparent view the whole
// surface turned opaque and its dark texels drew black: a lit lightsaber's glow planes made a
// black star in the inventory. This adds the same colour (the colour times
// its alpha, as the add blend does) and no alpha: premultiplied with alpha 0. Unshaded, as the
// fix-ups make every additive surface. `cull` is the original's cull mode (0 back, 1 front,
// 2 none), so one shader serves all three.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform sampler2D albedo_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform bool use_tex = false;
uniform vec4 albedo : source_color = vec4(1.0);
uniform bool use_vertex_colour = false;
uniform vec3 uv1_scale = vec3(1.0);
uniform vec3 uv1_offset = vec3(0.0);
uniform int cull = 0;
varying vec2 uv;

void vertex() {
	uv = UV * uv1_scale.xy + uv1_offset.xy;
}

void fragment() {
	if ((cull == 0 && !FRONT_FACING) || (cull == 1 && FRONT_FACING)) {
		discard;
	}
	vec4 c = albedo;
	if (use_tex) {
		c *= texture(albedo_tex, uv);
	}
	if (use_vertex_colour) {
		c *= COLOR;
	}
	ALBEDO = c.rgb * c.a;
	ALPHA = 0.0;
}

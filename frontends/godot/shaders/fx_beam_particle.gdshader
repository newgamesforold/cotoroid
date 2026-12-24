// SPDX-License-Identifier: GPL-3.0-or-later
//
// A soft camera-facing puff for the particles and end glows of a script beam
// (scripts/fx_beam_styles.gd): a round falloff (`softness` is its power), or with `star` a
// four-point glint that `twinkle` makes flicker. The colour comes from the particle's ramp
// (COLOR, HDR) times `tint`; a plain mesh has COLOR white. Added; presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;
#include "res://shaders/fx_time.gdshaderinc"

uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
uniform float energy = 1.0;
uniform float softness = 1.6;
uniform float star = 0.0;
uniform float twinkle = 0.0;
varying vec4 col;
varying float seedv;

void vertex() {
	col = COLOR;
	seedv = MODEL_MATRIX[3].x * 13.7 + MODEL_MATRIX[3].z * 7.3;
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	MODELVIEW_MATRIX = MODELVIEW_MATRIX * mat4(
		vec4(length(MODEL_MATRIX[0].xyz), 0.0, 0.0, 0.0),
		vec4(0.0, length(MODEL_MATRIX[1].xyz), 0.0, 0.0),
		vec4(0.0, 0.0, length(MODEL_MATRIX[2].xyz), 0.0),
		vec4(0.0, 0.0, 0.0, 1.0));
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float soft = pow(clamp(1.0 - r, 0.0, 1.0), softness);
	float s = max(exp(-abs(p.x) * 16.0 - abs(p.y) * 2.2), exp(-abs(p.y) * 16.0 - abs(p.x) * 2.2));
	s *= 1.0 - smoothstep(0.8, 1.0, r);
	float shape = mix(soft, s, star);
	float tw = 1.0 - twinkle + twinkle * (0.5 + 0.5 * sin(cot_fx_time * 18.0 + seedv));
	ALBEDO = col.rgb * tint.rgb * energy;
	ALPHA = clamp(shape * col.a * tint.a * tw, 0.0, 1.0);
}

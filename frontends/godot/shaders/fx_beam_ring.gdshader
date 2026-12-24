// SPDX-License-Identifier: GPL-3.0-or-later
//
// The ring that opens where an ion ray lands (scripts/fx_beam_styles.gd): an electromagnetic
// pulse, a thin broken ring that grows from the point of contact and fades, with a second, fainter
// one behind it. A camera-facing quad (so it reads from any side); `phase` runs 0 to 1 over one
// ring and is the beam's own clock, so it stands still while the game's clock is held. Added;
// presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, depth_test_disabled, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(0.3, 0.95, 0.9, 1.0);
uniform float phase = 0.0;
uniform float strength = 1.0;

void vertex() {
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);
	MODELVIEW_MATRIX = MODELVIEW_MATRIX * mat4(
		vec4(length(MODEL_MATRIX[0].xyz), 0.0, 0.0, 0.0),
		vec4(0.0, length(MODEL_MATRIX[1].xyz), 0.0, 0.0),
		vec4(0.0, 0.0, length(MODEL_MATRIX[2].xyz), 0.0),
		vec4(0.0, 0.0, 0.0, 1.0));
}

float band(float r, float radius, float width) {
	float q = (r - radius) / width;
	return exp(-q * q);
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float a = atan(p.y, p.x);
	float broken = 0.55 + 0.45 * sin(a * 7.0 + phase * 11.0) * sin(a * 3.0 - phase * 5.0);
	float ring = band(r, 0.08 + 0.85 * phase, 0.035 + 0.05 * phase) * broken;
	float ring2 = band(r, 0.04 + 0.6 * phase, 0.05) * 0.35;
	float fall = (1.0 - phase) * smoothstep(0.0, 0.06, phase);
	float disc = exp(-r * r * 9.0) * (1.0 - phase) * 0.25;
	vec3 col = tint.rgb * 1.5;
	ALBEDO = col * (ring + ring2 + disc) * fall * strength;
	ALPHA = clamp((ring + ring2 + disc) * fall * strength, 0.0, 1.0) * (1.0 - smoothstep(0.9, 1.0, r));
}

// SPDX-License-Identifier: GPL-3.0-or-later
//
// A spark of an explosion (scripts/explosion_fx.gd): a thin streak along the particle's travel
// (the process material aligns the quad's Y axis to the velocity) that turns about that axis to
// face the camera. Bright at the head, tapering to nothing at the tail, so it reads as a hot
// fragment in motion and never as a rectangle. The colour ramp of the particle is HDR.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

varying vec4 col;

void vertex() {
	col = COLOR;
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	vec3 up_v = normalize((VIEW_MATRIX * vec4(MODEL_MATRIX[1].xyz, 0.0)).xyz);
	vec3 side = cross(up_v, normalize(-(VIEW_MATRIX * vec4(MODEL_MATRIX[3].xyz, 1.0)).xyz));
	float l = length(side);
	vec3 right_v = l > 0.0001 ? side / l : vec3(1.0, 0.0, 0.0);
	MODELVIEW_MATRIX = mat4(vec4(right_v * sx, 0.0), vec4(up_v * sy, 0.0),
		vec4(cross(right_v, up_v) * sx, 0.0), (VIEW_MATRIX * vec4(MODEL_MATRIX[3].xyz, 1.0)));
}

void fragment() {
	float along = 1.0 - UV.y;                 // 1 at the head, 0 at the tail
	float across = abs(UV.x * 2.0 - 1.0);
	float half_w = 0.12 + 0.88 * along;
	float body = 1.0 - smoothstep(half_w * 0.15, half_w, across);
	float shape = body * pow(along, 1.4) * (1.0 - smoothstep(0.88, 1.0, along));
	ALBEDO = col.rgb * (0.7 + 1.6 * along * along);
	ALPHA = clamp(shape * col.a, 0.0, 1.0);
}

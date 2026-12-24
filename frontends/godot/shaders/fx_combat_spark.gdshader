// SPDX-License-Identifier: GPL-3.0-or-later
//
// A spark (scripts/fx_combat.gd, GPU particles): a thin streak that follows the
// particle's velocity (the particle's Y axis, turned about itself to face the camera),
// white-hot at birth and cooling to the effect's colour as it ages and fades. Added.
// COLOR.a is the particle's remaining life from the colour ramp.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 0.7, 0.3, 1.0);
uniform float energy = 2.4;
varying vec4 col;

void vertex() {
	col = COLOR;
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	vec3 up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	vec3 side = cross(up_v, normalize(-MODELVIEW_MATRIX[3].xyz));
	float l = length(side);
	vec3 right_v = l > 0.0001 ? side / l : vec3(1.0, 0.0, 0.0);
	MODELVIEW_MATRIX = mat4(vec4(right_v, 0.0), vec4(up_v, 0.0), vec4(cross(right_v, up_v), 0.0), MODELVIEW_MATRIX[3]);
	VERTEX.xy *= vec2(sx, sy);
}

void fragment() {
	float across = 1.0 - abs(UV.x * 2.0 - 1.0);
	// UV.y runs 0 at one end of the streak to 1 at the other; the head is the bright end.
	float tail = 1.0 - UV.y;
	float shape = pow(across, 1.5) * pow(tail, 0.8);
	vec3 heat = mix(tint.rgb, vec3(1.0, 0.95, 0.85), smoothstep(0.6, 1.0, col.a));
	ALBEDO = heat * energy;
	ALPHA = clamp(shape * col.a, 0.0, 1.0);
}

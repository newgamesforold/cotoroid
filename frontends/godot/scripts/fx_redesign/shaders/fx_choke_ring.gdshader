// SPDX-License-Identifier: GPL-3.0-or-later
//
// The constricting ring of the grip family (families/_choke_ring.gd): a twisted rope of Force on a
// torus. Spiral stripes run round the tube and along the ring (both UV axes, so either mapping reads
// as a twist), `phase` (set by the script, in game time) winds them; `accent` lays a crimson strand in
// the stripes (the dark side), and `bright` is the look's own curve (close, idle, damage tick).
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;

uniform vec4 color : source_color = vec4(0.2275, 0.4196, 1.0, 1.0);
uniform vec4 rim_color : source_color = vec4(0.498, 0.651, 1.0, 1.0);
uniform vec4 accent : source_color = vec4(0.753, 0.094, 0.165, 1.0);
uniform float accent_amount = 0.0;
uniform float bright = 1.0;
uniform float phase = 0.0;
uniform float ring_stripes = 6.0;
uniform float tube_stripes = 2.0;

void fragment() {
	float w = TAU * (UV.x * ring_stripes + UV.y * tube_stripes) - phase;
	float s = 0.5 + 0.5 * sin(w);
	float s2 = 0.5 + 0.5 * sin(w * 0.5 + 1.7 + phase * 0.3);
	float facing = abs(dot(normalize(NORMAL), normalize(VIEW)));
	float rim = pow(1.0 - facing, 1.5);
	vec3 rope = color.rgb * (0.35 + 0.8 * s) + rim_color.rgb * (0.35 * rim + 0.25 * s * s);
	vec3 strand = accent.rgb * accent_amount * smoothstep(0.55, 0.95, s2) * 1.3;
	ALBEDO = (rope + strand) * bright;
}

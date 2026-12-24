// SPDX-License-Identifier: GPL-3.0-or-later
//
// A clock face on the floor (families/_affliction_parts.gd ClockRing, brief 11.4): a ring of tick
// marks round a slowed creature's feet that winds down as the effect runs out. `remaining` 0..1 is
// the share of ticks still lit (they go out clockwise, one by one); the ticks that are gone stay as
// faint ghosts, the next to go beats, and a thin hand marks the winding point. The whole ring turns
// very slowly backwards. Procedural, additive. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled, shadows_disabled;

uniform vec4 tint : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform vec4 rim_col : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform float remaining = 1.0;
uniform float ticks = 12.0;
uniform float level = 1.0;
uniform float t = 0.0;

void fragment() {
	vec2 p = (UV - 0.5) * 2.0;
	float r = length(p);
	float a = atan(p.x, -p.y) / 6.2831853 + 0.5;
	a = fract(a - t * 0.015);
	float cell = a * ticks;
	float idx = floor(cell);
	float f = fract(cell) - 0.5;
	float lit_count = remaining * ticks;
	bool major = mod(idx, 3.0) < 0.5;
	float r_in = major ? 0.74 : 0.8;
	float tick = (1.0 - smoothstep(0.07, 0.11, abs(f))) * smoothstep(r_in - 0.015, r_in, r) * (1.0 - smoothstep(0.93, 0.95, r));
	float on = step(idx + 1.0, lit_count + 0.001);
	float last = (1.0 - on) * step(idx, lit_count) ;
	float beat = 0.55 + 0.45 * sin(t * 2.4);
	float tick_val = tick * (on * 1.0 + last * beat * 1.2 + (1.0 - on) * (1.0 - last) * 0.10);
	float circle = (1.0 - smoothstep(0.0, 0.012, abs(r - 0.7))) * 0.45;
	float outer = (1.0 - smoothstep(0.0, 0.014, abs(r - 0.96))) * 0.3;
	float ang_hand = remaining;
	float da = abs(fract(a - ang_hand + 0.5) - 0.5) * r * 6.2831853;
	float hand = (1.0 - smoothstep(0.0, 0.018, da)) * step(r, 0.9) * step(0.1, r) * 0.35;
	float v = (tick_val + circle + outer + hand) * level;
	ALBEDO = mix(rim_col.rgb, tint.rgb, clamp(tick_val, 0.0, 1.0)) * v;
	ALPHA = clamp(v, 0.0, 1.0);
}

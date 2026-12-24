// SPDX-License-Identifier: GPL-3.0-or-later
//
// Force-blue body shell (gold only when a look asks for it; brief 1.2a) (families/_light_parts.gd RimShell): a fresnel rim on a capsule or a
// column, additive, with a vertical colour gradient, an optional constant fill, slow upward flow
// bands (valor) and a world-y window (clip_low / clip_high) a look moves to grow a column from the
// floor or to fade a flush bottom-up. Never a filled glowing volume unless `fill` asks for it.
shader_type spatial;
render_mode blend_add, unshaded, cull_back, depth_draw_never, fog_disabled, shadows_disabled;

uniform vec4 color_low : source_color = vec4(0.227, 0.42, 1.0, 1.0);
uniform vec4 color_high : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform float alpha = 1.0;
uniform float rim_power = 2.0;
uniform float fill = 0.0;
uniform float flow = 0.0;
uniform float flow_amount = 0.0;
uniform float time_s = 0.0;
uniform float foot_y = 0.0;
uniform float height = 1.8;
uniform float clip_low = -1000.0;
uniform float clip_high = 1000.0;
uniform float soft = 0.2;

varying float wy;

void vertex() {
	wy = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
}

void fragment() {
	float ndv = clamp(dot(normalize(NORMAL), normalize(VIEW)), 0.0, 1.0);
	float f = max(pow(1.0 - ndv, rim_power), fill);
	float h = clamp((wy - foot_y) / max(height, 0.01), 0.0, 1.0);
	float band = max(1.0 + flow_amount * sin((h * 2.5 - time_s * flow) * 6.2831853), 0.0);
	float cut = smoothstep(clip_low, clip_low + soft, wy) * (1.0 - smoothstep(clip_high - soft, clip_high, wy));
	vec3 c = mix(color_low.rgb, color_high.rgb, h);
	ALBEDO = c * f * band * cut * alpha;
}

// SPDX-License-Identifier: GPL-3.0-or-later
//
// The shell of a buff or shield aura (scripts/fx_combat_vfx.gd, kind "aura"): a soft glowing
// cocoon around a body, drawn on an ellipsoid. Bright at the rim, faintly filled, a little
// stronger near the feet, with a slow shimmer; `breathe` (0..1) swells and calms it. It has
// no lines or beads in it: that is what the spiral has. Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(0.5, 0.8, 1.0, 1.0);
uniform float strength = 1.0;
uniform float breathe = 0.5;
uniform float t = 0.0;
varying vec3 mpos;

void vertex() {
	mpos = VERTEX;
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, 1.7);
	float low = 0.6 + 0.4 * (1.0 - smoothstep(-1.0, 1.0, mpos.y));
	float shimmer = 0.88 + 0.12 * sin(mpos.y * 4.0 - t * 0.7 + sin(mpos.x * 3.0 + mpos.z * 2.5 + t * 0.35) * 1.6);
	float ends = smoothstep(-1.0, -0.8, mpos.y) * (1.0 - smoothstep(0.82, 1.0, mpos.y));
	float glow = (rim * 0.65 + 0.3) * low * shimmer * ends;
	float level = (0.78 + 0.22 * breathe) * strength;
	ALBEDO = tint.rgb * (0.9 + 0.7 * rim);
	ALPHA = clamp(glow * level, 0.0, 1.0);
}

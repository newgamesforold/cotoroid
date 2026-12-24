// SPDX-License-Identifier: GPL-3.0-or-later
//
// The lagging afterimage of a slowed body (families/_affliction_parts.gd GhostShell, brief 11.4):
// a twin of the creature's own meshes offset by `lag` (a world-space vector, set each frame from the
// body's recent motion: it trails behind), drawn as a faint pale-blue glow (a fresnel rim, a thin
// fill and slow horizontal banding like a smeared frame) so the part that peeks out beside the body
// reads as a second, late copy. Additive via premultiplied blending (alpha 0). Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;

uniform vec4 tint : source_color = vec4(0.5, 0.62, 0.95, 1.0);
uniform vec3 lag = vec3(0.0);
uniform float level = 1.0;
uniform float grow = 0.006;
uniform float rim_pow = 1.6;
uniform float fill = 0.35;
uniform float t = 0.0;

varying float world_y;

void vertex() {
	vec3 local_lag = mat3(inverse(MODEL_MATRIX)) * lag;
	VERTEX += NORMAL * grow + local_lag;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, rim_pow);
	float bands = 0.8 + 0.2 * sin(world_y * 38.0 - t * 1.1);
	float glow = (fill + rim * 0.9) * bands * level;
	ALBEDO = tint.rgb * glow;
	ALPHA = 0.0;
}

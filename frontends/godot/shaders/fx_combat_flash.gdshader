// SPDX-License-Identifier: GPL-3.0-or-later
//
// A muzzle, impact or blade flash (scripts/fx_combat.gd): a camera-facing quad with a
// star of spikes around a hot core, turned by a random angle per flash so no two look
// alike. `progress` runs 0 to 1 over the flash's life (the effect's clock, so it
// freezes with a held game). Added, unshaded; the scene's glow blooms the core.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 0.8, 0.4, 1.0);
uniform float progress = 0.0;
uniform float angle = 0.0;           // radians, random per flash
uniform float rays = 4.0;
uniform float energy = 2.6;

void vertex() {
	float sx = length(MODEL_MATRIX[0].xyz);
	float sy = length(MODEL_MATRIX[1].xyz);
	mat4 world = mat4(normalize(INV_VIEW_MATRIX[0]), normalize(INV_VIEW_MATRIX[1]), normalize(INV_VIEW_MATRIX[2]), MODEL_MATRIX[3]);
	VERTEX.xy *= vec2(sx, sy);
	MODELVIEW_MATRIX = VIEW_MATRIX * world;
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float swell = 0.5 + 0.5 * (1.0 - pow(1.0 - progress, 3.0));
	p /= swell;
	float r = length(p);
	float a = atan(p.y, p.x) + angle;
	float spike = pow(abs(cos(a * rays * 0.5)), 10.0) * exp(-r * 3.2);
	// A thinner second set of spikes, turned a little, so the star is never regular.
	float spike2 = pow(abs(cos(a * rays * 0.5 + 0.9)), 22.0) * exp(-r * 4.5) * 0.6;
	float core = exp(-r * r * 12.0);
	float edge = 1.0 - smoothstep(0.75, 1.0, r);
	float life = pow(clamp(1.0 - progress, 0.0, 1.0), 1.5);
	float i = (spike + spike2 + core * 1.5) * edge * life;
	vec3 hue = tint.rgb / max(max(tint.r, tint.g), max(tint.b, 0.001));
	ALBEDO = mix(hue, vec3(1.0), clamp(core * 1.2, 0.0, 1.0)) * energy;
	ALPHA = clamp(i, 0.0, 1.0);
}

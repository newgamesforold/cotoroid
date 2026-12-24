// SPDX-License-Identifier: GPL-3.0-or-later
//
// One thin filament crawling over the ground (scripts/fx_grenade_families.gd, the ion grenade): a
// ribbon whose UV.x runs along its length. `progress` 0..1 moves a short bright head along it; the
// tail dims behind. Additive, unlit. It is a crawling creeper, not a forked lightning bolt.
// Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(0.3, 0.95, 0.9, 1.0);
uniform float progress = 0.0;
uniform float strength = 1.0;
uniform float seed = 0.0;

void fragment() {
	float head = progress * 1.25;
	float behind = head - UV.x;
	float body = step(0.0, behind) * exp(-behind * 6.0);
	float tip = exp(-pow((UV.x - head) * 14.0, 2.0)) * 1.6;
	float across = 1.0 - abs(UV.y * 2.0 - 1.0);
	float flick = 0.7 + 0.3 * sin(UV.x * 60.0 + seed + progress * 40.0);
	float fade = 1.0 - smoothstep(0.7, 1.0, progress);
	float v = (body + tip) * across * across * flick * fade * strength;
	ALBEDO = tint.rgb * v;
	ALPHA = clamp(v, 0.0, 1.0);
}

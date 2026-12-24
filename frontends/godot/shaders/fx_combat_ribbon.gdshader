// SPDX-License-Identifier: GPL-3.0-or-later
//
// One strand of the helix of a spiral Force effect (scripts/fx_combat_vfx.gd, kind "spiral"):
// a thin ribbon winding round the body, UV.x along it (feet to head), UV.y across. A bright
// bead runs up it and leaves a short tail; the ribbon is dim between the beads and fades at
// both ends. `t` is the effect's clock. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(0.6, 0.8, 1.0, 1.0);
uniform float t = 0.0;
uniform float strength = 1.0;
uniform float beads = 2.0;
uniform float offset = 0.0;

void fragment() {
	float across = abs(UV.y * 2.0 - 1.0);
	float edge = 1.0 - smoothstep(0.25, 1.0, across);
	float ends = smoothstep(0.0, 0.14, UV.x) * (1.0 - smoothstep(0.8, 1.0, UV.x));
	float run = fract(UV.x * beads - t * 0.8 + offset);
	float bead = exp(-run * 6.0);
	float a = edge * ends * (0.3 + 0.9 * bead);
	ALBEDO = tint.rgb * (1.1 + 2.2 * bead) * strength;
	ALPHA = clamp(a * strength, 0.0, 1.0);
}

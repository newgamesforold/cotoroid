// SPDX-License-Identifier: GPL-3.0-or-later
//
// A blaster bolt's body (scripts/fx_combat.gd), second pass, a material overlay of the same
// mesh as fx_combat_bolt_core.gdshader: the same bar inflated, drawn blended as a narrow
// halo in a deeper shade of the weapon's colour, only outside the core (it never covers
// the core). Being darker rather than lighter, it holds on a bright wall and still reads in
// the dark. Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_mix, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 0.2, 0.1, 1.0);
uniform float body_length = 1.0;
uniform float width = 0.1;
uniform float spread = 2.0;          // how much wider the halo is than the core
uniform float strength = 0.9;
uniform float seed = 0.0;
uniform float taper = 0.15;
varying float along;

void vertex() {
	along = clamp(0.5 - VERTEX.y, 0.0, 1.0);
	float ring = sqrt(max(0.25 - VERTEX.y * VERTEX.y, 1e-6));
	vec2 dir = VERTEX.xz / ring;
	float e = clamp(min(along, 1.0 - along) / taper, 0.0, 1.0);
	float prof = pow(e, 0.65);
	float wobble = 1.0 + 0.035 * sin(along * 23.0 + seed * 6.3) + 0.025 * sin(along * 57.0 + seed * 2.1);
	float radius = width * 0.5 * spread * prof * wobble;
	VERTEX = vec3(dir.x * radius, dir.y * radius, -VERTEX.y * body_length);
	NORMAL = normalize(vec3(dir, 0.0));
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float s = sqrt(max(1.0 - facing * facing, 0.0));   // 0 on the axis, 1 at the edge
	float inner = 1.0 / spread;
	float ring = smoothstep(inner - 0.04, inner + 0.12, s) * (1.0 - smoothstep(0.55, 1.0, s));
	vec3 hue = tint.rgb / max(max(tint.r, tint.g), max(tint.b, 0.001));
	ALBEDO = hue * 0.85;
	ALPHA = clamp(ring * strength * tint.a, 0.0, 1.0);
}

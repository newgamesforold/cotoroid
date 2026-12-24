// SPDX-License-Identifier: GPL-3.0-or-later
//
// A small solid thrown by a grenade (scripts/fx_grenade_families.gd): an ice shard (stretched, cold
// rim) or a blob of goo (round, warm rim). Unlit, so it costs nothing per light; the colour and its
// fade come from the particle (HDR ramp), the edge glow from a fresnel rim. Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, fog_disabled;

uniform vec3 stretch = vec3(1.0);
uniform vec4 rim_tint : source_color = vec4(0.7, 0.9, 1.0, 1.0);
uniform float rim_power = 2.2;

varying vec4 col;

void vertex() {
	VERTEX *= stretch;
	col = COLOR;
}

void fragment() {
	float f = pow(1.0 - clamp(dot(normalize(NORMAL), normalize(VIEW)), 0.0, 1.0), rim_power);
	ALBEDO = col.rgb + rim_tint.rgb * f * 0.9;
	ALPHA = col.a;
}

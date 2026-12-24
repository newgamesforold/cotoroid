// SPDX-License-Identifier: GPL-3.0-or-later
//
// A flat ring that spreads along the ground (scripts/fx_grenade_families.gd): the shock of a stun or
// thermal grenade, the pulses of a sonic one, the cold edge of a cryoban. `pulses` rings follow one
// another, `gap` apart in progress; `crackle` breaks the ring into flickering arcs. Additive, unlit, no
// post effect. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0);
uniform float progress = 0.0;      // 0..1 over the ring's life
uniform float pulses = 1.0;        // 1..6 rings
uniform float gap = 0.12;          // progress between one pulse's start and the next
uniform float thickness = 0.09;    // of the plane's radius
uniform float crackle = 0.0;       // 0..1
uniform float seed = 0.0;

float hash12(vec2 p) {
	vec3 p3 = fract(vec3(p.xyx) * 0.1031);
	p3 += dot(p3, p3.yzx + 33.33);
	return fract((p3.x + p3.y) * p3.z);
}

void fragment() {
	vec2 p = UV * 2.0 - 1.0;
	float r = length(p);
	float a = atan(p.y, p.x);
	float sum = 0.0;
	float span = max(1.0 - (pulses - 1.0) * gap, 0.2);
	for (int k = 0; k < 6; k++) {
		if (float(k) >= pulses) {
			break;
		}
		float q = clamp((progress - float(k) * gap) / span, 0.0, 1.0);
		if (q <= 0.0 || q >= 1.0) {
			continue;
		}
		float rr = 0.96 * (1.0 - pow(1.0 - q, 2.2));
		float d = abs(r - rr) / (thickness * (0.6 + 0.8 * q));
		float band = 1.0 - smoothstep(0.0, 1.0, d);
		float trail = smoothstep(rr - 0.3, rr, r) * step(r, rr) * 0.18;
		float fade = pow(1.0 - q, 1.5) * smoothstep(0.0, 0.05, q);
		sum += (band + trail) * fade;
	}
	float n = hash12(vec2(floor(a * 9.0 + seed), floor(progress * 36.0)));
	sum *= mix(1.0, 0.25 + 1.5 * n, crackle);
	sum *= 1.0 - smoothstep(0.92, 1.0, r);
	ALBEDO = tint.rgb * sum;
	ALPHA = clamp(sum * tint.a, 0.0, 1.0);
}

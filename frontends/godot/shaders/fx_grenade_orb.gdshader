// SPDX-License-Identifier: GPL-3.0-or-later
//
// An energy sphere (scripts/fx_grenade_families.gd): the white-blue flash of a cryoban, the crackling
// cyan sphere of an ion grenade, the plasma glow, the shell of a sonic pulse. A bright rim (fresnel), a
// soft body, and with `crackle` thin arcs that run over the surface and move with the age. With
// `bands` the rim breaks into moving shells. Additive, unlit. Presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0);
uniform float strength = 1.0;
uniform float crackle = 0.0;
uniform float bands = 0.0;
uniform float age = 0.0;
uniform float seed = 0.0;

varying vec3 obj;

float hash13(vec3 p3) {
	p3 = fract(p3 * 0.1031);
	p3 += dot(p3, p3.zyx + 31.32);
	return fract((p3.x + p3.y) * p3.z);
}

float vnoise3(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);
	return mix(
		mix(mix(hash13(i), hash13(i + vec3(1.0, 0.0, 0.0)), f.x), mix(hash13(i + vec3(0.0, 1.0, 0.0)), hash13(i + vec3(1.0, 1.0, 0.0)), f.x), f.y),
		mix(mix(hash13(i + vec3(0.0, 0.0, 1.0)), hash13(i + vec3(1.0, 0.0, 1.0)), f.x), mix(hash13(i + vec3(0.0, 1.0, 1.0)), hash13(i + vec3(1.0, 1.0, 1.0)), f.x), f.y),
		f.z);
}

void vertex() {
	obj = VERTEX;
}

void fragment() {
	float fres = pow(1.0 - clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0), 1.6);
	float shell = bands > 0.5 ? 0.35 + 0.65 * smoothstep(0.2, 0.9, 0.5 + 0.5 * sin(fres * bands - age * 22.0)) : 1.0;
	float n = vnoise3(obj * 3.2 + vec3(age * 2.6, -age * 1.7, seed));
	float arcs = exp(-pow((n - 0.5) * 11.0, 2.0)) * crackle;
	float body = 0.28 + 1.3 * fres;
	vec3 c = tint.rgb * strength * (body * shell + arcs * 2.6);
	ALBEDO = c;
	ALPHA = clamp(strength * (0.22 + 0.8 * fres) * shell + arcs * strength, 0.0, 1.0);
}

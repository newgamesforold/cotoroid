// SPDX-License-Identifier: GPL-3.0-or-later
//
// The body of a script beam that is not lightning (scripts/fx_beam_styles.gd): one quad from
// the source (UV.y = 0) to the target (UV.y = 1) that turns about its own axis to face the
// camera, so it reads as a stream from any side. `mode` picks the look: 0 flame (a cone that
// widens and rolls, white-yellow core to orange to dark red), 1 cold ray (a bright core in a
// frosty halo), 2 ion ray (separate packets and thin corkscrew filaments, no core), 3 stun ray (drawn by
// fx_beam_tube.gdshader on a tube instead; this mode draws nothing), 4 drain (a faint red ribbon that flows back to
// the source). `t` is the beam's own clock (stands still while the game's clock is held), so
// nothing here reads TIME. Added; presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform int mode = 0;
uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
uniform float t = 0.0;
uniform float strength = 1.0;
uniform float reach = 5.0;
// How much of the drain thread shows (the wisps carry the drain; 1 is the plain faint ribbon).
uniform float thread = 1.0;

void vertex() {
	vec3 c = (MODELVIEW_MATRIX * vec4(0.0, 0.0, VERTEX.z, 1.0)).xyz;
	vec3 ax = (MODELVIEW_MATRIX * vec4(0.0, 0.0, 1.0, 0.0)).xyz;
	vec3 sd = cross(ax, c);
	float l = length(sd);
	sd = l > 0.00001 ? sd / l : vec3(1.0, 0.0, 0.0);
	float w = length(MODELVIEW_MATRIX[0].xyz);
	POSITION = PROJECTION_MATRIX * vec4(c + sd * VERTEX.x * w, 1.0);
}

float hash(float n) {
	return fract(sin(n * 127.1) * 43758.5453);
}

float gauss(float x, float w) {
	float q = x / w;
	return exp(-q * q);
}

void fragment() {
	float a = UV.x * 2.0 - 1.0;
	float y = UV.y;
	float ends = smoothstep(0.0, 0.03, y) * (1.0 - smoothstep(0.96, 1.0, y));
	vec3 col = vec3(1.0);
	float d = 0.0;
	if (mode == 0) {
		float hw = mix(0.1, 1.0, pow(y, 0.7));
		float wob = sin(y * 11.0 - t * 16.0 + sin(a * 4.0 + t * 5.0) * 2.2) * 0.5 + sin(y * 23.0 - t * 27.0 + a * 6.0) * 0.25;
		float dd = abs(a) / hw + wob * 0.18 * (0.3 + y);
		float body = 1.0 - smoothstep(0.35, 1.0, dd);
		float fade = smoothstep(0.0, 0.05, y) * (1.0 - smoothstep(0.7, 1.0, y));
		d = body * fade * (0.9 - 0.3 * y);
		ends = 1.0;
		float heat = clamp(1.0 - dd * 0.9 - y * 0.75 + wob * 0.15, 0.0, 1.0);
		col = mix(vec3(0.5, 0.07, 0.03), vec3(2.0, 0.7, 0.1), smoothstep(0.1, 0.5, heat));
		col = mix(col, vec3(3.0, 2.4, 1.2), smoothstep(0.5, 0.9, heat));
	} else if (mode == 1) {
		float core = gauss(a, 0.16);
		float halo = gauss(a, 0.55) * (0.25 + 0.15 * sin(y * 28.0 - t * 9.0 + a * 3.0));
		float frost = (0.5 + 0.5 * sin(y * 60.0 - t * 14.0)) * gauss(a, 0.3) * 0.3;
		d = clamp(core + halo + frost, 0.0, 1.0);
		col = mix(vec3(0.45, 0.8, 1.2), vec3(1.6, 2.0, 2.2), core);
	} else if (mode == 2) {
		// Ion: separate energy packets travelling along a straight line, thin filaments
		// corkscrewing round it, no white core (the colour is the tint).
		float ym = y * reach;
		float s = ym / 0.6 - t * 3.4;
		float cell = floor(s);
		float f = fract(s);
		float amp = 0.55 + 0.45 * hash(cell + 7.0);
		float px = (f - 0.5 + (hash(cell) - 0.5) * 0.25) / 0.2;
		float packet = exp(-px * px) * amp * gauss(a, 0.2);
		float fil = 0.0;
		for (int k = 0; k < 3; k++) {
			float ph = ym * 5.2 - t * 8.0 + float(k) * 2.094;
			float depth = 0.55 + 0.45 * cos(ph);
			fil += gauss(a - 0.5 * sin(ph), 0.06) * depth;
		}
		float haze = gauss(a, 0.5) * 0.07;
		d = clamp(packet * 1.1 + fil * 0.55 + haze, 0.0, 1.0);
		col = vec3(1.0 + packet * 0.6);
	} else if (mode == 3) {
		d = 0.0;
	} else {
		float flow = 0.5 + 0.5 * sin(y * reach * 3.0 + t * 8.0);
		float core = gauss(a, 0.2) * (0.25 + 0.4 * flow);
		float halo = gauss(a, 0.5) * 0.12;
		d = clamp((core + halo) * 0.9, 0.0, 1.0) * thread;
		col = vec3(1.0, 0.05, 0.08);
	}

	ALBEDO = col * tint.rgb * strength;
	ALPHA = clamp(d * ends * tint.a, 0.0, 1.0);
}

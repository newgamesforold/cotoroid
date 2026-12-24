// SPDX-License-Identifier: GPL-3.0-or-later
//
// Resistance lattice (families/_light_parts.gd Lattice, brief 2.10): thin Voronoi cell lines on a
// sphere round the body (3D cells on the unit direction, edges where the two nearest feature points
// are equally far), with the feature points as faint nodes. Lit by a front that sweeps down in world
// y (`sweep_y`, a glow trailing behind it) and by a patch round a hit point (`hit_pos`, `hit`).
// Nothing else is drawn: idle, the sphere is hidden by its look.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled, shadows_disabled;

uniform vec4 line_color : source_color = vec4(0.62, 0.94, 1.0, 1.0);
uniform vec4 node_color : source_color = vec4(0.5, 0.65, 1.0, 1.0);
uniform float node_amount = 0.0;
uniform float alpha = 1.0;
uniform float sweep_y = 1000.0;
uniform float sweep_tail = 0.3;
uniform vec3 hit_pos = vec3(0.0);
uniform float hit = 0.0;
uniform float hit_radius = 0.5;
uniform float cells = 3.2;
uniform float seed = 0.0;

varying vec3 opos;
varying vec3 wpos;

vec3 lat_hash(vec3 p) {
	p = vec3(dot(p, vec3(127.1, 311.7, 74.7)), dot(p, vec3(269.5, 183.3, 246.1)), dot(p, vec3(113.5, 271.9, 124.6)));
	return fract(sin(p) * 43758.5453123);
}

void vertex() {
	opos = VERTEX;
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

void fragment() {
	vec3 p = normalize(opos) * cells + vec3(seed);
	vec3 ip = floor(p);
	vec3 fp = fract(p);
	float d1 = 8.0;
	float d2 = 8.0;
	for (int k = -1; k <= 1; k++) {
		for (int j = -1; j <= 1; j++) {
			for (int i = -1; i <= 1; i++) {
				vec3 g = vec3(float(i), float(j), float(k));
				vec3 r = g + lat_hash(ip + g) - fp;
				float d = dot(r, r);
				if (d < d1) {
					d2 = d1;
					d1 = d;
				} else if (d < d2) {
					d2 = d;
				}
			}
		}
	}
	float edge = sqrt(d2) - sqrt(d1);
	float line = 1.0 - smoothstep(0.0, 0.1, edge);
	float node = 1.0 - smoothstep(0.0, 0.14, sqrt(d1));
	float dy = wpos.y - sweep_y;
	float sw = (dy > 0.0 ? exp(-dy / sweep_tail) : 0.0) * smoothstep(-0.05, 0.0, dy);
	vec3 hv = wpos - hit_pos;
	float hp = hit * exp(-dot(hv, hv) / (hit_radius * hit_radius));
	float lit = max(sw, hp);
	ALBEDO = (line_color.rgb * line + node_color.rgb * node * node_amount) * lit * alpha;
}

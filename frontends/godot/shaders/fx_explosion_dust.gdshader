// SPDX-License-Identifier: GPL-3.0-or-later
//
// The low ring of dust an explosion pushes out along the floor (scripts/explosion_fx.gd): a thin,
// ragged torus of dust that spreads and thins, raymarched like the fireball
// (shaders/fx_explosion_volume.gdshader) on a flattened bounding sphere. Its noise is stretched with
// the ring as it grows, so the pattern flows outward and nothing flickers. It is not a flat disc: it
// has a height, ragged edges and varies in density along the ring. Presentation only.
shader_type spatial;
render_mode unshaded, cull_front, depth_test_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;

uniform vec3 radii = vec3(2.0, 0.5, 2.0);       // the bounding ellipsoid, centred on the floor point
uniform vec4 ring = vec4(1.0, 0.4, 0.4, 0.0);   // x ring radius, y half width, z height (metres), w amount
uniform float age = 0.0;
uniform float seed = 0.0;
uniform float glow = 0.0;                       // 0..1: the warm light of the fireball on the dust
uniform vec4 tint = vec4(0.25, 0.23, 0.21, 1.0);
uniform int steps = 20;
uniform int octaves = 3;

varying vec3 wpos;

float hash13(vec3 p3) {
	p3 = fract(p3 * 0.1031);
	p3 += dot(p3, p3.zyx + 31.32);
	return fract((p3.x + p3.y) * p3.z);
}

float vnoise(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
	return mix(
		mix(mix(hash13(i), hash13(i + vec3(1.0, 0.0, 0.0)), f.x), mix(hash13(i + vec3(0.0, 1.0, 0.0)), hash13(i + vec3(1.0, 1.0, 0.0)), f.x), f.y),
		mix(mix(hash13(i + vec3(0.0, 0.0, 1.0)), hash13(i + vec3(1.0, 0.0, 1.0)), f.x), mix(hash13(i + vec3(0.0, 1.0, 1.0)), hash13(i + vec3(1.0, 1.0, 1.0)), f.x), f.y),
		f.z);
}

const mat3 TURN = mat3(vec3(0.00, 0.80, 0.60), vec3(-0.80, 0.36, -0.48), vec3(-0.60, -0.48, 0.64));

float fbm(vec3 p) {
	float a = 0.5;
	float sum = 0.0;
	float norm = 0.0;
	for (int i = 0; i < 3; i++) {
		if (i >= octaves) {
			break;
		}
		sum += a * vnoise(p);
		norm += a;
		p = TURN * p * 2.03 + vec3(17.1, 3.7, 9.2);
		a *= 0.5;
	}
	return sum / norm;
}

void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

void fragment() {
	vec3 centre = MODEL_MATRIX[3].xyz;            // the floor point
	vec3 ro = CAMERA_POSITION_WORLD - centre;
	vec3 rd = normalize(wpos - CAMERA_POSITION_WORLD);
	// the ray in the ellipsoid's own unit space
	vec3 o = ro / radii;
	vec3 d = rd / radii;
	float a2 = dot(d, d);
	float b = dot(o, d);
	float h = b * b - a2 * (dot(o, o) - 1.0);
	if (h < 0.0 || ring.w < 0.001) {
		discard;
	}
	h = sqrt(h);
	float t0 = max((-b - h) / a2, 0.0);
	float t1 = (-b + h) / a2;
	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 sv = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	vec3 scene_w = (INV_VIEW_MATRIX * vec4(sv.xyz / sv.w, 1.0)).xyz - centre;
	float t_scene = dot(scene_w - ro, rd);
	t1 = min(t1, t_scene);
	if (t1 <= t0) {
		discard;
	}
	float ds = (t1 - t0) / float(steps);
	float jit = fract(52.9829189 * fract(dot(FRAGCOORD.xy, vec2(0.06711056, 0.00583715))));
	float rr = max(ring.x, 0.05);
	vec3 acc = vec3(0.0);
	float trans = 1.0;
	for (int i = 0; i < 48; i++) {
		if (i >= steps || trans < 0.02) {
			break;
		}
		float t = t0 + (float(i) + jit) * ds;
		vec3 q = ro + rd * t;
		float rad = length(q.xz);
		float radial = exp(-pow((rad - rr) / max(ring.y, 0.05), 2.0));
		float up = q.y / ring.z;
		float vert = smoothstep(-0.05, 0.12, up) * (1.0 - smoothstep(0.1, 1.0, up));
		if (radial * vert < 0.01) {
			continue;
		}
		// the noise is carried out with the ring: its pattern stretches as the ring grows
		vec3 np = vec3(q.x / rr, q.y / ring.z * 0.55, q.z / rr) * 2.2 + vec3(seed, seed * 0.3, seed * 0.7) + vec3(0.0, -age * 0.15, 0.0);
		float n = fbm(np * 2.0);
		float dens = radial * vert * smoothstep(0.42, 0.80, n + 0.2 * radial);
		float k = dens * ring.w * 3.2 / ring.z;
		if (k < 0.001) {
			continue;
		}
		float a = 1.0 - exp(-k * ds);
		vec3 col = tint.rgb * (0.55 + 0.6 * n + 0.25 * up);
		col += vec3(0.7, 0.28, 0.06) * glow * radial * 0.04;
		acc += trans * a * col;
		trans *= 1.0 - a;
	}
	ALBEDO = acc;
	ALPHA = clamp(1.0 - trans, 0.0, 1.0);
}

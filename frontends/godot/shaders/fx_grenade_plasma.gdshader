// SPDX-License-Identifier: GPL-3.0-or-later
//
// The plasma grenade's fireball (scripts/fx_grenade_families.gd): a copy of fx_explosion_volume.gdshader
// whose temperature ramp runs through blue, violet and blue-white instead of orange and yellow. Keep the
// march and the uniforms in step with the original; only heat_colour and the smoke's fire light differ.
//
// The body of an explosion (scripts/explosion_fx.gd): one raymarched volume that holds the
// fireball and the smoke that grows out of it, drawn on a bounding sphere the script sizes and
// moves each frame. Presentation only.
//
// Why a volume and not puffs: the fireball must be one coherent body that boils and cools, not a
// heap of separate sprites, and every part of it must be steady from frame to frame. Nothing here
// uses a particle's position or number as a seed: the noise is a function of the sample's place in
// the cloud and of `age`, which moves it a little each frame, so the picture drifts and never jitters.
//
// The fireball has a temperature: it is hottest in the middle and in the young core, falls from the
// outside in as `age` grows, and is read through a ramp (white-yellow, yellow, orange, deep red, dark).
// Where it is cold it is dark smoke. The smoke is a second, bigger cloud that rises out of the
// fireball, darker than the fire, lit a little from above and from below by the fire's glow, and
// eroded by noise as it thins. Both are marched together so their order in depth is right.
//
// The output is premultiplied: `ALBEDO` is the light the cloud emits (HDR, the scene glow blooms
// it) and `ALPHA` is how much of the picture behind it the cloud hides, so hot fire adds light and
// cold smoke only covers.
shader_type spatial;
render_mode unshaded, cull_front, depth_test_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;

uniform vec3 bound_c = vec3(0.0);        // where the bounding sphere sits, metres from the explosion's floor point (the node is its own origin)
uniform float age = 0.0;                  // seconds since the detonation
uniform vec4 fire = vec4(0.0, 1.0, 0.0, 1.0);    // xyz centre (metres from origin), w radius
uniform vec4 smoke = vec4(0.0, 1.0, 0.0, 0.0);   // the same for the smoke
uniform vec4 amount = vec4(1.0, 0.0, 0.0, 0.0);  // x fire density, y smoke density, z core strength, w core radius (metres)
uniform vec4 smoke_tint : source_color = vec4(0.1, 0.09, 0.085, 1.0);
uniform float seed = 0.0;
uniform float thin = 0.0;                 // 0..1: how far the smoke has eroded
uniform int steps = 28;
uniform int octaves = 3;
uniform float soft = 0.45;                // metres over which the cloud melts into a surface it meets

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

// Each octave is turned, so the lattice of the noise never lines up into visible blocks.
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

// The sum of octaves clusters around one half; stretch it so a cloud has real lumps and gaps.
float stretch(float n) {
	return clamp((n - 0.5) * 2.5 + 0.5, 0.0, 1.0);
}

// Temperature (about 0 to 1.4) to the light the cloud gives out.
vec3 heat_colour(float t) {
	vec3 c = mix(vec3(0.010, 0.010, 0.030), vec3(0.060, 0.020, 0.30), smoothstep(0.06, 0.30, t));
	c = mix(c, vec3(0.35, 0.10, 1.30), smoothstep(0.26, 0.52, t));
	c = mix(c, vec3(0.55, 0.40, 2.60), smoothstep(0.48, 0.78, t));
	c = mix(c, vec3(1.40, 1.30, 3.40), smoothstep(0.76, 1.05, t));
	c = mix(c, vec3(4.20, 4.40, 5.60), smoothstep(1.02, 1.35, t));
	return c;
}

// The two ends of the ray inside a sphere (x > y when it misses).
vec2 sphere_span(vec3 ro, vec3 rd, vec3 c, float r) {
	vec3 oc = ro - c;
	float b = dot(oc, rd);
	float h = b * b - (dot(oc, oc) - r * r);
	if (h < 0.0 || r <= 0.0) {
		return vec2(1.0, -1.0);
	}
	h = sqrt(h);
	return vec2(-b - h, -b + h);
}

void vertex() {
	wpos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
}

void fragment() {
	vec3 origin = MODEL_MATRIX[3].xyz - bound_c;
	vec3 cam = CAMERA_POSITION_WORLD - origin;
	vec3 rd = normalize(wpos - CAMERA_POSITION_WORLD);
	vec3 fc = fire.xyz;
	vec3 sc = smoke.xyz;
	float fr = fire.w;
	float sr = smoke.w;
	float fire_on = amount.x > 0.001 ? 1.0 : 0.0;
	float smoke_on = (amount.y > 0.001 && sr > 0.001) ? 1.0 : 0.0;
	vec2 fs = sphere_span(cam, rd, fc, fr * fire_on);
	vec2 ss = sphere_span(cam, rd, sc, sr * smoke_on);
	float t0 = min(fs.x, ss.x);
	float t1 = max(fs.y, ss.y);
	if (t1 <= t0) {
		discard;
	}
	// Stop at the nearest surface in the way, and begin in front of the camera.
	float depth = texture(depth_tex, SCREEN_UV).r;
	vec4 sv = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	vec3 scene_w = (INV_VIEW_MATRIX * vec4(sv.xyz / sv.w, 1.0)).xyz - origin;
	float t_scene = dot(scene_w - cam, rd);
	t0 = max(t0, 0.0);
	t1 = min(t1, t_scene);
	if (t1 <= t0) {
		discard;
	}
	float ds = (t1 - t0) / float(steps);
	float jit = fract(52.9829189 * fract(dot(FRAGCOORD.xy, vec2(0.06711056, 0.00583715))));

	float agen = clamp(age / 0.95, 0.0, 1.0);
	float base_t = 0.88 - 1.0 * pow(agen, 1.0);
	float glow_now = max(0.0, 1.0 - age * 1.1);
	vec3 acc = vec3(0.0);
	float trans = 1.0;
	for (int i = 0; i < 64; i++) {
		if (i >= steps || trans < 0.02) {
			break;
		}
		float t = t0 + (float(i) + jit) * ds;
		vec3 p = cam + rd * t;
		float near_surface = smoothstep(0.0, 1.0, clamp((t_scene - t) / max(soft, 0.01), 0.0, 1.0));
		// the fireball
		float kf = 0.0;
		float temp = 0.0;
		// The shape sits inside the bounding radius with room to spare, and its surface is pushed about by
		// a slow noise, so the outline is lumpy and never a sphere.
		vec3 d = (p - fc) / (fr * 0.84);
		if (fire_on > 0.5 && length(p - fc) < fr) {
			vec3 np = d * 2.1 + vec3(0.0, -age * 0.45, 0.0) + vec3(seed, seed * 0.37, seed * 0.71);
			vec3 push = vec3(vnoise(np * 0.55 + 1.7), vnoise(np * 0.55 + 5.3), vnoise(np * 0.55 + 8.9)) - 0.5;
			float r = length(d + push * 0.7);
			float warp = vnoise(np * 0.7 + 4.0) - 0.5;
			float n = stretch(fbm(np + warp * 0.9));
			float env = 1.0 - smoothstep(0.30, 1.0, r);
			float dn = smoothstep(0.10, 0.55, env + (n - 0.5) * 0.95);
			dn *= smoothstep(-0.05, 0.30, p.y / fr) * (1.0 - smoothstep(0.7, 1.0, r));
			kf = dn * 4.2 * amount.x * near_surface / fr;
			float nt = mix(stretch(vnoise(np * 0.5 + 11.0)), n, 0.3);   // the heat varies on a coarser scale than the density: no aliasing
			temp = base_t - 0.7 * pow(r, 1.4) * (0.25 + agen) + (nt - 0.5) * 1.9 * (0.3 + agen);
			float core = 1.0 - smoothstep(0.0, max(amount.w / fr, 0.05), r);
			temp += 1.1 * amount.z * core;
		}
		// the smoke
		float ks = 0.0;
		vec3 e = (p - sc) / (sr * 0.84 * vec3(1.0, 1.15, 1.0));
		float r2 = 2.0;
		if (smoke_on > 0.5 && length(p - sc) < sr) {
			vec3 np = e * 2.6 + vec3(0.0, -age * 0.22, 0.0) + vec3(seed * 0.53, seed * 0.19, seed);
			vec3 push2 = vec3(vnoise(np * 0.5 + 2.1), vnoise(np * 0.5 + 6.7), vnoise(np * 0.5 + 3.3)) - 0.5;
			r2 = length(e + push2 * 0.8);
			float warp = vnoise(np * 0.6 + 9.0) - 0.5;
			float n = stretch(fbm(np + warp * 1.1));
			float env = 1.0 - smoothstep(0.25, 1.0, r2);
			float dn = smoothstep(0.10 + 0.5 * thin, 0.42 + 0.3 * thin, env + (n - 0.5) * 1.1);
			dn *= smoothstep(-0.05, 0.25, p.y / sr) * (1.0 - smoothstep(0.65, 1.0, r2));
			ks = dn * 2.6 * amount.y * near_surface / sr;
		}
		float k = kf + ks;
		if (k < 0.0005) {
			continue;
		}
		float a = 1.0 - exp(-k * ds);
		// what the fire gives out; cold fire is dark smoke
		vec3 col_f = heat_colour(temp);
		// the smoke: dark, lighter on top, warmed from below by the fire that is still burning
		vec3 sm = smoke_tint.rgb * (0.45 + 0.75 * smoothstep(-0.9, 1.0, e.y));
		float near_fire = smoothstep(1.9, 0.5, length(p - fc) / max(fr, 0.01)) * glow_now;
		sm += vec3(0.10, 0.08, 0.50) * near_fire * 0.2;
		float wf = kf / k;
		vec3 col = mix(sm, col_f, wf);
		acc += trans * a * col;
		trans *= 1.0 - a;
	}
	ALBEDO = acc;
	ALPHA = clamp(1.0 - trans, 0.0, 1.0);
}

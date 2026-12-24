// SPDX-License-Identifier: GPL-3.0-or-later
//
// Body shell v2 (effects redesign.md section 3, module M1).
// The twin of the creature's own meshes, as shaders/status_body.gdshader draws it, with:
//   * a fresnel rim (rim_gain, rim_pow) and an optional inner "heart" colour toward the middle;
//   * a world-space anchor mask (mask_lo..mask_hi, metres, softened by mask_soft) so a look sits on
//     its body part (head, throat, chest, legs); set every frame by scripts/status_look.gd from the
//     head hook and the feet;
//   * a noise dissolve (`dissolve` 0..1 is how much of the body shows; `dissolve_dir` +1 sweeps up
//     from the feet and shrinks back from the top, -1 the other way), with a bright edge;
//   * a tick pulse (`flare` 0..1: the level goes from idle to pulse_to), a slow breath;
//   * patterns by `mode`.
// Premultiplied blending as the first shell: rgb is the light added, alpha the part of the picture
// taken away (the dark layer: ink, poison veins).
//
//   mode 0  veins     faint veins that creep (poison, quiet looks, rooted legs)
//   mode 1  facets    crystal cells, flat shaded, a bright band sliding down every band_period s (stasis)
//   mode 2  rings     three thin rings sliding down the body and small arcs between them (stun)
//   mode 3  ripple    soft rings travelling along the body (sleep, slow, haste)
//   mode 4  band      a band round the chest (band_y, band_h half height) with turning stripes (Force hold)
//   mode 5  tendrils  thin vertical strands that hang and fall (fear; dark layer = ink)
//   mode 6  static    screen-noise flicker (psychic static)
//   mode 7  streaks   soft light streaks flowing up the body (Force barriers)
//
// Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;

uniform vec4 tint : source_color = vec4(0.23, 0.42, 1.0, 1.0);
uniform vec4 heart : source_color = vec4(1.0, 0.85, 0.54, 0.0);   // alpha: how much of it shows toward the middle
uniform vec4 edge_tint : source_color = vec4(0.0, 0.0, 0.0, 0.0); // alpha: how far the rim turns to this
uniform vec4 dark_colour : source_color = vec4(0.02, 0.04, 0.01, 1.0);
uniform int mode = 0;
uniform float grow = 0.012;       // metres along the normals
uniform float rim_gain = 0.75;
uniform float rim_pow = 2.2;
uniform float idle = 0.35;        // level while it idles (1 = the older shell's peak)
uniform float breath = 0.3;       // depth of the slow swell
uniform float pulse_hz = 0.3;
uniform float pulse_to = 0.7;     // level at the top of a tick pulse
uniform float strength = 1.0;
uniform float veins = 1.0;        // how strong the pattern is
uniform float creep = 0.12;       // pattern speed: positive up, negative down
uniform float fill = 0.0;         // glow over the whole surface
uniform float jumps = 8.0;        // arcs and static: new patterns a second
uniform float dark = 0.0;         // how strongly the dark layer darkens what is behind
uniform float dark_y = 0.0;       // veins: the dark layer starts at this world height (0: everywhere)
uniform float mask_lo = -1000.0;  // anchor: shows from here up ...
uniform float mask_hi = 1000.0;   // ... to here (world metres)
uniform float mask_soft = 0.15;
uniform float body_y0 = 0.0;      // world height of the feet
uniform float body_h = 1.8;       // the body's height
uniform float dissolve = 1.0;     // 0..1 how much shows
uniform float dissolve_dir = 1.0;
uniform float band_y = 1.2;       // mode 4: the band's world height and half height
uniform float band_h = 0.1;
uniform float turns = 0.5;        // mode 4: turns a second
uniform float band_period = 3.0;  // mode 1: seconds between bands
uniform float cell = 7.0;         // mode 1: cells per metre
uniform float flare = 0.0;
uniform float t = 0.0;
varying vec3 mpos;
varying float world_y;

void vertex() {
	mpos = VERTEX;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
	VERTEX += NORMAL * grow;
}

float hash(vec3 p) {
	p = fract(p * 0.3183099 + 0.1);
	p *= 17.0;
	return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

float noise(vec3 x) {
	vec3 i = floor(x);
	vec3 f = fract(x);
	f = f * f * (3.0 - 2.0 * f);
	return mix(mix(mix(hash(i), hash(i + vec3(1, 0, 0)), f.x),
			mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x), f.y),
		mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x),
			mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}

// Distance gap between the nearest and second nearest cell point (the crystal facets); the id of
// the nearest cell comes back in `cid`.
float facets(vec3 p, out float cid) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	float d1 = 8.0;
	float d2 = 8.0;
	cid = 0.0;
	for (int z = -1; z <= 1; z++) {
		for (int y = -1; y <= 1; y++) {
			for (int x = -1; x <= 1; x++) {
				vec3 g = vec3(float(x), float(y), float(z));
				vec3 o = vec3(hash(i + g), hash(i + g + 19.1), hash(i + g + 47.7));
				float d = length(g + o - f);
				if (d < d1) {
					d2 = d1;
					d1 = d;
					cid = hash(i + g + 5.3);
				} else if (d < d2) {
					d2 = d;
				}
			}
		}
	}
	return d2 - d1;
}

// Returns the glowing pattern in x and the dark (ink) layer in y, both 0..1.
vec2 pattern(float h, float rim, vec2 frag) {
	if (mode == 1) {
		float cid;
		float gap = facets(mpos * cell, cid);
		float edge = 1.0 - smoothstep(0.0, 0.08, gap);
		// Flat shading: each facet its own brightness.
		float flat_shade = 0.25 + 0.5 * cid;
		float pos = 1.0 - fract(t / max(band_period, 0.1));
		float band = exp(-(h - pos) * (h - pos) / 0.0049);
		return vec2(edge * 0.55 + flat_shade * 0.3 + band * 0.55, 0.0);
	}
	if (mode == 2) {
		float acc = 0.0;
		float closeness = 0.0;
		for (int k = 0; k < 3; k++) {
			float ph = fract(-t * 0.6 / max(body_h, 0.5) + float(k) / 3.0);
			float d = abs(h - ph);
			acc += exp(-pow(d / 0.03, 2.0));
			closeness += exp(-pow(d / 0.1, 2.0));
		}
		float step_t = floor(t * jumps);
		vec3 q = mpos * 6.0 + vec3(step_t * 1.7, step_t * 3.1, step_t * 2.3);
		float n = noise(q) * 0.7 + noise(q * 2.3) * 0.3;
		float arc = pow(1.0 - abs(n * 2.0 - 1.0), 14.0);
		float on = step(0.35, hash(vec3(step_t, 3.7, 1.3)));
		return vec2(acc * 0.9 + arc * closeness * (0.4 + 0.6 * on) * 1.4, 0.0);
	}
	if (mode == 3) {
		float rings = sin(mpos.y * 14.0 - t * creep * 20.0) * 0.5 + 0.5;
		return vec2(smoothstep(0.75, 1.0, rings) * 0.7, 0.0);
	}
	if (mode == 4) {
		float bm = 1.0 - smoothstep(band_h * 0.55, max(band_h, 0.02), abs(world_y - band_y));
		float ang = atan(mpos.x, mpos.z);
		float stripes = smoothstep(0.45, 1.0, sin(ang * 3.0 - t * turns * 6.2831853 + mpos.y * 6.0) * 0.5 + 0.5);
		float br = noise(mpos * 9.0 + vec3(0.0, -t * 0.3, 0.0));
		return vec2(bm * (0.45 + 0.55 * stripes * (0.5 + 0.5 * br)), 0.0);
	}
	if (mode == 5) {
		// Strands stretched along y that fall (a negative creep).
		vec3 q = vec3(mpos.x * 13.0, mpos.y * 2.0 - t * creep * 3.0, mpos.z * 13.0);
		float n = noise(q) * 0.7 + noise(q * 2.1 + 3.7) * 0.3;
		float line = smoothstep(0.52, 0.6, n) * (1.0 - smoothstep(0.6, 0.72, n));
		float vq = noise(mpos * 6.0 + vec3(0.0, -t * creep * 4.0, 0.0));
		float vein = smoothstep(0.58, 0.72, vq) * (1.0 - smoothstep(0.72, 0.86, vq));
		return vec2(vein * 0.8, line);
	}
	if (mode == 6) {
		vec2 cellp = floor(frag / 3.0);
		float f = floor(t * jumps);
		float n = hash(vec3(cellp, f));
		float scan = 0.6 + 0.4 * hash(vec3(floor(frag.y / 2.0), f, 9.1));
		return vec2(step(0.72, n) * scan, 0.0);
	}
	if (mode == 7) {
		// Soft light streaks flowing up, 4 per metre round the body.
		vec3 q = vec3(mpos.x * 9.0, mpos.y * 2.2 - t * creep * 2.2, mpos.z * 9.0);
		float n = noise(q) * 0.7 + noise(q * 2.0 + 5.1) * 0.3;
		return vec2(smoothstep(0.5, 0.78, n), 0.0);
	}
	// veins
	vec3 q = mpos * 6.0 + vec3(0.0, -t * creep * 6.0, 0.0);
	float n = noise(q) * 0.65 + noise(q * 2.1 + 7.3) * 0.35;
	return vec2(smoothstep(0.58, 0.72, n) * (1.0 - smoothstep(0.72, 0.86, n)), 0.0);
}

// Thin dark veins, finer than the glowing ones, that seep along the body with `creep`.
float dark_veins(float body_y) {
	vec3 q = mpos * 9.0 + vec3(3.1, -t * creep * 9.0, 5.7);
	float n = noise(q) * 0.6 + noise(q * 2.2 + 11.0) * 0.4;
	float line = smoothstep(0.42, 0.49, n) * (1.0 - smoothstep(0.49, 0.58, n));
	float from_chest = dark_y > 0.0 ? 1.0 - smoothstep(dark_y - 0.1, dark_y + 0.2, body_y) : 1.0;
	return line * from_chest;
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, rim_pow);
	float h = clamp((world_y - body_y0) / max(body_h, 0.1), 0.0, 1.0);

	// Anchor.
	float am = smoothstep(mask_lo - mask_soft, mask_lo, world_y) * (1.0 - smoothstep(mask_hi, mask_hi + mask_soft, world_y));
	// Dissolve: the front sweeps from the feet (dir +1) or the top (dir -1).
	float u = dissolve_dir > 0.0 ? h : 1.0 - h;
	float front = dissolve * 1.5 - 0.25;
	float dn = noise(mpos * 8.0 + vec3(0.0, 3.3, 0.0));
	float edge = front - u + (dn - 0.5) * 0.3;
	float pres = smoothstep(0.0, 0.08, edge);
	float rim_edge = pres * (1.0 - smoothstep(0.08, 0.22, edge));

	float beat = sin(t * 6.2831853 * pulse_hz);
	float level = idle * (1.0 + breath * beat);
	level = mix(level, pulse_to, clamp(flare, 0.0, 1.0)) * strength;

	vec2 pat = pattern(h, rim, FRAGCOORD.xy);
	float band_clip = 1.0;
	if (mode == 4) {
		band_clip = 1.0 - smoothstep(band_h, band_h + 0.05, abs(world_y - band_y));
	}
	float glow = (rim * rim_gain + pat.x * veins * 0.35 + fill * 0.18 + flare * 0.1) * am * band_clip;
	vec3 col = mix(tint.rgb, heart.rgb, clamp(heart.a * (1.0 - rim) * facing, 0.0, 1.0));
	col = mix(col, edge_tint.rgb, clamp(edge_tint.a * rim * 1.5, 0.0, 1.0));
	// 2.4: the gain that makes idle 1.0 as bright as the older shell at its peak.
	float add_a = clamp(glow * level * 2.4, 0.0, 1.0) * pres;
	vec3 light = col * (0.8 + 0.6 * rim + 0.5 * flare) * add_a;
	// The dissolve's edge: a bright seam where the body appears or goes.
	light += mix(col, heart.rgb, 0.3) * rim_edge * 0.55 * am * strength * (0.4 + rim);

	float d = 0.0;
	if (dark > 0.0) {
		float layer = mode == 5 ? pat.y : dark_veins(world_y);
		d = clamp(dark * layer * (0.75 + 0.25 * beat) * am * pres, 0.0, 0.9);
	}
	ALBEDO = light + dark_colour.rgb * d;
	ALPHA = d;
}

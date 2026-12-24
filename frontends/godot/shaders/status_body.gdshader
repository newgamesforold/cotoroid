// SPDX-License-Identifier: GPL-3.0-or-later
//
// The body shell of a status look (scripts/status_look.gd, ADR-0026 amendment 29): the creature's
// own meshes drawn again a hair larger and unlit. A soft rim in the look's colour, a pattern by
// `mode`, a slow pulse, and a brief flare (`flare` 0..1) when the condition bites (a poison tick).
// Never fully covers the body: the creature stays readable underneath.
//
// Premultiplied blending: the shell adds light (rgb, as before) and can also darken what is behind
// it (`dark` > 0 draws a layer of dark_colour veins). With dark = 0 the alpha is 0 and the shell is
// purely additive, exactly as the older additive shell was.
//
// Direction rule, every mode: a positive `creep` moves the pattern UP the body, a negative one DOWN.
// Looks that hold or sap a creature flow down (stasis, sleep, slow, poison, weakened, rooted); looks
// that lift or strengthen it flow up (haste, strengthened).
//
//   mode 0  veins    faint veins that creep along the body (poison, fear, the quiet looks)
//   mode 1  frost    crystal facets with a bright band that slides along the body (stasis)
//   mode 2  crackle  thin arcs that jump about several times a second (stun, psychic static)
//   mode 3  ripple   soft horizontal rings that travel along the body (sleep, slow, haste)
//   mode 4  spiral   a double helix band that turns round the body (Force hold)
//
// mask_from/mask_to (WORLD-space metres (set each frame by status_look.gd from the body's head hook); 0/0 = off) fade the whole shell out below
// mask_from (psychic static: the head only). dark_y (0 = off, world metres) is the height of the chest: the dark
// veins start there and thicken downward.
//
// Presentation only.
shader_type spatial;
render_mode unshaded, cull_back, depth_draw_never, blend_premul_alpha, fog_disabled, shadows_disabled;

uniform vec4 tint : source_color = vec4(0.45, 1.0, 0.25, 1.0);
uniform vec4 edge_tint : source_color = vec4(0.0, 0.0, 0.0, 0.0); // alpha: how far the rim turns to this colour
uniform vec4 dark_colour : source_color = vec4(0.02, 0.04, 0.01, 1.0);
uniform int mode = 0;
uniform float strength = 1.0;
uniform float grow = 0.012;      // metres along the normals
uniform float pulse_hz = 0.7;
uniform float veins = 1.0;       // 0: rim only
uniform float creep = 0.12;      // how fast the pattern moves, units a second (positive up, negative down)
uniform float fill = 0.0;        // 0..1: glow over the whole surface, not only the rim
uniform float jumps = 12.0;      // crackle: new arcs a second
uniform float dark = 0.0;        // 0..1: how strongly the dark veins darken what is behind
uniform float dark_y = 0.0;      // chest height the dark veins start from (0: everywhere)
uniform float mask_from = 0.0;
uniform float mask_to = 0.0;
uniform float flare = 0.0;
uniform float t = 0.0;
varying vec3 mpos;
varying float world_y;   // the vertex height in world metres (post-skinning, before the shell grows)

void vertex() {
	mpos = VERTEX;
	world_y = (MODEL_MATRIX * vec4(VERTEX, 1.0)).y;
	VERTEX += NORMAL * grow;
}

// A cheap value noise (no texture).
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

// Distance to the nearest cell edge of a 3D cellular pattern (the crystal facets).
float facets(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	float d1 = 8.0;
	float d2 = 8.0;
	for (int z = -1; z <= 1; z++) {
		for (int y = -1; y <= 1; y++) {
			for (int x = -1; x <= 1; x++) {
				vec3 g = vec3(float(x), float(y), float(z));
				vec3 o = vec3(hash(i + g), hash(i + g + 19.1), hash(i + g + 47.7));
				float d = length(g + o - f);
				if (d < d1) {
					d2 = d1;
					d1 = d;
				} else if (d < d2) {
					d2 = d;
				}
			}
		}
	}
	return d2 - d1;
}

float pattern(float rim) {
	if (mode == 1) {
		float edge = 1.0 - smoothstep(0.0, 0.08, facets(mpos * 7.0));
		// Phase y*k - t*creep: positive creep climbs, negative slides down.
		float band = smoothstep(0.85, 1.0, sin(mpos.y * 3.0 - t * creep * 6.0) * 0.5 + 0.5);
		return edge * 0.55 + band * 0.45;
	}
	if (mode == 2) {
		float step_t = floor(t * jumps);
		vec3 q = mpos * 5.0 + vec3(step_t * 1.7, step_t * 3.1, step_t * 2.3);
		float n = noise(q) * 0.7 + noise(q * 2.3) * 0.3;
		float arc = pow(1.0 - abs(n * 2.0 - 1.0), 14.0);
		float on = step(0.35, hash(vec3(step_t, 3.7, 1.3)));
		return arc * (0.4 + 0.6 * on) * 1.6;
	}
	if (mode == 3) {
		float rings = sin(mpos.y * 14.0 - t * creep * 20.0) * 0.5 + 0.5;
		return smoothstep(0.75, 1.0, rings) * 0.7;
	}
	if (mode == 4) {
		// Two arms of a helix: the phase mixes the angle round the vertical axis with the height, so the
		// band turns round the body (and, a little, climbs it). Noise breaks it up so it is not a stripe.
		float ang = atan(mpos.x, mpos.z);
		float ph = ang * 2.0 + mpos.y * 4.0 - t * creep * 6.0;
		float band = smoothstep(0.55, 1.0, sin(ph) * 0.5 + 0.5);
		float br = noise(mpos * 9.0 + vec3(0.0, -t * 0.3, 0.0));
		return band * (0.5 + 0.5 * br);
	}
	// Positive creep moves the veins up: the sample point is shifted down by t*creep.
	vec3 q = mpos * 6.0 + vec3(0.0, -t * creep * 6.0, 0.0);
	float n = noise(q) * 0.65 + noise(q * 2.1 + 7.3) * 0.35;
	return smoothstep(0.58, 0.72, n) * (1.0 - smoothstep(0.72, 0.86, n));
}

// Thin dark veins, finer than the glowing ones, that seep along the body with `creep`.
float dark_veins(float body_y) {
	vec3 q = mpos * 9.0 + vec3(3.1, -t * creep * 9.0, 5.7);
	float n = noise(q) * 0.6 + noise(q * 2.2 + 11.0) * 0.4;
	float line = smoothstep(0.42, 0.49, n) * (1.0 - smoothstep(0.49, 0.58, n));
	// From the chest down; above the chest nothing.
	float from_chest = dark_y > 0.0 ? 1.0 - smoothstep(dark_y - 0.1, dark_y + 0.2, body_y) : 1.0;
	return line * from_chest;
}

void fragment() {
	float facing = clamp(abs(dot(normalize(NORMAL), normalize(VIEW))), 0.0, 1.0);
	float rim = pow(1.0 - facing, 2.2);
	float beat = 0.6 + 0.4 * sin(t * 6.2831853 * pulse_hz);
	float level = (0.55 + 0.45 * beat) * strength + flare * 1.2;
	float body_y = world_y;
	float hmask = mask_to > mask_from ? smoothstep(mask_from, mask_to, body_y) : 1.0;
	float glow = (rim * 0.75 + pattern(rim) * veins * 0.35 + fill * 0.18 + flare * 0.12) * hmask;
	vec3 col = tint.rgb;
	col = mix(col, edge_tint.rgb, clamp(edge_tint.a * rim * 1.5, 0.0, 1.0));
	float add_a = clamp(glow * level, 0.0, 1.0);
	// Premultiplied: rgb is the added light, alpha the part of the background taken away.
	vec3 light = col * (0.8 + 0.6 * rim + 0.6 * flare) * add_a;
	float d = 0.0;
	if (dark > 0.0) {
		d = clamp(dark * dark_veins(body_y) * (0.7 + 0.3 * beat) * hmask, 0.0, 0.9);
	}
	ALBEDO = light + dark_colour.rgb * d;
	ALPHA = d;
}

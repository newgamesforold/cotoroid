// SPDX-License-Identifier: GPL-3.0-or-later
//
// M7 hex shield: hexagon cells, cyan, additive, on a
// sphere round the chest or (body mode) on twins of the holder's own meshes grown
// off the body, so the shield wraps the body. In body mode the cells are laid out in the holder's
// frame (`frame`: world to a point at mid-body, turning with the body), wrapped round its upright axis. Cell edges at low alpha, a fresnel rim, a scan line from the bottom to
// the top, a 1 % twinkle, the raise (cells lighting out from the emitter), up to four hit
// ripples (the cells round the struck point light and fall back in 0.25 s) and the cascade
// collapse (cells drop out in a random order, top to bottom). Presentation only; the node
// (scripts/fx_redesign/fx_hex_shield.gd) writes every uniform and owns every clock.
shader_type spatial;
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, fog_disabled;

uniform vec4 tint : source_color = vec4(0.28, 0.88, 1.0, 1.0);
uniform float cell_scale = 11.1;      // 1 / cell size in metres (0.09 m; denser for an all-damage shield)
uniform float edge_alpha = 0.1;       // cell edge alpha at idle
uniform float rim_alpha = 0.3;
uniform float clip_y = -0.95;         // object-space height below which nothing is drawn (above the floor)
uniform float radius = 0.85;
uniform float t = 0.0;                // idle clock, seconds
uniform float raise = 1.0;            // 0..1 progress; 1 = fully up
uniform vec3 emitter = vec3(0.0, -0.3, 0.4);
uniform float collapse = 0.0;         // 0..1 progress; 1 = every cell gone
uniform float scan_on = 1.0;          // tier 3 and up: scan line and twinkle
uniform float wave_on = 0.0;          // tier 4: the hex ripple travels across the whole sphere
uniform float intensity = 1.3;        // HDR multiplier on the cyan
uniform vec4 hit0 = vec4(0.0, 0.0, 0.0, -1.0);   // xyz object space, w age in seconds (< 0: none)
uniform vec4 hit1 = vec4(0.0, 0.0, 0.0, -1.0);
uniform vec4 hit2 = vec4(0.0, 0.0, 0.0, -1.0);
uniform vec4 hit3 = vec4(0.0, 0.0, 0.0, -1.0);
uniform float body_mode = 0.0;        // 1: drawn on the body's twins (frame, grow, wrap); 0: the sphere
uniform mat4 frame = mat4(1.0);       // body mode: world to the holder's mid-body frame
uniform float grow = 0.035;           // body mode: metres the twins stand off the body
uniform float wrap_r = 0.2;           // body mode: radius (m) the cells wrap round the upright axis at
uniform float contact_on = 1.0;       // the soft fade where the sphere meets what is behind it
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;

varying vec3 lp;
varying vec3 ln;

float h21(vec2 p) {
	p = fract(p * vec2(123.34, 456.21));
	p += dot(p, p + 45.32);
	return fract(p.x * p.y);
}

// (edge distance in cell units, cell id) of the pointy-topped hex grid at p.
vec3 hexcell(vec2 p) {
	const vec2 s = vec2(1.0, 1.7320508);
	vec4 hc = floor(vec4(p, p - vec2(0.5, 1.0)) / s.xyxy) + 0.5;
	vec4 h = vec4(p - hc.xy * s, p - (hc.zw + 0.5) * s);
	vec4 r = dot(h.xy, h.xy) < dot(h.zw, h.zw) ? vec4(h.xy, hc.xy) : vec4(h.zw, hc.zw + 0.5);
	vec2 a = abs(r.xy);
	float d = max(dot(a, vec2(0.5, 0.8660254)), a.x);
	return vec3(0.5 - d, r.z * 3.1 + r.w * 7.7, r.w);
}

vec2 hit_amount(vec4 h, vec3 p) {
	if (h.w < 0.0) {
		return vec2(0.0);
	}
	float d = distance(p, h.xyz);
	float glow = (1.0 - smoothstep(0.18, 0.35, d)) * exp(-h.w / 0.1);
	float q = (d - h.w * 2.2) / 0.12;
	float ring = wave_on * exp(-q * q) * (1.0 - smoothstep(0.0, 0.6, h.w));
	return vec2(glow, ring);
}

void vertex() {
	if (body_mode > 0.5) {
		VERTEX += NORMAL * grow;
		lp = (frame * (MODEL_MATRIX * vec4(VERTEX, 1.0))).xyz;
		ln = normalize(mat3(frame) * (mat3(MODEL_MATRIX) * NORMAL));
	} else {
		lp = VERTEX;
		ln = normalize(VERTEX);
	}
}

void fragment() {
	if (lp.y < clip_y) {
		discard;
	}
	vec3 an = abs(normalize(ln));
	vec2 uv = an.x > an.y && an.x > an.z ? lp.yz : (an.y > an.z ? lp.xz : lp.xy);
	float axis = an.x > an.y && an.x > an.z ? 1.0 : (an.y > an.z ? 2.0 : 3.0);
	if (body_mode > 0.5 && an.y < 0.8) {
		// Round the body: one grid wrapped about the upright axis (a seam only at the back).
		uv = vec2(atan(lp.x, lp.z) * wrap_r, lp.y);
		axis = 4.0;
	}
	vec3 hx = hexcell(uv * cell_scale);
	float line = 1.0 - smoothstep(0.0, 0.07, hx.x);
	float cid = h21(vec2(hx.y, hx.z + axis * 17.0));

	// Raise: the cells light in a ripple out from the emitter, with an electric hum flicker.
	float vis = 1.0;
	if (raise < 1.0) {
		float reach = raise * (2.0 * radius + 0.3);
		vis = 1.0 - smoothstep(reach - 0.25, reach, distance(lp, emitter));
		vis *= 1.0 - 0.7 * step(0.5, fract(raise * 3.0));
	}
	// Collapse: cells drop out in a random cascade, top to bottom.
	float order = 0.5 * (1.0 - (lp.y / radius * 0.5 + 0.5)) + 0.5 * cid;
	float gone = step(collapse, order) ;
	float going = 1.0 - smoothstep(0.0, 0.06, order - collapse);
	float live = collapse <= 0.0 ? 1.0 : gone;

	float ndv = abs(dot(normalize(NORMAL), normalize(VIEW)));
	float rim = pow(1.0 - ndv, 2.5);
	float scan_pos = mix(-radius, radius, fract(t / 1.5));
	float sb = (lp.y - scan_pos) / 0.05;
	float scan = scan_on * exp(-sb * sb);
	float twinkle = scan_on * step(h21(vec2(cid * 91.7, floor(t * 6.0))), 0.01);

	vec2 hh = hit_amount(hit0, lp) + hit_amount(hit1, lp) + hit_amount(hit2, lp) + hit_amount(hit3, lp);
	float soak = clamp(hh.x, 0.0, 1.0);
	float spread = clamp(hh.y, 0.0, 1.0);

	float a = line * edge_alpha + rim * rim_alpha * (1.0 - collapse) + scan * 0.25 + twinkle * 0.35;
	a += (soak * (0.35 + 0.45 * line) + spread * (0.12 + 0.3 * line));
	a += going * collapse * (0.3 + 0.4 * line);
	a *= vis * live;

	// Soft contact where the sphere meets the body behind it.
	float depth = textureLod(depth_tex, SCREEN_UV, 0.0).r;
	vec4 upos = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);
	float behind = VERTEX.z - upos.z / upos.w;
	a *= mix(1.0, smoothstep(0.0, 0.1, behind), contact_on);

	ALBEDO = tint.rgb * intensity;
	ALPHA = clamp(a, 0.0, 1.0);
}

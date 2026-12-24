// SPDX-License-Identifier: GPL-3.0-or-later
//
// The body of a stun ray (scripts/fx_beam_styles.gd): a thin open tube round the beam's axis, so
// it is a volume seen from any angle, not a flat strip. Pulses run along it at uneven spacing and
// uneven brightness (each cell of the train has its own place, width, strength and speed, from a
// hash), and each pulse is a set of patches that twist round the axis, with a faint counter-
// rotating shimmer over the whole length and a bright rim at the silhouette. UV.x runs round the
// tube, UV.y from the source (0) to the target (1). `t` is the beam's own clock (stands still
// while the game's clock is held). Added; presentation only.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;

uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
uniform float t = 0.0;
uniform float strength = 1.0;
uniform float reach = 5.0;
// The pulse train's two body colours (linear, HDR). The defaults are the original blue; the redesign
// (scripts/fx_beam_styles.gd) sets them from the palette token stun_white.
uniform vec3 body_cool = vec3(0.45, 0.78, 1.4);
uniform vec3 body_hot = vec3(1.7, 2.0, 2.5);

float hash(float n) {
	return fract(sin(n * 127.1) * 43758.5453);
}

void fragment() {
	float y = UV.y;
	float ang = UV.x * 6.2831853;
	float ym = y * reach;
	float ends = smoothstep(0.0, 0.05, y) * (1.0 - smoothstep(0.93, 1.0, y));
	// Pulses travel source -> target only: the travel is a slow steady drift plus a bounded wobble
	// whose slope never reaches zero (1.1 +- 0.55), so no pulse ever stands or runs backwards.
	float travel = t * 1.1 + 0.4 * sin(t * 0.7) + 0.15 * sin(t * 1.9 + 1.0);
	float s = ym / 0.75 - travel;
	float cell = floor(s);
	float f = fract(s);
	float amp = pow(hash(cell * 1.3 + 4.0), 2.0) * 1.4;
	float centre = 0.15 + 0.7 * hash(cell + 11.0);
	float wid = 0.05 + 0.13 * hash(cell + 23.0);
	float q = (f - centre) / wid;
	float pulse = exp(-q * q) * amp;
	// The patches of a pulse twist round the axis, each cell at its own rate and sense.
	float sense = hash(cell + 31.0) > 0.5 ? 1.0 : -1.0;
	float tw = ang * 2.0 + ym * 1.9 * sense - t * (1.5 + 1.5 * hash(cell + 41.0)) * sense;
	float sector = 0.3 + 0.7 * pow(0.5 + 0.5 * sin(tw), 2.0);
	float shim = (0.5 + 0.5 * sin(ang * 3.0 - ym * 3.3 + t * 4.0 + sin(t * 1.5) * 1.6))
		* (0.5 + 0.5 * sin(ym * 9.0 - t * 5.0 + ang));
	float thread = 0.05 + 0.05 * sin(ym * 20.0 - t * 8.0 + ang * 4.0);
	float rim = 1.0 - abs(dot(normalize(NORMAL), normalize(VIEW)));
	float body = pulse * sector + 0.16 * shim + thread;
	body *= 0.45 + 1.1 * rim;
	vec3 col = mix(body_cool, body_hot, clamp(pulse, 0.0, 1.0));
	ALBEDO = col * tint.rgb * strength * clamp(body, 0.0, 1.6);
	ALPHA = clamp(body * ends * tint.a, 0.0, 1.0);
}

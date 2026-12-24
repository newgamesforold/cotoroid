// SPDX-License-Identifier: GPL-3.0-or-later
//
// A lightsaber blade (scripts/fx_combat_saber.gd), the body pass, in place of the model's own
// additive material: the blade's own texture, added, so the blade has the original's width and
// its saturated colour. The one thing it adds is the white-hot core: where the texture is near
// white it carries HDR energy above 1, so the scene's glow blooms a bright core and the colour of
// the shoulders stays untouched (an earlier version whitened the shoulders as well and the blade
// came out pale). Added (premultiplied with no alpha, so a transparent view keeps its
// alpha), unshaded, double sided.
//
// The blade strips of a model are flat, all in one plane (length, width, no thickness): the
// original engine turns them to face the camera. Drawn fixed they showed their edge and their ends,
// a star when the blade pointed at the camera. A strip the script has measured
// (`strip_half` set) is drawn instead as a capsule of light round the blade's centre line:
//   vertex    the strip's corners are placed in view space round the centre line's two ends, a
//             radius out to the sides and past each end, so the quad covers the capsule from any
//             angle (end on it is a square round the blade's point);
//   fragment  the distance from the view ray to the centre line picks the texture's own colour
//             across the strip (the texture is sampled on its across line, centre to edge), so a
//             side view is the original's strip and an end view is a round glow, never a star.
// The centre line stops a half width short of the strip's ends, so the round caps end where the
// strip did. A mesh the script did not measure draws its texture as it is.
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, blend_premul_alpha, fog_disabled;

uniform sampler2D blade_tex : source_color, filter_linear_mipmap, repeat_enable;
uniform bool use_tex = true;
uniform vec4 tint : source_color = vec4(0.3, 0.55, 1.0, 1.0);
uniform float core_boost = 0.3;     // HDR energy added at the white core
uniform float core_from = 0.92;     // the texture's brightest value from which the core starts
uniform float plane_cap = 0.34;     // most one plane adds to a channel: three planes overlap at the middle, so their sum stops at 1
// The strip, in the mesh's own space (scripts/fx_combat_saber.gd `_face_camera`): its centre, the
// unit axes along its length and across its width, half its length and half its width (zero: not
// measured, drawn as it is).
uniform vec3 strip_centre = vec3(0.0);
uniform vec3 strip_axis = vec3(0.0, 1.0, 0.0);
uniform vec3 strip_width = vec3(1.0, 0.0, 0.0);
uniform vec2 strip_half = vec2(0.0);
// The texture's across line: the UV at the strip's centre line and the UV step to its edge.
uniform vec2 across_mid = vec2(0.5, 0.5);
uniform vec2 across_edge = vec2(0.5, 0.0);

varying vec3 seg_a;
varying vec3 seg_b;
varying float seg_r;

void vertex() {
	if (strip_half.y > 0.0) {
		vec3 p = VERTEX - strip_centre;
		float t = clamp(dot(p, strip_axis) / strip_half.x, -1.0, 1.0);
		float s = clamp(dot(p, strip_width) / strip_half.y, -1.0, 1.0);
		float inner = max(strip_half.x - strip_half.y, 0.0);
		// The centre line's ends and the radius, in view space.
		mat4 mv = VIEW_MATRIX * MODEL_MATRIX;
		vec3 a = (mv * vec4(strip_centre - strip_axis * inner, 1.0)).xyz;
		vec3 b = (mv * vec4(strip_centre + strip_axis * inner, 1.0)).xyz;
		float r = length((mv * vec4(strip_width * strip_half.y, 0.0)).xyz);
		seg_a = a;
		seg_b = b;
		seg_r = r;
		vec2 d = b.xy - a.xy;
		vec2 along = dot(d, d) > 1e-12 ? normalize(d) : vec2(0.0, 1.0);
		vec2 side = vec2(-along.y, along.x);
				vec3 at = mix(a, b, t * 0.5 + 0.5);
		// Stretched a radius past each end in proportion, so every triangle of the strip, not only its
		// last row, covers the capsule's round ends.
		vec3 view_pos = at + vec3(side * s * r + along * t * r, 0.0);
		VERTEX = (inverse(mv) * vec4(view_pos, 1.0)).xyz;
	} else {
		seg_r = 0.0;
	}
}

// The distance from the ray (origin `o`, unit direction `dir`) to the segment a..b.
float ray_segment(vec3 o, vec3 dir, vec3 a, vec3 b) {
	vec3 ab = b - a;
	vec3 ao = a - o;
	float ab2 = dot(ab, ab);
	float abd = dot(ab, dir);
	float denom = ab2 - abd * abd;
	float t = 0.0;
	if (denom > 1e-10) {
		t = clamp((dot(ab, dir) * dot(ao, dir) - dot(ab, ao)) / denom, 0.0, 1.0);
	}
	vec3 q = a + ab * t;
	float along_ray = max(dot(q - o, dir), 0.0);
	return length(o + dir * along_ray - q);
}

void fragment() {
	vec2 uv = UV;
	float inside = 1.0;
	if (seg_r > 0.0) {
		// VERTEX is the fragment's view-space position; the camera is at the origin.
		float dist = ray_segment(vec3(0.0), normalize(VERTEX), seg_a, seg_b) / seg_r;
		inside = 1.0 - smoothstep(0.92, 1.0, dist);
		uv = across_mid + across_edge * min(dist, 1.0);
	}
	vec3 base = tint.rgb;
	float lum = 1.0;
	if (use_tex) {
		vec4 t = texture(blade_tex, uv);
		base = t.rgb;
		lum = max(t.r, max(t.g, t.b));
	}
	float hot = smoothstep(core_from, 1.0, lum);
	// The original adds its planes in a display-range buffer where every channel stops at 1. Unclamped, a
	// saturated core (a gold blade's yellow) sums to several times 1 and the scene's bloom spreads that
	// colour over the blade's red edge (orange where the original is red). Each plane stops at its share.
	ALBEDO = (min(base, vec3(plane_cap)) + vec3(1.0) * hot * core_boost) * inside;
	// Premultiplied with no alpha is a pure add of the colour, as blend_add with alpha 1, but it leaves
	// the target's alpha alone: blend_add adds the alpha as well, so in a transparent view (the inventory
	// model, inv_model_view.gd) the planes' dark texels turned opaque black.
	ALPHA = 0.0;
}

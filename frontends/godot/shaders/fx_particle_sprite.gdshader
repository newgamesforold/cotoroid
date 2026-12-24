// SPDX-License-Identifier: GPL-3.0-or-later
//
// The modern draw of the sprites of `single` emitters (scripts/emitters.gd: one quad per
// emitter, thousands in some models, batched into MultiMeshes), swapped in for the original's
// shader from tier 1 up (scripts/fx_particles.gd). The same quad, modes, flipbook frame, colour
// and size as the original's `_SPRITE_SHADER`, so placement is unchanged, plus:
// * Soft edges: the alpha fades where the quad meets a surface (the depth texture), and near
//   the camera.
// * GLOW (the emitter's `lighten` blend, or a bright small sprite): HDR, so the scene's glow
//   blooms it (tier 2 and up), a steady boost (nothing in the data asks a glow to pulse), and a fade with
//   distance, longer for bigger sprites, so far glows cost no fill. The sprites' count stays
//   cheap: they are still one MultiMesh draw per texture.
// * CARD (an alpha-cut card: crowds, birds, foliage): the alpha is cut, not blended, so cards
//   write depth and need no sorting; with MSAA the edge is smoothed by alpha-to-coverage; the
//   card sways a little at its top, out of phase between neighbours.
// One text, built into variants by the script, which puts defines in front of it: BATCHED (the
// colour is the MultiMesh instance colour, the size and frame offset are its custom data; else
// instance uniforms), ADDITIVE, CARD. Presentation only.
shader_type spatial;

global uniform float cot_fx_tier;
#include "res://shaders/fx_time.gdshaderinc"

#ifdef ADDITIVE
render_mode unshaded, cull_disabled, depth_draw_never, blend_add, fog_disabled;
#elif defined(CARD)
render_mode unshaded, cull_disabled, depth_draw_opaque, alpha_to_coverage;
#else
render_mode unshaded, cull_disabled, depth_draw_never, blend_mix;
#endif

uniform sampler2D tex : source_color, filter_linear;
uniform sampler2D depth_tex : hint_depth_texture, repeat_disable, filter_nearest;
uniform vec4 frame = vec4(1.0, 1.0, 0.0, 0.0);
uniform int mode = 0;
uniform float soft = 0.4;
// A flipbook that plays: how many frames from the one `frame` names, and how many a second (0: still).
uniform vec2 flip = vec2(1.0, 0.0);

#ifdef BATCHED
varying vec4 v_tint;
varying vec2 v_off;
#else
instance uniform vec4 tint = vec4(1.0);
instance uniform vec2 sprite_size = vec2(1.0);
instance uniform float sprite_seed = 0.0; // a lone sprite may move: its seed cannot come from its place
#endif
varying float v_seed;
varying float v_dist;
varying float v_extent;

void vertex() {
	vec3 right_v = vec3(1.0, 0.0, 0.0);
	vec3 up_v = vec3(0.0, 1.0, 0.0);
	// Render modes as emitters.gd: 1 the emitter's own X-Y plane, 2 flat in the
	// world's horizontal plane, 3 upright turning about the world's vertical, 4 the emitter's own X-Z plane.
	if (mode == 1) {
		right_v = normalize((MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)).xyz);
	} else if (mode == 2) {
		right_v = normalize((VIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((VIEW_MATRIX * vec4(0.0, 0.0, -1.0, 0.0)).xyz);
	} else if (mode == 3) {
		up_v = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
		vec3 side = cross(up_v, normalize(-MODELVIEW_MATRIX[3].xyz));
		float l = length(side);
		right_v = l > 0.0001 ? side / l : right_v;
	} else if (mode == 4) {
		// `aligned_to_particle_dir`: KotOR X wide, Z (glTF Y) high, fixed.
		right_v = normalize((MODELVIEW_MATRIX * vec4(1.0, 0.0, 0.0, 0.0)).xyz);
		up_v = normalize((MODELVIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	}
	MODELVIEW_MATRIX = mat4(vec4(right_v, 0.0), vec4(up_v, 0.0),
		vec4(cross(right_v, up_v), 0.0), MODELVIEW_MATRIX[3]);
#ifdef BATCHED
	v_tint = COLOR;
	v_off = INSTANCE_CUSTOM.zw;
	vec2 size = INSTANCE_CUSTOM.xy;
#else
	vec2 size = sprite_size;
#endif
#ifdef BATCHED
	v_seed = fract(sin(dot(MODEL_MATRIX[3].xyz, vec3(12.9898, 78.233, 37.719))) * 43758.5453);
#else
	v_seed = sprite_seed;
#endif
	v_dist = length(MODELVIEW_MATRIX[3].xyz);
	v_extent = max(size.x, size.y);
#ifdef CARD
	// The top of the card sways, the foot stays.
	float top = 1.0 - UV.y;
	if (cot_fx_tier >= 2.0) {
		VERTEX.x += top * top * sin(cot_fx_time * 0.9 + v_seed * 6.2832) * 0.025;
	}
#endif
	VERTEX.xy *= size;
}

#ifdef ADDITIVE
// A cubic B-spline within one flipbook cell, four lookups: a glow's frames are small (64 texels in a
// sprite that can fill the screen), and a linear lookup shows their texels as steps. The lookups
// stay half a texel inside the cell, so a neighbouring frame never bleeds in.
vec4 smooth_cell(vec2 uv, vec2 off) {
	vec2 texels = vec2(textureSize(tex, 0));
	vec2 cell = frame.xy * texels;
	vec2 p = uv * cell - 0.5;
	vec2 i = floor(p);
	vec2 f = p - i;
	vec2 f2 = f * f;
	vec2 f3 = f2 * f;
	vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
	vec2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
	vec2 w3 = f3 / 6.0;
	vec2 w2 = 1.0 - w0 - w1 - w3;
	vec2 g0 = w0 + w1;
	vec2 g1 = w2 + w3;
	vec2 base = off * texels;
	vec2 lo = base + 0.5;
	vec2 hi = base + cell - 0.5;
	vec2 a = clamp(base + i - 0.5 + w1 / g0 + 0.5, lo, hi) / texels;
	vec2 b = clamp(base + i + 1.5 + w3 / g1 + 0.5, lo, hi) / texels;
	return (texture(tex, a) * g0.x + texture(tex, vec2(b.x, a.y)) * g1.x) * g0.y
		+ (texture(tex, vec2(a.x, b.y)) * g0.x + texture(tex, b) * g1.x) * g1.y;
}
#endif

void fragment() {
#ifdef BATCHED
	vec4 tn = v_tint;
	vec2 off = v_off;
#else
	vec4 tn = tint;
	vec2 off = frame.zw;
#endif
	if (flip.x > 1.0 && flip.y > 0.0) {
		vec2 cells = 1.0 / frame.xy;
		float first = round(off.y * cells.y) * cells.x + round(off.x * cells.x);
		float idx = first + floor(mod(cot_fx_time * flip.y + v_seed * flip.x, flip.x));
		off = vec2(mod(idx, cells.x), floor(idx / cells.x)) * frame.xy;
	}
#ifdef ADDITIVE
	vec4 t = smooth_cell(UV, off);
#else
	vec4 t = texture(tex, UV * frame.xy + off);
#endif
	float far = clamp(v_extent * 140.0, 30.0, 160.0);
	float fade = 1.0 - smoothstep(far * 0.6, far, v_dist);
	float near = smoothstep(0.15 * v_extent, 0.6 * v_extent, v_dist);
	float s = 1.0;
	if (soft > 0.0) {
		float d = texture(depth_tex, SCREEN_UV).r;
		vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, d, 1.0);
		view.xyz /= view.w;
		s = clamp((-view.z + VERTEX.z) / soft, 0.0, 1.0);
	}
#ifdef ADDITIVE
	float boost = 1.0;
	if (cot_fx_tier >= 2.0) {
		boost = 1.5;
	}
	ALBEDO = t.rgb * tn.rgb * boost;
	ALPHA = tn.a * fade * near * s;
#elif defined(CARD)
	ALBEDO = t.rgb * tn.rgb;
	ALPHA = t.a * tn.a * fade;
	ALPHA_SCISSOR_THRESHOLD = 0.5;
	ALPHA_ANTIALIASING_EDGE = 0.15;
	ALPHA_TEXTURE_COORDINATE = UV * frame.xy + off;
#else
	ALBEDO = t.rgb * tn.rgb;
	ALPHA = t.a * tn.a * fade * near * s;
#endif
}
